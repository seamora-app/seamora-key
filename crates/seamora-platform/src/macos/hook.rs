use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use objc2_core_foundation::{CFMachPort, CFRetained, CFRunLoop, kCFRunLoopCommonModes};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventMask, CGEventSource, CGEventSourceStateID,
    CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventTapProxy, CGEventType,
};
use seamora_core::settings::SettingsStore;
use seamora_core::viet::Edit;

use crate::hook::processor::{HookAction, HookProcessor, KeyInput, LogicalKey, TrailingAction};
use crate::logger::log_hook;
use crate::macos::context::MacOsContextCache;
use crate::macos::keymap::{
    self, FLAG_ALPHA_SHIFT, FLAG_ALTERNATE, FLAG_COMMAND, FLAG_CONTROL, FLAG_SHIFT, KVK_DELETE,
    KVK_RETURN, KVK_TAB,
};
use crate::macos::permissions;
use crate::traits::{
    DeliveryMode, GUARD_CHAR, HookEvent, HookEventSink, INJECTION_MARKER, PermissionStatus,
    TextInjectError,
};

/// Short pacing delay (microseconds) after delete burst in GuardChar mode so Chromium/Firefox/Safari
/// process the deletion before receiving Unicode characters.
const GUARD_DELETE_PACE_US: u64 = 1_500;

struct SendableRunLoop(CFRetained<CFRunLoop>);
unsafe impl Send for SendableRunLoop {}

struct TapContext {
    settings: Arc<SettingsStore>,
    app_ctx: Arc<MacOsContextCache>,
    sink: HookEventSink,
    processor: HookProcessor,
    reset_requested: Arc<AtomicBool>,
    last_frontmost_pid: i32,
    tap_port: Option<CFRetained<CFMachPort>>,
    event_source: Option<CFRetained<CGEventSource>>,
    private_source_state_id: i64,
    /// Bitmask of physical keycodes (`< 128`) currently observed as held down by the tap.
    held_keys: u128,
}

/// macOS global keyboard & mouse hook using `CGEventTap` on a dedicated `CFRunLoop` thread.
pub struct MacOsInputHook {
    stop: Arc<AtomicBool>,
    reset_requested: Arc<AtomicBool>,
    run_loop: Arc<Mutex<Option<SendableRunLoop>>>,
    worker: Option<JoinHandle<()>>,
}

impl MacOsInputHook {
    pub fn start(
        settings: Arc<SettingsStore>,
        app_ctx: Arc<MacOsContextCache>,
        sink: HookEventSink,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let reset_requested = Arc::new(AtomicBool::new(false));
        let run_loop: Arc<Mutex<Option<SendableRunLoop>>> = Arc::new(Mutex::new(None));

        let stop_bg = Arc::clone(&stop);
        let reset_bg = Arc::clone(&reset_requested);
        let run_loop_bg = Arc::clone(&run_loop);
        let worker = thread::Builder::new()
            .name("seamora-key macOS event tap".to_string())
            .spawn(move || {
                run_tap_thread(stop_bg, reset_bg, run_loop_bg, settings, app_ctx, sink);
            })
            .ok();

        Self {
            stop,
            reset_requested,
            run_loop,
            worker,
        }
    }

    /// Inject finalized Unicode text into the active app while enforcing Accessibility,
    /// `IsSecureEventInputEnabled`, own-app, and Excluded Apps guards and resetting the word buffer.
    pub fn inject_text(
        &self,
        app_ctx: &MacOsContextCache,
        text: &str,
    ) -> Result<(), TextInjectError> {
        if text.is_empty() {
            return Err(TextInjectError::Empty);
        }
        if self.stop.load(Ordering::Acquire) {
            return Err(TextInjectError::NotRunning);
        }
        if !permissions::is_accessibility_trusted() || !app_ctx.is_text_injection_allowed() {
            return Err(TextInjectError::TargetNotAllowed);
        }
        self.reset_requested.store(true, Ordering::Release);
        let source = CGEventSource::new(CGEventSourceStateID::Private);
        let carrier = keymap::TEXT_CARRIER_POOL[0];
        let mut utf16_buf = [0u16; 2];
        for ch in text.chars() {
            let units = ch.encode_utf16(&mut utf16_buf);
            if !post_standalone_unicode(source.as_deref(), carrier, units, true)
                || !post_standalone_unicode(source.as_deref(), carrier, units, false)
            {
                return Err(TextInjectError::OsFailed);
            }
        }
        Ok(())
    }
}

impl Drop for MacOsInputHook {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(rl) = self.run_loop.lock().unwrap().take() {
            rl.0.stop();
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

fn run_tap_thread(
    stop: Arc<AtomicBool>,
    reset_requested: Arc<AtomicBool>,
    run_loop_slot: Arc<Mutex<Option<SendableRunLoop>>>,
    settings: Arc<SettingsStore>,
    app_ctx: Arc<MacOsContextCache>,
    sink: HookEventSink,
) {
    // Wait until macOS Accessibility permission is granted without crashing.
    if !permissions::is_accessibility_trusted() {
        sink(HookEvent::PermissionChanged(
            PermissionStatus::NeedsAccessibility,
        ));
        while !stop.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_secs(1));
            if permissions::is_accessibility_trusted() {
                break;
            }
        }
        if stop.load(Ordering::SeqCst) {
            return;
        }
        sink(HookEvent::PermissionChanged(PermissionStatus::Granted));
    }

    let mask: CGEventMask = (1u64 << CGEventType::KeyDown.0)
        | (1u64 << CGEventType::KeyUp.0)
        | (1u64 << CGEventType::FlagsChanged.0)
        | (1u64 << CGEventType::LeftMouseDown.0)
        | (1u64 << CGEventType::RightMouseDown.0)
        | (1u64 << CGEventType::OtherMouseDown.0)
        | (1u64 << CGEventType::ScrollWheel.0);

    let event_source = CGEventSource::new(CGEventSourceStateID::Private);
    let private_source_state_id = event_source
        .as_deref()
        .map(|s| i64::from(CGEventSource::source_state_id(Some(s)).0))
        .unwrap_or(-1);

    let mut ctx = Box::new(TapContext {
        settings,
        app_ctx,
        sink: Arc::clone(&sink),
        processor: HookProcessor::new(),
        reset_requested,
        last_frontmost_pid: 0,
        tap_port: None,
        event_source,
        private_source_state_id,
        held_keys: 0,
    });

    let ctx_ptr: *mut c_void = (&mut *ctx as *mut TapContext).cast();

    let Some(port) = (unsafe {
        CGEvent::tap_create(
            CGEventTapLocation::SessionEventTap,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::Default,
            mask,
            Some(tap_callback),
            ctx_ptr,
        )
    }) else {
        let msg = "Failed to create macOS CGEventTap (verify Accessibility / Input Monitoring permissions).";
        log_hook(msg);
        sink(HookEvent::HookError(msg.to_string()));
        return;
    };

    let Some(source) = CFMachPort::new_run_loop_source(None, Some(&port), 0) else {
        let msg = "Failed to create CFRunLoopSource for CGEventTap.";
        log_hook(msg);
        sink(HookEvent::HookError(msg.to_string()));
        return;
    };

    let Some(rl) = CFRunLoop::current() else {
        let msg = "No CFRunLoop available on macOS event tap thread.";
        log_hook(msg);
        sink(HookEvent::HookError(msg.to_string()));
        return;
    };

    ctx.tap_port = Some(port.clone());
    unsafe {
        rl.add_source(Some(&source), kCFRunLoopCommonModes);
    }
    CGEvent::tap_enable(&port, true);
    *run_loop_slot.lock().unwrap() = Some(SendableRunLoop(rl.clone()));
    sink(HookEvent::PermissionChanged(PermissionStatus::Granted));
    log_hook("macOS CGEventTap started.");

    if !stop.load(Ordering::SeqCst) {
        CFRunLoop::run();
    }

    CGEvent::tap_enable(&port, false);
    *run_loop_slot.lock().unwrap() = None;
    log_hook("macOS CGEventTap stopped.");
}

unsafe extern "C-unwind" fn tap_callback(
    proxy: CGEventTapProxy,
    event_type: CGEventType,
    event_ptr: NonNull<CGEvent>,
    user_info: *mut c_void,
) -> *mut CGEvent {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if user_info.is_null() {
            return event_ptr.as_ptr();
        }
        let ctx = unsafe { &mut *(user_info.cast::<TapContext>()) };
        let event = unsafe { event_ptr.as_ref() };

        // Auto-recover when macOS disables the tap due to timeout or user input.
        if event_type == CGEventType::TapDisabledByTimeout
            || event_type == CGEventType::TapDisabledByUserInput
        {
            if let Some(port) = &ctx.tap_port {
                CGEvent::tap_enable(port, true);
            }
            ctx.held_keys = 0;
            ctx.processor.resync_modifiers(&[]);
            log_hook(format!("CGEventTap re-enabled after {:?}.", event_type));
            return event_ptr.as_ptr();
        }

        // Never re-process events injected by seamora-key itself.
        let user_data =
            CGEvent::integer_value_field(Some(event), CGEventField::EventSourceUserData);
        let source_state_id =
            CGEvent::integer_value_field(Some(event), CGEventField::EventSourceStateID);
        if user_data == INJECTION_MARKER as i64
            || (ctx.private_source_state_id > 1 && source_state_id == ctx.private_source_state_id)
        {
            return event_ptr.as_ptr();
        }

        // Mouse click or scroll resets the active word and invalidates modifier toggle chords.
        if matches!(
            event_type,
            CGEventType::LeftMouseDown
                | CGEventType::RightMouseDown
                | CGEventType::OtherMouseDown
                | CGEventType::ScrollWheel
        ) {
            ctx.processor.on_mouse_event();
            return event_ptr.as_ptr();
        }

        if !matches!(
            event_type,
            CGEventType::KeyDown | CGEventType::KeyUp | CGEventType::FlagsChanged
        ) {
            return event_ptr.as_ptr();
        }

        // Reset active word if frontmost application changed or external text injection ran.
        if ctx.reset_requested.swap(false, Ordering::AcqRel) {
            ctx.processor.reset_word();
        }
        let pid = ctx.app_ctx.frontmost_pid();
        if pid != ctx.last_frontmost_pid {
            ctx.last_frontmost_pid = pid;
            ctx.processor.reset_word();
        }

        let keycode =
            CGEvent::integer_value_field(Some(event), CGEventField::KeyboardEventKeycode) as u16;
        if keycode < 128 {
            match event_type {
                CGEventType::KeyDown => ctx.held_keys |= 1u128 << keycode,
                CGEventType::KeyUp => ctx.held_keys &= !(1u128 << keycode),
                _ => {}
            }
        }
        let raw_flags = CGEvent::flags(Some(event)).0;
        let logical = keymap::map_keycode(keycode);
        let pressed = match event_type {
            CGEventType::KeyDown => true,
            CGEventType::KeyUp => false,
            CGEventType::FlagsChanged => keymap::modifier_is_pressed(logical, raw_flags),
            _ => return event_ptr.as_ptr(),
        };

        let key_input = KeyInput {
            key: logical,
            raw_code: keycode as u32,
            pressed,
            shift_down: (raw_flags & FLAG_SHIFT) != 0,
            caps_lock_on: (raw_flags & FLAG_ALPHA_SHIFT) != 0,
            ctrl_down: (raw_flags & FLAG_CONTROL) != 0,
            alt_down: (raw_flags & FLAG_ALTERNATE) != 0,
            meta_down: (raw_flags & FLAG_COMMAND) != 0,
        };

        let opts = ctx.settings.current();
        let opts_gen = ctx.settings.generation();
        let target_allowed = ctx.app_ctx.is_target_allowed();

        match ctx
            .processor
            .handle_key(key_input, &opts, opts_gen, target_allowed)
        {
            HookAction::PassThrough => event_ptr.as_ptr(),
            HookAction::Swallow => std::ptr::null_mut(),
            HookAction::ToggleMode => {
                let next = ctx.settings.toggle_mode();
                if next.smart_switch
                    && let Some(app_id) = ctx.app_ctx.last_external_app_id()
                    && !ctx.settings.is_app_excluded(&app_id)
                {
                    ctx.settings.record_app_mode(&app_id, next.vietnamese);
                }
                (ctx.sink)(HookEvent::ModeToggled);
                event_ptr.as_ptr()
            }
            HookAction::Inject { edit, trailing } => {
                let mode = ctx.app_ctx.delivery_mode();
                let held_mask = ctx.held_keys;
                let carrier_keycode = keymap::choose_text_carrier_keycode(keycode, |k| {
                    (k < 128 && (held_mask & (1u128 << k)) != 0)
                        || CGEventSource::key_state(CGEventSourceStateID::HIDSystemState, k)
                });
                if !inject_edit(
                    proxy,
                    ctx.event_source.as_deref(),
                    &edit,
                    trailing,
                    mode,
                    carrier_keycode,
                ) {
                    ctx.processor.reset_word();
                    (ctx.sink)(HookEvent::InjectionFailed);
                }
                std::ptr::null_mut()
            }
        }
    }));

    match result {
        Ok(ptr) => ptr,
        Err(_) => {
            log_hook("Recovered from panic inside macOS CGEventTap callback.");
            event_ptr.as_ptr()
        }
    }
}

fn post_standalone_unicode(
    source: Option<&CGEventSource>,
    keycode: u16,
    unicode_units: &[u16],
    key_down: bool,
) -> bool {
    let Some(ev) = CGEvent::new_keyboard_event(source, keycode, key_down) else {
        return false;
    };
    CGEvent::set_flags(Some(&ev), CGEventFlags::empty());
    CGEvent::set_integer_value_field(
        Some(&ev),
        CGEventField::EventSourceUserData,
        INJECTION_MARKER as i64,
    );
    unsafe {
        CGEvent::keyboard_set_unicode_string(
            Some(&ev),
            unicode_units.len() as _,
            unicode_units.as_ptr(),
        );
    }
    CGEvent::post(CGEventTapLocation::AnnotatedSessionEventTap, Some(&ev));
    true
}

fn post_key_event(
    proxy: CGEventTapProxy,
    source: Option<&CGEventSource>,
    keycode: u16,
    unicode_units: Option<&[u16]>,
    key_down: bool,
) -> bool {
    let Some(ev) = CGEvent::new_keyboard_event(source, keycode, key_down) else {
        return false;
    };
    // Clear all modifier flags so held Shift never mutates Backspace or Unicode characters.
    CGEvent::set_flags(Some(&ev), CGEventFlags::empty());
    CGEvent::set_integer_value_field(
        Some(&ev),
        CGEventField::EventSourceUserData,
        INJECTION_MARKER as i64,
    );
    if let Some(units) = unicode_units {
        unsafe {
            CGEvent::keyboard_set_unicode_string(Some(&ev), units.len() as _, units.as_ptr());
        }
    }
    unsafe {
        CGEvent::tap_post_event(proxy, Some(&ev));
    }
    true
}

fn inject_edit(
    proxy: CGEventTapProxy,
    source: Option<&CGEventSource>,
    edit: &Edit,
    trailing: TrailingAction,
    mode: DeliveryMode,
    carrier_keycode: u16,
) -> bool {
    let mut insert_text = edit.insert.clone();
    if let TrailingAction::Char(ch) = trailing {
        insert_text.push(ch);
    }

    if mode == DeliveryMode::GuardChar && edit.delete > 0 {
        let guard_units = [GUARD_CHAR as u16];
        if !post_key_event(proxy, source, carrier_keycode, Some(&guard_units), true)
            || !post_key_event(proxy, source, carrier_keycode, Some(&guard_units), false)
        {
            return false;
        }
        for _ in 0..(edit.delete + 1) {
            if !post_key_event(proxy, source, KVK_DELETE, None, true)
                || !post_key_event(proxy, source, KVK_DELETE, None, false)
            {
                return false;
            }
        }
        if !insert_text.is_empty() || matches!(trailing, TrailingAction::HardwareKey(_)) {
            thread::sleep(Duration::from_micros(GUARD_DELETE_PACE_US));
        }
    } else if edit.delete > 0 {
        for _ in 0..edit.delete {
            if !post_key_event(proxy, source, KVK_DELETE, None, true)
                || !post_key_event(proxy, source, KVK_DELETE, None, false)
            {
                return false;
            }
        }
    }

    // Send 1 scalar character (1 UTF-16 unit for BMP, 2 for surrogate pairs) per keyDown/keyUp pair
    // on a non-held carrier keycode so macOS never drops the event during key rollover (e.g. `laf`).
    let mut utf16_buf = [0u16; 2];
    for ch in insert_text.chars() {
        let units = ch.encode_utf16(&mut utf16_buf);
        if !post_key_event(proxy, source, carrier_keycode, Some(units), true)
            || !post_key_event(proxy, source, carrier_keycode, Some(units), false)
        {
            return false;
        }
    }

    if let TrailingAction::HardwareKey(key) = trailing {
        let hw_code = match key {
            LogicalKey::Enter => Some(KVK_RETURN),
            LogicalKey::Tab => Some(KVK_TAB),
            _ => None,
        };
        if let Some(code) = hw_code
            && (!post_key_event(proxy, source, code, None, true)
                || !post_key_event(proxy, source, code, None, false))
        {
            return false;
        }
    }
    true
}

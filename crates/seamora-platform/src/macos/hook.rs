use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::{AnyThread, define_class, msg_send, sel};
use objc2_app_kit::{
    NSPasteboard, NSPasteboardTypeString, NSWorkspace, NSWorkspaceDidWakeNotification,
    NSWorkspaceSessionDidBecomeActiveNotification,
};
use objc2_core_foundation::{CFMachPort, CFRetained, CFRunLoop, kCFRunLoopCommonModes};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventMask, CGEventSource, CGEventSourceStateID,
    CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventTapProxy, CGEventType,
};
use objc2_foundation::{NSNotification, NSObject, NSString};
use seamora_core::settings::SettingsStore;
use seamora_core::viet::Edit;
use seamora_input_os::hook_port::VoiceHookPort;
use seamora_input_os::macos::capture::native_key_event;
use seamora_input_os::{MarkedEventDisposition, VoiceResetSignal, classify_macos_hook_event};

use crate::hook::processor::{HookAction, HookProcessor, KeyInput, LogicalKey, TrailingAction};
use crate::logger::log_hook;
use crate::macos::context::MacOsContextCache;
use crate::macos::keymap::{
    self, FLAG_ALPHA_SHIFT, FLAG_ALTERNATE, FLAG_COMMAND, FLAG_CONTROL, FLAG_SHIFT, KVK_ANSI_V,
    KVK_DELETE, KVK_RETURN, KVK_TAB,
};
use crate::macos::permissions;
use crate::time::current_local_datetime;
use crate::traits::{
    DeliveryMode, GUARD_CHAR, HookEvent, HookEventSink, INJECTION_MARKER, PermissionStatus,
};
use crate::voice::{HookHealthState, apply_voice_decision};

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(name: *const std::ffi::c_char) -> *mut c_void;
    fn IOServiceGetMatchingService(main_port: u32, matching: *mut c_void) -> u32;
    fn IOServiceOpen(service: u32, owning_task: u32, r#type: u32, connect: *mut u32) -> i32;
    fn IOServiceClose(connect: u32) -> i32;
    fn IOObjectRelease(object: u32) -> i32;
    fn IOHIDSetModifierLockState(handle: u32, selector: i32, state: bool) -> i32;
    static mach_task_self_: u32;
}

/// Synchronize macOS hardware Caps Lock LED state via IOKit (`kIOHIDCapsLockState = 1`, P1.2).
fn set_macos_capslock_led(on: bool) {
    unsafe {
        let matching = IOServiceMatching(c"IOHIDSystem".as_ptr());
        if matching.is_null() {
            return;
        }
        let service = IOServiceGetMatchingService(0, matching);
        if service == 0 {
            return;
        }
        let mut connect: u32 = 0;
        // kIOHIDParamConnectType = 1
        if IOServiceOpen(service, mach_task_self_, 1, &mut connect) == 0 && connect != 0 {
            let _ = IOHIDSetModifierLockState(connect, 1, on);
            let _ = IOServiceClose(connect);
        }
        let _ = IOObjectRelease(service);
    }
}

struct SendableTapPort(CFRetained<CFMachPort>);
unsafe impl Send for SendableTapPort {}

/// Short pacing delay (microseconds) after delete burst in GuardChar mode so Chromium/Firefox/Safari
/// process the deletion before receiving Unicode characters.
const GUARD_DELETE_PACE_US: u64 = 1_500;
const CLIPBOARD_RESTORE_DELAY_MS: u64 = 85;
const MAX_CLIPBOARD_BACKUP_BYTES: usize = 128 * 1024;

struct ClipboardRestoreReq {
    expected_change_count: isize,
    previous_text: Option<String>,
}

fn schedule_clipboard_restore(expected_change_count: isize, previous_text: Option<String>) {
    static TX: OnceLock<mpsc::Sender<ClipboardRestoreReq>> = OnceLock::new();
    let tx = TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<ClipboardRestoreReq>();
        let _ = thread::Builder::new()
            .name("seamora-key macOS clipboard restore".to_string())
            .spawn(move || {
                while let Ok(mut pending) = rx.recv() {
                    loop {
                        match rx.recv_timeout(Duration::from_millis(CLIPBOARD_RESTORE_DELAY_MS)) {
                            Ok(newer) => {
                                // Keep original user clipboard text across rapid consecutive pastes.
                                pending = ClipboardRestoreReq {
                                    expected_change_count: newer.expected_change_count,
                                    previous_text: pending.previous_text.or(newer.previous_text),
                                };
                            }
                            Err(mpsc::RecvTimeoutError::Timeout) => {
                                if let Some(prev) = pending.previous_text.take() {
                                    let pb = NSPasteboard::generalPasteboard();
                                    if pb.changeCount() == pending.expected_change_count {
                                        pb.clearContents();
                                        let ns = NSString::from_str(&prev);
                                        let _ = pb.setString_forType(&ns, unsafe {
                                            NSPasteboardTypeString
                                        });
                                    }
                                }
                                break;
                            }
                            Err(mpsc::RecvTimeoutError::Disconnected) => return,
                        }
                    }
                }
            });
        tx
    });
    let _ = tx.send(ClipboardRestoreReq {
        expected_change_count,
        previous_text,
    });
}

fn post_cmd_v(proxy: CGEventTapProxy, source: Option<&CGEventSource>) -> bool {
    for key_down in [true, false] {
        let Some(ev) = CGEvent::new_keyboard_event(source, KVK_ANSI_V, key_down) else {
            return false;
        };
        CGEvent::set_flags(Some(&ev), CGEventFlags::MaskCommand);
        CGEvent::set_integer_value_field(
            Some(&ev),
            CGEventField::EventSourceUserData,
            INJECTION_MARKER as i64,
        );
        unsafe {
            CGEvent::tap_post_event(proxy, Some(&ev));
        }
    }
    true
}

static WAKE_PENDING: AtomicBool = AtomicBool::new(false);
static WAKE_OBSERVERS_REGISTERED: AtomicBool = AtomicBool::new(false);

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "SeamoraWakeObserver"]
    #[ivars = ()]
    struct WakeObserver;

    impl WakeObserver {
        #[unsafe(method(onSystemWake:))]
        fn on_system_wake(&self, _notification: &NSNotification) {
            WAKE_PENDING.store(true, Ordering::Release);
            log_hook("macOS NSWorkspace wake/session-active notification received.");
        }
    }
);

/// Register macOS `NSWorkspaceDidWakeNotification` & `NSWorkspaceSessionDidBecomeActiveNotification`
/// observers on the main thread so the event tap immediately resyncs modifiers and recovers after
/// Sleep/Wake or screen unlock (P1.3).
pub fn register_wake_observers_on_main_thread() {
    if WAKE_OBSERVERS_REGISTERED.swap(true, Ordering::AcqRel) {
        return;
    }
    let observer: Retained<WakeObserver> = unsafe { msg_send![WakeObserver::alloc(), init] };
    let nc = NSWorkspace::sharedWorkspace().notificationCenter();
    unsafe {
        nc.addObserver_selector_name_object(
            &observer,
            sel!(onSystemWake:),
            Some(NSWorkspaceDidWakeNotification),
            None,
        );
        nc.addObserver_selector_name_object(
            &observer,
            sel!(onSystemWake:),
            Some(NSWorkspaceSessionDidBecomeActiveNotification),
            None,
        );
    }
    // Intentionally kept alive for the lifetime of the background daemon.
    std::mem::forget(observer);
}

struct SendableRunLoop(CFRetained<CFRunLoop>);
unsafe impl Send for SendableRunLoop {}

struct TapContext {
    settings: Arc<SettingsStore>,
    app_ctx: Arc<MacOsContextCache>,
    sink: HookEventSink,
    voice: Option<Arc<dyn VoiceHookPort>>,
    health: Arc<HookHealthState>,
    processor: HookProcessor,
    resync_requested: Arc<AtomicBool>,
    voice_reset: Arc<VoiceResetSignal>,
    last_frontmost_pid: i32,
    last_secure_input_epoch: u64,
    tap_port: Option<CFRetained<CFMachPort>>,
    event_source: Option<CFRetained<CGEventSource>>,
    private_source_state_id: i64,
    /// Bitmask of physical keycodes (`< 128`) currently observed as held down by the tap.
    held_keys: u128,
    started_at: Instant,
}

/// macOS global keyboard & mouse hook using `CGEventTap` on a dedicated `CFRunLoop` thread.
pub struct MacOsInputHook {
    stop: Arc<AtomicBool>,
    resync_requested: Arc<AtomicBool>,
    recreate_requested: Arc<AtomicBool>,
    voice_reset: Arc<VoiceResetSignal>,
    voice: Option<Arc<dyn VoiceHookPort>>,
    health: Arc<HookHealthState>,
    run_loop: Arc<Mutex<Option<SendableRunLoop>>>,
    tap_port: Arc<Mutex<Option<SendableTapPort>>>,
    worker: Option<JoinHandle<()>>,
}

impl MacOsInputHook {
    pub fn start(
        settings: Arc<SettingsStore>,
        app_ctx: Arc<MacOsContextCache>,
        sink: HookEventSink,
        voice: Option<Arc<dyn VoiceHookPort>>,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let resync_requested = Arc::new(AtomicBool::new(false));
        let recreate_requested = Arc::new(AtomicBool::new(false));
        let voice_reset = Arc::new(VoiceResetSignal::new());
        let health = Arc::new(HookHealthState::new());
        let run_loop: Arc<Mutex<Option<SendableRunLoop>>> = Arc::new(Mutex::new(None));
        let tap_port: Arc<Mutex<Option<SendableTapPort>>> = Arc::new(Mutex::new(None));

        let stop_bg = Arc::clone(&stop);
        let resync_bg = Arc::clone(&resync_requested);
        let recreate_bg = Arc::clone(&recreate_requested);
        let voice_reset_bg = Arc::clone(&voice_reset);
        let voice_bg = voice.clone();
        let health_bg = Arc::clone(&health);
        let run_loop_bg = Arc::clone(&run_loop);
        let tap_port_bg = Arc::clone(&tap_port);
        let worker = thread::Builder::new()
            .name("seamora-key macOS event tap".to_string())
            .spawn(move || {
                run_tap_thread(
                    stop_bg,
                    resync_bg,
                    recreate_bg,
                    voice_reset_bg,
                    voice_bg,
                    health_bg,
                    run_loop_bg,
                    tap_port_bg,
                    settings,
                    app_ctx,
                    sink,
                );
            })
            .ok();

        Self {
            stop,
            resync_requested,
            recreate_requested,
            voice_reset,
            voice,
            health,
            run_loop,
            tap_port,
            worker,
        }
    }

    /// Shared pre-paste / voice word-reset signal observed by the event tap before real keys.
    pub fn voice_reset_signal(&self) -> Arc<VoiceResetSignal> {
        Arc::clone(&self.voice_reset)
    }

    /// Arm an explicit pre-paste word reset so CakCak calls `reset_word()` before the next real
    /// keystroke, even when voice paste does not traverse the keyboard hook.
    pub fn request_voice_word_reset(&self) {
        self.voice_reset.request_reset();
    }

    /// Verify the `CGEventTap` is still enabled and resync modifiers after macOS Sleep/Wake or
    /// session unlock, recreating the tap cleanly if macOS revoked the Mach port (P1.3).
    pub fn verify_tap_alive(&self) {
        let woke = WAKE_PENDING.swap(false, Ordering::AcqRel);
        if woke {
            self.resync_requested.store(true, Ordering::Release);
        }
        // Clone the CFMachPort out so no mutex is held while calling CGEvent or VoiceHookPort.
        let tap_port = self
            .tap_port
            .lock()
            .ok()
            .and_then(|guard| guard.as_ref().map(|p| p.0.clone()));
        let mut need_recreate = false;
        if let Some(ref port) = tap_port {
            let was_enabled = if woke && self.voice.is_none() {
                true
            } else {
                CGEvent::tap_is_enabled(port)
            };
            if woke || !was_enabled {
                if !was_enabled && let Some(voice) = self.voice.as_deref() {
                    self.health.report(voice, false);
                }
                CGEvent::tap_enable(port, true);
                self.resync_requested.store(true, Ordering::Release);
                if !CGEvent::tap_is_enabled(port) {
                    if let Some(voice) = self.voice.as_deref() {
                        self.health.report(voice, false);
                    }
                    need_recreate = true;
                } else {
                    if let Some(voice) = self.voice.as_deref() {
                        if woke {
                            self.health.reset();
                        }
                        self.health.report(voice, true);
                    }
                    if woke {
                        log_hook("CGEventTap verified & modifiers resynced after Sleep/Wake.");
                    } else {
                        log_hook("CGEventTap re-enabled after sleep/wake health check.");
                    }
                }
            }
        }
        if need_recreate {
            log_hook("CGEventTap remained disabled after tap_enable; requesting tap recreation.");
            self.recreate_requested.store(true, Ordering::Release);
            if let Ok(guard) = self.run_loop.lock()
                && let Some(ref rl) = *guard
            {
                rl.0.stop();
            }
        }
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

struct TapExitHealthGuard {
    voice: Option<Arc<dyn VoiceHookPort>>,
    health: Arc<HookHealthState>,
}

impl Drop for TapExitHealthGuard {
    fn drop(&mut self) {
        if let Some(port) = self.voice.as_deref() {
            self.health.report(port, false);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_tap_thread(
    stop: Arc<AtomicBool>,
    resync_requested: Arc<AtomicBool>,
    recreate_requested: Arc<AtomicBool>,
    voice_reset: Arc<VoiceResetSignal>,
    voice: Option<Arc<dyn VoiceHookPort>>,
    health: Arc<HookHealthState>,
    run_loop_slot: Arc<Mutex<Option<SendableRunLoop>>>,
    tap_port_slot: Arc<Mutex<Option<SendableTapPort>>>,
    settings: Arc<SettingsStore>,
    app_ctx: Arc<MacOsContextCache>,
    sink: HookEventSink,
) {
    let _exit_health = TapExitHealthGuard {
        voice: voice.clone(),
        health: Arc::clone(&health),
    };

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
        voice,
        health,
        processor: HookProcessor::new(),
        resync_requested,
        voice_reset,
        last_frontmost_pid: 0,
        last_secure_input_epoch: 0,
        tap_port: None,
        event_source,
        private_source_state_id,
        held_keys: 0,
        started_at: Instant::now(),
    });

    let ctx_ptr: *mut c_void = (&mut *ctx as *mut TapContext).cast();

    let Some(rl) = CFRunLoop::current() else {
        let msg = "No CFRunLoop available on macOS event tap thread.";
        log_hook(msg);
        sink(HookEvent::HookError(msg.to_string()));
        return;
    };

    while !stop.load(Ordering::SeqCst) {
        recreate_requested.store(false, Ordering::Release);
        ctx.held_keys = 0;
        ctx.processor.resync_modifiers(&[]);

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

        ctx.tap_port = Some(port.clone());
        *tap_port_slot.lock().unwrap() = Some(SendableTapPort(port.clone()));
        unsafe {
            rl.add_source(Some(&source), kCFRunLoopCommonModes);
        }
        CGEvent::tap_enable(&port, true);
        *run_loop_slot.lock().unwrap() = Some(SendableRunLoop(rl.clone()));
        sink(HookEvent::PermissionChanged(PermissionStatus::Granted));
        log_hook("macOS CGEventTap started.");

        if !stop.load(Ordering::SeqCst) {
            if let Some(voice) = ctx.voice.as_deref() {
                ctx.health.report(voice, CGEvent::tap_is_enabled(&port));
            }
            CFRunLoop::run();
        }

        CGEvent::tap_enable(&port, false);
        // SAFETY: `source` was added to `rl` under `kCFRunLoopCommonModes` above.
        unsafe {
            rl.remove_source(Some(&source), kCFRunLoopCommonModes);
        }
        if let Ok(mut guard) = tap_port_slot.lock() {
            *guard = None;
        }
        if let Ok(mut guard) = run_loop_slot.lock() {
            *guard = None;
        }
        ctx.tap_port = None;
        if let Some(voice) = ctx.voice.as_deref() {
            ctx.health.report(voice, false);
        }

        if stop.load(Ordering::SeqCst) {
            break;
        }
        if recreate_requested.swap(false, Ordering::AcqRel) {
            log_hook("Recreating macOS CGEventTap after Sleep/Wake invalidation...");
            thread::sleep(Duration::from_millis(150));
            continue;
        }
        break;
    }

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
            if let Some(voice) = ctx.voice.as_deref() {
                ctx.health.report(voice, false);
            }
            if let Some(port) = &ctx.tap_port {
                CGEvent::tap_enable(port, true);
            }
            ctx.held_keys = 0;
            ctx.processor.resync_modifiers(&[]);
            if let Some(voice) = ctx.voice.as_deref()
                && ctx.tap_port.as_deref().is_some_and(CGEvent::tap_is_enabled)
            {
                ctx.health.report(voice, true);
            }
            log_hook(format!("CGEventTap re-enabled after {:?}.", event_type));
            return event_ptr.as_ptr();
        }

        // Never re-process events injected by seamora-key itself, and treat voice-marked events
        // as pass-through with a defensive word reset (markers can never authorize any action).
        let user_data =
            CGEvent::integer_value_field(Some(event), CGEventField::EventSourceUserData);
        let source_state_id =
            CGEvent::integer_value_field(Some(event), CGEventField::EventSourceStateID);
        match classify_macos_hook_event(user_data, source_state_id, ctx.private_source_state_id) {
            MarkedEventDisposition::PassThroughKeepWord => return event_ptr.as_ptr(),
            MarkedEventDisposition::PassThroughResetWord => {
                ctx.processor.on_voice_event();
                return event_ptr.as_ptr();
            }
            MarkedEventDisposition::ProcessRealKey => {}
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
            if let Some(voice) = ctx.voice.as_deref() {
                let source_pid = CGEvent::integer_value_field(
                    Some(event),
                    CGEventField::EventSourceUnixProcessID,
                );
                if source_pid == 0 {
                    voice.on_pointer();
                }
            }
            return event_ptr.as_ptr();
        }

        if !matches!(
            event_type,
            CGEventType::KeyDown | CGEventType::KeyUp | CGEventType::FlagsChanged
        ) {
            return event_ptr.as_ptr();
        }

        let keycode =
            CGEvent::integer_value_field(Some(event), CGEventField::KeyboardEventKeycode) as u16;
        let raw_flags = CGEvent::flags(Some(event)).0;
        if let Some(voice) = ctx.voice.as_deref() {
            let source_pid =
                CGEvent::integer_value_field(Some(event), CGEventField::EventSourceUnixProcessID);
            let autorepeat =
                CGEvent::integer_value_field(Some(event), CGEventField::KeyboardEventAutorepeat)
                    != 0;
            let raw = native_key_event(
                event_type == CGEventType::FlagsChanged,
                event_type == CGEventType::KeyDown,
                keycode,
                raw_flags,
                user_data,
                source_pid,
                autorepeat,
            );
            if apply_voice_decision(voice.on_key(raw), &mut ctx.processor) {
                return std::ptr::null_mut();
            }
        }

        // Resync modifiers & held keys after Sleep/Wake or session unlock (P1.3).
        if ctx.resync_requested.swap(false, Ordering::AcqRel) {
            ctx.held_keys = 0;
            ctx.processor.resync_modifiers(&[]);
        }
        // Reset active word & resync modifiers if frontmost application changed or Secure Event
        // Input ran since the previous event (macOS blocks tap callbacks during Secure Event Input,
        // so modifier releases during Shift+Tab/Cmd+\ into a password field are never delivered).
        let pid = ctx.app_ctx.frontmost_pid();
        let sec_epoch = ctx.app_ctx.secure_input_epoch();
        if pid != ctx.last_frontmost_pid || sec_epoch != ctx.last_secure_input_epoch {
            ctx.last_frontmost_pid = pid;
            ctx.last_secure_input_epoch = sec_epoch;
            ctx.held_keys = 0;
            let active_mods = active_mods_from_flags(raw_flags);
            ctx.processor.resync_modifiers(&active_mods);
        }
        // Reconcile stale modifiers on every non-FlagsChanged key event against live CGEventFlags.
        if event_type != CGEventType::FlagsChanged {
            reconcile_stale_macos_modifiers(&mut ctx.processor, raw_flags);
        }
        // Apply any explicit pre-paste / voice word reset before processing the next real key.
        ctx.processor.sync_voice_reset_signal(&ctx.voice_reset);

        if keycode < 128 {
            match event_type {
                CGEventType::KeyDown => ctx.held_keys |= 1u128 << keycode,
                CGEventType::KeyUp => ctx.held_keys &= !(1u128 << keycode),
                _ => {}
            }
        }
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

        // macOS Caps Lock mode switch (P1.2): plain Caps Lock press toggles VN/EN and resets LED;
        // Shift + Caps Lock passes through to toggle real OS Caps Lock.
        if logical == LogicalKey::CapsLock
            && event_type == CGEventType::FlagsChanged
            && opts.caps_lock_toggle
            && !key_input.shift_down
            && !key_input.ctrl_down
            && !key_input.alt_down
            && !key_input.meta_down
        {
            if (raw_flags & FLAG_ALPHA_SHIFT) != 0 {
                ctx.processor.reset_word();
                let next = ctx.settings.toggle_mode();
                if next.smart_switch
                    && let Some(app_id) = ctx.app_ctx.last_external_app_id()
                    && !ctx.settings.is_app_excluded(&app_id)
                {
                    ctx.settings.record_app_mode(&app_id, next.vietnamese);
                }
                (ctx.sink)(HookEvent::ModeToggled);
                set_macos_capslock_led(false);
                return std::ptr::null_mut();
            }
            return event_ptr.as_ptr();
        }

        let now_ms = ctx.started_at.elapsed().as_millis() as u64;
        let now_dt = if opts.shortcuts_enabled {
            Some(current_local_datetime())
        } else {
            None
        };

        let effective_encoding = if opts.per_app_encoding && target_allowed {
            ctx.app_ctx.app_encoding_override().unwrap_or(opts.encoding)
        } else {
            opts.encoding
        };

        let action = ctx.processor.handle_key_at_with_encoding(
            key_input,
            &opts,
            opts_gen,
            effective_encoding,
            target_allowed,
            now_ms,
            now_dt,
        );
        let pending_esc_restored = ctx.processor.take_last_esc_restored();

        match action {
            HookAction::PassThrough => event_ptr.as_ptr(),
            HookAction::Swallow => std::ptr::null_mut(),
            HookAction::ToggleCapsLock => {
                set_macos_capslock_led((raw_flags & FLAG_ALPHA_SHIFT) == 0);
                std::ptr::null_mut()
            }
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
                if !ctx.app_ctx.is_target_allowed() {
                    ctx.processor.cancel_consumed_key(keycode as u32);
                    return event_ptr.as_ptr();
                }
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
                    opts.multiline_shift_enter,
                ) {
                    ctx.processor.reset_word();
                    (ctx.sink)(HookEvent::InjectionFailed);
                } else if let Some(restored) = pending_esc_restored {
                    (ctx.sink)(HookEvent::EscRestoredWord(restored));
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

fn post_shift_return(proxy: CGEventTapProxy, source: Option<&CGEventSource>) -> bool {
    for key_down in [true, false] {
        let Some(ev) = CGEvent::new_keyboard_event(source, KVK_RETURN, key_down) else {
            return false;
        };
        CGEvent::set_flags(Some(&ev), CGEventFlags::MaskShift);
        CGEvent::set_integer_value_field(
            Some(&ev),
            CGEventField::EventSourceUserData,
            INJECTION_MARKER as i64,
        );
        unsafe {
            CGEvent::tap_post_event(proxy, Some(&ev));
        }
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
    multiline_shift_enter: bool,
) -> bool {
    let mut insert_text = edit.insert.clone();
    if let TrailingAction::Char(ch) = trailing {
        insert_text.push(ch);
    }

    let long_multiline_paste =
        !multiline_shift_enter && insert_text.contains('\n') && insert_text.chars().count() > 32;
    let use_clipboard = long_multiline_paste
        || (mode == DeliveryMode::Clipboard && !insert_text.is_empty() && !insert_text.is_ascii());

    if use_clipboard {
        for _ in 0..edit.delete {
            if !post_key_event(proxy, source, KVK_DELETE, None, true)
                || !post_key_event(proxy, source, KVK_DELETE, None, false)
            {
                return false;
            }
        }
        let pb = NSPasteboard::generalPasteboard();
        let prev = pb
            .stringForType(unsafe { NSPasteboardTypeString })
            .map(|s| s.to_string())
            .filter(|s| s.len() <= MAX_CLIPBOARD_BACKUP_BYTES);
        pb.clearContents();
        let ns_insert = NSString::from_str(&insert_text);
        let wrote = pb.setString_forType(&ns_insert, unsafe { NSPasteboardTypeString });
        if wrote {
            let expected_count = pb.changeCount();
            let pasted = post_cmd_v(proxy, source);
            schedule_clipboard_restore(expected_count, prev);
            if !pasted {
                return false;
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
            return true;
        }
        // Fall through to Direct injection if pasteboard write failed.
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

    // Send 1 scalar character per keyDown/keyUp pair on a non-held carrier keycode;
    // emit real Return / Tab hardware keys for multi-line shortcuts containing `\n` / `\t` (P1.4).
    let mut utf16_buf = [0u16; 2];
    for ch in insert_text.chars() {
        if ch == '\n' {
            let ok = if multiline_shift_enter {
                post_shift_return(proxy, source)
            } else {
                post_key_event(proxy, source, KVK_RETURN, None, true)
                    && post_key_event(proxy, source, KVK_RETURN, None, false)
            };
            if !ok {
                return false;
            }
            continue;
        }
        if ch == '\t' {
            if !post_key_event(proxy, source, KVK_TAB, None, true)
                || !post_key_event(proxy, source, KVK_TAB, None, false)
            {
                return false;
            }
            continue;
        }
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

fn active_mods_from_flags(raw_flags: u64) -> Vec<LogicalKey> {
    let mut mods = Vec::with_capacity(8);
    for key in [
        LogicalKey::LShift,
        LogicalKey::RShift,
        LogicalKey::LCtrl,
        LogicalKey::RCtrl,
        LogicalKey::LAlt,
        LogicalKey::RAlt,
        LogicalKey::LMeta,
        LogicalKey::RMeta,
    ] {
        if keymap::modifier_is_pressed(key, raw_flags) {
            mods.push(key);
        }
    }
    mods
}

fn reconcile_stale_macos_modifiers(processor: &mut HookProcessor, raw_flags: u64) {
    if (raw_flags & FLAG_SHIFT) == 0 {
        processor.drop_stale_modifier(LogicalKey::LShift);
        processor.drop_stale_modifier(LogicalKey::RShift);
    }
    if (raw_flags & FLAG_CONTROL) == 0 {
        processor.drop_stale_modifier(LogicalKey::LCtrl);
        processor.drop_stale_modifier(LogicalKey::RCtrl);
    }
    if (raw_flags & FLAG_ALTERNATE) == 0 {
        processor.drop_stale_modifier(LogicalKey::LAlt);
        processor.drop_stale_modifier(LogicalKey::RAlt);
    }
    if (raw_flags & FLAG_COMMAND) == 0 {
        processor.drop_stale_modifier(LogicalKey::LMeta);
        processor.drop_stale_modifier(LogicalKey::RMeta);
    }
}

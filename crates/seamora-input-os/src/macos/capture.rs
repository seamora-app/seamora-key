#![allow(unsafe_code)]

//! Standalone macOS voice-only `CGEventTap` capture hook and reusable event normalizer.

use std::ffi::c_void;
use std::fmt;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};

use objc2_core_foundation::{
    CFMachPort, CFRetained, CFRunLoop, kCFRunLoopCommonModes, kCFRunLoopDefaultMode,
};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventMask, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventTapProxy, CGEventType,
};
use seamora_host_policy::EventOrigin;
use seamora_host_policy::hotkey::{HookCallbackDecision, PolicyKey, RawKeyEvent};

use crate::hook_port::VoiceHookPort;
use crate::macos::{keymap, target};

struct SendableRunLoop(CFRetained<CFRunLoop>);

// SAFETY: `CFRunLoopStop` is documented thread-safe in CoreFoundation, and `CFRetained` manages
// retain/release atomically.
unsafe impl Send for SendableRunLoop {}

struct TapContext {
    port: Arc<dyn VoiceHookPort>,
    tap_port: Option<CFRetained<CFMachPort>>,
}

/// Normalize raw macOS `CGEvent` keyboard fields into a privacy-preserving [`RawKeyEvent`].
///
/// Reused by both [`MacCaptureHook`] and CakCak's typing event tap.
pub fn native_key_event(
    event_type_is_flags_changed: bool,
    is_key_down: bool,
    keycode: u16,
    flags: u64,
    user_data: i64,
    source_pid: i64,
    autorepeat: bool,
) -> RawKeyEvent {
    let key = keymap::policy_key(keycode);
    let modifiers = keymap::modifier_state(flags);
    let pressed = if event_type_is_flags_changed {
        match key {
            PolicyKey::Modifier(m) => keymap::modifier_is_pressed(m, flags),
            _ => false,
        }
    } else {
        is_key_down
    };
    let marker = u64::try_from(user_data).ok().filter(|&m| m != 0);
    let origin = EventOrigin::from_marker(marker, source_pid != 0);
    RawKeyEvent {
        key,
        pressed,
        is_repeat: !event_type_is_flags_changed && autorepeat,
        modifiers,
        origin,
        alt_gr_produces_text: false,
    }
}

/// Standalone voice-only macOS `CGEventTap` running on a dedicated `CFRunLoop` thread.
pub struct MacCaptureHook {
    stop: Arc<AtomicBool>,
    run_loop: Option<SendableRunLoop>,
    worker: Option<JoinHandle<()>>,
}

impl fmt::Debug for MacCaptureHook {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MacCaptureHook").finish_non_exhaustive()
    }
}

impl MacCaptureHook {
    /// Start the standalone voice event tap. Fails with [`io::ErrorKind::PermissionDenied`] if
    /// Accessibility permission is not granted or macOS refuses tap creation.
    pub fn start(port: Arc<dyn VoiceHookPort>) -> io::Result<Self> {
        if !target::is_accessibility_trusted() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "accessibility permission required",
            ));
        }

        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let (ready_tx, ready_rx) = mpsc::sync_channel::<io::Result<SendableRunLoop>>(1);

        let worker = thread::Builder::new()
            .name("seamora-voice-tap".to_string())
            .spawn(move || run_tap_thread(port, stop_bg, ready_tx))?;

        match ready_rx.recv() {
            Ok(Ok(run_loop)) => Ok(Self {
                stop,
                run_loop: Some(run_loop),
                worker: Some(worker),
            }),
            Ok(Err(err)) => {
                let _ = worker.join();
                Err(err)
            }
            Err(_) => {
                let _ = worker.join();
                Err(io::Error::other("event tap thread exited during startup"))
            }
        }
    }
}

impl Drop for MacCaptureHook {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(rl) = self.run_loop.take() {
            rl.0.stop();
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn run_tap_thread(
    port: Arc<dyn VoiceHookPort>,
    stop: Arc<AtomicBool>,
    ready_tx: mpsc::SyncSender<io::Result<SendableRunLoop>>,
) {
    let Some(rl) = CFRunLoop::current() else {
        let _ = ready_tx.send(Err(io::Error::other("no CFRunLoop on event tap thread")));
        return;
    };

    let mask: CGEventMask = (1u64 << CGEventType::KeyDown.0)
        | (1u64 << CGEventType::KeyUp.0)
        | (1u64 << CGEventType::FlagsChanged.0)
        | (1u64 << CGEventType::LeftMouseDown.0)
        | (1u64 << CGEventType::RightMouseDown.0)
        | (1u64 << CGEventType::OtherMouseDown.0)
        | (1u64 << CGEventType::ScrollWheel.0);

    let mut ctx = Box::new(TapContext {
        port,
        tap_port: None,
    });
    let ctx_ptr: *mut c_void = (&mut *ctx as *mut TapContext).cast();

    // SAFETY: `ctx` stays pinned on the heap for the entire lifetime of the tap and is invalidated
    // and detached from the run loop before `ctx` drops.
    let Some(tap_port) = (unsafe {
        CGEvent::tap_create(
            CGEventTapLocation::SessionEventTap,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::Default,
            mask,
            Some(tap_callback),
            ctx_ptr,
        )
    }) else {
        let _ = ready_tx.send(Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "failed to create CGEventTap",
        )));
        return;
    };

    let Some(source) = CFMachPort::new_run_loop_source(None, Some(&tap_port), 0) else {
        CFMachPort::invalidate(&tap_port);
        let _ = ready_tx.send(Err(io::Error::other("failed to create CFRunLoopSource")));
        return;
    };

    ctx.tap_port = Some(tap_port.clone());
    // SAFETY: `source` is a valid `CFRunLoopSource` and `kCFRunLoopCommonModes` is a CF constant.
    unsafe {
        rl.add_source(Some(&source), kCFRunLoopCommonModes);
    }
    CGEvent::tap_enable(&tap_port, true);
    ctx.port.on_hook_health(true);

    if ready_tx.send(Ok(SendableRunLoop(rl.clone()))).is_ok() {
        while !stop.load(Ordering::Acquire) {
            // Bounded run slice closes any startup-to-Drop race with `CFRunLoop::stop()`.
            // SAFETY: `kCFRunLoopDefaultMode` is a static CoreFoundation mode constant.
            let _ = CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, 0.1, false);
        }
    }

    CGEvent::tap_enable(&tap_port, false);
    ctx.port.on_hook_health(false);
    // SAFETY: `source` was added to `rl` under `kCFRunLoopCommonModes` above.
    unsafe {
        rl.remove_source(Some(&source), kCFRunLoopCommonModes);
    }
    CFMachPort::invalidate(&tap_port);
    ctx.tap_port = None;
}

unsafe extern "C-unwind" fn tap_callback(
    _proxy: CGEventTapProxy,
    event_type: CGEventType,
    event_ptr: NonNull<CGEvent>,
    user_info: *mut c_void,
) -> *mut CGEvent {
    catch_unwind(AssertUnwindSafe(|| {
        if user_info.is_null() {
            return event_ptr.as_ptr();
        }
        // SAFETY: `user_info` points to the live `Box<TapContext>` owned by `run_tap_thread`,
        // which is never mutated while the tap is attached and is invalidated before drop.
        let ctx = unsafe { &*(user_info.cast::<TapContext>()) };
        // SAFETY: `event_ptr` is a valid non-null `CGEvent` supplied by CoreGraphics for this call.
        let event = unsafe { event_ptr.as_ref() };

        if event_type == CGEventType::TapDisabledByTimeout
            || event_type == CGEventType::TapDisabledByUserInput
        {
            ctx.port.on_hook_health(false);
            if let Some(port) = &ctx.tap_port {
                CGEvent::tap_enable(port, true);
                if CGEvent::tap_is_enabled(port) {
                    ctx.port.on_hook_health(true);
                }
            }
            return event_ptr.as_ptr();
        }

        if matches!(
            event_type,
            CGEventType::LeftMouseDown
                | CGEventType::RightMouseDown
                | CGEventType::OtherMouseDown
                | CGEventType::ScrollWheel
        ) {
            let user_data =
                CGEvent::integer_value_field(Some(event), CGEventField::EventSourceUserData);
            let source_pid =
                CGEvent::integer_value_field(Some(event), CGEventField::EventSourceUnixProcessID);
            let marker = u64::try_from(user_data).ok().filter(|&m| m != 0);
            if EventOrigin::from_marker(marker, source_pid != 0) == EventOrigin::Physical {
                ctx.port.on_pointer();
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
        let flags = CGEvent::flags(Some(event)).0;
        let user_data =
            CGEvent::integer_value_field(Some(event), CGEventField::EventSourceUserData);
        let source_pid =
            CGEvent::integer_value_field(Some(event), CGEventField::EventSourceUnixProcessID);
        let autorepeat =
            CGEvent::integer_value_field(Some(event), CGEventField::KeyboardEventAutorepeat) != 0;

        let raw = native_key_event(
            event_type == CGEventType::FlagsChanged,
            event_type == CGEventType::KeyDown,
            keycode,
            flags,
            user_data,
            source_pid,
            autorepeat,
        );

        match ctx.port.on_key(raw) {
            HookCallbackDecision::Swallow { .. } => std::ptr::null_mut(),
            HookCallbackDecision::IgnoreSelfInjected
            | HookCallbackDecision::PassThrough
            | HookCallbackDecision::PassThroughSuppressVeToggle
            | HookCallbackDecision::QueueOverflowCancel => event_ptr.as_ptr(),
        }
    }))
    .unwrap_or(event_ptr.as_ptr())
}

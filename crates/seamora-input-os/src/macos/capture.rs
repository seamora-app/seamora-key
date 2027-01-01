#![allow(unsafe_code)]

//! Shared macOS `CGEventTap` voice capture helpers, `NSWorkspace` wake/app-activation observers,
//! tap health verification/recovery, and standalone [`MacCaptureHook`].
//!
//! Both CakCak Pro (`seamora-platform::macos::hook`) and Syllakey (`MacCaptureHook`) share this
//! single implementation for macOS event-mask setup, `NSWorkspace` wake/session-active observation,
//! `TapDisabled` recovery, `verify_macos_tap_alive` health checks, and voice event dispatch.

use std::ffi::c_void;
use std::fmt;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use objc2::rc::Retained;
use objc2::{AnyThread, define_class, msg_send, sel};
use objc2_app_kit::{
    NSWorkspace, NSWorkspaceDidActivateApplicationNotification, NSWorkspaceDidWakeNotification,
    NSWorkspaceSessionDidBecomeActiveNotification,
};
use objc2_core_foundation::{
    CFMachPort, CFRetained, CFRunLoop, kCFRunLoopCommonModes, kCFRunLoopDefaultMode,
};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventMask, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventTapProxy, CGEventType,
};
use objc2_foundation::{NSNotification, NSObject};
use seamora_host_policy::EventOrigin;
use seamora_host_policy::hotkey::{HookCallbackDecision, PolicyKey, RawKeyEvent};

use crate::hook_port::{HookHealthState, VoiceHookPort};
use crate::macos::{keymap, target};

type WakeLogCallback = Arc<dyn Fn(&str) + Send + Sync>;

static WAKE_PENDING: AtomicBool = AtomicBool::new(false);
static WAKE_OBSERVERS_REGISTERED: AtomicBool = AtomicBool::new(false);
static WORKSPACE_ACTIVATION_EPOCH: AtomicU64 = AtomicU64::new(0);
static APP_ACTIVATE_CALLBACK: OnceLock<Arc<dyn Fn() + Send + Sync>> = OnceLock::new();
static WAKE_LOG_CALLBACK: OnceLock<WakeLogCallback> = OnceLock::new();

/// Register an optional callback invoked immediately when macOS activates another application.
pub fn register_app_activate_callback(cb: Arc<dyn Fn() + Send + Sync>) {
    let _ = APP_ACTIVATE_CALLBACK.set(cb);
}

/// Register an optional non-sensitive diagnostic sink for macOS wake/session-active notifications.
pub fn register_wake_log_callback(cb: Arc<dyn Fn(&str) + Send + Sync>) {
    let _ = WAKE_LOG_CALLBACK.set(cb);
}

/// Increment the shared macOS workspace activation epoch immediately on app switches (also used by
/// unit tests simulating frontmost-app transitions across clipboard staging).
pub fn note_workspace_app_activated() {
    WORKSPACE_ACTIVATION_EPOCH.fetch_add(1, Ordering::AcqRel);
}

/// Current monotonic counter bumped on every `NSWorkspaceDidActivateApplicationNotification`.
pub fn workspace_activation_epoch() -> u64 {
    WORKSPACE_ACTIVATION_EPOCH.load(Ordering::Acquire)
}

/// Atomically consume any pending macOS system wake or session-active notification.
pub fn take_wake_pending() -> bool {
    WAKE_PENDING.swap(false, Ordering::AcqRel)
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "SeamoraWakeObserver"]
    #[ivars = ()]
    struct WakeObserver;

    impl WakeObserver {
        #[unsafe(method(onSystemWake:))]
        fn on_system_wake(&self, _notification: &NSNotification) {
            WAKE_PENDING.store(true, Ordering::Release);
            if let Some(log) = WAKE_LOG_CALLBACK.get() {
                log("macOS NSWorkspace wake/session-active notification received.");
            }
        }

        #[unsafe(method(onAppActivate:))]
        fn on_app_activate(&self, _notification: &NSNotification) {
            note_workspace_app_activated();
            if let Some(cb) = APP_ACTIVATE_CALLBACK.get() {
                cb();
            }
        }
    }
);

/// Register shared macOS `NSWorkspaceDidWakeNotification`,
/// `NSWorkspaceSessionDidBecomeActiveNotification`, and
/// `NSWorkspaceDidActivateApplicationNotification` observers on the main thread so both CakCak Pro
/// and Syllakey immediately recover their `CGEventTap` after Sleep/Wake or session unlock.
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
        nc.addObserver_selector_name_object(
            &observer,
            sel!(onAppActivate:),
            Some(NSWorkspaceDidActivateApplicationNotification),
            None,
        );
    }
    // Intentionally kept alive for the lifetime of the background daemon.
    std::mem::forget(observer);
}

/// Shared `CGEventMask` subscribed by both CakCak Pro and Syllakey macOS event taps.
pub const fn macos_voice_event_mask() -> CGEventMask {
    (1u64 << CGEventType::KeyDown.0)
        | (1u64 << CGEventType::KeyUp.0)
        | (1u64 << CGEventType::FlagsChanged.0)
        | (1u64 << CGEventType::LeftMouseDown.0)
        | (1u64 << CGEventType::RightMouseDown.0)
        | (1u64 << CGEventType::OtherMouseDown.0)
        | (1u64 << CGEventType::ScrollWheel.0)
}

/// Outcome of a single [`verify_macos_tap_alive`] check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TapVerifyOutcome {
    pub woke: bool,
    pub was_enabled: bool,
    pub is_enabled: bool,
    pub need_recreate: bool,
}

/// Shared macOS `CGEventTap` liveness check and wake recovery used by both CakCak Pro and Syllakey.
///
/// - When `!woke && was_enabled`: does nothing and emits zero `on_hook_health` calls, so periodic
///   liveness checks never disturb an active push-to-talk hold.
/// - When `woke || !was_enabled`: re-enables the tap and verifies `CGEvent::tap_is_enabled`. If
///   macOS permanently revoked the Mach port, sets `need_recreate = true` and reports unhealthy.
/// - On genuine wake recovery (`woke && is_enabled`), emits a clean `false -> true` transition via
///   `health` so any pre-sleep session is cancelled cleanly instead of being left orphaned.
pub fn verify_macos_tap_alive(
    port: &CFMachPort,
    woke: bool,
    voice: Option<&dyn VoiceHookPort>,
    health: &HookHealthState,
    on_panic: impl Fn(),
) -> TapVerifyOutcome {
    let was_enabled = if woke && voice.is_none() {
        true
    } else {
        CGEvent::tap_is_enabled(port)
    };
    if !woke && was_enabled {
        return TapVerifyOutcome {
            woke: false,
            was_enabled: true,
            is_enabled: true,
            need_recreate: false,
        };
    }

    if !was_enabled && let Some(v) = voice {
        health.report_with_panic_handler(v, false, &on_panic);
    }
    CGEvent::tap_enable(port, true);
    let is_enabled = CGEvent::tap_is_enabled(port);
    if !is_enabled {
        if let Some(v) = voice {
            health.report_with_panic_handler(v, false, &on_panic);
        }
        return TapVerifyOutcome {
            woke,
            was_enabled,
            is_enabled: false,
            need_recreate: true,
        };
    }

    if let Some(v) = voice {
        if woke {
            // Transition cleanly `false -> true` so any pre-sleep recording is cancelled before
            // restoring readiness (never resetting tracker state without notifying the controller).
            health.report_with_panic_handler(v, false, &on_panic);
        }
        health.report_with_panic_handler(v, true, &on_panic);
    }

    TapVerifyOutcome {
        woke,
        was_enabled,
        is_enabled: true,
        need_recreate: false,
    }
}

/// Shared recovery handler for `CGEventType::TapDisabledByTimeout` / `TapDisabledByUserInput`.
///
/// Reports unhealthy via `health`, re-enables the tap if present, and reports healthy again only
/// if `CGEvent::tap_is_enabled` confirms the Mach port recovered.
pub fn recover_macos_tap_disabled(
    tap_port: Option<&CFMachPort>,
    voice: Option<&dyn VoiceHookPort>,
    health: &HookHealthState,
    on_panic: impl Fn(),
) -> bool {
    if let Some(v) = voice {
        health.report_with_panic_handler(v, false, &on_panic);
    }
    let Some(port) = tap_port else {
        return false;
    };
    CGEvent::tap_enable(port, true);
    let enabled = CGEvent::tap_is_enabled(port);
    if enabled && let Some(v) = voice {
        health.report_with_panic_handler(v, true, &on_panic);
    }
    enabled
}

/// Shared physical pointer activity dispatch for macOS voice hooks.
pub fn dispatch_macos_voice_pointer_event(event: &CGEvent, voice: &dyn VoiceHookPort) {
    let user_data = CGEvent::integer_value_field(Some(event), CGEventField::EventSourceUserData);
    let source_pid =
        CGEvent::integer_value_field(Some(event), CGEventField::EventSourceUnixProcessID);
    let marker = u64::try_from(user_data).ok().filter(|&m| m != 0);
    if EventOrigin::from_marker(marker, source_pid != 0) == EventOrigin::Physical {
        voice.on_pointer();
    }
}

/// Shared keyboard event dispatch for macOS voice hooks using caller-supplied `raw_flags` (so
/// CakCak Pro can pass Caps-Lock-adjusted flags without duplicating normalization).
pub fn dispatch_macos_voice_key_event(
    event: &CGEvent,
    event_type: CGEventType,
    raw_flags: u64,
    user_data: i64,
    voice: &dyn VoiceHookPort,
) -> HookCallbackDecision {
    let keycode =
        CGEvent::integer_value_field(Some(event), CGEventField::KeyboardEventKeycode) as u16;
    let source_pid =
        CGEvent::integer_value_field(Some(event), CGEventField::EventSourceUnixProcessID);
    let autorepeat =
        CGEvent::integer_value_field(Some(event), CGEventField::KeyboardEventAutorepeat) != 0;
    let raw = native_key_event(
        event_type == CGEventType::FlagsChanged,
        event_type == CGEventType::KeyDown,
        keycode,
        raw_flags,
        user_data,
        source_pid,
        autorepeat,
    );
    voice.on_key(raw)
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
    RawKeyEvent::new(
        key,
        pressed,
        !event_type_is_flags_changed && autorepeat,
        modifiers,
        origin,
        false,
    )
}

struct SendableRunLoop(CFRetained<CFRunLoop>);

// SAFETY: `CFRunLoopStop` is documented thread-safe in CoreFoundation, and `CFRetained` manages
// retain/release atomically.
unsafe impl Send for SendableRunLoop {}

struct SendableTapPort(CFRetained<CFMachPort>);

// SAFETY: `CGEventTapIsEnabled` / `CGEventTapEnable` are thread-safe on a live `CFMachPort`, and
// `CFRetained` manages retain/release atomically.
unsafe impl Send for SendableTapPort {}

struct TapContext {
    port: Arc<dyn VoiceHookPort>,
    health: Arc<HookHealthState>,
    tap_port: Option<CFRetained<CFMachPort>>,
}

struct TapExitHealthGuard {
    port: Arc<dyn VoiceHookPort>,
    health: Arc<HookHealthState>,
}

impl Drop for TapExitHealthGuard {
    fn drop(&mut self) {
        self.health.report(self.port.as_ref(), false);
    }
}

/// Standalone voice-only macOS `CGEventTap` running on a dedicated `CFRunLoop` thread, sharing the
/// exact same wake/tap-recovery and deduplicated health reporting machinery as CakCak Pro.
pub struct MacCaptureHook {
    stop: Arc<AtomicBool>,
    recreate_requested: Arc<AtomicBool>,
    port: Arc<dyn VoiceHookPort>,
    health: Arc<HookHealthState>,
    run_loop: Arc<Mutex<Option<SendableRunLoop>>>,
    tap_port: Arc<Mutex<Option<SendableTapPort>>>,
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
        let recreate_requested = Arc::new(AtomicBool::new(false));
        let health = Arc::new(HookHealthState::new());
        let run_loop: Arc<Mutex<Option<SendableRunLoop>>> = Arc::new(Mutex::new(None));
        let tap_port: Arc<Mutex<Option<SendableTapPort>>> = Arc::new(Mutex::new(None));
        let (ready_tx, ready_rx) = mpsc::sync_channel::<io::Result<()>>(1);

        let port_bg = Arc::clone(&port);
        let stop_bg = Arc::clone(&stop);
        let recreate_bg = Arc::clone(&recreate_requested);
        let health_bg = Arc::clone(&health);
        let run_loop_bg = Arc::clone(&run_loop);
        let tap_port_bg = Arc::clone(&tap_port);

        let worker = thread::Builder::new()
            .name("seamora-voice-tap".to_string())
            .spawn(move || {
                run_tap_thread(
                    port_bg,
                    stop_bg,
                    recreate_bg,
                    health_bg,
                    run_loop_bg,
                    tap_port_bg,
                    ready_tx,
                );
            })?;

        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                stop,
                recreate_requested,
                port,
                health,
                run_loop,
                tap_port,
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

    /// Verify the `CGEventTap` is still enabled and recover after macOS Sleep/Wake or Mach-port
    /// invalidation using the exact same shared logic as CakCak Pro.
    ///
    /// Emits zero `on_hook_health` notifications while the tap stays healthy and uninterrupted.
    pub fn verify_tap_alive(&self) -> bool {
        let woke = take_wake_pending();
        let tap_port = self
            .tap_port
            .lock()
            .ok()
            .and_then(|guard| guard.as_ref().map(|p| p.0.clone()));
        let Some(port) = tap_port else {
            return false;
        };
        let outcome =
            verify_macos_tap_alive(&port, woke, Some(self.port.as_ref()), &self.health, || {});
        if outcome.need_recreate {
            self.recreate_requested.store(true, Ordering::Release);
            if let Ok(guard) = self.run_loop.lock()
                && let Some(ref rl) = *guard
            {
                rl.0.stop();
            }
            return false;
        }
        outcome.is_enabled
    }
}

impl Drop for MacCaptureHook {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Ok(mut guard) = self.run_loop.lock()
            && let Some(rl) = guard.take()
        {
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
    recreate_requested: Arc<AtomicBool>,
    health: Arc<HookHealthState>,
    run_loop_slot: Arc<Mutex<Option<SendableRunLoop>>>,
    tap_port_slot: Arc<Mutex<Option<SendableTapPort>>>,
    ready_tx: mpsc::SyncSender<io::Result<()>>,
) {
    let _exit_health = TapExitHealthGuard {
        port: Arc::clone(&port),
        health: Arc::clone(&health),
    };

    let Some(rl) = CFRunLoop::current() else {
        let _ = ready_tx.send(Err(io::Error::other("no CFRunLoop on event tap thread")));
        return;
    };

    let mask = macos_voice_event_mask();
    let mut ctx = Box::new(TapContext {
        port,
        health,
        tap_port: None,
    });
    let ctx_ptr: *mut c_void = (&mut *ctx as *mut TapContext).cast();
    let mut ready_tx = Some(ready_tx);

    while !stop.load(Ordering::Acquire) {
        if !target::is_accessibility_trusted() {
            if let Some(tx) = ready_tx.take() {
                let _ = tx.send(Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "accessibility permission required",
                )));
                return;
            }
            thread::sleep(Duration::from_millis(500));
            continue;
        }

        recreate_requested.store(false, Ordering::Release);

        // SAFETY: `ctx` stays pinned on the heap for the entire lifetime of the tap and is
        // invalidated and detached from the run loop before `ctx` drops.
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
            if let Some(tx) = ready_tx.take() {
                let _ = tx.send(Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "failed to create CGEventTap",
                )));
                return;
            }
            thread::sleep(Duration::from_millis(500));
            continue;
        };

        let Some(source) = CFMachPort::new_run_loop_source(None, Some(&tap_port), 0) else {
            CFMachPort::invalidate(&tap_port);
            if let Some(tx) = ready_tx.take() {
                let _ = tx.send(Err(io::Error::other("failed to create CFRunLoopSource")));
                return;
            }
            thread::sleep(Duration::from_millis(500));
            continue;
        };

        ctx.tap_port = Some(tap_port.clone());
        *tap_port_slot.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(SendableTapPort(tap_port.clone()));
        *run_loop_slot.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(SendableRunLoop(rl.clone()));

        // SAFETY: `source` is a valid `CFRunLoopSource` and `kCFRunLoopCommonModes` is a CF constant.
        unsafe {
            rl.add_source(Some(&source), kCFRunLoopCommonModes);
        }
        CGEvent::tap_enable(&tap_port, true);
        ctx.health
            .report(ctx.port.as_ref(), CGEvent::tap_is_enabled(&tap_port));

        let startup_ok = match ready_tx.take() {
            Some(tx) => tx.send(Ok(())).is_ok(),
            None => true,
        };
        if startup_ok {
            while !stop.load(Ordering::Acquire) && !recreate_requested.load(Ordering::Acquire) {
                // Bounded run slice closes any startup-to-Drop race with `CFRunLoop::stop()`.
                // SAFETY: `kCFRunLoopDefaultMode` is a static CoreFoundation mode constant.
                let _ = CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, 0.1, false);
            }
        }

        CGEvent::tap_enable(&tap_port, false);
        // SAFETY: `source` was added to `rl` under `kCFRunLoopCommonModes` above.
        unsafe {
            rl.remove_source(Some(&source), kCFRunLoopCommonModes);
        }
        CFMachPort::invalidate(&tap_port);
        if let Ok(mut guard) = tap_port_slot.lock() {
            *guard = None;
        }
        if let Ok(mut guard) = run_loop_slot.lock() {
            *guard = None;
        }
        ctx.tap_port = None;
        ctx.health.report(ctx.port.as_ref(), false);

        if stop.load(Ordering::Acquire) || !startup_ok {
            break;
        }
        if recreate_requested.swap(false, Ordering::AcqRel) {
            thread::sleep(Duration::from_millis(150));
            continue;
        }
        break;
    }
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
            let _ = recover_macos_tap_disabled(
                ctx.tap_port.as_deref(),
                Some(ctx.port.as_ref()),
                &ctx.health,
                || {},
            );
            return event_ptr.as_ptr();
        }

        if matches!(
            event_type,
            CGEventType::LeftMouseDown
                | CGEventType::RightMouseDown
                | CGEventType::OtherMouseDown
                | CGEventType::ScrollWheel
        ) {
            dispatch_macos_voice_pointer_event(event, ctx.port.as_ref());
            return event_ptr.as_ptr();
        }

        if !matches!(
            event_type,
            CGEventType::KeyDown | CGEventType::KeyUp | CGEventType::FlagsChanged
        ) {
            return event_ptr.as_ptr();
        }

        let raw_flags = CGEvent::flags(Some(event)).0;
        let user_data =
            CGEvent::integer_value_field(Some(event), CGEventField::EventSourceUserData);
        match dispatch_macos_voice_key_event(
            event,
            event_type,
            raw_flags,
            user_data,
            ctx.port.as_ref(),
        ) {
            HookCallbackDecision::Swallow { .. } => std::ptr::null_mut(),
            HookCallbackDecision::IgnoreSelfInjected
            | HookCallbackDecision::PassThrough
            | HookCallbackDecision::PassThroughSuppressVeToggle
            | HookCallbackDecision::QueueOverflowCancel => event_ptr.as_ptr(),
        }
    }))
    .unwrap_or(event_ptr.as_ptr())
}

//! Asynchronous Windows UIA password-field monitor for `WH_KEYBOARD_LL`.
//!
//! Architecture (Committee consensus + adversarial concurrency audit):
//! - Lazily spawns two lightweight threads ONLY when UIA detection is enabled and an eligible
//!   target window appears (zero background threads for `PasswordDetectionMode::Basic` or
//!   classic-only usage):
//!   1. **WinEvent Focus Listener thread**: subscribes to `EVENT_OBJECT_FOCUS` only, filters in
//!      O(1) by `GetAncestor(hwnd, GA_ROOT) == active_root_hwnd` (covering multi-PID WebView2 and
//!      UWP child windows without noisy desktop-wide probing), advances `probe_epoch` under the
//!      mailbox lock, and posts trailing-coalesced focus timestamps into [`PasswordMonitorCore`].
//!   2. **MTA UIA Worker thread**: owns [`WindowsPasswordProbe`] + [`PasswordGuardState`],
//!      drains the latest state from [`PasswordMonitorCore`], probes with 200 ms timeouts, and
//!      validates `probe_epoch` + mailbox emptiness BEFORE mutating guard state or publishing
//!      decisions for `WH_KEYBOARD_LL`.
//! - `WH_KEYBOARD_LL` NEVER calls COM/UIA synchronously and NEVER waits on UIA probes or thread
//!   joins.

use std::cell::RefCell;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use seamora_host_policy::MonotonicTime;
use seamora_host_policy::password_guard::{
    KeyboardPasswordDecision, NavigationTrigger, PasswordGuardState, PasswordMonitorCore,
    ProbeResultEffect, ProbeSchedule, TargetSwitchCmd,
};
use seamora_input_os::windows::password_probe::WindowsPasswordProbe;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EVENT_OBJECT_FOCUS, GA_ROOT, GetAncestor, GetMessageW, MSG, PM_NOREMOVE,
    PeekMessageW, PostThreadMessageW, WINEVENT_OUTOFCONTEXT, WM_QUIT,
};

use crate::logger::log_hook;
use crate::traits::{HookEvent, HookEventSink};

/// Trailing debounce interval for bursts of `EVENT_OBJECT_FOCUS` inside the active window tree.
const FOCUS_EVENT_COALESCE_MS: u64 = 15;

struct MonitorShared {
    core: PasswordMonitorCore,
    live_classic_pw: AtomicBool,
    reported_password: AtomicBool,
    listener_tid: AtomicU32,
    wake_tx: mpsc::SyncSender<()>,
    sink: HookEventSink,
}

impl MonitorShared {
    fn wake(&self) {
        let _ = self.wake_tx.try_send(());
    }

    fn publish_reported_password(&self, active: bool) {
        if self.reported_password.swap(active, Ordering::AcqRel) != active {
            (self.sink)(HookEvent::PasswordFieldChanged(active));
        }
    }
}

thread_local! {
    static LISTENER_SHARED: RefCell<Option<Arc<MonitorShared>>> = const { RefCell::new(None) };
}

/// Non-blocking handle owned by `WinHookState` on the keyboard-hook thread.
pub struct PasswordMonitor {
    sink: HookEventSink,
    shared: Option<Arc<MonitorShared>>,
    cur_root_hwnd: u64,
    cur_focus_hwnd: u64,
    cur_pid: u32,
    cur_in_scope: bool,
    last_local_reported: bool,
}

impl PasswordMonitor {
    pub fn new(sink: HookEventSink) -> Self {
        Self {
            sink,
            shared: None,
            cur_root_hwnd: 0,
            cur_focus_hwnd: 0,
            cur_pid: 0,
            cur_in_scope: false,
            last_local_reported: false,
        }
    }

    /// Lock-free hot-path query for `WH_KEYBOARD_LL`.
    pub fn decision_now(
        &self,
        now_ms: u64,
        root_hwnd: u64,
        focus_hwnd: u64,
    ) -> KeyboardPasswordDecision {
        if !self.cur_in_scope || root_hwnd == 0 {
            return KeyboardPasswordDecision::Allow;
        }
        let Some(shared) = &self.shared else {
            return KeyboardPasswordDecision::Allow;
        };
        shared
            .core
            .load_decision(MonotonicTime::from_millis(now_ms), root_hwnd, focus_hwnd)
    }

    /// Synchronize tray/UI `HookEvent::PasswordFieldChanged` combining live Tier 0 `ES_PASSWORD`
    /// and asynchronous UIA confirmation without duplicate events across threads.
    pub fn sync_password_ui_state(&mut self, live_classic_password: bool) {
        if let Some(shared) = &self.shared {
            shared
                .live_classic_pw
                .store(live_classic_password, Ordering::Release);
            let active =
                live_classic_password || (self.cur_in_scope && shared.core.is_uia_confirmed());
            shared.publish_reported_password(active);
            self.last_local_reported = active;
        } else if live_classic_password != self.last_local_reported {
            self.last_local_reported = live_classic_password;
            (self.sink)(HookEvent::PasswordFieldChanged(live_classic_password));
        }
    }

    /// Return whether the monitor is already actively tracking this exact target and scope.
    pub fn is_tracking(
        &self,
        root_hwnd: u64,
        focus_hwnd: u64,
        focus_pid: u32,
        in_scope: bool,
    ) -> bool {
        self.cur_root_hwnd == root_hwnd
            && self.cur_focus_hwnd == focus_hwnd
            && self.cur_pid == focus_pid
            && self.cur_in_scope == in_scope
            && (!in_scope || self.shared.is_some())
    }

    /// Notify monitor of a foreground/focus HWND, PID, or detection-scope transition.
    pub fn on_target_switch(
        &mut self,
        now_ms: u64,
        root_hwnd: u64,
        focus_hwnd: u64,
        fg_pid: u32,
        focus_pid: u32,
        in_scope: bool,
    ) {
        self.cur_root_hwnd = root_hwnd;
        self.cur_focus_hwnd = focus_hwnd;
        self.cur_pid = focus_pid;
        self.cur_in_scope = in_scope;

        if !in_scope || root_hwnd == 0 {
            if let Some(shared) = &self.shared {
                shared.core.post_target_switch(TargetSwitchCmd {
                    now_ms,
                    root_hwnd,
                    focus_hwnd,
                    fg_pid,
                    focus_pid,
                    in_scope: false,
                });
                shared.wake();
            }
            return;
        }

        // Lazy startup: spawn threads only on the first UIA-eligible target window.
        if self.shared.is_none() {
            self.start_threads();
        }
        let Some(shared) = &self.shared else {
            return;
        };

        shared.core.post_target_switch(TargetSwitchCmd {
            now_ms,
            root_hwnd,
            focus_hwnd,
            fg_pid,
            focus_pid,
            in_scope: true,
        });
        shared.wake();
    }

    /// Notify monitor of a Tab, Click, or Enter trigger inside the active HWND.
    pub fn on_navigation(&mut self, now_ms: u64, trigger: NavigationTrigger) {
        if !self.cur_in_scope || self.cur_root_hwnd == 0 {
            return;
        }
        let Some(shared) = &self.shared else {
            return;
        };
        if shared.core.is_pid_backed_off_now(self.cur_pid, now_ms) {
            return;
        }

        shared
            .core
            .post_navigation(now_ms, self.cur_root_hwnd, self.cur_focus_hwnd, trigger);
        shared.wake();
    }

    /// Clear transient verdicts and PID backoffs after session unlock, wake, or hook reinstall.
    pub fn on_session_resume(&mut self) {
        self.cur_in_scope = false;
        self.cur_root_hwnd = 0;
        self.cur_focus_hwnd = 0;
        self.cur_pid = 0;
        if let Some(shared) = &self.shared {
            shared.core.post_session_resume();
            shared.wake();
        }
        self.sync_password_ui_state(false);
    }

    /// Stop background threads cleanly without blocking `WH_KEYBOARD_LL` on thread joins.
    pub fn shutdown(&mut self) {
        self.cur_in_scope = false;
        self.cur_root_hwnd = 0;
        self.cur_focus_hwnd = 0;
        self.cur_pid = 0;
        if let Some(shared) = self.shared.take() {
            shared.core.post_shutdown();
            let tid = shared.listener_tid.load(Ordering::SeqCst);
            if tid != 0 {
                unsafe {
                    PostThreadMessageW(tid, WM_QUIT, 0, 0);
                }
            }
            shared.wake();
            let live_pw = shared.live_classic_pw.load(Ordering::Acquire);
            shared.publish_reported_password(live_pw);
            self.last_local_reported = live_pw;
        }
    }

    fn start_threads(&mut self) {
        let (wake_tx, wake_rx) = mpsc::sync_channel::<()>(1);
        let shared = Arc::new(MonitorShared {
            core: PasswordMonitorCore::new(),
            live_classic_pw: AtomicBool::new(self.last_local_reported),
            reported_password: AtomicBool::new(self.last_local_reported),
            listener_tid: AtomicU32::new(0),
            wake_tx,
            sink: Arc::clone(&self.sink),
        });

        let for_listener = Arc::clone(&shared);
        let _ = thread::Builder::new()
            .name("cakcak-focus-listener".to_string())
            .spawn(move || run_focus_listener(for_listener));

        let for_worker = Arc::clone(&shared);
        let _ = thread::Builder::new()
            .name("cakcak-uia-password".to_string())
            .spawn(move || run_uia_worker(for_worker, wake_rx));

        self.shared = Some(shared);
    }
}

impl Drop for PasswordMonitor {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run_focus_listener(shared: Arc<MonitorShared>) {
    // Force Win32 message queue creation BEFORE publishing `listener_tid` so `PostThreadMessageW`
    // in `shutdown()` never fails with `ERROR_INVALID_THREAD_ID`.
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    unsafe {
        PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_NOREMOVE);
    }
    let tid = unsafe { GetCurrentThreadId() };
    shared.listener_tid.store(tid, Ordering::SeqCst);

    if shared.core.is_shutdown() {
        return;
    }

    LISTENER_SHARED.with(|slot| {
        *slot.borrow_mut() = Some(Arc::clone(&shared));
    });

    let hook: HWINEVENTHOOK = unsafe {
        SetWinEventHook(
            EVENT_OBJECT_FOCUS,
            EVENT_OBJECT_FOCUS,
            ptr::null_mut(),
            Some(on_object_focus),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        )
    };

    if !hook.is_null() {
        while !shared.core.is_shutdown()
            && unsafe { GetMessageW(&mut msg, ptr::null_mut(), 0, 0) } > 0
        {
            unsafe {
                DispatchMessageW(&msg);
            }
        }
        unsafe {
            UnhookWinEvent(hook);
        }
    }

    LISTENER_SHARED.with(|slot| {
        slot.borrow_mut().take();
    });
}

unsafe extern "system" fn on_object_focus(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _id_event_thread: u32,
    _time: u32,
) {
    if event != EVENT_OBJECT_FOCUS || hwnd.is_null() {
        return;
    }
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        LISTENER_SHARED.with(|slot| {
            let Ok(guard) = slot.try_borrow() else {
                return;
            };
            let Some(shared) = guard.as_ref() else {
                return;
            };
            let anc = unsafe { GetAncestor(hwnd, GA_ROOT) };
            let root = if anc.is_null() { hwnd } else { anc };
            let now_ms = unsafe { GetTickCount64() };
            if shared.core.post_focus_event(now_ms, root as usize as u64) {
                shared.wake();
            }
        });
    }));
}

struct WorkerTarget {
    root_hwnd: u64,
    focus_hwnd: u64,
    fg_pid: u32,
    focus_pid: u32,
    in_scope: bool,
}

fn run_uia_worker(shared: Arc<MonitorShared>, wake_rx: mpsc::Receiver<()>) {
    let probe = match WindowsPasswordProbe::new() {
        Ok(p) => p,
        Err(e) => {
            log_hook(format!("Windows UIA password probe init failed: {e}"));
            return;
        }
    };
    log_hook("Windows UIA password monitor worker started.");

    let mut guard = PasswordGuardState::new();
    let mut target = WorkerTarget {
        root_hwnd: 0,
        focus_hwnd: 0,
        fg_pid: 0,
        focus_pid: 0,
        in_scope: false,
    };
    let mut next_probe_at: Option<u64> = None;
    let mut retry_probe_at: Option<u64> = None;

    let apply_schedule = |sched: ProbeSchedule,
                          now_ms: u64,
                          preserve_future_retry: bool,
                          next_at: &mut Option<u64>,
                          retry_at: &mut Option<u64>| {
        match sched {
            ProbeSchedule::None => {
                *next_at = None;
                *retry_at = None;
            }
            ProbeSchedule::Immediate => {
                *next_at = Some(now_ms);
                if !preserve_future_retry || retry_at.is_none_or(|r| r <= now_ms) {
                    *retry_at = None;
                }
            }
            ProbeSchedule::Delayed { first_ms, retry_ms } => {
                *next_at = Some(now_ms.saturating_add(first_ms));
                *retry_at = retry_ms.map(|ms| now_ms.saturating_add(ms));
            }
        }
    };

    loop {
        if shared.core.is_shutdown() {
            break;
        }

        match next_probe_at {
            None => {
                if wake_rx.recv().is_err() {
                    break;
                }
            }
            Some(deadline) => {
                let now_ms = unsafe { GetTickCount64() };
                if now_ms < deadline {
                    let wait = Duration::from_millis(deadline - now_ms);
                    match wake_rx.recv_timeout(wait) {
                        Ok(()) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                } else {
                    let _ = wake_rx.try_recv();
                }
            }
        }

        if shared.core.is_shutdown() {
            break;
        }

        // Drain the lossless mailbox along with its exact epoch in one tiny lock scope.
        let Some((drained_epoch, drained)) = shared.core.drain_mailbox() else {
            break;
        };

        let mut drained_now_ms: Option<u64> = None;
        if drained.pending_session_resume {
            let now_ms = unsafe { GetTickCount64() };
            guard.on_session_resume();
            target.in_scope = false;
            target.root_hwnd = 0;
            target.focus_hwnd = 0;
            target.focus_pid = 0;
            next_probe_at = None;
            retry_probe_at = None;
            drained_now_ms = Some(now_ms);
        }

        if let Some(tcmd) = drained.pending_target {
            target = WorkerTarget {
                root_hwnd: tcmd.root_hwnd,
                focus_hwnd: tcmd.focus_hwnd,
                fg_pid: tcmd.fg_pid,
                focus_pid: tcmd.focus_pid,
                in_scope: tcmd.in_scope,
            };
            let now = MonotonicTime::from_millis(tcmd.now_ms);
            let sched = guard.on_target_switch(
                now,
                tcmd.root_hwnd,
                tcmd.focus_hwnd,
                tcmd.focus_pid,
                tcmd.in_scope,
            );
            apply_schedule(
                sched,
                tcmd.now_ms,
                false,
                &mut next_probe_at,
                &mut retry_probe_at,
            );
            drained_now_ms = Some(tcmd.now_ms);
        }

        if let Some((nav_ms, trigger)) = drained.pending_nav
            && target.in_scope
        {
            let now = MonotonicTime::from_millis(nav_ms);
            let sched = guard.on_navigation_trigger(now, trigger);
            apply_schedule(
                sched,
                nav_ms,
                false,
                &mut next_probe_at,
                &mut retry_probe_at,
            );
            drained_now_ms = Some(nav_ms);
        }

        if let Some((ev_ms, ev_root)) = drained.pending_focus_event
            && target.in_scope
            && target.root_hwnd == ev_root
        {
            let now = MonotonicTime::from_millis(ev_ms);
            let sched = guard.on_navigation_trigger(now, NavigationTrigger::FocusEvent);
            // Trailing 15ms coalesce: push `next_probe_at` to `ev_ms + 15ms` while preserving any
            // already-armed future 120ms Tab/Click retry!
            if matches!(sched, ProbeSchedule::Immediate) {
                next_probe_at = Some(ev_ms.saturating_add(FOCUS_EVENT_COALESCE_MS));
            } else {
                apply_schedule(sched, ev_ms, true, &mut next_probe_at, &mut retry_probe_at);
            }
            drained_now_ms = Some(ev_ms);
        }

        // Single generation-validated commit for all drained commands: if a newer hook or focus
        // event arrived after `drain_mailbox()`, skip publication and loop immediately.
        if let Some(pub_ms) = drained_now_ms {
            if let Some(now_pw) = shared.core.commit_drained_if_current(
                drained_epoch,
                &guard,
                MonotonicTime::from_millis(pub_ms),
                target.focus_pid,
            ) {
                let active = now_pw || shared.live_classic_pw.load(Ordering::Acquire);
                shared.publish_reported_password(active);
            } else {
                continue;
            }
        }

        let Some(deadline) = next_probe_at else {
            continue;
        };
        let now_ms = unsafe { GetTickCount64() };
        if now_ms < deadline || !target.in_scope || target.root_hwnd == 0 {
            continue;
        }

        // Snapshot epoch BEFORE entering cross-process UIA RPC.
        let probe_epoch = shared.core.probe_epoch();
        let probe_gen = guard.generation();
        next_probe_at = None;

        let (outcome, elapsed_ms) = probe.probe_focused(
            target.root_hwnd as usize as HWND,
            target.fg_pid,
            target.focus_hwnd as usize as HWND,
            target.focus_pid,
        );

        // Quick unsynchronized bail-out if already superseded mid-RPC.
        if shared.core.is_shutdown() || shared.core.probe_epoch() != probe_epoch {
            continue;
        }

        // Synchronized generation-validated commit: verifies epoch & mailbox emptiness BEFORE
        // mutating `guard` (verdict, latches, sticky state, PID backoff) or shared decisions.
        let done_ms = unsafe { GetTickCount64() };
        let done_now = MonotonicTime::from_millis(done_ms);
        let Some((effect, now_pw)) = shared.core.commit_probe_result_if_current(
            probe_epoch,
            &mut guard,
            done_now,
            probe_gen,
            target.root_hwnd,
            target.focus_hwnd,
            target.focus_pid,
            outcome,
            elapsed_ms,
        ) else {
            continue;
        };

        match effect {
            ProbeResultEffect::Settled => {
                retry_probe_at = None;
            }
            ProbeResultEffect::KeepScheduledRetry => {
                next_probe_at = retry_probe_at.take();
            }
            ProbeResultEffect::ScheduleRetryAfter(delay_ms) => {
                next_probe_at = Some(done_ms.saturating_add(delay_ms));
                retry_probe_at = None;
            }
        }

        let active = now_pw || shared.live_classic_pw.load(Ordering::Acquire);
        shared.publish_reported_password(active);
    }

    let stats = guard.stats();
    let avg_ms = stats
        .total_probe_ms
        .checked_div(stats.probes_completed)
        .unwrap_or(0);
    log_hook(format!(
        "Windows UIA password monitor stopped (probes={}, pw={}, ord={}, timeouts={}, stale={}, avg_ms={}, max_ms={}).",
        stats.probes_completed,
        stats.password_hits,
        stats.ordinary_hits,
        stats.timeouts,
        stats.stale_dropped,
        avg_ms,
        stats.max_probe_ms
    ));
}

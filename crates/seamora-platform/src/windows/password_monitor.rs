//! Asynchronous Windows UIA password-field monitor for `WH_KEYBOARD_LL`.
//!
//! Architecture (Committee consensus + adversarial concurrency audit):
//! - Lazily spawns two lightweight threads ONLY when UIA detection is enabled and an eligible
//!   target window appears (zero background threads for `PasswordDetectionMode::Basic` or
//!   classic-only usage):
//!   1. **WinEvent Focus Listener thread**: subscribes to `EVENT_OBJECT_FOCUS` only, filters in
//!      O(1) by `GetAncestor(hwnd, GA_ROOT) == active_root_hwnd` (covering multi-PID WebView2 and
//!      UWP child windows without noisy desktop-wide probing), and posts trailing-coalesced focus
//!      timestamps into a lossless mailbox.
//!   2. **MTA UIA Worker thread**: owns [`WindowsPasswordProbe`] + [`PasswordGuardState`],
//!      drains the latest state from the lossless mailbox (never losing `TargetSwitch` or
//!      `SessionResume` on burst overflow), probes with 200 ms timeouts, guards post-probe
//!      publication against stale epochs / `shutdown`, and publishes lock-free verdicts into
//!      [`AtomicPasswordDecision`] for `WH_KEYBOARD_LL`.
//! - `WH_KEYBOARD_LL` NEVER calls COM/UIA synchronously and NEVER waits on UIA probes or thread
//!   joins.

use std::cell::RefCell;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use seamora_host_policy::MonotonicTime;
use seamora_host_policy::password_guard::{
    AtomicPasswordDecision, FieldPasswordClass, KeyboardPasswordDecision, NavigationTrigger,
    PasswordGuardState, ProbeResultEffect, ProbeSchedule, STICKY_PASSWORD_MS,
    TRANSITION_PASS_THROUGH_MS,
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

#[derive(Debug, Default)]
struct MonitorMailbox {
    pending_session_resume: bool,
    pending_target: Option<TargetSnapshotCmd>,
    pending_nav: Option<(u64, NavigationTrigger)>,
    pending_focus_event: Option<(u64, u64)>, // (now_ms, root_hwnd)
}

#[derive(Debug, Clone, Copy)]
struct TargetSnapshotCmd {
    now_ms: u64,
    root_hwnd: u64,
    focus_hwnd: u64,
    fg_pid: u32,
    focus_pid: u32,
    in_scope: bool,
}

struct MonitorShared {
    decision: AtomicPasswordDecision,
    target_epoch: AtomicU64,
    shutdown: AtomicBool,
    active_root_hwnd: AtomicUsize,
    active_in_scope: AtomicBool,
    backed_off_pid: AtomicU32,
    backed_off_until_ms: AtomicU64,
    uia_confirmed: AtomicBool,
    live_classic_pw: AtomicBool,
    reported_password: AtomicBool,
    listener_tid: AtomicU32,
    /// Strictly a tiny POD mailbox — NEVER held across UIA/COM calls or sleeps.
    mailbox: Mutex<MonitorMailbox>,
    wake_tx: mpsc::SyncSender<()>,
    sink: HookEventSink,
}

impl MonitorShared {
    fn wake(&self) {
        let _ = self.wake_tx.try_send(());
    }

    fn is_pid_backed_off_now(&self, pid: u32, now_ms: u64) -> bool {
        pid != 0
            && self.backed_off_pid.load(Ordering::Acquire) == pid
            && now_ms < self.backed_off_until_ms.load(Ordering::Acquire)
    }

    fn publish_backoff(&self, pid: u32, until: Option<MonotonicTime>) {
        if let Some(deadline) = until {
            self.backed_off_until_ms
                .store(deadline.as_millis(), Ordering::Release);
            self.backed_off_pid.store(pid, Ordering::Release);
        } else if self.backed_off_pid.load(Ordering::Acquire) == pid {
            self.backed_off_pid.store(0, Ordering::Release);
            self.backed_off_until_ms.store(0, Ordering::Release);
        }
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
            .decision
            .load_decision(MonotonicTime::from_millis(now_ms), root_hwnd, focus_hwnd)
    }

    /// Synchronize tray/UI `HookEvent::PasswordFieldChanged` combining live Tier 0 `ES_PASSWORD`
    /// and asynchronous UIA confirmation without duplicate events across threads.
    pub fn sync_password_ui_state(&mut self, live_classic_password: bool) {
        if let Some(shared) = &self.shared {
            shared
                .live_classic_pw
                .store(live_classic_password, Ordering::Release);
            let active = live_classic_password
                || (self.cur_in_scope && shared.uia_confirmed.load(Ordering::Acquire));
            shared.publish_reported_password(active);
            self.last_local_reported = active;
        } else if live_classic_password != self.last_local_reported {
            self.last_local_reported = live_classic_password;
            (self.sink)(HookEvent::PasswordFieldChanged(live_classic_password));
        }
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
                shared.target_epoch.fetch_add(1, Ordering::AcqRel);
                shared.decision.store_allow();
                shared.uia_confirmed.store(false, Ordering::Release);
                shared.active_root_hwnd.store(0, Ordering::Release);
                shared.active_in_scope.store(false, Ordering::Release);
                if let Ok(mut mb) = shared.mailbox.lock() {
                    mb.pending_target = Some(TargetSnapshotCmd {
                        now_ms,
                        root_hwnd,
                        focus_hwnd,
                        fg_pid,
                        focus_pid,
                        in_scope: false,
                    });
                    mb.pending_nav = None;
                    mb.pending_focus_event = None;
                }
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

        shared.target_epoch.fetch_add(1, Ordering::AcqRel);
        shared.uia_confirmed.store(false, Ordering::Release);
        if !shared.is_pid_backed_off_now(focus_pid, now_ms) {
            shared.decision.store_transition(
                root_hwnd,
                focus_hwnd,
                MonotonicTime::from_millis(now_ms.saturating_add(TRANSITION_PASS_THROUGH_MS)),
            );
        } else {
            shared.decision.store_allow();
        }
        shared
            .active_root_hwnd
            .store(root_hwnd as usize, Ordering::Release);
        shared.active_in_scope.store(true, Ordering::Release);

        if let Ok(mut mb) = shared.mailbox.lock() {
            mb.pending_target = Some(TargetSnapshotCmd {
                now_ms,
                root_hwnd,
                focus_hwnd,
                fg_pid,
                focus_pid,
                in_scope: true,
            });
            mb.pending_nav = None;
            mb.pending_focus_event = None;
        }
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
        if shared.is_pid_backed_off_now(self.cur_pid, now_ms) {
            return;
        }

        // Immediately reflect sticky Password or bounded <= 35ms pass-through lock-free before
        // the worker wakes up (never arm transition bypass on Enter).
        if matches!(trigger, NavigationTrigger::Tab | NavigationTrigger::Click) {
            let cur = shared.decision.load_decision(
                MonotonicTime::from_millis(now_ms),
                self.cur_root_hwnd,
                self.cur_focus_hwnd,
            );
            if cur.is_confirmed_password() {
                shared.decision.store_sticky(
                    self.cur_root_hwnd,
                    self.cur_focus_hwnd,
                    MonotonicTime::from_millis(now_ms.saturating_add(STICKY_PASSWORD_MS)),
                );
            } else if matches!(
                cur,
                KeyboardPasswordDecision::Allow | KeyboardPasswordDecision::TransitionBypass
            ) {
                shared.decision.store_transition(
                    self.cur_root_hwnd,
                    self.cur_focus_hwnd,
                    MonotonicTime::from_millis(now_ms.saturating_add(TRANSITION_PASS_THROUGH_MS)),
                );
            }
        }

        if let Ok(mut mb) = shared.mailbox.lock() {
            mb.pending_nav = Some((now_ms, trigger));
        }
        shared.wake();
    }

    /// Clear transient verdicts and PID backoffs after session unlock, wake, or hook reinstall.
    pub fn on_session_resume(&mut self) {
        self.cur_in_scope = false;
        self.cur_root_hwnd = 0;
        self.cur_focus_hwnd = 0;
        if let Some(shared) = &self.shared {
            shared.target_epoch.fetch_add(1, Ordering::AcqRel);
            shared.decision.store_allow();
            shared.backed_off_pid.store(0, Ordering::Release);
            shared.backed_off_until_ms.store(0, Ordering::Release);
            shared.uia_confirmed.store(false, Ordering::Release);
            shared.active_root_hwnd.store(0, Ordering::Release);
            shared.active_in_scope.store(false, Ordering::Release);
            if let Ok(mut mb) = shared.mailbox.lock() {
                mb.pending_session_resume = true;
                mb.pending_target = None;
                mb.pending_nav = None;
                mb.pending_focus_event = None;
            }
            shared.wake();
        }
        self.sync_password_ui_state(false);
    }

    /// Stop background threads cleanly without blocking `WH_KEYBOARD_LL` on thread joins.
    pub fn shutdown(&mut self) {
        self.cur_in_scope = false;
        self.cur_root_hwnd = 0;
        self.cur_focus_hwnd = 0;
        if let Some(shared) = self.shared.take() {
            shared.shutdown.store(true, Ordering::SeqCst);
            shared.target_epoch.fetch_add(1, Ordering::SeqCst);
            shared.decision.store_allow();
            shared.backed_off_pid.store(0, Ordering::Release);
            shared.backed_off_until_ms.store(0, Ordering::Release);
            shared.uia_confirmed.store(false, Ordering::Release);
            shared.active_in_scope.store(false, Ordering::Release);
            shared.active_root_hwnd.store(0, Ordering::Release);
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
            decision: AtomicPasswordDecision::new(),
            target_epoch: AtomicU64::new(1),
            shutdown: AtomicBool::new(false),
            active_root_hwnd: AtomicUsize::new(0),
            active_in_scope: AtomicBool::new(false),
            backed_off_pid: AtomicU32::new(0),
            backed_off_until_ms: AtomicU64::new(0),
            uia_confirmed: AtomicBool::new(false),
            live_classic_pw: AtomicBool::new(self.last_local_reported),
            reported_password: AtomicBool::new(self.last_local_reported),
            listener_tid: AtomicU32::new(0),
            mailbox: Mutex::new(MonitorMailbox::default()),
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

    if shared.shutdown.load(Ordering::SeqCst) {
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
        while !shared.shutdown.load(Ordering::Acquire)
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
            if shared.shutdown.load(Ordering::Acquire)
                || !shared.active_in_scope.load(Ordering::Acquire)
            {
                return;
            }
            let active_root = shared.active_root_hwnd.load(Ordering::Acquire);
            if active_root == 0 {
                return;
            }
            let anc = unsafe { GetAncestor(hwnd, GA_ROOT) };
            let root = if anc.is_null() { hwnd } else { anc };
            if root as usize != active_root {
                return;
            }
            // Trailing coalescing: always retain the newest focus timestamp in the lossless
            // mailbox rather than dropping trailing events within 15 ms.
            let now_ms = unsafe { GetTickCount64() };
            if let Ok(mut mb) = shared.mailbox.lock() {
                mb.pending_focus_event = Some((now_ms, root as usize as u64));
            }
            shared.wake();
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
        if shared.shutdown.load(Ordering::Acquire) {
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

        if shared.shutdown.load(Ordering::Acquire) {
            break;
        }

        // Drain the lossless mailbox in one tiny lock scope (never held across UIA).
        let drained = {
            let Ok(mut mb) = shared.mailbox.lock() else {
                break;
            };
            std::mem::take(&mut *mb)
        };

        if drained.pending_session_resume {
            let now_ms = unsafe { GetTickCount64() };
            guard.on_session_resume();
            target.in_scope = false;
            target.root_hwnd = 0;
            target.focus_hwnd = 0;
            next_probe_at = None;
            retry_probe_at = None;
            guard.publish_into(MonotonicTime::from_millis(now_ms), &shared.decision);
            shared.uia_confirmed.store(false, Ordering::Release);
            let active = shared.live_classic_pw.load(Ordering::Acquire);
            shared.publish_reported_password(active);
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
            guard.publish_into(now, &shared.decision);
            shared.publish_backoff(tcmd.focus_pid, guard.pid_backoff_until(tcmd.focus_pid, now));
            shared.uia_confirmed.store(false, Ordering::Release);
            let active = shared.live_classic_pw.load(Ordering::Acquire);
            shared.publish_reported_password(active);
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
            guard.publish_into(now, &shared.decision);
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
            guard.publish_into(now, &shared.decision);
        }

        let Some(deadline) = next_probe_at else {
            continue;
        };
        let now_ms = unsafe { GetTickCount64() };
        if now_ms < deadline || !target.in_scope || target.root_hwnd == 0 {
            continue;
        }

        // Snapshot target epoch BEFORE entering cross-process UIA RPC.
        let probe_epoch = shared.target_epoch.load(Ordering::Acquire);
        let probe_gen = guard.generation();
        next_probe_at = None;

        let (outcome, elapsed_ms) = probe.probe_focused(
            target.root_hwnd as usize as HWND,
            target.fg_pid,
            target.focus_hwnd as usize as HWND,
            target.focus_pid,
        );

        // Discard stale results if shutdown or a target switch occurred mid-RPC.
        if shared.shutdown.load(Ordering::Acquire)
            || shared.target_epoch.load(Ordering::Acquire) != probe_epoch
        {
            continue;
        }

        let done_ms = unsafe { GetTickCount64() };
        let done_now = MonotonicTime::from_millis(done_ms);
        let effect = guard.on_probe_result(
            done_now,
            probe_gen,
            target.root_hwnd,
            target.focus_hwnd,
            target.focus_pid,
            outcome,
            elapsed_ms,
        );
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

        // Re-check epoch/shutdown immediately before publishing shared state and UI events.
        if shared.shutdown.load(Ordering::Acquire)
            || shared.target_epoch.load(Ordering::Acquire) != probe_epoch
        {
            continue;
        }

        guard.publish_into(done_now, &shared.decision);
        shared.publish_backoff(
            target.focus_pid,
            guard.pid_backoff_until(target.focus_pid, done_now),
        );
        let now_pw = guard.verdict() == FieldPasswordClass::Password;
        shared.uia_confirmed.store(now_pw, Ordering::Release);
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

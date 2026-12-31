//! Pure safe Rust keyboard password-field detection state machine and lock-free publication.
//!
//! Unlike Voice Typing (which fails closed when `is_password_field == None`), the keyboard typing
//! engine MUST fail open on `Unknown` controls (games, FoxPro, custom widgets, hung providers) so
//! normal Vietnamese typing is never broken, while pausing composition cleanly for confirmed
//! password fields, eye-toggle-latched password elements, sticky same-HWND password transitions,
//! and a short bounded pass-through window (<= 35 ms) after Tab/Click/Focus transitions in
//! UIA-eligible targets.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use crate::MonotonicTime;

/// Short bounded pass-through window after Tab, Click, or FocusEvent in an eligible UIA target.
pub const TRANSITION_PASS_THROUGH_MS: u64 = 35;

/// Sticky Password retention cap while reconciling a Click/Tab inside the same HWND.
pub const STICKY_PASSWORD_MS: u64 = 1_000;

/// Initial post-Tab/Click probe delay (avoids reading the old field before focus moves).
pub const NAV_FIRST_PROBE_MS: u64 = 25;

/// Follow-up post-Tab/Click/Enter probe delay (catches slower web/framework focus transitions).
pub const NAV_RETRY_PROBE_MS: u64 = 120;

/// Window during which an early `Ordinary` result with the exact same `element_token` as before a
/// Tab/Click navigation is rejected as the old-field trap.
pub const OLD_FIELD_GUARD_MS: u64 = 100;

/// Cold-browser retry delays when UIA initially returns a coarse container (`Document`/`Window`).
pub const COLD_CONTAINER_RETRIES_MS: [u64; 3] = [50, 150, 400];

/// Hard upper bound for transient raw pass-through while awaiting the first timeout's 120 ms retry.
pub const TIMEOUT_RETRY_BYPASS_MS: u64 = 220;

/// Bounded retry delays when UIA transiently reports `Unavailable` (separate from timeout backoff).
pub const UNAVAILABLE_RETRIES_MS: [u64; 1] = [NAV_RETRY_PROBE_MS];

/// Number of consecutive probe timeouts for one PID before backing off.
pub const PID_BACKOFF_THRESHOLD: u8 = 2;

/// Cooldown duration after a PID hits `PID_BACKOFF_THRESHOLD` consecutive timeouts.
pub const PID_BACKOFF_MS: u64 = 30_000;

/// Maximum number of hashed password `RuntimeId` tokens retained in memory for eye-toggle latching.
pub const LATCH_MAX_ENTRIES: usize = 16;

/// Target tier classification for Windows UIA password probing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PasswordTargetTier {
    /// Never query UIA (classic edits handled live via Tier 0, terminals, RDP, FoxPro, code editors).
    Skip,
    /// Tier 1: native UIA desktop apps (WPF, WinUI, UWP, Qt, etc.).
    NativeUia,
    /// Tier 2: web browsers, WebView2 hosts, and Electron login apps (excluding code editors).
    WebUia,
}

/// Classify a Windows target BEFORE touching UIA so excluded apps, code editors, terminals,
/// remote desktops, FoxPro, and classic Win32 edits never trigger unnecessary UIA overhead.
pub fn classify_windows_password_tier(
    exe_name: Option<&str>,
    focus_class: &str,
    root_class: &str,
    is_password_capable_classic_edit: bool,
) -> PasswordTargetTier {
    if is_password_capable_classic_edit {
        return PasswordTargetTier::Skip;
    }

    let exe = exe_name
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let f_cls = focus_class.trim().to_ascii_lowercase();
    let r_cls = root_class.trim().to_ascii_lowercase();

    // Terminals and consoles: no usable UIA password signal on Windows.
    if matches!(
        f_cls.as_str(),
        "consolewindowclass" | "cascadia_hosting_window_class"
    ) || matches!(
        r_cls.as_str(),
        "consolewindowclass" | "cascadia_hosting_window_class"
    ) || matches!(
        exe.as_str(),
        "cmd.exe"
            | "conhost.exe"
            | "powershell.exe"
            | "pwsh.exe"
            | "windowsterminal.exe"
            | "mintty.exe"
            | "putty.exe"
            | "alacritty.exe"
            | "kitty.exe"
    ) || exe.starts_with("wezterm")
    {
        return PasswordTargetTier::Skip;
    }

    // Remote desktop / VNC / Citrix clients: remote password fields are invisible locally.
    if matches!(
        exe.as_str(),
        "mstsc.exe" | "msrdc.exe" | "wfica32.exe" | "cdviewer.exe"
    ) || exe.starts_with("vncviewer")
        || exe.starts_with("teamviewer")
        || exe.starts_with("anydesk")
        || exe.starts_with("rustdesk")
    {
        return PasswordTargetTier::Skip;
    }

    // Visual FoxPro canvas windows have no UIA password support; skip UIA cleanly.
    if (exe.starts_with("vfp") && exe.ends_with(".exe"))
        || is_vfp_window_class(&f_cls)
        || is_vfp_window_class(&r_cls)
    {
        return PasswordTargetTier::Skip;
    }

    // Code editors & IDEs (including Electron-based VS Code / Cursor / Windsurf):
    // skip UIA so Chromium accessibility never activates screen-reader mode in editors.
    if matches!(
        exe.as_str(),
        "code.exe"
            | "code - insiders.exe"
            | "cursor.exe"
            | "windsurf.exe"
            | "vscodium.exe"
            | "zed.exe"
            | "antigravity.exe"
            | "sublime_text.exe"
            | "devenv.exe"
            | "idea64.exe"
            | "clion64.exe"
            | "goland64.exe"
            | "pycharm64.exe"
            | "webstorm64.exe"
            | "rustrover64.exe"
            | "rider64.exe"
            | "phpstorm64.exe"
            | "datagrip64.exe"
            | "studio64.exe"
    ) {
        return PasswordTargetTier::Skip;
    }

    // Tier 2: web browsers, Gecko, WebView2, and Electron/Chromium-hosted apps.
    // Checking window classes catches embedded WebView2/CEF/Electron inside WPF/WinForms/Qt too.
    let is_web_exe = matches!(
        exe.as_str(),
        "chrome.exe"
            | "msedge.exe"
            | "msedgewebview2.exe"
            | "brave.exe"
            | "firefox.exe"
            | "browser.exe"
            | "opera.exe"
            | "vivaldi.exe"
            | "arc.exe"
            | "thorium.exe"
            | "waterfox.exe"
            | "librewolf.exe"
            | "floorp.exe"
            | "zen.exe"
    );
    let is_web_class = f_cls.starts_with("chrome_widgetwin_")
        || r_cls.starts_with("chrome_widgetwin_")
        || f_cls == "chrome_renderwidgethosthwnd"
        || r_cls == "chrome_renderwidgethosthwnd"
        || f_cls == "mozillawindowclass"
        || r_cls == "mozillawindowclass"
        || f_cls == "internet explorer_server";

    if is_web_exe || is_web_class {
        return PasswordTargetTier::WebUia;
    }

    PasswordTargetTier::NativeUia
}

fn is_vfp_window_class(lower_cls: &str) -> bool {
    let bytes = lower_cls.as_bytes();
    bytes.len() >= 4
        && bytes[0] == b'v'
        && bytes[1] == b'f'
        && bytes[2] == b'p'
        && bytes[3].is_ascii_digit()
}

/// Three-valued classification of the currently focused input control.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FieldPasswordClass {
    #[default]
    Unknown,
    Ordinary,
    Password,
}

/// User or OS focus-transition trigger observed by the keyboard/mouse/WinEvent layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NavigationTrigger {
    Tab,
    Click,
    FocusEvent,
    Enter,
}

/// Probe schedule requested by [`PasswordGuardState`] for the asynchronous UIA worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeSchedule {
    None,
    Immediate,
    Delayed {
        first_ms: u64,
        retry_ms: Option<u64>,
    },
}

/// Outcome returned by the asynchronous UIA worker for a single probe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasswordProbeOutcome {
    Observed {
        is_password: bool,
        is_coarse_container: bool,
        element_token: Option<u64>,
    },
    TimedOut,
    Unavailable,
}

/// Live keyboard decision consumed lock-free by `WH_KEYBOARD_LL`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyboardPasswordDecision {
    Allow,
    TransitionBypass,
    StickyPassword,
    ConfirmedPassword,
}

impl KeyboardPasswordDecision {
    pub const fn should_bypass(self) -> bool {
        !matches!(self, Self::Allow)
    }

    pub const fn is_confirmed_password(self) -> bool {
        matches!(self, Self::ConfirmedPassword)
    }
}

/// Aggregate, zero-PII diagnostic counters (never stores text, names, or element IDs).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PasswordProbeStats {
    pub probes_completed: u64,
    pub password_hits: u64,
    pub ordinary_hits: u64,
    pub timeouts: u64,
    pub stale_dropped: u64,
    pub total_probe_ms: u64,
    pub max_probe_ms: u64,
}

#[derive(Debug, Clone, Copy, Default)]
struct PidBackoff {
    consecutive_timeouts: u8,
    cooldown_until: Option<MonotonicTime>,
}

/// Follow-up action returned by [`PasswordGuardState::on_probe_result`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeResultEffect {
    /// Classification settled (new element observed or hard stop); cancel any pending follow-up retry.
    Settled,
    /// Classification not yet settled (e.g., old-field trap hit); keep any scheduled follow-up retry.
    KeepScheduledRetry,
    /// Cold coarse container observed; schedule a bounded retry after `delay_ms`.
    ScheduleRetryAfter(u64),
}

/// Pure safe Rust state machine tracking asynchronous password-field verdicts, epochs, sticky
/// Password protection, eye-toggle `RuntimeId` latching, old-field Tab guards, and PID backoff.
#[derive(Debug, Default)]
pub struct PasswordGuardState {
    generation: u64,
    root_hwnd: u64,
    focus_hwnd: u64,
    pid: u32,
    in_scope: bool,
    verdict: FieldPasswordClass,
    current_token: Option<u64>,
    pre_nav_token: Option<u64>,
    old_field_guard_until: Option<MonotonicTime>,
    transition_bypass_until: Option<MonotonicTime>,
    sticky_password_until: Option<MonotonicTime>,
    allow_transient_bypass: bool,
    cold_retry_count: u8,
    timeout_retry_count: u8,
    unavailable_retry_count: u8,
    /// Bounded FIFO set of hashed `RuntimeId` tokens confirmed as password fields (for eye-toggle latch).
    latched_tokens: VecDeque<u64>,
    pid_backoffs: HashMap<u32, PidBackoff>,
    stats: PasswordProbeStats,
}

impl PasswordGuardState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn verdict(&self) -> FieldPasswordClass {
        self.verdict
    }

    pub fn stats(&self) -> PasswordProbeStats {
        self.stats
    }

    pub fn is_pid_backed_off(&self, pid: u32, now: MonotonicTime) -> bool {
        self.pid_backoffs
            .get(&pid)
            .and_then(|b| b.cooldown_until)
            .is_some_and(|until| now < until)
    }

    /// Hard invalidation on foreground window, focus HWND, PID, or scope change.
    pub fn on_target_switch(
        &mut self,
        now: MonotonicTime,
        root_hwnd: u64,
        focus_hwnd: u64,
        pid: u32,
        in_scope: bool,
    ) -> ProbeSchedule {
        self.generation = self.generation.wrapping_add(1);
        self.root_hwnd = root_hwnd;
        self.focus_hwnd = focus_hwnd;
        self.pid = pid;
        self.in_scope = in_scope;
        self.verdict = FieldPasswordClass::Unknown;
        self.current_token = None;
        self.pre_nav_token = None;
        self.old_field_guard_until = None;
        self.sticky_password_until = None;
        self.cold_retry_count = 0;
        self.timeout_retry_count = 0;
        self.unavailable_retry_count = 0;

        if !in_scope || root_hwnd == 0 || self.is_pid_backed_off(pid, now) {
            self.allow_transient_bypass = false;
            self.transition_bypass_until = None;
            return ProbeSchedule::None;
        }
        self.allow_transient_bypass = true;
        self.transition_bypass_until = Some(MonotonicTime(
            now.as_millis().saturating_add(TRANSITION_PASS_THROUGH_MS),
        ));
        ProbeSchedule::Immediate
    }

    /// Soft focus-navigation trigger within the current HWND (Tab, Click, FocusEvent, or Enter).
    pub fn on_navigation_trigger(
        &mut self,
        now: MonotonicTime,
        trigger: NavigationTrigger,
    ) -> ProbeSchedule {
        if !self.in_scope || self.root_hwnd == 0 {
            return ProbeSchedule::None;
        }
        if self.is_pid_backed_off(self.pid, now) {
            // Fail open on backed-off PIDs rather than staying stuck in ConfirmedPassword.
            self.verdict = FieldPasswordClass::Unknown;
            self.allow_transient_bypass = false;
            self.transition_bypass_until = None;
            return ProbeSchedule::None;
        }

        self.generation = self.generation.wrapping_add(1);
        self.cold_retry_count = 0;
        self.timeout_retry_count = 0;
        self.unavailable_retry_count = 0;

        match trigger {
            NavigationTrigger::Enter => {
                // Committee consensus: never arm transition pass-through on Enter (page navigation
                // takes >35ms); only schedule a background check at 120ms for autofocused forms.
                // Also unlatch the current element token so SPA form submissions that reuse the
                // same `<input>` DOM node (password -> text) don't stay falsely latched.
                self.allow_transient_bypass = false;
                if let Some(tok) = self.current_token {
                    self.unlatch_token(tok);
                }
                ProbeSchedule::Delayed {
                    first_ms: NAV_RETRY_PROBE_MS,
                    retry_ms: None,
                }
            }
            NavigationTrigger::Tab | NavigationTrigger::Click => {
                self.prune_expired_sticky(now);
                if self.verdict == FieldPasswordClass::Password {
                    self.sticky_password_until = Some(MonotonicTime(
                        now.as_millis().saturating_add(STICKY_PASSWORD_MS),
                    ));
                }
                self.verdict = FieldPasswordClass::Unknown;
                self.allow_transient_bypass = true;
                self.pre_nav_token = self.current_token;
                self.old_field_guard_until = Some(MonotonicTime(
                    now.as_millis().saturating_add(OLD_FIELD_GUARD_MS),
                ));
                self.transition_bypass_until = Some(MonotonicTime(
                    now.as_millis().saturating_add(TRANSITION_PASS_THROUGH_MS),
                ));
                ProbeSchedule::Delayed {
                    first_ms: NAV_FIRST_PROBE_MS,
                    retry_ms: Some(NAV_RETRY_PROBE_MS),
                }
            }
            NavigationTrigger::FocusEvent => {
                self.prune_expired_sticky(now);
                if self.verdict == FieldPasswordClass::Password {
                    self.sticky_password_until = Some(MonotonicTime(
                        now.as_millis().saturating_add(STICKY_PASSWORD_MS),
                    ));
                }
                self.verdict = FieldPasswordClass::Unknown;
                self.allow_transient_bypass = true;
                // Preserve any active Tab/Click old-field guard so an early container
                // EVENT_OBJECT_FOCUS cannot wipe the guard before the renderer moves DOM focus.
                if !self.old_field_guard_until.is_some_and(|until| now < until) {
                    self.pre_nav_token = self.current_token;
                    self.old_field_guard_until = Some(MonotonicTime(
                        now.as_millis().saturating_add(OLD_FIELD_GUARD_MS),
                    ));
                }
                self.transition_bypass_until = Some(MonotonicTime(
                    now.as_millis().saturating_add(TRANSITION_PASS_THROUGH_MS),
                ));
                ProbeSchedule::Immediate
            }
        }
    }

    /// Process an asynchronous probe result and return how the worker should handle any pending
    /// follow-up retry for the same generation.
    #[allow(clippy::too_many_arguments)]
    pub fn on_probe_result(
        &mut self,
        now: MonotonicTime,
        generation: u64,
        root_hwnd: u64,
        focus_hwnd: u64,
        pid: u32,
        outcome: PasswordProbeOutcome,
        elapsed_ms: u64,
    ) -> ProbeResultEffect {
        if generation != self.generation
            || root_hwnd != self.root_hwnd
            || focus_hwnd != self.focus_hwnd
            || !self.in_scope
        {
            self.stats.stale_dropped = self.stats.stale_dropped.saturating_add(1);
            return ProbeResultEffect::Settled;
        }

        self.stats.probes_completed = self.stats.probes_completed.saturating_add(1);
        self.stats.total_probe_ms = self.stats.total_probe_ms.saturating_add(elapsed_ms);
        self.stats.max_probe_ms = self.stats.max_probe_ms.max(elapsed_ms);

        let in_old_field_guard = self.old_field_guard_until.is_some_and(|until| now < until);

        match outcome {
            PasswordProbeOutcome::TimedOut => {
                self.stats.timeouts = self.stats.timeouts.saturating_add(1);
                let entry = self.pid_backoffs.entry(pid).or_default();
                entry.consecutive_timeouts = entry.consecutive_timeouts.saturating_add(1);
                let backed_off = entry.consecutive_timeouts >= PID_BACKOFF_THRESHOLD;
                if backed_off {
                    entry.cooldown_until = Some(MonotonicTime(
                        now.as_millis().saturating_add(PID_BACKOFF_MS),
                    ));
                }
                // Committee converged fail-open recovery: on the first timeout before PID backoff,
                // schedule one bounded retry (120 ms) and—when transition pass-through is allowed
                // (never after Enter)—hold raw pass-through under a short hard deadline so slow
                // first-probe cold browsers still protect passwords without locking ordinary typing.
                // On the second consecutive timeout, fail open immediately with the 30s PID backoff.
                self.verdict = FieldPasswordClass::Unknown;
                if !backed_off && self.timeout_retry_count == 0 {
                    self.timeout_retry_count = 1;
                    self.transition_bypass_until = if self.allow_transient_bypass {
                        Some(MonotonicTime(
                            now.as_millis().saturating_add(TIMEOUT_RETRY_BYPASS_MS),
                        ))
                    } else {
                        None
                    };
                    ProbeResultEffect::ScheduleRetryAfter(NAV_RETRY_PROBE_MS)
                } else {
                    self.transition_bypass_until = None;
                    ProbeResultEffect::Settled
                }
            }
            PasswordProbeOutcome::Unavailable => {
                // Keep PID timeout counter intact (alternating TimedOut/Unavailable must not reset
                // timeout backoff) and grant a separate bounded retry budget without extending
                // pass-through on unsupported apps that perpetually report Unavailable.
                self.verdict = FieldPasswordClass::Unknown;
                let idx = usize::from(self.unavailable_retry_count);
                if let Some(&delay_ms) = UNAVAILABLE_RETRIES_MS.get(idx) {
                    self.unavailable_retry_count = self.unavailable_retry_count.saturating_add(1);
                    if !self
                        .transition_bypass_until
                        .is_some_and(|until| now < until)
                    {
                        self.transition_bypass_until = None;
                    }
                    ProbeResultEffect::ScheduleRetryAfter(delay_ms)
                } else {
                    self.transition_bypass_until = None;
                    ProbeResultEffect::Settled
                }
            }
            PasswordProbeOutcome::Observed {
                is_password,
                is_coarse_container,
                element_token,
            } => {
                self.reset_pid_timeouts(pid);
                let same_as_pre_nav =
                    element_token.is_some() && element_token == self.pre_nav_token;

                if is_password {
                    self.stats.password_hits = self.stats.password_hits.saturating_add(1);
                    if let Some(tok) = element_token {
                        self.record_latched_token(tok);
                    }
                    self.verdict = FieldPasswordClass::Password;
                    self.current_token = element_token;
                    self.sticky_password_until = None;
                    self.transition_bypass_until = None;
                    if in_old_field_guard && same_as_pre_nav {
                        // Stay safely bypassed while still allowing the 120ms follow-up probe to
                        // catch a slow Tab-out from this password field.
                        return ProbeResultEffect::KeepScheduledRetry;
                    }
                    self.pre_nav_token = None;
                    self.old_field_guard_until = None;
                    return ProbeResultEffect::Settled;
                }

                // Eye-toggle latch: if this leaf element was previously confirmed as a password
                // field (even if focus briefly visited a focusable eye `<button>` or another window),
                // keep it protected while temporarily revealed.
                if !is_coarse_container
                    && let Some(tok) = element_token
                    && self.is_latched_token(tok)
                {
                    self.verdict = FieldPasswordClass::Password;
                    self.current_token = Some(tok);
                    self.sticky_password_until = None;
                    self.transition_bypass_until = None;
                    if in_old_field_guard && same_as_pre_nav {
                        return ProbeResultEffect::KeepScheduledRetry;
                    }
                    self.pre_nav_token = None;
                    self.old_field_guard_until = None;
                    return ProbeResultEffect::Settled;
                }

                // Cold browser / coarse container (`Document`/`Window`/`Pane`/`Group`) with
                // `is_password == false` must be treated as Unknown, never Ordinary, with bounded
                // retries while the accessibility tree warms up.
                if is_coarse_container {
                    self.verdict = FieldPasswordClass::Unknown;
                    if !self
                        .transition_bypass_until
                        .is_some_and(|until| now < until)
                    {
                        self.transition_bypass_until = None;
                    }
                    let idx = usize::from(self.cold_retry_count);
                    if let Some(&delay_ms) = COLD_CONTAINER_RETRIES_MS.get(idx) {
                        self.cold_retry_count = self.cold_retry_count.saturating_add(1);
                        return ProbeResultEffect::ScheduleRetryAfter(delay_ms);
                    }
                    return ProbeResultEffect::Settled;
                }

                // Old-field trap: right after Tab/Click, an early probe can still observe the
                // previous field before the app moves focus. Reject an unchanged `Ordinary` result
                // while inside the guard window and wait for the scheduled follow-up probe.
                if in_old_field_guard && same_as_pre_nav {
                    return ProbeResultEffect::KeepScheduledRetry;
                }

                self.stats.ordinary_hits = self.stats.ordinary_hits.saturating_add(1);
                self.verdict = FieldPasswordClass::Ordinary;
                self.current_token = element_token;
                self.pre_nav_token = None;
                self.old_field_guard_until = None;
                self.sticky_password_until = None;
                self.transition_bypass_until = None;
                ProbeResultEffect::Settled
            }
        }
    }

    /// Clear all transient state, PID backoffs, and password latches on unlock / wake / rehook.
    pub fn on_session_resume(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.root_hwnd = 0;
        self.focus_hwnd = 0;
        self.pid = 0;
        self.in_scope = false;
        self.verdict = FieldPasswordClass::Unknown;
        self.current_token = None;
        self.pre_nav_token = None;
        self.old_field_guard_until = None;
        self.transition_bypass_until = None;
        self.sticky_password_until = None;
        self.allow_transient_bypass = false;
        self.cold_retry_count = 0;
        self.timeout_retry_count = 0;
        self.unavailable_retry_count = 0;
        self.latched_tokens.clear();
        self.pid_backoffs.clear();
    }

    /// Compute the live keyboard decision at monotonic timestamp `now`.
    pub fn decision_at(&self, now: MonotonicTime) -> KeyboardPasswordDecision {
        if !self.in_scope {
            return KeyboardPasswordDecision::Allow;
        }
        if self.verdict == FieldPasswordClass::Password {
            return KeyboardPasswordDecision::ConfirmedPassword;
        }
        if self.sticky_password_until.is_some_and(|until| now < until) {
            return KeyboardPasswordDecision::StickyPassword;
        }
        if self
            .transition_bypass_until
            .is_some_and(|until| now < until)
        {
            return KeyboardPasswordDecision::TransitionBypass;
        }
        KeyboardPasswordDecision::Allow
    }

    /// Return the backoff deadline for `pid` if it is currently in timeout cooldown at `now`.
    pub fn pid_backoff_until(&self, pid: u32, now: MonotonicTime) -> Option<MonotonicTime> {
        self.pid_backoffs
            .get(&pid)
            .and_then(|b| b.cooldown_until)
            .filter(|&until| now < until)
    }

    /// Export the compact state at monotonic timestamp `now` for lock-free publication into
    /// [`AtomicPasswordDecision`]. Expired sticky/transition deadlines are pruned so they never
    /// shadow newer active transitions.
    pub fn publish_into(&self, now: MonotonicTime, atomic: &AtomicPasswordDecision) {
        if !self.in_scope || self.root_hwnd == 0 {
            atomic.store_allow();
            return;
        }
        if self.verdict == FieldPasswordClass::Password {
            atomic.store_confirmed(self.root_hwnd, self.focus_hwnd);
        } else if let Some(until) = self.sticky_password_until
            && now < until
        {
            atomic.store_sticky(self.root_hwnd, self.focus_hwnd, until);
        } else if let Some(until) = self.transition_bypass_until
            && now < until
        {
            atomic.store_transition(self.root_hwnd, self.focus_hwnd, until);
        } else {
            atomic.store_allow();
        }
    }

    fn prune_expired_sticky(&mut self, now: MonotonicTime) {
        if self.sticky_password_until.is_some_and(|until| until <= now) {
            self.sticky_password_until = None;
        }
    }

    fn unlatch_token(&mut self, token: u64) {
        self.latched_tokens.retain(|&t| t != token);
    }

    fn reset_pid_timeouts(&mut self, pid: u32) {
        if let Some(entry) = self.pid_backoffs.get_mut(&pid) {
            entry.consecutive_timeouts = 0;
            entry.cooldown_until = None;
        }
    }

    fn is_latched_token(&self, token: u64) -> bool {
        self.latched_tokens.contains(&token)
    }

    fn record_latched_token(&mut self, token: u64) {
        if self.latched_tokens.contains(&token) {
            return;
        }
        if self.latched_tokens.len() >= LATCH_MAX_ENTRIES {
            self.latched_tokens.pop_front();
        }
        self.latched_tokens.push_back(token);
    }
}

/// Lock-free single-word publication of the active password decision for low-level keyboard hooks.
///
/// Bit layout (64 bits):
/// - Bits `0..=1`: status (`0 = Allow`, `1 = ConfirmedPassword`, `2 = StickyPassword`, `3 = TransitionBypass`)
/// - Bits `2..=15`: 14-bit target tag derived from `(root_hwnd, focus_hwnd)` so stale verdicts from
///   a previous window are rejected instantaneously in a single atomic load
/// - Bits `16..=63`: 48-bit monotonic deadline in milliseconds (for statuses 2 and 3)
#[derive(Debug, Default)]
pub struct AtomicPasswordDecision {
    packed: AtomicU64,
}

const STATUS_ALLOW: u64 = 0;
const STATUS_CONFIRMED: u64 = 1;
const STATUS_STICKY: u64 = 2;
const STATUS_TRANSITION: u64 = 3;
const TAG_MASK: u64 = 0x3FFF;
const DEADLINE_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;

fn target_tag(root_hwnd: u64, focus_hwnd: u64) -> u64 {
    let mut x = root_hwnd.wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ focus_hwnd.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x & TAG_MASK
}

fn pack_decision(status: u64, root_hwnd: u64, focus_hwnd: u64, deadline_ms: u64) -> u64 {
    let tag = target_tag(root_hwnd, focus_hwnd);
    let clamped_deadline = deadline_ms.min(DEADLINE_MASK);
    (status & 0b11) | (tag << 2) | (clamped_deadline << 16)
}

impl AtomicPasswordDecision {
    pub const fn new() -> Self {
        Self {
            packed: AtomicU64::new(0),
        }
    }

    pub fn store_allow(&self) {
        self.packed.store(STATUS_ALLOW, Ordering::Release);
    }

    pub fn store_confirmed(&self, root_hwnd: u64, focus_hwnd: u64) {
        self.packed.store(
            pack_decision(STATUS_CONFIRMED, root_hwnd, focus_hwnd, 0),
            Ordering::Release,
        );
    }

    pub fn store_sticky(&self, root_hwnd: u64, focus_hwnd: u64, until: MonotonicTime) {
        self.packed.store(
            pack_decision(STATUS_STICKY, root_hwnd, focus_hwnd, until.as_millis()),
            Ordering::Release,
        );
    }

    pub fn store_transition(&self, root_hwnd: u64, focus_hwnd: u64, until: MonotonicTime) {
        self.packed.store(
            pack_decision(STATUS_TRANSITION, root_hwnd, focus_hwnd, until.as_millis()),
            Ordering::Release,
        );
    }

    /// Lock-free read suitable for `WH_KEYBOARD_LL` / `CGEventTap` callbacks.
    pub fn load_decision(
        &self,
        now: MonotonicTime,
        root_hwnd: u64,
        focus_hwnd: u64,
    ) -> KeyboardPasswordDecision {
        let raw = self.packed.load(Ordering::Acquire);
        let status = raw & 0b11;
        if status == STATUS_ALLOW || root_hwnd == 0 {
            return KeyboardPasswordDecision::Allow;
        }
        let stored_tag = (raw >> 2) & TAG_MASK;
        if stored_tag != target_tag(root_hwnd, focus_hwnd) {
            return KeyboardPasswordDecision::Allow;
        }
        match status {
            STATUS_CONFIRMED => KeyboardPasswordDecision::ConfirmedPassword,
            STATUS_STICKY => {
                let until = raw >> 16;
                if now.as_millis() < until {
                    KeyboardPasswordDecision::StickyPassword
                } else {
                    KeyboardPasswordDecision::Allow
                }
            }
            STATUS_TRANSITION => {
                let until = raw >> 16;
                if now.as_millis() < until {
                    KeyboardPasswordDecision::TransitionBypass
                } else {
                    KeyboardPasswordDecision::Allow
                }
            }
            _ => KeyboardPasswordDecision::Allow,
        }
    }
}

/// Target switch snapshot delivered from the keyboard hook thread into [`PasswordMonitorCore`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetSwitchCmd {
    pub now_ms: u64,
    pub root_hwnd: u64,
    pub focus_hwnd: u64,
    pub fg_pid: u32,
    pub focus_pid: u32,
    pub in_scope: bool,
}

/// Lossless POD mailbox connecting the hook/listener threads to the asynchronous UIA worker.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PasswordMonitorMailbox {
    pub pending_session_resume: bool,
    pub pending_target: Option<TargetSwitchCmd>,
    pub pending_nav: Option<(u64, NavigationTrigger)>,
    pub pending_focus_event: Option<(u64, u64)>, // (now_ms, root_hwnd)
}

impl PasswordMonitorMailbox {
    pub const fn has_pending(&self) -> bool {
        self.pending_session_resume
            || self.pending_target.is_some()
            || self.pending_nav.is_some()
            || self.pending_focus_event.is_some()
    }
}

/// Pure safe Rust generation-synchronized coordinator shared between low-level keyboard hook,
/// WinEvent focus listener, and UIA worker threads.
///
/// All decision publications and RPC result commits are validated against `probe_epoch` and the
/// mailbox under a tiny, non-blocking `Mutex<PasswordMonitorMailbox>` (never held across UIA/COM
/// RPCs, sleeps, or external callbacks) so no obsolete command or in-flight probe can ever
/// overwrite a newer hook decision or mutate committed [`PasswordGuardState`].
pub struct PasswordMonitorCore {
    decision: AtomicPasswordDecision,
    probe_epoch: AtomicU64,
    shutdown: AtomicBool,
    active_root_hwnd: AtomicU64,
    active_focus_hwnd: AtomicU64,
    active_focus_pid: AtomicU32,
    active_in_scope: AtomicBool,
    backed_off_pid: AtomicU32,
    backed_off_until_ms: AtomicU64,
    uia_confirmed: AtomicBool,
    mailbox: Mutex<PasswordMonitorMailbox>,
}

impl Default for PasswordMonitorCore {
    fn default() -> Self {
        Self::new()
    }
}

impl PasswordMonitorCore {
    pub fn new() -> Self {
        Self {
            decision: AtomicPasswordDecision::new(),
            probe_epoch: AtomicU64::new(1),
            shutdown: AtomicBool::new(false),
            active_root_hwnd: AtomicU64::new(0),
            active_focus_hwnd: AtomicU64::new(0),
            active_focus_pid: AtomicU32::new(0),
            active_in_scope: AtomicBool::new(false),
            backed_off_pid: AtomicU32::new(0),
            backed_off_until_ms: AtomicU64::new(0),
            uia_confirmed: AtomicBool::new(false),
            mailbox: Mutex::new(PasswordMonitorMailbox::default()),
        }
    }

    pub fn load_decision(
        &self,
        now: MonotonicTime,
        root_hwnd: u64,
        focus_hwnd: u64,
    ) -> KeyboardPasswordDecision {
        self.decision.load_decision(now, root_hwnd, focus_hwnd)
    }

    pub fn probe_epoch(&self) -> u64 {
        self.probe_epoch.load(Ordering::Acquire)
    }

    pub fn is_shutdown(&self) -> bool {
        self.shutdown.load(Ordering::Acquire)
    }

    pub fn is_uia_confirmed(&self) -> bool {
        self.uia_confirmed.load(Ordering::Acquire)
    }

    pub fn is_pid_backed_off_now(&self, pid: u32, now_ms: u64) -> bool {
        pid != 0
            && self.backed_off_pid.load(Ordering::Acquire) == pid
            && now_ms < self.backed_off_until_ms.load(Ordering::Acquire)
    }

    fn publish_backoff_locked(&self, pid: u32, until: Option<MonotonicTime>) {
        if let Some(deadline) = until {
            self.backed_off_until_ms
                .store(deadline.as_millis(), Ordering::Release);
            self.backed_off_pid.store(pid, Ordering::Release);
        } else if self.backed_off_pid.load(Ordering::Acquire) == pid {
            self.backed_off_pid.store(0, Ordering::Release);
            self.backed_off_until_ms.store(0, Ordering::Release);
        }
    }

    pub fn post_target_switch(&self, cmd: TargetSwitchCmd) {
        if let Ok(mut mb) = self.mailbox.lock() {
            self.probe_epoch.fetch_add(1, Ordering::AcqRel);
            self.uia_confirmed.store(false, Ordering::Release);
            if !cmd.in_scope || cmd.root_hwnd == 0 {
                self.decision.store_allow();
                self.active_root_hwnd.store(0, Ordering::Release);
                self.active_focus_hwnd.store(0, Ordering::Release);
                self.active_focus_pid.store(0, Ordering::Release);
                self.active_in_scope.store(false, Ordering::Release);
            } else {
                if !self.is_pid_backed_off_now(cmd.focus_pid, cmd.now_ms) {
                    self.decision.store_transition(
                        cmd.root_hwnd,
                        cmd.focus_hwnd,
                        MonotonicTime::from_millis(
                            cmd.now_ms.saturating_add(TRANSITION_PASS_THROUGH_MS),
                        ),
                    );
                } else {
                    self.decision.store_allow();
                }
                self.active_root_hwnd
                    .store(cmd.root_hwnd, Ordering::Release);
                self.active_focus_hwnd
                    .store(cmd.focus_hwnd, Ordering::Release);
                self.active_focus_pid
                    .store(cmd.focus_pid, Ordering::Release);
                self.active_in_scope.store(true, Ordering::Release);
            }
            mb.pending_target = Some(cmd);
            mb.pending_nav = None;
            mb.pending_focus_event = None;
        }
    }

    pub fn post_navigation(
        &self,
        now_ms: u64,
        root_hwnd: u64,
        focus_hwnd: u64,
        trigger: NavigationTrigger,
    ) {
        if let Ok(mut mb) = self.mailbox.lock() {
            self.probe_epoch.fetch_add(1, Ordering::AcqRel);
            if matches!(trigger, NavigationTrigger::Tab | NavigationTrigger::Click) {
                let focus_pid = self.active_focus_pid.load(Ordering::Acquire);
                let cur = self.decision.load_decision(
                    MonotonicTime::from_millis(now_ms),
                    root_hwnd,
                    focus_hwnd,
                );
                if cur.is_confirmed_password() {
                    self.decision.store_sticky(
                        root_hwnd,
                        focus_hwnd,
                        MonotonicTime::from_millis(now_ms.saturating_add(STICKY_PASSWORD_MS)),
                    );
                } else if matches!(
                    cur,
                    KeyboardPasswordDecision::Allow | KeyboardPasswordDecision::TransitionBypass
                ) && !self.is_pid_backed_off_now(focus_pid, now_ms)
                {
                    self.decision.store_transition(
                        root_hwnd,
                        focus_hwnd,
                        MonotonicTime::from_millis(
                            now_ms.saturating_add(TRANSITION_PASS_THROUGH_MS),
                        ),
                    );
                }
            }
            mb.pending_nav = Some((now_ms, trigger));
        }
    }

    /// Record an `EVENT_OBJECT_FOCUS` inside the active foreground window tree.
    /// Advances `probe_epoch` AND synchronously publishes the bounded transition (or sticky)
    /// protection under the mailbox lock so immediate typing during an in-flight ordinary-field
    /// RPC is protected right away (respecting PID backoff and preserving Enter policy).
    pub fn post_focus_event(&self, now_ms: u64, root_hwnd: u64) -> bool {
        if self.shutdown.load(Ordering::Acquire) || !self.active_in_scope.load(Ordering::Acquire) {
            return false;
        }
        let Ok(mut mb) = self.mailbox.lock() else {
            return false;
        };
        if self.shutdown.load(Ordering::Acquire)
            || !self.active_in_scope.load(Ordering::Acquire)
            || self.active_root_hwnd.load(Ordering::Acquire) != root_hwnd
            || root_hwnd == 0
        {
            return false;
        }
        self.probe_epoch.fetch_add(1, Ordering::AcqRel);
        let focus_hwnd = self.active_focus_hwnd.load(Ordering::Acquire);
        let focus_pid = self.active_focus_pid.load(Ordering::Acquire);
        let cur =
            self.decision
                .load_decision(MonotonicTime::from_millis(now_ms), root_hwnd, focus_hwnd);
        if cur.is_confirmed_password() {
            self.decision.store_sticky(
                root_hwnd,
                focus_hwnd,
                MonotonicTime::from_millis(now_ms.saturating_add(STICKY_PASSWORD_MS)),
            );
        } else if matches!(
            cur,
            KeyboardPasswordDecision::Allow | KeyboardPasswordDecision::TransitionBypass
        ) && !self.is_pid_backed_off_now(focus_pid, now_ms)
        {
            self.decision.store_transition(
                root_hwnd,
                focus_hwnd,
                MonotonicTime::from_millis(now_ms.saturating_add(TRANSITION_PASS_THROUGH_MS)),
            );
        }
        mb.pending_focus_event = Some((now_ms, root_hwnd));
        true
    }

    pub fn post_session_resume(&self) {
        if let Ok(mut mb) = self.mailbox.lock() {
            self.probe_epoch.fetch_add(1, Ordering::AcqRel);
            self.decision.store_allow();
            self.backed_off_pid.store(0, Ordering::Release);
            self.backed_off_until_ms.store(0, Ordering::Release);
            self.uia_confirmed.store(false, Ordering::Release);
            self.active_root_hwnd.store(0, Ordering::Release);
            self.active_focus_hwnd.store(0, Ordering::Release);
            self.active_focus_pid.store(0, Ordering::Release);
            self.active_in_scope.store(false, Ordering::Release);
            mb.pending_session_resume = true;
            mb.pending_target = None;
            mb.pending_nav = None;
            mb.pending_focus_event = None;
        }
    }

    pub fn post_shutdown(&self) {
        if let Ok(mut mb) = self.mailbox.lock() {
            self.shutdown.store(true, Ordering::SeqCst);
            self.probe_epoch.fetch_add(1, Ordering::SeqCst);
            self.decision.store_allow();
            self.backed_off_pid.store(0, Ordering::Release);
            self.backed_off_until_ms.store(0, Ordering::Release);
            self.uia_confirmed.store(false, Ordering::Release);
            self.active_root_hwnd.store(0, Ordering::Release);
            self.active_focus_hwnd.store(0, Ordering::Release);
            self.active_focus_pid.store(0, Ordering::Release);
            self.active_in_scope.store(false, Ordering::Release);
            mb.pending_target = None;
            mb.pending_nav = None;
            mb.pending_focus_event = None;
        } else {
            self.shutdown.store(true, Ordering::SeqCst);
            self.probe_epoch.fetch_add(1, Ordering::SeqCst);
            self.decision.store_allow();
        }
    }

    /// Atomically snapshot `probe_epoch` and drain all pending mailbox commands.
    pub fn drain_mailbox(&self) -> Option<(u64, PasswordMonitorMailbox)> {
        let mut mb = self.mailbox.lock().ok()?;
        let epoch = self.probe_epoch.load(Ordering::Acquire);
        let drained = std::mem::take(&mut *mb);
        Some((epoch, drained))
    }

    /// Publish worker state derived from a mailbox drain ONLY if no newer hook or focus event
    /// arrived since `drained_epoch`. Returns `Some(uia_confirmed)` when committed.
    pub fn commit_drained_if_current(
        &self,
        drained_epoch: u64,
        guard: &PasswordGuardState,
        now: MonotonicTime,
        focus_pid: u32,
    ) -> Option<bool> {
        let mb = self.mailbox.lock().ok()?;
        if self.shutdown.load(Ordering::Acquire)
            || self.probe_epoch.load(Ordering::Acquire) != drained_epoch
            || mb.has_pending()
        {
            return None;
        }
        guard.publish_into(now, &self.decision);
        self.publish_backoff_locked(focus_pid, guard.pid_backoff_until(focus_pid, now));
        let now_pw = guard.verdict() == FieldPasswordClass::Password;
        self.uia_confirmed.store(now_pw, Ordering::Release);
        Some(now_pw)
    }

    /// Validate `probe_epoch` + mailbox emptiness BEFORE mutating `guard` or publishing shared
    /// decisions, ensuring a superseded UIA RPC never mutates PID backoff, latches, sticky state,
    /// or the lock-free keyboard decision.
    #[allow(clippy::too_many_arguments)]
    pub fn commit_probe_result_if_current(
        &self,
        probe_epoch: u64,
        guard: &mut PasswordGuardState,
        done_now: MonotonicTime,
        probe_gen: u64,
        root_hwnd: u64,
        focus_hwnd: u64,
        focus_pid: u32,
        outcome: PasswordProbeOutcome,
        elapsed_ms: u64,
    ) -> Option<(ProbeResultEffect, bool)> {
        let mb = self.mailbox.lock().ok()?;
        if self.shutdown.load(Ordering::Acquire)
            || self.probe_epoch.load(Ordering::Acquire) != probe_epoch
            || mb.has_pending()
        {
            return None;
        }
        let effect = guard.on_probe_result(
            done_now, probe_gen, root_hwnd, focus_hwnd, focus_pid, outcome, elapsed_ms,
        );
        guard.publish_into(done_now, &self.decision);
        self.publish_backoff_locked(focus_pid, guard.pid_backoff_until(focus_pid, done_now));
        let now_pw = guard.verdict() == FieldPasswordClass::Password;
        self.uia_confirmed.store(now_pw, Ordering::Release);
        Some((effect, now_pw))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(ms: u64) -> MonotonicTime {
        MonotonicTime::from_millis(ms)
    }

    #[test]
    fn windows_tier_classifier_separates_skip_native_and_web() {
        assert_eq!(
            classify_windows_password_tier(Some("notepad.exe"), "Edit", "Notepad", true),
            PasswordTargetTier::Skip
        );
        assert_eq!(
            classify_windows_password_tier(
                Some("WindowsTerminal.exe"),
                "CASCADIA_HOSTING_WINDOW_CLASS",
                "CASCADIA_HOSTING_WINDOW_CLASS",
                false
            ),
            PasswordTargetTier::Skip
        );
        assert_eq!(
            classify_windows_password_tier(
                Some("mstsc.exe"),
                "TscShellContainerClass",
                "TscShellContainerClass",
                false
            ),
            PasswordTargetTier::Skip
        );
        assert_eq!(
            classify_windows_password_tier(Some("vfp7.exe"), "VFP766000000", "VFP766000000", false),
            PasswordTargetTier::Skip
        );
        assert_eq!(
            classify_windows_password_tier(
                Some("capten.exe"),
                "VFP766000000",
                "VFP766000000",
                false
            ),
            PasswordTargetTier::Skip
        );
        // Electron code editors MUST be skipped to avoid VS Code screen-reader mode.
        assert_eq!(
            classify_windows_password_tier(
                Some("Code.exe"),
                "Chrome_WidgetWin_1",
                "Chrome_WidgetWin_1",
                false
            ),
            PasswordTargetTier::Skip
        );
        assert_eq!(
            classify_windows_password_tier(
                Some("Cursor.exe"),
                "Chrome_WidgetWin_1",
                "Chrome_WidgetWin_1",
                false
            ),
            PasswordTargetTier::Skip
        );
        // Browsers, Electron login apps, and WebView2-embedded controls -> WebUia (Tier 2).
        assert_eq!(
            classify_windows_password_tier(
                Some("chrome.exe"),
                "Chrome_WidgetWin_1",
                "Chrome_WidgetWin_1",
                false
            ),
            PasswordTargetTier::WebUia
        );
        assert_eq!(
            classify_windows_password_tier(
                Some("firefox.exe"),
                "MozillaWindowClass",
                "MozillaWindowClass",
                false
            ),
            PasswordTargetTier::WebUia
        );
        assert_eq!(
            classify_windows_password_tier(
                Some("Slack.exe"),
                "Chrome_WidgetWin_1",
                "Chrome_WidgetWin_1",
                false
            ),
            PasswordTargetTier::WebUia
        );
        assert_eq!(
            classify_windows_password_tier(
                Some("MyWpfApp.exe"),
                "Chrome_WidgetWin_0",
                "HwndWrapper[MyWpfApp]",
                false
            ),
            PasswordTargetTier::WebUia
        );
        // Pure native WPF / WinUI / Qt -> NativeUia (Tier 1).
        assert_eq!(
            classify_windows_password_tier(
                Some("MyWpfApp.exe"),
                "HwndWrapper[MyWpfApp]",
                "HwndWrapper[MyWpfApp]",
                false
            ),
            PasswordTargetTier::NativeUia
        );
    }

    #[test]
    fn old_field_trap_rejects_early_unchanged_ordinary_but_accepts_changed_or_password() {
        let mut st = PasswordGuardState::new();
        let atomic = AtomicPasswordDecision::new();

        // Start on username field (token 100) in Chrome.
        assert_eq!(
            st.on_target_switch(t(1000), 10, 20, 42, true),
            ProbeSchedule::Immediate
        );
        let gen1 = st.generation();
        assert_eq!(
            st.on_probe_result(
                t(1010),
                gen1,
                10,
                20,
                42,
                PasswordProbeOutcome::Observed {
                    is_password: false,
                    is_coarse_container: false,
                    element_token: Some(100),
                },
                10,
            ),
            ProbeResultEffect::Settled
        );
        assert_eq!(st.decision_at(t(1010)), KeyboardPasswordDecision::Allow);

        // User presses Tab -> schedules 25ms + 120ms probes and arms 35ms transition bypass.
        assert_eq!(
            st.on_navigation_trigger(t(2000), NavigationTrigger::Tab),
            ProbeSchedule::Delayed {
                first_ms: NAV_FIRST_PROBE_MS,
                retry_ms: Some(NAV_RETRY_PROBE_MS),
            }
        );
        let gen2 = st.generation();
        st.publish_into(t(2000), &atomic);
        assert_eq!(
            atomic.load_decision(t(2020), 10, 20),
            KeyboardPasswordDecision::TransitionBypass
        );
        // Transition bypass expires at 2035ms -> fail-open Allow.
        assert_eq!(
            atomic.load_decision(t(2035), 10, 20),
            KeyboardPasswordDecision::Allow
        );

        // Early FocusEvent from container right after Tab must NOT wipe the old-field guard!
        st.on_navigation_trigger(t(2003), NavigationTrigger::FocusEvent);
        let gen2b = st.generation();

        // Early probe at 2025ms still sees the OLD username field (token 100, Ordinary):
        // must be rejected as old-field trap and keep the scheduled 120ms follow-up retry.
        assert_eq!(
            st.on_probe_result(
                t(2025),
                gen2b,
                10,
                20,
                42,
                PasswordProbeOutcome::Observed {
                    is_password: false,
                    is_coarse_container: false,
                    element_token: Some(100),
                },
                5,
            ),
            ProbeResultEffect::KeepScheduledRetry
        );
        assert_eq!(
            st.decision_at(t(2030)),
            KeyboardPasswordDecision::TransitionBypass
        );

        // Stale result from superseded gen2 is dropped cleanly.
        assert_eq!(
            st.on_probe_result(
                t(2031),
                gen2,
                10,
                20,
                42,
                PasswordProbeOutcome::Observed {
                    is_password: false,
                    is_coarse_container: false,
                    element_token: Some(100),
                },
                5,
            ),
            ProbeResultEffect::Settled
        );

        // Follow-up probe observes the NEW password field (token 200, Password) -> confirmed immediately!
        st.on_probe_result(
            t(2040),
            gen2b,
            10,
            20,
            42,
            PasswordProbeOutcome::Observed {
                is_password: true,
                is_coarse_container: false,
                element_token: Some(200),
            },
            8,
        );
        st.publish_into(t(2040), &atomic);
        assert_eq!(
            atomic.load_decision(t(2040), 10, 20),
            KeyboardPasswordDecision::ConfirmedPassword
        );
        // Stale window check: different root/focus HWND sees Allow immediately.
        assert_eq!(
            atomic.load_decision(t(2040), 99, 20),
            KeyboardPasswordDecision::Allow
        );
    }

    #[test]
    fn eye_toggle_latches_same_element_and_releases_on_leaving_field() {
        let mut st = PasswordGuardState::new();
        st.on_target_switch(t(100), 10, 20, 42, true);
        let gen1 = st.generation();
        st.on_probe_result(
            t(110),
            gen1,
            10,
            20,
            42,
            PasswordProbeOutcome::Observed {
                is_password: true,
                is_coarse_container: false,
                element_token: Some(777),
            },
            5,
        );
        assert_eq!(
            st.decision_at(t(110)),
            KeyboardPasswordDecision::ConfirmedPassword
        );

        // User clicks eye toggle inside same HWND: sticky Password holds immediately!
        st.on_navigation_trigger(t(500), NavigationTrigger::Click);
        let gen2 = st.generation();
        assert_eq!(
            st.decision_at(t(510)),
            KeyboardPasswordDecision::StickyPassword
        );

        // Focus briefly visits a focusable eye <button> (token 999, Ordinary), then returns to
        // the revealed <input type="text"> (token 777, is_password = false) -> latch STILL holds!
        st.on_probe_result(
            t(520),
            gen2,
            10,
            20,
            42,
            PasswordProbeOutcome::Observed {
                is_password: false,
                is_coarse_container: false,
                element_token: Some(999),
            },
            4,
        );
        st.on_navigation_trigger(t(525), NavigationTrigger::FocusEvent);
        let gen2b = st.generation();
        st.on_probe_result(
            t(530),
            gen2b,
            10,
            20,
            42,
            PasswordProbeOutcome::Observed {
                is_password: false,
                is_coarse_container: false,
                element_token: Some(777),
            },
            6,
        );
        assert_eq!(
            st.decision_at(t(530)),
            KeyboardPasswordDecision::ConfirmedPassword
        );

        // Pressing Enter submits the form and unlatches token 777 so a reused SPA input does not
        // stay stuck in Password mode.
        st.on_navigation_trigger(t(600), NavigationTrigger::Enter);
        let gen_enter = st.generation();
        st.on_probe_result(
            t(720),
            gen_enter,
            10,
            20,
            42,
            PasswordProbeOutcome::Observed {
                is_password: false,
                is_coarse_container: false,
                element_token: Some(777),
            },
            5,
        );
        assert_eq!(st.decision_at(t(720)), KeyboardPasswordDecision::Allow);

        // User Tabs to another ordinary field (token 888) -> latch releases cleanly!
        st.on_navigation_trigger(t(900), NavigationTrigger::Tab);
        let gen3 = st.generation();
        st.on_probe_result(
            t(930),
            gen3,
            10,
            20,
            42,
            PasswordProbeOutcome::Observed {
                is_password: false,
                is_coarse_container: false,
                element_token: Some(888),
            },
            6,
        );
        assert_eq!(st.decision_at(t(930)), KeyboardPasswordDecision::Allow);
    }

    #[test]
    fn cold_container_retries_and_pid_backoff_and_enter_has_no_passthrough() {
        let mut st = PasswordGuardState::new();
        st.on_target_switch(t(100), 10, 20, 55, true);
        let gen1 = st.generation();

        // Cold Document returns is_password = false -> treated as Unknown with bounded retries.
        for &expected_delay in &COLD_CONTAINER_RETRIES_MS {
            let retry = st.on_probe_result(
                t(120),
                gen1,
                10,
                20,
                55,
                PasswordProbeOutcome::Observed {
                    is_password: false,
                    is_coarse_container: true,
                    element_token: Some(1),
                },
                10,
            );
            assert_eq!(retry, ProbeResultEffect::ScheduleRetryAfter(expected_delay));
            assert_eq!(st.verdict(), FieldPasswordClass::Unknown);
        }
        // Fourth cold retry stops cleanly (bounded).
        assert_eq!(
            st.on_probe_result(
                t(600),
                gen1,
                10,
                20,
                55,
                PasswordProbeOutcome::Observed {
                    is_password: false,
                    is_coarse_container: true,
                    element_token: Some(1),
                },
                10,
            ),
            ProbeResultEffect::Settled
        );

        // Enter schedules 120ms probe with NO transition pass-through disruption.
        assert_eq!(
            st.on_navigation_trigger(t(700), NavigationTrigger::Enter),
            ProbeSchedule::Delayed {
                first_ms: NAV_RETRY_PROBE_MS,
                retry_ms: None,
            }
        );
        assert_eq!(st.decision_at(t(705)), KeyboardPasswordDecision::Allow);

        // Two consecutive timeouts trigger 30s backoff for PID 55.
        let gen2 = st.generation();
        st.on_probe_result(
            t(800),
            gen2,
            10,
            20,
            55,
            PasswordProbeOutcome::TimedOut,
            200,
        );
        assert!(!st.is_pid_backed_off(55, t(801)));
        st.on_probe_result(
            t(1000),
            gen2,
            10,
            20,
            55,
            PasswordProbeOutcome::TimedOut,
            200,
        );
        assert!(st.is_pid_backed_off(55, t(1001)));
        assert_eq!(
            st.on_target_switch(t(1500), 10, 20, 55, true),
            ProbeSchedule::None
        );
        // After 30s cooldown expires, probing resumes.
        assert!(!st.is_pid_backed_off(55, t(1000 + PID_BACKOFF_MS)));

        // Session resume clears backoffs and latches.
        st.on_session_resume();
        assert!(!st.is_pid_backed_off(55, t(1001)));
    }

    #[test]
    fn sticky_password_expires_after_one_second() {
        let mut st = PasswordGuardState::new();
        let atomic = AtomicPasswordDecision::new();
        st.on_target_switch(t(100), 10, 20, 42, true);
        let gen1 = st.generation();
        st.on_probe_result(
            t(110),
            gen1,
            10,
            20,
            42,
            PasswordProbeOutcome::Observed {
                is_password: true,
                is_coarse_container: false,
                element_token: Some(500),
            },
            5,
        );
        // Click within same HWND, probe hangs / never returns -> sticky keeps Password for 1s,
        // then fails open cleanly rather than bricking the browser window.
        st.on_navigation_trigger(t(200), NavigationTrigger::Click);
        st.publish_into(t(200), &atomic);
        assert_eq!(
            atomic.load_decision(t(500), 10, 20),
            KeyboardPasswordDecision::StickyPassword
        );
        assert_eq!(
            atomic.load_decision(t(1200), 10, 20),
            KeyboardPasswordDecision::Allow
        );

        // Expired sticky deadline must NOT shadow a subsequent 35ms TransitionBypass!
        st.on_navigation_trigger(t(1500), NavigationTrigger::Tab);
        st.publish_into(t(1500), &atomic);
        assert_eq!(
            atomic.load_decision(t(1510), 10, 20),
            KeyboardPasswordDecision::TransitionBypass
        );

        // Enter inside a ConfirmedPassword followed by TimedOut must fail open, never lock!
        let gen_pw = st.generation();
        st.on_probe_result(
            t(1600),
            gen_pw,
            10,
            20,
            42,
            PasswordProbeOutcome::Observed {
                is_password: true,
                is_coarse_container: false,
                element_token: Some(501),
            },
            5,
        );
        assert_eq!(
            st.decision_at(t(1600)),
            KeyboardPasswordDecision::ConfirmedPassword
        );
        st.on_navigation_trigger(t(1700), NavigationTrigger::Enter);
        let gen_to = st.generation();
        st.on_probe_result(
            t(1900),
            gen_to,
            10,
            20,
            42,
            PasswordProbeOutcome::TimedOut,
            200,
        );
        st.publish_into(t(1900), &atomic);
        assert_eq!(
            atomic.load_decision(t(1900), 10, 20),
            KeyboardPasswordDecision::Allow
        );
    }

    #[test]
    fn first_timeout_schedules_bounded_retry_and_second_timeout_backs_off() {
        let mut st = PasswordGuardState::new();
        let atomic = AtomicPasswordDecision::new();
        assert_eq!(
            st.on_target_switch(t(100), 10, 20, 77, true),
            ProbeSchedule::Immediate
        );
        let gen1 = st.generation();

        // First timeout on an interactive target switch schedules a 120ms retry and holds a
        // short hard-bounded pass-through deadline so cold browser probes still protect passwords.
        assert_eq!(
            st.on_probe_result(
                t(300),
                gen1,
                10,
                20,
                77,
                PasswordProbeOutcome::TimedOut,
                200,
            ),
            ProbeResultEffect::ScheduleRetryAfter(NAV_RETRY_PROBE_MS)
        );
        assert!(!st.is_pid_backed_off(77, t(301)));
        st.publish_into(t(300), &atomic);
        assert_eq!(
            atomic.load_decision(t(420), 10, 20),
            KeyboardPasswordDecision::TransitionBypass
        );
        // Hard deadline fails open cleanly even if the worker never returns.
        assert_eq!(
            atomic.load_decision(t(300 + TIMEOUT_RETRY_BYPASS_MS), 10, 20),
            KeyboardPasswordDecision::Allow
        );

        // Second consecutive timeout triggers 30s PID backoff and fails open immediately.
        assert_eq!(
            st.on_probe_result(
                t(450),
                gen1,
                10,
                20,
                77,
                PasswordProbeOutcome::TimedOut,
                200,
            ),
            ProbeResultEffect::Settled
        );
        assert!(st.is_pid_backed_off(77, t(451)));
        st.publish_into(t(450), &atomic);
        assert_eq!(
            atomic.load_decision(t(450), 10, 20),
            KeyboardPasswordDecision::Allow
        );
    }

    #[test]
    fn unavailable_has_bounded_retry_and_does_not_reset_timeout_backoff() {
        let mut st = PasswordGuardState::new();
        st.on_target_switch(t(100), 10, 20, 88, true);
        let gen1 = st.generation();

        // First timeout increments PID timeout counter to 1.
        assert_eq!(
            st.on_probe_result(
                t(300),
                gen1,
                10,
                20,
                88,
                PasswordProbeOutcome::TimedOut,
                200,
            ),
            ProbeResultEffect::ScheduleRetryAfter(NAV_RETRY_PROBE_MS)
        );

        // Transient Unavailable gets its own bounded retry without resetting PID timeout count.
        st.on_navigation_trigger(t(400), NavigationTrigger::Click);
        let gen2 = st.generation();
        assert_eq!(
            st.on_probe_result(
                t(425),
                gen2,
                10,
                20,
                88,
                PasswordProbeOutcome::Unavailable,
                3,
            ),
            ProbeResultEffect::ScheduleRetryAfter(NAV_RETRY_PROBE_MS)
        );
        // Unexpired 35ms transition bypass is preserved (not extended past 435ms).
        assert_eq!(
            st.decision_at(t(430)),
            KeyboardPasswordDecision::TransitionBypass
        );
        assert_eq!(st.decision_at(t(435)), KeyboardPasswordDecision::Allow);

        // Second Unavailable in the same generation settles and fails open.
        assert_eq!(
            st.on_probe_result(
                t(545),
                gen2,
                10,
                20,
                88,
                PasswordProbeOutcome::Unavailable,
                3,
            ),
            ProbeResultEffect::Settled
        );

        // Subsequent timeout MUST still trigger 2-timeout PID backoff (Unavailable didn't reset it).
        st.on_navigation_trigger(t(600), NavigationTrigger::Tab);
        let gen3 = st.generation();
        assert_eq!(
            st.on_probe_result(
                t(800),
                gen3,
                10,
                20,
                88,
                PasswordProbeOutcome::TimedOut,
                200,
            ),
            ProbeResultEffect::Settled
        );
        assert!(st.is_pid_backed_off(88, t(801)));
    }

    #[test]
    fn focus_event_during_inflight_rpc_prevents_stale_ordinary_publication_and_mutation() {
        let core = PasswordMonitorCore::new();
        let mut guard = PasswordGuardState::new();

        // Establish active in-scope target on HWND 10/20 (PID 42) and drain mailbox.
        core.post_target_switch(TargetSwitchCmd {
            now_ms: 1000,
            root_hwnd: 10,
            focus_hwnd: 20,
            fg_pid: 42,
            focus_pid: 42,
            in_scope: true,
        });
        let (ep1, drained1) = core.drain_mailbox().unwrap();
        let cmd1 = drained1.pending_target.unwrap();
        guard.on_target_switch(
            t(cmd1.now_ms),
            cmd1.root_hwnd,
            cmd1.focus_hwnd,
            cmd1.focus_pid,
            cmd1.in_scope,
        );
        assert_eq!(
            core.commit_drained_if_current(ep1, &guard, t(1000), 42),
            Some(false)
        );

        // First probe confirms password field (token 700).
        let gen_pw = guard.generation();
        let commit_pw = core.commit_probe_result_if_current(
            ep1,
            &mut guard,
            t(1010),
            gen_pw,
            10,
            20,
            42,
            PasswordProbeOutcome::Observed {
                is_password: true,
                is_coarse_container: false,
                element_token: Some(700),
            },
            10,
        );
        assert_eq!(commit_pw, Some((ProbeResultEffect::Settled, true)));
        assert_eq!(
            core.load_decision(t(1010), 10, 20),
            KeyboardPasswordDecision::ConfirmedPassword
        );

        // Snapshot epoch before an in-flight RPC; JS programmatically moves focus -> EVENT_OBJECT_FOCUS!
        let rpc_epoch = core.probe_epoch();
        let rpc_gen = guard.generation();
        assert!(core.post_focus_event(1050, 10));

        // Stale Ordinary (or TimedOut) RPC result MUST be rejected WITHOUT mutating guard state,
        // latches, PID timeout counters, or published ConfirmedPassword decision!
        let stale_ord = core.commit_probe_result_if_current(
            rpc_epoch,
            &mut guard,
            t(1060),
            rpc_gen,
            10,
            20,
            42,
            PasswordProbeOutcome::Observed {
                is_password: false,
                is_coarse_container: false,
                element_token: Some(999),
            },
            15,
        );
        assert_eq!(stale_ord, None);
        assert_eq!(guard.verdict(), FieldPasswordClass::Password);
        assert_eq!(
            core.load_decision(t(1060), 10, 20),
            KeyboardPasswordDecision::StickyPassword
        );

        // Rejected TimedOut RPC must NOT increment PID backoff or clear verdict.
        let stale_to = core.commit_probe_result_if_current(
            rpc_epoch,
            &mut guard,
            t(1070),
            rpc_gen,
            10,
            20,
            42,
            PasswordProbeOutcome::TimedOut,
            200,
        );
        assert_eq!(stale_to, None);
        assert_eq!(guard.stats().timeouts, 0);
        assert!(!guard.is_pid_backed_off(42, t(1071)));
        assert_eq!(guard.verdict(), FieldPasswordClass::Password);
    }

    #[test]
    fn newer_target_or_navigation_after_mailbox_drain_cannot_be_overwritten_by_worker() {
        let core = PasswordMonitorCore::new();
        let mut guard = PasswordGuardState::new();

        // Target A (HWND 10/20) starts and is drained by worker.
        core.post_target_switch(TargetSwitchCmd {
            now_ms: 1000,
            root_hwnd: 10,
            focus_hwnd: 20,
            fg_pid: 42,
            focus_pid: 42,
            in_scope: true,
        });
        let (ep_a, drained_a) = core.drain_mailbox().unwrap();
        let cmd_a = drained_a.pending_target.unwrap();

        // Before worker commits Target A, hook immediately switches to Target B (HWND 30/40)
        // and arms a fresh TransitionBypass for Target B!
        core.post_target_switch(TargetSwitchCmd {
            now_ms: 1005,
            root_hwnd: 30,
            focus_hwnd: 40,
            fg_pid: 99,
            focus_pid: 99,
            in_scope: true,
        });
        assert_eq!(
            core.load_decision(t(1010), 30, 40),
            KeyboardPasswordDecision::TransitionBypass
        );

        // Worker finishes applying drained Target A and attempts to publish -> MUST be rejected!
        guard.on_target_switch(
            t(cmd_a.now_ms),
            cmd_a.root_hwnd,
            cmd_a.focus_hwnd,
            cmd_a.focus_pid,
            cmd_a.in_scope,
        );
        assert_eq!(
            core.commit_drained_if_current(ep_a, &guard, t(1000), 42),
            None
        );
        // Target B's TransitionBypass remains completely intact!
        assert_eq!(
            core.load_decision(t(1010), 30, 40),
            KeyboardPasswordDecision::TransitionBypass
        );

        // Next drain processes Target B and commits cleanly.
        let (ep_b, drained_b) = core.drain_mailbox().unwrap();
        let cmd_b = drained_b.pending_target.unwrap();
        assert_eq!(cmd_b.root_hwnd, 30);
        guard.on_target_switch(
            t(cmd_b.now_ms),
            cmd_b.root_hwnd,
            cmd_b.focus_hwnd,
            cmd_b.focus_pid,
            cmd_b.in_scope,
        );
        assert_eq!(
            core.commit_drained_if_current(ep_b, &guard, t(1005), 99),
            Some(false)
        );
        assert_eq!(
            core.load_decision(t(1015), 30, 40),
            KeyboardPasswordDecision::TransitionBypass
        );

        // Same check for navigation arriving right after mailbox drain.
        let (ep_nav_prev, _) = core.drain_mailbox().unwrap();
        core.post_navigation(1050, 30, 40, NavigationTrigger::Tab);
        assert_eq!(
            core.load_decision(t(1060), 30, 40),
            KeyboardPasswordDecision::TransitionBypass
        );
        assert_eq!(
            core.commit_drained_if_current(ep_nav_prev, &guard, t(1050), 99),
            None
        );
        assert_eq!(
            core.load_decision(t(1060), 30, 40),
            KeyboardPasswordDecision::TransitionBypass
        );
    }

    #[test]
    fn focus_event_during_ordinary_field_rpc_publishes_immediate_bounded_protection_before_drain() {
        let core = PasswordMonitorCore::new();
        let mut guard = PasswordGuardState::new();

        // Establish an ordinary web field with published `Allow`.
        core.post_target_switch(TargetSwitchCmd {
            now_ms: 1000,
            root_hwnd: 10,
            focus_hwnd: 20,
            fg_pid: 42,
            focus_pid: 42,
            in_scope: true,
        });
        let (ep0, _) = core.drain_mailbox().unwrap();
        guard.on_target_switch(t(1000), 10, 20, 42, true);
        let gen0 = guard.generation();
        assert_eq!(
            core.commit_probe_result_if_current(
                ep0,
                &mut guard,
                t(1010),
                gen0,
                10,
                20,
                42,
                PasswordProbeOutcome::Observed {
                    is_password: false,
                    is_coarse_container: false,
                    element_token: Some(111),
                },
                10,
            ),
            Some((ProbeResultEffect::Settled, false))
        );
        assert_eq!(
            core.load_decision(t(1015), 10, 20),
            KeyboardPasswordDecision::Allow
        );

        // Programmatic JS focus event arrives while another ordinary-field RPC is still running.
        assert!(core.post_focus_event(1020, 10));

        // BEFORE the worker even drains the mailbox, immediate bounded TransitionBypass is active!
        assert_eq!(
            core.load_decision(t(1025), 10, 20),
            KeyboardPasswordDecision::TransitionBypass
        );
        // Bounded: expires cleanly to Allow after TRANSITION_PASS_THROUGH_MS if unresolved.
        assert_eq!(
            core.load_decision(t(1020 + TRANSITION_PASS_THROUGH_MS + 1), 10, 20),
            KeyboardPasswordDecision::Allow
        );

        // Enter policy preserved: Enter navigation does NOT arm TransitionBypass from Allow.
        let _ = core.drain_mailbox();
        assert_eq!(
            core.load_decision(t(1100), 10, 20),
            KeyboardPasswordDecision::Allow
        );
        core.post_navigation(1100, 10, 20, NavigationTrigger::Enter);
        assert_eq!(
            core.load_decision(t(1105), 10, 20),
            KeyboardPasswordDecision::Allow
        );

        // PID backoff respected: backed-off PID does NOT get TransitionBypass on focus event.
        let (ep1, _) = core.drain_mailbox().unwrap();
        let gen1 = guard.generation();
        for i in 0..PID_BACKOFF_THRESHOLD {
            let ts = 1200 + u64::from(i) * 10;
            let _ = core.commit_probe_result_if_current(
                ep1,
                &mut guard,
                t(ts),
                gen1,
                10,
                20,
                42,
                PasswordProbeOutcome::TimedOut,
                200,
            );
        }
        assert!(core.is_pid_backed_off_now(42, 1250));
        assert!(core.post_focus_event(1250, 10));
        assert_eq!(
            core.load_decision(t(1255), 10, 20),
            KeyboardPasswordDecision::Allow
        );
    }
}

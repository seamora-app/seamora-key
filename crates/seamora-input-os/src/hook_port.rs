#![forbid(unsafe_code)]

//! Contract between a native keyboard/mouse hook and the shared voice policy.
//!
//! Exactly one hook per product process calls this port: CakCak's existing typing hook, or the
//! standalone [`crate::capture`] hook. Implementations run inside OS hook callbacks and MUST NOT
//! block on IPC, STT, UI, or target inspection.

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use seamora_host_policy::hotkey::{HookCallbackDecision, RawKeyEvent};
use seamora_host_policy::target::AppContext;

/// Receiver of normalized physical input. No key identity other than `RawKeyEvent::key` (which is
/// `PolicyKey::Other` for ordinary keys the voice hotkey does not need) may cross this boundary.
pub trait VoiceHookPort: Send + Sync {
    /// Called for every keyboard event before the typing engine sees it.
    fn on_key(&self, event: RawKeyEvent) -> HookCallbackDecision;
    /// Real (non-injected) mouse click or scroll.
    fn on_pointer(&self);
    /// `false` when the OS disabled or removed the hook (or it must be reinstalled), `true` once
    /// it is live again. Implementations drop in-flight key state on real transitions.
    fn on_hook_health(&self, healthy: bool);
}

const HEALTH_UNKNOWN: u8 = 0;
const HEALTH_UNHEALTHY: u8 = 1;
const HEALTH_HEALTHY: u8 = 2;

/// Lock-free deduplicating reporter for [`VoiceHookPort::on_hook_health`].
///
/// Shared by both CakCak's typing hook (`seamora-platform`) and standalone voice capture hooks
/// (`MacCaptureHook` / `WindowsCaptureHook`) so identical consecutive health checks never spam
/// `on_hook_health(true)` or disturb an in-flight push-to-talk hold. Never holds a lock while
/// invoking `port`, and isolates panics inside the callback.
#[derive(Debug, Default)]
pub struct HookHealthState {
    last: AtomicU8,
}

impl HookHealthState {
    pub const fn new() -> Self {
        Self {
            last: AtomicU8::new(HEALTH_UNKNOWN),
        }
    }

    /// Clear the remembered health state so the next report is emitted unconditionally.
    pub fn reset(&self) {
        self.last.store(HEALTH_UNKNOWN, Ordering::Release);
    }

    /// Returns the most recently reported health state, or `None` if unreported/reset.
    pub fn current(&self) -> Option<bool> {
        match self.last.load(Ordering::Acquire) {
            HEALTH_HEALTHY => Some(true),
            HEALTH_UNHEALTHY => Some(false),
            _ => None,
        }
    }

    /// Notify `port` when `healthy` differs from the last reported value. Returns `true` if the
    /// port was invoked.
    pub fn report(&self, port: &dyn VoiceHookPort, healthy: bool) -> bool {
        self.report_with_panic_handler(port, healthy, || {})
    }

    /// Like [`Self::report`], invoking `on_panic` if `port.on_hook_health` unwinds.
    pub fn report_with_panic_handler(
        &self,
        port: &dyn VoiceHookPort,
        healthy: bool,
        on_panic: impl FnOnce(),
    ) -> bool {
        let next = if healthy {
            HEALTH_HEALTHY
        } else {
            HEALTH_UNHEALTHY
        };
        if self.last.swap(next, Ordering::AcqRel) == next {
            return false;
        }
        if catch_unwind(AssertUnwindSafe(|| port.on_hook_health(healthy))).is_err() {
            on_panic();
        }
        true
    }
}

/// Resolves Host-local application policy for the focused process.
///
/// CakCak supplies its excluded-app list and active output charset; the standalone Host uses
/// [`ConfigurableAppPolicy`] (or [`DefaultAppPolicy`]). `app_id` is a bundle identifier (macOS) or
/// lowercase `name.exe` (Windows).
pub trait AppPolicy: Send + Sync {
    fn app_context(&self, app_id: Option<&str>, pid: u32) -> AppContext;

    /// Dynamically update whether guarded clipboard paste is permitted for eligible non-terminal,
    /// non-excluded targets.
    fn set_clipboard_paste_enabled(&self, _enabled: bool) {}
}

/// Policy with no exclusions, Unicode output, and clipboard paste disabled.
#[derive(Debug, Default, Clone, Copy)]
pub struct DefaultAppPolicy;

/// Terminal emulators where newlines and clipboard paste must never be emitted.
const TERMINAL_APP_IDS: &[&str] = &[
    "com.apple.terminal",
    "com.googlecode.iterm2",
    "org.alacritty",
    "io.alacritty",
    "com.github.wez.wezterm",
    "net.kovidgoyal.kitty",
    "com.mitchellh.ghostty",
    "dev.warp.warp-stable",
    "co.zeit.hyper",
    "is.vercel.hyper",
    "org.contourterminal.contour",
    "com.raphaelamorim.rio",
    "windowsterminal.exe",
    "wt.exe",
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "conhost.exe",
    "openconsole.exe",
    "alacritty.exe",
    "wezterm-gui.exe",
    "mintty.exe",
    "putty.exe",
    "kitty.exe",
    "ghostty.exe",
    "warp.exe",
    "hyper.exe",
    "tabby.exe",
    "rio.exe",
];

pub fn is_terminal_app_id(app_id: &str) -> bool {
    let trimmed = app_id.trim();
    TERMINAL_APP_IDS
        .iter()
        .any(|id| id.eq_ignore_ascii_case(trimmed))
}

impl AppPolicy for DefaultAppPolicy {
    fn app_context(&self, app_id: Option<&str>, pid: u32) -> AppContext {
        AppContext {
            app_id: app_id.map(str::to_owned),
            is_own_app: pid == std::process::id(),
            is_terminal_app: app_id.is_some_and(is_terminal_app_id),
            ..AppContext::default()
        }
    }
}

/// Dynamic [`AppPolicy`] enforcing `clipboard_paste_allowed = enabled && !is_terminal && !is_excluded_app`
/// (and `!is_own_app`), optionally delegating base exclusion/charset checks to an inner policy
/// (such as CakCak's live `CakCakAppPolicy`).
pub struct ConfigurableAppPolicy {
    base: Arc<dyn AppPolicy>,
    clipboard_paste_enabled: Arc<AtomicBool>,
    excluded_patterns: Vec<String>,
}

impl fmt::Debug for ConfigurableAppPolicy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConfigurableAppPolicy")
            .field(
                "clipboard_paste_enabled",
                &self.clipboard_paste_enabled.load(Ordering::Acquire),
            )
            .field("excluded_count", &self.excluded_patterns.len())
            .finish_non_exhaustive()
    }
}

impl Default for ConfigurableAppPolicy {
    fn default() -> Self {
        Self::new(false)
    }
}

impl ConfigurableAppPolicy {
    /// Create a standalone configurable policy with `clipboard_paste_enabled` (`false` by default).
    pub fn new(clipboard_paste_enabled: bool) -> Self {
        Self::wrapping(Arc::new(DefaultAppPolicy), clipboard_paste_enabled)
    }

    /// Wrap an existing [`AppPolicy`] (such as `CakCakAppPolicy`) with live clipboard-paste gating.
    pub fn wrapping(base: Arc<dyn AppPolicy>, clipboard_paste_enabled: bool) -> Self {
        Self {
            base,
            clipboard_paste_enabled: Arc::new(AtomicBool::new(clipboard_paste_enabled)),
            excluded_patterns: Vec::new(),
        }
    }

    /// Create a standalone policy with explicit excluded app IDs / `prefix*` wildcards.
    pub fn with_excluded_apps<I, S>(clipboard_paste_enabled: bool, excluded: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let patterns = excluded
            .into_iter()
            .map(|s| s.as_ref().trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        Self {
            base: Arc::new(DefaultAppPolicy),
            clipboard_paste_enabled: Arc::new(AtomicBool::new(clipboard_paste_enabled)),
            excluded_patterns: patterns,
        }
    }

    pub fn is_clipboard_paste_enabled(&self) -> bool {
        self.clipboard_paste_enabled.load(Ordering::Acquire)
    }

    pub fn clipboard_paste_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.clipboard_paste_enabled)
    }

    fn matches_extra_exclusion(&self, app_id: &str) -> bool {
        let candidate = app_id.trim().to_ascii_lowercase();
        if candidate.is_empty() {
            return false;
        }
        self.excluded_patterns.iter().any(|pat| {
            if let Some(prefix) = pat.strip_suffix('*') {
                candidate.starts_with(prefix)
            } else {
                candidate == *pat
            }
        })
    }
}

impl AppPolicy for ConfigurableAppPolicy {
    fn app_context(&self, app_id: Option<&str>, pid: u32) -> AppContext {
        let mut ctx = self.base.app_context(app_id, pid);
        if pid == std::process::id() {
            ctx.is_own_app = true;
        }
        if app_id.is_some_and(is_terminal_app_id) {
            ctx.is_terminal_app = true;
        }
        if app_id.is_some_and(|id| self.matches_extra_exclusion(id)) {
            ctx.is_excluded_app = true;
        }
        let enabled = self.clipboard_paste_enabled.load(Ordering::Acquire);
        ctx.clipboard_paste_allowed =
            enabled && !ctx.is_terminal_app && !ctx.is_excluded_app && !ctx.is_own_app;
        ctx
    }

    fn set_clipboard_paste_enabled(&self, enabled: bool) {
        self.clipboard_paste_enabled
            .store(enabled, Ordering::Release);
    }
}

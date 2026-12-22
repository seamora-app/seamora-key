#![forbid(unsafe_code)]

//! Contract between a native keyboard/mouse hook and the shared voice policy.
//!
//! Exactly one hook per product process calls this port: CakCak's existing typing hook, or the
//! standalone [`crate::capture`] hook. Implementations run inside OS hook callbacks and MUST NOT
//! block on IPC, STT, UI, or target inspection.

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
    /// it is live again. Implementations drop in-flight key state on every call.
    fn on_hook_health(&self, healthy: bool);
}

/// Resolves Host-local application policy for the focused process.
///
/// CakCak supplies its excluded-app list and active output charset; the standalone Host uses
/// [`DefaultAppPolicy`]. `app_id` is a bundle identifier (macOS) or lowercase `name.exe` (Windows).
pub trait AppPolicy: Send + Sync {
    fn app_context(&self, app_id: Option<&str>, pid: u32) -> AppContext;
}

/// Policy with no exclusions and Unicode output, used by the standalone Input Host.
#[derive(Debug, Default, Clone, Copy)]
pub struct DefaultAppPolicy;

/// Terminal emulators where newlines must never be emitted.
const TERMINAL_APP_IDS: &[&str] = &[
    "com.apple.terminal",
    "com.googlecode.iterm2",
    "org.alacritty",
    "com.github.wez.wezterm",
    "net.kovidgoyal.kitty",
    "com.mitchellh.ghostty",
    "dev.warp.warp-stable",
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
];

pub fn is_terminal_app_id(app_id: &str) -> bool {
    TERMINAL_APP_IDS
        .iter()
        .any(|id| id.eq_ignore_ascii_case(app_id))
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

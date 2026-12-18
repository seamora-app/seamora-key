use std::sync::Arc;

/// Private tag (`"SMKY"`) attached to every injected keyboard event so `seamora-key` never re-processes its own injections.
pub const INJECTION_MARKER: u64 = 0x534D_4B59;

/// Narrow no-break space injected before Backspace on inline-autocomplete hosts (browsers, Spotlight, Electron)
/// to cancel selected autocomplete suffixes cleanly without selection highlight flash.
pub const GUARD_CHAR: char = '\u{202F}';

/// Text replacement delivery strategy for the active target window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryMode {
    /// Classic native Edit/RichEdit controls and terminals: plain Backspace x N + Unicode characters.
    Direct,
    /// Browsers, Electron, Spotlight, Office: GuardChar (`U+202F`) + Backspace x (N + 1) + Unicode characters.
    GuardChar,
}

/// OS input interception permission state (primarily relevant on macOS).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionStatus {
    Granted,
    NeedsAccessibility,
    NeedsInputMonitoring,
}

/// Events pushed from the background platform hook thread to the UI / application controller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookEvent {
    ModeToggled,
    FrontmostAppChanged { app_id: String, excluded: bool },
    InjectionFailed,
    PermissionChanged(PermissionStatus),
    HookError(String),
}

pub type HookEventSink = Arc<dyn Fn(HookEvent) + Send + Sync>;

/// Error returned when registering a global custom toggle hotkey with the OS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotkeyRegisterError {
    AlreadyRegistered,
    OsError(i32),
}

/// Failure reason returned by `TextInjector::inject_text`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextInjectError {
    /// Input text was empty; nothing injected.
    Empty,
    /// Focused application/field is blocked by OS security guards (password field, Secure Input,
    /// UIPI elevation, missing Accessibility permission, own app, or Excluded Apps).
    TargetNotAllowed,
    /// Platform input hook is not running.
    NotRunning,
    /// OS event posting failed or dropped events.
    OsFailed,
}

/// Thread-safe port for injecting finalized Unicode text (e.g. from Pro voice typing) into the
/// active application while reusing `INJECTION_MARKER`, OS security guards, and resetting any
/// active keyboard typing buffer.
pub trait TextInjector: Send + Sync {
    fn inject_text(&self, text: &str) -> Result<(), TextInjectError>;
}

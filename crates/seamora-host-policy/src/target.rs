use std::fmt;

use crate::hotkey::ModifierState;

/// Granularity at which focus continuity can be verified across a voice session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ContinuityConfidence {
    /// OS/app surface does not expose verifiable process, window, or focus identity.
    #[default]
    Unverifiable,
    /// Focus resolved only to a coarse container (`AXWebArea`, `AXGroup`, `AXScrollArea`,
    /// `AXWindow`, `AXApplication`) without field-level leaf editor identity.
    CoarseContainer,
    /// Focus resolved to a specific leaf editor / terminal control with distinct identity.
    VerifiedEditor,
}

impl ContinuityConfidence {
    pub const fn is_verifiable(self) -> bool {
        !matches!(self, Self::Unverifiable)
    }
}

impl fmt::Display for ContinuityConfidence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unverifiable => "unverifiable",
            Self::CoarseContainer => "coarse_container",
            Self::VerifiedEditor => "verified_editor",
        })
    }
}

/// Process identity captured on the Host.
///
/// `start_time_ticks` and `identity_token` guard against PID reuse. Window titles and field text
/// are intentionally excluded from all target structures and never leave the Host.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProcessIdentity {
    pub pid: u32,
    pub start_time_ticks: Option<u64>,
    pub identity_token: Option<String>,
}

/// Top-level window and optional tab/document identity within a PID.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WindowIdentity {
    pub window_id: u64,
    /// Opaque handle/hash identifying the active tab or surface within the same PID/window.
    pub tab_or_document_token: Option<u64>,
}

/// Focused input element metadata (opaque token and safe capability flags only; never text).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FocusElementIdentity {
    pub element_token: Option<u64>,
    pub is_single_line: bool,
    pub is_terminal: bool,
    /// `Some(true)` for password fields (`ES_PASSWORD` / `AXSecureTextField`), `None` if unknown.
    pub is_password_field: Option<bool>,
}

/// Local application context kept strictly inside the Host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppContext {
    pub app_id: Option<String>,
    pub is_own_app: bool,
    pub is_excluded_app: bool,
    pub is_terminal_app: bool,
    pub clipboard_paste_allowed: bool,
    pub unicode_direct_allowed: bool,
    /// False when CakCak is configured to emit a legacy charset (e.g. TCVN3, VNI Windows).
    pub encoding_is_unicode: bool,
}

impl Default for AppContext {
    fn default() -> Self {
        Self {
            app_id: None,
            is_own_app: false,
            is_excluded_app: false,
            is_terminal_app: false,
            clipboard_paste_allowed: false,
            unicode_direct_allowed: true,
            encoding_is_unicode: true,
        }
    }
}

/// Windows Mandatory Integrity Level (UIPI) assessment for the target process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IntegrityStatus {
    /// Host integrity is >= target integrity.
    Allowed,
    /// Target has higher integrity than Host or `OpenProcess` returned `ERROR_ACCESS_DENIED`.
    BlockedElevated,
    /// Could not determine target integrity level.
    Unknown,
}

/// Classification of the active OS keyboard layout (distinct from IME composition state).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyboardLayoutKind {
    Latin,
    NonLatin,
    Unknown,
}

/// Active IME preedit / composition state, separated from static keyboard layout selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImeCompositionState {
    /// No active composition/preedit string.
    Inactive,
    /// IME is currently composing uncommitted text (e.g. Japanese/Korean/Pinyin/Vietnamese IM).
    Composing,
    /// Host cannot determine whether an IME is currently composing.
    Unknown,
}

/// Platform security and input-method signals captured in a target snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetSecuritySignals {
    /// macOS Accessibility permission (always `true` on Windows).
    pub accessibility_granted: bool,
    /// macOS `IsSecureEventInputEnabled()`; `None` if unavailable/unknown.
    pub secure_event_input: Option<bool>,
    /// Windows UIPI integrity check (`Allowed` on macOS).
    pub uipi: IntegrityStatus,
    /// Preserved macOS Latin input-source guard used specifically by the keyboard typing engine.
    pub macos_latin_input_source: Option<bool>,
    /// Current keyboard layout category (does not by itself block voice insertion).
    pub keyboard_layout: KeyboardLayoutKind,
    /// Active IME composition state (blocks auto-insert when `Composing` or `Unknown`).
    pub ime_composition: ImeCompositionState,
    /// Opaque non-PII hash/token identifying the exact active OS input source (e.g. distinguishing
    /// Dvorak vs ABC on macOS even though both are `KeyboardLayoutKind::Latin`).
    pub input_source_token: Option<u64>,
}

impl Default for TargetSecuritySignals {
    fn default() -> Self {
        Self {
            accessibility_granted: true,
            secure_event_input: Some(false),
            uipi: IntegrityStatus::Allowed,
            macos_latin_input_source: Some(true),
            keyboard_layout: KeyboardLayoutKind::Latin,
            ime_composition: ImeCompositionState::Inactive,
            input_source_token: None,
        }
    }
}

/// Compact fingerprint used to detect focus/window/tab/PID transitions without storing titles or
/// field contents.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TargetFingerprint {
    pub process: Option<ProcessIdentity>,
    pub window: Option<WindowIdentity>,
    pub element_token: Option<u64>,
    pub app_id: Option<String>,
    pub continuity: ContinuityConfidence,
}

/// Full local target snapshot captured by the Host at session start and before every injection
/// batch or paste operation.
///
/// By construction, this struct contains no window title and no text-field content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetSnapshot {
    pub process: Option<ProcessIdentity>,
    pub window: Option<WindowIdentity>,
    pub focus: Option<FocusElementIdentity>,
    pub app: AppContext,
    pub security: TargetSecuritySignals,
    /// Granularity of focus continuity verification (`Unverifiable`, `CoarseContainer`, or `VerifiedEditor`).
    pub continuity: ContinuityConfidence,
    pub user_activity_epoch: u64,
}

impl TargetSnapshot {
    pub fn fingerprint(&self) -> TargetFingerprint {
        TargetFingerprint {
            process: self.process.clone(),
            window: self.window.clone(),
            element_token: self.focus.as_ref().and_then(|f| f.element_token),
            app_id: self.app.app_id.clone(),
            continuity: self.continuity,
        }
    }

    pub const fn is_field_continuity_verified(&self) -> bool {
        matches!(self.continuity, ContinuityConfidence::VerifiedEditor)
    }

    pub const fn is_coarse_container(&self) -> bool {
        matches!(self.continuity, ContinuityConfidence::CoarseContainer)
    }

    /// True if newlines must be replaced with spaces (single-line inputs, terminals, or coarse
    /// containers without field-level editor identity).
    pub fn requires_single_line_sanitization(&self) -> bool {
        let focus_single = self
            .focus
            .as_ref()
            .is_some_and(|f| f.is_single_line || f.is_terminal);
        self.app.is_terminal_app || focus_single || self.is_coarse_container()
    }

    /// Check whether `current` represents the exact same uninterrupted target as `self`,
    /// and that `self` (the initial target) was evaluated as `TargetDecision::Allowed`.
    pub fn check_continuity(&self, current: &Self) -> ContinuityCheck {
        if self.continuity == ContinuityConfidence::Unverifiable
            || current.continuity == ContinuityConfidence::Unverifiable
        {
            return ContinuityCheck::Unverifiable;
        }
        if self.process.is_none() || current.process.is_none() {
            return ContinuityCheck::Unverifiable;
        }
        if self.window.is_none() || current.window.is_none() {
            return ContinuityCheck::Unverifiable;
        }
        if self.process != current.process {
            return ContinuityCheck::Changed(ContinuityMismatch::ProcessChanged);
        }
        if self.app.app_id != current.app.app_id {
            return ContinuityCheck::Changed(ContinuityMismatch::AppChanged);
        }
        if self.window != current.window {
            let mismatch = match (&self.window, &current.window) {
                (Some(a), Some(b)) if a.window_id == b.window_id => ContinuityMismatch::TabChanged,
                _ => ContinuityMismatch::WindowChanged,
            };
            return ContinuityCheck::Changed(mismatch);
        }
        let prev_el = self.focus.as_ref().and_then(|f| f.element_token);
        let curr_el = current.focus.as_ref().and_then(|f| f.element_token);
        if prev_el.is_none() || curr_el.is_none() {
            return ContinuityCheck::Unverifiable;
        }
        if prev_el != curr_el {
            return ContinuityCheck::Changed(ContinuityMismatch::FocusElementChanged);
        }
        if self.continuity != current.continuity {
            return ContinuityCheck::Changed(ContinuityMismatch::ConfidenceChanged);
        }
        if self.continuity == ContinuityConfidence::CoarseContainer {
            if self
                .process
                .as_ref()
                .and_then(|p| p.start_time_ticks)
                .is_none()
                || current
                    .process
                    .as_ref()
                    .and_then(|p| p.start_time_ticks)
                    .is_none()
            {
                return ContinuityCheck::Unverifiable;
            }
            if self.security.secure_event_input != Some(false)
                || current.security.secure_event_input != Some(false)
            {
                return ContinuityCheck::Changed(ContinuityMismatch::SecurityStateChanged);
            }
            if self.security.input_source_token.is_none()
                || current.security.input_source_token.is_none()
            {
                return ContinuityCheck::Unverifiable;
            }
            if self.security.keyboard_layout == KeyboardLayoutKind::Unknown
                || self.security.keyboard_layout != current.security.keyboard_layout
                || self.security.macos_latin_input_source
                    != current.security.macos_latin_input_source
                || self.security.input_source_token != current.security.input_source_token
            {
                return ContinuityCheck::Changed(ContinuityMismatch::KeyboardLayoutChanged);
            }
        }
        if self.user_activity_epoch != current.user_activity_epoch {
            return ContinuityCheck::Changed(ContinuityMismatch::ActivityEpochAdvanced);
        }
        // Unknown (or blocked) initial target safety must never graduate to Match/auto-insert
        // even if a subsequent snapshot on the same target becomes Allowed.
        if evaluate_voice_target(self) != TargetDecision::Allowed {
            return ContinuityCheck::Unverifiable;
        }
        ContinuityCheck::Match
    }
}

/// Specific reason target continuity broke between session start and injection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContinuityMismatch {
    ProcessChanged,
    AppChanged,
    WindowChanged,
    TabChanged,
    FocusElementChanged,
    ConfidenceChanged,
    SecurityStateChanged,
    KeyboardLayoutChanged,
    ActivityEpochAdvanced,
}

/// Result of comparing an initial target snapshot with a re-captured current snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContinuityCheck {
    Match,
    Changed(ContinuityMismatch),
    Unverifiable,
}

/// Definite security or policy block reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BlockReason {
    SecureEventInput,
    PasswordField,
    ElevatedIntegrityUipi,
    MissingAccessibilityPermission,
    ExcludedApp,
    OwnProcess,
    NonLatinKeyboardEngineBypass,
}

/// Reason why safety, IME state, or continuity could not be proven (`unknown` -> never auto-insert).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnknownReason {
    ProcessIdentityUnavailable,
    ContinuityUnverifiable,
    ImeCompositionActive,
    ImeStateUnknown,
    SecurityStateUnknown,
    IntegrityUnknown,
    FocusElementUnknown,
}

/// Three-valued target evaluation required by Host policy (`allowed / blocked / unknown`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TargetDecision {
    Allowed,
    Blocked(BlockReason),
    Unknown(UnknownReason),
}

/// Decision made before opening the microphone at session start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StartGuardDecision {
    /// Target is safe for recording and potential auto-insertion.
    Allow,
    /// Target is not definitely sensitive, so recording may proceed, but auto-insertion will be
    /// withheld (`held_unknown_safety`) because initial safety was unknown.
    AllowHoldOnly(UnknownReason),
    /// Target is definitely sensitive/blocked; refuse to start mic.
    Block(BlockReason),
    /// Target safety is unknown and strict pre-mic blocking is enabled.
    BlockUnknown(UnknownReason),
}

fn check_common_block_reasons(snapshot: &TargetSnapshot) -> Option<BlockReason> {
    if !snapshot.security.accessibility_granted {
        return Some(BlockReason::MissingAccessibilityPermission);
    }
    if snapshot.app.is_own_app {
        return Some(BlockReason::OwnProcess);
    }
    if snapshot.app.is_excluded_app {
        return Some(BlockReason::ExcludedApp);
    }
    if snapshot.security.secure_event_input == Some(true) {
        return Some(BlockReason::SecureEventInput);
    }
    if snapshot.security.uipi == IntegrityStatus::BlockedElevated {
        return Some(BlockReason::ElevatedIntegrityUipi);
    }
    if snapshot
        .focus
        .as_ref()
        .is_some_and(|f| f.is_password_field == Some(true))
    {
        return Some(BlockReason::PasswordField);
    }
    None
}

/// Evaluate whether the Host may auto-insert voice text into `snapshot`.
///
/// All definite security/policy block reasons are prioritized ahead of any `Unknown` decision so
/// an unknown signal (such as `secure_event_input: None` or `uipi: IntegrityStatus::Unknown`) can
/// never mask a known blocked signal (such as a password field or elevated UIPI target).
///
/// Note that static keyboard layout (`KeyboardLayoutKind`) is distinguished from active IME
/// composition (`ImeCompositionState`): dictating Vietnamese on an English keyboard or dictating
/// while an IME is selected but inactive is allowed, whereas active composition or unknown IME
/// state returns `TargetDecision::Unknown`.
pub fn evaluate_voice_target(snapshot: &TargetSnapshot) -> TargetDecision {
    if let Some(reason) = check_common_block_reasons(snapshot) {
        return TargetDecision::Blocked(reason);
    }
    if snapshot.security.secure_event_input.is_none() {
        return TargetDecision::Unknown(UnknownReason::SecurityStateUnknown);
    }
    if snapshot.security.uipi == IntegrityStatus::Unknown {
        return TargetDecision::Unknown(UnknownReason::IntegrityUnknown);
    }
    match &snapshot.focus {
        Some(focus) => {
            if focus.is_password_field.is_none() {
                return TargetDecision::Unknown(UnknownReason::SecurityStateUnknown);
            }
        }
        None => return TargetDecision::Unknown(UnknownReason::FocusElementUnknown),
    }
    match snapshot.security.ime_composition {
        ImeCompositionState::Composing => {
            return TargetDecision::Unknown(UnknownReason::ImeCompositionActive);
        }
        ImeCompositionState::Unknown => {
            return TargetDecision::Unknown(UnknownReason::ImeStateUnknown);
        }
        ImeCompositionState::Inactive => {}
    }
    let Some(proc_id) = snapshot.process.as_ref() else {
        return TargetDecision::Unknown(UnknownReason::ProcessIdentityUnavailable);
    };
    let has_element = snapshot
        .focus
        .as_ref()
        .and_then(|f| f.element_token)
        .is_some();
    if snapshot.window.is_none() || !has_element {
        return TargetDecision::Unknown(UnknownReason::ContinuityUnverifiable);
    }
    match snapshot.continuity {
        ContinuityConfidence::Unverifiable => {
            TargetDecision::Unknown(UnknownReason::ContinuityUnverifiable)
        }
        ContinuityConfidence::VerifiedEditor => TargetDecision::Allowed,
        ContinuityConfidence::CoarseContainer => {
            if proc_id.start_time_ticks.is_none() {
                return TargetDecision::Unknown(UnknownReason::ProcessIdentityUnavailable);
            }
            if snapshot.security.secure_event_input != Some(false) {
                return TargetDecision::Unknown(UnknownReason::SecurityStateUnknown);
            }
            if snapshot.security.keyboard_layout == KeyboardLayoutKind::Unknown
                || snapshot.security.input_source_token.is_none()
            {
                return TargetDecision::Unknown(UnknownReason::ImeStateUnknown);
            }
            TargetDecision::Allowed
        }
    }
}

/// Evaluate pre-microphone guard before starting a voice recording session.
///
/// Definitely sensitive targets (password field, Secure Event Input, elevated UIPI, missing
/// Accessibility, excluded/own app) are blocked BEFORE the mic opens. Unknown targets either
/// allow hold-only recording or block depending on `block_unknown_at_start`.
pub fn evaluate_start_guard(
    snapshot: &TargetSnapshot,
    block_unknown_at_start: bool,
) -> StartGuardDecision {
    match evaluate_voice_target(snapshot) {
        TargetDecision::Allowed => StartGuardDecision::Allow,
        TargetDecision::Blocked(reason) => StartGuardDecision::Block(reason),
        TargetDecision::Unknown(reason) => {
            if block_unknown_at_start {
                StartGuardDecision::BlockUnknown(reason)
            } else {
                StartGuardDecision::AllowHoldOnly(reason)
            }
        }
    }
}

/// Preserved keyboard-engine target guard for CakCak (keeps Secure Event Input, Accessibility,
/// macOS Latin input-source guard, `ES_PASSWORD`, UIPI, and excluded-app checks intact).
pub fn evaluate_keyboard_engine_target(snapshot: &TargetSnapshot) -> TargetDecision {
    if let Some(reason) = check_common_block_reasons(snapshot) {
        return TargetDecision::Blocked(reason);
    }
    if snapshot.security.macos_latin_input_source == Some(false) {
        return TargetDecision::Blocked(BlockReason::NonLatinKeyboardEngineBypass);
    }
    if snapshot.security.secure_event_input.is_none() {
        return TargetDecision::Unknown(UnknownReason::SecurityStateUnknown);
    }
    if snapshot.security.uipi == IntegrityStatus::Unknown {
        return TargetDecision::Unknown(UnknownReason::IntegrityUnknown);
    }
    if snapshot
        .focus
        .as_ref()
        .is_some_and(|f| f.is_password_field.is_none())
    {
        return TargetDecision::Unknown(UnknownReason::SecurityStateUnknown);
    }
    TargetDecision::Allowed
}

/// Input event category fed into `ActivityTracker`.
///
/// Ordinary key identity is never accepted or stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActivityEvent {
    /// Any real non-session-control keystroke.
    PhysicalKey,
    /// Mouse click.
    MouseClick,
    /// Mouse wheel / trackpad scroll.
    MouseScroll,
    /// Observed target fingerprint; increments epoch whenever the target changes (including
    /// leaving and later returning to the same target).
    TargetObserved(TargetFingerprint),
    /// Voice session control action (PTT/Toggle/hotkey modifier release); does NOT advance epoch.
    SessionControl,
    /// Event injected by our own keyboard engine or voice injector; does NOT advance epoch.
    SelfInjected,
}

/// Monotonically increasing user-activity epoch tracker.
#[derive(Debug, Default, Clone)]
pub struct ActivityTracker {
    epoch: u64,
    last_target: Option<TargetFingerprint>,
}

impl ActivityTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Seed the initial observed target without advancing the epoch (e.g. initial snapshot).
    pub fn seed_target(&mut self, target: TargetFingerprint) {
        if self.last_target.is_none() {
            self.last_target = Some(target);
        }
    }

    /// Force-advance the epoch (e.g., when a coarse container observes a transient security or
    /// keyboard-layout drift even if its container fingerprint stays identical).
    pub fn bump_epoch(&mut self, target: TargetFingerprint) -> u64 {
        self.last_target = Some(target);
        self.epoch = self.epoch.saturating_add(1);
        self.epoch
    }

    /// Record an event and return `(new_epoch, changed)`.
    ///
    /// Returning to a previously visited target still results in a strictly higher epoch than
    /// before leaving, because both leaving and returning advance the counter.
    pub fn record(&mut self, event: ActivityEvent) -> (u64, bool) {
        match event {
            ActivityEvent::PhysicalKey | ActivityEvent::MouseClick | ActivityEvent::MouseScroll => {
                self.epoch = self.epoch.saturating_add(1);
                (self.epoch, true)
            }
            ActivityEvent::TargetObserved(fp) => {
                let changed = match &self.last_target {
                    Some(prev) => *prev != fp,
                    None => false,
                };
                self.last_target = Some(fp);
                if changed {
                    self.epoch = self.epoch.saturating_add(1);
                }
                (self.epoch, changed)
            }
            ActivityEvent::SessionControl | ActivityEvent::SelfInjected => (self.epoch, false),
        }
    }
}

/// Outcome of attempting an experimental macOS direct `AXSelectedText` write (`Spec §7.1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DirectAxWriteOutcome {
    /// Text was written cleanly via `AXSelectedText` and post-verified via `AXSelectedTextRange` /
    /// `AXNumberOfCharacters`.
    Applied,
    /// Target control was NOT mutated (gate declined, setter errored with unchanged range/len, or
    /// control silently ignored `AXSelectedText` with unchanged range/len) — safe to fall back to
    /// Guarded Clipboard Paste or Direct Unicode batching with zero duplication.
    DeclinedBeforeMutation,
    /// Setter was invoked and post-verification was ambiguous/partial — STOP immediately, never
    /// retry via Clipboard or Direct Unicode to prevent duplicated text.
    IndeterminateMutation,
}

/// Abstraction over OS target snapshot and live modifier queries (fakeable in tests).
pub trait TargetProvider {
    fn capture_snapshot(&self, activity_epoch: u64) -> TargetSnapshot;
    fn active_modifiers(&self) -> ModifierState;

    /// Optional experimental direct Accessibility insertion (`AXSelectedText` on macOS).
    ///
    /// Implementations MUST invoke `before_write()` immediately prior to mutating the focused
    /// control (to trigger word-reset synchronization and emit the in-band reset sentinel); if
    /// `before_write()` returns `false`, implementations MUST abort with
    /// [`DirectAxWriteOutcome::DeclinedBeforeMutation`] without mutating the target.
    fn try_direct_ax_write(
        &self,
        _initial_target: &TargetSnapshot,
        _text: &str,
        _before_write: &mut dyn FnMut() -> bool,
    ) -> DirectAxWriteOutcome {
        DirectAxWriteOutcome::DeclinedBeforeMutation
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn safe_snapshot() -> TargetSnapshot {
        TargetSnapshot {
            process: Some(ProcessIdentity {
                pid: 4242,
                start_time_ticks: Some(100),
                identity_token: Some("proc-token".to_string()),
            }),
            window: Some(WindowIdentity {
                window_id: 10,
                tab_or_document_token: Some(20),
            }),
            focus: Some(FocusElementIdentity {
                element_token: Some(30),
                is_single_line: false,
                is_terminal: false,
                is_password_field: Some(false),
            }),
            app: AppContext {
                app_id: Some("com.example.editor".to_string()),
                ..AppContext::default()
            },
            security: TargetSecuritySignals::default(),
            continuity: ContinuityConfidence::VerifiedEditor,
            user_activity_epoch: 7,
        }
    }

    #[test]
    fn evaluate_voice_target_prioritizes_all_blocked_signals_before_unknown() {
        let mut base = safe_snapshot();
        base.security.secure_event_input = None;
        base.security.ime_composition = ImeCompositionState::Unknown;
        base.process = None;
        base.continuity = ContinuityConfidence::Unverifiable;

        // Without any blocked signals, unknown fails closed to Unknown.
        assert_eq!(
            evaluate_voice_target(&base),
            TargetDecision::Unknown(UnknownReason::SecurityStateUnknown)
        );
        assert_eq!(
            evaluate_start_guard(&base, true),
            StartGuardDecision::BlockUnknown(UnknownReason::SecurityStateUnknown)
        );

        let mut password = base.clone();
        password.focus.as_mut().unwrap().is_password_field = Some(true);
        assert_eq!(
            evaluate_voice_target(&password),
            TargetDecision::Blocked(BlockReason::PasswordField)
        );
        assert_eq!(
            evaluate_start_guard(&password, false),
            StartGuardDecision::Block(BlockReason::PasswordField)
        );
        assert_eq!(
            evaluate_start_guard(&password, true),
            StartGuardDecision::Block(BlockReason::PasswordField)
        );

        let mut uipi_blocked = base.clone();
        uipi_blocked.security.uipi = IntegrityStatus::BlockedElevated;
        assert_eq!(
            evaluate_voice_target(&uipi_blocked),
            TargetDecision::Blocked(BlockReason::ElevatedIntegrityUipi)
        );
        assert_eq!(
            evaluate_start_guard(&uipi_blocked, false),
            StartGuardDecision::Block(BlockReason::ElevatedIntegrityUipi)
        );

        let mut excluded = base.clone();
        excluded.app.is_excluded_app = true;
        assert_eq!(
            evaluate_voice_target(&excluded),
            TargetDecision::Blocked(BlockReason::ExcludedApp)
        );

        let mut own_app = base.clone();
        own_app.app.is_own_app = true;
        assert_eq!(
            evaluate_voice_target(&own_app),
            TargetDecision::Blocked(BlockReason::OwnProcess)
        );

        let mut no_accessibility = base.clone();
        no_accessibility.security.accessibility_granted = false;
        assert_eq!(
            evaluate_voice_target(&no_accessibility),
            TargetDecision::Blocked(BlockReason::MissingAccessibilityPermission)
        );

        // Unknown UIPI must also not mask a known password field or Secure Event Input.
        let mut unknown_uipi_password = safe_snapshot();
        unknown_uipi_password.security.uipi = IntegrityStatus::Unknown;
        unknown_uipi_password
            .focus
            .as_mut()
            .unwrap()
            .is_password_field = Some(true);
        assert_eq!(
            evaluate_voice_target(&unknown_uipi_password),
            TargetDecision::Blocked(BlockReason::PasswordField)
        );

        let mut unknown_uipi_secure_input = safe_snapshot();
        unknown_uipi_secure_input.security.uipi = IntegrityStatus::Unknown;
        unknown_uipi_secure_input.security.secure_event_input = Some(true);
        assert_eq!(
            evaluate_voice_target(&unknown_uipi_secure_input),
            TargetDecision::Blocked(BlockReason::SecureEventInput)
        );

        // Keyboard engine guard also prioritizes definite blocks over Unknown.
        assert_eq!(
            evaluate_keyboard_engine_target(&password),
            TargetDecision::Blocked(BlockReason::PasswordField)
        );
        assert_eq!(
            evaluate_keyboard_engine_target(&uipi_blocked),
            TargetDecision::Blocked(BlockReason::ElevatedIntegrityUipi)
        );
    }

    #[test]
    fn check_continuity_never_allows_unknown_initial_safety_to_graduate() {
        let current = safe_snapshot();
        assert_eq!(evaluate_voice_target(&current), TargetDecision::Allowed);
        assert_eq!(
            safe_snapshot().check_continuity(&current),
            ContinuityCheck::Match
        );

        let mut initial_secure_unknown = safe_snapshot();
        initial_secure_unknown.security.secure_event_input = None;
        assert_eq!(
            initial_secure_unknown.check_continuity(&current),
            ContinuityCheck::Unverifiable
        );

        let mut initial_uipi_unknown = safe_snapshot();
        initial_uipi_unknown.security.uipi = IntegrityStatus::Unknown;
        assert_eq!(
            initial_uipi_unknown.check_continuity(&current),
            ContinuityCheck::Unverifiable
        );

        let mut initial_password_unknown = safe_snapshot();
        initial_password_unknown
            .focus
            .as_mut()
            .unwrap()
            .is_password_field = None;
        assert_eq!(
            initial_password_unknown.check_continuity(&current),
            ContinuityCheck::Unverifiable
        );

        let mut initial_ime_composing = safe_snapshot();
        initial_ime_composing.security.ime_composition = ImeCompositionState::Composing;
        assert_eq!(
            initial_ime_composing.check_continuity(&current),
            ContinuityCheck::Unverifiable
        );

        let mut initial_ime_unknown = safe_snapshot();
        initial_ime_unknown.security.ime_composition = ImeCompositionState::Unknown;
        assert_eq!(
            initial_ime_unknown.check_continuity(&current),
            ContinuityCheck::Unverifiable
        );

        // Blocked initial target must also never match.
        let mut initial_blocked = safe_snapshot();
        initial_blocked.focus.as_mut().unwrap().is_password_field = Some(true);
        assert_eq!(
            initial_blocked.check_continuity(&current),
            ContinuityCheck::Unverifiable
        );

        // Target changes still report the specific mismatch (and never Match).
        let mut moved_current = safe_snapshot();
        moved_current.window.as_mut().unwrap().window_id = 99;
        assert_eq!(
            initial_secure_unknown.check_continuity(&moved_current),
            ContinuityCheck::Changed(ContinuityMismatch::WindowChanged)
        );
    }

    #[test]
    fn coarse_container_continuity_enforces_start_time_security_and_layout_stability() {
        let mut coarse = safe_snapshot();
        coarse.continuity = ContinuityConfidence::CoarseContainer;
        coarse.security.input_source_token = Some(4242);
        assert!(!coarse.is_field_continuity_verified());
        assert!(coarse.is_coarse_container());
        assert!(coarse.requires_single_line_sanitization());
        assert_eq!(evaluate_voice_target(&coarse), TargetDecision::Allowed);
        assert_eq!(coarse.check_continuity(&coarse), ContinuityCheck::Match);

        // Missing input_source_token on CoarseContainer must fail closed instead of equating None == None.
        let mut missing_token = coarse.clone();
        missing_token.security.input_source_token = None;
        assert_eq!(
            evaluate_voice_target(&missing_token),
            TargetDecision::Unknown(UnknownReason::ImeStateUnknown)
        );
        assert_eq!(
            missing_token.check_continuity(&missing_token),
            ContinuityCheck::Unverifiable
        );
        assert_eq!(
            coarse.check_continuity(&missing_token),
            ContinuityCheck::Unverifiable
        );

        // Missing process start_time_ticks must fail closed on CoarseContainer.
        let mut no_ticks = coarse.clone();
        no_ticks.process.as_mut().unwrap().start_time_ticks = None;
        assert_eq!(
            evaluate_voice_target(&no_ticks),
            TargetDecision::Unknown(UnknownReason::ProcessIdentityUnavailable)
        );
        assert_eq!(
            coarse.check_continuity(&no_ticks),
            ContinuityCheck::Changed(ContinuityMismatch::ProcessChanged)
        );

        // Confidence downgrade from VerifiedEditor -> CoarseContainer is caught as mismatch.
        let verified = safe_snapshot();
        assert_eq!(
            verified.check_continuity(&coarse),
            ContinuityCheck::Changed(ContinuityMismatch::ConfidenceChanged)
        );

        // Secure Event Input or keyboard layout shift inside same coarse container breaks continuity.
        let mut sec_flipped = coarse.clone();
        sec_flipped.security.secure_event_input = Some(true);
        assert_eq!(
            coarse.check_continuity(&sec_flipped),
            ContinuityCheck::Changed(ContinuityMismatch::SecurityStateChanged)
        );

        let mut layout_flipped = coarse.clone();
        layout_flipped.security.keyboard_layout = KeyboardLayoutKind::NonLatin;
        assert_eq!(
            coarse.check_continuity(&layout_flipped),
            ContinuityCheck::Changed(ContinuityMismatch::KeyboardLayoutChanged)
        );
    }
}

use crate::{BoundedSignalQueue, EventOrigin};

/// Target operating system for hotkey policy validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HostOs {
    MacOs,
    Windows,
}

/// How the voice hotkey starts and stops recording.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ActivationMode {
    /// Hold to record, release to stop.
    PushToTalk,
    /// Press once to start recording, press a second time to stop.
    Toggle,
}

/// Physical modifier key identity (left/right separated).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModifierKey {
    LeftCtrl,
    RightCtrl,
    LeftAlt,
    RightAlt,
    LeftShift,
    RightShift,
    LeftMeta,
    RightMeta,
    Fn,
}

/// Snapshot of currently depressed physical modifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ModifierState {
    pub l_ctrl: bool,
    pub r_ctrl: bool,
    pub l_alt: bool,
    pub r_alt: bool,
    pub l_shift: bool,
    pub r_shift: bool,
    pub l_meta: bool,
    pub r_meta: bool,
    pub fn_key: bool,
    /// True when the current layout/OS reports AltGr active (e.g. Windows Ctrl+RAlt text entry).
    pub alt_gr: bool,
}

impl ModifierState {
    pub const NONE: Self = Self {
        l_ctrl: false,
        r_ctrl: false,
        l_alt: false,
        r_alt: false,
        l_shift: false,
        r_shift: false,
        l_meta: false,
        r_meta: false,
        fn_key: false,
        alt_gr: false,
    };

    pub fn ctrl(self) -> bool {
        self.l_ctrl || self.r_ctrl
    }

    pub fn alt(self) -> bool {
        self.l_alt || self.r_alt
    }

    pub fn shift(self) -> bool {
        self.l_shift || self.r_shift
    }

    pub fn meta(self) -> bool {
        self.l_meta || self.r_meta
    }

    pub fn any_held(self) -> bool {
        self.ctrl() || self.alt() || self.shift() || self.meta() || self.fn_key || self.alt_gr
    }

    pub fn to_combo(self) -> ComboModifiers {
        ComboModifiers {
            ctrl: self.ctrl(),
            alt: self.alt(),
            shift: self.shift(),
            meta: self.meta(),
        }
    }

    pub fn contains_required(self, required: ComboModifiers) -> bool {
        (!required.ctrl || self.ctrl())
            && (!required.alt || self.alt())
            && (!required.shift || self.shift())
            && (!required.meta || self.meta())
    }

    pub fn other_modifiers_held(self, except: ModifierKey) -> bool {
        let mut s = self;
        match except {
            ModifierKey::LeftCtrl => s.l_ctrl = false,
            ModifierKey::RightCtrl => s.r_ctrl = false,
            ModifierKey::LeftAlt => s.l_alt = false,
            ModifierKey::RightAlt => s.r_alt = false,
            ModifierKey::LeftShift => s.l_shift = false,
            ModifierKey::RightShift => s.r_shift = false,
            ModifierKey::LeftMeta => s.l_meta = false,
            ModifierKey::RightMeta => s.r_meta = false,
            ModifierKey::Fn => s.fn_key = false,
        }
        s.any_held()
    }
}

/// Non-modifier trigger key in a hotkey chord.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TriggerKey {
    Letter(char),
    Digit(u8),
    Function(u8),
    Space,
}

impl TriggerKey {
    pub fn normalized(self) -> Self {
        match self {
            Self::Letter(c) => Self::Letter(c.to_ascii_uppercase()),
            other => other,
        }
    }

    pub fn is_valid(self) -> bool {
        match self {
            Self::Letter(c) => c.is_ascii_alphabetic(),
            Self::Digit(d) => d <= 9,
            Self::Function(f) => (1..=24).contains(&f),
            Self::Space => true,
        }
    }

    pub fn is_printable_text_key(self) -> bool {
        matches!(self, Self::Letter(_) | Self::Digit(_))
    }
}

/// Modifier mask for a chord hotkey.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ComboModifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub meta: bool,
}

impl ComboModifiers {
    pub const NONE: Self = Self {
        ctrl: false,
        alt: false,
        shift: false,
        meta: false,
    };

    pub const fn new(ctrl: bool, alt: bool, shift: bool, meta: bool) -> Self {
        Self {
            ctrl,
            alt,
            shift,
            meta,
        }
    }

    /// True if at least one non-Shift modifier (`Ctrl`, `Alt`/`Option`, or `Meta`/`Cmd`/`Win`)
    /// is present.
    pub const fn has_non_shift_modifier(self) -> bool {
        self.ctrl || self.alt || self.meta
    }
}

/// Voice trigger binding validated and enforced by the Host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VoiceHotkey {
    /// Suitable standalone modifier key (e.g. Right Option / Fn on macOS, Right Ctrl on Windows).
    SoloModifier(ModifierKey),
    /// Modifier chord + trigger key (must include a non-Shift modifier and pass validation).
    Chord {
        modifiers: ComboModifiers,
        key: TriggerKey,
    },
}

impl VoiceHotkey {
    pub fn chord(modifiers: ComboModifiers, key: TriggerKey) -> Self {
        Self::Chord {
            modifiers,
            key: key.normalized(),
        }
    }

    pub fn normalized(self) -> Self {
        match self {
            Self::SoloModifier(m) => Self::SoloModifier(m),
            Self::Chord { modifiers, key } => Self::Chord {
                modifiers,
                key: key.normalized(),
            },
        }
    }

    /// Canonical lowercase ASCII hotkey string (e.g. `"right_alt"`, `"ctrl+alt+space"`).
    pub fn to_canonical_string(self) -> String {
        match self.normalized() {
            Self::SoloModifier(m) => match m {
                ModifierKey::RightAlt => "right_alt".to_string(),
                ModifierKey::RightCtrl => "right_ctrl".to_string(),
                ModifierKey::RightMeta => "right_meta".to_string(),
                ModifierKey::Fn => "fn".to_string(),
                ModifierKey::LeftAlt => "left_alt".to_string(),
                ModifierKey::LeftCtrl => "left_ctrl".to_string(),
                ModifierKey::LeftMeta => "left_meta".to_string(),
                ModifierKey::LeftShift => "left_shift".to_string(),
                ModifierKey::RightShift => "right_shift".to_string(),
            },
            Self::Chord { modifiers, key } => {
                let mut out = String::new();
                if modifiers.ctrl {
                    out.push_str("ctrl+");
                }
                if modifiers.alt {
                    out.push_str("alt+");
                }
                if modifiers.shift {
                    out.push_str("shift+");
                }
                if modifiers.meta {
                    out.push_str("meta+");
                }
                match key {
                    TriggerKey::Letter(c) => out.push(c.to_ascii_lowercase()),
                    TriggerKey::Digit(d) => out.push(char::from(b'0' + d)),
                    TriggerKey::Function(n) => {
                        out.push('f');
                        out.push_str(&n.to_string());
                    }
                    TriggerKey::Space => out.push_str("space"),
                }
                out
            }
        }
    }
}

/// Reason why a proposed voice hotkey is rejected by Host policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HotkeyRejectReason {
    /// Trigger key is out of range or invalid.
    InvalidTriggerKey,
    /// Bare single character / key with no modifiers is forbidden.
    SingleKeyNotAllowed,
    /// Shift-only chord or Shift solo modifier is forbidden.
    ShiftOnlyNotAllowed,
    /// Modifier is not permitted as a standalone voice trigger on this OS.
    UnsuitableSoloModifier,
    /// Combination requires explicit user approval on the Host before activation.
    ComboNotApproved,
    /// Conflicts with a reserved OS / system shortcut.
    OsShortcutConflict,
    /// AltGr / Option combination can produce characters on the active layout.
    AltGrProducesText,
    /// Conflicts with CakCak's Vietnamese/English toggle hotkey or modifier chord.
    VeToggleConflict,
    /// Conflicts with another reserved application hotkey (e.g. converter / quick-convert).
    AppHotkeyConflict,
}

/// Host-side context used when validating a voice hotkey configuration or Agent proposal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotkeyValidationContext {
    pub os: HostOs,
    /// True when the active keyboard layout has an AltGr / Option text-producing layer
    /// (default `true` on macOS so `Option+<printable>` is rejected; dynamically detected via
    /// `WindowsLayoutMonitor` on Windows).
    pub layout_has_alt_gr: bool,
    /// Whether the user has explicitly approved this non-Shift combo on the Host.
    pub combo_approved: bool,
    /// Active CakCak V/E custom toggle hotkeys (e.g. `Alt+Z` / `Option+Z`).
    pub ve_toggle_hotkeys: Vec<VoiceHotkey>,
    /// Other reserved application hotkeys (e.g. `Ctrl+Shift+F6`, `Ctrl+Shift+F9`).
    pub reserved_app_hotkeys: Vec<VoiceHotkey>,
}

impl HotkeyValidationContext {
    pub fn for_os(os: HostOs) -> Self {
        Self::with_layout_alt_gr(os, matches!(os, HostOs::MacOs))
    }

    pub fn with_layout_alt_gr(os: HostOs, layout_has_alt_gr: bool) -> Self {
        Self {
            os,
            layout_has_alt_gr,
            combo_approved: true,
            ve_toggle_hotkeys: Vec::new(),
            reserved_app_hotkeys: Vec::new(),
        }
    }
}

/// Validate a proposed voice hotkey against OS, AltGr, V/E, approval, and app-conflict rules.
pub fn validate_voice_hotkey(
    hotkey: VoiceHotkey,
    ctx: &HotkeyValidationContext,
) -> Result<VoiceHotkey, HotkeyRejectReason> {
    let normalized = hotkey.normalized();

    match normalized {
        VoiceHotkey::SoloModifier(mod_key) => {
            if mod_key == ModifierKey::LeftShift
                || (mod_key == ModifierKey::RightShift && ctx.os != HostOs::Windows)
            {
                return Err(HotkeyRejectReason::ShiftOnlyNotAllowed);
            }
            if ctx.os == HostOs::Windows
                && mod_key == ModifierKey::RightAlt
                && ctx.layout_has_alt_gr
            {
                return Err(HotkeyRejectReason::AltGrProducesText);
            }
            if !is_suitable_solo_modifier(mod_key, ctx.os) {
                return Err(HotkeyRejectReason::UnsuitableSoloModifier);
            }
            if ctx
                .ve_toggle_hotkeys
                .iter()
                .any(|h| h.normalized() == normalized)
            {
                return Err(HotkeyRejectReason::VeToggleConflict);
            }
            if ctx
                .reserved_app_hotkeys
                .iter()
                .any(|h| h.normalized() == normalized)
            {
                return Err(HotkeyRejectReason::AppHotkeyConflict);
            }
            Ok(normalized)
        }
        VoiceHotkey::Chord { modifiers, key } => {
            if !key.is_valid() {
                return Err(HotkeyRejectReason::InvalidTriggerKey);
            }
            if !modifiers.has_non_shift_modifier() {
                if modifiers.shift {
                    return Err(HotkeyRejectReason::ShiftOnlyNotAllowed);
                }
                return Err(HotkeyRejectReason::SingleKeyNotAllowed);
            }
            if !ctx.combo_approved {
                return Err(HotkeyRejectReason::ComboNotApproved);
            }
            if is_os_reserved_chord(ctx.os, modifiers, key) {
                return Err(HotkeyRejectReason::OsShortcutConflict);
            }
            if ctx
                .ve_toggle_hotkeys
                .iter()
                .any(|h| h.normalized() == normalized)
            {
                return Err(HotkeyRejectReason::VeToggleConflict);
            }
            if ctx
                .reserved_app_hotkeys
                .iter()
                .any(|h| h.normalized() == normalized)
            {
                return Err(HotkeyRejectReason::AppHotkeyConflict);
            }
            if is_alt_gr_text_combo(ctx.os, ctx.layout_has_alt_gr, modifiers, key) {
                return Err(HotkeyRejectReason::AltGrProducesText);
            }
            Ok(normalized)
        }
    }
}

fn is_suitable_solo_modifier(key: ModifierKey, os: HostOs) -> bool {
    match os {
        HostOs::MacOs => matches!(
            key,
            ModifierKey::RightAlt
                | ModifierKey::RightMeta
                | ModifierKey::RightCtrl
                | ModifierKey::Fn
        ),
        HostOs::Windows => matches!(
            key,
            ModifierKey::RightCtrl | ModifierKey::RightAlt | ModifierKey::RightShift
        ),
    }
}

fn is_alt_gr_text_combo(
    os: HostOs,
    layout_has_alt_gr: bool,
    modifiers: ComboModifiers,
    key: TriggerKey,
) -> bool {
    if !layout_has_alt_gr || !key.is_printable_text_key() {
        return false;
    }
    match os {
        // On Windows, AltGr is reported as Ctrl + Alt.
        HostOs::Windows => modifiers.ctrl && modifiers.alt && !modifiers.meta,
        // On macOS, Option + printable key produces diacritics/symbols on standard layouts.
        HostOs::MacOs => modifiers.alt && !modifiers.ctrl && !modifiers.meta,
    }
}

const WIN_CTRL_ESSENTIAL: &str = "ACVXYZ";
const WIN_META_RESERVED: &str = "ACDEGHIKLMPRSVWX";
const MAC_META_ESSENTIAL: &str = "ACHMQVWXZ";
const MAC_CTRL_RESERVED: &str = "CDZ";
const MAC_OPT_DEAD_KEYS: &str = "EINU";

fn is_os_reserved_chord(os: HostOs, m: ComboModifiers, key: TriggerKey) -> bool {
    let key = key.normalized();
    match os {
        HostOs::Windows => {
            // Essential clipboard / editing shortcuts (Ctrl + A/C/V/X/Y/Z) and IME Ctrl+Space.
            if m.ctrl && !m.alt && !m.shift && !m.meta {
                return match key {
                    TriggerKey::Letter(c) => WIN_CTRL_ESSENTIAL.contains(c),
                    TriggerKey::Space => true,
                    _ => false,
                };
            }
            // Alt+F4 (close window) and Alt+Space (window menu).
            if m.alt
                && !m.ctrl
                && !m.shift
                && !m.meta
                && matches!(key, TriggerKey::Function(4) | TriggerKey::Space)
            {
                return true;
            }
            // Windows key shell shortcuts.
            if m.meta && !m.ctrl && !m.alt {
                return match key {
                    TriggerKey::Letter(c) => WIN_META_RESERVED.contains(c),
                    TriggerKey::Space => true,
                    _ => false,
                };
            }
            false
        }
        HostOs::MacOs => {
            // Essential Command shortcuts + Spotlight.
            if m.meta && !m.ctrl && !m.alt && !m.shift {
                return match key {
                    TriggerKey::Letter(c) => MAC_META_ESSENTIAL.contains(c),
                    TriggerKey::Space => true,
                    _ => false,
                };
            }
            // Lock screen (Ctrl+Cmd+Q) and emoji picker (Ctrl+Cmd+Space).
            if m.ctrl
                && m.meta
                && !m.alt
                && !m.shift
                && matches!(key, TriggerKey::Letter('Q') | TriggerKey::Space)
            {
                return true;
            }
            // Input source switch (Ctrl+Space) and terminal signals (Ctrl+C/D/Z).
            if m.ctrl && !m.alt && !m.shift && !m.meta {
                return match key {
                    TriggerKey::Letter(c) => MAC_CTRL_RESERVED.contains(c),
                    TriggerKey::Space => true,
                    _ => false,
                };
            }
            // Screenshot shortcuts (Cmd+Shift+3/4/5).
            if m.meta && m.shift && !m.ctrl && !m.alt && matches!(key, TriggerKey::Digit(3..=5)) {
                return true;
            }
            // US/ABC Option dead keys.
            if m.alt && !m.ctrl && !m.shift && !m.meta {
                return matches!(key, TriggerKey::Letter(c) if MAC_OPT_DEAD_KEYS.contains(c));
            }
            false
        }
    }
}

/// Abstract physical key classification fed into `HotkeyTracker`.
///
/// Ordinary typed keys are represented solely as `Other` so the policy layer never records or
/// retains user keystrokes when tracking activity epochs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PolicyKey {
    Modifier(ModifierKey),
    Trigger(TriggerKey),
    Escape,
    /// Any non-hotkey ordinary key (identity intentionally omitted for privacy).
    Other,
}

/// Normalized keyboard event delivered from an OS hook into the hotkey tracker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawKeyEvent {
    pub key: PolicyKey,
    pub pressed: bool,
    pub is_repeat: bool,
    pub modifiers: ModifierState,
    pub origin: EventOrigin,
    /// True only when this physical keystroke actually traverses the AltGr layer (Windows fake
    /// `LCtrl` scan `0x21D`, `RightAlt` on an AltGr layout, or physical `Ctrl+Alt` on an AltGr
    /// layout). Distinct from static [`HotkeyValidationContext::layout_has_alt_gr`].
    pub alt_gr_active: bool,
}

impl RawKeyEvent {
    pub const fn new(
        key: PolicyKey,
        pressed: bool,
        is_repeat: bool,
        modifiers: ModifierState,
        origin: EventOrigin,
        alt_gr_active: bool,
    ) -> Self {
        Self {
            key,
            pressed,
            is_repeat,
            modifiers,
            origin,
            alt_gr_active,
        }
    }

    pub const fn is_alt_gr_active(self) -> bool {
        self.alt_gr_active
    }

    pub const fn with_alt_gr_active(mut self, alt_gr_active: bool) -> Self {
        self.alt_gr_active = alt_gr_active;
        self
    }
}

/// Non-blocking signal emitted by the hook callback into the bounded Host queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HotkeySignal {
    PttDown,
    PttUp,
    TogglePressed,
    EscapePressed,
    /// Real user keyboard input outside session-control keys (key content is never stored).
    UserKeyActivity,
}

/// Immediate return instruction for the OS keyboard hook callback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookCallbackDecision {
    /// Event originated from our own keyboard or voice injection; ignore completely.
    IgnoreSelfInjected,
    /// Let the event proceed to the keyboard engine / target app.
    PassThrough,
    /// Let modifier release reach the OS so modifiers do not stick, while instructing CakCak not
    /// to trigger a V/E modifier-chord toggle.
    PassThroughSuppressVeToggle,
    /// Swallow the keystroke so it does not reach the target app.
    Swallow {
        /// When true, CakCak must suppress V/E modifier-chord toggling on release.
        suppress_ve_modifier_toggle: bool,
    },
    /// Bounded queue overflowed; cancel any active session safely without blocking the hook.
    QueueOverflowCancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RightShiftState {
    Idle,
    Candidate,
    Disqualified,
    PttActive,
}

/// Tracks physical hotkey down/up pairs, suppresses repeats, ignores self-injected events, and
/// emits non-blocking signals into a bounded queue.
#[derive(Debug, Clone)]
pub struct HotkeyTracker {
    hotkey: VoiceHotkey,
    mode: ActivationMode,
    active_down: bool,
    consumed_trigger_up: bool,
    suppress_ve_on_release: bool,
    right_shift: RightShiftState,
}

impl HotkeyTracker {
    pub fn new(hotkey: VoiceHotkey, mode: ActivationMode) -> Self {
        Self {
            hotkey: hotkey.normalized(),
            mode,
            active_down: false,
            consumed_trigger_up: false,
            suppress_ve_on_release: false,
            right_shift: RightShiftState::Idle,
        }
    }

    pub fn hotkey(&self) -> VoiceHotkey {
        self.hotkey
    }

    pub fn mode(&self) -> ActivationMode {
        self.mode
    }

    pub fn is_active_down(&self) -> bool {
        self.active_down
    }

    pub fn should_suppress_ve_modifier_toggle(&self) -> bool {
        self.suppress_ve_on_release
    }

    /// Update validated hotkey and mode, resetting in-flight key state.
    pub fn reconfigure(&mut self, hotkey: VoiceHotkey, mode: ActivationMode) {
        self.hotkey = hotkey.normalized();
        self.mode = mode;
        self.active_down = false;
        self.consumed_trigger_up = false;
        self.suppress_ve_on_release = false;
        self.right_shift = RightShiftState::Idle;
    }

    /// Clear pressed state on hook loss, reinstall, sleep, or lock.
    /// Returns `true` if a key-down was active (indicating a lost key-up).
    pub fn reset_on_hook_reset(&mut self) -> bool {
        let had_active_down = self.active_down;
        self.active_down = false;
        self.consumed_trigger_up = false;
        self.suppress_ve_on_release = false;
        self.right_shift = RightShiftState::Idle;
        had_active_down
    }

    // Disqualify a pending RightShift press when a pointer event happens (e.g. Shift+click).
    pub fn note_pointer_activity(&mut self) {
        if self.right_shift == RightShiftState::Candidate {
            self.right_shift = RightShiftState::Disqualified;
        }
    }

    /// Evaluate a single key event and push any resulting `HotkeySignal` into `queue` without
    /// blocking. If `queue` is full, immediately returns `HookCallbackDecision::QueueOverflowCancel`.
    pub fn handle_key_event(
        &mut self,
        event: RawKeyEvent,
        session_active: bool,
        queue: &mut BoundedSignalQueue<HotkeySignal>,
    ) -> HookCallbackDecision {
        // Never react to events injected by either our keyboard engine or voice injector.
        if event.origin.is_self_injected() {
            return HookCallbackDecision::IgnoreSelfInjected;
        }

        // Only physical hardware input may trigger hotkeys, cancel via Escape, emit signals, or
        // mutate tracker state. External synthetic events pass through untouched.
        if event.origin != EventOrigin::Physical {
            return HookCallbackDecision::PassThrough;
        }

        // Escape cancels an active voice session before CakCak EscRestore (including while the
        // PTT hotkey modifier is still held), but passes through untouched outside a session.
        if matches!(event.key, PolicyKey::Escape) {
            if event.pressed && self.right_shift == RightShiftState::Candidate {
                self.right_shift = RightShiftState::Disqualified;
            }
            let allowed_escape = !event.modifiers.any_held() || self.active_down;
            if event.pressed && !event.is_repeat && allowed_escape && session_active {
                return push_or_overflow(
                    queue,
                    HotkeySignal::EscapePressed,
                    HookCallbackDecision::Swallow {
                        suppress_ve_modifier_toggle: false,
                    },
                );
            }
            return HookCallbackDecision::PassThrough;
        }

        match self.hotkey {
            VoiceHotkey::SoloModifier(ModifierKey::RightShift) => {
                self.handle_right_shift(event, queue)
            }
            VoiceHotkey::SoloModifier(target_mod) => {
                self.handle_solo_modifier(target_mod, event, queue)
            }
            VoiceHotkey::Chord {
                modifiers: required_mods,
                key: required_key,
            } => self.handle_chord(required_mods, required_key, event, queue),
        }
    }

    // RightShift stays PassThrough so normal typing, selection, and V/E toggles still work.
    fn handle_right_shift(
        &mut self,
        event: RawKeyEvent,
        queue: &mut BoundedSignalQueue<HotkeySignal>,
    ) -> HookCallbackDecision {
        let other_mods = event.alt_gr_active
            || event.modifiers.alt_gr
            || event
                .modifiers
                .other_modifiers_held(ModifierKey::RightShift);
        match event.key {
            PolicyKey::Modifier(ModifierKey::RightShift) => {
                if event.pressed {
                    if event.is_repeat {
                        if self.right_shift == RightShiftState::Candidate {
                            match self.mode {
                                ActivationMode::PushToTalk => {
                                    if other_mods {
                                        self.right_shift = RightShiftState::Disqualified;
                                    } else {
                                        self.right_shift = RightShiftState::PttActive;
                                        self.active_down = true;
                                        return push_or_overflow(
                                            queue,
                                            HotkeySignal::PttDown,
                                            HookCallbackDecision::PassThrough,
                                        );
                                    }
                                }
                                ActivationMode::Toggle => {
                                    self.right_shift = RightShiftState::Disqualified;
                                }
                            }
                        }
                        return HookCallbackDecision::PassThrough;
                    }
                    if self.right_shift != RightShiftState::PttActive {
                        self.right_shift = if other_mods {
                            RightShiftState::Disqualified
                        } else {
                            RightShiftState::Candidate
                        };
                    }
                    HookCallbackDecision::PassThrough
                } else {
                    let prev = self.right_shift;
                    self.right_shift = RightShiftState::Idle;
                    match prev {
                        RightShiftState::PttActive => {
                            self.active_down = false;
                            push_or_overflow(
                                queue,
                                HotkeySignal::PttUp,
                                HookCallbackDecision::PassThrough,
                            )
                        }
                        RightShiftState::Candidate if self.mode == ActivationMode::Toggle => {
                            if other_mods {
                                HookCallbackDecision::PassThrough
                            } else {
                                push_or_overflow(
                                    queue,
                                    HotkeySignal::TogglePressed,
                                    HookCallbackDecision::PassThrough,
                                )
                            }
                        }
                        RightShiftState::Candidate
                        | RightShiftState::Disqualified
                        | RightShiftState::Idle => HookCallbackDecision::PassThrough,
                    }
                }
            }
            PolicyKey::Modifier(_) => {
                if event.pressed && self.right_shift == RightShiftState::Candidate {
                    self.right_shift = RightShiftState::Disqualified;
                }
                HookCallbackDecision::PassThrough
            }
            PolicyKey::Trigger(_) | PolicyKey::Other => {
                if event.pressed && self.right_shift == RightShiftState::Candidate {
                    self.right_shift = RightShiftState::Disqualified;
                }
                if event.pressed && !event.is_repeat {
                    push_or_overflow(
                        queue,
                        HotkeySignal::UserKeyActivity,
                        HookCallbackDecision::PassThrough,
                    )
                } else {
                    HookCallbackDecision::PassThrough
                }
            }
            PolicyKey::Escape => HookCallbackDecision::PassThrough,
        }
    }

    fn handle_solo_modifier(
        &mut self,
        target_mod: ModifierKey,
        event: RawKeyEvent,
        queue: &mut BoundedSignalQueue<HotkeySignal>,
    ) -> HookCallbackDecision {
        match event.key {
            PolicyKey::Modifier(m) if m == target_mod => {
                if event.pressed {
                    if event.is_repeat {
                        return if self.active_down {
                            HookCallbackDecision::Swallow {
                                suppress_ve_modifier_toggle: true,
                            }
                        } else {
                            HookCallbackDecision::PassThrough
                        };
                    }
                    if event.alt_gr_active
                        || event.modifiers.alt_gr
                        || event.modifiers.other_modifiers_held(target_mod)
                    {
                        return HookCallbackDecision::PassThrough;
                    }
                    if !self.active_down {
                        self.active_down = true;
                        self.suppress_ve_on_release = true;
                        let sig = match self.mode {
                            ActivationMode::PushToTalk => HotkeySignal::PttDown,
                            ActivationMode::Toggle => HotkeySignal::TogglePressed,
                        };
                        return push_or_overflow(
                            queue,
                            sig,
                            HookCallbackDecision::Swallow {
                                suppress_ve_modifier_toggle: true,
                            },
                        );
                    }
                    HookCallbackDecision::Swallow {
                        suppress_ve_modifier_toggle: true,
                    }
                } else if self.active_down {
                    self.active_down = false;
                    self.suppress_ve_on_release = false;
                    let decision = HookCallbackDecision::Swallow {
                        suppress_ve_modifier_toggle: true,
                    };
                    if self.mode == ActivationMode::PushToTalk {
                        push_or_overflow(queue, HotkeySignal::PttUp, decision)
                    } else {
                        decision
                    }
                } else {
                    // Stray key-up without matching key-down: ignore cleanly.
                    HookCallbackDecision::PassThrough
                }
            }
            PolicyKey::Modifier(_) => HookCallbackDecision::PassThrough,
            PolicyKey::Trigger(_) | PolicyKey::Other => {
                if event.pressed && !event.is_repeat {
                    push_or_overflow(
                        queue,
                        HotkeySignal::UserKeyActivity,
                        HookCallbackDecision::PassThrough,
                    )
                } else {
                    HookCallbackDecision::PassThrough
                }
            }
            PolicyKey::Escape => HookCallbackDecision::PassThrough,
        }
    }

    fn handle_chord(
        &mut self,
        required_mods: ComboModifiers,
        required_key: TriggerKey,
        event: RawKeyEvent,
        queue: &mut BoundedSignalQueue<HotkeySignal>,
    ) -> HookCallbackDecision {
        match event.key {
            PolicyKey::Trigger(k) if k.normalized() == required_key => {
                if event.pressed {
                    if event.is_repeat {
                        return if self.active_down {
                            HookCallbackDecision::Swallow {
                                suppress_ve_modifier_toggle: true,
                            }
                        } else {
                            HookCallbackDecision::PassThrough
                        };
                    }
                    if event.alt_gr_active || event.modifiers.alt_gr {
                        return push_or_overflow(
                            queue,
                            HotkeySignal::UserKeyActivity,
                            HookCallbackDecision::PassThrough,
                        );
                    }
                    if event.modifiers.to_combo() == required_mods {
                        if !self.active_down {
                            self.active_down = true;
                            self.consumed_trigger_up = true;
                            self.suppress_ve_on_release = true;
                            let sig = match self.mode {
                                ActivationMode::PushToTalk => HotkeySignal::PttDown,
                                ActivationMode::Toggle => HotkeySignal::TogglePressed,
                            };
                            return push_or_overflow(
                                queue,
                                sig,
                                HookCallbackDecision::Swallow {
                                    suppress_ve_modifier_toggle: true,
                                },
                            );
                        }
                        return HookCallbackDecision::Swallow {
                            suppress_ve_modifier_toggle: true,
                        };
                    }
                    push_or_overflow(
                        queue,
                        HotkeySignal::UserKeyActivity,
                        HookCallbackDecision::PassThrough,
                    )
                } else if self.consumed_trigger_up {
                    self.consumed_trigger_up = false;
                    let suppress_ve = self.suppress_ve_on_release;
                    if !event.modifiers.any_held() {
                        self.suppress_ve_on_release = false;
                    }
                    let was_active = self.active_down;
                    self.active_down = false;
                    let decision = HookCallbackDecision::Swallow {
                        suppress_ve_modifier_toggle: suppress_ve,
                    };
                    if was_active && self.mode == ActivationMode::PushToTalk {
                        push_or_overflow(queue, HotkeySignal::PttUp, decision)
                    } else {
                        decision
                    }
                } else {
                    HookCallbackDecision::PassThrough
                }
            }
            PolicyKey::Modifier(_) => {
                if !event.pressed {
                    let suppress_ve = self.suppress_ve_on_release;
                    if !event.modifiers.any_held() {
                        self.suppress_ve_on_release = false;
                    }
                    if self.active_down && !event.modifiers.contains_required(required_mods) {
                        self.active_down = false;
                        let pass = if suppress_ve {
                            HookCallbackDecision::PassThroughSuppressVeToggle
                        } else {
                            HookCallbackDecision::PassThrough
                        };
                        if self.mode == ActivationMode::PushToTalk {
                            return push_or_overflow(queue, HotkeySignal::PttUp, pass);
                        }
                        return pass;
                    }
                    if suppress_ve {
                        return HookCallbackDecision::PassThroughSuppressVeToggle;
                    }
                }
                HookCallbackDecision::PassThrough
            }
            PolicyKey::Trigger(_) | PolicyKey::Other => {
                if event.pressed && !event.is_repeat {
                    push_or_overflow(
                        queue,
                        HotkeySignal::UserKeyActivity,
                        HookCallbackDecision::PassThrough,
                    )
                } else {
                    HookCallbackDecision::PassThrough
                }
            }
            PolicyKey::Escape => HookCallbackDecision::PassThrough,
        }
    }
}

fn push_or_overflow(
    queue: &mut BoundedSignalQueue<HotkeySignal>,
    signal: HotkeySignal,
    ok_decision: HookCallbackDecision,
) -> HookCallbackDecision {
    match queue.try_push(signal) {
        Ok(()) => ok_decision,
        Err(_) => HookCallbackDecision::QueueOverflowCancel,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw_event(
        key: PolicyKey,
        pressed: bool,
        modifiers: ModifierState,
        origin: EventOrigin,
    ) -> RawKeyEvent {
        RawKeyEvent::new(key, pressed, false, modifiers, origin, false)
    }

    #[test]
    fn external_synthetic_events_pass_through_for_solo_modifier_and_escape() {
        let mut tracker = HotkeyTracker::new(
            VoiceHotkey::SoloModifier(ModifierKey::RightAlt),
            ActivationMode::PushToTalk,
        );
        let mut queue = BoundedSignalQueue::new(4);

        // Synthetic trigger down, Escape, and ordinary keys must pass through without signals
        // or tracker state mutation.
        assert_eq!(
            tracker.handle_key_event(
                raw_event(
                    PolicyKey::Modifier(ModifierKey::RightAlt),
                    true,
                    ModifierState::NONE,
                    EventOrigin::ExternalSynthetic,
                ),
                false,
                &mut queue,
            ),
            HookCallbackDecision::PassThrough
        );
        assert_eq!(
            tracker.handle_key_event(
                raw_event(
                    PolicyKey::Escape,
                    true,
                    ModifierState::NONE,
                    EventOrigin::ExternalSynthetic,
                ),
                true,
                &mut queue,
            ),
            HookCallbackDecision::PassThrough
        );
        assert_eq!(
            tracker.handle_key_event(
                raw_event(
                    PolicyKey::Other,
                    true,
                    ModifierState::NONE,
                    EventOrigin::ExternalSynthetic,
                ),
                true,
                &mut queue,
            ),
            HookCallbackDecision::PassThrough
        );
        assert!(queue.is_empty());
        assert!(!tracker.is_active_down());
        assert!(!tracker.should_suppress_ve_modifier_toggle());

        // Physical press activates PTT; synthetic release or Escape must not clear held state.
        assert_eq!(
            tracker.handle_key_event(
                raw_event(
                    PolicyKey::Modifier(ModifierKey::RightAlt),
                    true,
                    ModifierState::NONE,
                    EventOrigin::Physical,
                ),
                false,
                &mut queue,
            ),
            HookCallbackDecision::Swallow {
                suppress_ve_modifier_toggle: true,
            }
        );
        assert_eq!(queue.pop(), Some(HotkeySignal::PttDown));
        assert!(tracker.is_active_down());
        assert!(tracker.should_suppress_ve_modifier_toggle());

        assert_eq!(
            tracker.handle_key_event(
                raw_event(
                    PolicyKey::Modifier(ModifierKey::RightAlt),
                    false,
                    ModifierState::NONE,
                    EventOrigin::ExternalSynthetic,
                ),
                true,
                &mut queue,
            ),
            HookCallbackDecision::PassThrough
        );
        assert_eq!(
            tracker.handle_key_event(
                raw_event(
                    PolicyKey::Escape,
                    true,
                    ModifierState {
                        r_alt: true,
                        ..ModifierState::NONE
                    },
                    EventOrigin::ExternalSynthetic,
                ),
                true,
                &mut queue,
            ),
            HookCallbackDecision::PassThrough
        );
        assert!(queue.is_empty());
        assert!(tracker.is_active_down());
        assert!(tracker.should_suppress_ve_modifier_toggle());

        // Physical release finishes PTT cleanly.
        assert_eq!(
            tracker.handle_key_event(
                raw_event(
                    PolicyKey::Modifier(ModifierKey::RightAlt),
                    false,
                    ModifierState::NONE,
                    EventOrigin::Physical,
                ),
                true,
                &mut queue,
            ),
            HookCallbackDecision::Swallow {
                suppress_ve_modifier_toggle: true,
            }
        );
        assert_eq!(queue.pop(), Some(HotkeySignal::PttUp));
        assert!(!tracker.is_active_down());
        assert!(!tracker.should_suppress_ve_modifier_toggle());

        // Toggle mode also ignores synthetic triggers.
        tracker.reconfigure(
            VoiceHotkey::SoloModifier(ModifierKey::RightAlt),
            ActivationMode::Toggle,
        );
        assert_eq!(
            tracker.handle_key_event(
                raw_event(
                    PolicyKey::Modifier(ModifierKey::RightAlt),
                    true,
                    ModifierState::NONE,
                    EventOrigin::ExternalSynthetic,
                ),
                false,
                &mut queue,
            ),
            HookCallbackDecision::PassThrough
        );
        assert!(queue.is_empty());
        assert!(!tracker.is_active_down());
    }

    #[test]
    fn external_synthetic_events_pass_through_for_chord_without_clearing_state() {
        let mut tracker = HotkeyTracker::new(
            VoiceHotkey::chord(
                ComboModifiers::new(true, true, false, false),
                TriggerKey::Letter('v'),
            ),
            ActivationMode::PushToTalk,
        );
        let mut queue = BoundedSignalQueue::new(4);
        let chord_mods = ModifierState {
            l_ctrl: true,
            l_alt: true,
            ..ModifierState::NONE
        };

        assert_eq!(
            tracker.handle_key_event(
                raw_event(
                    PolicyKey::Trigger(TriggerKey::Letter('v')),
                    true,
                    chord_mods,
                    EventOrigin::ExternalSynthetic,
                ),
                false,
                &mut queue,
            ),
            HookCallbackDecision::PassThrough
        );
        assert!(queue.is_empty());
        assert!(!tracker.is_active_down());

        assert_eq!(
            tracker.handle_key_event(
                raw_event(
                    PolicyKey::Trigger(TriggerKey::Letter('v')),
                    true,
                    chord_mods,
                    EventOrigin::Physical,
                ),
                false,
                &mut queue,
            ),
            HookCallbackDecision::Swallow {
                suppress_ve_modifier_toggle: true,
            }
        );
        assert_eq!(queue.pop(), Some(HotkeySignal::PttDown));
        assert!(tracker.is_active_down());
        assert!(tracker.should_suppress_ve_modifier_toggle());

        // Synthetic trigger-up and modifier-up must pass through without releasing physical chord.
        assert_eq!(
            tracker.handle_key_event(
                raw_event(
                    PolicyKey::Trigger(TriggerKey::Letter('v')),
                    false,
                    ModifierState::NONE,
                    EventOrigin::ExternalSynthetic,
                ),
                true,
                &mut queue,
            ),
            HookCallbackDecision::PassThrough
        );
        assert_eq!(
            tracker.handle_key_event(
                raw_event(
                    PolicyKey::Modifier(ModifierKey::LeftCtrl),
                    false,
                    ModifierState::NONE,
                    EventOrigin::ExternalSynthetic,
                ),
                true,
                &mut queue,
            ),
            HookCallbackDecision::PassThrough
        );
        assert!(queue.is_empty());
        assert!(tracker.is_active_down());
        assert!(tracker.should_suppress_ve_modifier_toggle());

        // Physical trigger-up ends the held chord cleanly.
        assert_eq!(
            tracker.handle_key_event(
                raw_event(
                    PolicyKey::Trigger(TriggerKey::Letter('v')),
                    false,
                    ModifierState::NONE,
                    EventOrigin::Physical,
                ),
                true,
                &mut queue,
            ),
            HookCallbackDecision::Swallow {
                suppress_ve_modifier_toggle: true,
            }
        );
        assert_eq!(queue.pop(), Some(HotkeySignal::PttUp));
        assert!(!tracker.is_active_down());
        assert!(!tracker.should_suppress_ve_modifier_toggle());
    }

    #[test]
    fn external_synthetic_does_not_overflow_queue_while_physical_escape_works() {
        let mut tracker = HotkeyTracker::new(
            VoiceHotkey::SoloModifier(ModifierKey::RightAlt),
            ActivationMode::PushToTalk,
        );
        let mut queue = BoundedSignalQueue::new(1);
        assert!(queue.try_push(HotkeySignal::UserKeyActivity).is_ok());

        for key in [
            PolicyKey::Escape,
            PolicyKey::Modifier(ModifierKey::RightAlt),
            PolicyKey::Other,
        ] {
            assert_eq!(
                tracker.handle_key_event(
                    raw_event(
                        key,
                        true,
                        ModifierState::NONE,
                        EventOrigin::ExternalSynthetic
                    ),
                    true,
                    &mut queue,
                ),
                HookCallbackDecision::PassThrough
            );
        }
        assert_eq!(queue.dropped_count(), 0);
        assert!(!queue.overflow_latched());

        assert_eq!(
            tracker.handle_key_event(
                raw_event(
                    PolicyKey::Escape,
                    true,
                    ModifierState::NONE,
                    EventOrigin::KeyboardInjected,
                ),
                true,
                &mut queue,
            ),
            HookCallbackDecision::IgnoreSelfInjected
        );

        assert_eq!(queue.pop(), Some(HotkeySignal::UserKeyActivity));
        assert_eq!(
            tracker.handle_key_event(
                raw_event(
                    PolicyKey::Escape,
                    true,
                    ModifierState::NONE,
                    EventOrigin::Physical
                ),
                true,
                &mut queue,
            ),
            HookCallbackDecision::Swallow {
                suppress_ve_modifier_toggle: false,
            }
        );
        assert_eq!(queue.pop(), Some(HotkeySignal::EscapePressed));
    }
}

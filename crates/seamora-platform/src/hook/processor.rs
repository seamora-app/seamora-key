use std::collections::HashSet;

use seamora_core::converter::{self, Charset};
use seamora_core::engine::Engine;
use seamora_core::model::{DateTimeSnapshot, expand_shortcut_value};
use seamora_core::settings::Options;
use seamora_core::viet::{Edit, InputMethod};
use seamora_input_os::{EventMarkerKind, VoiceResetSignal};
use unicode_segmentation::UnicodeSegmentation;

/// How the active target editor handles a single Backspace key on decomposed Unicode NFD clusters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NfdBackspaceMode {
    /// 1 Backspace deletes 1 extended grapheme cluster (macOS default; Chromium/Firefox/Electron).
    #[default]
    GraphemeCluster,
    /// 1 Backspace deletes 1 Unicode scalar / combining mark (Win32 Edit, RichEdit, Word, Scintilla).
    UnicodeScalar,
}

/// Compute the minimal editor replacement edit for `old_text -> new_text` respecting how the
/// active editor deletes decomposed Unicode NFD combining-mark clusters.
pub fn edit_for_encoding(
    old_text: &str,
    new_text: &str,
    encoding: Charset,
    nfd_mode: NfdBackspaceMode,
) -> Edit {
    if encoding != Charset::UnicodeNfd || nfd_mode == NfdBackspaceMode::UnicodeScalar {
        return Edit::between(old_text, new_text);
    }
    // Pure suffix append (e.g. `a` -> `a\u{0301}`) needs 0 Backspaces in all editors.
    if let Some(suffix) = new_text.strip_prefix(old_text) {
        return Edit::new(0, suffix);
    }
    let old_g: Vec<&str> = old_text.graphemes(true).collect();
    let new_g: Vec<&str> = new_text.graphemes(true).collect();
    let mut k = 0;
    while k < old_g.len() && k < new_g.len() && old_g[k] == new_g[k] {
        k += 1;
    }
    Edit {
        delete: old_g.len() - k,
        insert: new_g[k..].concat(),
    }
}

/// US-ANSI punctuation keys that act as word boundaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PunctKey {
    Period,
    Comma,
    Semicolon,
    Slash,
    Quote,
    Minus,
    Equal,
    Backslash,
    Grave,
}

impl PunctKey {
    pub fn to_char(self, shift: bool) -> char {
        match (self, shift) {
            (PunctKey::Period, false) => '.',
            (PunctKey::Period, true) => '>',
            (PunctKey::Comma, false) => ',',
            (PunctKey::Comma, true) => '<',
            (PunctKey::Semicolon, false) => ';',
            (PunctKey::Semicolon, true) => ':',
            (PunctKey::Slash, false) => '/',
            (PunctKey::Slash, true) => '?',
            (PunctKey::Quote, false) => '\'',
            (PunctKey::Quote, true) => '"',
            (PunctKey::Minus, false) => '-',
            (PunctKey::Minus, true) => '_',
            (PunctKey::Equal, false) => '=',
            (PunctKey::Equal, true) => '+',
            (PunctKey::Backslash, false) => '\\',
            (PunctKey::Backslash, true) => '|',
            (PunctKey::Grave, false) => '`',
            (PunctKey::Grave, true) => '~',
        }
    }
}

/// OS-agnostic logical key representation fed into `HookProcessor`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LogicalKey {
    Letter(u8),   // b'A'..=b'Z'
    Digit(u8),    // b'0'..=b'9'
    LeftBracket,  // '[' / '{'
    RightBracket, // ']' / '}'
    Punctuation(PunctKey),
    /// Layout-translated printable punctuation/symbol character (e.g. UK `£`/`"`/`@`, Dvorak punctuation).
    PunctChar(char),
    Space,
    Enter,
    Tab,
    Escape,
    Backspace,
    LShift,
    RShift,
    LCtrl,
    RCtrl,
    LAlt,
    RAlt,
    LMeta,
    RMeta,
    CapsLock,
    Other(u32),
}

impl LogicalKey {
    pub fn is_modifier(self) -> bool {
        matches!(
            self,
            LogicalKey::LShift
                | LogicalKey::RShift
                | LogicalKey::LCtrl
                | LogicalKey::RCtrl
                | LogicalKey::LAlt
                | LogicalKey::RAlt
                | LogicalKey::LMeta
                | LogicalKey::RMeta
        )
    }
}

/// Normalized keyboard event delivered by the OS hook adapter.
#[derive(Debug, Clone, Copy)]
pub struct KeyInput {
    pub key: LogicalKey,
    pub raw_code: u32,
    pub pressed: bool,
    pub shift_down: bool,
    pub caps_lock_on: bool,
    pub ctrl_down: bool,
    pub alt_down: bool,
    /// Win key on Windows, Command (⌘) key on macOS.
    pub meta_down: bool,
}

/// Trailing key/character appended atomically after an injected text replacement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrailingAction {
    None,
    /// Append a printable Unicode character at the end of `edit.insert` (Space, '.', ',', '!', ...).
    Char(char),
    /// Append a hardware KeyDown+KeyUp event at the end of the batch (Enter or Tab) so OS event
    /// ordering never delivers Enter/Tab before the replacement Backspaces.
    HardwareKey(LogicalKey),
}

/// Action returned by `HookProcessor` for the OS hook adapter to perform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookAction {
    /// Let the OS deliver the original keystroke unmodified.
    PassThrough,
    /// Swallow the keystroke (do not deliver to target app).
    Swallow,
    /// Modifier chord release or plain Caps Lock press: toggle Vietnamese/English mode.
    ToggleMode,
    /// Swallow the keystroke and inject the minimal replacement edit (+ optional trailing action).
    Inject {
        edit: Edit,
        trailing: TrailingAction,
    },
}

fn shifted_digit_char(d: u8) -> Option<char> {
    match d {
        b'1' => Some('!'),
        b'2' => Some('@'),
        b'3' => Some('#'),
        b'4' => Some('$'),
        b'5' => Some('%'),
        b'6' => Some('^'),
        b'7' => Some('&'),
        b'8' => Some('*'),
        b'9' => Some('('),
        b'0' => Some(')'),
        _ => None,
    }
}

fn boundary_action(
    key: LogicalKey,
    shift: bool,
    method: InputMethod,
) -> Option<(char, TrailingAction)> {
    match key {
        LogicalKey::Space => Some((' ', TrailingAction::Char(' '))),
        LogicalKey::Enter => Some(('\n', TrailingAction::HardwareKey(LogicalKey::Enter))),
        LogicalKey::Tab => Some(('\t', TrailingAction::HardwareKey(LogicalKey::Tab))),
        LogicalKey::Punctuation(p) => {
            let ch = p.to_char(shift);
            Some((ch, TrailingAction::Char(ch)))
        }
        LogicalKey::PunctChar(ch) => Some((ch, TrailingAction::Char(ch))),
        LogicalKey::LeftBracket if method != InputMethod::Telex => {
            let ch = if shift { '{' } else { '[' };
            Some((ch, TrailingAction::Char(ch)))
        }
        LogicalKey::RightBracket if method != InputMethod::Telex => {
            let ch = if shift { '}' } else { ']' };
            Some((ch, TrailingAction::Char(ch)))
        }
        LogicalKey::Digit(d) if shift => {
            let ch = shifted_digit_char(d)?;
            Some((ch, TrailingAction::Char(ch)))
        }
        LogicalKey::Digit(d) if !shift && method != InputMethod::Vni => {
            let ch = d as char;
            Some((ch, TrailingAction::Char(ch)))
        }
        _ => None,
    }
}

/// Tracks an active physical Caps Lock press so OS key auto-repeats and the matching key-up
/// follow the same disposition as the initial key-down, even across `options_gen` bumps or
/// modifier rollover.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum CapsLockPressState {
    #[default]
    Idle,
    /// Plain Caps Lock press toggled VN/EN; swallow subsequent auto-repeats and matching key-up.
    SwallowedToggle,
    /// Caps Lock press passed through (e.g. `Shift+Caps Lock` or option disabled); keep passing
    /// through auto-repeats and matching key-up even if Shift is lifted or the option changes.
    PassedThrough,
}

/// Platform-independent state machine for keyboard hooks, modifier toggle chords,
/// consumed-key release swallowing, and word boundary handling.
pub struct HookProcessor {
    engine: Engine,
    /// Exact encoded string currently displayed for the active word in the target app (P0.1).
    emitted_word: String,
    /// Lightweight ASCII word buffer for English-mode text shortcut expansion (P1.4).
    en_macro_word: String,
    /// Most recent raw word restored via `EscRestore`, ready for UI quick-add to personal dictionary (P1.5).
    last_esc_restored: Option<String>,
    /// Active physical Caps Lock press pairing (P1.2).
    caps_state: CapsLockPressState,
    down_mods: HashSet<LogicalKey>,
    consumed: HashSet<u32>,
    last_options_gen: u64,
    last_encoding: Option<Charset>,
    /// 0 = none, 1 = L-Shift + R-Shift, 2 = Ctrl + Shift (toggles only on release)
    chord: u8,
    chord_invalid: bool,
    /// Armed when voice text is emitted or about to be pasted so `reset_word()` is guaranteed to
    /// run before the next real keystroke even if paste does not pass through the keyboard hook.
    voice_reset_pending: bool,
}

impl Default for HookProcessor {
    fn default() -> Self {
        Self::new()
    }
}

fn apply_edit_to_str(base: &str, edit: &Edit) -> String {
    let chars: Vec<char> = base.chars().collect();
    let keep = chars.len().saturating_sub(edit.delete);
    let mut out: String = chars[..keep].iter().collect();
    out.push_str(&edit.insert);
    out
}

impl HookProcessor {
    pub fn new() -> Self {
        Self {
            engine: Engine::new(),
            emitted_word: String::new(),
            en_macro_word: String::new(),
            last_esc_restored: None,
            caps_state: CapsLockPressState::Idle,
            down_mods: HashSet::new(),
            consumed: HashSet::new(),
            last_options_gen: 0,
            last_encoding: None,
            chord: 0,
            chord_invalid: false,
            voice_reset_pending: false,
        }
    }

    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    #[cfg(feature = "dev-keylog")]
    pub fn dev_emitted_word(&self) -> &str {
        &self.emitted_word
    }

    #[cfg(feature = "dev-keylog")]
    pub fn dev_en_macro_word(&self) -> &str {
        &self.en_macro_word
    }

    /// Take the most recent word restored via `EscRestore` so the UI can offer 1-click whitelisting (P1.5).
    pub fn take_last_esc_restored(&mut self) -> Option<String> {
        self.last_esc_restored.take()
    }

    pub fn reset_word(&mut self) {
        self.engine.reset();
        self.emitted_word.clear();
        self.en_macro_word.clear();
        self.last_esc_restored = None;
    }

    /// Roll back active composition state and remove `raw_code` from `consumed` when a planned
    /// injection is aborted before any synthetic keystrokes are emitted, so the subsequent key-up
    /// passes through to the target application instead of being swallowed.
    pub fn cancel_consumed_key(&mut self, raw_code: u32) {
        self.consumed.remove(&raw_code);
        self.reset_word();
    }

    /// Returns `true` when a pre-paste or voice word reset is pending for the next real keystroke.
    pub fn is_voice_reset_pending(&self) -> bool {
        self.voice_reset_pending
    }

    /// Arm an explicit pre-paste / pre-voice word reset so `reset_word()` is guaranteed to run
    /// before the next real keystroke, even when voice paste bypasses the keyboard hook.
    pub fn request_pre_paste_word_reset(&mut self) {
        self.voice_reset_pending = true;
        self.reset_word();
        if self.any_modifier_down() {
            self.chord = 0;
            self.chord_invalid = true;
        }
    }

    /// Record an observed synthetic event tagged with `VOICE_INJECTION_MARKER`.
    ///
    /// Voice-marked events never authorize any action; they reset the active typing word and arm a
    /// defensive reset before the next real keystroke.
    pub fn on_voice_event(&mut self) {
        self.request_pre_paste_word_reset();
    }

    /// Consume any cross-thread pre-paste / voice reset signal and arm the processor reset.
    pub fn sync_voice_reset_signal(&mut self, signal: &VoiceResetSignal) -> bool {
        if signal.take_pending() {
            self.request_pre_paste_word_reset();
            true
        } else {
            false
        }
    }

    fn consume_pending_voice_reset(&mut self) {
        if self.voice_reset_pending {
            self.voice_reset_pending = false;
            self.reset_word();
            if self.any_modifier_down() {
                self.chord = 0;
                self.chord_invalid = true;
            }
        }
    }

    /// Clear any latched physical Caps Lock press pairing (e.g. after hook reinstall or unlock
    /// where a key-up event may have been dropped).
    pub fn reset_caps_lock_state(&mut self) {
        self.caps_state = CapsLockPressState::Idle;
    }

    /// Rebuild modifier state and clear transient word/chord state after session unlock, wake, or stale-key drop.
    pub fn resync_modifiers(&mut self, active_mods: &[LogicalKey]) {
        self.down_mods.clear();
        for &m in active_mods {
            if m.is_modifier() {
                self.down_mods.insert(m);
            }
        }
        self.consumed.clear();
        self.engine.reset();
        self.emitted_word.clear();
        self.en_macro_word.clear();
        self.last_esc_restored = None;
        self.caps_state = CapsLockPressState::Idle;
        self.chord = 0;
        self.chord_invalid = self.any_modifier_down();
        self.voice_reset_pending = false;
    }

    /// Remove a stale modifier key reported as released by the OS.
    pub fn drop_stale_modifier(&mut self, key: LogicalKey) -> bool {
        if self.down_mods.remove(&key) {
            self.engine.reset();
            self.emitted_word.clear();
            self.en_macro_word.clear();
            if !self.any_modifier_down() {
                self.chord = 0;
                self.chord_invalid = false;
            }
            return true;
        }
        false
    }

    pub fn is_mod_down(&self, key: LogicalKey) -> bool {
        self.down_mods.contains(&key)
    }

    fn shift(&self) -> bool {
        self.down_mods.contains(&LogicalKey::LShift) || self.down_mods.contains(&LogicalKey::RShift)
    }

    fn ctrl(&self) -> bool {
        self.down_mods.contains(&LogicalKey::LCtrl) || self.down_mods.contains(&LogicalKey::RCtrl)
    }

    fn alt(&self) -> bool {
        self.down_mods.contains(&LogicalKey::LAlt) || self.down_mods.contains(&LogicalKey::RAlt)
    }

    fn meta(&self) -> bool {
        self.down_mods.contains(&LogicalKey::LMeta) || self.down_mods.contains(&LogicalKey::RMeta)
    }

    fn any_modifier_down(&self) -> bool {
        self.ctrl() || self.shift() || self.alt() || self.meta()
    }

    /// Call on mouse clicks or scroll wheel events to end the active word and invalidate Ctrl/Shift chords.
    pub fn on_mouse_event(&mut self) {
        self.engine.reset();
        self.emitted_word.clear();
        self.en_macro_word.clear();
        self.last_esc_restored = None;
        self.chord = 0;
        if self.ctrl() || self.shift() {
            self.chord_invalid = true;
        }
    }

    /// Invalidate any currently forming Ctrl+Shift or LShift+RShift mode-toggle chord until all
    /// held modifiers are released, without disturbing the active typing word.
    pub fn suppress_mode_chord(&mut self) {
        self.chord = 0;
        if self.any_modifier_down() {
            self.chord_invalid = true;
        }
    }

    /// Process a single normalized keyboard event (compatibility wrapper without explicit clock).
    pub fn handle_key(
        &mut self,
        input: KeyInput,
        options: &Options,
        options_gen: u64,
        target_allowed: bool,
    ) -> HookAction {
        self.handle_key_at(input, options, options_gen, target_allowed, 0, None)
    }

    /// Process a keyboard event tagged with an [`EventMarkerKind`] (compatibility wrapper without
    /// explicit clock).
    ///
    /// - [`EventMarkerKind::Keyboard`]: CakCak's own synthetic output; passes through without
    ///   resetting the active word or authorizing any action.
    /// - [`EventMarkerKind::Voice`]: Seamora Voice synthetic output; resets the word buffer and
    ///   arms a reset before the next real key, and always returns [`HookAction::PassThrough`]
    ///   (cannot authorize mode toggles, Caps Lock toggles, Esc restore, shortcuts, or injection).
    /// - [`EventMarkerKind::None`]: real unmarked keystroke; consumes any pending pre-paste or
    ///   voice reset before delegating to [`Self::handle_key_at`].
    pub fn handle_marked_key(
        &mut self,
        input: KeyInput,
        marker: EventMarkerKind,
        options: &Options,
        options_gen: u64,
        target_allowed: bool,
    ) -> HookAction {
        self.handle_marked_key_at(input, marker, options, options_gen, target_allowed, 0, None)
    }

    /// Process a keyboard event tagged with an [`EventMarkerKind`] with explicit monotonic clock
    /// and optional local date/time snapshot.
    #[allow(clippy::too_many_arguments)]
    pub fn handle_marked_key_at(
        &mut self,
        input: KeyInput,
        marker: EventMarkerKind,
        options: &Options,
        options_gen: u64,
        target_allowed: bool,
        now_ms: u64,
        now_dt: Option<DateTimeSnapshot>,
    ) -> HookAction {
        match marker {
            EventMarkerKind::Keyboard => HookAction::PassThrough,
            EventMarkerKind::Voice => {
                self.on_voice_event();
                HookAction::PassThrough
            }
            EventMarkerKind::None => {
                self.handle_key_at(input, options, options_gen, target_allowed, now_ms, now_dt)
            }
        }
    }

    /// Process a single normalized keyboard event with monotonic timestamp `now_ms` and optional
    /// local `now_dt` (for dynamic macro date/time tokens, P1.4).
    pub fn handle_key_at(
        &mut self,
        input: KeyInput,
        options: &Options,
        options_gen: u64,
        target_allowed: bool,
        now_ms: u64,
        now_dt: Option<DateTimeSnapshot>,
    ) -> HookAction {
        self.handle_key_at_with_encoding(
            input,
            options,
            options_gen,
            options.encoding,
            target_allowed,
            now_ms,
            now_dt,
        )
    }

    /// Process a single normalized keyboard event using an explicit effective output `encoding`
    /// (for per-application encoding overrides without mutating global [`Options`]).
    #[allow(clippy::too_many_arguments)]
    pub fn handle_key_at_with_encoding(
        &mut self,
        input: KeyInput,
        options: &Options,
        options_gen: u64,
        encoding: Charset,
        target_allowed: bool,
        now_ms: u64,
        now_dt: Option<DateTimeSnapshot>,
    ) -> HookAction {
        self.handle_key_at_with_encoding_and_nfd(
            input,
            options,
            options_gen,
            encoding,
            NfdBackspaceMode::GraphemeCluster,
            target_allowed,
            now_ms,
            now_dt,
        )
    }

    /// Process a single normalized keyboard event with explicit effective output `encoding` and
    /// target editor `nfd_mode` (grapheme-cluster vs scalar Backspace semantics for `UnicodeNfd`).
    #[allow(clippy::too_many_arguments)]
    pub fn handle_key_at_with_encoding_and_nfd(
        &mut self,
        input: KeyInput,
        options: &Options,
        options_gen: u64,
        encoding: Charset,
        nfd_mode: NfdBackspaceMode,
        target_allowed: bool,
        _now_ms: u64,
        now_dt: Option<DateTimeSnapshot>,
    ) -> HookAction {
        self.consume_pending_voice_reset();

        if self.last_options_gen != options_gen || self.last_encoding != Some(encoding) {
            self.last_options_gen = options_gen;
            self.last_encoding = Some(encoding);
            self.engine.reset();
            self.emitted_word.clear();
            self.en_macro_word.clear();
        }

        // Caps Lock mode toggle (P1.2, unified with macOS):
        // Plain Caps Lock toggles VN/EN immediately on key-down (regardless of hold duration),
        // while OS auto-repeats and the matching key-up are swallowed so real OS Caps Lock never
        // flips. Modifier + Caps Lock (e.g. Shift + Caps Lock) passes through untouched to toggle
        // real OS Caps Lock.
        if input.key == LogicalKey::CapsLock {
            match self.caps_state {
                CapsLockPressState::SwallowedToggle => {
                    if !input.pressed {
                        self.caps_state = CapsLockPressState::Idle;
                    }
                    return HookAction::Swallow;
                }
                CapsLockPressState::PassedThrough => {
                    if !input.pressed {
                        self.caps_state = CapsLockPressState::Idle;
                    }
                    return HookAction::PassThrough;
                }
                CapsLockPressState::Idle => {
                    if !input.pressed {
                        return HookAction::PassThrough;
                    }
                    let live_mod = input.shift_down
                        || input.ctrl_down
                        || input.alt_down
                        || input.meta_down
                        || self.any_modifier_down();
                    if options.caps_lock_toggle && !live_mod {
                        self.caps_state = CapsLockPressState::SwallowedToggle;
                        self.engine.reset();
                        self.emitted_word.clear();
                        self.en_macro_word.clear();
                        return HookAction::ToggleMode;
                    }
                    self.caps_state = CapsLockPressState::PassedThrough;
                    return HookAction::PassThrough;
                }
            }
        }

        // Modifier key press/release: handle L-Shift+R-Shift and Ctrl+Shift toggle chords.
        if input.key.is_modifier() {
            let was_down = self.down_mods.contains(&input.key);
            if input.pressed {
                self.down_mods.insert(input.key);
            } else {
                self.down_mods.remove(&input.key);
            }

            if self.alt() || self.meta() {
                self.chord = 0;
                self.chord_invalid = true;
            }
            if input.pressed && !was_down && !self.chord_invalid && !self.alt() && !self.meta() {
                if options.ctrl_shift && self.ctrl() && self.shift() {
                    self.chord = 2;
                } else if options.both_shift
                    && !self.ctrl()
                    && self.down_mods.contains(&LogicalKey::LShift)
                    && self.down_mods.contains(&LogicalKey::RShift)
                {
                    self.chord = 1;
                }
            }
            let mut toggled = false;
            if !input.pressed && self.chord != 0 && !self.chord_invalid {
                let ended = if self.chord == 1 {
                    !self.down_mods.contains(&LogicalKey::LShift)
                        || !self.down_mods.contains(&LogicalKey::RShift)
                } else {
                    !self.ctrl() || !self.shift()
                };
                if ended {
                    toggled = true;
                    self.engine.reset();
                    self.emitted_word.clear();
                    self.chord = 0;
                    self.chord_invalid = true;
                }
            }
            if !self.any_modifier_down() {
                self.chord = 0;
                self.chord_invalid = false;
            }
            if self.ctrl() || self.alt() || self.meta() {
                self.engine.reset();
                self.emitted_word.clear();
            }
            return if toggled {
                HookAction::ToggleMode
            } else {
                HookAction::PassThrough
            };
        }

        // Non-modifier key release: swallow only if its press was consumed by injection.
        if !input.pressed {
            return if self.consumed.remove(&input.raw_code) {
                HookAction::Swallow
            } else {
                HookAction::PassThrough
            };
        }

        let live_shift = input.shift_down || self.shift();
        let live_ctrl = input.ctrl_down || self.ctrl();
        let live_alt = input.alt_down || self.alt();
        let live_meta = input.meta_down || self.meta();

        if live_ctrl || live_shift || live_alt || live_meta {
            self.chord = 0;
            self.chord_invalid = true;
        }
        self.consumed.remove(&input.raw_code);

        if !options.vietnamese {
            self.engine.reset();
            self.emitted_word.clear();
            if live_ctrl
                || live_alt
                || live_meta
                || !target_allowed
                || !options.shortcuts_enabled
                || !options.shortcuts_in_english
                || options.shortcut_map.is_empty()
            {
                self.en_macro_word.clear();
                return HookAction::PassThrough;
            }
            if input.key == LogicalKey::Backspace {
                if live_shift {
                    self.en_macro_word.clear();
                } else {
                    self.en_macro_word.pop();
                }
                return HookAction::PassThrough;
            }
            if let Some((_delimiter, trailing)) =
                boundary_action(input.key, live_shift, options.method)
            {
                if !self.en_macro_word.is_empty() {
                    let trigger = std::mem::take(&mut self.en_macro_word);
                    if let Some(template) = options.shortcut_map.get(&trigger)
                        && !template.is_empty()
                    {
                        let expanded_nfc = expand_shortcut_value(&trigger, template, now_dt);
                        let target_enc = converter::encode_for_typing(&expanded_nfc, encoding);
                        let edit = edit_for_encoding(&trigger, &target_enc, encoding, nfd_mode);
                        if edit.delete > 0 || !edit.insert.is_empty() {
                            self.consumed.insert(input.raw_code);
                            return HookAction::Inject { edit, trailing };
                        }
                    }
                }
                return HookAction::PassThrough;
            }
            if let LogicalKey::Letter(upper_ascii) = input.key {
                let c = if live_shift ^ input.caps_lock_on {
                    upper_ascii as char
                } else {
                    (upper_ascii + 32) as char
                };
                if self.en_macro_word.len() >= 48 {
                    self.en_macro_word.clear();
                }
                self.en_macro_word.push(c);
            } else if let LogicalKey::Digit(d) = input.key
                && !live_shift
            {
                if self.en_macro_word.len() >= 48 {
                    self.en_macro_word.clear();
                }
                self.en_macro_word.push(d as char);
            } else {
                self.en_macro_word.clear();
            }
            return HookAction::PassThrough;
        }

        self.en_macro_word.clear();
        if live_ctrl || live_alt || live_meta || !target_allowed {
            self.reset_word();
            return HookAction::PassThrough;
        }

        if input.key == LogicalKey::Backspace {
            if live_shift {
                self.engine.reset();
                self.emitted_word.clear();
                return HookAction::PassThrough;
            }
            let was_empty = self.engine.word().is_empty();
            let old_emitted = self.emitted_word.clone();
            self.engine.backspace();
            let new_encoded = if encoding == Charset::UnicodeNfc {
                self.engine.word().to_string()
            } else {
                converter::encode_for_typing(self.engine.word(), encoding)
            };
            if was_empty {
                self.emitted_word = new_encoded;
                return HookAction::PassThrough;
            }
            let edit = edit_for_encoding(&old_emitted, &new_encoded, encoding, nfd_mode);
            self.emitted_word = new_encoded;
            if edit.delete == 1 && edit.insert.is_empty() {
                return HookAction::PassThrough;
            }
            self.consumed.insert(input.raw_code);
            if edit.delete == 0 && edit.insert.is_empty() {
                return HookAction::Swallow;
            }
            return HookAction::Inject {
                edit,
                trailing: TrailingAction::None,
            };
        }

        if input.key == LogicalKey::Escape {
            if options.esc_restore && !live_shift {
                let old_emitted = self.emitted_word.clone();
                if let Some(nfc_restore) = self.engine.restore_raw_word() {
                    let restored_word = self.engine.word().to_string();
                    if !restored_word.is_empty() {
                        self.last_esc_restored = Some(restored_word);
                    }
                    let restore_edit = if encoding == Charset::UnicodeNfc {
                        self.emitted_word = self.engine.word().to_string();
                        nfc_restore
                    } else {
                        let target_enc = converter::encode_for_typing(self.engine.word(), encoding);
                        let edit = edit_for_encoding(&old_emitted, &target_enc, encoding, nfd_mode);
                        self.emitted_word = target_enc;
                        edit
                    };
                    self.consumed.insert(input.raw_code);
                    return HookAction::Inject {
                        edit: restore_edit,
                        trailing: TrailingAction::None,
                    };
                }
            }
            self.engine.reset();
            self.emitted_word.clear();
            return HookAction::PassThrough;
        }

        if let Some((delimiter, trailing)) = boundary_action(input.key, live_shift, options.method)
        {
            let old_nfc = self.engine.word().to_string();
            let old_emitted = self.emitted_word.clone();
            let typing_opts = options
                .as_typing_options()
                .with_caps_lock(input.caps_lock_on)
                .with_now(now_dt);
            let boundary_res = self.engine.commit_boundary(delimiter, &typing_opts);
            self.emitted_word.clear();
            if let Some(nfc_edit) = boundary_res {
                let edit = if encoding == Charset::UnicodeNfc {
                    nfc_edit
                } else {
                    let fixed_nfc = apply_edit_to_str(&old_nfc, &nfc_edit);
                    let target_enc = converter::encode_for_typing(&fixed_nfc, encoding);
                    edit_for_encoding(&old_emitted, &target_enc, encoding, nfd_mode)
                };
                if edit.delete == 0 && edit.insert.is_empty() {
                    return HookAction::PassThrough;
                }
                self.consumed.insert(input.raw_code);
                return HookAction::Inject { edit, trailing };
            }
            return HookAction::PassThrough;
        }

        let auto_cap = matches!(input.key, LogicalKey::Letter(_))
            && options.auto_capitalize
            && !live_shift
            && !input.caps_lock_on
            && self.engine.is_sentence_start()
            && self.engine.word().is_empty();

        let mapped_char = match input.key {
            LogicalKey::Letter(upper_ascii) => {
                let c = if auto_cap || (live_shift ^ input.caps_lock_on) {
                    upper_ascii as char
                } else {
                    (upper_ascii + 32) as char
                };
                Some(c)
            }
            LogicalKey::Digit(d) if !live_shift && options.method == InputMethod::Vni => {
                Some(d as char)
            }
            LogicalKey::LeftBracket if options.method == InputMethod::Telex => {
                Some(if live_shift { '{' } else { '[' })
            }
            LogicalKey::RightBracket if options.method == InputMethod::Telex => {
                Some(if live_shift { '}' } else { ']' })
            }
            _ => None,
        };

        let Some(c) = mapped_char else {
            self.engine.reset();
            self.emitted_word.clear();
            return HookAction::PassThrough;
        };

        if self.engine.word_char_len() >= 48 {
            self.engine.reset();
            self.emitted_word.clear();
        }
        let old_emitted = self.emitted_word.clone();
        let typing_opts = options
            .as_typing_options()
            .with_caps_lock(input.caps_lock_on);
        let next_nfc = self.engine.push(c, &typing_opts);
        let next_encoded = if encoding == Charset::UnicodeNfc {
            next_nfc
        } else {
            converter::encode_for_typing(&next_nfc, encoding)
        };

        let mut expected_passthrough = old_emitted.clone();
        expected_passthrough.push(c);
        if !auto_cap && next_encoded == expected_passthrough {
            self.emitted_word = next_encoded;
            return HookAction::PassThrough;
        }

        let edit = edit_for_encoding(&old_emitted, &next_encoded, encoding, nfd_mode);
        self.emitted_word = next_encoded;
        self.consumed.insert(input.raw_code);
        if edit.delete == 0 && edit.insert.is_empty() {
            return HookAction::Swallow;
        }
        HookAction::Inject {
            edit,
            trailing: TrailingAction::None,
        }
    }
}

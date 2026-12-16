use std::collections::HashSet;

use seamora_core::engine::Engine;
use seamora_core::settings::Options;
use seamora_core::viet::{Edit, InputMethod};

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
    /// Modifier chord completed on release: toggle Vietnamese/English mode (and let modifier release pass through).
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

/// Platform-independent state machine for keyboard hooks, modifier toggle chords,
/// consumed-key release swallowing, and word boundary handling.
pub struct HookProcessor {
    engine: Engine,
    down_mods: HashSet<LogicalKey>,
    consumed: HashSet<u32>,
    last_options_gen: u64,
    /// 0 = none, 1 = L-Shift + R-Shift, 2 = Ctrl + Shift (toggles only on release)
    chord: u8,
    chord_invalid: bool,
}

impl Default for HookProcessor {
    fn default() -> Self {
        Self::new()
    }
}

impl HookProcessor {
    pub fn new() -> Self {
        Self {
            engine: Engine::new(),
            down_mods: HashSet::new(),
            consumed: HashSet::new(),
            last_options_gen: 0,
            chord: 0,
            chord_invalid: false,
        }
    }

    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    pub fn reset_word(&mut self) {
        self.engine.reset();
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
        self.chord = 0;
        self.chord_invalid = self.any_modifier_down();
    }

    /// Remove a stale modifier key reported as released by the OS.
    pub fn drop_stale_modifier(&mut self, key: LogicalKey) -> bool {
        if self.down_mods.remove(&key) {
            self.engine.reset();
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
        self.chord = 0;
        if self.ctrl() || self.shift() {
            self.chord_invalid = true;
        }
    }

    /// Process a single normalized keyboard event.
    /// `target_allowed`: whether the focused app/layout/security state permits Vietnamese typing.
    pub fn handle_key(
        &mut self,
        input: KeyInput,
        options: &Options,
        options_gen: u64,
        target_allowed: bool,
    ) -> HookAction {
        if self.last_options_gen != options_gen {
            self.last_options_gen = options_gen;
            self.engine.reset();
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

        // CapsLock press: pass through without invalidating active typing state.
        if input.key == LogicalKey::CapsLock {
            return HookAction::PassThrough;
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

        if !options.vietnamese || live_ctrl || live_alt || live_meta || !target_allowed {
            self.engine.reset();
            return HookAction::PassThrough;
        }

        if input.key == LogicalKey::Backspace {
            if live_shift {
                self.engine.reset();
            } else {
                self.engine.backspace();
            }
            return HookAction::PassThrough;
        }

        if input.key == LogicalKey::Escape {
            if options.esc_restore
                && !live_shift
                && let Some(restore_edit) = self.engine.restore_raw_word()
            {
                self.consumed.insert(input.raw_code);
                return HookAction::Inject {
                    edit: restore_edit,
                    trailing: TrailingAction::None,
                };
            }
            self.engine.reset();
            return HookAction::PassThrough;
        }

        if let Some((delimiter, trailing)) = boundary_action(input.key, live_shift, options.method)
        {
            let typing_opts = options
                .as_typing_options()
                .with_caps_lock(input.caps_lock_on);
            if let Some(boundary_edit) = self.engine.commit_boundary(delimiter, &typing_opts) {
                self.consumed.insert(input.raw_code);
                return HookAction::Inject {
                    edit: boundary_edit,
                    trailing,
                };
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
            return HookAction::PassThrough;
        };

        if self.engine.word_char_len() >= 48 {
            self.engine.reset();
        }
        let old = self.engine.word().to_string();
        let typing_opts = options
            .as_typing_options()
            .with_caps_lock(input.caps_lock_on);
        let next = self.engine.push(c, &typing_opts);

        let mut expected_passthrough = old.clone();
        expected_passthrough.push(c);
        if !auto_cap && next == expected_passthrough {
            return HookAction::PassThrough;
        }

        let edit = Edit::between(&old, &next);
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

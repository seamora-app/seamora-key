use std::collections::HashMap;
use std::fmt;

/// Target platform for hotkey display and OS shortcut conflict tables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TargetOs {
    Windows,
    MacOs,
}

impl TargetOs {
    pub fn current() -> Self {
        #[cfg(target_os = "macos")]
        {
            TargetOs::MacOs
        }
        #[cfg(not(target_os = "macos"))]
        {
            TargetOs::Windows
        }
    }
}

/// Custom toggle hotkey: Alt (Option on macOS) and/or Ctrl, optionally Shift, and one key (A-Z or Space `' '`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HotkeySpec {
    pub alt: bool,
    pub ctrl: bool,
    pub shift: bool,
    pub key: char,
}

impl HotkeySpec {
    pub const MOD_ALT: u32 = 1;
    pub const MOD_CONTROL: u32 = 2;
    pub const MOD_SHIFT: u32 = 4;

    /// Alt + Z (Option + Z on macOS), default custom hotkey.
    pub const DEFAULT: HotkeySpec = HotkeySpec {
        alt: true,
        ctrl: false,
        shift: false,
        key: 'Z',
    };

    pub fn new(alt: bool, ctrl: bool, shift: bool, key: char) -> Self {
        Self {
            alt,
            ctrl,
            shift,
            key: key.to_ascii_uppercase(),
        }
    }

    /// Valid when Alt/Option or Ctrl is present (Shift alone is not enough) and the key is ASCII A-Z or Space (`' '`).
    pub fn is_valid(self) -> bool {
        (self.alt || self.ctrl) && (self.key.is_ascii_uppercase() || self.key == ' ')
    }

    /// Win32 `RegisterHotKey` modifier bitmask (`MOD_ALT | MOD_CONTROL | MOD_SHIFT`).
    pub fn win32_modifiers(self) -> u32 {
        (if self.alt { Self::MOD_ALT } else { 0 })
            | (if self.ctrl { Self::MOD_CONTROL } else { 0 })
            | (if self.shift { Self::MOD_SHIFT } else { 0 })
    }

    /// Win32 virtual-key code (for A-Z and Space `' '`, equals ASCII code; `0x20` = `VK_SPACE`).
    pub fn win32_vk(self) -> u32 {
        self.key as u32
    }

    /// Compact form stored in `settings.ini` (always `Alt`, compatible with VKey.Net), e.g. `"Ctrl+Alt+Shift+Z"`.
    pub fn to_ini(self) -> String {
        self.format_with("+", "Alt")
    }

    /// Display form for a specific OS (`"Alt"` on Windows, `"Option"` on macOS).
    pub fn display_for(self, os: TargetOs) -> String {
        let alt_label = match os {
            TargetOs::Windows => "Alt",
            TargetOs::MacOs => "Option",
        };
        self.format_with(" + ", alt_label)
    }

    fn format_with(self, sep: &str, alt_label: &str) -> String {
        let mut parts = Vec::with_capacity(4);
        if self.ctrl {
            parts.push("Ctrl");
        }
        if self.alt {
            parts.push(alt_label);
        }
        if self.shift {
            parts.push("Shift");
        }
        let mut s = parts.join(sep);
        if !s.is_empty() {
            s.push_str(sep);
        }
        if self.key == ' ' {
            s.push_str("Space");
        } else {
            s.push(self.key);
        }
        s
    }

    /// Parse text such as `"Alt+Z"`, `"Option + Z"`, or `"ctrl + shift + n"`. Order and case do not matter.
    pub fn try_parse(text: &str) -> Option<Self> {
        if text.is_empty() {
            return None;
        }
        let mut alt = false;
        let mut ctrl = false;
        let mut shift = false;
        let mut key: Option<char> = None;

        for raw in text.split('+') {
            let part = raw.trim();
            if part.is_empty() {
                return None;
            }
            if part.eq_ignore_ascii_case("Alt")
                || part.eq_ignore_ascii_case("Option")
                || part.eq_ignore_ascii_case("Opt")
            {
                if alt {
                    return None;
                }
                alt = true;
            } else if part.eq_ignore_ascii_case("Ctrl") || part.eq_ignore_ascii_case("Control") {
                if ctrl {
                    return None;
                }
                ctrl = true;
            } else if part.eq_ignore_ascii_case("Shift") {
                if shift {
                    return None;
                }
                shift = true;
            } else if part.eq_ignore_ascii_case("Space") {
                if key.is_some() {
                    return None;
                }
                key = Some(' ');
            } else if part.len() == 1 {
                let b = part.as_bytes()[0];
                if !b.is_ascii_alphabetic() || key.is_some() {
                    return None;
                }
                key = Some((b as char).to_ascii_uppercase());
            } else {
                return None;
            }
        }
        let spec = Self::new(alt, ctrl, shift, key?);
        spec.is_valid().then_some(spec)
    }
}

impl Default for HotkeySpec {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl fmt::Display for HotkeySpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.display_for(TargetOs::Windows))
    }
}

/// Reads the custom hotkey from parsed `settings.ini` values (with legacy `AltZ` fallback).
pub struct HotkeyIni;

impl HotkeyIni {
    pub const ENABLED_NAME: &'static str = "CustomHotkey";
    pub const KEYS_NAME: &'static str = "CustomHotkeyKeys";
    pub const LEGACY_NAME: &'static str = "AltZ";
    pub const CONVERT_ENABLED_NAME: &'static str = "ConvertHotkey";
    pub const CONVERT_KEYS_NAME: &'static str = "ConvertHotkeyKeys";
    pub const QUICK_CONVERT_ENABLED_NAME: &'static str = "QuickConvertHotkey";
    pub const QUICK_CONVERT_KEYS_NAME: &'static str = "QuickConvertHotkeyKeys";

    pub fn read(values: &HashMap<String, String>) -> (bool, HotkeySpec) {
        let get_ci = |name: &str| -> Option<&str> {
            values
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.as_str())
        };
        let spec = get_ci(Self::KEYS_NAME)
            .and_then(HotkeySpec::try_parse)
            .unwrap_or(HotkeySpec::DEFAULT);
        let parse_bool = |s: &str| -> bool {
            let t = s.trim();
            t.eq_ignore_ascii_case("true")
        };
        let enabled = if let Some(v) = get_ci(Self::ENABLED_NAME) {
            parse_bool(v)
        } else if let Some(v) = get_ci(Self::LEGACY_NAME) {
            parse_bool(v)
        } else {
            false
        };
        (enabled, spec)
    }

    pub fn read_action(
        values: &HashMap<String, String>,
        enabled_name: &str,
        keys_name: &str,
        default_spec: ActionHotkeySpec,
    ) -> (bool, ActionHotkeySpec) {
        let get_ci = |name: &str| -> Option<&str> {
            values
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.as_str())
        };
        let enabled = get_ci(enabled_name).is_some_and(|v| v.trim().eq_ignore_ascii_case("true"));
        let spec = get_ci(keys_name)
            .and_then(ActionHotkeySpec::try_parse)
            .unwrap_or(default_spec);
        (enabled, spec)
    }
}

/// Trigger key for tool/action shortcuts (supports ASCII `A..=Z`, function keys `F1..=F12`, and `Space`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HotkeyKey {
    Letter(char),
    Function(u8),
    Space,
}

impl HotkeyKey {
    pub fn is_valid(self) -> bool {
        match self {
            HotkeyKey::Letter(c) => c.is_ascii_uppercase(),
            HotkeyKey::Function(n) => (1..=12).contains(&n),
            HotkeyKey::Space => true,
        }
    }

    pub fn format_label(self) -> String {
        match self {
            HotkeyKey::Letter(c) => c.to_string(),
            HotkeyKey::Function(n) => format!("F{n}"),
            HotkeyKey::Space => "Space".to_string(),
        }
    }

    pub fn try_parse(part: &str) -> Option<Self> {
        let p = part.trim();
        if p.eq_ignore_ascii_case("Space") {
            return Some(HotkeyKey::Space);
        }
        if p.len() == 1 {
            let b = p.as_bytes()[0];
            if b.is_ascii_alphabetic() {
                return Some(HotkeyKey::Letter((b as char).to_ascii_uppercase()));
            }
            return None;
        }
        if (p.starts_with('F') || p.starts_with('f'))
            && let Ok(n) = p[1..].parse::<u8>()
            && (1..=12).contains(&n)
        {
            return Some(HotkeyKey::Function(n));
        }
        None
    }
}

/// Global shortcut specification for tool actions such as Open Converter (`Ctrl+Shift+F6`) and
/// Quick Convert Clipboard (`Ctrl+Shift+F9`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ActionHotkeySpec {
    pub alt: bool,
    pub ctrl: bool,
    pub shift: bool,
    pub key: HotkeyKey,
}

impl ActionHotkeySpec {
    /// UniKey-familiar `Ctrl + Shift + F6` (open converter from clipboard).
    pub const DEFAULT_OPEN_CONVERTER: Self = Self {
        alt: false,
        ctrl: true,
        shift: true,
        key: HotkeyKey::Function(6),
    };

    /// UniKey-familiar `Ctrl + Shift + F9` (instant headless clipboard conversion).
    pub const DEFAULT_QUICK_CONVERT: Self = Self {
        alt: false,
        ctrl: true,
        shift: true,
        key: HotkeyKey::Function(9),
    };

    pub fn default_open_converter_for(os: TargetOs) -> Self {
        match os {
            TargetOs::Windows => Self::DEFAULT_OPEN_CONVERTER,
            TargetOs::MacOs => Self {
                alt: true,
                ctrl: false,
                shift: true,
                key: HotkeyKey::Function(6),
            },
        }
    }

    pub fn default_quick_convert_for(os: TargetOs) -> Self {
        match os {
            TargetOs::Windows => Self::DEFAULT_QUICK_CONVERT,
            TargetOs::MacOs => Self {
                alt: true,
                ctrl: false,
                shift: true,
                key: HotkeyKey::Function(9),
            },
        }
    }

    pub fn new(alt: bool, ctrl: bool, shift: bool, key: HotkeyKey) -> Self {
        let normalized_key = match key {
            HotkeyKey::Letter(c) => HotkeyKey::Letter(c.to_ascii_uppercase()),
            HotkeyKey::Function(n) => HotkeyKey::Function(n),
            HotkeyKey::Space => HotkeyKey::Space,
        };
        Self {
            alt,
            ctrl,
            shift,
            key: normalized_key,
        }
    }

    pub fn from_letter_spec(spec: HotkeySpec) -> Self {
        let key = if spec.key == ' ' {
            HotkeyKey::Space
        } else {
            HotkeyKey::Letter(spec.key.to_ascii_uppercase())
        };
        Self {
            alt: spec.alt,
            ctrl: spec.ctrl,
            shift: spec.shift,
            key,
        }
    }

    pub fn as_letter_spec(self) -> Option<HotkeySpec> {
        match self.key {
            HotkeyKey::Letter(c) => Some(HotkeySpec::new(self.alt, self.ctrl, self.shift, c)),
            HotkeyKey::Space => Some(HotkeySpec::new(self.alt, self.ctrl, self.shift, ' ')),
            HotkeyKey::Function(_) => None,
        }
    }

    pub fn is_valid(self) -> bool {
        (self.alt || self.ctrl) && self.key.is_valid()
    }

    pub fn to_ini(self) -> String {
        self.format_with("+", "Alt")
    }

    pub fn display_for(self, os: TargetOs) -> String {
        let alt_label = match os {
            TargetOs::Windows => "Alt",
            TargetOs::MacOs => "Option",
        };
        self.format_with(" + ", alt_label)
    }

    fn format_with(self, sep: &str, alt_label: &str) -> String {
        let mut parts = Vec::with_capacity(4);
        if self.ctrl {
            parts.push("Ctrl");
        }
        if self.alt {
            parts.push(alt_label);
        }
        if self.shift {
            parts.push("Shift");
        }
        let mut s = parts.join(sep);
        if !s.is_empty() {
            s.push_str(sep);
        }
        s.push_str(&self.key.format_label());
        s
    }

    pub fn try_parse(text: &str) -> Option<Self> {
        if text.is_empty() {
            return None;
        }
        let mut alt = false;
        let mut ctrl = false;
        let mut shift = false;
        let mut key: Option<HotkeyKey> = None;

        for raw in text.split('+') {
            let part = raw.trim();
            if part.is_empty() {
                return None;
            }
            if part.eq_ignore_ascii_case("Alt")
                || part.eq_ignore_ascii_case("Option")
                || part.eq_ignore_ascii_case("Opt")
            {
                if alt {
                    return None;
                }
                alt = true;
            } else if part.eq_ignore_ascii_case("Ctrl") || part.eq_ignore_ascii_case("Control") {
                if ctrl {
                    return None;
                }
                ctrl = true;
            } else if part.eq_ignore_ascii_case("Shift") {
                if shift {
                    return None;
                }
                shift = true;
            } else if key.is_none()
                && let Some(parsed_key) = HotkeyKey::try_parse(part)
            {
                key = Some(parsed_key);
            } else {
                return None;
            }
        }
        let spec = Self::new(alt, ctrl, shift, key?);
        spec.is_valid().then_some(spec)
    }
}

impl fmt::Display for ActionHotkeySpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.display_for(TargetOs::Windows))
    }
}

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

/// Custom toggle hotkey: Alt (Option on macOS) and/or Ctrl, optionally Shift, and one letter A-Z.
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

    /// Valid when Alt/Option or Ctrl is present (Shift alone is not enough) and the key is ASCII A-Z.
    pub fn is_valid(self) -> bool {
        (self.alt || self.ctrl) && self.key.is_ascii_uppercase()
    }

    /// Win32 `RegisterHotKey` modifier bitmask (`MOD_ALT | MOD_CONTROL | MOD_SHIFT`).
    pub fn win32_modifiers(self) -> u32 {
        (if self.alt { Self::MOD_ALT } else { 0 })
            | (if self.ctrl { Self::MOD_CONTROL } else { 0 })
            | (if self.shift { Self::MOD_SHIFT } else { 0 })
    }

    /// Win32 virtual-key code (for A-Z, equals ASCII uppercase code).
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
        s.push(self.key);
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
}

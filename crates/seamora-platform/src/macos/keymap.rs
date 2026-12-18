use crate::hook::processor::{LogicalKey, PunctKey};

// Device-dependent modifier flag masks (IOKit / NSEvent).
pub const NX_DEVICELCTLKEYMASK: u64 = 0x0000_0001;
pub const NX_DEVICELSHIFTKEYMASK: u64 = 0x0000_0002;
pub const NX_DEVICERSHIFTKEYMASK: u64 = 0x0000_0004;
pub const NX_DEVICELCMDKEYMASK: u64 = 0x0000_0008;
pub const NX_DEVICERCMDKEYMASK: u64 = 0x0000_0010;
pub const NX_DEVICELALTKEYMASK: u64 = 0x0000_0020;
pub const NX_DEVICERALTKEYMASK: u64 = 0x0000_0040;
pub const NX_DEVICERCTLKEYMASK: u64 = 0x0000_2000;

// Device-independent CGEventFlags masks.
pub const FLAG_ALPHA_SHIFT: u64 = 0x0001_0000; // Caps Lock
pub const FLAG_SHIFT: u64 = 0x0002_0000;
pub const FLAG_CONTROL: u64 = 0x0004_0000;
pub const FLAG_ALTERNATE: u64 = 0x0008_0000; // Option
pub const FLAG_COMMAND: u64 = 0x0010_0000;

pub const KVK_ANSI_V: u16 = 0x09;
pub const KVK_RETURN: u16 = 0x24;
pub const KVK_TAB: u16 = 0x30;
pub const KVK_DELETE: u16 = 0x33;

/// Neutral letter keycodes (A, B, V, C, M, N) that are never dead keys on
/// QWERTY/AZERTY/QWERTZ/Dvorak/Colemak layouts without Option. Used to carry
/// synthetic `CGEventKeyboardSetUnicodeString` payloads without colliding with
/// a physically held key (especially `'a'` = `0x00` during rollover such as `laf`).
pub const TEXT_CARRIER_POOL: [u16; 6] = [0x00, 0x0B, 0x09, 0x08, 0x2E, 0x2D];

/// Pick the first carrier keycode from `TEXT_CARRIER_POOL` that is neither the
/// triggering key (`avoid_keycode`) nor currently held down.
pub fn choose_text_carrier_keycode(
    avoid_keycode: u16,
    mut is_held: impl FnMut(u16) -> bool,
) -> u16 {
    TEXT_CARRIER_POOL
        .iter()
        .copied()
        .find(|&k| k != avoid_keycode && !is_held(k))
        .unwrap_or(TEXT_CARRIER_POOL[0])
}

/// Map macOS Carbon ANSI hardware `CGKeyCode` to `LogicalKey`.
pub fn map_keycode(code: u16) -> LogicalKey {
    match code {
        // Letters (ANSI positional keycodes)
        0x00 => LogicalKey::Letter(b'A'),
        0x0B => LogicalKey::Letter(b'B'),
        0x08 => LogicalKey::Letter(b'C'),
        0x02 => LogicalKey::Letter(b'D'),
        0x0E => LogicalKey::Letter(b'E'),
        0x03 => LogicalKey::Letter(b'F'),
        0x05 => LogicalKey::Letter(b'G'),
        0x04 => LogicalKey::Letter(b'H'),
        0x22 => LogicalKey::Letter(b'I'),
        0x26 => LogicalKey::Letter(b'J'),
        0x28 => LogicalKey::Letter(b'K'),
        0x25 => LogicalKey::Letter(b'L'),
        0x2E => LogicalKey::Letter(b'M'),
        0x2D => LogicalKey::Letter(b'N'),
        0x1F => LogicalKey::Letter(b'O'),
        0x23 => LogicalKey::Letter(b'P'),
        0x0C => LogicalKey::Letter(b'Q'),
        0x0F => LogicalKey::Letter(b'R'),
        0x01 => LogicalKey::Letter(b'S'),
        0x11 => LogicalKey::Letter(b'T'),
        0x20 => LogicalKey::Letter(b'U'),
        0x09 => LogicalKey::Letter(b'V'),
        0x0D => LogicalKey::Letter(b'W'),
        0x07 => LogicalKey::Letter(b'X'),
        0x10 => LogicalKey::Letter(b'Y'),
        0x06 => LogicalKey::Letter(b'Z'),
        // Top-row digits
        0x1D => LogicalKey::Digit(b'0'),
        0x12 => LogicalKey::Digit(b'1'),
        0x13 => LogicalKey::Digit(b'2'),
        0x14 => LogicalKey::Digit(b'3'),
        0x15 => LogicalKey::Digit(b'4'),
        0x17 => LogicalKey::Digit(b'5'),
        0x16 => LogicalKey::Digit(b'6'),
        0x1A => LogicalKey::Digit(b'7'),
        0x1C => LogicalKey::Digit(b'8'),
        0x19 => LogicalKey::Digit(b'9'),
        // Keypad digits
        0x52 => LogicalKey::Digit(b'0'),
        0x53 => LogicalKey::Digit(b'1'),
        0x54 => LogicalKey::Digit(b'2'),
        0x55 => LogicalKey::Digit(b'3'),
        0x56 => LogicalKey::Digit(b'4'),
        0x57 => LogicalKey::Digit(b'5'),
        0x58 => LogicalKey::Digit(b'6'),
        0x59 => LogicalKey::Digit(b'7'),
        0x5B => LogicalKey::Digit(b'8'),
        0x5C => LogicalKey::Digit(b'9'),
        // Brackets, Punctuation, Space, Enter, Tab, Escape, Backspace (Delete)
        0x21 => LogicalKey::LeftBracket,
        0x1E => LogicalKey::RightBracket,
        0x2F => LogicalKey::Punctuation(PunctKey::Period),
        0x2B => LogicalKey::Punctuation(PunctKey::Comma),
        0x29 => LogicalKey::Punctuation(PunctKey::Semicolon),
        0x2C => LogicalKey::Punctuation(PunctKey::Slash),
        0x27 => LogicalKey::Punctuation(PunctKey::Quote),
        0x1B => LogicalKey::Punctuation(PunctKey::Minus),
        0x18 => LogicalKey::Punctuation(PunctKey::Equal),
        0x2A => LogicalKey::Punctuation(PunctKey::Backslash),
        0x32 => LogicalKey::Punctuation(PunctKey::Grave),
        0x31 => LogicalKey::Space,
        0x24 | 0x4C => LogicalKey::Enter,
        0x30 => LogicalKey::Tab,
        0x35 => LogicalKey::Escape,
        0x33 => LogicalKey::Backspace,
        // Modifiers
        0x38 => LogicalKey::LShift,
        0x3C => LogicalKey::RShift,
        0x3B => LogicalKey::LCtrl,
        0x3E => LogicalKey::RCtrl,
        0x3A => LogicalKey::LAlt,
        0x3D => LogicalKey::RAlt,
        0x37 => LogicalKey::LMeta,
        0x36 => LogicalKey::RMeta,
        0x39 => LogicalKey::CapsLock,
        other => LogicalKey::Other(other as u32),
    }
}

/// Determine whether a modifier key represented by `key` is currently down given raw `CGEventFlags`.
pub fn modifier_is_pressed(key: LogicalKey, raw_flags: u64) -> bool {
    match key {
        LogicalKey::LShift => {
            if (raw_flags & (NX_DEVICELSHIFTKEYMASK | NX_DEVICERSHIFTKEYMASK)) != 0 {
                (raw_flags & NX_DEVICELSHIFTKEYMASK) != 0
            } else {
                (raw_flags & FLAG_SHIFT) != 0
            }
        }
        LogicalKey::RShift => {
            if (raw_flags & (NX_DEVICELSHIFTKEYMASK | NX_DEVICERSHIFTKEYMASK)) != 0 {
                (raw_flags & NX_DEVICERSHIFTKEYMASK) != 0
            } else {
                (raw_flags & FLAG_SHIFT) != 0
            }
        }
        LogicalKey::LCtrl => {
            if (raw_flags & (NX_DEVICELCTLKEYMASK | NX_DEVICERCTLKEYMASK)) != 0 {
                (raw_flags & NX_DEVICELCTLKEYMASK) != 0
            } else {
                (raw_flags & FLAG_CONTROL) != 0
            }
        }
        LogicalKey::RCtrl => {
            if (raw_flags & (NX_DEVICELCTLKEYMASK | NX_DEVICERCTLKEYMASK)) != 0 {
                (raw_flags & NX_DEVICERCTLKEYMASK) != 0
            } else {
                (raw_flags & FLAG_CONTROL) != 0
            }
        }
        LogicalKey::LAlt => {
            if (raw_flags & (NX_DEVICELALTKEYMASK | NX_DEVICERALTKEYMASK)) != 0 {
                (raw_flags & NX_DEVICELALTKEYMASK) != 0
            } else {
                (raw_flags & FLAG_ALTERNATE) != 0
            }
        }
        LogicalKey::RAlt => {
            if (raw_flags & (NX_DEVICELALTKEYMASK | NX_DEVICERALTKEYMASK)) != 0 {
                (raw_flags & NX_DEVICERALTKEYMASK) != 0
            } else {
                (raw_flags & FLAG_ALTERNATE) != 0
            }
        }
        LogicalKey::LMeta => {
            if (raw_flags & (NX_DEVICELCMDKEYMASK | NX_DEVICERCMDKEYMASK)) != 0 {
                (raw_flags & NX_DEVICELCMDKEYMASK) != 0
            } else {
                (raw_flags & FLAG_COMMAND) != 0
            }
        }
        LogicalKey::RMeta => {
            if (raw_flags & (NX_DEVICELCMDKEYMASK | NX_DEVICERCMDKEYMASK)) != 0 {
                (raw_flags & NX_DEVICERCMDKEYMASK) != 0
            } else {
                (raw_flags & FLAG_COMMAND) != 0
            }
        }
        LogicalKey::CapsLock => (raw_flags & FLAG_ALPHA_SHIFT) != 0,
        _ => false,
    }
}

/// Extract active modifier keys from raw `CGEventFlags` (used when resyncing state after wake/timeout).
pub fn active_modifiers_from_flags(raw_flags: u64) -> Vec<LogicalKey> {
    let mut mods = Vec::new();
    for m in [
        LogicalKey::LShift,
        LogicalKey::RShift,
        LogicalKey::LCtrl,
        LogicalKey::RCtrl,
        LogicalKey::LAlt,
        LogicalKey::RAlt,
        LogicalKey::LMeta,
        LogicalKey::RMeta,
    ] {
        if modifier_is_pressed(m, raw_flags) {
            mods.push(m);
        }
    }
    mods
}

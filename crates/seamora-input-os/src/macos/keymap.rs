//! Pure macOS keycode and modifier flag mappings for voice host policy.
//!
//! Letters are mapped to `PolicyKey::Trigger` only transiently inside the hook callback so
//! `HotkeyTracker` can match a configured chord and immediately collapse all non-matching presses
//! into `HotkeySignal::UserKeyActivity`.

use seamora_host_policy::hotkey::{ModifierKey, ModifierState, PolicyKey, TriggerKey};

// Device-dependent modifier flag masks (`<IOKit/hidsystem/IOLLEvent.h>`).
pub const NX_DEVICELCTLKEYMASK: u64 = 0x0000_0001;
pub const NX_DEVICELSHIFTKEYMASK: u64 = 0x0000_0002;
pub const NX_DEVICERSHIFTKEYMASK: u64 = 0x0000_0004;
pub const NX_DEVICELCMDKEYMASK: u64 = 0x0000_0008;
pub const NX_DEVICERCMDKEYMASK: u64 = 0x0000_0010;
pub const NX_DEVICELALTKEYMASK: u64 = 0x0000_0020;
pub const NX_DEVICERALTKEYMASK: u64 = 0x0000_0040;
pub const NX_DEVICERCTLKEYMASK: u64 = 0x0000_2000;

// Device-independent `CGEventFlags` masks.
pub const FLAG_SHIFT: u64 = 0x0002_0000;
pub const FLAG_CONTROL: u64 = 0x0004_0000;
pub const FLAG_ALTERNATE: u64 = 0x0008_0000;
pub const FLAG_COMMAND: u64 = 0x0010_0000;
pub const FLAG_SECONDARY_FN: u64 = 0x0080_0000;

/// Map a macOS Carbon ANSI hardware keycode (`CGKeyCode`) to [`PolicyKey`].
pub const fn policy_key(keycode: u16) -> PolicyKey {
    match keycode {
        // ANSI letters
        0x00 => PolicyKey::Trigger(TriggerKey::Letter('A')),
        0x0B => PolicyKey::Trigger(TriggerKey::Letter('B')),
        0x08 => PolicyKey::Trigger(TriggerKey::Letter('C')),
        0x02 => PolicyKey::Trigger(TriggerKey::Letter('D')),
        0x0E => PolicyKey::Trigger(TriggerKey::Letter('E')),
        0x03 => PolicyKey::Trigger(TriggerKey::Letter('F')),
        0x05 => PolicyKey::Trigger(TriggerKey::Letter('G')),
        0x04 => PolicyKey::Trigger(TriggerKey::Letter('H')),
        0x22 => PolicyKey::Trigger(TriggerKey::Letter('I')),
        0x26 => PolicyKey::Trigger(TriggerKey::Letter('J')),
        0x28 => PolicyKey::Trigger(TriggerKey::Letter('K')),
        0x25 => PolicyKey::Trigger(TriggerKey::Letter('L')),
        0x2E => PolicyKey::Trigger(TriggerKey::Letter('M')),
        0x2D => PolicyKey::Trigger(TriggerKey::Letter('N')),
        0x1F => PolicyKey::Trigger(TriggerKey::Letter('O')),
        0x23 => PolicyKey::Trigger(TriggerKey::Letter('P')),
        0x0C => PolicyKey::Trigger(TriggerKey::Letter('Q')),
        0x0F => PolicyKey::Trigger(TriggerKey::Letter('R')),
        0x01 => PolicyKey::Trigger(TriggerKey::Letter('S')),
        0x11 => PolicyKey::Trigger(TriggerKey::Letter('T')),
        0x20 => PolicyKey::Trigger(TriggerKey::Letter('U')),
        0x09 => PolicyKey::Trigger(TriggerKey::Letter('V')),
        0x0D => PolicyKey::Trigger(TriggerKey::Letter('W')),
        0x07 => PolicyKey::Trigger(TriggerKey::Letter('X')),
        0x10 => PolicyKey::Trigger(TriggerKey::Letter('Y')),
        0x06 => PolicyKey::Trigger(TriggerKey::Letter('Z')),
        // ANSI top-row digits
        0x1D => PolicyKey::Trigger(TriggerKey::Digit(0)),
        0x12 => PolicyKey::Trigger(TriggerKey::Digit(1)),
        0x13 => PolicyKey::Trigger(TriggerKey::Digit(2)),
        0x14 => PolicyKey::Trigger(TriggerKey::Digit(3)),
        0x15 => PolicyKey::Trigger(TriggerKey::Digit(4)),
        0x17 => PolicyKey::Trigger(TriggerKey::Digit(5)),
        0x16 => PolicyKey::Trigger(TriggerKey::Digit(6)),
        0x1A => PolicyKey::Trigger(TriggerKey::Digit(7)),
        0x1C => PolicyKey::Trigger(TriggerKey::Digit(8)),
        0x19 => PolicyKey::Trigger(TriggerKey::Digit(9)),
        // Function keys F1-F20 (`<HIToolbox/Events.h>`)
        0x7A => PolicyKey::Trigger(TriggerKey::Function(1)),
        0x78 => PolicyKey::Trigger(TriggerKey::Function(2)),
        0x63 => PolicyKey::Trigger(TriggerKey::Function(3)),
        0x76 => PolicyKey::Trigger(TriggerKey::Function(4)),
        0x60 => PolicyKey::Trigger(TriggerKey::Function(5)),
        0x61 => PolicyKey::Trigger(TriggerKey::Function(6)),
        0x62 => PolicyKey::Trigger(TriggerKey::Function(7)),
        0x64 => PolicyKey::Trigger(TriggerKey::Function(8)),
        0x65 => PolicyKey::Trigger(TriggerKey::Function(9)),
        0x6D => PolicyKey::Trigger(TriggerKey::Function(10)),
        0x67 => PolicyKey::Trigger(TriggerKey::Function(11)),
        0x6F => PolicyKey::Trigger(TriggerKey::Function(12)),
        0x69 => PolicyKey::Trigger(TriggerKey::Function(13)),
        0x6B => PolicyKey::Trigger(TriggerKey::Function(14)),
        0x71 => PolicyKey::Trigger(TriggerKey::Function(15)),
        0x6A => PolicyKey::Trigger(TriggerKey::Function(16)),
        0x40 => PolicyKey::Trigger(TriggerKey::Function(17)),
        0x4F => PolicyKey::Trigger(TriggerKey::Function(18)),
        0x50 => PolicyKey::Trigger(TriggerKey::Function(19)),
        0x5A => PolicyKey::Trigger(TriggerKey::Function(20)),
        // Space & Escape
        0x31 => PolicyKey::Trigger(TriggerKey::Space),
        0x35 => PolicyKey::Escape,
        // Physical modifiers (left/right separated)
        0x3B => PolicyKey::Modifier(ModifierKey::LeftCtrl),
        0x3E => PolicyKey::Modifier(ModifierKey::RightCtrl),
        0x3A => PolicyKey::Modifier(ModifierKey::LeftAlt),
        0x3D => PolicyKey::Modifier(ModifierKey::RightAlt),
        0x38 => PolicyKey::Modifier(ModifierKey::LeftShift),
        0x3C => PolicyKey::Modifier(ModifierKey::RightShift),
        0x37 => PolicyKey::Modifier(ModifierKey::LeftMeta),
        0x36 => PolicyKey::Modifier(ModifierKey::RightMeta),
        0x3F => PolicyKey::Modifier(ModifierKey::Fn),
        _ => PolicyKey::Other,
    }
}

/// Decode raw `CGEventFlags` into physical left/right [`ModifierState`].
pub const fn modifier_state(flags: u64) -> ModifierState {
    let (l_ctrl, r_ctrl) = split_side(
        flags,
        NX_DEVICELCTLKEYMASK,
        NX_DEVICERCTLKEYMASK,
        FLAG_CONTROL,
    );
    let (l_alt, r_alt) = split_side(
        flags,
        NX_DEVICELALTKEYMASK,
        NX_DEVICERALTKEYMASK,
        FLAG_ALTERNATE,
    );
    let (l_shift, r_shift) = split_side(
        flags,
        NX_DEVICELSHIFTKEYMASK,
        NX_DEVICERSHIFTKEYMASK,
        FLAG_SHIFT,
    );
    let (l_meta, r_meta) = split_side(
        flags,
        NX_DEVICELCMDKEYMASK,
        NX_DEVICERCMDKEYMASK,
        FLAG_COMMAND,
    );
    ModifierState {
        l_ctrl,
        r_ctrl,
        l_alt,
        r_alt,
        l_shift,
        r_shift,
        l_meta,
        r_meta,
        fn_key: (flags & FLAG_SECONDARY_FN) != 0,
        alt_gr: false,
    }
}

/// Determine whether a specific physical modifier key is currently down from raw `CGEventFlags`.
pub const fn modifier_is_pressed(modifier: ModifierKey, flags: u64) -> bool {
    match modifier {
        ModifierKey::LeftCtrl => side_pressed(
            flags,
            NX_DEVICELCTLKEYMASK,
            NX_DEVICERCTLKEYMASK,
            FLAG_CONTROL,
        ),
        ModifierKey::RightCtrl => side_pressed(
            flags,
            NX_DEVICERCTLKEYMASK,
            NX_DEVICELCTLKEYMASK,
            FLAG_CONTROL,
        ),
        ModifierKey::LeftAlt => side_pressed(
            flags,
            NX_DEVICELALTKEYMASK,
            NX_DEVICERALTKEYMASK,
            FLAG_ALTERNATE,
        ),
        ModifierKey::RightAlt => side_pressed(
            flags,
            NX_DEVICERALTKEYMASK,
            NX_DEVICELALTKEYMASK,
            FLAG_ALTERNATE,
        ),
        ModifierKey::LeftShift => side_pressed(
            flags,
            NX_DEVICELSHIFTKEYMASK,
            NX_DEVICERSHIFTKEYMASK,
            FLAG_SHIFT,
        ),
        ModifierKey::RightShift => side_pressed(
            flags,
            NX_DEVICERSHIFTKEYMASK,
            NX_DEVICELSHIFTKEYMASK,
            FLAG_SHIFT,
        ),
        ModifierKey::LeftMeta => side_pressed(
            flags,
            NX_DEVICELCMDKEYMASK,
            NX_DEVICERCMDKEYMASK,
            FLAG_COMMAND,
        ),
        ModifierKey::RightMeta => side_pressed(
            flags,
            NX_DEVICERCMDKEYMASK,
            NX_DEVICELCMDKEYMASK,
            FLAG_COMMAND,
        ),
        ModifierKey::Fn => (flags & FLAG_SECONDARY_FN) != 0,
    }
}

const fn split_side(
    flags: u64,
    left_mask: u64,
    right_mask: u64,
    generic_mask: u64,
) -> (bool, bool) {
    let left = (flags & left_mask) != 0;
    let right = (flags & right_mask) != 0;
    if left || right {
        (left, right)
    } else if (flags & generic_mask) != 0 {
        // Fallback when a virtual source sets only the device-independent mask.
        (true, false)
    } else {
        (false, false)
    }
}

const fn side_pressed(flags: u64, target_mask: u64, other_mask: u64, generic_mask: u64) -> bool {
    if (flags & (target_mask | other_mask)) != 0 {
        (flags & target_mask) != 0
    } else {
        (flags & generic_mask) != 0
    }
}

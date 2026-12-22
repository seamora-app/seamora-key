#![forbid(unsafe_code)]

//! Pure mapping from Windows virtual-key / scan codes to `seamora-host-policy` keys.

use seamora_host_policy::hotkey::{ModifierKey, PolicyKey, TriggerKey};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    VK_CONTROL, VK_ESCAPE, VK_F1, VK_F24, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU,
    VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT, VK_SPACE,
};

const VK_SPACE_U32: u32 = VK_SPACE as u32;
const VK_ESCAPE_U32: u32 = VK_ESCAPE as u32;
const VK_SHIFT_U32: u32 = VK_SHIFT as u32;
const VK_CONTROL_U32: u32 = VK_CONTROL as u32;
const VK_MENU_U32: u32 = VK_MENU as u32;
const VK_LSHIFT_U32: u32 = VK_LSHIFT as u32;
const VK_RSHIFT_U32: u32 = VK_RSHIFT as u32;
const VK_LCONTROL_U32: u32 = VK_LCONTROL as u32;
const VK_RCONTROL_U32: u32 = VK_RCONTROL as u32;
const VK_LMENU_U32: u32 = VK_LMENU as u32;
const VK_RMENU_U32: u32 = VK_RMENU as u32;
const VK_LWIN_U32: u32 = VK_LWIN as u32;
const VK_RWIN_U32: u32 = VK_RWIN as u32;
const VK_F1_U32: u32 = VK_F1 as u32;
const VK_F24_U32: u32 = VK_F24 as u32;

/// Hardware Set-1 scan code for Right Shift (which does not set `LLKHF_EXTENDED`).
const SCAN_RSHIFT: u32 = 0x36;

/// Map a Windows virtual-key code, `LLKHF_EXTENDED` flag, and scan code into a [`PolicyKey`].
///
/// Ordinary non-hotkey keys intentionally collapse to [`PolicyKey::Other`].
pub const fn policy_key(vk: u32, extended: bool, scan: u32) -> PolicyKey {
    match vk {
        0x41..=0x5A => PolicyKey::Trigger(TriggerKey::Letter(vk as u8 as char)),
        0x30..=0x39 => PolicyKey::Trigger(TriggerKey::Digit((vk - 0x30) as u8)),
        VK_F1_U32..=VK_F24_U32 => {
            PolicyKey::Trigger(TriggerKey::Function((vk - VK_F1_U32 + 1) as u8))
        }
        VK_SPACE_U32 => PolicyKey::Trigger(TriggerKey::Space),
        VK_ESCAPE_U32 => PolicyKey::Escape,
        VK_LSHIFT_U32 => PolicyKey::Modifier(ModifierKey::LeftShift),
        VK_RSHIFT_U32 => PolicyKey::Modifier(ModifierKey::RightShift),
        VK_LCONTROL_U32 => PolicyKey::Modifier(ModifierKey::LeftCtrl),
        VK_RCONTROL_U32 => PolicyKey::Modifier(ModifierKey::RightCtrl),
        VK_LMENU_U32 => PolicyKey::Modifier(ModifierKey::LeftAlt),
        VK_RMENU_U32 => PolicyKey::Modifier(ModifierKey::RightAlt),
        VK_LWIN_U32 => PolicyKey::Modifier(ModifierKey::LeftMeta),
        VK_RWIN_U32 => PolicyKey::Modifier(ModifierKey::RightMeta),
        VK_SHIFT_U32 => {
            if (scan & 0xFF) == SCAN_RSHIFT {
                PolicyKey::Modifier(ModifierKey::RightShift)
            } else {
                PolicyKey::Modifier(ModifierKey::LeftShift)
            }
        }
        VK_CONTROL_U32 => {
            if extended {
                PolicyKey::Modifier(ModifierKey::RightCtrl)
            } else {
                PolicyKey::Modifier(ModifierKey::LeftCtrl)
            }
        }
        VK_MENU_U32 => {
            if extended {
                PolicyKey::Modifier(ModifierKey::RightAlt)
            } else {
                PolicyKey::Modifier(ModifierKey::LeftAlt)
            }
        }
        _ => PolicyKey::Other,
    }
}

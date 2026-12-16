use seamora_core::viet::Edit;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MapVirtualKeyW,
    VK_BACK, VK_RETURN, VK_TAB,
};

use crate::hook::processor::{LogicalKey, TrailingAction};
use crate::traits::{DeliveryMode, GUARD_CHAR, INJECTION_MARKER};

pub fn make_key_input(vk: u16, scan: u16, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: INJECTION_MARKER as usize,
            },
        },
    }
}

/// Build an atomic `SendInput` sequence matching VKey.Net `Native.Build` / `InjectEdit`.
pub fn build_edit_inputs(
    edit: &Edit,
    trailing: TrailingAction,
    mode: DeliveryMode,
    back_scan: u16,
) -> Vec<INPUT> {
    let mut insert_text = edit.insert.clone();
    if let TrailingAction::Char(ch) = trailing {
        insert_text.push(ch);
    }

    let mut seq = Vec::with_capacity((edit.delete + 3 + insert_text.len()) * 2);

    if mode == DeliveryMode::GuardChar && edit.delete > 0 {
        let g = GUARD_CHAR as u16;
        seq.push(make_key_input(0, g, KEYEVENTF_UNICODE));
        seq.push(make_key_input(0, g, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
        for _ in 0..(edit.delete + 1) {
            seq.push(make_key_input(VK_BACK, back_scan, 0));
            seq.push(make_key_input(VK_BACK, back_scan, KEYEVENTF_KEYUP));
        }
    } else if edit.delete > 0 {
        for _ in 0..edit.delete {
            seq.push(make_key_input(VK_BACK, back_scan, 0));
            seq.push(make_key_input(VK_BACK, back_scan, KEYEVENTF_KEYUP));
        }
    }

    for unit in insert_text.encode_utf16() {
        seq.push(make_key_input(0, unit, KEYEVENTF_UNICODE));
        seq.push(make_key_input(0, unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
    }

    if let TrailingAction::HardwareKey(key) = trailing {
        let vk = match key {
            LogicalKey::Enter => Some(VK_RETURN),
            LogicalKey::Tab => Some(VK_TAB),
            _ => None,
        };
        if let Some(vk) = vk {
            let scan = unsafe { MapVirtualKeyW(vk as u32, 0) as u16 };
            seq.push(make_key_input(vk, scan, 0));
            seq.push(make_key_input(vk, scan, KEYEVENTF_KEYUP));
        }
    }

    seq
}

use seamora_core::viet::Edit;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, MapVirtualKeyW, VK_BACK, VK_CONTROL, VK_INSERT, VK_RETURN, VK_SHIFT, VK_TAB,
};

use crate::hook::processor::{LogicalKey, TrailingAction};
use crate::traits::{DeliveryMode, GUARD_CHAR, INJECTION_MARKER};

const VK_V: u16 = 0x56;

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

/// Build an atomic `SendInput` sequence for Clipboard-assisted paste injection (`DeliveryMode::Clipboard`):
/// `Backspace x delete` + `Ctrl+V` + optional trailing hardware key (`Enter`/`Tab`).
pub fn build_clipboard_paste_inputs(
    delete_count: usize,
    trailing: TrailingAction,
    back_scan: u16,
) -> Vec<INPUT> {
    build_clipboard_paste_inputs_with_options(delete_count, trailing, back_scan, false)
}

/// Build an atomic `SendInput` clipboard-paste sequence, choosing either `Ctrl+V` (default)
/// or `Shift+Insert` (for legacy console/terminal hosts that ignore `Ctrl+V`).
pub fn build_clipboard_paste_inputs_with_options(
    delete_count: usize,
    trailing: TrailingAction,
    back_scan: u16,
    use_shift_insert: bool,
) -> Vec<INPUT> {
    let mut seq = Vec::with_capacity((delete_count + 3) * 2);
    for _ in 0..delete_count {
        seq.push(make_key_input(VK_BACK, back_scan, 0));
        seq.push(make_key_input(VK_BACK, back_scan, KEYEVENTF_KEYUP));
    }
    if use_shift_insert {
        let shift_scan = unsafe { MapVirtualKeyW(VK_SHIFT as u32, 0) as u16 };
        let ins_scan = unsafe { MapVirtualKeyW(VK_INSERT as u32, 0) as u16 };
        seq.push(make_key_input(VK_SHIFT, shift_scan, 0));
        seq.push(make_key_input(VK_INSERT, ins_scan, KEYEVENTF_EXTENDEDKEY));
        seq.push(make_key_input(
            VK_INSERT,
            ins_scan,
            KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP,
        ));
        seq.push(make_key_input(VK_SHIFT, shift_scan, KEYEVENTF_KEYUP));
    } else {
        let ctrl_scan = unsafe { MapVirtualKeyW(VK_CONTROL as u32, 0) as u16 };
        let v_scan = unsafe { MapVirtualKeyW(VK_V as u32, 0) as u16 };
        seq.push(make_key_input(VK_CONTROL, ctrl_scan, 0));
        seq.push(make_key_input(VK_V, v_scan, 0));
        seq.push(make_key_input(VK_V, v_scan, KEYEVENTF_KEYUP));
        seq.push(make_key_input(VK_CONTROL, ctrl_scan, KEYEVENTF_KEYUP));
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

/// Build an atomic `SendInput` sequence matching VKey.Net `Native.Build` / `InjectEdit`.
pub fn build_edit_inputs(
    edit: &Edit,
    trailing: TrailingAction,
    mode: DeliveryMode,
    back_scan: u16,
) -> Vec<INPUT> {
    build_edit_inputs_with_options(edit, trailing, mode, back_scan, false)
}

/// Build an atomic `SendInput` sequence with optional `Shift+Enter` for embedded `\n` in multi-line
/// shortcuts (P1.4, useful for Zalo/Slack/chat inputs where plain Enter submits the message).
pub fn build_edit_inputs_with_options(
    edit: &Edit,
    trailing: TrailingAction,
    mode: DeliveryMode,
    back_scan: u16,
    multiline_shift_enter: bool,
) -> Vec<INPUT> {
    build_edit_inputs_with_ansi_map(edit, trailing, mode, back_scan, multiline_shift_enter, None)
}

/// Remap a legacy 8-bit codepoint (`U+0080..=U+00FF`) into the UTF-16 unit that an ANSI window's
/// `TranslateMessage` code page converts back to the exact raw byte.
pub fn remap_legacy_ansi_unit(ch: char, ansi_map: Option<&[u16; 256]>) -> Option<u16> {
    let map = ansi_map?;
    let code = ch as u32;
    if (0x80..=0xFF).contains(&code) {
        let mapped = map[code as usize];
        Some(if mapped != 0 { mapped } else { code as u16 })
    } else {
        None
    }
}

/// Build an atomic `SendInput` sequence with optional `Shift+Enter` and optional ANSI reverse map
/// (used when emitting raw-byte legacy charsets such as TCVN3/VNI/CP1258/VISCII into `!IsWindowUnicode`
/// Win32 windows like Visual FoxPro).
pub fn build_edit_inputs_with_ansi_map(
    edit: &Edit,
    trailing: TrailingAction,
    mode: DeliveryMode,
    back_scan: u16,
    multiline_shift_enter: bool,
    ansi_map: Option<&[u16; 256]>,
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

    let mut utf16_buf = [0u16; 2];
    for ch in insert_text.chars() {
        if ch == '\n' {
            let ret_scan = unsafe { MapVirtualKeyW(VK_RETURN as u32, 0) as u16 };
            if multiline_shift_enter {
                let shift_scan = unsafe { MapVirtualKeyW(VK_SHIFT as u32, 0) as u16 };
                seq.push(make_key_input(VK_SHIFT, shift_scan, 0));
                seq.push(make_key_input(VK_RETURN, ret_scan, 0));
                seq.push(make_key_input(VK_RETURN, ret_scan, KEYEVENTF_KEYUP));
                seq.push(make_key_input(VK_SHIFT, shift_scan, KEYEVENTF_KEYUP));
            } else {
                seq.push(make_key_input(VK_RETURN, ret_scan, 0));
                seq.push(make_key_input(VK_RETURN, ret_scan, KEYEVENTF_KEYUP));
            }
            continue;
        }
        if ch == '\t' {
            let scan = unsafe { MapVirtualKeyW(VK_TAB as u32, 0) as u16 };
            seq.push(make_key_input(VK_TAB, scan, 0));
            seq.push(make_key_input(VK_TAB, scan, KEYEVENTF_KEYUP));
            continue;
        }
        if let Some(unit) = remap_legacy_ansi_unit(ch, ansi_map) {
            seq.push(make_key_input(0, unit, KEYEVENTF_UNICODE));
            seq.push(make_key_input(0, unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
            continue;
        }
        for unit in ch.encode_utf16(&mut utf16_buf).iter().copied() {
            seq.push(make_key_input(0, unit, KEYEVENTF_UNICODE));
            seq.push(make_key_input(0, unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
        }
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

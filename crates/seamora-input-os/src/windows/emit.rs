//! Dedicated Windows Unicode text emission sink for Seamora Voice.

use std::mem::size_of;

use seamora_host_policy::inject::{TextSinkError, VoiceTextSink};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, SendInput,
    VK_LCONTROL,
};

/// Maximum UTF-16 code units accepted in a single atomic `SendInput` batch.
pub const MAX_UTF16_UNITS_PER_BATCH: usize = 20;

const VK_V_CODE: u16 = b'V' as u16;
const SCAN_LCTRL: u16 = 0x1D;
const SCAN_V: u16 = 0x2F;

/// Build an atomic `SendInput` sequence of `KEYEVENTF_UNICODE` key-down/key-up pairs for `text`,
/// tagged with `marker` in `dwExtraInfo`.
///
/// Rejects any Unicode control character (C0, DEL, C1) and batches exceeding
/// [`MAX_UTF16_UNITS_PER_BATCH`] UTF-16 code units.
pub fn build_unicode_inputs(text: &str, marker: u64) -> Result<Vec<INPUT>, TextSinkError> {
    if text.chars().any(char::is_control) {
        return Err(TextSinkError::UnicodeEmitFailed);
    }
    let extra_info = usize::try_from(marker).map_err(|_| TextSinkError::UnicodeEmitFailed)?;
    let mut unit_count = 0usize;
    let mut inputs = Vec::with_capacity(text.len().min(MAX_UTF16_UNITS_PER_BATCH) * 2);

    for unit in text.encode_utf16() {
        unit_count += 1;
        if unit_count > MAX_UTF16_UNITS_PER_BATCH {
            return Err(TextSinkError::UnicodeEmitFailed);
        }
        inputs.push(make_unicode_input(unit, KEYEVENTF_UNICODE, extra_info));
        inputs.push(make_unicode_input(
            unit,
            KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
            extra_info,
        ));
    }

    Ok(inputs)
}

const fn make_unicode_input(unit: u16, flags: u32, extra_info: usize) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: 0,
                wScan: unit,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: extra_info,
            },
        },
    }
}

const fn make_vk_input(vk: u16, scan: u16, flags: u32, extra_info: usize) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: extra_info,
            },
        },
    }
}

/// Build the 4-event atomic `Ctrl+V` `SendInput` sequence tagged with `marker` in `dwExtraInfo`.
pub fn build_paste_inputs(marker: u64) -> Result<[INPUT; 4], TextSinkError> {
    let extra_info = usize::try_from(marker).map_err(|_| TextSinkError::PasteTriggerFailed)?;
    Ok([
        make_vk_input(VK_LCONTROL, SCAN_LCTRL, 0, extra_info),
        make_vk_input(VK_V_CODE, SCAN_V, 0, extra_info),
        make_vk_input(VK_V_CODE, SCAN_V, KEYEVENTF_KEYUP, extra_info),
        make_vk_input(VK_LCONTROL, SCAN_LCTRL, KEYEVENTF_KEYUP, extra_info),
    ])
}

/// Voice-only Windows text sink emitting atomic `SendInput` Unicode batches and marked `Ctrl+V`.
#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsTextSink;

impl WindowsTextSink {
    pub const fn new() -> Self {
        Self
    }
}

impl VoiceTextSink for WindowsTextSink {
    fn emit_unicode_batch(&mut self, text: &str, marker: u64) -> Result<(), TextSinkError> {
        let inputs = build_unicode_inputs(text, marker)?;
        if inputs.is_empty() {
            return Ok(());
        }
        let expected = u32::try_from(inputs.len()).map_err(|_| TextSinkError::UnicodeEmitFailed)?;
        let cb_size =
            i32::try_from(size_of::<INPUT>()).map_err(|_| TextSinkError::UnicodeEmitFailed)?;
        // SAFETY: `inputs` is a contiguous slice of `expected` initialized `INPUT` values with
        // element size `cb_size == size_of::<INPUT>()`.
        let sent = unsafe { SendInput(expected, inputs.as_ptr(), cb_size) };
        if sent == expected {
            Ok(())
        } else {
            Err(TextSinkError::UnicodeEmitFailed)
        }
    }

    fn trigger_paste(&mut self, marker: u64) -> Result<(), TextSinkError> {
        let inputs = build_paste_inputs(marker)?;
        let cb_size =
            i32::try_from(size_of::<INPUT>()).map_err(|_| TextSinkError::PasteTriggerFailed)?;
        // SAFETY: `inputs` is a contiguous 4-element array of initialized `INPUT` values with
        // element size `cb_size == size_of::<INPUT>()`.
        let sent = unsafe { SendInput(4, inputs.as_ptr(), cb_size) };
        if sent == 4 {
            Ok(())
        } else {
            Err(TextSinkError::PasteTriggerFailed)
        }
    }
}

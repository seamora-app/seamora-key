//! Dedicated Windows Unicode text emission sink for Seamora Voice.

use std::mem::size_of;

use seamora_host_policy::inject::{TextSinkError, VoiceTextSink};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, SendInput,
};

/// Maximum UTF-16 code units accepted in a single atomic `SendInput` batch.
pub const MAX_UTF16_UNITS_PER_BATCH: usize = 20;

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

/// Voice-only Windows text sink emitting atomic `SendInput` Unicode batches.
///
/// Clipboard paste triggering is disabled in v0.1 (`trigger_paste` always returns
/// [`TextSinkError::PasteTriggerFailed`]).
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

    fn trigger_paste(&mut self, _marker: u64) -> Result<(), TextSinkError> {
        Err(TextSinkError::PasteTriggerFailed)
    }
}

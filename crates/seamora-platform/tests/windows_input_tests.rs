#![cfg(target_os = "windows")]

use std::mem::size_of;

use seamora_core::viet::Edit;
use seamora_platform::hook::processor::{LogicalKey, TrailingAction};
use seamora_platform::traits::{DeliveryMode, INJECTION_MARKER};
use seamora_platform::windows::input::build_edit_inputs;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, VK_BACK, VK_RETURN,
};

#[test]
fn windows_send_input_payload_matches_vkey_spec() {
    let expected_size = if size_of::<usize>() == 8 { 40 } else { 28 };
    assert_eq!(size_of::<INPUT>(), expected_size);

    let edit = Edit::between("go", "gõ");
    let seq = build_edit_inputs(&edit, TrailingAction::None, DeliveryMode::Direct, 0);
    assert_eq!(seq.len(), 4);
    unsafe {
        assert_eq!(seq[0].Anonymous.ki.wVk, VK_BACK);
        assert_eq!(seq[0].Anonymous.ki.dwFlags, 0);
        assert_eq!(seq[1].Anonymous.ki.dwFlags, KEYEVENTF_KEYUP);
        assert_eq!(seq[2].Anonymous.ki.wScan, 'õ' as u16);
        assert_eq!(seq[2].Anonymous.ki.dwFlags, KEYEVENTF_UNICODE);
        assert_eq!(
            seq[3].Anonymous.ki.dwFlags,
            KEYEVENTF_UNICODE | KEYEVENTF_KEYUP
        );
        for item in &seq {
            assert_eq!(item.Anonymous.ki.dwExtraInfo, INJECTION_MARKER as usize);
        }
    }

    let enter_seq = build_edit_inputs(
        &Edit::new(1, "exe"),
        TrailingAction::HardwareKey(LogicalKey::Enter),
        DeliveryMode::Direct,
        0,
    );
    assert_eq!(enter_seq.len(), 10);
    unsafe {
        assert_eq!(enter_seq[8].Anonymous.ki.wVk, VK_RETURN);
        assert_eq!(enter_seq[8].Anonymous.ki.dwFlags, 0);
        assert_eq!(enter_seq[9].Anonymous.ki.wVk, VK_RETURN);
        assert_eq!(enter_seq[9].Anonymous.ki.dwFlags, KEYEVENTF_KEYUP);
    }
}

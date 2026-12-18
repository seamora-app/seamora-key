#![cfg(target_os = "windows")]

use std::mem::size_of;

use seamora_core::viet::Edit;
use seamora_platform::hook::processor::{LogicalKey, TrailingAction};
use seamora_platform::traits::{DeliveryMode, INJECTION_MARKER};
use seamora_platform::windows::hook::{is_shell_chrome_class, is_supported_windows_hkl};
use seamora_platform::windows::input::build_edit_inputs;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, VK_BACK, VK_RETURN,
};

#[test]
fn windows_shell_chrome_filter_skips_taskbar_but_keeps_file_explorer() {
    assert!(is_shell_chrome_class("Shell_TrayWnd"));
    assert!(is_shell_chrome_class("Shell_SecondaryTrayWnd"));
    assert!(is_shell_chrome_class("NotifyIconOverflowWindow"));
    assert!(is_shell_chrome_class("TaskListThumbnailWnd"));
    assert!(is_shell_chrome_class("MultitaskingViewFrame"));
    assert!(!is_shell_chrome_class("CabinetWClass"));
    assert!(!is_shell_chrome_class("Notepad"));
    assert!(!is_shell_chrome_class("Chrome_WidgetWin_1"));
}

#[test]
fn windows_hkl_allows_latin_english_and_bypasses_imes() {
    // Standard English / Latin layouts
    assert!(is_supported_windows_hkl(0x0409_0409)); // English (US)
    assert!(is_supported_windows_hkl(0x0809_0809)); // English (UK)
    assert!(is_supported_windows_hkl(0x0409_0C09)); // English (Australia) + US keyboard
    assert!(is_supported_windows_hkl(0x0409_1009)); // English (Canada) + US keyboard
    assert!(is_supported_windows_hkl(0xF001_0409u32 as isize)); // US-International / substitute
    assert!(is_supported_windows_hkl(0xF002_0409u32 as isize)); // US-Dvorak / US-Apple substitute

    // Must bypass null, IMEs, Windows built-in Vietnamese keyboard/IME, and non-English layouts
    assert!(!is_supported_windows_hkl(0));
    assert!(!is_supported_windows_hkl(0xE001_0411u32 as isize)); // Japanese MS-IME
    assert!(!is_supported_windows_hkl(0xE008_0804u32 as isize)); // Chinese Pinyin IME
    assert!(!is_supported_windows_hkl(0xE001_0412u32 as isize)); // Korean IME
    assert!(!is_supported_windows_hkl(0x042A_042A)); // Windows built-in Vietnamese layout
    assert!(!is_supported_windows_hkl(0xF001_042Au32 as isize)); // Windows built-in Vietnamese Telex
    assert!(!is_supported_windows_hkl(0xE001_042Au32 as isize)); // Windows Vietnamese IME
    assert!(!is_supported_windows_hkl(0x0419_0419)); // Russian
    assert!(!is_supported_windows_hkl(0x0401_0401)); // Arabic
    assert!(!is_supported_windows_hkl(0x0407_0407)); // German QWERTZ
}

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

#[test]
fn p0_windows_delivery_profiles_and_clipboard_paste_sequence() {
    use seamora_core::app_rules::AppDeliveryOverride;
    use seamora_core::settings::Options;
    use seamora_platform::windows::hook::{
        default_windows_delivery_mode, resolve_windows_delivery_mode,
    };
    use seamora_platform::windows::input::build_clipboard_paste_inputs;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_CONTROL;

    assert_eq!(
        default_windows_delivery_mode(Some("HTKK.exe"), "ThunderRT6TextBox"),
        DeliveryMode::Clipboard
    );
    assert_eq!(
        default_windows_delivery_mode(Some("WindowsTerminal.exe"), "CASCADIA_HOSTING_WINDOW_CLASS"),
        DeliveryMode::Direct
    );
    assert_eq!(
        default_windows_delivery_mode(Some("acad.exe"), "AfxMDIFrame"),
        DeliveryMode::Direct
    );
    assert_eq!(
        default_windows_delivery_mode(Some("EXCEL.EXE"), "EXCEL7"),
        DeliveryMode::GuardChar
    );
    assert_eq!(
        default_windows_delivery_mode(Some("Zalo.exe"), "Chrome_WidgetWin_1"),
        DeliveryMode::GuardChar
    );

    let mut opts = Options::defaults();
    opts.always_use_clipboard = true;
    opts.app_profiles
        .set("WindowsTerminal.exe", AppDeliveryOverride::Direct);
    assert_eq!(
        resolve_windows_delivery_mode(Some("WindowsTerminal.exe"), "Any", &opts),
        DeliveryMode::Direct
    );
    assert_eq!(
        resolve_windows_delivery_mode(Some("MISA.exe"), "Any", &opts),
        DeliveryMode::Clipboard
    );

    let paste = build_clipboard_paste_inputs(2, TrailingAction::HardwareKey(LogicalKey::Enter), 0);
    // 2 backspaces (4 events) + Ctrl+V (4 events) + Enter (2 events) = 10 events
    assert_eq!(paste.len(), 10);
    unsafe {
        assert_eq!(paste[4].Anonymous.ki.wVk, VK_CONTROL);
        assert_eq!(paste[5].Anonymous.ki.wVk, 0x56); // 'V'
        assert_eq!(paste[8].Anonymous.ki.wVk, VK_RETURN);
        for item in &paste {
            assert_eq!(item.Anonymous.ki.dwExtraInfo, INJECTION_MARKER as usize);
        }
    }

    // Shift+Insert clipboard paste mode for legacy console hosts
    use seamora_platform::windows::input::{
        build_clipboard_paste_inputs_with_options, build_edit_inputs_with_options,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_INSERT, VK_SHIFT};
    let shift_ins = build_clipboard_paste_inputs_with_options(1, TrailingAction::None, 0, true);
    assert_eq!(shift_ins.len(), 6);
    unsafe {
        assert_eq!(shift_ins[2].Anonymous.ki.wVk, VK_SHIFT);
        assert_eq!(shift_ins[3].Anonymous.ki.wVk, VK_INSERT);
    }

    // Multi-line Shift+Enter shortcut delivery
    let ml = build_edit_inputs_with_options(
        &Edit::new(0, "a\nb"),
        TrailingAction::None,
        DeliveryMode::Direct,
        0,
        true,
    );
    // 'a' (2) + Shift+Enter (4) + 'b' (2) = 8 events
    assert_eq!(ml.len(), 8);
    unsafe {
        assert_eq!(ml[2].Anonymous.ki.wVk, VK_SHIFT);
        assert_eq!(ml[3].Anonymous.ki.wVk, VK_RETURN);
    }
}

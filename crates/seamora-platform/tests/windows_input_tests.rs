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

#[test]
fn windows_uipi_elevation_classification_and_task_scheduler_xml() {
    use seamora_platform::windows::hook::{
        ProcessIntegrity, SECURITY_MANDATORY_HIGH_RID, classify_windows_target_elevation,
    };
    use seamora_platform::windows::startup::build_elevated_task_xml;

    const MEDIUM_IL: i32 = 0x2000;
    const HIGH_IL: i32 = SECURITY_MANDATORY_HIGH_RID;
    const SYSTEM_IL: i32 = 0x4000;

    // Medium-IL Seamora Key inspecting Medium-IL Notepad -> allowed, no elevation banner
    assert_eq!(
        classify_windows_target_elevation(MEDIUM_IL, ProcessIntegrity::Level(MEDIUM_IL)),
        (true, false)
    );
    // Medium-IL Seamora Key inspecting High-IL HTKK/Admin PowerShell -> OpenProcess returns AccessDenied
    assert_eq!(
        classify_windows_target_elevation(MEDIUM_IL, ProcessIntegrity::AccessDenied),
        (false, true)
    );
    assert_eq!(
        classify_windows_target_elevation(MEDIUM_IL, ProcessIntegrity::Level(HIGH_IL)),
        (false, true)
    );
    // Already-elevated High-IL Seamora Key inspecting High-IL HTKK -> allowed, no elevation banner
    assert_eq!(
        classify_windows_target_elevation(HIGH_IL, ProcessIntegrity::Level(HIGH_IL)),
        (true, false)
    );
    // Already-elevated High-IL Seamora Key hitting SYSTEM/PPL AccessDenied -> blocked by UIPI,
    // but must NOT falsely tell an Admin user to "Restart as Admin"
    assert_eq!(
        classify_windows_target_elevation(HIGH_IL, ProcessIntegrity::AccessDenied),
        (false, false)
    );
    assert_eq!(
        classify_windows_target_elevation(HIGH_IL, ProcessIntegrity::Level(SYSTEM_IL)),
        (false, false)
    );
    // Unknown PID failure -> blocked safely, no false banner
    assert_eq!(
        classify_windows_target_elevation(MEDIUM_IL, ProcessIntegrity::Unknown),
        (false, false)
    );

    // Task Scheduler XML properly escapes paths with spaces & special characters, disables battery kills
    // and removes the default 72-hour execution timeout.
    let xml = build_elevated_task_xml(
        r#"C:\Program Files\Seamora & Key\seamora-key.exe"#,
        "--tray",
    );
    assert!(
        xml.contains("<Command>C:\\Program Files\\Seamora &amp; Key\\seamora-key.exe</Command>")
    );
    assert!(xml.contains("<Arguments>--tray</Arguments>"));
    assert!(xml.contains("<RunLevel>HighestAvailable</RunLevel>"));
    assert!(xml.contains("<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>"));
    assert!(xml.contains("<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>"));
    assert!(xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
}

#[test]
fn windows_rich_clipboard_roundtrip_and_running_apps_api() {
    use seamora_platform::apps::list_running_apps;
    use seamora_platform::clipboard::{
        RichClipboardData, read_rich_clipboard, write_rich_clipboard,
    };
    use seamora_platform::conflicts::is_system_taskbar_dark;

    // Taskbar dark/light theme query and running-app enumeration must execute safely on Windows.
    let _taskbar_dark = is_system_taskbar_dark();
    let _apps = list_running_apps();

    // Snapshot existing clipboard (if any) so the test leaves the user's clipboard intact.
    let previous = read_rich_clipboard().ok();

    let payload = RichClipboardData {
        plain: Some("Tiếng Việt chuẩn Unicode".to_string()),
        rtf: Some(r"{\rtf1\ansi {\b Ti\u7871?ng Vi\u7879?t}}".to_string()),
        html: Some("<table><tr><td><b>Tiếng Việt</b></td></tr></table>".to_string()),
    };
    if write_rich_clipboard(&payload).is_ok() {
        let read_back = read_rich_clipboard().expect("read back rich clipboard on Windows");
        assert_eq!(read_back.plain.as_deref(), Some("Tiếng Việt chuẩn Unicode"));
        assert!(
            read_back
                .rtf
                .as_deref()
                .is_some_and(|s| s.contains(r"\u7871?ng"))
        );
        assert!(
            read_back
                .html
                .as_deref()
                .is_some_and(|s| s.contains("<b>Tiếng Việt</b>"))
        );
    }

    if let Some(prev) = previous {
        let _ = write_rich_clipboard(&prev);
    }
}

#[test]
fn windows_tray_menu_hidpi_bitmap_creates_cleanly() {
    use seamora_platform::windows::tray_menu::{WinMenuBitmap, small_icon_size};

    let size = small_icon_size();
    assert!((16..=64).contains(&size));
    let rgba = vec![0xFFu8; (size * size * 4) as usize];
    let bmp = WinMenuBitmap::from_rgba(&rgba, size, size).expect("create PARGB32 HBITMAP");
    assert!(!bmp.as_raw().is_null());
}

#[test]
fn windows_input_os_adapters_preserve_markers_and_classic_password_primitive() {
    use seamora_platform::traits::{KEYBOARD_INJECTION_MARKER, VOICE_INJECTION_MARKER};

    assert_eq!(INJECTION_MARKER, KEYBOARD_INJECTION_MARKER);
    assert_eq!(
        INJECTION_MARKER,
        seamora_input_os::KEYBOARD_INJECTION_MARKER
    );
    assert_eq!(
        VOICE_INJECTION_MARKER,
        seamora_input_os::VOICE_INJECTION_MARKER
    );
    assert_ne!(INJECTION_MARKER, VOICE_INJECTION_MARKER);

    assert!(!seamora_input_os::windows::is_classic_password(
        std::ptr::null_mut()
    ));
    assert!(seamora_input_os::windows::is_classic_password_style(
        "Edit",
        seamora_input_os::windows::ES_PASSWORD
    ));
    assert!(!seamora_input_os::windows::is_classic_password_style(
        "Edit", 0
    ));
}

#[test]
fn windows_ansi_window_and_tcvn3_avoid_guard_char_and_remap_ansi_bytes() {
    use seamora_core::app_rules::AppDeliveryOverride;
    use seamora_core::converter::Charset;
    use seamora_core::settings::Options;
    use seamora_platform::windows::hook::{
        ansi_language_of_hkl, build_ansi_reverse_map_for_cp, is_raw_legacy_byte_charset,
        resolve_windows_delivery_mode_for_target,
    };
    use seamora_platform::windows::input::build_edit_inputs_with_ansi_map;

    assert!(is_raw_legacy_byte_charset(Charset::Tcvn3));
    assert!(is_raw_legacy_byte_charset(Charset::VniWindows));
    assert!(is_raw_legacy_byte_charset(Charset::Viscii));
    assert!(is_raw_legacy_byte_charset(Charset::Cp1258));
    assert!(!is_raw_legacy_byte_charset(Charset::UnicodeNfc));
    assert!(!is_raw_legacy_byte_charset(Charset::UnicodeNfd));
    assert!(!is_raw_legacy_byte_charset(Charset::Viqr));

    // ANSI window (e.g. Visual FoxPro 7 `vfp7.exe`, `IsWindowUnicode == FALSE`) must never
    // receive `GuardChar` (`U+202F`), even when `UnicodeNfc` is active.
    let unicode_opts = Options::defaults();
    assert_eq!(
        resolve_windows_delivery_mode_for_target(
            Some("vfp7.exe"),
            "VFP766000000",
            false,
            &unicode_opts,
        ),
        DeliveryMode::Direct
    );

    // TCVN3 mode must also avoid `GuardChar` (`U+202F`) on any non-overridden target.
    let mut tcvn_opts = Options::defaults();
    tcvn_opts.encoding = Charset::Tcvn3;
    assert_eq!(
        resolve_windows_delivery_mode_for_target(
            Some("vfp7.exe"),
            "VFP766000000",
            true,
            &tcvn_opts,
        ),
        DeliveryMode::Direct
    );

    // Per-app TCVN3 override must also avoid `GuardChar` when `per_app_encoding` is enabled,
    // even while global `opts.encoding` stays `UnicodeNfc` and the window is Unicode.
    let mut per_app_opts = Options::defaults();
    per_app_opts.encoding = Charset::UnicodeNfc;
    per_app_opts.per_app_encoding = true;
    per_app_opts
        .app_profiles
        .set_encoding("chrome.exe", Some(Charset::Tcvn3));
    assert_eq!(
        resolve_windows_delivery_mode_for_target(
            Some("chrome.exe"),
            "Chrome_WidgetWin_1",
            true,
            &per_app_opts,
        ),
        DeliveryMode::Direct
    );
    per_app_opts.per_app_encoding = false;
    assert_eq!(
        resolve_windows_delivery_mode_for_target(
            Some("chrome.exe"),
            "Chrome_WidgetWin_1",
            true,
            &per_app_opts,
        ),
        DeliveryMode::GuardChar
    );

    // Explicit per-app overrides and AlwaysUseClipboard still take precedence.
    tcvn_opts.always_use_clipboard = true;
    assert_eq!(
        resolve_windows_delivery_mode_for_target(
            Some("vfp7.exe"),
            "VFP766000000",
            false,
            &tcvn_opts,
        ),
        DeliveryMode::Clipboard
    );
    tcvn_opts
        .app_profiles
        .set("vfp7.exe", AppDeliveryOverride::GuardChar);
    assert_eq!(
        resolve_windows_delivery_mode_for_target(
            Some("vfp7.exe"),
            "VFP766000000",
            false,
            &tcvn_opts,
        ),
        DeliveryMode::GuardChar
    );

    // HKL language extraction matches Windows TranslateMessage layout-language rules.
    assert_eq!(ansi_language_of_hkl(0x0409_0409), 0x0409);
    assert_eq!(ansi_language_of_hkl(0x0409_042A), 0x0409);
    assert_eq!(ansi_language_of_hkl(0x042A_042A), 0x042A);
    assert_eq!(ansi_language_of_hkl(0xF001_0409u32 as isize), 0x0409);
    assert_eq!(ansi_language_of_hkl(0xE001_0411u32 as isize), 0x0411);

    // CP1252 maps 0x80 -> U+20AC (€) and preserves TCVN3 0xA1..=0xFE 1:1.
    let cp1252 = build_ansi_reverse_map_for_cp(1252);
    assert_eq!(cp1252[0x80], 0x20AC);
    assert_eq!(cp1252[0xA7], 0x00A7); // TCVN3 'Đ'
    assert_eq!(cp1252[0xB8], 0x00B8); // TCVN3 'á'
    assert_eq!(cp1252[0xD5], 0x00D5); // TCVN3 'ế'

    // CP1258 maps TCVN3 bytes like 0xD5 ('ế') -> U+01A0 ('Ơ') and 0xE3 ('ó') -> U+0103 ('ă')
    // so Windows TranslateMessage converts them back to exact bytes 0xD5 and 0xE3 in ANSI windows.
    let cp1258 = build_ansi_reverse_map_for_cp(1258);
    assert_eq!(cp1258[0xD5], 0x01A0);
    assert_eq!(cp1258[0xE3], 0x0103);
    assert_eq!(cp1258[0xF0], 0x0111);

    let seq = build_edit_inputs_with_ansi_map(
        &Edit::new(1, "\u{00D5}ng"),
        TrailingAction::None,
        DeliveryMode::Direct,
        0,
        false,
        Some(&cp1258),
    );
    // 1 backspace (2) + 3 chars (6) = 8 events; no GuardChar, and 0xD5 remapped to U+01A0.
    assert_eq!(seq.len(), 8);
    unsafe {
        assert_eq!(seq[0].Anonymous.ki.wVk, VK_BACK);
        assert_eq!(seq[2].Anonymous.ki.wScan, 0x01A0);
        assert_eq!(seq[2].Anonymous.ki.dwFlags, KEYEVENTF_UNICODE);
        assert_eq!(seq[4].Anonymous.ki.wScan, 'n' as u16);
        assert_eq!(seq[6].Anonymous.ki.wScan, 'g' as u16);
    }
}

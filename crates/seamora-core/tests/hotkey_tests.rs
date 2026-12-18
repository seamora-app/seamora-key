use std::collections::HashMap;

use seamora_core::hotkey::{HotkeyIni, HotkeySpec, TargetOs};
use seamora_core::os_hotkeys::{
    HotkeyText, MacOsHotkeys, WindowsEdition, WindowsEditions, WindowsHotkeys,
};

fn hk(s: &str) -> HotkeySpec {
    HotkeySpec::try_parse(s).unwrap()
}

#[test]
fn hotkey_spec_parsing_and_all_156_combinations() {
    let def = HotkeySpec::DEFAULT;
    assert_eq!(def.to_string(), "Alt + Z");
    assert_eq!(def.display_for(TargetOs::MacOs), "Option + Z");
    assert_eq!(def.to_ini(), "Alt+Z");
    assert!(def.is_valid());
    assert_eq!(def.win32_modifiers(), 1);
    assert_eq!(def.win32_vk(), 0x5A);
    assert_eq!(HotkeySpec::new(true, true, true, 'a').win32_modifiers(), 7);
    assert_eq!(HotkeySpec::new(true, false, false, 'q').key, 'Q');
    assert_eq!(
        HotkeySpec::new(true, true, true, 'n').to_string(),
        "Ctrl + Alt + Shift + N"
    );
    assert_eq!(
        HotkeySpec::new(true, true, true, 'n').display_for(TargetOs::MacOs),
        "Ctrl + Option + Shift + N"
    );
    assert!(!HotkeySpec::new(false, false, true, 'Z').is_valid());
    assert!(!HotkeySpec::new(false, false, false, 'Z').is_valid());
    assert!(!HotkeySpec::new(true, false, false, '1').is_valid());

    for text in [
        "Alt+Z",
        "alt + z",
        "Option + Z",
        "opt+z",
        "Z+Alt",
        "Ctrl+Alt+Shift+Z",
        " ctrl+shift+n ",
        "Control+Alt+K",
    ] {
        assert!(
            HotkeySpec::try_parse(text).is_some(),
            "should accept [{text}]"
        );
    }
    for text in [
        "",
        "Z",
        "Shift+Z",
        "Alt",
        "Alt+",
        "Alt+1",
        "Alt+ZZ",
        "Alt+Alt+Z",
        "Alt+Option+Z",
        "Alt+Z+X",
        "Win+Z",
        "Alt++Z",
        "Ctrl+Ctrl+Z",
    ] {
        assert!(
            HotkeySpec::try_parse(text).is_none(),
            "should reject [{text}]"
        );
    }
    assert_eq!(hk("Shift+Z+Ctrl"), hk("Ctrl+Shift+Z"));

    let mut combos = 0;
    for mods in 1u8..8 {
        if (mods & 3) == 0 {
            continue;
        }
        for c in 'A'..='Z' {
            let spec = HotkeySpec::new((mods & 1) != 0, (mods & 2) != 0, (mods & 4) != 0, c);
            assert_eq!(HotkeySpec::try_parse(&spec.to_ini()), Some(spec));
            assert_eq!(HotkeySpec::try_parse(&spec.to_string()), Some(spec));
            assert_eq!(
                HotkeySpec::try_parse(&spec.display_for(TargetOs::MacOs)),
                Some(spec)
            );
            combos += 1;
        }
    }
    assert_eq!(combos, 156);
}

#[test]
fn hotkey_ini_migration() {
    let mut ini = HashMap::new();
    let (en, spec) = HotkeyIni::read(&ini);
    assert!(!en);
    assert_eq!(spec, HotkeySpec::DEFAULT);

    ini.insert("AltZ".to_string(), "True".to_string());
    let (en, spec) = HotkeyIni::read(&ini);
    assert!(en);
    assert_eq!(spec, HotkeySpec::DEFAULT);

    ini.insert("AltZ".to_string(), "False".to_string());
    let (en, _) = HotkeyIni::read(&ini);
    assert!(!en);

    ini.insert("AltZ".to_string(), "True".to_string());
    ini.insert("CustomHotkey".to_string(), "False".to_string());
    ini.insert("CustomHotkeyKeys".to_string(), "Ctrl+Shift+K".to_string());
    let (en, spec) = HotkeyIni::read(&ini);
    assert!(!en);
    assert_eq!(spec.to_string(), "Ctrl + Shift + K");

    ini.insert("CustomHotkey".to_string(), "True".to_string());
    let (en, _) = HotkeyIni::read(&ini);
    assert!(en);

    ini.insert("CustomHotkeyKeys".to_string(), "Shift+K".to_string());
    let (_, spec) = HotkeyIni::read(&ini);
    assert_eq!(spec, HotkeySpec::DEFAULT);

    ini.insert("CustomHotkey".to_string(), "maybe".to_string());
    let (en, _) = HotkeyIni::read(&ini);
    assert!(!en);
}

#[test]
fn windows_and_macos_conflict_tables() {
    for h in WindowsHotkeys::all() {
        assert!(h.combo.is_valid());
        assert_ne!(h.editions, WindowsEditions::NONE);
        assert!(!h.action_en.is_empty() && !h.action_vi.is_empty());
    }
    let w10 = WindowsEdition::Windows10;
    let w11 = WindowsEdition::Windows11;
    assert!(!WindowsHotkeys::check(hk("Alt+Z"), w10).has_conflict());
    assert!(!WindowsHotkeys::check(hk("Alt+Z"), w11).has_conflict());
    assert!(!WindowsHotkeys::check(hk("Ctrl+Alt+Z"), w11).has_conflict());
    assert!(!WindowsHotkeys::check(hk("Ctrl+Alt+Shift+Z"), w11).has_conflict());
    assert!(WindowsHotkeys::check(hk("Ctrl+Shift+N"), w10).has_conflict());
    assert!(WindowsHotkeys::check(hk("Ctrl+Shift+N"), w11).has_conflict());
    assert!(!WindowsHotkeys::check(hk("Ctrl+T"), w10).has_conflict());
    assert!(WindowsHotkeys::check(hk("Ctrl+T"), w11).has_conflict());
    assert!(WindowsHotkeys::check(hk("Ctrl+Alt+R"), w10).has_conflict());
    assert!(!WindowsHotkeys::check(hk("Ctrl+Alt+R"), w11).has_conflict());
    assert!(WindowsHotkeys::check(hk("Ctrl+Alt+D"), w11).has_conflict());
    assert!(WindowsHotkeys::check(hk("Alt+Shift+P"), w11).has_conflict());
    assert!(WindowsHotkeys::check(hk("Alt+D"), w10).has_conflict());
    assert!(!WindowsHotkeys::check(hk("Ctrl+Alt+C"), w11).has_conflict());

    for combo in ["Ctrl+A", "Ctrl+C", "Ctrl+V", "Ctrl+X", "Ctrl+Y", "Ctrl+Z"] {
        assert!(WindowsHotkeys::check(hk(combo), w10).is_blocked);
        assert!(WindowsHotkeys::check(hk(combo), w11).is_blocked);
    }
    assert!(!WindowsHotkeys::check(hk("Ctrl+Shift+N"), w11).is_blocked);
    assert!(!WindowsHotkeys::check(hk("Ctrl+Alt+C"), w11).is_blocked);

    let mut blocked = 0;
    for mods in 1u8..8 {
        if (mods & 3) == 0 {
            continue;
        }
        for c in 'A'..='Z' {
            let spec = HotkeySpec::new((mods & 1) != 0, (mods & 2) != 0, (mods & 4) != 0, c);
            for ed in [w10, w11] {
                let advice = WindowsHotkeys::check(spec, ed);
                if advice.is_blocked {
                    blocked += 1;
                }
                assert!(!advice.message(true).is_empty() && !advice.message(false).is_empty());
            }
        }
    }
    assert_eq!(blocked, 12);

    let folder = WindowsHotkeys::check(hk("Ctrl+Shift+N"), w11);
    let en = folder.message(true);
    let vi = folder.message(false);
    assert!(en.contains("Ctrl + Shift + N"));
    assert!(en.contains("Windows 10, Windows 11"));
    assert!(en.contains("This computer runs Windows 11"));
    assert!(en.contains("Seamora Key"));
    assert!(vi.contains("CacCac"));
    assert_eq!(seamora_core::i18n::app_name(false), "CacCac");
    assert_eq!(seamora_core::i18n::app_name(true), "Seamora Key");
    assert!(seamora_core::i18n::accessibility_banner(false).contains("CacCac"));
    assert!(seamora_core::i18n::accessibility_banner(true).contains("Seamora Key"));
    assert!(vi.contains("Windows 10, Windows 11"));
    assert!(vi.contains("Máy này đang chạy Windows 11"));
    assert_eq!(
        folder.confirm_question(true),
        "Use Ctrl + Shift + N anyway?"
    );
    assert_eq!(folder.confirm_question(false), "Vẫn dùng Ctrl + Shift + N?");
    let parts = folder.parts(false);
    assert_eq!(parts.intro, "Ctrl + Shift + N đã là phím tắt của Windows:");
    assert_eq!(parts.bullets.len(), 1);
    assert_eq!(
        parts.bullets[0],
        "File Explorer: tạo thư mục mới (Windows 10, Windows 11)"
    );
    assert_eq!(
        vi,
        format!(
            "{}\n\n\u{2022} {}\n\n{}",
            parts.intro, parts.bullets[0], parts.outro
        )
    );
    assert!(
        WindowsHotkeys::check(hk("Ctrl+T"), w11)
            .message(true)
            .contains("Windows 11 only")
    );
    assert!(
        WindowsHotkeys::check(hk("Ctrl+Alt+R"), w10)
            .message(false)
            .contains("chỉ Windows 10")
    );

    // macOS hotkey conflict table checks
    for h in MacOsHotkeys::all() {
        assert!(h.combo.is_valid());
        assert!(!h.action_en.is_empty() && !h.action_vi.is_empty());
    }
    assert!(!MacOsHotkeys::check(hk("Alt+Z")).has_conflict());
    assert!(MacOsHotkeys::check(hk("Ctrl+C")).has_conflict());
    assert!(!MacOsHotkeys::check(hk("Ctrl+C")).is_blocked);
    assert!(MacOsHotkeys::check(hk("Option+E")).has_conflict());
    assert!(
        MacOsHotkeys::check(hk("Option+E"))
            .message(true)
            .contains("Option + E")
    );

    assert!(
        HotkeyText::register_failed(HotkeySpec::DEFAULT, TargetOs::Windows, true, None, true)
            .contains("already uses it")
    );
    assert!(
        HotkeyText::register_failed(
            HotkeySpec::DEFAULT,
            TargetOs::Windows,
            false,
            Some(5),
            false
        )
        .contains("mã lỗi 5")
    );
    assert!(
        HotkeyText::register_failed(HotkeySpec::DEFAULT, TargetOs::MacOs, true, None, true)
            .contains("Option + Z")
    );
    assert!(
        HotkeyText::turned_off(hk("Ctrl+C"), TargetOs::Windows, true, true).contains("essential")
    );
}

#[test]
fn p0_action_hotkey_spec_supports_letters_and_function_keys() {
    use seamora_core::hotkey::{ActionHotkeySpec, HotkeyKey};

    let f6 = ActionHotkeySpec::DEFAULT_OPEN_CONVERTER;
    assert_eq!(f6.to_ini(), "Ctrl+Shift+F6");
    assert_eq!(f6.display_for(TargetOs::Windows), "Ctrl + Shift + F6");
    assert_eq!(ActionHotkeySpec::try_parse("ctrl + shift + f6"), Some(f6));
    assert!(f6.as_letter_spec().is_none());

    let f9_mac = ActionHotkeySpec::default_quick_convert_for(TargetOs::MacOs);
    assert_eq!(f9_mac.display_for(TargetOs::MacOs), "Option + Shift + F9");
    assert_eq!(f9_mac.to_ini(), "Alt+Shift+F9");
    assert_eq!(
        ActionHotkeySpec::try_parse("Option + Shift + F9"),
        Some(f9_mac)
    );

    let letter = ActionHotkeySpec::try_parse("Ctrl+Alt+C").unwrap();
    assert_eq!(letter.key, HotkeyKey::Letter('C'));
    assert_eq!(letter.as_letter_spec(), Some(hk("Ctrl+Alt+C")));

    for bad in ["F6", "Shift+F6", "Ctrl+F0", "Ctrl+F13", "Alt+F9+F6", ""] {
        assert!(
            ActionHotkeySpec::try_parse(bad).is_none(),
            "should reject [{bad}]"
        );
    }
}

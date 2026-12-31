use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use seamora_core::hotkey::HotkeySpec;
use seamora_core::settings::{
    MemoryStartupAdapter, Options, SettingsStore, StartupAdapter, format_shortcuts_text,
    parse_shortcuts_text,
};
use seamora_core::viet::InputMethod;

struct FailingStartup {
    enabled: AtomicBool,
    fail_on_set: AtomicBool,
}

impl StartupAdapter for FailingStartup {
    fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::SeqCst)
    }

    fn set_enabled(&self, enabled: bool) -> io::Result<()> {
        if self.fail_on_set.load(Ordering::SeqCst) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "denied"));
        }
        self.enabled.store(enabled, Ordering::SeqCst);
        Ok(())
    }
}

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("seamora-settings-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn first_run_creates_files_and_enables_startup() {
    let dir = temp_dir("first-run");
    let startup = Arc::new(MemoryStartupAdapter::new(false));
    let store = SettingsStore::open(dir.clone(), startup.clone());

    assert!(dir.join("settings.ini").exists());
    assert!(dir.join("shortcuts.ini").exists());
    assert!(startup.is_enabled());
    assert!(store.current().startup);
    assert!(!store.current().english_ui);
    assert!(store.current().vietnamese);
    assert!(store.current().esc_restore);
    assert_eq!(store.current().method, InputMethod::Telex);
    assert!(!store.current().allow_consonant_zfwj);
    assert_eq!(store.current().shortcut_map.get("VN"), Some("Việt Nam"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn missing_settings_ini_preserves_real_os_startup_state() {
    let dir = temp_dir("missing-ini");
    let startup = Arc::new(MemoryStartupAdapter::new(false));
    let store = SettingsStore::open(dir.clone(), startup.clone());
    assert!(startup.is_enabled());

    // Simulate user disabling startup in OS and deleting settings.ini while shortcuts.ini remains
    startup.set_enabled(false).unwrap();
    std::fs::remove_file(store.settings_path()).unwrap();

    let store2 = SettingsStore::open(dir.clone(), startup.clone());
    assert!(!store2.current().startup);
    assert!(!startup.is_enabled());
    assert!(dir.join("settings.ini").exists());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn apply_startup_immediately_and_save_restore_roundtrip() {
    let dir = temp_dir("save-restore");
    let startup = Arc::new(MemoryStartupAdapter::new(false));
    let store = SettingsStore::open(dir.clone(), startup.clone());

    // Immediate startup apply does not overwrite unsaved live edits to other fields
    let mut unsaved = (*store.current()).clone();
    unsaved.method = InputMethod::Vni;
    store.set(unsaved);
    store.apply_startup(false).unwrap();
    assert!(!startup.is_enabled());
    assert!(!store.current().startup);

    // Reload from disk: method reverts to Telex while live startup stays false
    store.restore_saved();
    assert_eq!(store.current().method, InputMethod::Telex);
    assert!(!store.current().startup);

    // Modify and save
    let mut edited = (*store.current()).clone();
    edited.english_ui = true;
    edited.hotkey_enabled = true;
    edited.hotkey = HotkeySpec::new(false, true, true, 'K');
    store.set(edited);
    store.save().unwrap();

    // Fresh open verifies persistence
    let store2 = SettingsStore::open(dir.clone(), startup.clone());
    assert!(store2.current().english_ui);
    assert!(store2.current().hotkey_enabled);
    assert_eq!(store2.current().hotkey.to_ini(), "Ctrl+Shift+K");
    assert!(!store2.current().startup);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn apply_startup_error_keeps_state_clean() {
    let dir = temp_dir("fail-startup");
    let startup = Arc::new(FailingStartup {
        enabled: AtomicBool::new(true),
        fail_on_set: AtomicBool::new(false),
    });
    let store = SettingsStore::open(dir.clone(), startup.clone());
    startup.fail_on_set.store(true, Ordering::SeqCst);

    assert!(store.apply_startup(false).is_err());
    assert!(store.current().startup);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn shortcuts_text_parse_and_format_preserve_case() {
    let map = parse_shortcuts_text("# comment\n; semi\nVN=Việt Nam\nhn = Hà Nội\nbadline\n");
    assert_eq!(map.len(), 2);
    assert_eq!(map.get("vn"), Some("Việt Nam"));
    assert_eq!(format_shortcuts_text(&map), "VN=Việt Nam\nhn=Hà Nội");
    assert!(Options::defaults().semantic_eq(&Options::defaults(), true));
}

#[test]
fn p2_smart_switch_excluded_apps_and_advanced_options_roundtrip() {
    use seamora_core::app_rules::{ExcludedApps, SmartSwitchMap};

    let mut sw = SmartSwitchMap::new();
    assert!(sw.set("com.apple.Terminal", false));
    assert!(!sw.set("COM.APPLE.TERMINAL", false));
    assert!(sw.set("com.google.Chrome", true));
    let parsed_sw = SmartSwitchMap::parse_ini(&sw.format_ini());
    assert_eq!(parsed_sw.get("com.apple.terminal"), Some(false));
    assert_eq!(parsed_sw.get("com.google.chrome"), Some(true));

    let ex = ExcludedApps::parse_text("# comment\ncom.apple.Terminal\ncom.jetbrains.*\n");
    assert!(ex.contains("COM.APPLE.TERMINAL"));
    assert!(ex.contains("com.jetbrains.intellij"));
    assert!(!ex.contains("com.google.Chrome"));

    let dir = temp_dir("p2-roundtrip");
    let startup = Arc::new(MemoryStartupAdapter::new(false));
    let store = SettingsStore::open(dir.clone(), startup.clone());

    let mut edited = (*store.current()).clone();
    edited.method = InputMethod::SimpleTelex2;
    edited.smart_switch = true;
    edited.quick_telex = true;
    edited.quick_start_consonant = true;
    edited.quick_end_consonant = true;
    edited.allow_consonant_zfwj = true;
    edited.esc_restore = false;
    edited.auto_capitalize = true;
    edited.excluded_apps = ex;
    store.set(edited);
    store.save().unwrap();
    store.record_app_mode("com.apple.Terminal", false);
    store.record_app_mode("com.apple.Notes", true);

    let store2 = SettingsStore::open(dir.clone(), startup);
    let cur = store2.current();
    assert_eq!(cur.method, InputMethod::SimpleTelex2);
    assert!(cur.smart_switch);
    assert!(cur.quick_telex);
    assert!(cur.quick_start_consonant);
    assert!(cur.quick_end_consonant);
    assert!(cur.allow_consonant_zfwj);
    assert!(!cur.esc_restore);
    assert!(cur.auto_capitalize);
    assert!(store2.is_app_excluded("com.apple.terminal"));
    assert!(store2.is_app_excluded("com.jetbrains.rustrover"));
    assert_eq!(store2.lookup_app_mode("com.apple.Terminal"), Some(false));
    assert_eq!(store2.lookup_app_mode("com.apple.Notes"), Some(true));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn utf8_bom_files_from_windows_notepad_parse_cleanly() {
    use seamora_core::app_rules::{ExcludedApps, SmartSwitchMap};

    let ex = ExcludedApps::parse_text("\u{FEFF}notepad.exe\r\nCode.exe\r\n");
    assert!(ex.contains("notepad.exe"));
    assert!(ex.contains("code.exe"));

    let sw = SmartSwitchMap::parse_ini("\u{FEFF}cmd.exe=EN\r\nnotepad.exe=VN\r\n");
    assert_eq!(sw.get("cmd.exe"), Some(false));
    assert_eq!(sw.get("notepad.exe"), Some(true));

    let sc = parse_shortcuts_text("\u{FEFF}vn=Việt Nam\r\n");
    assert_eq!(sc.get("vn"), Some("Việt Nam"));

    let dir = temp_dir("utf8-bom");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("settings.ini"),
        "\u{FEFF}EnglishUi=True\r\nVietnamese=False\r\n",
    )
    .unwrap();
    std::fs::write(dir.join("excluded_apps.ini"), "\u{FEFF}notepad.exe\r\n").unwrap();
    let startup = Arc::new(MemoryStartupAdapter::new(false));
    let store = SettingsStore::open(dir.clone(), startup);
    assert!(store.current().english_ui);
    assert!(!store.current().vietnamese);
    assert!(store.is_app_excluded("notepad.exe"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn p0_app_profiles_clipboard_admin_and_converter_hotkeys_roundtrip() {
    use seamora_core::app_rules::{AppDeliveryOverride, AppProfileMap};
    use seamora_core::hotkey::ActionHotkeySpec;

    let mut profiles = AppProfileMap::new();
    assert!(profiles.set("HTKK.exe", AppDeliveryOverride::Clipboard));
    assert!(profiles.set("acad.exe", AppDeliveryOverride::Direct));
    assert!(profiles.set("com.jetbrains.*", AppDeliveryOverride::GuardChar));
    assert!(profiles.set("com.jetbrains.goland", AppDeliveryOverride::Direct));

    // Exact match wins over wildcard prefix
    assert_eq!(
        profiles.get("COM.JETBRAINS.GOLAND"),
        Some(AppDeliveryOverride::Direct)
    );
    assert_eq!(
        profiles.get("com.jetbrains.rustrover"),
        Some(AppDeliveryOverride::GuardChar)
    );
    assert_eq!(
        profiles.get("htkk.exe"),
        Some(AppDeliveryOverride::Clipboard)
    );
    assert_eq!(profiles.get("unknown.exe"), None);

    let reparsed = AppProfileMap::parse_ini(&profiles.format_file());
    assert!(reparsed.semantic_eq(&profiles));

    let dir = temp_dir("p0-roundtrip");
    let startup = Arc::new(MemoryStartupAdapter::new(false));
    let store = SettingsStore::open(dir.clone(), startup.clone());

    let mut edited = (*store.current()).clone();
    edited.always_use_clipboard = true;
    edited.run_as_admin = true;
    edited.app_profiles = profiles;
    edited.convert_hotkey_enabled = true;
    edited.convert_hotkey = ActionHotkeySpec::try_parse("Ctrl+Shift+F6").unwrap();
    edited.quick_convert_hotkey_enabled = true;
    edited.quick_convert_hotkey = ActionHotkeySpec::try_parse("Alt+Shift+F9").unwrap();
    store.set(edited);
    store.save().unwrap();

    let store2 = SettingsStore::open(dir.clone(), startup);
    let cur = store2.current();
    assert!(cur.always_use_clipboard);
    assert!(cur.run_as_admin);
    assert!(cur.convert_hotkey_enabled);
    assert_eq!(cur.convert_hotkey.to_ini(), "Ctrl+Shift+F6");
    assert!(cur.quick_convert_hotkey_enabled);
    assert_eq!(cur.quick_convert_hotkey.to_ini(), "Alt+Shift+F9");
    assert_eq!(
        store2.lookup_app_profile("HTKK.exe"),
        Some(AppDeliveryOverride::Clipboard)
    );
    assert_eq!(
        store2.lookup_app_profile("acad.exe"),
        Some(AppDeliveryOverride::Direct)
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn p1_p2_user_dict_external_macros_dynamic_tokens_and_settings_roundtrip() {
    use seamora_core::english::UserDictionary;
    use seamora_core::model::{DateTimeSnapshot, expand_shortcut_value};
    use seamora_core::settings::{ThemeMode, format_unikey_macros, parse_external_macros};

    // 1. UserDictionary parsing, case-insensitive lookup, insert/remove, formatting
    let mut dict = UserDictionary::parse_text("# domain terms\nHTKK\r\nmisa\n  k8s  \nhtkk\n");
    assert_eq!(dict.len(), 3);
    assert!(dict.contains("htkk"));
    assert!(dict.contains("HTKK"));
    assert!(dict.contains("MISA"));
    assert!(dict.insert("VRAM"));
    assert!(!dict.insert("vram"));
    assert!(dict.remove("k8s"));
    assert!(!dict.contains("k8s"));
    let reparsed = UserDictionary::parse_text(&dict.format_text());
    assert!(reparsed.semantic_eq(&dict));

    // 2. External UniKey / EVKey / OpenKey macro import & export
    let unikey_txt = "\u{FEFF};DO NOT DELETE THIS LINE*** version=1 ***\r\n\
                      vn:Việt Nam\r\n\
                      tphcm : TP. Hồ Chí Minh\r\n\
                      sig=Trân trọng,\\nPhòng Kế toán\r\n\
                      # comment line\r\n";
    let imported = parse_external_macros(unikey_txt);
    assert_eq!(imported.get("vn"), Some("Việt Nam"));
    assert_eq!(imported.get("tphcm"), Some("TP. Hồ Chí Minh"));
    assert_eq!(imported.get("sig"), Some("Trân trọng,\\nPhòng Kế toán"));
    let exported = format_unikey_macros(&imported);
    assert!(exported.starts_with(";DO NOT DELETE THIS LINE"));
    assert!(exported.contains("vn:Việt Nam"));
    let reimported = parse_external_macros(&exported);
    assert!(reimported.semantic_eq(&imported));

    // 3. DateTimeSnapshot & dynamic / multi-line shortcut expansion
    let dt = DateTimeSnapshot::from_unix_secs_offset(1_766_055_000, 7 * 3600);
    // 2025-12-18 17:50 UTC+7
    assert_eq!(dt.year, 2025);
    assert_eq!(dt.month, 12);
    assert_eq!(dt.day, 18);
    assert_eq!(dt.hour, 17);
    assert_eq!(dt.minute, 50);

    let expanded_date = expand_shortcut_value("hnay", "Hà Nội, {date_vi} ({HH}:{mm})", Some(dt));
    assert_eq!(expanded_date, "Hà Nội, ngày 18 tháng 12 năm 2025 (17:50)");
    let expanded_multi =
        expand_shortcut_value("sig", "Trân trọng,\\nNgày {date_iso}\\nSeamora", Some(dt));
    assert_eq!(expanded_multi, "Trân trọng,\nNgày 2025-12-18\nSeamora");

    // 4. Full SettingsStore persistence roundtrip for P1/P2 options & user_english.txt
    let dir = temp_dir("p1-p2-roundtrip");
    let startup = Arc::new(MemoryStartupAdapter::new(false));
    let store = SettingsStore::open(dir.clone(), startup.clone());

    let mut edited = (*store.current()).clone();
    edited.caps_lock_toggle = true;
    edited.shortcuts_in_english = true;
    edited.multiline_shift_enter = true;
    edited.theme_mode = ThemeMode::Dark;
    edited.monochrome_tray_icon = true;
    edited.mode_hud = true;
    edited.user_english = dict.clone();
    store.set(edited);
    store.save().unwrap();

    let store2 = SettingsStore::open(dir.clone(), startup);
    let cur = store2.current();
    assert!(cur.caps_lock_toggle);
    assert!(cur.shortcuts_in_english);
    assert!(cur.multiline_shift_enter);
    assert_eq!(cur.theme_mode, ThemeMode::Dark);
    assert!(cur.monochrome_tray_icon);
    assert!(cur.mode_hud);
    assert!(cur.user_english.contains("htkk"));
    assert!(cur.user_english.contains("vram"));
    assert!(cur.user_english.semantic_eq(&dict));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rename_preserves_unknown_settings_and_startup_choice() {
    let dir = temp_dir("rename-migration");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("settings.ini");
    let fixture = include_str!("fixtures/migration/settings.ini").replace(
        "[Future]",
        "VoiceEnabled=True\nVoiceHotkey=right_alt\nVoiceMode=ptt\n[Future]",
    );
    std::fs::write(&path, format!("\u{feff}{fixture}")).unwrap();
    let startup = Arc::new(MemoryStartupAdapter::new(false));
    let store = SettingsStore::open(dir.clone(), startup.clone());
    let mut edited = (*store.current()).clone();
    assert_eq!(edited.method, InputMethod::Vni);
    edited.english_ui = true;
    store.set(edited);
    store.save().unwrap();
    store.save().unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text.matches("FutureSetting=Giá trị=x").count(), 1);
    assert_eq!(text.matches("VoiceEnabled=True").count(), 1);
    assert_eq!(text.matches("VoiceHotkey=right_alt").count(), 1);
    assert_eq!(text.matches("VoiceMode=ptt").count(), 1);
    assert!(text.contains("[Future]\nMode=custom"));
    let reopened = SettingsStore::open(dir.clone(), startup);
    assert!(reopened.current().english_ui);
    assert!(!reopened.current().startup);
    assert_eq!(reopened.current().method, InputMethod::Vni);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn immediate_startup_change_only_updates_root_and_preserves_extensions() {
    let dir = temp_dir("startup-extensions");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("settings.ini");
    let extension = "[Future]\nStartup=False\nMethod=Vni\n";
    let original = format!("\u{feff}# Tiếng Việt\nstartup = False\nStartup=False\n{extension}");
    std::fs::write(&path, original).unwrap();
    let startup = Arc::new(MemoryStartupAdapter::new(false));
    let store = SettingsStore::open(dir.clone(), startup.clone());
    store.apply_startup(true).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text, format!("# Tiếng Việt\nStartup=True\n{extension}"));
    let reopened = SettingsStore::open(dir.clone(), startup);
    assert!(reopened.current().startup);
    assert_eq!(reopened.current().method, InputMethod::Telex);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn defaults_fallback_and_explicit_values_preserved() {
    let defaults = Options::defaults();
    assert_eq!(defaults.method, InputMethod::Telex);
    assert!(!defaults.allow_consonant_zfwj);

    // Missing keys in existing settings.ini fall back to Telex + allow_consonant_zfwj = false.
    let dir_missing = temp_dir("missing-method-zfwj");
    std::fs::create_dir_all(&dir_missing).unwrap();
    std::fs::write(dir_missing.join("settings.ini"), "EnglishUi=True\n").unwrap();
    let store_missing = SettingsStore::open(
        dir_missing.clone(),
        Arc::new(MemoryStartupAdapter::new(false)),
    );
    assert_eq!(store_missing.current().method, InputMethod::Telex);
    assert!(!store_missing.current().allow_consonant_zfwj);
    let _ = std::fs::remove_dir_all(&dir_missing);

    // Invalid Method falls back to Telex.
    let dir_invalid = temp_dir("invalid-method");
    std::fs::create_dir_all(&dir_invalid).unwrap();
    std::fs::write(dir_invalid.join("settings.ini"), "Method=UnknownMethod\n").unwrap();
    let store_invalid = SettingsStore::open(
        dir_invalid.clone(),
        Arc::new(MemoryStartupAdapter::new(false)),
    );
    assert_eq!(store_invalid.current().method, InputMethod::Telex);
    assert!(!store_invalid.current().allow_consonant_zfwj);
    let _ = std::fs::remove_dir_all(&dir_invalid);

    // Explicit stored values stay preserved across load and save/reopen.
    let dir_explicit = temp_dir("explicit-old-values");
    std::fs::create_dir_all(&dir_explicit).unwrap();
    std::fs::write(
        dir_explicit.join("settings.ini"),
        "Method=SimpleTelex\nAllowConsonantZfwj=True\nCustomHotkey=True\nCustomHotkeyKeys=Ctrl+Space\n",
    )
    .unwrap();
    let startup = Arc::new(MemoryStartupAdapter::new(false));
    let store_explicit = SettingsStore::open(dir_explicit.clone(), startup.clone());
    assert_eq!(store_explicit.current().method, InputMethod::SimpleTelex);
    assert!(store_explicit.current().allow_consonant_zfwj);
    assert!(store_explicit.current().hotkey_enabled);
    assert_eq!(
        store_explicit.current().hotkey,
        HotkeySpec::new(false, true, false, ' ')
    );

    store_explicit.save().unwrap();
    let reopened = SettingsStore::open(dir_explicit.clone(), startup);
    assert_eq!(reopened.current().method, InputMethod::SimpleTelex);
    assert!(reopened.current().allow_consonant_zfwj);
    assert_eq!(reopened.current().hotkey.to_ini(), "Ctrl+Space");
    let _ = std::fs::remove_dir_all(&dir_explicit);
}

#[test]
fn per_app_encoding_profiles_merge_wildcards_and_settings_roundtrip() {
    use seamora_core::app_rules::{AppDeliveryOverride, AppProfile, AppProfileMap};
    use seamora_core::converter::Charset;

    // 1. Parsing & formatting backward-compatible delivery-only, encoding-only, and combined entries.
    let raw = "\u{FEFF}# comment\n\
               HTKK.exe=Clipboard\n\
               vfp*.exe=Tcvn3\n\
               vfp7.exe=Direct\n\
               vfp9.exe=UnicodeNfc\n\
               fast.exe=Tcvn3,Direct\n\
               legacy.exe=vni\n\
               bad.exe=Direct,NotACharset\n";
    let mut profiles = AppProfileMap::parse_ini(raw);
    assert_eq!(profiles.len(), 6);
    assert_eq!(profiles.encoding_count(), 4);

    // Independent precedence per dimension: vfp7.exe gets Direct (exact) + Tcvn3 (wildcard).
    assert_eq!(
        profiles.get_profile("vfp7.exe"),
        Some(AppProfile::new(
            Some(AppDeliveryOverride::Direct),
            Some(Charset::Tcvn3)
        ))
    );
    // Exact encoding override beats wildcard encoding.
    assert_eq!(profiles.get_encoding("vfp9.exe"), Some(Charset::UnicodeNfc));
    assert_eq!(profiles.get("vfp9.exe"), None);
    // Wildcard encoding for other VFP runtimes.
    assert_eq!(profiles.get_encoding("vfp8.exe"), Some(Charset::Tcvn3));
    // Reversed token order parses identically.
    assert_eq!(
        profiles.get_profile("FAST.EXE"),
        Some(AppProfile::new(
            Some(AppDeliveryOverride::Direct),
            Some(Charset::Tcvn3)
        ))
    );
    assert_eq!(
        profiles.get_encoding("legacy.exe"),
        Some(Charset::VniWindows)
    );
    assert_eq!(profiles.get_profile("bad.exe"), None);

    // Updating one dimension preserves the other.
    assert!(profiles.set_encoding("HTKK.exe", Some(Charset::VniWindows)));
    assert_eq!(
        profiles.get_profile("HTKK.exe"),
        Some(AppProfile::new(
            Some(AppDeliveryOverride::Clipboard),
            Some(Charset::VniWindows)
        ))
    );
    assert!(profiles.set("vfp9.exe", AppDeliveryOverride::Direct));
    assert_eq!(
        profiles.get_profile("vfp9.exe"),
        Some(AppProfile::new(
            Some(AppDeliveryOverride::Direct),
            Some(Charset::UnicodeNfc)
        ))
    );

    // Round-trip through INI file format.
    let reparsed = AppProfileMap::parse_ini(&profiles.format_file());
    assert!(reparsed.semantic_eq(&profiles));

    // 2. SettingsStore persistence & effective_encoding_for_app gating.
    let dir = temp_dir("per-app-encoding-roundtrip");
    let startup = Arc::new(MemoryStartupAdapter::new(false));
    let store = SettingsStore::open(dir.clone(), startup.clone());
    assert!(!store.current().per_app_encoding);

    store.save_app_profiles_only(profiles.clone()).unwrap();
    // Disabled by default -> falls back to global UnicodeNfc even though vfp7.exe=Tcvn3 exists.
    assert_eq!(
        store.effective_encoding_for_app(Some("vfp7.exe")),
        Charset::UnicodeNfc
    );
    assert_eq!(
        store.current().app_encoding_override(Some("vfp7.exe")),
        None
    );

    // Apply immediate persistence toggle without disturbing other live edits.
    store.apply_per_app_encoding(true).unwrap();
    assert!(store.current().per_app_encoding);
    assert_eq!(
        store.effective_encoding_for_app(Some("vfp7.exe")),
        Charset::Tcvn3
    );
    assert_eq!(
        store.effective_encoding_for_app(Some("chrome.exe")),
        Charset::UnicodeNfc
    );
    assert_eq!(
        store.current().app_encoding_override(Some("vfp7.exe")),
        Some(Charset::Tcvn3)
    );
    assert_eq!(
        store.current().app_encoding_override(Some("chrome.exe")),
        None
    );

    let store2 = SettingsStore::open(dir.clone(), startup);
    assert!(store2.current().per_app_encoding);
    assert_eq!(
        store2.effective_encoding_for_app(Some("vfp7.exe")),
        Charset::Tcvn3
    );
    assert_eq!(
        store2.effective_encoding_for_app(Some("vfp9.exe")),
        Charset::UnicodeNfc
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn password_detection_mode_defaults_and_ini_roundtrip() {
    use seamora_core::settings::PasswordDetectionMode;

    let dir = temp_dir("password-detection-roundtrip");
    let startup = Arc::new(MemoryStartupAdapter::new(false));
    let store = SettingsStore::open(dir.clone(), startup.clone());
    assert_eq!(
        store.current().password_detection,
        PasswordDetectionMode::Web
    );
    assert!(store.current().password_detection.uia_enabled());
    assert!(store.current().password_detection.web_enabled());

    for mode in [
        PasswordDetectionMode::Native,
        PasswordDetectionMode::Basic,
        PasswordDetectionMode::Web,
    ] {
        let mut edited = (*store.current()).clone();
        edited.password_detection = mode;
        store.set(edited);
        store.save().unwrap();

        let reopened = SettingsStore::open(dir.clone(), startup.clone());
        assert_eq!(reopened.current().password_detection, mode);
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn save_shortcuts_and_section_restore_preserve_other_unsaved_options() {
    use seamora_core::model::ShortcutMap;

    let dir = temp_dir("shortcuts-section-dirty-state");
    let startup = Arc::new(MemoryStartupAdapter::new(false));
    let store = SettingsStore::open(dir.clone(), startup);

    // Modify an unrelated main-window option without saving.
    let mut edited = (*store.current()).clone();
    edited.auto_capitalize = !edited.auto_capitalize;
    let target_cap = edited.auto_capitalize;
    store.set(edited);
    assert_ne!(
        store.current().auto_capitalize,
        store.persisted().auto_capitalize
    );

    // Saving shortcuts alone must NOT hide the unsaved `auto_capitalize` change.
    let mut sc = ShortcutMap::new();
    sc.insert("vn", "Việt Nam");
    store.save_shortcuts_only(sc).unwrap();
    assert_ne!(
        store.current().auto_capitalize,
        store.persisted().auto_capitalize,
        "save_shortcuts_only must not overwrite unrelated persisted fields"
    );
    assert_eq!(store.current().auto_capitalize, target_cap);

    // Restoring shortcuts alone must NOT revert the unsaved `auto_capitalize` change.
    let restored = store.restore_shortcuts_only();
    assert_eq!(restored.auto_capitalize, target_cap);
    assert_ne!(
        store.current().auto_capitalize,
        store.persisted().auto_capitalize
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn non_utf8_settings_file_is_backed_up_before_falling_back_and_saving() {
    let dir = temp_dir("non-utf8-backup");
    std::fs::create_dir_all(&dir).unwrap();
    let ini = dir.join("settings.ini");
    let corrupt_bytes = [0xFFu8, 0xFE, 0x00, 0x41, 0x80];
    std::fs::write(&ini, corrupt_bytes).unwrap();

    let startup = Arc::new(MemoryStartupAdapter::new(false));
    let store = SettingsStore::open(dir.clone(), startup);
    let backup = dir.join("settings.ini.corrupt.bak");
    assert!(backup.exists(), "corrupt non-UTF-8 file must be backed up");
    assert_eq!(std::fs::read(&backup).unwrap(), corrupt_bytes);

    // Subsequent Save must succeed while keeping the backup intact.
    store.save().unwrap();
    assert_eq!(std::fs::read(&backup).unwrap(), corrupt_bytes);

    // Auxiliary config files (shortcuts, excluded apps, profiles, user English dictionary)
    // must also back up non-UTF-8 damaged files before overwriting on save.
    for aux_name in [
        "shortcuts.ini",
        "excluded_apps.ini",
        "app_profiles.ini",
        "user_english.txt",
    ] {
        let aux_path = dir.join(aux_name);
        let aux_corrupt = [0xFEu8, 0xFF, 0x99, 0x80];
        std::fs::write(&aux_path, aux_corrupt).unwrap();
    }
    store.save().unwrap();
    for aux_name in [
        "shortcuts.ini",
        "excluded_apps.ini",
        "app_profiles.ini",
        "user_english.txt",
    ] {
        let aux_backup = dir.join(format!("{aux_name}.corrupt.bak"));
        assert!(
            aux_backup.exists(),
            "{aux_name} non-UTF-8 file must be backed up before overwrite"
        );
        assert_eq!(
            std::fs::read(&aux_backup).unwrap(),
            [0xFEu8, 0xFF, 0x99, 0x80]
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}

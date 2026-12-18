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
    assert_eq!(store.current().method, InputMethod::SimpleTelex);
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

    // Reload from disk: method reverts to SimpleTelex while live startup stays false
    store.restore_saved();
    assert_eq!(store.current().method, InputMethod::SimpleTelex);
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

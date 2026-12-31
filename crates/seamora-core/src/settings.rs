use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

use crate::app_rules::{AppDeliveryOverride, AppProfileMap, ExcludedApps, SmartSwitchMap};
use crate::converter::Charset;
use crate::english::UserDictionary;
use crate::hotkey::{ActionHotkeySpec, HotkeyIni, HotkeySpec, TargetOs};
use crate::i18n::PRODUCT_NAME;
use crate::model::{ShortcutMap, TypingOptions};
use crate::viet::InputMethod;

/// UI color theme preference (P2.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ThemeMode {
    Light,
    Dark,
    #[default]
    System,
}

impl ThemeMode {
    pub const ALL: [ThemeMode; 3] = [ThemeMode::Light, ThemeMode::Dark, ThemeMode::System];

    pub fn as_ini(self) -> &'static str {
        match self {
            ThemeMode::Light => "Light",
            ThemeMode::Dark => "Dark",
            ThemeMode::System => "System",
        }
    }

    pub fn from_ini(s: &str) -> Option<Self> {
        let t = s.trim();
        if t.eq_ignore_ascii_case("Light") {
            Some(ThemeMode::Light)
        } else if t.eq_ignore_ascii_case("Dark") {
            Some(ThemeMode::Dark)
        } else if t.eq_ignore_ascii_case("System") {
            Some(ThemeMode::System)
        } else {
            None
        }
    }
}

/// Platform startup registration hook (Windows Registry Run / Task Scheduler / macOS LaunchAgent).
pub trait StartupAdapter: Send + Sync {
    fn is_enabled(&self) -> bool;
    fn set_enabled(&self, enabled: bool) -> io::Result<()>;

    /// Configure startup taking elevated-autostart preference (`run_as_admin`) into account.
    /// Platforms that do not distinguish elevated autostart default to `set_enabled`.
    fn set_enabled_with_elevation(&self, enabled: bool, run_as_admin: bool) -> io::Result<()> {
        let _ = run_as_admin;
        self.set_enabled(enabled)
    }
}

/// No-op startup adapter useful for tests and headless environments.
pub struct MemoryStartupAdapter {
    enabled: RwLock<bool>,
}

impl MemoryStartupAdapter {
    pub fn new(initial: bool) -> Self {
        Self {
            enabled: RwLock::new(initial),
        }
    }
}

impl StartupAdapter for MemoryStartupAdapter {
    fn is_enabled(&self) -> bool {
        *self.enabled.read().unwrap()
    }

    fn set_enabled(&self, enabled: bool) -> io::Result<()> {
        *self.enabled.write().unwrap() = enabled;
        Ok(())
    }
}

/// Enhanced password-field detection scope (Windows UIA; Tier 0 live Win32 `ES_PASSWORD` and
/// macOS `IsSecureEventInputEnabled` are always on and cannot be disabled).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PasswordDetectionMode {
    /// Tier 0 only (live Win32 `ES_PASSWORD` / macOS Secure Event Input). No UIA worker.
    Basic,
    /// Tier 0 + Tier 1 native UIA apps (WPF, WinUI, UWP, Qt).
    Native,
    /// Tier 0 + Tier 1 + Tier 2 browsers (Chrome, Edge, Brave, Cốc Cốc, Firefox), WebView2,
    /// and Electron login apps (excluding code editors). Default.
    #[default]
    Web,
}

impl PasswordDetectionMode {
    pub fn as_ini(self) -> &'static str {
        match self {
            PasswordDetectionMode::Basic => "Basic",
            PasswordDetectionMode::Native => "Native",
            PasswordDetectionMode::Web => "Web",
        }
    }

    pub fn from_ini(s: &str) -> Option<Self> {
        let t = s.trim();
        if t.eq_ignore_ascii_case("Basic") {
            Some(PasswordDetectionMode::Basic)
        } else if t.eq_ignore_ascii_case("Native") {
            Some(PasswordDetectionMode::Native)
        } else if t.eq_ignore_ascii_case("Web") {
            Some(PasswordDetectionMode::Web)
        } else {
            None
        }
    }

    pub const fn uia_enabled(self) -> bool {
        matches!(self, Self::Native | Self::Web)
    }

    pub const fn web_enabled(self) -> bool {
        matches!(self, Self::Web)
    }
}

/// Complete application options (100% schema parity with VKey.Net v0.8.2).
#[derive(Debug, Clone)]
pub struct Options {
    pub english_ui: bool,
    pub vietnamese: bool,
    pub method: InputMethod,
    pub encoding: Charset,
    pub both_shift: bool,
    pub ctrl_shift: bool,
    pub hotkey_enabled: bool,
    pub hotkey: HotkeySpec,
    pub modern: bool,
    pub auto_english: bool,
    pub deferred_english: bool,
    pub flexible_tone: bool,
    pub repeat_key_undo: bool,
    pub shortcuts_enabled: bool,
    pub shortcut_map: ShortcutMap,
    pub start_to_tray: bool,
    pub startup: bool,
    // P2 opt-in advanced options
    pub smart_switch: bool,
    pub per_app_encoding: bool,
    pub excluded_apps: ExcludedApps,
    pub quick_telex: bool,
    pub quick_start_consonant: bool,
    pub quick_end_consonant: bool,
    pub allow_consonant_zfwj: bool,
    pub esc_restore: bool,
    pub auto_capitalize: bool,
    // Community P0 options (per-app delivery profiles, clipboard fallback, admin elevation, converter hotkeys)
    pub always_use_clipboard: bool,
    pub app_profiles: AppProfileMap,
    pub run_as_admin: bool,
    pub convert_hotkey_enabled: bool,
    pub convert_hotkey: ActionHotkeySpec,
    pub quick_convert_hotkey_enabled: bool,
    pub quick_convert_hotkey: ActionHotkeySpec,
    // Community P1 & P2 options (CapsLock toggle, EN macros, multi-line Shift+Enter, personal dictionary, theme, monochrome tray, HUD)
    pub caps_lock_toggle: bool,
    pub shortcuts_in_english: bool,
    pub multiline_shift_enter: bool,
    pub user_english: UserDictionary,
    pub theme_mode: ThemeMode,
    pub monochrome_tray_icon: bool,
    pub mode_hud: bool,
    pub password_detection: PasswordDetectionMode,
}

impl Options {
    pub fn defaults() -> Self {
        let os = TargetOs::current();
        Self {
            english_ui: false,
            vietnamese: true,
            method: InputMethod::Telex,
            encoding: Charset::UnicodeNfc,
            both_shift: true,
            ctrl_shift: true,
            hotkey_enabled: false,
            hotkey: HotkeySpec::DEFAULT,
            modern: false,
            auto_english: true,
            deferred_english: false,
            flexible_tone: true,
            repeat_key_undo: true,
            shortcuts_enabled: false,
            shortcut_map: default_shortcuts(),
            start_to_tray: true,
            startup: true,
            smart_switch: false,
            per_app_encoding: false,
            excluded_apps: ExcludedApps::new(),
            quick_telex: false,
            quick_start_consonant: false,
            quick_end_consonant: false,
            allow_consonant_zfwj: false,
            esc_restore: true,
            auto_capitalize: false,
            always_use_clipboard: false,
            app_profiles: AppProfileMap::new(),
            run_as_admin: false,
            convert_hotkey_enabled: false,
            convert_hotkey: ActionHotkeySpec::default_open_converter_for(os),
            quick_convert_hotkey_enabled: false,
            quick_convert_hotkey: ActionHotkeySpec::default_quick_convert_for(os),
            caps_lock_toggle: false,
            shortcuts_in_english: false,
            multiline_shift_enter: false,
            user_english: UserDictionary::new(),
            theme_mode: ThemeMode::System,
            monochrome_tray_icon: false,
            mode_hud: false,
            password_detection: PasswordDetectionMode::Web,
        }
    }

    pub fn toggled(&self) -> Self {
        let mut next = self.clone();
        next.vietnamese = !next.vietnamese;
        next
    }

    pub fn with_vietnamese(&self, vietnamese: bool) -> Self {
        let mut next = self.clone();
        next.vietnamese = vietnamese;
        next
    }

    pub fn with_hotkey_enabled(&self, enabled: bool) -> Self {
        let mut next = self.clone();
        next.hotkey_enabled = enabled;
        next
    }

    pub fn with_shortcuts(&self, map: ShortcutMap) -> Self {
        let mut next = self.clone();
        next.shortcut_map = map;
        next
    }

    pub fn with_excluded_apps(&self, excluded: ExcludedApps) -> Self {
        let mut next = self.clone();
        next.excluded_apps = excluded;
        next
    }

    pub fn with_app_profiles(&self, profiles: AppProfileMap) -> Self {
        let mut next = self.clone();
        next.app_profiles = profiles;
        next
    }

    pub fn with_user_english(&self, dict: UserDictionary) -> Self {
        let mut next = self.clone();
        next.user_english = dict;
        next
    }

    pub fn with_startup(&self, startup: bool) -> Self {
        let mut next = self.clone();
        next.startup = startup;
        next
    }

    pub fn with_run_as_admin(&self, run_as_admin: bool) -> Self {
        let mut next = self.clone();
        next.run_as_admin = run_as_admin;
        next
    }

    pub fn with_per_app_encoding(&self, enabled: bool) -> Self {
        let mut next = self.clone();
        next.per_app_encoding = enabled;
        next
    }

    /// Resolve effective output encoding for a target application identifier,
    /// honoring `per_app_encoding` and per-app overrides stored in `app_profiles.ini`.
    pub fn effective_encoding_for_app(&self, app_id: Option<&str>) -> Charset {
        self.app_encoding_override(app_id).unwrap_or(self.encoding)
    }

    /// Return `Some(charset)` only when `per_app_encoding` is enabled and `app_id` matches an
    /// explicit encoding override in `app_profiles.ini`.
    pub fn app_encoding_override(&self, app_id: Option<&str>) -> Option<Charset> {
        if !self.per_app_encoding {
            return None;
        }
        app_id.and_then(|id| self.app_profiles.get_encoding(id))
    }

    pub fn as_typing_options(&self) -> TypingOptions<'_> {
        TypingOptions::new(
            self.method,
            self.modern,
            self.auto_english,
            self.flexible_tone,
            self.repeat_key_undo,
            self.deferred_english,
            self.shortcuts_enabled,
            Some(&self.shortcut_map),
        )
        .with_user_english((!self.user_english.is_empty()).then_some(&self.user_english))
        .with_advanced(
            self.quick_telex,
            self.quick_start_consonant,
            self.quick_end_consonant,
            self.allow_consonant_zfwj,
        )
    }

    pub fn semantic_eq(&self, other: &Self, include_startup: bool) -> bool {
        self.english_ui == other.english_ui
            && self.vietnamese == other.vietnamese
            && self.method == other.method
            && self.encoding == other.encoding
            && self.both_shift == other.both_shift
            && self.ctrl_shift == other.ctrl_shift
            && self.hotkey_enabled == other.hotkey_enabled
            && self.hotkey == other.hotkey
            && self.modern == other.modern
            && self.auto_english == other.auto_english
            && self.deferred_english == other.deferred_english
            && self.flexible_tone == other.flexible_tone
            && self.repeat_key_undo == other.repeat_key_undo
            && self.shortcuts_enabled == other.shortcuts_enabled
            && self.start_to_tray == other.start_to_tray
            && (!include_startup || self.startup == other.startup)
            && self.shortcut_map.semantic_eq(&other.shortcut_map)
            && self.smart_switch == other.smart_switch
            && self.per_app_encoding == other.per_app_encoding
            && self.excluded_apps.semantic_eq(&other.excluded_apps)
            && self.quick_telex == other.quick_telex
            && self.quick_start_consonant == other.quick_start_consonant
            && self.quick_end_consonant == other.quick_end_consonant
            && self.allow_consonant_zfwj == other.allow_consonant_zfwj
            && self.esc_restore == other.esc_restore
            && self.auto_capitalize == other.auto_capitalize
            && self.always_use_clipboard == other.always_use_clipboard
            && self.app_profiles.semantic_eq(&other.app_profiles)
            && self.run_as_admin == other.run_as_admin
            && self.convert_hotkey_enabled == other.convert_hotkey_enabled
            && self.convert_hotkey == other.convert_hotkey
            && self.quick_convert_hotkey_enabled == other.quick_convert_hotkey_enabled
            && self.quick_convert_hotkey == other.quick_convert_hotkey
            && self.caps_lock_toggle == other.caps_lock_toggle
            && self.shortcuts_in_english == other.shortcuts_in_english
            && self.multiline_shift_enter == other.multiline_shift_enter
            && self.user_english.semantic_eq(&other.user_english)
            && self.theme_mode == other.theme_mode
            && self.monochrome_tray_icon == other.monochrome_tray_icon
            && self.mode_hud == other.mode_hud
            && self.password_detection == other.password_detection
    }
}

pub fn default_shortcuts() -> ShortcutMap {
    let mut m = ShortcutMap::new();
    m.insert("vn", "Việt Nam");
    m.insert("hn", "Hà Nội");
    m.insert("tphn", "TP. Hà Nội");
    m.insert("hcm", "Hồ Chí Minh");
    m.insert("tphcm", "TP. Hồ Chí Minh");
    m
}

pub fn parse_shortcuts_text(text: &str) -> ShortcutMap {
    let mut map = ShortcutMap::new();
    for raw_line in text.strip_prefix('\u{FEFF}').unwrap_or(text).lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(eq) = line.find('=')
            && eq > 0
        {
            let key = line[..eq].trim();
            let val = line[eq + 1..].trim();
            if !key.is_empty() && !val.is_empty() {
                map.insert(key, val);
            }
        }
    }
    map
}

pub fn format_shortcuts_text(map: &ShortcutMap) -> String {
    map.iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Parse macro files exported from CakCak (`key=value`), UniKey, EVKey, or OpenKey
/// (`;DO NOT DELETE THIS LINE...` + `key:value`, P1.4).
pub fn parse_external_macros(text: &str) -> ShortcutMap {
    let mut map = ShortcutMap::new();
    for raw_line in text.strip_prefix('\u{FEFF}').unwrap_or(text).lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        // Prefer `=` if present before any `:`, otherwise split on first `:` (UniKey/EVKey/OpenKey).
        let eq_pos = line.find('=');
        let colon_pos = line.find(':');
        let sep = match (eq_pos, colon_pos) {
            (Some(e), Some(c)) if e < c => Some(e),
            (Some(e), None) => Some(e),
            (_, Some(c)) => Some(c),
            (None, None) => None,
        };
        if let Some(pos) = sep
            && pos > 0
        {
            let key = line[..pos].trim();
            let val = line[pos + 1..].trim();
            if !key.is_empty() && !val.is_empty() {
                map.insert(key, val);
            }
        }
    }
    map
}

/// Format shortcuts in UniKey/EVKey/OpenKey-compatible macro format (`key:value`, P1.4).
pub fn format_unikey_macros(map: &ShortcutMap) -> String {
    let mut lines = Vec::with_capacity(map.len() + 1);
    lines.push(";DO NOT DELETE THIS LINE*** version=1 ***".to_string());
    for (k, v) in map.iter() {
        let k = k.trim();
        let v = v.trim();
        if !k.is_empty() && !v.is_empty() {
            lines.push(format!("{k}:{v}"));
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

fn format_bool(b: bool) -> &'static str {
    if b { "True" } else { "False" }
}

fn parse_bool(map: &HashMap<String, String>, key: &str, default: bool) -> bool {
    map.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .and_then(|(_, v)| {
            let t = v.trim();
            if t.eq_ignore_ascii_case("true") {
                Some(true)
            } else if t.eq_ignore_ascii_case("false") {
                Some(false)
            } else {
                None
            }
        })
        .unwrap_or(default)
}

fn is_section(line: &str) -> bool {
    line.trim().starts_with('[') && line.trim().ends_with(']')
}

// Only root settings belong to this version. Keep extensions and comments intact.
fn merge_ini(existing: &str, updates: &[String]) -> String {
    let mut written = vec![false; updates.len()];
    let mut out = Vec::new();
    let mut lines = existing.trim_start_matches('\u{feff}').lines().peekable();
    while let Some(line) = lines.next_if(|line| !is_section(line)) {
        if let Some((key, _)) = line.split_once('=')
            && let Some(index) = updates.iter().position(|update| {
                update
                    .split_once('=')
                    .is_some_and(|(name, _)| name.eq_ignore_ascii_case(key.trim()))
            })
        {
            if !written[index] {
                out.push(updates[index].as_str());
                written[index] = true;
            }
        } else {
            out.push(line);
        }
    }
    for (index, update) in updates.iter().enumerate() {
        if !written[index] {
            out.push(update);
        }
    }
    out.extend(lines);
    out.join("\n") + "\n"
}

fn get_ci<'a>(map: &'a HashMap<String, String>, key: &str) -> Option<&'a str> {
    map.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.as_str())
}

fn backup_unreadable_file(path: &Path) -> io::Result<()> {
    let Some(file_name) = path.file_name() else {
        return Ok(());
    };
    let damaged_bytes = fs::read(path)?;
    // Preserve distinct damaged versions up to 16 slots rather than silently skipping when an
    // older `.corrupt.bak` already exists.
    for slot in 0u32..16 {
        let mut backup_name = file_name.to_os_string();
        if slot == 0 {
            backup_name.push(".corrupt.bak");
        } else {
            backup_name.push(format!(".corrupt.{}.bak", slot + 1));
        }
        let backup_path = path.with_file_name(backup_name);
        if !backup_path.exists() {
            return fs::write(&backup_path, &damaged_bytes);
        }
        if fs::read(&backup_path).is_ok_and(|existing| existing == damaged_bytes) {
            return Ok(());
        }
    }
    let mut overflow_name = file_name.to_os_string();
    overflow_name.push(".corrupt.latest.bak");
    fs::write(path.with_file_name(overflow_name), &damaged_bytes)
}

fn read_text_or_backup_unreadable(path: &Path) -> Option<String> {
    match fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(err) => {
            if err.kind() == io::ErrorKind::InvalidData && path.exists() {
                let _ = backup_unreadable_file(path);
            }
            None
        }
    }
}

fn ensure_backup_if_unreadable(path: &Path) -> io::Result<()> {
    if path.exists() {
        match fs::read_to_string(path) {
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::InvalidData => {
                backup_unreadable_file(path)?;
            }
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

fn write_atomic(path: &Path, content: &str) -> io::Result<()> {
    ensure_backup_if_unreadable(path)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("ini.tmp");
    fs::write(&tmp, content.as_bytes())?;
    let res = fs::rename(&tmp, path);
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res
}

struct StoreInner {
    current: Arc<Options>,
    persisted: Arc<Options>,
}

/// Persistent INI-backed settings store shared safely between UI thread and keyboard hook thread.
pub struct SettingsStore {
    inner: RwLock<StoreInner>,
    smart_switch_map: RwLock<SmartSwitchMap>,
    generation: AtomicU64,
    settings_file: PathBuf,
    shortcuts_file: PathBuf,
    app_modes_file: PathBuf,
    excluded_apps_file: PathBuf,
    app_profiles_file: PathBuf,
    user_english_file: PathBuf,
    startup: Arc<dyn StartupAdapter>,
}

impl SettingsStore {
    pub fn open(config_dir: PathBuf, startup: Arc<dyn StartupAdapter>) -> Self {
        let settings_file = config_dir.join("settings.ini");
        let shortcuts_file = config_dir.join("shortcuts.ini");
        let app_modes_file = config_dir.join("app_modes.ini");
        let excluded_apps_file = config_dir.join("excluded_apps.ini");
        let app_profiles_file = config_dir.join("app_profiles.ini");
        let user_english_file = config_dir.join("user_english.txt");
        let loaded_modes = read_text_or_backup_unreadable(&app_modes_file)
            .map(|t| SmartSwitchMap::parse_ini(&t))
            .unwrap_or_default();
        let store = Self {
            inner: RwLock::new(StoreInner {
                current: Arc::new(Options::defaults()),
                persisted: Arc::new(Options::defaults()),
            }),
            smart_switch_map: RwLock::new(loaded_modes),
            generation: AtomicU64::new(1),
            settings_file,
            shortcuts_file,
            app_modes_file,
            excluded_apps_file,
            app_profiles_file,
            user_english_file,
            startup,
        };
        let loaded = Arc::new(store.load_internal(true));
        {
            let mut g = store.inner.write().unwrap();
            g.current = Arc::clone(&loaded);
            g.persisted = loaded;
        }
        store
    }

    pub fn current(&self) -> Arc<Options> {
        Arc::clone(&self.inner.read().unwrap().current)
    }

    pub fn persisted(&self) -> Arc<Options> {
        Arc::clone(&self.inner.read().unwrap().persisted)
    }

    /// Monotonically increasing counter incremented on every live option mutation.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    pub fn settings_path(&self) -> &Path {
        &self.settings_file
    }

    pub fn shortcuts_path(&self) -> &Path {
        &self.shortcuts_file
    }

    pub fn excluded_apps_path(&self) -> &Path {
        &self.excluded_apps_file
    }

    pub fn app_profiles_path(&self) -> &Path {
        &self.app_profiles_file
    }

    pub fn user_english_path(&self) -> &Path {
        &self.user_english_file
    }

    pub fn app_modes_path(&self) -> &Path {
        &self.app_modes_file
    }

    pub fn set(&self, options: Options) {
        let arc = Arc::new(options);
        self.inner.write().unwrap().current = arc;
        self.generation.fetch_add(1, Ordering::AcqRel);
    }

    pub fn toggle_mode(&self) -> Arc<Options> {
        let mut g = self.inner.write().unwrap();
        let next = Arc::new(g.current.toggled());
        g.current = Arc::clone(&next);
        self.generation.fetch_add(1, Ordering::AcqRel);
        next
    }

    /// Update live Vietnamese/English mode directly (used by Smart Switch without marking other settings dirty).
    pub fn set_vietnamese(&self, vietnamese: bool) -> Arc<Options> {
        let mut g = self.inner.write().unwrap();
        if g.current.vietnamese == vietnamese {
            return Arc::clone(&g.current);
        }
        let next = Arc::new(g.current.with_vietnamese(vietnamese));
        g.current = Arc::clone(&next);
        g.persisted = Arc::new(g.persisted.with_vietnamese(vietnamese));
        self.generation.fetch_add(1, Ordering::AcqRel);
        next
    }

    pub fn is_app_excluded(&self, app_id: &str) -> bool {
        self.inner
            .read()
            .unwrap()
            .current
            .excluded_apps
            .contains(app_id)
    }

    pub fn lookup_app_profile(&self, app_id: &str) -> Option<AppDeliveryOverride> {
        self.inner.read().unwrap().current.app_profiles.get(app_id)
    }

    pub fn lookup_app_encoding(&self, app_id: &str) -> Option<Charset> {
        self.inner
            .read()
            .unwrap()
            .current
            .app_profiles
            .get_encoding(app_id)
    }

    pub fn effective_encoding_for_app(&self, app_id: Option<&str>) -> Charset {
        self.inner
            .read()
            .unwrap()
            .current
            .effective_encoding_for_app(app_id)
    }

    pub fn lookup_app_mode(&self, app_id: &str) -> Option<bool> {
        self.smart_switch_map.read().unwrap().get(app_id)
    }

    pub fn record_app_mode(&self, app_id: &str, vietnamese: bool) {
        let snapshot = {
            let mut m = self.smart_switch_map.write().unwrap();
            if !m.set(app_id, vietnamese) {
                return;
            }
            m.format_ini()
        };
        let _ = write_atomic(&self.app_modes_file, &snapshot);
    }

    pub fn save_excluded_apps_only(&self, excluded: ExcludedApps) -> io::Result<Arc<Options>> {
        self.save_excluded_apps_file(&excluded)?;
        let mut g = self.inner.write().unwrap();
        let next = Arc::new(g.current.with_excluded_apps(excluded.clone()));
        g.current = Arc::clone(&next);
        g.persisted = Arc::new(g.persisted.with_excluded_apps(excluded));
        self.generation.fetch_add(1, Ordering::AcqRel);
        Ok(next)
    }

    pub fn save_app_profiles_only(&self, profiles: AppProfileMap) -> io::Result<Arc<Options>> {
        self.save_app_profiles_file(&profiles)?;
        let mut g = self.inner.write().unwrap();
        let next = Arc::new(g.current.with_app_profiles(profiles.clone()));
        g.current = Arc::clone(&next);
        g.persisted = Arc::new(g.persisted.with_app_profiles(profiles));
        self.generation.fetch_add(1, Ordering::AcqRel);
        Ok(next)
    }

    pub fn save_user_english_only(&self, dict: UserDictionary) -> io::Result<Arc<Options>> {
        self.save_user_english_file(&dict)?;
        let mut g = self.inner.write().unwrap();
        let next = Arc::new(g.current.with_user_english(dict.clone()));
        g.current = Arc::clone(&next);
        g.persisted = Arc::new(g.persisted.with_user_english(dict));
        self.generation.fetch_add(1, Ordering::AcqRel);
        Ok(next)
    }

    pub fn restore_saved(&self) -> Arc<Options> {
        let reloaded = Arc::new(self.load_internal(false));
        {
            let mut g = self.inner.write().unwrap();
            g.current = Arc::clone(&reloaded);
            g.persisted = Arc::clone(&reloaded);
        }
        self.generation.fetch_add(1, Ordering::AcqRel);
        reloaded
    }

    pub fn restore_shortcuts_only(&self) -> Arc<Options> {
        let map = self.load_shortcuts_file();
        let mut g = self.inner.write().unwrap();
        let next = Arc::new(g.current.with_shortcuts(map.clone()));
        g.current = Arc::clone(&next);
        g.persisted = Arc::new(g.persisted.with_shortcuts(map));
        self.generation.fetch_add(1, Ordering::AcqRel);
        next
    }

    pub fn restore_excluded_apps_only(&self) -> Arc<Options> {
        let excluded = self.load_excluded_apps_file();
        let mut g = self.inner.write().unwrap();
        let next = Arc::new(g.current.with_excluded_apps(excluded.clone()));
        g.current = Arc::clone(&next);
        g.persisted = Arc::new(g.persisted.with_excluded_apps(excluded));
        self.generation.fetch_add(1, Ordering::AcqRel);
        next
    }

    pub fn restore_app_profiles_only(&self) -> Arc<Options> {
        let profiles = self.load_app_profiles_file();
        let mut g = self.inner.write().unwrap();
        let next = Arc::new(g.current.with_app_profiles(profiles.clone()));
        g.current = Arc::clone(&next);
        g.persisted = Arc::new(g.persisted.with_app_profiles(profiles));
        self.generation.fetch_add(1, Ordering::AcqRel);
        next
    }

    pub fn restore_user_english_only(&self) -> Arc<Options> {
        let dict = self.load_user_english_file();
        let mut g = self.inner.write().unwrap();
        let next = Arc::new(g.current.with_user_english(dict.clone()));
        g.current = Arc::clone(&next);
        g.persisted = Arc::new(g.persisted.with_user_english(dict));
        self.generation.fetch_add(1, Ordering::AcqRel);
        next
    }

    pub fn save(&self) -> io::Result<()> {
        let s = self.current();
        self.startup
            .set_enabled_with_elevation(s.startup, s.run_as_admin)?;
        self.save_shortcuts_file(&s.shortcut_map)?;
        self.save_excluded_apps_file(&s.excluded_apps)?;
        self.save_app_profiles_file(&s.app_profiles)?;
        self.save_user_english_file(&s.user_english)?;
        self.write_ini(&s)?;
        self.inner.write().unwrap().persisted = s;
        Ok(())
    }

    pub fn save_shortcuts_only(&self, map: ShortcutMap) -> io::Result<Arc<Options>> {
        self.save_shortcuts_file(&map)?;
        let mut g = self.inner.write().unwrap();
        let next = Arc::new(g.current.with_shortcuts(map.clone()));
        g.current = Arc::clone(&next);
        g.persisted = Arc::new(g.persisted.with_shortcuts(map));
        self.generation.fetch_add(1, Ordering::AcqRel);
        Ok(next)
    }

    /// Apply Startup immediately to OS + `Startup=` line in `settings.ini`, with rollback on disk error.
    pub fn apply_startup(&self, enabled: bool) -> io::Result<()> {
        let previous = self.startup.is_enabled();
        let run_as_admin = self.current().run_as_admin;
        self.startup
            .set_enabled_with_elevation(enabled, run_as_admin)?;
        if let Err(e) = self.persist_startup(enabled) {
            let _ = self
                .startup
                .set_enabled_with_elevation(previous, run_as_admin);
            return Err(e);
        }
        {
            let mut g = self.inner.write().unwrap();
            g.current = Arc::new(g.current.with_startup(enabled));
            g.persisted = Arc::new(g.persisted.with_startup(enabled));
        }
        self.generation.fetch_add(1, Ordering::AcqRel);
        Ok(())
    }

    /// Apply `RunAsAdmin` preference immediately to startup adapter (when Startup is enabled)
    /// and persist `RunAsAdmin=` in `settings.ini`, with rollback on failure.
    pub fn apply_run_as_admin(&self, enabled: bool) -> io::Result<()> {
        let cur = self.current();
        let previous = cur.run_as_admin;
        if cur.startup {
            self.startup.set_enabled_with_elevation(true, enabled)?;
        }
        if let Err(e) = self.persist_key_bool("RunAsAdmin", enabled) {
            if cur.startup {
                let _ = self.startup.set_enabled_with_elevation(true, previous);
            }
            return Err(e);
        }
        {
            let mut g = self.inner.write().unwrap();
            g.current = Arc::new(g.current.with_run_as_admin(enabled));
            g.persisted = Arc::new(g.persisted.with_run_as_admin(enabled));
        }
        self.generation.fetch_add(1, Ordering::AcqRel);
        Ok(())
    }

    /// Persist `PerAppEncoding` immediately in `settings.ini` without marking other live edits dirty.
    pub fn apply_per_app_encoding(&self, enabled: bool) -> io::Result<()> {
        self.persist_key_bool("PerAppEncoding", enabled)?;
        {
            let mut g = self.inner.write().unwrap();
            g.current = Arc::new(g.current.with_per_app_encoding(enabled));
            g.persisted = Arc::new(g.persisted.with_per_app_encoding(enabled));
        }
        self.generation.fetch_add(1, Ordering::AcqRel);
        Ok(())
    }

    fn load_shortcuts_file(&self) -> ShortcutMap {
        if !self.shortcuts_file.exists() {
            let map = default_shortcuts();
            let _ = self.save_shortcuts_file(&map);
            return map;
        }
        match read_text_or_backup_unreadable(&self.shortcuts_file) {
            Some(text) => parse_shortcuts_text(&text),
            None => default_shortcuts(),
        }
    }

    pub fn save_shortcuts_file(&self, map: &ShortcutMap) -> io::Result<()> {
        let mut lines = Vec::with_capacity(map.len() + 1);
        lines.push(format!(
            "# {PRODUCT_NAME} text shortcuts (one key=expansion per line)"
        ));
        for (k, v) in map.iter() {
            let k = k.trim();
            let v = v.trim();
            if !k.is_empty() && !v.is_empty() {
                lines.push(format!("{k}={v}"));
            }
        }
        let mut content = lines.join("\n");
        content.push('\n');
        write_atomic(&self.shortcuts_file, &content)
    }

    fn load_excluded_apps_file(&self) -> ExcludedApps {
        if !self.excluded_apps_file.exists() {
            return ExcludedApps::new();
        }
        match read_text_or_backup_unreadable(&self.excluded_apps_file) {
            Some(text) => ExcludedApps::parse_text(&text),
            None => ExcludedApps::new(),
        }
    }

    pub fn save_excluded_apps_file(&self, excluded: &ExcludedApps) -> io::Result<()> {
        write_atomic(&self.excluded_apps_file, &excluded.format_file())
    }

    fn load_app_profiles_file(&self) -> AppProfileMap {
        if !self.app_profiles_file.exists() {
            return AppProfileMap::new();
        }
        match read_text_or_backup_unreadable(&self.app_profiles_file) {
            Some(text) => AppProfileMap::parse_ini(&text),
            None => AppProfileMap::new(),
        }
    }

    pub fn save_app_profiles_file(&self, profiles: &AppProfileMap) -> io::Result<()> {
        write_atomic(&self.app_profiles_file, &profiles.format_file())
    }

    fn load_user_english_file(&self) -> UserDictionary {
        if !self.user_english_file.exists() {
            return UserDictionary::new();
        }
        match read_text_or_backup_unreadable(&self.user_english_file) {
            Some(text) => UserDictionary::parse_text(&text),
            None => UserDictionary::new(),
        }
    }

    pub fn save_user_english_file(&self, dict: &UserDictionary) -> io::Result<()> {
        write_atomic(&self.user_english_file, &dict.format_file())
    }

    fn load_internal(&self, launch: bool) -> Options {
        let ini_exists = self.settings_file.exists();
        let first_run = !ini_exists && !self.shortcuts_file.exists();
        let mut d = HashMap::new();
        if ini_exists && let Some(text) = read_text_or_backup_unreadable(&self.settings_file) {
            for line in text
                .strip_prefix('\u{FEFF}')
                .unwrap_or(&text)
                .lines()
                .take_while(|line| !is_section(line))
            {
                if let Some(i) = line.find('=')
                    && i > 0
                {
                    d.insert(
                        line[..i].trim().to_string(),
                        line[i + 1..].trim().to_string(),
                    );
                }
            }
        }
        let method = get_ci(&d, "Method")
            .and_then(InputMethod::from_ini)
            .unwrap_or(InputMethod::Telex);
        let encoding = get_ci(&d, "Encoding")
            .and_then(Charset::from_ini)
            .unwrap_or(Charset::UnicodeNfc);
        let shortcuts = self.load_shortcuts_file();
        let excluded_apps = self.load_excluded_apps_file();
        let app_profiles = self.load_app_profiles_file();
        let user_english = self.load_user_english_file();
        let theme_mode = get_ci(&d, "ThemeMode")
            .and_then(ThemeMode::from_ini)
            .unwrap_or(ThemeMode::System);
        let password_detection = get_ci(&d, "PasswordDetection")
            .and_then(PasswordDetectionMode::from_ini)
            .unwrap_or(PasswordDetectionMode::Web);

        let startup = if !launch {
            self.inner.read().unwrap().current.startup
        } else if ini_exists {
            parse_bool(&d, "Startup", true)
        } else if first_run {
            true
        } else {
            self.startup.is_enabled()
        };

        let os = TargetOs::current();
        let (hotkey_enabled, hotkey) = HotkeyIni::read(&d);
        let (convert_hotkey_enabled, convert_hotkey) = HotkeyIni::read_action(
            &d,
            HotkeyIni::CONVERT_ENABLED_NAME,
            HotkeyIni::CONVERT_KEYS_NAME,
            ActionHotkeySpec::default_open_converter_for(os),
        );
        let (quick_convert_hotkey_enabled, quick_convert_hotkey) = HotkeyIni::read_action(
            &d,
            HotkeyIni::QUICK_CONVERT_ENABLED_NAME,
            HotkeyIni::QUICK_CONVERT_KEYS_NAME,
            ActionHotkeySpec::default_quick_convert_for(os),
        );
        let run_as_admin = parse_bool(&d, "RunAsAdmin", false);
        let loaded = Options {
            english_ui: parse_bool(&d, "EnglishUi", false),
            vietnamese: parse_bool(&d, "Vietnamese", true),
            method,
            encoding,
            both_shift: parse_bool(&d, "BothShift", true),
            ctrl_shift: parse_bool(&d, "CtrlShift", true),
            hotkey_enabled,
            hotkey,
            modern: parse_bool(&d, "Modern", false),
            auto_english: parse_bool(&d, "AutoEnglish", true),
            deferred_english: parse_bool(&d, "DeferredEnglish", false),
            flexible_tone: parse_bool(&d, "FlexibleTone", true),
            repeat_key_undo: parse_bool(&d, "RepeatKeyUndo", true),
            shortcuts_enabled: parse_bool(&d, "Shortcuts", false),
            shortcut_map: shortcuts,
            start_to_tray: parse_bool(&d, "StartToTray", true),
            startup,
            smart_switch: parse_bool(&d, "SmartSwitch", false),
            per_app_encoding: parse_bool(&d, "PerAppEncoding", false),
            excluded_apps,
            quick_telex: parse_bool(&d, "QuickTelex", false),
            quick_start_consonant: parse_bool(&d, "QuickStartConsonant", false),
            quick_end_consonant: parse_bool(&d, "QuickEndConsonant", false),
            allow_consonant_zfwj: parse_bool(&d, "AllowConsonantZfwj", false),
            esc_restore: parse_bool(&d, "EscRestore", true),
            auto_capitalize: parse_bool(&d, "AutoCapitalize", false),
            always_use_clipboard: parse_bool(&d, "AlwaysUseClipboard", false),
            app_profiles,
            run_as_admin,
            convert_hotkey_enabled,
            convert_hotkey,
            quick_convert_hotkey_enabled,
            quick_convert_hotkey,
            caps_lock_toggle: parse_bool(&d, "CapsLockToggle", false),
            shortcuts_in_english: parse_bool(&d, "ShortcutsInEnglish", false),
            multiline_shift_enter: parse_bool(&d, "MultilineShiftEnter", false),
            user_english,
            theme_mode,
            monochrome_tray_icon: parse_bool(&d, "MonochromeTrayIcon", false),
            mode_hud: parse_bool(&d, "ModeHud", false),
            password_detection,
        };

        if launch {
            if ini_exists || first_run {
                let _ = self
                    .startup
                    .set_enabled_with_elevation(startup, run_as_admin);
            }
            if !ini_exists {
                let _ = self.write_ini(&loaded);
            }
        }
        loaded
    }

    fn write_ini(&self, s: &Options) -> io::Result<()> {
        let lines = [
            format!("EnglishUi={}", format_bool(s.english_ui)),
            format!("Vietnamese={}", format_bool(s.vietnamese)),
            format!("Method={}", s.method.as_ini()),
            format!("Encoding={}", s.encoding.as_ini()),
            format!("BothShift={}", format_bool(s.both_shift)),
            format!("CtrlShift={}", format_bool(s.ctrl_shift)),
            format!(
                "{}={}",
                HotkeyIni::ENABLED_NAME,
                format_bool(s.hotkey_enabled)
            ),
            format!("{}={}", HotkeyIni::KEYS_NAME, s.hotkey.to_ini()),
            format!("Modern={}", format_bool(s.modern)),
            format!("AutoEnglish={}", format_bool(s.auto_english)),
            format!("DeferredEnglish={}", format_bool(s.deferred_english)),
            format!("FlexibleTone={}", format_bool(s.flexible_tone)),
            format!("RepeatKeyUndo={}", format_bool(s.repeat_key_undo)),
            format!("Shortcuts={}", format_bool(s.shortcuts_enabled)),
            format!("StartToTray={}", format_bool(s.start_to_tray)),
            format!("Startup={}", format_bool(s.startup)),
            format!("SmartSwitch={}", format_bool(s.smart_switch)),
            format!("PerAppEncoding={}", format_bool(s.per_app_encoding)),
            format!("QuickTelex={}", format_bool(s.quick_telex)),
            format!(
                "QuickStartConsonant={}",
                format_bool(s.quick_start_consonant)
            ),
            format!("QuickEndConsonant={}", format_bool(s.quick_end_consonant)),
            format!("AllowConsonantZfwj={}", format_bool(s.allow_consonant_zfwj)),
            format!("EscRestore={}", format_bool(s.esc_restore)),
            format!("AutoCapitalize={}", format_bool(s.auto_capitalize)),
            format!("AlwaysUseClipboard={}", format_bool(s.always_use_clipboard)),
            format!("RunAsAdmin={}", format_bool(s.run_as_admin)),
            format!(
                "{}={}",
                HotkeyIni::CONVERT_ENABLED_NAME,
                format_bool(s.convert_hotkey_enabled)
            ),
            format!(
                "{}={}",
                HotkeyIni::CONVERT_KEYS_NAME,
                s.convert_hotkey.to_ini()
            ),
            format!(
                "{}={}",
                HotkeyIni::QUICK_CONVERT_ENABLED_NAME,
                format_bool(s.quick_convert_hotkey_enabled)
            ),
            format!(
                "{}={}",
                HotkeyIni::QUICK_CONVERT_KEYS_NAME,
                s.quick_convert_hotkey.to_ini()
            ),
            format!("CapsLockToggle={}", format_bool(s.caps_lock_toggle)),
            format!("ShortcutsInEnglish={}", format_bool(s.shortcuts_in_english)),
            format!(
                "MultilineShiftEnter={}",
                format_bool(s.multiline_shift_enter)
            ),
            format!("ThemeMode={}", s.theme_mode.as_ini()),
            format!("MonochromeTrayIcon={}", format_bool(s.monochrome_tray_icon)),
            format!("ModeHud={}", format_bool(s.mode_hud)),
            format!("PasswordDetection={}", s.password_detection.as_ini()),
        ];
        let existing = match fs::read_to_string(&self.settings_file) {
            Ok(text) => text,
            Err(err) if err.kind() == io::ErrorKind::NotFound => String::new(),
            Err(err) if err.kind() == io::ErrorKind::InvalidData => {
                backup_unreadable_file(&self.settings_file)?;
                String::new()
            }
            Err(err) => return Err(err),
        };
        write_atomic(&self.settings_file, &merge_ini(&existing, &lines))
    }

    fn persist_startup(&self, enabled: bool) -> io::Result<()> {
        self.persist_key_bool("Startup", enabled)
    }

    fn persist_key_bool(&self, key_name: &str, enabled: bool) -> io::Result<()> {
        if !self.settings_file.exists() {
            let mut persisted = (*self.persisted()).clone();
            if key_name.eq_ignore_ascii_case("Startup") {
                persisted.startup = enabled;
            } else if key_name.eq_ignore_ascii_case("RunAsAdmin") {
                persisted.run_as_admin = enabled;
            } else if key_name.eq_ignore_ascii_case("PerAppEncoding") {
                persisted.per_app_encoding = enabled;
            }
            return self.write_ini(&persisted);
        }
        let text = match fs::read_to_string(&self.settings_file) {
            Ok(text) => text,
            Err(err) if err.kind() == io::ErrorKind::InvalidData => {
                backup_unreadable_file(&self.settings_file)?;
                String::new()
            }
            Err(err) => return Err(err),
        };
        let update = format!("{key_name}={}", format_bool(enabled));
        write_atomic(&self.settings_file, &merge_ini(&text, &[update]))
    }
}

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

use crate::app_rules::{ExcludedApps, SmartSwitchMap};
use crate::converter::Charset;
use crate::hotkey::{HotkeyIni, HotkeySpec};
use crate::i18n::PRODUCT_NAME;
use crate::model::{ShortcutMap, TypingOptions};
use crate::viet::InputMethod;

/// Platform startup registration hook (Windows Registry Run / macOS LaunchAgent).
pub trait StartupAdapter: Send + Sync {
    fn is_enabled(&self) -> bool;
    fn set_enabled(&self, enabled: bool) -> io::Result<()>;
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
    pub excluded_apps: ExcludedApps,
    pub quick_telex: bool,
    pub quick_start_consonant: bool,
    pub quick_end_consonant: bool,
    pub allow_consonant_zfwj: bool,
    pub esc_restore: bool,
    pub auto_capitalize: bool,
}

impl Options {
    pub fn defaults() -> Self {
        Self {
            english_ui: false,
            vietnamese: true,
            method: InputMethod::SimpleTelex,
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
            excluded_apps: ExcludedApps::new(),
            quick_telex: false,
            quick_start_consonant: false,
            quick_end_consonant: false,
            allow_consonant_zfwj: false,
            esc_restore: false,
            auto_capitalize: false,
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

    pub fn with_startup(&self, startup: bool) -> Self {
        let mut next = self.clone();
        next.startup = startup;
        next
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
            && self.excluded_apps.semantic_eq(&other.excluded_apps)
            && self.quick_telex == other.quick_telex
            && self.quick_start_consonant == other.quick_start_consonant
            && self.quick_end_consonant == other.quick_end_consonant
            && self.allow_consonant_zfwj == other.allow_consonant_zfwj
            && self.esc_restore == other.esc_restore
            && self.auto_capitalize == other.auto_capitalize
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

fn get_ci<'a>(map: &'a HashMap<String, String>, key: &str) -> Option<&'a str> {
    map.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.as_str())
}

fn write_atomic(path: &Path, content: &str) -> io::Result<()> {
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
    startup: Arc<dyn StartupAdapter>,
}

impl SettingsStore {
    pub fn open(config_dir: PathBuf, startup: Arc<dyn StartupAdapter>) -> Self {
        let settings_file = config_dir.join("settings.ini");
        let shortcuts_file = config_dir.join("shortcuts.ini");
        let app_modes_file = config_dir.join("app_modes.ini");
        let excluded_apps_file = config_dir.join("excluded_apps.ini");
        let loaded_modes = fs::read_to_string(&app_modes_file)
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

    pub fn save(&self) -> io::Result<()> {
        let s = self.current();
        self.startup.set_enabled(s.startup)?;
        self.save_shortcuts_file(&s.shortcut_map)?;
        self.save_excluded_apps_file(&s.excluded_apps)?;
        self.write_ini(&s)?;
        self.inner.write().unwrap().persisted = s;
        Ok(())
    }

    pub fn save_shortcuts_only(&self, map: ShortcutMap) -> io::Result<Arc<Options>> {
        self.save_shortcuts_file(&map)?;
        let mut g = self.inner.write().unwrap();
        let next = Arc::new(g.current.with_shortcuts(map));
        g.current = Arc::clone(&next);
        g.persisted = Arc::clone(&next);
        self.generation.fetch_add(1, Ordering::AcqRel);
        Ok(next)
    }

    /// Apply Startup immediately to OS + `Startup=` line in `settings.ini`, with rollback on disk error.
    pub fn apply_startup(&self, enabled: bool) -> io::Result<()> {
        let previous = self.startup.is_enabled();
        self.startup.set_enabled(enabled)?;
        if let Err(e) = self.persist_startup(enabled) {
            let _ = self.startup.set_enabled(previous);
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

    fn load_shortcuts_file(&self) -> ShortcutMap {
        if !self.shortcuts_file.exists() {
            let map = default_shortcuts();
            let _ = self.save_shortcuts_file(&map);
            return map;
        }
        match fs::read_to_string(&self.shortcuts_file) {
            Ok(text) => parse_shortcuts_text(&text),
            Err(_) => default_shortcuts(),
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
        match fs::read_to_string(&self.excluded_apps_file) {
            Ok(text) => ExcludedApps::parse_text(&text),
            Err(_) => ExcludedApps::new(),
        }
    }

    pub fn save_excluded_apps_file(&self, excluded: &ExcludedApps) -> io::Result<()> {
        write_atomic(&self.excluded_apps_file, &excluded.format_file())
    }

    fn load_internal(&self, launch: bool) -> Options {
        let ini_exists = self.settings_file.exists();
        let first_run = !ini_exists && !self.shortcuts_file.exists();
        let mut d = HashMap::new();
        if ini_exists && let Ok(text) = fs::read_to_string(&self.settings_file) {
            for line in text.strip_prefix('\u{FEFF}').unwrap_or(&text).lines() {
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
            .unwrap_or(InputMethod::SimpleTelex);
        let encoding = get_ci(&d, "Encoding")
            .and_then(Charset::from_ini)
            .unwrap_or(Charset::UnicodeNfc);
        let shortcuts = self.load_shortcuts_file();
        let excluded_apps = self.load_excluded_apps_file();

        let startup = if !launch {
            self.inner.read().unwrap().current.startup
        } else if ini_exists {
            parse_bool(&d, "Startup", true)
        } else if first_run {
            true
        } else {
            self.startup.is_enabled()
        };

        let (hotkey_enabled, hotkey) = HotkeyIni::read(&d);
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
            excluded_apps,
            quick_telex: parse_bool(&d, "QuickTelex", false),
            quick_start_consonant: parse_bool(&d, "QuickStartConsonant", false),
            quick_end_consonant: parse_bool(&d, "QuickEndConsonant", false),
            allow_consonant_zfwj: parse_bool(&d, "AllowConsonantZfwj", false),
            esc_restore: parse_bool(&d, "EscRestore", false),
            auto_capitalize: parse_bool(&d, "AutoCapitalize", false),
        };

        if launch {
            if ini_exists || first_run {
                let _ = self.startup.set_enabled(startup);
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
            format!("QuickTelex={}", format_bool(s.quick_telex)),
            format!(
                "QuickStartConsonant={}",
                format_bool(s.quick_start_consonant)
            ),
            format!("QuickEndConsonant={}", format_bool(s.quick_end_consonant)),
            format!("AllowConsonantZfwj={}", format_bool(s.allow_consonant_zfwj)),
            format!("EscRestore={}", format_bool(s.esc_restore)),
            format!("AutoCapitalize={}", format_bool(s.auto_capitalize)),
        ];
        let mut content = lines.join("\n");
        content.push('\n');
        write_atomic(&self.settings_file, &content)
    }

    fn persist_startup(&self, enabled: bool) -> io::Result<()> {
        if !self.settings_file.exists() {
            let persisted = self.persisted();
            return self.write_ini(&persisted.with_startup(enabled));
        }
        let text = fs::read_to_string(&self.settings_file)?;
        let mut out_lines = Vec::new();
        let mut found = false;
        for line in text.lines() {
            if line.len() >= 8 && line[..8].eq_ignore_ascii_case("Startup=") {
                if !found {
                    out_lines.push(format!("Startup={}", format_bool(enabled)));
                    found = true;
                }
            } else {
                out_lines.push(line.to_string());
            }
        }
        if !found {
            out_lines.push(format!("Startup={}", format_bool(enabled)));
        }
        let mut content = out_lines.join("\n");
        content.push('\n');
        write_atomic(&self.settings_file, &content)
    }
}

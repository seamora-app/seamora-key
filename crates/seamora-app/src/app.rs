use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender};
use futures_util::StreamExt;
use global_hotkey::{GlobalHotKeyEvent, HotKeyState};
use iced::keyboard::{self, Key, key::Named};
use iced::widget::text_editor;
use iced::{Element, Size, Subscription, Task, Theme, window};
use seamora_core::app_rules::ExcludedApps;
use seamora_core::converter::{self, Charset};
use seamora_core::hotkey::{HotkeySpec, TargetOs};
use seamora_core::i18n::{injection_failed_notice, t};
use seamora_core::os_hotkeys::HotkeyText;
use seamora_core::settings::{Options, SettingsStore, format_shortcuts_text, parse_shortcuts_text};
use seamora_core::viet::InputMethod;
use seamora_platform::hotkey::PlatformHotkeyManager;
use seamora_platform::traits::{HookEvent, HotkeyRegisterError, PermissionStatus};
use seamora_platform::{
    PlatformInputHook, SingleInstanceGuard, activate_app_on_main_thread, check_hotkey_conflicts,
    check_permissions, configure_background_app_on_main_thread, open_accessibility_settings,
    open_external_url, paths, platform_startup_for, prompt_accessibility_permission,
};
use seamora_voice_api::{
    Edition, NoopVoiceController, VoiceController, VoiceEvent, VoicePermissionStatus, VoiceStatus,
};
use tray_icon::menu::MenuEvent;
use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};

use crate::AppConfig;

use crate::icons;
use crate::tray::{TrayController, TrayMenuIds};
use crate::ui::about::AboutTab;
use crate::ui::converter::ConverterState;
use crate::ui::dialog::{ConfirmAction, DialogKind, DialogState};
use crate::ui::excluded_apps::ExcludedAppsEditorState;
use crate::ui::main_window::MainTab;
use crate::ui::shortcuts::ShortcutsEditorState;
use crate::ui::{
    about, converter as ui_converter, dialog as ui_dialog, excluded_apps, main_window, shortcuts,
};

#[derive(Debug, Clone)]
pub enum PlatformBridgeEvent {
    Tray(TrayIconEvent),
    Menu(MenuEvent),
    HotKey(GlobalHotKeyEvent),
    Hook(HookEvent),
    Voice(VoiceEvent),
    TrayClickTimeout(u64),
    #[cfg(target_os = "macos")]
    RefreshMacContext,
}

struct BridgeChannel {
    tx: UnboundedSender<PlatformBridgeEvent>,
    rx: Mutex<Option<UnboundedReceiver<PlatformBridgeEvent>>>,
}

static BRIDGE: OnceLock<BridgeChannel> = OnceLock::new();
static START_SILENT: OnceLock<bool> = OnceLock::new();
static INSTANCE_GUARD: OnceLock<Mutex<Option<SingleInstanceGuard>>> = OnceLock::new();
static APP_CONFIG: OnceLock<Mutex<Option<AppConfig>>> = OnceLock::new();

pub fn init_globals(silent: bool, guard: SingleInstanceGuard, config: AppConfig) {
    let _ = START_SILENT.set(silent);
    let _ = INSTANCE_GUARD.set(Mutex::new(Some(guard)));
    let _ = APP_CONFIG.set(Mutex::new(Some(config)));

    let (tx, rx) = futures_channel::mpsc::unbounded();
    let _ = BRIDGE.set(BridgeChannel {
        tx: tx.clone(),
        rx: Mutex::new(Some(rx)),
    });

    let tx_tray = tx.clone();
    TrayIconEvent::set_event_handler(Some(move |ev| {
        let _ = tx_tray.unbounded_send(PlatformBridgeEvent::Tray(ev));
    }));

    let tx_menu = tx.clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |ev| {
        let _ = tx_menu.unbounded_send(PlatformBridgeEvent::Menu(ev));
    })));

    let tx_hk = tx.clone();
    GlobalHotKeyEvent::set_event_handler(Some(move |ev| {
        let _ = tx_hk.unbounded_send(PlatformBridgeEvent::HotKey(ev));
    }));

    #[cfg(target_os = "macos")]
    {
        // Lightweight macOS context sync tick (refreshes frontmost app + TIS input source on main thread;
        // causes 0 redraws when no window is open).
        let tx_mac = tx;
        let _ = thread::Builder::new()
            .name("seamora-key macOS context sync".to_string())
            .spawn(move || {
                loop {
                    thread::sleep(Duration::from_millis(250));
                    if tx_mac
                        .unbounded_send(PlatformBridgeEvent::RefreshMacContext)
                        .is_err()
                    {
                        break;
                    }
                }
            });
    }
}

fn bridge_tx() -> Option<UnboundedSender<PlatformBridgeEvent>> {
    BRIDGE.get().map(|b| b.tx.clone())
}

fn bridge_stream() -> impl futures_util::Stream<Item = Message> {
    let rx = BRIDGE
        .get()
        .and_then(|b| b.rx.lock().ok().and_then(|mut g| g.take()));
    match rx {
        Some(receiver) => receiver.map(Message::Bridge).boxed(),
        None => futures_util::stream::pending().boxed(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WindowKind {
    Main,
    Converter,
    Shortcuts,
    ExcludedApps,
    About,
    Dialog,
}

#[derive(Debug, Clone)]
pub enum Message {
    InitPlatformOnMainThread,
    Bridge(PlatformBridgeEvent),
    WindowOpened(window::Id),
    WindowCloseRequested(window::Id),
    WindowClosed(window::Id),
    KeyPressed(keyboard::Event),

    // Main Control Panel options
    SetEnglishUi(bool),
    SetVietnamese(bool),
    SetMethod(InputMethod),
    SetEncoding(Charset),
    SetBothShift(bool),
    SetCtrlShift(bool),
    ToggleHotkeyEnabled(bool),
    ToggleHotkeyAlt(bool),
    ToggleHotkeyCtrl(bool),
    ToggleHotkeyShift(bool),
    SetHotkeyKey(char),
    SetModern(bool),
    SetAutoEnglish(bool),
    SetDeferredEnglish(bool),
    SetFlexibleTone(bool),
    SetRepeatKeyUndo(bool),
    SetShortcutsEnabled(bool),
    SetStartToTray(bool),
    ToggleStartupImmediate(bool),
    SetMainTab(MainTab),
    SetSmartSwitch(bool),
    SetQuickTelex(bool),
    SetQuickStartConsonant(bool),
    SetQuickEndConsonant(bool),
    SetAllowConsonantZfwj(bool),
    SetEscRestore(bool),
    SetAutoCapitalize(bool),

    // Main Control Panel buttons
    ApplyDefaults,
    RevertToSaved,
    SaveOptions,
    OpenConverter,
    HideToTray,
    ExitApp,
    OpenAbout,
    SetAboutTab(AboutTab),
    OpenExternalUrl(&'static str),
    CloseAbout,
    OpenShortcuts,
    OpenExcludedApps,
    OpenAccessibilitySettings,
    RecheckPermissions,

    // Shortcuts editor
    ShortcutsEditorAction(text_editor::Action),
    ShortcutsSave,
    ShortcutsRestore,

    // Excluded apps editor
    ExcludedAppsEditorAction(text_editor::Action),
    ExcludedAppsAddRecent,
    ExcludedAppsSave,
    ExcludedAppsRestore,

    // Converter
    ConverterSourceChanged(Charset),
    ConverterTargetChanged(Charset),
    ConverterSwapEncodings,
    ConverterInputAction(text_editor::Action),
    ConverterOutputAction(text_editor::Action),
    ConverterReadClipboard,
    ConverterConvert,
    ConverterFile,
    ConverterRequestCopy,
    CloseConverter,

    // Modal dialog
    DialogConfirm,
    DialogDismiss,
}

const TRAY_CLICK_DEBOUNCE_MS: u64 = 220;
const TRAY_DBLCLICK_SUPPRESS_UP_MS: u64 = 500;
const TRAY_DBLCLICK_UNDO_WINDOW_MS: u64 = 600;

#[derive(Debug, Default)]
struct TrayClickTracker {
    pending_seq: Option<u64>,
    seq_counter: u64,
    suppress_left_up_until: Option<Instant>,
    last_single_toggle: Option<(Instant, bool)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrayClickOutcome {
    None,
    ScheduleTimeout(u64),
    OpenMain { undo_to_vietnamese: Option<bool> },
    ToggleMode,
}

impl TrayClickTracker {
    fn on_external_mode_change(&mut self) {
        self.last_single_toggle = None;
    }

    fn on_double_click(&mut self, now: Instant) -> TrayClickOutcome {
        self.pending_seq = None;
        self.suppress_left_up_until =
            Some(now + Duration::from_millis(TRAY_DBLCLICK_SUPPRESS_UP_MS));
        let undo_to_vietnamese = self.last_single_toggle.take().and_then(|(at, prev_vi)| {
            (now.saturating_duration_since(at)
                <= Duration::from_millis(TRAY_DBLCLICK_UNDO_WINDOW_MS))
            .then_some(prev_vi)
        });
        TrayClickOutcome::OpenMain { undo_to_vietnamese }
    }

    fn on_left_up(&mut self, now: Instant) -> TrayClickOutcome {
        if let Some(until) = self.suppress_left_up_until.take()
            && now <= until
        {
            return TrayClickOutcome::None;
        }
        if self.pending_seq.take().is_some() {
            // Second click within debounce window -> open Control Panel (handles macOS double-click too).
            self.last_single_toggle = None;
            return TrayClickOutcome::OpenMain {
                undo_to_vietnamese: None,
            };
        }
        self.seq_counter = self.seq_counter.wrapping_add(1);
        let seq = self.seq_counter;
        self.pending_seq = Some(seq);
        TrayClickOutcome::ScheduleTimeout(seq)
    }

    fn on_timeout(&mut self, seq: u64, now: Instant, prev_vietnamese: bool) -> TrayClickOutcome {
        if self.pending_seq == Some(seq) {
            self.pending_seq = None;
            self.last_single_toggle = Some((now, prev_vietnamese));
            TrayClickOutcome::ToggleMode
        } else {
            TrayClickOutcome::None
        }
    }
}

pub struct App {
    edition: Edition,
    voice: Arc<dyn VoiceController>,
    voice_status: VoiceStatus,
    voice_permission: VoicePermissionStatus,
    store: Arc<SettingsStore>,
    cached_opts: Options,
    cached_save_enabled: bool,
    startup_saved_notice: bool,
    main_tab: MainTab,
    last_external_app_id: Option<String>,
    active_app_excluded: Option<String>,
    hook: Option<PlatformInputHook>,
    hook_ok: bool,
    hook_error: Option<String>,
    permission: PermissionStatus,
    tray: Option<TrayController>,
    menu_ids: Option<TrayMenuIds>,
    hotkey_manager: Option<PlatformHotkeyManager>,
    hotkey_held: bool,
    windows: HashMap<window::Id, WindowKind>,
    tray_clicks: TrayClickTracker,
    shortcuts_editor: ShortcutsEditorState,
    excluded_apps_editor: ExcludedAppsEditorState,
    converter_state: ConverterState,
    about_tab: AboutTab,
    dialog_state: Option<DialogState>,
}

impl App {
    pub fn boot() -> (Self, Task<Message>) {
        let config = APP_CONFIG
            .get()
            .and_then(|m| m.lock().ok().and_then(|mut g| g.take()))
            .unwrap_or_else(|| AppConfig {
                edition: Edition::Lite,
                voice: Arc::new(NoopVoiceController),
            });
        let edition = config.edition;
        let voice = config.voice;

        let startup = platform_startup_for(
            edition.bundle_id(),
            edition.sibling_bundle_id(),
            edition.binary_slug(),
            edition.sibling_binary_slug(),
        );
        let store = Arc::new(SettingsStore::open(paths::config_dir(), startup));
        let initial_shortcuts = format_shortcuts_text(&store.current().shortcut_map);
        let initial_excluded = store.current().excluded_apps.format_text();
        let permission = check_permissions();

        let tx_opt = bridge_tx();
        let tx_hook = tx_opt.clone();
        let sink: seamora_platform::traits::HookEventSink = Arc::new(move |ev| {
            if let Some(tx) = &tx_hook {
                let _ = tx.unbounded_send(PlatformBridgeEvent::Hook(ev));
            }
        });

        let (hook, hook_ok, hook_error) = match PlatformInputHook::start(Arc::clone(&store), sink) {
            Ok(h) => (Some(h), true, None),
            Err(e) => (None, false, Some(e)),
        };

        if voice.is_available() {
            let tx_voice = tx_opt;
            let voice_sink: seamora_voice_api::VoiceEventSink = Arc::new(move |ev| {
                if let Some(tx) = &tx_voice {
                    let _ = tx.unbounded_send(PlatformBridgeEvent::Voice(ev));
                }
            });
            let _ = voice.start(voice_sink);
        }
        let voice_status = voice.status();
        let voice_permission = voice.permission_status();

        let cached_opts = (*store.current()).clone();
        let app = Self {
            edition,
            voice,
            voice_status,
            voice_permission,
            store,
            cached_opts,
            cached_save_enabled: false,
            startup_saved_notice: false,
            main_tab: MainTab::General,
            last_external_app_id: None,
            active_app_excluded: None,
            hook,
            hook_ok,
            hook_error,
            permission,
            tray: None,
            menu_ids: None,
            hotkey_manager: None,
            hotkey_held: false,
            windows: HashMap::new(),
            tray_clicks: TrayClickTracker::default(),
            shortcuts_editor: ShortcutsEditorState::new(initial_shortcuts),
            excluded_apps_editor: ExcludedAppsEditorState::new(initial_excluded),
            converter_state: ConverterState::default(),
            about_tab: AboutTab::Overview,
            dialog_state: None,
        };

        (app, Task::done(Message::InitPlatformOnMainThread))
    }

    pub fn title(&self, id: window::Id) -> String {
        let en = self.store.current().english_ui;
        let name = self.edition.display_name(en);
        match self.windows.get(&id) {
            Some(WindowKind::Main) => name.to_string(),
            Some(WindowKind::Converter) => format!(
                "{name} — {}",
                t(en, "Công cụ chuyển mã", "Encoding converter")
            ),
            Some(WindowKind::Shortcuts) => {
                format!("{name} — {}", t(en, "Gõ tắt văn bản", "Text shortcuts"))
            }
            Some(WindowKind::ExcludedApps) => {
                format!(
                    "{name} — {}",
                    t(en, "Ứng dụng loại trừ", "Excluded applications")
                )
            }
            Some(WindowKind::About) => {
                format!("{}{name}", t(en, "Thông tin về ", "About "))
            }
            Some(WindowKind::Dialog) => name.to_string(),
            None => name.to_string(),
        }
    }

    pub fn theme(&self, _id: window::Id) -> Theme {
        crate::ui::app_theme()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![
            Subscription::run(bridge_stream),
            window::close_requests().map(Message::WindowCloseRequested),
            window::close_events().map(Message::WindowClosed),
        ];
        if self.dialog_state.is_some() {
            subs.push(keyboard::listen().map(Message::KeyPressed));
        }
        Subscription::batch(subs)
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::InitPlatformOnMainThread => {
                configure_background_app_on_main_thread();
                let opts = self.store.current();
                match TrayController::create(
                    self.edition,
                    &opts,
                    self.hook_ok,
                    self.permission,
                    self.voice_status,
                ) {
                    Ok((tray, ids)) => {
                        self.tray = Some(tray);
                        self.menu_ids = Some(ids);
                    }
                    Err(e) => {
                        self.hook_error = Some(format!("Tray unavailable: {e}"));
                    }
                }
                match PlatformHotkeyManager::new() {
                    Ok(mgr) => self.hotkey_manager = Some(mgr),
                    Err(e) => {
                        if self.hook_error.is_none() {
                            self.hook_error = Some(format!("Global hotkey unavailable: {e}"));
                        }
                    }
                }
                let mut tasks = Vec::new();
                if let Some(t) = self.sync_hotkey_on_load() {
                    tasks.push(t);
                }
                let silent = START_SILENT.get().copied().unwrap_or(false);
                if (!silent && !opts.start_to_tray)
                    || !self.hook_ok
                    || self.permission != PermissionStatus::Granted
                {
                    tasks.push(self.open_or_focus(WindowKind::Main));
                }
                Task::batch(tasks)
            }

            Message::Bridge(ev) => self.handle_bridge_event(ev),

            Message::WindowOpened(id) => {
                activate_app_on_main_thread();
                window::gain_focus(id)
            }

            Message::WindowCloseRequested(id) => {
                if let Some(kind) = self.windows.remove(&id)
                    && kind == WindowKind::Dialog
                {
                    self.dialog_state = None;
                }
                window::close(id)
            }

            Message::WindowClosed(id) => {
                if let Some(kind) = self.windows.remove(&id)
                    && kind == WindowKind::Dialog
                {
                    self.dialog_state = None;
                }
                Task::none()
            }

            Message::KeyPressed(ev) => {
                if self.dialog_state.is_some()
                    && let keyboard::Event::KeyPressed { key, .. } = ev
                    && matches!(key, Key::Named(Named::Escape) | Key::Named(Named::Enter))
                {
                    return self.dismiss_dialog();
                }
                Task::none()
            }

            Message::SetEnglishUi(v) => {
                self.mutate_live(|o| o.english_ui = v);
                Task::none()
            }
            Message::SetVietnamese(v) => {
                self.tray_clicks.on_external_mode_change();
                self.mutate_live(|o| o.vietnamese = v);
                self.record_smart_switch_for_current_app(v);
                Task::none()
            }
            Message::SetMethod(m) => {
                self.mutate_live(|o| o.method = m);
                Task::none()
            }
            Message::SetEncoding(c) => {
                self.mutate_live(|o| o.encoding = c);
                Task::none()
            }
            Message::SetBothShift(v) => {
                self.mutate_live(|o| o.both_shift = v);
                Task::none()
            }
            Message::SetCtrlShift(v) => {
                self.mutate_live(|o| o.ctrl_shift = v);
                Task::none()
            }
            Message::ToggleHotkeyEnabled(enable) => {
                if !enable {
                    if let Some(mgr) = self.hotkey_manager.as_mut() {
                        mgr.unregister();
                    }
                    self.mutate_live(|o| o.hotkey_enabled = false);
                    Task::none()
                } else {
                    let spec = self.store.current().hotkey;
                    self.try_activate_hotkey(spec)
                }
            }
            Message::ToggleHotkeyAlt(v) => {
                let mut spec = self.store.current().hotkey;
                if !v && !spec.ctrl {
                    return Task::none();
                }
                spec.alt = v;
                self.try_activate_hotkey(spec)
            }
            Message::ToggleHotkeyCtrl(v) => {
                let mut spec = self.store.current().hotkey;
                if !v && !spec.alt {
                    return Task::none();
                }
                spec.ctrl = v;
                self.try_activate_hotkey(spec)
            }
            Message::ToggleHotkeyShift(v) => {
                let mut spec = self.store.current().hotkey;
                spec.shift = v;
                self.try_activate_hotkey(spec)
            }
            Message::SetHotkeyKey(ch) => {
                let mut spec = self.store.current().hotkey;
                spec.key = ch.to_ascii_uppercase();
                self.try_activate_hotkey(spec)
            }
            Message::SetModern(v) => {
                self.mutate_live(|o| o.modern = v);
                Task::none()
            }
            Message::SetAutoEnglish(v) => {
                self.mutate_live(|o| o.auto_english = v);
                Task::none()
            }
            Message::SetDeferredEnglish(v) => {
                self.mutate_live(|o| o.deferred_english = v);
                Task::none()
            }
            Message::SetFlexibleTone(v) => {
                self.mutate_live(|o| o.flexible_tone = v);
                Task::none()
            }
            Message::SetRepeatKeyUndo(v) => {
                self.mutate_live(|o| o.repeat_key_undo = v);
                Task::none()
            }
            Message::SetShortcutsEnabled(v) => {
                self.mutate_live(|o| o.shortcuts_enabled = v);
                Task::none()
            }
            Message::SetStartToTray(v) => {
                self.mutate_live(|o| o.start_to_tray = v);
                Task::none()
            }
            Message::ToggleStartupImmediate(wanted) => {
                if let Err(e) = self.store.apply_startup(wanted) {
                    return self.show_notice(e.to_string());
                }
                self.startup_saved_notice = true;
                self.refresh_tray();
                Task::none()
            }
            Message::SetMainTab(tab) => {
                self.main_tab = tab;
                Task::none()
            }
            Message::SetSmartSwitch(v) => {
                self.mutate_live(|o| o.smart_switch = v);
                Task::none()
            }
            Message::SetQuickTelex(v) => {
                self.mutate_live(|o| o.quick_telex = v);
                Task::none()
            }
            Message::SetQuickStartConsonant(v) => {
                self.mutate_live(|o| o.quick_start_consonant = v);
                Task::none()
            }
            Message::SetQuickEndConsonant(v) => {
                self.mutate_live(|o| o.quick_end_consonant = v);
                Task::none()
            }
            Message::SetAllowConsonantZfwj(v) => {
                self.mutate_live(|o| o.allow_consonant_zfwj = v);
                Task::none()
            }
            Message::SetEscRestore(v) => {
                self.mutate_live(|o| o.esc_restore = v);
                Task::none()
            }
            Message::SetAutoCapitalize(v) => {
                self.mutate_live(|o| o.auto_capitalize = v);
                Task::none()
            }

            Message::ApplyDefaults => {
                self.startup_saved_notice = false;
                let mut defaults = Options::defaults();
                if defaults.startup != self.store.current().startup
                    && let Err(e) = self.store.apply_startup(defaults.startup)
                {
                    defaults.startup = self.store.current().startup;
                    self.store.set(defaults);
                    if let Some(mgr) = self.hotkey_manager.as_mut() {
                        mgr.unregister();
                    }
                    self.refresh_tray();
                    return self.show_notice(e.to_string());
                }
                if let Some(mgr) = self.hotkey_manager.as_mut() {
                    mgr.unregister();
                }
                self.store.set(defaults);
                self.refresh_tray();
                Task::none()
            }

            Message::RevertToSaved => {
                self.startup_saved_notice = false;
                self.store.restore_saved();
                self.refresh_tray();
                self.sync_hotkey_on_load().unwrap_or_else(Task::none)
            }

            Message::SaveOptions => {
                self.startup_saved_notice = false;
                if let Err(e) = self.store.save() {
                    return self.show_notice(e.to_string());
                }
                self.refresh_tray();
                Task::none()
            }

            Message::OpenConverter => self.open_or_focus(WindowKind::Converter),
            Message::CloseConverter => self.close_kind(WindowKind::Converter),
            Message::HideToTray => self.close_kind(WindowKind::Main),
            Message::ExitApp => {
                self.voice.shutdown();
                self.tray.take();
                self.hotkey_manager.take();
                self.hook.take();
                if let Some(m) = INSTANCE_GUARD.get()
                    && let Ok(mut g) = m.lock()
                {
                    g.take();
                }
                iced::exit()
            }

            Message::OpenAbout => {
                self.about_tab = AboutTab::Overview;
                self.open_or_focus(WindowKind::About)
            }
            Message::SetAboutTab(tab) => {
                self.about_tab = tab;
                Task::none()
            }
            Message::OpenExternalUrl(url) => {
                open_external_url(url);
                Task::none()
            }
            Message::CloseAbout => self.close_kind(WindowKind::About),

            Message::OpenShortcuts => {
                let text = format_shortcuts_text(&self.store.current().shortcut_map);
                self.shortcuts_editor.reload(text);
                self.open_or_focus(WindowKind::Shortcuts)
            }

            Message::OpenExcludedApps => {
                if let Some(id) = self.hook.as_ref().and_then(|h| h.last_external_app_id()) {
                    self.last_external_app_id = Some(id);
                }
                let text = self.store.current().excluded_apps.format_text();
                self.excluded_apps_editor.reload(text);
                self.open_or_focus(WindowKind::ExcludedApps)
            }

            Message::OpenAccessibilitySettings => {
                prompt_accessibility_permission();
                open_accessibility_settings();
                Task::none()
            }

            Message::RecheckPermissions => {
                self.permission = check_permissions();
                self.refresh_tray();
                Task::none()
            }

            // Shortcuts editor
            Message::ShortcutsEditorAction(action) => {
                self.shortcuts_editor.perform(action);
                Task::none()
            }
            Message::ShortcutsSave => {
                let text = self.shortcuts_editor.content.text();
                let parsed = parse_shortcuts_text(&text);
                match self.store.save_shortcuts_only(parsed) {
                    Ok(_) => {
                        self.shortcuts_editor.mark_saved();
                        self.refresh_tray();
                        Task::none()
                    }
                    Err(e) => self.show_notice(e.to_string()),
                }
            }
            Message::ShortcutsRestore => {
                let reloaded = self.store.restore_saved();
                let text = format_shortcuts_text(&reloaded.shortcut_map);
                self.shortcuts_editor.reload(text);
                self.refresh_tray();
                Task::none()
            }

            // Excluded apps editor
            Message::ExcludedAppsEditorAction(action) => {
                self.excluded_apps_editor.perform(action);
                Task::none()
            }
            Message::ExcludedAppsAddRecent => {
                if let Some(id) = self.last_external_app_id.clone() {
                    self.excluded_apps_editor.append_app_id(&id);
                }
                Task::none()
            }
            Message::ExcludedAppsSave => {
                let text = self.excluded_apps_editor.content.text();
                let parsed = ExcludedApps::parse_text(&text);
                match self.store.save_excluded_apps_only(parsed) {
                    Ok(_) => {
                        self.excluded_apps_editor.mark_saved();
                        self.refresh_tray();
                        Task::none()
                    }
                    Err(e) => self.show_notice(e.to_string()),
                }
            }
            Message::ExcludedAppsRestore => {
                let reloaded = self.store.restore_saved();
                let text = reloaded.excluded_apps.format_text();
                self.excluded_apps_editor.reload(text);
                self.refresh_tray();
                Task::none()
            }

            // Converter
            Message::ConverterSourceChanged(c) => {
                self.converter_state.source = c;
                self.converter_state.output = text_editor::Content::new();
                Task::none()
            }
            Message::ConverterTargetChanged(c) => {
                self.converter_state.target = c;
                self.converter_state.output = text_editor::Content::new();
                Task::none()
            }
            Message::ConverterSwapEncodings => {
                std::mem::swap(
                    &mut self.converter_state.source,
                    &mut self.converter_state.target,
                );
                self.converter_state.output = text_editor::Content::new();
                Task::none()
            }
            Message::ConverterInputAction(action) => {
                let is_edit = action.is_edit();
                self.converter_state.input.perform(action);
                if is_edit {
                    self.converter_state.output = text_editor::Content::new();
                }
                Task::none()
            }
            Message::ConverterOutputAction(action) => {
                // Keep output strictly read-only while still allowing cursor/selection/scroll.
                if !action.is_edit() {
                    self.converter_state.output.perform(action);
                }
                Task::none()
            }
            Message::ConverterReadClipboard => {
                let en = self.store.current().english_ui;
                match arboard::Clipboard::new().and_then(|mut cb| cb.get_text()) {
                    Ok(txt) => {
                        self.converter_state.input = text_editor::Content::with_text(&txt);
                        self.converter_state.output = text_editor::Content::new();
                        self.converter_state.status =
                            t(en, "Đã đọc Clipboard.", "Clipboard loaded.").to_string();
                        Task::none()
                    }
                    Err(_) => self.show_notice(
                        t(
                            en,
                            "Clipboard không chứa văn bản Unicode.",
                            "Clipboard has no Unicode text.",
                        )
                        .to_string(),
                    ),
                }
            }
            Message::ConverterConvert => {
                let en = self.store.current().english_ui;
                let input_txt = self.converter_state.input.text();
                match converter::convert_text(
                    &input_txt,
                    self.converter_state.source,
                    self.converter_state.target,
                ) {
                    Ok(out) => {
                        self.converter_state.output = text_editor::Content::with_text(&out);
                        self.converter_state.status =
                            t(en, "Đã chuyển mã.", "Converted.").to_string();
                        Task::none()
                    }
                    Err(e) => self.show_notice(e.to_string()),
                }
            }
            Message::ConverterFile => self.handle_convert_file(),
            Message::ConverterRequestCopy => {
                let out_text = self.converter_state.output.text();
                if out_text.is_empty() {
                    return Task::none();
                }
                let en = self.store.current().english_ui;
                self.show_dialog(DialogState {
                    english: en,
                    intro: None,
                    bullets: Vec::new(),
                    outro: None,
                    question: Some(
                        t(
                            en,
                            "Thay nội dung Clipboard bằng văn bản thuần đã chuyển mã?",
                            "Replace clipboard contents with converted plain text?",
                        )
                        .to_string(),
                    ),
                    kind: DialogKind::Confirm(ConfirmAction::OverwriteClipboard(out_text)),
                })
            }

            // Dialog responses
            Message::DialogConfirm => {
                let action = match self.dialog_state.take() {
                    Some(DialogState {
                        kind: DialogKind::Confirm(act),
                        ..
                    }) => Some(act),
                    _ => None,
                };
                let close_task = self.close_kind(WindowKind::Dialog);
                let follow_up = match action {
                    Some(ConfirmAction::AcceptHotkeyConflict(spec)) => {
                        self.register_and_apply_hotkey(spec)
                    }
                    Some(ConfirmAction::OverwriteClipboard(text)) => {
                        let en = self.store.current().english_ui;
                        match arboard::Clipboard::new().and_then(|mut cb| cb.set_text(text)) {
                            Ok(()) => {
                                self.converter_state.status =
                                    t(en, "Đã ghi Clipboard.", "Copied.").to_string();
                                Task::none()
                            }
                            Err(e) => self.show_notice(e.to_string()),
                        }
                    }
                    None => Task::none(),
                };
                Task::batch([close_task, follow_up])
            }
            Message::DialogDismiss => self.dismiss_dialog(),
        }
    }

    pub fn view(&self, id: window::Id) -> Element<'_, Message> {
        match self.windows.get(&id) {
            Some(WindowKind::Main) => main_window::view(
                self.edition,
                &self.cached_opts,
                self.cached_save_enabled,
                self.startup_saved_notice,
                self.main_tab,
                self.permission,
                self.voice_status,
                self.voice_permission,
                self.hook_error.as_deref(),
            ),
            Some(WindowKind::Converter) => {
                ui_converter::view(&self.converter_state, self.cached_opts.english_ui)
            }
            Some(WindowKind::Shortcuts) => {
                shortcuts::view(&self.shortcuts_editor, self.cached_opts.english_ui)
            }
            Some(WindowKind::ExcludedApps) => excluded_apps::view(
                &self.excluded_apps_editor,
                self.last_external_app_id.as_deref(),
                self.cached_opts.english_ui,
            ),
            Some(WindowKind::About) => {
                about::view(self.edition, self.about_tab, self.cached_opts.english_ui)
            }
            Some(WindowKind::Dialog) => match &self.dialog_state {
                Some(d) => ui_dialog::view(d),
                None => iced::widget::text("").into(),
            },
            None => iced::widget::text("").into(),
        }
    }

    fn sync_ui_cache(&mut self) {
        let cur = self.store.current();
        let persisted = self.store.persisted();
        self.cached_save_enabled = !cur.semantic_eq(&persisted, false);
        self.cached_opts = (*cur).clone();
    }

    fn mutate_live(&mut self, f: impl FnOnce(&mut Options)) {
        self.startup_saved_notice = false;
        let mut next = (*self.store.current()).clone();
        f(&mut next);
        self.store.set(next);
        self.refresh_tray();
    }

    fn refresh_tray(&mut self) {
        self.sync_ui_cache();
        if let Some(tray) = &self.tray {
            tray.refresh(
                &self.cached_opts,
                self.hook_ok,
                self.permission,
                self.active_app_excluded.as_deref(),
                self.voice_status,
            );
        }
    }

    fn record_smart_switch_for_current_app(&self, vietnamese: bool) {
        if !self.store.current().smart_switch {
            return;
        }
        let app_id = self
            .hook
            .as_ref()
            .and_then(|h| h.last_external_app_id())
            .or_else(|| self.last_external_app_id.clone());
        if let Some(id) = app_id
            && !self.store.is_app_excluded(&id)
        {
            self.store.record_app_mode(&id, vietnamese);
        }
    }

    fn handle_bridge_event(&mut self, ev: PlatformBridgeEvent) -> Task<Message> {
        match ev {
            #[cfg(target_os = "macos")]
            PlatformBridgeEvent::RefreshMacContext => {
                if let Some(hook) = &self.hook
                    && let Some((app_id, excluded, mode_changed)) =
                        hook.refresh_context_on_main_thread()
                {
                    self.last_external_app_id = Some(app_id.clone());
                    let next_excl = if excluded { Some(app_id) } else { None };
                    let excl_changed = self.active_app_excluded != next_excl;
                    self.active_app_excluded = next_excl;
                    if mode_changed || excl_changed {
                        self.refresh_tray();
                    }
                }
                Task::none()
            }
            PlatformBridgeEvent::Voice(voice_ev) => match voice_ev {
                VoiceEvent::StatusChanged(status) => {
                    self.voice_status = status;
                    self.refresh_tray();
                    Task::none()
                }
                VoiceEvent::PermissionChanged(perm) => {
                    self.voice_permission = perm;
                    self.refresh_tray();
                    Task::none()
                }
                VoiceEvent::TextReady(text) => {
                    if let Some(hook) = &self.hook
                        && hook.inject_text(&text).is_err()
                    {
                        let en = self.store.current().english_ui;
                        self.hook_error =
                            Some(injection_failed_notice(TargetOs::current(), en).to_string());
                    }
                    Task::none()
                }
                VoiceEvent::Error(err) => {
                    self.voice_status = VoiceStatus::Error;
                    self.hook_error = Some(err);
                    self.refresh_tray();
                    Task::none()
                }
            },
            PlatformBridgeEvent::Hook(hook_ev) => match hook_ev {
                HookEvent::ModeToggled => {
                    self.tray_clicks.on_external_mode_change();
                    self.refresh_tray();
                    Task::none()
                }
                HookEvent::FrontmostAppChanged { app_id, excluded } => {
                    self.last_external_app_id = Some(app_id.clone());
                    let next_excl = if excluded { Some(app_id) } else { None };
                    if self.active_app_excluded != next_excl {
                        self.active_app_excluded = next_excl;
                        self.refresh_tray();
                    }
                    Task::none()
                }
                HookEvent::InjectionFailed => {
                    let en = self.store.current().english_ui;
                    self.hook_error =
                        Some(injection_failed_notice(TargetOs::current(), en).to_string());
                    Task::none()
                }
                HookEvent::PermissionChanged(status) => {
                    self.permission = status;
                    if status == PermissionStatus::Granted {
                        self.hook_ok = true;
                        self.hook_error = None;
                    }
                    self.refresh_tray();
                    Task::none()
                }
                HookEvent::HookError(err) => {
                    self.hook_ok = false;
                    self.hook_error = Some(err);
                    self.refresh_tray();
                    self.open_or_focus(WindowKind::Main)
                }
            },
            PlatformBridgeEvent::HotKey(hk_ev) => {
                let matches_active = self
                    .hotkey_manager
                    .as_ref()
                    .and_then(|m| m.active_id())
                    .is_some_and(|id| id == hk_ev.id);
                if !matches_active {
                    return Task::none();
                }
                match hk_ev.state {
                    HotKeyState::Pressed => {
                        if !self.hotkey_held {
                            self.hotkey_held = true;
                            self.tray_clicks.on_external_mode_change();
                            let next = self.store.toggle_mode();
                            self.record_smart_switch_for_current_app(next.vietnamese);
                            self.refresh_tray();
                        }
                    }
                    HotKeyState::Released => {
                        self.hotkey_held = false;
                    }
                }
                Task::none()
            }
            PlatformBridgeEvent::Menu(menu_ev) => {
                let Some(ids) = &self.menu_ids else {
                    return Task::none();
                };
                if menu_ev.id == ids.toggle {
                    self.tray_clicks.on_external_mode_change();
                    let next = self.store.toggle_mode();
                    self.record_smart_switch_for_current_app(next.vietnamese);
                    self.refresh_tray();
                    Task::none()
                } else if ids.voice.as_ref().is_some_and(|id| *id == menu_ev.id) {
                    if self.edition.is_pro() {
                        self.main_tab = MainTab::Voice;
                    }
                    self.open_or_focus(WindowKind::Main)
                } else if menu_ev.id == ids.show {
                    self.open_or_focus(WindowKind::Main)
                } else if menu_ev.id == ids.convert {
                    self.open_or_focus(WindowKind::Converter)
                } else if menu_ev.id == ids.exit {
                    self.update(Message::ExitApp)
                } else {
                    Task::none()
                }
            }
            PlatformBridgeEvent::Tray(tray_ev) => match tray_ev {
                TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                } => match self.tray_clicks.on_double_click(Instant::now()) {
                    TrayClickOutcome::OpenMain { undo_to_vietnamese } => {
                        if let Some(prev_vi) = undo_to_vietnamese
                            && self.store.current().vietnamese != prev_vi
                        {
                            let restored = self.store.toggle_mode();
                            self.record_smart_switch_for_current_app(restored.vietnamese);
                            self.refresh_tray();
                        }
                        self.open_or_focus(WindowKind::Main)
                    }
                    _ => Task::none(),
                },
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } => match self.tray_clicks.on_left_up(Instant::now()) {
                    TrayClickOutcome::OpenMain { .. } => self.open_or_focus(WindowKind::Main),
                    TrayClickOutcome::ScheduleTimeout(seq) => {
                        if let Some(tx) = bridge_tx() {
                            let _ = thread::spawn(move || {
                                thread::sleep(Duration::from_millis(TRAY_CLICK_DEBOUNCE_MS));
                                let _ =
                                    tx.unbounded_send(PlatformBridgeEvent::TrayClickTimeout(seq));
                            });
                        }
                        Task::none()
                    }
                    TrayClickOutcome::None | TrayClickOutcome::ToggleMode => Task::none(),
                },
                _ => Task::none(),
            },
            PlatformBridgeEvent::TrayClickTimeout(seq) => {
                let prev_vi = self.store.current().vietnamese;
                if self.tray_clicks.on_timeout(seq, Instant::now(), prev_vi)
                    == TrayClickOutcome::ToggleMode
                {
                    let next = self.store.toggle_mode();
                    self.record_smart_switch_for_current_app(next.vietnamese);
                    self.refresh_tray();
                }
                Task::none()
            }
        }
    }

    fn try_activate_hotkey(&mut self, spec: HotkeySpec) -> Task<Message> {
        let en = self.store.current().english_ui;
        let advice = check_hotkey_conflicts(spec);
        let msg = advice.parts(en);
        if advice.is_blocked {
            return self.show_dialog(DialogState {
                english: en,
                intro: Some(msg.intro),
                bullets: msg.bullets,
                outro: Some(msg.outro),
                question: None,
                kind: DialogKind::Notice,
            });
        }
        if advice.has_conflict() {
            return self.show_dialog(DialogState {
                english: en,
                intro: Some(msg.intro),
                bullets: msg.bullets,
                outro: Some(msg.outro),
                question: Some(advice.confirm_question(en)),
                kind: DialogKind::Confirm(ConfirmAction::AcceptHotkeyConflict(spec)),
            });
        }
        self.register_and_apply_hotkey(spec)
    }

    fn register_and_apply_hotkey(&mut self, spec: HotkeySpec) -> Task<Message> {
        let en = self.store.current().english_ui;
        if let Some(mgr) = self.hotkey_manager.as_mut()
            && let Err(err) = mgr.register(spec)
        {
            let text = match err {
                HotkeyRegisterError::AlreadyRegistered => {
                    HotkeyText::register_failed(spec, TargetOs::current(), true, None, en)
                }
                HotkeyRegisterError::OsError(code) => {
                    HotkeyText::register_failed(spec, TargetOs::current(), false, Some(code), en)
                }
            };
            return self.show_notice(text);
        }
        self.mutate_live(|o| {
            o.hotkey_enabled = true;
            o.hotkey = spec;
        });
        Task::none()
    }

    fn sync_hotkey_on_load(&mut self) -> Option<Task<Message>> {
        let o = self.store.current();
        if !o.hotkey_enabled {
            if let Some(mgr) = self.hotkey_manager.as_mut() {
                mgr.unregister();
            }
            return None;
        }
        let essential = check_hotkey_conflicts(o.hotkey).is_blocked;
        let registered = !essential
            && self
                .hotkey_manager
                .as_mut()
                .is_some_and(|m| m.register(o.hotkey).is_ok());
        if registered {
            return None;
        }
        if let Some(mgr) = self.hotkey_manager.as_mut() {
            mgr.unregister();
        }
        self.store.set(o.with_hotkey_enabled(false));
        self.refresh_tray();
        let notice = HotkeyText::turned_off(o.hotkey, TargetOs::current(), essential, o.english_ui);
        Some(self.show_notice(notice))
    }

    fn handle_convert_file(&mut self) -> Task<Message> {
        let en = self.store.current().english_ui;
        let Some(open_path) = rfd::FileDialog::new()
            .add_filter(
                t(en, "Tệp văn bản", "Text files"),
                &["txt", "csv", "tsv", "md", "log"],
            )
            .add_filter(t(en, "Mọi tệp", "All files"), &["*"])
            .pick_file()
        else {
            return Task::none();
        };

        let stem = open_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("file");
        let ext = open_path.extension().and_then(|s| s.to_str());
        let suggested = match ext {
            Some(e) if !e.is_empty() => format!("{stem}-converted.{e}"),
            _ => format!("{stem}-converted"),
        };
        let parent: PathBuf = open_path
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));

        let Some(save_path) = rfd::FileDialog::new()
            .set_directory(&parent)
            .set_file_name(&suggested)
            .save_file()
        else {
            return Task::none();
        };

        match converter::convert_file(
            &open_path,
            &save_path,
            self.converter_state.source,
            self.converter_state.target,
        ) {
            Ok(()) => {
                self.converter_state.status =
                    t(en, "Đã lưu tệp chuyển mã.", "Converted file saved.").to_string();
                Task::none()
            }
            Err(e) => self.show_notice(e.to_string()),
        }
    }

    fn show_notice(&mut self, text: String) -> Task<Message> {
        let en = self.store.current().english_ui;
        self.show_dialog(DialogState {
            english: en,
            intro: Some(text),
            bullets: Vec::new(),
            outro: None,
            question: None,
            kind: DialogKind::Notice,
        })
    }

    fn show_dialog(&mut self, state: DialogState) -> Task<Message> {
        self.dialog_state = Some(state);
        self.open_or_focus(WindowKind::Dialog)
    }

    fn dismiss_dialog(&mut self) -> Task<Message> {
        self.dialog_state = None;
        self.close_kind(WindowKind::Dialog)
    }

    fn open_or_focus(&mut self, kind: WindowKind) -> Task<Message> {
        activate_app_on_main_thread();
        if let Some((&id, _)) = self.windows.iter().find(|(_, k)| **k == kind) {
            return Task::batch([window::minimize(id, false), window::gain_focus(id)]);
        }
        let size = match kind {
            WindowKind::Main => {
                let extra = if self.permission != PermissionStatus::Granted {
                    68.0
                } else {
                    0.0
                };
                Size::new(880.0, 515.0 + extra)
            }
            WindowKind::Converter => Size::new(560.0, 540.0),
            WindowKind::Shortcuts => Size::new(520.0, 470.0),
            WindowKind::ExcludedApps => Size::new(520.0, 440.0),
            WindowKind::About => Size::new(450.0, 490.0),
            WindowKind::Dialog => Size::new(480.0, 265.0),
        };
        let settings = window::Settings {
            size,
            resizable: matches!(
                kind,
                WindowKind::Shortcuts | WindowKind::ExcludedApps | WindowKind::Converter
            ),
            position: window::Position::Centered,
            icon: icons::window_icon(),
            exit_on_close_request: false,
            ..Default::default()
        };
        let (id, task) = window::open(settings);
        self.windows.insert(id, kind);
        task.map(Message::WindowOpened)
    }

    fn close_kind(&mut self, kind: WindowKind) -> Task<Message> {
        if let Some((&id, _)) = self.windows.iter().find(|(_, k)| **k == kind) {
            self.windows.remove(&id);
            return window::close(id);
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_single_click_toggles_after_debounce() {
        let mut tracker = TrayClickTracker::default();
        let t0 = Instant::now();
        assert_eq!(tracker.on_left_up(t0), TrayClickOutcome::ScheduleTimeout(1));
        assert_eq!(
            tracker.on_timeout(1, t0 + Duration::from_millis(220), true),
            TrayClickOutcome::ToggleMode
        );
    }

    #[test]
    fn tray_windows_fast_double_click_suppresses_trailing_left_up() {
        let mut tracker = TrayClickTracker::default();
        let t0 = Instant::now();
        // Win32 sequence: LeftUp -> DoubleClick (within debounce) -> trailing LeftUp
        assert_eq!(tracker.on_left_up(t0), TrayClickOutcome::ScheduleTimeout(1));
        assert_eq!(
            tracker.on_double_click(t0 + Duration::from_millis(70)),
            TrayClickOutcome::OpenMain {
                undo_to_vietnamese: None
            }
        );
        // Trailing WM_LBUTTONUP must be swallowed, not treated as a new single click!
        assert_eq!(
            tracker.on_left_up(t0 + Duration::from_millis(95)),
            TrayClickOutcome::None
        );
        // Original timeout is stale and ignored.
        assert_eq!(
            tracker.on_timeout(1, t0 + Duration::from_millis(220), true),
            TrayClickOutcome::None
        );
    }

    #[test]
    fn tray_windows_slow_double_click_undoes_premature_toggle() {
        let mut tracker = TrayClickTracker::default();
        let t0 = Instant::now();
        assert_eq!(tracker.on_left_up(t0), TrayClickOutcome::ScheduleTimeout(1));
        // Debounce fires at 220ms and toggles VN (true) -> EN (false).
        assert_eq!(
            tracker.on_timeout(1, t0 + Duration::from_millis(220), true),
            TrayClickOutcome::ToggleMode
        );
        // Windows WM_LBUTTONDBLCLK fires at 280ms (< 500ms GetDoubleClickTime) -> restores VN (true) and opens Main.
        assert_eq!(
            tracker.on_double_click(t0 + Duration::from_millis(280)),
            TrayClickOutcome::OpenMain {
                undo_to_vietnamese: Some(true)
            }
        );
        // Trailing WM_LBUTTONUP is swallowed.
        assert_eq!(
            tracker.on_left_up(t0 + Duration::from_millis(305)),
            TrayClickOutcome::None
        );
    }

    #[test]
    fn tray_macos_double_click_opens_main_without_toggling() {
        let mut tracker = TrayClickTracker::default();
        let t0 = Instant::now();
        assert_eq!(tracker.on_left_up(t0), TrayClickOutcome::ScheduleTimeout(1));
        assert_eq!(
            tracker.on_left_up(t0 + Duration::from_millis(120)),
            TrayClickOutcome::OpenMain {
                undo_to_vietnamese: None
            }
        );
        assert_eq!(
            tracker.on_timeout(1, t0 + Duration::from_millis(220), true),
            TrayClickOutcome::None
        );
    }
}

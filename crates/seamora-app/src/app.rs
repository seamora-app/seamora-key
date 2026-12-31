use std::collections::HashMap;
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender};
use futures_util::StreamExt;
use global_hotkey::{GlobalHotKeyEvent, HotKeyState};
use iced::keyboard::{self, Key, key::Named};
use iced::widget::text_editor;
use iced::{Element, Size, Subscription, Task, Theme, window};
use seamora_core::app_rules::{AppDeliveryOverride, AppProfileMap, ExcludedApps};
use seamora_core::converter::{self, CaseTransform, Charset, ConvertError, ConvertOptions};
use seamora_core::english::UserDictionary;
use seamora_core::hotkey::{ActionHotkeySpec, HotkeySpec, TargetOs};
use seamora_core::i18n::{APP_UPDATE_URL_PREFIX, APP_VERSION, injection_failed_notice, t};
use seamora_core::money_vi::QUICK_SYMBOLS;
use seamora_core::os_hotkeys::HotkeyText;
use seamora_core::richtext;
use seamora_core::settings::{
    Options, PasswordDetectionMode, SettingsStore, ThemeMode, format_shortcuts_text,
    format_unikey_macros, parse_external_macros, parse_shortcuts_text,
};
use seamora_core::viet::InputMethod;
use seamora_platform::apps::list_running_apps;
use seamora_platform::clipboard::{RichClipboardData, read_rich_clipboard, write_rich_clipboard};
use seamora_platform::conflicts::{detect_competing_imes, is_system_dark_mode};
use seamora_platform::hotkey::{HotkeySlot, PlatformHotkeyManager};
#[cfg(target_os = "macos")]
use seamora_platform::register_macos_app_activate_callback;
use seamora_platform::traits::{HookEvent, HotkeyRegisterError, PermissionStatus, SecureInputInfo};
use seamora_platform::voice::{VoiceHookPort, VoicePortSlot};
use seamora_platform::{
    PlatformInputHook, SingleInstanceGuard, activate_app_on_main_thread, check_hotkey_conflicts,
    check_permissions, configure_background_app_on_main_thread,
    configure_hud_window_on_main_thread, is_process_elevated, open_accessibility_settings,
    open_external_url, paths, platform_startup, prompt_accessibility_permission, restart_as_admin,
    set_dock_presence_on_main_thread,
};
use tray_icon::menu::MenuEvent;
use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};

use crate::extension::{
    AppExtension, ExtensionContext, ExtensionFactory, ExtensionMenu, ExtensionMessage,
    ExtensionSender, ExtensionUpdate, HostEvent, HostRequest, parse_extension_menu_id,
};
use crate::icons;
use crate::tray::{TrayController, TrayMenuIds};
pub use crate::tray::{TrayMenuLayout, tray_menu_layout};
use crate::ui::converter::{ConverterState, ConverterTab, SourceCharsetChoice};
use crate::ui::dialog::{ConfirmAction, DialogKind, DialogState};
use crate::ui::excluded_apps::{
    AppRulePreset, AppRulesTab, ExcludedAppsEditorState, RunningAppChoice,
};
use crate::ui::main_window::ExtensionTabView;
pub use crate::ui::main_window::{MainTab, visible_tabs};
use crate::ui::shortcuts::ShortcutsEditorState;
use crate::ui::{
    about, converter as ui_converter, dialog as ui_dialog, excluded_apps, main_window, shortcuts,
    theme,
};

#[derive(Debug, Clone)]
pub enum PlatformBridgeEvent {
    Tray(TrayIconEvent),
    Menu(MenuEvent),
    HotKey(GlobalHotKeyEvent),
    Hook(HookEvent),
    Extension(ExtensionMessage),
    ExtensionFault,
    TrayClickTimeout(u64),
    HudTimeout(u64),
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
static EXTENSION_FACTORY: OnceLock<Mutex<Option<ExtensionFactory>>> = OnceLock::new();

pub fn init_globals(silent: bool, guard: SingleInstanceGuard, factory: Option<ExtensionFactory>) {
    let _ = START_SILENT.set(silent);
    let _ = INSTANCE_GUARD.set(Mutex::new(Some(guard)));
    let _ = EXTENSION_FACTORY.set(Mutex::new(factory));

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
        // Lightweight macOS context sync tick (refreshes frontmost app, TIS input source,
        // Secure Input PID diagnostics, and Sleep/Wake tap liveness on main thread;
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
    Dialog,
    ModeHud,
}

fn is_normal_window(kind: WindowKind) -> bool {
    match kind {
        WindowKind::Main
        | WindowKind::Converter
        | WindowKind::Shortcuts
        | WindowKind::ExcludedApps
        | WindowKind::Dialog => true,
        WindowKind::ModeHud => false,
    }
}

fn has_normal_window<'a>(kinds: impl IntoIterator<Item = &'a WindowKind>) -> bool {
    kinds.into_iter().any(|&kind| is_normal_window(kind))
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
    SetCapsLockToggle(bool),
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
    SetShortcutsInEnglish(bool),
    SetMultilineShiftEnter(bool),
    SetStartToTray(bool),
    ToggleStartupImmediate(bool),
    SetMainTab(MainTab),
    SetSmartSwitch(bool),
    SetPerAppEncoding(bool),
    SetWebPasswordDetection(bool),
    SetQuickTelex(bool),
    SetQuickStartConsonant(bool),
    SetQuickEndConsonant(bool),
    SetAllowConsonantZfwj(bool),
    SetEscRestore(bool),
    SetAutoCapitalize(bool),
    SetAlwaysUseClipboard(bool),
    SetThemeMode(ThemeMode),
    SetMonochromeTrayIcon(bool),
    SetModeHud(bool),
    DismissImeConflictBanner,
    ShowSecureInputHelp,
    ToggleRunAsAdminImmediate(bool),
    RestartAsAdmin,
    ToggleConvertHotkey(bool),
    ToggleQuickConvertHotkey(bool),
    QuickConvertClipboard,
    Extension(ExtensionMessage),

    // Main Control Panel buttons
    ApplyDefaults,
    RevertToSaved,
    SaveOptions,
    OpenConverter,
    HideToTray,
    ExitApp,
    OpenExternalUrl(&'static str),
    CheckUpdatesManual,
    OpenShortcuts,
    OpenExcludedApps,
    OpenAppProfiles,
    OpenAccessibilitySettings,
    RecheckPermissions,

    // Shortcuts editor
    ShortcutsEditorAction(text_editor::Action),
    ShortcutsAppendQuickSymbols,
    ShortcutsImport,
    ShortcutsExport,
    ShortcutsSave,
    ShortcutsRestore,

    // Excluded apps, delivery profiles & personal ignore dictionary editor
    SetAppRulesTab(AppRulesTab),
    AppRulesSelectRunning(RunningAppChoice),
    AppRulesRefreshRunning,
    ExcludedAppsEditorAction(text_editor::Action),
    ExcludedAppsAddSelected,
    ExcludedAppsAddRecent,
    ExcludedAppsApplyGamesPreset,
    ExcludedAppsSave,
    ExcludedAppsRestore,
    AppProfilesEditorAction(text_editor::Action),
    AppProfilesAddSelected(AppDeliveryOverride),
    AppProfilesAddRecent(AppDeliveryOverride),
    AppProfilesSelectEncoding(Charset),
    AppProfilesAddSelectedEncoding(Charset),
    AppProfilesAddRecentEncoding(Charset),
    AppProfilesApplyPreset(AppRulePreset),
    AppProfilesSave,
    AppProfilesRestore,
    UserDictEditorAction(text_editor::Action),
    UserDictAddWord(String),
    UserDictSave,
    UserDictRestore,

    // Converter, Money-to-Words & Quick Symbols
    ConverterSetTab(ConverterTab),
    ConverterSourceChanged(SourceCharsetChoice),
    ConverterTargetChanged(Charset),
    ConverterSwapEncodings,
    ConverterStripDiacriticsChanged(bool),
    ConverterPreserveFormattingChanged(bool),
    ConverterRemapLegacyFontsChanged(bool),
    ConverterCaseTransformChanged(CaseTransform),
    ConverterInputAction(text_editor::Action),
    ConverterOutputAction(text_editor::Action),
    ConverterReadClipboard,
    ConverterConvert,
    ConverterFile,
    ConverterBatchFiles,
    ConverterRequestCopy,
    MoneyInputAction(text_editor::Action),
    MoneyReadClipboard,
    MoneyToggleCurrency(bool),
    MoneyToggleChan(bool),
    MoneyToggleUseLe(bool),
    CopyQuickText(String),
    CloseConverter,

    // Modal dialog
    DialogConfirm,
    DialogSecondaryConfirm,
    DialogDismiss,
}

const TRAY_CLICK_DEBOUNCE_MS: u64 = 220;
const TRAY_DBLCLICK_SUPPRESS_UP_MS: u64 = 500;
const TRAY_DBLCLICK_UNDO_WINDOW_MS: u64 = 600;
const MODE_HUD_DURATION_MS: u64 = 750;
const MODE_HUD_WINDOW_TITLE: &str = "seamora-key-hud";
const MAX_RECENT_ESC_WORDS: usize = 10;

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

fn sync_theme_palette(mode: ThemeMode) {
    let dark = match mode {
        ThemeMode::Light => false,
        ThemeMode::Dark => true,
        ThemeMode::System => is_system_dark_mode(),
    };
    theme::set_dark_mode(dark);
}

fn convert_rich_payload(
    rich: &RichClipboardData,
    opts: ConvertOptions,
    remap_legacy_fonts: bool,
) -> Result<(RichClipboardData, Charset), ConvertError> {
    let mut resolved = opts.source;
    let plain = if let Some(ref p) = rich.plain {
        let res = converter::convert_text_with_options(p, opts)?;
        resolved = Some(res.resolved_source);
        Some(res.text)
    } else {
        None
    };

    let fixed_opts = ConvertOptions {
        source: resolved,
        ..opts
    };

    let rtf = if let Some(ref raw_rtf) = rich.rtf {
        let (converted, det) = richtext::convert_rtf(raw_rtf, fixed_opts, remap_legacy_fonts)?;
        if resolved.is_none() {
            resolved = Some(det);
        }
        Some(converted)
    } else {
        None
    };

    let fixed_opts = ConvertOptions {
        source: resolved,
        ..opts
    };

    let html = if let Some(ref raw_html) = rich.html {
        let (converted, det) = richtext::convert_html(raw_html, fixed_opts, remap_legacy_fonts)?;
        if resolved.is_none() {
            resolved = Some(det);
        }
        Some(converted)
    } else {
        None
    };

    Ok((
        RichClipboardData { plain, rtf, html },
        resolved.unwrap_or(Charset::UnicodeNfc),
    ))
}

fn catch_extension<R>(f: impl FnOnce() -> R) -> Option<R> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(val) => Some(val),
        Err(_) => {
            seamora_platform::logger::log_hook(
                "Extension panicked; disabled extension to protect typing.",
            );
            None
        }
    }
}

fn drop_extension_and_clear_slot(
    extension: &mut Option<Box<dyn AppExtension>>,
    hook_slot: &VoicePortSlot,
) {
    hook_slot.clear();
    if let Some(old) = extension.take() {
        let _ = catch_extension(move || drop(old));
    }
}

/// Drop an extension that previously panicked inside an immutable (`&self`) view/subscription call
/// and ensure the hook slot is cleared. Returns `true` if a faulted extension was reaped.
pub fn extension_reap_faulted(
    extension: &mut Option<Box<dyn AppExtension>>,
    faulted: &AtomicBool,
    hook_slot: &VoicePortSlot,
) -> bool {
    if !faulted.swap(false, Ordering::AcqRel) {
        return false;
    }
    drop_extension_and_clear_slot(extension, hook_slot);
    true
}

fn call_extension_mut<R>(
    extension: &mut Option<Box<dyn AppExtension>>,
    faulted: &AtomicBool,
    hook_slot: &VoicePortSlot,
    f: impl FnOnce(&mut dyn AppExtension) -> R,
) -> Option<R> {
    if extension_reap_faulted(extension, faulted, hook_slot) {
        return None;
    }
    let ext = extension.as_deref_mut()?;
    match catch_extension(|| f(ext)) {
        Some(res) => Some(res),
        None => {
            drop_extension_and_clear_slot(extension, hook_slot);
            None
        }
    }
}

pub fn extension_update(
    extension: &mut Option<Box<dyn AppExtension>>,
    faulted: &AtomicBool,
    hook_slot: &VoicePortSlot,
    message: ExtensionMessage,
) -> Option<ExtensionUpdate> {
    call_extension_mut(extension, faulted, hook_slot, |ext| ext.update(message))
}

pub fn extension_on_menu(
    extension: &mut Option<Box<dyn AppExtension>>,
    faulted: &AtomicBool,
    hook_slot: &VoicePortSlot,
    id: &str,
) -> Option<ExtensionUpdate> {
    call_extension_mut(extension, faulted, hook_slot, |ext| ext.on_menu(id))
}

pub fn extension_host_event(
    extension: &mut Option<Box<dyn AppExtension>>,
    faulted: &AtomicBool,
    hook_slot: &VoicePortSlot,
    event: HostEvent,
) -> Option<ExtensionUpdate> {
    call_extension_mut(extension, faulted, hook_slot, |ext| {
        ext.on_host_event(event)
    })
}

/// Run an immutable extension method (`view`, `menu`, `edition`, `subscription`, `privacy_note`)
/// under panic isolation. On panic, clears `hook_slot` immediately and marks `faulted` so the
/// next update drops the extension.
pub fn extension_call_ref<'a, R>(
    extension: &'a Option<Box<dyn AppExtension>>,
    faulted: &AtomicBool,
    hook_slot: &VoicePortSlot,
    f: impl FnOnce(&'a dyn AppExtension) -> R,
) -> Option<R> {
    if faulted.load(Ordering::Acquire) {
        return None;
    }
    let ext = extension.as_deref()?;
    match catch_extension(|| f(ext)) {
        Some(res) => Some(res),
        None => {
            hook_slot.clear();
            faulted.store(true, Ordering::Release);
            None
        }
    }
}

/// Deliver [`HostEvent::Exiting`] synchronously at most once across all exit paths, then drop the
/// extension and clear `hook_slot`.
pub fn extension_exiting_once(
    extension: &mut Option<Box<dyn AppExtension>>,
    faulted: &AtomicBool,
    exiting_sent: &mut bool,
    hook_slot: &VoicePortSlot,
) {
    if *exiting_sent {
        return;
    }
    *exiting_sent = true;
    if !extension_reap_faulted(extension, faulted, hook_slot)
        && let Some(ext) = extension.as_deref_mut()
    {
        let _ = catch_extension(|| ext.on_host_event(HostEvent::Exiting));
    }
    drop_extension_and_clear_slot(extension, hook_slot);
}

pub fn extension_menu(
    extension: &Option<Box<dyn AppExtension>>,
    faulted: &AtomicBool,
    hook_slot: &VoicePortSlot,
    opts: &Options,
) -> Option<ExtensionMenu> {
    extension_call_ref(extension, faulted, hook_slot, |ext| ext.menu(opts)).flatten()
}

pub fn extension_edition(
    extension: &Option<Box<dyn AppExtension>>,
    faulted: &AtomicBool,
    hook_slot: &VoicePortSlot,
) -> &'static str {
    let raw = extension_call_ref(extension, faulted, hook_slot, |ext| ext.edition());
    about::edition_label(raw)
}

pub fn resolved_privacy_note(
    extension: &Option<Box<dyn AppExtension>>,
    faulted: &AtomicBool,
    hook_slot: &VoicePortSlot,
    english: bool,
) -> String {
    let custom = extension_call_ref(extension, faulted, hook_slot, |ext| {
        ext.privacy_note(english)
    })
    .flatten();
    about::resolved_privacy_note(custom, english)
}

pub struct App {
    store: Arc<SettingsStore>,
    cached_opts: Options,
    cached_save_enabled: bool,
    startup_saved_notice: bool,
    main_tab: MainTab,
    last_external_app_id: Option<String>,
    active_app_excluded: Option<String>,
    active_app_encoding: Option<(String, Charset)>,
    active_password_field: bool,
    elevation_required_app: Option<String>,
    secure_input_blocker: Option<SecureInputInfo>,
    competing_imes: Vec<String>,
    ime_conflict_dismissed: bool,
    recent_esc_words: Vec<String>,
    hud_seq: u64,
    is_elevated: bool,
    hook_slot: Arc<VoicePortSlot>,
    extension: Option<Box<dyn AppExtension>>,
    extension_faulted: AtomicBool,
    extension_exiting_sent: bool,
    notifying_panel_opened: bool,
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
    dialog_state: Option<DialogState>,
}

impl Drop for App {
    fn drop(&mut self) {
        self.shutdown_extension_for_exit();
    }
}

impl App {
    pub fn boot() -> (Self, Task<Message>) {
        let startup: Arc<dyn seamora_core::settings::StartupAdapter> = if paths::is_portable_mode()
        {
            // True Portable Mode (P2.1): keep OS Registry / Task Scheduler / LaunchAgents untouched.
            Arc::new(seamora_core::settings::MemoryStartupAdapter::new(false))
        } else {
            platform_startup()
        };
        let config_dir = paths::config_dir();
        let store = Arc::new(SettingsStore::open(config_dir.clone(), startup));
        let cur = store.current();
        sync_theme_palette(cur.theme_mode);

        let initial_shortcuts = format_shortcuts_text(&cur.shortcut_map);
        let initial_excluded = cur.excluded_apps.format_text();
        let initial_profiles = cur.app_profiles.format_text();
        let initial_user_dict = cur.user_english.format_text();
        let permission = check_permissions();
        let is_elevated = is_process_elevated();

        let tx_hook = bridge_tx();
        let sink: seamora_platform::traits::HookEventSink = Arc::new(move |ev| {
            if let Some(tx) = &tx_hook {
                let _ = tx.unbounded_send(PlatformBridgeEvent::Hook(ev));
            }
        });

        let hook_slot = Arc::new(VoicePortSlot::new());
        let (hook, hook_ok, hook_error) = match PlatformInputHook::start(
            Arc::clone(&store),
            sink,
            Some(Arc::clone(&hook_slot) as Arc<dyn VoiceHookPort>),
        ) {
            Ok(h) => {
                hook_slot.bind_reset_signal(h.voice_reset_signal());
                (Some(h), true, None)
            }
            Err(e) => {
                hook_slot.on_hook_health(false);
                (None, false, Some(e))
            }
        };

        let factory = EXTENSION_FACTORY
            .get()
            .and_then(|m| m.lock().ok().and_then(|mut g| g.take()));
        let extension = factory.and_then(|make| {
            let ctx = ExtensionContext {
                store: Arc::clone(&store),
                hook_slot: Arc::clone(&hook_slot),
                sender: ExtensionSender::new(bridge_tx()),
                config_dir,
                hook_ok,
                accessibility_granted: permission == PermissionStatus::Granted,
            };
            let ext = catch_extension(move || make(ctx));
            if ext.is_none() {
                hook_slot.clear();
            }
            ext
        });

        let cached_opts = (*cur).clone();
        let app = Self {
            store,
            cached_opts,
            cached_save_enabled: false,
            startup_saved_notice: false,
            main_tab: MainTab::General,
            last_external_app_id: None,
            active_app_excluded: None,
            active_app_encoding: None,
            active_password_field: false,
            elevation_required_app: None,
            secure_input_blocker: None,
            competing_imes: Vec::new(),
            ime_conflict_dismissed: false,
            recent_esc_words: Vec::new(),
            hud_seq: 0,
            is_elevated,
            hook_slot,
            extension,
            extension_faulted: AtomicBool::new(false),
            extension_exiting_sent: false,
            notifying_panel_opened: false,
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
            excluded_apps_editor: ExcludedAppsEditorState::new(
                initial_excluded,
                initial_profiles,
                initial_user_dict,
            ),
            converter_state: ConverterState::default(),
            dialog_state: None,
        };

        (app, Task::done(Message::InitPlatformOnMainThread))
    }

    pub fn title(&self, id: window::Id) -> String {
        let en = self.store.current().english_ui;
        let name = seamora_core::i18n::app_name(en);
        match self.windows.get(&id) {
            Some(WindowKind::Main) => name.to_string(),
            Some(WindowKind::Converter) => {
                format!("{name} — {}", t(en, "Công cụ văn bản", "Text tools"))
            }
            Some(WindowKind::Shortcuts) => {
                format!("{name} — {}", t(en, "Gõ tắt văn bản", "Text shortcuts"))
            }
            Some(WindowKind::ExcludedApps) => {
                format!(
                    "{name} — {}",
                    t(en, "Ứng dụng & Từ điển", "Apps & Dictionary")
                )
            }
            Some(WindowKind::Dialog) => name.to_string(),
            Some(WindowKind::ModeHud) => MODE_HUD_WINDOW_TITLE.to_string(),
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
        if let Some(ext_sub) = self.call_ext_ref(|ext| ext.subscription()) {
            subs.push(ext_sub.map(Message::Extension));
        }
        Subscription::batch(subs)
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        self.reap_faulted_extension();
        match message {
            Message::InitPlatformOnMainThread => {
                #[cfg(target_os = "macos")]
                if let Some(tx) = bridge_tx() {
                    register_macos_app_activate_callback(Arc::new(move || {
                        let _ = tx.unbounded_send(PlatformBridgeEvent::RefreshMacContext);
                    }));
                }
                configure_background_app_on_main_thread();
                let opts = self.store.current();
                sync_theme_palette(opts.theme_mode);
                self.competing_imes = detect_competing_imes();
                let mut tasks = Vec::new();
                let initial_ext_menu = self.extension_menu_for_tray(&opts);
                match TrayController::create(&opts, self.hook_ok, self.permission, initial_ext_menu)
                {
                    Ok((tray, ids)) => {
                        self.tray = Some(tray);
                        self.menu_ids = Some(ids);
                        tasks.push(self.dispatch_host_event(HostEvent::Ready));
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
                self.sync_dock_presence();
                Task::batch(tasks)
            }

            Message::Bridge(ev) => self.handle_bridge_event(ev),

            Message::WindowOpened(id) => match self.windows.get(&id).copied() {
                Some(WindowKind::ModeHud) => {
                    // Make the HUD click-through, non-activating, and visible over full-screen spaces (P2.2).
                    configure_hud_window_on_main_thread(MODE_HUD_WINDOW_TITLE);
                    Task::none()
                }
                Some(_) => {
                    self.sync_dock_presence();
                    activate_app_on_main_thread();
                    window::gain_focus(id)
                }
                None => Task::none(),
            },

            Message::WindowCloseRequested(id) => {
                if let Some(kind) = self.windows.remove(&id) {
                    if kind == WindowKind::Dialog {
                        self.dialog_state = None;
                    }
                    if is_normal_window(kind) {
                        self.sync_dock_presence();
                    }
                }
                window::close(id)
            }

            Message::WindowClosed(id) => {
                let removed = self.windows.remove(&id);
                if removed == Some(WindowKind::Dialog) {
                    self.dialog_state = None;
                }
                if removed != Some(WindowKind::ModeHud) {
                    self.sync_dock_presence();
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

            Message::SetEnglishUi(v) => self.mutate_live(|o| o.english_ui = v),
            Message::SetVietnamese(v) => {
                self.tray_clicks.on_external_mode_change();
                let task = self.mutate_live(|o| o.vietnamese = v);
                self.record_smart_switch_for_current_app(v);
                task
            }
            Message::SetMethod(m) => self.mutate_live(|o| o.method = m),
            Message::SetEncoding(c) => self.mutate_live(|o| o.encoding = c),
            Message::SetBothShift(v) => self.mutate_live(|o| o.both_shift = v),
            Message::SetCtrlShift(v) => self.mutate_live(|o| o.ctrl_shift = v),
            Message::SetCapsLockToggle(v) => self.mutate_live(|o| o.caps_lock_toggle = v),
            Message::ToggleHotkeyEnabled(enable) => {
                if !enable {
                    if let Some(mgr) = self.hotkey_manager.as_mut() {
                        mgr.unregister();
                    }
                    self.mutate_live(|o| o.hotkey_enabled = false)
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
            Message::SetModern(v) => self.mutate_live(|o| o.modern = v),
            Message::SetAutoEnglish(v) => self.mutate_live(|o| o.auto_english = v),
            Message::SetDeferredEnglish(v) => self.mutate_live(|o| o.deferred_english = v),
            Message::SetFlexibleTone(v) => self.mutate_live(|o| o.flexible_tone = v),
            Message::SetRepeatKeyUndo(v) => self.mutate_live(|o| o.repeat_key_undo = v),
            Message::SetShortcutsEnabled(v) => self.mutate_live(|o| o.shortcuts_enabled = v),
            Message::SetShortcutsInEnglish(v) => self.mutate_live(|o| o.shortcuts_in_english = v),
            Message::SetMultilineShiftEnter(v) => self.mutate_live(|o| o.multiline_shift_enter = v),
            Message::SetStartToTray(v) => self.mutate_live(|o| o.start_to_tray = v),
            Message::ToggleStartupImmediate(wanted) => {
                if let Err(e) = self.store.apply_startup(wanted) {
                    return self.show_notice(e.to_string());
                }
                self.startup_saved_notice = true;
                self.refresh_tray();
                self.dispatch_host_event(HostEvent::OptionsChanged)
            }
            Message::SetMainTab(tab) => {
                let next = if tab == MainTab::Extension && !self.has_extension() {
                    MainTab::General
                } else {
                    tab
                };
                self.main_tab = next;
                if next == MainTab::Extension && !self.notifying_panel_opened {
                    self.notifying_panel_opened = true;
                    let task = self.dispatch_host_event(HostEvent::PanelOpened);
                    self.notifying_panel_opened = false;
                    return task;
                }
                Task::none()
            }
            Message::SetSmartSwitch(v) => self.mutate_live(|o| o.smart_switch = v),
            Message::SetPerAppEncoding(v) => self.mutate_live(|o| o.per_app_encoding = v),
            Message::SetWebPasswordDetection(v) => self.mutate_live(|o| {
                o.password_detection = if v {
                    PasswordDetectionMode::Web
                } else {
                    PasswordDetectionMode::Native
                };
            }),
            Message::SetQuickTelex(v) => self.mutate_live(|o| o.quick_telex = v),
            Message::SetQuickStartConsonant(v) => self.mutate_live(|o| o.quick_start_consonant = v),
            Message::SetQuickEndConsonant(v) => self.mutate_live(|o| o.quick_end_consonant = v),
            Message::SetAllowConsonantZfwj(v) => self.mutate_live(|o| o.allow_consonant_zfwj = v),
            Message::SetEscRestore(v) => self.mutate_live(|o| o.esc_restore = v),
            Message::SetAutoCapitalize(v) => self.mutate_live(|o| o.auto_capitalize = v),
            Message::SetAlwaysUseClipboard(v) => self.mutate_live(|o| o.always_use_clipboard = v),
            Message::SetThemeMode(mode) => {
                sync_theme_palette(mode);
                self.mutate_live(|o| o.theme_mode = mode)
            }
            Message::SetMonochromeTrayIcon(v) => self.mutate_live(|o| o.monochrome_tray_icon = v),
            Message::SetModeHud(v) => self.mutate_live(|o| o.mode_hud = v),
            Message::DismissImeConflictBanner => {
                self.ime_conflict_dismissed = true;
                Task::none()
            }
            Message::ShowSecureInputHelp => self.show_secure_input_help(),
            Message::ToggleRunAsAdminImmediate(wanted) => {
                let en = self.store.current().english_ui;
                if wanted && !self.is_elevated {
                    return self.show_notice(
                        t(
                            en,
                            "Hãy bấm “Khởi động lại Admin” để cấp quyền Quản trị trước khi bật tự khởi động quyền Quản trị (Task Scheduler).",
                            "Click “Restart as Admin” first so Windows grants Administrator permission to register elevated Task Scheduler startup.",
                        )
                        .to_string(),
                    );
                }
                if let Err(e) = self.store.apply_run_as_admin(wanted) {
                    return self.show_notice(e.to_string());
                }
                self.startup_saved_notice = true;
                self.refresh_tray();
                self.dispatch_host_event(HostEvent::OptionsChanged)
            }
            Message::RestartAsAdmin => {
                // Release keyboard/hotkey hooks and single-instance lock BEFORE relaunching
                // elevated so the elevated process does not hit the mutex, while keeping the
                // extension alive until UAC actually succeeds (so UAC Cancel leaves Voice intact).
                self.hotkey_manager.take();
                self.hook.take();
                if let Some(m) = INSTANCE_GUARD.get()
                    && let Ok(mut g) = m.lock()
                {
                    drop(g.take());
                }
                let start_tray = self.store.current().start_to_tray
                    && !self.windows.values().any(|k| *k == WindowKind::Main);
                match restart_as_admin(start_tray) {
                    Ok(()) => {
                        self.shutdown_extension_for_exit();
                        self.tray.take();
                        iced::exit()
                    }
                    Err(e) => {
                        // User cancelled UAC or OS rejected elevation: MUST reacquire single-instance
                        // ownership BEFORE restoring hooks/hotkeys. If another instance took over
                        // while UAC was open, shut down cleanly so two keyboard hooks never coexist.
                        let reacquired = reacquire_instance_lock_after_uac_cancel(
                            SingleInstanceGuard::acquire(),
                        );
                        let Some(guard) = reacquired else {
                            self.shutdown_extension_for_exit();
                            self.tray.take();
                            return iced::exit();
                        };
                        if let Some(m) = INSTANCE_GUARD.get()
                            && let Ok(mut g) = m.lock()
                        {
                            *g = Some(guard);
                        }
                        if let Some(tx) = bridge_tx() {
                            let sink: seamora_platform::traits::HookEventSink =
                                Arc::new(move |ev| {
                                    let _ = tx.unbounded_send(PlatformBridgeEvent::Hook(ev));
                                });
                            if let Ok(h) = PlatformInputHook::start(
                                Arc::clone(&self.store),
                                sink,
                                Some(Arc::clone(&self.hook_slot) as Arc<dyn VoiceHookPort>),
                            ) {
                                self.hook_slot.bind_reset_signal(h.voice_reset_signal());
                                self.hook = Some(h);
                                self.hook_ok = true;
                            } else {
                                self.hook_ok = false;
                            }
                        }
                        let mut tasks = Vec::new();
                        if let Ok(mgr) = PlatformHotkeyManager::new() {
                            self.hotkey_manager = Some(mgr);
                            if let Some(hk_task) = self.sync_hotkey_on_load() {
                                tasks.push(hk_task);
                            }
                        }
                        tasks.push(self.dispatch_host_event(HostEvent::HookHealth {
                            ok: self.hook_ok,
                            accessibility_granted: self.permission == PermissionStatus::Granted,
                        }));
                        self.refresh_tray();
                        tasks.push(self.show_notice(e.to_string()));
                        Task::batch(tasks)
                    }
                }
            }
            Message::ToggleConvertHotkey(enable) => {
                self.toggle_action_hotkey(HotkeySlot::OpenConverter, enable)
            }
            Message::ToggleQuickConvertHotkey(enable) => {
                self.toggle_action_hotkey(HotkeySlot::QuickConvert, enable)
            }
            Message::QuickConvertClipboard => self.perform_quick_convert_clipboard(),
            Message::Extension(msg) => self.handle_extension_message(msg),

            Message::ApplyDefaults => {
                self.startup_saved_notice = false;
                let mut defaults = Options::defaults();
                if defaults.startup != self.store.current().startup
                    && let Err(e) = self.store.apply_startup(defaults.startup)
                {
                    defaults.startup = self.store.current().startup;
                    sync_theme_palette(defaults.theme_mode);
                    self.store.set(defaults);
                    if let Some(mgr) = self.hotkey_manager.as_mut() {
                        mgr.unregister_all();
                    }
                    self.refresh_tray();
                    let ext_task = self.dispatch_host_event(HostEvent::OptionsChanged);
                    return Task::batch([ext_task, self.show_notice(e.to_string())]);
                }
                if let Some(mgr) = self.hotkey_manager.as_mut() {
                    mgr.unregister_all();
                }
                sync_theme_palette(defaults.theme_mode);
                self.store.set(defaults);
                self.refresh_tray();
                self.dispatch_host_event(HostEvent::OptionsChanged)
            }

            Message::RevertToSaved => {
                self.startup_saved_notice = false;
                let restored = self.store.restore_saved();
                sync_theme_palette(restored.theme_mode);
                self.refresh_tray();
                let ext_task = self.dispatch_host_event(HostEvent::OptionsChanged);
                let hk_task = self.sync_hotkey_on_load().unwrap_or_else(Task::none);
                Task::batch([ext_task, hk_task])
            }

            Message::SaveOptions => {
                self.startup_saved_notice = false;
                if let Err(e) = self.store.save() {
                    return self.show_notice(e.to_string());
                }
                self.refresh_tray();
                self.dispatch_host_event(HostEvent::OptionsChanged)
            }

            Message::OpenConverter => self.open_or_focus(WindowKind::Converter),
            Message::CloseConverter => self.close_kind(WindowKind::Converter),
            Message::HideToTray => self.close_kind(WindowKind::Main),
            Message::ExitApp => {
                self.shutdown_extension_for_exit();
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

            Message::OpenExternalUrl(url) => {
                open_external_url(url);
                Task::none()
            }
            Message::CheckUpdatesManual => {
                let url = format!("{APP_UPDATE_URL_PREFIX}{APP_VERSION}");
                open_external_url(&url);
                Task::none()
            }

            Message::OpenShortcuts => {
                let text = format_shortcuts_text(&self.store.current().shortcut_map);
                self.shortcuts_editor.reload(text);
                self.open_or_focus(WindowKind::Shortcuts)
            }

            Message::OpenExcludedApps => self.open_app_rules_window(None),

            Message::OpenAppProfiles => self.open_app_rules_window(Some(AppRulesTab::Profiles)),

            Message::OpenAccessibilitySettings => {
                prompt_accessibility_permission();
                open_accessibility_settings();
                Task::none()
            }

            Message::RecheckPermissions => {
                self.permission = check_permissions();
                self.competing_imes = detect_competing_imes();
                if let Some(h) = &self.hook {
                    let _ = h.refresh_context_on_main_thread();
                }
                let ext_task = self.dispatch_host_event(HostEvent::HookHealth {
                    ok: self.hook_ok,
                    accessibility_granted: self.permission == PermissionStatus::Granted,
                });
                self.refresh_tray();
                ext_task
            }

            // Shortcuts editor
            Message::ShortcutsEditorAction(action) => {
                self.shortcuts_editor.perform(action);
                Task::none()
            }
            Message::ShortcutsAppendQuickSymbols => {
                let mut map = parse_shortcuts_text(&self.shortcuts_editor.content.text());
                for sym in QUICK_SYMBOLS {
                    if map.get(sym.macro_key).is_none() {
                        map.insert(sym.macro_key, sym.symbol);
                    }
                }
                let formatted = format_shortcuts_text(&map);
                self.shortcuts_editor.set_draft_text(formatted);
                Task::none()
            }
            Message::ShortcutsImport => self.handle_import_shortcuts(),
            Message::ShortcutsExport => self.handle_export_shortcuts(),
            Message::ShortcutsSave => {
                let text = self.shortcuts_editor.content.text();
                let parsed = parse_shortcuts_text(&text);
                match self.store.save_shortcuts_only(parsed) {
                    Ok(_) => {
                        self.shortcuts_editor.mark_saved();
                        self.refresh_tray();
                        self.dispatch_host_event(HostEvent::OptionsChanged)
                    }
                    Err(e) => self.show_notice(e.to_string()),
                }
            }
            Message::ShortcutsRestore => {
                let reloaded = self.store.restore_shortcuts_only();
                let text = format_shortcuts_text(&reloaded.shortcut_map);
                self.shortcuts_editor.reload(text);
                self.refresh_tray();
                self.dispatch_host_event(HostEvent::OptionsChanged)
            }

            // Excluded apps, delivery profiles & personal ignore dictionary editor
            Message::SetAppRulesTab(tab) => {
                self.excluded_apps_editor.tab = tab;
                Task::none()
            }
            Message::AppRulesSelectRunning(choice) => {
                self.excluded_apps_editor.selected_running = Some(choice);
                Task::none()
            }
            Message::AppRulesRefreshRunning => {
                self.excluded_apps_editor
                    .set_running_apps(list_running_apps());
                Task::none()
            }
            Message::ExcludedAppsEditorAction(action) => {
                self.excluded_apps_editor.perform(action);
                Task::none()
            }
            Message::ExcludedAppsAddSelected => {
                if let Some(app) = self.excluded_apps_editor.selected_running.clone() {
                    self.excluded_apps_editor.append_app_id(&app.app_id);
                }
                Task::none()
            }
            Message::ExcludedAppsAddRecent => {
                if let Some(id) = self.last_external_app_id.clone() {
                    self.excluded_apps_editor.append_app_id(&id);
                }
                Task::none()
            }
            Message::ExcludedAppsApplyGamesPreset => {
                self.excluded_apps_editor
                    .apply_games_preset(TargetOs::current());
                Task::none()
            }
            Message::ExcludedAppsSave => {
                let text = self.excluded_apps_editor.content.text();
                let parsed = ExcludedApps::parse_text(&text);
                match self.store.save_excluded_apps_only(parsed) {
                    Ok(_) => {
                        self.excluded_apps_editor.mark_saved();
                        self.refresh_tray();
                        self.dispatch_host_event(HostEvent::OptionsChanged)
                    }
                    Err(e) => self.show_notice(e.to_string()),
                }
            }
            Message::ExcludedAppsRestore => {
                let reloaded = self.store.restore_excluded_apps_only();
                self.excluded_apps_editor
                    .reload_excluded(reloaded.excluded_apps.format_text());
                self.refresh_tray();
                self.dispatch_host_event(HostEvent::OptionsChanged)
            }
            Message::AppProfilesEditorAction(action) => {
                self.excluded_apps_editor.perform_profiles(action);
                Task::none()
            }
            Message::AppProfilesAddSelected(mode) => {
                if let Some(app) = self.excluded_apps_editor.selected_running.clone() {
                    self.excluded_apps_editor
                        .set_profile_app_id(&app.app_id, mode);
                }
                Task::none()
            }
            Message::AppProfilesAddRecent(mode) => {
                if let Some(id) = self.last_external_app_id.clone() {
                    self.excluded_apps_editor.set_profile_app_id(&id, mode);
                }
                Task::none()
            }
            Message::AppProfilesSelectEncoding(charset) => {
                self.excluded_apps_editor.selected_encoding = charset;
                Task::none()
            }
            Message::AppProfilesAddSelectedEncoding(charset) => {
                if let Some(app) = self.excluded_apps_editor.selected_running.clone() {
                    self.excluded_apps_editor
                        .set_profile_app_encoding(&app.app_id, charset);
                }
                Task::none()
            }
            Message::AppProfilesAddRecentEncoding(charset) => {
                if let Some(id) = self.last_external_app_id.clone() {
                    self.excluded_apps_editor
                        .set_profile_app_encoding(&id, charset);
                }
                Task::none()
            }
            Message::AppProfilesApplyPreset(preset) => {
                self.excluded_apps_editor
                    .apply_preset(preset, TargetOs::current());
                Task::none()
            }
            Message::AppProfilesSave => {
                let prev_encoding_count = self.store.current().app_profiles.encoding_count();
                let text = self.excluded_apps_editor.profiles_content.text();
                let parsed = AppProfileMap::parse_ini(&text);
                let new_encoding_count = parsed.encoding_count();
                match self.store.save_app_profiles_only(parsed) {
                    Ok(saved) => {
                        if prev_encoding_count == 0
                            && new_encoding_count > 0
                            && !saved.per_app_encoding
                        {
                            let _ = self.store.apply_per_app_encoding(true);
                        }
                        self.excluded_apps_editor.mark_profiles_saved();
                        self.refresh_tray();
                        self.dispatch_host_event(HostEvent::OptionsChanged)
                    }
                    Err(e) => self.show_notice(e.to_string()),
                }
            }
            Message::AppProfilesRestore => {
                let reloaded = self.store.restore_app_profiles_only();
                self.excluded_apps_editor
                    .reload_profiles(reloaded.app_profiles.format_text());
                self.refresh_tray();
                self.dispatch_host_event(HostEvent::OptionsChanged)
            }
            Message::UserDictEditorAction(action) => {
                self.excluded_apps_editor.perform_user_dict(action);
                Task::none()
            }
            Message::UserDictAddWord(word) => {
                self.excluded_apps_editor.append_user_word(&word);
                Task::none()
            }
            Message::UserDictSave => {
                let text = self.excluded_apps_editor.user_dict_content.text();
                let parsed = UserDictionary::parse_text(&text);
                match self.store.save_user_english_only(parsed) {
                    Ok(_) => {
                        self.excluded_apps_editor.mark_user_dict_saved();
                        self.refresh_tray();
                        self.dispatch_host_event(HostEvent::OptionsChanged)
                    }
                    Err(e) => self.show_notice(e.to_string()),
                }
            }
            Message::UserDictRestore => {
                let reloaded = self.store.restore_user_english_only();
                self.excluded_apps_editor
                    .reload_user_dict(reloaded.user_english.format_text());
                self.refresh_tray();
                self.dispatch_host_event(HostEvent::OptionsChanged)
            }

            // Converter, Money-to-Words & Quick Symbols
            Message::ConverterSetTab(tab) => {
                self.converter_state.tab = tab;
                Task::none()
            }
            Message::ConverterSourceChanged(c) => {
                self.converter_state.source = c;
                self.converter_state.detected_source = None;
                self.converter_state.converted_rich = None;
                self.converter_state.output = text_editor::Content::new();
                Task::none()
            }
            Message::ConverterTargetChanged(c) => {
                self.converter_state.target = c;
                self.converter_state.converted_rich = None;
                self.converter_state.output = text_editor::Content::new();
                Task::none()
            }
            Message::ConverterSwapEncodings => {
                let prev_src = match self.converter_state.source {
                    SourceCharsetChoice::Explicit(c) => c,
                    SourceCharsetChoice::Auto => self
                        .converter_state
                        .detected_source
                        .unwrap_or(Charset::Tcvn3),
                };
                let prev_dst = self.converter_state.target;
                self.converter_state.source = SourceCharsetChoice::Explicit(prev_dst);
                self.converter_state.target = prev_src;
                self.converter_state.detected_source = None;
                self.converter_state.converted_rich = None;
                self.converter_state.output = text_editor::Content::new();
                Task::none()
            }
            Message::ConverterStripDiacriticsChanged(v) => {
                self.converter_state.strip_diacritics = v;
                self.converter_state.converted_rich = None;
                self.converter_state.output = text_editor::Content::new();
                Task::none()
            }
            Message::ConverterPreserveFormattingChanged(v) => {
                self.converter_state.preserve_formatting = v;
                self.converter_state.converted_rich = None;
                self.converter_state.output = text_editor::Content::new();
                Task::none()
            }
            Message::ConverterRemapLegacyFontsChanged(v) => {
                self.converter_state.remap_legacy_fonts = v;
                self.converter_state.converted_rich = None;
                self.converter_state.output = text_editor::Content::new();
                Task::none()
            }
            Message::ConverterCaseTransformChanged(m) => {
                self.converter_state.case_transform = m;
                self.converter_state.converted_rich = None;
                self.converter_state.output = text_editor::Content::new();
                Task::none()
            }
            Message::ConverterInputAction(action) => {
                let is_edit = action.is_edit();
                self.converter_state.input.perform(action);
                if is_edit {
                    self.converter_state.detected_source = None;
                    self.converter_state.loaded_rich = None;
                    self.converter_state.converted_rich = None;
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
            Message::ConverterReadClipboard => self.load_clipboard_into_converter(),
            Message::ConverterConvert => {
                let en = self.store.current().english_ui;
                let opts = self.converter_state.convert_options();
                if self.converter_state.preserve_formatting
                    && let Some(ref rich) = self.converter_state.loaded_rich
                    && rich.has_rich_format()
                {
                    match convert_rich_payload(rich, opts, self.converter_state.remap_legacy_fonts)
                    {
                        Ok((converted_rich, resolved)) => {
                            let plain_out = converted_rich.plain.clone().unwrap_or_default();
                            self.converter_state.detected_source = Some(resolved);
                            self.converter_state.output =
                                text_editor::Content::with_text(&plain_out);
                            self.converter_state.converted_rich = Some(converted_rich);
                            self.converter_state.status = format!(
                                "{} ({} → {}, RTF/HTML)",
                                t(en, "Đã chuyển mã", "Converted"),
                                resolved.display_name(),
                                self.converter_state.target.display_name(),
                            );
                            return Task::none();
                        }
                        Err(e) => return self.show_notice(e.to_string()),
                    }
                }
                let input_txt = self.converter_state.input.text();
                match converter::convert_text_with_options(&input_txt, opts) {
                    Ok(res) => {
                        self.converter_state.detected_source = Some(res.resolved_source);
                        self.converter_state.converted_rich = None;
                        self.converter_state.output = text_editor::Content::with_text(&res.text);
                        self.converter_state.status =
                            if self.converter_state.source == SourceCharsetChoice::Auto {
                                format!(
                                    "{} ({} → {})",
                                    t(en, "Đã chuyển mã", "Converted"),
                                    res.resolved_source.display_name(),
                                    self.converter_state.target.display_name(),
                                )
                            } else {
                                t(en, "Đã chuyển mã.", "Converted.").to_string()
                            };
                        Task::none()
                    }
                    Err(e) => self.show_notice(e.to_string()),
                }
            }
            Message::ConverterFile => self.handle_convert_file(),
            Message::ConverterBatchFiles => self.handle_convert_batch_files(),
            Message::ConverterRequestCopy => {
                let out_text = self.converter_state.output.text();
                let rich_payload =
                    self.converter_state.converted_rich.clone().filter(|r| {
                        self.converter_state.preserve_formatting && r.has_rich_format()
                    });
                if out_text.is_empty() && rich_payload.is_none() {
                    return Task::none();
                }
                let en = self.store.current().english_ui;
                let (question, payload) = if let Some(rich) = rich_payload {
                    (
                        t(
                            en,
                            "Thay nội dung Clipboard bằng văn bản đã chuyển mã (giữ nguyên định dạng Word/Excel)?",
                            "Replace clipboard with converted text (preserving Word/Excel RTF/HTML formatting)?",
                        )
                        .to_string(),
                        rich,
                    )
                } else {
                    (
                        t(
                            en,
                            "Thay nội dung Clipboard bằng văn bản thuần đã chuyển mã?",
                            "Replace clipboard contents with converted plain text?",
                        )
                        .to_string(),
                        RichClipboardData {
                            plain: Some(out_text),
                            rtf: None,
                            html: None,
                        },
                    )
                };
                self.show_dialog(DialogState {
                    english: en,
                    intro: None,
                    bullets: Vec::new(),
                    outro: None,
                    question: Some(question),
                    kind: DialogKind::Confirm(ConfirmAction::OverwriteClipboard(payload)),
                })
            }
            Message::MoneyInputAction(action) => {
                self.converter_state.money_input.perform(action);
                Task::none()
            }
            Message::MoneyReadClipboard => {
                let en = self.store.current().english_ui;
                match arboard::Clipboard::new().and_then(|mut cb| cb.get_text()) {
                    Ok(txt) => {
                        let first_line = txt.lines().next().unwrap_or("").trim().to_string();
                        self.converter_state.money_input =
                            text_editor::Content::with_text(&first_line);
                        self.converter_state.status = t(
                            en,
                            "Đã nạp số tiền từ Clipboard.",
                            "Loaded amount from clipboard.",
                        )
                        .to_string();
                        Task::none()
                    }
                    Err(_) => self.show_notice(
                        t(
                            en,
                            "Clipboard không chứa văn bản số.",
                            "Clipboard has no numeric text.",
                        )
                        .to_string(),
                    ),
                }
            }
            Message::MoneyToggleCurrency(v) => {
                self.converter_state.money_opts.currency_suffix = v;
                Task::none()
            }
            Message::MoneyToggleChan(v) => {
                self.converter_state.money_opts.chan_suffix = v;
                Task::none()
            }
            Message::MoneyToggleUseLe(v) => {
                self.converter_state.money_opts.use_le = v;
                Task::none()
            }
            Message::CopyQuickText(txt) => {
                let en = self.store.current().english_ui;
                match arboard::Clipboard::new().and_then(|mut cb| cb.set_text(txt.clone())) {
                    Ok(()) => {
                        self.converter_state.status = format!(
                            "{}: {txt}",
                            t(en, "Đã chép vào Clipboard", "Copied to clipboard")
                        );
                        Task::none()
                    }
                    Err(e) => self.show_notice(e.to_string()),
                }
            }

            // Dialog responses
            Message::DialogConfirm => {
                let action = match self.dialog_state.take() {
                    Some(DialogState {
                        kind: DialogKind::Confirm(act),
                        ..
                    }) => Some(act),
                    Some(DialogState {
                        kind: DialogKind::Choice { primary, .. },
                        ..
                    }) => Some(primary),
                    _ => None,
                };
                self.execute_dialog_action(action)
            }
            Message::DialogSecondaryConfirm => {
                let action = match self.dialog_state.take() {
                    Some(DialogState {
                        kind: DialogKind::Choice { secondary, .. },
                        ..
                    }) => Some(secondary),
                    _ => None,
                };
                self.execute_dialog_action(action)
            }
            Message::DialogDismiss => self.dismiss_dialog(),
        }
    }

    pub fn view(&self, id: window::Id) -> Element<'_, Message> {
        let active_imes: &[String] = if self.ime_conflict_dismissed {
            &[]
        } else {
            &self.competing_imes
        };
        match self.windows.get(&id) {
            Some(WindowKind::Main) => {
                let extension_tab = self
                    .call_ext_ref(|ext| {
                        let label = ext.tab_label(self.cached_opts.english_ui);
                        let edition = ext.edition().trim();
                        let badge = (!edition.is_empty() && !edition.eq_ignore_ascii_case("lite"))
                            .then(|| edition.to_ascii_uppercase());
                        (label, badge)
                    })
                    .and_then(|(label, badge)| {
                        if self.main_tab == MainTab::Extension {
                            let content = self.call_ext_ref(|ext| {
                                ext.tab_view(&self.cached_opts).map(Message::Extension)
                            })?;
                            Some(ExtensionTabView {
                                label,
                                badge,
                                content: Some(content),
                            })
                        } else {
                            Some(ExtensionTabView {
                                label,
                                badge,
                                content: None,
                            })
                        }
                    });
                main_window::view(
                    &self.cached_opts,
                    extension_tab,
                    self.cached_save_enabled,
                    self.startup_saved_notice,
                    self.main_tab,
                    self.permission,
                    self.elevation_required_app.as_deref(),
                    self.secure_input_blocker.as_ref(),
                    active_imes,
                    self.is_elevated,
                    self.hook_error.as_deref(),
                )
            }
            Some(WindowKind::Converter) => ui_converter::view(
                &self.converter_state,
                &self.cached_opts,
                self.cached_opts.english_ui,
            ),
            Some(WindowKind::Shortcuts) => shortcuts::view(
                &self.shortcuts_editor,
                self.cached_opts.shortcuts_in_english,
                self.cached_opts.multiline_shift_enter,
                self.cached_opts.english_ui,
            ),
            Some(WindowKind::ExcludedApps) => excluded_apps::view(
                &self.excluded_apps_editor,
                self.last_external_app_id.as_deref(),
                &self.recent_esc_words,
                self.cached_opts.english_ui,
            ),
            Some(WindowKind::Dialog) => match &self.dialog_state {
                Some(d) => ui_dialog::view(d),
                None => iced::widget::text("").into(),
            },
            Some(WindowKind::ModeHud) => {
                main_window::hud_view(self.cached_opts.vietnamese, self.cached_opts.english_ui)
            }
            None => iced::widget::text("").into(),
        }
    }

    fn has_extension(&self) -> bool {
        self.extension.is_some() && !self.extension_faulted.load(Ordering::Acquire)
    }

    fn call_ext_ref<'a, R>(&'a self, f: impl FnOnce(&'a dyn AppExtension) -> R) -> Option<R> {
        let was_faulted = self.extension_faulted.load(Ordering::Acquire);
        let res = extension_call_ref(&self.extension, &self.extension_faulted, &self.hook_slot, f);
        if res.is_none()
            && !was_faulted
            && self.extension_faulted.load(Ordering::Acquire)
            && let Some(tx) = bridge_tx()
        {
            let _ = tx.unbounded_send(PlatformBridgeEvent::ExtensionFault);
        }
        res
    }

    fn reap_faulted_extension(&mut self) {
        if extension_reap_faulted(
            &mut self.extension,
            &self.extension_faulted,
            &self.hook_slot,
        ) {
            if self.main_tab == MainTab::Extension {
                self.main_tab = MainTab::General;
            }
            self.refresh_tray();
        }
    }

    fn shutdown_extension_for_exit(&mut self) {
        extension_exiting_once(
            &mut self.extension,
            &self.extension_faulted,
            &mut self.extension_exiting_sent,
            &self.hook_slot,
        );
    }

    fn extension_menu_for_tray(&self, opts: &Options) -> Option<ExtensionMenu> {
        self.call_ext_ref(|ext| ext.menu(opts)).flatten()
    }

    fn refresh_extension_menu(&mut self) {
        let ext_menu = self.extension_menu_for_tray(&self.cached_opts);
        self.reap_faulted_extension();
        let final_menu = if self.has_extension() { ext_menu } else { None };
        if let Some(tray) = &mut self.tray {
            tray.refresh_extension_menu(final_menu);
        }
    }

    fn handle_extension_message(&mut self, msg: ExtensionMessage) -> Task<Message> {
        let had_ext = self.extension.is_some();
        let prev_gen = self.store.generation();
        let outcome = extension_update(
            &mut self.extension,
            &self.extension_faulted,
            &self.hook_slot,
            msg,
        );
        self.finish_extension_call(had_ext, prev_gen, outcome)
    }

    fn handle_extension_menu(&mut self, id: &str) -> Task<Message> {
        let had_ext = self.extension.is_some();
        let prev_gen = self.store.generation();
        let outcome = extension_on_menu(
            &mut self.extension,
            &self.extension_faulted,
            &self.hook_slot,
            id,
        );
        self.finish_extension_call(had_ext, prev_gen, outcome)
    }

    fn dispatch_host_event(&mut self, event: HostEvent) -> Task<Message> {
        if self.extension.is_none() {
            return Task::none();
        }
        let prev_gen = self.store.generation();
        let outcome = extension_host_event(
            &mut self.extension,
            &self.extension_faulted,
            &self.hook_slot,
            event,
        );
        self.finish_extension_call(true, prev_gen, outcome)
    }

    fn finish_extension_call(
        &mut self,
        had_ext: bool,
        prev_store_gen: u64,
        outcome: Option<ExtensionUpdate>,
    ) -> Task<Message> {
        let Some(update) = outcome else {
            if had_ext && self.extension.is_none() {
                if self.main_tab == MainTab::Extension {
                    self.main_tab = MainTab::General;
                }
                self.refresh_tray();
            }
            return Task::none();
        };
        if self.store.generation() != prev_store_gen {
            self.refresh_tray();
        } else {
            self.refresh_extension_menu();
        }
        let mut tasks = vec![update.task.map(Message::Extension)];
        for req in update.requests {
            match req {
                HostRequest::OpenPanel => {
                    if !self.notifying_panel_opened {
                        // The extension asks for its own panel, not whichever tab was last used.
                        self.main_tab = MainTab::Extension;
                        tasks.push(self.open_or_focus(WindowKind::Main));
                    }
                }
                HostRequest::OpenAccessibilitySettings => {
                    prompt_accessibility_permission();
                    open_accessibility_settings();
                }
                HostRequest::OpenUrl(url) => {
                    open_external_url(url);
                }
            }
        }
        Task::batch(tasks)
    }

    fn sync_ui_cache(&mut self) {
        let cur = self.store.current();
        let persisted = self.store.persisted();
        self.cached_save_enabled = !cur.semantic_eq(&persisted, false);
        self.cached_opts = (*cur).clone();
        sync_theme_palette(self.cached_opts.theme_mode);
    }

    fn mutate_live(&mut self, f: impl FnOnce(&mut Options)) -> Task<Message> {
        self.startup_saved_notice = false;
        let mut next = (*self.store.current()).clone();
        f(&mut next);
        self.store.set(next);
        self.refresh_tray();
        self.dispatch_host_event(HostEvent::OptionsChanged)
    }

    fn open_app_rules_window(&mut self, tab: Option<AppRulesTab>) -> Task<Message> {
        if let Some(id) = self.hook.as_ref().and_then(|h| h.last_external_app_id()) {
            self.last_external_app_id = Some(id);
        }
        let cur = self.store.current();
        self.excluded_apps_editor.reload(
            cur.excluded_apps.format_text(),
            cur.app_profiles.format_text(),
            cur.user_english.format_text(),
        );
        if let Some(tab) = tab {
            self.excluded_apps_editor.tab = tab;
        }
        self.excluded_apps_editor
            .set_running_apps(list_running_apps());
        self.open_or_focus(WindowKind::ExcludedApps)
    }

    fn compute_active_app_encoding(&self, opts: &Options) -> Option<(String, Charset)> {
        if self.active_app_excluded.is_some() {
            return None;
        }
        let app_id = self.last_external_app_id.as_deref()?;
        opts.app_encoding_override(Some(app_id))
            .map(|charset| (app_id.to_string(), charset))
    }

    fn refresh_tray(&mut self) {
        self.sync_ui_cache();
        self.active_app_encoding = self.compute_active_app_encoding(&self.cached_opts);
        let ext_menu = self.extension_menu_for_tray(&self.cached_opts);
        if extension_reap_faulted(
            &mut self.extension,
            &self.extension_faulted,
            &self.hook_slot,
        ) && self.main_tab == MainTab::Extension
        {
            self.main_tab = MainTab::General;
        }
        let final_menu = if self.has_extension() { ext_menu } else { None };
        let active_encoding = self
            .active_app_encoding
            .as_ref()
            .map(|(app, charset)| (app.as_str(), *charset));
        if let Some(tray) = &mut self.tray {
            tray.refresh(
                &self.cached_opts,
                self.hook_ok,
                self.permission,
                self.active_app_excluded.as_deref(),
                active_encoding,
                self.active_password_field,
                self.elevation_required_app.as_deref(),
                self.secure_input_blocker.as_ref(),
                final_menu,
            );
        }
    }

    fn show_mode_hud_if_enabled(&mut self) -> Task<Message> {
        if !self.cached_opts.mode_hud {
            return Task::none();
        }
        self.hud_seq = self.hud_seq.wrapping_add(1);
        let seq = self.hud_seq;
        if let Some(tx) = bridge_tx() {
            let _ = thread::spawn(move || {
                thread::sleep(Duration::from_millis(MODE_HUD_DURATION_MS));
                let _ = tx.unbounded_send(PlatformBridgeEvent::HudTimeout(seq));
            });
        }
        if self.windows.values().any(|k| *k == WindowKind::ModeHud) {
            return Task::none();
        }
        #[cfg(target_os = "windows")]
        let settings = window::Settings {
            size: Size::new(172.0, 44.0),
            // Create hidden on Windows so winit never steals focus or flashes the taskbar;
            // `configure_hud_window_on_main_thread` applies WS_EX_LAYERED|TRANSPARENT|NOACTIVATE
            // and displays it with SW_SHOWNOACTIVATE.
            visible: false,
            resizable: false,
            decorations: false,
            level: window::Level::AlwaysOnTop,
            position: window::Position::Centered,
            exit_on_close_request: false,
            platform_specific: window::settings::PlatformSpecific {
                drag_and_drop: false,
                skip_taskbar: true,
                undecorated_shadow: false,
                corner_preference: window::settings::platform::CornerPreference::RoundSmall,
            },
            ..Default::default()
        };
        #[cfg(not(target_os = "windows"))]
        let settings = window::Settings {
            size: Size::new(172.0, 44.0),
            resizable: false,
            decorations: false,
            level: window::Level::AlwaysOnTop,
            position: window::Position::Centered,
            exit_on_close_request: false,
            ..Default::default()
        };
        let (id, task) = window::open(settings);
        self.windows.insert(id, WindowKind::ModeHud);
        task.map(Message::WindowOpened)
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

    fn push_recent_esc_word(&mut self, word: String) {
        let trimmed = word.trim().to_ascii_lowercase();
        if trimmed.len() < 2 {
            return;
        }
        self.recent_esc_words
            .retain(|w| !w.eq_ignore_ascii_case(&trimmed));
        self.recent_esc_words.insert(0, trimmed);
        self.recent_esc_words.truncate(MAX_RECENT_ESC_WORDS);
    }

    fn handle_bridge_event(&mut self, ev: PlatformBridgeEvent) -> Task<Message> {
        match ev {
            #[cfg(target_os = "macos")]
            PlatformBridgeEvent::RefreshMacContext => {
                let mut tasks = Vec::new();
                if self.has_extension() {
                    tasks.push(self.dispatch_host_event(HostEvent::MainThreadTick));
                }
                if let Some(hook) = &self.hook
                    && let Some((app_id, excluded, mode_changed, secure_blocker)) =
                        hook.refresh_context_on_main_thread()
                {
                    if !app_id.is_empty() {
                        self.last_external_app_id = Some(app_id.clone());
                    }
                    let next_excl = if excluded && !app_id.is_empty() {
                        Some(app_id)
                    } else {
                        None
                    };
                    let excl_changed = self.active_app_excluded != next_excl;
                    self.active_app_excluded = next_excl;
                    let next_enc = self.compute_active_app_encoding(&self.store.current());
                    let enc_changed = self.active_app_encoding != next_enc;
                    let sec_changed = self.secure_input_blocker != secure_blocker;
                    self.secure_input_blocker = secure_blocker;
                    if mode_changed || excl_changed || enc_changed || sec_changed {
                        self.refresh_tray();
                    }
                    if mode_changed {
                        tasks.push(self.dispatch_host_event(HostEvent::OptionsChanged));
                        tasks.push(self.show_mode_hud_if_enabled());
                    }
                }
                Task::batch(tasks)
            }
            PlatformBridgeEvent::Extension(msg) => self.handle_extension_message(msg),
            PlatformBridgeEvent::ExtensionFault => Task::none(),
            PlatformBridgeEvent::HudTimeout(seq) => {
                if seq == self.hud_seq {
                    self.close_kind(WindowKind::ModeHud)
                } else {
                    Task::none()
                }
            }
            PlatformBridgeEvent::Hook(hook_ev) => match hook_ev {
                HookEvent::ModeToggled => {
                    self.tray_clicks.on_external_mode_change();
                    self.refresh_tray();
                    let ext_task = self.dispatch_host_event(HostEvent::OptionsChanged);
                    let hud_task = self.show_mode_hud_if_enabled();
                    Task::batch([ext_task, hud_task])
                }
                HookEvent::FrontmostAppChanged { app_id, excluded } => {
                    self.last_external_app_id = Some(app_id.clone());
                    let next_excl = if excluded { Some(app_id) } else { None };
                    let excl_changed = self.active_app_excluded != next_excl;
                    self.active_app_excluded = next_excl;
                    let next_enc = self.compute_active_app_encoding(&self.store.current());
                    let enc_changed = self.active_app_encoding != next_enc;
                    if excl_changed || enc_changed {
                        self.refresh_tray();
                    }
                    Task::none()
                }
                HookEvent::ElevationRequired { app_id } => {
                    if self.elevation_required_app.as_deref() != Some(app_id.as_str()) {
                        self.elevation_required_app = Some(app_id);
                        self.refresh_tray();
                    }
                    Task::none()
                }
                HookEvent::ElevationCleared => {
                    if self.elevation_required_app.take().is_some() {
                        self.refresh_tray();
                    }
                    Task::none()
                }
                HookEvent::SecureInputBlocked(blocker) => {
                    if self.secure_input_blocker != blocker {
                        self.secure_input_blocker = blocker;
                        self.refresh_tray();
                    }
                    Task::none()
                }
                HookEvent::PasswordFieldChanged(active) => {
                    if self.active_password_field != active {
                        self.active_password_field = active;
                        self.refresh_tray();
                    }
                    Task::none()
                }
                HookEvent::EscRestoredWord(word) => {
                    self.push_recent_esc_word(word);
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
                    let ext_task = self.dispatch_host_event(HostEvent::HookHealth {
                        ok: self.hook_ok,
                        accessibility_granted: status == PermissionStatus::Granted,
                    });
                    self.refresh_tray();
                    ext_task
                }
                HookEvent::HookError(err) => {
                    self.hook_ok = false;
                    self.hook_error = Some(err);
                    let ext_task = self.dispatch_host_event(HostEvent::HookHealth {
                        ok: false,
                        accessibility_granted: self.permission == PermissionStatus::Granted,
                    });
                    self.refresh_tray();
                    let open_task = self.open_or_focus(WindowKind::Main);
                    Task::batch([ext_task, open_task])
                }
            },
            PlatformBridgeEvent::HotKey(hk_ev) => {
                let slot = self
                    .hotkey_manager
                    .as_ref()
                    .and_then(|m| m.slot_for_id(hk_ev.id));
                let Some(slot) = slot else {
                    return Task::none();
                };
                match hk_ev.state {
                    HotKeyState::Pressed => {
                        if !self.hotkey_held {
                            self.hotkey_held = true;
                            match slot {
                                HotkeySlot::ToggleMode => {
                                    self.tray_clicks.on_external_mode_change();
                                    let next = self.store.toggle_mode();
                                    self.record_smart_switch_for_current_app(next.vietnamese);
                                    self.refresh_tray();
                                    let ext_task =
                                        self.dispatch_host_event(HostEvent::OptionsChanged);
                                    let hud_task = self.show_mode_hud_if_enabled();
                                    return Task::batch([ext_task, hud_task]);
                                }
                                HotkeySlot::OpenConverter => {
                                    let clip_task = self.load_clipboard_into_converter();
                                    let open_task = self.open_or_focus(WindowKind::Converter);
                                    return Task::batch([open_task, clip_task]);
                                }
                                HotkeySlot::QuickConvert => {
                                    return self.perform_quick_convert_clipboard();
                                }
                            }
                        }
                    }
                    HotKeyState::Released => {
                        self.hotkey_held = false;
                    }
                }
                Task::none()
            }
            PlatformBridgeEvent::Menu(menu_ev) => {
                if let Some(ext_id) = parse_extension_menu_id(menu_ev.id.as_ref()) {
                    return self.handle_extension_menu(ext_id);
                }
                let Some(ids) = &self.menu_ids else {
                    return Task::none();
                };
                if menu_ev.id == ids.toggle {
                    self.tray_clicks.on_external_mode_change();
                    let next = self.store.toggle_mode();
                    self.record_smart_switch_for_current_app(next.vietnamese);
                    self.refresh_tray();
                    let ext_task = self.dispatch_host_event(HostEvent::OptionsChanged);
                    let hud_task = self.show_mode_hud_if_enabled();
                    Task::batch([ext_task, hud_task])
                } else if menu_ev.id == ids.show {
                    self.open_or_focus(WindowKind::Main)
                } else if menu_ev.id == ids.convert {
                    self.open_or_focus(WindowKind::Converter)
                } else if menu_ev.id == ids.quick_convert {
                    self.perform_quick_convert_clipboard()
                } else if ids
                    .secure_input_help
                    .as_ref()
                    .is_some_and(|id| *id == menu_ev.id)
                {
                    self.show_secure_input_help()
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
                        let mut tasks = Vec::new();
                        if let Some(prev_vi) = undo_to_vietnamese
                            && self.store.current().vietnamese != prev_vi
                        {
                            let restored = self.store.toggle_mode();
                            self.record_smart_switch_for_current_app(restored.vietnamese);
                            self.refresh_tray();
                            tasks.push(self.dispatch_host_event(HostEvent::OptionsChanged));
                        }
                        tasks.push(self.open_or_focus(WindowKind::Main));
                        Task::batch(tasks)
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
                    let ext_task = self.dispatch_host_event(HostEvent::OptionsChanged);
                    let hud_task = self.show_mode_hud_if_enabled();
                    return Task::batch([ext_task, hud_task]);
                }
                Task::none()
            }
        }
    }

    #[must_use = "returned Task may open a notice dialog and must be executed"]
    fn load_clipboard_into_converter(&mut self) -> Task<Message> {
        let en = self.store.current().english_ui;
        let rich = read_rich_clipboard()
            .ok()
            .filter(|d| d.plain.as_deref().is_some_and(|s| !s.is_empty()) || d.has_rich_format());
        if let Some(data) = rich {
            let txt = data.plain.clone().unwrap_or_default();
            let has_rich = data.has_rich_format();
            self.converter_state.detected_source = converter::detect_charset(&txt);
            self.converter_state.loaded_rich = Some(data);
            self.converter_state.converted_rich = None;
            self.converter_state.input = text_editor::Content::with_text(&txt);
            self.converter_state.output = text_editor::Content::new();
            self.converter_state.status = if has_rich {
                t(
                    en,
                    "Đã đọc Clipboard (có định dạng RTF/HTML).",
                    "Clipboard loaded (with RTF/HTML formatting).",
                )
                .to_string()
            } else {
                t(en, "Đã đọc Clipboard.", "Clipboard loaded.").to_string()
            };
            return Task::none();
        }
        match arboard::Clipboard::new().and_then(|mut cb| cb.get_text()) {
            Ok(txt) => {
                self.converter_state.detected_source = converter::detect_charset(&txt);
                self.converter_state.loaded_rich = None;
                self.converter_state.converted_rich = None;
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

    fn handle_import_shortcuts(&mut self) -> Task<Message> {
        let en = self.store.current().english_ui;
        let Some(path) = rfd::FileDialog::new()
            .add_filter(
                t(
                    en,
                    "Bảng gõ tắt (UniKey/EVKey/INI)",
                    "Macro tables (UniKey/EVKey/INI)",
                ),
                &["txt", "ini", "ukm"],
            )
            .add_filter(t(en, "Mọi tệp", "All files"), &["*"])
            .pick_file()
        else {
            return Task::none();
        };
        let raw = match fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) => return self.show_notice(e.to_string()),
        };
        let imported = parse_external_macros(&raw);
        if imported.is_empty() {
            return self.show_notice(
                t(
                    en,
                    "Không tìm thấy mục gõ tắt hợp lệ nào (hỗ trợ dạng khóa=giá trị hoặc khóa:giá trị của UniKey/EVKey).",
                    "No valid macro entries found (supports CakCak key=value and UniKey/EVKey key:value formats).",
                )
                .to_string(),
            );
        }
        let current = parse_shortcuts_text(&self.shortcuts_editor.content.text());
        if current.is_empty() {
            let formatted = format_shortcuts_text(&imported);
            self.shortcuts_editor.set_draft_text(formatted);
            return Task::none();
        }
        let count = imported.len();
        let intro = if en {
            format!("Found {count} shortcuts in the selected file.")
        } else {
            format!("Tìm thấy {count} mục gõ tắt trong tệp vừa chọn.")
        };
        self.show_dialog(DialogState {
            english: en,
            intro: Some(intro),
            bullets: Vec::new(),
            outro: None,
            question: Some(
                t(
                    en,
                    "Bạn muốn gộp vào danh sách hiện tại hay thay thế toàn bộ?",
                    "Do you want to merge into the current list or replace everything?",
                )
                .to_string(),
            ),
            kind: DialogKind::Choice {
                primary_label: t(en, "Gộp vào danh sách", "Merge").to_string(),
                primary: ConfirmAction::ImportShortcutsMerge(imported.clone()),
                secondary_label: t(en, "Thay thế toàn bộ", "Replace all").to_string(),
                secondary: ConfirmAction::ImportShortcutsReplace(imported),
            },
        })
    }

    fn execute_dialog_action(&mut self, action: Option<ConfirmAction>) -> Task<Message> {
        let close_task = self.close_kind(WindowKind::Dialog);
        let follow_up = match action {
            Some(ConfirmAction::AcceptHotkeyConflict(spec)) => self.register_and_apply_hotkey(spec),
            Some(ConfirmAction::OverwriteClipboard(payload)) => {
                let en = self.store.current().english_ui;
                let is_rich = payload.has_rich_format();
                let res = if is_rich {
                    write_rich_clipboard(&payload)
                } else {
                    let plain = payload.plain.unwrap_or_default();
                    arboard::Clipboard::new()
                        .and_then(|mut cb| cb.set_text(plain))
                        .map_err(|e| e.to_string())
                };
                match res {
                    Ok(()) => {
                        self.converter_state.status = if is_rich {
                            t(
                                en,
                                "Đã ghi Clipboard (giữ định dạng RTF/HTML).",
                                "Copied (preserved RTF/HTML formatting).",
                            )
                            .to_string()
                        } else {
                            t(en, "Đã ghi Clipboard.", "Copied.").to_string()
                        };
                        Task::none()
                    }
                    Err(e) => self.show_notice(e),
                }
            }
            Some(ConfirmAction::ImportShortcutsMerge(imported)) => {
                let mut merged = parse_shortcuts_text(&self.shortcuts_editor.content.text());
                for (k, v) in imported.iter() {
                    merged.insert(k, v);
                }
                let formatted = format_shortcuts_text(&merged);
                self.shortcuts_editor.set_draft_text(formatted);
                Task::none()
            }
            Some(ConfirmAction::ImportShortcutsReplace(imported)) => {
                let formatted = format_shortcuts_text(&imported);
                self.shortcuts_editor.set_draft_text(formatted);
                Task::none()
            }
            None => Task::none(),
        };
        Task::batch([close_task, follow_up])
    }

    fn show_secure_input_help(&mut self) -> Task<Message> {
        let en = self.store.current().english_ui;
        let intro = match &self.secure_input_blocker {
            Some(info) if info.is_background_stuck => {
                if en {
                    format!(
                        "macOS Secure Input is currently held in the background by {}. macOS blocks all third-party Vietnamese keyboards until that app releases it.",
                        info.app_name
                    )
                } else {
                    format!(
                        "macOS Secure Input hiện đang bị khóa nền bởi {}. Hệ điều hành macOS sẽ chặn mọi bộ gõ tiếng Việt cho đến khi ứng dụng này nhả khóa.",
                        info.app_name
                    )
                }
            }
            Some(info) => {
                if en {
                    format!(
                        "macOS Secure Input is currently active in {} (typical when focused inside a password field).",
                        info.app_name
                    )
                } else {
                    format!(
                        "macOS Secure Input đang bật trong {} (bình thường khi con trỏ đang ở ô mật khẩu).",
                        info.app_name
                    )
                }
            }
            None => t(
                en,
                "Hiện không có ứng dụng nào giữ khóa Secure Input. Nếu bộ gõ từng bị tạm dừng bất ngờ trên macOS, đây là cách xử lý nhanh:",
                "No app is currently holding Secure Input. If macOS ever pauses Vietnamese typing unexpectedly, try these quick steps:",
            )
            .to_string(),
        };
        let bullets = if en {
            vec![
                "Switch to the app named above and close any open password prompt, login tab, or Terminal sudo prompt.".to_string(),
                "If it remains stuck, quit and reopen that app (common with Chrome, 1Password, iTerm2, or Login dialogs).".to_string(),
                "Quickest global reset: lock the screen (Ctrl+Cmd+Q) and unlock it again.".to_string(),
            ]
        } else {
            vec![
                "Chuyển sang ứng dụng nêu trên và đóng ô nhập mật khẩu, tab đăng nhập hoặc lệnh sudo đang mở.".to_string(),
                "Nếu vẫn bị kẹt, hãy thoát hoàn toàn (Cmd+Q) và mở lại ứng dụng đó (thường gặp với Chrome, 1Password, iTerm2, Zalo).".to_string(),
                "Cách gỡ kẹt nhanh nhất toàn máy: khóa màn hình (Ctrl+Cmd+Q) rồi mở khóa lại.".to_string(),
            ]
        };
        self.show_dialog(DialogState {
            english: en,
            intro: Some(intro),
            bullets,
            outro: None,
            question: None,
            kind: DialogKind::Notice,
        })
    }

    fn handle_export_shortcuts(&mut self) -> Task<Message> {
        let en = self.store.current().english_ui;
        let Some(path) = rfd::FileDialog::new()
            .set_file_name("seamora-shortcuts.txt")
            .add_filter(
                t(
                    en,
                    "Định dạng UniKey / EVKey (.txt)",
                    "UniKey / EVKey format (.txt)",
                ),
                &["txt"],
            )
            .add_filter(
                t(en, "Định dạng Seamora (.ini)", "Seamora format (.ini)"),
                &["ini"],
            )
            .save_file()
        else {
            return Task::none();
        };
        let map = parse_shortcuts_text(&self.shortcuts_editor.content.text());
        let is_ini = path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("ini"));
        let out = if is_ini {
            format_shortcuts_text(&map)
        } else {
            format_unikey_macros(&map)
        };
        match fs::write(&path, out) {
            Ok(()) => Task::none(),
            Err(e) => self.show_notice(e.to_string()),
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
        })
    }

    fn toggle_action_hotkey(&mut self, slot: HotkeySlot, enable: bool) -> Task<Message> {
        let cur = self.store.current();
        let en = cur.english_ui;
        let spec: ActionHotkeySpec = match slot {
            HotkeySlot::OpenConverter => cur.convert_hotkey,
            HotkeySlot::QuickConvert => cur.quick_convert_hotkey,
            HotkeySlot::ToggleMode => return Task::none(),
        };
        if !enable {
            if let Some(mgr) = self.hotkey_manager.as_mut() {
                mgr.unregister_slot(slot);
            }
            return self.mutate_live(|o| match slot {
                HotkeySlot::OpenConverter => o.convert_hotkey_enabled = false,
                HotkeySlot::QuickConvert => o.quick_convert_hotkey_enabled = false,
                HotkeySlot::ToggleMode => {}
            });
        }
        if let Some(mgr) = self.hotkey_manager.as_mut()
            && let Err(err) = mgr.register_slot(slot, spec)
        {
            let display = spec.display_for(TargetOs::current());
            let msg = match err {
                HotkeyRegisterError::AlreadyRegistered => {
                    if en {
                        format!(
                            "Cannot register {display} because another application or shortcut already uses it."
                        )
                    } else {
                        format!(
                            "Không thể đăng ký {display} vì phím tắt này đang được ứng dụng khác sử dụng."
                        )
                    }
                }
                HotkeyRegisterError::OsError(code) => {
                    if en {
                        format!("Cannot register {display} (error code {code}).")
                    } else {
                        format!("Không thể đăng ký {display} (mã lỗi {code}).")
                    }
                }
            };
            return self.show_notice(msg);
        }
        self.mutate_live(|o| match slot {
            HotkeySlot::OpenConverter => o.convert_hotkey_enabled = true,
            HotkeySlot::QuickConvert => o.quick_convert_hotkey_enabled = true,
            HotkeySlot::ToggleMode => {}
        })
    }

    fn perform_quick_convert_clipboard(&mut self) -> Task<Message> {
        let en = self.store.current().english_ui;
        let opts = self.converter_state.convert_options();

        // Rich RTF/HTML path (Word/Excel formatting preserved — P1.1)
        if self.converter_state.preserve_formatting
            && let Ok(rich) = read_rich_clipboard()
            && rich.has_rich_format()
        {
            let src_plain = rich.plain.clone().unwrap_or_default();
            match convert_rich_payload(&rich, opts, self.converter_state.remap_legacy_fonts) {
                Ok((converted, resolved)) => {
                    if write_rich_clipboard(&converted).is_ok() {
                        let out_plain = converted.plain.clone().unwrap_or_default();
                        self.converter_state.detected_source = Some(resolved);
                        self.converter_state.loaded_rich = Some(rich);
                        self.converter_state.converted_rich = Some(converted);
                        self.converter_state.input = text_editor::Content::with_text(&src_plain);
                        self.converter_state.output = text_editor::Content::with_text(&out_plain);
                        self.converter_state.status = format!(
                            "{} ({} → {}, RTF/HTML)",
                            t(en, "Đã chuyển mã Clipboard", "Clipboard converted"),
                            resolved.display_name(),
                            self.converter_state.target.display_name(),
                        );
                    }
                    return Task::none();
                }
                Err(e) => {
                    self.converter_state.status = e.to_string();
                    return Task::none();
                }
            }
        }

        let Ok(mut cb) = arboard::Clipboard::new() else {
            return Task::none();
        };
        let Ok(txt) = cb.get_text() else {
            self.converter_state.status = t(
                en,
                "Clipboard không chứa văn bản.",
                "Clipboard has no text.",
            )
            .to_string();
            return Task::none();
        };
        if txt.is_empty() {
            return Task::none();
        }
        match converter::convert_text_with_options(&txt, opts) {
            Ok(res) => {
                if cb.set_text(res.text.clone()).is_ok() {
                    self.converter_state.detected_source = Some(res.resolved_source);
                    self.converter_state.loaded_rich = None;
                    self.converter_state.converted_rich = None;
                    self.converter_state.input = text_editor::Content::with_text(&txt);
                    self.converter_state.output = text_editor::Content::with_text(&res.text);
                    self.converter_state.status = format!(
                        "{} ({} → {})",
                        t(en, "Đã chuyển mã Clipboard", "Clipboard converted"),
                        res.resolved_source.display_name(),
                        self.converter_state.target.display_name(),
                    );
                }
                Task::none()
            }
            Err(e) => {
                self.converter_state.status = e.to_string();
                Task::none()
            }
        }
    }

    #[must_use = "returned Task may open a hotkey conflict dialog and must be executed"]
    fn sync_hotkey_on_load(&mut self) -> Option<Task<Message>> {
        let o = self.store.current();
        let mut tasks = Vec::new();
        let mut options_changed = false;

        if !o.hotkey_enabled {
            if let Some(mgr) = self.hotkey_manager.as_mut() {
                mgr.unregister();
            }
        } else {
            let essential = check_hotkey_conflicts(o.hotkey).is_blocked;
            let registered = !essential
                && self
                    .hotkey_manager
                    .as_mut()
                    .is_some_and(|m| m.register(o.hotkey).is_ok());
            if !registered {
                if let Some(mgr) = self.hotkey_manager.as_mut() {
                    mgr.unregister();
                }
                self.store.set(o.with_hotkey_enabled(false));
                self.refresh_tray();
                options_changed = true;
                let notice =
                    HotkeyText::turned_off(o.hotkey, TargetOs::current(), essential, o.english_ui);
                tasks.push(self.show_notice(notice));
            }
        }

        // Sync converter global hotkeys (disable silently if already taken on startup).
        for (slot, enabled, spec) in [
            (
                HotkeySlot::OpenConverter,
                o.convert_hotkey_enabled,
                o.convert_hotkey,
            ),
            (
                HotkeySlot::QuickConvert,
                o.quick_convert_hotkey_enabled,
                o.quick_convert_hotkey,
            ),
        ] {
            if !enabled {
                if let Some(mgr) = self.hotkey_manager.as_mut() {
                    mgr.unregister_slot(slot);
                }
            } else {
                let ok = self
                    .hotkey_manager
                    .as_mut()
                    .is_some_and(|m| m.register_slot(slot, spec).is_ok());
                if !ok {
                    if let Some(mgr) = self.hotkey_manager.as_mut() {
                        mgr.unregister_slot(slot);
                    }
                    let mut next = (*self.store.current()).clone();
                    match slot {
                        HotkeySlot::OpenConverter => next.convert_hotkey_enabled = false,
                        HotkeySlot::QuickConvert => next.quick_convert_hotkey_enabled = false,
                        HotkeySlot::ToggleMode => {}
                    }
                    self.store.set(next);
                    self.refresh_tray();
                    options_changed = true;
                }
            }
        }

        if options_changed {
            tasks.push(self.dispatch_host_event(HostEvent::OptionsChanged));
        }

        (!tasks.is_empty()).then(|| Task::batch(tasks))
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

        let opts = self.converter_state.convert_options();
        match converter::convert_file_with_options(&open_path, &save_path, opts) {
            Ok(resolved) => {
                self.converter_state.detected_source = Some(resolved);
                self.converter_state.status = format!(
                    "{} ({} → {})",
                    t(en, "Đã lưu tệp chuyển mã", "Converted file saved"),
                    resolved.display_name(),
                    self.converter_state.target.display_name(),
                );
                Task::none()
            }
            Err(e) => self.show_notice(e.to_string()),
        }
    }

    fn handle_convert_batch_files(&mut self) -> Task<Message> {
        let en = self.store.current().english_ui;
        let Some(files) = rfd::FileDialog::new()
            .add_filter(
                t(en, "Tệp văn bản", "Text files"),
                &["txt", "csv", "tsv", "md", "log"],
            )
            .add_filter(t(en, "Mọi tệp", "All files"), &["*"])
            .pick_files()
        else {
            return Task::none();
        };
        if files.is_empty() {
            return Task::none();
        }
        let default_dir = files[0]
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        let Some(out_dir) = rfd::FileDialog::new()
            .set_directory(&default_dir)
            .pick_folder()
        else {
            return Task::none();
        };

        let opts = self.converter_state.convert_options();
        let mut ok_count = 0usize;
        let mut first_err: Option<String> = None;
        for src in &files {
            let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
            let ext = src.extension().and_then(|s| s.to_str());
            let name = match ext {
                Some(e) if !e.is_empty() => format!("{stem}-converted.{e}"),
                _ => format!("{stem}-converted"),
            };
            let dst = out_dir.join(name);
            match converter::convert_file_with_options(src, &dst, opts) {
                Ok(_) => ok_count += 1,
                Err(e) => {
                    if first_err.is_none() {
                        first_err = Some(format!(
                            "{}: {e}",
                            src.file_name().and_then(|s| s.to_str()).unwrap_or("file")
                        ));
                    }
                }
            }
        }
        let total = files.len();
        self.converter_state.status = if en {
            format!("Batch converted {ok_count}/{total} files.")
        } else {
            format!("Đã chuyển mã {ok_count}/{total} tệp.")
        };
        if let Some(err) = first_err {
            return self.show_notice(err);
        }
        Task::none()
    }

    #[must_use = "returned Task opens or focuses the dialog window and must be executed"]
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

    #[must_use = "returned Task opens or focuses the dialog window and must be executed"]
    fn show_dialog(&mut self, state: DialogState) -> Task<Message> {
        self.dialog_state = Some(state);
        self.open_or_focus(WindowKind::Dialog)
    }

    fn dismiss_dialog(&mut self) -> Task<Message> {
        self.dialog_state = None;
        self.close_kind(WindowKind::Dialog)
    }

    fn sync_dock_presence(&self) {
        set_dock_presence_on_main_thread(has_normal_window(self.windows.values()));
    }

    #[must_use = "returned Task opens or focuses the window and must be executed"]
    fn open_or_focus(&mut self, kind: WindowKind) -> Task<Message> {
        let mut ext_task = Task::none();
        if kind == WindowKind::Main {
            // Re-check competing IMEs, System theme, and notify extension when opening panel.
            self.competing_imes = detect_competing_imes();
            sync_theme_palette(self.cached_opts.theme_mode);
            if !self.notifying_panel_opened {
                self.notifying_panel_opened = true;
                ext_task = self.dispatch_host_event(HostEvent::PanelOpened);
                self.notifying_panel_opened = false;
            }
        }
        if let Some((&id, _)) = self.windows.iter().find(|(_, k)| **k == kind) {
            if is_normal_window(kind) {
                self.sync_dock_presence();
                activate_app_on_main_thread();
            }
            return Task::batch([
                ext_task,
                window::minimize(id, false),
                window::gain_focus(id),
            ]);
        }
        let size = match kind {
            WindowKind::Main => {
                let mut banners = 0usize;
                if self.permission != PermissionStatus::Granted {
                    banners += 1;
                }
                if self.elevation_required_app.is_some() {
                    banners += 1;
                }
                if self.secure_input_blocker.is_some() {
                    banners += 1;
                }
                if !self.competing_imes.is_empty() && !self.ime_conflict_dismissed {
                    banners += 1;
                }
                let extra = (banners.min(3) as f32) * 56.0;
                let win_admin_extra = if TargetOs::current() == TargetOs::Windows {
                    98.0
                } else {
                    0.0
                };
                Size::new(900.0, 625.0 + extra + win_admin_extra)
            }
            WindowKind::Converter => Size::new(630.0, 625.0),
            WindowKind::Shortcuts => Size::new(560.0, 490.0),
            WindowKind::ExcludedApps => Size::new(620.0, 500.0),
            WindowKind::Dialog => Size::new(480.0, 265.0),
            WindowKind::ModeHud => Size::new(172.0, 44.0),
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
        if is_normal_window(kind) {
            self.sync_dock_presence();
            activate_app_on_main_thread();
        }
        Task::batch([ext_task, task.map(Message::WindowOpened)])
    }

    fn close_kind(&mut self, kind: WindowKind) -> Task<Message> {
        if let Some((&id, _)) = self.windows.iter().find(|(_, k)| **k == kind) {
            self.windows.remove(&id);
            if is_normal_window(kind) {
                self.sync_dock_presence();
            }
            return window::close(id);
        }
        Task::none()
    }
}

fn reacquire_instance_lock_after_uac_cancel<T>(res: std::io::Result<Option<T>>) -> Option<T> {
    res.ok().flatten()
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

    #[test]
    fn dock_presence_requires_at_least_one_normal_window() {
        assert!(!has_normal_window(&[]));
        assert!(!has_normal_window(&[WindowKind::ModeHud]));

        for kind in [
            WindowKind::Main,
            WindowKind::Converter,
            WindowKind::Shortcuts,
            WindowKind::ExcludedApps,
            WindowKind::Dialog,
        ] {
            assert!(is_normal_window(kind));
            assert!(has_normal_window(&[kind]));
            assert!(has_normal_window(&[WindowKind::ModeHud, kind]));
        }

        assert!(!is_normal_window(WindowKind::ModeHud));
        assert!(has_normal_window(&[
            WindowKind::Main,
            WindowKind::Converter
        ]));
    }

    #[test]
    fn uac_cancel_refuses_hook_restart_when_another_instance_owns_lock() {
        assert_eq!(
            reacquire_instance_lock_after_uac_cancel(Ok(Some(42))),
            Some(42)
        );
        assert_eq!(
            reacquire_instance_lock_after_uac_cancel::<i32>(Ok(None)),
            None
        );
        assert_eq!(
            reacquire_instance_lock_after_uac_cancel::<i32>(Err(std::io::Error::other("busy"))),
            None
        );
    }
}

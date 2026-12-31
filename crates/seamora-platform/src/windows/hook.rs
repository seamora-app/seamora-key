use std::cell::RefCell;
use std::mem::size_of;
use std::ptr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, RwLock, mpsc};
use std::thread::{self, JoinHandle};

use seamora_core::converter::Charset;
use seamora_core::settings::{Options, PasswordDetectionMode, SettingsStore};
use seamora_core::viet::Edit;
use seamora_host_policy::password_guard::{
    NavigationTrigger, PasswordTargetTier, classify_windows_password_tier,
};
use seamora_input_os::hook_port::VoiceHookPort;
use seamora_input_os::windows::capture::{KeyStateTracker, native_key_event};
use seamora_input_os::windows::{
    has_es_password_style, is_classic_edit_class, is_password_capable_edit_class, window_class_name,
};
use seamora_input_os::{
    MarkedEventDisposition, VoiceResetSignal, classify_windows_extra_info,
    classify_windows_hook_event,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, GetLastError, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM,
    LRESULT, WPARAM,
};
use windows_sys::Win32::Globalization::{
    GetACP, GetLocaleInfoW, LOCALE_IDEFAULTANSICODEPAGE, LOCALE_RETURN_NUMBER,
    MB_ERR_INVALID_CHARS, MultiByteToWideChar,
};
use windows_sys::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TOKEN_MANDATORY_LABEL,
    TOKEN_QUERY, TokenIntegrityLevel,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Power::{
    RegisterSuspendResumeNotification, UnregisterSuspendResumeNotification,
};
use windows_sys::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
};
use windows_sys::Win32::System::SystemInformation::{GetTickCount, GetTickCount64};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThreadId, OpenProcess, OpenProcessToken,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, GetKeyboardLayout, GetLastInputInfo, HKL, INPUT,
    KEYEVENTF_KEYUP, LASTINPUTINFO, MapVirtualKeyW, SendInput, ToUnicodeEx, VK_BACK, VK_CAPITAL,
    VK_CONTROL, VK_ESCAPE, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_OEM_1, VK_OEM_2,
    VK_OEM_3, VK_OEM_5, VK_OEM_7, VK_OEM_COMMA, VK_OEM_MINUS, VK_OEM_PERIOD, VK_OEM_PLUS,
    VK_RCONTROL, VK_RETURN, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT, VK_TAB,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateWindowExW, DEVICE_NOTIFY_WINDOW_HANDLE, DefWindowProcW, DestroyWindow,
    DispatchMessageW, EVENT_SYSTEM_FOREGROUND, EnumChildWindows, GA_ROOT, GUITHREADINFO,
    GetAncestor, GetForegroundWindow, GetGUIThreadInfo, GetMessageW, GetWindowThreadProcessId,
    HHOOK, HWND_MESSAGE, IsWindowUnicode, KBDLLHOOKSTRUCT, KillTimer, LLKHF_LOWER_IL_INJECTED,
    LLMHF_INJECTED, LLMHF_LOWER_IL_INJECTED, MSLLHOOKSTRUCT, PeekMessageW, PostThreadMessageW,
    RegisterClassW, SetTimer, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL,
    WINEVENT_OUTOFCONTEXT, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEHWHEEL,
    WM_MOUSEWHEEL, WM_POWERBROADCAST, WM_QUIT, WM_RBUTTONDOWN, WM_SYSKEYDOWN, WM_SYSKEYUP,
    WM_TIMER, WM_WTSSESSION_CHANGE, WM_XBUTTONDOWN, WNDCLASSW,
};
use windows_sys::core::BOOL;

use crate::hook::processor::{
    HookAction, HookProcessor, KeyInput, LogicalKey, NfdBackspaceMode, PunctKey, TrailingAction,
};
use crate::logger::log_hook;
use crate::time::current_local_datetime;
use crate::traits::{DeliveryMode, HookEvent, HookEventSink};
use crate::voice::{
    HookHealthState, apply_voice_decision, is_own_family_exe, modifier_state_from_logical_keys,
};
use crate::windows::clipboard::{
    abort_staged_clipboard_now, stage_clipboard_for_paste_with_ansi, warm_clipboard_worker,
};
use crate::windows::input::{
    build_clipboard_paste_inputs_with_options, build_edit_inputs_with_ansi_map, make_key_input,
};
use crate::windows::password_monitor::PasswordMonitor;

const WATCHDOG_TIMER_ID: usize = 1;
const WATCHDOG_INTERVAL_MS: u32 = 2_000;
const REHOOK_MIN_GAP_MS: u32 = 30_000;
const LLKHF_INJECTED: u32 = 0x10;
const LANG_ENGLISH: u16 = 0x0009;
const LANG_VIETNAMESE: u16 = 0x002A;
const US_DEVICE_ID: u16 = 0x0409;
pub const SECURITY_MANDATORY_HIGH_RID: i32 = 0x3000;

/// Outcome of querying a Windows target process's Mandatory Integrity Level (UIPI).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessIntegrity {
    Level(i32),
    /// `OpenProcess` or `OpenProcessToken` returned `ERROR_ACCESS_DENIED` (normal when a
    /// Medium-IL process inspects an elevated High-IL Administrator process on Windows).
    AccessDenied,
    Unknown,
}

/// Classify whether UIPI permits injecting input into `target` and whether an Admin-elevation
/// banner should be shown to the user.
/// Returns `(allowed_by_integrity, elevation_blocked)`.
pub fn classify_windows_target_elevation(
    own_integrity: i32,
    target: ProcessIntegrity,
) -> (bool, bool) {
    let own_elevated = own_integrity >= SECURITY_MANDATORY_HIGH_RID;
    match target {
        ProcessIntegrity::Level(il) => {
            let allowed = il >= 0 && il <= own_integrity;
            let elevation_blocked = !own_elevated && il > own_integrity;
            (allowed, elevation_blocked)
        }
        ProcessIntegrity::AccessDenied => (false, !own_elevated),
        ProcessIntegrity::Unknown => (false, false),
    }
}

/// Returns `true` when the Windows keyboard layout `HKL` is a standard Latin/English layout
/// compatible with CakCak (US, US-International, US-Apple Boot Camp, UK, AU, CA, Dvorak,
/// Colemak), while bypassing East-Asian / third-party IMEs (`0xE000..=0xEFFF`), Windows built-in
/// Vietnamese keyboard/IME (`LANG_VIETNAMESE`), and non-Latin layouts.
pub fn is_supported_windows_hkl(hkl: isize) -> bool {
    let raw = (hkl as usize) & 0xFFFF_FFFF;
    if raw == 0 {
        return false;
    }
    let lang_id = (raw & 0xFFFF) as u16;
    let device_id = ((raw >> 16) & 0xFFFF) as u16;
    if (device_id & 0xF000) == 0xE000 {
        return false;
    }
    let primary_lang = lang_id & 0x03FF;
    if primary_lang == LANG_VIETNAMESE {
        return false;
    }
    primary_lang == LANG_ENGLISH || device_id == US_DEVICE_ID
}

// WTS session change reasons (WinUser.h)
const WTS_CONSOLE_CONNECT: usize = 0x1;
const WTS_REMOTE_CONNECT: usize = 0x3;
const WTS_SESSION_LOGON: usize = 0x5;
const WTS_SESSION_UNLOCK: usize = 0x8;
// Power broadcast resume reasons
const PBT_APMRESUMESUSPEND: usize = 0x0007;
const PBT_APMRESUMEAUTOMATIC: usize = 0x0012;

const TRACKED_MOD_VKS: &[(u16, LogicalKey)] = &[
    (VK_LSHIFT, LogicalKey::LShift),
    (VK_RSHIFT, LogicalKey::RShift),
    (VK_LCONTROL, LogicalKey::LCtrl),
    (VK_RCONTROL, LogicalKey::RCtrl),
    (VK_LMENU, LogicalKey::LAlt),
    (VK_RMENU, LogicalKey::RAlt),
    (VK_LWIN, LogicalKey::LMeta),
    (VK_RWIN, LogicalKey::RMeta),
];

/// Transient Windows taskbar / system tray / Alt-Tab chrome window classes that briefly receive
/// OS focus when the user interacts with the tray icon or task switcher. Ignoring them for
/// `last_external_app_id` and Smart Switch matches macOS, where clicking the menu bar never
/// changes the frontmost application.
pub fn is_shell_chrome_class(cls: &str) -> bool {
    matches!(
        cls,
        "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "NotifyIconOverflowWindow"
            | "TaskListThumbnailWnd"
            | "MultitaskingViewFrame"
            | "XamlExplorerHostIslandWindow"
            | "ForegroundStaging"
    )
}

/// Windows executables that should use `Direct` delivery (no `U+202F` GuardChar) by default
/// to avoid garbled glyph artifacts in terminals, CAD, and remote desktop clients (P0.2).
const WINDOWS_DIRECT_EXES: &[&str] = &[
    "windowsterminal.exe",
    "wt.exe",
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "conhost.exe",
    "alacritty.exe",
    "wezterm-gui.exe",
    "mintty.exe",
    "putty.exe",
    "acad.exe",
    "revit.exe",
    "mstsc.exe",
];

/// Legacy Windows tax/accounting applications that reliably accept Vietnamese Unicode via
/// clipboard paste (`DeliveryMode::Clipboard`) rather than direct `SendInput` (P0.2).
const WINDOWS_CLIPBOARD_EXES: &[&str] = &["htkk.exe", "itaxviewer.exe"];

/// Resolve built-in default Windows delivery mode for a target executable and window class.
pub fn default_windows_delivery_mode(exe_name: Option<&str>, window_class: &str) -> DeliveryMode {
    if let Some(exe) = exe_name {
        let lower = exe.to_ascii_lowercase();
        if WINDOWS_CLIPBOARD_EXES.contains(&lower.as_str()) {
            return DeliveryMode::Clipboard;
        }
        if WINDOWS_DIRECT_EXES.contains(&lower.as_str()) {
            return DeliveryMode::Direct;
        }
    }
    if is_classic_edit_class(window_class) {
        DeliveryMode::Direct
    } else {
        DeliveryMode::GuardChar
    }
}

/// Returns `true` when `encoding` emits raw 8-bit legacy bytes encoded as `U+0000..=U+00FF`
/// (TCVN3, VNI Windows, VISCII, CP1258) rather than Unicode or pure 7-bit ASCII (VIQR).
pub fn is_raw_legacy_byte_charset(encoding: Charset) -> bool {
    matches!(
        encoding,
        Charset::Tcvn3 | Charset::VniWindows | Charset::Viscii | Charset::Cp1258
    )
}

/// Extract the Win32 keyboard-layout language ID whose ANSI code page `TranslateMessage` uses
/// when converting `KEYEVENTF_UNICODE` (`VK_PACKET`) characters for an ANSI (`!IsWindowUnicode`)
/// window.
pub fn ansi_language_of_hkl(hkl: isize) -> u16 {
    let raw = (hkl as usize) & 0xFFFF_FFFF;
    let low = (raw & 0xFFFF) as u16;
    let high = ((raw >> 16) & 0xFFFF) as u16;
    if high == 0 || (high & 0xF000) == 0xE000 || (high & 0xF000) == 0xF000 {
        low
    } else {
        high
    }
}

/// Build a reverse lookup table mapping each raw byte `0x80..=0xFF` to the single UTF-16 code unit
/// that Windows `cp` decodes that byte into. Sending the mapped UTF-16 unit via `KEYEVENTF_UNICODE`
/// makes Windows convert it back to the exact raw byte when delivering `WM_CHAR` to an ANSI window.
pub fn build_ansi_reverse_map_for_cp(cp: u32) -> [u16; 256] {
    let mut map = [0u16; 256];
    if cp == 0 {
        return map;
    }
    for b in 0x80u8..=0xFFu8 {
        let mut out = [0u16; 4];
        let n = unsafe {
            MultiByteToWideChar(
                cp,
                MB_ERR_INVALID_CHARS,
                &b as *const u8,
                1,
                out.as_mut_ptr(),
                out.len() as i32,
            )
        };
        if n == 1 {
            map[b as usize] = out[0];
        }
    }
    map
}

fn build_ansi_reverse_map_for_hkl(hkl: isize) -> [u16; 256] {
    let lang = ansi_language_of_hkl(hkl);
    let mut cp: u32 = 0;
    if lang != 0 {
        let ok = unsafe {
            GetLocaleInfoW(
                u32::from(lang),
                LOCALE_IDEFAULTANSICODEPAGE | LOCALE_RETURN_NUMBER,
                (&mut cp as *mut u32).cast::<u16>(),
                (size_of::<u32>() / size_of::<u16>()) as i32,
            )
        };
        if ok == 0 {
            cp = 0;
        }
    }
    if cp == 0 {
        cp = unsafe { GetACP() };
    }
    build_ansi_reverse_map_for_cp(cp)
}

/// Resolve effective Windows delivery mode honoring `app_profiles.ini`, `AlwaysUseClipboard`,
/// and built-in executable/control defaults (P0.2).
pub fn resolve_windows_delivery_mode(
    exe_name: Option<&str>,
    window_class: &str,
    opts: &Options,
) -> DeliveryMode {
    resolve_windows_delivery_mode_for_target(exe_name, window_class, true, opts)
}

/// Resolve effective Windows delivery mode taking target window Unicode capability (`IsWindowUnicode`)
/// and active output charset into account.
///
/// Never defaults to `DeliveryMode::GuardChar` (`U+202F`) for ANSI (`!is_unicode_window`) apps
/// such as Visual FoxPro or when typing legacy non-Unicode charsets (TCVN3, VNI Windows, CP1258,
/// VISCII), where `U+202F` cannot be represented natively and corrupts backspace counts or glyphs.
pub fn resolve_windows_delivery_mode_for_target(
    exe_name: Option<&str>,
    window_class: &str,
    is_unicode_window: bool,
    opts: &Options,
) -> DeliveryMode {
    if let Some(exe) = exe_name
        && let Some(ov) = opts.app_profiles.get(exe)
    {
        return DeliveryMode::from_override(ov);
    }
    if opts.always_use_clipboard {
        return DeliveryMode::Clipboard;
    }
    let effective_encoding = opts.effective_encoding_for_app(exe_name);
    let default = default_windows_delivery_mode(exe_name, window_class);
    if default == DeliveryMode::GuardChar
        && (!is_unicode_window || !effective_encoding.is_unicode())
    {
        DeliveryMode::Direct
    } else {
        default
    }
}

struct WinHookState {
    settings: Arc<SettingsStore>,
    sink: HookEventSink,
    voice: Option<Arc<dyn VoiceHookPort>>,
    voice_health: HookHealthState,
    voice_tracker: KeyStateTracker,
    processor: HookProcessor,
    voice_reset: Arc<VoiceResetSignal>,
    last_external_app_id: Arc<RwLock<Option<String>>>,
    keyboard_hook: HHOOK,
    mouse_hook: HHOOK,
    win_event_hook: HWINEVENTHOOK,
    own_pid: u32,
    own_exe_name: Option<String>,
    own_integrity: i32,
    back_scan: u16,
    lshift_scan: u16,
    rshift_scan: u16,
    foreground: HWND,
    root_hwnd: HWND,
    focus: HWND,
    layout: isize,
    target_pid: u32,
    target_app_id: Option<String>,
    target_is_own: bool,
    target_excluded: bool,
    elevation_blocked_app: Option<String>,
    last_opts_gen_for_target: u64,
    base_allowed: bool,
    focus_is_password_capable_class: bool,
    password_monitor: PasswordMonitor,
    target_is_unicode: bool,
    ansi_map_hkl: Option<isize>,
    ansi_map: [u16; 256],
    effective_encoding: Charset,
    nfd_backspace_mode: NfdBackspaceMode,
    delivery_mode: DeliveryMode,
    synthesized_shift_release: bool,
    last_key_tick: u32,
    last_mouse_tick: u32,
    last_rehook_tick: u32,
    resync_requested: bool,
}

thread_local! {
    static HOOK_STATE: RefCell<Option<Box<WinHookState>>> = const { RefCell::new(None) };
}

/// Windows global low-level keyboard & mouse hook (`WH_KEYBOARD_LL` + `WH_MOUSE_LL`).
pub struct WindowsInputHook {
    thread_id: Arc<AtomicU32>,
    last_external_app_id: Arc<RwLock<Option<String>>>,
    voice_reset: Arc<VoiceResetSignal>,
    worker: Option<JoinHandle<()>>,
}

impl WindowsInputHook {
    pub fn start(
        settings: Arc<SettingsStore>,
        sink: HookEventSink,
        voice: Option<Arc<dyn VoiceHookPort>>,
    ) -> Result<Self, String> {
        let thread_id = Arc::new(AtomicU32::new(0));
        let last_external_app_id = Arc::new(RwLock::new(None));
        let voice_reset = Arc::new(VoiceResetSignal::new());
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();

        let own_integrity = process_integrity_handle(unsafe { GetCurrentProcess() });
        if own_integrity < 0 {
            return Err("Cannot determine process integrity.".to_string());
        }

        // Pre-warm the off-hook Windows clipboard owner thread outside `LowLevelKeyboardProc`.
        warm_clipboard_worker();

        let tid_bg = Arc::clone(&thread_id);
        let app_id_bg = Arc::clone(&last_external_app_id);
        let voice_reset_bg = Arc::clone(&voice_reset);
        let worker = thread::Builder::new()
            .name("seamora-key input hook".to_string())
            .spawn(move || {
                run_win_hook_thread(
                    tid_bg,
                    settings,
                    sink,
                    voice,
                    app_id_bg,
                    voice_reset_bg,
                    ready_tx,
                );
            })
            .map_err(|e| format!("Failed to spawn hook thread: {e}"))?;

        match ready_rx.recv_timeout(std::time::Duration::from_secs(5)) {
            Ok(Ok(())) => Ok(Self {
                thread_id,
                last_external_app_id,
                voice_reset,
                worker: Some(worker),
            }),
            Ok(Err(e)) => {
                let _ = worker.join();
                Err(e)
            }
            Err(_) => Err("Keyboard hook startup timed out.".to_string()),
        }
    }

    pub fn last_external_app_id(&self) -> Option<String> {
        self.last_external_app_id.read().unwrap().clone()
    }

    /// Shared pre-paste / voice word-reset signal observed by the keyboard hook before real keys.
    pub fn voice_reset_signal(&self) -> Arc<VoiceResetSignal> {
        Arc::clone(&self.voice_reset)
    }

    /// Arm an explicit pre-paste word reset so CakCak calls `reset_word()` before the next real
    /// keystroke, even when voice paste does not traverse the keyboard hook.
    pub fn request_voice_word_reset(&self) {
        self.voice_reset.request_reset();
    }
}

impl Drop for WindowsInputHook {
    fn drop(&mut self) {
        let tid = self.thread_id.load(Ordering::Acquire);
        if tid != 0 {
            unsafe {
                PostThreadMessageW(tid, WM_QUIT, 0, 0);
            }
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

fn run_win_hook_thread(
    tid_slot: Arc<AtomicU32>,
    settings: Arc<SettingsStore>,
    sink: HookEventSink,
    voice: Option<Arc<dyn VoiceHookPort>>,
    last_external_app_id: Arc<RwLock<Option<String>>>,
    voice_reset: Arc<VoiceResetSignal>,
    ready_tx: mpsc::Sender<Result<(), String>>,
) {
    unsafe {
        let tid = GetCurrentThreadId();
        tid_slot.store(tid, Ordering::Release);
        let mut msg = std::mem::zeroed();
        PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, 0);

        let own_integrity = process_integrity_handle(GetCurrentProcess());
        if own_integrity < 0 {
            if let Some(port) = voice.as_deref() {
                HookHealthState::new().report(port, false);
            }
            let _ = ready_tx.send(Err("Cannot determine process integrity.".to_string()));
            return;
        }

        let own_pid = std::process::id();
        let own_exe_name = process_exe_name_pid(own_pid);
        let back_scan = MapVirtualKeyW(VK_BACK as u32, 0) as u16;
        let lshift_scan = MapVirtualKeyW(VK_LSHIFT as u32, 0) as u16;
        let rshift_scan = MapVirtualKeyW(VK_RSHIFT as u32, 0) as u16;
        let now = GetTickCount();
        let password_monitor = PasswordMonitor::new(Arc::clone(&sink));
        let mut state = Box::new(WinHookState {
            settings,
            sink,
            voice,
            voice_health: HookHealthState::new(),
            voice_tracker: KeyStateTracker::new(),
            processor: HookProcessor::new(),
            voice_reset,
            last_external_app_id,
            keyboard_hook: ptr::null_mut(),
            mouse_hook: ptr::null_mut(),
            win_event_hook: ptr::null_mut(),
            own_pid,
            own_exe_name,
            own_integrity,
            back_scan,
            lshift_scan,
            rshift_scan,
            foreground: ptr::null_mut(),
            root_hwnd: ptr::null_mut(),
            focus: ptr::null_mut(),
            layout: 0,
            target_pid: 0,
            target_app_id: None,
            target_is_own: false,
            target_excluded: false,
            elevation_blocked_app: None,
            last_opts_gen_for_target: 0,
            base_allowed: false,
            focus_is_password_capable_class: false,
            password_monitor,
            target_is_unicode: true,
            ansi_map_hkl: None,
            ansi_map: [0; 256],
            effective_encoding: Charset::UnicodeNfc,
            nfd_backspace_mode: NfdBackspaceMode::GraphemeCluster,
            delivery_mode: DeliveryMode::Direct,
            synthesized_shift_release: false,
            last_key_tick: now,
            last_mouse_tick: now,
            last_rehook_tick: now.wrapping_sub(REHOOK_MIN_GAP_MS),
            resync_requested: false,
        });

        let active_mods = query_live_modifiers();
        state.processor.resync_modifiers(&active_mods);
        if state.voice.is_some() {
            state
                .voice_tracker
                .resync_modifiers(modifier_state_from_logical_keys(&active_mods));
        }

        if let Err(e) = install_hooks(&mut state, true) {
            if let Some(port) = state.voice.as_deref() {
                state.voice_health.report(port, false);
            }
            let _ = ready_tx.send(Err(e));
            return;
        }
        if let Some(port) = state.voice.as_deref() {
            state.voice_health.report(port, true);
        }

        // Subscribe to foreground window switches so Smart Switch, Excluded Apps, and tray status
        // update immediately without waiting for the next keypress (matching macOS behavior).
        state.win_event_hook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            ptr::null_mut(),
            Some(on_win_event),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        let _ = validate_target(&mut state);

        // Hidden message-only window for watchdog timer, WTS session notifications, and power resume.
        // `HWND_MESSAGE` windows do not receive broadcast `WM_POWERBROADCAST`, so register
        // explicitly with `RegisterSuspendResumeNotification` (covers both S3 and Modern Standby).
        let msg_hwnd = create_message_window();
        let mut power_notify = 0isize;
        if !msg_hwnd.is_null() {
            WTSRegisterSessionNotification(msg_hwnd, NOTIFY_FOR_THIS_SESSION);
            power_notify =
                RegisterSuspendResumeNotification(msg_hwnd as HANDLE, DEVICE_NOTIFY_WINDOW_HANDLE);
            SetTimer(msg_hwnd, WATCHDOG_TIMER_ID, WATCHDOG_INTERVAL_MS, None);
        }

        HOOK_STATE.with(|slot| {
            *slot.borrow_mut() = Some(state);
        });

        log_hook("Windows WH_KEYBOARD_LL hook started.");
        let _ = ready_tx.send(Ok(()));

        while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            DispatchMessageW(&msg);
        }

        if !msg_hwnd.is_null() {
            KillTimer(msg_hwnd, WATCHDOG_TIMER_ID);
            if power_notify != 0 {
                UnregisterSuspendResumeNotification(power_notify);
            }
            WTSUnRegisterSessionNotification(msg_hwnd);
            DestroyWindow(msg_hwnd);
        }

        let exiting = HOOK_STATE.with(|slot| slot.borrow_mut().take());
        if let Some(st) = exiting {
            if !st.win_event_hook.is_null() {
                UnhookWinEvent(st.win_event_hook);
            }
            if !st.mouse_hook.is_null() {
                UnhookWindowsHookEx(st.mouse_hook);
            }
            if !st.keyboard_hook.is_null() {
                UnhookWindowsHookEx(st.keyboard_hook);
            }
            if let Some(port) = st.voice.as_deref() {
                st.voice_health.report(port, false);
            }
        }
        log_hook("Windows WH_KEYBOARD_LL hook stopped.");
    }
}

unsafe fn create_message_window() -> HWND {
    let class_name: Vec<u16> = "SeamoraKeyHookMsgWnd\0".encode_utf16().collect();
    let hinst = unsafe { GetModuleHandleW(ptr::null()) };
    let wc = WNDCLASSW {
        style: 0,
        lpfnWndProc: Some(msg_wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: ptr::null_mut(),
        hCursor: ptr::null_mut(),
        hbrBackground: ptr::null_mut(),
        lpszMenuName: ptr::null(),
        lpszClassName: class_name.as_ptr(),
    };
    unsafe {
        RegisterClassW(&wc);
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            class_name.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            ptr::null_mut(),
            hinst,
            ptr::null(),
        )
    }
}

unsafe extern "system" fn msg_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_WTSSESSION_CHANGE => {
            if matches!(
                wparam,
                WTS_SESSION_UNLOCK | WTS_SESSION_LOGON | WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT
            ) {
                HOOK_STATE.with(|slot| {
                    if let Some(st) = slot.borrow_mut().as_mut() {
                        st.resync_requested = true;
                    }
                });
            }
            0
        }
        WM_POWERBROADCAST => {
            if matches!(wparam, PBT_APMRESUMESUSPEND | PBT_APMRESUMEAUTOMATIC) {
                HOOK_STATE.with(|slot| {
                    if let Some(st) = slot.borrow_mut().as_mut() {
                        st.resync_requested = true;
                    }
                });
            }
            1
        }
        WM_TIMER if wparam == WATCHDOG_TIMER_ID => {
            HOOK_STATE.with(|slot| {
                if let Some(st) = slot.borrow_mut().as_mut() {
                    check_hooks_watchdog(st);
                }
            });
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

unsafe fn install_hooks(st: &mut WinHookState, startup: bool) -> Result<(), String> {
    let module = unsafe { GetModuleHandleW(ptr::null()) };
    let new_kb = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_keyboard), module, 0) };
    if new_kb.is_null() {
        let err = unsafe { GetLastError() };
        let msg = format!("SetWindowsHookExW(WH_KEYBOARD_LL) failed, error {err}");
        if startup {
            return Err(msg);
        }
        log_hook(&msg);
        return Err(msg);
    }
    let new_mouse = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), module, 0) };
    if new_mouse.is_null() {
        let err = unsafe { GetLastError() };
        unsafe { UnhookWindowsHookEx(new_kb) };
        let msg = format!("SetWindowsHookExW(WH_MOUSE_LL) failed, error {err}");
        if startup {
            return Err(msg);
        }
        log_hook(&msg);
        return Err(msg);
    }
    let old_kb = st.keyboard_hook;
    let old_mouse = st.mouse_hook;
    st.keyboard_hook = new_kb;
    st.mouse_hook = new_mouse;
    if !old_kb.is_null() {
        unsafe { UnhookWindowsHookEx(old_kb) };
    }
    if !old_mouse.is_null() {
        unsafe { UnhookWindowsHookEx(old_mouse) };
    }
    let now = unsafe { GetTickCount() };
    st.last_key_tick = now;
    st.last_mouse_tick = now;
    Ok(())
}

fn check_hooks_watchdog(st: &mut WinHookState) {
    if st.settings.generation() != st.last_opts_gen_for_target {
        let _ = validate_target(st);
    }
    let now = unsafe { GetTickCount() };
    let mut reason: Option<String> = None;
    let session = st.resync_requested;
    if session {
        st.resync_requested = false;
        reason = Some("session unlock or resume from sleep".to_string());
    } else if now.wrapping_sub(st.last_rehook_tick) >= REHOOK_MIN_GAP_MS {
        let mut info = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if unsafe { GetLastInputInfo(&mut info) } != 0 {
            let since_key = info.dwTime.wrapping_sub(st.last_key_tick) as i32;
            let since_mouse = info.dwTime.wrapping_sub(st.last_mouse_tick) as i32;
            if since_key > 1500 && since_mouse > 500 {
                reason = Some(format!(
                    "input seen by Windows but not by the keyboard hook ({since_key} ms)"
                ));
            }
        }
    }
    let Some(reason) = reason else {
        return;
    };
    st.last_rehook_tick = now;
    if let Some(port) = st.voice.as_deref() {
        st.voice_health.report(port, false);
    }
    if session {
        let active = query_live_modifiers();
        st.processor.resync_modifiers(&active);
        st.password_monitor.on_session_resume();
        invalidate_target_cache(st);
        if st.voice.is_some() {
            st.voice_tracker
                .resync_modifiers(modifier_state_from_logical_keys(&active));
        }
        st.synthesized_shift_release = false;
    } else if st.voice.is_some() {
        let active = query_live_modifiers();
        st.voice_tracker
            .resync_modifiers(modifier_state_from_logical_keys(&active));
    }
    // SAFETY: Running on the hook message-loop thread with a valid `WinHookState`.
    let ok = unsafe { install_hooks(st, false).is_ok() };
    if ok && let Some(port) = st.voice.as_deref() {
        st.voice_health.report(port, true);
    }
    if session {
        // Re-classify the foreground window immediately after unlock/resume so UIA password
        // probing restarts proactively even when the user unlocks back into the same browser HWND.
        let _ = validate_target(st);
    }
    log_hook(format!(
        "Hook re-installed ({}): {reason}",
        if ok { "ok" } else { "failed" }
    ));
}

fn invalidate_target_cache(st: &mut WinHookState) {
    st.foreground = ptr::null_mut();
    st.root_hwnd = ptr::null_mut();
    st.focus = ptr::null_mut();
    st.target_pid = 0;
}

fn query_live_modifiers() -> Vec<LogicalKey> {
    let mut mods = Vec::new();
    for &(vk, logical) in TRACKED_MOD_VKS {
        if unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 } {
            mods.push(logical);
        }
    }
    mods
}

fn drop_stale_keys(st: &mut WinHookState, except_vk: u16) {
    for &(vk, logical) in TRACKED_MOD_VKS {
        if vk != except_vk
            && st.processor.is_mod_down(logical)
            && unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) == 0 }
            && st.processor.drop_stale_modifier(logical)
        {
            log_hook(format!("Dropped stale key state, vk={vk}"));
        }
    }
}

unsafe extern "system" fn on_win_event(
    _hook: HWINEVENTHOOK,
    event: u32,
    _hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _id_event_thread: u32,
    _time: u32,
) {
    if event != EVENT_SYSTEM_FOREGROUND {
        return;
    }
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        HOOK_STATE.with(|slot| {
            // Re-entrant callbacks triggered while HOOK_STATE is borrowed must skip cleanly.
            if let Ok(mut guard) = slot.try_borrow_mut()
                && let Some(st) = guard.as_mut()
            {
                let _ = validate_target(st);
            }
        });
    }));
}

unsafe extern "system" fn on_mouse(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let mut next_hook: HHOOK = ptr::null_mut();
    if code >= 0 {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            HOOK_STATE.with(|slot| {
                if let Ok(mut guard) = slot.try_borrow_mut()
                    && let Some(st) = guard.as_mut()
                {
                    next_hook = st.mouse_hook;
                    st.last_mouse_tick = unsafe { GetTickCount() };
                    let m = wparam as u32;
                    if matches!(
                        m,
                        WM_LBUTTONDOWN
                            | WM_RBUTTONDOWN
                            | WM_MBUTTONDOWN
                            | WM_XBUTTONDOWN
                            | WM_MOUSEWHEEL
                            | WM_MOUSEHWHEEL
                    ) {
                        st.processor.on_mouse_event();
                        if lparam != 0 {
                            // SAFETY: When `code >= 0` in `WH_MOUSE_LL`, Windows guarantees
                            // `lparam` points to a valid `MSLLHOOKSTRUCT` for this callback.
                            let ms = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
                            if (ms.flags & (LLMHF_INJECTED | LLMHF_LOWER_IL_INJECTED)) == 0 {
                                if matches!(m, WM_LBUTTONDOWN | WM_RBUTTONDOWN) {
                                    let now_ms = unsafe { GetTickCount64() };
                                    st.password_monitor
                                        .on_navigation(now_ms, NavigationTrigger::Click);
                                }
                                if let Some(port) = st.voice.as_deref() {
                                    port.on_pointer();
                                }
                            }
                        }
                    }
                }
            });
        }));
    }
    unsafe { CallNextHookEx(next_hook, code, wparam, lparam) }
}

unsafe extern "system" fn on_keyboard(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let mut next_hook: HHOOK = ptr::null_mut();
    let mut swallow = false;
    if code >= 0 && lparam != 0 {
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            HOOK_STATE.with(|slot| {
                // SendInput from inside handle_win_key re-enters on_keyboard on this thread;
                // pass the injected event on with null hhk rather than panicking on borrow_mut.
                if let Ok(mut guard) = slot.try_borrow_mut()
                    && let Some(st) = guard.as_mut()
                {
                    next_hook = st.keyboard_hook;
                    st.last_key_tick = unsafe { GetTickCount() };
                    let kb = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
                    swallow = handle_win_key(st, wparam as u32, kb);
                }
            });
        }));
        if res.is_err() {
            log_hook("Recovered from panic inside Windows WH_KEYBOARD_LL callback.");
            swallow = false;
        }
    }
    if swallow {
        1
    } else {
        unsafe { CallNextHookEx(next_hook, code, wparam, lparam) }
    }
}

fn map_win_vk(vk: u32) -> LogicalKey {
    match vk as u16 {
        65..=90 => LogicalKey::Letter(vk as u8),
        48..=57 => LogicalKey::Digit(vk as u8),
        96..=105 => LogicalKey::Digit(b'0' + (vk as u8 - 96)),
        0xDB => LogicalKey::LeftBracket,
        0xDD => LogicalKey::RightBracket,
        VK_OEM_PERIOD => LogicalKey::Punctuation(PunctKey::Period),
        VK_OEM_COMMA => LogicalKey::Punctuation(PunctKey::Comma),
        VK_OEM_1 => LogicalKey::Punctuation(PunctKey::Semicolon),
        VK_OEM_2 => LogicalKey::Punctuation(PunctKey::Slash),
        VK_OEM_7 => LogicalKey::Punctuation(PunctKey::Quote),
        VK_OEM_MINUS => LogicalKey::Punctuation(PunctKey::Minus),
        VK_OEM_PLUS => LogicalKey::Punctuation(PunctKey::Equal),
        VK_OEM_5 => LogicalKey::Punctuation(PunctKey::Backslash),
        VK_OEM_3 => LogicalKey::Punctuation(PunctKey::Grave),
        32 => LogicalKey::Space,
        VK_RETURN => LogicalKey::Enter,
        VK_TAB => LogicalKey::Tab,
        VK_ESCAPE => LogicalKey::Escape,
        VK_BACK => LogicalKey::Backspace,
        VK_LSHIFT | VK_SHIFT => LogicalKey::LShift,
        VK_RSHIFT => LogicalKey::RShift,
        VK_LCONTROL | VK_CONTROL => LogicalKey::LCtrl,
        VK_RCONTROL => LogicalKey::RCtrl,
        VK_LMENU | VK_MENU => LogicalKey::LAlt,
        VK_RMENU => LogicalKey::RAlt,
        VK_LWIN => LogicalKey::LMeta,
        VK_RWIN => LogicalKey::RMeta,
        VK_CAPITAL => LogicalKey::CapsLock,
        _ => LogicalKey::Other(vk),
    }
}

fn is_live_shift_down(st: &WinHookState) -> bool {
    if st.processor.is_mod_down(LogicalKey::LShift) || st.processor.is_mod_down(LogicalKey::RShift)
    {
        return true;
    }
    !st.synthesized_shift_release
        && unsafe {
            (GetAsyncKeyState(VK_LSHIFT as i32) as u16 & 0x8000) != 0
                || (GetAsyncKeyState(VK_RSHIFT as i32) as u16 & 0x8000) != 0
                || (GetAsyncKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0
        }
}

/// Returns `true` only when the physical layout device ID is standard US QWERTY (`0x0409`).
/// Alternate physical layouts paired with US English language ID (e.g. US-Dvorak, US-Colemak,
/// US-International) have a different high word (`device_id`) and therefore still resolve their
/// real layout characters via `ToUnicodeEx`.
fn is_us_qwerty_hkl(hkl: isize) -> bool {
    let raw = (hkl as usize) & 0xFFFF_FFFF;
    let device_id = ((raw >> 16) & 0xFFFF) as u16;
    device_id == US_DEVICE_ID
}

/// Resolve the active Windows layout's exact printable character for non-US-QWERTY layouts
/// (e.g., UK Shift+2 -> `"`, UK `VK_OEM_8`/`VK_OEM_102`, US-Dvorak brackets/punctuation) without
/// altering kernel dead-key state (`0x04`).
fn resolve_windows_non_us_printable(
    vk: u32,
    scan_code: u32,
    shift_down: bool,
    caps_lock_on: bool,
    hkl: isize,
) -> Option<LogicalKey> {
    if hkl == 0 || is_us_qwerty_hkl(hkl) {
        return None;
    }
    let mut kb_state = [0u8; 256];
    if shift_down {
        kb_state[VK_SHIFT as usize] = 0x80;
    }
    if caps_lock_on {
        kb_state[VK_CAPITAL as usize] = 0x01;
    }
    let mut buf = [0u16; 4];
    // Flag 0x04 (Win10 1607+): do not change keyboard dead-key state.
    let n = unsafe {
        ToUnicodeEx(
            vk,
            scan_code,
            kb_state.as_ptr(),
            buf.as_mut_ptr(),
            buf.len() as i32,
            0x04,
            hkl as HKL,
        )
    };
    if n != 1 {
        return None;
    }
    let ch = char::from_u32(u32::from(buf[0]))?;
    if ch.is_control() || ch.is_whitespace() {
        return None;
    }
    if ch.is_ascii_alphabetic() {
        return Some(LogicalKey::Letter(ch.to_ascii_uppercase() as u8));
    }
    if ch.is_ascii_digit() && !shift_down {
        return Some(LogicalKey::Digit(ch as u8));
    }
    match ch {
        '[' | '{' => Some(LogicalKey::LeftBracket),
        ']' | '}' => Some(LogicalKey::RightBracket),
        _ => Some(LogicalKey::PunctChar(ch)),
    }
}

fn handle_win_key(st: &mut WinHookState, msg: u32, kb: &KBDLLHOOKSTRUCT) -> bool {
    let press = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
    let release = msg == WM_KEYUP || msg == WM_SYSKEYUP;
    if !press && !release {
        return false;
    }
    // Consume any pending WTS unlock or power-resume resync immediately on the first physical key
    // instead of waiting up to 2 seconds for the watchdog timer.
    if st.resync_requested && (kb.flags & (LLKHF_INJECTED | LLKHF_LOWER_IL_INJECTED)) == 0 {
        check_hooks_watchdog(st);
    }
    match classify_windows_hook_event((kb.flags & LLKHF_INJECTED) != 0, kb.dwExtraInfo, press) {
        MarkedEventDisposition::PassThroughKeepWord => return false,
        MarkedEventDisposition::PassThroughResetWord => {
            if classify_windows_extra_info(kb.dwExtraInfo).is_voice() {
                st.processor.on_voice_event();
            } else {
                st.processor.reset_word();
            }
            return false;
        }
        MarkedEventDisposition::ProcessRealKey => {}
    }

    if let Some(port) = st.voice.as_deref()
        && (kb.flags & (LLKHF_INJECTED | LLKHF_LOWER_IL_INJECTED)) == 0
    {
        let raw = native_key_event(
            &mut st.voice_tracker,
            kb.vkCode,
            kb.scanCode,
            kb.flags,
            press,
            kb.dwExtraInfo,
        );
        if apply_voice_decision(port.on_key(raw), &mut st.processor) {
            return true;
        }
    }

    // Apply any explicit pre-paste / voice word reset before processing the next real key.
    st.processor.sync_voice_reset_signal(&st.voice_reset);

    let vk = kb.vkCode;
    drop_stale_keys(st, vk as u16);

    let shift_down = is_live_shift_down(st);
    let caps_lock_on = unsafe { (GetKeyState(VK_CAPITAL as i32) & 1) != 0 };
    let ctrl_down =
        st.processor.is_mod_down(LogicalKey::LCtrl) || st.processor.is_mod_down(LogicalKey::RCtrl);
    let alt_down =
        st.processor.is_mod_down(LogicalKey::LAlt) || st.processor.is_mod_down(LogicalKey::RAlt);
    let meta_down =
        st.processor.is_mod_down(LogicalKey::LMeta) || st.processor.is_mod_down(LogicalKey::RMeta);

    let base_key = map_win_vk(vk);
    let target_allowed = if press && !base_key.is_modifier() {
        validate_target(st)
    } else {
        true
    };
    let mapped_key = if press
        && target_allowed
        && !ctrl_down
        && !alt_down
        && !meta_down
        && (matches!(
            base_key,
            LogicalKey::Punctuation(_)
                | LogicalKey::LeftBracket
                | LogicalKey::RightBracket
                | LogicalKey::Other(_)
        ) || (matches!(base_key, LogicalKey::Digit(_)) && shift_down))
    {
        resolve_windows_non_us_printable(vk, kb.scanCode, shift_down, caps_lock_on, st.layout)
            .unwrap_or(base_key)
    } else {
        base_key
    };

    let key_input = KeyInput {
        key: mapped_key,
        raw_code: vk,
        pressed: press,
        shift_down,
        caps_lock_on,
        ctrl_down,
        alt_down,
        meta_down,
    };
    let opts = st.settings.current();
    let opts_gen = st.settings.generation();
    let now_ms = unsafe { GetTickCount64() };
    let now_dt = if opts.shortcuts_enabled {
        Some(current_local_datetime())
    } else {
        None
    };

    let action = st.processor.handle_key_at_with_encoding_and_nfd(
        key_input,
        &opts,
        opts_gen,
        st.effective_encoding,
        st.nfd_backspace_mode,
        target_allowed,
        now_ms,
        now_dt,
    );
    let pending_esc_restored = st.processor.take_last_esc_restored();

    let (swallow, nav_delivered) = match action {
        HookAction::PassThrough => (false, true),
        HookAction::Swallow => (true, false),
        HookAction::ToggleCapsLock => {
            let scan = unsafe { MapVirtualKeyW(VK_CAPITAL as u32, 0) as u16 };
            send_inputs(&[
                make_key_input(VK_CAPITAL, scan, 0),
                make_key_input(VK_CAPITAL, scan, KEYEVENTF_KEYUP),
            ]);
            (true, false)
        }
        HookAction::ToggleMode => {
            let _ = validate_target(st);
            let next = st.settings.toggle_mode();
            if next.smart_switch
                && let Some(app_id) = st.last_external_app_id.read().unwrap().clone()
                && !st.settings.is_app_excluded(&app_id)
            {
                st.settings.record_app_mode(&app_id, next.vietnamese);
            }
            (st.sink)(HookEvent::ModeToggled);
            // Swallow Caps Lock release so OS LED does not flip on Caps Lock tap; let Shift/Ctrl release pass through.
            (key_input.key == LogicalKey::CapsLock, false)
        }
        HookAction::Inject { edit, trailing } => {
            if !verify_focus_unchanged(st) || is_password_bypass_active_now(st) {
                st.processor.cancel_consumed_key(vk);
                (false, true)
            } else {
                match inject_edit(st, &edit, trailing) {
                    InjectOutcome::Sent => {
                        if let Some(restored) = pending_esc_restored {
                            (st.sink)(HookEvent::EscRestoredWord(restored));
                        }
                        (true, true)
                    }
                    InjectOutcome::AbortedBeforeSend => {
                        st.processor.cancel_consumed_key(vk);
                        (false, true)
                    }
                    InjectOutcome::SendFailed => (true, false),
                }
            }
        }
    };

    // Notify password monitor AFTER Tab/Enter finishes delivery so a Tab-committed shortcut or
    // deferred-English edit is never aborted by its own TransitionBypass window.
    if press && nav_delivered {
        let post_ms = unsafe { GetTickCount64() };
        match key_input.key {
            LogicalKey::Tab => {
                st.password_monitor
                    .on_navigation(post_ms, NavigationTrigger::Tab);
            }
            LogicalKey::Enter => {
                st.password_monitor
                    .on_navigation(post_ms, NavigationTrigger::Enter);
            }
            _ => {}
        }
    }

    swallow
}

fn focus_hwnd(thread: u32, fg: HWND) -> HWND {
    let mut info: GUITHREADINFO = unsafe { std::mem::zeroed() };
    info.cbSize = size_of::<GUITHREADINFO>() as u32;
    if unsafe { GetGUIThreadInfo(thread, &mut info) } != 0 && !info.hwndFocus.is_null() {
        info.hwndFocus
    } else {
        fg
    }
}

fn validate_target(st: &mut WinHookState) -> bool {
    let fg = unsafe { GetForegroundWindow() };
    if fg.is_null() {
        st.processor.reset_word();
        return false;
    }
    let mut pid = 0u32;
    let thread = unsafe { GetWindowThreadProcessId(fg, &mut pid) };
    if thread == 0 || pid == 0 {
        st.processor.reset_word();
        return false;
    }
    let f = focus_hwnd(thread, fg);
    let hkl = unsafe { GetKeyboardLayout(thread) } as isize;
    let mut fp = 0u32;
    unsafe { GetWindowThreadProcessId(f, &mut fp) };
    if fp == 0 {
        fp = pid;
    }
    let cur_gen = st.settings.generation();
    if fg != st.foreground
        || f != st.focus
        || hkl != st.layout
        || fp != st.target_pid
        || cur_gen != st.last_opts_gen_for_target
    {
        let fg_changed = fg != st.foreground;
        let focus_changed = f != st.focus;
        let pid_changed = fp != st.target_pid;
        let target_identity_changed = fg_changed || focus_changed || pid_changed;
        if target_identity_changed || hkl != st.layout {
            st.processor.reset_word();
        }
        st.foreground = fg;
        let anc = unsafe { GetAncestor(fg, GA_ROOT) };
        st.root_hwnd = if anc.is_null() { fg } else { anc };
        st.focus = f;
        st.layout = hkl;
        st.target_pid = fp;
        st.last_opts_gen_for_target = cur_gen;

        let fg_cls = window_class_name(fg);
        let shell_chrome = is_shell_chrome_class(&fg_cls);
        if shell_chrome {
            st.base_allowed = false;
            st.focus_is_password_capable_class = false;
            st.delivery_mode = DeliveryMode::Direct;
            let now_ms = unsafe { GetTickCount64() };
            st.password_monitor
                .on_target_switch(now_ms, 0, 0, 0, 0, false);
            st.password_monitor.sync_password_ui_state(false);
            return false;
        }

        let prev_app_id = st.target_app_id.clone();
        if pid_changed || fg_changed {
            if fp == st.own_pid {
                st.target_is_own = true;
                st.target_app_id = None;
            } else {
                let resolved = resolve_target_app_id(fg, fp);
                st.target_is_own = resolved
                    .as_deref()
                    .is_some_and(|id| is_own_family_exe(id, st.own_exe_name.as_deref()));
                st.target_app_id = if st.target_is_own { None } else { resolved };
            }
        }
        let app_changed = st.target_app_id != prev_app_id;

        let excluded = st
            .target_app_id
            .as_deref()
            .is_some_and(|id| st.settings.is_app_excluded(id));
        let prev_excluded = st.target_excluded;
        st.target_excluded = excluded;

        if let Some(app_id) = st.target_app_id.clone() {
            {
                let mut ext = st.last_external_app_id.write().unwrap();
                if ext.as_deref() != Some(app_id.as_str()) {
                    *ext = Some(app_id.clone());
                }
            }
            if app_changed || excluded != prev_excluded {
                let opts = st.settings.current();
                if app_changed && opts.smart_switch && !excluded {
                    if let Some(saved_vi) = st.settings.lookup_app_mode(&app_id) {
                        if saved_vi != opts.vietnamese {
                            st.settings.set_vietnamese(saved_vi);
                            (st.sink)(HookEvent::ModeToggled);
                        }
                    } else {
                        st.settings.record_app_mode(&app_id, opts.vietnamese);
                    }
                }
                (st.sink)(HookEvent::FrontmostAppChanged { app_id, excluded });
            }
        }

        let is_own_app = fp == st.own_pid || st.target_is_own;
        let il_res = if fp == st.own_pid {
            ProcessIntegrity::Level(st.own_integrity)
        } else {
            process_integrity_pid(fp)
        };
        let (il_allowed, target_higher_il) =
            classify_windows_target_elevation(st.own_integrity, il_res);
        let latin_layout = is_supported_windows_hkl(hkl);
        // Preserve the last external elevated-app banner when the user opens CakCak's own
        // Control Panel to click "Restart as Admin"; clear it once focus moves to any non-elevated external app.
        if !is_own_app {
            let elevation_blocked = !excluded && target_higher_il;
            let next_elev_app = if elevation_blocked {
                st.target_app_id
                    .clone()
                    .or_else(|| Some("Administrator".to_string()))
            } else {
                None
            };
            if st.elevation_blocked_app != next_elev_app {
                st.elevation_blocked_app = next_elev_app.clone();
                if let Some(app_id) = next_elev_app {
                    (st.sink)(HookEvent::ElevationRequired { app_id });
                } else {
                    (st.sink)(HookEvent::ElevationCleared);
                }
            }
        }
        st.base_allowed = latin_layout && !is_own_app && !excluded && il_allowed;
        let target_hwnd = if !f.is_null() { f } else { fg };
        let cls = window_class_name(target_hwnd);
        st.focus_is_password_capable_class = is_password_capable_edit_class(&cls);
        let is_unicode_window =
            !target_hwnd.is_null() && unsafe { IsWindowUnicode(target_hwnd) } != 0;
        st.target_is_unicode = is_unicode_window;
        if !is_unicode_window && st.ansi_map_hkl != Some(hkl) {
            st.ansi_map = build_ansi_reverse_map_for_hkl(hkl);
            st.ansi_map_hkl = Some(hkl);
        }
        let opts = st.settings.current();
        st.effective_encoding = if st.base_allowed {
            opts.effective_encoding_for_app(st.target_app_id.as_deref())
        } else {
            opts.encoding
        };
        st.nfd_backspace_mode =
            classify_windows_nfd_backspace_mode(&cls, st.target_app_id.as_deref());
        st.delivery_mode = if st.base_allowed {
            resolve_windows_delivery_mode_for_target(
                st.target_app_id.as_deref(),
                &cls,
                is_unicode_window,
                &opts,
            )
        } else {
            DeliveryMode::Direct
        };

        let now_ms = unsafe { GetTickCount64() };
        if opts.password_detection == PasswordDetectionMode::Basic {
            st.password_monitor.shutdown();
        } else {
            let tier = classify_windows_password_tier(
                st.target_app_id.as_deref(),
                &cls,
                &fg_cls,
                st.focus_is_password_capable_class,
            );
            let in_scope = st.base_allowed
                && match opts.password_detection {
                    PasswordDetectionMode::Basic => false,
                    PasswordDetectionMode::Native => tier == PasswordTargetTier::NativeUia,
                    PasswordDetectionMode::Web => {
                        matches!(
                            tier,
                            PasswordTargetTier::NativeUia | PasswordTargetTier::WebUia
                        )
                    }
                };
            let root_u64 = st.root_hwnd as usize as u64;
            let focus_u64 = f as usize as u64;
            // Ordinary settings edits (e.g., toggling V/E) must NOT wipe a confirmed password
            // verdict for an unchanged target and scope.
            if target_identity_changed
                || !st
                    .password_monitor
                    .is_tracking(root_u64, focus_u64, fp, in_scope)
            {
                st.password_monitor
                    .on_target_switch(now_ms, root_u64, focus_u64, pid, fp, in_scope);
            }
        }
    }
    if !st.base_allowed {
        st.password_monitor.sync_password_ui_state(false);
        return false;
    }
    let live_pw = is_live_classic_password_now(st);
    st.password_monitor.sync_password_ui_state(live_pw);
    if live_pw {
        st.processor.reset_word();
        return false;
    }
    let now_ms = unsafe { GetTickCount64() };
    if st
        .password_monitor
        .decision_now(
            now_ms,
            st.root_hwnd as usize as u64,
            st.focus as usize as u64,
        )
        .should_bypass()
    {
        st.processor.reset_word();
        return false;
    }
    true
}

/// Classify how a Windows editor handles Backspace on decomposed Unicode NFD clusters:
/// classic Win32 Edit/RichEdit, WinForms Edit, Scintilla, MS Word, and consoles delete 1 scalar
/// per Backspace, whereas browsers/Electron/WebView2 delete 1 extended grapheme cluster.
fn classify_windows_nfd_backspace_mode(
    focus_class: &str,
    exe_name: Option<&str>,
) -> NfdBackspaceMode {
    if is_classic_edit_class(focus_class)
        || focus_class.starts_with("WindowsForms10.EDIT.")
        || focus_class.eq_ignore_ascii_case("Scintilla")
    {
        return NfdBackspaceMode::UnicodeScalar;
    }
    if let Some(exe) = exe_name
        && matches!(
            exe.to_ascii_lowercase().as_str(),
            "winword.exe" | "cmd.exe" | "powershell.exe" | "pwsh.exe" | "conhost.exe"
        )
    {
        return NfdBackspaceMode::UnicodeScalar;
    }
    NfdBackspaceMode::GraphemeCluster
}

fn is_live_classic_password_now(st: &WinHookState) -> bool {
    st.focus_is_password_capable_class && has_es_password_style(st.focus)
}

fn is_password_bypass_active_now(st: &WinHookState) -> bool {
    if is_live_classic_password_now(st) {
        return true;
    }
    let now_ms = unsafe { GetTickCount64() };
    st.password_monitor
        .decision_now(
            now_ms,
            st.root_hwnd as usize as u64,
            st.focus as usize as u64,
        )
        .should_bypass()
}

fn verify_focus_unchanged(st: &WinHookState) -> bool {
    let fg = unsafe { GetForegroundWindow() };
    let mut pid = 0u32;
    let th = unsafe { GetWindowThreadProcessId(fg, &mut pid) };
    fg == st.foreground && th != 0 && focus_hwnd(th, fg) == st.focus
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InjectOutcome {
    Sent,
    AbortedBeforeSend,
    SendFailed,
}

/// Emit a computed edit to the active Windows focus control.
fn inject_edit(st: &mut WinHookState, edit: &Edit, trailing: TrailingAction) -> InjectOutcome {
    let mut insert_text = edit.insert.clone();
    if let TrailingAction::Char(ch) = trailing {
        insert_text.push(ch);
    }

    let opts = st.settings.current();
    let multiline_shift_enter = opts.multiline_shift_enter;
    let raw_legacy = is_raw_legacy_byte_charset(st.effective_encoding);
    let long_multiline_paste =
        !multiline_shift_enter && insert_text.contains('\n') && insert_text.chars().count() > 32;
    let use_clipboard = long_multiline_paste
        || (st.delivery_mode == DeliveryMode::Clipboard
            && !insert_text.is_empty()
            && !insert_text.is_ascii());

    // Stage clipboard BEFORE releasing Shift and BEFORE final focus/password verification, because
    // clipboard staging runs off-hook with a strict timeout. If focus or password state changed in
    // the meantime, immediately abort the staged paste before sending any Backspace/Ctrl+V keys.
    let mut staged_clipboard = false;
    let seq = if use_clipboard && stage_clipboard_for_paste_with_ansi(&insert_text, raw_legacy) {
        staged_clipboard = true;
        let use_shift_insert = st.target_app_id.as_deref().is_some_and(|exe| {
            matches!(
                exe,
                "cmd.exe"
                    | "conhost.exe"
                    | "mintty.exe"
                    | "putty.exe"
                    | "powershell.exe"
                    | "pwsh.exe"
            )
        });
        build_clipboard_paste_inputs_with_options(
            edit.delete,
            trailing,
            st.back_scan,
            use_shift_insert,
        )
    } else {
        let effective_mode = if st.delivery_mode == DeliveryMode::Clipboard {
            DeliveryMode::Direct
        } else {
            st.delivery_mode
        };
        let ansi_map = (!st.target_is_unicode && raw_legacy).then_some(&st.ansi_map);
        build_edit_inputs_with_ansi_map(
            edit,
            trailing,
            effective_mode,
            st.back_scan,
            multiline_shift_enter,
            ansi_map,
        )
    };

    if !verify_focus_unchanged(st) || is_password_bypass_active_now(st) {
        if staged_clipboard {
            abort_staged_clipboard_now();
        }
        return InjectOutcome::AbortedBeforeSend;
    }

    let l_shift = st.processor.is_mod_down(LogicalKey::LShift)
        || (!st.synthesized_shift_release
            && unsafe { (GetAsyncKeyState(VK_LSHIFT as i32) as u16 & 0x8000) != 0 });
    let r_shift = st.processor.is_mod_down(LogicalKey::RShift)
        || (!st.synthesized_shift_release
            && unsafe { (GetAsyncKeyState(VK_RSHIFT as i32) as u16 & 0x8000) != 0 });

    if l_shift {
        st.synthesized_shift_release = true;
        send_inputs(&[make_key_input(VK_LSHIFT, st.lshift_scan, KEYEVENTF_KEYUP)]);
    }
    if r_shift {
        st.synthesized_shift_release = true;
        send_inputs(&[make_key_input(VK_RSHIFT, st.rshift_scan, KEYEVENTF_KEYUP)]);
    }

    let mut send_failed = false;
    if !seq.is_empty() && send_inputs(&seq) != seq.len() as u32 {
        if staged_clipboard {
            abort_staged_clipboard_now();
        }
        st.processor.reset_word();
        (st.sink)(HookEvent::InjectionFailed);
        send_failed = true;
    }

    let mut restore = Vec::with_capacity(2);
    if l_shift
        && (st.processor.is_mod_down(LogicalKey::LShift)
            || unsafe { (GetAsyncKeyState(VK_LSHIFT as i32) as u16 & 0x8000) != 0 })
    {
        restore.push(make_key_input(VK_LSHIFT, st.lshift_scan, 0));
    }
    if r_shift
        && (st.processor.is_mod_down(LogicalKey::RShift)
            || unsafe { (GetAsyncKeyState(VK_RSHIFT as i32) as u16 & 0x8000) != 0 })
    {
        restore.push(make_key_input(VK_RSHIFT, st.rshift_scan, 0));
    }
    st.synthesized_shift_release = false;
    if !restore.is_empty() {
        send_inputs(&restore);
    }
    if send_failed {
        InjectOutcome::SendFailed
    } else {
        InjectOutcome::Sent
    }
}

fn send_inputs(inputs: &[INPUT]) -> u32 {
    unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        )
    }
}

struct UwpChildCtx {
    host_pid: u32,
    child_pid: u32,
}

unsafe extern "system" fn find_uwp_child_pid(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = unsafe { &mut *(lparam as *mut UwpChildCtx) };
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    if pid != 0 && pid != ctx.host_pid {
        let cls = window_class_name(hwnd);
        if cls == "Windows.UI.Core.CoreWindow" {
            ctx.child_pid = pid;
            return 0;
        }
    }
    1
}

/// Resolve the user-facing executable name for a foreground/focus window, unwrapping
/// `ApplicationFrameHost.exe` to its hosted UWP `Windows.UI.Core.CoreWindow` app when present.
fn resolve_target_app_id(fg: HWND, focus_pid: u32) -> Option<String> {
    let exe = process_exe_name_pid(focus_pid)?;
    if exe == "applicationframehost.exe" && !fg.is_null() {
        let mut ctx = UwpChildCtx {
            host_pid: focus_pid,
            child_pid: 0,
        };
        unsafe {
            EnumChildWindows(
                fg,
                Some(find_uwp_child_pid),
                (&mut ctx as *mut UwpChildCtx) as LPARAM,
            );
        }
        if ctx.child_pid != 0
            && let Some(uwp_exe) = process_exe_name_pid(ctx.child_pid)
        {
            return Some(uwp_exe);
        }
    }
    Some(exe)
}

fn process_exe_name_toolhelp(target_pid: u32) -> Option<String> {
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE || snap.is_null() {
        return None;
    }
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
    let mut found = None;
    if unsafe { Process32FirstW(snap, &mut entry) } != 0 {
        loop {
            if entry.th32ProcessID == target_pid {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len])
                    .trim()
                    .to_ascii_lowercase();
                if !name.is_empty() {
                    found = Some(name);
                }
                break;
            }
            if unsafe { Process32NextW(snap, &mut entry) } == 0 {
                break;
            }
        }
    }
    unsafe { CloseHandle(snap) };
    found
}

fn process_exe_name_pid(pid: u32) -> Option<String> {
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if h.is_null() {
        // Non-elevated Medium-IL callers get ERROR_ACCESS_DENIED on elevated High-IL processes;
        // Toolhelp32 still exposes szExeFile so we can identify apps like HTKK.exe accurately.
        return process_exe_name_toolhelp(pid);
    }
    let mut buf = [0u16; 512];
    let mut len = buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) };
    unsafe { CloseHandle(h) };
    if ok == 0 || len == 0 {
        return process_exe_name_toolhelp(pid);
    }
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    let file_name = path.rsplit(['\\', '/']).next().unwrap_or(&path).trim();
    if file_name.is_empty() {
        process_exe_name_toolhelp(pid)
    } else {
        Some(file_name.to_ascii_lowercase())
    }
}

fn process_integrity_pid(pid: u32) -> ProcessIntegrity {
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if h.is_null() {
        return if unsafe { GetLastError() } == ERROR_ACCESS_DENIED {
            ProcessIntegrity::AccessDenied
        } else {
            ProcessIntegrity::Unknown
        };
    }
    let il = process_integrity_handle_detail(h);
    unsafe { CloseHandle(h) };
    il
}

fn process_integrity_handle_detail(process: HANDLE) -> ProcessIntegrity {
    if process.is_null() {
        return ProcessIntegrity::Unknown;
    }
    let mut token: HANDLE = ptr::null_mut();
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
        return if unsafe { GetLastError() } == ERROR_ACCESS_DENIED {
            ProcessIntegrity::AccessDenied
        } else {
            ProcessIntegrity::Unknown
        };
    }
    let mut needed: u32 = 0;
    unsafe {
        GetTokenInformation(token, TokenIntegrityLevel, ptr::null_mut(), 0, &mut needed);
    }
    if needed == 0 {
        unsafe { CloseHandle(token) };
        return ProcessIntegrity::Unknown;
    }
    let mut buf = vec![0u8; needed as usize];
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenIntegrityLevel,
            buf.as_mut_ptr().cast(),
            needed,
            &mut needed,
        )
    };
    unsafe { CloseHandle(token) };
    if ok == 0 {
        return ProcessIntegrity::Unknown;
    }
    let label = unsafe { &*(buf.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()) };
    let sid = label.Label.Sid;
    if sid.is_null() {
        return ProcessIntegrity::Unknown;
    }
    let count = unsafe { *GetSidSubAuthorityCount(sid) };
    if count == 0 {
        return ProcessIntegrity::Unknown;
    }
    ProcessIntegrity::Level(unsafe { *GetSidSubAuthority(sid, (count - 1) as u32) as i32 })
}

fn process_integrity_handle(process: HANDLE) -> i32 {
    match process_integrity_handle_detail(process) {
        ProcessIntegrity::Level(il) => il,
        ProcessIntegrity::AccessDenied | ProcessIntegrity::Unknown => -1,
    }
}

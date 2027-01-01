//! Windows UI Automation + Win32 target snapshot provider.
//!
//! Never reads window titles, element names, element values, or text selections.

use std::collections::hash_map::DefaultHasher;
use std::ffi::c_void;
use std::hash::{Hash, Hasher};
use std::io;
use std::marker::PhantomData;
use std::mem::size_of;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use seamora_host_policy::hotkey::ModifierState;
use seamora_host_policy::target::{
    ContinuityConfidence, FocusElementIdentity, ImeCompositionState, IntegrityStatus,
    KeyboardLayoutKind, ProcessIdentity, TargetProvider, TargetSecuritySignals, TargetSnapshot,
    WindowIdentity,
};
use windows::Win32::Foundation::{E_NOINTERFACE, RPC_E_CHANGED_MODE, S_FALSE, S_OK};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
    SAFEARRAY,
};
use windows::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetDim, SafeArrayGetElemsize,
    SafeArrayGetLBound, SafeArrayGetUBound, SafeArrayUnaccessData,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation2, IUIAutomationElement, IUIAutomationTextEditPattern,
    IUIAutomationTextPattern, IUIAutomationTextRange, IUIAutomationValuePattern,
    UIA_CONTROLTYPE_ID, UIA_ComboBoxControlTypeId, UIA_CustomControlTypeId,
    UIA_DocumentControlTypeId, UIA_EditControlTypeId, UIA_PaneControlTypeId, UIA_TextControlTypeId,
    UIA_TextEditPatternId, UIA_TextPatternId, UIA_ValuePatternId,
};
use windows::core::HRESULT;
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, FILETIME, GetLastError, HANDLE, HWND, LPARAM,
};
use windows_sys::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TOKEN_MANDATORY_LABEL,
    TOKEN_QUERY, TokenIntegrityLevel,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetProcessTimes, OpenProcess, OpenProcessToken,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::Input::Ime::{ImmGetDefaultIMEWnd, ImmIsIME};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayout;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, GA_ROOT, GUITHREADINFO, GWL_STYLE, GetAncestor, GetForegroundWindow,
    GetGUIThreadInfo, GetWindowLongW, GetWindowThreadProcessId, SMTO_ABORTIFHUNG,
    SendMessageTimeoutW, WM_IME_CONTROL,
};
use windows_sys::core::BOOL;

use crate::hook_port::{AppPolicy, is_terminal_app_id};
pub use crate::ime_policy::{
    CompositionRangeStatus, TextEditCompositionProbe, WindowsImeOpenStatus,
    classify_uia_focus_failure_probe, resolve_windows_ime_state,
};
use crate::windows::{
    OwnedHandle, is_classic_edit_class, is_classic_password_style, query_async_modifiers,
    window_class_name,
};

const UIA_TIMEOUT_MS: u32 = 200;
const IME_TIMEOUT_MS: u32 = 100;
const MTA_WORKER_INIT_TIMEOUT: Duration = Duration::from_secs(2);
const MTA_WORKER_CALL_TIMEOUT: Duration = Duration::from_millis(500);
const MTA_WORKER_DROP_JOIN_TIMEOUT: Duration = Duration::from_millis(250);
const IMC_GETOPENSTATUS: usize = 0x0005;
const ES_MULTILINE: i32 = 0x0004;

const LANG_CHINESE: u16 = 0x04;
const LANG_JAPANESE: u16 = 0x11;
const LANG_KOREAN: u16 = 0x12;
const LANG_VIETNAMESE: u16 = 0x2A;

const UIA_CTRL_EDIT: UIA_CONTROLTYPE_ID = UIA_EditControlTypeId;
const UIA_CTRL_DOCUMENT: UIA_CONTROLTYPE_ID = UIA_DocumentControlTypeId;
const UIA_CTRL_COMBOBOX: UIA_CONTROLTYPE_ID = UIA_ComboBoxControlTypeId;
const UIA_CTRL_TEXT: UIA_CONTROLTYPE_ID = UIA_TextControlTypeId;
const UIA_CTRL_PANE: UIA_CONTROLTYPE_ID = UIA_PaneControlTypeId;
const UIA_CTRL_CUSTOM: UIA_CONTROLTYPE_ID = UIA_CustomControlTypeId;

/// RAII guard balancing a thread's `CoInitializeEx(COINIT_MULTITHREADED)` with `CoUninitialize`.
///
/// `!Send` / `!Sync` via `PhantomData<*const ()>` so `CoUninitialize` is guaranteed to run on the
/// same thread that initialized COM. Rejects `RPC_E_CHANGED_MODE` with an explicit error so UIA
/// never runs on an STA thread (`SF-01`).
pub(crate) struct ComGuard {
    _not_send: PhantomData<*const ()>,
}

impl ComGuard {
    pub(crate) fn init_mta() -> io::Result<Self> {
        // SAFETY: Initializing COM MTA for the current thread has no pointer preconditions.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr == S_OK || hr == S_FALSE {
            Ok(Self {
                _not_send: PhantomData,
            })
        } else {
            Err(io::Error::from_raw_os_error(hr.0))
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        // SAFETY: Balances the successful `S_OK`/`S_FALSE` `CoInitializeEx` call on this thread,
        // and struct field ordering ensures all COM interfaces (`uia`) have already been released.
        unsafe {
            CoUninitialize();
        }
    }
}

/// RAII guard for a COM `SAFEARRAY` returned by `IUIAutomationElement::GetRuntimeId`.
struct SafeArrayGuard(*mut SAFEARRAY);

impl Drop for SafeArrayGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was allocated by `GetRuntimeId` and is destroyed once on drop.
            unsafe {
                let _ = SafeArrayDestroy(self.0);
            }
        }
    }
}

/// RAII guard balancing `SafeArrayAccessData` with `SafeArrayUnaccessData`.
struct SafeArrayAccessGuard(*mut SAFEARRAY);

impl Drop for SafeArrayAccessGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: Balances the successful `SafeArrayAccessData` lock on `self.0`.
            unsafe {
                let _ = SafeArrayUnaccessData(self.0);
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProcessIntegrity {
    Level(i32),
    AccessDenied,
    Unknown,
}

struct ProcessInfo {
    start_time_ticks: Option<u64>,
    app_id: Option<String>,
    uipi: IntegrityStatus,
}

enum UiaOutcome {
    Matched(IUIAutomationElement),
    PidMismatch,
    Empty,
    Failed(HRESULT),
}

/// Explicit 3-state COM adapter for `IUIAutomationTextEditPattern::GetActiveComposition` and
/// `GetConversionTarget` in `windows 0.101`.
///
/// In `windows 0.101`, `windows_core::imp::from_abi()` converts a `NULL` COM range pointer when
/// `HRESULT == S_OK` into `Err(Error::empty())` (`err.code().is_ok()`). This adapter strictly
/// distinguishes `Active` (non-null range), `Empty` (`S_OK + NULL`), and `Failed(hr)` (`hr < 0`)
/// so a real COM/timeout failure is never misclassified as `Empty` / `Inactive`.
#[derive(Debug, Clone)]
pub enum CompositionRangeQuery {
    Active(IUIAutomationTextRange),
    Empty,
    Failed(HRESULT),
}

impl CompositionRangeQuery {
    pub fn from_com_result(result: windows::core::Result<IUIAutomationTextRange>) -> Self {
        match result {
            Ok(range) => Self::Active(range),
            Err(err) if err.code().is_ok() => Self::Empty,
            Err(err) => Self::Failed(err.code()),
        }
    }

    pub const fn to_status(&self) -> CompositionRangeStatus {
        match self {
            Self::Active(_) => CompositionRangeStatus::Active,
            Self::Empty => CompositionRangeStatus::Empty,
            Self::Failed(hr) => CompositionRangeStatus::Failed(hr.0),
        }
    }
}

struct InlineMtaState {
    policy: Arc<dyn AppPolicy>,
    own_integrity: Option<i32>,
    // Declared before `_com` so COM `Release` executes before `CoUninitialize`.
    uia: IUIAutomation2,
    _com: ComGuard,
}

impl InlineMtaState {
    fn init_on_current_mta_thread(
        policy: Arc<dyn AppPolicy>,
        own_integrity: Option<i32>,
    ) -> io::Result<Self> {
        let com = ComGuard::init_mta()?;
        // SAFETY: COM MTA is initialized on this thread; `CUIAutomation8` is a standard Windows
        // class implementing `IUIAutomation2`.
        let uia: IUIAutomation2 = unsafe {
            CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| io::Error::from_raw_os_error(e.code().0))?
        };
        // SAFETY: `uia` is a valid `IUIAutomation2` proxy created above.
        unsafe {
            uia.SetConnectionTimeout(UIA_TIMEOUT_MS)
                .map_err(|e| io::Error::from_raw_os_error(e.code().0))?;
            uia.SetTransactionTimeout(UIA_TIMEOUT_MS)
                .map_err(|e| io::Error::from_raw_os_error(e.code().0))?;
        }
        Ok(Self {
            policy,
            own_integrity,
            uia,
            _com: com,
        })
    }
}

struct WorkerExitFlag(Arc<AtomicBool>);

impl Drop for WorkerExitFlag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

enum UiaBackend {
    Inline(InlineMtaState),
    DedicatedMtaWorker {
        req_tx: Option<mpsc::SyncSender<mpsc::SyncSender<TargetSnapshot>>>,
        worker_exited: Arc<AtomicBool>,
        worker: Option<JoinHandle<()>>,
    },
}

impl Drop for UiaBackend {
    fn drop(&mut self) {
        if let Self::DedicatedMtaWorker {
            req_tx,
            worker_exited,
            worker,
        } = self
        {
            // Closing `req_tx` wakes an idle worker loop promptly. Never block `Drop` indefinitely
            // on `handle.join()` if a third-party UIA provider wedged the worker thread.
            let _ = req_tx.take();
            let deadline = Instant::now() + MTA_WORKER_DROP_JOIN_TIMEOUT;
            while !worker_exited.load(Ordering::Acquire) && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(2));
            }
            if worker_exited.load(Ordering::Acquire)
                && let Some(handle) = worker.take()
            {
                let _ = handle.join();
            }
        }
    }
}

/// Windows target snapshot provider using Win32 process/focus APIs and COM MTA `IUIAutomation2`.
///
/// Runs inline when constructed on an uninitialized/MTA thread (such as `HostEngine`'s worker
/// thread) and automatically spawns a dedicated COM MTA probe worker thread if the calling thread
/// already entered an STA apartment (`RPC_E_CHANGED_MODE`), never silently running UIA on STA.
pub struct WindowsTargetProvider {
    policy: Arc<dyn AppPolicy>,
    pending: Arc<AtomicU64>,
    backend: UiaBackend,
}

impl WindowsTargetProvider {
    /// Initialize COM MTA (inline or via dedicated MTA worker when the caller is an STA thread)
    /// and create an `IUIAutomation2` instance with 200 ms connection and transaction timeouts.
    pub fn new(policy: Arc<dyn AppPolicy>, pending: Arc<AtomicU64>) -> io::Result<Self> {
        // SAFETY: `GetCurrentProcess` returns a pseudo-handle that does not need to be closed.
        let own_integrity = match process_integrity_handle(unsafe { GetCurrentProcess() }) {
            ProcessIntegrity::Level(il) if il >= 0 => Some(il),
            _ => None,
        };

        let backend =
            match InlineMtaState::init_on_current_mta_thread(Arc::clone(&policy), own_integrity) {
                Ok(inline) => UiaBackend::Inline(inline),
                Err(err) if err.raw_os_error() == Some(RPC_E_CHANGED_MODE.0) => {
                    let (init_tx, init_rx) = mpsc::sync_channel::<io::Result<()>>(1);
                    let (req_tx, req_rx) =
                        mpsc::sync_channel::<mpsc::SyncSender<TargetSnapshot>>(1);
                    let worker_exited = Arc::new(AtomicBool::new(false));
                    let exited_bg = Arc::clone(&worker_exited);
                    let worker_policy = Arc::clone(&policy);
                    let worker = thread::Builder::new()
                        .name("seamora-uia-mta".to_string())
                        .spawn(move || {
                            let _exit_guard = WorkerExitFlag(exited_bg);
                            let state = match InlineMtaState::init_on_current_mta_thread(
                                worker_policy,
                                own_integrity,
                            ) {
                                Ok(s) => {
                                    let _ = init_tx.send(Ok(()));
                                    s
                                }
                                Err(e) => {
                                    let _ = init_tx.send(Err(e));
                                    return;
                                }
                            };
                            while let Ok(reply_tx) = req_rx.recv() {
                                let snap = state.query_target();
                                let _ = reply_tx.send(snap);
                            }
                        })?;
                    match init_rx.recv_timeout(MTA_WORKER_INIT_TIMEOUT) {
                        Ok(Ok(())) => UiaBackend::DedicatedMtaWorker {
                            req_tx: Some(req_tx),
                            worker_exited,
                            worker: Some(worker),
                        },
                        Ok(Err(e)) => {
                            drop(req_tx);
                            if worker_exited.load(Ordering::Acquire) {
                                let _ = worker.join();
                            }
                            return Err(e);
                        }
                        Err(_) => {
                            drop(req_tx);
                            return Err(io::Error::new(
                                io::ErrorKind::TimedOut,
                                "dedicated COM MTA worker startup timed out",
                            ));
                        }
                    }
                }
                Err(err) => return Err(err),
            };

        Ok(Self {
            policy,
            pending,
            backend,
        })
    }

    fn fail_closed_snapshot(&self, window: Option<WindowIdentity>) -> TargetSnapshot {
        fail_closed_snapshot_for_policy(self.policy.as_ref(), window)
    }

    fn query_target(&self) -> TargetSnapshot {
        match &self.backend {
            UiaBackend::Inline(state) => state.query_target(),
            UiaBackend::DedicatedMtaWorker { req_tx, .. } => {
                let Some(tx) = req_tx.as_ref() else {
                    return self.fail_closed_snapshot(None);
                };
                let (reply_tx, reply_rx) = mpsc::sync_channel(1);
                if tx.try_send(reply_tx).is_err() {
                    return self.fail_closed_snapshot(None);
                }
                reply_rx
                    .recv_timeout(MTA_WORKER_CALL_TIMEOUT)
                    .unwrap_or_else(|_| self.fail_closed_snapshot(None))
            }
        }
    }
}

fn fail_closed_snapshot_for_policy(
    policy: &dyn AppPolicy,
    window: Option<WindowIdentity>,
) -> TargetSnapshot {
    TargetSnapshot {
        process: None,
        window,
        focus: None,
        app: policy.app_context(None, 0),
        security: TargetSecuritySignals {
            accessibility_granted: true,
            secure_event_input: Some(false),
            uipi: IntegrityStatus::Unknown,
            macos_latin_input_source: None,
            keyboard_layout: KeyboardLayoutKind::Unknown,
            ime_composition: ImeCompositionState::Unknown,
            input_source_token: None,
        },
        continuity: ContinuityConfidence::Unverifiable,
        user_activity_epoch: 0,
    }
}

impl InlineMtaState {
    fn fail_closed_snapshot(&self, window: Option<WindowIdentity>) -> TargetSnapshot {
        fail_closed_snapshot_for_policy(self.policy.as_ref(), window)
    }

    /// Everything except the activity epoch, which the caller stamps afterwards.
    fn query_target(&self) -> TargetSnapshot {
        // SAFETY: `GetForegroundWindow` has no preconditions and may return null.
        let fg = unsafe { GetForegroundWindow() };
        if fg.is_null() {
            return self.fail_closed_snapshot(None);
        }

        // SAFETY: `fg` is an opaque OS HWND validated by `GetAncestor`.
        let root = unsafe { GetAncestor(fg, GA_ROOT) };
        let root_hwnd = if root.is_null() { fg } else { root };
        let window = Some(WindowIdentity {
            window_id: root_hwnd as usize as u64,
            tab_or_document_token: None,
        });

        let mut fg_pid: u32 = 0;
        // SAFETY: `fg` is a Win32 HWND and `fg_pid` is a valid out-pointer.
        let fg_thread = unsafe { GetWindowThreadProcessId(fg, &mut fg_pid) };
        if fg_thread == 0 || fg_pid == 0 {
            return self.fail_closed_snapshot(window);
        }

        let focus_hwnd = query_focus_hwnd(fg_thread, fg);
        let (keyboard_layout, ime_open, input_source_token) =
            query_keyboard_and_ime_open_status(fg_thread, focus_hwnd);

        let fg_proc = inspect_process(fg_pid, self.own_integrity);
        let is_app_frame_host = fg_proc
            .app_id
            .as_deref()
            .is_some_and(|id| id.eq_ignore_ascii_case("applicationframehost.exe"));

        // SAFETY: `self.uia` is a valid `IUIAutomation2` instance on this MTA thread (outside
        // `WH_KEYBOARD_LL`). Distinguish `S_OK + NULL` (`Empty`) from negative HRESULT failures.
        let uia_res = unsafe { self.uia.GetFocusedElement() };

        let (target_pid, proc_info, uia_outcome) = if is_app_frame_host {
            let child_pids = collect_child_pids(root_hwnd, fg_pid);
            match uia_res {
                Ok(el) => match element_process_id(&el) {
                    Ok(Some(upid))
                        if upid == fg_pid
                            || child_pids.contains(&upid)
                            || child_pids.is_empty() =>
                    {
                        let info = if upid == fg_pid {
                            fg_proc
                        } else {
                            inspect_process(upid, self.own_integrity)
                        };
                        (upid, info, UiaOutcome::Matched(el))
                    }
                    Ok(_) => (fg_pid, fg_proc, UiaOutcome::PidMismatch),
                    Err(hr) => (fg_pid, fg_proc, UiaOutcome::Failed(hr)),
                },
                Err(err) if err.code().is_ok() => (fg_pid, fg_proc, UiaOutcome::Empty),
                Err(err) => (fg_pid, fg_proc, UiaOutcome::Failed(err.code())),
            }
        } else {
            match uia_res {
                Ok(el) => match element_process_id(&el) {
                    Ok(Some(upid)) if upid == fg_pid => (fg_pid, fg_proc, UiaOutcome::Matched(el)),
                    Ok(_) => (fg_pid, fg_proc, UiaOutcome::PidMismatch),
                    Err(hr) => (fg_pid, fg_proc, UiaOutcome::Failed(hr)),
                },
                Err(err) if err.code().is_ok() => (fg_pid, fg_proc, UiaOutcome::Empty),
                Err(err) => (fg_pid, fg_proc, UiaOutcome::Failed(err.code())),
            }
        };

        let mut app = self
            .policy
            .app_context(proc_info.app_id.as_deref(), target_pid);
        let is_terminal_app =
            app.is_terminal_app || proc_info.app_id.as_deref().is_some_and(is_terminal_app_id);

        let (focus, text_edit_probe, is_leaf_editor) = match &uia_outcome {
            UiaOutcome::Matched(el) => {
                let focus_id = inspect_uia_focus(el, focus_hwnd, is_terminal_app);
                let text_edit = if matches!(
                    ime_open,
                    WindowsImeOpenStatus::Closed | WindowsImeOpenStatus::Open
                ) {
                    probe_uia_text_edit_composition(el)
                } else {
                    TextEditCompositionProbe::NotQueried
                };
                let focus_cls = window_class_name(focus_hwnd);
                let has_leaf = compute_uia_leaf_element_token(el, focus_hwnd).is_some()
                    || is_classic_edit_class(&focus_cls)
                    || focus_id.is_terminal;
                (Some(focus_id), text_edit, has_leaf)
            }
            UiaOutcome::PidMismatch => (None, TextEditCompositionProbe::Unsupported, false),
            UiaOutcome::Empty => {
                let fallback = classic_edit_fallback(focus_hwnd, target_pid, is_terminal_app);
                let has_leaf = fallback.is_some();
                (fallback, TextEditCompositionProbe::Unsupported, has_leaf)
            }
            UiaOutcome::Failed(hr) => {
                let fallback = classic_edit_fallback(focus_hwnd, target_pid, is_terminal_app);
                let has_leaf = fallback.is_some();
                // MF-01: Never convert a real COM failure on an IME-capable layout into
                // `Unsupported`, even when `classic_edit_fallback` identified the control.
                let probe = classify_uia_focus_failure_probe(ime_open, hr.0);
                (fallback, probe, has_leaf)
            }
        };

        if is_terminal_app || focus.as_ref().is_some_and(|f| f.is_terminal) {
            app.is_terminal_app = true;
            app.clipboard_paste_allowed = false;
        }

        let process = proc_info.start_time_ticks.map(|ticks| ProcessIdentity {
            pid: target_pid,
            start_time_ticks: Some(ticks),
            identity_token: proc_info.app_id,
        });

        let continuity = if process.is_some()
            && window.is_some()
            && focus.as_ref().and_then(|f| f.element_token).is_some()
        {
            if is_leaf_editor {
                ContinuityConfidence::VerifiedEditor
            } else {
                ContinuityConfidence::CoarseContainer
            }
        } else {
            ContinuityConfidence::Unverifiable
        };

        let ime_composition = resolve_windows_ime_state(ime_open, text_edit_probe, continuity);

        TargetSnapshot {
            process,
            window,
            focus,
            app,
            security: TargetSecuritySignals {
                accessibility_granted: true,
                secure_event_input: Some(false),
                uipi: proc_info.uipi,
                macos_latin_input_source: None,
                keyboard_layout,
                ime_composition,
                input_source_token,
            },
            continuity,
            user_activity_epoch: 0,
        }
    }
}

impl TargetProvider for WindowsTargetProvider {
    fn capture_snapshot(&self, activity_epoch: u64) -> TargetSnapshot {
        let mut snapshot = self.query_target();
        // Read last: input that arrives while the slow focus queries run must invalidate them.
        snapshot.user_activity_epoch =
            activity_epoch.saturating_add(self.pending.load(Ordering::Acquire));
        snapshot
    }

    fn active_modifiers(&self) -> ModifierState {
        query_async_modifiers()
    }
}

fn query_focus_hwnd(thread: u32, fallback_fg: HWND) -> HWND {
    // SAFETY: `GUITHREADINFO` is a plain Win32 POD struct; setting `cbSize` initializes it for
    // `GetGUIThreadInfo`.
    let mut info: GUITHREADINFO = unsafe { std::mem::zeroed() };
    info.cbSize = size_of::<GUITHREADINFO>() as u32;
    // SAFETY: `info.cbSize` is set to `size_of::<GUITHREADINFO>()`.
    if unsafe { GetGUIThreadInfo(thread, &mut info) } != 0 && !info.hwndFocus.is_null() {
        info.hwndFocus
    } else {
        fallback_fg
    }
}

fn query_keyboard_and_ime_open_status(
    fg_thread: u32,
    focus_hwnd: HWND,
) -> (KeyboardLayoutKind, WindowsImeOpenStatus, Option<u64>) {
    // SAFETY: `GetKeyboardLayout` accepts any thread ID with no pointer preconditions.
    let hkl = unsafe { GetKeyboardLayout(fg_thread) };
    let raw = (hkl as usize) & 0xFFFF_FFFF;
    if raw == 0 {
        return (
            KeyboardLayoutKind::Unknown,
            WindowsImeOpenStatus::ProbeFailed,
            None,
        );
    }
    let token = Some(raw as u64);

    let lang_id = (raw & 0xFFFF) as u16;
    let primary_lang = lang_id & 0x03FF;
    // SAFETY: `hkl` is an opaque Win32 HKL returned by `GetKeyboardLayout`.
    let is_imm_ime = unsafe { ImmIsIME(hkl) } != 0;
    let ime_capable = is_imm_ime
        || matches!(
            primary_lang,
            LANG_CHINESE | LANG_JAPANESE | LANG_KOREAN | LANG_VIETNAMESE
        );

    let layout = if is_imm_ime || matches!(primary_lang, LANG_CHINESE | LANG_JAPANESE | LANG_KOREAN)
    {
        KeyboardLayoutKind::NonLatin
    } else {
        KeyboardLayoutKind::Latin
    };

    if !ime_capable {
        return (layout, WindowsImeOpenStatus::NotImeCapable, token);
    }

    // SAFETY: `focus_hwnd` is an opaque Win32 HWND validated by `ImmGetDefaultIMEWnd`.
    let ime_hwnd = unsafe { ImmGetDefaultIMEWnd(focus_hwnd) };
    if ime_hwnd.is_null() {
        return (layout, WindowsImeOpenStatus::ProbeFailed, token);
    }

    let mut open_status: usize = 0;
    // SAFETY: `ime_hwnd` is a non-null HWND returned by `ImmGetDefaultIMEWnd`, `open_status` is a
    // valid out-pointer, and `SMTO_ABORTIFHUNG` bounds blocking to `IME_TIMEOUT_MS`.
    let ok = unsafe {
        SendMessageTimeoutW(
            ime_hwnd,
            WM_IME_CONTROL,
            IMC_GETOPENSTATUS,
            0,
            SMTO_ABORTIFHUNG,
            IME_TIMEOUT_MS,
            &mut open_status,
        )
    };
    let status = if ok == 0 {
        WindowsImeOpenStatus::ProbeFailed
    } else if open_status == 0 {
        WindowsImeOpenStatus::Closed
    } else {
        WindowsImeOpenStatus::Open
    };
    (layout, status, token)
}

/// Probe `IUIAutomationTextEditPattern` on `el` without reading any range text.
pub fn probe_uia_text_edit_composition(el: &IUIAutomationElement) -> TextEditCompositionProbe {
    // SAFETY: `el` is a valid `IUIAutomationElement` COM proxy on this MTA thread.
    // When an element does not support `UIA_TextEditPatternId`, UIA returns `S_OK + NULL`
    // (`err.code().is_ok()` in `windows 0.101`) or `E_NOINTERFACE`.
    let pat = match unsafe {
        el.GetCurrentPatternAs::<IUIAutomationTextEditPattern>(UIA_TextEditPatternId)
    } {
        Ok(pat) => pat,
        Err(err) if err.code().is_ok() || err.code() == E_NOINTERFACE => {
            return TextEditCompositionProbe::Unsupported;
        }
        Err(err) => return TextEditCompositionProbe::PatternQueryFailed(err.code().0),
    };

    // SAFETY: `pat` is a valid `IUIAutomationTextEditPattern` COM proxy; only range existence is
    // inspected via the 3-state adapter and the ranges are dropped immediately without reading text.
    let active_query =
        CompositionRangeQuery::from_com_result(unsafe { pat.GetActiveComposition() });
    // SAFETY: Same as above for `GetConversionTarget`.
    let target_query = CompositionRangeQuery::from_com_result(unsafe { pat.GetConversionTarget() });

    TextEditCompositionProbe::Ranges {
        active_composition: active_query.to_status(),
        conversion_target: target_query.to_status(),
    }
}

fn inspect_process(pid: u32, own_integrity: Option<i32>) -> ProcessInfo {
    if pid == std::process::id() {
        // SAFETY: `GetCurrentProcess` returns a pseudo-handle that must not be closed.
        let current = unsafe { GetCurrentProcess() };
        return ProcessInfo {
            start_time_ticks: query_process_creation_time(current),
            app_id: query_process_exe_name(current),
            uipi: if own_integrity.is_some() {
                IntegrityStatus::Allowed
            } else {
                IntegrityStatus::Unknown
            },
        };
    }

    // SAFETY: `OpenProcess` takes scalar flags/PID and returns a handle or null on failure.
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    let Some(handle) = OwnedHandle::new(raw) else {
        // SAFETY: `GetLastError` retrieves the error code from the immediately preceding failure.
        let err = unsafe { GetLastError() };
        let uipi = if err == ERROR_ACCESS_DENIED {
            IntegrityStatus::BlockedElevated
        } else {
            IntegrityStatus::Unknown
        };
        return ProcessInfo {
            start_time_ticks: None,
            app_id: None,
            uipi,
        };
    };

    let start_time_ticks = query_process_creation_time(handle.raw());
    let app_id = query_process_exe_name(handle.raw());
    let target_il = process_integrity_handle(handle.raw());
    let uipi = classify_uipi(own_integrity, target_il);
    ProcessInfo {
        start_time_ticks,
        app_id,
        uipi,
    }
}

fn query_process_creation_time(process: HANDLE) -> Option<u64> {
    let mut creation = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let mut exit = creation;
    let mut kernel = creation;
    let mut user = creation;
    // SAFETY: `process` is a valid handle with `PROCESS_QUERY_LIMITED_INFORMATION` and all four
    // `FILETIME` out-pointers are valid.
    let ok = unsafe { GetProcessTimes(process, &mut creation, &mut exit, &mut kernel, &mut user) };
    if ok == 0 {
        return None;
    }
    Some((u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime))
}

fn query_process_exe_name(process: HANDLE) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: `process` is a valid handle with `PROCESS_QUERY_LIMITED_INFORMATION`, `buf` is
    // writable for `len` UTF-16 code units, and `len` is a valid in/out length pointer.
    let ok = unsafe { QueryFullProcessImageNameW(process, 0, buf.as_mut_ptr(), &mut len) };
    if ok == 0 || len == 0 {
        return None;
    }
    let slice = &buf[..(len as usize).min(buf.len())];
    let path = String::from_utf16_lossy(slice);
    let file_name = path.rsplit(['\\', '/']).next().unwrap_or(&path).trim();
    if file_name.is_empty() {
        None
    } else {
        Some(file_name.to_ascii_lowercase())
    }
}

fn process_integrity_handle(process: HANDLE) -> ProcessIntegrity {
    if process.is_null() {
        return ProcessIntegrity::Unknown;
    }
    let mut raw_token: HANDLE = ptr::null_mut();
    // SAFETY: `process` is a valid process handle and `raw_token` is a valid out-pointer.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut raw_token) } == 0 {
        // SAFETY: `GetLastError` retrieves the error code from the failed `OpenProcessToken`.
        return if unsafe { GetLastError() } == ERROR_ACCESS_DENIED {
            ProcessIntegrity::AccessDenied
        } else {
            ProcessIntegrity::Unknown
        };
    }
    let Some(token) = OwnedHandle::new(raw_token) else {
        return ProcessIntegrity::Unknown;
    };

    let mut needed: u32 = 0;
    // SAFETY: Probing required buffer size with a null output buffer and zero length is the
    // documented `GetTokenInformation` pattern.
    unsafe {
        GetTokenInformation(
            token.raw(),
            TokenIntegrityLevel,
            ptr::null_mut(),
            0,
            &mut needed,
        );
    }
    if (needed as usize) < size_of::<TOKEN_MANDATORY_LABEL>() {
        return ProcessIntegrity::Unknown;
    }

    // Allocate as `Vec<u64>` so the buffer satisfies `TOKEN_MANDATORY_LABEL` alignment.
    let words = (needed as usize).div_ceil(size_of::<u64>());
    let Ok(buf_bytes) = u32::try_from(words.saturating_mul(size_of::<u64>())) else {
        return ProcessIntegrity::Unknown;
    };
    let mut buf = vec![0u64; words];
    // SAFETY: `buf` is writable for `buf_bytes >= needed` bytes and aligned for
    // `TOKEN_MANDATORY_LABEL`.
    let ok = unsafe {
        GetTokenInformation(
            token.raw(),
            TokenIntegrityLevel,
            buf.as_mut_ptr().cast(),
            buf_bytes,
            &mut needed,
        )
    };
    if ok == 0 || (needed as usize) < size_of::<TOKEN_MANDATORY_LABEL>() {
        return ProcessIntegrity::Unknown;
    }

    // SAFETY: `GetTokenInformation(TokenIntegrityLevel)` wrote a valid `TOKEN_MANDATORY_LABEL` at
    // the start of the properly aligned `buf`.
    let label = unsafe { &*(buf.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()) };
    let sid = label.Label.Sid;
    if sid.is_null() {
        return ProcessIntegrity::Unknown;
    }
    // SAFETY: `sid` points into `buf` as populated by `GetTokenInformation`.
    let count_ptr = unsafe { GetSidSubAuthorityCount(sid) };
    if count_ptr.is_null() {
        return ProcessIntegrity::Unknown;
    }
    // SAFETY: `GetSidSubAuthorityCount` returned a valid non-null pointer into `sid`.
    let count = unsafe { *count_ptr };
    if count == 0 {
        return ProcessIntegrity::Unknown;
    }
    // SAFETY: `count - 1` is strictly less than the SID's sub-authority count.
    let rid_ptr = unsafe { GetSidSubAuthority(sid, u32::from(count - 1)) };
    if rid_ptr.is_null() {
        return ProcessIntegrity::Unknown;
    }
    // SAFETY: `GetSidSubAuthority` returned a valid non-null pointer to the integrity RID.
    let rid = unsafe { *rid_ptr } as i32;
    ProcessIntegrity::Level(rid)
}

fn classify_uipi(own_integrity: Option<i32>, target: ProcessIntegrity) -> IntegrityStatus {
    match target {
        ProcessIntegrity::AccessDenied => IntegrityStatus::BlockedElevated,
        ProcessIntegrity::Unknown => IntegrityStatus::Unknown,
        ProcessIntegrity::Level(target_il) => match own_integrity {
            Some(own_il) if own_il >= 0 && target_il >= 0 => {
                if own_il >= target_il {
                    IntegrityStatus::Allowed
                } else {
                    IntegrityStatus::BlockedElevated
                }
            }
            _ => IntegrityStatus::Unknown,
        },
    }
}

struct ChildPidCollector {
    host_pid: u32,
    pids: Vec<u32>,
}

unsafe extern "system" fn collect_child_pid_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    if lparam == 0 {
        return 0;
    }
    // SAFETY: `lparam` points to the live `ChildPidCollector` stack frame in `collect_child_pids`
    // for the synchronous duration of `EnumChildWindows`.
    let ctx = unsafe { &mut *(lparam as *mut ChildPidCollector) };
    let mut pid: u32 = 0;
    // SAFETY: `hwnd` is a Win32 HWND supplied by `EnumChildWindows` and `pid` is a valid out-ptr.
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    if pid != 0 && pid != ctx.host_pid && !ctx.pids.contains(&pid) {
        ctx.pids.push(pid);
    }
    1
}

pub(crate) fn collect_child_pids(parent: HWND, host_pid: u32) -> Vec<u32> {
    let mut ctx = ChildPidCollector {
        host_pid,
        pids: Vec::new(),
    };
    // SAFETY: `EnumChildWindows` synchronously invokes `collect_child_pid_cb` before returning,
    // so `&mut ctx` stays valid for every callback invocation.
    unsafe {
        EnumChildWindows(
            parent,
            Some(collect_child_pid_cb),
            (&mut ctx as *mut ChildPidCollector) as LPARAM,
        );
    }
    ctx.pids
}

fn element_process_id(el: &IUIAutomationElement) -> Result<Option<u32>, HRESULT> {
    // SAFETY: `el` is a valid `IUIAutomationElement` COM proxy.
    match unsafe { el.CurrentProcessId() } {
        Ok(pid) => Ok(u32::try_from(pid).ok().filter(|&p| p != 0)),
        Err(err) if err.code().is_ok() => Ok(None),
        Err(err) => Err(err.code()),
    }
}

pub(crate) fn compute_uia_element_token(
    el: &IUIAutomationElement,
    focus_hwnd: HWND,
) -> Option<u64> {
    compute_uia_element_token_inner(el, focus_hwnd, false)
}

/// Like [`compute_uia_element_token`], but rejects degenerate 2-integer HWND-fallback `RuntimeId`s
/// (`[42, hwnd]`, where `42 == UiaAppendRuntimeId`) so an entire browser HWND is never mistakenly
/// latched as a unique leaf-element token.
pub(crate) fn compute_uia_leaf_element_token(
    el: &IUIAutomationElement,
    focus_hwnd: HWND,
) -> Option<u64> {
    compute_uia_element_token_inner(el, focus_hwnd, true)
}

fn compute_uia_element_token_inner(
    el: &IUIAutomationElement,
    focus_hwnd: HWND,
    reject_hwnd_fallback: bool,
) -> Option<u64> {
    // SAFETY: `el` is a valid `IUIAutomationElement` COM proxy; returned SAFEARRAY is immediately
    // owned by `SafeArrayGuard`.
    let raw_sa = unsafe { el.GetRuntimeId() }.ok()?;
    if raw_sa.is_null() {
        return None;
    }
    let _sa_guard = SafeArrayGuard(raw_sa);

    // SAFETY: `raw_sa` is a valid non-null SAFEARRAY owned by `_sa_guard`.
    let dims = unsafe { SafeArrayGetDim(raw_sa) };
    // SAFETY: `raw_sa` is a valid non-null SAFEARRAY.
    let elem_size = unsafe { SafeArrayGetElemsize(raw_sa) };
    if dims != 1 || elem_size as usize != size_of::<i32>() {
        return None;
    }

    // SAFETY: `raw_sa` is a 1-dimensional SAFEARRAY.
    let lbound = unsafe { SafeArrayGetLBound(raw_sa, 1) }.ok()?;
    // SAFETY: `raw_sa` is a 1-dimensional SAFEARRAY.
    let ubound = unsafe { SafeArrayGetUBound(raw_sa, 1) }.ok()?;
    if ubound < lbound {
        return None;
    }
    let count = usize::try_from(i64::from(ubound) - i64::from(lbound) + 1).ok()?;
    if count == 0 || count > 1024 {
        return None;
    }

    let mut data_ptr: *mut c_void = ptr::null_mut();
    // SAFETY: `raw_sa` is a valid SAFEARRAY; `SafeArrayAccessGuard` unlocks it on scope exit.
    unsafe { SafeArrayAccessData(raw_sa, &mut data_ptr) }.ok()?;
    let _access_guard = SafeArrayAccessGuard(raw_sa);
    if data_ptr.is_null() {
        return None;
    }

    let base = data_ptr.cast::<i32>();
    if reject_hwnd_fallback && count <= 2 {
        // SAFETY: `count >= 1` and `base` points to `count` locked `i32` elements.
        let first = unsafe { ptr::read_unaligned(base) };
        if first == 42 {
            return None;
        }
    }

    let mut hasher = DefaultHasher::new();
    for idx in 0..count {
        // SAFETY: `SafeArrayAccessData` locked `count` elements of `size_of::<i32>()` bytes each;
        // `read_unaligned` avoids assuming stricter alignment than the COM provider guarantees.
        let val = unsafe { ptr::read_unaligned(base.add(idx)) };
        val.hash(&mut hasher);
    }
    (focus_hwnd as usize as u64).hash(&mut hasher);
    Some(hasher.finish())
}

fn has_uia_writable_value_pattern(el: &IUIAutomationElement) -> bool {
    // SAFETY: `el` is a valid `IUIAutomationElement` COM proxy.
    let Ok(pat) =
        (unsafe { el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) })
    else {
        return false;
    };
    // SAFETY: `pat` is a valid `IUIAutomationValuePattern`; only `CurrentIsReadOnly` is queried
    // (never `CurrentValue`).
    unsafe { pat.CurrentIsReadOnly() }
        .ok()
        .is_some_and(|ro| !ro.as_bool())
}

fn has_uia_text_pattern(el: &IUIAutomationElement) -> bool {
    // SAFETY: `el` is a valid `IUIAutomationElement` COM proxy; only pattern presence is checked
    // (never reading ranges, text, or selection).
    unsafe { el.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) }.is_ok()
}

fn is_terminal_window_class(class_name: &str) -> bool {
    class_name.eq_ignore_ascii_case("ConsoleWindowClass")
        || class_name.eq_ignore_ascii_case("CASCADIA_HOSTING_WINDOW_CLASS")
}

fn inspect_uia_focus(
    el: &IUIAutomationElement,
    focus_hwnd: HWND,
    is_terminal_app: bool,
) -> FocusElementIdentity {
    let element_token = compute_uia_element_token(el, focus_hwnd);
    let focus_cls = window_class_name(focus_hwnd);
    // SAFETY: `focus_hwnd` is an opaque OS HWND validated by `GetWindowLongW`.
    let focus_style = unsafe { GetWindowLongW(focus_hwnd, GWL_STYLE) };
    let classic_pw = is_classic_password_style(&focus_cls, focus_style);

    // SAFETY: `el` is a valid `IUIAutomationElement`; only metadata properties are queried.
    let uia_is_password = unsafe { el.CurrentIsPassword() }.ok().map(|b| b.as_bool());
    // SAFETY: `el` is a valid `IUIAutomationElement`.
    let ctrl_type = unsafe { el.CurrentControlType() }.ok();
    // SAFETY: `el` is a valid `IUIAutomationElement`.
    let focusable = unsafe { el.CurrentIsKeyboardFocusable() }
        .ok()
        .is_some_and(|b| b.as_bool());

    let is_terminal_class = is_terminal_window_class(&focus_cls);
    let has_text_pattern = has_uia_text_pattern(el);
    let has_writable_value = has_uia_writable_value_pattern(el);

    let is_terminal_uia = is_terminal_app
        && has_text_pattern
        && matches!(
            ctrl_type,
            Some(UIA_CTRL_TEXT | UIA_CTRL_DOCUMENT | UIA_CTRL_PANE | UIA_CTRL_CUSTOM)
        );
    let is_editable_text = matches!(
        ctrl_type,
        Some(UIA_CTRL_EDIT | UIA_CTRL_DOCUMENT | UIA_CTRL_COMBOBOX)
    ) && focusable
        && (has_writable_value || has_text_pattern);

    let (is_password_field, is_terminal) = if uia_is_password == Some(true) || classic_pw {
        (
            Some(true),
            is_terminal_app || is_terminal_class || is_terminal_uia,
        )
    } else if uia_is_password == Some(false) && (is_terminal_uia || is_terminal_class) {
        (Some(false), true)
    } else if uia_is_password == Some(false) && is_editable_text {
        (Some(false), is_terminal_app)
    } else {
        (
            None,
            is_terminal_app || is_terminal_class || is_terminal_uia,
        )
    };

    let class_is_multiline = is_classic_edit_class(&focus_cls) && (focus_style & ES_MULTILINE) != 0;
    let is_single_line = match ctrl_type {
        Some(UIA_CTRL_EDIT | UIA_CTRL_COMBOBOX) => !class_is_multiline,
        Some(UIA_CTRL_DOCUMENT) => false,
        _ => false,
    };

    FocusElementIdentity {
        element_token,
        is_single_line,
        is_terminal,
        is_password_field,
    }
}

fn classic_edit_fallback(
    focus_hwnd: HWND,
    target_pid: u32,
    is_terminal_app: bool,
) -> Option<FocusElementIdentity> {
    if focus_hwnd.is_null() {
        return None;
    }
    let mut focus_pid: u32 = 0;
    // SAFETY: `focus_hwnd` is a non-null HWND and `focus_pid` is a valid out-pointer.
    unsafe {
        GetWindowThreadProcessId(focus_hwnd, &mut focus_pid);
    }
    if focus_pid != 0 && focus_pid != target_pid {
        return None;
    }

    let cls = window_class_name(focus_hwnd);
    if !is_classic_edit_class(&cls) {
        return None;
    }
    // SAFETY: `focus_hwnd` is an opaque Win32 HWND validated by `GetWindowLongW`.
    let style = unsafe { GetWindowLongW(focus_hwnd, GWL_STYLE) };
    let is_password = is_classic_password_style(&cls, style);
    Some(FocusElementIdentity {
        element_token: Some(focus_hwnd as usize as u64),
        is_single_line: (style & ES_MULTILINE) == 0,
        is_terminal: is_terminal_app,
        is_password_field: Some(is_password),
    })
}

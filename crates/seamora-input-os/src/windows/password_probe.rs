//! Minimal Windows UI Automation password probe for the keyboard typing engine.
//!
//! Deliberately separate from [`crate::windows::target::WindowsTargetProvider`] (used by Voice
//! Typing):
//! - Uses a single `GetFocusedElementBuildCache` call requesting ONLY `ProcessId`, `ControlType`,
//!   `IsPassword`, and `NativeWindowHandle` (plus `GetRuntimeId` for element continuity).
//! - NEVER requests `TextPattern`, `ValuePattern`, `Name`, or `Value` — preventing Chromium/Electron
//!   from escalating to `kAXModeComplete` (screen-reader mode) and guaranteeing zero text leakage.
//! - Verifies multi-PID window-tree ownership (`GA_ROOT` + child HWND PIDs) so WebView2 and UWP
//!   hosted controls are accepted without accepting unrelated background processes.

use std::io;
use std::time::Instant;

use seamora_host_policy::password_guard::PasswordProbeOutcome;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation2, IUIAutomationCacheRequest, UIA_CONTROLTYPE_ID,
    UIA_ControlTypePropertyId, UIA_DocumentControlTypeId, UIA_GroupControlTypeId,
    UIA_IsPasswordPropertyId, UIA_NativeWindowHandlePropertyId, UIA_PaneControlTypeId,
    UIA_ProcessIdPropertyId, UIA_RuntimeIdPropertyId, UIA_WindowControlTypeId,
};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor};

use crate::windows::target::{ComGuard, collect_child_pids, compute_uia_leaf_element_token};

const KEYBOARD_UIA_TIMEOUT_MS: u32 = 200;
const PROBE_TIMEOUT_ELAPSED_MS: u64 = 150;

const UIA_CTRL_DOCUMENT: UIA_CONTROLTYPE_ID = UIA_DocumentControlTypeId;
const UIA_CTRL_WINDOW: UIA_CONTROLTYPE_ID = UIA_WindowControlTypeId;
const UIA_CTRL_PANE: UIA_CONTROLTYPE_ID = UIA_PaneControlTypeId;
const UIA_CTRL_GROUP: UIA_CONTROLTYPE_ID = UIA_GroupControlTypeId;

/// Single-threaded MTA UIA probe owned exclusively by the keyboard password monitor worker.
///
/// `!Send` via [`ComGuard`] so COM initialization, UIA usage, and `CoUninitialize` always occur on
/// the same worker thread.
pub struct WindowsPasswordProbe {
    // Field order matters: COM interfaces MUST drop before `_com` calls `CoUninitialize`.
    cache_req: IUIAutomationCacheRequest,
    uia: IUIAutomation2,
    _com: ComGuard,
}

impl WindowsPasswordProbe {
    pub fn new() -> io::Result<Self> {
        let com = ComGuard::init_mta()?;
        // SAFETY: COM is initialized in MTA on this thread; `CUIAutomation8` implements
        // `IUIAutomation2`.
        let uia: IUIAutomation2 =
            unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }
                .map_err(|e| io::Error::from_raw_os_error(e.code().0))?;
        // SAFETY: `uia` is a valid `IUIAutomation2` COM proxy.
        unsafe {
            uia.SetConnectionTimeout(KEYBOARD_UIA_TIMEOUT_MS)
                .map_err(|e| io::Error::from_raw_os_error(e.code().0))?;
            uia.SetTransactionTimeout(KEYBOARD_UIA_TIMEOUT_MS)
                .map_err(|e| io::Error::from_raw_os_error(e.code().0))?;
        }
        // SAFETY: `uia` is a valid `IUIAutomation2` COM proxy; requesting only 4 metadata properties
        // avoids `TextPattern` / `ValuePattern` and keeps cross-process traffic to a single RPC.
        let cache_req = unsafe { uia.CreateCacheRequest() }
            .map_err(|e| io::Error::from_raw_os_error(e.code().0))?;
        unsafe {
            cache_req
                .AddProperty(UIA_ProcessIdPropertyId)
                .map_err(|e| io::Error::from_raw_os_error(e.code().0))?;
            cache_req
                .AddProperty(UIA_ControlTypePropertyId)
                .map_err(|e| io::Error::from_raw_os_error(e.code().0))?;
            cache_req
                .AddProperty(UIA_IsPasswordPropertyId)
                .map_err(|e| io::Error::from_raw_os_error(e.code().0))?;
            cache_req
                .AddProperty(UIA_NativeWindowHandlePropertyId)
                .map_err(|e| io::Error::from_raw_os_error(e.code().0))?;
            cache_req
                .AddProperty(UIA_RuntimeIdPropertyId)
                .map_err(|e| io::Error::from_raw_os_error(e.code().0))?;
        }
        Ok(Self {
            cache_req,
            uia,
            _com: com,
        })
    }

    /// Query the focused UIA element once and classify it against the active foreground window tree.
    ///
    /// Returns `(outcome, elapsed_ms)`. Never reads element text, names, values, or text patterns.
    pub fn probe_focused(
        &self,
        fg_root_hwnd: HWND,
        fg_pid: u32,
        focus_hwnd: HWND,
        focus_pid: u32,
    ) -> (PasswordProbeOutcome, u64) {
        let start = Instant::now();
        // SAFETY: `self.uia` and `self.cache_req` are valid COM proxies owned by this MTA thread.
        let el = match unsafe { self.uia.GetFocusedElementBuildCache(&self.cache_req) } {
            Ok(el) => el,
            Err(_) => {
                let elapsed = start.elapsed().as_millis() as u64;
                let outcome = if elapsed >= PROBE_TIMEOUT_ELAPSED_MS {
                    PasswordProbeOutcome::TimedOut
                } else {
                    PasswordProbeOutcome::Unavailable
                };
                return (outcome, elapsed);
            }
        };

        // Read all cached metadata properties locally (zero extra RPCs).
        // SAFETY: `el` was populated via `GetFocusedElementBuildCache(&self.cache_req)`.
        let el_pid = unsafe { el.CachedProcessId() }
            .ok()
            .and_then(|p| u32::try_from(p).ok())
            .filter(|&p| p != 0);
        let ctrl_type = unsafe { el.CachedControlType() }.ok();
        let is_password = unsafe { el.CachedIsPassword() }.ok().map(|b| b.as_bool());
        let el_hwnd = unsafe { el.CachedNativeWindowHandle() }
            .ok()
            .map(|h| h.0 as HWND)
            .filter(|h| !h.is_null());

        let owned =
            element_belongs_to_window_tree(el_pid, el_hwnd, fg_root_hwnd, fg_pid, focus_pid);
        if !owned {
            let elapsed = start.elapsed().as_millis() as u64;
            return (PasswordProbeOutcome::Unavailable, elapsed);
        }

        let Some(is_password) = is_password else {
            let elapsed = start.elapsed().as_millis() as u64;
            return (PasswordProbeOutcome::Unavailable, elapsed);
        };

        let is_coarse_container = matches!(
            ctrl_type,
            Some(UIA_CTRL_DOCUMENT | UIA_CTRL_WINDOW | UIA_CTRL_PANE | UIA_CTRL_GROUP)
        );
        let element_token = compute_uia_leaf_element_token(&el, focus_hwnd);
        let elapsed = start.elapsed().as_millis() as u64;
        if element_token.is_none() && elapsed >= PROBE_TIMEOUT_ELAPSED_MS {
            return (PasswordProbeOutcome::TimedOut, elapsed);
        }

        (
            PasswordProbeOutcome::Observed {
                is_password,
                is_coarse_container,
                element_token,
            },
            elapsed,
        )
    }
}

fn element_belongs_to_window_tree(
    el_pid: Option<u32>,
    el_hwnd: Option<HWND>,
    fg_root_hwnd: HWND,
    fg_pid: u32,
    focus_pid: u32,
) -> bool {
    if let Some(pid) = el_pid
        && (pid == fg_pid || pid == focus_pid)
    {
        return true;
    }
    if let Some(hwnd) = el_hwnd
        && !fg_root_hwnd.is_null()
    {
        // SAFETY: `hwnd` is an opaque OS HWND validated by `GetAncestor`.
        let el_root = unsafe { GetAncestor(hwnd, GA_ROOT) };
        let resolved = if el_root.is_null() { hwnd } else { el_root };
        if resolved == fg_root_hwnd {
            return true;
        }
    }
    if let Some(pid) = el_pid
        && !fg_root_hwnd.is_null()
        && collect_child_pids(fg_root_hwnd, fg_pid).contains(&pid)
    {
        return true;
    }
    false
}

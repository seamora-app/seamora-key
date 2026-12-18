/// Summary of a running GUI application for the visual App Rules picker (P2.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningAppInfo {
    /// macOS bundle identifier (`com.vng.zalo`) or Windows executable name (`HTKK.exe`).
    pub app_id: String,
    /// Human-readable application name (localized app name or executable stem).
    pub display_name: String,
}

/// Enumerate currently running desktop applications (excluding Seamora Key itself),
/// sorted alphabetically and deduplicated by `app_id` (case-insensitive).
pub fn list_running_apps() -> Vec<RunningAppInfo> {
    #[cfg(target_os = "macos")]
    {
        list_running_apps_macos()
    }
    #[cfg(target_os = "windows")]
    {
        list_running_apps_windows()
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Vec::new()
    }
}

#[cfg(target_os = "macos")]
fn list_running_apps_macos() -> Vec<RunningAppInfo> {
    use std::collections::HashSet;

    use objc2_app_kit::{NSApplicationActivationPolicy, NSWorkspace};
    use seamora_core::i18n::BUNDLE_ID;

    let workspace = NSWorkspace::sharedWorkspace();
    let apps = workspace.runningApplications();
    let mut seen = HashSet::new();
    let mut out = Vec::new();

    for app in apps.iter() {
        if app.activationPolicy() != NSApplicationActivationPolicy::Regular {
            continue;
        }
        let Some(bundle) = app.bundleIdentifier().map(|s| s.to_string()) else {
            continue;
        };
        if bundle == BUNDLE_ID || bundle == "vn.key.seamora.pro" {
            continue;
        }
        let key = bundle.to_ascii_lowercase();
        if !seen.insert(key) {
            continue;
        }
        let display_name = app
            .localizedName()
            .map(|s| s.to_string())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| bundle.clone());
        out.push(RunningAppInfo {
            app_id: bundle,
            display_name,
        });
    }
    out.sort_by(|a, b| {
        a.display_name
            .to_ascii_lowercase()
            .cmp(&b.display_name.to_ascii_lowercase())
    });
    out
}

#[cfg(target_os = "windows")]
fn list_running_apps_windows() -> Vec<RunningAppInfo> {
    use std::collections::{HashMap, HashSet};
    use std::mem::size_of;

    use windows_sys::Win32::Foundation::{CloseHandle, HWND, INVALID_HANDLE_VALUE, LPARAM};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumChildWindows, EnumWindows, GWL_EXSTYLE, GetClassNameW, GetWindowLongW,
        GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible, WS_EX_TOOLWINDOW,
    };
    use windows_sys::core::BOOL;

    fn snapshot_pid_names() -> HashMap<u32, String> {
        let mut map = HashMap::new();
        let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snap == INVALID_HANDLE_VALUE || snap.is_null() {
            return map;
        }
        let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        if unsafe { Process32FirstW(snap, &mut entry) } != 0 {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len])
                    .trim()
                    .to_string();
                if !name.is_empty() {
                    map.insert(entry.th32ProcessID, name);
                }
                if unsafe { Process32NextW(snap, &mut entry) } == 0 {
                    break;
                }
            }
        }
        unsafe { CloseHandle(snap) };
        map
    }

    fn exe_name_for_pid(pid: u32, fallback_map: &HashMap<u32, String>) -> Option<String> {
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if !handle.is_null() {
            let mut buf = [0u16; 512];
            let mut len = buf.len() as u32;
            let ok = unsafe { QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len) };
            unsafe { CloseHandle(handle) };
            if ok != 0 && len > 0 {
                let full = String::from_utf16_lossy(&buf[..len as usize]);
                let exe = full.rsplit(['\\', '/']).next().unwrap_or(&full).trim();
                if !exe.is_empty() {
                    return Some(exe.to_string());
                }
            }
        }
        // Fallback for elevated High-IL processes (e.g., HTKK.exe, Admin PowerShell) when queried from Medium IL.
        fallback_map.get(&pid).cloned()
    }

    struct UwpChildCtx {
        host_pid: u32,
        child_pid: u32,
    }

    unsafe extern "system" fn find_uwp_child(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = unsafe { &mut *(lparam as *mut UwpChildCtx) };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid != 0 && pid != ctx.host_pid {
            let mut cls_buf = [0u16; 64];
            let len = unsafe { GetClassNameW(hwnd, cls_buf.as_mut_ptr(), cls_buf.len() as i32) };
            if len > 0
                && String::from_utf16_lossy(&cls_buf[..len as usize])
                    == "Windows.UI.Core.CoreWindow"
            {
                ctx.child_pid = pid;
                return 0;
            }
        }
        1
    }

    struct CollectCtx {
        own_pid: u32,
        pid_names: HashMap<u32, String>,
        seen: HashSet<String>,
        out: Vec<RunningAppInfo>,
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = unsafe { &mut *(lparam as *mut CollectCtx) };
        if unsafe { IsWindowVisible(hwnd) } == 0 {
            return 1;
        }
        let ex = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        if (ex & WS_EX_TOOLWINDOW) != 0 {
            return 1;
        }
        if unsafe { GetWindowTextLengthW(hwnd) } <= 0 {
            return 1;
        }
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut pid);
        }
        if pid == 0 || pid == ctx.own_pid {
            return 1;
        }
        let Some(mut exe) = exe_name_for_pid(pid, &ctx.pid_names) else {
            return 1;
        };
        if exe.eq_ignore_ascii_case("applicationframehost.exe") {
            let mut uwp = UwpChildCtx {
                host_pid: pid,
                child_pid: 0,
            };
            unsafe {
                EnumChildWindows(
                    hwnd,
                    Some(find_uwp_child),
                    (&mut uwp as *mut UwpChildCtx) as LPARAM,
                );
            }
            if uwp.child_pid != 0
                && let Some(uwp_exe) = exe_name_for_pid(uwp.child_pid, &ctx.pid_names)
            {
                exe = uwp_exe;
            }
        }
        let low = exe.to_ascii_lowercase();
        if low.is_empty()
            || low == "seamora-key.exe"
            || low == "seamora-key-pro.exe"
            || low == "applicationframehost.exe"
            || low == "explorer.exe"
        {
            return 1;
        }
        if ctx.seen.insert(low) {
            let display_name = exe
                .strip_suffix(".exe")
                .or_else(|| exe.strip_suffix(".EXE"))
                .unwrap_or(&exe)
                .to_string();
            ctx.out.push(RunningAppInfo {
                app_id: exe,
                display_name,
            });
        }
        1
    }

    let mut ctx = CollectCtx {
        own_pid: std::process::id(),
        pid_names: snapshot_pid_names(),
        seen: HashSet::new(),
        out: Vec::new(),
    };
    unsafe {
        EnumWindows(Some(enum_cb), (&mut ctx as *mut CollectCtx) as LPARAM);
    }
    ctx.out.sort_by(|a, b| {
        a.display_name
            .to_ascii_lowercase()
            .cmp(&b.display_name.to_ascii_lowercase())
    });
    ctx.out
}

use std::ptr;

use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumWindows, GWL_EXSTYLE, GetForegroundWindow, GetWindowLongW,
    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, HWND_TOPMOST, IsIconic,
    IsWindowVisible, LWA_ALPHA, SW_RESTORE, SW_SHOWNOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SetForegroundWindow, SetLayeredWindowAttributes, SetWindowLongW,
    SetWindowPos, ShowWindow, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT,
};
use windows_sys::core::BOOL;

struct EnumCtx {
    own_pid: u32,
    hwnd: HWND,
}

unsafe extern "system" fn find_own_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = unsafe { &mut *(lparam as *mut EnumCtx) };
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
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    if pid == ctx.own_pid {
        ctx.hwnd = hwnd;
        return 0;
    }
    1
}

/// Bring the current process's visible top-level window to the foreground on Windows,
/// matching `macos::dock::activate_app` when opened or focused from the system tray.
pub fn activate_app() {
    let mut ctx = EnumCtx {
        own_pid: std::process::id(),
        hwnd: ptr::null_mut(),
    };
    unsafe {
        EnumWindows(Some(find_own_window), (&mut ctx as *mut EnumCtx) as LPARAM);
    }
    let hwnd = ctx.hwnd;
    if hwnd.is_null() {
        return;
    }
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        if SetForegroundWindow(hwnd) != 0 {
            return;
        }
        // Fallback when another process holds the foreground lock: temporarily attach input queues.
        let fg = GetForegroundWindow();
        if !fg.is_null() && fg != hwnd {
            let fg_tid = GetWindowThreadProcessId(fg, ptr::null_mut());
            let own_tid = GetCurrentThreadId();
            if fg_tid != 0 && fg_tid != own_tid {
                let attached = AttachThreadInput(own_tid, fg_tid, 1) != 0;
                BringWindowToTop(hwnd);
                SetForegroundWindow(hwnd);
                if attached {
                    AttachThreadInput(own_tid, fg_tid, 0);
                }
                return;
            }
        }
        BringWindowToTop(hwnd);
        SetForegroundWindow(hwnd);
    }
}

struct HudSearchCtx<'a> {
    own_pid: u32,
    title: &'a str,
    hwnd: HWND,
}

unsafe extern "system" fn find_own_window_by_title(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = unsafe { &mut *(lparam as *mut HudSearchCtx<'_>) };
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    if pid != ctx.own_pid {
        return 1;
    }
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 || len as usize > 256 {
        return 1;
    }
    let mut buf = vec![0u16; (len as usize) + 1];
    let copied = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if copied > 0 && String::from_utf16_lossy(&buf[..copied as usize]) == ctx.title {
        ctx.hwnd = hwnd;
        return 0;
    }
    1
}

/// Configure a transient V/E mode HUD window on Windows to be genuinely click-through
/// (`WS_EX_LAYERED | WS_EX_TRANSPARENT`), non-activating (`WS_EX_NOACTIVATE`), hidden from
/// Alt-Tab/taskbar (`WS_EX_TOOLWINDOW`), always-on-top, and shown without stealing focus (P2.2).
pub fn configure_hud_window(title: &str) {
    let mut ctx = HudSearchCtx {
        own_pid: std::process::id(),
        title,
        hwnd: ptr::null_mut(),
    };
    unsafe {
        EnumWindows(
            Some(find_own_window_by_title),
            (&mut ctx as *mut HudSearchCtx<'_>) as LPARAM,
        );
    }
    let hwnd = ctx.hwnd;
    if hwnd.is_null() {
        return;
    }
    unsafe {
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let next = ex
            | WS_EX_LAYERED
            | WS_EX_TRANSPARENT
            | WS_EX_NOACTIVATE
            | WS_EX_TOOLWINDOW
            | WS_EX_TOPMOST;
        SetWindowLongW(hwnd, GWL_EXSTYLE, next as i32);
        SetLayeredWindowAttributes(hwnd, 0, 245, LWA_ALPHA);
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
}

use std::ptr;

use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumWindows, GWL_EXSTYLE, GetForegroundWindow, GetWindowLongW,
    GetWindowTextLengthW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, SW_RESTORE,
    SetForegroundWindow, ShowWindow, WS_EX_TOOLWINDOW,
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

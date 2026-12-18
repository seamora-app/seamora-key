use std::io;
use std::mem::size_of;
use std::ptr;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

fn to_wide_z(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Returns `true` when the current process runs with an elevated Windows Administrator token.
pub fn is_process_elevated() -> bool {
    let mut token: HANDLE = ptr::null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0
        || token.is_null()
    {
        return false;
    }
    let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
    let mut ret_len = 0u32;
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            (&mut elevation as *mut TOKEN_ELEVATION).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        )
    };
    unsafe {
        CloseHandle(token);
    }
    ok != 0 && elevation.TokenIsElevated != 0
}

/// Relaunch the current executable via UAC elevation (`ShellExecuteW` `"runas"`).
/// Callers must drop the single-instance guard before calling and exit on `Ok(())`.
/// Preserves `--portable` when running in Portable Mode.
pub fn restart_as_admin(tray_mode: bool) -> io::Result<()> {
    let exe = std::env::current_exe()?;
    let verb = to_wide_z("runas");
    let file = to_wide_z(&exe.to_string_lossy());
    let mut arg_parts: Vec<&str> = Vec::new();
    if tray_mode {
        arg_parts.push("--tray");
    }
    if crate::paths::is_portable_mode() {
        arg_parts.push("--portable");
    }
    let joined_args = arg_parts.join(" ");
    let params = to_wide_z(&joined_args);
    let rc = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            if joined_args.is_empty() {
                ptr::null()
            } else {
                params.as_ptr()
            },
            ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // ShellExecuteW returns a value > 32 on success.
    if (rc as isize) > 32 {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("ShellExecuteW(runas) failed with code {}", rc as isize),
        ))
    }
}

#![allow(unsafe_code)]

//! Blocking native confirmation dialog for explicit user approval (e.g. proposed voice hotkeys).
//!
//! Always called on a dedicated helper thread. Defaults to Reject so a stray Return key or
//! dialog timeout never approves an action.

use std::io;

/// Display a native blocking confirmation dialog and return `Ok(true)` ONLY on explicit accept.
///
/// Any reject, cancel, close, or timeout returns `Ok(false)`.
pub fn confirm(title: &str, message: &str, accept: &str, reject: &str) -> io::Result<bool> {
    #[cfg(target_os = "macos")]
    {
        mac_impl::confirm(title, message, accept, reject)
    }

    #[cfg(target_os = "windows")]
    {
        let _ = (accept, reject);
        win_impl::confirm(title, message)
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (title, message, accept, reject);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "confirmation dialog unsupported on this platform",
        ))
    }
}

#[cfg(target_os = "macos")]
mod mac_impl {
    use std::io;

    use objc2_core_foundation::{
        CFOptionFlags, CFString, CFUserNotification, kCFUserNotificationAlternateResponse,
        kCFUserNotificationNoteAlertLevel,
    };

    const TIMEOUT_SECS: f64 = 60.0;
    const RESPONSE_MASK: CFOptionFlags = 0x3;

    pub(super) fn confirm(
        title: &str,
        message: &str,
        accept: &str,
        reject: &str,
    ) -> io::Result<bool> {
        let cf_title = CFString::from_str(title);
        let cf_message = CFString::from_str(message);
        let cf_reject = CFString::from_str(reject);
        let cf_accept = CFString::from_str(accept);
        let mut response_flags: CFOptionFlags = 0;

        // Default button is `reject` so pressing Return never approves; `accept` is the alternate
        // button (`kCFUserNotificationAlternateResponse`). Timeout after 60 s returns Cancel.
        // SAFETY: All `CFString` references are valid for the duration of this blocking call, and
        // `response_flags` is a valid writable out-pointer.
        let status = unsafe {
            CFUserNotification::display_alert(
                TIMEOUT_SECS,
                kCFUserNotificationNoteAlertLevel,
                None,
                None,
                None,
                Some(&cf_title),
                Some(&cf_message),
                Some(&cf_reject),
                Some(&cf_accept),
                None,
                &mut response_flags,
            )
        };
        if status != 0 {
            return Err(io::Error::other("user notification dialog failed"));
        }

        Ok((response_flags & RESPONSE_MASK) == kCFUserNotificationAlternateResponse)
    }
}

#[cfg(target_os = "windows")]
mod win_impl {
    use std::io;
    use std::ptr;

    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IDYES, MB_DEFBUTTON2, MB_ICONQUESTION, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO, MessageBoxW,
    };

    pub(super) fn confirm(title: &str, message: &str) -> io::Result<bool> {
        let title_w = to_wide_z(title);
        let message_w = to_wide_z(message);
        let flags = MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2 | MB_SETFOREGROUND | MB_TOPMOST;

        // SAFETY: `message_w` and `title_w` are valid NUL-terminated UTF-16 strings; null HWND
        // displays a standalone modal confirmation box.
        let choice =
            unsafe { MessageBoxW(ptr::null_mut(), message_w.as_ptr(), title_w.as_ptr(), flags) };
        if choice == 0 {
            // SAFETY: `GetLastError` retrieves the error code from the failed `MessageBoxW` call.
            let err = unsafe { GetLastError() };
            return Err(io::Error::new(
                io::Error::from_raw_os_error(err as i32).kind(),
                "confirmation message box failed",
            ));
        }

        Ok(choice == IDYES)
    }

    fn to_wide_z(s: &str) -> Vec<u16> {
        let mut out: Vec<u16> = s
            .chars()
            .filter(|&c| c != '\0')
            .flat_map(|c| {
                let mut buf = [0u16; 2];
                c.encode_utf16(&mut buf).to_vec()
            })
            .collect();
        out.push(0);
        out
    }
}

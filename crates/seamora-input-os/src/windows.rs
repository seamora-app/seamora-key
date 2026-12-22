#![allow(unsafe_code)]

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{GWL_STYLE, GetClassNameW, GetWindowLongW};

pub use crate::{
    WINDOWS_ES_PASSWORD as ES_PASSWORD, is_classic_edit_class, is_classic_password_style,
};

/// Query the Win32 class name of `hwnd`, returning an empty string if `hwnd` is null or the
/// lookup fails.
#[expect(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "HWND is an opaque Win32 handle validated by GetClassNameW, not a memory pointer"
)]
pub fn window_class_name(hwnd: HWND) -> String {
    if hwnd.is_null() {
        return String::new();
    }
    let mut buf = [0u16; 128];
    // SAFETY: `hwnd` is an opaque Win32 handle validated by the OS, and `buf` is a valid
    // writable buffer of `buf.len()` UTF-16 code units.
    let len = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if len <= 0 {
        return String::new();
    }
    let len = (len as usize).min(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

/// Returns `true` when `hwnd` is a classic Win32 `Edit` or `RichEdit` control with `ES_PASSWORD`
/// (`0x20`) set in `GWL_STYLE`.
#[expect(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "HWND is an opaque Win32 handle validated by GetWindowLongW, not a memory pointer"
)]
pub fn is_classic_password(hwnd: HWND) -> bool {
    if hwnd.is_null() {
        return false;
    }
    let cls = window_class_name(hwnd);
    // SAFETY: `hwnd` is an opaque Win32 handle validated by the OS.
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) };
    is_classic_password_style(&cls, style)
}

#![allow(unsafe_code)]

pub mod capture;
pub mod clipboard;
pub mod emit;
pub mod keymap;
pub mod layout;
pub mod password_probe;
pub mod system;
pub mod target;

use seamora_host_policy::hotkey::ModifierState;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HWND, INVALID_HANDLE_VALUE};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_RCONTROL, VK_RMENU, VK_RSHIFT,
    VK_RWIN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GWL_STYLE, GetClassNameW, GetWindowLongW};

pub use crate::{
    WINDOWS_ES_PASSWORD as ES_PASSWORD, is_classic_edit_class, is_classic_password_style,
    is_password_capable_edit_class, is_password_capable_edit_style,
};
pub use layout::{WindowsLayoutMonitor, global_windows_layout_monitor};
pub use system::AccessibilityShortcutGuard;

/// RAII guard for a Win32 kernel `HANDLE` closed via `CloseHandle`.
pub(crate) struct OwnedHandle(HANDLE);

impl OwnedHandle {
    pub(crate) fn new(raw: HANDLE) -> Option<Self> {
        if raw.is_null() || raw == INVALID_HANDLE_VALUE {
            None
        } else {
            Some(Self(raw))
        }
    }

    pub(crate) fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: `self.0` is a valid, uniquely owned Win32 kernel handle validated on creation.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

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

/// Returns `true` when `hwnd` is a classic or superclassed Win32 edit control
/// ([`is_password_capable_edit_class`]) with `ES_PASSWORD` (`0x20`) currently set in `GWL_STYLE`.
#[expect(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "HWND is an opaque Win32 handle validated by GetWindowLongW, not a memory pointer"
)]
pub fn is_live_classic_password(hwnd: HWND) -> bool {
    if hwnd.is_null() {
        return false;
    }
    let cls = window_class_name(hwnd);
    if !is_password_capable_edit_class(&cls) {
        return false;
    }
    // SAFETY: `hwnd` is an opaque Win32 handle validated by the OS.
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) };
    (style & ES_PASSWORD) != 0
}

/// Fast live `ES_PASSWORD` style check for a window whose class has already been verified via
/// [`is_password_capable_edit_class`].
#[expect(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "HWND is an opaque Win32 handle validated by GetWindowLongW, not a memory pointer"
)]
pub fn has_es_password_style(hwnd: HWND) -> bool {
    if hwnd.is_null() {
        return false;
    }
    // SAFETY: `hwnd` is an opaque Win32 handle validated by the OS.
    (unsafe { GetWindowLongW(hwnd, GWL_STYLE) } & ES_PASSWORD) != 0
}

/// Query currently held physical left/right modifier keys via `GetAsyncKeyState`.
pub(crate) fn query_async_modifiers() -> ModifierState {
    let is_down = |vk: u16| -> bool {
        // SAFETY: `GetAsyncKeyState` accepts any virtual-key code with no memory preconditions.
        (unsafe { GetAsyncKeyState(i32::from(vk)) } as u16 & 0x8000) != 0
    };
    ModifierState {
        l_ctrl: is_down(VK_LCONTROL),
        r_ctrl: is_down(VK_RCONTROL),
        l_alt: is_down(VK_LMENU),
        r_alt: is_down(VK_RMENU),
        l_shift: is_down(VK_LSHIFT),
        r_shift: is_down(VK_RSHIFT),
        l_meta: is_down(VK_LWIN),
        r_meta: is_down(VK_RWIN),
        fn_key: false,
        alt_gr: false,
    }
}

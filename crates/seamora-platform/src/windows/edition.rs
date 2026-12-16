use std::ptr;
use std::sync::OnceLock;

use seamora_core::os_hotkeys::WindowsEdition;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
};

fn to_wide_z(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Detect Windows 10 vs Windows 11 from `CurrentBuildNumber >= 22000`. Falls back to Windows 11.
pub fn current_windows_edition() -> WindowsEdition {
    static EDITION: OnceLock<WindowsEdition> = OnceLock::new();
    *EDITION.get_or_init(|| {
        let subkey = to_wide_z("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion");
        let value = to_wide_z("CurrentBuildNumber");
        let mut hkey: HKEY = ptr::null_mut();
        let rc =
            unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, subkey.as_ptr(), 0, KEY_READ, &mut hkey) };
        if rc != ERROR_SUCCESS || hkey.is_null() {
            return WindowsEdition::Windows11;
        }
        let mut bytes: u32 = 0;
        let rc_len = unsafe {
            RegQueryValueExW(
                hkey,
                value.as_ptr(),
                ptr::null(),
                ptr::null_mut(),
                ptr::null_mut(),
                &mut bytes,
            )
        };
        let mut edition = WindowsEdition::Windows11;
        if rc_len == ERROR_SUCCESS && bytes >= 2 {
            let mut buf = vec![0u16; (bytes as usize).div_ceil(2)];
            let rc_data = unsafe {
                RegQueryValueExW(
                    hkey,
                    value.as_ptr(),
                    ptr::null(),
                    ptr::null_mut(),
                    buf.as_mut_ptr().cast::<u8>(),
                    &mut bytes,
                )
            };
            if rc_data == ERROR_SUCCESS {
                while buf.last() == Some(&0) {
                    buf.pop();
                }
                if let Ok(s) = String::from_utf16(&buf)
                    && let Ok(build) = s.trim().parse::<u32>()
                {
                    edition = if build >= 22000 {
                        WindowsEdition::Windows11
                    } else {
                        WindowsEdition::Windows10
                    };
                }
            }
        }
        unsafe { RegCloseKey(hkey) };
        edition
    })
}

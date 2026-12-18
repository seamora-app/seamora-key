/// Detect competing Vietnamese input methods currently running or active on the system (P1.3).
/// Called on-demand (at startup and when opening the Control Panel — never polled continuously).
pub fn detect_competing_imes() -> Vec<String> {
    #[cfg(target_os = "macos")]
    {
        detect_competing_imes_macos()
    }
    #[cfg(target_os = "windows")]
    {
        detect_competing_imes_windows()
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Vec::new()
    }
}

#[cfg(target_os = "macos")]
fn detect_competing_imes_macos() -> Vec<String> {
    use objc2_app_kit::NSWorkspace;

    const COMPETING_BUNDLES: &[(&str, &str)] = &[
        ("org.tuyenvm.openkey", "OpenKey"),
        ("com.lamquangminh.evkey", "EVKey"),
        ("com.trankynam.gotiengviet", "GoTiengViet"),
        ("com.phtv", "PHTV"),
    ];

    let mut found = Vec::new();
    let workspace = NSWorkspace::sharedWorkspace();
    for app in workspace.runningApplications().iter() {
        let Some(bundle) = app.bundleIdentifier().map(|s| s.to_string()) else {
            continue;
        };
        let low = bundle.to_ascii_lowercase();
        for &(prefix, label) in COMPETING_BUNDLES {
            if low.starts_with(prefix) && !found.iter().any(|s| s == label) {
                found.push(label.to_string());
            }
        }
    }
    if crate::macos::context::is_apple_vietnamese_ime_active_on_main_thread() {
        found.push("macOS Vietnamese Telex/VNI".to_string());
    }
    found
}

#[cfg(target_os = "windows")]
fn detect_competing_imes_windows() -> Vec<String> {
    use std::mem::size_of;

    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayout;

    const COMPETING_EXES: &[(&str, &str)] = &[
        ("unikeynt.exe", "UniKey"),
        ("unikey.exe", "UniKey"),
        ("evkey64.exe", "EVKey"),
        ("evkey32.exe", "EVKey"),
        ("evkey.exe", "EVKey"),
        ("openkey64.exe", "OpenKey"),
        ("openkey32.exe", "OpenKey"),
        ("openkey.exe", "OpenKey"),
        ("gotiengviet.exe", "GoTiengViet"),
    ];

    let mut found = Vec::new();
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap != INVALID_HANDLE_VALUE && !snap.is_null() {
        let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        if unsafe { Process32FirstW(snap, &mut entry) } != 0 {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]).to_ascii_lowercase();
                for &(exe, label) in COMPETING_EXES {
                    if name == exe && !found.iter().any(|s| s == label) {
                        found.push(label.to_string());
                    }
                }
                if unsafe { Process32NextW(snap, &mut entry) } == 0 {
                    break;
                }
            }
        }
        unsafe {
            CloseHandle(snap);
        }
    }

    let hkl = unsafe { GetKeyboardLayout(0) } as usize;
    let primary_lang = (hkl & 0x03FF) as u16;
    if primary_lang == 0x002A {
        found.push("Windows Vietnamese Keyboard/IME".to_string());
    }
    found
}

#[cfg(target_os = "windows")]
fn read_personalize_dword(value_name: &str) -> Option<u32> {
    use std::ptr;
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
    };
    let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let val_name: Vec<u16> = value_name
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut hkey: HKEY = ptr::null_mut();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) }
        != ERROR_SUCCESS
        || hkey.is_null()
    {
        return None;
    }
    let mut value: u32 = 1;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let rc = unsafe {
        RegQueryValueExW(
            hkey,
            val_name.as_ptr(),
            ptr::null(),
            ptr::null_mut(),
            (&mut value as *mut u32).cast::<u8>(),
            &mut size,
        )
    };
    unsafe {
        RegCloseKey(hkey);
    }
    (rc == ERROR_SUCCESS).then_some(value)
}

/// Detect whether the OS currently uses Dark Mode for application windows (`ThemeMode::System`, P2.2).
pub fn is_system_dark_mode() -> bool {
    #[cfg(target_os = "macos")]
    {
        use objc2_foundation::{NSString, NSUserDefaults};
        let defaults = NSUserDefaults::standardUserDefaults();
        let key = NSString::from_str("AppleInterfaceStyle");
        defaults
            .stringForKey(&key)
            .is_some_and(|val| val.to_string().eq_ignore_ascii_case("Dark"))
    }
    #[cfg(target_os = "windows")]
    {
        read_personalize_dword("AppsUseLightTheme") == Some(0)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        false
    }
}

/// Detect whether the OS taskbar / shell chrome uses a dark background so monochrome system-tray
/// icons stay high-contrast on Windows (where `AppsUseLightTheme=1` often coexists with a dark
/// `SystemUsesLightTheme=0` taskbar).
pub fn is_system_taskbar_dark() -> bool {
    #[cfg(target_os = "windows")]
    {
        // Windows 10/11 default to a dark taskbar when `SystemUsesLightTheme` is 0 or absent.
        read_personalize_dword("SystemUsesLightTheme").unwrap_or(0) == 0
    }
    #[cfg(not(target_os = "windows"))]
    {
        is_system_dark_mode()
    }
}

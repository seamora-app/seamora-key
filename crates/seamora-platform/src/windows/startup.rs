use std::fs;
use std::io;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::ptr;

use seamora_core::i18n::PRODUCT_NAME;
use seamora_core::settings::StartupAdapter;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegCreateKeyExW,
    RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};

const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn to_wide_z(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn task_name_for(slug: &str) -> String {
    if slug.eq_ignore_ascii_case("seamora-key-pro") {
        "SeamoraKeyProAutostart".to_string()
    } else {
        "SeamoraKeyAutostart".to_string()
    }
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Build a Task Scheduler 1.2 XML definition for UAC-free elevated autostart at logon.
/// Explicitly disables battery restrictions (`DisallowStartIfOnBatteries=false`,
/// `StopIfGoingOnBatteries=false`) and removes the default 72-hour `ExecutionTimeLimit` (`PT0S`)
/// so the typing engine is never terminated on laptops or long-running desktops.
pub fn build_elevated_task_xml(exe_path: &str, args: &str) -> String {
    let cmd = xml_escape(exe_path);
    let arguments = xml_escape(args);
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\r\n\
<Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\r\n\
  <Triggers>\r\n\
    <LogonTrigger>\r\n\
      <Enabled>true</Enabled>\r\n\
    </LogonTrigger>\r\n\
  </Triggers>\r\n\
  <Principals>\r\n\
    <Principal id=\"Author\">\r\n\
      <LogonType>InteractiveToken</LogonType>\r\n\
      <RunLevel>HighestAvailable</RunLevel>\r\n\
    </Principal>\r\n\
  </Principals>\r\n\
  <Settings>\r\n\
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>\r\n\
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>\r\n\
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>\r\n\
    <AllowHardTerminate>true</AllowHardTerminate>\r\n\
    <StartWhenAvailable>true</StartWhenAvailable>\r\n\
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>\r\n\
    <AllowStartOnDemand>true</AllowStartOnDemand>\r\n\
    <Enabled>true</Enabled>\r\n\
    <Hidden>false</Hidden>\r\n\
    <RunOnlyIfIdle>false</RunOnlyIfIdle>\r\n\
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>\r\n\
    <Priority>7</Priority>\r\n\
  </Settings>\r\n\
  <Actions Context=\"Author\">\r\n\
    <Exec>\r\n\
      <Command>{cmd}</Command>\r\n\
      <Arguments>{arguments}</Arguments>\r\n\
    </Exec>\r\n\
  </Actions>\r\n\
</Task>\r\n"
    )
}

fn encode_utf16le_with_bom(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(2 + text.len() * 2);
    bytes.extend_from_slice(&[0xFF, 0xFE]);
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

fn query_scheduled_task_xml(task_name: &str) -> Option<String> {
    let out = Command::new("schtasks.exe")
        .args(["/Query", "/TN", task_name, "/XML"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn scheduled_task_matches(task_name: &str, exe_path: &str) -> bool {
    let Some(xml) = query_scheduled_task_xml(task_name) else {
        return false;
    };
    let expected_cmd = format!("<Command>{}</Command>", xml_escape(exe_path));
    let low = xml.to_ascii_lowercase();
    low.contains(&expected_cmd.to_ascii_lowercase())
        && low.contains("<runlevel>highestavailable</runlevel>")
        && low.contains("<executiontimelimit>pt0s</executiontimelimit>")
        && low.contains("<disallowstartifonbatteries>false</disallowstartifonbatteries>")
        && low.contains("<stopifgoingonbatteries>false</stopifgoingonbatteries>")
}

fn query_scheduled_task_exists(task_name: &str) -> bool {
    Command::new("schtasks.exe")
        .args(["/Query", "/TN", task_name])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .is_ok_and(|out| out.status.success())
}

fn delete_scheduled_task(task_name: &str) {
    if !query_scheduled_task_exists(task_name) {
        return;
    }
    let _ = Command::new("schtasks.exe")
        .args(["/Delete", "/TN", task_name, "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
}

fn create_elevated_scheduled_task(task_name: &str, exe_path: &str, args: &str) -> io::Result<()> {
    let xml = build_elevated_task_xml(exe_path, args);
    let tmp_path = std::env::temp_dir().join(format!(
        "seamora-task-{}-{}.xml",
        task_name,
        std::process::id()
    ));
    fs::write(&tmp_path, encode_utf16le_with_bom(&xml))?;
    let output = Command::new("schtasks.exe")
        .args(["/Create", "/TN", task_name, "/XML"])
        .arg(&tmp_path)
        .arg("/F")
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    let _ = fs::remove_file(&tmp_path);
    let output = output?;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            if stderr.is_empty() {
                "Failed to register elevated Task Scheduler startup (Administrator privileges required)."
                    .to_string()
            } else {
                stderr
            },
        ))
    }
}

/// Manages Current-User Windows Startup via `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`,
/// optionally removing the sibling edition's Run value when enabling so Lite & Pro never both autostart.
#[derive(Debug, Clone, Copy)]
pub struct WindowsStartup {
    value_name: &'static str,
    sibling_value_name: Option<&'static str>,
}

impl Default for WindowsStartup {
    fn default() -> Self {
        Self {
            value_name: PRODUCT_NAME,
            sibling_value_name: None,
        }
    }
}

impl WindowsStartup {
    pub const fn for_edition(value_name: &'static str, sibling_value_name: &'static str) -> Self {
        Self {
            value_name,
            sibling_value_name: Some(sibling_value_name),
        }
    }

    fn read_value(name: &str) -> Option<String> {
        let subkey = to_wide_z(RUN_SUBKEY);
        let value_name = to_wide_z(name);
        let mut hkey: HKEY = ptr::null_mut();
        let rc =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) };
        if rc != ERROR_SUCCESS || hkey.is_null() {
            return None;
        }
        let mut bytes: u32 = 0;
        let rc_len = unsafe {
            RegQueryValueExW(
                hkey,
                value_name.as_ptr(),
                ptr::null(),
                ptr::null_mut(),
                ptr::null_mut(),
                &mut bytes,
            )
        };
        if rc_len != ERROR_SUCCESS || bytes < 2 {
            unsafe { RegCloseKey(hkey) };
            return None;
        }
        let mut buf = vec![0u16; (bytes as usize).div_ceil(2)];
        let rc_data = unsafe {
            RegQueryValueExW(
                hkey,
                value_name.as_ptr(),
                ptr::null(),
                ptr::null_mut(),
                buf.as_mut_ptr().cast::<u8>(),
                &mut bytes,
            )
        };
        unsafe { RegCloseKey(hkey) };
        if rc_data != ERROR_SUCCESS {
            return None;
        }
        while buf.last() == Some(&0) {
            buf.pop();
        }
        String::from_utf16(&buf).ok()
    }
}

impl StartupAdapter for WindowsStartup {
    fn is_enabled(&self) -> bool {
        Self::read_value(self.value_name).is_some()
            || query_scheduled_task_exists(&task_name_for(self.value_name))
    }

    fn set_enabled(&self, enabled: bool) -> io::Result<()> {
        let subkey = to_wide_z(RUN_SUBKEY);
        let value_name = to_wide_z(self.value_name);
        let mut hkey: HKEY = ptr::null_mut();
        let rc = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                ptr::null(),
                0,
                KEY_READ | KEY_SET_VALUE,
                ptr::null(),
                &mut hkey,
                ptr::null_mut(),
            )
        };
        if rc != ERROR_SUCCESS {
            return Err(io::Error::from_raw_os_error(rc as i32));
        }

        let result = if enabled {
            let exe = std::env::current_exe()?;
            let command = format!("\"{}\" --tray", exe.to_string_lossy());
            let already_matches = Self::read_value(self.value_name)
                .is_some_and(|existing| existing.eq_ignore_ascii_case(&command));
            let write_res = if already_matches {
                Ok(())
            } else {
                let wide = to_wide_z(&command);
                let byte_len = (wide.len() * 2) as u32;
                let set_rc = unsafe {
                    RegSetValueExW(
                        hkey,
                        value_name.as_ptr(),
                        0,
                        REG_SZ,
                        wide.as_ptr().cast::<u8>(),
                        byte_len,
                    )
                };
                if set_rc == ERROR_SUCCESS {
                    Ok(())
                } else {
                    Err(io::Error::from_raw_os_error(set_rc as i32))
                }
            };
            if write_res.is_ok()
                && let Some(sibling) = self.sibling_value_name
            {
                let sibling_wide = to_wide_z(sibling);
                let _ = unsafe { RegDeleteValueW(hkey, sibling_wide.as_ptr()) };
            }
            write_res
        } else {
            let del_rc = unsafe { RegDeleteValueW(hkey, value_name.as_ptr()) };
            // Ignore ERROR_FILE_NOT_FOUND (2) when already absent.
            if del_rc == ERROR_SUCCESS || del_rc == 2 {
                Ok(())
            } else {
                Err(io::Error::from_raw_os_error(del_rc as i32))
            }
        };

        unsafe { RegCloseKey(hkey) };
        result
    }

    fn set_enabled_with_elevation(&self, enabled: bool, run_as_admin: bool) -> io::Result<()> {
        let own_task = task_name_for(self.value_name);
        if enabled && run_as_admin {
            let exe = std::env::current_exe()?;
            let exe_str = exe.to_string_lossy();
            if !scheduled_task_matches(&own_task, &exe_str) {
                create_elevated_scheduled_task(&own_task, &exe_str, "--tray")?;
            }
            if let Some(sibling) = self.sibling_value_name {
                delete_scheduled_task(&task_name_for(sibling));
            }
            // Remove HKCU Run entry so Windows does not launch a second non-elevated instance.
            let _ = self.set_enabled(false);
            Ok(())
        } else {
            delete_scheduled_task(&own_task);
            self.set_enabled(enabled)
        }
    }
}

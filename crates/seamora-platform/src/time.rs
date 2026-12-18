use seamora_core::model::DateTimeSnapshot;

/// Read current local civil date and time for dynamic macro token expansion (`{date_vi}`, `{HH}:{mm}`, P1.4).
pub fn current_local_datetime() -> DateTimeSnapshot {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::Foundation::SYSTEMTIME;
        use windows_sys::Win32::System::SystemInformation::GetLocalTime;
        let mut st: SYSTEMTIME = unsafe { std::mem::zeroed() };
        unsafe {
            GetLocalTime(&mut st);
        }
        DateTimeSnapshot {
            year: st.wYear as i32,
            month: st.wMonth as u8,
            day: st.wDay as u8,
            hour: st.wHour as u8,
            minute: st.wMinute as u8,
        }
    }

    #[cfg(target_os = "macos")]
    {
        let mut raw: libc::time_t = 0;
        unsafe {
            libc::time(&mut raw);
        }
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        let res = unsafe { libc::localtime_r(&raw, &mut tm) };
        if !res.is_null() {
            DateTimeSnapshot {
                year: tm.tm_year + 1900,
                month: (tm.tm_mon + 1) as u8,
                day: tm.tm_mday as u8,
                hour: tm.tm_hour as u8,
                minute: tm.tm_min as u8,
            }
        } else {
            DateTimeSnapshot::from_unix_secs_offset(raw, 0)
        }
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        DateTimeSnapshot::from_unix_secs_offset(secs, 0)
    }
}

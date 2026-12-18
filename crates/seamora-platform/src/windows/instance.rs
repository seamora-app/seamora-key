use std::io;
use std::ptr;

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, GetLastError, HANDLE,
};
use windows_sys::Win32::System::Threading::CreateMutexW;

const MUTEX_NAME: &str = "Local\\vn.key.seamora.app.2026\0";

/// Single-instance guard backed by a Win32 named mutex.
pub struct SingleInstanceGuard {
    handle: HANDLE,
}

unsafe impl Send for SingleInstanceGuard {}
unsafe impl Sync for SingleInstanceGuard {}

impl SingleInstanceGuard {
    /// Returns `Ok(Some(guard))` if acquired, `Ok(None)` if another instance is already running
    /// (including when an elevated Administrator instance owns the mutex and a non-elevated launch
    /// receives `ERROR_ACCESS_DENIED`).
    pub fn acquire() -> io::Result<Option<Self>> {
        let wide: Vec<u16> = MUTEX_NAME.encode_utf16().collect();
        let handle = unsafe { CreateMutexW(ptr::null(), 1, wide.as_ptr()) };
        if handle.is_null() {
            let err = unsafe { GetLastError() };
            if err == ERROR_ACCESS_DENIED {
                return Ok(None);
            }
            return Err(io::Error::from_raw_os_error(err as i32));
        }
        let err = unsafe { GetLastError() };
        if err == ERROR_ALREADY_EXISTS {
            unsafe {
                CloseHandle(handle);
            }
            return Ok(None);
        }
        Ok(Some(Self { handle }))
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                CloseHandle(self.handle);
            }
            self.handle = ptr::null_mut();
        }
    }
}

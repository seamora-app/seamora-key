use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;

use crate::paths;

/// Single-instance guard backed by `flock(LOCK_EX | LOCK_NB)` on macOS.
pub struct SingleInstanceGuard {
    _file: File,
}

impl SingleInstanceGuard {
    /// Returns `Ok(Some(guard))` if this process acquired the exclusive lock,
    /// `Ok(None)` if another `seamora-key` instance already holds it.
    pub fn acquire() -> io::Result<Option<Self>> {
        let path = paths::lock_file_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&path)?;
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if rc == 0 {
            Ok(Some(Self { _file: file }))
        } else {
            let err = io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EWOULDBLOCK) {
                Ok(None)
            } else {
                Err(err)
            }
        }
    }
}

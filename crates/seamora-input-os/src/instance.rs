#![allow(unsafe_code)]

//! Single-instance process lock per user login session.
//!
//! - macOS: non-blocking exclusive `flock` on `<DARWIN_USER_TEMP_DIR>/app.seamora.key/<name>.lock`
//!   inside a verified `0700` user-owned directory, opened with `O_NOFOLLOW` and `0600` mode.
//! - Windows: named mutex `Local\app.seamora.key.<name>` (`ERROR_ALREADY_EXISTS` => `Ok(None)`).

use std::fmt;
use std::io;

#[cfg(target_os = "macos")]
use std::path::Path;

/// Guard holding the single-instance lock for the lifetime of this process.
///
/// Dropping the guard releases the lock so another instance can acquire it.
pub struct InstanceLock {
    #[cfg(target_os = "macos")]
    _fd: std::os::fd::OwnedFd,
    #[cfg(target_os = "windows")]
    _handle: win_impl::OwnedMutex,
}

impl fmt::Debug for InstanceLock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InstanceLock").finish_non_exhaustive()
    }
}

impl InstanceLock {
    /// Attempt to acquire the named single-instance lock without blocking.
    ///
    /// Returns `Ok(Some(lock))` if acquired, or `Ok(None)` if another instance already holds it.
    pub fn acquire(name: &str) -> io::Result<Option<Self>> {
        validate_lock_name(name)?;

        #[cfg(target_os = "macos")]
        {
            let dir = mac_impl::default_lock_dir()?;
            Self::acquire_in_dir(&dir, name)
        }

        #[cfg(target_os = "windows")]
        {
            win_impl::acquire(name).map(|opt| opt.map(|handle| Self { _handle: handle }))
        }

        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "instance lock unsupported on this platform",
            ))
        }
    }

    /// Acquire the named lock inside a caller-supplied private `0700` directory (for tests).
    #[cfg(target_os = "macos")]
    #[doc(hidden)]
    pub fn acquire_in_dir(dir: &Path, name: &str) -> io::Result<Option<Self>> {
        validate_lock_name(name)?;
        mac_impl::acquire_in_dir(dir, name).map(|opt| opt.map(|fd| Self { _fd: fd }))
    }
}

fn validate_lock_name(name: &str) -> io::Result<()> {
    if name.is_empty()
        || name.len() > 64
        || name == "."
        || name == ".."
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid instance lock name",
        ));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
mod mac_impl {
    use std::ffi::{CString, OsString};
    use std::io;
    use std::mem::MaybeUninit;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::path::{Path, PathBuf};
    use std::ptr;

    const LOCK_DIR_NAME: &str = "app.seamora.key";
    const CS_DARWIN_USER_TEMP_DIR: libc::c_int = 65_537;

    pub(super) fn default_lock_dir() -> io::Result<PathBuf> {
        // SAFETY: Querying required length with NULL buffer and 0 length is defined by POSIX `confstr`.
        let required = unsafe { libc::confstr(CS_DARWIN_USER_TEMP_DIR, ptr::null_mut(), 0) };
        if required == 0 || required > 4096 {
            return Err(io::Error::other(
                "unable to resolve user temporary directory",
            ));
        }

        let mut buf = vec![0u8; required];
        // SAFETY: `buf` has `required` writable bytes matching the length argument passed to `confstr`.
        let written = unsafe {
            libc::confstr(
                CS_DARWIN_USER_TEMP_DIR,
                buf.as_mut_ptr().cast::<libc::c_char>(),
                buf.len(),
            )
        };
        if written == 0 || written > buf.len() {
            return Err(io::Error::other("unable to read user temporary directory"));
        }
        buf.truncate(written.saturating_sub(1));
        if buf.is_empty() {
            return Err(io::Error::other("user temporary directory is empty"));
        }

        Ok(PathBuf::from(OsString::from_vec(buf)).join(LOCK_DIR_NAME))
    }

    pub(super) fn acquire_in_dir(dir: &Path, name: &str) -> io::Result<Option<OwnedFd>> {
        // SAFETY: `geteuid` has no preconditions and cannot fail.
        let euid = unsafe { libc::geteuid() };
        ensure_private_dir(dir, euid)?;

        let lock_path = dir.join(format!("{name}.lock"));
        let lock_c = path_to_cstring(&lock_path)?;

        let flags = libc::O_RDWR | libc::O_CREAT | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        // SAFETY: `lock_c` is a valid NUL-terminated path and `mode` is provided for `O_CREAT`.
        let raw_fd = unsafe { libc::open(lock_c.as_ptr(), flags, 0o600 as libc::c_uint) };
        if raw_fd < 0 {
            let err = io::Error::last_os_error();
            return Err(io::Error::new(
                err.kind(),
                "failed to open instance lock file",
            ));
        }
        // SAFETY: `raw_fd` is a newly opened non-negative file descriptor owned by us.
        let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };

        let st = fstat_fd(fd.as_raw_fd())?;
        if (st.st_mode & libc::S_IFMT) != libc::S_IFREG
            || st.st_uid != euid
            || (st.st_mode & 0o077) != 0
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "instance lock file failed ownership or permission verification",
            ));
        }
        if (st.st_mode & 0o777) != 0o600 {
            // SAFETY: `fd` is a valid owned regular file descriptor belonging to `euid`.
            if unsafe { libc::fchmod(fd.as_raw_fd(), 0o600) } != 0 {
                return Err(io::Error::new(
                    io::Error::last_os_error().kind(),
                    "failed to tighten instance lock permissions",
                ));
            }
        }

        loop {
            // SAFETY: `fd` is a valid open file descriptor.
            let rc = unsafe { libc::flock(fd.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
            if rc == 0 {
                return Ok(Some(fd));
            }
            let err = io::Error::last_os_error();
            match err.raw_os_error() {
                Some(libc::EINTR) => continue,
                Some(libc::EWOULDBLOCK) => return Ok(None),
                _ => {
                    return Err(io::Error::new(err.kind(), "failed to lock instance file"));
                }
            }
        }
    }

    fn path_to_cstring(path: &Path) -> io::Result<CString> {
        CString::new(path.as_os_str().as_bytes())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains interior NUL"))
    }

    fn lstat_path(path: &CString) -> io::Result<libc::stat> {
        let mut st = MaybeUninit::<libc::stat>::uninit();
        // SAFETY: `path` is NUL-terminated and `st` is writable `libc::stat` storage.
        if unsafe { libc::lstat(path.as_ptr(), st.as_mut_ptr()) } != 0 {
            return Err(io::Error::new(
                io::Error::last_os_error().kind(),
                "failed to inspect lock directory",
            ));
        }
        // SAFETY: `lstat` succeeded and initialized `st`.
        Ok(unsafe { st.assume_init() })
    }

    fn fstat_fd(fd: libc::c_int) -> io::Result<libc::stat> {
        let mut st = MaybeUninit::<libc::stat>::uninit();
        // SAFETY: `fd` is a valid open descriptor and `st` is writable `libc::stat` storage.
        if unsafe { libc::fstat(fd, st.as_mut_ptr()) } != 0 {
            return Err(io::Error::new(
                io::Error::last_os_error().kind(),
                "failed to inspect instance lock file",
            ));
        }
        // SAFETY: `fstat` succeeded and initialized `st`.
        Ok(unsafe { st.assume_init() })
    }

    fn ensure_private_dir(dir: &Path, euid: libc::uid_t) -> io::Result<()> {
        let dir_c = path_to_cstring(dir)?;
        // SAFETY: `dir_c` is a valid NUL-terminated path.
        if unsafe { libc::mkdir(dir_c.as_ptr(), 0o700) } != 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() != Some(libc::EEXIST) {
                return Err(io::Error::new(
                    err.kind(),
                    "failed to create lock directory",
                ));
            }
        }

        let st = lstat_path(&dir_c)?;
        if (st.st_mode & libc::S_IFMT) != libc::S_IFDIR {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "lock directory is not a real directory",
            ));
        }
        if st.st_uid != euid || (st.st_mode & 0o077) != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "lock directory has unsafe ownership or permissions",
            ));
        }
        Ok(())
    }
}

#[cfg(target_os = "windows")]
mod win_impl {
    use std::io;
    use std::ptr;

    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::System::Threading::CreateMutexW;

    pub(super) struct OwnedMutex(HANDLE);

    // SAFETY: The mutex is created with `bInitialOwner = 0` (not owned by any thread), so closing
    // the kernel handle from another thread via `CloseHandle` is thread-safe.
    unsafe impl Send for OwnedMutex {}

    impl Drop for OwnedMutex {
        fn drop(&mut self) {
            // SAFETY: `self.0` is a valid non-null, non-INVALID_HANDLE_VALUE mutex handle.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    pub(super) fn acquire(name: &str) -> io::Result<Option<OwnedMutex>> {
        let full = format!("Local\\app.seamora.key.{name}");
        let mut wide: Vec<u16> = full.encode_utf16().collect();
        wide.push(0);

        // SAFETY: `wide` is a valid NUL-terminated UTF-16 string; `bInitialOwner = 0` avoids
        // thread affinity while still keeping the named kernel object alive until `CloseHandle`.
        let raw = unsafe { CreateMutexW(ptr::null(), 0, wide.as_ptr()) };
        if raw.is_null() || raw == INVALID_HANDLE_VALUE {
            // SAFETY: `GetLastError` reads the calling thread's last Win32 error code.
            let err = unsafe { GetLastError() };
            return Err(io::Error::new(
                io::Error::from_raw_os_error(err as i32).kind(),
                "failed to create instance mutex",
            ));
        }
        let guard = OwnedMutex(raw);
        // SAFETY: `GetLastError` immediately follows `CreateMutexW` to detect `ERROR_ALREADY_EXISTS`.
        let err = unsafe { GetLastError() };
        if err == ERROR_ALREADY_EXISTS {
            drop(guard);
            Ok(None)
        } else {
            Ok(Some(guard))
        }
    }
}

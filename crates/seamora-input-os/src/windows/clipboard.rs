//! Win32 `OpenClipboard` implementation of [`seamora_host_policy::clipboard::ClipboardBackend`].
//!
//! Security & privacy invariants:
//! - Owns a dedicated message-only window (`HWND_MESSAGE`) bound to the owning thread so
//!   `OpenClipboard(owner_hwnd)` + `EmptyClipboard()` always assigns a valid clipboard owner HWND
//!   before `SetClipboardData` (`MF-02`).
//! - Enumerates format IDs/names with `SetLastError(0)` / `GetLastError()` error checking (`SF-02`)
//!   BEFORE calling `GetClipboardData` on user payloads so concealed / password-manager payloads
//!   (`ExcludeClipboardContentFromMonitorProcessing`, `Clipboard Viewer Ignore`, 1Password,
//!   Bitwarden, KeePass, `CanIncludeInClipboardHistory == 0`) are refused fail-closed (`SF-03`).
//! - Pre-allocates all new and rollback `HGLOBAL` buffers before `OpenClipboard(owner_hwnd)`,
//!   writes OS Privacy Markers + Private Transaction Marker **BEFORE** `CF_UNICODETEXT`, and
//!   rolls back the prior snapshot in the **same `OpenClipboard` session** if any write step
//!   fails after `EmptyClipboard()` (`MF-02`).
//! - Holds `OpenClipboard` continuously across `(ClipboardVersion, tx_marker)` verification and
//!   restoration so there is zero TOCTOU clobber window.

use std::fmt;
use std::mem::size_of;
use std::ptr;
use std::sync::OnceLock;
use std::thread;
use std::time::Duration;

use seamora_host_policy::clipboard::{
    ClipboardBackend, ClipboardBackupError, ClipboardItem, ClipboardRestoreStatus,
    ClipboardSnapshot, ClipboardTransaction, ClipboardVersion, ClipboardWriteError,
    TRANSACTION_MARKER_FORMAT_WINDOWS, is_concealed_or_excluded_clipboard_format,
    is_unpreservable_clipboard_format_name,
};
use windows_sys::Win32::Foundation::{
    ERROR_SUCCESS, GetLastError, GlobalFree, HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, SetLastError,
    WPARAM,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData,
    GetClipboardFormatNameW, GetClipboardSequenceNumber, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows_sys::Win32::System::Ole::{
    CF_BITMAP, CF_DIB, CF_DIBV5, CF_HDROP, CF_PALETTE, CF_UNICODETEXT,
};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, HWND_MESSAGE, PostMessageW, RegisterClassExW,
    WM_CLOSE, WNDCLASSEXW,
};

const CF_TEXT_FMT: u32 = 1;
const CF_SYLK_FMT: u32 = 4;
const CF_DIF_FMT: u32 = 5;
const CF_TIFF_FMT: u32 = 6;
const CF_OEMTEXT_FMT: u32 = 7;
const CF_RIFF_FMT: u32 = 11;
const CF_WAVE_FMT: u32 = 12;
const CF_LOCALE_FMT: u32 = 16;

const OPEN_RETRY_ATTEMPTS: usize = 3;
const OPEN_RETRY_DELAY: Duration = Duration::from_millis(2);
const STD_FORMAT_PREFIX: &str = "#std:";
const INTERNAL_ROLLBACK_MAX_BYTES: usize = 16 * 1024 * 1024;

struct RegisteredFormats {
    exclude_monitor: u32,
    can_include_history: u32,
    can_upload_cloud: u32,
    viewer_ignore: u32,
    tx_marker: u32,
}

fn register_format(name: &str) -> u32 {
    let mut wide: Vec<u16> = name.encode_utf16().collect();
    wide.push(0);
    // SAFETY: `wide` is a valid NUL-terminated UTF-16 string.
    unsafe { RegisterClipboardFormatW(wide.as_ptr()) }
}

fn registered_formats() -> &'static RegisteredFormats {
    static FORMATS: OnceLock<RegisteredFormats> = OnceLock::new();
    FORMATS.get_or_init(|| RegisteredFormats {
        exclude_monitor: register_format("ExcludeClipboardContentFromMonitorProcessing"),
        can_include_history: register_format("CanIncludeInClipboardHistory"),
        can_upload_cloud: register_format("CanUploadToCloudClipboard"),
        viewer_ignore: register_format("Clipboard Viewer Ignore"),
        tx_marker: register_format(TRANSACTION_MARKER_FORMAT_WINDOWS),
    })
}

unsafe extern "system" fn clipboard_owner_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: Forwarding all messages to `DefWindowProcW` satisfies the Win32 `WNDPROC` contract.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn clipboard_owner_class_atom() -> u16 {
    static CLASS_ATOM: OnceLock<u16> = OnceLock::new();
    *CLASS_ATOM.get_or_init(|| {
        let mut class_name: Vec<u16> = "SeamoraVoiceClipboardOwner".encode_utf16().collect();
        class_name.push(0);
        // SAFETY: Passing null returns the HMODULE of the current executable.
        let hinstance = unsafe { GetModuleHandleW(ptr::null()) };
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(clipboard_owner_wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: ptr::null_mut(),
            hCursor: ptr::null_mut(),
            hbrBackground: ptr::null_mut(),
            lpszMenuName: ptr::null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: ptr::null_mut(),
        };
        // SAFETY: `wc` is a properly sized `WNDCLASSEXW` with valid wndproc and NUL-terminated name.
        unsafe { RegisterClassExW(&wc) }
    })
}

/// Thread-affine message-only window (`HWND_MESSAGE`) required as a valid Win32 clipboard owner
/// whenever `EmptyClipboard()` + `SetClipboardData()` are executed.
struct ClipboardOwnerWindow {
    hwnd: HWND,
    creator_tid: u32,
}

// SAFETY: `WindowsClipboardBackend` may be moved between threads; `ensure_owner_hwnd` verifies
// `GetCurrentThreadId() == creator_tid` before reusing `hwnd`, and `Drop` only calls
// `DestroyWindow` directly on `creator_tid` (posting `WM_CLOSE` otherwise).
unsafe impl Send for ClipboardOwnerWindow {}

impl ClipboardOwnerWindow {
    fn create_for_current_thread() -> Option<Self> {
        let atom = clipboard_owner_class_atom();
        if atom == 0 {
            return None;
        }
        // SAFETY: Passing null returns the HMODULE of the current executable.
        let hinstance = unsafe { GetModuleHandleW(ptr::null()) };
        // SAFETY: `atom as usize as *const u16` is the documented `MAKEINTATOM` class identifier,
        // and `HWND_MESSAGE` creates an invisible message-only window owned by the current thread.
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                atom as usize as *const u16,
                ptr::null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                ptr::null_mut(),
                hinstance,
                ptr::null_mut(),
            )
        };
        if hwnd.is_null() {
            return None;
        }
        // SAFETY: `GetCurrentThreadId` has no preconditions.
        let creator_tid = unsafe { GetCurrentThreadId() };
        Some(Self { hwnd, creator_tid })
    }
}

impl Drop for ClipboardOwnerWindow {
    fn drop(&mut self) {
        if self.hwnd.is_null() {
            return;
        }
        // SAFETY: `GetCurrentThreadId` has no preconditions.
        let cur_tid = unsafe { GetCurrentThreadId() };
        if cur_tid == self.creator_tid {
            // SAFETY: `self.hwnd` was created on this exact thread and is destroyed once on drop.
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
        } else {
            // SAFETY: `PostMessageW(WM_CLOSE)` safely requests destruction across threads without
            // violating `DestroyWindow` thread affinity.
            unsafe {
                let _ = PostMessageW(self.hwnd, WM_CLOSE, 0, 0);
            }
        }
    }
}

/// RAII guard closing the Win32 clipboard via `CloseClipboard` on drop.
struct OpenClipboardGuard;

impl OpenClipboardGuard {
    fn open_for_read() -> Option<Self> {
        Self::open_with_hwnd(ptr::null_mut())
    }

    fn open_with_owner(owner_hwnd: HWND) -> Option<Self> {
        if owner_hwnd.is_null() {
            return None;
        }
        Self::open_with_hwnd(owner_hwnd)
    }

    fn open_with_hwnd(hwnd: HWND) -> Option<Self> {
        for attempt in 0..OPEN_RETRY_ATTEMPTS {
            // SAFETY: `hwnd` is either null (read-only inspection) or a live `HWND_MESSAGE` owned
            // by the current thread (mandatory before `EmptyClipboard` + `SetClipboardData`).
            if unsafe { OpenClipboard(hwnd) } != 0 {
                return Some(Self);
            }
            if attempt + 1 < OPEN_RETRY_ATTEMPTS {
                thread::sleep(OPEN_RETRY_DELAY);
            }
        }
        None
    }
}

impl Drop for OpenClipboardGuard {
    fn drop(&mut self) {
        // SAFETY: Balances the successful `OpenClipboard` call in `OpenClipboardGuard`.
        unsafe {
            CloseClipboard();
        }
    }
}

/// RAII guard for an owned `HGLOBAL` that has NOT yet been transferred to `SetClipboardData`.
struct OwnedHGlobal(HGLOBAL);

impl OwnedHGlobal {
    fn alloc_bytes(bytes: &[u8]) -> Option<Self> {
        // Allocate at least 1 byte so `GlobalAlloc(GMEM_MOVEABLE, 0)` edge cases never return null
        // or discarded handles for empty marker payloads.
        let alloc_len = bytes.len().max(1);
        // SAFETY: `GlobalAlloc` allocates `alloc_len` movable heap bytes or returns null.
        let hmem = unsafe { GlobalAlloc(GMEM_MOVEABLE, alloc_len) };
        if hmem.is_null() {
            return None;
        }
        let guard = Self(hmem);
        // SAFETY: `hmem` is a freshly allocated movable handle owned solely by us.
        let dst = unsafe { GlobalLock(hmem) };
        if dst.is_null() {
            return None;
        }
        if !bytes.is_empty() {
            // SAFETY: `dst` points to `alloc_len >= bytes.len()` writable bytes and does not
            // overlap `bytes`.
            unsafe {
                ptr::copy_nonoverlapping(bytes.as_ptr(), dst.cast::<u8>(), bytes.len());
            }
        } else {
            // SAFETY: `alloc_len == 1` writable byte.
            unsafe {
                *dst.cast::<u8>() = 0;
            }
        }
        // SAFETY: Balances the successful `GlobalLock` above.
        unsafe {
            GlobalUnlock(hmem);
        }
        Some(guard)
    }

    fn alloc_utf16_z(text: &str) -> Option<Self> {
        let mut units: Vec<u16> = text.encode_utf16().collect();
        units.push(0);
        let byte_len = units.len().checked_mul(size_of::<u16>())?;
        // SAFETY: `units` is a contiguous slice of `u16` (`plain old data`) valid for `byte_len`.
        let raw_bytes =
            unsafe { std::slice::from_raw_parts(units.as_ptr().cast::<u8>(), byte_len) };
        Self::alloc_bytes(raw_bytes)
    }

    /// Transfer ownership to the OS after a successful `SetClipboardData`.
    fn into_raw_transferred(self) -> HGLOBAL {
        let h = self.0;
        std::mem::forget(self);
        h
    }
}

impl Drop for OwnedHGlobal {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was allocated by `GlobalAlloc` and not transferred to the OS.
            unsafe {
                GlobalFree(self.0);
            }
        }
    }
}

/// RAII guard unlocking a `GlobalLock`ed clipboard handle.
struct GlobalLockGuard(HGLOBAL);

impl Drop for GlobalLockGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: Balances a non-null `GlobalLock` on `self.0`.
            unsafe {
                GlobalUnlock(self.0);
            }
        }
    }
}

fn read_hglobal_bytes_locked(fmt: u32, max_len: usize) -> Result<Vec<u8>, ClipboardBackupError> {
    // SAFETY: Clipboard is currently open on this thread.
    let handle: HANDLE = unsafe { GetClipboardData(fmt) };
    if handle.is_null() {
        return Err(ClipboardBackupError::ReadFailed);
    }
    // SAFETY: `handle` is an `HGLOBAL`-backed format verified by the caller's format allowlist.
    let size = unsafe { GlobalSize(handle) };
    if size > max_len {
        return Err(ClipboardBackupError::SizeLimitExceeded);
    }
    if size == 0 {
        return Ok(Vec::new());
    }
    // SAFETY: `handle` is a valid clipboard `HGLOBAL` while the clipboard remains open.
    let ptr = unsafe { GlobalLock(handle) };
    if ptr.is_null() {
        return Err(ClipboardBackupError::UnpreservableFormat);
    }
    let _unlock = GlobalLockGuard(handle);
    let mut out = vec![0u8; size];
    // SAFETY: `ptr` points to `size` readable bytes for the duration of `_unlock`.
    unsafe {
        ptr::copy_nonoverlapping(ptr.cast::<u8>(), out.as_mut_ptr(), size);
    }
    Ok(out)
}

fn set_clipboard_hglobal_locked(fmt: u32, mem: OwnedHGlobal) -> bool {
    let raw = mem.0;
    // SAFETY: Clipboard is open with a valid owner HWND and emptied on this thread, and `raw` is
    // a movable `HGLOBAL`.
    let res = unsafe { SetClipboardData(fmt, raw) };
    if res.is_null() {
        // `mem` drops here and calls `GlobalFree`.
        false
    } else {
        // Ownership transferred to the OS; MUST NOT call `GlobalFree`.
        let _ = mem.into_raw_transferred();
        true
    }
}

fn query_format_name(fmt: u32) -> Option<String> {
    if fmt < 0xC000 {
        return Some(format!("{STD_FORMAT_PREFIX}{fmt}"));
    }
    let mut buf = [0u16; 256];
    // SAFETY: `buf` has capacity `256` UTF-16 code units.
    let len = unsafe { GetClipboardFormatNameW(fmt, buf.as_mut_ptr(), buf.len() as i32) };
    if len <= 0 {
        return None;
    }
    Some(String::from_utf16_lossy(
        &buf[..(len as usize).min(buf.len())],
    ))
}

fn resolve_format_id_for_restore(format_id: &str) -> Option<u32> {
    if let Some(num) = format_id.strip_prefix(STD_FORMAT_PREFIX) {
        return num.parse::<u32>().ok().filter(|&n| n > 0 && n < 0xC000);
    }
    if format_id.is_empty() {
        return None;
    }
    let id = register_format(format_id);
    (id != 0).then_some(id)
}

fn prepare_restore_buffers(items: &[ClipboardItem]) -> Option<Vec<(u32, OwnedHGlobal)>> {
    let mut prepared = Vec::with_capacity(items.len());
    for item in items {
        let fmt = resolve_format_id_for_restore(&item.format_id)?;
        let mem = OwnedHGlobal::alloc_bytes(&item.bytes)?;
        prepared.push((fmt, mem));
    }
    Some(prepared)
}

fn write_prepared_buffers_locked(prepared: Vec<(u32, OwnedHGlobal)>) -> bool {
    // SAFETY: Clipboard is open with a valid owner HWND on this thread.
    if unsafe { EmptyClipboard() } == 0 {
        return false;
    }
    for (fmt, mem) in prepared {
        if !set_clipboard_hglobal_locked(fmt, mem) {
            return false;
        }
    }
    true
}

fn current_seq_version() -> Result<ClipboardVersion, ClipboardWriteError> {
    // SAFETY: `GetClipboardSequenceNumber` takes no arguments. Returns 0 only if the window
    // station lacks `WINSTA_ACCESSCLIPBOARD`.
    let seq = unsafe { GetClipboardSequenceNumber() };
    if seq == 0 {
        Err(ClipboardWriteError::WriteFailed)
    } else {
        Ok(ClipboardVersion(u64::from(seq)))
    }
}

fn verify_tx_marker_locked(formats: &RegisteredFormats, expected_marker: &str) -> bool {
    if formats.tx_marker == 0 {
        return false;
    }
    let Ok(bytes) = read_hglobal_bytes_locked(formats.tx_marker, expected_marker.len() + 64) else {
        return false;
    };
    let expected = expected_marker.as_bytes();
    bytes.len() >= expected.len() && &bytes[..expected.len()] == expected
}

/// Enumerate and snapshot all formats while the clipboard lock is ALREADY held on this thread.
fn backup_all_formats_locked(
    formats: &RegisteredFormats,
    version: ClipboardVersion,
    max_total_bytes: usize,
) -> Result<ClipboardSnapshot, ClipboardBackupError> {
    let mut raw_formats = Vec::new();
    let mut cur_fmt = 0u32;
    loop {
        // SF-02: Clear thread last-error before `EnumClipboardFormats` so a `0` return caused by a
        // Win32 failure is distinguished from normal end-of-enumeration (`ERROR_SUCCESS`).
        // SAFETY: `SetLastError` and `EnumClipboardFormats` operate on the current thread with the
        // clipboard held open.
        unsafe {
            SetLastError(ERROR_SUCCESS);
        }
        // SAFETY: Clipboard is open on this thread.
        cur_fmt = unsafe { EnumClipboardFormats(cur_fmt) };
        if cur_fmt == 0 {
            // SAFETY: Reads error status set by `EnumClipboardFormats`.
            let err = unsafe { GetLastError() };
            if err != ERROR_SUCCESS {
                return Err(ClipboardBackupError::ReadFailed);
            }
            break;
        }
        raw_formats.push(cur_fmt);
        if raw_formats.len() > 256 {
            return Err(ClipboardBackupError::UnpreservableFormat);
        }
    }

    let has_dib =
        raw_formats.contains(&u32::from(CF_DIB)) || raw_formats.contains(&u32::from(CF_DIBV5));
    let has_palette = raw_formats.contains(&u32::from(CF_PALETTE));

    // Pass 1: Inspect every format ID & name BEFORE reading user data payloads.
    let mut to_backup: Vec<(u32, String)> = Vec::with_capacity(raw_formats.len());
    for &fmt in &raw_formats {
        if fmt >= 0xC000 {
            let Some(name) = query_format_name(fmt) else {
                return Err(ClipboardBackupError::UnpreservableFormat);
            };
            if is_concealed_or_excluded_clipboard_format(&name) {
                return Err(ClipboardBackupError::ConcealedFormat);
            }
            if formats.can_include_history != 0 && fmt == formats.can_include_history {
                // SF-03: Fail closed if `CanIncludeInClipboardHistory` cannot be read or is
                // malformed; `DWORD(0)` marks history-excluded sensitive data.
                let flag_bytes = read_hglobal_bytes_locked(fmt, 16)?;
                if flag_bytes.len() < 4 {
                    return Err(ClipboardBackupError::ReadFailed);
                }
                let val = u32::from_le_bytes([
                    flag_bytes[0],
                    flag_bytes[1],
                    flag_bytes[2],
                    flag_bytes[3],
                ]);
                if val == 0 {
                    return Err(ClipboardBackupError::ConcealedFormat);
                }
            }
            if is_unpreservable_clipboard_format_name(&name) {
                return Err(ClipboardBackupError::UnpreservableFormat);
            }
            to_backup.push((fmt, name));
        } else if fmt == u32::from(CF_PALETTE) {
            // SF-03: `CF_PALETTE` is an `HPALETTE` GDI handle that cannot be reliably re-created
            // without palette synthesis assumptions -> fail closed.
            return Err(ClipboardBackupError::UnpreservableFormat);
        } else if fmt == u32::from(CF_BITMAP) {
            // Per Windows Synthesized Clipboard Formats documentation, Windows automatically
            // re-synthesizes `CF_BITMAP` when `CF_DIB` / `CF_DIBV5` is restored (without custom
            // `CF_PALETTE`). Reject standalone `CF_BITMAP` handles.
            if !has_dib || has_palette {
                return Err(ClipboardBackupError::UnpreservableFormat);
            }
        } else if fmt == u32::from(CF_UNICODETEXT)
            || fmt == u32::from(CF_DIB)
            || fmt == u32::from(CF_DIBV5)
            || fmt == u32::from(CF_HDROP)
            || matches!(
                fmt,
                CF_TEXT_FMT
                    | CF_OEMTEXT_FMT
                    | CF_LOCALE_FMT
                    | CF_SYLK_FMT
                    | CF_DIF_FMT
                    | CF_TIFF_FMT
                    | CF_RIFF_FMT
                    | CF_WAVE_FMT
            )
        {
            // SF-03: Back up and restore `CF_LOCALE` (and `CF_TEXT`/`CF_OEMTEXT`) byte-for-byte
            // as HGLOBALs instead of skipping them on synthesis assumptions.
            to_backup.push((fmt, format!("{STD_FORMAT_PREFIX}{fmt}")));
        } else {
            // Metafile / owner-display / private GDI handle formats cannot be GlobalLocked safely.
            return Err(ClipboardBackupError::UnpreservableFormat);
        }
    }

    // Pass 2: Copy HGLOBAL bytes within `max_total_bytes`.
    let mut items = Vec::with_capacity(to_backup.len());
    let mut total_bytes = 0usize;
    for (fmt, format_id) in to_backup {
        let remaining = max_total_bytes.saturating_sub(total_bytes);
        let bytes = read_hglobal_bytes_locked(fmt, remaining)?;
        total_bytes = total_bytes
            .checked_add(bytes.len())
            .ok_or(ClipboardBackupError::SizeLimitExceeded)?;
        if total_bytes > max_total_bytes {
            return Err(ClipboardBackupError::SizeLimitExceeded);
        }
        items.push(ClipboardItem { format_id, bytes });
    }

    Ok(ClipboardSnapshot { version, items })
}

/// Production Windows [`ClipboardBackend`] backed by Win32 `OpenClipboard` + `HWND_MESSAGE` owner.
#[derive(Default)]
pub struct WindowsClipboardBackend {
    owner_window: Option<ClipboardOwnerWindow>,
    fail_after_empty_for_test: bool,
}

impl fmt::Debug for WindowsClipboardBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WindowsClipboardBackend")
            .finish_non_exhaustive()
    }
}

impl WindowsClipboardBackend {
    pub const fn new() -> Self {
        Self {
            owner_window: None,
            fail_after_empty_for_test: false,
        }
    }

    /// Deterministically fail the next `CF_UNICODETEXT` `SetClipboardData` step AFTER
    /// `EmptyClipboard()` to test atomic same-session rollback (`MF-02`).
    #[doc(hidden)]
    pub fn arm_fail_after_empty_for_test(&mut self) {
        self.fail_after_empty_for_test = true;
    }

    fn ensure_owner_hwnd(&mut self) -> Option<HWND> {
        // SAFETY: `GetCurrentThreadId` has no preconditions.
        let cur_tid = unsafe { GetCurrentThreadId() };
        let needs_new = self
            .owner_window
            .as_ref()
            .is_none_or(|w| w.hwnd.is_null() || w.creator_tid != cur_tid);
        if needs_new {
            self.owner_window = Some(ClipboardOwnerWindow::create_for_current_thread()?);
        }
        self.owner_window.as_ref().map(|w| w.hwnd)
    }

    fn write_internal(
        &mut self,
        expected_version: ClipboardVersion,
        text: &str,
        tx_marker: Option<&str>,
        explicit_rollback: Option<&ClipboardSnapshot>,
    ) -> Result<ClipboardVersion, ClipboardWriteError> {
        let inject_post_empty_failure =
            std::mem::replace(&mut self.fail_after_empty_for_test, false);
        let owner_hwnd = self
            .ensure_owner_hwnd()
            .ok_or(ClipboardWriteError::WriteFailed)?;

        let formats = registered_formats();
        if formats.exclude_monitor == 0
            || formats.can_include_history == 0
            || formats.can_upload_cloud == 0
            || formats.viewer_ignore == 0
            || (tx_marker.is_some() && formats.tx_marker == 0)
        {
            return Err(ClipboardWriteError::WriteFailed);
        }

        // MF-02: Pre-allocate ALL new HGLOBAL buffers (and explicit rollback buffers when
        // supplied) BEFORE `OpenClipboard(owner_hwnd)` / `EmptyClipboard()`.
        let zero_dword = 0u32.to_le_bytes();
        let excl_mem =
            OwnedHGlobal::alloc_bytes(&zero_dword).ok_or(ClipboardWriteError::WriteFailed)?;
        let hist_mem =
            OwnedHGlobal::alloc_bytes(&zero_dword).ok_or(ClipboardWriteError::WriteFailed)?;
        let cloud_mem =
            OwnedHGlobal::alloc_bytes(&zero_dword).ok_or(ClipboardWriteError::WriteFailed)?;
        let ignore_mem =
            OwnedHGlobal::alloc_bytes(&zero_dword).ok_or(ClipboardWriteError::WriteFailed)?;
        let tx_mem = match tx_marker {
            Some(m) => Some(
                OwnedHGlobal::alloc_bytes(m.as_bytes()).ok_or(ClipboardWriteError::WriteFailed)?,
            ),
            None => None,
        };
        let text_mem = OwnedHGlobal::alloc_utf16_z(text).ok_or(ClipboardWriteError::WriteFailed)?;
        let mut prepared_rollback = match explicit_rollback {
            Some(snap) => {
                Some(prepare_restore_buffers(&snap.items).ok_or(ClipboardWriteError::WriteFailed)?)
            }
            None => None,
        };

        let _open = OpenClipboardGuard::open_with_owner(owner_hwnd)
            .ok_or(ClipboardWriteError::WriteFailed)?;
        let cur = current_seq_version()?;
        if cur != expected_version {
            return Err(ClipboardWriteError::VersionChanged);
        }

        // If called directly without an explicit rollback snapshot, capture & allocate rollback
        // buffers right now BEFORE `EmptyClipboard()` mutates anything.
        if prepared_rollback.is_none() {
            let inline_snap = backup_all_formats_locked(formats, cur, INTERNAL_ROLLBACK_MAX_BYTES)
                .map_err(|_| ClipboardWriteError::WriteFailed)?;
            prepared_rollback = Some(
                prepare_restore_buffers(&inline_snap.items)
                    .ok_or(ClipboardWriteError::WriteFailed)?,
            );
        }
        let rollback_buffers = prepared_rollback.unwrap_or_default();

        // SAFETY: Clipboard is open on this thread with valid `owner_hwnd`.
        if unsafe { EmptyClipboard() } == 0 {
            return Err(ClipboardWriteError::WriteFailed);
        }

        // MF-02: Write OS Privacy Markers + Private Transaction Marker BEFORE `CF_UNICODETEXT`.
        let mut ok = set_clipboard_hglobal_locked(formats.exclude_monitor, excl_mem)
            && set_clipboard_hglobal_locked(formats.can_include_history, hist_mem)
            && set_clipboard_hglobal_locked(formats.can_upload_cloud, cloud_mem)
            && set_clipboard_hglobal_locked(formats.viewer_ignore, ignore_mem);
        if ok && let Some(mem) = tx_mem {
            ok = set_clipboard_hglobal_locked(formats.tx_marker, mem);
        }
        if ok {
            if inject_post_empty_failure {
                drop(text_mem);
                ok = false;
            } else {
                ok = set_clipboard_hglobal_locked(u32::from(CF_UNICODETEXT), text_mem);
            }
        }

        if !ok {
            // MF-02: Roll back the prior snapshot immediately inside the SAME `OpenClipboard`
            // session before `CloseClipboard()` notifies any clipboard listeners.
            let rolled_back = write_prepared_buffers_locked(rollback_buffers);
            drop(_open);
            return if rolled_back {
                Err(ClipboardWriteError::WriteFailedRolledBack)
            } else {
                Err(ClipboardWriteError::WriteFailedRollbackFailed)
            };
        }

        drop(_open);
        current_seq_version()
    }

    fn restore_locked(snapshot: &ClipboardSnapshot) -> ClipboardRestoreStatus {
        let Some(prepared) = prepare_restore_buffers(&snapshot.items) else {
            return ClipboardRestoreStatus::RestoreFailed;
        };
        if write_prepared_buffers_locked(prepared) {
            ClipboardRestoreStatus::Restored
        } else {
            ClipboardRestoreStatus::RestoreFailed
        }
    }
}

impl ClipboardBackend for WindowsClipboardBackend {
    fn current_version(&self) -> Result<ClipboardVersion, ClipboardWriteError> {
        current_seq_version()
    }

    fn backup_all_formats(
        &self,
        max_total_bytes: usize,
    ) -> Result<ClipboardSnapshot, ClipboardBackupError> {
        let formats = registered_formats();
        let _open = OpenClipboardGuard::open_for_read().ok_or(ClipboardBackupError::ReadFailed)?;
        let version = current_seq_version().map_err(|_| ClipboardBackupError::ReadFailed)?;
        let snap = backup_all_formats_locked(formats, version, max_total_bytes)?;
        let end_ver = current_seq_version().map_err(|_| ClipboardBackupError::ReadFailed)?;
        if end_ver != version {
            return Err(ClipboardBackupError::ReadFailed);
        }
        Ok(snap)
    }

    fn write_plain_text_if_version(
        &mut self,
        expected_version: ClipboardVersion,
        text: &str,
    ) -> Result<ClipboardVersion, ClipboardWriteError> {
        self.write_internal(expected_version, text, None, None)
    }

    fn write_transaction_if_version(
        &mut self,
        expected_version: ClipboardVersion,
        text: &str,
        tx_marker: &str,
    ) -> Result<ClipboardTransaction, ClipboardWriteError> {
        let version = self.write_internal(expected_version, text, Some(tx_marker), None)?;
        Ok(ClipboardTransaction {
            version,
            marker: tx_marker.to_owned(),
        })
    }

    fn write_transaction_with_rollback(
        &mut self,
        expected_version: ClipboardVersion,
        text: &str,
        tx_marker: &str,
        rollback_snapshot: &ClipboardSnapshot,
    ) -> Result<ClipboardTransaction, ClipboardWriteError> {
        let version = self.write_internal(
            expected_version,
            text,
            Some(tx_marker),
            Some(rollback_snapshot),
        )?;
        Ok(ClipboardTransaction {
            version,
            marker: tx_marker.to_owned(),
        })
    }

    fn verify_transaction(&self, tx: &ClipboardTransaction) -> Result<bool, ClipboardWriteError> {
        if current_seq_version()? != tx.version {
            return Ok(false);
        }
        let formats = registered_formats();
        let _open = OpenClipboardGuard::open_for_read().ok_or(ClipboardWriteError::WriteFailed)?;
        if current_seq_version()? != tx.version {
            return Ok(false);
        }
        Ok(verify_tx_marker_locked(formats, &tx.marker))
    }

    fn restore_if_version(
        &mut self,
        expected_version: ClipboardVersion,
        snapshot: &ClipboardSnapshot,
    ) -> ClipboardRestoreStatus {
        let Some(owner_hwnd) = self.ensure_owner_hwnd() else {
            return ClipboardRestoreStatus::RestoreFailed;
        };
        let Some(_open) = OpenClipboardGuard::open_with_owner(owner_hwnd) else {
            return ClipboardRestoreStatus::RestoreFailed;
        };
        match current_seq_version() {
            Ok(ver) if ver == expected_version => Self::restore_locked(snapshot),
            Ok(_) => ClipboardRestoreStatus::RestoreSkipped,
            Err(_) => ClipboardRestoreStatus::RestoreFailed,
        }
    }

    fn restore_if_transaction(
        &mut self,
        tx: &ClipboardTransaction,
        snapshot: &ClipboardSnapshot,
    ) -> ClipboardRestoreStatus {
        let Some(owner_hwnd) = self.ensure_owner_hwnd() else {
            return ClipboardRestoreStatus::RestoreFailed;
        };
        let formats = registered_formats();
        let Some(_open) = OpenClipboardGuard::open_with_owner(owner_hwnd) else {
            return ClipboardRestoreStatus::RestoreFailed;
        };
        // Verified AND restored under a single continuous `OpenClipboard` lock (0 TOCTOU gap).
        match current_seq_version() {
            Ok(ver) if ver == tx.version && verify_tx_marker_locked(formats, &tx.marker) => {
                Self::restore_locked(snapshot)
            }
            Ok(_) => ClipboardRestoreStatus::RestoreSkipped,
            Err(_) => ClipboardRestoreStatus::RestoreFailed,
        }
    }
}

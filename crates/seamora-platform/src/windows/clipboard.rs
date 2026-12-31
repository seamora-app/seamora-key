use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, GlobalFree, HANDLE, HWND, SetLastError,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, GetClipboardOwner,
    GetClipboardSequenceNumber, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, HWND_MESSAGE, MSG,
    MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, QS_ALLINPUT, RegisterClassW, WNDCLASSW,
};

use crate::clipboard::RichClipboardData;
use crate::clipboard_chain::{
    ClipboardChainWorker, ClipboardOpError, DEFAULT_HOOK_STAGE_TIMEOUT, OwnershipProof,
    RecoveryOwnership, StagePayload, TypingClipboardOps,
};

const CF_TEXT: u32 = 1;
const CF_BITMAP: u32 = 2;
const CF_METAFILEPICT: u32 = 3;
const CF_OEMTEXT: u32 = 7;
const CF_DIB: u32 = 8;
const CF_PALETTE: u32 = 9;
const CF_UNICODETEXT: u32 = 13;
const CF_ENHMETAFILE: u32 = 14;
const CF_DIBV5: u32 = 17;
const MAX_TYPING_CLIPBOARD_BACKUP_BYTES: usize = 4 * 1024 * 1024;
const MAX_TYPING_CLIPBOARD_FORMATS: usize = 64;
const MAX_RICH_CLIPBOARD_BYTES: usize = 10 * 1024 * 1024;
const CLIPBOARD_RESTORE_DELAY_MS: u64 = 150;

/// Complete multi-format backup of the Windows clipboard (`items.is_empty()` = originally empty).
struct WinClipboardSnapshot {
    items: Vec<(u32, Vec<u8>)>,
}

/// RAII wrapper over pre-allocated `HGLOBAL` buffers so any unconsumed handles are always freed
/// cleanly via `GlobalFree` if commit is aborted or fails partway.
struct PreparedWinHandles {
    handles: Vec<(u32, *mut c_void)>,
    recovery_tx_handle: Option<(u32, *mut c_void)>,
}

impl Drop for PreparedWinHandles {
    fn drop(&mut self) {
        for (_, hmem) in self.handles.drain(..) {
            if !hmem.is_null() {
                unsafe {
                    GlobalFree(hmem);
                }
            }
        }
        if let Some((_, hmem)) = self.recovery_tx_handle.take()
            && !hmem.is_null()
        {
            unsafe {
                GlobalFree(hmem);
            }
        }
    }
}

struct WinEventHandle(HANDLE);

// SAFETY: Win32 Event handles are kernel objects safe to signal (`SetEvent`) from any thread.
unsafe impl Send for WinEventHandle {}
unsafe impl Sync for WinEventHandle {}

impl WinEventHandle {
    fn new_auto_reset() -> Option<Self> {
        let h = unsafe { CreateEventW(ptr::null(), 0, 0, ptr::null()) };
        if h.is_null() { None } else { Some(Self(h)) }
    }

    fn signal(&self) {
        unsafe {
            SetEvent(self.0);
        }
    }
}

impl Drop for WinEventHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

fn pump_win_messages() {
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while unsafe { PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
        unsafe {
            DispatchMessageW(&msg);
        }
    }
}

fn create_clipboard_owner_window() -> HWND {
    let class_name: Vec<u16> = "SeamoraKeyClipboardOwnerWnd\0".encode_utf16().collect();
    let hinst = unsafe { GetModuleHandleW(ptr::null()) };
    let wc = WNDCLASSW {
        style: 0,
        lpfnWndProc: Some(DefWindowProcW),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: ptr::null_mut(),
        hCursor: ptr::null_mut(),
        hbrBackground: ptr::null_mut(),
        lpszMenuName: ptr::null(),
        lpszClassName: class_name.as_ptr(),
    };
    unsafe {
        // Ignore already-registered error; CreateWindowExW validates class existence.
        RegisterClassW(&wc);
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            class_name.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            ptr::null_mut(),
            hinst,
            ptr::null(),
        )
    }
}

struct ScopedClipboardOwner(HWND);
impl ScopedClipboardOwner {
    fn new() -> Option<Self> {
        let hwnd = create_clipboard_owner_window();
        if hwnd.is_null() {
            None
        } else {
            Some(Self(hwnd))
        }
    }
}
impl Drop for ScopedClipboardOwner {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                DestroyWindow(self.0);
            }
        }
    }
}

fn open_clipboard_with_retry(owner: HWND) -> bool {
    if owner.is_null() {
        return false;
    }
    for _ in 0..4 {
        if unsafe { OpenClipboard(owner) } != 0 {
            return true;
        }
        thread::sleep(Duration::from_millis(2));
    }
    false
}

fn tx_marker_format() -> u32 {
    static FMT: OnceLock<u32> = OnceLock::new();
    *FMT.get_or_init(|| register_format("SeamoraKeyTypingPasteTx"))
}

fn privacy_formats() -> (u32, u32, u32) {
    static FORMATS: OnceLock<(u32, u32, u32)> = OnceLock::new();
    *FORMATS.get_or_init(|| {
        (
            register_format("ExcludeClipboardContentFromMonitorProcessing"),
            register_format("CanIncludeInClipboardHistory"),
            register_format("CanUploadToCloudClipboard"),
        )
    })
}

struct RegisteredFormatPolicy {
    skip_internal: [u32; 3],
    reject_unpreservable: [u32; 9],
}

fn registered_format_policy() -> &'static RegisteredFormatPolicy {
    static POLICY: OnceLock<RegisteredFormatPolicy> = OnceLock::new();
    POLICY.get_or_init(|| {
        let (ex_mon, allow_hist, allow_cloud) = privacy_formats();
        RegisteredFormatPolicy {
            skip_internal: [
                register_format("DataObject"),
                register_format("Ole Private Data"),
                tx_marker_format(),
            ],
            // Decline clipboard staging when an external clipboard carries Windows password-manager
            // privacy/concealed flags or OLE promised/file-group formats so secrets are never
            // read, stripped, or re-published.
            reject_unpreservable: [
                ex_mon,
                allow_hist,
                allow_cloud,
                register_format("FileContents"),
                register_format("FileGroupDescriptorW"),
                register_format("FileGroupDescriptor"),
                register_format("Embedded Object"),
                register_format("Embed Source"),
                register_format("Link Source"),
            ],
        }
    })
}

fn alloc_hglobal_bytes(bytes: &[u8]) -> Option<*mut c_void> {
    if bytes.is_empty() {
        return None;
    }
    let hmem = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len()) };
    if hmem.is_null() {
        return None;
    }
    let dst = unsafe { GlobalLock(hmem) } as *mut u8;
    if dst.is_null() {
        unsafe {
            GlobalFree(hmem);
        }
        return None;
    }
    unsafe {
        ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len());
        GlobalUnlock(hmem);
    }
    Some(hmem)
}

fn alloc_hglobal_dword(value: u32) -> Option<*mut c_void> {
    alloc_hglobal_bytes(&value.to_ne_bytes())
}

fn prepare_privacy_handles(out: &mut Vec<(u32, *mut c_void)>) {
    let (exclude_monitor, allow_history, allow_cloud) = privacy_formats();
    for (fmt, val) in [
        (exclude_monitor, 1u32),
        (allow_history, 0u32),
        (allow_cloud, 0u32),
    ] {
        if fmt != 0
            && let Some(hmem) = alloc_hglobal_dword(val)
        {
            out.push((fmt, hmem));
        }
    }
}

fn read_tx_token_locked() -> Option<u64> {
    let fmt = tx_marker_format();
    if fmt == 0 {
        return None;
    }
    let handle = unsafe { GetClipboardData(fmt) };
    if handle.is_null() {
        return None;
    }
    let size = unsafe { GlobalSize(handle) };
    if size < 8 {
        return None;
    }
    let ptr_raw = unsafe { GlobalLock(handle) } as *const u8;
    if ptr_raw.is_null() {
        return None;
    }
    let mut bytes = [0u8; 8];
    unsafe {
        ptr::copy_nonoverlapping(ptr_raw, bytes.as_mut_ptr(), 8);
        GlobalUnlock(handle);
    }
    Some(u64::from_le_bytes(bytes))
}

/// Snapshot all preservable Windows clipboard formats up to `MAX_TYPING_CLIPBOARD_BACKUP_BYTES`.
fn backup_all_formats_locked() -> Result<WinClipboardSnapshot, ClipboardOpError> {
    let mut formats = Vec::new();
    let mut cur = 0u32;
    loop {
        unsafe { SetLastError(0) };
        let next = unsafe { EnumClipboardFormats(cur) };
        if next == 0 {
            if unsafe { GetLastError() } != 0 {
                return Err(ClipboardOpError::Unpreservable);
            }
            break;
        }
        formats.push(next);
        if formats.len() > MAX_TYPING_CLIPBOARD_FORMATS {
            return Err(ClipboardOpError::Unpreservable);
        }
        cur = next;
    }

    if formats.is_empty() {
        return Ok(WinClipboardSnapshot { items: Vec::new() });
    }

    let has_unicode = formats.contains(&CF_UNICODETEXT);
    let has_dib = formats.contains(&CF_DIB);
    let has_dibv5 = formats.contains(&CF_DIBV5);
    let policy = registered_format_policy();

    // Preflight EVERY enumerated format ID before reading any payload via `GetClipboardData` so
    // sensitive password-manager text or unpreservable formats are rejected without copying
    // secret bytes into process memory.
    for &fmt in &formats {
        if fmt == 0 {
            continue;
        }
        if policy
            .reject_unpreservable
            .iter()
            .any(|&id| id != 0 && id == fmt)
        {
            return Err(ClipboardOpError::Unpreservable);
        }
        if matches!(
            fmt,
            CF_METAFILEPICT
                | CF_ENHMETAFILE
                | 0x0080..=0x008F
                | 0x0200..=0x02FF
                | 0x0300..=0x03FF
        ) {
            return Err(ClipboardOpError::Unpreservable);
        }
        if matches!(fmt, CF_BITMAP | CF_PALETTE) && !(has_dib || has_dibv5) {
            return Err(ClipboardOpError::Unpreservable);
        }
    }

    let mut dibv5_captured = false;
    let mut items = Vec::with_capacity(formats.len());
    let mut total_bytes = 0usize;

    let mut ordered = Vec::with_capacity(formats.len());
    if has_dibv5 {
        ordered.push(CF_DIBV5);
    }
    for fmt in formats {
        if fmt != CF_DIBV5 {
            ordered.push(fmt);
        }
    }

    for fmt in ordered {
        if fmt == 0 {
            continue;
        }
        if policy.skip_internal.iter().any(|&id| id != 0 && id == fmt) {
            continue;
        }
        if matches!(fmt, CF_BITMAP | CF_PALETTE) {
            continue;
        }
        if fmt == CF_DIB && dibv5_captured {
            continue;
        }
        if matches!(fmt, CF_TEXT | CF_OEMTEXT) && has_unicode {
            continue;
        }

        let handle = unsafe { GetClipboardData(fmt) };
        if handle.is_null() {
            return Err(ClipboardOpError::Unpreservable);
        }
        let size = unsafe { GlobalSize(handle) };
        if size == 0 {
            return Err(ClipboardOpError::Unpreservable);
        }
        total_bytes = total_bytes.saturating_add(size);
        if total_bytes > MAX_TYPING_CLIPBOARD_BACKUP_BYTES {
            return Err(ClipboardOpError::Unpreservable);
        }
        let ptr_raw = unsafe { GlobalLock(handle) } as *const u8;
        if ptr_raw.is_null() {
            return Err(ClipboardOpError::Unpreservable);
        }
        let bytes = unsafe { std::slice::from_raw_parts(ptr_raw, size) }.to_vec();
        unsafe {
            GlobalUnlock(handle);
        }
        if fmt == CF_DIBV5 {
            dibv5_captured = true;
        }
        items.push((fmt, bytes));
    }

    Ok(WinClipboardSnapshot { items })
}

fn prepare_restore_handles(
    snap: &WinClipboardSnapshot,
    recovery_tx_token: u64,
) -> Result<PreparedWinHandles, ClipboardOpError> {
    // Restore ONLY the user's original clipboard formats without attaching transient typing
    // privacy flags (which would cause the next typing burst's backup preflight to self-reject).
    // Privacy flags remain attached to transient typing payloads and incomplete recovery states.
    let mut prepared = PreparedWinHandles {
        handles: Vec::with_capacity(snap.items.len()),
        recovery_tx_handle: None,
    };
    for (fmt, bytes) in &snap.items {
        if bytes.is_empty() {
            continue;
        }
        let Some(hmem) = alloc_hglobal_bytes(bytes) else {
            return Err(ClipboardOpError::WriteFailedUnchanged);
        };
        prepared.handles.push((*fmt, hmem));
    }
    let tx_fmt = tx_marker_format();
    if tx_fmt != 0
        && let Some(h_rec) = alloc_hglobal_bytes(&recovery_tx_token.to_le_bytes())
    {
        prepared.recovery_tx_handle = Some((tx_fmt, h_rec));
    }
    Ok(prepared)
}

fn prepare_transient_handles(
    payload: &StagePayload,
    tx_token: u64,
    recovery_tx_token: u64,
) -> Result<PreparedWinHandles, ClipboardOpError> {
    let tx_fmt = tx_marker_format();
    if tx_fmt == 0 {
        return Err(ClipboardOpError::WriteFailedUnchanged);
    }
    let wide: Vec<u16> = payload
        .text
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let wide_bytes: Vec<u8> = wide.iter().flat_map(|u| u.to_ne_bytes()).collect();
    let mut prepared = PreparedWinHandles {
        handles: Vec::with_capacity(6),
        recovery_tx_handle: None,
    };

    let Some(h_unicode) = alloc_hglobal_bytes(&wide_bytes) else {
        return Err(ClipboardOpError::WriteFailedUnchanged);
    };
    prepared.handles.push((CF_UNICODETEXT, h_unicode));

    if payload.raw_ansi && payload.text.chars().all(|c| (c as u32) <= 0xFF) {
        let ansi: Vec<u8> = payload
            .text
            .chars()
            .map(|c| c as u8)
            .chain(std::iter::once(0))
            .collect();
        let Some(h_ansi) = alloc_hglobal_bytes(&ansi) else {
            return Err(ClipboardOpError::WriteFailedUnchanged);
        };
        prepared.handles.push((CF_TEXT, h_ansi));
    }

    let Some(h_tx) = alloc_hglobal_bytes(&tx_token.to_le_bytes()) else {
        return Err(ClipboardOpError::WriteFailedUnchanged);
    };
    prepared.handles.push((tx_fmt, h_tx));
    prepare_privacy_handles(&mut prepared.handles);
    if let Some(h_rec) = alloc_hglobal_bytes(&recovery_tx_token.to_le_bytes()) {
        prepared.recovery_tx_handle = Some((tx_fmt, h_rec));
    }

    Ok(prepared)
}

/// Stamp a recovery ownership marker inside the current open Windows clipboard session after
/// `EmptyClipboard()` succeeded and a subsequent `SetClipboardData()` failed.
fn establish_win_recovery_ownership(
    owner_hwnd: HWND,
    mut recovery_handle: Option<(u32, *mut c_void)>,
    recovery_tx_token: u64,
) -> Option<RecoveryOwnership> {
    let tx_fmt = tx_marker_format();
    let mut proof = OwnershipProof::NativeOwnerOnly;
    if let Some((fmt, h_rec)) = recovery_handle.take() {
        if !unsafe { SetClipboardData(fmt, h_rec) }.is_null() {
            proof = OwnershipProof::TxToken(recovery_tx_token);
        } else {
            unsafe {
                GlobalFree(h_rec);
            }
        }
    } else if tx_fmt != 0
        && let Some(h_rec) = alloc_hglobal_bytes(&recovery_tx_token.to_le_bytes())
    {
        if !unsafe { SetClipboardData(tx_fmt, h_rec) }.is_null() {
            proof = OwnershipProof::TxToken(recovery_tx_token);
        } else {
            unsafe {
                GlobalFree(h_rec);
            }
        }
    }

    // Add best-effort privacy flags so clipboard managers ignore a partially restored clipboard
    // waiting for retry.
    let mut priv_handles = Vec::with_capacity(3);
    prepare_privacy_handles(&mut priv_handles);
    for (fmt, hmem) in priv_handles {
        if unsafe { SetClipboardData(fmt, hmem) }.is_null() {
            unsafe {
                GlobalFree(hmem);
            }
        }
    }

    let ver = u64::from(unsafe { GetClipboardSequenceNumber() });
    if proof == OwnershipProof::NativeOwnerOnly && unsafe { GetClipboardOwner() } != owner_hwnd {
        None
    } else {
        Some(RecoveryOwnership {
            version: ver,
            proof,
        })
    }
}

struct WinClipboardOps {
    owner_hwnd: HWND,
    wake_event: Option<Arc<WinEventHandle>>,
}

// SAFETY: `owner_hwnd` is initialized, used, and destroyed exclusively on the dedicated worker thread.
unsafe impl Send for WinClipboardOps {}

impl WinClipboardOps {
    fn new() -> Self {
        Self {
            owner_hwnd: ptr::null_mut(),
            wake_event: WinEventHandle::new_auto_reset().map(Arc::new),
        }
    }

    fn verify_locked(&self, expected_version: u64, proof: OwnershipProof) -> bool {
        if u64::from(unsafe { GetClipboardSequenceNumber() }) != expected_version {
            return false;
        }
        match proof {
            OwnershipProof::TxToken(tok) => read_tx_token_locked() == Some(tok),
            OwnershipProof::NativeOwnerOnly => {
                !self.owner_hwnd.is_null() && unsafe { GetClipboardOwner() } == self.owner_hwnd
            }
        }
    }
}

impl TypingClipboardOps for WinClipboardOps {
    type Snapshot = WinClipboardSnapshot;
    type PreparedWrite = PreparedWinHandles;
    type PreparedRestore = PreparedWinHandles;

    fn init_on_worker(&mut self) -> bool {
        if self.wake_event.is_none() {
            return false;
        }
        self.owner_hwnd = create_clipboard_owner_window();
        !self.owner_hwnd.is_null()
    }

    fn shutdown_on_worker(&mut self) {
        if !self.owner_hwnd.is_null() {
            pump_win_messages();
            unsafe {
                DestroyWindow(self.owner_hwnd);
            }
            self.owner_hwnd = ptr::null_mut();
        }
    }

    fn create_wake_handle(&self) -> Option<Arc<dyn Fn() + Send + Sync>> {
        let ev = Arc::clone(self.wake_event.as_ref()?);
        Some(Arc::new(move || ev.signal()))
    }

    fn wait_and_pump_messages(&mut self, timeout: Option<Duration>) {
        pump_win_messages();
        let Some(ref ev) = self.wake_event else {
            return;
        };
        let timeout_ms = match timeout {
            Some(d) => d.as_millis().min(u128::from(u32::MAX - 1)) as u32,
            None => INFINITE,
        };
        let handles = [ev.0];
        unsafe {
            MsgWaitForMultipleObjects(1, handles.as_ptr(), 0, timeout_ms, QS_ALLINPUT);
        }
        pump_win_messages();
    }

    fn pump_messages_nonblocking(&mut self) {
        pump_win_messages();
    }

    fn current_version_unlocked(&mut self) -> Option<u64> {
        Some(u64::from(unsafe { GetClipboardSequenceNumber() }))
    }

    fn begin_session(&mut self) -> Result<(), ClipboardOpError> {
        if open_clipboard_with_retry(self.owner_hwnd) {
            Ok(())
        } else {
            Err(ClipboardOpError::Contended)
        }
    }

    fn end_session(&mut self) {
        unsafe {
            CloseClipboard();
        }
    }

    fn current_version(&mut self) -> u64 {
        u64::from(unsafe { GetClipboardSequenceNumber() })
    }

    fn read_tx_token(&mut self) -> Option<u64> {
        read_tx_token_locked()
    }

    fn verify_ownership(&mut self, expected_version: u64, proof: OwnershipProof) -> bool {
        self.verify_locked(expected_version, proof)
    }

    fn backup_all_formats(&mut self) -> Result<Self::Snapshot, ClipboardOpError> {
        backup_all_formats_locked()
    }

    fn prepare_transient(
        &mut self,
        payload: &StagePayload,
        tx_token: u64,
        recovery_tx_token: u64,
    ) -> Result<Self::PreparedWrite, ClipboardOpError> {
        prepare_transient_handles(payload, tx_token, recovery_tx_token)
    }

    fn commit_transient(
        &mut self,
        mut prepared: Self::PreparedWrite,
        expected_version: u64,
        expected_proof: Option<OwnershipProof>,
        recovery_tx_token: u64,
        cancelled: &AtomicBool,
    ) -> Result<(), ClipboardOpError> {
        if cancelled.load(Ordering::Acquire) {
            return Err(ClipboardOpError::Aborted);
        }
        if u64::from(unsafe { GetClipboardSequenceNumber() }) != expected_version {
            return Err(ClipboardOpError::OwnershipChanged);
        }
        if let Some(proof) = expected_proof
            && !self.verify_locked(expected_version, proof)
        {
            return Err(ClipboardOpError::OwnershipChanged);
        }

        if unsafe { EmptyClipboard() } == 0 {
            return Err(ClipboardOpError::WriteFailedUnchanged);
        }

        let mut failed = false;
        for (fmt, hmem) in prepared.handles.drain(..) {
            if failed {
                unsafe {
                    GlobalFree(hmem);
                }
                continue;
            }
            if unsafe { SetClipboardData(fmt, hmem) }.is_null() {
                unsafe {
                    GlobalFree(hmem);
                }
                failed = true;
            }
        }
        if failed {
            let recovery = establish_win_recovery_ownership(
                self.owner_hwnd,
                prepared.recovery_tx_handle.take(),
                recovery_tx_token,
            );
            Err(ClipboardOpError::WriteFailedCleared { recovery })
        } else {
            Ok(())
        }
    }

    fn prepare_restore(
        &mut self,
        snapshot: &Self::Snapshot,
        recovery_tx_token: u64,
    ) -> Result<Self::PreparedRestore, ClipboardOpError> {
        prepare_restore_handles(snapshot, recovery_tx_token)
    }

    fn commit_restore(
        &mut self,
        mut prepared: Self::PreparedRestore,
        expected_version: u64,
        expected_proof: OwnershipProof,
        recovery_tx_token: u64,
    ) -> Result<(), ClipboardOpError> {
        if !self.verify_locked(expected_version, expected_proof) {
            return Err(ClipboardOpError::OwnershipChanged);
        }

        if unsafe { EmptyClipboard() } == 0 {
            return Err(ClipboardOpError::WriteFailedUnchanged);
        }

        let mut failed = false;
        for (fmt, hmem) in prepared.handles.drain(..) {
            if failed {
                unsafe {
                    GlobalFree(hmem);
                }
                continue;
            }
            if unsafe { SetClipboardData(fmt, hmem) }.is_null() {
                unsafe {
                    GlobalFree(hmem);
                }
                failed = true;
            }
        }
        if failed {
            let recovery = establish_win_recovery_ownership(
                self.owner_hwnd,
                prepared.recovery_tx_handle.take(),
                recovery_tx_token,
            );
            Err(ClipboardOpError::WriteFailedCleared { recovery })
        } else {
            Ok(())
        }
    }
}

fn win_clipboard_worker() -> Option<&'static ClipboardChainWorker> {
    static WORKER: OnceLock<Option<ClipboardChainWorker>> = OnceLock::new();
    WORKER
        .get_or_init(|| {
            ClipboardChainWorker::spawn(
                "seamora-key Windows clipboard",
                WinClipboardOps::new(),
                Duration::from_millis(CLIPBOARD_RESTORE_DELAY_MS),
                DEFAULT_HOOK_STAGE_TIMEOUT,
            )
        })
        .as_ref()
}

/// Start the Windows clipboard worker asynchronously outside the low-level keyboard callback so
/// its owner HWND initializes off-hook before the first paste-based edit.
pub fn warm_clipboard_worker() {
    let _ = win_clipboard_worker();
}

/// Snapshot all preservable Windows clipboard formats on a dedicated off-hook worker with a real
/// message-pumping owner HWND, place `text` on the clipboard for paste-based injection, and
/// schedule contention-resilient restoration guarded by both `GetClipboardSequenceNumber()` and a
/// unique transaction token. Returns `false` within `<= 35 ms` without mutating user clipboard
/// content if the worker is still initializing, if the provider stalls, or if existing content
/// is sensitive or cannot be losslessly preserved.
pub fn stage_clipboard_for_paste(text: &str) -> bool {
    stage_clipboard_for_paste_with_ansi(text, false)
}

/// Same as [`stage_clipboard_for_paste`], and when `raw_ansi` is `true` (legacy 8-bit charsets
/// such as TCVN3, VNI Windows, VISCII, CP1258) also writes raw 8-bit bytes as `CF_TEXT` so ANSI
/// applications (`GetClipboardData(CF_TEXT)`) receive exact byte codes regardless of system ACP.
pub fn stage_clipboard_for_paste_with_ansi(text: &str, raw_ansi: bool) -> bool {
    let Some(worker) = win_clipboard_worker() else {
        return false;
    };
    worker.stage(StagePayload {
        text: text.to_string(),
        raw_ansi,
    })
}

/// Immediately schedule restoration of the currently staged typing paste (e.g., if target focus
/// or password status changed after staging and before `SendInput`).
pub fn abort_staged_clipboard_now() {
    if let Some(worker) = win_clipboard_worker() {
        worker.abort_staged_now();
    }
}

fn register_format(name: &str) -> u32 {
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe { RegisterClipboardFormatW(wide.as_ptr()) }
}

fn read_clipboard_bytes_locked(format: u32) -> Option<Vec<u8>> {
    if format == 0 {
        return None;
    }
    let handle = unsafe { GetClipboardData(format) };
    if handle.is_null() {
        return None;
    }
    let size = unsafe { GlobalSize(handle) };
    if size == 0 || size > MAX_RICH_CLIPBOARD_BYTES {
        return None;
    }
    let ptr_raw = unsafe { GlobalLock(handle) } as *const u8;
    if ptr_raw.is_null() {
        return None;
    }
    let slice = unsafe { std::slice::from_raw_parts(ptr_raw, size) };
    let len = slice.iter().position(|&b| b == 0).unwrap_or(size);
    let out = slice[..len].to_vec();
    unsafe {
        GlobalUnlock(handle);
    }
    Some(out)
}

fn write_clipboard_bytes_locked(format: u32, bytes: &[u8]) -> bool {
    if format == 0 || bytes.is_empty() {
        return false;
    }
    let total = bytes.len() + 1;
    let hmem = unsafe { GlobalAlloc(GMEM_MOVEABLE, total) };
    if hmem.is_null() {
        return false;
    }
    let dst = unsafe { GlobalLock(hmem) } as *mut u8;
    if dst.is_null() {
        unsafe {
            GlobalFree(hmem);
        }
        return false;
    }
    unsafe {
        ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len());
        *dst.add(bytes.len()) = 0;
        GlobalUnlock(hmem);
        if SetClipboardData(format, hmem).is_null() {
            GlobalFree(hmem);
            return false;
        }
    }
    true
}

fn read_clipboard_plain_locked() -> Option<String> {
    let handle = unsafe { GetClipboardData(CF_UNICODETEXT) };
    if handle.is_null() {
        return None;
    }
    let size = unsafe { GlobalSize(handle) };
    if !(2..=MAX_RICH_CLIPBOARD_BYTES).contains(&size) {
        return None;
    }
    let ptr_raw = unsafe { GlobalLock(handle) } as *const u16;
    if ptr_raw.is_null() {
        return None;
    }
    let max_units = size / 2;
    let slice = unsafe { std::slice::from_raw_parts(ptr_raw, max_units) };
    let len = slice.iter().position(|&u| u == 0).unwrap_or(max_units);
    let text = String::from_utf16_lossy(&slice[..len]);
    unsafe {
        GlobalUnlock(handle);
    }
    Some(text)
}

pub fn read_rich_clipboard() -> Result<RichClipboardData, String> {
    let owner = ScopedClipboardOwner::new()
        .ok_or_else(|| "Unable to create Windows clipboard owner window.".to_string())?;
    if !open_clipboard_with_retry(owner.0) {
        return Err("Unable to open Windows clipboard.".to_string());
    }
    let cf_rtf = register_format("Rich Text Format");
    let cf_html = register_format("HTML Format");
    let plain = read_clipboard_plain_locked();
    let rtf = read_clipboard_bytes_locked(cf_rtf).map(|b| String::from_utf8_lossy(&b).into_owned());
    let html = read_clipboard_bytes_locked(cf_html).map(|b| {
        let raw = String::from_utf8_lossy(&b);
        seamora_core::richtext::unwrap_windows_cf_html(&raw).to_string()
    });
    unsafe {
        CloseClipboard();
    }
    if plain.is_none() && rtf.is_none() && html.is_none() {
        return Err("Clipboard has no text or rich-text content.".to_string());
    }
    Ok(RichClipboardData { plain, rtf, html })
}

pub fn write_rich_clipboard(data: &RichClipboardData) -> Result<(), String> {
    let owner = ScopedClipboardOwner::new()
        .ok_or_else(|| "Unable to create Windows clipboard owner window.".to_string())?;
    if !open_clipboard_with_retry(owner.0) {
        return Err("Unable to open Windows clipboard.".to_string());
    }
    let cf_rtf = register_format("Rich Text Format");
    let cf_html = register_format("HTML Format");
    if unsafe { EmptyClipboard() } == 0 {
        unsafe {
            CloseClipboard();
        }
        return Err("Unable to clear Windows clipboard.".to_string());
    }
    let mut wrote_any = false;
    if let Some(ref plain) = data.plain {
        let wide: Vec<u16> = plain.encode_utf16().chain(std::iter::once(0)).collect();
        let byte_len = wide.len().saturating_mul(2);
        let hmem = unsafe { GlobalAlloc(GMEM_MOVEABLE, byte_len) };
        if !hmem.is_null() {
            let dst = unsafe { GlobalLock(hmem) } as *mut u16;
            if !dst.is_null() {
                unsafe {
                    ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
                    GlobalUnlock(hmem);
                    if SetClipboardData(CF_UNICODETEXT, hmem).is_null() {
                        GlobalFree(hmem);
                    } else {
                        wrote_any = true;
                    }
                }
            } else {
                unsafe {
                    GlobalFree(hmem);
                }
            }
        }
    }
    if let Some(ref rtf) = data.rtf
        && write_clipboard_bytes_locked(cf_rtf, rtf.as_bytes())
    {
        wrote_any = true;
    }
    if let Some(ref html) = data.html {
        let framed = seamora_core::richtext::wrap_windows_cf_html(html);
        if write_clipboard_bytes_locked(cf_html, framed.as_bytes()) {
            wrote_any = true;
        }
    }
    unsafe {
        CloseClipboard();
    }
    if wrote_any {
        Ok(())
    } else {
        Err("Failed to write rich clipboard contents on Windows.".to_string())
    }
}

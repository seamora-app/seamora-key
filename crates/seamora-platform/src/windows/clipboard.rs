use std::ptr;
use std::sync::{OnceLock, mpsc};
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::GlobalFree;
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};

use crate::clipboard::RichClipboardData;

const CF_TEXT: u32 = 1;
const CF_UNICODETEXT: u32 = 13;
const MAX_CLIPBOARD_BACKUP_BYTES: usize = 128 * 1024;
const MAX_RICH_CLIPBOARD_BYTES: usize = 10 * 1024 * 1024;
const CLIPBOARD_RESTORE_DELAY_MS: u64 = 150;

struct ClipboardRestoreReq {
    expected_seq: u32,
    previous_utf16: Option<Vec<u16>>,
}

fn open_clipboard_with_retry() -> bool {
    for _ in 0..4 {
        if unsafe { OpenClipboard(ptr::null_mut()) } != 0 {
            return true;
        }
        thread::sleep(Duration::from_millis(2));
    }
    false
}

fn read_clipboard_utf16_locked() -> Option<Vec<u16>> {
    let handle = unsafe { GetClipboardData(CF_UNICODETEXT) };
    if handle.is_null() {
        return None;
    }
    let size = unsafe { GlobalSize(handle) };
    if !(2..=MAX_CLIPBOARD_BACKUP_BYTES).contains(&size) {
        return None;
    }
    let ptr_raw = unsafe { GlobalLock(handle) } as *const u16;
    if ptr_raw.is_null() {
        return None;
    }
    let max_units = size / 2;
    let slice = unsafe { std::slice::from_raw_parts(ptr_raw, max_units) };
    let len = slice.iter().position(|&u| u == 0).unwrap_or(max_units);
    let mut out = Vec::with_capacity(len + 1);
    out.extend_from_slice(&slice[..len]);
    out.push(0);
    unsafe {
        GlobalUnlock(handle);
    }
    Some(out)
}

fn write_clipboard_dword_locked(format: u32, value: u32) {
    if format == 0 {
        return;
    }
    let hmem = unsafe { GlobalAlloc(GMEM_MOVEABLE, std::mem::size_of::<u32>()) };
    if hmem.is_null() {
        return;
    }
    let dst = unsafe { GlobalLock(hmem) } as *mut u32;
    if dst.is_null() {
        unsafe {
            GlobalFree(hmem);
        }
        return;
    }
    unsafe {
        *dst = value;
        GlobalUnlock(hmem);
        if SetClipboardData(format, hmem).is_null() {
            GlobalFree(hmem);
        }
    }
}

/// Mark a temporary typing-paste clipboard payload as excluded from Windows 10/11 Clipboard
/// History (`Win+V`), Cloud Clipboard sync, and third-party clipboard monitors.
fn mark_clipboard_private_locked() {
    static FORMATS: OnceLock<(u32, u32, u32)> = OnceLock::new();
    let &(exclude_monitor, allow_history, allow_cloud) = FORMATS.get_or_init(|| {
        (
            register_format("ExcludeClipboardContentFromMonitorProcessing"),
            register_format("CanIncludeInClipboardHistory"),
            register_format("CanUploadToCloudClipboard"),
        )
    });
    write_clipboard_dword_locked(exclude_monitor, 1);
    write_clipboard_dword_locked(allow_history, 0);
    write_clipboard_dword_locked(allow_cloud, 0);
}

fn write_clipboard_utf16_locked(wide_nul: &[u16], private_transient: bool) -> bool {
    write_clipboard_text_locked(wide_nul, None, private_transient)
}

fn write_clipboard_text_locked(
    wide_nul: &[u16],
    ansi_nul: Option<&[u8]>,
    private_transient: bool,
) -> bool {
    let byte_len = wide_nul.len().saturating_mul(2);
    if byte_len == 0 {
        return false;
    }
    let hmem = unsafe { GlobalAlloc(GMEM_MOVEABLE, byte_len) };
    if hmem.is_null() {
        return false;
    }
    let dst = unsafe { GlobalLock(hmem) } as *mut u16;
    if dst.is_null() {
        unsafe {
            GlobalFree(hmem);
        }
        return false;
    }
    unsafe {
        ptr::copy_nonoverlapping(wide_nul.as_ptr(), dst, wide_nul.len());
        GlobalUnlock(hmem);
        EmptyClipboard();
        if SetClipboardData(CF_UNICODETEXT, hmem).is_null() {
            GlobalFree(hmem);
            return false;
        }
    }
    if let Some(bytes) = ansi_nul
        && !bytes.is_empty()
    {
        let hmem_ansi = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len()) };
        if !hmem_ansi.is_null() {
            let dst_ansi = unsafe { GlobalLock(hmem_ansi) } as *mut u8;
            if dst_ansi.is_null() {
                unsafe {
                    GlobalFree(hmem_ansi);
                }
            } else {
                unsafe {
                    ptr::copy_nonoverlapping(bytes.as_ptr(), dst_ansi, bytes.len());
                    GlobalUnlock(hmem_ansi);
                    if SetClipboardData(CF_TEXT, hmem_ansi).is_null() {
                        GlobalFree(hmem_ansi);
                    }
                }
            }
        }
    }
    if private_transient {
        mark_clipboard_private_locked();
    }
    true
}

fn schedule_restore(expected_seq: u32, previous_utf16: Option<Vec<u16>>) {
    static TX: OnceLock<mpsc::Sender<ClipboardRestoreReq>> = OnceLock::new();
    let tx = TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<ClipboardRestoreReq>();
        let _ = thread::Builder::new()
            .name("seamora-key Windows clipboard restore".to_string())
            .spawn(move || {
                while let Ok(mut pending) = rx.recv() {
                    loop {
                        match rx.recv_timeout(Duration::from_millis(CLIPBOARD_RESTORE_DELAY_MS)) {
                            Ok(newer) => {
                                // Preserve the user's original clipboard across rapid consecutive pastes.
                                pending = ClipboardRestoreReq {
                                    expected_seq: newer.expected_seq,
                                    previous_utf16: pending.previous_utf16.or(newer.previous_utf16),
                                };
                            }
                            Err(mpsc::RecvTimeoutError::Timeout) => {
                                if let Some(prev) = pending.previous_utf16.take()
                                    && unsafe { GetClipboardSequenceNumber() }
                                        == pending.expected_seq
                                    && open_clipboard_with_retry()
                                {
                                    // Re-check sequence number after acquiring clipboard lock.
                                    if unsafe { GetClipboardSequenceNumber() }
                                        == pending.expected_seq
                                    {
                                        let _ = write_clipboard_utf16_locked(&prev, true);
                                    }
                                    unsafe {
                                        CloseClipboard();
                                    }
                                }
                                break;
                            }
                            Err(mpsc::RecvTimeoutError::Disconnected) => return,
                        }
                    }
                }
            });
        tx
    });
    let _ = tx.send(ClipboardRestoreReq {
        expected_seq,
        previous_utf16,
    });
}

/// Snapshot current Unicode clipboard text, place `text` on the clipboard for paste-based
/// injection (`DeliveryMode::Clipboard`), and schedule safe debounced restoration guarded by
/// `GetClipboardSequenceNumber()`.
pub fn stage_clipboard_for_paste(text: &str) -> bool {
    stage_clipboard_for_paste_with_ansi(text, false)
}

/// Same as [`stage_clipboard_for_paste`], and when `raw_ansi` is `true` (legacy 8-bit charsets
/// such as TCVN3, VNI Windows, VISCII, CP1258) also writes raw 8-bit bytes as `CF_TEXT` so ANSI
/// applications (`GetClipboardData(CF_TEXT)`) receive exact byte codes regardless of system ACP.
pub fn stage_clipboard_for_paste_with_ansi(text: &str, raw_ansi: bool) -> bool {
    if !open_clipboard_with_retry() {
        return false;
    }
    let prev = read_clipboard_utf16_locked();
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let ansi_buf: Option<Vec<u8>> = if raw_ansi && text.chars().all(|c| (c as u32) <= 0xFF) {
        Some(
            text.chars()
                .map(|c| c as u8)
                .chain(std::iter::once(0))
                .collect(),
        )
    } else {
        None
    };
    let ok = write_clipboard_text_locked(&wide, ansi_buf.as_deref(), true);
    let seq_after = unsafe { GetClipboardSequenceNumber() };
    unsafe {
        CloseClipboard();
    }
    if ok {
        schedule_restore(seq_after, prev);
    }
    ok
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
    if !open_clipboard_with_retry() {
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
    if !open_clipboard_with_retry() {
        return Err("Unable to open Windows clipboard.".to_string());
    }
    let cf_rtf = register_format("Rich Text Format");
    let cf_html = register_format("HTML Format");
    unsafe {
        EmptyClipboard();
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

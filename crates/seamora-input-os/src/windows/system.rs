//! Windows session lock / UAC secure desktop and sleep probe.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;

use windows_sys::Win32::System::RemoteDesktop::{
    WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTS_SESSIONSTATE_LOCK, WTSFreeMemory,
    WTSINFOEXW, WTSQuerySessionInformationW, WTSSessionInfoEx,
};
use windows_sys::Win32::System::StationsAndDesktops::{
    CloseDesktop, GetUserObjectInformationW, HDESK, OpenInputDesktop, UOI_NAME,
};
use windows_sys::Win32::System::WindowsProgramming::{
    QueryInterruptTime, QueryUnbiasedInterruptTime,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SystemParametersInfoW;
use windows_sys::core::PWSTR;

use crate::system_state::{SystemStateSample, SystemStateSource};

/// Minimum read right required to query `UOI_NAME` on the active input desktop.
const DESKTOP_READOBJECTS: u32 = 0x0001;

/// 1 second expressed in 100-nanosecond interrupt-time units (`10^7` ticks/s).
const SLEEP_GAP_THRESHOLD_100NS: u64 = 10_000_000;

/// RAII guard for memory allocated by `WTSQuerySessionInformationW`.
struct OwnedWtsMemory(*mut c_void);

impl Drop for OwnedWtsMemory {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was returned by a successful `WTSQuerySessionInformationW` call
            // and is freed exactly once on drop.
            unsafe {
                WTSFreeMemory(self.0);
            }
        }
    }
}

/// RAII guard for a Win32 desktop handle opened by `OpenInputDesktop`.
struct OwnedDesktop(HDESK);

impl Drop for OwnedDesktop {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` is a valid desktop handle returned by `OpenInputDesktop`.
            unsafe {
                CloseDesktop(self.0);
            }
        }
    }
}

/// Polls Windows lock-screen / UAC secure-desktop status and sleep/hibernation intervals.
#[derive(Debug)]
pub struct SystemStateProbe {
    /// Highest observed cumulative sleep duration (`interrupt_time - unbiased_interrupt_time`) in
    /// 100-nanosecond ticks. Tracking the running maximum prevents thread preemption between the
    /// two kernel reads from lowering the baseline and causing a false sleep report on the next
    /// poll.
    last_sleep_gap_100ns: Option<u64>,
}

impl SystemStateProbe {
    pub fn new() -> Self {
        Self {
            last_sleep_gap_100ns: current_sleep_gap_100ns(),
        }
    }
}

impl Default for SystemStateProbe {
    fn default() -> Self {
        Self::new()
    }
}

impl SystemStateSource for SystemStateProbe {
    fn sample(&mut self) -> SystemStateSample {
        // Refresh cached foreground HKL AltGr capability outside the keyboard hook.
        let _ = crate::windows::layout::global_windows_layout_monitor().refresh();
        let locked = is_wts_session_locked() || !is_input_desktop_default();
        let slept = match (self.last_sleep_gap_100ns, current_sleep_gap_100ns()) {
            (Some(prev), Some(curr)) => {
                let grew = curr.saturating_sub(prev) > SLEEP_GAP_THRESHOLD_100NS;
                self.last_sleep_gap_100ns = Some(prev.max(curr));
                grew
            }
            (None, Some(curr)) => {
                self.last_sleep_gap_100ns = Some(curr);
                false
            }
            (_, None) => false,
        };
        SystemStateSample { locked, slept }
    }
}

/// Cumulative sleep/hibernation time since boot in 100 ns units (`interrupt - unbiased`).
fn current_sleep_gap_100ns() -> Option<u64> {
    let mut interrupt_time: u64 = 0;
    let mut unbiased_time: u64 = 0;
    // Read `QueryInterruptTime` before `QueryUnbiasedInterruptTime` so preemption between calls
    // shrinks the difference rather than falsely inflating it.
    // SAFETY: Both functions write a single initialized `u64` to the provided valid out-pointers.
    unsafe {
        QueryInterruptTime(&mut interrupt_time);
        if QueryUnbiasedInterruptTime(&mut unbiased_time) == 0 {
            return None;
        }
    }
    Some(interrupt_time.saturating_sub(unbiased_time))
}

fn is_wts_session_locked() -> bool {
    let mut raw_buf: PWSTR = ptr::null_mut();
    let mut bytes_returned: u32 = 0;
    // SAFETY: `raw_buf` and `bytes_returned` are valid out-pointers; on success the OS allocates
    // a buffer that we immediately transfer into `OwnedWtsMemory`.
    let ok = unsafe {
        WTSQuerySessionInformationW(
            WTS_CURRENT_SERVER_HANDLE,
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut raw_buf,
            &mut bytes_returned,
        )
    };
    if ok == 0 || raw_buf.is_null() {
        return false;
    }
    let _guard = OwnedWtsMemory(raw_buf.cast());
    if (bytes_returned as usize) < size_of::<WTSINFOEXW>() {
        return false;
    }
    // SAFETY: `raw_buf` is valid for at least `size_of::<WTSINFOEXW>()` bytes as verified above;
    // `read_unaligned` avoids assuming stricter alignment than WTS guarantees.
    let info = unsafe { ptr::read_unaligned(raw_buf.cast::<WTSINFOEXW>()) };
    if info.Level != 1 {
        return false;
    }
    // SAFETY: `info.Level == 1` selects the `WTSInfoExLevel1` union variant.
    let flags = unsafe { info.Data.WTSInfoExLevel1.SessionFlags };
    flags as u32 == WTS_SESSIONSTATE_LOCK
}

/// Returns `true` only when the active input desktop can be opened and its name is `"Default"`.
/// Any failure (e.g. UAC secure desktop, Winlogon lock screen, Session 0) fails closed (`false`).
fn is_input_desktop_default() -> bool {
    // SAFETY: `OpenInputDesktop` takes scalar flags and access mask with no pointer preconditions.
    let raw_desk = unsafe { OpenInputDesktop(0, 0, DESKTOP_READOBJECTS) };
    if raw_desk.is_null() {
        return false;
    }
    let desk = OwnedDesktop(raw_desk);
    let mut buf = [0u16; 128];
    let mut needed_bytes: u32 = 0;
    let buf_bytes = (buf.len() * size_of::<u16>()) as u32;
    // SAFETY: `desk.0` is a valid desktop handle with `DESKTOP_READOBJECTS`, `buf` is writable for
    // `buf_bytes` bytes, and `needed_bytes` is a valid out-pointer.
    let ok = unsafe {
        GetUserObjectInformationW(
            desk.0.cast(),
            UOI_NAME,
            buf.as_mut_ptr().cast(),
            buf_bytes,
            &mut needed_bytes,
        )
    };
    if ok == 0 || needed_bytes == 0 {
        return false;
    }
    let mut unit_len = (needed_bytes as usize / size_of::<u16>()).min(buf.len());
    while unit_len > 0 && buf[unit_len - 1] == 0 {
        unit_len -= 1;
    }
    utf16_eq_ascii_ignore_case(&buf[..unit_len], b"Default")
}

fn utf16_eq_ascii_ignore_case(units: &[u16], ascii: &[u8]) -> bool {
    units.len() == ascii.len()
        && units
            .iter()
            .zip(ascii.iter())
            .all(|(&u, &b)| u <= 0x7F && (u as u8).eq_ignore_ascii_case(&b))
}

// Win32 accessibility shortcut constants and structs are defined locally because windows-sys in
// this crate does not enable Win32_UI_Accessibility.
const SPI_GETFILTERKEYS: u32 = 0x0032;
const SPI_SETFILTERKEYS: u32 = 0x0033;
const SPI_GETSTICKYKEYS: u32 = 0x003A;
const SPI_SETSTICKYKEYS: u32 = 0x003B;

const FKF_FILTERKEYSON: u32 = 0x0000_0001;
const FKF_HOTKEYACTIVE: u32 = 0x0000_0004;
const FKF_CONFIRMHOTKEY: u32 = 0x0000_0008;

const SKF_STICKYKEYSON: u32 = 0x0000_0001;
const SKF_HOTKEYACTIVE: u32 = 0x0000_0004;
const SKF_CONFIRMHOTKEY: u32 = 0x0000_0008;

#[repr(C)]
#[derive(Clone, Copy)]
struct FilterKeys {
    cb_size: u32,
    dw_flags: u32,
    i_wait_msec: u32,
    i_delay_msec: u32,
    i_repeat_msec: u32,
    i_bounce_msec: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct StickyKeys {
    cb_size: u32,
    dw_flags: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SavedFlags {
    original: u32,
    written: u32,
}

fn suppress_shortcut_flags(
    current: u32,
    on_bit: u32,
    hotkey_active_bit: u32,
    confirm_hotkey_bit: u32,
) -> Option<u32> {
    if (current & on_bit) != 0 || (current & hotkey_active_bit) == 0 {
        return None;
    }
    Some(current & !(hotkey_active_bit | confirm_hotkey_bit))
}

fn restore_shortcut_flags(current: u32, saved: SavedFlags) -> Option<u32> {
    (current == saved.written).then_some(saved.original)
}

// Temporarily suppresses Windows Filter Keys (hold Right Shift 8 s) and Sticky Keys (5 Shift taps)
// activation shortcuts while Right Shift is used as the voice hotkey, without persisting changes.
#[derive(Debug)]
pub struct AccessibilityShortcutGuard {
    filter_keys: Option<SavedFlags>,
    sticky_keys: Option<SavedFlags>,
}

impl AccessibilityShortcutGuard {
    pub fn new() -> Self {
        let filter_keys = suppress_filter_keys();
        let sticky_keys = suppress_sticky_keys();
        Self {
            filter_keys,
            sticky_keys,
        }
    }
}

impl Default for AccessibilityShortcutGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for AccessibilityShortcutGuard {
    fn drop(&mut self) {
        if let Some(saved) = self.filter_keys.take() {
            restore_filter_keys(saved);
        }
        if let Some(saved) = self.sticky_keys.take() {
            restore_sticky_keys(saved);
        }
    }
}

fn suppress_filter_keys() -> Option<SavedFlags> {
    let mut fk = FilterKeys {
        cb_size: size_of::<FilterKeys>() as u32,
        dw_flags: 0,
        i_wait_msec: 0,
        i_delay_msec: 0,
        i_repeat_msec: 0,
        i_bounce_msec: 0,
    };
    let size = fk.cb_size;
    // SAFETY: fk is a valid FILTERKEYS struct with cb_size set to its byte size.
    let ok = unsafe { SystemParametersInfoW(SPI_GETFILTERKEYS, size, (&raw mut fk).cast(), 0) };
    if ok == 0 {
        return None;
    }
    let original = fk.dw_flags;
    let written = suppress_shortcut_flags(
        original,
        FKF_FILTERKEYSON,
        FKF_HOTKEYACTIVE,
        FKF_CONFIRMHOTKEY,
    )?;
    fk.dw_flags = written;
    // SAFETY: fk is an initialized FILTERKEYS struct with matching cb_size; fWinIni = 0 applies
    // in memory only without persisting to the user profile.
    let set_ok = unsafe { SystemParametersInfoW(SPI_SETFILTERKEYS, size, (&raw mut fk).cast(), 0) };
    (set_ok != 0).then_some(SavedFlags { original, written })
}

fn restore_filter_keys(saved: SavedFlags) {
    let mut fk = FilterKeys {
        cb_size: size_of::<FilterKeys>() as u32,
        dw_flags: 0,
        i_wait_msec: 0,
        i_delay_msec: 0,
        i_repeat_msec: 0,
        i_bounce_msec: 0,
    };
    let size = fk.cb_size;
    // SAFETY: fk is a valid FILTERKEYS struct with cb_size set to its byte size.
    let ok = unsafe { SystemParametersInfoW(SPI_GETFILTERKEYS, size, (&raw mut fk).cast(), 0) };
    if ok == 0 {
        return;
    }
    if let Some(original) = restore_shortcut_flags(fk.dw_flags, saved) {
        fk.dw_flags = original;
        // SAFETY: fk is an initialized FILTERKEYS struct with matching cb_size; fWinIni = 0
        // restores the previous in-memory flags without touching persisted settings.
        let _ = unsafe { SystemParametersInfoW(SPI_SETFILTERKEYS, size, (&raw mut fk).cast(), 0) };
    }
}

fn suppress_sticky_keys() -> Option<SavedFlags> {
    let mut sk = StickyKeys {
        cb_size: size_of::<StickyKeys>() as u32,
        dw_flags: 0,
    };
    let size = sk.cb_size;
    // SAFETY: sk is a valid STICKYKEYS struct with cb_size set to its byte size.
    let ok = unsafe { SystemParametersInfoW(SPI_GETSTICKYKEYS, size, (&raw mut sk).cast(), 0) };
    if ok == 0 {
        return None;
    }
    let original = sk.dw_flags;
    let written = suppress_shortcut_flags(
        original,
        SKF_STICKYKEYSON,
        SKF_HOTKEYACTIVE,
        SKF_CONFIRMHOTKEY,
    )?;
    sk.dw_flags = written;
    // SAFETY: sk is an initialized STICKYKEYS struct with matching cb_size; fWinIni = 0 applies
    // in memory only without persisting to the user profile.
    let set_ok = unsafe { SystemParametersInfoW(SPI_SETSTICKYKEYS, size, (&raw mut sk).cast(), 0) };
    (set_ok != 0).then_some(SavedFlags { original, written })
}

fn restore_sticky_keys(saved: SavedFlags) {
    let mut sk = StickyKeys {
        cb_size: size_of::<StickyKeys>() as u32,
        dw_flags: 0,
    };
    let size = sk.cb_size;
    // SAFETY: sk is a valid STICKYKEYS struct with cb_size set to its byte size.
    let ok = unsafe { SystemParametersInfoW(SPI_GETSTICKYKEYS, size, (&raw mut sk).cast(), 0) };
    if ok == 0 {
        return;
    }
    if let Some(original) = restore_shortcut_flags(sk.dw_flags, saved) {
        sk.dw_flags = original;
        // SAFETY: sk is an initialized STICKYKEYS struct with matching cb_size; fWinIni = 0
        // restores the previous in-memory flags without touching persisted settings.
        let _ = unsafe { SystemParametersInfoW(SPI_SETSTICKYKEYS, size, (&raw mut sk).cast(), 0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FKF_AVAILABLE: u32 = 0x0000_0002;
    const FKF_HOTKEYSOUND: u32 = 0x0000_0010;
    const SKF_AVAILABLE: u32 = 0x0000_0002;
    const SKF_HOTKEYSOUND: u32 = 0x0000_0010;

    #[test]
    fn suppress_clears_only_hotkey_and_confirm_bits_when_feature_is_off() {
        let initial = FKF_AVAILABLE | FKF_HOTKEYACTIVE | FKF_CONFIRMHOTKEY | FKF_HOTKEYSOUND;
        let written = suppress_shortcut_flags(
            initial,
            FKF_FILTERKEYSON,
            FKF_HOTKEYACTIVE,
            FKF_CONFIRMHOTKEY,
        );
        assert_eq!(written, Some(FKF_AVAILABLE | FKF_HOTKEYSOUND));

        let sk_initial = SKF_AVAILABLE | SKF_HOTKEYACTIVE | SKF_HOTKEYSOUND;
        let sk_written = suppress_shortcut_flags(
            sk_initial,
            SKF_STICKYKEYSON,
            SKF_HOTKEYACTIVE,
            SKF_CONFIRMHOTKEY,
        );
        assert_eq!(sk_written, Some(SKF_AVAILABLE | SKF_HOTKEYSOUND));
    }

    #[test]
    fn suppress_skips_when_feature_on_or_hotkey_already_inactive() {
        let already_on = FKF_FILTERKEYSON | FKF_HOTKEYACTIVE | FKF_CONFIRMHOTKEY;
        assert_eq!(
            suppress_shortcut_flags(
                already_on,
                FKF_FILTERKEYSON,
                FKF_HOTKEYACTIVE,
                FKF_CONFIRMHOTKEY,
            ),
            None
        );

        let hotkey_off = SKF_AVAILABLE | SKF_CONFIRMHOTKEY;
        assert_eq!(
            suppress_shortcut_flags(
                hotkey_off,
                SKF_STICKYKEYSON,
                SKF_HOTKEYACTIVE,
                SKF_CONFIRMHOTKEY,
            ),
            None
        );
    }

    #[test]
    fn restore_only_writes_when_current_flags_still_match_written() {
        let saved = SavedFlags {
            original: FKF_AVAILABLE | FKF_HOTKEYACTIVE | FKF_CONFIRMHOTKEY,
            written: FKF_AVAILABLE,
        };
        assert_eq!(
            restore_shortcut_flags(saved.written, saved),
            Some(saved.original)
        );
        assert_eq!(
            restore_shortcut_flags(saved.written | FKF_FILTERKEYSON, saved),
            None
        );
        assert_eq!(restore_shortcut_flags(saved.original, saved), None);
    }

    #[test]
    fn win32_struct_sizes_match_abi() {
        assert_eq!(size_of::<FilterKeys>(), 24);
        assert_eq!(size_of::<StickyKeys>(), 8);
    }
}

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

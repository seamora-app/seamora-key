#![allow(unsafe_code)]

//! macOS session lock and system sleep probe.

use std::ffi::c_void;

use objc2_core_foundation::{CFDictionary, CFString};
use objc2_core_graphics::CGSessionCopyCurrentDictionary;

use crate::system_state::{SystemStateSample, SystemStateSource};

const SLEEP_THRESHOLD_NS: u64 = 1_000_000_000;
const K_CF_NUMBER_SINT32_TYPE: isize = 3;

#[repr(C)]
#[derive(Default)]
struct MachTimebaseInfo {
    numer: u32,
    denom: u32,
}

unsafe extern "C" {
    fn mach_absolute_time() -> u64;
    fn mach_continuous_time() -> u64;
    fn mach_timebase_info(info: *mut MachTimebaseInfo) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFDictionaryGetValue(the_dict: *const c_void, key: *const c_void) -> *const c_void;
    fn CFGetTypeID(cf: *const c_void) -> usize;
    fn CFBooleanGetTypeID() -> usize;
    fn CFBooleanGetValue(boolean: *const c_void) -> u8;
    fn CFNumberGetTypeID() -> usize;
    fn CFNumberGetValue(number: *const c_void, the_type: isize, value_ptr: *mut c_void) -> u8;
}

/// Polls macOS login-session console/lock state and monotonic-vs-continuous sleep drift.
#[derive(Debug)]
pub struct SystemStateProbe {
    timebase_numer: u64,
    timebase_denom: u64,
    last_sleep_gap_ns: u64,
}

impl SystemStateProbe {
    pub fn new() -> Self {
        let (timebase_numer, timebase_denom) = read_timebase();
        let initial_gap = ticks_to_ns(read_sleep_gap_ticks(), timebase_numer, timebase_denom);
        Self {
            timebase_numer,
            timebase_denom,
            last_sleep_gap_ns: initial_gap,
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
        let locked = is_session_locked();
        let current_gap_ns = ticks_to_ns(
            read_sleep_gap_ticks(),
            self.timebase_numer,
            self.timebase_denom,
        );
        let slept = current_gap_ns.saturating_sub(self.last_sleep_gap_ns) > SLEEP_THRESHOLD_NS;
        self.last_sleep_gap_ns = current_gap_ns;
        SystemStateSample { locked, slept }
    }
}

fn read_timebase() -> (u64, u64) {
    let mut info = MachTimebaseInfo::default();
    // SAFETY: `info` is a valid, aligned writable `MachTimebaseInfo` out-parameter.
    let rc = unsafe { mach_timebase_info(&mut info) };
    if rc == 0 && info.numer > 0 && info.denom > 0 {
        (u64::from(info.numer), u64::from(info.denom))
    } else {
        (1, 1)
    }
}

fn read_sleep_gap_ticks() -> u64 {
    // Read `mach_absolute_time` first so normal execution latency never makes `abs > cont`.
    // SAFETY: Both Mach time functions take no pointers and are thread-safe.
    let abs = unsafe { mach_absolute_time() };
    // SAFETY: Thread-safe Mach time query.
    let cont = unsafe { mach_continuous_time() };
    cont.saturating_sub(abs)
}

fn ticks_to_ns(ticks: u64, numer: u64, denom: u64) -> u64 {
    if denom == 0 {
        return ticks;
    }
    let scaled = (u128::from(ticks) * u128::from(numer)) / u128::from(denom);
    u64::try_from(scaled).unwrap_or(u64::MAX)
}

fn is_session_locked() -> bool {
    let Some(dict) = CGSessionCopyCurrentDictionary() else {
        // Missing session dictionary fails closed as locked.
        return true;
    };
    let dict_ptr = (&*dict as *const CFDictionary).cast::<c_void>();

    match dict_bool_value(dict_ptr, "CGSSessionScreenIsLocked") {
        DictBool::Present(true) | DictBool::Unreadable => return true,
        DictBool::Present(false) | DictBool::Absent => {}
    }

    match dict_bool_value(dict_ptr, "kCGSSessionOnConsoleKey") {
        DictBool::Present(true) => false,
        DictBool::Present(false) | DictBool::Absent | DictBool::Unreadable => true,
    }
}

enum DictBool {
    Present(bool),
    Absent,
    Unreadable,
}

fn dict_bool_value(dict_ptr: *const c_void, key_name: &str) -> DictBool {
    let key = CFString::from_str(key_name);
    let key_ptr = (&*key as *const CFString).cast::<c_void>();
    // SAFETY: `dict_ptr` is a live `CFDictionaryRef` owned by the caller for this scope, and
    // `key_ptr` is a live `CFStringRef` owned by `key`.
    let val = unsafe { CFDictionaryGetValue(dict_ptr, key_ptr) };
    if val.is_null() {
        return DictBool::Absent;
    }
    // SAFETY: `val` is a non-null `CFTypeRef` borrowed from `dict_ptr`.
    let type_id = unsafe { CFGetTypeID(val) };
    // SAFETY: `CFBooleanGetTypeID` returns a process-global constant type ID.
    if type_id == unsafe { CFBooleanGetTypeID() } {
        // SAFETY: `type_id` confirmed `val` is a valid `CFBooleanRef`.
        return DictBool::Present(unsafe { CFBooleanGetValue(val) != 0 });
    }
    // SAFETY: `CFNumberGetTypeID` returns a process-global constant type ID.
    if type_id == unsafe { CFNumberGetTypeID() } {
        let mut raw: i32 = 0;
        // SAFETY: `type_id` confirmed `val` is a valid `CFNumberRef` and `raw` is writable.
        let ok = unsafe {
            CFNumberGetValue(
                val,
                K_CF_NUMBER_SINT32_TYPE,
                (&mut raw as *mut i32).cast::<c_void>(),
            )
        };
        if ok != 0 {
            return DictBool::Present(raw != 0);
        }
    }
    DictBool::Unreadable
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks_to_ns_handles_apple_silicon_and_intel_ratios() {
        assert_eq!(ticks_to_ns(1_000, 1, 1), 1_000);
        assert_eq!(ticks_to_ns(24_000_000, 125, 3), 1_000_000_000);
        assert_eq!(ticks_to_ns(u64::MAX, 125, 3), u64::MAX);
    }
}

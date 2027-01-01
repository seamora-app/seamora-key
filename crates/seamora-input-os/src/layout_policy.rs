#![forbid(unsafe_code)]

//! Pure safe Rust keyboard-layout AltGr capability cache and `ToUnicodeEx` output classifier.
//!
//! Used by `WindowsLayoutMonitor` outside `WH_KEYBOARD_LL` and unit-tested cross-platform.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, AtomicUsize, Ordering};

/// Maximum cached `HKL` entries before clearing old entries so arbitrary `HKL` churn stays bounded.
pub const MAX_CACHED_HKLS: usize = 64;

/// Number of lock-free `(hkl, has_alt_gr)` slots queried directly inside `WH_KEYBOARD_LL` /
/// `HookGate::on_key` without acquiring any mutex or calling `ToUnicodeEx`.
pub const LOCK_FREE_HKL_SLOTS: usize = 16;

const SLOT_VALID_BIT: u64 = 0b10;
const SLOT_ALT_GR_BIT: u64 = 0b01;
const SLOT_HASHED_BIT: u64 = 1u64 << 63;

fn encode_hkl_slot_key(raw_hkl: isize) -> u64 {
    // Every real Win32 `HKL` fits losslessly in a sign-extended 32-bit integer (`0xXXXX_YYYY`).
    if raw_hkl == (raw_hkl as i32) as isize {
        ((raw_hkl as u32 as u64) << 2) | SLOT_VALID_BIT
    } else {
        // Synthetic 64-bit test identifiers use a 61-bit SplitMix64 digest with bit 63 set.
        let mut z = (raw_hkl as u64).wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        let tag61 = z & 0x1FFF_FFFF_FFFF_FFFF;
        SLOT_HASHED_BIT | (tag61 << 2) | SLOT_VALID_BIT
    }
}

/// Lock-free `(HKL, has_alt_gr)` snapshot readable inside keyboard hook callbacks with zero
/// mutexes and zero `ToUnicodeEx` calls (`MF-06`).
///
/// - When `live_hkl == 0` (foreground HWND or thread ID unknown), [`Self::resolve_for_live_hkl`]
///   returns fail-safe `true` immediately.
/// - When `live_hkl` matches a verified slot in the ring, returns its exact `has_alt_gr` in `O(1)`
///   atomic loads (zero 250 ms hot-switch stale window).
/// - When `live_hkl` is not yet in the lock-free ring (e.g. first microsecond after switching to a
///   never-before-seen layout), records `pending_unprobed_hkl` for immediate out-of-hook probing
///   and returns fail-safe `true` so AltGr text chords are never swallowed.
#[derive(Debug)]
pub struct AtomicLayoutAltGrSnapshot {
    slots: [AtomicU64; LOCK_FREE_HKL_SLOTS],
    write_cursor: AtomicUsize,
    active_has_alt_gr: Arc<AtomicBool>,
    pending_unprobed_hkl: AtomicIsize,
}

impl Default for AtomicLayoutAltGrSnapshot {
    fn default() -> Self {
        Self::new(true)
    }
}

impl AtomicLayoutAltGrSnapshot {
    pub fn new(initial_fail_safe: bool) -> Self {
        Self {
            slots: std::array::from_fn(|_| AtomicU64::new(0)),
            write_cursor: AtomicUsize::new(0),
            active_has_alt_gr: Arc::new(AtomicBool::new(initial_fail_safe)),
            pending_unprobed_hkl: AtomicIsize::new(0),
        }
    }

    pub fn active_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.active_has_alt_gr)
    }

    pub fn set_active_flag(&self, has_alt_gr: bool) {
        self.active_has_alt_gr.store(has_alt_gr, Ordering::Release);
    }

    /// Record a verified `(raw_hkl, has_alt_gr)` pair into the lock-free ring and update the
    /// active capability flag.
    pub fn publish_verified(&self, raw_hkl: isize, has_alt_gr: bool) {
        if raw_hkl == 0 {
            self.active_has_alt_gr.store(true, Ordering::Release);
            return;
        }
        let key = encode_hkl_slot_key(raw_hkl);
        let packed = key | u64::from(has_alt_gr);

        for slot in &self.slots {
            let cur = slot.load(Ordering::Acquire);
            if (cur & !SLOT_ALT_GR_BIT) == key {
                slot.store(packed, Ordering::Release);
                let _ = self.pending_unprobed_hkl.compare_exchange(
                    raw_hkl,
                    0,
                    Ordering::AcqRel,
                    Ordering::Relaxed,
                );
                self.active_has_alt_gr.store(has_alt_gr, Ordering::Release);
                return;
            }
        }

        let idx = self.write_cursor.fetch_add(1, Ordering::AcqRel) % LOCK_FREE_HKL_SLOTS;
        self.slots[idx].store(packed, Ordering::Release);
        let _ = self.pending_unprobed_hkl.compare_exchange(
            raw_hkl,
            0,
            Ordering::AcqRel,
            Ordering::Relaxed,
        );
        self.active_has_alt_gr.store(has_alt_gr, Ordering::Release);
    }

    /// Clear all lock-free entries (when the backing bounded map resets on capacity churn).
    pub fn clear(&self) {
        for slot in &self.slots {
            slot.store(0, Ordering::Release);
        }
    }

    /// Take any unprobed `HKL` observed by a hook callback since the last out-of-hook probe.
    pub fn take_pending_unprobed_hkl(&self) -> Option<isize> {
        let raw = self.pending_unprobed_hkl.swap(0, Ordering::AcqRel);
        (raw != 0).then_some(raw)
    }

    /// Lock-free lookup of `live_hkl` safe to invoke directly inside `WH_KEYBOARD_LL` /
    /// `HookGate::on_key`.
    ///
    /// Returns `(has_alt_gr, needs_async_probe)` where `has_alt_gr` fails safe to `true` whenever
    /// `live_hkl == 0` or `live_hkl` has not yet been probed outside the hook.
    pub fn resolve_for_live_hkl(&self, live_hkl: isize) -> (bool, bool) {
        if live_hkl == 0 {
            return (true, false);
        }
        let key = encode_hkl_slot_key(live_hkl);
        for slot in &self.slots {
            let cur = slot.load(Ordering::Acquire);
            if (cur & !SLOT_ALT_GR_BIT) == key {
                return ((cur & SLOT_ALT_GR_BIT) != 0, false);
            }
        }
        let prev = self.pending_unprobed_hkl.swap(live_hkl, Ordering::AcqRel);
        (true, prev != live_hkl)
    }
}

/// Classify a single `ToUnicodeEx` call output under `Ctrl+Alt` (`vk` in `0x20..=0xDF`).
///
/// - `rc < 0` indicates an AltGr dead-key mapping (e.g. `AltGr+~` on DE/FR/PT-BR) -> `true`.
/// - `rc > 0` indicates translated UTF-16 characters: returns `true` if any decoded scalar is a
///   printable non-control character, excluding plain ASCII space `' '` on `VK_SPACE` (`0x20`)
///   (while counting `U+00A0` NBSP on `VK_SPACE` as AltGr text!).
/// - `rc == 0` -> `false`.
pub fn classify_to_unicode_alt_gr_output(vk: u32, rc: i32, utf16_buf: &[u16]) -> bool {
    if rc < 0 {
        return true;
    }
    if rc == 0 {
        return false;
    }
    let len = (rc as usize).min(utf16_buf.len());
    for decoded in char::decode_utf16(utf16_buf[..len].iter().copied()) {
        let Ok(ch) = decoded else {
            // Unpaired surrogate still indicates a non-empty layout character mapping.
            return true;
        };
        if ch.is_control() {
            continue;
        }
        if vk == 0x20 && ch == ' ' {
            continue;
        }
        return true;
    }
    false
}

/// Bounded `HKL -> has_alt_gr` cache backed by [`AtomicLayoutAltGrSnapshot`] shared with
/// `HookGate`, `WindowsCaptureHook`, and `validate_voice_hotkey`.
#[derive(Debug)]
pub struct LayoutAltGrCache {
    by_hkl: HashMap<isize, bool>,
    snapshot: Arc<AtomicLayoutAltGrSnapshot>,
}

impl Default for LayoutAltGrCache {
    fn default() -> Self {
        Self::new(true)
    }
}

impl LayoutAltGrCache {
    /// Create a cache initialized with `initial_fail_safe` (`true` until a concrete non-AltGr
    /// layout is observed).
    pub fn new(initial_fail_safe: bool) -> Self {
        Self {
            by_hkl: HashMap::with_capacity(8),
            snapshot: Arc::new(AtomicLayoutAltGrSnapshot::new(initial_fail_safe)),
        }
    }

    pub fn snapshot(&self) -> Arc<AtomicLayoutAltGrSnapshot> {
        Arc::clone(&self.snapshot)
    }

    pub fn active_flag(&self) -> Arc<AtomicBool> {
        self.snapshot.active_flag()
    }

    pub fn current(&self) -> bool {
        self.snapshot.active_flag().load(Ordering::Acquire)
    }

    pub fn cached_len(&self) -> usize {
        self.by_hkl.len()
    }

    /// Resolve whether `hkl` (`0` = unknown -> fail-safe `true`) has an AltGr layer, consulting
    /// the cache first and invoking `probe_fn(hkl)` (`Some(has_alt_gr)` or `None` on probe error
    /// -> fail-safe `true`, NOT cached when transient error) at most once per distinct `HKL`.
    pub fn observe_hkl<F>(&mut self, hkl: isize, probe_fn: F) -> bool
    where
        F: FnOnce(isize) -> Option<bool>,
    {
        if hkl == 0 {
            self.snapshot.set_active_flag(true);
            return true;
        }
        if let Some(&cached) = self.by_hkl.get(&hkl) {
            self.snapshot.publish_verified(hkl, cached);
            return cached;
        }
        match probe_fn(hkl) {
            Some(determined) => {
                if self.by_hkl.len() >= MAX_CACHED_HKLS {
                    self.by_hkl.clear();
                    self.snapshot.clear();
                }
                self.by_hkl.insert(hkl, determined);
                self.snapshot.publish_verified(hkl, determined);
                determined
            }
            // Fail-safe `true` when layout inspection is indeterminate; do not poison cache.
            None => {
                self.snapshot.set_active_flag(true);
                true
            }
        }
    }
}

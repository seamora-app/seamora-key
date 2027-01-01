//! Windows foreground keyboard layout AltGr monitor (`WindowsLayoutMonitor`).
//!
//! Runs strictly outside `WH_KEYBOARD_LL`: resolves the foreground window thread's `HKL`, caches
//! `HKL -> layout_has_alt_gr` in [`LayoutAltGrCache`], probes `VK 0x20..=0xDF` via
//! `ToUnicodeEx(..., wFlags = 0x0004)` (preserving kernel dead-key state on Windows 10 1607+),
//! fails safe to `true` whenever `HKL` cannot be inspected, and publishes lock-free updates via
//! `Arc<AtomicBool>`.

use std::mem::size_of;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardLayout, HKL, MAPVK_VK_TO_VSC, MapVirtualKeyExW, ToUnicodeEx, VK_CONTROL,
    VK_LCONTROL, VK_LSHIFT, VK_MENU, VK_RMENU, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId,
    PostThreadMessageW, WM_APP,
};

use crate::layout_policy::{
    AtomicLayoutAltGrSnapshot, LayoutAltGrCache, classify_to_unicode_alt_gr_output,
};

/// Windows 10 1607+ flag instructing `ToUnicodeEx` not to mutate kernel dead-key state.
pub const TO_UNICODE_DO_NOT_CHANGE_DEAD_KEY_STATE: u32 = 0x0004;

/// Custom Win32 thread message waking a registered hook message loop to probe a newly switched
/// `HKL` via `ToUnicodeEx` immediately after `WH_KEYBOARD_LL` returns.
pub const WM_APP_REFRESH_LAYOUT: u32 = WM_APP + 0x4C;

/// Global process-wide [`WindowsLayoutMonitor`] sharing the `HKL` cache across hotkey validation,
/// `WindowsCaptureHook`, `HookGate`, and `SystemStateProbe`.
pub fn global_windows_layout_monitor() -> &'static WindowsLayoutMonitor {
    static MONITOR: OnceLock<WindowsLayoutMonitor> = OnceLock::new();
    MONITOR.get_or_init(WindowsLayoutMonitor::new)
}

/// Thread-safe foreground `HKL` monitor publishing lock-free `(HKL, has_alt_gr)` snapshots.
pub struct WindowsLayoutMonitor {
    cache: Mutex<LayoutAltGrCache>,
    snapshot: Arc<AtomicLayoutAltGrSnapshot>,
    refresh_thread_id: AtomicU32,
}

impl Default for WindowsLayoutMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowsLayoutMonitor {
    /// Construct and immediately prime from the current foreground window's `HKL`.
    pub fn new() -> Self {
        let cache = LayoutAltGrCache::new(true);
        let snapshot = cache.snapshot();
        let monitor = Self {
            cache: Mutex::new(cache),
            snapshot,
            refresh_thread_id: AtomicU32::new(0),
        };
        let _ = monitor.refresh();
        monitor
    }

    /// Lock-free `(HKL, has_alt_gr)` snapshot safe for direct queries inside `WH_KEYBOARD_LL`.
    pub fn snapshot(&self) -> Arc<AtomicLayoutAltGrSnapshot> {
        Arc::clone(&self.snapshot)
    }

    /// Shared lock-free flag reflecting the most recently refreshed foreground layout capability.
    pub fn active_layout_has_alt_gr(&self) -> Arc<AtomicBool> {
        self.snapshot.active_flag()
    }

    /// Register (or clear with `0`) a Win32 message-loop thread ID to receive
    /// [`WM_APP_REFRESH_LAYOUT`] whenever an unprobed `HKL` is seen inside a hook callback.
    pub fn register_refresh_thread(&self, thread_id: u32) {
        self.refresh_thread_id.store(thread_id, Ordering::Release);
    }

    /// Lock-free live foreground `HKL` capability lookup safe to call inside `WH_KEYBOARD_LL` /
    /// `HookGate::on_key` (`MF-06`).
    ///
    /// - Never acquires a `Mutex` or `try_lock`.
    /// - Never calls `ToUnicodeEx` or `GetKeyboardLayout(0)`.
    /// - Fails safe to `true` when the foreground HWND/TID is invalid or when `HKL` has not yet
    ///   been probed, posting [`WM_APP_REFRESH_LAYOUT`] so the message loop probes it immediately
    ///   outside the hook callback.
    pub fn resolve_live_foreground_has_alt_gr(&self) -> bool {
        let raw_hkl = query_foreground_raw_hkl();
        let (has_alt_gr, needs_async_probe) = self.snapshot.resolve_for_live_hkl(raw_hkl);
        if needs_async_probe {
            let tid = self.refresh_thread_id.load(Ordering::Acquire);
            if tid != 0 {
                // SAFETY: `PostThreadMessageW` is non-blocking and safe from a hook callback.
                unsafe {
                    let _ = PostThreadMessageW(tid, WM_APP_REFRESH_LAYOUT, 0, 0);
                }
            }
        }
        has_alt_gr
    }

    /// Sample the current foreground thread's `HKL` (and any unprobed `HKL` observed by a hook
    /// callback) outside the keyboard hook, probing via `ToUnicodeEx(..., 0x0004)` and updating
    /// both the bounded cache and lock-free snapshot.
    pub fn refresh(&self) -> bool {
        if let Some(pending) = self.snapshot.take_pending_unprobed_hkl() {
            let _ = self.observe_raw_hkl(pending);
        }
        let raw_hkl = query_foreground_raw_hkl();
        self.observe_raw_hkl(raw_hkl)
    }

    /// Observe an explicit `HKL` value (exposed for tests and deterministic verification).
    pub fn observe_raw_hkl(&self, raw_hkl: isize) -> bool {
        let mut guard = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        guard.observe_hkl(raw_hkl, |hkl_val| probe_hkl_has_alt_gr(hkl_val as HKL))
    }
}

/// Resolve the active foreground focus thread's raw `HKL` without ever falling back to
/// `GetKeyboardLayout(0)` (`MF-06`: daemon thread layout could falsely report `false` when the
/// foreground HWND or thread ID is unavailable).
pub fn query_foreground_raw_hkl() -> isize {
    // SAFETY: `GetForegroundWindow` has no preconditions and may return null.
    let fg = unsafe { GetForegroundWindow() };
    if fg.is_null() {
        return 0;
    }
    // SAFETY: `fg` is an opaque Win32 HWND; null PID pointer is explicitly supported.
    let fg_thread = unsafe { GetWindowThreadProcessId(fg, std::ptr::null_mut()) };
    if fg_thread == 0 {
        return 0;
    }
    // Prefer child focus thread `HKL` when `hwndFocus` belongs to an embedded thread (e.g. UWP).
    // SAFETY: `GUITHREADINFO` is a plain Win32 POD struct; setting `cbSize` initializes it.
    let mut info: GUITHREADINFO = unsafe { std::mem::zeroed() };
    info.cbSize = size_of::<GUITHREADINFO>() as u32;
    let active_tid = if unsafe { GetGUIThreadInfo(fg_thread, &mut info) } != 0
        && !info.hwndFocus.is_null()
    {
        // SAFETY: `info.hwndFocus` is a non-null HWND returned by `GetGUIThreadInfo`.
        let focus_tid = unsafe { GetWindowThreadProcessId(info.hwndFocus, std::ptr::null_mut()) };
        if focus_tid != 0 { focus_tid } else { fg_thread }
    } else {
        fg_thread
    };
    // SAFETY: `active_tid` is strictly non-zero, so `GetKeyboardLayout` never queries thread 0.
    (unsafe { GetKeyboardLayout(active_tid) }) as isize
}

/// Inspect `hkl` via `ToUnicodeEx(..., wFlags = 0x0004)` under `Ctrl+Alt` (and `Ctrl+Alt+Shift`)
/// across `VK 0x20..=0xDF`.
///
/// Returns `None` if `hkl` is null or `ToUnicodeEx(..., 0x0004)` fails to translate even basic
/// unmodified alphanumeric keys (causing [`LayoutAltGrCache`] to fail safe to `true`).
#[expect(
    clippy::not_unsafe_ptr_arg_deref,
    reason = "HKL is an opaque Win32 keyboard layout handle validated by the OS, not a memory pointer"
)]
pub fn probe_hkl_has_alt_gr(hkl: HKL) -> Option<bool> {
    if hkl.is_null() {
        return None;
    }

    // Verify `ToUnicodeEx(..., wFlags = 0x0004)` is functional on `hkl` without modifiers.
    let plain_state = [0u8; 256];
    let mut buf = [0u16; 8];
    let mut base_responsive = false;
    for vk in 0x30u32..=0x5Au32 {
        // SAFETY: `MapVirtualKeyExW` takes scalar VK/mode and an opaque `HKL`.
        let scan = unsafe { MapVirtualKeyExW(vk, MAPVK_VK_TO_VSC, hkl) };
        // SAFETY: `plain_state` is a 256-byte key state array and `buf` holds 8 `u16` elements.
        let rc = unsafe {
            ToUnicodeEx(
                vk,
                scan,
                plain_state.as_ptr(),
                buf.as_mut_ptr(),
                buf.len() as i32,
                TO_UNICODE_DO_NOT_CHANGE_DEAD_KEY_STATE,
                hkl,
            )
        };
        if rc != 0 {
            base_responsive = true;
            break;
        }
    }
    if !base_responsive {
        return None;
    }

    let mut ctrl_alt = [0u8; 256];
    ctrl_alt[VK_CONTROL as usize] = 0x80;
    ctrl_alt[VK_LCONTROL as usize] = 0x80;
    ctrl_alt[VK_MENU as usize] = 0x80;
    ctrl_alt[VK_RMENU as usize] = 0x80;

    let mut ctrl_alt_shift = ctrl_alt;
    ctrl_alt_shift[VK_SHIFT as usize] = 0x80;
    ctrl_alt_shift[VK_LSHIFT as usize] = 0x80;

    for state in [&ctrl_alt, &ctrl_alt_shift] {
        for vk in 0x20u32..=0xDFu32 {
            // SAFETY: `MapVirtualKeyExW` takes scalar VK/mode and an opaque `HKL`.
            let scan = unsafe { MapVirtualKeyExW(vk, MAPVK_VK_TO_VSC, hkl) };
            // SAFETY: `state` is a 256-byte key state array and `buf` holds 8 `u16` elements.
            let rc = unsafe {
                ToUnicodeEx(
                    vk,
                    scan,
                    state.as_ptr(),
                    buf.as_mut_ptr(),
                    buf.len() as i32,
                    TO_UNICODE_DO_NOT_CHANGE_DEAD_KEY_STATE,
                    hkl,
                )
            };
            if classify_to_unicode_alt_gr_output(vk, rc, &buf) {
                return Some(true);
            }
        }
    }

    Some(false)
}

#![allow(unsafe_code)]

//! Low-CPU main-thread event loop helper for background Host processes.
//!
//! On macOS, drives the current thread's `CFRunLoop` (which MUST be the main thread when used
//! with main-thread-only APIs such as TIS input-source queries) using a keep-alive timer so
//! `CFRunLoopRunInMode` blocks in the kernel instead of spinning.

use std::time::Duration;

const MIN_INTERVAL: Duration = Duration::from_millis(1);

/// Run `tick` every `interval` until `tick` returns `false`.
///
/// On macOS this must be called on the main thread so main-thread run-loop sources and TIS
/// notifications are serviced cleanly with near-zero idle CPU.
pub fn run_main_loop(interval: Duration, tick: impl FnMut() -> bool) {
    let step = interval.max(MIN_INTERVAL);

    #[cfg(target_os = "macos")]
    mac_impl::run(step, tick);

    #[cfg(not(target_os = "macos"))]
    fallback_impl::run(step, tick);
}

#[cfg(target_os = "macos")]
mod mac_impl {
    use std::ffi::c_void;
    use std::ptr;
    use std::thread;
    use std::time::{Duration, Instant};

    use objc2_core_foundation::{
        CFAbsoluteTimeGetCurrent, CFRetained, CFRunLoop, CFRunLoopRunResult, CFRunLoopTimer,
        kCFRunLoopDefaultMode,
    };

    /// Keep-alive timer attached to the run loop for the duration of `run` so `CFRunLoopRunInMode`
    /// parks inside the kernel instead of returning `Finished` immediately on an empty run loop.
    struct TimerGuard {
        run_loop: CFRetained<CFRunLoop>,
        timer: CFRetained<CFRunLoopTimer>,
    }

    impl Drop for TimerGuard {
        fn drop(&mut self) {
            // SAFETY: `kCFRunLoopDefaultMode` is a static CoreFoundation mode constant, and
            // `self.timer` was added to `self.run_loop` in that mode.
            unsafe {
                self.run_loop
                    .remove_timer(Some(&self.timer), kCFRunLoopDefaultMode);
            }
            self.timer.invalidate();
        }
    }

    unsafe extern "C-unwind" fn noop_timer_cb(_timer: *mut CFRunLoopTimer, _info: *mut c_void) {}

    pub(super) fn run(step: Duration, mut tick: impl FnMut() -> bool) {
        let Some(rl) = CFRunLoop::current() else {
            while tick() {
                thread::sleep(step);
            }
            return;
        };

        let distant_future = CFAbsoluteTimeGetCurrent() + 365.0 * 24.0 * 3600.0;
        // SAFETY: `noop_timer_cb` matches `CFRunLoopTimerCallBack` ABI and ignores `info` (null).
        let timer_guard = unsafe {
            CFRunLoopTimer::new(
                None,
                distant_future,
                0.0,
                0,
                0,
                Some(noop_timer_cb),
                ptr::null_mut(),
            )
        }
        .map(|timer| {
            // SAFETY: `timer` is a valid `CFRunLoopTimer` and `kCFRunLoopDefaultMode` is static.
            unsafe {
                rl.add_timer(Some(&timer), kCFRunLoopDefaultMode);
            }
            TimerGuard {
                run_loop: rl.clone(),
                timer,
            }
        });

        while tick() {
            let deadline = Instant::now() + step;
            loop {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    break;
                }
                // SAFETY: `kCFRunLoopDefaultMode` is a static CoreFoundation mode constant.
                let res = CFRunLoop::run_in_mode(
                    unsafe { kCFRunLoopDefaultMode },
                    remaining.as_secs_f64(),
                    false,
                );
                if matches!(
                    res,
                    CFRunLoopRunResult::Finished | CFRunLoopRunResult::Stopped
                ) {
                    let rem = deadline.saturating_duration_since(Instant::now());
                    if !rem.is_zero() {
                        thread::sleep(rem);
                    }
                    break;
                }
            }
        }

        drop(timer_guard);
    }
}

#[cfg(not(target_os = "macos"))]
mod fallback_impl {
    use std::thread;
    use std::time::Duration;

    pub(super) fn run(step: Duration, mut tick: impl FnMut() -> bool) {
        while tick() {
            thread::sleep(step);
        }
    }
}

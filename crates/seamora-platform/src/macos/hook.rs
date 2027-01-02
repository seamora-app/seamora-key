use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{
    NSPasteboard, NSPasteboardContentsOptions, NSPasteboardItem, NSPasteboardTypeString,
    NSPasteboardWriting,
};
use objc2_core_foundation::{CFMachPort, CFRetained, CFRunLoop, kCFRunLoopCommonModes};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation,
    CGEventTapOptions, CGEventTapPlacement, CGEventTapProxy, CGEventType,
};
use objc2_foundation::{NSArray, NSData, NSString};
use seamora_core::settings::SettingsStore;
use seamora_core::viet::Edit;
use seamora_input_os::hook_port::VoiceHookPort;
use seamora_input_os::macos::capture::{
    dispatch_macos_voice_key_event, dispatch_macos_voice_pointer_event, macos_voice_event_mask,
    recover_macos_tap_disabled, register_app_activate_callback as register_shared_app_activate,
    register_wake_log_callback, register_wake_observers_on_main_thread as register_shared_wake,
    take_wake_pending, verify_macos_tap_alive,
};
use seamora_input_os::{MarkedEventDisposition, VoiceResetSignal, classify_macos_hook_event};

use crate::clipboard_chain::{
    ClipboardChainWorker, ClipboardOpError, DEFAULT_HOOK_STAGE_TIMEOUT, OwnershipProof,
    RecoveryOwnership, StagePayload, TypingClipboardOps,
};
use crate::hook::processor::{HookAction, HookProcessor, KeyInput, LogicalKey, TrailingAction};
#[cfg(feature = "dev-keylog")]
use crate::logger::log_dev_typing;
use crate::logger::log_hook;
use crate::macos::context::MacOsContextCache;
use crate::macos::keymap::{
    self, FLAG_ALPHA_SHIFT, FLAG_ALTERNATE, FLAG_COMMAND, FLAG_CONTROL, FLAG_SHIFT, KVK_ANSI_V,
    KVK_DELETE, KVK_RETURN, KVK_TAB, NX_DEVICELALTKEYMASK, NX_DEVICELCMDKEYMASK,
    NX_DEVICELCTLKEYMASK, NX_DEVICELSHIFTKEYMASK, NX_DEVICERALTKEYMASK, NX_DEVICERCMDKEYMASK,
    NX_DEVICERCTLKEYMASK, NX_DEVICERSHIFTKEYMASK,
};
use crate::macos::permissions;
use crate::time::current_local_datetime;
use crate::traits::{
    DeliveryMode, GUARD_CHAR, HookEvent, HookEventSink, INJECTION_MARKER, PermissionStatus,
};
use crate::voice::{HookHealthState, apply_voice_decision};

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(name: *const std::ffi::c_char) -> *mut c_void;
    fn IOServiceGetMatchingService(main_port: u32, matching: *mut c_void) -> u32;
    fn IOServiceOpen(service: u32, owning_task: u32, r#type: u32, connect: *mut u32) -> i32;
    fn IOServiceClose(connect: u32) -> i32;
    fn IOObjectRelease(object: u32) -> i32;
    fn IOHIDSetModifierLockState(handle: u32, selector: i32, state: bool) -> i32;
    fn IOHIDEventSystemClientCreateSimpleClient(allocator: *const c_void) -> *mut c_void;
    fn IOHIDEventSystemClientCopyServices(client: *mut c_void) -> *const c_void;
    fn IOHIDServiceClientConformsTo(service: *const c_void, usage_page: u32, usage: u32) -> i32;
    fn IOHIDServiceClientCopyProperty(service: *const c_void, key: *const c_void) -> *const c_void;
    fn IOHIDServiceClientSetProperty(
        service: *const c_void,
        key: *const c_void,
        property: *const c_void,
    ) -> u8;
    static mach_task_self_: u32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFArrayGetCount(array: *const c_void) -> isize;
    fn CFArrayGetValueAtIndex(array: *const c_void, idx: isize) -> *const c_void;
    fn CFStringCreateWithCString(
        alloc: *const c_void,
        c_str: *const std::ffi::c_char,
        encoding: u32,
    ) -> *const c_void;
    fn CFNumberCreate(
        alloc: *const c_void,
        the_type: isize,
        value_ptr: *const c_void,
    ) -> *const c_void;
    fn CFNumberGetTypeID() -> usize;
    fn CFNumberGetValue(number: *const c_void, the_type: isize, value_ptr: *mut c_void) -> u8;
    fn CFGetTypeID(cf: *const c_void) -> usize;
    fn CFRelease(cf: *const c_void);
}

const K_HID_PAGE_GENERIC_DESKTOP: u32 = 0x01;
const K_HID_USAGE_GD_KEYBOARD: u32 = 0x06;
const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
const K_CF_NUMBER_SINT32_TYPE: isize = 3;
/// `CapsLockDelayOverride = 0` disables Apple `IOHIDKeyboardFilter`'s default 75 ms activation
/// delay (which only delays `OFF -> ON` presses and silently drops quick taps before `CGEventTap`
/// ever sees them). `-1` restores macOS's default delay.
const MAC_CAPSLOCK_DELAY_DISABLE_MS: i32 = 0;
const MAC_CAPSLOCK_DELAY_DEFAULT_MS: i32 = -1;
/// Re-verify `CapsLockDelayOverride = 0` every ~5 s (20 × 250 ms ticks) while `CapsLockToggle`
/// is enabled so newly connected or re-woken Bluetooth keyboards also receive the override.
const MAC_CAPSLOCK_DELAY_RESYNC_TICKS: u32 = 20;

/// Set or restore macOS `IOHIDKeyboardFilter`'s `CapsLockDelayOverride` property on all connected
/// HID keyboard services (`kHIDPage_GenericDesktop` / `kHIDUsage_GD_Keyboard`).
///
/// Only writes to services whose current `CapsLockDelayOverride` differs from `delay_ms`, so
/// periodic resyncs are read-only fast paths.
fn set_macos_capslock_delay_override(delay_ms: i32) {
    unsafe {
        let client = IOHIDEventSystemClientCreateSimpleClient(std::ptr::null());
        if client.is_null() {
            return;
        }
        let services = IOHIDEventSystemClientCopyServices(client);
        if !services.is_null() {
            let key = CFStringCreateWithCString(
                std::ptr::null(),
                c"CapsLockDelayOverride".as_ptr(),
                K_CF_STRING_ENCODING_UTF8,
            );
            let num = CFNumberCreate(
                std::ptr::null(),
                K_CF_NUMBER_SINT32_TYPE,
                (&delay_ms as *const i32).cast(),
            );
            if !key.is_null() && !num.is_null() {
                let number_type_id = CFNumberGetTypeID();
                let count = CFArrayGetCount(services);
                for idx in 0..count {
                    let svc = CFArrayGetValueAtIndex(services, idx);
                    if svc.is_null()
                        || IOHIDServiceClientConformsTo(
                            svc,
                            K_HID_PAGE_GENERIC_DESKTOP,
                            K_HID_USAGE_GD_KEYBOARD,
                        ) == 0
                    {
                        continue;
                    }
                    let mut already_set = false;
                    let cur = IOHIDServiceClientCopyProperty(svc, key);
                    if !cur.is_null() {
                        if CFGetTypeID(cur) == number_type_id {
                            let mut existing: i32 = i32::MIN;
                            if CFNumberGetValue(
                                cur,
                                K_CF_NUMBER_SINT32_TYPE,
                                (&mut existing as *mut i32).cast(),
                            ) != 0
                                && existing == delay_ms
                            {
                                already_set = true;
                            }
                        }
                        CFRelease(cur);
                    }
                    if !already_set {
                        let _ = IOHIDServiceClientSetProperty(svc, key, num);
                    }
                }
            }
            if !num.is_null() {
                CFRelease(num);
            }
            if !key.is_null() {
                CFRelease(key);
            }
            CFRelease(services);
        }
        CFRelease(client);
    }
}

/// Synchronize macOS hardware Caps Lock LED state via IOKit (`kIOHIDCapsLockState = 1`, P1.2).
fn set_macos_capslock_led(on: bool) {
    unsafe {
        let matching = IOServiceMatching(c"IOHIDSystem".as_ptr());
        if matching.is_null() {
            return;
        }
        let service = IOServiceGetMatchingService(0, matching);
        if service == 0 {
            return;
        }
        let mut connect: u32 = 0;
        // kIOHIDParamConnectType = 1
        if IOServiceOpen(service, mach_task_self_, 1, &mut connect) == 0 && connect != 0 {
            let _ = IOHIDSetModifierLockState(connect, 1, on);
            let _ = IOServiceClose(connect);
        }
        let _ = IOObjectRelease(service);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MacCapsLockDecision {
    /// Pass the event straight through to macOS (`CapsLockToggle` disabled or modifier+Caps Lock).
    PassThrough {
        /// If a background plain-CapsLock LED-off reset is still in flight, override it with the
        /// real OS target state so an intentional `Shift+Caps Lock` is never clobbered.
        sync_real_caps: Option<bool>,
    },
    /// Plain Caps Lock press (`FLAG_ALPHA_SHIFT` set): toggle VN/EN, asynchronously clear the
    /// hardware/IOHID Caps Lock state off the `CGEventTap` thread, and swallow the event.
    ToggleAndResetLed,
    /// Plain Caps Lock release/clear transition (`FLAG_ALPHA_SHIFT` cleared): pass through without
    /// toggling so key-up after an async `IOHIDSetModifierLockState(false)` never reverts the
    /// toggle and `WindowServer` returns cleanly to `OFF` for the next press.
    IgnoreReleasePassThrough,
}

const fn classify_macos_capslock_flags_changed(
    caps_lock_toggle: bool,
    any_modifier_down: bool,
    alpha_shift_on: bool,
    reset_in_flight: bool,
) -> MacCapsLockDecision {
    if !caps_lock_toggle || any_modifier_down {
        let sync_real_caps = if reset_in_flight {
            Some(alpha_shift_on)
        } else {
            None
        };
        return MacCapsLockDecision::PassThrough { sync_real_caps };
    }
    if alpha_shift_on {
        MacCapsLockDecision::ToggleAndResetLed
    } else {
        MacCapsLockDecision::IgnoreReleasePassThrough
    }
}

struct CapsLedWorkerState {
    requested_gen: u64,
    desired: Option<bool>,
    pending_delay_override: Option<i32>,
    shutdown: bool,
}

/// Off-hook worker that performs `IOHIDSetModifierLockState` and keyboard `CapsLockDelayOverride`
/// updates asynchronously.
///
/// On Bluetooth keyboards (e.g. BLE HID Output Reports via `AppleUserHIDEventDriver`),
/// `IOHIDSetModifierLockState` can block for 250–650 ms synchronously. Running it off the
/// `CGEventTap` thread keeps `tap_callback` sub-millisecond and prevents input stalls and
/// `TapDisabledByTimeout`, while `suppress_alpha_shift` guards concurrent keystrokes until the
/// reset finishes.
struct MacCapsLockLedWorker {
    suppress_alpha_shift: Arc<AtomicBool>,
    state: Arc<(Mutex<CapsLedWorkerState>, Condvar)>,
    worker: Option<JoinHandle<()>>,
}

impl MacCapsLockLedWorker {
    fn spawn_with(
        set_led: impl Fn(bool) + Send + 'static,
        set_delay: impl Fn(i32) + Send + 'static,
    ) -> Option<Self> {
        let suppress_alpha_shift = Arc::new(AtomicBool::new(false));
        let state = Arc::new((
            Mutex::new(CapsLedWorkerState {
                requested_gen: 0,
                desired: None,
                pending_delay_override: None,
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let suppress_bg = Arc::clone(&suppress_alpha_shift);
        let state_bg = Arc::clone(&state);
        let worker = thread::Builder::new()
            .name("seamora-key macOS capslock".to_string())
            .spawn(move || {
                let (lock, cvar) = &*state_bg;
                let mut last_done_gen = 0u64;
                loop {
                    let (led_req, delay_req) = {
                        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                        while !st.shutdown
                            && st.pending_delay_override.is_none()
                            && (st.requested_gen == last_done_gen || st.desired.is_none())
                        {
                            last_done_gen = st.requested_gen;
                            st = cvar.wait(st).unwrap_or_else(|e| e.into_inner());
                        }
                        if st.shutdown {
                            break;
                        }
                        let delay_req = st.pending_delay_override.take();
                        let led_req = if st.requested_gen != last_done_gen {
                            st.desired.map(|desired| (st.requested_gen, desired))
                        } else {
                            None
                        };
                        (led_req, delay_req)
                    };
                    // Run IOKit completely outside the mutex so `tap_callback` never blocks.
                    if let Some(delay_ms) = delay_req {
                        set_delay(delay_ms);
                    }
                    if let Some((generation, desired)) = led_req {
                        set_led(desired);
                        last_done_gen = generation;
                        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
                        if st.requested_gen == generation {
                            st.desired = None;
                            suppress_bg.store(false, Ordering::Release);
                        }
                    }
                }
            })
            .ok()?;
        Some(Self {
            suppress_alpha_shift,
            state,
            worker: Some(worker),
        })
    }

    fn is_suppressing_alpha_shift(&self) -> bool {
        self.suppress_alpha_shift.load(Ordering::Acquire)
    }

    fn request_reset_off(&self) {
        let (lock, cvar) = &*self.state;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        st.requested_gen = st.requested_gen.wrapping_add(1);
        st.desired = Some(false);
        self.suppress_alpha_shift.store(true, Ordering::Release);
        cvar.notify_one();
    }

    fn sync_real_caps(&self, on: bool) {
        let (lock, cvar) = &*self.state;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        self.suppress_alpha_shift.store(false, Ordering::Release);
        st.requested_gen = st.requested_gen.wrapping_add(1);
        st.desired = Some(on);
        cvar.notify_one();
    }

    fn request_delay_override(&self, delay_ms: i32) {
        let (lock, cvar) = &*self.state;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        st.pending_delay_override = Some(delay_ms);
        cvar.notify_one();
    }

    fn cancel_delay_override(&self) {
        let (lock, _cvar) = &*self.state;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        st.pending_delay_override = None;
    }

    fn clear_suppression(&self) {
        let (lock, _cvar) = &*self.state;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        self.suppress_alpha_shift.store(false, Ordering::Release);
        st.requested_gen = st.requested_gen.wrapping_add(1);
        st.desired = None;
    }
}

impl Drop for MacCapsLockLedWorker {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.state;
        {
            let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
            st.shutdown = true;
            st.desired = None;
            st.pending_delay_override = None;
            cvar.notify_all();
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

fn mac_capslock_worker() -> Option<&'static MacCapsLockLedWorker> {
    static WORKER: OnceLock<Option<MacCapsLockLedWorker>> = OnceLock::new();
    WORKER
        .get_or_init(|| {
            MacCapsLockLedWorker::spawn_with(
                set_macos_capslock_led,
                set_macos_capslock_delay_override,
            )
        })
        .as_ref()
}

fn warm_mac_capslock_worker() {
    let _ = mac_capslock_worker();
}

struct SendableTapPort(CFRetained<CFMachPort>);
unsafe impl Send for SendableTapPort {}

/// Short pacing delay (microseconds) after delete burst in GuardChar mode so Chromium/Firefox/Safari
/// process the deletion before receiving Unicode characters.
const GUARD_DELETE_PACE_US: u64 = 1_500;
const CLIPBOARD_RESTORE_DELAY_MS: u64 = 85;
const MAX_CLIPBOARD_BACKUP_BYTES: usize = 4 * 1024 * 1024;
const MAX_CLIPBOARD_ITEMS: usize = 64;
const MAC_TX_MARKER_UTI: &str = "org.seamora.cakcak.typing-tx";

struct MacPasteboardItemSnap {
    representations: Vec<(String, Vec<u8>)>,
}

struct MacPasteboardSnapshot {
    items: Vec<MacPasteboardItemSnap>,
}

fn is_unpreservable_macos_uti(uti: &str) -> bool {
    uti == "com.apple.NSFilePromiseItemMetaData"
        || uti == "NSFilesPromisePboardType"
        || uti.starts_with("com.apple.pasteboard.promised-")
        || uti == "dyn.ah62d4rv4gu8yc6durvwwa3xmrvw1gkdusm1044pxqyuha2pxsvw0e55bsmwca7d3sbwu"
}

fn is_internal_macos_marker_uti(uti: &str) -> bool {
    uti == MAC_TX_MARKER_UTI
}

/// Sensitive, concealed, or transient pasteboard UTIs placed by password managers and privacy-aware
/// apps. Clipboard staging must decline completely whenever any of these are present so secrets
/// are never read, stripped, or re-published without their original privacy flags.
fn is_sensitive_or_transient_macos_uti(uti: &str) -> bool {
    matches!(
        uti,
        "org.nspasteboard.ConcealedType"
            | "org.nspasteboard.TransientType"
            | "org.nspasteboard.AutoGeneratedType"
            | "com.agilebits.onepassword"
    )
}

fn read_mac_tx_token(pb: &NSPasteboard) -> Option<u64> {
    let ty = NSString::from_str(MAC_TX_MARKER_UTI);
    let data = pb.dataForType(&ty)?;
    let bytes = data.to_vec();
    let arr: [u8; 8] = bytes.try_into().ok()?;
    Some(u64::from_le_bytes(arr))
}

fn backup_mac_pasteboard(pb: &NSPasteboard) -> Result<MacPasteboardSnapshot, ClipboardOpError> {
    let Some(items) = pb.pasteboardItems() else {
        return Ok(MacPasteboardSnapshot { items: Vec::new() });
    };
    let count = items.len();
    if count == 0 {
        return Ok(MacPasteboardSnapshot { items: Vec::new() });
    }
    if count > MAX_CLIPBOARD_ITEMS {
        return Err(ClipboardOpError::Unpreservable);
    }

    // Preflight EVERY item and UTI across the entire pasteboard BEFORE calling `dataForType`
    // so concealed/transient password-manager secrets are never copied into process memory.
    for item in &items {
        let types = item.types();
        for ty in types {
            let uti = ty.to_string();
            if is_internal_macos_marker_uti(&uti) {
                continue;
            }
            if is_sensitive_or_transient_macos_uti(&uti) || is_unpreservable_macos_uti(&uti) {
                return Err(ClipboardOpError::Unpreservable);
            }
        }
    }

    let mut snapped_items = Vec::with_capacity(count);
    let mut total_bytes = 0usize;
    for item in items {
        let types = item.types();
        let mut reps = Vec::with_capacity(types.len());
        for ty in types {
            let uti = ty.to_string();
            if is_internal_macos_marker_uti(&uti) {
                continue;
            }
            let Some(data) = item.dataForType(&ty) else {
                return Err(ClipboardOpError::Unpreservable);
            };
            total_bytes = total_bytes.saturating_add(data.len());
            if total_bytes > MAX_CLIPBOARD_BACKUP_BYTES {
                return Err(ClipboardOpError::Unpreservable);
            }
            reps.push((uti, data.to_vec()));
        }
        if !reps.is_empty() {
            snapped_items.push(MacPasteboardItemSnap {
                representations: reps,
            });
        }
    }
    Ok(MacPasteboardSnapshot {
        items: snapped_items,
    })
}

fn build_mac_recovery_marker_array(
    recovery_tx_token: u64,
) -> Option<Retained<NSArray<ProtocolObject<dyn NSPasteboardWriting>>>> {
    let item = NSPasteboardItem::new();
    let tx_bytes = recovery_tx_token.to_le_bytes();
    let tx_data = NSData::with_bytes(&tx_bytes);
    if !item.setData_forType(&tx_data, &NSString::from_str(MAC_TX_MARKER_UTI)) {
        return None;
    }
    let empty = NSData::new();
    let _ = item.setData_forType(
        &empty,
        &NSString::from_str("org.nspasteboard.TransientType"),
    );
    let _ = item.setData_forType(
        &empty,
        &NSString::from_str("org.nspasteboard.ConcealedType"),
    );
    let _ = item.setData_forType(
        &empty,
        &NSString::from_str("org.nspasteboard.AutoGeneratedType"),
    );
    let proto: Retained<ProtocolObject<dyn NSPasteboardWriting>> =
        ProtocolObject::from_retained(item);
    Some(NSArray::from_retained_slice(&[proto]))
}

struct PreparedMacWrite {
    objects: Retained<NSArray<ProtocolObject<dyn NSPasteboardWriting>>>,
    recovery_marker: Option<Retained<NSArray<ProtocolObject<dyn NSPasteboardWriting>>>>,
}

struct PreparedMacRestore {
    objects: Option<Retained<NSArray<ProtocolObject<dyn NSPasteboardWriting>>>>,
    recovery_marker: Option<Retained<NSArray<ProtocolObject<dyn NSPasteboardWriting>>>>,
}

fn prepare_mac_transient_objects(
    text: &str,
    tx_token: u64,
    recovery_tx_token: u64,
) -> Result<PreparedMacWrite, ClipboardOpError> {
    let item = NSPasteboardItem::new();
    let ns_text = NSString::from_str(text);
    if !item.setString_forType(&ns_text, unsafe { NSPasteboardTypeString }) {
        return Err(ClipboardOpError::WriteFailedUnchanged);
    }
    let tx_bytes = tx_token.to_le_bytes();
    let tx_data = NSData::with_bytes(&tx_bytes);
    if !item.setData_forType(&tx_data, &NSString::from_str(MAC_TX_MARKER_UTI)) {
        return Err(ClipboardOpError::WriteFailedUnchanged);
    }
    let empty = NSData::new();
    let _ = item.setData_forType(
        &empty,
        &NSString::from_str("org.nspasteboard.TransientType"),
    );
    let _ = item.setData_forType(
        &empty,
        &NSString::from_str("org.nspasteboard.ConcealedType"),
    );
    let _ = item.setData_forType(
        &empty,
        &NSString::from_str("org.nspasteboard.AutoGeneratedType"),
    );
    let proto: Retained<ProtocolObject<dyn NSPasteboardWriting>> =
        ProtocolObject::from_retained(item);
    Ok(PreparedMacWrite {
        objects: NSArray::from_retained_slice(&[proto]),
        recovery_marker: build_mac_recovery_marker_array(recovery_tx_token),
    })
}

fn prepare_mac_restore_objects(
    snap: &MacPasteboardSnapshot,
    recovery_tx_token: u64,
) -> Result<PreparedMacRestore, ClipboardOpError> {
    let mut objects: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> =
        Vec::with_capacity(snap.items.len());
    for snapped in &snap.items {
        let item = NSPasteboardItem::new();
        for (uti, bytes) in &snapped.representations {
            let data = NSData::with_bytes(bytes);
            if !item.setData_forType(&data, &NSString::from_str(uti)) {
                return Err(ClipboardOpError::WriteFailedUnchanged);
            }
        }
        if !snapped.representations.is_empty() {
            objects.push(ProtocolObject::from_retained(item));
        }
    }
    let arr = if objects.is_empty() {
        None
    } else {
        Some(NSArray::from_retained_slice(&objects))
    };
    Ok(PreparedMacRestore {
        objects: arr,
        recovery_marker: build_mac_recovery_marker_array(recovery_tx_token),
    })
}

fn stamp_mac_recovery_ownership(
    pb: &NSPasteboard,
    expected_cleared_version: u64,
    prebuilt: Option<Retained<NSArray<ProtocolObject<dyn NSPasteboardWriting>>>>,
    recovery_tx_token: u64,
) -> Option<RecoveryOwnership> {
    // Only stamp recovery ownership if `changeCount` still matches the exact generation returned
    // by our own `prepareForNewContentsWithOptions` / `clearContents` call; if an independent
    // external copy arrived in between, abandon recovery immediately to preserve it.
    if pb.changeCount() as u64 != expected_cleared_version {
        return None;
    }
    let arr = prebuilt?;
    let _ = pb.prepareForNewContentsWithOptions(NSPasteboardContentsOptions(1));
    if !pb.writeObjects(&arr) {
        return None;
    }
    let ver = pb.changeCount() as u64;
    if read_mac_tx_token(pb) != Some(recovery_tx_token) {
        return None;
    }
    Some(RecoveryOwnership {
        version: ver,
        proof: OwnershipProof::TxToken(recovery_tx_token),
    })
}

struct MacClipboardOps;

impl TypingClipboardOps for MacClipboardOps {
    type Snapshot = MacPasteboardSnapshot;
    type PreparedWrite = PreparedMacWrite;
    type PreparedRestore = PreparedMacRestore;

    fn current_version_unlocked(&mut self) -> Option<u64> {
        Some(autoreleasepool(|_| {
            NSPasteboard::generalPasteboard().changeCount() as u64
        }))
    }

    fn begin_session(&mut self) -> Result<(), ClipboardOpError> {
        Ok(())
    }

    fn end_session(&mut self) {}

    fn current_version(&mut self) -> u64 {
        autoreleasepool(|_| NSPasteboard::generalPasteboard().changeCount() as u64)
    }

    fn read_tx_token(&mut self) -> Option<u64> {
        autoreleasepool(|_| read_mac_tx_token(&NSPasteboard::generalPasteboard()))
    }

    fn backup_all_formats(&mut self) -> Result<Self::Snapshot, ClipboardOpError> {
        autoreleasepool(|_| backup_mac_pasteboard(&NSPasteboard::generalPasteboard()))
    }

    fn prepare_transient(
        &mut self,
        payload: &StagePayload,
        tx_token: u64,
        recovery_tx_token: u64,
    ) -> Result<Self::PreparedWrite, ClipboardOpError> {
        autoreleasepool(|_| {
            prepare_mac_transient_objects(&payload.text, tx_token, recovery_tx_token)
        })
    }

    /// Revalidate cancellation, changeCount, and transaction ownership immediately before clearing
    /// `NSPasteboard`.
    ///
    /// Residual macOS platform limitation: AppKit `NSPasteboard` does not offer an atomic
    /// compare-and-swap replace primitive across processes. Separating object preparation from
    /// commit shrinks the non-atomic window to back-to-back `prepareForNewContentsWithOptions`
    /// and `writeObjects` calls.
    fn commit_transient(
        &mut self,
        prepared: Self::PreparedWrite,
        expected_version: u64,
        expected_proof: Option<OwnershipProof>,
        recovery_tx_token: u64,
        cancelled: &AtomicBool,
    ) -> Result<(), ClipboardOpError> {
        autoreleasepool(|_| {
            if cancelled.load(Ordering::Acquire) {
                return Err(ClipboardOpError::Aborted);
            }
            let pb = NSPasteboard::generalPasteboard();
            if pb.changeCount() as u64 != expected_version {
                return Err(ClipboardOpError::OwnershipChanged);
            }
            if let Some(proof) = expected_proof {
                let ok = match proof {
                    OwnershipProof::TxToken(tok) => read_mac_tx_token(&pb) == Some(tok),
                    OwnershipProof::NativeOwnerOnly => false,
                };
                if !ok {
                    return Err(ClipboardOpError::OwnershipChanged);
                }
            }
            // CurrentHostOnly prevents Universal Clipboard (Handoff) from syncing transient
            // syllables; nspasteboard.org markers tell third-party clipboard managers to ignore.
            let cleared_version =
                pb.prepareForNewContentsWithOptions(NSPasteboardContentsOptions(1)) as u64;
            if pb.writeObjects(&prepared.objects) {
                Ok(())
            } else {
                let recovery = stamp_mac_recovery_ownership(
                    &pb,
                    cleared_version,
                    prepared.recovery_marker,
                    recovery_tx_token,
                );
                Err(ClipboardOpError::WriteFailedCleared { recovery })
            }
        })
    }

    fn prepare_restore(
        &mut self,
        snapshot: &Self::Snapshot,
        recovery_tx_token: u64,
    ) -> Result<Self::PreparedRestore, ClipboardOpError> {
        autoreleasepool(|_| prepare_mac_restore_objects(snapshot, recovery_tx_token))
    }

    fn commit_restore(
        &mut self,
        prepared: Self::PreparedRestore,
        expected_version: u64,
        expected_proof: OwnershipProof,
        recovery_tx_token: u64,
    ) -> Result<(), ClipboardOpError> {
        autoreleasepool(|_| {
            let pb = NSPasteboard::generalPasteboard();
            if pb.changeCount() as u64 != expected_version {
                return Err(ClipboardOpError::OwnershipChanged);
            }
            let ok = match expected_proof {
                OwnershipProof::TxToken(tok) => read_mac_tx_token(&pb) == Some(tok),
                OwnershipProof::NativeOwnerOnly => false,
            };
            if !ok {
                return Err(ClipboardOpError::OwnershipChanged);
            }
            let cleared_version = pb.clearContents() as u64;
            let Some(arr) = prepared.objects else {
                return Ok(());
            };
            if pb.writeObjects(&arr) {
                Ok(())
            } else {
                let recovery = stamp_mac_recovery_ownership(
                    &pb,
                    cleared_version,
                    prepared.recovery_marker,
                    recovery_tx_token,
                );
                Err(ClipboardOpError::WriteFailedCleared { recovery })
            }
        })
    }
}

fn mac_clipboard_worker() -> Option<&'static ClipboardChainWorker> {
    static WORKER: OnceLock<Option<ClipboardChainWorker>> = OnceLock::new();
    WORKER
        .get_or_init(|| {
            ClipboardChainWorker::spawn(
                "seamora-key macOS clipboard",
                MacClipboardOps,
                Duration::from_millis(CLIPBOARD_RESTORE_DELAY_MS),
                DEFAULT_HOOK_STAGE_TIMEOUT,
            )
        })
        .as_ref()
}

fn warm_mac_clipboard_worker() {
    let _ = mac_clipboard_worker();
}

/// Snapshot all preservable pasteboard formats and write transient typing text on a dedicated
/// off-hook worker under a strict timeout bound (`<= 35 ms`) BEFORE any Backspace events are
/// emitted. Returns `false` without mutating user clipboard content if the provider stalls, if
/// an external copy races with snapshot capture, or if existing content cannot be preserved.
fn stage_mac_pasteboard_for_typing(text: &str) -> bool {
    let Some(worker) = mac_clipboard_worker() else {
        return false;
    };
    worker.stage(StagePayload {
        text: text.to_string(),
        raw_ansi: false,
    })
}

fn abort_staged_mac_pasteboard_now() {
    if let Some(worker) = mac_clipboard_worker() {
        worker.abort_staged_now();
    }
}

fn post_cmd_v(proxy: CGEventTapProxy, source: Option<&CGEventSource>) -> bool {
    for key_down in [true, false] {
        let Some(ev) = CGEvent::new_keyboard_event(source, KVK_ANSI_V, key_down) else {
            return false;
        };
        CGEvent::set_flags(Some(&ev), CGEventFlags::MaskCommand);
        CGEvent::set_integer_value_field(
            Some(&ev),
            CGEventField::EventSourceUserData,
            INJECTION_MARKER as i64,
        );
        unsafe {
            CGEvent::tap_post_event(proxy, Some(&ev));
        }
    }
    true
}

/// Register a callback invoked immediately when macOS activates another application.
pub fn register_app_activate_callback(cb: Arc<dyn Fn() + Send + Sync>) {
    register_shared_app_activate(cb);
}

/// Register macOS `NSWorkspaceDidWakeNotification`, `NSWorkspaceSessionDidBecomeActiveNotification`,
/// and `NSWorkspaceDidActivateApplicationNotification` observers on the main thread via the single
/// shared observer in `seamora-input-os` used by both CakCak Pro and Syllakey.
pub fn register_wake_observers_on_main_thread() {
    register_wake_log_callback(Arc::new(|msg| log_hook(msg)));
    register_shared_wake();
}

struct SendableRunLoop(CFRetained<CFRunLoop>);
unsafe impl Send for SendableRunLoop {}

struct TapContext {
    settings: Arc<SettingsStore>,
    app_ctx: Arc<MacOsContextCache>,
    sink: HookEventSink,
    voice: Option<Arc<dyn VoiceHookPort>>,
    health: Arc<HookHealthState>,
    processor: HookProcessor,
    resync_requested: Arc<AtomicBool>,
    voice_reset: Arc<VoiceResetSignal>,
    last_frontmost_pid: i32,
    last_secure_input_epoch: u64,
    tap_port: Option<CFRetained<CFMachPort>>,
    event_source: Option<CFRetained<CGEventSource>>,
    private_source_state_id: i64,
    /// Bitmask of physical keycodes (`< 128`) currently observed as held down by the tap.
    held_keys: u128,
    started_at: Instant,
    #[cfg(feature = "dev-keylog")]
    dev_seq: u64,
    #[cfg(feature = "dev-keylog")]
    dev_last_us: u64,
}

struct CapsDelaySyncState {
    last_enabled: bool,
    override_applied: bool,
    ticks_since_sync: u32,
}

/// macOS global keyboard & mouse hook using `CGEventTap` on a dedicated `CFRunLoop` thread.
pub struct MacOsInputHook {
    settings: Arc<SettingsStore>,
    caps_delay_sync: Mutex<CapsDelaySyncState>,
    stop: Arc<AtomicBool>,
    resync_requested: Arc<AtomicBool>,
    recreate_requested: Arc<AtomicBool>,
    voice_reset: Arc<VoiceResetSignal>,
    voice: Option<Arc<dyn VoiceHookPort>>,
    health: Arc<HookHealthState>,
    run_loop: Arc<Mutex<Option<SendableRunLoop>>>,
    tap_port: Arc<Mutex<Option<SendableTapPort>>>,
    worker: Option<JoinHandle<()>>,
}

impl MacOsInputHook {
    pub fn start(
        settings: Arc<SettingsStore>,
        app_ctx: Arc<MacOsContextCache>,
        sink: HookEventSink,
        voice: Option<Arc<dyn VoiceHookPort>>,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let resync_requested = Arc::new(AtomicBool::new(false));
        let recreate_requested = Arc::new(AtomicBool::new(false));
        let voice_reset = Arc::new(VoiceResetSignal::new());
        let health = Arc::new(HookHealthState::new());
        let run_loop: Arc<Mutex<Option<SendableRunLoop>>> = Arc::new(Mutex::new(None));
        let tap_port: Arc<Mutex<Option<SendableTapPort>>> = Arc::new(Mutex::new(None));

        // Pre-warm the off-hook clipboard and Caps Lock LED workers outside `tap_callback`.
        warm_mac_clipboard_worker();
        warm_mac_capslock_worker();

        let initial_caps_toggle = settings.current().caps_lock_toggle;
        if initial_caps_toggle && let Some(worker) = mac_capslock_worker() {
            worker.request_delay_override(MAC_CAPSLOCK_DELAY_DISABLE_MS);
        }
        let caps_delay_sync = Mutex::new(CapsDelaySyncState {
            last_enabled: initial_caps_toggle,
            override_applied: initial_caps_toggle,
            ticks_since_sync: 0,
        });

        let settings_bg = Arc::clone(&settings);
        let stop_bg = Arc::clone(&stop);
        let resync_bg = Arc::clone(&resync_requested);
        let recreate_bg = Arc::clone(&recreate_requested);
        let voice_reset_bg = Arc::clone(&voice_reset);
        let voice_bg = voice.clone();
        let health_bg = Arc::clone(&health);
        let run_loop_bg = Arc::clone(&run_loop);
        let tap_port_bg = Arc::clone(&tap_port);
        let worker = thread::Builder::new()
            .name("seamora-key macOS event tap".to_string())
            .spawn(move || {
                run_tap_thread(
                    stop_bg,
                    resync_bg,
                    recreate_bg,
                    voice_reset_bg,
                    voice_bg,
                    health_bg,
                    run_loop_bg,
                    tap_port_bg,
                    settings_bg,
                    app_ctx,
                    sink,
                );
            })
            .ok();

        Self {
            settings,
            caps_delay_sync,
            stop,
            resync_requested,
            recreate_requested,
            voice_reset,
            voice,
            health,
            run_loop,
            tap_port,
            worker,
        }
    }

    /// Shared pre-paste / voice word-reset signal observed by the event tap before real keys.
    pub fn voice_reset_signal(&self) -> Arc<VoiceResetSignal> {
        Arc::clone(&self.voice_reset)
    }

    /// Arm an explicit pre-paste word reset so CakCak calls `reset_word()` before the next real
    /// keystroke, even when voice paste does not traverse the keyboard hook.
    pub fn request_voice_word_reset(&self) {
        self.voice_reset.request_reset();
    }

    /// Verify the `CGEventTap` is still enabled and resync modifiers after macOS Sleep/Wake or
    /// session unlock, recreating the tap cleanly if macOS revoked the Mach port (P1.3).
    pub fn verify_tap_alive(&self) {
        let woke = take_wake_pending();
        if woke {
            self.resync_requested.store(true, Ordering::Release);
        }
        // Keep macOS `CapsLockDelayOverride = 0` synced while `CapsLockToggle` is enabled (and
        // restore default `-1` when disabled), re-applying after Sleep/Wake and periodically for
        // newly connected / re-woken Bluetooth keyboards.
        let caps_toggle_enabled = self.settings.current().caps_lock_toggle;
        let delay_update = {
            let mut sync = self
                .caps_delay_sync
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if caps_toggle_enabled != sync.last_enabled {
                sync.last_enabled = caps_toggle_enabled;
                sync.ticks_since_sync = 0;
                if caps_toggle_enabled {
                    sync.override_applied = true;
                    Some(MAC_CAPSLOCK_DELAY_DISABLE_MS)
                } else if sync.override_applied {
                    sync.override_applied = false;
                    Some(MAC_CAPSLOCK_DELAY_DEFAULT_MS)
                } else {
                    None
                }
            } else if caps_toggle_enabled {
                sync.ticks_since_sync = sync.ticks_since_sync.saturating_add(1);
                if woke || sync.ticks_since_sync >= MAC_CAPSLOCK_DELAY_RESYNC_TICKS {
                    sync.ticks_since_sync = 0;
                    sync.override_applied = true;
                    Some(MAC_CAPSLOCK_DELAY_DISABLE_MS)
                } else {
                    None
                }
            } else {
                None
            }
        };
        if let Some(delay_ms) = delay_update
            && let Some(worker) = mac_capslock_worker()
        {
            worker.request_delay_override(delay_ms);
        }
        // Clone the CFMachPort out so no mutex is held while calling CGEvent or VoiceHookPort.
        let tap_port = self
            .tap_port
            .lock()
            .ok()
            .and_then(|guard| guard.as_ref().map(|p| p.0.clone()));
        let mut need_recreate = false;
        if let Some(ref port) = tap_port {
            let outcome = verify_macos_tap_alive(
                port,
                woke,
                self.voice.as_deref(),
                self.health.shared(),
                || log_hook("Recovered from panic inside VoiceHookPort::on_hook_health."),
            );
            if outcome.woke || !outcome.was_enabled {
                self.resync_requested.store(true, Ordering::Release);
                if outcome.need_recreate {
                    need_recreate = true;
                } else if outcome.woke {
                    log_hook("CGEventTap verified & modifiers resynced after Sleep/Wake.");
                } else {
                    log_hook("CGEventTap re-enabled after sleep/wake health check.");
                }
            }
        }
        if need_recreate {
            log_hook("CGEventTap remained disabled after tap_enable; requesting tap recreation.");
            self.recreate_requested.store(true, Ordering::Release);
            if let Ok(guard) = self.run_loop.lock()
                && let Some(ref rl) = *guard
            {
                rl.0.stop();
            }
        }
    }
}

impl Drop for MacOsInputHook {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(rl) = self.run_loop.lock().unwrap().take() {
            rl.0.stop();
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
        let should_restore = {
            let mut sync = self
                .caps_delay_sync
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            std::mem::replace(&mut sync.override_applied, false)
        };
        if should_restore {
            if let Some(worker) = mac_capslock_worker() {
                worker.cancel_delay_override();
            }
            set_macos_capslock_delay_override(MAC_CAPSLOCK_DELAY_DEFAULT_MS);
        }
    }
}

struct TapExitHealthGuard {
    voice: Option<Arc<dyn VoiceHookPort>>,
    health: Arc<HookHealthState>,
}

impl Drop for TapExitHealthGuard {
    fn drop(&mut self) {
        if let Some(port) = self.voice.as_deref() {
            self.health.report(port, false);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_tap_thread(
    stop: Arc<AtomicBool>,
    resync_requested: Arc<AtomicBool>,
    recreate_requested: Arc<AtomicBool>,
    voice_reset: Arc<VoiceResetSignal>,
    voice: Option<Arc<dyn VoiceHookPort>>,
    health: Arc<HookHealthState>,
    run_loop_slot: Arc<Mutex<Option<SendableRunLoop>>>,
    tap_port_slot: Arc<Mutex<Option<SendableTapPort>>>,
    settings: Arc<SettingsStore>,
    app_ctx: Arc<MacOsContextCache>,
    sink: HookEventSink,
) {
    let _exit_health = TapExitHealthGuard {
        voice: voice.clone(),
        health: Arc::clone(&health),
    };

    // Wait until macOS Accessibility permission is granted without crashing.
    if !permissions::is_accessibility_trusted() {
        sink(HookEvent::PermissionChanged(
            PermissionStatus::NeedsAccessibility,
        ));
        while !stop.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_secs(1));
            if permissions::is_accessibility_trusted() {
                break;
            }
        }
        if stop.load(Ordering::SeqCst) {
            return;
        }
        sink(HookEvent::PermissionChanged(PermissionStatus::Granted));
    }

    let mask = macos_voice_event_mask();

    let event_source = CGEventSource::new(CGEventSourceStateID::Private);
    let private_source_state_id = event_source
        .as_deref()
        .map(|s| i64::from(CGEventSource::source_state_id(Some(s)).0))
        .unwrap_or(-1);

    let mut ctx = Box::new(TapContext {
        settings,
        app_ctx,
        sink: Arc::clone(&sink),
        voice,
        health,
        processor: HookProcessor::new(),
        resync_requested,
        voice_reset,
        last_frontmost_pid: 0,
        last_secure_input_epoch: 0,
        tap_port: None,
        event_source,
        private_source_state_id,
        held_keys: 0,
        started_at: Instant::now(),
        #[cfg(feature = "dev-keylog")]
        dev_seq: 0,
        #[cfg(feature = "dev-keylog")]
        dev_last_us: 0,
    });

    let ctx_ptr: *mut c_void = (&mut *ctx as *mut TapContext).cast();

    let Some(rl) = CFRunLoop::current() else {
        let msg = "No CFRunLoop available on macOS event tap thread.";
        log_hook(msg);
        sink(HookEvent::HookError(msg.to_string()));
        return;
    };

    let mut reported_tap_error = false;
    while !stop.load(Ordering::SeqCst) {
        if !permissions::is_accessibility_trusted() {
            if !reported_tap_error {
                sink(HookEvent::PermissionChanged(
                    PermissionStatus::NeedsAccessibility,
                ));
                reported_tap_error = true;
            }
            thread::sleep(Duration::from_millis(500));
            continue;
        }

        recreate_requested.store(false, Ordering::Release);
        ctx.held_keys = 0;
        if let Some(worker) = mac_capslock_worker() {
            worker.clear_suppression();
        }
        ctx.processor.resync_modifiers(&[]);

        let Some(port) = (unsafe {
            CGEvent::tap_create(
                CGEventTapLocation::SessionEventTap,
                CGEventTapPlacement::HeadInsertEventTap,
                CGEventTapOptions::Default,
                mask,
                Some(tap_callback),
                ctx_ptr,
            )
        }) else {
            if !reported_tap_error {
                let msg = "Failed to create macOS CGEventTap (verify Accessibility / Input Monitoring permissions).";
                log_hook(msg);
                sink(HookEvent::HookError(msg.to_string()));
                if !permissions::is_accessibility_trusted() {
                    sink(HookEvent::PermissionChanged(
                        PermissionStatus::NeedsAccessibility,
                    ));
                }
                reported_tap_error = true;
            }
            thread::sleep(Duration::from_millis(500));
            continue;
        };

        let Some(source) = CFMachPort::new_run_loop_source(None, Some(&port), 0) else {
            if !reported_tap_error {
                let msg = "Failed to create CFRunLoopSource for CGEventTap.";
                log_hook(msg);
                sink(HookEvent::HookError(msg.to_string()));
                reported_tap_error = true;
            }
            thread::sleep(Duration::from_millis(500));
            continue;
        };

        reported_tap_error = false;
        ctx.tap_port = Some(port.clone());
        *tap_port_slot.lock().unwrap() = Some(SendableTapPort(port.clone()));
        unsafe {
            rl.add_source(Some(&source), kCFRunLoopCommonModes);
        }
        CGEvent::tap_enable(&port, true);
        *run_loop_slot.lock().unwrap() = Some(SendableRunLoop(rl.clone()));
        sink(HookEvent::PermissionChanged(PermissionStatus::Granted));
        log_hook("macOS CGEventTap started.");
        #[cfg(feature = "dev-keylog")]
        {
            log_hook("DEV-KEYLOG enabled; writing typing trace to dev-typing.log.");
            log_dev_typing("TAP_STARTED macOS CGEventTap active");
        }

        if !stop.load(Ordering::SeqCst) {
            if let Some(voice) = ctx.voice.as_deref() {
                ctx.health.report(voice, CGEvent::tap_is_enabled(&port));
            }
            CFRunLoop::run();
        }

        CGEvent::tap_enable(&port, false);
        // SAFETY: `source` was added to `rl` under `kCFRunLoopCommonModes` above.
        unsafe {
            rl.remove_source(Some(&source), kCFRunLoopCommonModes);
        }
        if let Ok(mut guard) = tap_port_slot.lock() {
            *guard = None;
        }
        if let Ok(mut guard) = run_loop_slot.lock() {
            *guard = None;
        }
        ctx.tap_port = None;
        if let Some(voice) = ctx.voice.as_deref() {
            ctx.health.report(voice, false);
        }

        if stop.load(Ordering::SeqCst) {
            break;
        }
        if recreate_requested.swap(false, Ordering::AcqRel) {
            log_hook("Recreating macOS CGEventTap after Sleep/Wake invalidation...");
            thread::sleep(Duration::from_millis(150));
            continue;
        }
        break;
    }

    log_hook("macOS CGEventTap stopped.");
}

unsafe extern "C-unwind" fn tap_callback(
    proxy: CGEventTapProxy,
    event_type: CGEventType,
    event_ptr: NonNull<CGEvent>,
    user_info: *mut c_void,
) -> *mut CGEvent {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if user_info.is_null() {
            return event_ptr.as_ptr();
        }
        let ctx = unsafe { &mut *(user_info.cast::<TapContext>()) };
        let event = unsafe { event_ptr.as_ref() };

        // Auto-recover when macOS disables the tap due to timeout or user input.
        if event_type == CGEventType::TapDisabledByTimeout
            || event_type == CGEventType::TapDisabledByUserInput
        {
            ctx.held_keys = 0;
            if let Some(worker) = mac_capslock_worker() {
                worker.clear_suppression();
            }
            ctx.processor.resync_modifiers(&[]);
            let _ = recover_macos_tap_disabled(
                ctx.tap_port.as_deref(),
                ctx.voice.as_deref(),
                ctx.health.shared(),
                || log_hook("Recovered from panic inside VoiceHookPort::on_hook_health."),
            );
            log_hook(format!("CGEventTap re-enabled after {:?}.", event_type));
            #[cfg(feature = "dev-keylog")]
            {
                let (seq, t_ms, dt_ms) = dev_next_timing(ctx);
                log_dev_typing(format!(
                    "#{seq:05} {t_ms:.2}ms (+{dt_ms:.2}ms) TAP_DISABLED kind={event_type:?}"
                ));
            }
            return event_ptr.as_ptr();
        }

        // Never re-process events injected by seamora-key itself, and treat voice-marked events
        // as pass-through with a defensive word reset (markers can never authorize any action).
        let user_data =
            CGEvent::integer_value_field(Some(event), CGEventField::EventSourceUserData);
        let source_state_id =
            CGEvent::integer_value_field(Some(event), CGEventField::EventSourceStateID);
        match classify_macos_hook_event(user_data, source_state_id, ctx.private_source_state_id) {
            MarkedEventDisposition::PassThroughKeepWord => {
                #[cfg(feature = "dev-keylog")]
                {
                    let (seq, t_ms, dt_ms) = dev_next_timing(ctx);
                    let vk = CGEvent::integer_value_field(
                        Some(event),
                        CGEventField::KeyboardEventKeycode,
                    ) as u16;
                    let hw_ms = dev_event_hw_ms(event);
                    let uni = dev_event_unicode(event);
                    log_dev_typing(format!(
                        "#{seq:05} {t_ms:.2}ms (+{dt_ms:.2}ms) hw={hw_ms:.2}ms SYNTH_SEEN kind=KeepWord type={event_type:?} vk=0x{vk:02x} uni={uni:?} ud=0x{user_data:x}"
                    ));
                }
                return event_ptr.as_ptr();
            }
            MarkedEventDisposition::PassThroughResetWord => {
                #[cfg(feature = "dev-keylog")]
                {
                    let (seq, t_ms, dt_ms) = dev_next_timing(ctx);
                    log_dev_typing(format!(
                        "#{seq:05} {t_ms:.2}ms (+{dt_ms:.2}ms) SYNTH_VOICE_RESET type={event_type:?} word_before={:?}",
                        ctx.processor.dev_emitted_word()
                    ));
                }
                ctx.processor.on_voice_event();
                if event_type == CGEventType::FlagsChanged
                    && CGEvent::integer_value_field(Some(event), CGEventField::KeyboardEventKeycode)
                        as u16
                        == seamora_host_policy::VOICE_RESET_SENTINEL_KEYCODE
                {
                    return std::ptr::null_mut();
                }
                return event_ptr.as_ptr();
            }
            MarkedEventDisposition::ProcessRealKey => {}
        }

        // Mouse click or scroll resets the active word and invalidates modifier toggle chords.
        if matches!(
            event_type,
            CGEventType::LeftMouseDown
                | CGEventType::RightMouseDown
                | CGEventType::OtherMouseDown
                | CGEventType::ScrollWheel
        ) {
            #[cfg(feature = "dev-keylog")]
            if !ctx.processor.dev_emitted_word().is_empty() {
                let (seq, t_ms, dt_ms) = dev_next_timing(ctx);
                log_dev_typing(format!(
                    "#{seq:05} {t_ms:.2}ms (+{dt_ms:.2}ms) MOUSE_RESET type={event_type:?} word_before={:?}",
                    ctx.processor.dev_emitted_word()
                ));
            }
            ctx.processor.on_mouse_event();
            if let Some(voice) = ctx.voice.as_deref() {
                dispatch_macos_voice_pointer_event(event, voice);
            }
            return event_ptr.as_ptr();
        }

        if !matches!(
            event_type,
            CGEventType::KeyDown | CGEventType::KeyUp | CGEventType::FlagsChanged
        ) {
            return event_ptr.as_ptr();
        }

        let keycode =
            CGEvent::integer_value_field(Some(event), CGEventField::KeyboardEventKeycode) as u16;
        let mut raw_flags = CGEvent::flags(Some(event)).0;
        // Strip stale `FLAG_ALPHA_SHIFT` from typing keystrokes while an async plain-CapsLock
        // LED reset is in flight (prevents accidental uppercase letters during BLE LED round-trip).
        if event_type != CGEventType::FlagsChanged
            && (raw_flags & FLAG_ALPHA_SHIFT) != 0
            && mac_capslock_worker().is_some_and(|w| w.is_suppressing_alpha_shift())
        {
            raw_flags &= !FLAG_ALPHA_SHIFT;
            CGEvent::set_flags(Some(event), CGEventFlags(raw_flags));
        }
        if let Some(voice) = ctx.voice.as_deref() {
            let decision =
                dispatch_macos_voice_key_event(event, event_type, raw_flags, user_data, voice);
            if apply_voice_decision(decision, &mut ctx.processor) {
                return std::ptr::null_mut();
            }
        }

        let base_logical = keymap::map_keycode(keycode);
        let pressed = match event_type {
            CGEventType::KeyDown => true,
            CGEventType::KeyUp => false,
            CGEventType::FlagsChanged => keymap::modifier_is_pressed(base_logical, raw_flags),
            _ => return event_ptr.as_ptr(),
        };

        // Resync modifiers & held keys after Sleep/Wake or session unlock (P1.3).
        if ctx.resync_requested.swap(false, Ordering::AcqRel) {
            ctx.held_keys = 0;
            if let Some(worker) = mac_capslock_worker() {
                worker.clear_suppression();
            }
            ctx.processor.resync_modifiers(&[]);
        }
        // Reset active word & resync modifiers if frontmost application changed or Secure Event
        // Input ran since the previous event (macOS blocks tap callbacks during Secure Event Input,
        // so modifier releases during Shift+Tab/Cmd+\ into a password field are never delivered).
        // Reconstruct the PRE-EVENT modifier state so a fresh Ctrl+Shift / LShift+RShift chord
        // started right after switching apps is not mistakenly disqualified.
        let pid = ctx.app_ctx.frontmost_pid();
        let sec_epoch = ctx.app_ctx.secure_input_epoch();
        if pid != ctx.last_frontmost_pid || sec_epoch != ctx.last_secure_input_epoch {
            #[cfg(feature = "dev-keylog")]
            {
                let (seq, t_ms, dt_ms) = dev_next_timing(ctx);
                log_dev_typing(format!(
                    "#{seq:05} {t_ms:.2}ms (+{dt_ms:.2}ms) CONTEXT_RESET pid={}->{} sec_epoch={}->{} app={} mode={:?} word_before={:?}",
                    ctx.last_frontmost_pid,
                    pid,
                    ctx.last_secure_input_epoch,
                    sec_epoch,
                    ctx.app_ctx.dev_frontmost_app_id_nonblocking(),
                    ctx.app_ctx.delivery_mode(),
                    ctx.processor.dev_emitted_word()
                ));
            }
            ctx.last_frontmost_pid = pid;
            ctx.last_secure_input_epoch = sec_epoch;
            ctx.held_keys = 0;
            let active_mods = pre_event_active_mods(
                raw_flags,
                event_type == CGEventType::FlagsChanged,
                base_logical,
                pressed,
            );
            ctx.processor.resync_modifiers(&active_mods);
        }
        // Reconcile stale modifiers on every non-FlagsChanged key event against live CGEventFlags.
        if event_type != CGEventType::FlagsChanged {
            reconcile_stale_macos_modifiers(&mut ctx.processor, raw_flags);
        }
        // Apply any explicit pre-paste / voice word reset before processing the next real key.
        ctx.processor.sync_voice_reset_signal(&ctx.voice_reset);

        if keycode < 128 {
            match event_type {
                CGEventType::KeyDown => ctx.held_keys |= 1u128 << keycode,
                CGEventType::KeyUp => ctx.held_keys &= !(1u128 << keycode),
                _ => {}
            }
        }
        let ctrl_down = (raw_flags & FLAG_CONTROL) != 0;
        let alt_down = (raw_flags & FLAG_ALTERNATE) != 0;
        let meta_down = (raw_flags & FLAG_COMMAND) != 0;
        let shift_down = (raw_flags & FLAG_SHIFT) != 0;

        // Translate printable keys using the active macOS keyboard layout so Dvorak, Colemak,
        // British, etc. emit their real layout letters and punctuation instead of QWERTY positions.
        let logical = if event_type != CGEventType::FlagsChanged
            && !ctrl_down
            && !alt_down
            && !meta_down
            && matches!(
                base_logical,
                LogicalKey::Letter(_)
                    | LogicalKey::Digit(_)
                    | LogicalKey::LeftBracket
                    | LogicalKey::RightBracket
                    | LogicalKey::Punctuation(_)
            ) {
            resolve_macos_layout_key(event, shift_down).unwrap_or(base_logical)
        } else {
            base_logical
        };

        let key_input = KeyInput {
            key: logical,
            raw_code: keycode as u32,
            pressed,
            shift_down,
            caps_lock_on: (raw_flags & FLAG_ALPHA_SHIFT) != 0,
            ctrl_down,
            alt_down,
            meta_down,
        };

        let opts = ctx.settings.current();
        let opts_gen = ctx.settings.generation();
        let target_allowed = ctx.app_ctx.is_target_allowed();

        let now_ms = ctx.started_at.elapsed().as_millis() as u64;

        // macOS Caps Lock mode switch (P1.2): with `CapsLockDelayOverride = 0` and async
        // `IOHIDSetModifierLockState(false)`, every plain Caps Lock press delivers `alpha=true` on
        // key-down and `alpha=false` on key-up (regardless of hold duration). Toggle only on the
        // `alpha=true` press edge and pass `alpha=false` through so key-up never reverts the mode.
        // Shift/modifier + Caps Lock passes through untouched to toggle real OS Caps Lock.
        if logical == LogicalKey::CapsLock && event_type == CGEventType::FlagsChanged {
            let any_mod = key_input.shift_down
                || key_input.ctrl_down
                || key_input.alt_down
                || key_input.meta_down;
            let alpha_on = (raw_flags & FLAG_ALPHA_SHIFT) != 0;
            let reset_in_flight =
                mac_capslock_worker().is_some_and(|w| w.is_suppressing_alpha_shift());
            match classify_macos_capslock_flags_changed(
                opts.caps_lock_toggle,
                any_mod,
                alpha_on,
                reset_in_flight,
            ) {
                MacCapsLockDecision::ToggleAndResetLed => {
                    ctx.processor.reset_word();
                    let next = ctx.settings.toggle_mode();
                    if next.smart_switch
                        && let Some(app_id) = ctx.app_ctx.last_external_app_id()
                        && !ctx.settings.is_app_excluded(&app_id)
                    {
                        ctx.settings.record_app_mode(&app_id, next.vietnamese);
                    }
                    (ctx.sink)(HookEvent::ModeToggled);
                    if let Some(worker) = mac_capslock_worker() {
                        worker.request_reset_off();
                    } else {
                        set_macos_capslock_led(false);
                    }
                    return std::ptr::null_mut();
                }
                MacCapsLockDecision::IgnoreReleasePassThrough => {
                    return event_ptr.as_ptr();
                }
                MacCapsLockDecision::PassThrough { sync_real_caps } => {
                    if let Some(desired) = sync_real_caps
                        && let Some(worker) = mac_capslock_worker()
                    {
                        worker.sync_real_caps(desired);
                    }
                    return event_ptr.as_ptr();
                }
            }
        }
        let now_dt = if opts.shortcuts_enabled {
            Some(current_local_datetime())
        } else {
            None
        };

        let effective_encoding = if opts.per_app_encoding && target_allowed {
            ctx.app_ctx.app_encoding_override().unwrap_or(opts.encoding)
        } else {
            opts.encoding
        };

        #[cfg(feature = "dev-keylog")]
        let dev_pre = {
            let (seq, t_ms, dt_ms) = dev_next_timing(ctx);
            let hw_ms = dev_event_hw_ms(event);
            let app = ctx.app_ctx.dev_frontmost_app_id_nonblocking();
            let mode = ctx.app_ctx.delivery_mode();
            let autorepeat =
                CGEvent::integer_value_field(Some(event), CGEventField::KeyboardEventAutorepeat)
                    != 0;
            if !target_allowed {
                let reason = ctx.app_ctx.dev_bypass_reason();
                log_dev_typing(format!(
                    "#{seq:05} {t_ms:.2}ms (+{dt_ms:.2}ms) hw={hw_ms:.2}ms BYPASS pid={pid} app={app} reason={reason} type={event_type:?}"
                ));
                None
            } else {
                Some((
                    seq,
                    t_ms,
                    dt_ms,
                    hw_ms,
                    app,
                    mode,
                    autorepeat,
                    dev_event_unicode(event),
                    ctx.processor.dev_emitted_word().to_string(),
                    ctx.processor.engine().word().to_string(),
                ))
            }
        };

        let action = ctx.processor.handle_key_at_with_encoding(
            key_input,
            &opts,
            opts_gen,
            effective_encoding,
            target_allowed,
            now_ms,
            now_dt,
        );
        let pending_esc_restored = ctx.processor.take_last_esc_restored();

        #[cfg(feature = "dev-keylog")]
        let dev_post = dev_pre.as_ref().map(|_| {
            (
                ctx.processor.dev_emitted_word().to_string(),
                ctx.processor.engine().word().to_string(),
                ctx.processor.engine().last_compose_rule(),
            )
        });

        match action {
            HookAction::PassThrough => {
                #[cfg(feature = "dev-keylog")]
                if let (
                    Some((seq, t_ms, dt_ms, hw_ms, app, mode, rep, raw_u, before_emit, before_eng)),
                    Some((after_emit, after_eng, rule)),
                ) = (dev_pre, dev_post)
                {
                    let kind = dev_event_kind(event_type);
                    let flags = dev_format_flags(raw_flags);
                    log_dev_typing(format!(
                        "#{seq:05} {t_ms:.2}ms (+{dt_ms:.2}ms) hw={hw_ms:.2}ms app={app} mode={mode:?} vn={} enc={effective_encoding:?} {kind} vk=0x{keycode:02x} key={logical:?} raw={raw_u:?} flags={flags} rep={} held=0x{:x} | emit:{before_emit:?}->{after_emit:?} eng:{before_eng:?}->{after_eng:?} rule={rule:?} | act=Pass",
                        u8::from(opts.vietnamese),
                        u8::from(rep),
                        ctx.held_keys
                    ));
                }
                event_ptr.as_ptr()
            }
            HookAction::Swallow => {
                #[cfg(feature = "dev-keylog")]
                if let (
                    Some((seq, t_ms, dt_ms, hw_ms, app, mode, rep, raw_u, before_emit, before_eng)),
                    Some((after_emit, after_eng, rule)),
                ) = (dev_pre, dev_post)
                {
                    let kind = dev_event_kind(event_type);
                    let flags = dev_format_flags(raw_flags);
                    log_dev_typing(format!(
                        "#{seq:05} {t_ms:.2}ms (+{dt_ms:.2}ms) hw={hw_ms:.2}ms app={app} mode={mode:?} vn={} enc={effective_encoding:?} {kind} vk=0x{keycode:02x} key={logical:?} raw={raw_u:?} flags={flags} rep={} held=0x{:x} | emit:{before_emit:?}->{after_emit:?} eng:{before_eng:?}->{after_eng:?} rule={rule:?} | act=Swallow",
                        u8::from(opts.vietnamese),
                        u8::from(rep),
                        ctx.held_keys
                    ));
                }
                std::ptr::null_mut()
            }
            HookAction::ToggleMode => {
                let next = ctx.settings.toggle_mode();
                #[cfg(feature = "dev-keylog")]
                if let Some((seq, t_ms, dt_ms, hw_ms, app, mode, _, _, _, _)) = dev_pre {
                    log_dev_typing(format!(
                        "#{seq:05} {t_ms:.2}ms (+{dt_ms:.2}ms) hw={hw_ms:.2}ms app={app} mode={mode:?} TOGGLE_MODE -> vn={}",
                        u8::from(next.vietnamese)
                    ));
                }
                if next.smart_switch
                    && let Some(app_id) = ctx.app_ctx.last_external_app_id()
                    && !ctx.settings.is_app_excluded(&app_id)
                {
                    ctx.settings.record_app_mode(&app_id, next.vietnamese);
                }
                (ctx.sink)(HookEvent::ModeToggled);
                event_ptr.as_ptr()
            }
            HookAction::Inject { edit, trailing } => {
                let initial_target = ctx.app_ctx.target_identity();
                if !ctx.app_ctx.is_same_allowed_target(initial_target) {
                    #[cfg(feature = "dev-keylog")]
                    if let Some((seq, t_ms, dt_ms, hw_ms, app, mode, _, _, before_emit, _)) =
                        dev_pre
                    {
                        log_dev_typing(format!(
                            "#{seq:05} {t_ms:.2}ms (+{dt_ms:.2}ms) hw={hw_ms:.2}ms app={app} mode={mode:?} INJECT_ABORT_TARGET_CHANGED vk=0x{keycode:02x} emit={before_emit:?} edit=(del={}, ins={:?})",
                            edit.delete, edit.insert
                        ));
                    }
                    ctx.processor.cancel_consumed_key(keycode as u32);
                    return event_ptr.as_ptr();
                }
                let mode = ctx.app_ctx.delivery_mode();
                let held_mask = ctx.held_keys;
                let carrier_keycode = keymap::choose_text_carrier_keycode(keycode, |k| {
                    (k < 128 && (held_mask & (1u128 << k)) != 0)
                        || CGEventSource::key_state(CGEventSourceStateID::HIDSystemState, k)
                });
                #[cfg(feature = "dev-keylog")]
                let inj_start = Instant::now();
                let outcome = inject_edit(
                    proxy,
                    ctx.event_source.as_deref(),
                    &edit,
                    trailing,
                    mode,
                    carrier_keycode,
                    opts.multiline_shift_enter,
                    || ctx.app_ctx.is_same_allowed_target(initial_target),
                );
                #[cfg(feature = "dev-keylog")]
                if let (
                    Some((seq, t_ms, dt_ms, hw_ms, app, _, rep, raw_u, before_emit, before_eng)),
                    Some((after_emit, after_eng, rule)),
                ) = (dev_pre, dev_post)
                {
                    let inj_ms = inj_start.elapsed().as_micros() as f64 / 1000.0;
                    let kind = dev_event_kind(event_type);
                    let flags = dev_format_flags(raw_flags);
                    log_dev_typing(format!(
                        "#{seq:05} {t_ms:.2}ms (+{dt_ms:.2}ms) hw={hw_ms:.2}ms app={app} mode={mode:?} vn={} enc={effective_encoding:?} {kind} vk=0x{keycode:02x} key={logical:?} raw={raw_u:?} flags={flags} rep={} held=0x{held_mask:x} | emit:{before_emit:?}->{after_emit:?} eng:{before_eng:?}->{after_eng:?} rule={rule:?} | act=Inject(del={}, ins={:?}, trail={trailing:?}) carrier=0x{carrier_keycode:02x} inj={inj_ms:.3}ms outcome={outcome:?}",
                        u8::from(opts.vietnamese),
                        u8::from(rep),
                        edit.delete,
                        edit.insert
                    ));
                }
                match outcome {
                    MacInjectOutcome::Sent => {
                        if let Some(restored) = pending_esc_restored {
                            (ctx.sink)(HookEvent::EscRestoredWord(restored));
                        }
                        std::ptr::null_mut()
                    }
                    MacInjectOutcome::AbortedBeforeDelete => {
                        ctx.processor.cancel_consumed_key(keycode as u32);
                        event_ptr.as_ptr()
                    }
                    MacInjectOutcome::Failed => {
                        ctx.processor.reset_word();
                        (ctx.sink)(HookEvent::InjectionFailed);
                        std::ptr::null_mut()
                    }
                }
            }
        }
    }));

    match result {
        Ok(ptr) => ptr,
        Err(_) => {
            log_hook("Recovered from panic inside macOS CGEventTap callback.");
            event_ptr.as_ptr()
        }
    }
}

#[cfg(feature = "dev-keylog")]
fn dev_next_timing(ctx: &mut TapContext) -> (u64, f64, f64) {
    let now_us = ctx.started_at.elapsed().as_micros() as u64;
    let dt_us = now_us.saturating_sub(ctx.dev_last_us);
    ctx.dev_last_us = now_us;
    ctx.dev_seq = ctx.dev_seq.wrapping_add(1);
    (ctx.dev_seq, now_us as f64 / 1000.0, dt_us as f64 / 1000.0)
}

#[cfg(feature = "dev-keylog")]
fn dev_event_hw_ms(event: &CGEvent) -> f64 {
    CGEvent::timestamp(Some(event)) as f64 / 1_000_000.0
}

#[cfg(feature = "dev-keylog")]
fn dev_event_kind(event_type: CGEventType) -> &'static str {
    match event_type {
        CGEventType::KeyDown => "DOWN",
        CGEventType::KeyUp => "UP",
        CGEventType::FlagsChanged => "MOD",
        _ => "OTHER",
    }
}

#[cfg(feature = "dev-keylog")]
fn dev_format_flags(raw_flags: u64) -> String {
    let mut s = String::with_capacity(5);
    s.push(if (raw_flags & FLAG_SHIFT) != 0 {
        'S'
    } else {
        '-'
    });
    s.push(if (raw_flags & FLAG_CONTROL) != 0 {
        'C'
    } else {
        '-'
    });
    s.push(if (raw_flags & FLAG_ALTERNATE) != 0 {
        'A'
    } else {
        '-'
    });
    s.push(if (raw_flags & FLAG_COMMAND) != 0 {
        'M'
    } else {
        '-'
    });
    s.push(if (raw_flags & FLAG_ALPHA_SHIFT) != 0 {
        'L'
    } else {
        '-'
    });
    s
}

#[cfg(feature = "dev-keylog")]
fn dev_event_unicode(event: &CGEvent) -> String {
    let mut buf = [0u16; 8];
    let mut actual = 0u64;
    unsafe {
        CGEvent::keyboard_get_unicode_string(
            Some(event),
            buf.len() as u64,
            &mut actual,
            buf.as_mut_ptr(),
        );
    }
    let len = (actual as usize).min(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

fn post_key_event(
    proxy: CGEventTapProxy,
    source: Option<&CGEventSource>,
    keycode: u16,
    unicode_units: Option<&[u16]>,
    key_down: bool,
) -> bool {
    let Some(ev) = CGEvent::new_keyboard_event(source, keycode, key_down) else {
        return false;
    };
    // Clear all modifier flags so held Shift never mutates Backspace or Unicode characters.
    CGEvent::set_flags(Some(&ev), CGEventFlags::empty());
    CGEvent::set_integer_value_field(
        Some(&ev),
        CGEventField::EventSourceUserData,
        INJECTION_MARKER as i64,
    );
    if let Some(units) = unicode_units {
        unsafe {
            CGEvent::keyboard_set_unicode_string(Some(&ev), units.len() as _, units.as_ptr());
        }
    }
    unsafe {
        CGEvent::tap_post_event(proxy, Some(&ev));
    }
    true
}

fn post_shift_return(proxy: CGEventTapProxy, source: Option<&CGEventSource>) -> bool {
    for key_down in [true, false] {
        let Some(ev) = CGEvent::new_keyboard_event(source, KVK_RETURN, key_down) else {
            return false;
        };
        CGEvent::set_flags(Some(&ev), CGEventFlags::MaskShift);
        CGEvent::set_integer_value_field(
            Some(&ev),
            CGEventField::EventSourceUserData,
            INJECTION_MARKER as i64,
        );
        unsafe {
            CGEvent::tap_post_event(proxy, Some(&ev));
        }
    }
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MacInjectOutcome {
    Sent,
    AbortedBeforeDelete,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PreInjectPath {
    ClipboardStaged,
    DirectFallback,
    AbortedTargetChanged,
}

/// Prepare clipboard (if requested) and enforce exact destination-identity continuity BEFORE any
/// `KVK_DELETE`, Cmd+V, or direct Unicode events are posted.
fn prepare_and_verify_mac_inject_target(
    use_clipboard: bool,
    insert_text: &str,
    stage_clipboard: impl FnOnce(&str) -> bool,
    abort_staged_clipboard: impl FnOnce(),
    is_same_allowed_target: impl Fn() -> bool,
) -> PreInjectPath {
    if use_clipboard && stage_clipboard(insert_text) {
        if !is_same_allowed_target() {
            abort_staged_clipboard();
            return PreInjectPath::AbortedTargetChanged;
        }
        return PreInjectPath::ClipboardStaged;
    }
    if !is_same_allowed_target() {
        return PreInjectPath::AbortedTargetChanged;
    }
    PreInjectPath::DirectFallback
}

#[allow(clippy::too_many_arguments)]
fn inject_edit(
    proxy: CGEventTapProxy,
    source: Option<&CGEventSource>,
    edit: &Edit,
    trailing: TrailingAction,
    mode: DeliveryMode,
    carrier_keycode: u16,
    multiline_shift_enter: bool,
    is_same_allowed_target: impl Fn() -> bool,
) -> MacInjectOutcome {
    let mut insert_text = edit.insert.clone();
    if let TrailingAction::Char(ch) = trailing {
        insert_text.push(ch);
    }

    let long_multiline_paste =
        !multiline_shift_enter && insert_text.contains('\n') && insert_text.chars().count() > 32;
    let use_clipboard = long_multiline_paste
        || (mode == DeliveryMode::Clipboard && !insert_text.is_empty() && !insert_text.is_ascii());

    match prepare_and_verify_mac_inject_target(
        use_clipboard,
        &insert_text,
        stage_mac_pasteboard_for_typing,
        abort_staged_mac_pasteboard_now,
        is_same_allowed_target,
    ) {
        PreInjectPath::AbortedTargetChanged => return MacInjectOutcome::AbortedBeforeDelete,
        PreInjectPath::ClipboardStaged => {
            for _ in 0..edit.delete {
                if !post_key_event(proxy, source, KVK_DELETE, None, true)
                    || !post_key_event(proxy, source, KVK_DELETE, None, false)
                {
                    abort_staged_mac_pasteboard_now();
                    return MacInjectOutcome::Failed;
                }
            }
            if !post_cmd_v(proxy, source) {
                abort_staged_mac_pasteboard_now();
                return MacInjectOutcome::Failed;
            }
            if let TrailingAction::HardwareKey(key) = trailing {
                let hw_code = match key {
                    LogicalKey::Enter => Some(KVK_RETURN),
                    LogicalKey::Tab => Some(KVK_TAB),
                    _ => None,
                };
                if let Some(code) = hw_code
                    && (!post_key_event(proxy, source, code, None, true)
                        || !post_key_event(proxy, source, code, None, false))
                {
                    return MacInjectOutcome::Failed;
                }
            }
            return MacInjectOutcome::Sent;
        }
        PreInjectPath::DirectFallback => {}
    }

    if mode == DeliveryMode::GuardChar && edit.delete > 0 {
        let guard_units = [GUARD_CHAR as u16];
        if !post_key_event(proxy, source, carrier_keycode, Some(&guard_units), true)
            || !post_key_event(proxy, source, carrier_keycode, Some(&guard_units), false)
        {
            return MacInjectOutcome::Failed;
        }
        for _ in 0..(edit.delete + 1) {
            if !post_key_event(proxy, source, KVK_DELETE, None, true)
                || !post_key_event(proxy, source, KVK_DELETE, None, false)
            {
                return MacInjectOutcome::Failed;
            }
        }
        if !insert_text.is_empty() || matches!(trailing, TrailingAction::HardwareKey(_)) {
            thread::sleep(Duration::from_micros(GUARD_DELETE_PACE_US));
        }
    } else if edit.delete > 0 {
        for _ in 0..edit.delete {
            if !post_key_event(proxy, source, KVK_DELETE, None, true)
                || !post_key_event(proxy, source, KVK_DELETE, None, false)
            {
                return MacInjectOutcome::Failed;
            }
        }
    }

    // Send 1 scalar character per keyDown/keyUp pair on a non-held carrier keycode;
    // emit real Return / Tab hardware keys for multi-line shortcuts containing `\n` / `\t` (P1.4).
    let mut utf16_buf = [0u16; 2];
    for ch in insert_text.chars() {
        if ch == '\n' {
            let ok = if multiline_shift_enter {
                post_shift_return(proxy, source)
            } else {
                post_key_event(proxy, source, KVK_RETURN, None, true)
                    && post_key_event(proxy, source, KVK_RETURN, None, false)
            };
            if !ok {
                return MacInjectOutcome::Failed;
            }
            continue;
        }
        if ch == '\t' {
            if !post_key_event(proxy, source, KVK_TAB, None, true)
                || !post_key_event(proxy, source, KVK_TAB, None, false)
            {
                return MacInjectOutcome::Failed;
            }
            continue;
        }
        let units = ch.encode_utf16(&mut utf16_buf);
        if !post_key_event(proxy, source, carrier_keycode, Some(units), true)
            || !post_key_event(proxy, source, carrier_keycode, Some(units), false)
        {
            return MacInjectOutcome::Failed;
        }
    }

    if let TrailingAction::HardwareKey(key) = trailing {
        let hw_code = match key {
            LogicalKey::Enter => Some(KVK_RETURN),
            LogicalKey::Tab => Some(KVK_TAB),
            _ => None,
        };
        if let Some(code) = hw_code
            && (!post_key_event(proxy, source, code, None, true)
                || !post_key_event(proxy, source, code, None, false))
        {
            return MacInjectOutcome::Failed;
        }
    }
    MacInjectOutcome::Sent
}

fn active_mods_from_flags(raw_flags: u64) -> Vec<LogicalKey> {
    let mut mods = Vec::with_capacity(8);
    for key in [
        LogicalKey::LShift,
        LogicalKey::RShift,
        LogicalKey::LCtrl,
        LogicalKey::RCtrl,
        LogicalKey::LAlt,
        LogicalKey::RAlt,
        LogicalKey::LMeta,
        LogicalKey::RMeta,
    ] {
        if keymap::modifier_is_pressed(key, raw_flags) {
            mods.push(key);
        }
    }
    mods
}

fn has_side_specific_flag(logical: LogicalKey, raw_flags: u64) -> bool {
    match logical {
        LogicalKey::LShift | LogicalKey::RShift => {
            (raw_flags & (NX_DEVICELSHIFTKEYMASK | NX_DEVICERSHIFTKEYMASK)) != 0
        }
        LogicalKey::LCtrl | LogicalKey::RCtrl => {
            (raw_flags & (NX_DEVICELCTLKEYMASK | NX_DEVICERCTLKEYMASK)) != 0
        }
        LogicalKey::LAlt | LogicalKey::RAlt => {
            (raw_flags & (NX_DEVICELALTKEYMASK | NX_DEVICERALTKEYMASK)) != 0
        }
        LogicalKey::LMeta | LogicalKey::RMeta => {
            (raw_flags & (NX_DEVICELCMDKEYMASK | NX_DEVICERCMDKEYMASK)) != 0
        }
        _ => true,
    }
}

fn modifier_pair(logical: LogicalKey) -> Option<(LogicalKey, LogicalKey)> {
    match logical {
        LogicalKey::LShift | LogicalKey::RShift => Some((LogicalKey::LShift, LogicalKey::RShift)),
        LogicalKey::LCtrl | LogicalKey::RCtrl => Some((LogicalKey::LCtrl, LogicalKey::RCtrl)),
        LogicalKey::LAlt | LogicalKey::RAlt => Some((LogicalKey::LAlt, LogicalKey::RAlt)),
        LogicalKey::LMeta | LogicalKey::RMeta => Some((LogicalKey::LMeta, LogicalKey::RMeta)),
        _ => None,
    }
}

fn pre_event_active_mods(
    raw_flags: u64,
    is_flags_changed: bool,
    logical: LogicalKey,
    pressed: bool,
) -> Vec<LogicalKey> {
    let mut mods = active_mods_from_flags(raw_flags);
    if is_flags_changed && logical.is_modifier() {
        if pressed {
            if !has_side_specific_flag(logical, raw_flags)
                && let Some((left, right)) = modifier_pair(logical)
            {
                // Aggregate-only flags (no NX_DEVICE* side bit) cause `active_mods_from_flags` to
                // report both sides as pressed; clear the entire ambiguous family so no phantom
                // opposite modifier survives into the first post-switch chord.
                mods.retain(|&m| m != left && m != right);
            } else {
                mods.retain(|&m| m != logical);
            }
        } else if !mods.contains(&logical) {
            mods.push(logical);
        }
    }
    mods
}

fn resolve_macos_layout_key(event: &CGEvent, shift_down: bool) -> Option<LogicalKey> {
    let mut buf = [0u16; 4];
    let mut actual = 0u64;
    unsafe {
        CGEvent::keyboard_get_unicode_string(
            Some(event),
            buf.len() as u64,
            &mut actual,
            buf.as_mut_ptr(),
        );
    }
    if actual != 1 {
        return None;
    }
    let ch = char::from_u32(u32::from(buf[0]))?;
    map_macos_layout_char(ch, shift_down)
}

fn map_macos_layout_char(ch: char, shift_down: bool) -> Option<LogicalKey> {
    if ch.is_control() || ch.is_whitespace() {
        return None;
    }
    if ch.is_ascii_alphabetic() {
        return Some(LogicalKey::Letter(ch.to_ascii_uppercase() as u8));
    }
    if ch.is_ascii_digit() && !shift_down {
        return Some(LogicalKey::Digit(ch as u8));
    }
    match ch {
        '[' | '{' => Some(LogicalKey::LeftBracket),
        ']' | '}' => Some(LogicalKey::RightBracket),
        _ => Some(LogicalKey::PunctChar(ch)),
    }
}

fn reconcile_stale_macos_modifiers(processor: &mut HookProcessor, raw_flags: u64) {
    if (raw_flags & FLAG_SHIFT) == 0 {
        processor.drop_stale_modifier(LogicalKey::LShift);
        processor.drop_stale_modifier(LogicalKey::RShift);
    }
    if (raw_flags & FLAG_CONTROL) == 0 {
        processor.drop_stale_modifier(LogicalKey::LCtrl);
        processor.drop_stale_modifier(LogicalKey::RCtrl);
    }
    if (raw_flags & FLAG_ALTERNATE) == 0 {
        processor.drop_stale_modifier(LogicalKey::LAlt);
        processor.drop_stale_modifier(LogicalKey::RAlt);
    }
    if (raw_flags & FLAG_COMMAND) == 0 {
        processor.drop_stale_modifier(LogicalKey::LMeta);
        processor.drop_stale_modifier(LogicalKey::RMeta);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::macos::context::note_workspace_app_activated;
    use crate::macos::keymap::{NX_DEVICELCMDKEYMASK, NX_DEVICELCTLKEYMASK};

    #[test]
    fn pre_event_active_mods_excludes_freshly_pressed_modifier_so_chord_works() {
        // User switched apps and now presses LCtrl (first key of Ctrl+Shift).
        let flags = FLAG_CONTROL | NX_DEVICELCTLKEYMASK;
        let mods = pre_event_active_mods(flags, true, LogicalKey::LCtrl, true);
        assert!(mods.is_empty());
    }

    #[test]
    fn pre_event_active_mods_clears_phantom_opposite_side_on_aggregate_only_flags() {
        // Synthetic/virtual keyboards may set only aggregate `FLAG_SHIFT` without NX_DEVICE bits.
        // Pressing LShift must not leave a phantom RShift that breaks the first chord.
        let shift_mods = pre_event_active_mods(FLAG_SHIFT, true, LogicalKey::LShift, true);
        assert!(shift_mods.is_empty());

        let ctrl_mods = pre_event_active_mods(FLAG_CONTROL, true, LogicalKey::LCtrl, true);
        assert!(ctrl_mods.is_empty());

        let alt_mods = pre_event_active_mods(FLAG_ALTERNATE, true, LogicalKey::RAlt, true);
        assert!(alt_mods.is_empty());

        let cmd_mods = pre_event_active_mods(FLAG_COMMAND, true, LogicalKey::LMeta, true);
        assert!(cmd_mods.is_empty());

        // Aggregate Ctrl already held while LShift is pressed with aggregate-only Shift:
        // keep the held Ctrl family, clear only the freshly pressed Shift family.
        let combo = pre_event_active_mods(
            FLAG_CONTROL | NX_DEVICELCTLKEYMASK | FLAG_SHIFT,
            true,
            LogicalKey::LShift,
            true,
        );
        assert_eq!(combo, vec![LogicalKey::LCtrl]);
    }

    #[test]
    fn pre_event_active_mods_includes_just_released_modifier_from_prior_chord() {
        // User switched apps via Cmd+Tab and releases LMeta in the new app.
        let mods = pre_event_active_mods(0, true, LogicalKey::LMeta, false);
        assert_eq!(mods, vec![LogicalKey::LMeta]);

        // If another modifier was already held while LCtrl is pressed, keep the prior modifier.
        let flags = FLAG_COMMAND | NX_DEVICELCMDKEYMASK | FLAG_CONTROL | NX_DEVICELCTLKEYMASK;
        let mods2 = pre_event_active_mods(flags, true, LogicalKey::LCtrl, true);
        assert_eq!(mods2, vec![LogicalKey::LMeta]);
    }

    #[test]
    fn macos_layout_char_maps_dvorak_colemak_and_uk_punctuation() {
        assert_eq!(
            map_macos_layout_char('o', false),
            Some(LogicalKey::Letter(b'O'))
        );
        assert_eq!(
            map_macos_layout_char('R', true),
            Some(LogicalKey::Letter(b'R'))
        );
        assert_eq!(
            map_macos_layout_char('[', false),
            Some(LogicalKey::LeftBracket)
        );
        assert_eq!(
            map_macos_layout_char('£', true),
            Some(LogicalKey::PunctChar('£'))
        );
        assert_eq!(
            map_macos_layout_char('"', true),
            Some(LogicalKey::PunctChar('"'))
        );
    }

    #[test]
    fn sensitive_and_transient_pasteboard_utis_decline_staging_and_only_tx_marker_is_internal() {
        // Password manager / privacy UTIs must NEVER be stripped as internal markers and must
        // decline clipboard staging completely.
        for uti in [
            "org.nspasteboard.ConcealedType",
            "org.nspasteboard.TransientType",
            "org.nspasteboard.AutoGeneratedType",
            "com.agilebits.onepassword",
        ] {
            assert!(
                !is_internal_macos_marker_uti(uti),
                "{uti} must not be stripped during backup"
            );
            assert!(
                is_sensitive_or_transient_macos_uti(uti),
                "{uti} must decline clipboard staging"
            );
        }
        assert!(is_internal_macos_marker_uti(MAC_TX_MARKER_UTI));
        assert!(!is_sensitive_or_transient_macos_uti(MAC_TX_MARKER_UTI));
        assert!(!is_sensitive_or_transient_macos_uti(
            "public.utf8-plain-text"
        ));
    }

    #[test]
    fn frontmost_app_change_during_staging_aborts_with_zero_deletes_and_zero_paste() {
        let cache = MacOsContextCache::new();
        let initial_target = cache.target_identity();
        assert!(cache.is_same_allowed_target(initial_target));

        // Case 1: Clipboard staged, then frontmost app switches from allowed App A to allowed
        // App B during staging -> must abort staged clipboard and return AbortedTargetChanged.
        let aborted = std::cell::Cell::new(false);
        let path = prepare_and_verify_mac_inject_target(
            true,
            "việt",
            |_| {
                note_workspace_app_activated();
                true
            },
            || aborted.set(true),
            || cache.is_same_allowed_target(initial_target),
        );
        assert_eq!(path, PreInjectPath::AbortedTargetChanged);
        assert!(
            aborted.get(),
            "staged clipboard must be aborted immediately on app switch"
        );

        // Case 2: Clipboard staging declined/timed out (falling back to Direct), and frontmost
        // app switched during staging -> Direct fallback must ALSO abort with zero deletes!
        let initial_target2 = cache.target_identity();
        let path2 = prepare_and_verify_mac_inject_target(
            true,
            "việt",
            |_| {
                note_workspace_app_activated();
                false
            },
            || panic!("abort should not run when staging failed"),
            || cache.is_same_allowed_target(initial_target2),
        );
        assert_eq!(path2, PreInjectPath::AbortedTargetChanged);
    }

    #[test]
    fn macos_capslock_toggles_once_on_press_and_ignores_release_for_quick_and_long_holds() {
        // With `CapsLockDelayOverride = 0` + async `IOHIDSetModifierLockState(false)`, every
        // physical press emits `alpha=true` on key-down and `alpha=false` on key-up (whether
        // tapped in 138 ms or held > 1 s). Key-up must never revert the toggle.
        assert_eq!(
            classify_macos_capslock_flags_changed(true, false, true, false),
            MacCapsLockDecision::ToggleAndResetLed
        );
        assert_eq!(
            classify_macos_capslock_flags_changed(true, false, false, true),
            MacCapsLockDecision::IgnoreReleasePassThrough
        );
        // Second press (even immediately after release) toggles cleanly again.
        assert_eq!(
            classify_macos_capslock_flags_changed(true, false, true, false),
            MacCapsLockDecision::ToggleAndResetLed
        );
        // Long hold release after async reset already finished (`reset_in_flight = false`)
        // must still be ignored without reverting mode.
        assert_eq!(
            classify_macos_capslock_flags_changed(true, false, false, false),
            MacCapsLockDecision::IgnoreReleasePassThrough
        );
    }

    #[test]
    fn macos_capslock_modifier_or_disabled_passes_through_and_protects_real_caps_lock() {
        // Disabled option always passes through.
        assert_eq!(
            classify_macos_capslock_flags_changed(false, false, true, false),
            MacCapsLockDecision::PassThrough {
                sync_real_caps: None
            }
        );
        // Shift + Caps Lock while idle passes through without LED override.
        assert_eq!(
            classify_macos_capslock_flags_changed(true, true, true, false),
            MacCapsLockDecision::PassThrough {
                sync_real_caps: None
            }
        );
        // Shift + Caps Lock ON while an async plain-CapsLock reset-off is still in flight must
        // override the worker to `Some(true)` so the stale reset cannot turn off real Caps Lock.
        assert_eq!(
            classify_macos_capslock_flags_changed(true, true, true, true),
            MacCapsLockDecision::PassThrough {
                sync_real_caps: Some(true)
            }
        );
    }

    #[test]
    fn macos_capslock_led_worker_runs_off_hook_and_respects_shift_caps_override() {
        use std::sync::mpsc;

        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let release_rx = Mutex::new(release_rx);
        let calls = Arc::new(Mutex::new(Vec::new()));
        let calls_bg = Arc::clone(&calls);

        let delay_calls = Arc::new(Mutex::new(Vec::new()));
        let delay_calls_bg = Arc::clone(&delay_calls);
        let (delay_tx, delay_rx) = mpsc::channel();

        let worker = MacCapsLockLedWorker::spawn_with(
            move |on| {
                calls_bg.lock().unwrap().push(on);
                let _ = started_tx.send(on);
                let _ = release_rx.lock().unwrap().recv();
            },
            move |delay_ms| {
                delay_calls_bg.lock().unwrap().push(delay_ms);
                let _ = delay_tx.send(delay_ms);
            },
        )
        .expect("spawn capslock worker");

        worker.request_delay_override(MAC_CAPSLOCK_DELAY_DISABLE_MS);
        assert_eq!(
            delay_rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            MAC_CAPSLOCK_DELAY_DISABLE_MS
        );
        assert!(!worker.is_suppressing_alpha_shift());
        worker.request_reset_off();
        assert!(worker.is_suppressing_alpha_shift());

        // Worker picked up `false` and is blocked inside simulated IOKit call.
        assert!(!started_rx.recv_timeout(Duration::from_secs(2)).unwrap());

        // User intentionally presses Shift+Caps Lock ON before the slow BLE LED call returns.
        worker.sync_real_caps(true);
        assert!(!worker.is_suppressing_alpha_shift());

        // Unblock the first IOKit call (`false`); worker must immediately apply `true`.
        release_tx.send(()).unwrap();
        assert!(started_rx.recv_timeout(Duration::from_secs(2)).unwrap());
        release_tx.send(()).unwrap();

        // Restoring default delay must run independently without setting suppression.
        worker.request_delay_override(MAC_CAPSLOCK_DELAY_DEFAULT_MS);
        assert_eq!(
            delay_rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            MAC_CAPSLOCK_DELAY_DEFAULT_MS
        );

        // Wait briefly for worker to finish settling state.
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if !worker.is_suppressing_alpha_shift()
                && worker.state.0.lock().unwrap().desired.is_none()
            {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(*calls.lock().unwrap(), vec![false, true]);
        assert_eq!(
            *delay_calls.lock().unwrap(),
            vec![MAC_CAPSLOCK_DELAY_DISABLE_MS, MAC_CAPSLOCK_DELAY_DEFAULT_MS]
        );
        assert!(!worker.is_suppressing_alpha_shift());
    }
}

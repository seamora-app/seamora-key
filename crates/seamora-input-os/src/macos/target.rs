#![allow(unsafe_code)]

//! macOS Accessibility target snapshot provider and TIS input-source probe.
//!
//! Never reads `AXValue` contents, `AXTitle`, `AXSelectedText`, or any user text.

use std::cell::RefCell;
use std::ffi::{CStr, c_char, c_void};
use std::fmt;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

use objc2::rc::autoreleasepool;
use objc2_app_kit::NSRunningApplication;
use objc2_core_foundation::{CFBoolean, CFDictionary, CFRetained, CFString};
use objc2_core_graphics::{CGEventSource, CGEventSourceStateID};
use seamora_host_policy::hotkey::ModifierState;
use seamora_host_policy::target::{
    FocusElementIdentity, ImeCompositionState, IntegrityStatus, KeyboardLayoutKind,
    ProcessIdentity, TargetProvider, TargetSecuritySignals, TargetSnapshot, WindowIdentity,
};

use crate::hook_port::AppPolicy;
use crate::macos::keymap;

type AXUIElementRef = *const c_void;
type AXValueRef = *const c_void;
type AXError = i32;
type AXValueType = u32;

const AX_MESSAGING_TIMEOUT_SECS: f32 = 0.2;
const MAX_INTERNED_ELEMENTS: usize = 32;

const K_AX_ERROR_SUCCESS: AXError = 0;
const K_AX_ERROR_FAILURE: AXError = -25200;
const K_AX_ERROR_ATTRIBUTE_UNSUPPORTED: AXError = -25205;
const K_AX_ERROR_NO_VALUE: AXError = -25212;
const K_AX_VALUE_TYPE_CF_RANGE: AXValueType = 4;
const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

#[repr(C)]
#[derive(Default)]
struct CfRange {
    location: isize,
    length: isize,
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn AXIsProcessTrustedWithOptions(options: *const c_void) -> u8;
    static kAXTrustedCheckOptionPrompt: NonNull<CFString>;
    fn AXUIElementCreateSystemWide() -> AXUIElementRef;
    fn AXUIElementCreateApplication(pid: libc::pid_t) -> AXUIElementRef;
    fn AXUIElementCopyAttributeValue(
        element: AXUIElementRef,
        attribute: *const c_void,
        value: *mut *const c_void,
    ) -> AXError;
    fn AXUIElementIsAttributeSettable(
        element: AXUIElementRef,
        attribute: *const c_void,
        settable: *mut u8,
    ) -> AXError;
    fn AXUIElementGetPid(element: AXUIElementRef, pid: *mut libc::pid_t) -> AXError;
    fn AXUIElementSetMessagingTimeout(element: AXUIElementRef, timeout_in_seconds: f32) -> AXError;
    fn AXUIElementGetTypeID() -> usize;
    fn AXValueGetTypeID() -> usize;
    fn AXValueGetType(value: AXValueRef) -> AXValueType;
    fn AXValueGetValue(value: AXValueRef, the_type: AXValueType, value_ptr: *mut c_void) -> u8;
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn TISCopyCurrentKeyboardInputSource() -> *const c_void;
    fn TISGetInputSourceProperty(
        input_source: *const c_void,
        property_key: *const c_void,
    ) -> *const c_void;
    static kTISPropertyInputSourceType: *const c_void;
    static kTISTypeKeyboardLayout: *const c_void;
    static kTISPropertyInputSourceIsASCIICapable: *const c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRetain(cf: *const c_void) -> *const c_void;
    fn CFRelease(cf: *const c_void);
    fn CFEqual(cf1: *const c_void, cf2: *const c_void) -> u8;
    fn CFGetTypeID(cf: *const c_void) -> usize;
    fn CFBooleanGetTypeID() -> usize;
    fn CFBooleanGetValue(boolean: *const c_void) -> u8;
    fn CFStringGetTypeID() -> usize;
    fn CFStringGetCString(
        the_string: *const c_void,
        buffer: *mut c_char,
        buffer_size: isize,
        encoding: u32,
    ) -> u8;
}

/// Returns `true` if macOS Accessibility trust is granted without prompting.
pub fn is_accessibility_trusted() -> bool {
    // SAFETY: `AXIsProcessTrusted` takes no arguments and is thread-safe.
    unsafe { AXIsProcessTrusted() != 0 }
}

/// Ask macOS to show its standard Accessibility prompt if this process is not trusted yet.
///
/// Returns the current trust state immediately; granting stays entirely with the user.
pub fn request_accessibility_trust() -> bool {
    // SAFETY: `kAXTrustedCheckOptionPrompt` is an immutable, immortal framework `CFString`.
    let key: &CFString = unsafe { kAXTrustedCheckOptionPrompt.as_ref() };
    let options = CFDictionary::from_slices(&[key], &[CFBoolean::new(true)]);
    // SAFETY: `options` is a live `CFDictionary` with a `CFString` key and `CFBoolean` value.
    unsafe { AXIsProcessTrustedWithOptions(CFRetained::as_ptr(&options).as_ptr().cast()) != 0 }
}

/// Owned RAII guard for a +1 retained CoreFoundation object (`CFRelease` on drop).
struct CfRef(NonNull<c_void>);

// SAFETY: CoreFoundation retain/release/equality on `AXUIElementRef` are thread-safe, and `CfRef`
// instances inside `AxInternTable` are never shared concurrently (protected by `!Sync` `RefCell`).
unsafe impl Send for CfRef {}

impl CfRef {
    /// Wrap a newly created/copied (`+1`) CoreFoundation reference.
    ///
    /// # Safety
    /// `ptr` must be null or a valid CFTypeRef that the caller owns with a `+1` retain count.
    unsafe fn from_owned(ptr: *const c_void) -> Option<Self> {
        NonNull::new(ptr.cast_mut()).map(Self)
    }

    fn as_ptr(&self) -> *const c_void {
        self.0.as_ptr().cast_const()
    }

    fn retain(&self) -> Option<Self> {
        // SAFETY: `self.0` is a valid live CFTypeRef; `CFRetain` returns an owned `+1` reference.
        unsafe { Self::from_owned(CFRetain(self.as_ptr())) }
    }
}

impl Drop for CfRef {
    fn drop(&mut self) {
        // SAFETY: `self` owns one retain count on `self.0` and will not be used again.
        unsafe { CFRelease(self.as_ptr()) };
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SourceKind {
    Unknown,
    PlainLayout,
    InputMethod,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct InputSourceSnapshot {
    kind: SourceKind,
    ascii_capable: Option<bool>,
}

impl InputSourceSnapshot {
    fn keyboard_layout(self) -> KeyboardLayoutKind {
        match self.ascii_capable {
            Some(true) => KeyboardLayoutKind::Latin,
            Some(false) => KeyboardLayoutKind::NonLatin,
            None => KeyboardLayoutKind::Unknown,
        }
    }

    fn macos_latin_input_source(self) -> Option<bool> {
        match (self.kind, self.ascii_capable) {
            (SourceKind::PlainLayout, Some(true)) => Some(true),
            (SourceKind::PlainLayout, Some(false)) | (SourceKind::InputMethod, _) => Some(false),
            (SourceKind::Unknown, _) | (SourceKind::PlainLayout, None) => None,
        }
    }
}

/// Lock-free cache of the active macOS TIS keyboard input source.
///
/// [`InputSourceProbe::refresh_on_main_thread`] **must only be called on the macOS main thread**
/// (macOS 13+ HIToolbox asserts the main dispatch queue inside TIS calls). Readers on any
/// background thread observe the latest state through a single atomic load.
#[derive(Debug, Default)]
pub struct InputSourceProbe {
    // Bit 0: refreshed with a valid TIS source; bits 1..=2: SourceKind; bits 3..=4: ascii_capable.
    packed: AtomicU8,
}

impl InputSourceProbe {
    pub const fn new() -> Self {
        Self {
            packed: AtomicU8::new(0),
        }
    }

    /// Query macOS Text Input Sources and update the atomic cache.
    ///
    /// **Must be called on the main thread**; HIToolbox aborts the process otherwise, so an
    /// off-main call only resets the cache to unknown.
    pub fn refresh_on_main_thread(&self) {
        // SAFETY: `pthread_main_np` has no preconditions.
        if unsafe { libc::pthread_main_np() } != 1 {
            self.packed.store(0, Ordering::Release);
            return;
        }
        // SAFETY: Checked above to be the main thread; returned TISInputSourceRef is `+1`.
        let Some(src) = (unsafe { CfRef::from_owned(TISCopyCurrentKeyboardInputSource()) }) else {
            self.packed.store(0, Ordering::Release);
            return;
        };

        // SAFETY: `src` is a live `TISInputSourceRef` and `kTISPropertyInputSourceType` is a
        // Carbon framework constant CFStringRef. Returned property is borrowed (Get Rule).
        let type_prop =
            unsafe { TISGetInputSourceProperty(src.as_ptr(), kTISPropertyInputSourceType) };
        // SAFETY: `kTISTypeKeyboardLayout` is a Carbon framework constant CFStringRef.
        let layout_const = unsafe { kTISTypeKeyboardLayout };
        let kind_bits: u8 = if !type_prop.is_null() && !layout_const.is_null() {
            // SAFETY: Both pointers are non-null valid CFTypeRefs.
            if unsafe { CFEqual(type_prop, layout_const) != 0 } {
                1 // PlainLayout
            } else {
                2 // InputMethod
            }
        } else {
            0 // Unknown
        };

        // SAFETY: `src` is live and `kTISPropertyInputSourceIsASCIICapable` is a Carbon constant.
        let ascii_prop = unsafe {
            TISGetInputSourceProperty(src.as_ptr(), kTISPropertyInputSourceIsASCIICapable)
        };
        let ascii_bits: u8 = if !ascii_prop.is_null()
            // SAFETY: `ascii_prop` is a non-null CFTypeRef; `CFBooleanGetTypeID` is constant.
            && unsafe { CFGetTypeID(ascii_prop) == CFBooleanGetTypeID() }
        {
            // SAFETY: Type check verified `ascii_prop` is a `CFBooleanRef`.
            if unsafe { CFBooleanGetValue(ascii_prop) != 0 } {
                2 // Some(true)
            } else {
                1 // Some(false)
            }
        } else {
            0 // None
        };

        let encoded = 1u8 | (kind_bits << 1) | (ascii_bits << 3);
        self.packed.store(encoded, Ordering::Release);
    }

    fn snapshot(&self) -> InputSourceSnapshot {
        let raw = self.packed.load(Ordering::Acquire);
        if (raw & 1) == 0 {
            return InputSourceSnapshot {
                kind: SourceKind::Unknown,
                ascii_capable: None,
            };
        }
        let kind = match (raw >> 1) & 0b11 {
            1 => SourceKind::PlainLayout,
            2 => SourceKind::InputMethod,
            _ => SourceKind::Unknown,
        };
        let ascii_capable = match (raw >> 3) & 0b11 {
            1 => Some(false),
            2 => Some(true),
            _ => None,
        };
        InputSourceSnapshot {
            kind,
            ascii_capable,
        }
    }
}

/// Bounded LRU intern table mapping `AXUIElementRef` (by `CFEqual`) to monotonic non-reused IDs.
struct AxInternTable {
    entries: Vec<(CfRef, u64)>,
    next_id: u64,
}

impl AxInternTable {
    fn new() -> Self {
        Self {
            entries: Vec::with_capacity(MAX_INTERNED_ELEMENTS),
            next_id: 1,
        }
    }

    fn intern(&mut self, element: &CfRef) -> Option<u64> {
        if let Some(pos) = self.entries.iter().position(|(existing, _)| {
            // SAFETY: Both `existing` and `element` are live, non-null CFTypeRefs.
            unsafe { CFEqual(existing.as_ptr(), element.as_ptr()) != 0 }
        }) {
            let entry = self.entries.remove(pos);
            let id = entry.1;
            self.entries.push(entry);
            return Some(id);
        }

        let retained = element.retain()?;
        let id = self.next_id;
        self.next_id = self.next_id.checked_add(1)?;
        if self.entries.len() >= MAX_INTERNED_ELEMENTS {
            self.entries.remove(0);
        }
        self.entries.push((retained, id));
        Some(id)
    }
}

/// macOS Accessibility target snapshot provider for a single background thread.
pub struct MacTargetProvider {
    policy: Arc<dyn AppPolicy>,
    ime: Arc<InputSourceProbe>,
    pending: Arc<AtomicU64>,
    intern: RefCell<AxInternTable>,
}

impl fmt::Debug for MacTargetProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MacTargetProvider").finish_non_exhaustive()
    }
}

impl MacTargetProvider {
    pub fn new(
        policy: Arc<dyn AppPolicy>,
        ime: Arc<InputSourceProbe>,
        pending: Arc<AtomicU64>,
    ) -> Self {
        Self {
            policy,
            ime,
            pending,
            intern: RefCell::new(AxInternTable::new()),
        }
    }

    fn intern_element(&self, element: &CfRef) -> Option<u64> {
        self.intern.borrow_mut().intern(element)
    }
}

impl MacTargetProvider {
    /// Everything except the activity epoch, which the caller stamps afterwards.
    fn query_target(&self) -> TargetSnapshot {
        let accessibility_granted = is_accessibility_trusted();
        let secure_event_input = Some(super::is_secure_event_input_enabled());
        let ime_snap = self.ime.snapshot();

        if !accessibility_granted {
            return TargetSnapshot {
                process: None,
                window: None,
                focus: None,
                app: self.policy.app_context(None, 0),
                security: TargetSecuritySignals {
                    accessibility_granted: false,
                    secure_event_input,
                    uipi: IntegrityStatus::Allowed,
                    macos_latin_input_source: ime_snap.macos_latin_input_source(),
                    keyboard_layout: ime_snap.keyboard_layout(),
                    ime_composition: ime_state_without_element(ime_snap.kind),
                },
                continuity_verifiable: false,
                user_activity_epoch: 0,
            };
        }

        let Some(system_wide) = ax_create_system_wide() else {
            return TargetSnapshot {
                process: None,
                window: None,
                focus: None,
                app: self.policy.app_context(None, 0),
                security: TargetSecuritySignals {
                    accessibility_granted: true,
                    secure_event_input,
                    uipi: IntegrityStatus::Allowed,
                    macos_latin_input_source: ime_snap.macos_latin_input_source(),
                    keyboard_layout: ime_snap.keyboard_layout(),
                    ime_composition: ime_state_without_element(ime_snap.kind),
                },
                continuity_verifiable: false,
                user_activity_epoch: 0,
            };
        };

        let focused_app = ax_copy_element_attr(&system_wide, "AXFocusedApplication");
        let app_pid = focused_app
            .as_ref()
            .and_then(ax_get_pid)
            .filter(|&pid| pid > 0);

        let Some(app_pid) = app_pid else {
            return TargetSnapshot {
                process: None,
                window: None,
                focus: None,
                app: self.policy.app_context(None, 0),
                security: TargetSecuritySignals {
                    accessibility_granted: true,
                    secure_event_input,
                    uipi: IntegrityStatus::Allowed,
                    macos_latin_input_source: ime_snap.macos_latin_input_source(),
                    keyboard_layout: ime_snap.keyboard_layout(),
                    ime_composition: ime_state_without_element(ime_snap.kind),
                },
                continuity_verifiable: false,
                user_activity_epoch: 0,
            };
        };

        let app_el = ax_create_application(app_pid).or(focused_app);
        let pid_u32 = app_pid as u32;
        let start_time_ticks = process_start_time_ticks(app_pid);
        let bundle_id = bundle_id_for_pid(app_pid);
        let process = Some(ProcessIdentity {
            pid: pid_u32,
            start_time_ticks,
            identity_token: bundle_id.clone(),
        });
        let app = self.policy.app_context(bundle_id.as_deref(), pid_u32);

        let focused_el = app_el
            .as_ref()
            .and_then(|el| ax_copy_element_attr(el, "AXFocusedUIElement"))
            .or_else(|| ax_copy_element_attr(&system_wide, "AXFocusedUIElement"))
            .filter(|el| ax_get_pid(el) == Some(app_pid));

        let window_el = focused_el
            .as_ref()
            .and_then(|el| ax_copy_element_attr(el, "AXWindow"))
            .filter(|w| ax_get_pid(w) == Some(app_pid))
            .or_else(|| {
                app_el
                    .as_ref()
                    .and_then(|el| ax_copy_element_attr(el, "AXFocusedWindow"))
                    .filter(|w| ax_get_pid(w) == Some(app_pid))
            });

        let window = window_el
            .as_ref()
            .and_then(|w| self.intern_element(w))
            .map(|window_id| WindowIdentity {
                window_id,
                tab_or_document_token: None,
            });

        let focus = focused_el.as_ref().map(|el| {
            let role = match ax_copy_string_attr(el, "AXRole") {
                AxStringAttr::Value(s) => Some(s),
                AxStringAttr::Absent | AxStringAttr::Error => None,
            };
            FocusElementIdentity {
                element_token: self.intern_element(el),
                is_single_line: role.as_deref() != Some("AXTextArea"),
                is_terminal: app.is_terminal_app,
                is_password_field: classify_password_field(el, role.as_deref()),
            }
        });

        let ime_composition = match ime_snap.kind {
            SourceKind::PlainLayout => ImeCompositionState::Inactive,
            SourceKind::Unknown => ImeCompositionState::Unknown,
            SourceKind::InputMethod => focused_el
                .as_ref()
                .map_or(ImeCompositionState::Unknown, query_marked_range_state),
        };

        let continuity_verifiable = process
            .as_ref()
            .is_some_and(|p| p.start_time_ticks.is_some())
            && window.is_some()
            && focus.as_ref().and_then(|f| f.element_token).is_some();

        TargetSnapshot {
            process,
            window,
            focus,
            app,
            security: TargetSecuritySignals {
                accessibility_granted: true,
                secure_event_input,
                uipi: IntegrityStatus::Allowed,
                macos_latin_input_source: ime_snap.macos_latin_input_source(),
                keyboard_layout: ime_snap.keyboard_layout(),
                ime_composition,
            },
            continuity_verifiable,
            user_activity_epoch: 0,
        }
    }
}

impl TargetProvider for MacTargetProvider {
    fn capture_snapshot(&self, activity_epoch: u64) -> TargetSnapshot {
        let mut snapshot = self.query_target();
        // Read last: input that arrives while the slow focus queries run must invalidate them.
        snapshot.user_activity_epoch =
            activity_epoch.saturating_add(self.pending.load(Ordering::Acquire));
        snapshot
    }

    fn active_modifiers(&self) -> ModifierState {
        let flags = CGEventSource::flags_state(CGEventSourceStateID::HIDSystemState).0;
        keymap::modifier_state(flags)
    }
}

fn ime_state_without_element(kind: SourceKind) -> ImeCompositionState {
    match kind {
        SourceKind::PlainLayout => ImeCompositionState::Inactive,
        SourceKind::InputMethod | SourceKind::Unknown => ImeCompositionState::Unknown,
    }
}

fn ax_set_timeout(element: &CfRef) {
    // SAFETY: `element` is a valid `AXUIElementRef`.
    let _ = unsafe { AXUIElementSetMessagingTimeout(element.as_ptr(), AX_MESSAGING_TIMEOUT_SECS) };
}

fn ax_create_system_wide() -> Option<CfRef> {
    // SAFETY: `AXUIElementCreateSystemWide` takes no pointers and returns an owned `+1` element.
    let el = unsafe { CfRef::from_owned(AXUIElementCreateSystemWide()) }?;
    ax_set_timeout(&el);
    Some(el)
}

fn ax_create_application(pid: libc::pid_t) -> Option<CfRef> {
    if pid <= 0 {
        return None;
    }
    // SAFETY: `AXUIElementCreateApplication` returns an owned `+1` element or NULL.
    let el = unsafe { CfRef::from_owned(AXUIElementCreateApplication(pid)) }?;
    ax_set_timeout(&el);
    Some(el)
}

fn ax_get_pid(element: &CfRef) -> Option<libc::pid_t> {
    let mut pid: libc::pid_t = 0;
    // SAFETY: `element` is a valid `AXUIElementRef` and `pid` is a valid writable pointer.
    let err = unsafe { AXUIElementGetPid(element.as_ptr(), &mut pid) };
    (err == K_AX_ERROR_SUCCESS && pid > 0).then_some(pid)
}

fn ax_copy_raw_attr(element: &CfRef, attr: &str) -> Result<CfRef, AXError> {
    let cf_attr = CFString::from_str(attr);
    let mut raw: *const c_void = std::ptr::null();
    // SAFETY: `element` is a valid `AXUIElementRef`, `cf_attr` is a live `CFStringRef`, and `raw`
    // is a writable out-parameter receiving an owned `+1` CFTypeRef on `kAXErrorSuccess`.
    let err = unsafe {
        AXUIElementCopyAttributeValue(
            element.as_ptr(),
            (&*cf_attr as *const CFString).cast::<c_void>(),
            &mut raw,
        )
    };
    if err != K_AX_ERROR_SUCCESS {
        return Err(err);
    }
    // SAFETY: On `kAXErrorSuccess`, macOS transfers ownership (`+1`) of `raw` to the caller.
    unsafe { CfRef::from_owned(raw) }.ok_or(K_AX_ERROR_FAILURE)
}

fn ax_copy_element_attr(element: &CfRef, attr: &str) -> Option<CfRef> {
    let val = ax_copy_raw_attr(element, attr).ok()?;
    // SAFETY: `val` is a valid CFTypeRef; `AXUIElementGetTypeID` returns a constant type ID.
    if unsafe { CFGetTypeID(val.as_ptr()) != AXUIElementGetTypeID() } {
        return None;
    }
    ax_set_timeout(&val);
    Some(val)
}

enum AxStringAttr {
    Value(String),
    Absent,
    Error,
}

fn ax_copy_string_attr(element: &CfRef, attr: &str) -> AxStringAttr {
    let val = match ax_copy_raw_attr(element, attr) {
        Ok(v) => v,
        Err(K_AX_ERROR_NO_VALUE | K_AX_ERROR_ATTRIBUTE_UNSUPPORTED) => return AxStringAttr::Absent,
        Err(_) => return AxStringAttr::Error,
    };
    // SAFETY: `val` is a valid CFTypeRef; `CFStringGetTypeID` returns a constant type ID.
    if unsafe { CFGetTypeID(val.as_ptr()) != CFStringGetTypeID() } {
        return AxStringAttr::Error;
    }
    let mut buf = [0u8; 256];
    // SAFETY: `val` is a verified `CFStringRef` and `buf` is a writable 256-byte buffer.
    let ok = unsafe {
        CFStringGetCString(
            val.as_ptr(),
            buf.as_mut_ptr().cast::<c_char>(),
            buf.len() as isize,
            K_CF_STRING_ENCODING_UTF8,
        )
    };
    if ok == 0 {
        return AxStringAttr::Error;
    }
    // SAFETY: `CFStringGetCString` succeeded and NUL-terminated `buf`.
    match unsafe { CStr::from_ptr(buf.as_ptr().cast::<c_char>()) }.to_str() {
        Ok(s) => AxStringAttr::Value(s.to_owned()),
        Err(_) => AxStringAttr::Error,
    }
}

fn ax_is_attribute_settable(element: &CfRef, attr: &str) -> bool {
    let cf_attr = CFString::from_str(attr);
    let mut settable: u8 = 0;
    // SAFETY: `element` is a valid `AXUIElementRef`, `cf_attr` is a live `CFStringRef`, and
    // `settable` is a valid writable out-parameter.
    let err = unsafe {
        AXUIElementIsAttributeSettable(
            element.as_ptr(),
            (&*cf_attr as *const CFString).cast::<c_void>(),
            &mut settable,
        )
    };
    err == K_AX_ERROR_SUCCESS && settable != 0
}

fn classify_password_field(element: &CfRef, role: Option<&str>) -> Option<bool> {
    match ax_copy_string_attr(element, "AXSubrole") {
        AxStringAttr::Value(subrole) if subrole == "AXSecureTextField" => return Some(true),
        AxStringAttr::Value(_) | AxStringAttr::Absent => {}
        AxStringAttr::Error => return None,
    }
    let is_editable_role = matches!(
        role,
        Some("AXTextField" | "AXTextArea" | "AXComboBox" | "AXSearchField")
    );
    if is_editable_role
        && (ax_is_attribute_settable(element, "AXSelectedTextRange")
            || ax_is_attribute_settable(element, "AXValue"))
    {
        Some(false)
    } else {
        None
    }
}

fn query_marked_range_state(element: &CfRef) -> ImeCompositionState {
    let val = match ax_copy_raw_attr(element, "AXTextInputMarkedRange") {
        Ok(v) => v,
        Err(K_AX_ERROR_NO_VALUE) => return ImeCompositionState::Inactive,
        Err(_) => return ImeCompositionState::Unknown,
    };
    // SAFETY: `val` is a valid CFTypeRef; `AXValueGetTypeID` returns a constant type ID.
    if unsafe { CFGetTypeID(val.as_ptr()) != AXValueGetTypeID() } {
        return ImeCompositionState::Unknown;
    }
    // SAFETY: Type check verified `val` is a valid `AXValueRef`.
    if unsafe { AXValueGetType(val.as_ptr()) != K_AX_VALUE_TYPE_CF_RANGE } {
        return ImeCompositionState::Unknown;
    }
    let mut range = CfRange::default();
    // SAFETY: `val` holds a `CFRange` and `range` is a valid writable `CfRange`.
    let ok = unsafe {
        AXValueGetValue(
            val.as_ptr(),
            K_AX_VALUE_TYPE_CF_RANGE,
            (&mut range as *mut CfRange).cast::<c_void>(),
        )
    };
    if ok == 0 {
        return ImeCompositionState::Unknown;
    }
    if range.length == 0 {
        ImeCompositionState::Inactive
    } else if range.length > 0 {
        ImeCompositionState::Composing
    } else {
        ImeCompositionState::Unknown
    }
}

fn process_start_time_ticks(pid: libc::pid_t) -> Option<u64> {
    if pid <= 0 {
        return None;
    }
    // SAFETY: `libc::proc_bsdinfo` is a POD C struct where all-zero is a valid initial state.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: `info` is a valid writable buffer of `size` bytes for `PROC_PIDTBSDINFO`.
    let written = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast::<c_void>(),
            size,
        )
    };
    if written != size {
        return None;
    }
    info.pbi_start_tvsec
        .checked_mul(1_000_000)
        .and_then(|us| us.checked_add(info.pbi_start_tvusec))
}

fn bundle_id_for_pid(pid: libc::pid_t) -> Option<String> {
    if pid <= 0 {
        return None;
    }
    autoreleasepool(|_| {
        let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)?;
        app.bundleIdentifier()
            .map(|s| s.to_string())
            .filter(|s| !s.is_empty())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cf_string_ref(s: &str) -> CfRef {
        let cf = CFString::from_str(s);
        let ptr = (&*cf as *const CFString).cast::<c_void>();
        // SAFETY: `ptr` is a live `CFStringRef`; `CFRetain` yields a new `+1` owned reference.
        unsafe { CfRef::from_owned(CFRetain(ptr)) }.expect("CFRetain on live CFString")
    }

    #[test]
    fn intern_table_deduplicates_by_cfequal_bounds_to_32_and_never_reuses_ids() {
        let mut table = AxInternTable::new();
        let first_a = cf_string_ref("elem-0");
        let first_b = cf_string_ref("elem-0");
        let id0 = table.intern(&first_a).unwrap();
        assert_eq!(table.intern(&first_b), Some(id0));

        let mut refs = Vec::new();
        refs.push(first_a);
        for i in 1..MAX_INTERNED_ELEMENTS {
            let r = cf_string_ref(&format!("elem-{i}"));
            let id = table.intern(&r).unwrap();
            assert_eq!(id, (i as u64) + 1);
            refs.push(r);
        }
        assert_eq!(table.entries.len(), MAX_INTERNED_ELEMENTS);

        // Touch elem-0 so elem-1 becomes the least recently used entry.
        assert_eq!(table.intern(&refs[0]), Some(id0));

        // Adding a 33rd element evicts elem-1 and keeps elem-0.
        let extra = cf_string_ref("elem-32");
        let id_extra = table.intern(&extra).unwrap();
        assert_eq!(id_extra, 33);
        assert_eq!(table.entries.len(), MAX_INTERNED_ELEMENTS);
        assert_eq!(table.intern(&refs[0]), Some(id0));

        // Re-interning evicted elem-1 allocates a fresh counter (never reuses id 2).
        let id1_reinterned = table.intern(&refs[1]).unwrap();
        assert_eq!(id1_reinterned, 34);
    }

    #[test]
    fn process_start_time_ticks_reads_own_process_and_rejects_invalid_pids() {
        let own_pid = std::process::id() as libc::pid_t;
        assert!(process_start_time_ticks(own_pid).is_some_and(|t| t > 0));
        assert_eq!(process_start_time_ticks(0), None);
        assert_eq!(process_start_time_ticks(-1), None);
    }

    #[test]
    fn unrefreshed_input_source_probe_fails_closed() {
        let probe = InputSourceProbe::new();
        let snap = probe.snapshot();
        assert_eq!(snap.kind, SourceKind::Unknown);
        assert_eq!(snap.keyboard_layout(), KeyboardLayoutKind::Unknown);
        assert_eq!(snap.macos_latin_input_source(), None);
    }
}

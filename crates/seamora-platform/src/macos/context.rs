use std::ffi::{CStr, c_char, c_void};
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU8, AtomicU64, Ordering};

use objc2_app_kit::{NSRunningApplication, NSWorkspace};
use seamora_core::converter::Charset;
use seamora_core::i18n::BUNDLE_ID;
use seamora_core::settings::{Options, SettingsStore};

use crate::traits::{DeliveryMode, SecureInputInfo};

fn is_own_family_bundle(bundle_id: Option<&str>) -> bool {
    matches!(bundle_id, Some(id) if id == BUNDLE_ID)
}

/// Lowercased bundle ID prefixes of inline-autocomplete / async-buffer hosts where
/// `GuardChar` (`U+202F`) + `Delete x (N + 1)` prevents autocomplete suffixes from
/// swallowing Backspace.
const GUARD_CHAR_BUNDLE_PREFIXES: &[&str] = &[
    "com.google.chrome",
    "org.chromium.",
    "com.apple.safari",
    "org.mozilla.firefox",
    "com.microsoft.edgemac",
    "com.microsoft.edge",
    "com.brave.browser",
    "company.thebrowser.browser",
    "com.operasoftware.",
    "com.vivaldi.vivaldi",
    "com.apple.spotlight",
    "com.raycast.macos",
    "com.runningwithcrayons.alfred",
    "com.microsoft.vscode",
    "com.todesktop.",
    "com.tinyspeck.slackmacgap",
    "com.hnc.discord",
    "com.microsoft.word",
    "com.microsoft.excel",
    "com.microsoft.powerpoint",
    "com.microsoft.outlook",
    "com.vng.zalo",
    "notion.id",
    "com.figma.desktop",
    "md.obsidian",
    "com.jetbrains.",
    "dev.zed.zed",
    "ru.keepcoder.telegram",
];

/// Determine built-in default delivery mode for a macOS frontmost application bundle identifier.
pub fn delivery_mode_for_bundle(bundle_id: Option<&str>) -> DeliveryMode {
    let Some(id) = bundle_id else {
        return DeliveryMode::Direct;
    };
    let lower = id.to_ascii_lowercase();
    // Frameless Safari Web Apps (PWAs) have no address bar autocomplete; Direct mode avoids
    // unnecessary GuardChar churn in contenteditable editors such as Telegram Web.
    if lower.starts_with("com.apple.safari.webapp.") {
        return DeliveryMode::Direct;
    }
    if GUARD_CHAR_BUNDLE_PREFIXES
        .iter()
        .any(|prefix| lower.starts_with(prefix))
    {
        DeliveryMode::GuardChar
    } else {
        DeliveryMode::Direct
    }
}

/// Resolve effective macOS delivery mode honoring per-app overrides (`app_profiles.ini`),
/// global `always_use_clipboard`, and built-in bundle defaults (P0.2).
pub fn resolve_delivery_mode(bundle_id: Option<&str>, opts: &Options) -> DeliveryMode {
    if let Some(id) = bundle_id
        && let Some(ov) = opts.app_profiles.get(id)
    {
        return DeliveryMode::from_override(ov);
    }
    if opts.always_use_clipboard {
        return DeliveryMode::Clipboard;
    }
    delivery_mode_for_bundle(bundle_id)
}

/// macOS keyboard input source IDs that represent standard Latin/US layouts.
/// Non-Latin IMEs (macOS native Vietnamese Telex/VNI, Japanese, Chinese, Korean) are automatically bypassed.
const LATIN_INPUT_SOURCES: &[&str] = &[
    "com.apple.keylayout.ABC",
    "com.apple.keylayout.US",
    "com.apple.keylayout.USInternational-PC",
    "com.apple.keylayout.British",
    "com.apple.keylayout.British-PC",
    "com.apple.keylayout.Australian",
    "com.apple.keylayout.Canadian",
    "com.apple.keylayout.Colemak",
    "com.apple.keylayout.Dvorak",
];

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn TISCopyCurrentKeyboardInputSource() -> *const c_void;
    fn TISGetInputSourceProperty(
        input_source: *const c_void,
        property_key: *const c_void,
    ) -> *const c_void;
    static kTISPropertyInputSourceID: *const c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringGetCString(
        the_string: *const c_void,
        buffer: *mut c_char,
        buffer_size: isize,
        encoding: u32,
    ) -> u8;
    fn CFStringCreateWithCString(
        alloc: *const c_void,
        c_str: *const c_char,
        encoding: u32,
    ) -> *const c_void;
    fn CFArrayGetCount(the_array: *const c_void) -> isize;
    fn CFArrayGetValueAtIndex(the_array: *const c_void, idx: isize) -> *const c_void;
    fn CFDictionaryGetValue(the_dict: *const c_void, key: *const c_void) -> *const c_void;
    fn CFNumberGetValue(number: *const c_void, the_type: isize, value_ptr: *mut c_void) -> u8;
    fn CFRelease(cf: *const c_void);
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IORegistryGetRootEntry(main_port: u32) -> u32;
    fn IORegistryEntryCreateCFProperty(
        entry: u32,
        key: *const c_void,
        allocator: *const c_void,
        options: u32,
    ) -> *const c_void;
    fn IOObjectRelease(object: u32) -> i32;
}

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
const K_CF_NUMBER_SINT32_TYPE: isize = 3;

/// Result returned by `MacOsContextCache::refresh_on_main_thread` when frontmost external app or
/// its exclusion / Smart Switch / Secure Input blocker state changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MacOsAppSwitch {
    pub app_id: String,
    pub excluded: bool,
    pub mode_changed: bool,
    pub secure_input_blocker: Option<SecureInputInfo>,
}

/// Notify the macOS context layer immediately upon `NSWorkspaceDidActivateApplicationNotification`.
pub fn note_workspace_app_activated() {
    seamora_input_os::macos::capture::note_workspace_app_activated();
}

/// Snapshot of macOS destination identity used to verify that frontmost app, Secure Event Input,
/// and application activation generation did not change across clipboard staging.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MacTargetIdentity {
    pub frontmost_pid: i32,
    pub secure_input_epoch: u64,
    pub activation_gen: u64,
    pub workspace_activation_epoch: u64,
}

/// Thread-safe cache of macOS frontmost application & keyboard input source state.
/// Updated strictly on the main thread (avoiding macOS 13+ HIToolbox main-queue assertions),
/// and read lock-free from the `CGEventTap` thread.
pub struct MacOsContextCache {
    own_pid: i32,
    frontmost_pid: AtomicI32,
    activation_gen: AtomicU64,
    is_own_app: AtomicBool,
    is_excluded_app: AtomicBool,
    delivery_mode: AtomicU8, // 0 = Direct, 1 = GuardChar, 2 = Clipboard
    app_encoding_override: AtomicU8, // 0 = None, 1..=7 = Some(Charset as u8 + 1)
    latin_input_source: AtomicBool,
    last_secure_input: AtomicBool,
    secure_input_epoch: AtomicU64,
    frontmost_app_id: RwLock<Option<String>>,
    last_external_app_id: RwLock<Option<String>>,
    secure_input_blocker: RwLock<Option<SecureInputInfo>>,
}

impl MacOsContextCache {
    pub fn new() -> Self {
        Self {
            own_pid: std::process::id() as i32,
            frontmost_pid: AtomicI32::new(0),
            activation_gen: AtomicU64::new(0),
            is_own_app: AtomicBool::new(false),
            is_excluded_app: AtomicBool::new(false),
            delivery_mode: AtomicU8::new(0),
            app_encoding_override: AtomicU8::new(0),
            latin_input_source: AtomicBool::new(true),
            last_secure_input: AtomicBool::new(false),
            secure_input_epoch: AtomicU64::new(0),
            frontmost_app_id: RwLock::new(None),
            last_external_app_id: RwLock::new(None),
            secure_input_blocker: RwLock::new(None),
        }
    }

    /// Refresh frontmost application & TIS input source, applying Excluded Apps and Smart Switch.
    /// **Must be called on the main thread.**
    pub fn refresh_on_main_thread(&self, settings: &SettingsStore) -> Option<MacOsAppSwitch> {
        let mut switch_event = None;
        let workspace = NSWorkspace::sharedWorkspace();
        if let Some(app) = workspace.frontmostApplication() {
            let pid = app.processIdentifier();
            let prev_pid = self.frontmost_pid.swap(pid, Ordering::AcqRel);
            let bundle_id = app.bundleIdentifier().map(|s| s.to_string());
            let own = pid == self.own_pid || is_own_family_bundle(bundle_id.as_deref());
            self.is_own_app.store(own, Ordering::Release);
            let opts = settings.current();
            let mode = match resolve_delivery_mode(bundle_id.as_deref(), &opts) {
                DeliveryMode::Direct => 0u8,
                DeliveryMode::GuardChar => 1u8,
                DeliveryMode::Clipboard => 2u8,
            };
            self.delivery_mode.store(mode, Ordering::Release);
            let enc_ov = if own {
                None
            } else {
                opts.app_encoding_override(bundle_id.as_deref())
            };
            self.app_encoding_override
                .store(enc_ov.map_or(0, |c| c as u8 + 1), Ordering::Release);

            let excluded = !own
                && bundle_id
                    .as_deref()
                    .is_some_and(|id| settings.is_app_excluded(id));
            let prev_excluded = self.is_excluded_app.swap(excluded, Ordering::AcqRel);

            let app_changed = {
                let mut guard = self.frontmost_app_id.write().unwrap();
                let changed = *guard != bundle_id;
                if changed {
                    *guard = bundle_id.clone();
                }
                changed
            };
            if pid != prev_pid || app_changed {
                self.activation_gen.fetch_add(1, Ordering::AcqRel);
            }

            if !own && let Some(id) = bundle_id {
                {
                    let mut ext = self.last_external_app_id.write().unwrap();
                    if ext.as_deref() != Some(id.as_str()) {
                        *ext = Some(id.clone());
                    }
                }
                if app_changed || excluded != prev_excluded {
                    let mut mode_changed = false;
                    let opts = settings.current();
                    if app_changed && opts.smart_switch && !excluded {
                        if let Some(saved_vi) = settings.lookup_app_mode(&id) {
                            if saved_vi != opts.vietnamese {
                                settings.set_vietnamese(saved_vi);
                                mode_changed = true;
                            }
                        } else {
                            settings.record_app_mode(&id, opts.vietnamese);
                        }
                    }
                    switch_event = Some(MacOsAppSwitch {
                        app_id: id,
                        excluded,
                        mode_changed,
                        secure_input_blocker: None,
                    });
                }
            }
        }

        let is_latin = query_current_input_source_is_latin_on_main_thread();
        self.latin_input_source.store(is_latin, Ordering::Release);

        // Bump `secure_input_epoch` whenever Secure Event Input activates so the event tap
        // resets any stale pre-password composition buffer when typing resumes afterward.
        let _ = self.observe_secure_input();

        // P1.3: Identify which app holds macOS Secure Input when active (including background stuck locks).
        let current_blocker = query_secure_input_blocker_app_on_main_thread(
            self.frontmost_pid.load(Ordering::Acquire),
        );
        let blocker_changed = {
            let mut guard = self.secure_input_blocker.write().unwrap();
            let changed = *guard != current_blocker;
            if changed {
                *guard = current_blocker.clone();
            }
            changed
        };
        if let Some(ref mut sw) = switch_event {
            sw.secure_input_blocker = current_blocker;
        } else if blocker_changed {
            let app_id = self
                .last_external_app_id
                .read()
                .unwrap()
                .clone()
                .unwrap_or_default();
            let excluded = !app_id.is_empty() && settings.is_app_excluded(&app_id);
            switch_event = Some(MacOsAppSwitch {
                app_id,
                excluded,
                mode_changed: false,
                secure_input_blocker: current_blocker,
            });
        }
        switch_event
    }

    pub fn secure_input_blocker(&self) -> Option<SecureInputInfo> {
        self.secure_input_blocker.read().unwrap().clone()
    }

    pub fn frontmost_pid(&self) -> i32 {
        self.frontmost_pid.load(Ordering::Acquire)
    }

    /// Last non-seamora-key bundle identifier observed as frontmost (for Smart Switch & UI).
    pub fn last_external_app_id(&self) -> Option<String> {
        self.last_external_app_id.read().unwrap().clone()
    }

    pub fn delivery_mode(&self) -> DeliveryMode {
        match self.delivery_mode.load(Ordering::Acquire) {
            1 => DeliveryMode::GuardChar,
            2 => DeliveryMode::Clipboard,
            _ => DeliveryMode::Direct,
        }
    }

    pub fn app_encoding_override(&self) -> Option<Charset> {
        match self.app_encoding_override.load(Ordering::Acquire) {
            1 => Some(Charset::UnicodeNfc),
            2 => Some(Charset::UnicodeNfd),
            3 => Some(Charset::Tcvn3),
            4 => Some(Charset::VniWindows),
            5 => Some(Charset::Viqr),
            6 => Some(Charset::Cp1258),
            7 => Some(Charset::Viscii),
            _ => None,
        }
    }

    /// Monotonic counter incremented whenever macOS Secure Event Input becomes active.
    pub fn secure_input_epoch(&self) -> u64 {
        self.secure_input_epoch.load(Ordering::Acquire)
    }

    fn observe_secure_input(&self) -> bool {
        let secure_now = is_secure_event_input_enabled();
        let was_secure = self.last_secure_input.swap(secure_now, Ordering::AcqRel);
        if secure_now && !was_secure {
            self.secure_input_epoch.fetch_add(1, Ordering::AcqRel);
        }
        secure_now
    }

    /// Safe to call from the `CGEventTap` background thread.
    pub fn is_target_allowed(&self) -> bool {
        if self.is_own_app.load(Ordering::Acquire)
            || self.is_excluded_app.load(Ordering::Acquire)
            || self.observe_secure_input()
        {
            return false;
        }
        if !self.latin_input_source.load(Ordering::Acquire) {
            return false;
        }
        true
    }

    /// Non-blocking snapshot of the current frontmost bundle ID for `dev-keylog` diagnostics only.
    #[cfg(feature = "dev-keylog")]
    pub fn dev_frontmost_app_id_nonblocking(&self) -> String {
        self.frontmost_app_id
            .try_read()
            .ok()
            .and_then(|g| g.clone())
            .unwrap_or_else(|| "?".to_string())
    }

    /// Classify why `is_target_allowed` rejected an event without logging any keystroke content.
    #[cfg(feature = "dev-keylog")]
    pub fn dev_bypass_reason(&self) -> &'static str {
        if self.is_own_app.load(Ordering::Acquire) {
            "own_app"
        } else if self.is_excluded_app.load(Ordering::Acquire) {
            "excluded_app"
        } else if self.last_secure_input.load(Ordering::Acquire) {
            "secure_input"
        } else if !self.latin_input_source.load(Ordering::Acquire) {
            "non_latin_source"
        } else {
            "ok"
        }
    }

    /// Capture current destination identity (frontmost PID, Secure Event Input epoch, and
    /// activation generations) for continuity verification across clipboard staging.
    pub fn target_identity(&self) -> MacTargetIdentity {
        let _ = self.observe_secure_input();
        MacTargetIdentity {
            frontmost_pid: self.frontmost_pid.load(Ordering::Acquire),
            secure_input_epoch: self.secure_input_epoch.load(Ordering::Acquire),
            activation_gen: self.activation_gen.load(Ordering::Acquire),
            workspace_activation_epoch:
                seamora_input_os::macos::capture::workspace_activation_epoch(),
        }
    }

    /// Verify both that the destination identity matches `initial` AND that the target is still
    /// eligible (not own app, not excluded, not Secure Event Input, Latin input source).
    pub fn is_same_allowed_target(&self, initial: MacTargetIdentity) -> bool {
        self.is_target_allowed() && self.target_identity() == initial
    }
}

impl Default for MacOsContextCache {
    fn default() -> Self {
        Self::new()
    }
}

/// Returns true when macOS Secure Event Input is active (password fields, `sudo`, Keychain).
pub fn is_secure_event_input_enabled() -> bool {
    seamora_input_os::macos::is_secure_event_input_enabled()
}

/// Must only be invoked on the macOS main thread.
fn current_input_source_id_on_main_thread() -> Option<String> {
    unsafe {
        let src = TISCopyCurrentKeyboardInputSource();
        if src.is_null() {
            return None;
        }
        let prop = TISGetInputSourceProperty(src, kTISPropertyInputSourceID);
        let mut out = None;
        if !prop.is_null() {
            let mut buf = [0i8; 256];
            if CFStringGetCString(
                prop,
                buf.as_mut_ptr() as *mut c_char,
                buf.len() as isize,
                K_CF_STRING_ENCODING_UTF8,
            ) != 0
                && let Ok(id) = CStr::from_ptr(buf.as_ptr()).to_str()
            {
                out = Some(id.to_string());
            }
        }
        CFRelease(src);
        out
    }
}

fn query_current_input_source_is_latin_on_main_thread() -> bool {
    match current_input_source_id_on_main_thread() {
        Some(id) => LATIN_INPUT_SOURCES.contains(&id.as_str()),
        None => true,
    }
}

/// Returns `true` when Apple's built-in Vietnamese Telex/VNI input method is currently selected (P1.3).
pub fn is_apple_vietnamese_ime_active_on_main_thread() -> bool {
    current_input_source_id_on_main_thread()
        .is_some_and(|id| id.starts_with("com.apple.inputmethod.VietnameseIM"))
}

/// Query IORegistry `IOConsoleUsers` → `kCGSSessionSecureInputPID` when Secure Input is enabled,
/// resolving the locking process name via `NSRunningApplication` and classifying whether the lock
/// is held by a background application other than the current frontmost window (P1.3).
fn query_secure_input_blocker_app_on_main_thread(frontmost_pid: i32) -> Option<SecureInputInfo> {
    if !is_secure_event_input_enabled() {
        return None;
    }
    let pid = query_secure_input_pid()?;
    if pid <= 0 {
        return None;
    }
    let is_background_stuck = frontmost_pid > 0 && pid != frontmost_pid;
    let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid);
    let app_name = if let Some(app) = app {
        if let Some(name) = app.localizedName()
            && !name.to_string().trim().is_empty()
        {
            format!("{} (PID {pid})", name)
        } else if let Some(bundle) = app.bundleIdentifier() {
            format!("{bundle} (PID {pid})")
        } else {
            format!("PID {pid}")
        }
    } else {
        format!("PID {pid}")
    };
    Some(SecureInputInfo {
        app_name,
        pid,
        is_background_stuck,
    })
}

fn query_secure_input_pid() -> Option<i32> {
    unsafe {
        let root = IORegistryGetRootEntry(0);
        if root == 0 {
            return None;
        }
        let users_key = CFStringCreateWithCString(
            std::ptr::null(),
            c"IOConsoleUsers".as_ptr(),
            K_CF_STRING_ENCODING_UTF8,
        );
        let pid_key = CFStringCreateWithCString(
            std::ptr::null(),
            c"kCGSSessionSecureInputPID".as_ptr(),
            K_CF_STRING_ENCODING_UTF8,
        );
        let mut found_pid = None;
        if !users_key.is_null() && !pid_key.is_null() {
            let users_val = IORegistryEntryCreateCFProperty(root, users_key, std::ptr::null(), 0);
            if !users_val.is_null() {
                let count = CFArrayGetCount(users_val);
                for idx in 0..count {
                    let dict = CFArrayGetValueAtIndex(users_val, idx);
                    if dict.is_null() {
                        continue;
                    }
                    let num = CFDictionaryGetValue(dict, pid_key);
                    if !num.is_null() {
                        let mut pid: i32 = 0;
                        if CFNumberGetValue(
                            num,
                            K_CF_NUMBER_SINT32_TYPE,
                            (&mut pid as *mut i32).cast::<c_void>(),
                        ) != 0
                            && pid > 0
                        {
                            found_pid = Some(pid);
                            break;
                        }
                    }
                }
                CFRelease(users_val);
            }
        }
        if !users_key.is_null() {
            CFRelease(users_key);
        }
        if !pid_key.is_null() {
            CFRelease(pid_key);
        }
        IOObjectRelease(root);
        found_pid
    }
}

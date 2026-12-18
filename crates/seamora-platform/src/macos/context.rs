use std::ffi::{CStr, c_char, c_void};
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU8, Ordering};

use objc2_app_kit::NSWorkspace;
use seamora_core::i18n::BUNDLE_ID;
use seamora_core::settings::SettingsStore;

use crate::traits::DeliveryMode;

const BUNDLE_ID_PRO: &str = "vn.key.seamora.pro";

fn is_own_family_bundle(bundle_id: Option<&str>) -> bool {
    matches!(bundle_id, Some(id) if id == BUNDLE_ID || id == BUNDLE_ID_PRO)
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
];

/// Determine delivery mode for a macOS frontmost application bundle identifier.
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
    fn IsSecureEventInputEnabled() -> u8;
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
    fn CFRelease(cf: *const c_void);
}

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

/// Result returned by `MacOsContextCache::refresh_on_main_thread` when frontmost external app or
/// its exclusion / Smart Switch mode changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MacOsAppSwitch {
    pub app_id: String,
    pub excluded: bool,
    pub mode_changed: bool,
}

/// Thread-safe cache of macOS frontmost application & keyboard input source state.
/// Updated strictly on the main thread (avoiding macOS 13+ HIToolbox main-queue assertions),
/// and read lock-free from the `CGEventTap` thread.
pub struct MacOsContextCache {
    own_pid: i32,
    frontmost_pid: AtomicI32,
    is_own_app: AtomicBool,
    is_excluded_app: AtomicBool,
    delivery_mode: AtomicU8, // 0 = Direct, 1 = GuardChar
    latin_input_source: AtomicBool,
    frontmost_app_id: RwLock<Option<String>>,
    last_external_app_id: RwLock<Option<String>>,
}

impl MacOsContextCache {
    pub fn new() -> Self {
        Self {
            own_pid: std::process::id() as i32,
            frontmost_pid: AtomicI32::new(0),
            is_own_app: AtomicBool::new(false),
            is_excluded_app: AtomicBool::new(false),
            delivery_mode: AtomicU8::new(0),
            latin_input_source: AtomicBool::new(true),
            frontmost_app_id: RwLock::new(None),
            last_external_app_id: RwLock::new(None),
        }
    }

    /// Refresh frontmost application & TIS input source, applying Excluded Apps and Smart Switch.
    /// **Must be called on the main thread.**
    pub fn refresh_on_main_thread(&self, settings: &SettingsStore) -> Option<MacOsAppSwitch> {
        let mut switch_event = None;
        let workspace = NSWorkspace::sharedWorkspace();
        if let Some(app) = workspace.frontmostApplication() {
            let pid = app.processIdentifier();
            self.frontmost_pid.store(pid, Ordering::Release);
            let bundle_id = app.bundleIdentifier().map(|s| s.to_string());
            let own = pid == self.own_pid || is_own_family_bundle(bundle_id.as_deref());
            self.is_own_app.store(own, Ordering::Release);
            let mode = match delivery_mode_for_bundle(bundle_id.as_deref()) {
                DeliveryMode::GuardChar => 1u8,
                DeliveryMode::Direct => 0u8,
            };
            self.delivery_mode.store(mode, Ordering::Release);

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
                    });
                }
            }
        }

        let is_latin = query_current_input_source_is_latin_on_main_thread();
        self.latin_input_source.store(is_latin, Ordering::Release);
        switch_event
    }

    pub fn frontmost_pid(&self) -> i32 {
        self.frontmost_pid.load(Ordering::Acquire)
    }

    /// Last non-seamora-key bundle identifier observed as frontmost (for Smart Switch & UI).
    pub fn last_external_app_id(&self) -> Option<String> {
        self.last_external_app_id.read().unwrap().clone()
    }

    pub fn delivery_mode(&self) -> DeliveryMode {
        if self.delivery_mode.load(Ordering::Acquire) == 1 {
            DeliveryMode::GuardChar
        } else {
            DeliveryMode::Direct
        }
    }

    /// Safe to call from the `CGEventTap` background thread.
    pub fn is_target_allowed(&self) -> bool {
        if !self.is_text_injection_allowed() {
            return false;
        }
        if !self.latin_input_source.load(Ordering::Acquire) {
            return false;
        }
        true
    }

    /// Checks OS security & app guards for non-keyboard text injection (e.g. Pro voice typing):
    /// blocks own app, excluded apps, and macOS Secure Event Input (password fields / Keychain).
    pub fn is_text_injection_allowed(&self) -> bool {
        if self.is_own_app.load(Ordering::Acquire) {
            return false;
        }
        if self.is_excluded_app.load(Ordering::Acquire) {
            return false;
        }
        if is_secure_event_input_enabled() {
            return false;
        }
        true
    }
}

impl Default for MacOsContextCache {
    fn default() -> Self {
        Self::new()
    }
}

/// Returns true when macOS Secure Event Input is active (password fields, `sudo`, Keychain).
pub fn is_secure_event_input_enabled() -> bool {
    unsafe { IsSecureEventInputEnabled() != 0 }
}

/// Must only be invoked on the macOS main thread.
fn query_current_input_source_is_latin_on_main_thread() -> bool {
    unsafe {
        let src = TISCopyCurrentKeyboardInputSource();
        if src.is_null() {
            return true;
        }
        let prop = TISGetInputSourceProperty(src, kTISPropertyInputSourceID);
        let mut allowed = true;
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
                allowed = LATIN_INPUT_SOURCES.contains(&id);
            }
        }
        CFRelease(src);
        allowed
    }
}

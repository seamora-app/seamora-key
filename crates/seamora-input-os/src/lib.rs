#![deny(unsafe_code)]

use std::sync::atomic::{AtomicBool, Ordering};

pub mod dialog;
pub mod hook_port;
pub mod ime_policy;
pub mod instance;
pub mod layout_policy;
pub mod main_loop;
pub mod system_state;

pub use instance::{HotkeyLeaseError, VoiceHotkeyLease};

#[cfg(target_os = "macos")]
pub mod macos;

#[cfg(target_os = "windows")]
pub mod windows;

/// Private tag (`"SMKY"`) attached to keyboard events injected by CakCak's typing engine so the
/// keyboard hook never re-processes its own synthetic edits.
///
/// Markers are strictly for loop prevention; they never establish trust or authorize any action.
pub const KEYBOARD_INJECTION_MARKER: u64 = 0x534D_4B59;

/// Distinct private tag (`"SMVC"`) reserved for synthetic keyboard events emitted by Seamora Voice.
///
/// This tag is strictly distinct from [`KEYBOARD_INJECTION_MARKER`]. Observing it instructs the
/// keyboard hook to pass the event through untouched and reset any active typing word buffer
/// before the next real keystroke. It can **never** authorize any action (mode toggle, Caps Lock,
/// Esc restore, shortcut expansion, session control, or injection).
pub const VOICE_INJECTION_MARKER: u64 = 0x534D_5643;

const _: () = assert!(
    KEYBOARD_INJECTION_MARKER != 0
        && VOICE_INJECTION_MARKER != 0
        && KEYBOARD_INJECTION_MARKER != VOICE_INJECTION_MARKER
        && KEYBOARD_INJECTION_MARKER <= u32::MAX as u64
        && VOICE_INJECTION_MARKER <= u32::MAX as u64
);

/// Win32 `Edit`/`RichEdit` style flag (`ES_PASSWORD`) marking a classic masked password control.
pub const WINDOWS_ES_PASSWORD: i32 = 0x20;

/// Classification of the private event marker carried by a low-level keyboard event.
///
/// Markers exist solely for loop prevention and word-buffer synchronization. They are not
/// cryptographic or OS-enforced credentials and can never authorize any action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EventMarkerKind {
    /// No Seamora marker (real hardware keystroke or third-party event).
    None,
    /// CakCak typing engine synthetic keyboard event ([`KEYBOARD_INJECTION_MARKER`]).
    Keyboard,
    /// Seamora Voice synthetic keyboard event ([`VOICE_INJECTION_MARKER`]).
    Voice,
}

impl EventMarkerKind {
    /// Returns `true` if the marker belongs to CakCak's keyboard typing engine.
    pub const fn is_keyboard(self) -> bool {
        matches!(self, Self::Keyboard)
    }

    /// Returns `true` if the marker belongs to Seamora Voice.
    pub const fn is_voice(self) -> bool {
        matches!(self, Self::Voice)
    }

    /// Returns `true` if the typing engine must ignore this event instead of composing or acting
    /// on it.
    pub const fn is_internal_synthetic(self) -> bool {
        matches!(self, Self::Keyboard | Self::Voice)
    }

    /// Returns `true` when observing this marker must reset CakCak's active word buffer before
    /// the next real keystroke.
    pub const fn requires_word_reset(self) -> bool {
        matches!(self, Self::Voice)
    }

    /// Security invariant: event markers are never a trust boundary and can never authorize any
    /// action (typing edits, mode toggles, session transitions, or privileged operations).
    pub const fn can_authorize_action(self) -> bool {
        false
    }
}

/// Classify a raw 64-bit event marker tag.
pub const fn classify_event_marker(raw_marker: u64) -> EventMarkerKind {
    match raw_marker {
        KEYBOARD_INJECTION_MARKER => EventMarkerKind::Keyboard,
        VOICE_INJECTION_MARKER => EventMarkerKind::Voice,
        _ => EventMarkerKind::None,
    }
}

/// Classify a macOS `CGEventField::EventSourceUserData` (`i64`) value.
pub const fn classify_macos_user_data(user_data: i64) -> EventMarkerKind {
    if user_data < 0 {
        EventMarkerKind::None
    } else {
        classify_event_marker(user_data as u64)
    }
}

/// Classify a Windows `KBDLLHOOKSTRUCT::dwExtraInfo` (`usize`) value.
pub const fn classify_windows_extra_info(extra_info: usize) -> EventMarkerKind {
    classify_event_marker(extra_info as u64)
}

/// Disposition returned for a low-level keyboard hook event after inspecting its marker and
/// injected-event provenance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MarkedEventDisposition {
    /// Real unmarked event: proceed to normal hook processing (after applying any pending
    /// pre-paste / voice word reset).
    ProcessRealKey,
    /// CakCak's own synthetic keyboard event: pass through without modifying active word state.
    PassThroughKeepWord,
    /// Voice-marked or untrusted synthetic event: pass through untouched, never authorize any
    /// action, and reset CakCak's active word buffer before the next real key.
    PassThroughResetWord,
}

impl MarkedEventDisposition {
    /// Security invariant: a marker-based disposition alone never authorizes any action.
    pub const fn authorizes_action(self) -> bool {
        false
    }
}

/// Classify a macOS `CGEventTap` event's marker and private source state ID.
///
/// Voice-marked events are checked first so they always reset the active word buffer and never
/// authorize actions, even if they share a private event source.
pub const fn classify_macos_hook_event(
    user_data: i64,
    source_state_id: i64,
    private_source_state_id: i64,
) -> MarkedEventDisposition {
    match classify_macos_user_data(user_data) {
        EventMarkerKind::Voice => MarkedEventDisposition::PassThroughResetWord,
        EventMarkerKind::Keyboard => MarkedEventDisposition::PassThroughKeepWord,
        EventMarkerKind::None => {
            if private_source_state_id > 1 && source_state_id == private_source_state_id {
                MarkedEventDisposition::PassThroughKeepWord
            } else {
                MarkedEventDisposition::ProcessRealKey
            }
        }
    }
}

/// Classify a Windows `WH_KEYBOARD_LL` event's `LLKHF_INJECTED` flag, `dwExtraInfo`, and press
/// state.
///
/// - Any event carrying [`VOICE_INJECTION_MARKER`] is passed through with a word reset and cannot
///   authorize any action, regardless of `is_injected` or press/release state.
/// - Other injected events (`is_injected == true`) keep the active word only when tagged with
///   [`KEYBOARD_INJECTION_MARKER`]; third-party injected presses reset the word (preserving
///   existing Windows behavior).
/// - Non-injected events without the voice marker proceed as real keys (a forged
///   [`KEYBOARD_INJECTION_MARKER`] on a non-injected event is ignored as an untrusted marker).
pub const fn classify_windows_hook_event(
    is_injected: bool,
    extra_info: usize,
    is_press: bool,
) -> MarkedEventDisposition {
    match classify_windows_extra_info(extra_info) {
        EventMarkerKind::Voice => MarkedEventDisposition::PassThroughResetWord,
        EventMarkerKind::Keyboard if is_injected => MarkedEventDisposition::PassThroughKeepWord,
        EventMarkerKind::Keyboard | EventMarkerKind::None => {
            if is_injected {
                if is_press {
                    MarkedEventDisposition::PassThroughResetWord
                } else {
                    MarkedEventDisposition::PassThroughKeepWord
                }
            } else {
                MarkedEventDisposition::ProcessRealKey
            }
        }
    }
}

/// Lock-free, cross-thread signal used to request a defensive `reset_word()` before the next real
/// keystroke (for example, right before voice clipboard paste that may not pass through the
/// keyboard hook).
///
/// This signal only clears transient typing-engine state; it can never authorize any action.
#[derive(Debug, Default)]
pub struct VoiceResetSignal {
    pending: AtomicBool,
}

impl VoiceResetSignal {
    pub const fn new() -> Self {
        Self {
            pending: AtomicBool::new(false),
        }
    }

    /// Arm the pre-voice / pre-paste word reset flag before voice emission begins.
    pub fn request_reset(&self) {
        self.pending.store(true, Ordering::Release);
    }

    /// Check whether a reset is currently pending without consuming it.
    pub fn is_pending(&self) -> bool {
        self.pending.load(Ordering::Acquire)
    }

    /// Atomically consume a pending reset request, returning `true` if a reset was armed.
    pub fn take_pending(&self) -> bool {
        self.pending.swap(false, Ordering::AcqRel)
    }
}

/// Returns `true` when `class_name` identifies a classic Win32 `Edit` or `RichEdit*` control.
pub fn is_classic_edit_class(class_name: &str) -> bool {
    class_name.eq_ignore_ascii_case("Edit") || class_name.to_ascii_lowercase().contains("richedit")
}

/// Pure style classification for a classic Win32 `Edit`/`RichEdit` password field (`ES_PASSWORD`).
pub fn is_classic_password_style(class_name: &str, window_style: i32) -> bool {
    is_classic_edit_class(class_name) && (window_style & WINDOWS_ES_PASSWORD) != 0
}

/// Returns `true` when `class_name` identifies a Win32 `Edit`/`RichEdit` control or a known
/// superclassed Win32 edit control whose `GWL_STYLE` honors `ES_PASSWORD` (`0x20`):
/// - Classic Win32 `Edit` and `RichEdit*`
/// - WinForms `WindowsForms10.EDIT.*`
/// - VB6 `ThunderRT6TextBox` / `ThunderTextBox`
/// - Delphi / C++Builder VCL `TEdit` / `TMaskEdit`
///
/// Kept separate from [`is_classic_edit_class`] so text-delivery mode heuristics are unchanged.
pub fn is_password_capable_edit_class(class_name: &str) -> bool {
    if is_classic_edit_class(class_name) {
        return true;
    }
    let lower = class_name.to_ascii_lowercase();
    lower.starts_with("windowsforms10.edit.")
        || lower == "thunderrt6textbox"
        || lower == "thundertextbox"
        || lower == "tedit"
        || lower == "tmaskedit"
}

/// Pure style classification for a classic or superclassed Win32 edit password field (`ES_PASSWORD`).
pub fn is_password_capable_edit_style(class_name: &str, window_style: i32) -> bool {
    is_password_capable_edit_class(class_name) && (window_style & WINDOWS_ES_PASSWORD) != 0
}

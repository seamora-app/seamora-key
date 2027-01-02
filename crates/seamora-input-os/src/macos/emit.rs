#![allow(unsafe_code)]

//! macOS voice-only Unicode text sink using `CGEventKeyboardSetUnicodeString`.

use std::fmt;
use std::thread;
use std::time::{Duration, Instant};

use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation,
    CGEventType,
};
use seamora_host_policy::VOICE_RESET_SENTINEL_KEYCODE;
use seamora_host_policy::inject::{TextSinkError, VoiceTextSink};

/// macOS `CGEventKeyboardSetUnicodeString` hard limit is 20 UTF-16 code units per event.
pub const MAX_UTF16_UNITS_PER_BATCH: usize = 20;

/// ANSI virtual keycode for Left Command (`kVK_Command`).
pub const KEYCODE_COMMAND: u16 = 0x37;

/// ANSI virtual keycode for `'V'` (`kVK_ANSI_V`).
pub const KEYCODE_ANSI_V: u16 = 0x09;

const BATCH_PACING: Duration = Duration::from_millis(2);

/// Neutral ANSI letter keycodes (A, B, V, C, M, N) avoiding Option dead-key slots so synthetic
/// Unicode payloads do not collide with physically held keys.
const TEXT_CARRIER_POOL: [u16; 6] = [0x00, 0x0B, 0x09, 0x08, 0x2E, 0x2D];

struct SendableEventSource(CFRetained<CGEventSource>);

// SAFETY: `CGEventSource` is a thread-safe CoreFoundation object for retain/release and event
// creation when owned exclusively via `&mut self` (never shared concurrently without `&mut`).
unsafe impl Send for SendableEventSource {}

/// Voice-only macOS text sink emitting marked Unicode batches to `SessionEventTap`.
pub struct MacTextSink {
    source: Option<SendableEventSource>,
    last_emit: Option<Instant>,
}

impl fmt::Debug for MacTextSink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MacTextSink")
            .field("initialized", &self.source.is_some())
            .finish()
    }
}

impl MacTextSink {
    pub fn new() -> Self {
        Self {
            source: None,
            last_emit: None,
        }
    }

    fn ensure_source(&mut self) -> Result<&CGEventSource, TextSinkError> {
        if self.source.is_none() {
            let created = CGEventSource::new(CGEventSourceStateID::Private)
                .ok_or(TextSinkError::UnicodeEmitFailed)?;
            self.source = Some(SendableEventSource(created));
        }
        self.source
            .as_ref()
            .map(|s| &*s.0)
            .ok_or(TextSinkError::UnicodeEmitFailed)
    }
}

impl Default for MacTextSink {
    fn default() -> Self {
        Self::new()
    }
}

impl VoiceTextSink for MacTextSink {
    fn emit_unicode_batch(&mut self, text: &str, marker: u64) -> Result<(), TextSinkError> {
        if text.chars().any(char::is_control) {
            return Err(TextSinkError::UnicodeEmitFailed);
        }
        if text.is_empty() {
            return Ok(());
        }

        let mut units = [0u16; MAX_UTF16_UNITS_PER_BATCH];
        let mut len = 0usize;
        for unit in text.encode_utf16() {
            if len >= MAX_UTF16_UNITS_PER_BATCH {
                return Err(TextSinkError::UnicodeEmitFailed);
            }
            units[len] = unit;
            len += 1;
        }

        let carrier = choose_carrier_keycode();
        let source = self.ensure_source()?;
        let down = build_unicode_event(source, carrier, true, marker, &units[..len])?;
        let up = build_unicode_event(source, carrier, false, marker, &units[..len])?;

        if let Some(last) = self.last_emit {
            let elapsed = last.elapsed();
            if elapsed < BATCH_PACING {
                thread::sleep(BATCH_PACING - elapsed);
            }
        }

        CGEvent::post(CGEventTapLocation::SessionEventTap, Some(&down));
        CGEvent::post(CGEventTapLocation::SessionEventTap, Some(&up));
        self.last_emit = Some(Instant::now());
        Ok(())
    }

    fn trigger_paste(&mut self, marker: u64) -> Result<(), TextSinkError> {
        let source = self.ensure_source()?;
        let [cmd_down, v_down, v_up, cmd_up] = build_paste_events_with_source(source, marker)?;

        if let Some(last) = self.last_emit {
            let elapsed = last.elapsed();
            if elapsed < BATCH_PACING {
                thread::sleep(BATCH_PACING - elapsed);
            }
        }

        CGEvent::post(CGEventTapLocation::SessionEventTap, Some(&cmd_down));
        CGEvent::post(CGEventTapLocation::SessionEventTap, Some(&v_down));
        CGEvent::post(CGEventTapLocation::SessionEventTap, Some(&v_up));
        CGEvent::post(CGEventTapLocation::SessionEventTap, Some(&cmd_up));
        self.last_emit = Some(Instant::now());
        Ok(())
    }

    fn emit_word_reset_sentinel(&mut self, marker: u64) -> Result<(), TextSinkError> {
        let source = self.ensure_source()?;
        let sentinel = build_word_reset_sentinel_event_with_source(source, marker)?;
        CGEvent::post(CGEventTapLocation::SessionEventTap, Some(&sentinel));
        Ok(())
    }
}

/// Construct an in-band zero-delta `CGEventType::FlagsChanged` word-reset sentinel tagged with
/// `marker` and [`VOICE_RESET_SENTINEL_KEYCODE`] (`0xFF`) without posting it.
pub fn build_word_reset_sentinel_event(marker: u64) -> Result<CFRetained<CGEvent>, TextSinkError> {
    let source = CGEventSource::new(CGEventSourceStateID::Private)
        .ok_or(TextSinkError::UnicodeEmitFailed)?;
    build_word_reset_sentinel_event_with_source(&source, marker)
}

fn build_word_reset_sentinel_event_with_source(
    source: &CGEventSource,
    marker: u64,
) -> Result<CFRetained<CGEvent>, TextSinkError> {
    let ev = CGEvent::new(Some(source)).ok_or(TextSinkError::UnicodeEmitFailed)?;
    CGEvent::set_type(Some(&ev), CGEventType::FlagsChanged);
    let current_flags = CGEventSource::flags_state(CGEventSourceStateID::HIDSystemState);
    CGEvent::set_flags(Some(&ev), current_flags);
    CGEvent::set_integer_value_field(
        Some(&ev),
        CGEventField::KeyboardEventKeycode,
        i64::from(VOICE_RESET_SENTINEL_KEYCODE),
    );
    CGEvent::set_integer_value_field(Some(&ev), CGEventField::EventSourceUserData, marker as i64);
    Ok(ev)
}

/// Construct the 4 marked `Cmd+V` `CGEvent`s (`Cmd down`, `V down`, `V up`, `Cmd up`) without
/// posting them (used by [`MacTextSink::trigger_paste`] and unit tests).
pub fn build_paste_events(marker: u64) -> Result<[CFRetained<CGEvent>; 4], TextSinkError> {
    let source = CGEventSource::new(CGEventSourceStateID::Private)
        .ok_or(TextSinkError::PasteTriggerFailed)?;
    build_paste_events_with_source(&source, marker)
}

fn build_paste_events_with_source(
    source: &CGEventSource,
    marker: u64,
) -> Result<[CFRetained<CGEvent>; 4], TextSinkError> {
    let make = |keycode: u16, key_down: bool, flags: CGEventFlags| {
        let ev = CGEvent::new_keyboard_event(Some(source), keycode, key_down)
            .ok_or(TextSinkError::PasteTriggerFailed)?;
        CGEvent::set_flags(Some(&ev), flags);
        CGEvent::set_integer_value_field(
            Some(&ev),
            CGEventField::EventSourceUserData,
            marker as i64,
        );
        Ok(ev)
    };

    let cmd_down = make(KEYCODE_COMMAND, true, CGEventFlags::MaskCommand)?;
    let v_down = make(KEYCODE_ANSI_V, true, CGEventFlags::MaskCommand)?;
    let v_up = make(KEYCODE_ANSI_V, false, CGEventFlags::MaskCommand)?;
    let cmd_up = make(KEYCODE_COMMAND, false, CGEventFlags::empty())?;
    Ok([cmd_down, v_down, v_up, cmd_up])
}

fn choose_carrier_keycode() -> u16 {
    TEXT_CARRIER_POOL
        .iter()
        .copied()
        .find(|&k| !CGEventSource::key_state(CGEventSourceStateID::HIDSystemState, k))
        .unwrap_or(TEXT_CARRIER_POOL[0])
}

fn build_unicode_event(
    source: &CGEventSource,
    carrier: u16,
    key_down: bool,
    marker: u64,
    units: &[u16],
) -> Result<CFRetained<CGEvent>, TextSinkError> {
    let ev = CGEvent::new_keyboard_event(Some(source), carrier, key_down)
        .ok_or(TextSinkError::UnicodeEmitFailed)?;
    CGEvent::set_flags(Some(&ev), CGEventFlags::empty());
    CGEvent::set_integer_value_field(Some(&ev), CGEventField::EventSourceUserData, marker as i64);
    // SAFETY: `units.as_ptr()` points to `units.len()` initialized UTF-16 code units for the
    // duration of the call, and `ev` is a valid owned `CGEvent`.
    unsafe {
        CGEvent::keyboard_set_unicode_string(Some(&ev), units.len() as _, units.as_ptr());
    }
    Ok(ev)
}

#[cfg(test)]
mod tests {
    use super::*;
    use seamora_host_policy::VOICE_INJECTION_MARKER;

    #[test]
    fn word_reset_sentinel_is_flags_changed_0xff_with_voice_marker() {
        let ev = build_word_reset_sentinel_event(VOICE_INJECTION_MARKER).expect("build sentinel");
        assert_eq!(CGEvent::r#type(Some(&ev)), CGEventType::FlagsChanged);
        assert_eq!(
            CGEvent::integer_value_field(Some(&ev), CGEventField::KeyboardEventKeycode) as u16,
            VOICE_RESET_SENTINEL_KEYCODE
        );
        assert_eq!(
            CGEvent::integer_value_field(Some(&ev), CGEventField::EventSourceUserData) as u64,
            VOICE_INJECTION_MARKER
        );
    }
}

#![cfg(target_os = "macos")]

use std::collections::HashSet;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use seamora_host_policy::EventOrigin;
use seamora_host_policy::hotkey::{
    HookCallbackDecision, ModifierKey, ModifierState, PolicyKey, RawKeyEvent, TriggerKey,
};
use seamora_host_policy::inject::{TextSinkError, VoiceTextSink};
use seamora_host_policy::target::{
    ImeCompositionState, IntegrityStatus, KeyboardLayoutKind, TargetProvider,
};
use seamora_input_os::hook_port::{DefaultAppPolicy, VoiceHookPort};
use seamora_input_os::macos::capture::{MacCaptureHook, native_key_event};
use seamora_input_os::macos::emit::MacTextSink;
use seamora_input_os::macos::keymap::{
    self, FLAG_ALTERNATE, FLAG_COMMAND, FLAG_CONTROL, FLAG_SECONDARY_FN, FLAG_SHIFT,
    NX_DEVICELALTKEYMASK, NX_DEVICELCMDKEYMASK, NX_DEVICELCTLKEYMASK, NX_DEVICELSHIFTKEYMASK,
    NX_DEVICERALTKEYMASK, NX_DEVICERCMDKEYMASK, NX_DEVICERCTLKEYMASK, NX_DEVICERSHIFTKEYMASK,
};
use seamora_input_os::macos::system::SystemStateProbe;
use seamora_input_os::macos::target::{
    InputSourceProbe, MacTargetProvider, is_accessibility_trusted,
};
use seamora_input_os::system_state::SystemStateSource;
use seamora_input_os::{KEYBOARD_INJECTION_MARKER, VOICE_INJECTION_MARKER};

#[test]
fn keymap_maps_all_ansi_letters_digits_f1_to_f20_space_escape_and_modifiers() {
    let letters: &[(u16, char)] = &[
        (0x00, 'A'),
        (0x0B, 'B'),
        (0x08, 'C'),
        (0x02, 'D'),
        (0x0E, 'E'),
        (0x03, 'F'),
        (0x05, 'G'),
        (0x04, 'H'),
        (0x22, 'I'),
        (0x26, 'J'),
        (0x28, 'K'),
        (0x25, 'L'),
        (0x2E, 'M'),
        (0x2D, 'N'),
        (0x1F, 'O'),
        (0x23, 'P'),
        (0x0C, 'Q'),
        (0x0F, 'R'),
        (0x01, 'S'),
        (0x11, 'T'),
        (0x20, 'U'),
        (0x09, 'V'),
        (0x0D, 'W'),
        (0x07, 'X'),
        (0x10, 'Y'),
        (0x06, 'Z'),
    ];
    let mut seen_codes = HashSet::new();
    for &(code, ch) in letters {
        assert!(seen_codes.insert(code));
        assert_eq!(
            keymap::policy_key(code),
            PolicyKey::Trigger(TriggerKey::Letter(ch))
        );
    }

    let digits: &[(u16, u8)] = &[
        (0x1D, 0),
        (0x12, 1),
        (0x13, 2),
        (0x14, 3),
        (0x15, 4),
        (0x17, 5),
        (0x16, 6),
        (0x1A, 7),
        (0x1C, 8),
        (0x19, 9),
    ];
    for &(code, d) in digits {
        assert!(seen_codes.insert(code));
        assert_eq!(
            keymap::policy_key(code),
            PolicyKey::Trigger(TriggerKey::Digit(d))
        );
    }

    let fkeys: &[(u16, u8)] = &[
        (0x7A, 1),
        (0x78, 2),
        (0x63, 3),
        (0x76, 4),
        (0x60, 5),
        (0x61, 6),
        (0x62, 7),
        (0x64, 8),
        (0x65, 9),
        (0x6D, 10),
        (0x67, 11),
        (0x6F, 12),
        (0x69, 13),
        (0x6B, 14),
        (0x71, 15),
        (0x6A, 16),
        (0x40, 17),
        (0x4F, 18),
        (0x50, 19),
        (0x5A, 20),
    ];
    for &(code, n) in fkeys {
        assert!(seen_codes.insert(code));
        assert_eq!(
            keymap::policy_key(code),
            PolicyKey::Trigger(TriggerKey::Function(n))
        );
    }

    assert!(seen_codes.insert(0x31));
    assert_eq!(
        keymap::policy_key(0x31),
        PolicyKey::Trigger(TriggerKey::Space)
    );
    assert!(seen_codes.insert(0x35));
    assert_eq!(keymap::policy_key(0x35), PolicyKey::Escape);

    let modifiers: &[(u16, ModifierKey)] = &[
        (0x3B, ModifierKey::LeftCtrl),
        (0x3E, ModifierKey::RightCtrl),
        (0x3A, ModifierKey::LeftAlt),
        (0x3D, ModifierKey::RightAlt),
        (0x38, ModifierKey::LeftShift),
        (0x3C, ModifierKey::RightShift),
        (0x37, ModifierKey::LeftMeta),
        (0x36, ModifierKey::RightMeta),
        (0x3F, ModifierKey::Fn),
    ];
    for &(code, m) in modifiers {
        assert!(seen_codes.insert(code));
        assert_eq!(keymap::policy_key(code), PolicyKey::Modifier(m));
    }

    // Ordinary / non-trigger keys collapse to PolicyKey::Other.
    for code in [0x24u16, 0x30, 0x33, 0x39, 0x7B, 0xFF] {
        assert_eq!(keymap::policy_key(code), PolicyKey::Other);
    }
}

#[test]
fn modifier_state_decodes_device_dependent_left_right_and_fn_bits() {
    assert_eq!(keymap::modifier_state(0), ModifierState::NONE);

    let cases: &[(u64, ModifierState)] = &[
        (
            FLAG_CONTROL | NX_DEVICELCTLKEYMASK,
            ModifierState {
                l_ctrl: true,
                ..ModifierState::NONE
            },
        ),
        (
            FLAG_CONTROL | NX_DEVICERCTLKEYMASK,
            ModifierState {
                r_ctrl: true,
                ..ModifierState::NONE
            },
        ),
        (
            FLAG_ALTERNATE | NX_DEVICELALTKEYMASK,
            ModifierState {
                l_alt: true,
                ..ModifierState::NONE
            },
        ),
        (
            FLAG_ALTERNATE | NX_DEVICERALTKEYMASK,
            ModifierState {
                r_alt: true,
                ..ModifierState::NONE
            },
        ),
        (
            FLAG_SHIFT | NX_DEVICELSHIFTKEYMASK,
            ModifierState {
                l_shift: true,
                ..ModifierState::NONE
            },
        ),
        (
            FLAG_SHIFT | NX_DEVICERSHIFTKEYMASK,
            ModifierState {
                r_shift: true,
                ..ModifierState::NONE
            },
        ),
        (
            FLAG_COMMAND | NX_DEVICELCMDKEYMASK,
            ModifierState {
                l_meta: true,
                ..ModifierState::NONE
            },
        ),
        (
            FLAG_COMMAND | NX_DEVICERCMDKEYMASK,
            ModifierState {
                r_meta: true,
                ..ModifierState::NONE
            },
        ),
        (
            FLAG_SECONDARY_FN,
            ModifierState {
                fn_key: true,
                ..ModifierState::NONE
            },
        ),
    ];

    for &(flags, expected) in cases {
        assert_eq!(keymap::modifier_state(flags), expected);
    }

    // Both left and right held simultaneously remain distinct.
    let both_alt = FLAG_ALTERNATE | NX_DEVICELALTKEYMASK | NX_DEVICERALTKEYMASK;
    let state = keymap::modifier_state(both_alt);
    assert!(state.l_alt && state.r_alt && !state.alt_gr);

    // Device-independent fallback without side bits still reports the modifier held (fail-closed).
    let generic_shift = keymap::modifier_state(FLAG_SHIFT);
    assert!(generic_shift.shift() && generic_shift.any_held());
}

#[test]
fn native_key_event_handles_markers_synthetic_pid_and_flags_changed_sides() {
    // Physical key press + autorepeat.
    let phys = native_key_event(false, true, 0x00, 0, 0, 0, false);
    assert_eq!(phys.key, PolicyKey::Trigger(TriggerKey::Letter('A')));
    assert!(phys.pressed);
    assert!(!phys.is_repeat);
    assert_eq!(phys.origin, EventOrigin::Physical);

    let rep = native_key_event(false, true, 0x00, 0, 0, 0, true);
    assert!(rep.is_repeat);
    assert_eq!(rep.origin, EventOrigin::Physical);

    // Markers classify self-injected events even when source_pid is non-zero.
    let voice = native_key_event(
        false,
        true,
        0x00,
        0,
        VOICE_INJECTION_MARKER as i64,
        4242,
        false,
    );
    assert_eq!(voice.origin, EventOrigin::VoiceInjected);

    let kb = native_key_event(
        false,
        true,
        0x00,
        0,
        KEYBOARD_INJECTION_MARKER as i64,
        4242,
        false,
    );
    assert_eq!(kb.origin, EventOrigin::KeyboardInjected);

    // Unmarked event with a non-zero poster PID is ExternalSynthetic.
    let ext = native_key_event(false, true, 0x00, 0, 0, 999, false);
    assert_eq!(ext.origin, EventOrigin::ExternalSynthetic);

    // Negative user_data never aliases a marker.
    let neg_phys = native_key_event(false, true, 0x00, 0, -1, 0, false);
    assert_eq!(neg_phys.origin, EventOrigin::Physical);
    let neg_ext = native_key_event(false, true, 0x00, 0, -1, 999, false);
    assert_eq!(neg_ext.origin, EventOrigin::ExternalSynthetic);

    // FlagsChanged left-vs-right resolution.
    let r_alt_down = native_key_event(
        true,
        false,
        0x3D,
        FLAG_ALTERNATE | NX_DEVICERALTKEYMASK,
        0,
        0,
        false,
    );
    assert_eq!(r_alt_down.key, PolicyKey::Modifier(ModifierKey::RightAlt));
    assert!(r_alt_down.pressed);
    assert!(r_alt_down.modifiers.r_alt && !r_alt_down.modifiers.l_alt);

    // Right Option released while Left Option remains held -> RightAlt pressed must be false.
    let r_alt_up_while_l_held = native_key_event(
        true,
        false,
        0x3D,
        FLAG_ALTERNATE | NX_DEVICELALTKEYMASK,
        0,
        0,
        false,
    );
    assert_eq!(
        r_alt_up_while_l_held.key,
        PolicyKey::Modifier(ModifierKey::RightAlt)
    );
    assert!(!r_alt_up_while_l_held.pressed);
    assert!(r_alt_up_while_l_held.modifiers.l_alt && !r_alt_up_while_l_held.modifiers.r_alt);

    // Right Ctrl vs Left Ctrl device bits.
    let r_ctrl_down = native_key_event(
        true,
        false,
        0x3E,
        FLAG_CONTROL | NX_DEVICERCTLKEYMASK,
        0,
        0,
        false,
    );
    assert_eq!(r_ctrl_down.key, PolicyKey::Modifier(ModifierKey::RightCtrl));
    assert!(r_ctrl_down.pressed);
    assert!(r_ctrl_down.modifiers.r_ctrl && !r_ctrl_down.modifiers.l_ctrl);

    let l_ctrl_check_when_only_r_held = native_key_event(
        true,
        false,
        0x3B,
        FLAG_CONTROL | NX_DEVICERCTLKEYMASK,
        0,
        0,
        false,
    );
    assert!(!l_ctrl_check_when_only_r_held.pressed);

    // Fn key press & release.
    let fn_down = native_key_event(true, false, 0x3F, FLAG_SECONDARY_FN, 0, 0, true);
    assert_eq!(fn_down.key, PolicyKey::Modifier(ModifierKey::Fn));
    assert!(fn_down.pressed);
    assert!(!fn_down.is_repeat);
    assert!(fn_down.modifiers.fn_key);

    let fn_up = native_key_event(true, false, 0x3F, 0, 0, 0, false);
    assert!(!fn_up.pressed);
    assert!(!fn_up.modifiers.fn_key);
}

#[test]
fn emit_rejects_control_chars_oversize_batches_and_paste_without_posting() {
    let mut sink = MacTextSink::new();

    for bad in [
        "\0",
        "\n",
        "\r",
        "\t",
        "\x1b",
        "\x7f",
        "hello\nworld",
        "a\u{0085}b",
    ] {
        assert_eq!(
            sink.emit_unicode_batch(bad, VOICE_INJECTION_MARKER),
            Err(TextSinkError::UnicodeEmitFailed),
        );
    }

    // > 20 UTF-16 code units (ASCII, surrogate pairs, and mixed).
    let oversize_ascii = "a".repeat(21);
    let oversize_emoji = "😀".repeat(11); // 22 UTF-16 code units
    let oversize_mixed = format!("{}😀", "a".repeat(19)); // 21 UTF-16 code units
    for bad in [&oversize_ascii, &oversize_emoji, &oversize_mixed] {
        assert_eq!(
            sink.emit_unicode_batch(bad, VOICE_INJECTION_MARKER),
            Err(TextSinkError::UnicodeEmitFailed),
        );
    }

    // Empty batch is a no-op without posting.
    assert_eq!(sink.emit_unicode_batch("", VOICE_INJECTION_MARKER), Ok(()));

    // Clipboard paste path is disabled in v0.1.
    assert_eq!(
        sink.trigger_paste(VOICE_INJECTION_MARKER),
        Err(TextSinkError::PasteTriggerFailed)
    );
}

#[test]
fn system_probe_samples_without_panicking() {
    fn assert_send<T: Send>() {}
    assert_send::<SystemStateProbe>();

    let mut probe = SystemStateProbe::new();
    let first = probe.sample();
    let second = probe.sample();
    // Immediate consecutive samples with no system sleep cannot cross the 1 s threshold.
    assert!(!first.slept);
    assert!(!second.slept);
}

#[test]
fn target_provider_invariants_and_pending_epoch() {
    fn assert_send<T: Send>() {}
    assert_send::<MacTargetProvider>();

    let ime = Arc::new(InputSourceProbe::new());
    let pending = Arc::new(AtomicU64::new(3));
    let provider = MacTargetProvider::new(Arc::new(DefaultAppPolicy), ime, Arc::clone(&pending));

    let snap = provider.capture_snapshot(10);
    assert_eq!(snap.user_activity_epoch, 13);
    assert_eq!(snap.security.uipi, IntegrityStatus::Allowed);
    assert!(snap.security.secure_event_input.is_some());
    // Unrefreshed InputSourceProbe must fail closed.
    assert_eq!(snap.security.keyboard_layout, KeyboardLayoutKind::Unknown);
    assert_eq!(snap.security.macos_latin_input_source, None);
    assert_eq!(snap.security.ime_composition, ImeCompositionState::Unknown);

    pending.fetch_add(2, Ordering::Release);
    let snap2 = provider.capture_snapshot(10);
    assert_eq!(snap2.user_activity_epoch, 15);

    if !is_accessibility_trusted() {
        assert!(!snap.security.accessibility_granted);
        assert!(snap.process.is_none());
        assert!(snap.window.is_none());
        assert!(snap.focus.is_none());
        assert!(!snap.continuity.is_verifiable());
    } else {
        assert!(snap.security.accessibility_granted);
        if let Some(ref w) = snap.window {
            assert!(w.tab_or_document_token.is_none());
        }
        if snap.continuity.is_verifiable() {
            assert!(
                snap.process
                    .as_ref()
                    .and_then(|p| p.start_time_ticks)
                    .is_some()
            );
            assert!(snap.window.is_some());
            assert!(snap.focus.as_ref().and_then(|f| f.element_token).is_some());
        }
    }

    let mods = provider.active_modifiers();
    assert!(!mods.alt_gr);
}

struct NoOpPort;

impl VoiceHookPort for NoOpPort {
    fn on_key(&self, _event: RawKeyEvent) -> HookCallbackDecision {
        HookCallbackDecision::PassThrough
    }
    fn on_pointer(&self) {}
    fn on_hook_health(&self, _healthy: bool) {}
}

#[test]
fn capture_hook_denies_start_without_accessibility() {
    if !is_accessibility_trusted() {
        let err = MacCaptureHook::start(Arc::new(NoOpPort)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    }
}

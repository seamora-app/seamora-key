#![cfg(target_os = "windows")]

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use seamora_host_policy::hotkey::{
    ActivationMode, HookCallbackDecision, HotkeySignal, HotkeyTracker, ModifierKey, ModifierState,
    PolicyKey, TriggerKey, VoiceHotkey,
};
use seamora_host_policy::inject::{TextSinkError, VoiceTextSink};
use seamora_host_policy::target::{TargetDecision, TargetProvider, evaluate_voice_target};
use seamora_host_policy::{
    BoundedSignalQueue, EventOrigin, KEYBOARD_INJECTION_MARKER, VOICE_INJECTION_MARKER,
};
use seamora_input_os::hook_port::DefaultAppPolicy;
use seamora_input_os::system_state::SystemStateSource;
use seamora_input_os::windows::capture::{
    ALTGR_FAKE_LCTRL_SCAN, KeyStateTracker, native_key_event,
};
use seamora_input_os::windows::emit::{
    MAX_UTF16_UNITS_PER_BATCH, WindowsTextSink, build_unicode_inputs,
};
use seamora_input_os::windows::keymap::policy_key;
use seamora_input_os::windows::system::SystemStateProbe;
use seamora_input_os::windows::target::WindowsTargetProvider;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT_KEYBOARD, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, VK_BACK, VK_CONTROL, VK_ESCAPE, VK_F1,
    VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_NUMPAD0, VK_RCONTROL, VK_RETURN,
    VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT, VK_SPACE, VK_TAB,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{LLKHF_EXTENDED, LLKHF_INJECTED, LLKHF_UP};

#[test]
fn keymap_tables_cover_letters_digits_function_keys_space_escape_and_modifiers() {
    for ch in b'A'..=b'Z' {
        assert_eq!(
            policy_key(u32::from(ch), false, 0),
            PolicyKey::Trigger(TriggerKey::Letter(ch as char))
        );
    }

    for d in 0u8..=9 {
        assert_eq!(
            policy_key(u32::from(b'0' + d), false, 0),
            PolicyKey::Trigger(TriggerKey::Digit(d))
        );
    }

    for n in 1u8..=24 {
        let vk = u32::from(VK_F1) + u32::from(n - 1);
        assert_eq!(
            policy_key(vk, false, 0),
            PolicyKey::Trigger(TriggerKey::Function(n))
        );
    }

    assert_eq!(
        policy_key(u32::from(VK_SPACE), false, 0),
        PolicyKey::Trigger(TriggerKey::Space)
    );
    assert_eq!(
        policy_key(u32::from(VK_ESCAPE), false, 0),
        PolicyKey::Escape
    );

    assert_eq!(
        policy_key(u32::from(VK_LSHIFT), false, 0x2A),
        PolicyKey::Modifier(ModifierKey::LeftShift)
    );
    assert_eq!(
        policy_key(u32::from(VK_RSHIFT), false, 0x36),
        PolicyKey::Modifier(ModifierKey::RightShift)
    );
    assert_eq!(
        policy_key(u32::from(VK_LCONTROL), false, 0x1D),
        PolicyKey::Modifier(ModifierKey::LeftCtrl)
    );
    assert_eq!(
        policy_key(u32::from(VK_RCONTROL), true, 0x1D),
        PolicyKey::Modifier(ModifierKey::RightCtrl)
    );
    assert_eq!(
        policy_key(u32::from(VK_LMENU), false, 0x38),
        PolicyKey::Modifier(ModifierKey::LeftAlt)
    );
    assert_eq!(
        policy_key(u32::from(VK_RMENU), true, 0x38),
        PolicyKey::Modifier(ModifierKey::RightAlt)
    );
    assert_eq!(
        policy_key(u32::from(VK_LWIN), true, 0x5B),
        PolicyKey::Modifier(ModifierKey::LeftMeta)
    );
    assert_eq!(
        policy_key(u32::from(VK_RWIN), true, 0x5C),
        PolicyKey::Modifier(ModifierKey::RightMeta)
    );

    // Generic VK_SHIFT / VK_CONTROL / VK_MENU resolution via scan code and extended flag.
    assert_eq!(
        policy_key(u32::from(VK_SHIFT), false, 0x2A),
        PolicyKey::Modifier(ModifierKey::LeftShift)
    );
    assert_eq!(
        policy_key(u32::from(VK_SHIFT), false, 0x36),
        PolicyKey::Modifier(ModifierKey::RightShift)
    );
    assert_eq!(
        policy_key(u32::from(VK_CONTROL), false, 0x1D),
        PolicyKey::Modifier(ModifierKey::LeftCtrl)
    );
    assert_eq!(
        policy_key(u32::from(VK_CONTROL), true, 0x1D),
        PolicyKey::Modifier(ModifierKey::RightCtrl)
    );
    assert_eq!(
        policy_key(u32::from(VK_MENU), false, 0x38),
        PolicyKey::Modifier(ModifierKey::LeftAlt)
    );
    assert_eq!(
        policy_key(u32::from(VK_MENU), true, 0x38),
        PolicyKey::Modifier(ModifierKey::RightAlt)
    );

    // Ordinary and out-of-range keys collapse to PolicyKey::Other.
    for vk in [
        u32::from(VK_RETURN),
        u32::from(VK_TAB),
        u32::from(VK_BACK),
        u32::from(VK_NUMPAD0),
        0x1_0041,
    ] {
        assert_eq!(policy_key(vk, false, 0), PolicyKey::Other);
    }
}

#[test]
fn altgr_sequence_sets_altgr_state_and_does_not_trigger_right_alt_hotkey() {
    let mut tracker = KeyStateTracker::new();
    let mut hotkey = HotkeyTracker::new(
        VoiceHotkey::SoloModifier(ModifierKey::RightAlt),
        ActivationMode::PushToTalk,
    );
    let mut queue = BoundedSignalQueue::new(16);

    // 1. Fake LCtrl down (scanCode 0x21D) preceding RAlt on AltGr layouts.
    let fake_down = native_key_event(
        &mut tracker,
        u32::from(VK_LCONTROL),
        ALTGR_FAKE_LCTRL_SCAN,
        0,
        true,
        0,
    );
    assert_eq!(fake_down.key, PolicyKey::Modifier(ModifierKey::LeftCtrl));
    assert_eq!(fake_down.origin, EventOrigin::Physical);
    assert!(!fake_down.is_repeat);
    assert!(fake_down.modifiers.alt_gr);
    assert!(!fake_down.modifiers.l_ctrl);
    assert!(fake_down.alt_gr_produces_text);
    assert_eq!(
        hotkey.handle_key_event(fake_down, false, &mut queue),
        HookCallbackDecision::PassThrough
    );

    // 2. RAlt down completes AltGr press; must NOT trigger solo RightAlt PTT.
    let ralt_down = native_key_event(
        &mut tracker,
        u32::from(VK_RMENU),
        0x38,
        LLKHF_EXTENDED,
        true,
        0,
    );
    assert_eq!(ralt_down.key, PolicyKey::Modifier(ModifierKey::RightAlt));
    assert!(ralt_down.modifiers.alt_gr);
    assert!(ralt_down.modifiers.r_alt);
    assert!(ralt_down.alt_gr_produces_text);
    assert_eq!(
        hotkey.handle_key_event(ralt_down, false, &mut queue),
        HookCallbackDecision::PassThrough
    );
    assert!(queue.is_empty());

    // 3. Printable key 'E' (e.g. Euro sign) carries AltGr active flags.
    let e_down = native_key_event(&mut tracker, u32::from(b'E'), 0x12, 0, true, 0);
    assert!(e_down.modifiers.alt_gr);
    assert!(e_down.alt_gr_produces_text);
    let _ = native_key_event(&mut tracker, u32::from(b'E'), 0x12, LLKHF_UP, false, 0);

    // 4. Release sequence: fake LCtrl up, then RAlt up clears AltGr cleanly.
    let fake_up = native_key_event(
        &mut tracker,
        u32::from(VK_LCONTROL),
        ALTGR_FAKE_LCTRL_SCAN,
        LLKHF_UP,
        false,
        0,
    );
    assert!(fake_up.modifiers.alt_gr);
    assert!(fake_up.alt_gr_produces_text);

    let ralt_up = native_key_event(
        &mut tracker,
        u32::from(VK_RMENU),
        0x38,
        LLKHF_EXTENDED | LLKHF_UP,
        false,
        0,
    );
    assert_eq!(ralt_up.modifiers, ModifierState::NONE);
    assert!(!ralt_up.alt_gr_produces_text);
    assert_eq!(tracker.modifiers(), ModifierState::NONE);

    // Plain RAlt without preceding fake LCtrl (US layout) triggers solo RightAlt PTT normally.
    let plain_down = native_key_event(
        &mut tracker,
        u32::from(VK_RMENU),
        0x38,
        LLKHF_EXTENDED,
        true,
        0,
    );
    assert!(!plain_down.modifiers.alt_gr);
    assert!(!plain_down.alt_gr_produces_text);
    assert_eq!(
        hotkey.handle_key_event(plain_down, false, &mut queue),
        HookCallbackDecision::Swallow {
            suppress_ve_modifier_toggle: true,
        }
    );
    assert_eq!(queue.pop(), Some(HotkeySignal::PttDown));

    let plain_up = native_key_event(
        &mut tracker,
        u32::from(VK_RMENU),
        0x38,
        LLKHF_EXTENDED | LLKHF_UP,
        false,
        0,
    );
    assert_eq!(
        hotkey.handle_key_event(plain_up, true, &mut queue),
        HookCallbackDecision::Swallow {
            suppress_ve_modifier_toggle: true,
        }
    );
    assert_eq!(queue.pop(), Some(HotkeySignal::PttUp));
}

#[test]
fn repeat_detection_resync_and_origin_filtering() {
    let mut tracker = KeyStateTracker::new();

    let first = native_key_event(
        &mut tracker,
        u32::from(VK_RCONTROL),
        0x1D,
        LLKHF_EXTENDED,
        true,
        0,
    );
    assert!(!first.is_repeat);
    assert!(first.modifiers.r_ctrl);
    assert_eq!(first.origin, EventOrigin::Physical);

    let repeat = native_key_event(
        &mut tracker,
        u32::from(VK_RCONTROL),
        0x1D,
        LLKHF_EXTENDED,
        true,
        0,
    );
    assert!(repeat.is_repeat);
    assert!(repeat.modifiers.r_ctrl);

    // Self-injected and external synthetic events must not corrupt physical key state.
    let kb_inj = native_key_event(
        &mut tracker,
        u32::from(VK_RCONTROL),
        0x1D,
        LLKHF_EXTENDED | LLKHF_INJECTED | LLKHF_UP,
        false,
        KEYBOARD_INJECTION_MARKER as usize,
    );
    assert_eq!(kb_inj.origin, EventOrigin::KeyboardInjected);
    assert!(tracker.modifiers().r_ctrl);
    assert!(tracker.is_vk_down(u32::from(VK_RCONTROL)));

    let voice_inj = native_key_event(
        &mut tracker,
        u32::from(b'A'),
        0,
        LLKHF_INJECTED,
        true,
        VOICE_INJECTION_MARKER as usize,
    );
    assert_eq!(voice_inj.origin, EventOrigin::VoiceInjected);
    assert!(!tracker.is_vk_down(u32::from(b'A')));

    let ext_inj = native_key_event(&mut tracker, u32::from(b'B'), 0, LLKHF_INJECTED, true, 0);
    assert_eq!(ext_inj.origin, EventOrigin::ExternalSynthetic);
    assert!(!tracker.is_vk_down(u32::from(b'B')));

    // Physical release clears down state so next press is not a repeat.
    let up = native_key_event(
        &mut tracker,
        u32::from(VK_RCONTROL),
        0x1D,
        LLKHF_EXTENDED | LLKHF_UP,
        false,
        0,
    );
    assert!(!up.is_repeat);
    assert!(!up.modifiers.r_ctrl);

    let fresh = native_key_event(
        &mut tracker,
        u32::from(VK_RCONTROL),
        0x1D,
        LLKHF_EXTENDED,
        true,
        0,
    );
    assert!(!fresh.is_repeat);

    // Resync seeds modifier down bits so repeats of already-held keys stay marked as repeats.
    tracker.resync_modifiers(ModifierState {
        l_shift: true,
        ..ModifierState::NONE
    });
    assert!(!tracker.is_vk_down(u32::from(VK_RCONTROL)));
    let held_shift_repeat = native_key_event(&mut tracker, u32::from(VK_LSHIFT), 0x2A, 0, true, 0);
    assert!(held_shift_repeat.is_repeat);
}

#[test]
fn build_unicode_inputs_handles_bmp_and_surrogate_pairs_with_marker() {
    assert!(build_unicode_inputs("", VOICE_INJECTION_MARKER).is_ok_and(|inputs| inputs.is_empty()));

    let sample = "Việt😀";
    let expected_units: Vec<u16> = sample.encode_utf16().collect();
    assert_eq!(expected_units.len(), 6); // 4 BMP + 2 surrogate pair units
    assert_eq!(expected_units[4], 0xD83D);
    assert_eq!(expected_units[5], 0xDE00);

    let Ok(inputs) = build_unicode_inputs(sample, VOICE_INJECTION_MARKER) else {
        panic!("valid BMP + surrogate pair batch must succeed");
    };
    assert_eq!(inputs.len(), expected_units.len() * 2);

    for (idx, &unit) in expected_units.iter().enumerate() {
        let down = &inputs[idx * 2];
        let up = &inputs[idx * 2 + 1];
        assert_eq!(down.r#type, INPUT_KEYBOARD);
        assert_eq!(up.r#type, INPUT_KEYBOARD);
        // SAFETY: `r#type == INPUT_KEYBOARD` selects the `ki` union field.
        let (ki_down, ki_up) = unsafe { (down.Anonymous.ki, up.Anonymous.ki) };
        assert_eq!(ki_down.wVk, 0);
        assert_eq!(ki_down.wScan, unit);
        assert_eq!(ki_down.dwFlags, KEYEVENTF_UNICODE);
        assert_eq!(ki_down.dwExtraInfo, VOICE_INJECTION_MARKER as usize);
        assert_eq!(ki_up.wVk, 0);
        assert_eq!(ki_up.wScan, unit);
        assert_eq!(ki_up.dwFlags, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP);
        assert_eq!(ki_up.dwExtraInfo, VOICE_INJECTION_MARKER as usize);
    }

    // Batch limit boundary (<= 20 UTF-16 code units).
    let max_bmp = "a".repeat(MAX_UTF16_UNITS_PER_BATCH);
    assert!(
        build_unicode_inputs(&max_bmp, VOICE_INJECTION_MARKER)
            .is_ok_and(|v| v.len() == MAX_UTF16_UNITS_PER_BATCH * 2)
    );
    let over_bmp = "a".repeat(MAX_UTF16_UNITS_PER_BATCH + 1);
    assert_eq!(
        build_unicode_inputs(&over_bmp, VOICE_INJECTION_MARKER).err(),
        Some(TextSinkError::UnicodeEmitFailed)
    );

    let max_surrogates = "😀".repeat(MAX_UTF16_UNITS_PER_BATCH / 2);
    assert!(
        build_unicode_inputs(&max_surrogates, VOICE_INJECTION_MARKER)
            .is_ok_and(|v| v.len() == MAX_UTF16_UNITS_PER_BATCH * 2)
    );
    let over_surrogates = "😀".repeat(MAX_UTF16_UNITS_PER_BATCH / 2 + 1);
    assert_eq!(
        build_unicode_inputs(&over_surrogates, VOICE_INJECTION_MARKER).err(),
        Some(TextSinkError::UnicodeEmitFailed)
    );
}

#[test]
fn build_unicode_inputs_rejects_control_chars_and_sink_disables_paste() {
    for bad in [
        "\0",
        "\x08",
        "\t",
        "\n",
        "\r",
        "\x1b",
        "\x7f",
        "\u{0085}",
        "hello\nworld",
    ] {
        assert_eq!(
            build_unicode_inputs(bad, VOICE_INJECTION_MARKER).err(),
            Some(TextSinkError::UnicodeEmitFailed)
        );
    }

    let mut sink = WindowsTextSink::new();
    assert_eq!(
        sink.trigger_paste(VOICE_INJECTION_MARKER),
        Err(TextSinkError::PasteTriggerFailed)
    );
    assert_eq!(sink.emit_unicode_batch("", VOICE_INJECTION_MARKER), Ok(()));
    assert_eq!(
        sink.emit_unicode_batch("bad\ttext", VOICE_INJECTION_MARKER),
        Err(TextSinkError::UnicodeEmitFailed)
    );
}

#[test]
fn system_state_probe_does_not_panic() {
    let mut probe = SystemStateProbe::new();
    let _first = probe.sample();
    let second = probe.sample();
    // No sleep occurred between back-to-back calls; do not assert a specific `locked` value
    // because headless/Session 0 environments may legitimately report `locked == true`.
    assert!(!second.slept);
}

#[test]
fn target_provider_constructs_and_fails_closed_without_foreground_window() {
    let pending = Arc::new(AtomicU64::new(3));
    let Ok(provider) = WindowsTargetProvider::new(Arc::new(DefaultAppPolicy), Arc::clone(&pending))
    else {
        panic!("WindowsTargetProvider::new must initialize COM MTA and IUIAutomation2");
    };

    let snap = provider.capture_snapshot(10);
    assert_eq!(snap.user_activity_epoch, 13);
    assert!(snap.security.accessibility_granted);
    assert_eq!(snap.security.secure_event_input, Some(false));
    assert_eq!(snap.security.macos_latin_input_source, None);

    if snap.window.is_none() {
        assert!(!snap.continuity.is_verifiable());
        assert!(snap.process.is_none());
        assert!(snap.focus.is_none());
        assert_ne!(evaluate_voice_target(&snap), TargetDecision::Allowed);
    }

    pending.fetch_add(2, Ordering::Release);
    let snap2 = provider.capture_snapshot(10);
    assert_eq!(snap2.user_activity_epoch, 15);

    let _mods = provider.active_modifiers();
}

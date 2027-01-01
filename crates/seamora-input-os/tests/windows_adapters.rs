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
    ALTGR_FAKE_LCTRL_SCAN, KeyStateTracker, native_key_event, native_key_event_with_layout,
};
use seamora_input_os::windows::emit::{
    MAX_UTF16_UNITS_PER_BATCH, WindowsTextSink, build_paste_inputs, build_unicode_inputs,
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
    assert!(fake_down.alt_gr_active);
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
    assert!(ralt_down.alt_gr_active);
    assert_eq!(
        hotkey.handle_key_event(ralt_down, false, &mut queue),
        HookCallbackDecision::PassThrough
    );
    assert!(queue.is_empty());

    // 3. Printable key 'E' (e.g. Euro sign) carries AltGr active flags.
    let e_down = native_key_event(&mut tracker, u32::from(b'E'), 0x12, 0, true, 0);
    assert!(e_down.modifiers.alt_gr);
    assert!(e_down.alt_gr_active);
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
    assert!(fake_up.alt_gr_active);

    let ralt_up = native_key_event(
        &mut tracker,
        u32::from(VK_RMENU),
        0x38,
        LLKHF_EXTENDED | LLKHF_UP,
        false,
        0,
    );
    assert_eq!(ralt_up.modifiers, ModifierState::NONE);
    assert!(!ralt_up.alt_gr_active);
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
    assert!(!plain_down.alt_gr_active);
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
    let paste_inputs = build_paste_inputs(VOICE_INJECTION_MARKER).expect("build Ctrl+V inputs");
    assert_eq!(paste_inputs.len(), 4);
    // SAFETY: Every element has `r#type == INPUT_KEYBOARD`, selecting the `ki` union field.
    let kis = unsafe {
        [
            paste_inputs[0].Anonymous.ki,
            paste_inputs[1].Anonymous.ki,
            paste_inputs[2].Anonymous.ki,
            paste_inputs[3].Anonymous.ki,
        ]
    };
    assert_eq!(kis[0].wVk, VK_LCONTROL);
    assert_eq!(kis[0].dwFlags, 0);
    assert_eq!(kis[1].wVk, u16::from(b'V'));
    assert_eq!(kis[1].dwFlags, 0);
    assert_eq!(kis[2].wVk, u16::from(b'V'));
    assert_eq!(kis[2].dwFlags, KEYEVENTF_KEYUP);
    assert_eq!(kis[3].wVk, VK_LCONTROL);
    assert_eq!(kis[3].dwFlags, KEYEVENTF_KEYUP);
    for ki in &kis {
        assert_eq!(ki.dwExtraInfo, VOICE_INJECTION_MARKER as usize);
    }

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

#[test]
fn composition_range_query_distinguishes_empty_s_ok_null_from_negative_hresults() {
    use seamora_input_os::windows::target::{CompositionRangeQuery, CompositionRangeStatus};
    use windows::Win32::Foundation::{E_ACCESSDENIED, E_FAIL};

    // windows 0.101 `from_abi(NULL)` produces `Error::empty()` whose `.code()` is `HRESULT(0)` (S_OK).
    let empty_q = CompositionRangeQuery::from_com_result(Err(windows::core::Error::empty()));
    assert!(matches!(empty_q, CompositionRangeQuery::Empty));
    assert_eq!(empty_q.to_status(), CompositionRangeStatus::Empty);

    let fail_q =
        CompositionRangeQuery::from_com_result(Err(windows::core::Error::from_hresult(E_FAIL)));
    assert!(matches!(fail_q, CompositionRangeQuery::Failed(hr) if hr == E_FAIL));
    assert_eq!(fail_q.to_status(), CompositionRangeStatus::Failed(E_FAIL.0));

    let denied_q = CompositionRangeQuery::from_com_result(Err(windows::core::Error::from_hresult(
        E_ACCESSDENIED,
    )));
    assert!(matches!(denied_q, CompositionRangeQuery::Failed(hr) if hr == E_ACCESSDENIED));
    assert_eq!(
        denied_q.to_status(),
        CompositionRangeStatus::Failed(E_ACCESSDENIED.0)
    );
}

#[test]
fn eu_layout_physical_ctrl_alt_and_ralt_set_alt_gr_active_while_preserving_rshift_and_rctrl() {
    let mut tracker = KeyStateTracker::with_layout_alt_gr(true);

    // Solo RightShift and solo RightCtrl on DE/FR/PT-BR MUST NOT report alt_gr_active.
    let rshift_down =
        native_key_event_with_layout(&mut tracker, u32::from(VK_RSHIFT), 0x36, 0, true, 0, true);
    assert!(!rshift_down.alt_gr_active);
    let _ = native_key_event_with_layout(
        &mut tracker,
        u32::from(VK_RSHIFT),
        0x36,
        LLKHF_UP,
        false,
        0,
        true,
    );

    let rctrl_down = native_key_event_with_layout(
        &mut tracker,
        u32::from(VK_RCONTROL),
        0x1D,
        LLKHF_EXTENDED,
        true,
        0,
        true,
    );
    assert!(!rctrl_down.alt_gr_active);
    let _ = native_key_event_with_layout(
        &mut tracker,
        u32::from(VK_RCONTROL),
        0x1D,
        LLKHF_EXTENDED | LLKHF_UP,
        false,
        0,
        true,
    );

    // Physical LeftCtrl + LeftAlt + 'Q' ('@' on DE) on `layout_has_alt_gr = true` sets `alt_gr_active`.
    let lctrl =
        native_key_event_with_layout(&mut tracker, u32::from(VK_LCONTROL), 0x1D, 0, true, 0, true);
    assert!(!lctrl.alt_gr_active);
    let lalt =
        native_key_event_with_layout(&mut tracker, u32::from(VK_LMENU), 0x38, 0, true, 0, true);
    assert!(lalt.alt_gr_active);
    let q_down =
        native_key_event_with_layout(&mut tracker, u32::from(b'Q'), 0x10, 0, true, 0, true);
    assert!(q_down.alt_gr_active);
}

#[test]
fn sf01_target_provider_constructed_on_sta_thread_uses_dedicated_mta_worker() {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

    let join = std::thread::spawn(|| {
        // Enter STA on this thread so `CoInitializeEx(..., COINIT_MULTITHREADED)` returns
        // `RPC_E_CHANGED_MODE`. `WindowsTargetProvider::new` must NOT run UIA on STA and must
        // route probes to a dedicated MTA worker thread cleanly.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        assert!(hr.is_ok());

        let pending = Arc::new(AtomicU64::new(7));
        let provider = WindowsTargetProvider::new(Arc::new(DefaultAppPolicy), Arc::clone(&pending))
            .expect("STA caller should spawn dedicated MTA worker cleanly");
        let snap = provider.capture_snapshot(10);
        assert_eq!(snap.user_activity_epoch, 17);
        drop(provider);

        unsafe {
            CoUninitialize();
        }
    });
    join.join().expect("STA worker thread must succeed");
}

#[test]
fn mf02_windows_clipboard_backend_owner_hwnd_privacy_markers_and_post_empty_rollback() {
    use seamora_host_policy::clipboard::{
        ClipboardBackend, ClipboardBackupError, ClipboardRestoreStatus, ClipboardSnapshot,
        ClipboardVersion, ClipboardWriteError, TRANSACTION_MARKER_FORMAT_WINDOWS,
    };
    use seamora_input_os::windows::clipboard::WindowsClipboardBackend;
    use std::cell::Cell;
    use std::ptr;
    use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, GetLastError, GlobalFree, HWND};
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardFormatNameW,
        GetClipboardSequenceNumber, OpenClipboard, SetClipboardData,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
    };
    use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, HWND_MESSAGE,
    };

    const CF_LOCALE_FMT: u32 = 16;

    enum InitialClipboardState {
        /// Pre-test clipboard was empty (`0` formats) at the recorded sequence number.
        WasEmpty(ClipboardVersion),
        /// Pre-test clipboard was backed up losslessly before any destructive step.
        BackedUp(ClipboardSnapshot),
    }

    impl InitialClipboardState {
        fn initial_version(&self) -> ClipboardVersion {
            match self {
                Self::WasEmpty(ver) => *ver,
                Self::BackedUp(snap) => snap.version,
            }
        }
    }

    /// Dedicated message-only HWND + version-tracked RAII clipboard cleanup guard (`MF-02A`):
    /// - NEVER swallows backup failures into `None` before mutating the clipboard.
    /// - Tracks the exact `test_owned_version` created by each test step and ONLY restores/clears
    ///   in `Drop` when the live clipboard sequence number STILL equals `test_owned_version`
    ///   (never clobbering user/app copies that happened concurrently).
    struct WinClipboardTestHarness {
        hwnd: HWND,
        initial_state: InitialClipboardState,
        test_owned_version: Cell<Option<ClipboardVersion>>,
    }

    impl WinClipboardTestHarness {
        fn try_new_or_skip() -> Option<Self> {
            // Distinguish headless Session-0 / missing `WINSTA_ACCESSCLIPBOARD` from real bugs.
            if unsafe { GetClipboardSequenceNumber() } == 0 {
                eprintln!(
                    "SKIP: Windows window station lacks WINSTA_ACCESSCLIPBOARD (GetClipboardSequenceNumber == 0)"
                );
                return None;
            }

            let mut static_cls: Vec<u16> = "STATIC".encode_utf16().collect();
            static_cls.push(0);
            let hinst = unsafe { GetModuleHandleW(ptr::null()) };
            let hwnd = unsafe {
                CreateWindowExW(
                    0,
                    static_cls.as_ptr(),
                    ptr::null(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    ptr::null_mut(),
                    hinst,
                    ptr::null_mut(),
                )
            };
            assert!(
                !hwnd.is_null(),
                "CreateWindowExW(HWND_MESSAGE) failed with os_err={}",
                unsafe { GetLastError() }
            );

            if unsafe { OpenClipboard(hwnd) } == 0 {
                let err = unsafe { GetLastError() };
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                if err == ERROR_ACCESS_DENIED {
                    eprintln!(
                        "SKIP: OpenClipboard denied by headless/locked desktop station (ERROR_ACCESS_DENIED)"
                    );
                    return None;
                }
                panic!("OpenClipboard(HWND_MESSAGE) failed unexpectedly with os_err={err}");
            }
            unsafe {
                CloseClipboard();
            }

            // Back up existing clipboard BEFORE any destructive operation; NEVER turn `Err` into
            // `None` and proceed to `EmptyClipboard()`!
            let probe_backend = WindowsClipboardBackend::new();
            let initial_state = match probe_backend.backup_all_formats(4 * 1024 * 1024) {
                Ok(snap) if snap.items.is_empty() => InitialClipboardState::WasEmpty(snap.version),
                Ok(snap) => InitialClipboardState::BackedUp(snap),
                Err(
                    err @ (ClipboardBackupError::ConcealedFormat
                    | ClipboardBackupError::UnpreservableFormat
                    | ClipboardBackupError::SizeLimitExceeded),
                ) => {
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                    eprintln!(
                        "SKIP: refusing destructive Windows clipboard test because host clipboard currently holds {err:?}"
                    );
                    return None;
                }
                Err(ClipboardBackupError::ReadFailed) => {
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                    panic!(
                        "initial WindowsClipboardBackend::backup_all_formats failed with ReadFailed"
                    );
                }
            };

            Some(Self {
                hwnd,
                initial_state,
                test_owned_version: Cell::new(None),
            })
        }

        fn initial_version(&self) -> ClipboardVersion {
            self.initial_state.initial_version()
        }

        fn record_test_owned_version(&self, version: ClipboardVersion) {
            self.test_owned_version.set(Some(version));
        }

        /// Seed normal user clipboard content (`CF_UNICODETEXT` + `CF_LOCALE`, NO privacy markers)
        /// ONLY if `GetClipboardSequenceNumber()` inside `OpenClipboard` still equals
        /// `expected_initial_ver`, and record `test_owned_version` BEFORE `CloseClipboard()`.
        fn seed_plain_user_text_and_locale(
            &self,
            expected_initial_ver: ClipboardVersion,
            text: &str,
            lcid: u32,
        ) -> Option<ClipboardVersion> {
            let mut units: Vec<u16> = text.encode_utf16().collect();
            units.push(0);
            let text_bytes_len = units.len() * std::mem::size_of::<u16>();

            let h_text = unsafe { GlobalAlloc(GMEM_MOVEABLE, text_bytes_len) };
            assert!(!h_text.is_null(), "GlobalAlloc for seed text failed");
            let p_text = unsafe { GlobalLock(h_text) };
            assert!(!p_text.is_null(), "GlobalLock for seed text failed");
            unsafe {
                ptr::copy_nonoverlapping(
                    units.as_ptr().cast::<u8>(),
                    p_text.cast::<u8>(),
                    text_bytes_len,
                );
                GlobalUnlock(h_text);
            }

            let lcid_bytes = lcid.to_le_bytes();
            let h_locale = unsafe { GlobalAlloc(GMEM_MOVEABLE, lcid_bytes.len()) };
            assert!(!h_locale.is_null(), "GlobalAlloc for seed locale failed");
            let p_locale = unsafe { GlobalLock(h_locale) };
            assert!(!p_locale.is_null(), "GlobalLock for seed locale failed");
            unsafe {
                ptr::copy_nonoverlapping(
                    lcid_bytes.as_ptr(),
                    p_locale.cast::<u8>(),
                    lcid_bytes.len(),
                );
                GlobalUnlock(h_locale);
            }

            assert_ne!(
                unsafe { OpenClipboard(self.hwnd) },
                0,
                "OpenClipboard for user seed must succeed"
            );
            // Verify inside the `OpenClipboard` critical section that no user/app copy raced
            // between `backup_all_formats` (`initial_seq`) and `EmptyClipboard()`.
            let pre_seed_seq = u64::from(unsafe { GetClipboardSequenceNumber() });
            if pre_seed_seq == 0 || ClipboardVersion(pre_seed_seq) != expected_initial_ver {
                unsafe {
                    GlobalFree(h_text);
                    GlobalFree(h_locale);
                    CloseClipboard();
                }
                eprintln!(
                    "SKIP: Windows clipboard changed concurrently before destructive seed (expected {:?}, got seq={pre_seed_seq})",
                    expected_initial_ver
                );
                return None;
            }
            assert_ne!(
                unsafe { EmptyClipboard() },
                0,
                "EmptyClipboard must succeed"
            );
            let r1 = unsafe { SetClipboardData(u32::from(CF_UNICODETEXT), h_text) };
            if r1.is_null() {
                unsafe {
                    GlobalFree(h_text);
                    GlobalFree(h_locale);
                    CloseClipboard();
                }
                panic!("SetClipboardData(CF_UNICODETEXT) failed");
            }
            let r2 = unsafe { SetClipboardData(CF_LOCALE_FMT, h_locale) };
            if r2.is_null() {
                unsafe {
                    GlobalFree(h_locale);
                    CloseClipboard();
                }
                panic!("SetClipboardData(CF_LOCALE) failed");
            }
            // Read `GetClipboardSequenceNumber()` BEFORE `CloseClipboard()` inside the critical
            // section so `test_owned_version` never captures a post-close external copy.
            let seq = unsafe { GetClipboardSequenceNumber() };
            assert_ne!(
                seq, 0,
                "GetClipboardSequenceNumber inside OpenClipboard must be non-zero"
            );
            let ver = ClipboardVersion(u64::from(seq));
            self.record_test_owned_version(ver);
            unsafe {
                CloseClipboard();
            }
            Some(ver)
        }

        /// Enumerate raw Win32 clipboard format IDs/names in exact clipboard order (`MF-02A`).
        fn read_raw_format_sequence(&self) -> Vec<(u32, String)> {
            assert_ne!(unsafe { OpenClipboard(ptr::null_mut()) }, 0);
            let mut out = Vec::new();
            let mut cur = 0u32;
            loop {
                cur = unsafe { EnumClipboardFormats(cur) };
                if cur == 0 {
                    break;
                }
                let name = if cur >= 0xC000 {
                    let mut buf = [0u16; 256];
                    let len =
                        unsafe { GetClipboardFormatNameW(cur, buf.as_mut_ptr(), buf.len() as i32) };
                    if len > 0 {
                        String::from_utf16_lossy(&buf[..(len as usize)])
                    } else {
                        String::new()
                    }
                } else {
                    format!("#std:{cur}")
                };
                out.push((cur, name));
            }
            unsafe {
                CloseClipboard();
            }
            out
        }
    }

    impl Drop for WinClipboardTestHarness {
        fn drop(&mut self) {
            // MF-02A: ONLY restore or clear if the live clipboard version STILL equals the exact
            // `test_owned_version` written by this test (0 risk of clobbering concurrent user copies).
            if let Some(owned_ver) = self.test_owned_version.get() {
                match &self.initial_state {
                    InitialClipboardState::BackedUp(snap) => {
                        let mut restorer = WindowsClipboardBackend::new();
                        let _ = restorer.restore_if_version(owned_ver, snap);
                    }
                    InitialClipboardState::WasEmpty(_) => {
                        if unsafe { OpenClipboard(self.hwnd) } != 0 {
                            let cur_seq = u64::from(unsafe { GetClipboardSequenceNumber() });
                            if cur_seq != 0 && ClipboardVersion(cur_seq) == owned_ver {
                                unsafe {
                                    let _ = EmptyClipboard();
                                }
                            }
                            unsafe {
                                CloseClipboard();
                            }
                        }
                    }
                }
            }
            if !self.hwnd.is_null() {
                unsafe {
                    let _ = DestroyWindow(self.hwnd);
                }
            }
        }
    }

    let Some(harness) = WinClipboardTestHarness::try_new_or_skip() else {
        return;
    };

    let mut backend = WindowsClipboardBackend::new();

    // 1. Seed normal user text + CF_LOCALE WITHOUT privacy markers (`MF-02A`) only if the
    //    pre-test `initial_version` (`WasEmpty(seq)` or `BackedUp(snap.version)`) is still current,
    //    then back up.
    let Some(seeded_ver) =
        harness.seed_plain_user_text_and_locale(harness.initial_version(), "baseline-win", 0x042A)
    else {
        return;
    };
    let baseline_snap = backend
        .backup_all_formats(4 * 1024 * 1024)
        .expect("normal user clipboard without privacy markers must back up cleanly");
    assert_eq!(baseline_snap.version, seeded_ver);
    assert!(
        baseline_snap
            .items
            .iter()
            .any(|i| i.format_id == "#std:16" && i.bytes == 0x042Au32.to_le_bytes()),
        "CF_LOCALE must be backed up byte-for-byte"
    );

    // 2. Write guarded transaction (NO silent `return` on error!) and inspect raw Win32 metadata
    //    separately to confirm all privacy markers + tx token were written BEFORE CF_UNICODETEXT.
    let tx = backend
        .write_transaction_with_rollback(
            baseline_snap.version,
            "voice\nmultiline",
            "seamora.voice.tx.wincheck",
            &baseline_snap,
        )
        .expect("write_transaction_with_rollback with HWND_MESSAGE owner must succeed");
    assert!(
        backend
            .verify_transaction(&tx)
            .expect("verify_transaction must succeed")
    );
    harness.record_test_owned_version(tx.version);

    let raw_seq = harness.read_raw_format_sequence();
    let find_pos = |target: &str| raw_seq.iter().position(|(_, n)| n == target);
    let excl_pos =
        find_pos("ExcludeClipboardContentFromMonitorProcessing").expect("ExcludeMonitor present");
    let hist_pos =
        find_pos("CanIncludeInClipboardHistory").expect("CanIncludeInClipboardHistory present");
    let cloud_pos =
        find_pos("CanUploadToCloudClipboard").expect("CanUploadToCloudClipboard present");
    let ignore_pos = find_pos("Clipboard Viewer Ignore").expect("Viewer Ignore present");
    let tx_pos = find_pos(TRANSACTION_MARKER_FORMAT_WINDOWS).expect("tx marker present");
    let text_pos = raw_seq
        .iter()
        .position(|(id, _)| *id == u32::from(CF_UNICODETEXT))
        .expect("CF_UNICODETEXT present");
    assert!(excl_pos < text_pos && hist_pos < text_pos && cloud_pos < text_pos);
    assert!(ignore_pos < text_pos && tx_pos < text_pos);

    // 3. Restore original user clipboard (`CF_UNICODETEXT` + `CF_LOCALE`) and verify clean state.
    assert_eq!(
        backend.restore_if_transaction(&tx, &baseline_snap),
        ClipboardRestoreStatus::Restored
    );
    let restored_snap = backend
        .backup_all_formats(4 * 1024 * 1024)
        .expect("restored user clipboard must back up without concealed markers");
    assert_eq!(restored_snap.items, baseline_snap.items);
    harness.record_test_owned_version(restored_snap.version);

    // 4. Inject post-`EmptyClipboard()` failure -> verify atomic same-session rollback!
    backend.arm_fail_after_empty_for_test();
    let err = backend
        .write_transaction_with_rollback(
            restored_snap.version,
            "should-not-stick",
            "seamora.voice.tx.winrollback",
            &restored_snap,
        )
        .expect_err("injected post-empty failure must return WriteFailedRolledBack");
    assert_eq!(err, ClipboardWriteError::WriteFailedRolledBack);

    let after_rollback = backend
        .backup_all_formats(4 * 1024 * 1024)
        .expect("rolled-back clipboard must remain readable and free of privacy markers");
    assert_eq!(after_rollback.items, baseline_snap.items);
    harness.record_test_owned_version(after_rollback.version);
}

use std::sync::Arc;

use seamora_input_os::{
    EventMarkerKind, KEYBOARD_INJECTION_MARKER, MarkedEventDisposition, VOICE_INJECTION_MARKER,
    VoiceResetSignal, WINDOWS_ES_PASSWORD, classify_event_marker, classify_macos_hook_event,
    classify_macos_user_data, classify_windows_extra_info, classify_windows_hook_event,
    is_classic_edit_class, is_classic_password_style, is_password_capable_edit_class,
    is_password_capable_edit_style,
};

#[test]
fn keyboard_and_voice_markers_are_distinct_and_never_authorize_actions() {
    assert_eq!(KEYBOARD_INJECTION_MARKER, 0x534D_4B59);
    assert_eq!(VOICE_INJECTION_MARKER, 0x534D_5643);
    assert_ne!(KEYBOARD_INJECTION_MARKER, VOICE_INJECTION_MARKER);

    let none = classify_event_marker(0);
    let other = classify_event_marker(0xDEAD_BEEF);
    let keyboard = classify_event_marker(KEYBOARD_INJECTION_MARKER);
    let voice = classify_event_marker(VOICE_INJECTION_MARKER);

    assert_eq!(none, EventMarkerKind::None);
    assert_eq!(other, EventMarkerKind::None);
    assert_eq!(keyboard, EventMarkerKind::Keyboard);
    assert_eq!(voice, EventMarkerKind::Voice);

    assert!(keyboard.is_keyboard());
    assert!(!keyboard.is_voice());
    assert!(keyboard.is_internal_synthetic());
    assert!(!keyboard.requires_word_reset());

    assert!(voice.is_voice());
    assert!(!voice.is_keyboard());
    assert!(voice.is_internal_synthetic());
    assert!(voice.requires_word_reset());

    assert!(!none.is_internal_synthetic());
    assert!(!none.requires_word_reset());

    // Security invariant: no marker can ever authorize an action.
    for kind in [
        EventMarkerKind::None,
        EventMarkerKind::Keyboard,
        EventMarkerKind::Voice,
    ] {
        assert!(!kind.can_authorize_action());
    }

    // Platform width / sign conversions.
    assert_eq!(
        classify_macos_user_data(KEYBOARD_INJECTION_MARKER as i64),
        EventMarkerKind::Keyboard
    );
    assert_eq!(
        classify_macos_user_data(VOICE_INJECTION_MARKER as i64),
        EventMarkerKind::Voice
    );
    assert_eq!(classify_macos_user_data(-1), EventMarkerKind::None);
    assert_eq!(
        classify_windows_extra_info(KEYBOARD_INJECTION_MARKER as usize),
        EventMarkerKind::Keyboard
    );
    assert_eq!(
        classify_windows_extra_info(VOICE_INJECTION_MARKER as usize),
        EventMarkerKind::Voice
    );
    assert_eq!(classify_windows_extra_info(0), EventMarkerKind::None);
}

#[test]
fn macos_hook_event_classification_separates_voice_from_keyboard() {
    // Voice marker always resets word and never authorizes, even on a shared private event source.
    assert_eq!(
        classify_macos_hook_event(VOICE_INJECTION_MARKER as i64, 42, 42),
        MarkedEventDisposition::PassThroughResetWord
    );
    assert_eq!(
        classify_macos_hook_event(VOICE_INJECTION_MARKER as i64, 0, -1),
        MarkedEventDisposition::PassThroughResetWord
    );

    // Keyboard marker keeps the active word.
    assert_eq!(
        classify_macos_hook_event(KEYBOARD_INJECTION_MARKER as i64, 0, 42),
        MarkedEventDisposition::PassThroughKeepWord
    );

    // Unmarked event from CakCak's own private source (> 1) keeps the active word.
    assert_eq!(
        classify_macos_hook_event(0, 42, 42),
        MarkedEventDisposition::PassThroughKeepWord
    );
    // Source IDs <= 1 (e.g. HIDSystemState/CombinedSessionState/fallback) are real events.
    assert_eq!(
        classify_macos_hook_event(0, 1, 1),
        MarkedEventDisposition::ProcessRealKey
    );
    assert_eq!(
        classify_macos_hook_event(0, 0, 42),
        MarkedEventDisposition::ProcessRealKey
    );
    assert_eq!(
        classify_macos_hook_event(-1, 0, 42),
        MarkedEventDisposition::ProcessRealKey
    );

    for disp in [
        MarkedEventDisposition::ProcessRealKey,
        MarkedEventDisposition::PassThroughKeepWord,
        MarkedEventDisposition::PassThroughResetWord,
    ] {
        assert!(!disp.authorizes_action());
    }
}

#[test]
fn windows_hook_event_classification_separates_voice_from_keyboard() {
    // Voice marker always triggers word reset and passes through, regardless of injected/press flags.
    for is_injected in [false, true] {
        for is_press in [false, true] {
            assert_eq!(
                classify_windows_hook_event(is_injected, VOICE_INJECTION_MARKER as usize, is_press),
                MarkedEventDisposition::PassThroughResetWord
            );
        }
    }

    // Keyboard marker only suppresses re-processing when Windows also marked LLKHF_INJECTED.
    assert_eq!(
        classify_windows_hook_event(true, KEYBOARD_INJECTION_MARKER as usize, true),
        MarkedEventDisposition::PassThroughKeepWord
    );
    assert_eq!(
        classify_windows_hook_event(true, KEYBOARD_INJECTION_MARKER as usize, false),
        MarkedEventDisposition::PassThroughKeepWord
    );
    assert_eq!(
        classify_windows_hook_event(false, KEYBOARD_INJECTION_MARKER as usize, true),
        MarkedEventDisposition::ProcessRealKey
    );

    // Third-party injected press resets word; third-party injected release passes through.
    assert_eq!(
        classify_windows_hook_event(true, 0, true),
        MarkedEventDisposition::PassThroughResetWord
    );
    assert_eq!(
        classify_windows_hook_event(true, 0, false),
        MarkedEventDisposition::PassThroughKeepWord
    );

    // Normal physical key event proceeds to HookProcessor.
    assert_eq!(
        classify_windows_hook_event(false, 0, true),
        MarkedEventDisposition::ProcessRealKey
    );
}

#[test]
fn voice_reset_signal_arms_across_threads_and_consumes_once() {
    let signal = Arc::new(VoiceResetSignal::new());
    assert!(!signal.is_pending());
    assert!(!signal.take_pending());

    let producer = Arc::clone(&signal);
    std::thread::spawn(move || {
        producer.request_reset();
        producer.request_reset();
    })
    .join()
    .unwrap();

    assert!(signal.is_pending());
    assert!(signal.take_pending());
    assert!(!signal.is_pending());
    assert!(!signal.take_pending());
}

#[test]
fn windows_classic_password_style_matches_edit_and_richedit_only() {
    assert_eq!(WINDOWS_ES_PASSWORD, 0x20);

    assert!(is_classic_edit_class("Edit"));
    assert!(is_classic_edit_class("edit"));
    assert!(is_classic_edit_class("RichEdit20W"));
    assert!(is_classic_edit_class("RICHEDIT50W"));
    assert!(!is_classic_edit_class("Chrome_WidgetWin_1"));
    assert!(!is_classic_edit_class("Static"));
    assert!(!is_classic_edit_class(""));

    assert!(is_classic_password_style("Edit", WINDOWS_ES_PASSWORD));
    assert!(is_classic_password_style(
        "RichEdit20W",
        0x5000_0000 | WINDOWS_ES_PASSWORD
    ));
    assert!(!is_classic_password_style("Edit", 0x5000_0000));
    assert!(!is_classic_password_style("RichEdit20W", 0));
    assert!(!is_classic_password_style(
        "Chrome_WidgetWin_1",
        WINDOWS_ES_PASSWORD
    ));
    assert!(!is_classic_password_style("", WINDOWS_ES_PASSWORD));
}

#[test]
fn windows_password_capable_edit_class_covers_superclassed_edits_without_false_positives() {
    // Classic edits
    assert!(is_password_capable_edit_class("Edit"));
    assert!(is_password_capable_edit_class("RichEdit20W"));
    assert!(is_password_capable_edit_class("RICHEDIT50W"));

    // Superclassed Win32 edits (WinForms, VB6, Delphi)
    assert!(is_password_capable_edit_class(
        "WindowsForms10.EDIT.app.0.141b42a_r7_ad1"
    ));
    assert!(is_password_capable_edit_class("ThunderRT6TextBox"));
    assert!(is_password_capable_edit_class("ThunderTextBox"));
    assert!(is_password_capable_edit_class("TEdit"));
    assert!(is_password_capable_edit_class("TMaskEdit"));

    // Must NOT widen `is_classic_edit_class` (delivery-mode heuristics stay intact).
    assert!(!is_classic_edit_class(
        "WindowsForms10.EDIT.app.0.141b42a_r7_ad1"
    ));
    assert!(!is_classic_edit_class("ThunderRT6TextBox"));
    assert!(!is_classic_edit_class("TEdit"));

    // Non-edit controls that reuse style bit 0x20 for unrelated flags must never match.
    for cls in [
        "Button",
        "ListBox",
        "ComboBox",
        "Static",
        "Chrome_WidgetWin_1",
        "VFP766000000",
        "WindowsForms10.Window.8.app.0.141b42a_r7_ad1",
        "",
    ] {
        assert!(
            !is_password_capable_edit_class(cls),
            "unexpected match for {cls}"
        );
        assert!(
            !is_password_capable_edit_style(cls, WINDOWS_ES_PASSWORD),
            "unexpected password style match for {cls}"
        );
    }

    assert!(is_password_capable_edit_style(
        "WindowsForms10.EDIT.app.0.141b42a_r7_ad1",
        0x5601_0000 | WINDOWS_ES_PASSWORD
    ));
    assert!(!is_password_capable_edit_style(
        "WindowsForms10.EDIT.app.0.141b42a_r7_ad1",
        0x5601_0000
    ));
    assert!(is_password_capable_edit_style(
        "ThunderRT6TextBox",
        WINDOWS_ES_PASSWORD
    ));
    assert!(is_password_capable_edit_style("TEdit", WINDOWS_ES_PASSWORD));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_secure_input_primitive_is_callable() {
    let _active: bool = seamora_input_os::macos::is_secure_event_input_enabled();
}

#[test]
fn windows_ime_three_state_com_classifier_distinguishes_active_empty_and_failed() {
    use seamora_input_os::ime_policy::CompositionRangeStatus;

    const S_OK_HR: i32 = 0;
    const S_FALSE_HR: i32 = 1;
    const E_FAIL_HR: i32 = -2147467259; // 0x80004005
    const E_ACCESSDENIED_HR: i32 = -2147024891; // 0x80070005

    // Non-null range pointer with S_OK -> Active.
    assert_eq!(
        CompositionRangeStatus::from_raw_com_outcome(true, S_OK_HR),
        CompositionRangeStatus::Active
    );

    // NULL range pointer with S_OK / S_FALSE (windows 0.101 Error::empty()) -> Empty.
    assert_eq!(
        CompositionRangeStatus::from_raw_com_outcome(false, S_OK_HR),
        CompositionRangeStatus::Empty
    );
    assert_eq!(
        CompositionRangeStatus::from_raw_com_outcome(false, S_FALSE_HR),
        CompositionRangeStatus::Empty
    );

    // Negative HRESULTs NEVER collapse into Empty.
    assert_eq!(
        CompositionRangeStatus::from_raw_com_outcome(false, E_FAIL_HR),
        CompositionRangeStatus::Failed(E_FAIL_HR)
    );
    assert_eq!(
        CompositionRangeStatus::from_raw_com_outcome(true, E_ACCESSDENIED_HR),
        CompositionRangeStatus::Failed(E_ACCESSDENIED_HR)
    );
}

#[test]
fn resolve_windows_ime_state_covers_all_five_fail_closed_decision_table_rows() {
    use seamora_host_policy::target::{ContinuityConfidence, ImeCompositionState};
    use seamora_input_os::ime_policy::{
        CompositionRangeStatus, TextEditCompositionProbe, WindowsImeOpenStatus,
        resolve_windows_ime_state,
    };

    const E_FAIL_HR: i32 = -2147467259;
    const E_ACCESSDENIED_HR: i32 = -2147024891;

    let both_empty = TextEditCompositionProbe::Ranges {
        active_composition: CompositionRangeStatus::Empty,
        conversion_target: CompositionRangeStatus::Empty,
    };

    // Row 1: open_status == 0 (Closed / NotImeCapable) and no Active signal -> Inactive.
    for cont in [
        ContinuityConfidence::VerifiedEditor,
        ContinuityConfidence::CoarseContainer,
        ContinuityConfidence::Unverifiable,
    ] {
        assert_eq!(
            resolve_windows_ime_state(
                WindowsImeOpenStatus::NotImeCapable,
                TextEditCompositionProbe::NotQueried,
                cont,
            ),
            ImeCompositionState::Inactive
        );
        assert_eq!(
            resolve_windows_ime_state(
                WindowsImeOpenStatus::Closed,
                TextEditCompositionProbe::Unsupported,
                cont,
            ),
            ImeCompositionState::Inactive
        );
        assert_eq!(
            resolve_windows_ime_state(WindowsImeOpenStatus::Closed, both_empty, cont),
            ImeCompositionState::Inactive
        );
    }

    // Row 2: open_status != 0 (Open) + BOTH ranges Empty (S_OK + NULL) + VerifiedEditor -> Inactive.
    assert_eq!(
        resolve_windows_ime_state(
            WindowsImeOpenStatus::Open,
            both_empty,
            ContinuityConfidence::VerifiedEditor,
        ),
        ImeCompositionState::Inactive
    );

    // Row 2 negative check: Open + both Empty on CoarseContainer / Unverifiable MUST fail closed.
    assert_eq!(
        resolve_windows_ime_state(
            WindowsImeOpenStatus::Open,
            both_empty,
            ContinuityConfidence::CoarseContainer,
        ),
        ImeCompositionState::Unknown
    );
    assert_eq!(
        resolve_windows_ime_state(
            WindowsImeOpenStatus::Open,
            both_empty,
            ContinuityConfidence::Unverifiable,
        ),
        ImeCompositionState::Unknown
    );

    // Row 3: Any Active range (GetActiveComposition or GetConversionTarget, including Hangul
    // syllable composition or TSF preedit even if open_status == 0) -> Composing (Hold).
    for probe in [
        TextEditCompositionProbe::Ranges {
            active_composition: CompositionRangeStatus::Active,
            conversion_target: CompositionRangeStatus::Empty,
        },
        TextEditCompositionProbe::Ranges {
            active_composition: CompositionRangeStatus::Empty,
            conversion_target: CompositionRangeStatus::Active,
        },
        TextEditCompositionProbe::Ranges {
            active_composition: CompositionRangeStatus::Active,
            conversion_target: CompositionRangeStatus::Active,
        },
        TextEditCompositionProbe::Ranges {
            active_composition: CompositionRangeStatus::Active,
            conversion_target: CompositionRangeStatus::Failed(E_FAIL_HR),
        },
    ] {
        for open in [
            WindowsImeOpenStatus::Closed,
            WindowsImeOpenStatus::Open,
            WindowsImeOpenStatus::ProbeFailed,
        ] {
            for cont in [
                ContinuityConfidence::VerifiedEditor,
                ContinuityConfidence::CoarseContainer,
                ContinuityConfidence::Unverifiable,
            ] {
                assert_eq!(
                    resolve_windows_ime_state(open, probe, cont),
                    ImeCompositionState::Composing
                );
            }
        }
    }

    // Row 4: open_status != 0 + no TextEditPattern (Unsupported / NotQueried) -> Unknown (Hold),
    // even on VerifiedEditor (classic Win32 fallback) or CoarseContainer.
    for probe in [
        TextEditCompositionProbe::Unsupported,
        TextEditCompositionProbe::NotQueried,
    ] {
        for cont in [
            ContinuityConfidence::VerifiedEditor,
            ContinuityConfidence::CoarseContainer,
            ContinuityConfidence::Unverifiable,
        ] {
            assert_eq!(
                resolve_windows_ime_state(WindowsImeOpenStatus::Open, probe, cont),
                ImeCompositionState::Unknown
            );
        }
    }

    // Row 5: Any Failed(hr), PatternQueryFailed, or SendMessageTimeoutW ProbeFailed -> Unknown (Hold).
    for open in [
        WindowsImeOpenStatus::NotImeCapable,
        WindowsImeOpenStatus::Closed,
        WindowsImeOpenStatus::Open,
        WindowsImeOpenStatus::ProbeFailed,
    ] {
        for failed_probe in [
            TextEditCompositionProbe::PatternQueryFailed(E_ACCESSDENIED_HR),
            TextEditCompositionProbe::Ranges {
                active_composition: CompositionRangeStatus::Failed(E_FAIL_HR),
                conversion_target: CompositionRangeStatus::Empty,
            },
            TextEditCompositionProbe::Ranges {
                active_composition: CompositionRangeStatus::Empty,
                conversion_target: CompositionRangeStatus::Failed(E_ACCESSDENIED_HR),
            },
        ] {
            assert_eq!(
                resolve_windows_ime_state(open, failed_probe, ContinuityConfidence::VerifiedEditor),
                ImeCompositionState::Unknown
            );
        }
    }
    assert_eq!(
        resolve_windows_ime_state(
            WindowsImeOpenStatus::ProbeFailed,
            both_empty,
            ContinuityConfidence::VerifiedEditor,
        ),
        ImeCompositionState::Unknown
    );
}

#[test]
fn layout_alt_gr_cache_hot_switches_us_vs_eu_caches_hkls_and_fails_safe_on_unknown() {
    use seamora_input_os::layout_policy::{LayoutAltGrCache, classify_to_unicode_alt_gr_output};
    use std::sync::atomic::Ordering;

    const HKL_US: isize = 0x0409_0409;
    const HKL_DE: isize = 0x0407_0407;
    const HKL_FR: isize = 0x040C_040C;
    const HKL_PT_BR: isize = 0x0416_0416;

    // 1. ToUnicodeEx classifier:
    // - rc == 0 -> false
    // - rc < 0 (AltGr dead key like '~' on PT-BR/FR) -> true
    // - VK_SPACE (0x20) producing plain ' ' -> false, producing NBSP (U+00A0) -> true
    // - Control chars (0x01..0x1F, 0x7F) -> false
    // - '@', '€', '{', '}', '[', ']', '\', '~' -> true
    assert!(!classify_to_unicode_alt_gr_output(0x51, 0, &[0; 4]));
    assert!(classify_to_unicode_alt_gr_output(
        0xBB,
        -1,
        &[b'~' as u16, 0]
    ));
    assert!(!classify_to_unicode_alt_gr_output(0x20, 1, &[b' ' as u16]));
    assert!(classify_to_unicode_alt_gr_output(0x20, 1, &[0x00A0]));
    assert!(!classify_to_unicode_alt_gr_output(0x41, 1, &[0x0001]));
    for sym in ['@', '€', '{', '}', '[', ']', '\\', '~'] {
        assert!(
            classify_to_unicode_alt_gr_output(0x51, 1, &[sym as u16]),
            "expected AltGr detection for {sym}"
        );
    }

    // 2. Cache + hot-switch simulation across US -> DE -> FR -> PT-BR -> US + unknown fail-safe.
    let mut cache = LayoutAltGrCache::new(true);
    let shared_flag = cache.active_flag();
    assert!(shared_flag.load(Ordering::Acquire));

    let probe_calls = std::cell::Cell::new(0usize);
    let probe = |hkl: isize| -> Option<bool> {
        probe_calls.set(probe_calls.get() + 1);
        match hkl {
            HKL_US => Some(false),
            HKL_DE | HKL_FR | HKL_PT_BR => Some(true),
            _ => None,
        }
    };

    // Initial US layout -> false (1 probe).
    assert!(!cache.observe_hkl(HKL_US, probe));
    assert!(!shared_flag.load(Ordering::Acquire));
    assert_eq!(probe_calls.get(), 1);

    // Repeat US -> cached (still 1 probe).
    assert!(!cache.observe_hkl(HKL_US, probe));
    assert_eq!(probe_calls.get(), 1);

    // Hot-switch US -> DE -> FR -> PT-BR.
    assert!(cache.observe_hkl(HKL_DE, probe));
    assert!(shared_flag.load(Ordering::Acquire));
    assert!(cache.observe_hkl(HKL_FR, probe));
    assert!(shared_flag.load(Ordering::Acquire));
    assert!(cache.observe_hkl(HKL_PT_BR, probe));
    assert!(shared_flag.load(Ordering::Acquire));
    assert_eq!(probe_calls.get(), 4);

    // Hot-switch back to US -> instant cache hit (`false`), zero extra ToUnicodeEx probes.
    assert!(!cache.observe_hkl(HKL_US, probe));
    assert!(!shared_flag.load(Ordering::Acquire));
    assert_eq!(probe_calls.get(), 4);

    // Null HKL (0) or indeterminate probe (`None`) fails safe to `true` without poisoning cache.
    assert!(cache.observe_hkl(0, probe));
    assert!(shared_flag.load(Ordering::Acquire));
    assert_eq!(probe_calls.get(), 4);

    assert!(cache.observe_hkl(0xDEAD_BEEF, probe));
    assert!(shared_flag.load(Ordering::Acquire));
    assert_eq!(probe_calls.get(), 5);
    assert_eq!(cache.cached_len(), 4);
}

#[test]
fn configurable_app_policy_blocks_terminals_excluded_and_own_app_while_toggling_dynamically() {
    use seamora_input_os::hook_port::{AppPolicy, ConfigurableAppPolicy};

    let foreign_pid = std::process::id().wrapping_add(100).max(1);
    let own_pid = std::process::id();

    let policy =
        ConfigurableAppPolicy::with_excluded_apps(false, ["com.example.secret", "com.jetbrains.*"]);

    // Default disabled (`false`): even normal editors have `clipboard_paste_allowed == false`.
    let notes_off = policy.app_context(Some("com.apple.Notes"), foreign_pid);
    assert!(!notes_off.clipboard_paste_allowed);
    assert!(!notes_off.is_terminal_app);
    assert!(!notes_off.is_excluded_app);

    // Dynamically enable clipboard paste at runtime (`EngineCommand::SetClipboardPolicy(true)`).
    policy.set_clipboard_paste_enabled(true);
    let notes_on = policy.app_context(Some("com.apple.Notes"), foreign_pid);
    assert!(notes_on.clipboard_paste_allowed);

    // All popular macOS & Windows terminal emulators MUST disallow clipboard paste even when enabled!
    for term in [
        "com.apple.Terminal",
        "com.googlecode.iterm2",
        "com.mitchellh.ghostty",
        "net.kovidgoyal.kitty",
        "org.alacritty",
        "dev.warp.Warp-Stable",
        "windowsterminal.exe",
        "cmd.exe",
        "powershell.exe",
        "pwsh.exe",
        "wezterm-gui.exe",
        "alacritty.exe",
    ] {
        let ctx = policy.app_context(Some(term), foreign_pid);
        assert!(ctx.is_terminal_app, "expected terminal for {term}");
        assert!(
            !ctx.clipboard_paste_allowed,
            "terminal {term} must never allow clipboard paste"
        );
    }

    // Excluded apps (exact & wildcard) and own process PID MUST disallow clipboard paste.
    for excl in ["com.example.secret", "com.jetbrains.rustrover"] {
        let ctx = policy.app_context(Some(excl), foreign_pid);
        assert!(ctx.is_excluded_app);
        assert!(!ctx.clipboard_paste_allowed);
    }
    let own_ctx = policy.app_context(Some("com.apple.Notes"), own_pid);
    assert!(own_ctx.is_own_app);
    assert!(!own_ctx.clipboard_paste_allowed);

    // Dynamically disable again -> editor reverts to `clipboard_paste_allowed == false`.
    policy.set_clipboard_paste_enabled(false);
    assert!(
        !policy
            .app_context(Some("com.apple.Notes"), foreign_pid)
            .clipboard_paste_allowed
    );
}

#[test]
fn mf01_closed_ime_with_com_failure_and_classic_edit_fallback_resolves_to_unknown() {
    use seamora_host_policy::target::{ContinuityConfidence, ImeCompositionState};
    use seamora_input_os::ime_policy::{
        TextEditCompositionProbe, WindowsImeOpenStatus, classify_uia_focus_failure_probe,
        resolve_windows_ime_state,
    };

    const E_FAIL_HR: i32 = -2147467259; // 0x80004005

    // MF-01 regression: `open_status == 0` (`Closed`) + UIA `GetFocusedElement` COM failure +
    // classic Win32 `Edit` fallback (`ContinuityConfidence::VerifiedEditor`) MUST preserve
    // `PatternQueryFailed(hr)` and resolve to `ImeCompositionState::Unknown` (`Hold`), NEVER
    // leaking to `Inactive`.
    let probe_closed = classify_uia_focus_failure_probe(WindowsImeOpenStatus::Closed, E_FAIL_HR);
    assert_eq!(
        probe_closed,
        TextEditCompositionProbe::PatternQueryFailed(E_FAIL_HR)
    );
    assert_eq!(
        resolve_windows_ime_state(
            WindowsImeOpenStatus::Closed,
            probe_closed,
            ContinuityConfidence::VerifiedEditor,
        ),
        ImeCompositionState::Unknown
    );

    let probe_open = classify_uia_focus_failure_probe(WindowsImeOpenStatus::Open, E_FAIL_HR);
    assert_eq!(
        resolve_windows_ime_state(
            WindowsImeOpenStatus::Open,
            probe_open,
            ContinuityConfidence::VerifiedEditor,
        ),
        ImeCompositionState::Unknown
    );

    // Non-IME plain layouts (`NotImeCapable`) remain `NotQueried` -> `Inactive`.
    let probe_plain =
        classify_uia_focus_failure_probe(WindowsImeOpenStatus::NotImeCapable, E_FAIL_HR);
    assert_eq!(probe_plain, TextEditCompositionProbe::NotQueried);
    assert_eq!(
        resolve_windows_ime_state(
            WindowsImeOpenStatus::NotImeCapable,
            probe_plain,
            ContinuityConfidence::VerifiedEditor,
        ),
        ImeCompositionState::Inactive
    );
}

#[test]
fn mf06_atomic_layout_alt_gr_snapshot_is_lock_free_and_eliminates_hot_switch_stale_window() {
    use seamora_input_os::layout_policy::LayoutAltGrCache;

    const HKL_US: isize = 0x0409_0409;
    const HKL_DE: isize = 0x0407_0407;
    const HKL_FR: isize = 0x040C_040C;

    let mut cache = LayoutAltGrCache::new(true);
    let snap = cache.snapshot();

    // 1. Null / unknown foreground HWND or TID (`live_hkl == 0`) ALWAYS fails safe to `true`.
    assert_eq!(snap.resolve_for_live_hkl(0), (true, false));

    // 2. Prime US (`has_alt_gr = false`).
    assert!(!cache.observe_hkl(HKL_US, |_| Some(false)));
    assert_eq!(snap.resolve_for_live_hkl(HKL_US), (false, false));
    assert_eq!(snap.resolve_for_live_hkl(0), (true, false));

    // 3. User hot-switches US -> DE and presses `Ctrl+Alt+Q` (`@`) BEFORE the 250 ms poll timer:
    //    `resolve_for_live_hkl(HKL_DE)` sees `HKL_DE` is uncached, immediately returns fail-safe
    //    `true` (0 ms stale window!) and flags `needs_async_probe = true`.
    assert_eq!(snap.resolve_for_live_hkl(HKL_DE), (true, true));
    // Repeated keystroke on same unprobed HKL still fails safe `true` without duplicate wake spam.
    assert_eq!(snap.resolve_for_live_hkl(HKL_DE), (true, false));
    assert_eq!(snap.take_pending_unprobed_hkl(), Some(HKL_DE));

    // 4. Out-of-hook message loop probes DE (`true`) and FR (`true`).
    assert!(cache.observe_hkl(HKL_DE, |_| Some(true)));
    assert!(cache.observe_hkl(HKL_FR, |_| Some(true)));

    // 5. Instant back-and-forth hot-switching US <-> DE <-> FR hits lock-free ring in 0 ms.
    assert_eq!(snap.resolve_for_live_hkl(HKL_US), (false, false));
    assert_eq!(snap.resolve_for_live_hkl(HKL_DE), (true, false));
    assert_eq!(snap.resolve_for_live_hkl(HKL_FR), (true, false));
    assert_eq!(snap.resolve_for_live_hkl(HKL_US), (false, false));
}

#[cfg(target_os = "windows")]
#[test]
fn windows_classic_password_primitive_handles_null_hwnd_safely() {
    assert!(!seamora_input_os::windows::is_classic_password(
        std::ptr::null_mut()
    ));
    assert!(!seamora_input_os::windows::is_live_classic_password(
        std::ptr::null_mut()
    ));
    assert!(!seamora_input_os::windows::has_es_password_style(
        std::ptr::null_mut()
    ));
    assert_eq!(
        seamora_input_os::windows::window_class_name(std::ptr::null_mut()),
        ""
    );
}

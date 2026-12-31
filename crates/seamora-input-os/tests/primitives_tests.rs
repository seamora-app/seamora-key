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

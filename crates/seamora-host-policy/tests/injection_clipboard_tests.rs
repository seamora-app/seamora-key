mod common;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use common::{
    FakeClipboard, FakeTargetProvider, FakeVoiceTextSink, FakeWaiter, SinkCall, safe_target,
};
use seamora_host_policy::clipboard::{
    ClipboardBackend, ClipboardBackupError, ClipboardItem, ClipboardRestoreStatus,
    ClipboardSnapshot, ClipboardVersion, ClipboardWriteError, GuardedClipboardPolicy,
    GuardedPasteOutcome, execute_guarded_paste,
};
use seamora_host_policy::hotkey::{HotkeySignal, ModifierState};
use seamora_host_policy::inject::{
    HoldReason, InjectionMethod, InjectionOutcome, InjectionRuntime, VoiceInjectorConfig,
    VoiceTextInjector, sanitize_transcript, split_unicode_batches,
};
use seamora_host_policy::session::{
    HostCommand, HostSessionController, InsertStatus, SessionConfig,
};
use seamora_host_policy::target::{
    BlockReason, ImeCompositionState, KeyboardLayoutKind, TargetDecision, UnknownReason,
    evaluate_keyboard_engine_target, evaluate_voice_target,
};
use seamora_host_policy::{
    FakeClock, FakeIdGenerator, KEYBOARD_INJECTION_MARKER, VOICE_INJECTION_MARKER, WordResetSync,
};

struct SharedFakeClipboard(Rc<RefCell<FakeClipboard>>);

impl ClipboardBackend for SharedFakeClipboard {
    fn current_version(&self) -> Result<ClipboardVersion, ClipboardWriteError> {
        self.0.borrow().current_version()
    }

    fn backup_all_formats(
        &self,
        max_total_bytes: usize,
    ) -> Result<ClipboardSnapshot, ClipboardBackupError> {
        self.0.borrow().backup_all_formats(max_total_bytes)
    }

    fn write_plain_text_if_version(
        &mut self,
        expected_version: ClipboardVersion,
        text: &str,
    ) -> Result<ClipboardVersion, ClipboardWriteError> {
        self.0
            .borrow_mut()
            .write_plain_text_if_version(expected_version, text)
    }

    fn restore_if_version(
        &mut self,
        expected_version: ClipboardVersion,
        snapshot: &ClipboardSnapshot,
    ) -> ClipboardRestoreStatus {
        self.0
            .borrow_mut()
            .restore_if_version(expected_version, snapshot)
    }
}

#[test]
fn target_guards_distinguish_layout_from_ime_composition_and_enforce_three_valued_results() {
    // Non-Latin keyboard layout WITHOUT active IME composition is allowed for voice dictation,
    // while CakCak's keyboard typing engine still respects the macOS Latin input-source guard.
    let mut non_latin_idle = safe_target(0);
    non_latin_idle.security.keyboard_layout = KeyboardLayoutKind::NonLatin;
    non_latin_idle.security.macos_latin_input_source = Some(false);
    non_latin_idle.security.ime_composition = ImeCompositionState::Inactive;
    assert_eq!(
        evaluate_voice_target(&non_latin_idle),
        TargetDecision::Allowed
    );
    assert_eq!(
        evaluate_keyboard_engine_target(&non_latin_idle),
        TargetDecision::Blocked(BlockReason::NonLatinKeyboardEngineBypass)
    );

    // Active IME composition -> Unknown (never auto-insert).
    let mut composing = safe_target(0);
    composing.security.ime_composition = ImeCompositionState::Composing;
    assert_eq!(
        evaluate_voice_target(&composing),
        TargetDecision::Unknown(UnknownReason::ImeCompositionActive)
    );

    // Unknown IME state or unverifiable continuity -> Unknown.
    let mut unknown_ime = safe_target(0);
    unknown_ime.security.ime_composition = ImeCompositionState::Unknown;
    assert_eq!(
        evaluate_voice_target(&unknown_ime),
        TargetDecision::Unknown(UnknownReason::ImeStateUnknown)
    );

    let mut unverifiable = safe_target(0);
    unverifiable.continuity = seamora_host_policy::target::ContinuityConfidence::Unverifiable;
    assert_eq!(
        evaluate_voice_target(&unverifiable),
        TargetDecision::Unknown(UnknownReason::ContinuityUnverifiable)
    );

    // Missing Accessibility -> Blocked.
    let mut no_ax = safe_target(0);
    no_ax.security.accessibility_granted = false;
    assert_eq!(
        evaluate_voice_target(&no_ax),
        TargetDecision::Blocked(BlockReason::MissingAccessibilityPermission)
    );
}

#[test]
fn modifier_release_wait_succeeds_within_150ms_and_holds_on_timeout() {
    let clock = FakeClock::new(0);
    let initial = safe_target(0);
    let targets = Rc::new(FakeTargetProvider::new(initial.clone()));
    targets.set_modifiers(ModifierState {
        r_alt: true,
        ..ModifierState::NONE
    });

    let word_reset = Rc::new(WordResetSync::new());
    let mut sink = FakeVoiceTextSink::new(Rc::clone(&word_reset));
    let mut clipboard = FakeClipboard::with_items(Vec::new());
    let injector = VoiceTextInjector::default();

    // Release modifier at 60 ms -> succeeds after re-checking target.
    let t_clone = Rc::clone(&targets);
    let mut waiter = FakeWaiter::with_hook(&clock, move |elapsed_ms| {
        if elapsed_ms >= 60 {
            t_clone.set_modifiers(ModifierState::NONE);
        }
    });
    let mut rt = InjectionRuntime {
        clock: &clock,
        waiter: &mut waiter,
        targets: targets.as_ref(),
        sink: &mut sink,
        clipboard: &mut clipboard,
        word_reset: &word_reset,
    };
    let ok = injector.inject(&initial, 0, "Xin chào", &mut rt);
    assert!(matches!(
        ok,
        InjectionOutcome::Ok {
            method: InjectionMethod::DirectUnicodeBatches,
            ..
        }
    ));
    assert_eq!(waiter.waited_ms(), 60);
    assert_eq!(sink.emitted_unicode_text(), "Xin chào");

    // Modifier held past 150 ms -> holds result without emitting anything.
    targets.set_modifiers(ModifierState {
        l_ctrl: true,
        ..ModifierState::NONE
    });
    sink.calls.clear();
    let mut waiter2 = FakeWaiter::new(&clock);
    let mut rt2 = InjectionRuntime {
        clock: &clock,
        waiter: &mut waiter2,
        targets: targets.as_ref(),
        sink: &mut sink,
        clipboard: &mut clipboard,
        word_reset: &word_reset,
    };
    let held = injector.inject(&initial, 0, "không phát", &mut rt2);
    assert_eq!(
        held,
        InjectionOutcome::Held(HoldReason::ModifiersStillHeldTimeout)
    );
    assert_eq!(waiter2.waited_ms(), 150);
    assert!(sink.calls.is_empty());
}

#[test]
fn unicode_nfc_sanitization_and_grapheme_safe_batch_boundaries() {
    // NFD Vietnamese + combining marks + control characters + BiDi override + tabs + newlines.
    let raw = "Tie\u{0302}\u{0301}ng\x00\u{202E}\tVie\u{0323}\u{0302}t\r\nrun cmd\x07";
    assert_eq!(sanitize_transcript(raw, true), "Tiếng Việt run cmd");
    assert_eq!(sanitize_transcript(raw, false), "Tiếng Việt\nrun cmd");

    // Combining marks and complex emoji sequences must NEVER split across batch boundaries.
    let text = "abcde\u{0301}z\u{0301}\u{0323}👨‍👩‍👧‍👦🇻🇳👍🏽!";
    let normalized = sanitize_transcript(text, true);
    let batches = split_unicode_batches(&normalized, 4);
    assert_eq!(batches.concat(), normalized);
    for b in &batches {
        assert!(!b.is_empty());
    }
    assert!(batches.iter().any(|b| b.contains("ẓ́")));
    assert!(batches.iter().any(|b| b.contains("👨‍👩‍👧‍👦")));
    assert!(batches.iter().any(|b| b.contains("🇻🇳")));
    assert!(batches.iter().any(|b| b.contains("👍🏽")));

    // Short NFC strings always go directly via Unicode even when clipboard paste is enabled.
    let clock = FakeClock::new(0);
    let initial = safe_target(0);
    let targets = FakeTargetProvider::new(initial.clone());
    let word_reset = Rc::new(WordResetSync::new());
    let mut sink = FakeVoiceTextSink::new(Rc::clone(&word_reset));
    let mut clipboard = FakeClipboard::with_items(vec![ClipboardItem {
        format_id: "public.png".to_string(),
        bytes: vec![1, 2, 3],
    }]);
    let cfg = VoiceInjectorConfig {
        clipboard: GuardedClipboardPolicy {
            enabled: true,
            max_backup_bytes: 1024,
        },
        ..VoiceInjectorConfig::default()
    };
    let injector = VoiceTextInjector::new(cfg);
    let mut waiter = FakeWaiter::new(&clock);
    let mut rt = InjectionRuntime {
        clock: &clock,
        waiter: &mut waiter,
        targets: &targets,
        sink: &mut sink,
        clipboard: &mut clipboard,
        word_reset: &word_reset,
    };
    let out = injector.inject(
        &initial,
        0,
        "Tie\u{0302}\u{0301}ng Vie\u{0323}\u{0302}t",
        &mut rt,
    );
    assert!(matches!(
        out,
        InjectionOutcome::Ok {
            method: InjectionMethod::DirectUnicodeBatches,
            ..
        }
    ));
    assert_eq!(clipboard.write_calls, 0);
    assert_eq!(sink.emitted_unicode_text(), "Tiếng Việt");
    assert_ne!(VOICE_INJECTION_MARKER, KEYBOARD_INJECTION_MARKER);
    assert!(matches!(
        &sink.calls[0],
        SinkCall::Unicode {
            marker,
            word_reset_was_pending: true,
            ..
        } if *marker == VOICE_INJECTION_MARKER
    ));
}

#[test]
fn mid_batch_focus_switch_stops_without_backspace_and_never_retries_session() {
    let clock = FakeClock::new(0);
    let mut cfg = SessionConfig::default();
    cfg.injector.max_utf16_units_per_batch = 6;
    let mut ctrl = HostSessionController::new(cfg, FakeIdGenerator::new(1));
    ctrl.set_peer_authenticated(true);
    ctrl.set_agent_ready(true);
    ctrl.set_hotkey_valid(true);

    let targets = Rc::new(FakeTargetProvider::new(safe_target(0)));
    let start_cmds = ctrl.handle_hotkey_signal(HotkeySignal::PttDown, &clock, targets.as_ref());
    let sid = match start_cmds[0] {
        HostCommand::SessionStart { session_id } => session_id,
        _ => panic!("expected SessionStart"),
    };
    ctrl.handle_hotkey_signal(HotkeySignal::PttUp, &clock, targets.as_ref());

    // Switch tab (same PID & same window) immediately after batch 0 is emitted!
    let word_reset = Rc::new(WordResetSync::new());
    let mut sink = FakeVoiceTextSink::new(Rc::clone(&word_reset));
    let t_clone = Rc::clone(&targets);
    sink.set_on_emit(move |batch_idx| {
        if batch_idx == 0 {
            t_clone.update_snapshot(|s| {
                s.window.as_mut().unwrap().tab_or_document_token = Some(99);
            });
        }
    });

    let mut clipboard = FakeClipboard::with_items(Vec::new());
    let res = {
        let mut waiter = FakeWaiter::new(&clock);
        let mut rt = InjectionRuntime {
            clock: &clock,
            waiter: &mut waiter,
            targets: targets.as_ref(),
            sink: &mut sink,
            clipboard: &mut clipboard,
            word_reset: &word_reset,
        };
        ctrl.handle_insert(sid, "aaaaaa bbbbbb cccccc", &mut rt)
    };
    assert!(matches!(
        res.as_slice(),
        [HostCommand::InsertResult(r)]
            if r.session_id == sid
                && r.status == InsertStatus::InjectionFailed
                && r.may_be_partial
                && r.batches_sent == 1
    ));
    // Exactly 1 batch emitted, zero Backspace compensation, and word_reset was set before emission.
    assert_eq!(sink.calls.len(), 1);
    assert!(word_reset.take_reset_request());

    // Retry with same session ID MUST be rejected as AlreadyConsumed.
    let retry = {
        let mut waiter = FakeWaiter::new(&clock);
        let mut rt = InjectionRuntime {
            clock: &clock,
            waiter: &mut waiter,
            targets: targets.as_ref(),
            sink: &mut sink,
            clipboard: &mut clipboard,
            word_reset: &word_reset,
        };
        ctrl.handle_insert(sid, "aaaaaa bbbbbb cccccc", &mut rt)
    };
    assert!(matches!(
        retry.as_slice(),
        [HostCommand::InsertResult(r)]
            if r.session_id == sid && r.status == InsertStatus::AlreadyConsumed
    ));
    assert_eq!(sink.calls.len(), 1);
}

#[test]
fn guarded_clipboard_preserves_multiformat_handles_unpreservable_and_never_clobbers_new_copy() {
    let clock = FakeClock::new(0);
    let initial = safe_target(0);
    let targets = FakeTargetProvider::new(initial.clone());
    let long_text = concat!(
        "Đây là một đoạn văn bản dài hơn sáu mươi bốn đơn vị UTF-16 ",
        "để kích hoạt nhánh dán có bảo vệ clipboard."
    );
    assert!(long_text.encode_utf16().count() > 64);

    let paste_cfg = VoiceInjectorConfig {
        clipboard: GuardedClipboardPolicy {
            enabled: true,
            max_backup_bytes: 1024 * 1024,
        },
        ..VoiceInjectorConfig::default()
    };
    let injector = VoiceTextInjector::new(paste_cfg);

    // 1) Multi-format clipboard (plain text + RTF + PNG + file list) is preserved & restored,
    // and WordResetSync is set BEFORE paste (even when paste does not traverse keyboard hook).
    let original_items = vec![
        ClipboardItem {
            format_id: "public.utf8-plain-text".to_string(),
            bytes: b"user text".to_vec(),
        },
        ClipboardItem {
            format_id: "public.rtf".to_string(),
            bytes: b"{\\rtf1 rich}".to_vec(),
        },
        ClipboardItem {
            format_id: "public.png".to_string(),
            bytes: vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A],
        },
        ClipboardItem {
            format_id: "CF_HDROP".to_string(),
            bytes: b"/tmp/example.txt".to_vec(),
        },
    ];
    let word_reset = Rc::new(WordResetSync::new());
    let mut sink = FakeVoiceTextSink::new(Rc::clone(&word_reset));
    let mut clipboard = FakeClipboard::with_items(original_items.clone());
    let mut waiter = FakeWaiter::new(&clock);
    let mut rt = InjectionRuntime {
        clock: &clock,
        waiter: &mut waiter,
        targets: &targets,
        sink: &mut sink,
        clipboard: &mut clipboard,
        word_reset: &word_reset,
    };
    let out = injector.inject(&initial, 0, long_text, &mut rt);
    assert_eq!(
        out,
        InjectionOutcome::Ok {
            method: InjectionMethod::GuardedClipboardPaste,
            batches_sent: 1,
            clipboard_restore: Some(ClipboardRestoreStatus::Restored),
        }
    );
    assert_eq!(clipboard.items, original_items);
    assert!(matches!(
        sink.calls.as_slice(),
        [SinkCall::Paste {
            marker,
            word_reset_was_pending: true
        }] if *marker == VOICE_INJECTION_MARKER
    ));
    assert!(word_reset.take_reset_request());

    // 2) Unpreservable format -> NEVER modifies clipboard; falls back to Unicode batching if safe.
    let mut clipboard2 = FakeClipboard::with_items(original_items.clone());
    clipboard2.has_unpreservable_format = true;
    sink.calls.clear();
    let mut waiter2 = FakeWaiter::new(&clock);
    let mut rt2 = InjectionRuntime {
        clock: &clock,
        waiter: &mut waiter2,
        targets: &targets,
        sink: &mut sink,
        clipboard: &mut clipboard2,
        word_reset: &word_reset,
    };
    let out2 = injector.inject(&initial, 0, long_text, &mut rt2);
    assert!(matches!(
        out2,
        InjectionOutcome::Ok {
            method: InjectionMethod::DirectUnicodeBatches,
            ..
        }
    ));
    assert_eq!(clipboard2.write_calls, 0);
    assert_eq!(clipboard2.items, original_items);
    assert_eq!(sink.emitted_unicode_text(), long_text);

    // 3) Unpreservable format when direct Unicode is disallowed -> holds result and never copies
    // transcript to clipboard.
    let mut paste_only_snap = safe_target(0);
    paste_only_snap.app.unicode_direct_allowed = false;
    let paste_only_targets = FakeTargetProvider::new(paste_only_snap.clone());
    let mut clipboard3 = FakeClipboard::with_items(original_items.clone());
    clipboard3.has_unpreservable_format = true;
    sink.calls.clear();
    let mut waiter3 = FakeWaiter::new(&clock);
    let mut rt3 = InjectionRuntime {
        clock: &clock,
        waiter: &mut waiter3,
        targets: &paste_only_targets,
        sink: &mut sink,
        clipboard: &mut clipboard3,
        word_reset: &word_reset,
    };
    let out3 = injector.inject(&paste_only_snap, 0, long_text, &mut rt3);
    assert!(matches!(
        out3,
        InjectionOutcome::Held(HoldReason::ClipboardNotPreservable(_))
    ));
    assert_eq!(clipboard3.write_calls, 0);
    assert_eq!(clipboard3.items, original_items);
    assert!(sink.calls.is_empty());

    // 4) External clipboard change BEFORE write -> declines without overwriting newer clipboard.
    let mut clipboard4 = FakeClipboard::with_items(original_items.clone());
    clipboard4.bump_version_before_next_write = true;
    sink.calls.clear();
    let mut waiter4 = FakeWaiter::new(&clock);
    let mut rt4 = InjectionRuntime {
        clock: &clock,
        waiter: &mut waiter4,
        targets: &targets,
        sink: &mut sink,
        clipboard: &mut clipboard4,
        word_reset: &word_reset,
    };
    let out4 = injector.inject(&initial, 0, long_text, &mut rt4);
    assert!(matches!(
        out4,
        InjectionOutcome::Ok {
            method: InjectionMethod::DirectUnicodeBatches,
            ..
        }
    ));
    assert_eq!(clipboard4.write_calls, 0);

    // 5) Target changes right before paste (after backup) -> aborts paste, restores clipboard.
    let changing_targets = FakeTargetProvider::new(initial.clone());
    changing_targets.set_on_capture(|count, snap| {
        // Call 0: pre-wait, 1: post-wait, 2: pre-write, 3: immediately before paste trigger.
        if count >= 3 {
            snap.window.as_mut().unwrap().window_id = 999;
        }
    });
    let mut clipboard5 = FakeClipboard::with_items(original_items.clone());
    sink.calls.clear();
    let mut waiter5 = FakeWaiter::new(&clock);
    let mut rt5 = InjectionRuntime {
        clock: &clock,
        waiter: &mut waiter5,
        targets: &changing_targets,
        sink: &mut sink,
        clipboard: &mut clipboard5,
        word_reset: &word_reset,
    };
    let out5 = injector.inject(&initial, 0, long_text, &mut rt5);
    assert!(matches!(
        out5,
        InjectionOutcome::Held(HoldReason::FocusChanged(_))
    ));
    assert!(sink.calls.is_empty());
    assert_eq!(clipboard5.items, original_items);
}

#[test]
fn guarded_clipboard_does_not_clobber_external_change_during_restore() {
    let original_items = vec![ClipboardItem {
        format_id: "public.utf8-plain-text".to_string(),
        bytes: b"old clipboard".to_vec(),
    }];
    let clipboard = Rc::new(RefCell::new(FakeClipboard::with_items(original_items)));
    let clip_for_paste = Rc::clone(&clipboard);
    let mut backend = SharedFakeClipboard(Rc::clone(&clipboard));
    let policy = GuardedClipboardPolicy {
        enabled: true,
        max_backup_bytes: 1024,
    };

    let outcome = execute_guarded_paste(
        &mut backend,
        policy,
        true,
        "transcript",
        || Ok::<(), ()>(()),
        || {},
        || {
            // Simulate user/app copying new content while paste is executing.
            clip_for_paste
                .borrow_mut()
                .external_replace("public.utf8-plain-text", b"brand new copy".to_vec());
            true
        },
    );

    assert_eq!(
        outcome,
        GuardedPasteOutcome::Pasted {
            restore: ClipboardRestoreStatus::SkippedExternalChange,
        }
    );
    assert_eq!(
        clipboard.borrow().items,
        vec![ClipboardItem {
            format_id: "public.utf8-plain-text".to_string(),
            bytes: b"brand new copy".to_vec(),
        }]
    );
}

#[test]
fn legacy_encoding_and_ime_composition_hold_without_inserting() {
    let clock = FakeClock::new(0);
    let mut ctrl = HostSessionController::new(SessionConfig::default(), FakeIdGenerator::new(1));
    ctrl.set_peer_authenticated(true);
    ctrl.set_agent_ready(true);
    ctrl.set_hotkey_valid(true);

    // 1) Legacy encoding active -> held_encoding.
    let mut legacy = safe_target(0);
    legacy.app.encoding_is_unicode = false;
    let legacy_targets = FakeTargetProvider::new(legacy);
    let start1 = ctrl.handle_hotkey_signal(HotkeySignal::PttDown, &clock, &legacy_targets);
    let sid1 = match start1[0] {
        HostCommand::SessionStart { session_id } => session_id,
        _ => panic!("expected SessionStart"),
    };
    ctrl.handle_hotkey_signal(HotkeySignal::PttUp, &clock, &legacy_targets);

    let word_reset = Rc::new(WordResetSync::new());
    let mut sink = FakeVoiceTextSink::new(Rc::clone(&word_reset));
    let mut clipboard = FakeClipboard::with_items(Vec::new());
    let res1 = {
        let mut waiter = FakeWaiter::new(&clock);
        let mut rt = InjectionRuntime {
            clock: &clock,
            waiter: &mut waiter,
            targets: &legacy_targets,
            sink: &mut sink,
            clipboard: &mut clipboard,
            word_reset: &word_reset,
        };
        ctrl.handle_insert(sid1, "Tiếng Việt", &mut rt)
    };
    assert!(matches!(
        res1.as_slice(),
        [HostCommand::InsertResult(r)]
            if r.session_id == sid1
                && r.status == InsertStatus::HeldEncoding
                && r.status.as_protocol_str() == "held_encoding"
    ));
    assert!(sink.calls.is_empty());

    // 2) IME composing -> held_unknown_safety.
    let mut ime = safe_target(0);
    ime.security.ime_composition = ImeCompositionState::Composing;
    let ime_targets = FakeTargetProvider::new(ime);
    let start2 = ctrl.handle_hotkey_signal(HotkeySignal::PttDown, &clock, &ime_targets);
    let sid2 = match start2[0] {
        HostCommand::SessionStart { session_id } => session_id,
        _ => panic!("expected SessionStart"),
    };
    ctrl.handle_hotkey_signal(HotkeySignal::PttUp, &clock, &ime_targets);

    let res2 = {
        let mut waiter = FakeWaiter::new(&clock);
        let mut rt = InjectionRuntime {
            clock: &clock,
            waiter: &mut waiter,
            targets: &ime_targets,
            sink: &mut sink,
            clipboard: &mut clipboard,
            word_reset: &word_reset,
        };
        ctrl.handle_insert(sid2, "こんにちは", &mut rt)
    };
    assert!(matches!(
        res2.as_slice(),
        [HostCommand::InsertResult(r)]
            if r.session_id == sid2
                && r.status == InsertStatus::HeldUnknownSafety
                && r.status.as_protocol_str() == "held_unknown_safety"
    ));
    assert!(sink.calls.is_empty());
}

#[test]
fn terminal_sanitizes_newlines_and_never_executes_enter_or_tab() {
    let clock = FakeClock::new(0);
    let mut term = safe_target(0);
    term.app.is_terminal_app = true;
    term.focus.as_mut().unwrap().is_terminal = true;

    let targets = FakeTargetProvider::new(term.clone());
    let word_reset = Rc::new(WordResetSync::new());
    let mut sink = FakeVoiceTextSink::new(Rc::clone(&word_reset));
    let mut clipboard = FakeClipboard::with_items(Vec::new());
    let injector = VoiceTextInjector::default();

    let mut waiter = FakeWaiter::new(&clock);
    let mut rt = InjectionRuntime {
        clock: &clock,
        waiter: &mut waiter,
        targets: &targets,
        sink: &mut sink,
        clipboard: &mut clipboard,
        word_reset: &word_reset,
    };
    let out = injector.inject(&term, 0, "echo hello\nrm -rf /\t\x1b[31m", &mut rt);
    assert!(matches!(out, InjectionOutcome::Ok { .. }));
    let emitted = sink.emitted_unicode_text();
    assert!(!emitted.contains('\n'));
    assert!(!emitted.contains('\r'));
    assert!(!emitted.contains('\t'));
    assert!(!emitted.contains('\x1b'));
    assert_eq!(emitted, "echo hello rm -rf / [31m");

    // Verify default timeout constant matches 150 ms.
    assert_eq!(
        injector.config().modifier_release_timeout,
        Duration::from_millis(150)
    );
}

#[test]
fn direct_unicode_strips_newlines_even_on_multiline_target_while_clipboard_preserves_them() {
    let clock = FakeClock::new(0);
    // Multi-line non-terminal target.
    let initial = safe_target(0);
    assert!(!initial.requires_single_line_sanitization());
    let targets = FakeTargetProvider::new(initial.clone());

    let word_reset = Rc::new(WordResetSync::new());
    let mut sink = FakeVoiceTextSink::new(Rc::clone(&word_reset));
    let mut clipboard = FakeClipboard::with_items(Vec::new());
    let injector = VoiceTextInjector::new(VoiceInjectorConfig {
        clipboard: GuardedClipboardPolicy {
            enabled: true,
            max_backup_bytes: 1024 * 1024,
        },
        ..VoiceInjectorConfig::default()
    });

    // 1) Short multiline transcript uses DirectUnicodeBatches and replaces all newline forms.
    let mut waiter = FakeWaiter::new(&clock);
    let mut rt = InjectionRuntime {
        clock: &clock,
        waiter: &mut waiter,
        targets: &targets,
        sink: &mut sink,
        clipboard: &mut clipboard,
        word_reset: &word_reset,
    };
    let out = injector.inject(
        &initial,
        0,
        "line1\nline2\r\nline3\rline4\u{2028}line5",
        &mut rt,
    );
    assert!(matches!(
        out,
        InjectionOutcome::Ok {
            method: InjectionMethod::DirectUnicodeBatches,
            ..
        }
    ));
    let emitted = sink.emitted_unicode_text();
    assert!(!emitted.contains('\n'));
    assert!(!emitted.contains('\r'));
    assert_eq!(emitted, "line1 line2 line3 line4 line5");

    // 2) Long multiline transcript uses GuardedClipboardPaste and preserves newlines on clipboard.
    let long_multiline = concat!(
        "Dòng thứ nhất dài hơn một chút để vượt ngưỡng sáu mươi bốn đơn vị UTF-16\n",
        "Dòng thứ hai vẫn giữ nguyên dấu xuống dòng khi dán qua clipboard."
    );
    assert!(long_multiline.encode_utf16().count() > 64);

    let captured_clip = Rc::new(RefCell::new(String::new()));
    let clip_ref = Rc::new(RefCell::new(FakeClipboard::with_items(Vec::new())));
    let clip_for_paste = Rc::clone(&clip_ref);
    let captured_for_paste = Rc::clone(&captured_clip);
    sink.calls.clear();
    sink.set_on_paste(move || {
        let items = &clip_for_paste.borrow().items;
        if let Some(item) = items.first() {
            *captured_for_paste.borrow_mut() =
                String::from_utf8(item.bytes.clone()).unwrap_or_default();
        }
    });
    let mut shared_clip = SharedFakeClipboard(Rc::clone(&clip_ref));
    let mut waiter2 = FakeWaiter::new(&clock);
    let mut rt2 = InjectionRuntime {
        clock: &clock,
        waiter: &mut waiter2,
        targets: &targets,
        sink: &mut sink,
        clipboard: &mut shared_clip,
        word_reset: &word_reset,
    };
    let out2 = injector.inject(&initial, 0, long_multiline, &mut rt2);
    assert!(matches!(
        out2,
        InjectionOutcome::Ok {
            method: InjectionMethod::GuardedClipboardPaste,
            ..
        }
    ));
    assert_eq!(*captured_clip.borrow(), long_multiline);
    assert!(captured_clip.borrow().contains('\n'));

    // 3) Long multiline transcript falling back from unpreservable clipboard to DirectUnicodeBatches
    //    MUST NOT emit any newline.
    let mut fallback_clip = FakeClipboard::with_items(Vec::new());
    fallback_clip.has_unpreservable_format = true;
    sink.calls.clear();
    let mut waiter3 = FakeWaiter::new(&clock);
    let mut rt3 = InjectionRuntime {
        clock: &clock,
        waiter: &mut waiter3,
        targets: &targets,
        sink: &mut sink,
        clipboard: &mut fallback_clip,
        word_reset: &word_reset,
    };
    let out3 = injector.inject(&initial, 0, long_multiline, &mut rt3);
    assert!(matches!(
        out3,
        InjectionOutcome::Ok {
            method: InjectionMethod::DirectUnicodeBatches,
            ..
        }
    ));
    let fallback_emitted = sink.emitted_unicode_text();
    assert!(!fallback_emitted.contains('\n'));
    assert_eq!(fallback_emitted, long_multiline.replace('\n', " "));
}

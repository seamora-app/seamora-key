mod common;

use std::rc::Rc;
use std::time::Duration;

use common::{FakeClipboard, FakeTargetProvider, FakeVoiceTextSink, FakeWaiter, safe_target};
use seamora_host_policy::hotkey::HotkeySignal;
use seamora_host_policy::inject::{InjectionMethod, InjectionRuntime};
use seamora_host_policy::session::{
    CancelReason, DEFAULT_MAX_RECORDING_SECS, DEFAULT_MAX_WAIT_SECS, HostCommand, HostPhaseKind,
    HostSessionController, InsertStatus, SessionConfig, SessionHoldReason, StopReason,
    VoiceFaultReason,
};
use seamora_host_policy::target::{ActivityEvent, BlockReason, IntegrityStatus};
use seamora_host_policy::{
    BoundedSignalQueue, FakeClock, FakeIdGenerator, IdGenerationError, SecureRandomIdGenerator,
    SessionId, SessionIdGenerator, WordResetSync,
};

fn make_ready_controller() -> HostSessionController<FakeIdGenerator> {
    let mut ctrl = HostSessionController::new(SessionConfig::default(), FakeIdGenerator::new(1));
    assert_eq!(ctrl.phase_kind(), HostPhaseKind::NotReady);
    assert!(ctrl.set_peer_authenticated(true).is_empty());
    assert_eq!(ctrl.phase_kind(), HostPhaseKind::NotReady);
    assert!(ctrl.set_agent_ready(true).is_empty());
    assert_eq!(ctrl.phase_kind(), HostPhaseKind::NotReady);
    assert!(ctrl.set_hotkey_valid(true).is_empty());
    assert_eq!(ctrl.phase_kind(), HostPhaseKind::Ready);
    ctrl
}

fn extract_started_session(cmds: &[HostCommand]) -> SessionId {
    cmds.iter()
        .find_map(|c| match *c {
            HostCommand::SessionStart { session_id } => Some(session_id),
            _ => None,
        })
        .expect("expected SessionStart")
}

#[test]
fn secure_random_session_ids_are_128_bit_non_zero_and_hex_round_trip() {
    let mut id_gen = SecureRandomIdGenerator::new();
    let id1 = id_gen.next_session_id().expect("CSPRNG id1");
    let id2 = id_gen.next_session_id().expect("CSPRNG id2");
    assert!(!id1.is_zero());
    assert!(!id2.is_zero());
    assert_ne!(id1, id2);
    let hex = id1.to_hex();
    assert_eq!(hex.len(), 32);
    assert_eq!(SessionId::from_hex(&hex), Some(id1));
    assert_eq!(SessionId::from_hex("invalid"), None);
}

#[test]
fn session_is_consumed_at_most_once_even_on_duplicate_or_pre_stop_insert() {
    let clock = FakeClock::new(1_000);
    let mut ctrl = make_ready_controller();
    let targets = FakeTargetProvider::new(safe_target(0));
    let word_reset = Rc::new(WordResetSync::new());
    let mut sink = FakeVoiceTextSink::new(Rc::clone(&word_reset));
    let mut clipboard = FakeClipboard::with_items(Vec::new());

    // PTT down -> Recording.
    let start_cmds = ctrl.handle_hotkey_signal(HotkeySignal::PttDown, &clock, &targets);
    let sid = extract_started_session(&start_cmds);
    assert_eq!(ctrl.phase_kind(), HostPhaseKind::Recording);

    // Insert before stop must be rejected without touching the sink.
    let early = {
        let mut waiter = FakeWaiter::new(&clock);
        let mut rt = InjectionRuntime {
            clock: &clock,
            waiter: &mut waiter,
            targets: &targets,
            sink: &mut sink,
            clipboard: &mut clipboard,
            word_reset: &word_reset,
        };
        ctrl.handle_insert(sid, "sớm quá", &mut rt)
    };
    assert!(matches!(
        early.as_slice(),
        [HostCommand::InsertResult(r)]
            if r.session_id == sid && r.status == InsertStatus::InvalidSession
    ));
    assert!(sink.calls.is_empty());
    assert_eq!(ctrl.phase_kind(), HostPhaseKind::Recording);

    // Duplicate PTT down while already recording cannot start a second session.
    assert!(
        ctrl.handle_hotkey_signal(HotkeySignal::PttDown, &clock, &targets)
            .is_empty()
    );
    assert_eq!(ctrl.active_session_id(), Some(sid));

    // PTT up -> Waiting.
    let stop_cmds = ctrl.handle_hotkey_signal(HotkeySignal::PttUp, &clock, &targets);
    assert_eq!(
        stop_cmds,
        vec![HostCommand::SessionStop {
            session_id: sid,
            reason: StopReason::PttUp,
        }]
    );
    assert_eq!(ctrl.phase_kind(), HostPhaseKind::Waiting);

    // First insert succeeds and consumes the session permanently.
    let first = {
        let mut waiter = FakeWaiter::new(&clock);
        let mut rt = InjectionRuntime {
            clock: &clock,
            waiter: &mut waiter,
            targets: &targets,
            sink: &mut sink,
            clipboard: &mut clipboard,
            word_reset: &word_reset,
        };
        ctrl.handle_insert(sid, "lúc chín giờ", &mut rt)
    };
    assert!(matches!(
        first.as_slice(),
        [HostCommand::InsertResult(r)]
            if r.session_id == sid
                && r.status == InsertStatus::Ok
                && r.method == Some(InjectionMethod::DirectUnicodeBatches)
                && !r.may_be_partial
    ));
    assert_eq!(sink.emitted_unicode_text(), "lúc chín giờ");
    assert_eq!(ctrl.phase_kind(), HostPhaseKind::Ready);

    // Second insert for the exact same session ID must NEVER emit a second time.
    let calls_after_first = sink.calls.len();
    let second = {
        let mut waiter = FakeWaiter::new(&clock);
        let mut rt = InjectionRuntime {
            clock: &clock,
            waiter: &mut waiter,
            targets: &targets,
            sink: &mut sink,
            clipboard: &mut clipboard,
            word_reset: &word_reset,
        };
        ctrl.handle_insert(sid, "lúc chín giờ", &mut rt)
    };
    assert!(matches!(
        second.as_slice(),
        [HostCommand::InsertResult(r)]
            if r.session_id == sid && r.status == InsertStatus::AlreadyConsumed
    ));
    assert_eq!(sink.calls.len(), calls_after_first);
}

#[test]
fn recording_and_waiting_monotonic_timeouts_expire_late_results() {
    let clock = FakeClock::new(10_000);
    let mut ctrl = make_ready_controller();
    let targets = FakeTargetProvider::new(safe_target(0));
    let word_reset = Rc::new(WordResetSync::new());
    let mut sink = FakeVoiceTextSink::new(Rc::clone(&word_reset));
    let mut clipboard = FakeClipboard::with_items(Vec::new());

    // Max recording duration gracefully auto-stops and transcribes instead of discarding speech.
    let cmds1 = ctrl.handle_hotkey_signal(HotkeySignal::TogglePressed, &clock, &targets);
    let sid1 = extract_started_session(&cmds1);
    clock.advance(Duration::from_secs(DEFAULT_MAX_RECORDING_SECS - 1));
    assert!(ctrl.tick(&clock).is_empty());
    clock.advance(Duration::from_secs(1));
    assert_eq!(
        ctrl.tick(&clock),
        vec![HostCommand::SessionStop {
            session_id: sid1,
            reason: StopReason::MaxDuration,
        }]
    );
    assert_eq!(ctrl.phase_kind(), HostPhaseKind::Waiting);
    // If no result arrives before the wait cap, WaitTimeout cancels cleanly.
    clock.advance(Duration::from_secs(DEFAULT_MAX_WAIT_SECS));
    assert_eq!(
        ctrl.tick(&clock),
        vec![HostCommand::SessionCancel {
            session_id: sid1,
            reason: CancelReason::WaitTimeout,
        }]
    );
    assert_eq!(ctrl.phase_kind(), HostPhaseKind::Ready);

    // 60-second waiting timeout -> late insert receives SessionExpired.
    let cmds2 = ctrl.handle_hotkey_signal(HotkeySignal::TogglePressed, &clock, &targets);
    let sid2 = extract_started_session(&cmds2);
    assert_eq!(
        ctrl.handle_hotkey_signal(HotkeySignal::TogglePressed, &clock, &targets),
        vec![HostCommand::SessionStop {
            session_id: sid2,
            reason: StopReason::ToggleSecondPress,
        }]
    );
    clock.advance(Duration::from_secs(DEFAULT_MAX_WAIT_SECS));
    let late = {
        let mut waiter = FakeWaiter::new(&clock);
        let mut rt = InjectionRuntime {
            clock: &clock,
            waiter: &mut waiter,
            targets: &targets,
            sink: &mut sink,
            clipboard: &mut clipboard,
            word_reset: &word_reset,
        };
        ctrl.handle_insert(sid2, "trễ hạn", &mut rt)
    };
    assert_eq!(late.len(), 2);
    assert_eq!(
        late[0],
        HostCommand::SessionCancel {
            session_id: sid2,
            reason: CancelReason::WaitTimeout,
        }
    );
    assert!(matches!(
        late[1],
        HostCommand::InsertResult(r)
            if r.session_id == sid2 && r.status == InsertStatus::SessionExpired
    ));
    assert!(sink.calls.is_empty());
}

#[test]
fn target_change_while_recording_cancels_and_activity_while_waiting_revokes_permit() {
    let clock = FakeClock::new(0);
    let mut ctrl = make_ready_controller();
    let targets = FakeTargetProvider::new(safe_target(0));
    let word_reset = Rc::new(WordResetSync::new());
    let mut sink = FakeVoiceTextSink::new(Rc::clone(&word_reset));
    let mut clipboard = FakeClipboard::with_items(Vec::new());

    // Target change during Recording cancels immediately.
    let cmds1 = ctrl.handle_hotkey_signal(HotkeySignal::PttDown, &clock, &targets);
    let sid1 = extract_started_session(&cmds1);
    targets.update_snapshot(|s| {
        if let Some(w) = s.window.as_mut() {
            w.tab_or_document_token = Some(2);
        }
    });
    assert_eq!(
        ctrl.poll_target(&targets),
        vec![HostCommand::SessionCancel {
            session_id: sid1,
            reason: CancelReason::TargetChangedWhileRecording,
        }]
    );

    // Leaving and returning to the exact same target during Waiting still revokes auto-insert
    // because user_activity_epoch strictly increases on leave AND on return.
    let cmds2 = ctrl.handle_hotkey_signal(HotkeySignal::PttDown, &clock, &targets);
    let sid2 = extract_started_session(&cmds2);
    ctrl.handle_hotkey_signal(HotkeySignal::PttUp, &clock, &targets);

    // Session-control events do NOT advance epoch or revoke permit.
    let epoch_before = ctrl.activity_epoch();
    assert!(
        ctrl.on_user_activity(ActivityEvent::SessionControl)
            .is_empty()
    );
    assert!(
        ctrl.on_user_activity(ActivityEvent::SelfInjected)
            .is_empty()
    );
    assert_eq!(ctrl.activity_epoch(), epoch_before);

    // Switch to another tab, then switch BACK to tab 2.
    let orig_fp = safe_target(0).fingerprint();
    let mut tab2_snap = safe_target(0);
    tab2_snap.window.as_mut().unwrap().tab_or_document_token = Some(2);
    let tab2_fp = tab2_snap.fingerprint();

    let hold_cmds = ctrl.on_user_activity(ActivityEvent::TargetObserved(orig_fp));
    assert_eq!(
        hold_cmds,
        vec![HostCommand::SessionHold {
            session_id: sid2,
            reason: SessionHoldReason::FocusChanged,
        }]
    );
    // Returning to tab 2 increases epoch again and never restores the revoked permit.
    assert!(
        ctrl.on_user_activity(ActivityEvent::TargetObserved(tab2_fp))
            .is_empty()
    );
    assert!(ctrl.activity_epoch() >= epoch_before + 2);

    let insert_cmds = {
        let mut waiter = FakeWaiter::new(&clock);
        let mut rt = InjectionRuntime {
            clock: &clock,
            waiter: &mut waiter,
            targets: &targets,
            sink: &mut sink,
            clipboard: &mut clipboard,
            word_reset: &word_reset,
        };
        ctrl.handle_insert(sid2, "không tự chèn", &mut rt)
    };
    assert!(matches!(
        insert_cmds.as_slice(),
        [HostCommand::InsertResult(r)]
            if r.session_id == sid2 && r.status == InsertStatus::FocusChanged
    ));
    assert!(sink.calls.is_empty());
}

#[test]
fn active_cancellations_hook_reinstall_disconnect_and_agent_cancel_discard_results() {
    let clock = FakeClock::new(0);
    let mut ctrl = make_ready_controller();
    let targets = FakeTargetProvider::new(safe_target(0));
    let word_reset = Rc::new(WordResetSync::new());
    let mut sink = FakeVoiceTextSink::new(Rc::clone(&word_reset));
    let mut clipboard = FakeClipboard::with_items(Vec::new());

    // 1) Lost key-up + hook reinstall never resumes prior session.
    let cmds1 = ctrl.handle_hotkey_signal(HotkeySignal::PttDown, &clock, &targets);
    let sid1 = extract_started_session(&cmds1);
    assert_eq!(
        ctrl.on_hook_lost(),
        vec![HostCommand::SessionCancel {
            session_id: sid1,
            reason: CancelReason::HookLost,
        }]
    );
    assert_eq!(ctrl.phase_kind(), HostPhaseKind::NotReady);
    ctrl.on_hook_restored();
    assert_eq!(ctrl.phase_kind(), HostPhaseKind::Ready);

    // 2) Agent cancel request -> Host replies session.cancel and closes session.
    let cmds2 = ctrl.handle_hotkey_signal(HotkeySignal::TogglePressed, &clock, &targets);
    let sid2 = extract_started_session(&cmds2);
    assert_eq!(
        ctrl.on_agent_cancel_request(sid2),
        vec![HostCommand::SessionCancel {
            session_id: sid2,
            reason: CancelReason::AgentRequested,
        }]
    );

    // 3) IPC disconnect + reconnect: old session cannot be inserted across new connection epoch.
    let cmds3 = ctrl.handle_hotkey_signal(HotkeySignal::PttDown, &clock, &targets);
    let sid3 = extract_started_session(&cmds3);
    ctrl.handle_hotkey_signal(HotkeySignal::PttUp, &clock, &targets);
    let old_conn = ctrl.connection_epoch();
    assert_eq!(
        ctrl.on_ipc_disconnected(),
        vec![HostCommand::SessionCancel {
            session_id: sid3,
            reason: CancelReason::IpcDisconnected,
        }]
    );
    assert!(ctrl.connection_epoch() > old_conn);
    ctrl.set_peer_authenticated(true);
    ctrl.set_agent_ready(true);

    // 4) Escape during Waiting (even after hold) cancels and forces discard.
    let cmds4 = ctrl.handle_hotkey_signal(HotkeySignal::PttDown, &clock, &targets);
    let sid4 = extract_started_session(&cmds4);
    ctrl.handle_hotkey_signal(HotkeySignal::PttUp, &clock, &targets);
    ctrl.on_user_activity(ActivityEvent::MouseClick);
    assert_eq!(
        ctrl.handle_hotkey_signal(HotkeySignal::EscapePressed, &clock, &targets),
        vec![HostCommand::SessionCancel {
            session_id: sid4,
            reason: CancelReason::Escape,
        }]
    );

    // 5) Screen lock, sleep, host release, lost key-up, queue overflow.
    let cmds5 = ctrl.handle_hotkey_signal(HotkeySignal::PttDown, &clock, &targets);
    let sid5 = extract_started_session(&cmds5);
    assert_eq!(
        ctrl.on_screen_locked(),
        vec![HostCommand::SessionCancel {
            session_id: sid5,
            reason: CancelReason::ScreenLocked,
        }]
    );

    let cmds6 = ctrl.handle_hotkey_signal(HotkeySignal::PttDown, &clock, &targets);
    let sid6 = extract_started_session(&cmds6);
    assert_eq!(
        ctrl.on_system_sleep(),
        vec![HostCommand::SessionCancel {
            session_id: sid6,
            reason: CancelReason::SystemSleep,
        }]
    );

    let cmds7 = ctrl.handle_hotkey_signal(HotkeySignal::PttDown, &clock, &targets);
    let sid7 = extract_started_session(&cmds7);
    assert_eq!(
        ctrl.on_lost_key_up(),
        vec![HostCommand::SessionCancel {
            session_id: sid7,
            reason: CancelReason::LostKeyUp,
        }]
    );

    let cmds8 = ctrl.handle_hotkey_signal(HotkeySignal::PttDown, &clock, &targets);
    let sid8 = extract_started_session(&cmds8);
    let mut queue = BoundedSignalQueue::new(1);
    assert!(queue.try_push(HotkeySignal::UserKeyActivity).is_ok());
    assert!(queue.try_push(HotkeySignal::PttUp).is_err());
    assert_eq!(
        ctrl.drain_signal_queue(&mut queue, &clock, &targets),
        vec![HostCommand::SessionCancel {
            session_id: sid8,
            reason: CancelReason::QueueOverflow,
        }]
    );

    let cmds9 = ctrl.handle_hotkey_signal(HotkeySignal::PttDown, &clock, &targets);
    let sid9 = extract_started_session(&cmds9);
    assert_eq!(
        ctrl.on_host_release(),
        vec![
            HostCommand::SessionCancel {
                session_id: sid9,
                reason: CancelReason::HostSwitch,
            },
            HostCommand::HostReleased,
        ]
    );
    assert!(ctrl.should_keyboard_hook_stay_active());
    ctrl.enable_voice_path();

    // Every cancelled session rejects late inserts with InvalidSession (discard).
    for sid in [sid1, sid2, sid3, sid4, sid5, sid6, sid7, sid8, sid9] {
        let mut waiter = FakeWaiter::new(&clock);
        let mut rt = InjectionRuntime {
            clock: &clock,
            waiter: &mut waiter,
            targets: &targets,
            sink: &mut sink,
            clipboard: &mut clipboard,
            word_reset: &word_reset,
        };
        let res = ctrl.handle_insert(sid, "bỏ kết quả", &mut rt);
        assert!(matches!(
            res.as_slice(),
            [HostCommand::InsertResult(r)]
                if r.session_id == sid && r.status == InsertStatus::InvalidSession
        ));
    }
    assert!(sink.calls.is_empty());
}

#[test]
fn sensitive_targets_block_before_mic_and_voice_fault_keeps_keyboard_hook_alive() {
    let clock = FakeClock::new(0);
    let mut id_gen = FakeIdGenerator::new(1);
    id_gen.set_fail_next(false);
    let mut ctrl = HostSessionController::new(SessionConfig::default(), id_gen);
    ctrl.set_peer_authenticated(true);
    ctrl.set_agent_ready(true);
    ctrl.set_hotkey_valid(true);

    // Password field blocks BEFORE opening mic (no SessionStart emitted).
    let mut pw = safe_target(0);
    pw.focus.as_mut().unwrap().is_password_field = Some(true);
    let pw_targets = FakeTargetProvider::new(pw);
    assert_eq!(
        ctrl.handle_hotkey_signal(HotkeySignal::PttDown, &clock, &pw_targets),
        vec![HostCommand::StartBlocked {
            reason: BlockReason::PasswordField,
        }]
    );
    assert_eq!(ctrl.phase_kind(), HostPhaseKind::Ready);

    // Elevated UIPI target blocks BEFORE opening mic.
    let mut elevated = safe_target(0);
    elevated.security.uipi = IntegrityStatus::BlockedElevated;
    let elevated_targets = FakeTargetProvider::new(elevated);
    assert_eq!(
        ctrl.handle_hotkey_signal(HotkeySignal::PttDown, &clock, &elevated_targets),
        vec![HostCommand::StartBlocked {
            reason: BlockReason::ElevatedIntegrityUipi,
        }]
    );

    // Secure Event Input blocks BEFORE opening mic.
    let mut secure = safe_target(0);
    secure.security.secure_event_input = Some(true);
    let secure_targets = FakeTargetProvider::new(secure);
    assert_eq!(
        ctrl.handle_hotkey_signal(HotkeySignal::PttDown, &clock, &secure_targets),
        vec![HostCommand::StartBlocked {
            reason: BlockReason::SecureEventInput,
        }]
    );

    // Entropy fault disables ONLY the voice path while keeping keyboard hook alive.
    let mut failing_id = FakeIdGenerator::new(1);
    failing_id.set_fail_next(true);
    let mut fault_ctrl = HostSessionController::new(SessionConfig::default(), failing_id);
    fault_ctrl.set_peer_authenticated(true);
    fault_ctrl.set_agent_ready(true);
    fault_ctrl.set_hotkey_valid(true);
    let ok_targets = FakeTargetProvider::new(safe_target(0));
    assert_eq!(
        fault_ctrl.handle_hotkey_signal(HotkeySignal::PttDown, &clock, &ok_targets),
        vec![HostCommand::VoicePathDisabled {
            reason: VoiceFaultReason::EntropyUnavailable(IdGenerationError::EntropyUnavailable),
        }]
    );
    assert_eq!(fault_ctrl.phase_kind(), HostPhaseKind::NotReady);
    assert!(fault_ctrl.should_keyboard_hook_stay_active());
}

#[test]
fn poll_target_recording_allows_unverifiable_and_activity_epoch_but_cancels_real_mismatch() {
    let clock = FakeClock::new(0);
    let mut ctrl = make_ready_controller();
    let word_reset = Rc::new(WordResetSync::new());
    let mut sink = FakeVoiceTextSink::new(Rc::clone(&word_reset));
    let mut clipboard = FakeClipboard::with_items(Vec::new());

    // 1) Unknown/unverifiable target allows hold-only recording without poll_target cancelling.
    let mut unknown = safe_target(0);
    unknown.continuity = seamora_host_policy::target::ContinuityConfidence::Unverifiable;
    let unknown_targets = FakeTargetProvider::new(unknown);
    let cmds = ctrl.handle_hotkey_signal(HotkeySignal::PttDown, &clock, &unknown_targets);
    let sid_unknown = extract_started_session(&cmds);
    assert_eq!(ctrl.phase_kind(), HostPhaseKind::Recording);
    assert!(ctrl.poll_target(&unknown_targets).is_empty());
    assert_eq!(ctrl.phase_kind(), HostPhaseKind::Recording);

    // After stopping, poll_target while Waiting revokes permit with UnknownSafety -> HeldUnknownSafety.
    ctrl.handle_hotkey_signal(HotkeySignal::PttUp, &clock, &unknown_targets);
    assert_eq!(ctrl.phase_kind(), HostPhaseKind::Waiting);
    assert_eq!(
        ctrl.poll_target(&unknown_targets),
        vec![HostCommand::SessionHold {
            session_id: sid_unknown,
            reason: SessionHoldReason::UnknownSafety,
        }]
    );
    // Repeated poll_target does not re-emit SessionHold.
    assert!(ctrl.poll_target(&unknown_targets).is_empty());

    let res = {
        let mut waiter = FakeWaiter::new(&clock);
        let mut rt = InjectionRuntime {
            clock: &clock,
            waiter: &mut waiter,
            targets: &unknown_targets,
            sink: &mut sink,
            clipboard: &mut clipboard,
            word_reset: &word_reset,
        };
        ctrl.handle_insert(sid_unknown, "hold only", &mut rt)
    };
    assert!(matches!(
        res.as_slice(),
        [HostCommand::InsertResult(r)]
            if r.session_id == sid_unknown
                && r.status == InsertStatus::HeldUnknownSafety
                && r.status.as_protocol_str() == "held_unknown_safety"
    ));
    assert!(sink.calls.is_empty());

    // 2) User activity advancing epoch during Recording must NOT cancel recording on poll_target.
    let targets = FakeTargetProvider::new(safe_target(0));
    let cmds2 = ctrl.handle_hotkey_signal(HotkeySignal::PttDown, &clock, &targets);
    let sid2 = extract_started_session(&cmds2);
    assert!(ctrl.on_user_activity(ActivityEvent::PhysicalKey).is_empty());
    assert!(ctrl.poll_target(&targets).is_empty());
    assert_eq!(ctrl.phase_kind(), HostPhaseKind::Recording);

    // A transient unverifiable snapshot while Recording also must NOT cancel recording.
    targets.update_snapshot(|s| {
        s.continuity = seamora_host_policy::target::ContinuityConfidence::Unverifiable;
    });
    assert!(ctrl.poll_target(&targets).is_empty());
    assert_eq!(ctrl.phase_kind(), HostPhaseKind::Recording);

    // Restoring verifiability with a real target mismatch (window change) DOES cancel recording.
    targets.update_snapshot(|s| {
        s.continuity = seamora_host_policy::target::ContinuityConfidence::VerifiedEditor;
        s.window.as_mut().unwrap().window_id = 777;
    });
    assert_eq!(
        ctrl.poll_target(&targets),
        vec![HostCommand::SessionCancel {
            session_id: sid2,
            reason: CancelReason::TargetChangedWhileRecording,
        }]
    );
    assert_eq!(ctrl.phase_kind(), HostPhaseKind::Ready);

    // 3) Becoming unverifiable while Waiting revokes permit with UnknownSafety.
    let targets3 = FakeTargetProvider::new(safe_target(0));
    let cmds3 = ctrl.handle_hotkey_signal(HotkeySignal::PttDown, &clock, &targets3);
    let sid3 = extract_started_session(&cmds3);
    ctrl.handle_hotkey_signal(HotkeySignal::PttUp, &clock, &targets3);
    targets3.update_snapshot(|s| {
        s.focus.as_mut().unwrap().element_token = None;
    });
    assert_eq!(
        ctrl.poll_target(&targets3),
        vec![HostCommand::SessionHold {
            session_id: sid3,
            reason: SessionHoldReason::UnknownSafety,
        }]
    );
    let res3 = {
        let mut waiter = FakeWaiter::new(&clock);
        let mut rt = InjectionRuntime {
            clock: &clock,
            waiter: &mut waiter,
            targets: &targets3,
            sink: &mut sink,
            clipboard: &mut clipboard,
            word_reset: &word_reset,
        };
        ctrl.handle_insert(sid3, "unknown while waiting", &mut rt)
    };
    assert!(matches!(
        res3.as_slice(),
        [HostCommand::InsertResult(r)]
            if r.session_id == sid3 && r.status == InsertStatus::HeldUnknownSafety
    ));
    assert!(sink.calls.is_empty());
}

#[test]
fn coarse_container_forbids_clipboard_paste_and_detects_input_source_token_change() {
    use seamora_host_policy::clipboard::ClipboardItem;
    use seamora_host_policy::target::{ContinuityCheck, ContinuityConfidence, ContinuityMismatch};

    // 1) Coarse container with clipboard_paste_allowed=true and unicode_direct_allowed=false
    // must HOLD instead of escalating to clipboard paste.
    let clock = FakeClock::new(1_000);
    let mut snap = safe_target(0);
    snap.continuity = ContinuityConfidence::CoarseContainer;
    snap.app.clipboard_paste_allowed = true;
    snap.app.unicode_direct_allowed = false;
    snap.security.input_source_token = Some(1001);

    let targets = FakeTargetProvider::new(snap.clone());
    let mut ctrl = make_ready_controller();
    let cmds = ctrl.handle_hotkey_signal(HotkeySignal::PttDown, &clock, &targets);
    let sid = extract_started_session(&cmds);
    ctrl.handle_hotkey_signal(HotkeySignal::PttUp, &clock, &targets);

    let word_reset = Rc::new(WordResetSync::new());
    let mut sink = FakeVoiceTextSink::new(Rc::clone(&word_reset));
    let mut clipboard = FakeClipboard::with_items(vec![ClipboardItem {
        format_id: "public.utf8-plain-text".to_string(),
        bytes: b"keep me".to_vec(),
    }]);
    let mut waiter = FakeWaiter::new(&clock);
    let mut rt = InjectionRuntime {
        clock: &clock,
        waiter: &mut waiter,
        targets: &targets,
        sink: &mut sink,
        clipboard: &mut clipboard,
        word_reset: &word_reset,
    };
    let long_text = "a".repeat(120);
    let res = ctrl.handle_insert(sid, &long_text, &mut rt);
    assert!(matches!(
        res.as_slice(),
        [HostCommand::InsertResult(r)]
            if r.session_id == sid && r.status == InsertStatus::HeldUnknownSafety
    ));
    assert!(sink.calls.is_empty(), "coarse container must not paste");
    assert_eq!(clipboard.write_calls, 0);
    assert_eq!(clipboard.items[0].bytes, b"keep me");

    // 2) Switching Dvorak -> ABC changes `input_source_token` even though both are Latin,
    // breaking CoarseContainer continuity.
    let mut switched = snap.clone();
    switched.security.input_source_token = Some(2002);
    assert_eq!(
        snap.check_continuity(&switched),
        ContinuityCheck::Changed(ContinuityMismatch::KeyboardLayoutChanged)
    );
}

#[test]
fn transient_unverifiable_during_recording_invalidates_later_auto_insert() {
    use seamora_host_policy::target::ContinuityConfidence;

    let clock = FakeClock::new(1_000);
    let targets = FakeTargetProvider::new(safe_target(0));
    let mut ctrl = make_ready_controller();

    let cmds = ctrl.handle_hotkey_signal(HotkeySignal::PttDown, &clock, &targets);
    let sid = extract_started_session(&cmds);
    assert_eq!(ctrl.phase_kind(), HostPhaseKind::Recording);

    // Transient accessibility loss while recording does not abort recording, but advances
    // activity epoch so blind-spot recovery cannot silently auto-insert later.
    targets.update_snapshot(|s| {
        s.continuity = ContinuityConfidence::Unverifiable;
    });
    assert!(ctrl.poll_target(&targets).is_empty());
    assert_eq!(ctrl.phase_kind(), HostPhaseKind::Recording);

    // Target looks identical again before PttUp and insertion.
    targets.update_snapshot(|s| {
        s.continuity = ContinuityConfidence::VerifiedEditor;
    });
    ctrl.handle_hotkey_signal(HotkeySignal::PttUp, &clock, &targets);

    let word_reset = Rc::new(WordResetSync::new());
    let mut sink = FakeVoiceTextSink::new(Rc::clone(&word_reset));
    let mut clipboard = FakeClipboard::with_items(Vec::new());
    let mut waiter = FakeWaiter::new(&clock);
    let mut rt = InjectionRuntime {
        clock: &clock,
        waiter: &mut waiter,
        targets: &targets,
        sink: &mut sink,
        clipboard: &mut clipboard,
        word_reset: &word_reset,
    };
    let res = ctrl.handle_insert(sid, "must hold", &mut rt);
    assert!(matches!(
        res.as_slice(),
        [HostCommand::InsertResult(r)]
            if r.session_id == sid && r.status == InsertStatus::FocusChanged
    ));
    assert!(sink.calls.is_empty());
}

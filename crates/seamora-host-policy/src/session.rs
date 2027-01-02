use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use crate::clipboard::{ClipboardBackend, ClipboardRestoreStatus};
use crate::hotkey::{ActivationMode, HotkeySignal};
use crate::inject::{
    HoldReason, InjectionMethod, InjectionOutcome, InjectionRuntime,
    MultilineWithoutClipboardBehavior, VoiceInjectorConfig, VoiceTextInjector, VoiceTextSink,
    Waiter,
};
use crate::target::{
    ActivityEvent, ActivityTracker, BlockReason, ContinuityCheck, ContinuityMismatch,
    StartGuardDecision, TargetDecision, TargetProvider, TargetSnapshot, UnknownReason,
    evaluate_start_guard, evaluate_voice_target,
};
use crate::{
    BoundedSignalQueue, Clock, IdGenerationError, MonotonicTime, SessionId, SessionIdGenerator,
};

/// Default maximum continuous voice recording duration before graceful auto-stop & transcription
/// (295 s: leaves a 5-second margin before the Voice Agent's 300 s hard capture & PCM cap).
pub const DEFAULT_MAX_RECORDING_SECS: u64 = 295;

/// Default maximum time waiting for an `insert` result after `session.stop` (60 seconds, 03-C).
pub const DEFAULT_MAX_WAIT_SECS: u64 = 60;

/// Default bounded history size for closed/consumed/expired session IDs.
pub const DEFAULT_SESSION_HISTORY_LIMIT: usize = 128;

/// Configuration for `HostSessionController`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionConfig {
    pub max_recording_duration: Duration,
    pub max_wait_duration: Duration,
    /// When `false` (default), definitely sensitive targets block before opening mic while
    /// unknown targets allow recording and withhold auto-insertion at insert time.
    pub block_unknown_at_start: bool,
    pub injector: VoiceInjectorConfig,
    pub session_history_limit: usize,
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            max_recording_duration: Duration::from_secs(DEFAULT_MAX_RECORDING_SECS),
            max_wait_duration: Duration::from_secs(DEFAULT_MAX_WAIT_SECS),
            block_unknown_at_start: false,
            injector: VoiceInjectorConfig::default(),
            session_history_limit: DEFAULT_SESSION_HISTORY_LIMIT,
        }
    }
}

/// Host readiness preconditions required before accepting new voice sessions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadinessState {
    pub peer_authenticated: bool,
    pub agent_ready: bool,
    pub hotkey_valid: bool,
    pub hook_healthy: bool,
    pub voice_enabled: bool,
}

impl Default for ReadinessState {
    fn default() -> Self {
        Self {
            peer_authenticated: false,
            agent_ready: false,
            hotkey_valid: false,
            hook_healthy: true,
            voice_enabled: true,
        }
    }
}

impl ReadinessState {
    pub fn is_ready(self) -> bool {
        self.peer_authenticated
            && self.agent_ready
            && self.hotkey_valid
            && self.hook_healthy
            && self.voice_enabled
    }
}

/// Observable high-level state of the Host state machine (03-C).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HostPhaseKind {
    NotReady,
    Ready,
    Recording,
    Waiting,
    Injecting,
}

/// Why recording transitioned to `Waiting`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StopReason {
    PttUp,
    ToggleSecondPress,
    MaxDuration,
}

/// Why auto-insert permission was revoked while `Waiting` (result may still be held for manual
/// display/copy if not subsequently cancelled).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SessionHoldReason {
    FocusChanged,
    UserActivity,
    UnknownSafety,
}

impl SessionHoldReason {
    fn to_insert_status(self) -> InsertStatus {
        match self {
            Self::FocusChanged => InsertStatus::FocusChanged,
            Self::UserActivity => InsertStatus::SessionInterrupted,
            Self::UnknownSafety => InsertStatus::HeldUnknownSafety,
        }
    }
}

/// Why an active session was cancelled and all insert rights discarded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CancelReason {
    Escape,
    ScreenLocked,
    SystemSleep,
    HookLost,
    HostSwitch,
    RecordingTimeout,
    WaitTimeout,
    IpcDisconnected,
    AgentRequested,
    TargetChangedWhileRecording,
    QueueOverflow,
    LostKeyUp,
    AgentUnavailable,
    HotkeyInvalidated,
    VoiceSubsystemFault,
}

/// Fault that disables ONLY the voice path while keeping the keyboard hook active.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VoiceFaultReason {
    EntropyUnavailable(IdGenerationError),
    QueueOverflow,
    InternalPolicyFault,
}

/// Protocol v1 insert outcome codes (aligned with 04-C).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InsertStatus {
    Ok,
    BlockedSecureField,
    BlockedIntegrity,
    FocusChanged,
    SessionInterrupted,
    HeldUnknownSafety,
    HeldEncoding,
    SessionExpired,
    InvalidSession,
    AlreadyConsumed,
    InjectionFailed,
}

impl InsertStatus {
    pub const fn as_protocol_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::BlockedSecureField => "blocked_secure_field",
            Self::BlockedIntegrity => "blocked_integrity",
            Self::FocusChanged => "focus_changed",
            Self::SessionInterrupted => "session_interrupted",
            Self::HeldUnknownSafety => "held_unknown_safety",
            Self::HeldEncoding => "held_encoding",
            Self::SessionExpired => "session_expired",
            Self::InvalidSession => "invalid_session",
            Self::AlreadyConsumed => "already_consumed",
            Self::InjectionFailed => "injection_failed",
        }
    }
}

/// Structured result produced for every `insert` request received from the Agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InsertResult {
    pub session_id: SessionId,
    pub status: InsertStatus,
    pub hold_reason: Option<HoldReason>,
    pub may_be_partial: bool,
    pub method: Option<InjectionMethod>,
    pub batches_sent: usize,
    pub clipboard_restore: Option<ClipboardRestoreStatus>,
}

/// Output commands emitted by `HostSessionController` for the IPC / Host adapter layer.
///
/// Never includes raw keystrokes, window titles, PIDs, or field text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostCommand {
    SessionStart {
        session_id: SessionId,
    },
    SessionStop {
        session_id: SessionId,
        reason: StopReason,
    },
    SessionHold {
        session_id: SessionId,
        reason: SessionHoldReason,
    },
    SessionCancel {
        session_id: SessionId,
        reason: CancelReason,
    },
    InsertResult(InsertResult),
    HostReleased,
    StartBlocked {
        reason: BlockReason,
    },
    StartBlockedUnknown {
        reason: UnknownReason,
    },
    VoicePathDisabled {
        reason: VoiceFaultReason,
    },
}

/// Linear single-use insertion permit; intentionally neither `Copy` nor `Clone`.
#[derive(Debug)]
struct InsertPermit;

#[derive(Debug)]
struct RecordingSession {
    session_id: SessionId,
    connection_epoch: u64,
    recording_deadline: MonotonicTime,
    initial_target: TargetSnapshot,
    mode: ActivationMode,
}

#[derive(Debug)]
struct WaitingSession {
    session_id: SessionId,
    connection_epoch: u64,
    wait_deadline: MonotonicTime,
    initial_target: TargetSnapshot,
    permit: Option<InsertPermit>,
    hold_reason: Option<SessionHoldReason>,
}

#[derive(Debug)]
struct InjectingSession {
    session_id: SessionId,
}

#[derive(Debug)]
enum Phase {
    NotReady,
    Ready,
    Recording(Box<RecordingSession>),
    Waiting(Box<WaitingSession>),
    Injecting(Box<InjectingSession>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClosedKind {
    Consumed,
    Expired,
    Cancelled,
}

/// Bounded ring of closed session IDs for exact duplicate/expired/cancelled classification.
#[derive(Debug, Clone)]
struct ClosedSessionHistory {
    limit: usize,
    order: VecDeque<SessionId>,
    kinds: HashMap<SessionId, ClosedKind>,
}

impl ClosedSessionHistory {
    fn new(limit: usize) -> Self {
        let cap = limit.max(1);
        Self {
            limit: cap,
            order: VecDeque::with_capacity(cap),
            kinds: HashMap::with_capacity(cap),
        }
    }

    fn record(&mut self, id: SessionId, kind: ClosedKind) {
        if self.kinds.insert(id, kind).is_none() {
            if self.order.len() >= self.limit
                && let Some(oldest) = self.order.pop_front()
            {
                self.kinds.remove(&oldest);
            }
            self.order.push_back(id);
        }
    }

    fn lookup(&self, id: SessionId) -> Option<ClosedKind> {
        self.kinds.get(&id).copied()
    }
}

/// Pure safe Rust Host session state machine (03-C).
///
/// Enforces:
/// - At most one active session per connection.
/// - Cryptographically random 128-bit session IDs.
/// - Monotonic deadlines (5 min recording, 60 s waiting).
/// - Strict single-use insertion permit consumed BEFORE invoking `VoiceTextInjector`.
/// - Voice-path fault isolation without disrupting CakCak's keyboard hook.
pub struct HostSessionController<G> {
    config: SessionConfig,
    readiness: ReadinessState,
    phase: Phase,
    connection_epoch: u64,
    activity: ActivityTracker,
    id_gen: G,
    injector: VoiceTextInjector,
    closed: ClosedSessionHistory,
    voice_fault: Option<VoiceFaultReason>,
    last_multiline_opt_in_target: Option<(SessionId, TargetSnapshot)>,
}

impl<G: SessionIdGenerator> HostSessionController<G> {
    pub fn new(config: SessionConfig, id_gen: G) -> Self {
        let injector = VoiceTextInjector::new(config.injector);
        let closed = ClosedSessionHistory::new(config.session_history_limit);
        Self {
            config,
            readiness: ReadinessState::default(),
            phase: Phase::NotReady,
            connection_epoch: 1,
            activity: ActivityTracker::new(),
            id_gen,
            injector,
            closed,
            voice_fault: None,
            last_multiline_opt_in_target: None,
        }
    }

    pub fn config(&self) -> SessionConfig {
        self.config
    }

    /// Dynamically update whether Guarded Clipboard Paste is enabled for future insertions.
    pub fn set_clipboard_paste_enabled(&mut self, enabled: bool) {
        self.config.injector.clipboard.enabled = enabled;
        self.injector.set_clipboard_enabled(enabled);
    }

    /// Dynamically update whether experimental macOS `AXSelectedText` direct write is enabled.
    pub fn set_experimental_macos_ax_write(&mut self, enabled: bool) {
        self.config.injector.experimental_macos_ax_write = enabled;
        self.injector.set_experimental_macos_ax_write(enabled);
    }

    /// Dynamically update multiline handling when Guarded Clipboard Paste is disabled.
    pub fn set_multiline_without_clipboard(&mut self, behavior: MultilineWithoutClipboardBehavior) {
        self.config.injector.multiline_without_clipboard = behavior;
        self.injector.set_multiline_without_clipboard(behavior);
    }

    /// Consumes (single-use) the verified `initial_target` snapshot captured when `session_id`
    /// was held with [`HoldReason::MultilineClipboardOptInRequired`].
    pub fn take_multiline_opt_in_target(
        &mut self,
        session_id: SessionId,
    ) -> Option<TargetSnapshot> {
        if self
            .last_multiline_opt_in_target
            .as_ref()
            .is_some_and(|(sid, _)| *sid == session_id)
        {
            self.last_multiline_opt_in_target
                .take()
                .map(|(_, snap)| snap)
        } else {
            None
        }
    }

    pub fn readiness(&self) -> ReadinessState {
        self.readiness
    }

    pub fn phase_kind(&self) -> HostPhaseKind {
        match &self.phase {
            Phase::NotReady => HostPhaseKind::NotReady,
            Phase::Ready => HostPhaseKind::Ready,
            Phase::Recording(_) => HostPhaseKind::Recording,
            Phase::Waiting(_) => HostPhaseKind::Waiting,
            Phase::Injecting(_) => HostPhaseKind::Injecting,
        }
    }

    pub fn has_active_session(&self) -> bool {
        matches!(
            self.phase,
            Phase::Recording(_) | Phase::Waiting(_) | Phase::Injecting(_)
        )
    }

    pub fn active_session_id(&self) -> Option<SessionId> {
        match &self.phase {
            Phase::Recording(r) => Some(r.session_id),
            Phase::Waiting(w) => Some(w.session_id),
            Phase::Injecting(i) => Some(i.session_id),
            Phase::NotReady | Phase::Ready => None,
        }
    }

    pub fn connection_epoch(&self) -> u64 {
        self.connection_epoch
    }

    pub fn activity_epoch(&self) -> u64 {
        self.activity.epoch()
    }

    pub fn voice_fault(&self) -> Option<VoiceFaultReason> {
        self.voice_fault
    }

    /// Keyboard hook stays alive even when the voice path is disabled due to a fault.
    pub fn should_keyboard_hook_stay_active(&self) -> bool {
        self.readiness.hook_healthy
    }

    fn idle_phase(&self) -> Phase {
        if self.readiness.is_ready() {
            Phase::Ready
        } else {
            Phase::NotReady
        }
    }

    fn refresh_idle_phase(&mut self) {
        if matches!(self.phase, Phase::NotReady | Phase::Ready) {
            self.phase = self.idle_phase();
        }
    }

    /// Update peer authentication status. Moving from authenticated to unauthenticated behaves as
    /// an IPC disconnect, increments `connection_epoch`, and cancels any active session.
    pub fn set_peer_authenticated(&mut self, authenticated: bool) -> Vec<HostCommand> {
        if self.readiness.peer_authenticated == authenticated {
            return Vec::new();
        }
        if !authenticated {
            return self.on_ipc_disconnected();
        }
        self.readiness.peer_authenticated = true;
        self.refresh_idle_phase();
        Vec::new()
    }

    /// Update Agent availability (`voice.state == ready` vs `needs_setup`/`expired`/`error`).
    pub fn set_agent_ready(&mut self, ready: bool) -> Vec<HostCommand> {
        if self.readiness.agent_ready == ready {
            return Vec::new();
        }
        self.readiness.agent_ready = ready;
        if !ready {
            return self.cancel_active(CancelReason::AgentUnavailable);
        }
        self.refresh_idle_phase();
        Vec::new()
    }

    /// Update whether a validated voice hotkey is configured.
    pub fn set_hotkey_valid(&mut self, valid: bool) -> Vec<HostCommand> {
        if self.readiness.hotkey_valid == valid {
            return Vec::new();
        }
        self.readiness.hotkey_valid = valid;
        if !valid {
            return self.cancel_active(CancelReason::HotkeyInvalidated);
        }
        self.refresh_idle_phase();
        Vec::new()
    }

    /// Re-enable voice path explicitly after clearing a fault or Host release.
    pub fn enable_voice_path(&mut self) {
        self.voice_fault = None;
        self.readiness.voice_enabled = true;
        self.refresh_idle_phase();
    }

    /// Disable ONLY the voice path after a fault while keeping the keyboard hook active.
    pub fn disable_voice_on_fault(&mut self, reason: VoiceFaultReason) -> Vec<HostCommand> {
        self.voice_fault = Some(reason);
        self.readiness.voice_enabled = false;
        let mut cmds = self.cancel_active(CancelReason::VoiceSubsystemFault);
        cmds.push(HostCommand::VoicePathDisabled { reason });
        cmds
    }

    /// IPC connection dropped or heartbeat lost: increment connection epoch, cancel active
    /// session, and ensure no old session can survive reconnect.
    pub fn on_ipc_disconnected(&mut self) -> Vec<HostCommand> {
        self.connection_epoch = self.connection_epoch.saturating_add(1);
        self.readiness.peer_authenticated = false;
        self.readiness.agent_ready = false;
        self.last_multiline_opt_in_target = None;
        self.cancel_active(CancelReason::IpcDisconnected)
    }

    /// OS hook died, was disabled, or is being reinstalled. Never resumes the old session.
    pub fn on_hook_lost(&mut self) -> Vec<HostCommand> {
        self.readiness.hook_healthy = false;
        self.last_multiline_opt_in_target = None;
        self.cancel_active(CancelReason::HookLost)
    }

    /// OS hook has been restored and is healthy again (transitions to `Ready` if preconditions
    /// hold, never resuming any prior session).
    pub fn on_hook_restored(&mut self) {
        self.readiness.hook_healthy = true;
        self.refresh_idle_phase();
    }

    pub fn on_screen_locked(&mut self) -> Vec<HostCommand> {
        self.last_multiline_opt_in_target = None;
        self.cancel_active(CancelReason::ScreenLocked)
    }

    pub fn on_system_sleep(&mut self) -> Vec<HostCommand> {
        self.last_multiline_opt_in_target = None;
        self.cancel_active(CancelReason::SystemSleep)
    }

    pub fn on_lost_key_up(&mut self) -> Vec<HostCommand> {
        self.cancel_active(CancelReason::LostKeyUp)
    }

    /// Handle `host.release` before switching Host: cancel any active session, revoke voice
    /// ownership, and emit `HostCommand::HostReleased`. Keyboard hook stays intact.
    pub fn on_host_release(&mut self) -> Vec<HostCommand> {
        self.readiness.voice_enabled = false;
        self.last_multiline_opt_in_target = None;
        let mut cmds = self.cancel_active(CancelReason::HostSwitch);
        cmds.push(HostCommand::HostReleased);
        cmds
    }

    /// Handle `session.cancel.request` from the Agent: close matching active session and reply
    /// with `session.cancel` so both peers close cleanly.
    pub fn on_agent_cancel_request(&mut self, session_id: SessionId) -> Vec<HostCommand> {
        if self.active_session_id() == Some(session_id) {
            return self.cancel_active(CancelReason::AgentRequested);
        }
        vec![HostCommand::SessionCancel {
            session_id,
            reason: CancelReason::AgentRequested,
        }]
    }

    /// Handle bounded callback queue overflow: cancel active session safely.
    pub fn on_queue_overflow(&mut self) -> Vec<HostCommand> {
        self.cancel_active(CancelReason::QueueOverflow)
    }

    /// Advance monotonic deadlines (graceful auto-stop at recording cap, 60 s wait cap).
    pub fn tick<C: Clock>(&mut self, clock: &C) -> Vec<HostCommand> {
        let now = clock.now();
        match &self.phase {
            Phase::Recording(r) if now >= r.recording_deadline => {
                self.stop_recording(StopReason::MaxDuration, clock)
            }
            Phase::Waiting(w) if now >= w.wait_deadline => {
                self.expire_active(CancelReason::WaitTimeout)
            }
            _ => Vec::new(),
        }
    }

    /// Record real user activity (keyboard, click, scroll, target change) or excluded control
    /// events into `ActivityTracker` and apply Recording/Waiting policy.
    pub fn on_user_activity(&mut self, event: ActivityEvent) -> Vec<HostCommand> {
        let is_target_change = matches!(event, ActivityEvent::TargetObserved(_));
        let (_epoch, changed) = self.activity.record(event);
        if !changed {
            return Vec::new();
        }
        self.last_multiline_opt_in_target = None;

        match &mut self.phase {
            Phase::Recording(_) => {
                if is_target_change {
                    return self.cancel_active(CancelReason::TargetChangedWhileRecording);
                }
                Vec::new()
            }
            Phase::Waiting(w) => {
                let reason = if is_target_change {
                    SessionHoldReason::FocusChanged
                } else {
                    SessionHoldReason::UserActivity
                };
                // Revoke auto-insert permit immediately and emit SessionHold once.
                let was_permitted = w.permit.take().is_some();
                if w.hold_reason.is_none() {
                    w.hold_reason = Some(reason);
                }
                if was_permitted {
                    vec![HostCommand::SessionHold {
                        session_id: w.session_id,
                        reason,
                    }]
                } else {
                    Vec::new()
                }
            }
            Phase::NotReady | Phase::Ready | Phase::Injecting(_) => Vec::new(),
        }
    }

    /// Poll the current target while a session is active to detect focus/window/tab changes.
    pub fn poll_target<T: TargetProvider + ?Sized>(&mut self, targets: &T) -> Vec<HostCommand> {
        if !matches!(self.phase, Phase::Recording(_) | Phase::Waiting(_)) {
            return Vec::new();
        }
        let snap = targets.capture_snapshot(self.activity.epoch());
        let continuity = match &self.phase {
            Phase::Recording(r) => r.initial_target.check_continuity(&snap),
            Phase::Waiting(w) => w.initial_target.check_continuity(&snap),
            _ => return Vec::new(),
        };

        let real_mismatch = matches!(
            continuity,
            ContinuityCheck::Changed(m) if m != ContinuityMismatch::ActivityEpochAdvanced
        );
        let recording_lost_verifiability = matches!(
            (&self.phase, continuity),
            (Phase::Recording(r), ContinuityCheck::Unverifiable)
                if evaluate_voice_target(&r.initial_target) == TargetDecision::Allowed
        );
        if real_mismatch || recording_lost_verifiability {
            // Advance activity epoch on real target/security/layout mismatches AND when an
            // initially verified Recording target temporarily becomes Unverifiable, so a transient
            // accessibility blind spot can never silently vanish before auto-insertion.
            let _ = self.activity.bump_epoch(snap.fingerprint());
        }

        match &mut self.phase {
            Phase::Recording(_) => {
                if real_mismatch {
                    self.cancel_active(CancelReason::TargetChangedWhileRecording)
                } else {
                    Vec::new()
                }
            }
            Phase::Waiting(w) => {
                let reason = match continuity {
                    ContinuityCheck::Match => return Vec::new(),
                    ContinuityCheck::Changed(ContinuityMismatch::ActivityEpochAdvanced) => {
                        SessionHoldReason::UserActivity
                    }
                    ContinuityCheck::Changed(_) => SessionHoldReason::FocusChanged,
                    ContinuityCheck::Unverifiable => SessionHoldReason::UnknownSafety,
                };
                let was_permitted = w.permit.take().is_some();
                if w.hold_reason.is_none() {
                    w.hold_reason = Some(reason);
                }
                if was_permitted {
                    vec![HostCommand::SessionHold {
                        session_id: w.session_id,
                        reason,
                    }]
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        }
    }

    /// Drain signals pushed by the non-blocking hook callback queue.
    /// If the queue overflowed, clears pending items and cancels the active session safely.
    pub fn drain_signal_queue<C: Clock, T: TargetProvider + ?Sized>(
        &mut self,
        queue: &mut BoundedSignalQueue<HotkeySignal>,
        clock: &C,
        targets: &T,
    ) -> Vec<HostCommand> {
        let mut cmds = self.tick(clock);
        if queue.take_overflow_latch() {
            queue.clear();
            cmds.extend(self.on_queue_overflow());
            return cmds;
        }
        for signal in queue.drain_all() {
            cmds.extend(self.handle_hotkey_signal(signal, clock, targets));
        }
        cmds
    }

    /// Process a single `HotkeySignal` on the Host state machine.
    pub fn handle_hotkey_signal<C: Clock, T: TargetProvider + ?Sized>(
        &mut self,
        signal: HotkeySignal,
        clock: &C,
        targets: &T,
    ) -> Vec<HostCommand> {
        let mut cmds = self.tick(clock);

        match signal {
            HotkeySignal::EscapePressed => {
                if self.has_active_session() {
                    cmds.extend(self.cancel_active(CancelReason::Escape));
                }
            }
            HotkeySignal::UserKeyActivity => {
                cmds.extend(self.on_user_activity(ActivityEvent::PhysicalKey));
            }
            HotkeySignal::PttDown => {
                if matches!(self.phase, Phase::Ready) {
                    cmds.extend(self.try_start_session(ActivationMode::PushToTalk, clock, targets));
                }
            }
            HotkeySignal::PttUp => {
                if let Phase::Recording(r) = &self.phase
                    && r.mode == ActivationMode::PushToTalk
                {
                    cmds.extend(self.stop_recording(StopReason::PttUp, clock));
                }
            }
            HotkeySignal::TogglePressed => match &self.phase {
                Phase::Ready => {
                    cmds.extend(self.try_start_session(ActivationMode::Toggle, clock, targets));
                }
                Phase::Recording(r) if r.mode == ActivationMode::Toggle => {
                    cmds.extend(self.stop_recording(StopReason::ToggleSecondPress, clock));
                }
                _ => {}
            },
        }

        cmds
    }

    /// Handle an `insert` request from the authenticated Agent.
    ///
    /// Strictly enforces:
    /// - Session must be in `Waiting` for the current connection epoch (rejects pre-stop inserts).
    /// - Single-use `InsertPermit` is consumed BEFORE calling `VoiceTextInjector`.
    /// - Session is closed and recorded as `Consumed` even on partial failure, never retried.
    pub fn handle_insert<C, W, T, S, CB>(
        &mut self,
        session_id: SessionId,
        raw_text: &str,
        runtime: &mut InjectionRuntime<'_, C, W, T, S, CB>,
    ) -> Vec<HostCommand>
    where
        C: Clock,
        W: Waiter,
        T: TargetProvider + ?Sized,
        S: VoiceTextSink,
        CB: ClipboardBackend,
    {
        // Always enforce monotonic deadlines before accepting an insert.
        let mut cmds = self.tick(runtime.clock);
        self.last_multiline_opt_in_target = None;

        let is_matching_waiting = matches!(
            &self.phase,
            Phase::Waiting(w)
                if w.session_id == session_id && w.connection_epoch == self.connection_epoch
        );

        if !is_matching_waiting {
            let status = match &self.phase {
                Phase::Injecting(i) if i.session_id == session_id => InsertStatus::AlreadyConsumed,
                Phase::Recording(r) if r.session_id == session_id => InsertStatus::InvalidSession,
                _ => match self.closed.lookup(session_id) {
                    Some(ClosedKind::Consumed) => InsertStatus::AlreadyConsumed,
                    Some(ClosedKind::Expired) => InsertStatus::SessionExpired,
                    Some(ClosedKind::Cancelled) | None => InsertStatus::InvalidSession,
                },
            };
            cmds.push(HostCommand::InsertResult(InsertResult {
                session_id,
                status,
                hold_reason: None,
                may_be_partial: false,
                method: None,
                batches_sent: 0,
                clipboard_restore: None,
            }));
            return cmds;
        }

        // Transition out of Waiting IMMEDIATELY into Injecting and consume the single-use permit.
        let waiting = match std::mem::replace(
            &mut self.phase,
            Phase::Injecting(Box::new(InjectingSession { session_id })),
        ) {
            Phase::Waiting(w) => w,
            _ => unreachable!("verified Waiting phase above"),
        };

        let WaitingSession {
            session_id,
            initial_target,
            mut permit,
            hold_reason,
            ..
        } = *waiting;

        let result = match permit.take() {
            None => {
                // Auto-insert permit was revoked while Waiting (user activity or focus change).
                let status = hold_reason
                    .map(SessionHoldReason::to_insert_status)
                    .unwrap_or(InsertStatus::SessionInterrupted);
                InsertResult {
                    session_id,
                    status,
                    hold_reason: None,
                    may_be_partial: false,
                    method: None,
                    batches_sent: 0,
                    clipboard_restore: None,
                }
            }
            Some(_consumed_permit) => {
                // Permit is consumed BEFORE any injection begins.
                let outcome =
                    self.injector
                        .inject(&initial_target, self.activity.epoch(), raw_text, runtime);
                if matches!(
                    outcome,
                    InjectionOutcome::Held(HoldReason::MultilineClipboardOptInRequired)
                ) {
                    self.last_multiline_opt_in_target = Some((session_id, initial_target));
                }
                map_injection_outcome(session_id, outcome)
            }
        };

        // Close session permanently; a consumed session can NEVER be inserted a second time.
        self.closed.record(session_id, ClosedKind::Consumed);
        self.phase = self.idle_phase();

        cmds.push(HostCommand::InsertResult(result));
        cmds
    }

    fn try_start_session<C: Clock, T: TargetProvider + ?Sized>(
        &mut self,
        mode: ActivationMode,
        clock: &C,
        targets: &T,
    ) -> Vec<HostCommand> {
        if !self.readiness.is_ready() {
            self.phase = Phase::NotReady;
            return Vec::new();
        }
        self.last_multiline_opt_in_target = None;

        // Capture initial target snapshot and seed ActivityTracker without incrementing epoch
        // for this session-control trigger.
        let mut snapshot = targets.capture_snapshot(self.activity.epoch());
        let fp = snapshot.fingerprint();
        self.activity.seed_target(fp.clone());
        let (epoch, _) = self.activity.record(ActivityEvent::TargetObserved(fp));
        snapshot.user_activity_epoch = epoch;

        // Pre-mic guard: block definitely sensitive targets BEFORE opening the microphone.
        match evaluate_start_guard(&snapshot, self.config.block_unknown_at_start) {
            StartGuardDecision::Block(reason) => {
                return vec![HostCommand::StartBlocked { reason }];
            }
            StartGuardDecision::BlockUnknown(reason) => {
                return vec![HostCommand::StartBlockedUnknown { reason }];
            }
            StartGuardDecision::Allow | StartGuardDecision::AllowHoldOnly(_) => {}
        }

        let session_id = match self.id_gen.next_session_id() {
            Ok(id) => id,
            Err(err) => {
                return self.disable_voice_on_fault(VoiceFaultReason::EntropyUnavailable(err));
            }
        };

        let now = clock.now();
        let recording_deadline = now.saturating_add(self.config.max_recording_duration);

        self.phase = Phase::Recording(Box::new(RecordingSession {
            session_id,
            connection_epoch: self.connection_epoch,
            recording_deadline,
            initial_target: snapshot,
            mode,
        }));

        vec![HostCommand::SessionStart { session_id }]
    }

    fn stop_recording<C: Clock>(&mut self, reason: StopReason, clock: &C) -> Vec<HostCommand> {
        let idle = self.idle_phase();
        let recording = match std::mem::replace(&mut self.phase, idle) {
            Phase::Recording(r) => r,
            other => {
                self.phase = other;
                return Vec::new();
            }
        };

        let now = clock.now();
        let wait_deadline = now.saturating_add(self.config.max_wait_duration);
        let session_id = recording.session_id;

        self.phase = Phase::Waiting(Box::new(WaitingSession {
            session_id,
            connection_epoch: recording.connection_epoch,
            wait_deadline,
            initial_target: recording.initial_target,
            permit: Some(InsertPermit),
            hold_reason: None,
        }));

        vec![HostCommand::SessionStop { session_id, reason }]
    }

    fn cancel_active(&mut self, reason: CancelReason) -> Vec<HostCommand> {
        self.cancel_active_session(reason, ClosedKind::Cancelled)
    }

    fn expire_active(&mut self, reason: CancelReason) -> Vec<HostCommand> {
        self.cancel_active_session(reason, ClosedKind::Expired)
    }

    fn cancel_active_session(
        &mut self,
        reason: CancelReason,
        closed_kind: ClosedKind,
    ) -> Vec<HostCommand> {
        let idle = self.idle_phase();
        let prev = std::mem::replace(&mut self.phase, idle);
        match prev {
            Phase::Recording(r) => {
                self.closed.record(r.session_id, closed_kind);
                vec![HostCommand::SessionCancel {
                    session_id: r.session_id,
                    reason,
                }]
            }
            Phase::Waiting(mut w) => {
                // Explicitly drop any remaining permit.
                let _ = w.permit.take();
                self.closed.record(w.session_id, closed_kind);
                vec![HostCommand::SessionCancel {
                    session_id: w.session_id,
                    reason,
                }]
            }
            Phase::Injecting(i) => {
                self.closed.record(i.session_id, ClosedKind::Consumed);
                vec![HostCommand::SessionCancel {
                    session_id: i.session_id,
                    reason,
                }]
            }
            Phase::NotReady | Phase::Ready => Vec::new(),
        }
    }
}

fn map_injection_outcome(session_id: SessionId, outcome: InjectionOutcome) -> InsertResult {
    match outcome {
        InjectionOutcome::Ok {
            method,
            batches_sent,
            clipboard_restore,
        } => InsertResult {
            session_id,
            status: InsertStatus::Ok,
            hold_reason: None,
            may_be_partial: false,
            method: Some(method),
            batches_sent,
            clipboard_restore,
        },
        InjectionOutcome::PasteTriggered { restore_status } => InsertResult {
            session_id,
            status: InsertStatus::Ok,
            hold_reason: None,
            may_be_partial: false,
            method: Some(InjectionMethod::GuardedClipboardPaste),
            batches_sent: 1,
            clipboard_restore: Some(restore_status),
        },
        InjectionOutcome::PasteIndeterminate { restore_status } => InsertResult {
            session_id,
            status: InsertStatus::InjectionFailed,
            hold_reason: None,
            may_be_partial: true,
            method: Some(InjectionMethod::GuardedClipboardPaste),
            batches_sent: 0,
            clipboard_restore: Some(restore_status),
        },
        InjectionOutcome::Blocked(reason) => {
            let status = match reason {
                BlockReason::SecureEventInput | BlockReason::PasswordField => {
                    InsertStatus::BlockedSecureField
                }
                BlockReason::ElevatedIntegrityUipi
                | BlockReason::MissingAccessibilityPermission
                | BlockReason::ExcludedApp
                | BlockReason::OwnProcess
                | BlockReason::NonLatinKeyboardEngineBypass => InsertStatus::BlockedIntegrity,
            };
            InsertResult {
                session_id,
                status,
                hold_reason: None,
                may_be_partial: false,
                method: None,
                batches_sent: 0,
                clipboard_restore: None,
            }
        }
        InjectionOutcome::Held(hold) => {
            let status = match hold {
                HoldReason::FocusChanged(_) => InsertStatus::FocusChanged,
                HoldReason::ModifiersStillHeldTimeout => InsertStatus::SessionInterrupted,
                HoldReason::LegacyEncoding => InsertStatus::HeldEncoding,
                HoldReason::UnknownSafety(_)
                | HoldReason::ClipboardNotPreservable(_)
                | HoldReason::ClipboardChangedBeforePaste
                | HoldReason::DirectUnicodeDisallowed
                | HoldReason::MultilineClipboardOptInRequired
                | HoldReason::MultilineHeldByPolicy => InsertStatus::HeldUnknownSafety,
            };
            InsertResult {
                session_id,
                status,
                hold_reason: Some(hold),
                may_be_partial: false,
                method: None,
                batches_sent: 0,
                clipboard_restore: None,
            }
        }
        InjectionOutcome::Failed {
            partial,
            batches_sent,
            ..
        } => InsertResult {
            session_id,
            status: InsertStatus::InjectionFailed,
            hold_reason: None,
            may_be_partial: partial,
            method: None,
            batches_sent,
            clipboard_restore: None,
        },
    }
}

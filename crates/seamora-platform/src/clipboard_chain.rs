//! Bounded off-hook clipboard staging and contention-resilient restoration coordinator.
//!
//! Moves multi-format clipboard snapshot capture, native object preparation, transient writes,
//! and restoration off the latency-sensitive OS keyboard hook (`WH_KEYBOARD_LL` / `CGEventTap`)
//! onto a dedicated worker thread so slow delayed-rendering clipboard providers
//! (`WM_RENDERFORMAT` / lazy `NSPasteboardItemDataProvider`) can never stall or evict the hook.
//!
//! Safety invariants:
//! - Worker initialization is asynchronous and non-blocking: `spawn()` never blocks a hook
//!   callback waiting for OS initialization, falling back to Direct delivery (`false`) in 0 ms
//!   until initialization finishes. If the worker handle is dropped while init is stalled, the
//!   worker exits and cleans up immediately upon init return (no orphan threads).
//! - Hook callers wait at most `stage_timeout` (default 35 ms) and fail fast (0 ms) while the
//!   worker is busy in a slow provider.
//! - Native object/handle preparation (`prepare_*`) is separated from destructive clearing
//!   (`commit_*`), and `commit_*` rechecks cancellation, OS clipboard version, and transaction
//!   ownership immediately before clearing existing contents.
//! - On destructive write/restore failures (clipboard cleared before failing), the native backend
//!   re-establishes provable recovery ownership (`RecoveryOwnership`) before releasing the session
//!   so subsequent retries recover the complete original snapshot without ever overwriting an
//!   independent external copy.
//! - Optional OS message-pump waiting (`create_wake_handle` + `wait_and_pump_messages`) lets a
//!   Windows clipboard owner HWND dispatch `WM_DESTROYCLIPBOARD` promptly while idle.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

/// Hard ceiling for hook-thread waiting on clipboard staging (well below OS hook timeout limits).
pub const DEFAULT_HOOK_STAGE_TIMEOUT: Duration = Duration::from_millis(35);

/// Maximum bounded restore retry attempts under transient clipboard contention or partial failure.
const MAX_RESTORE_RETRIES: u32 = 20;

const INIT_PENDING: u8 = 0;
const INIT_READY: u8 = 1;
const INIT_FAILED: u8 = 2;

/// How the worker proves it still owns the clipboard before replacing or restoring it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnershipProof {
    /// Clipboard carries our unique monotonic private transaction marker token at `version`.
    TxToken(u64),
    /// Clipboard was cleared by us and even writing the tiny recovery marker failed; ownership
    /// is verified via native OS clipboard owner identity (e.g. `GetClipboardOwner() == owner`)
    /// at exact `version`.
    NativeOwnerOnly,
}

/// Provable clipboard ownership re-established inside a native session after a destructive clear
/// failed partway through writing or restoring formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecoveryOwnership {
    pub version: u64,
    pub proof: OwnershipProof,
}

/// Failure reasons returned by [`TypingClipboardOps`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardOpError {
    /// Clipboard is temporarily locked by another application (retryable).
    Contended,
    /// Clipboard contains an unpreservable, oversized, or sensitive/concealed format.
    Unpreservable,
    /// External application modified clipboard version or ownership before destructive commit.
    OwnershipChanged,
    /// Staging timed out / was cancelled before destructive native mutation.
    Aborted,
    /// Write or restore failed BEFORE clearing existing clipboard contents.
    WriteFailedUnchanged,
    /// Write or restore failed AFTER clearing existing clipboard contents; `recovery` carries
    /// the newly established provable ownership (`Some`) so retries can recover safely.
    WriteFailedCleared { recovery: Option<RecoveryOwnership> },
}

/// Payload staged for paste-based typing delivery.
#[derive(Debug, Clone)]
pub struct StagePayload {
    pub text: String,
    pub raw_ansi: bool,
}

/// OS-specific clipboard operations executed exclusively on the dedicated clipboard worker thread.
pub trait TypingClipboardOps: Send + 'static {
    type Snapshot: Send + Sync + 'static;
    type PreparedWrite;
    type PreparedRestore;

    /// Optional one-time initialization on the worker thread (e.g. creating an owner HWND).
    /// Returning `false` marks initialization failed so callers stay on Direct delivery.
    fn init_on_worker(&mut self) -> bool {
        true
    }

    /// Optional cleanup when the worker exits (including when dropped during stalled init).
    fn shutdown_on_worker(&mut self) {}

    /// Optional wake callback triggered whenever mailbox state changes (e.g. a Win32 Event for
    /// `MsgWaitForMultipleObjects` so a Windows owner HWND pumps `WM_DESTROYCLIPBOARD` while idle).
    /// Returning `None` uses the default `Condvar` wait.
    fn create_wake_handle(&self) -> Option<Arc<dyn Fn() + Send + Sync>> {
        None
    }

    /// Wait up to `timeout` (`None` = wait until woken or OS message arrives), dispatching any
    /// pending OS window messages before returning. Only called when `create_wake_handle()` is `Some`.
    fn wait_and_pump_messages(&mut self, _timeout: Option<Duration>) {}

    /// Non-blocking drain of any pending OS window messages between worker operations.
    fn pump_messages_nonblocking(&mut self) {}

    /// Lightweight unlocked version query (used to fast-skip restore on external changes).
    fn current_version_unlocked(&mut self) -> Option<u64> {
        None
    }

    /// Begin an exclusive clipboard transaction (e.g. `OpenClipboard(owner_hwnd)`).
    fn begin_session(&mut self) -> Result<(), ClipboardOpError>;

    /// End the exclusive clipboard transaction (e.g. `CloseClipboard()`).
    fn end_session(&mut self);

    /// Read the current OS clipboard version inside an active session.
    fn current_version(&mut self) -> u64;

    /// Read our private transaction token inside an active session, if present.
    fn read_tx_token(&mut self) -> Option<u64>;

    /// Verify that the clipboard is still at `expected_version` AND satisfies `proof`.
    fn verify_ownership(&mut self, expected_version: u64, proof: OwnershipProof) -> bool {
        if self.current_version() != expected_version {
            return false;
        }
        match proof {
            OwnershipProof::TxToken(tok) => self.read_tx_token() == Some(tok),
            OwnershipProof::NativeOwnerOnly => false,
        }
    }

    /// Back up all preservable clipboard formats inside an active session.
    /// Must return `Err(ClipboardOpError::Unpreservable)` for sensitive/concealed password-manager
    /// content, promised/delayed-only unpreservable formats, or oversized payloads.
    fn backup_all_formats(&mut self) -> Result<Self::Snapshot, ClipboardOpError>;

    /// Allocate and populate native objects/handles for transient typing text + `tx_token`
    /// (plus any pre-allocated recovery token handle/array) WITHOUT mutating the clipboard yet.
    fn prepare_transient(
        &mut self,
        payload: &StagePayload,
        tx_token: u64,
        recovery_tx_token: u64,
    ) -> Result<Self::PreparedWrite, ClipboardOpError>;

    /// Recheck `cancelled`, `expected_version`, and `expected_proof` immediately before clearing
    /// the clipboard, then commit `prepared`. If clearing happened before a write failure,
    /// re-establish provable ownership using `recovery_tx_token` before returning
    /// `Err(ClipboardOpError::WriteFailedCleared { recovery })`.
    fn commit_transient(
        &mut self,
        prepared: Self::PreparedWrite,
        expected_version: u64,
        expected_proof: Option<OwnershipProof>,
        recovery_tx_token: u64,
        cancelled: &AtomicBool,
    ) -> Result<(), ClipboardOpError>;

    /// Allocate and populate native objects/handles for every format in `snapshot` (plus any
    /// pre-allocated recovery token handle) WITHOUT mutating the clipboard yet.
    fn prepare_restore(
        &mut self,
        snapshot: &Self::Snapshot,
        recovery_tx_token: u64,
    ) -> Result<Self::PreparedRestore, ClipboardOpError>;

    /// Recheck `expected_version` and `expected_proof` immediately before clearing the clipboard,
    /// then restore `prepared`. If clearing happened before a format restoration failure,
    /// re-establish provable ownership using `recovery_tx_token` before returning
    /// `Err(ClipboardOpError::WriteFailedCleared { recovery })`.
    fn commit_restore(
        &mut self,
        prepared: Self::PreparedRestore,
        expected_version: u64,
        expected_proof: OwnershipProof,
        recovery_tx_token: u64,
    ) -> Result<(), ClipboardOpError>;
}

struct PendingStage {
    payload: StagePayload,
    cancelled: Arc<AtomicBool>,
    reply_tx: mpsc::SyncSender<bool>,
}

struct WorkerMailbox {
    pending_stage: Option<PendingStage>,
    abort_now: bool,
    shutdown: bool,
}

struct ActiveChain<S> {
    original_snapshot: Arc<S>,
    our_written_version: u64,
    proof: OwnershipProof,
    restore_deadline: Instant,
    retry_attempts: u32,
}

struct WorkerShared {
    mailbox: Mutex<WorkerMailbox>,
    condvar: Condvar,
    wake_fn: Option<Arc<dyn Fn() + Send + Sync>>,
    busy: AtomicBool,
    init_state: AtomicU8,
}

impl WorkerShared {
    fn notify_worker(&self) {
        self.condvar.notify_one();
        if let Some(ref wake) = self.wake_fn {
            wake();
        }
    }
}

struct BusyGuard<'a>(&'a AtomicBool);
impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Handle to a dedicated off-hook clipboard staging and restoration worker.
pub struct ClipboardChainWorker {
    shared: Arc<WorkerShared>,
    stage_timeout: Duration,
}

impl ClipboardChainWorker {
    /// Spawn a dedicated clipboard worker thread **without blocking** on OS initialization.
    ///
    /// Returns `None` only if thread creation itself fails. While worker-side initialization
    /// (`init_on_worker`) is still running or if it fails, [`Self::stage`] returns `false`
    /// immediately (0 ms) so keyboard hooks fall back cleanly to Direct delivery.
    pub fn spawn<O: TypingClipboardOps>(
        name: &str,
        mut ops: O,
        restore_delay: Duration,
        stage_timeout: Duration,
    ) -> Option<Self> {
        let wake_fn = ops.create_wake_handle();
        let shared = Arc::new(WorkerShared {
            mailbox: Mutex::new(WorkerMailbox {
                pending_stage: None,
                abort_now: false,
                shutdown: false,
            }),
            condvar: Condvar::new(),
            wake_fn,
            busy: AtomicBool::new(false),
            init_state: AtomicU8::new(INIT_PENDING),
        });
        let worker_shared = Arc::clone(&shared);
        let spawn_res = thread::Builder::new()
            .name(name.to_string())
            .spawn(move || {
                if !ops.init_on_worker() {
                    worker_shared
                        .init_state
                        .store(INIT_FAILED, Ordering::Release);
                    return;
                }
                let already_shut_down = worker_shared
                    .mailbox
                    .lock()
                    .map(|mb| mb.shutdown)
                    .unwrap_or(true);
                if already_shut_down {
                    worker_shared
                        .init_state
                        .store(INIT_FAILED, Ordering::Release);
                    ops.shutdown_on_worker();
                    return;
                }
                worker_shared
                    .init_state
                    .store(INIT_READY, Ordering::Release);
                run_clipboard_worker(worker_shared, ops, restore_delay);
            });
        if spawn_res.is_err() {
            return None;
        }
        Some(Self {
            shared,
            stage_timeout,
        })
    }

    /// Returns `true` once worker-side OS initialization has completed successfully.
    pub fn is_ready(&self) -> bool {
        self.shared.init_state.load(Ordering::Acquire) == INIT_READY
    }

    /// Stage `payload` off the hook thread under a strict `stage_timeout` bound.
    /// Returns `false` immediately (0 ms) if worker initialization has not finished or failed,
    /// or if the worker is busy in a slow provider.
    pub fn stage(&self, payload: StagePayload) -> bool {
        if self.shared.init_state.load(Ordering::Acquire) != INIT_READY
            || self.shared.busy.load(Ordering::Acquire)
        {
            return false;
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        let (reply_tx, reply_rx) = mpsc::sync_channel::<bool>(1);
        {
            let Ok(mut mb) = self.shared.mailbox.lock() else {
                return false;
            };
            if mb.shutdown
                || mb.pending_stage.is_some()
                || self.shared.init_state.load(Ordering::Acquire) != INIT_READY
                || self.shared.busy.load(Ordering::Acquire)
            {
                return false;
            }
            mb.abort_now = false;
            mb.pending_stage = Some(PendingStage {
                payload,
                cancelled: Arc::clone(&cancelled),
                reply_tx,
            });
            self.shared.notify_worker();
        }
        match reply_rx.recv_timeout(self.stage_timeout) {
            Ok(staged) => staged,
            Err(_) => {
                // Hard timeout: mark cancelled so the worker checks cancellation immediately
                // before any destructive native commit (and restores immediately if committed).
                cancelled.store(true, Ordering::Release);
                false
            }
        }
    }

    /// Request immediate restoration of the currently staged typing paste (e.g. if posting
    /// Backspace/paste failed or target identity/safety changed after staging).
    pub fn abort_staged_now(&self) {
        if let Ok(mut mb) = self.shared.mailbox.lock() {
            mb.abort_now = true;
            self.shared.notify_worker();
        }
    }

    #[cfg(test)]
    fn wait_ready_for_test(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            match self.shared.init_state.load(Ordering::Acquire) {
                INIT_READY => return true,
                INIT_FAILED => return false,
                _ => thread::sleep(Duration::from_millis(2)),
            }
        }
        false
    }
}

impl Drop for ClipboardChainWorker {
    fn drop(&mut self) {
        if let Ok(mut mb) = self.shared.mailbox.lock() {
            mb.shutdown = true;
            if let Some(pending) = mb.pending_stage.take() {
                pending.cancelled.store(true, Ordering::Release);
                let _ = pending.reply_tx.try_send(false);
            }
            self.shared.notify_worker();
        }
    }
}

fn retry_backoff(attempt: u32) -> Duration {
    match attempt {
        0..=2 => Duration::from_millis(40),
        3..=6 => Duration::from_millis(80),
        _ => Duration::from_millis(160),
    }
}

fn alloc_tx_token(next_tx_token: &mut u64) -> u64 {
    let tok = *next_tx_token;
    *next_tx_token = next_tx_token.wrapping_add(1).max(1);
    tok
}

fn run_clipboard_worker<O: TypingClipboardOps>(
    shared: Arc<WorkerShared>,
    mut ops: O,
    restore_delay: Duration,
) {
    let mut active: Option<ActiveChain<O::Snapshot>> = None;
    let mut next_tx_token: u64 = 1;
    let uses_custom_wait = shared.wake_fn.is_some();

    loop {
        let (stage_req, abort_now, shutdown) = if uses_custom_wait {
            loop {
                let maybe_work = {
                    let mut mb = shared.mailbox.lock().unwrap_or_else(|e| e.into_inner());
                    if mb.shutdown {
                        Some((mb.pending_stage.take(), false, true))
                    } else if mb.pending_stage.is_some() || mb.abort_now {
                        let st = mb.pending_stage.take();
                        let ab = mb.abort_now;
                        mb.abort_now = false;
                        Some((st, ab, false))
                    } else if active
                        .as_ref()
                        .is_some_and(|c| Instant::now() >= c.restore_deadline)
                    {
                        Some((None, false, false))
                    } else {
                        None
                    }
                };
                if let Some(work) = maybe_work {
                    break work;
                }
                let wait = active
                    .as_ref()
                    .map(|c| c.restore_deadline.saturating_duration_since(Instant::now()));
                // Wait via OS message-aware wait (`MsgWaitForMultipleObjects` on Windows) so
                // `WM_DESTROYCLIPBOARD` is dispatched immediately while idle.
                ops.wait_and_pump_messages(wait);
            }
        } else {
            let mut mb = shared.mailbox.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if mb.shutdown {
                    break (mb.pending_stage.take(), false, true);
                }
                if mb.pending_stage.is_some() || mb.abort_now {
                    let st = mb.pending_stage.take();
                    let ab = mb.abort_now;
                    mb.abort_now = false;
                    break (st, ab, false);
                }
                if let Some(ref chain) = active {
                    let now = Instant::now();
                    if now >= chain.restore_deadline {
                        break (None, false, false);
                    }
                    let wait = chain.restore_deadline.saturating_duration_since(now);
                    let (next_mb, _) = shared
                        .condvar
                        .wait_timeout(mb, wait)
                        .unwrap_or_else(|e| e.into_inner());
                    mb = next_mb;
                } else {
                    mb = shared.condvar.wait(mb).unwrap_or_else(|e| e.into_inner());
                }
            }
        };

        if let Some(req) = stage_req {
            if shutdown || req.cancelled.load(Ordering::Acquire) {
                let _ = req.reply_tx.try_send(false);
            } else {
                shared.busy.store(true, Ordering::Release);
                let _busy = BusyGuard(&shared.busy);
                let ok = perform_stage(
                    &mut ops,
                    &mut active,
                    &mut next_tx_token,
                    restore_delay,
                    &req.payload,
                    &req.cancelled,
                );
                let _ = req.reply_tx.try_send(ok);
            }
            ops.pump_messages_nonblocking();
        }

        if shutdown {
            if active.is_some() {
                attempt_restore(&mut ops, &mut active, &mut next_tx_token);
                ops.pump_messages_nonblocking();
            }
            break;
        }

        if active.is_some()
            && (abort_now
                || active
                    .as_ref()
                    .is_some_and(|c| Instant::now() >= c.restore_deadline))
        {
            shared.busy.store(true, Ordering::Release);
            let _busy = BusyGuard(&shared.busy);
            attempt_restore(&mut ops, &mut active, &mut next_tx_token);
            ops.pump_messages_nonblocking();
        }
    }

    ops.shutdown_on_worker();
}

fn perform_stage<O: TypingClipboardOps>(
    ops: &mut O,
    active: &mut Option<ActiveChain<O::Snapshot>>,
    next_tx_token: &mut u64,
    restore_delay: Duration,
    payload: &StagePayload,
    cancelled: &AtomicBool,
) -> bool {
    if cancelled.load(Ordering::Acquire) {
        return false;
    }
    if ops.begin_session().is_err() {
        return false;
    }

    let ver_before = ops.current_version();
    let reused = active.as_ref().and_then(|c| {
        if ver_before == c.our_written_version
            && ops.verify_ownership(c.our_written_version, c.proof)
        {
            Some((Arc::clone(&c.original_snapshot), c.proof))
        } else {
            None
        }
    });

    let (original_snapshot, expected_proof) = if let Some((snap, proof)) = reused {
        (snap, Some(proof))
    } else {
        // Fresh burst or external copy `B` replaced our previous paste: discard stale chain.
        *active = None;
        let Ok(snap) = ops.backup_all_formats() else {
            ops.end_session();
            return false;
        };
        // Re-check cancellation and external clipboard changes AFTER potentially slow backup!
        if cancelled.load(Ordering::Acquire) || ops.current_version() != ver_before {
            ops.end_session();
            return false;
        }
        (Arc::new(snap), None)
    };

    let tx_token = alloc_tx_token(next_tx_token);
    let recovery_tx_token = alloc_tx_token(next_tx_token);

    // Prepare native objects/handles BEFORE clearing or mutating the clipboard.
    let Ok(prepared) = ops.prepare_transient(payload, tx_token, recovery_tx_token) else {
        ops.end_session();
        return false;
    };

    match ops.commit_transient(
        prepared,
        ver_before,
        expected_proof,
        recovery_tx_token,
        cancelled,
    ) {
        Ok(()) => {}
        Err(ClipboardOpError::OwnershipChanged) => {
            *active = None;
            ops.end_session();
            return false;
        }
        Err(ClipboardOpError::WriteFailedCleared { recovery }) => {
            // Clipboard was cleared by us before failing: attempt guarded rollback ONLY if we
            // still hold provable recovery ownership, never blindly over an external copy.
            if let Some(rec) = recovery {
                let rb_recovery_tx = alloc_tx_token(next_tx_token);
                let rb_res = ops
                    .prepare_restore(&original_snapshot, rb_recovery_tx)
                    .and_then(|prep| {
                        ops.commit_restore(prep, rec.version, rec.proof, rb_recovery_tx)
                    });
                match rb_res {
                    Ok(()) | Err(ClipboardOpError::OwnershipChanged) => {
                        *active = None;
                    }
                    Err(ClipboardOpError::WriteFailedCleared {
                        recovery: Some(rec2),
                    }) => {
                        *active = Some(ActiveChain {
                            original_snapshot,
                            our_written_version: rec2.version,
                            proof: rec2.proof,
                            restore_deadline: Instant::now() + retry_backoff(0),
                            retry_attempts: 1,
                        });
                    }
                    Err(ClipboardOpError::WriteFailedCleared { recovery: None }) => {
                        *active = None;
                    }
                    Err(_) => {
                        *active = Some(ActiveChain {
                            original_snapshot,
                            our_written_version: rec.version,
                            proof: rec.proof,
                            restore_deadline: Instant::now() + retry_backoff(0),
                            retry_attempts: 1,
                        });
                    }
                }
            } else {
                *active = None;
            }
            ops.end_session();
            return false;
        }
        Err(_) => {
            ops.end_session();
            return false;
        }
    }

    let ver_after = ops.current_version();
    // Verify our transaction marker is STILL on the clipboard immediately after sampling
    // `ver_after` so an external app that copied in between can never be overwritten on restore.
    if ops.read_tx_token() != Some(tx_token) {
        *active = None;
        ops.end_session();
        return false;
    }

    ops.end_session();

    // If hook timed out right as commit finished, immediately restore instead of leaving transient
    // typing text on the clipboard.
    if cancelled.load(Ordering::Acquire) {
        *active = Some(ActiveChain {
            original_snapshot,
            our_written_version: ver_after,
            proof: OwnershipProof::TxToken(tx_token),
            restore_deadline: Instant::now(),
            retry_attempts: 0,
        });
        attempt_restore(ops, active, next_tx_token);
        return false;
    }

    *active = Some(ActiveChain {
        original_snapshot,
        our_written_version: ver_after,
        proof: OwnershipProof::TxToken(tx_token),
        restore_deadline: Instant::now() + restore_delay,
        retry_attempts: 0,
    });
    true
}

fn schedule_restore_retry<S>(
    active: &mut Option<ActiveChain<S>>,
    next_rec: Option<RecoveryOwnership>,
) {
    let Some(chain) = active.as_mut() else {
        return;
    };
    if let Some(rec) = next_rec {
        chain.our_written_version = rec.version;
        chain.proof = rec.proof;
    }
    if chain.retry_attempts < MAX_RESTORE_RETRIES {
        let delay = retry_backoff(chain.retry_attempts);
        chain.retry_attempts += 1;
        chain.restore_deadline = Instant::now() + delay;
    } else {
        *active = None;
    }
}

fn attempt_restore<O: TypingClipboardOps>(
    ops: &mut O,
    active: &mut Option<ActiveChain<O::Snapshot>>,
    next_tx_token: &mut u64,
) {
    let Some(chain) = active.as_ref() else {
        return;
    };
    let expected_version = chain.our_written_version;
    let expected_proof = chain.proof;

    if let Some(unlocked_ver) = ops.current_version_unlocked()
        && unlocked_ver != expected_version
    {
        // External application replaced the clipboard; never overwrite it.
        *active = None;
        return;
    }

    if ops.begin_session().is_err() {
        // Temporary contention: retain original snapshot and retry with bounded backoff.
        schedule_restore_retry(active, None);
        return;
    }

    if !ops.verify_ownership(expected_version, expected_proof) {
        // External copy occurred: preserve it and drop our chain.
        ops.end_session();
        *active = None;
        return;
    }

    let recovery_tx_token = alloc_tx_token(next_tx_token);
    let snapshot_ref = Arc::clone(&active.as_ref().unwrap().original_snapshot);
    let prepared = match ops.prepare_restore(&snapshot_ref, recovery_tx_token) {
        Ok(p) => p,
        Err(_) => {
            ops.end_session();
            schedule_restore_retry(active, None);
            return;
        }
    };

    let restore_res = ops.commit_restore(
        prepared,
        expected_version,
        expected_proof,
        recovery_tx_token,
    );
    ops.end_session();

    match restore_res {
        Ok(()) | Err(ClipboardOpError::OwnershipChanged) => {
            *active = None;
        }
        Err(ClipboardOpError::WriteFailedCleared {
            recovery: Some(rec),
        }) => {
            // Destructive partial failure: update ownership to the newly stamped recovery token +
            // version so the next retry recovers the COMPLETE original snapshot (while still
            // refusing to overwrite any independent external copy).
            schedule_restore_retry(active, Some(rec));
        }
        Err(ClipboardOpError::WriteFailedCleared { recovery: None }) => {
            // Ownership could not be re-established after clear; do not risk overwriting unknown
            // external clipboard contents later.
            *active = None;
        }
        Err(_) => {
            // Non-destructive failure (clipboard still has `expected_version` + `expected_proof`):
            // retain snapshot and retry with bounded backoff.
            schedule_restore_retry(active, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct MockContent {
        formats: Vec<(String, Vec<u8>)>,
        tx_token: Option<u64>,
        owned_by_us: bool,
        has_privacy_flags: bool,
    }

    struct MockClipboardState {
        version: u64,
        content: MockContent,
        init_delay: Option<Duration>,
        shutdown_called: bool,
        contend_restore_opens: usize,
        fail_restore_unchanged: usize,
        fail_restore_after_clear_partial: usize,
        fail_transient_after_clear_with_ext_before_stamp: Option<MockContent>,
        fail_restore_after_clear_with_ext_before_stamp: Option<MockContent>,
        external_copy_after_partial_restore: Option<MockContent>,
        backup_delay: Option<Duration>,
        reject_sensitive_backup: bool,
        enforce_privacy_format_policy: bool,
        external_copy_during_backup: Option<MockContent>,
        external_copy_during_prepare_transient: Option<MockContent>,
        external_copy_during_prepare_restore: Option<MockContent>,
        external_copy_after_write: Option<MockContent>,
        writes_performed: usize,
        pumped_messages: usize,
        pending_messages: usize,
    }

    struct MockOps {
        state: Arc<Mutex<MockClipboardState>>,
        restore_calls: Arc<AtomicUsize>,
        custom_wake: Option<(Arc<Mutex<bool>>, Arc<Condvar>)>,
    }

    impl TypingClipboardOps for MockOps {
        type Snapshot = Vec<(String, Vec<u8>)>;
        type PreparedWrite = (StagePayload, u64);
        type PreparedRestore = Vec<(String, Vec<u8>)>;

        fn init_on_worker(&mut self) -> bool {
            let delay = self.state.lock().unwrap().init_delay.take();
            if let Some(d) = delay {
                thread::sleep(d);
            }
            true
        }

        fn shutdown_on_worker(&mut self) {
            self.state.lock().unwrap().shutdown_called = true;
        }

        fn create_wake_handle(&self) -> Option<Arc<dyn Fn() + Send + Sync>> {
            let (flag, cv) = self.custom_wake.as_ref()?;
            let flag = Arc::clone(flag);
            let cv = Arc::clone(cv);
            Some(Arc::new(move || {
                *flag.lock().unwrap() = true;
                cv.notify_all();
            }))
        }

        fn wait_and_pump_messages(&mut self, timeout: Option<Duration>) {
            let Some((flag, cv)) = self.custom_wake.clone() else {
                return;
            };
            // Pump pending messages first.
            self.pump_messages_nonblocking();
            let mut woke = flag.lock().unwrap();
            if !*woke {
                let wait = timeout.unwrap_or(Duration::from_millis(50));
                let (next, _) = cv.wait_timeout(woke, wait).unwrap();
                woke = next;
            }
            *woke = false;
            drop(woke);
            self.pump_messages_nonblocking();
        }

        fn pump_messages_nonblocking(&mut self) {
            let mut st = self.state.lock().unwrap();
            if st.pending_messages > 0 {
                st.pumped_messages += st.pending_messages;
                st.pending_messages = 0;
            }
        }

        fn current_version_unlocked(&mut self) -> Option<u64> {
            Some(self.state.lock().unwrap().version)
        }

        fn begin_session(&mut self) -> Result<(), ClipboardOpError> {
            let mut st = self.state.lock().unwrap();
            if st.contend_restore_opens > 0 && st.content.tx_token.is_some() {
                st.contend_restore_opens -= 1;
                return Err(ClipboardOpError::Contended);
            }
            Ok(())
        }

        fn end_session(&mut self) {}

        fn current_version(&mut self) -> u64 {
            self.state.lock().unwrap().version
        }

        fn read_tx_token(&mut self) -> Option<u64> {
            self.state.lock().unwrap().content.tx_token
        }

        fn verify_ownership(&mut self, expected_version: u64, proof: OwnershipProof) -> bool {
            let st = self.state.lock().unwrap();
            if st.version != expected_version {
                return false;
            }
            match proof {
                OwnershipProof::TxToken(tok) => st.content.tx_token == Some(tok),
                OwnershipProof::NativeOwnerOnly => st.content.owned_by_us,
            }
        }

        fn backup_all_formats(&mut self) -> Result<Self::Snapshot, ClipboardOpError> {
            let (delay, ext_during, reject, privacy_reject, snap) = {
                let mut st = self.state.lock().unwrap();
                let privacy_reject =
                    st.enforce_privacy_format_policy && st.content.has_privacy_flags;
                (
                    st.backup_delay.take(),
                    st.external_copy_during_backup.take(),
                    st.reject_sensitive_backup,
                    privacy_reject,
                    st.content.formats.clone(),
                )
            };
            if reject || privacy_reject {
                return Err(ClipboardOpError::Unpreservable);
            }
            if let Some(d) = delay {
                thread::sleep(d);
            }
            if let Some(ext) = ext_during {
                let mut st = self.state.lock().unwrap();
                st.version += 1;
                st.content = ext;
            }
            Ok(snap)
        }

        fn prepare_transient(
            &mut self,
            payload: &StagePayload,
            tx_token: u64,
            _recovery_tx_token: u64,
        ) -> Result<Self::PreparedWrite, ClipboardOpError> {
            // Simulate external copy arriving WHILE native objects are prepared!
            let ext = self
                .state
                .lock()
                .unwrap()
                .external_copy_during_prepare_transient
                .take();
            if let Some(ext_content) = ext {
                let mut st = self.state.lock().unwrap();
                st.version += 1;
                st.content = ext_content;
            }
            Ok((payload.clone(), tx_token))
        }

        fn commit_transient(
            &mut self,
            prepared: Self::PreparedWrite,
            expected_version: u64,
            expected_proof: Option<OwnershipProof>,
            recovery_tx_token: u64,
            cancelled: &AtomicBool,
        ) -> Result<(), ClipboardOpError> {
            if cancelled.load(Ordering::Acquire) {
                return Err(ClipboardOpError::Aborted);
            }
            let mut st = self.state.lock().unwrap();
            if st.version != expected_version {
                return Err(ClipboardOpError::OwnershipChanged);
            }
            if let Some(proof) = expected_proof {
                let ok = match proof {
                    OwnershipProof::TxToken(tok) => st.content.tx_token == Some(tok),
                    OwnershipProof::NativeOwnerOnly => st.content.owned_by_us,
                };
                if !ok {
                    return Err(ClipboardOpError::OwnershipChanged);
                }
            }
            if let Some(ext_before_stamp) =
                st.fail_transient_after_clear_with_ext_before_stamp.take()
            {
                // Clear clipboard (`cleared_ver`), write fails, and BEFORE recovery stamping runs
                // an independent external copy arrives -> recovery stamping sees version mismatch
                // and MUST abandon without erasing the external copy!
                st.version += 1;
                let cleared_ver = st.version;
                st.content = MockContent {
                    formats: Vec::new(),
                    tx_token: None,
                    owned_by_us: true,
                    has_privacy_flags: false,
                };
                // External copy arrives before recovery stamping.
                st.version += 1;
                st.content = ext_before_stamp;
                let recovery = if st.version == cleared_ver {
                    st.version += 1;
                    st.content.tx_token = Some(recovery_tx_token);
                    st.content.has_privacy_flags = true;
                    Some(RecoveryOwnership {
                        version: st.version,
                        proof: OwnershipProof::TxToken(recovery_tx_token),
                    })
                } else {
                    None
                };
                return Err(ClipboardOpError::WriteFailedCleared { recovery });
            }
            let (payload, tx_token) = prepared;
            st.writes_performed += 1;
            st.version += 1;
            st.content = MockContent {
                formats: vec![("text".into(), payload.text.as_bytes().to_vec())],
                tx_token: Some(tx_token),
                owned_by_us: true,
                has_privacy_flags: true,
            };
            if let Some(ext) = st.external_copy_after_write.take() {
                st.version += 1;
                st.content = ext;
            }
            Ok(())
        }

        fn prepare_restore(
            &mut self,
            snapshot: &Self::Snapshot,
            _recovery_tx_token: u64,
        ) -> Result<Self::PreparedRestore, ClipboardOpError> {
            let ext = self
                .state
                .lock()
                .unwrap()
                .external_copy_during_prepare_restore
                .take();
            if let Some(ext_content) = ext {
                let mut st = self.state.lock().unwrap();
                st.version += 1;
                st.content = ext_content;
            }
            Ok(snapshot.clone())
        }

        fn commit_restore(
            &mut self,
            prepared: Self::PreparedRestore,
            expected_version: u64,
            expected_proof: OwnershipProof,
            recovery_tx_token: u64,
        ) -> Result<(), ClipboardOpError> {
            self.restore_calls.fetch_add(1, Ordering::AcqRel);
            let mut st = self.state.lock().unwrap();
            if st.version != expected_version {
                return Err(ClipboardOpError::OwnershipChanged);
            }
            let ok = match expected_proof {
                OwnershipProof::TxToken(tok) => st.content.tx_token == Some(tok),
                OwnershipProof::NativeOwnerOnly => st.content.owned_by_us,
            };
            if !ok {
                return Err(ClipboardOpError::OwnershipChanged);
            }
            if st.fail_restore_unchanged > 0 {
                st.fail_restore_unchanged -= 1;
                return Err(ClipboardOpError::WriteFailedUnchanged);
            }
            if let Some(ext_before_stamp) = st.fail_restore_after_clear_with_ext_before_stamp.take()
            {
                // Clear clipboard (`cleared_ver`), restore write fails, and an external app copies
                // BEFORE recovery stamping -> version != cleared_ver -> recovery stamping MUST NOT
                // overwrite the external copy!
                st.version += 1;
                let cleared_ver = st.version;
                st.content = MockContent {
                    formats: Vec::new(),
                    tx_token: None,
                    owned_by_us: true,
                    has_privacy_flags: false,
                };
                st.version += 1;
                st.content = ext_before_stamp;
                let recovery = if st.version == cleared_ver {
                    st.version += 1;
                    st.content.tx_token = Some(recovery_tx_token);
                    st.content.has_privacy_flags = true;
                    Some(RecoveryOwnership {
                        version: st.version,
                        proof: OwnershipProof::TxToken(recovery_tx_token),
                    })
                } else {
                    None
                };
                return Err(ClipboardOpError::WriteFailedCleared { recovery });
            }
            if st.fail_restore_after_clear_partial > 0 {
                // Destructive partial restore: clears clipboard (removes old TX token and bumps
                // version), writes only the FIRST format, fails on format #2, then re-stamps
                // `recovery_tx_token` before releasing session!
                st.fail_restore_after_clear_partial -= 1;
                st.version += 1;
                let partial = prepared.first().cloned().into_iter().collect();
                st.content = MockContent {
                    formats: partial,
                    tx_token: Some(recovery_tx_token),
                    owned_by_us: true,
                    has_privacy_flags: true,
                };
                let rec_ver = st.version;
                if let Some(ext) = st.external_copy_after_partial_restore.take() {
                    st.version += 1;
                    st.content = ext;
                }
                return Err(ClipboardOpError::WriteFailedCleared {
                    recovery: Some(RecoveryOwnership {
                        version: rec_ver,
                        proof: OwnershipProof::TxToken(recovery_tx_token),
                    }),
                });
            }
            st.version += 1;
            // Completed restoration restores ONLY original formats (never adds transient privacy flags).
            st.content = MockContent {
                formats: prepared,
                tx_token: None,
                owned_by_us: true,
                has_privacy_flags: false,
            };
            Ok(())
        }
    }

    fn make_state(formats: Vec<(&str, &[u8])>) -> Arc<Mutex<MockClipboardState>> {
        Arc::new(Mutex::new(MockClipboardState {
            version: 1,
            content: MockContent {
                formats: formats
                    .into_iter()
                    .map(|(k, v)| (k.to_string(), v.to_vec()))
                    .collect(),
                tx_token: None,
                owned_by_us: false,
                has_privacy_flags: false,
            },
            init_delay: None,
            shutdown_called: false,
            contend_restore_opens: 0,
            fail_restore_unchanged: 0,
            fail_restore_after_clear_partial: 0,
            fail_transient_after_clear_with_ext_before_stamp: None,
            fail_restore_after_clear_with_ext_before_stamp: None,
            external_copy_after_partial_restore: None,
            backup_delay: None,
            reject_sensitive_backup: false,
            enforce_privacy_format_policy: false,
            external_copy_during_backup: None,
            external_copy_during_prepare_transient: None,
            external_copy_during_prepare_restore: None,
            external_copy_after_write: None,
            writes_performed: 0,
            pumped_messages: 0,
            pending_messages: 0,
        }))
    }

    #[test]
    fn contention_and_partial_destructive_restore_failure_recover_complete_snapshot() {
        // Multi-format original clipboard (2 formats); first restore clears clipboard, writes
        // ONLY format #1, removes old TX token, bumps version, and fails on format #2!
        let state = make_state(vec![
            ("png", b"\x89PNG\x00\x01\x02"),
            ("html", b"<b>Hello</b>"),
        ]);
        state.lock().unwrap().contend_restore_opens = 2;
        state.lock().unwrap().fail_restore_unchanged = 1;
        state.lock().unwrap().fail_restore_after_clear_partial = 1;
        let restore_calls = Arc::new(AtomicUsize::new(0));
        let worker = ClipboardChainWorker::spawn(
            "test-clip-partial-restore",
            MockOps {
                state: Arc::clone(&state),
                restore_calls: Arc::clone(&restore_calls),
                custom_wake: None,
            },
            Duration::from_millis(20),
            Duration::from_millis(100),
        )
        .unwrap();
        assert!(worker.wait_ready_for_test(Duration::from_secs(1)));

        assert!(worker.stage(StagePayload {
            text: "việt".into(),
            raw_ansi: false,
        }));

        // Wait for contention retries (2x) + unchanged failure (1x) + partial destructive failure
        // (1x) + complete recovery restore!
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if state.lock().unwrap().content.tx_token.is_none() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }

        let st = state.lock().unwrap();
        assert_eq!(
            st.content.formats,
            vec![
                ("png".to_string(), b"\x89PNG\x00\x01\x02".to_vec()),
                ("html".to_string(), b"<b>Hello</b>".to_vec()),
            ],
            "complete original multi-format snapshot must be recovered after partial failure"
        );
        assert_eq!(st.content.tx_token, None);
        assert_eq!(restore_calls.load(Ordering::Acquire), 3);

        // Also verify: if an independent external copy arrives AFTER a partial destructive failure,
        // the recovery retry MUST preserve that external copy and never overwrite it.
        drop(st);
        let state2 = make_state(vec![("f1", b"one"), ("f2", b"two")]);
        state2.lock().unwrap().fail_restore_after_clear_partial = 1;
        state2.lock().unwrap().external_copy_after_partial_restore = Some(MockContent {
            formats: vec![("text".into(), b"user_new_copy".to_vec())],
            tx_token: None,
            owned_by_us: false,
            has_privacy_flags: false,
        });
        let worker2 = ClipboardChainWorker::spawn(
            "test-clip-partial-ext",
            MockOps {
                state: Arc::clone(&state2),
                restore_calls: Arc::new(AtomicUsize::new(0)),
                custom_wake: None,
            },
            Duration::from_millis(20),
            Duration::from_millis(100),
        )
        .unwrap();
        assert!(worker2.wait_ready_for_test(Duration::from_secs(1)));
        assert!(worker2.stage(StagePayload {
            text: "tmp".into(),
            raw_ansi: false,
        }));
        thread::sleep(Duration::from_millis(150));
        assert_eq!(
            state2.lock().unwrap().content.formats,
            vec![("text".to_string(), b"user_new_copy".to_vec())]
        );
    }

    #[test]
    fn slow_clipboard_provider_returns_within_hook_budget_without_mutating_clipboard() {
        let state = make_state(vec![("excel", b"BIG_SHEET")]);
        state.lock().unwrap().backup_delay = Some(Duration::from_millis(200));
        let worker = ClipboardChainWorker::spawn(
            "test-clip-slow",
            MockOps {
                state: Arc::clone(&state),
                restore_calls: Arc::new(AtomicUsize::new(0)),
                custom_wake: None,
            },
            Duration::from_millis(20),
            Duration::from_millis(30),
        )
        .unwrap();
        assert!(worker.wait_ready_for_test(Duration::from_secs(1)));

        let started = Instant::now();
        let staged = worker.stage(StagePayload {
            text: "tiếng".into(),
            raw_ansi: false,
        });
        let elapsed = started.elapsed();

        assert!(!staged, "slow provider must time out and fall back");
        assert!(
            elapsed < Duration::from_millis(120),
            "hook thread waited too long: {elapsed:?}"
        );

        // Wait until slow backup completes on worker thread and verify clipboard was NEVER mutated.
        thread::sleep(Duration::from_millis(240));
        let st = state.lock().unwrap();
        assert_eq!(st.writes_performed, 0);
        assert_eq!(
            st.content.formats,
            vec![("excel".to_string(), b"BIG_SHEET".to_vec())]
        );
    }

    #[test]
    fn external_copy_during_backup_object_prep_or_after_write_is_never_overwritten() {
        // Case 1: external copy occurs during backup_all_formats().
        let state1 = make_state(vec![("text", b"old_A")]);
        state1.lock().unwrap().external_copy_during_backup = Some(MockContent {
            formats: vec![("text".into(), b"fresh_B".to_vec())],
            tx_token: None,
            owned_by_us: false,
            has_privacy_flags: false,
        });
        let worker1 = ClipboardChainWorker::spawn(
            "test-clip-ext-during",
            MockOps {
                state: Arc::clone(&state1),
                restore_calls: Arc::new(AtomicUsize::new(0)),
                custom_wake: None,
            },
            Duration::from_millis(20),
            Duration::from_millis(100),
        )
        .unwrap();
        assert!(worker1.wait_ready_for_test(Duration::from_secs(1)));
        assert!(!worker1.stage(StagePayload {
            text: "syllable".into(),
            raw_ansi: false,
        }));
        assert_eq!(
            state1.lock().unwrap().content.formats,
            vec![("text".to_string(), b"fresh_B".to_vec())]
        );
        assert_eq!(state1.lock().unwrap().writes_performed, 0);

        // Case 2: external copy occurs during native object preparation (`prepare_transient`).
        let state2 = make_state(vec![("text", b"old_A")]);
        state2
            .lock()
            .unwrap()
            .external_copy_during_prepare_transient = Some(MockContent {
            formats: vec![("text".into(), b"fresh_during_prep".to_vec())],
            tx_token: None,
            owned_by_us: false,
            has_privacy_flags: false,
        });
        let worker2 = ClipboardChainWorker::spawn(
            "test-clip-ext-prep-stage",
            MockOps {
                state: Arc::clone(&state2),
                restore_calls: Arc::new(AtomicUsize::new(0)),
                custom_wake: None,
            },
            Duration::from_millis(20),
            Duration::from_millis(100),
        )
        .unwrap();
        assert!(worker2.wait_ready_for_test(Duration::from_secs(1)));
        assert!(!worker2.stage(StagePayload {
            text: "syllable".into(),
            raw_ansi: false,
        }));
        assert_eq!(
            state2.lock().unwrap().content.formats,
            vec![("text".to_string(), b"fresh_during_prep".to_vec())]
        );
        assert_eq!(state2.lock().unwrap().writes_performed, 0);

        // Case 3: external copy occurs during native restore object preparation (`prepare_restore`).
        let state3 = make_state(vec![("text", b"old_A")]);
        state3.lock().unwrap().external_copy_during_prepare_restore = Some(MockContent {
            formats: vec![("text".into(), b"fresh_during_restore_prep".to_vec())],
            tx_token: None,
            owned_by_us: false,
            has_privacy_flags: false,
        });
        let worker3 = ClipboardChainWorker::spawn(
            "test-clip-ext-prep-restore",
            MockOps {
                state: Arc::clone(&state3),
                restore_calls: Arc::new(AtomicUsize::new(0)),
                custom_wake: None,
            },
            Duration::from_millis(20),
            Duration::from_millis(100),
        )
        .unwrap();
        assert!(worker3.wait_ready_for_test(Duration::from_secs(1)));
        assert!(worker3.stage(StagePayload {
            text: "syllable".into(),
            raw_ansi: false,
        }));
        thread::sleep(Duration::from_millis(80));
        assert_eq!(
            state3.lock().unwrap().content.formats,
            vec![("text".to_string(), b"fresh_during_restore_prep".to_vec())]
        );

        // Case 4: external copy occurs immediately after commit_transient before ver_after check.
        let state4 = make_state(vec![("text", b"old_A")]);
        state4.lock().unwrap().external_copy_after_write = Some(MockContent {
            formats: vec![("text".into(), b"fresh_C".to_vec())],
            tx_token: None,
            owned_by_us: false,
            has_privacy_flags: false,
        });
        let worker4 = ClipboardChainWorker::spawn(
            "test-clip-ext-after",
            MockOps {
                state: Arc::clone(&state4),
                restore_calls: Arc::new(AtomicUsize::new(0)),
                custom_wake: None,
            },
            Duration::from_millis(20),
            Duration::from_millis(100),
        )
        .unwrap();
        assert!(worker4.wait_ready_for_test(Duration::from_secs(1)));
        assert!(!worker4.stage(StagePayload {
            text: "syllable".into(),
            raw_ansi: false,
        }));
        thread::sleep(Duration::from_millis(60));
        assert_eq!(
            state4.lock().unwrap().content.formats,
            vec![("text".to_string(), b"fresh_C".to_vec())]
        );
    }

    #[test]
    fn sensitive_clipboard_declines_staging_without_mutating_secret() {
        let state = make_state(vec![("secret", b"s3cr3t_pw")]);
        state.lock().unwrap().reject_sensitive_backup = true;
        let worker = ClipboardChainWorker::spawn(
            "test-clip-sensitive",
            MockOps {
                state: Arc::clone(&state),
                restore_calls: Arc::new(AtomicUsize::new(0)),
                custom_wake: None,
            },
            Duration::from_millis(20),
            Duration::from_millis(100),
        )
        .unwrap();
        assert!(worker.wait_ready_for_test(Duration::from_secs(1)));

        assert!(!worker.stage(StagePayload {
            text: "tiếng".into(),
            raw_ansi: false,
        }));
        let st = state.lock().unwrap();
        assert_eq!(st.writes_performed, 0);
        assert_eq!(
            st.content.formats,
            vec![("secret".to_string(), b"s3cr3t_pw".to_vec())]
        );
    }

    #[test]
    fn stalled_worker_init_returns_immediately_and_exits_cleanly_on_drop() {
        let state = make_state(vec![("text", b"keep")]);
        state.lock().unwrap().init_delay = Some(Duration::from_millis(150));

        let started = Instant::now();
        let worker = ClipboardChainWorker::spawn(
            "test-clip-stalled-init",
            MockOps {
                state: Arc::clone(&state),
                restore_calls: Arc::new(AtomicUsize::new(0)),
                custom_wake: None,
            },
            Duration::from_millis(20),
            Duration::from_millis(35),
        )
        .unwrap();
        let staged = worker.stage(StagePayload {
            text: "syllable".into(),
            raw_ansi: false,
        });
        let elapsed = started.elapsed();

        assert!(
            !staged,
            "staging must fail fast to Direct while worker init is pending"
        );
        assert!(
            elapsed < Duration::from_millis(35),
            "spawn + stage exceeded hook budget: {elapsed:?}"
        );

        // Drop the handle while init is still stalled; worker must exit cleanly via
        // `shutdown_on_worker()` once init returns (no orphan wait loop).
        drop(worker);
        let deadline = Instant::now() + Duration::from_secs(1);
        while Instant::now() < deadline && !state.lock().unwrap().shutdown_called {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(
            state.lock().unwrap().shutdown_called,
            "dropped worker must clean up after stalled init instead of running orphaned"
        );
    }

    #[test]
    fn message_aware_worker_dispatches_owner_messages_while_idle_without_blocking() {
        let state = make_state(vec![("text", b"orig")]);
        let wake_flag = Arc::new(Mutex::new(false));
        let wake_cv = Arc::new(Condvar::new());
        let worker = ClipboardChainWorker::spawn(
            "test-clip-msg-pump",
            MockOps {
                state: Arc::clone(&state),
                restore_calls: Arc::new(AtomicUsize::new(0)),
                custom_wake: Some((Arc::clone(&wake_flag), Arc::clone(&wake_cv))),
            },
            Duration::from_millis(20),
            Duration::from_millis(100),
        )
        .unwrap();
        assert!(worker.wait_ready_for_test(Duration::from_secs(1)));

        // Simulate another process copying and posting `WM_DESTROYCLIPBOARD` while idle.
        {
            let mut st = state.lock().unwrap();
            st.pending_messages = 3;
        }
        {
            *wake_flag.lock().unwrap() = true;
            wake_cv.notify_all();
        }

        let deadline = Instant::now() + Duration::from_secs(1);
        while Instant::now() < deadline && state.lock().unwrap().pumped_messages < 3 {
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            state.lock().unwrap().pumped_messages,
            3,
            "idle message-aware clipboard worker must pump incoming owner window messages"
        );
    }

    #[test]
    fn two_independent_bursts_separated_by_completed_restoration_both_succeed() {
        // Models Windows privacy-format policy: transient pastes carry privacy markers, backup
        // declines clipboards carrying privacy markers, and completed restoration MUST NOT add
        // transient privacy markers so the next independent burst still succeeds.
        let state = make_state(vec![("text", b"ordinary_user_clipboard")]);
        state.lock().unwrap().enforce_privacy_format_policy = true;
        let worker = ClipboardChainWorker::spawn(
            "test-clip-two-bursts",
            MockOps {
                state: Arc::clone(&state),
                restore_calls: Arc::new(AtomicUsize::new(0)),
                custom_wake: None,
            },
            Duration::from_millis(20),
            Duration::from_millis(100),
        )
        .unwrap();
        assert!(worker.wait_ready_for_test(Duration::from_secs(1)));

        // Burst 1 succeeds and completes restoration.
        assert!(worker.stage(StagePayload {
            text: "việt".into(),
            raw_ansi: false,
        }));
        let deadline = Instant::now() + Duration::from_secs(1);
        while Instant::now() < deadline && state.lock().unwrap().content.tx_token.is_some() {
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            state.lock().unwrap().content.formats,
            vec![("text".to_string(), b"ordinary_user_clipboard".to_vec())]
        );
        assert!(!state.lock().unwrap().content.has_privacy_flags);

        // Burst 2 after completed restoration MUST also succeed (no self-rejection regression).
        assert!(worker.stage(StagePayload {
            text: "nam".into(),
            raw_ansi: false,
        }));
        let deadline2 = Instant::now() + Duration::from_secs(1);
        while Instant::now() < deadline2 && state.lock().unwrap().content.tx_token.is_some() {
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            state.lock().unwrap().content.formats,
            vec![("text".to_string(), b"ordinary_user_clipboard".to_vec())]
        );
        assert_eq!(state.lock().unwrap().writes_performed, 2);
    }

    #[test]
    fn external_copy_between_failed_write_and_recovery_stamp_survives_untouched() {
        // Case 1: failed transient write after clear, external copy arrives before recovery stamp.
        let state1 = make_state(vec![("text", b"orig_A")]);
        state1
            .lock()
            .unwrap()
            .fail_transient_after_clear_with_ext_before_stamp = Some(MockContent {
            formats: vec![("text".into(), b"ext_saved_1".to_vec())],
            tx_token: None,
            owned_by_us: false,
            has_privacy_flags: false,
        });
        let worker1 = ClipboardChainWorker::spawn(
            "test-clip-fail-stage-ext",
            MockOps {
                state: Arc::clone(&state1),
                restore_calls: Arc::new(AtomicUsize::new(0)),
                custom_wake: None,
            },
            Duration::from_millis(20),
            Duration::from_millis(100),
        )
        .unwrap();
        assert!(worker1.wait_ready_for_test(Duration::from_secs(1)));
        assert!(!worker1.stage(StagePayload {
            text: "tmp".into(),
            raw_ansi: false,
        }));
        thread::sleep(Duration::from_millis(60));
        assert_eq!(
            state1.lock().unwrap().content.formats,
            vec![("text".to_string(), b"ext_saved_1".to_vec())]
        );

        // Case 2: failed restore write after clear, external copy arrives before recovery stamp.
        let state2 = make_state(vec![("text", b"orig_A")]);
        state2
            .lock()
            .unwrap()
            .fail_restore_after_clear_with_ext_before_stamp = Some(MockContent {
            formats: vec![("text".into(), b"ext_saved_2".to_vec())],
            tx_token: None,
            owned_by_us: false,
            has_privacy_flags: false,
        });
        let worker2 = ClipboardChainWorker::spawn(
            "test-clip-fail-restore-ext",
            MockOps {
                state: Arc::clone(&state2),
                restore_calls: Arc::new(AtomicUsize::new(0)),
                custom_wake: None,
            },
            Duration::from_millis(20),
            Duration::from_millis(100),
        )
        .unwrap();
        assert!(worker2.wait_ready_for_test(Duration::from_secs(1)));
        assert!(worker2.stage(StagePayload {
            text: "tmp".into(),
            raw_ansi: false,
        }));
        thread::sleep(Duration::from_millis(80));
        assert_eq!(
            state2.lock().unwrap().content.formats,
            vec![("text".to_string(), b"ext_saved_2".to_vec())]
        );
    }

    #[test]
    fn external_copy_with_changed_version_and_preserved_tx_token_breaks_chain_reuse() {
        let state = make_state(vec![("text", b"orig_A")]);
        let worker = ClipboardChainWorker::spawn(
            "test-clip-reuse-ver",
            MockOps {
                state: Arc::clone(&state),
                restore_calls: Arc::new(AtomicUsize::new(0)),
                custom_wake: None,
            },
            Duration::from_millis(60),
            Duration::from_millis(100),
        )
        .unwrap();
        assert!(worker.wait_ready_for_test(Duration::from_secs(1)));

        // First burst stages transient text with token T at version V.
        assert!(worker.stage(StagePayload {
            text: "việt".into(),
            raw_ansi: false,
        }));
        let active_tok = state.lock().unwrap().content.tx_token;
        assert!(active_tok.is_some());

        // External clipboard manager republishes modified content at version V+1 while keeping
        // our transaction token T intact!
        {
            let mut st = state.lock().unwrap();
            st.version += 1;
            st.content = MockContent {
                formats: vec![("text".into(), b"ext_republished_B".to_vec())],
                tx_token: active_tok,
                owned_by_us: false,
                has_privacy_flags: false,
            };
        }

        // Second burst arrives BEFORE restoration: MUST detect version mismatch, discard stale
        // `orig_A`, snapshot `ext_republished_B`, and restore `ext_republished_B`!
        assert!(worker.stage(StagePayload {
            text: "nam".into(),
            raw_ansi: false,
        }));

        let deadline = Instant::now() + Duration::from_secs(1);
        while Instant::now() < deadline && state.lock().unwrap().content.tx_token.is_some() {
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            state.lock().unwrap().content.formats,
            vec![("text".to_string(), b"ext_republished_B".to_vec())],
            "chain reuse must reject changed version even if TX token was preserved"
        );
    }
}

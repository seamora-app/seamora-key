use std::time::Duration;

use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

use crate::clipboard::{
    ClipboardBackend, ClipboardDeclineReason, ClipboardRestoreStatus, GuardedClipboardPolicy,
    GuardedPasteOutcome, execute_guarded_paste,
};
use crate::target::{
    BlockReason, ContinuityCheck, ContinuityMismatch, TargetDecision, TargetProvider,
    TargetSnapshot, UnknownReason, evaluate_voice_target,
};
use crate::{Clock, VOICE_INJECTION_MARKER, WordResetSync};

/// Maximum time to wait for held modifiers to be released before holding the transcript (03-D).
pub const DEFAULT_MODIFIER_RELEASE_TIMEOUT_MS: u64 = 150;

/// Default polling interval while waiting for modifier release.
pub const DEFAULT_MODIFIER_POLL_STEP_MS: u64 = 10;

/// Maximum UTF-16 code units per direct Unicode injection batch (safely under macOS's 20-unit
/// `CGEventKeyboardSetUnicodeString` limit while never splitting grapheme clusters).
pub const DEFAULT_UNICODE_BATCH_MAX_UTF16_UNITS: usize = 16;

/// Short NFC strings up to this UTF-16 length always go directly via Unicode batching rather than
/// touching the clipboard.
pub const DEFAULT_SHORT_DIRECT_MAX_UTF16_UNITS: usize = 64;

/// Configuration for `VoiceTextInjector`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoiceInjectorConfig {
    pub modifier_release_timeout: Duration,
    pub modifier_poll_step: Duration,
    pub max_utf16_units_per_batch: usize,
    pub short_direct_max_utf16_units: usize,
    pub clipboard: GuardedClipboardPolicy,
}

impl Default for VoiceInjectorConfig {
    fn default() -> Self {
        Self {
            modifier_release_timeout: Duration::from_millis(DEFAULT_MODIFIER_RELEASE_TIMEOUT_MS),
            modifier_poll_step: Duration::from_millis(DEFAULT_MODIFIER_POLL_STEP_MS),
            max_utf16_units_per_batch: DEFAULT_UNICODE_BATCH_MAX_UTF16_UNITS,
            short_direct_max_utf16_units: DEFAULT_SHORT_DIRECT_MAX_UTF16_UNITS,
            clipboard: GuardedClipboardPolicy::default(),
        }
    }
}

/// Fakeable sleep/wait abstraction for modifier-release polling.
pub trait Waiter {
    fn wait(&mut self, duration: Duration);
}

/// Low-level sink error returned by an OS text emission primitive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextSinkError {
    UnicodeEmitFailed,
    PasteTriggerFailed,
}

/// Dedicated voice-only text output sink.
///
/// Intentionally exposes ONLY Unicode batch emission and clipboard-paste trigger — never
/// Backspace, Enter, Tab, or arbitrary hardware key simulation.
pub trait VoiceTextSink {
    /// Emit a single NFC, grapheme-aligned Unicode string tagged with `marker`.
    fn emit_unicode_batch(&mut self, text: &str, marker: u64) -> Result<(), TextSinkError>;

    /// Trigger the platform Paste action tagged with `marker`.
    fn trigger_paste(&mut self, marker: u64) -> Result<(), TextSinkError>;
}

/// Runtime dependencies passed into `VoiceTextInjector::inject`.
pub struct InjectionRuntime<'a, C, W, T: ?Sized, S, CB> {
    pub clock: &'a C,
    pub waiter: &'a mut W,
    pub targets: &'a T,
    pub sink: &'a mut S,
    pub clipboard: &'a mut CB,
    pub word_reset: &'a WordResetSync,
}

/// Which delivery path completed an insertion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InjectionMethod {
    NoOp,
    DirectUnicodeBatches,
    GuardedClipboardPaste,
}

/// Reason a target pre-check rejected or held injection before emission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PreCheckFailure {
    Blocked(BlockReason),
    UnknownSafety(UnknownReason),
    FocusChanged(ContinuityMismatch),
    LegacyEncoding,
}

/// Reason the injector held a transcript instead of auto-inserting (nothing emitted).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HoldReason {
    FocusChanged(ContinuityMismatch),
    ModifiersStillHeldTimeout,
    UnknownSafety(UnknownReason),
    LegacyEncoding,
    ClipboardNotPreservable(ClipboardDeclineReason),
    ClipboardChangedBeforePaste,
    DirectUnicodeDisallowed,
}

/// Detailed reason an injection failed after emission began or during paste trigger.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InjectionFailureReason {
    MidBatchTargetInterrupted(PreCheckFailure),
    SinkError(TextSinkError),
    PasteTriggerFailed,
}

/// Complete outcome of a single voice text injection attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InjectionOutcome {
    Ok {
        method: InjectionMethod,
        batches_sent: usize,
        clipboard_restore: Option<ClipboardRestoreStatus>,
    },
    Blocked(BlockReason),
    Held(HoldReason),
    Failed {
        partial: bool,
        batches_sent: usize,
        total_batches: usize,
        reason: InjectionFailureReason,
    },
}

/// Dedicated voice text injector separate from CakCak's word-editing/Backspace path.
#[derive(Debug, Clone, Default)]
pub struct VoiceTextInjector {
    config: VoiceInjectorConfig,
}

impl VoiceTextInjector {
    pub fn new(config: VoiceInjectorConfig) -> Self {
        Self { config }
    }

    pub fn config(&self) -> VoiceInjectorConfig {
        self.config
    }

    /// Perform guarded voice text injection against `initial_target`.
    ///
    /// Guarantees:
    /// - Never emits Backspace to compensate for mid-batch focus changes or sink errors.
    /// - Never sends Enter or Tab as hardware keys and strips control characters.
    /// - Waits up to `modifier_release_timeout` (150 ms default) and re-verifies target.
    /// - Re-verifies target immediately before every Unicode batch and before clipboard paste.
    /// - Sets `word_reset` BEFORE emitting voice text or triggering paste.
    /// - Never leaves transcript on the clipboard when guarded paste declines or aborts.
    pub fn inject<C, W, T, S, CB>(
        &self,
        initial_target: &TargetSnapshot,
        current_activity_epoch: u64,
        raw_text: &str,
        runtime: &mut InjectionRuntime<'_, C, W, T, S, CB>,
    ) -> InjectionOutcome
    where
        C: Clock,
        W: Waiter,
        T: TargetProvider + ?Sized,
        S: VoiceTextSink,
        CB: ClipboardBackend,
    {
        // Step 1: Verify target before waiting for modifiers.
        let pre_wait_snap = runtime.targets.capture_snapshot(current_activity_epoch);
        if let Err(fail) = verify_target_for_injection(initial_target, &pre_wait_snap) {
            return outcome_from_pre_check(fail);
        }

        // Step 2: Wait for held modifiers to release (<= 150 ms), re-checking target during wait.
        let wait_start = runtime.clock.now();
        while runtime.targets.active_modifiers().any_held() {
            let elapsed = runtime.clock.now().saturating_duration_since(wait_start);
            if elapsed >= self.config.modifier_release_timeout {
                return InjectionOutcome::Held(HoldReason::ModifiersStillHeldTimeout);
            }
            let snap = runtime.targets.capture_snapshot(current_activity_epoch);
            if let Err(fail) = verify_target_for_injection(initial_target, &snap) {
                return outcome_from_pre_check(fail);
            }
            let remaining = self.config.modifier_release_timeout.saturating_sub(elapsed);
            let step = self.config.modifier_poll_step.min(remaining);
            if step.is_zero() {
                return InjectionOutcome::Held(HoldReason::ModifiersStillHeldTimeout);
            }
            runtime.waiter.wait(step);
        }

        // Step 3: Re-verify target after modifier release.
        let verified_snap = runtime.targets.capture_snapshot(current_activity_epoch);
        if let Err(fail) = verify_target_for_injection(initial_target, &verified_snap) {
            return outcome_from_pre_check(fail);
        }

        // Step 4: NFC-normalize and sanitize control characters / newlines / tabs.
        let sanitized =
            sanitize_transcript(raw_text, verified_snap.requires_single_line_sanitization());
        if sanitized.is_empty() {
            return InjectionOutcome::Ok {
                method: InjectionMethod::NoOp,
                batches_sent: 0,
                clipboard_restore: None,
            };
        }

        let utf16_len = sanitized.encode_utf16().count();
        let is_short = utf16_len <= self.config.short_direct_max_utf16_units;
        // Coarse containers (e.g. Electron AXWebArea or unproven AX roles) never receive
        // clipboard paste privileges; they must use direct modifier-free Unicode batches with
        // per-batch target re-checks, and hold the transcript if direct Unicode is disallowed.
        let paste_allowed = verified_snap.app.clipboard_paste_allowed
            && verified_snap.is_field_continuity_verified();

        // Step 5: Prefer guarded clipboard paste ONLY when text is not short, paste is enabled,
        // target allows paste, and all clipboard formats can be preserved without clobbering.
        if !is_short && self.config.clipboard.enabled && paste_allowed {
            let targets = runtime.targets;
            let word_reset = runtime.word_reset;
            let sink = &mut *runtime.sink;
            let paste_outcome = execute_guarded_paste(
                runtime.clipboard,
                self.config.clipboard,
                paste_allowed,
                &sanitized,
                || {
                    let fresh = targets.capture_snapshot(current_activity_epoch);
                    verify_target_for_injection(initial_target, &fresh)
                },
                || {
                    word_reset.request_reset();
                },
                || sink.trigger_paste(VOICE_INJECTION_MARKER).is_ok(),
            );

            match paste_outcome {
                GuardedPasteOutcome::Pasted { restore } => {
                    return InjectionOutcome::Ok {
                        method: InjectionMethod::GuardedClipboardPaste,
                        batches_sent: 1,
                        clipboard_restore: Some(restore),
                    };
                }
                GuardedPasteOutcome::AbortedBeforePaste { reason, .. } => {
                    return outcome_from_pre_check(reason);
                }
                GuardedPasteOutcome::AbortedClipboardChanged { .. } => {
                    return InjectionOutcome::Held(HoldReason::ClipboardChangedBeforePaste);
                }
                GuardedPasteOutcome::PasteActionFailed { .. } => {
                    return InjectionOutcome::Failed {
                        partial: true,
                        batches_sent: 0,
                        total_batches: 1,
                        reason: InjectionFailureReason::PasteTriggerFailed,
                    };
                }
                GuardedPasteOutcome::Declined(decline) => {
                    if !verified_snap.app.unicode_direct_allowed {
                        let reason = HoldReason::ClipboardNotPreservable(decline);
                        return InjectionOutcome::Held(reason);
                    }
                    // Safe fallback to grapheme-safe Unicode batching below.
                }
            }
        }

        // Step 6: Direct grapheme-safe Unicode batching (never emits Backspace/delete or newlines,
        // because many chat apps submit messages on Enter/newline).
        if !verified_snap.app.unicode_direct_allowed {
            return InjectionOutcome::Held(HoldReason::DirectUnicodeDisallowed);
        }

        let direct_text = if verified_snap.requires_single_line_sanitization() {
            sanitized
        } else {
            sanitize_transcript(raw_text, true)
        };
        let batches = split_unicode_batches(&direct_text, self.config.max_utf16_units_per_batch);
        let total_batches = batches.len();

        for (idx, batch) in batches.iter().enumerate() {
            // Re-verify target continuity and guards immediately before every single batch.
            let fresh = runtime.targets.capture_snapshot(current_activity_epoch);
            if let Err(fail) = verify_target_for_injection(initial_target, &fresh) {
                if idx == 0 {
                    return outcome_from_pre_check(fail);
                }
                // Stop immediately without sending Backspace compensation; report possible partial
                // insertion.
                return InjectionOutcome::Failed {
                    partial: true,
                    batches_sent: idx,
                    total_batches,
                    reason: InjectionFailureReason::MidBatchTargetInterrupted(fail),
                };
            }

            if idx == 0 {
                runtime.word_reset.request_reset();
            }

            if let Err(err) = runtime
                .sink
                .emit_unicode_batch(batch, VOICE_INJECTION_MARKER)
            {
                return InjectionOutcome::Failed {
                    partial: idx > 0,
                    batches_sent: idx,
                    total_batches,
                    reason: InjectionFailureReason::SinkError(err),
                };
            }
        }

        InjectionOutcome::Ok {
            method: InjectionMethod::DirectUnicodeBatches,
            batches_sent: total_batches,
            clipboard_restore: None,
        }
    }
}

/// Verify target safety, Unicode encoding requirement, and focus/tab/epoch continuity.
pub fn verify_target_for_injection(
    initial_target: &TargetSnapshot,
    current: &TargetSnapshot,
) -> Result<(), PreCheckFailure> {
    match evaluate_voice_target(current) {
        TargetDecision::Allowed => {}
        TargetDecision::Blocked(reason) => return Err(PreCheckFailure::Blocked(reason)),
        TargetDecision::Unknown(reason) => return Err(PreCheckFailure::UnknownSafety(reason)),
    }
    if !current.app.encoding_is_unicode {
        return Err(PreCheckFailure::LegacyEncoding);
    }
    match initial_target.check_continuity(current) {
        ContinuityCheck::Match => Ok(()),
        ContinuityCheck::Changed(mismatch) => Err(PreCheckFailure::FocusChanged(mismatch)),
        ContinuityCheck::Unverifiable => Err(PreCheckFailure::UnknownSafety(
            UnknownReason::ContinuityUnverifiable,
        )),
    }
}

fn outcome_from_pre_check(fail: PreCheckFailure) -> InjectionOutcome {
    match fail {
        PreCheckFailure::Blocked(reason) => InjectionOutcome::Blocked(reason),
        PreCheckFailure::UnknownSafety(reason) => {
            InjectionOutcome::Held(HoldReason::UnknownSafety(reason))
        }
        PreCheckFailure::FocusChanged(mismatch) => {
            InjectionOutcome::Held(HoldReason::FocusChanged(mismatch))
        }
        PreCheckFailure::LegacyEncoding => InjectionOutcome::Held(HoldReason::LegacyEncoding),
    }
}

/// Normalize transcript to Unicode NFC, strip control characters and BiDi override controls,
/// replace Tab with space, and replace newlines with spaces when targeting a single-line field or
/// terminal.
pub fn sanitize_transcript(raw: &str, single_line_or_terminal: bool) -> String {
    let nfc_first: String = raw.nfc().collect();
    let mut filtered = String::with_capacity(nfc_first.len());
    let mut chars = nfc_first.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    let _ = chars.next();
                }
                filtered.push(if single_line_or_terminal { ' ' } else { '\n' });
            }
            '\n' | '\u{2028}' | '\u{2029}' => {
                filtered.push(if single_line_or_terminal { ' ' } else { '\n' });
            }
            '\t' => {
                // Never emit Tab as a hardware key or raw control character.
                filtered.push(' ');
            }
            c if c.is_control() || is_unsafe_bidi_control(c) => {
                // Strip C0, DEL, C1, and directional override/isolate controls.
            }
            c => filtered.push(c),
        }
    }

    // Re-normalize to NFC in case a stripped control sat between a base char and combining mark.
    filtered.nfc().collect()
}

fn is_unsafe_bidi_control(ch: char) -> bool {
    matches!(ch, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Split `text` into batches bounded by `max_utf16_units` without ever splitting an extended
/// Unicode grapheme cluster (protecting combining marks, emoji surrogate pairs, flags, skin tone
/// modifiers, and ZWJ sequences across batch boundaries).
pub fn split_unicode_batches(text: &str, max_utf16_units: usize) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let limit = max_utf16_units.max(1);
    let mut batches = Vec::new();
    let mut current = String::new();
    let mut current_units = 0usize;

    for grapheme in text.graphemes(true) {
        let g_units = grapheme.encode_utf16().count();
        if !current.is_empty() && current_units.saturating_add(g_units) > limit {
            batches.push(std::mem::take(&mut current));
            current_units = 0;
        }
        current.push_str(grapheme);
        current_units = current_units.saturating_add(g_units);
    }

    if !current.is_empty() {
        batches.push(current);
    }

    batches
}

/// Monotonic clipboard change counter (`NSPasteboard.changeCount` / `GetClipboardSequenceNumber`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ClipboardVersion(pub u64);

/// One clipboard representation (e.g. `public.utf8-plain-text`, `public.rtf`, `public.png`,
/// `CF_HDROP`, custom binary format).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardItem {
    pub format_id: String,
    pub bytes: Vec<u8>,
}

/// Complete multi-format backup of clipboard state at a specific `ClipboardVersion`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardSnapshot {
    pub version: ClipboardVersion,
    pub items: Vec<ClipboardItem>,
}

impl ClipboardSnapshot {
    pub fn total_bytes(&self) -> usize {
        self.items.iter().map(|item| item.bytes.len()).sum()
    }
}

/// Failure while attempting to preserve all existing clipboard formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClipboardBackupError {
    /// Clipboard contains a format (promised file, lazy/virtual object, unsupported format) that
    /// cannot be losslessly backed up and restored.
    UnpreservableFormat,
    /// Total serialized size exceeds `GuardedClipboardPolicy::max_backup_bytes`.
    SizeLimitExceeded,
    /// OS clipboard could not be opened or read.
    ReadFailed,
}

/// Failure when writing text to the clipboard under version guard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClipboardWriteError {
    /// Another application modified the clipboard between backup and write.
    VersionChanged,
    /// OS clipboard write failed.
    WriteFailed,
}

/// Outcome of attempting to restore the backed-up clipboard after paste.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClipboardRestoreStatus {
    /// Original multi-format snapshot was restored cleanly.
    Restored,
    /// Clipboard version changed externally after our write; skipped restore to avoid clobbering
    /// newer user/app clipboard content.
    SkippedExternalChange,
    /// OS restore failed.
    Failed,
}

/// Policy controlling guarded clipboard-assisted paste.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuardedClipboardPolicy {
    /// Paste is only considered when explicitly enabled.
    pub enabled: bool,
    /// Maximum total bytes across all clipboard formats eligible for full backup/restore.
    pub max_backup_bytes: usize,
}

impl Default for GuardedClipboardPolicy {
    fn default() -> Self {
        Self {
            enabled: false,
            max_backup_bytes: 4 * 1024 * 1024,
        }
    }
}

/// OS-agnostic clipboard primitive backing guarded paste (fakeable in tests).
pub trait ClipboardBackend {
    fn current_version(&self) -> Result<ClipboardVersion, ClipboardWriteError>;

    /// Snapshot ALL formats currently on the clipboard.
    ///
    /// Implementations MUST return `Err(ClipboardBackupError::UnpreservableFormat)` if any active
    /// format cannot be faithfully backed up and restored (for example delayed/promised files or
    /// opaque OS handles).
    fn backup_all_formats(
        &self,
        max_total_bytes: usize,
    ) -> Result<ClipboardSnapshot, ClipboardBackupError>;

    /// Write plain UTF-8 text ONLY if the clipboard version still equals `expected_version`.
    /// Returns the new clipboard version created by this write.
    fn write_plain_text_if_version(
        &mut self,
        expected_version: ClipboardVersion,
        text: &str,
    ) -> Result<ClipboardVersion, ClipboardWriteError>;

    /// Restore `snapshot` ONLY if the clipboard version still equals `expected_version`.
    /// Must never overwrite newer external changes.
    fn restore_if_version(
        &mut self,
        expected_version: ClipboardVersion,
        snapshot: &ClipboardSnapshot,
    ) -> ClipboardRestoreStatus;
}

/// Reason why guarded clipboard paste did not perform a paste and declined to touch (or cleanly
/// reverted) the clipboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClipboardDeclineReason {
    DisabledByPolicy,
    DisallowedByTarget,
    BackupFailed(ClipboardBackupError),
    ChangedBeforeWrite,
    WriteFailed,
}

/// Outcome of a guarded clipboard paste attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GuardedPasteOutcome<E> {
    /// Paste was triggered and restore attempted (without clobbering external changes).
    Pasted { restore: ClipboardRestoreStatus },
    /// Paste could not safely preserve/write clipboard; caller may fall back to Unicode batching
    /// if safe or hold the transcript (never leaving transcript on clipboard).
    Declined(ClipboardDeclineReason),
    /// Pre-paste target check failed before triggering paste; clipboard was restored if unchanged.
    AbortedBeforePaste {
        reason: E,
        restore: ClipboardRestoreStatus,
    },
    /// Clipboard version changed externally or could not be verified after writing and before
    /// triggering paste; aborted without pasting or overwriting newer clipboard content.
    AbortedClipboardChanged { restore: ClipboardRestoreStatus },
    /// Triggering the paste action itself failed after writing clipboard; restore attempted.
    PasteActionFailed { restore: ClipboardRestoreStatus },
}

/// Execute a fully guarded clipboard paste sequence:
/// 1. Check policy and target permission.
/// 2. Back up ALL formats; refuse if any format cannot be preserved or exceeds size limit.
/// 3. Verify target via `pre_check` before modifying clipboard.
/// 4. Write transcript ONLY if clipboard version is unchanged since backup.
/// 5. Re-verify target via `pre_check` immediately before triggering paste; if changed, restore
///    clipboard (if still our version) and abort without pasting.
/// 6. Re-verify `clipboard.current_version()` matches our written version before triggering paste;
///    if it differs or fails, abort without pasting or overwriting newer clipboard content.
/// 7. Run `before_paste_hook` (e.g. set `WordResetSync`) and `trigger_paste`.
/// 8. Restore original snapshot ONLY if clipboard version still matches our write.
pub fn execute_guarded_paste<C, E, PreCheck, BeforePaste, TriggerPaste>(
    clipboard: &mut C,
    policy: GuardedClipboardPolicy,
    target_allows_paste: bool,
    text: &str,
    mut pre_check: PreCheck,
    before_paste_hook: BeforePaste,
    trigger_paste: TriggerPaste,
) -> GuardedPasteOutcome<E>
where
    C: ClipboardBackend,
    PreCheck: FnMut() -> Result<(), E>,
    BeforePaste: FnOnce(),
    TriggerPaste: FnOnce() -> bool,
{
    if !policy.enabled {
        return GuardedPasteOutcome::Declined(ClipboardDeclineReason::DisabledByPolicy);
    }
    if !target_allows_paste {
        return GuardedPasteOutcome::Declined(ClipboardDeclineReason::DisallowedByTarget);
    }

    let snapshot = match clipboard.backup_all_formats(policy.max_backup_bytes) {
        Ok(snap) => snap,
        Err(err) => {
            return GuardedPasteOutcome::Declined(ClipboardDeclineReason::BackupFailed(err));
        }
    };

    if let Err(reason) = pre_check() {
        return GuardedPasteOutcome::AbortedBeforePaste {
            reason,
            restore: ClipboardRestoreStatus::Restored,
        };
    }

    let written_version = match clipboard.write_plain_text_if_version(snapshot.version, text) {
        Ok(ver) => ver,
        Err(ClipboardWriteError::VersionChanged) => {
            return GuardedPasteOutcome::Declined(ClipboardDeclineReason::ChangedBeforeWrite);
        }
        Err(ClipboardWriteError::WriteFailed) => {
            return GuardedPasteOutcome::Declined(ClipboardDeclineReason::WriteFailed);
        }
    };

    // Re-check target immediately before issuing the paste gesture.
    if let Err(reason) = pre_check() {
        let restore = clipboard.restore_if_version(written_version, &snapshot);
        return GuardedPasteOutcome::AbortedBeforePaste { reason, restore };
    }

    // Verify clipboard still holds our written transcript right before triggering paste.
    // If another app/user modified the clipboard or version verification fails, abort without
    // pasting and without overwriting newer clipboard content.
    match clipboard.current_version() {
        Ok(ver) if ver == written_version => {}
        Ok(_) | Err(ClipboardWriteError::VersionChanged) => {
            return GuardedPasteOutcome::AbortedClipboardChanged {
                restore: ClipboardRestoreStatus::SkippedExternalChange,
            };
        }
        Err(ClipboardWriteError::WriteFailed) => {
            return GuardedPasteOutcome::AbortedClipboardChanged {
                restore: ClipboardRestoreStatus::Failed,
            };
        }
    }

    // Set word-reset flag BEFORE pasting so CakCak resets its word buffer even when paste bypasses
    // the keyboard hook.
    before_paste_hook();

    let pasted = trigger_paste();
    let restore = clipboard.restore_if_version(written_version, &snapshot);

    if pasted {
        GuardedPasteOutcome::Pasted { restore }
    } else {
        GuardedPasteOutcome::PasteActionFailed { restore }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    struct FakeClipboardState {
        version: ClipboardVersion,
        items: Vec<ClipboardItem>,
        fail_current_version: Option<ClipboardWriteError>,
        current_version_calls: usize,
        restore_calls: usize,
    }

    struct FakeClipboard {
        state: Rc<RefCell<FakeClipboardState>>,
    }

    impl ClipboardBackend for FakeClipboard {
        fn current_version(&self) -> Result<ClipboardVersion, ClipboardWriteError> {
            let mut state = self.state.borrow_mut();
            state.current_version_calls += 1;
            if let Some(err) = state.fail_current_version {
                return Err(err);
            }
            Ok(state.version)
        }

        fn backup_all_formats(
            &self,
            max_total_bytes: usize,
        ) -> Result<ClipboardSnapshot, ClipboardBackupError> {
            let state = self.state.borrow();
            let snapshot = ClipboardSnapshot {
                version: state.version,
                items: state.items.clone(),
            };
            if snapshot.total_bytes() > max_total_bytes {
                return Err(ClipboardBackupError::SizeLimitExceeded);
            }
            Ok(snapshot)
        }

        fn write_plain_text_if_version(
            &mut self,
            expected_version: ClipboardVersion,
            text: &str,
        ) -> Result<ClipboardVersion, ClipboardWriteError> {
            let mut state = self.state.borrow_mut();
            if state.version != expected_version {
                return Err(ClipboardWriteError::VersionChanged);
            }
            state.version = ClipboardVersion(state.version.0 + 1);
            state.items = vec![ClipboardItem {
                format_id: "public.utf8-plain-text".to_string(),
                bytes: text.as_bytes().to_vec(),
            }];
            Ok(state.version)
        }

        fn restore_if_version(
            &mut self,
            expected_version: ClipboardVersion,
            snapshot: &ClipboardSnapshot,
        ) -> ClipboardRestoreStatus {
            let mut state = self.state.borrow_mut();
            state.restore_calls += 1;
            if state.version != expected_version {
                return ClipboardRestoreStatus::SkippedExternalChange;
            }
            state.version = ClipboardVersion(state.version.0 + 1);
            state.items = snapshot.items.clone();
            ClipboardRestoreStatus::Restored
        }
    }

    fn text_item(text: &str) -> ClipboardItem {
        ClipboardItem {
            format_id: "public.utf8-plain-text".to_string(),
            bytes: text.as_bytes().to_vec(),
        }
    }

    fn enabled_policy() -> GuardedClipboardPolicy {
        GuardedClipboardPolicy {
            enabled: true,
            max_backup_bytes: 1024,
        }
    }

    #[test]
    fn aborts_without_pasting_or_clobbering_when_version_changes_before_paste() {
        let state = Rc::new(RefCell::new(FakeClipboardState {
            version: ClipboardVersion(1),
            items: vec![text_item("original")],
            fail_current_version: None,
            current_version_calls: 0,
            restore_calls: 0,
        }));
        let mut clipboard = FakeClipboard {
            state: Rc::clone(&state),
        };
        let mut pre_checks = 0usize;
        let mut before_paste_called = false;
        let mut paste_called = false;

        let outcome: GuardedPasteOutcome<()> = execute_guarded_paste(
            &mut clipboard,
            enabled_policy(),
            true,
            "voice transcript",
            || {
                pre_checks += 1;
                if pre_checks == 2 {
                    let mut s = state.borrow_mut();
                    assert_eq!(s.current_version_calls, 0);
                    s.version = ClipboardVersion(99);
                    s.items = vec![text_item("new user content")];
                }
                Ok(())
            },
            || {
                before_paste_called = true;
            },
            || {
                paste_called = true;
                true
            },
        );

        assert_eq!(
            outcome,
            GuardedPasteOutcome::AbortedClipboardChanged {
                restore: ClipboardRestoreStatus::SkippedExternalChange,
            }
        );
        assert!(!before_paste_called);
        assert!(!paste_called);
        let s = state.borrow();
        assert_eq!(s.current_version_calls, 1);
        assert_eq!(s.restore_calls, 0);
        assert_eq!(s.version, ClipboardVersion(99));
        assert_eq!(s.items, vec![text_item("new user content")]);
    }

    #[test]
    fn aborts_without_pasting_or_clobbering_when_current_version_fails() {
        let state = Rc::new(RefCell::new(FakeClipboardState {
            version: ClipboardVersion(1),
            items: vec![text_item("original")],
            fail_current_version: None,
            current_version_calls: 0,
            restore_calls: 0,
        }));
        let mut clipboard = FakeClipboard {
            state: Rc::clone(&state),
        };
        let mut pre_checks = 0usize;
        let mut before_paste_called = false;
        let mut paste_called = false;

        let outcome: GuardedPasteOutcome<()> = execute_guarded_paste(
            &mut clipboard,
            enabled_policy(),
            true,
            "voice transcript",
            || {
                pre_checks += 1;
                if pre_checks == 2 {
                    let mut s = state.borrow_mut();
                    assert_eq!(s.current_version_calls, 0);
                    s.version = ClipboardVersion(99);
                    s.items = vec![text_item("new user content")];
                    s.fail_current_version = Some(ClipboardWriteError::WriteFailed);
                }
                Ok(())
            },
            || {
                before_paste_called = true;
            },
            || {
                paste_called = true;
                true
            },
        );

        assert_eq!(
            outcome,
            GuardedPasteOutcome::AbortedClipboardChanged {
                restore: ClipboardRestoreStatus::Failed,
            }
        );
        assert!(!before_paste_called);
        assert!(!paste_called);
        let s = state.borrow();
        assert_eq!(s.current_version_calls, 1);
        assert_eq!(s.restore_calls, 0);
        assert_eq!(s.version, ClipboardVersion(99));
        assert_eq!(s.items, vec![text_item("new user content")]);
    }
}

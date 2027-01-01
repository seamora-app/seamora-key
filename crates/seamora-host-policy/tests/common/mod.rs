#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use seamora_host_policy::clipboard::{
    ClipboardBackend, ClipboardBackupError, ClipboardItem, ClipboardRestoreStatus,
    ClipboardSnapshot, ClipboardTransaction, ClipboardVersion, ClipboardWriteError,
    TRANSACTION_MARKER_FORMAT_MACOS, is_concealed_or_excluded_clipboard_format,
    is_unpreservable_clipboard_format_name,
};
use seamora_host_policy::hotkey::ModifierState;
use seamora_host_policy::inject::{TextSinkError, VoiceTextSink, Waiter};
use seamora_host_policy::target::{
    AppContext, FocusElementIdentity, ImeCompositionState, IntegrityStatus, KeyboardLayoutKind,
    ProcessIdentity, TargetProvider, TargetSecuritySignals, TargetSnapshot, WindowIdentity,
};
use seamora_host_policy::{FakeClock, WordResetSync};

pub fn safe_target(epoch: u64) -> TargetSnapshot {
    TargetSnapshot {
        process: Some(ProcessIdentity {
            pid: 4242,
            start_time_ticks: Some(1_000_000),
            identity_token: Some("com.example.notes".to_string()),
        }),
        window: Some(WindowIdentity {
            window_id: 100,
            tab_or_document_token: Some(1),
        }),
        focus: Some(FocusElementIdentity {
            element_token: Some(777),
            is_single_line: false,
            is_terminal: false,
            is_password_field: Some(false),
        }),
        app: AppContext {
            app_id: Some("com.example.notes".to_string()),
            is_own_app: false,
            is_excluded_app: false,
            is_terminal_app: false,
            clipboard_paste_allowed: true,
            unicode_direct_allowed: true,
            encoding_is_unicode: true,
        },
        security: TargetSecuritySignals {
            accessibility_granted: true,
            secure_event_input: Some(false),
            uipi: IntegrityStatus::Allowed,
            macos_latin_input_source: Some(true),
            keyboard_layout: KeyboardLayoutKind::Latin,
            ime_composition: ImeCompositionState::Inactive,
            input_source_token: None,
        },
        continuity: seamora_host_policy::target::ContinuityConfidence::VerifiedEditor,
        user_activity_epoch: epoch,
    }
}

type CaptureCallback = Box<dyn FnMut(usize, &mut TargetSnapshot)>;

pub struct FakeTargetProvider {
    snapshot: RefCell<TargetSnapshot>,
    modifiers: Cell<ModifierState>,
    on_capture: RefCell<Option<CaptureCallback>>,
    capture_count: Cell<usize>,
}

impl FakeTargetProvider {
    pub fn new(snapshot: TargetSnapshot) -> Self {
        Self {
            snapshot: RefCell::new(snapshot),
            modifiers: Cell::new(ModifierState::NONE),
            on_capture: RefCell::new(None),
            capture_count: Cell::new(0),
        }
    }

    pub fn set_snapshot(&self, snapshot: TargetSnapshot) {
        *self.snapshot.borrow_mut() = snapshot;
    }

    pub fn update_snapshot(&self, f: impl FnOnce(&mut TargetSnapshot)) {
        f(&mut self.snapshot.borrow_mut());
    }

    pub fn set_modifiers(&self, mods: ModifierState) {
        self.modifiers.set(mods);
    }

    pub fn set_on_capture(&self, hook: impl FnMut(usize, &mut TargetSnapshot) + 'static) {
        *self.on_capture.borrow_mut() = Some(Box::new(hook));
    }

    pub fn capture_count(&self) -> usize {
        self.capture_count.get()
    }
}

impl TargetProvider for FakeTargetProvider {
    fn capture_snapshot(&self, activity_epoch: u64) -> TargetSnapshot {
        let idx = self.capture_count.get();
        self.capture_count.set(idx + 1);
        let mut snap = self.snapshot.borrow_mut();
        if let Some(hook) = self.on_capture.borrow_mut().as_mut() {
            hook(idx, &mut snap);
        }
        let mut out = snap.clone();
        out.user_activity_epoch = out.user_activity_epoch.max(activity_epoch);
        out
    }

    fn active_modifiers(&self) -> ModifierState {
        self.modifiers.get()
    }
}

pub struct FakeWaiter<'a> {
    clock: &'a FakeClock,
    waited_ms: u64,
    on_wait: Option<Box<dyn FnMut(u64) + 'a>>,
}

impl<'a> FakeWaiter<'a> {
    pub fn new(clock: &'a FakeClock) -> Self {
        Self {
            clock,
            waited_ms: 0,
            on_wait: None,
        }
    }

    pub fn with_hook(clock: &'a FakeClock, hook: impl FnMut(u64) + 'a) -> Self {
        Self {
            clock,
            waited_ms: 0,
            on_wait: Some(Box::new(hook)),
        }
    }

    pub fn waited_ms(&self) -> u64 {
        self.waited_ms
    }
}

impl Waiter for FakeWaiter<'_> {
    fn wait(&mut self, duration: Duration) {
        self.clock.advance(duration);
        self.waited_ms = self.waited_ms.saturating_add(duration.as_millis() as u64);
        if let Some(hook) = self.on_wait.as_mut() {
            hook(self.waited_ms);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SinkCall {
    Unicode {
        text: String,
        marker: u64,
        word_reset_was_pending: bool,
    },
    Paste {
        marker: u64,
        word_reset_was_pending: bool,
    },
}

pub struct FakeVoiceTextSink {
    pub calls: Vec<SinkCall>,
    pub fail_on_batch: Option<usize>,
    pub fail_paste: bool,
    pub word_reset: Rc<WordResetSync>,
    on_emit: Option<Box<dyn FnMut(usize)>>,
    on_paste: Option<Box<dyn FnMut()>>,
}

impl FakeVoiceTextSink {
    pub fn new(word_reset: Rc<WordResetSync>) -> Self {
        Self {
            calls: Vec::new(),
            fail_on_batch: None,
            fail_paste: false,
            word_reset,
            on_emit: None,
            on_paste: None,
        }
    }

    pub fn set_on_emit(&mut self, hook: impl FnMut(usize) + 'static) {
        self.on_emit = Some(Box::new(hook));
    }

    pub fn set_on_paste(&mut self, hook: impl FnMut() + 'static) {
        self.on_paste = Some(Box::new(hook));
    }

    pub fn emitted_unicode_text(&self) -> String {
        self.calls
            .iter()
            .filter_map(|c| match c {
                SinkCall::Unicode { text, .. } => Some(text.as_str()),
                SinkCall::Paste { .. } => None,
            })
            .collect()
    }
}

impl VoiceTextSink for FakeVoiceTextSink {
    fn emit_unicode_batch(&mut self, text: &str, marker: u64) -> Result<(), TextSinkError> {
        let batch_index = self
            .calls
            .iter()
            .filter(|c| matches!(c, SinkCall::Unicode { .. }))
            .count();
        if self.fail_on_batch == Some(batch_index) {
            return Err(TextSinkError::UnicodeEmitFailed);
        }
        self.calls.push(SinkCall::Unicode {
            text: text.to_string(),
            marker,
            word_reset_was_pending: self.word_reset.is_pending(),
        });
        if let Some(hook) = self.on_emit.as_mut() {
            hook(batch_index);
        }
        Ok(())
    }

    fn trigger_paste(&mut self, marker: u64) -> Result<(), TextSinkError> {
        self.calls.push(SinkCall::Paste {
            marker,
            word_reset_was_pending: self.word_reset.is_pending(),
        });
        if let Some(hook) = self.on_paste.as_mut() {
            hook();
        }
        if self.fail_paste {
            return Err(TextSinkError::PasteTriggerFailed);
        }
        Ok(())
    }
}

pub struct FakeClipboard {
    pub version: ClipboardVersion,
    pub tx_marker: Option<String>,
    pub items: Vec<ClipboardItem>,
    pub has_unpreservable_format: bool,
    pub open_busy_on_backup: bool,
    pub open_busy_on_restore: bool,
    pub bump_version_before_next_write: bool,
    pub fail_write: bool,
    pub write_calls: usize,
    pub restore_calls: usize,
    pub concealed_payload_reads: usize,
}

impl FakeClipboard {
    pub fn with_items(items: Vec<ClipboardItem>) -> Self {
        Self {
            version: ClipboardVersion(10),
            tx_marker: None,
            items,
            has_unpreservable_format: false,
            open_busy_on_backup: false,
            open_busy_on_restore: false,
            bump_version_before_next_write: false,
            fail_write: false,
            write_calls: 0,
            restore_calls: 0,
            concealed_payload_reads: 0,
        }
    }

    pub fn external_replace(&mut self, format_id: &str, bytes: Vec<u8>) {
        self.version = ClipboardVersion(self.version.0 + 1);
        self.tx_marker = None;
        self.items = vec![ClipboardItem {
            format_id: format_id.to_string(),
            bytes,
        }];
    }
}

impl ClipboardBackend for FakeClipboard {
    fn current_version(&self) -> Result<ClipboardVersion, ClipboardWriteError> {
        Ok(self.version)
    }

    fn backup_all_formats(
        &self,
        max_total_bytes: usize,
    ) -> Result<ClipboardSnapshot, ClipboardBackupError> {
        if self.open_busy_on_backup {
            return Err(ClipboardBackupError::ReadFailed);
        }
        if self.has_unpreservable_format {
            return Err(ClipboardBackupError::UnpreservableFormat);
        }
        // Pass 1: check format names BEFORE reading any payload bytes.
        for item in &self.items {
            if is_concealed_or_excluded_clipboard_format(&item.format_id) {
                return Err(ClipboardBackupError::ConcealedFormat);
            }
            if is_unpreservable_clipboard_format_name(&item.format_id) {
                return Err(ClipboardBackupError::UnpreservableFormat);
            }
        }
        let total: usize = self.items.iter().map(|i| i.bytes.len()).sum();
        if total > max_total_bytes {
            return Err(ClipboardBackupError::SizeLimitExceeded);
        }
        Ok(ClipboardSnapshot {
            version: self.version,
            items: self.items.clone(),
        })
    }

    fn write_plain_text_if_version(
        &mut self,
        expected_version: ClipboardVersion,
        text: &str,
    ) -> Result<ClipboardVersion, ClipboardWriteError> {
        if self.bump_version_before_next_write {
            self.bump_version_before_next_write = false;
            self.version = ClipboardVersion(self.version.0 + 1);
            self.tx_marker = None;
        }
        if self.version != expected_version {
            return Err(ClipboardWriteError::VersionChanged);
        }
        if self.fail_write {
            return Err(ClipboardWriteError::WriteFailed);
        }
        self.write_calls += 1;
        self.version = ClipboardVersion(self.version.0 + 1);
        self.tx_marker = None;
        self.items = vec![ClipboardItem {
            format_id: "public.utf8-plain-text".to_string(),
            bytes: text.as_bytes().to_vec(),
        }];
        Ok(self.version)
    }

    fn write_transaction_if_version(
        &mut self,
        expected_version: ClipboardVersion,
        text: &str,
        tx_marker: &str,
    ) -> Result<ClipboardTransaction, ClipboardWriteError> {
        let ver = self.write_plain_text_if_version(expected_version, text)?;
        self.tx_marker = Some(tx_marker.to_owned());
        self.items.push(ClipboardItem {
            format_id: TRANSACTION_MARKER_FORMAT_MACOS.to_string(),
            bytes: tx_marker.as_bytes().to_vec(),
        });
        Ok(ClipboardTransaction {
            version: ver,
            marker: tx_marker.to_owned(),
        })
    }

    fn verify_transaction(&self, tx: &ClipboardTransaction) -> Result<bool, ClipboardWriteError> {
        Ok(self.version == tx.version && self.tx_marker.as_deref() == Some(tx.marker.as_str()))
    }

    fn restore_if_version(
        &mut self,
        expected_version: ClipboardVersion,
        snapshot: &ClipboardSnapshot,
    ) -> ClipboardRestoreStatus {
        self.restore_calls += 1;
        if self.open_busy_on_restore {
            return ClipboardRestoreStatus::RestoreFailed;
        }
        if self.version != expected_version {
            return ClipboardRestoreStatus::RestoreSkipped;
        }
        self.version = ClipboardVersion(self.version.0 + 1);
        self.tx_marker = None;
        self.items = snapshot.items.clone();
        ClipboardRestoreStatus::Restored
    }
}

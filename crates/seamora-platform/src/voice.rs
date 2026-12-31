#![forbid(unsafe_code)]

//! Integration helpers connecting CakCak's single OS keyboard/mouse hook to the shared voice
//! policy (`VoiceHookPort` and `AppPolicy`).

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, RwLock};

use seamora_core::settings::SettingsStore;
use seamora_host_policy::WordResetSync;
use seamora_host_policy::hotkey::{HookCallbackDecision, ModifierState, RawKeyEvent};
use seamora_host_policy::target::AppContext;
use seamora_input_os::VoiceResetSignal;
use seamora_input_os::hook_port::is_terminal_app_id;
pub use seamora_input_os::hook_port::{AppPolicy, VoiceHookPort};

use crate::hook::processor::{HookProcessor, LogicalKey};
use crate::logger::log_hook;

/// Hook and typing-processor effect derived from a [`VoiceHookPort::on_key`] decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoiceDecisionEffect {
    /// Invalidate any forming CakCak V/E modifier toggle chord before continuing or swallowing.
    pub suppress_mode_chord: bool,
    /// Swallow the event so neither the typing engine nor the target application receives it.
    pub swallow: bool,
}

/// Pure mapping from [`HookCallbackDecision`] to CakCak hook and processor actions.
pub const fn map_voice_decision(decision: HookCallbackDecision) -> VoiceDecisionEffect {
    match decision {
        HookCallbackDecision::IgnoreSelfInjected
        | HookCallbackDecision::PassThrough
        | HookCallbackDecision::QueueOverflowCancel => VoiceDecisionEffect {
            suppress_mode_chord: false,
            swallow: false,
        },
        HookCallbackDecision::PassThroughSuppressVeToggle => VoiceDecisionEffect {
            suppress_mode_chord: true,
            swallow: false,
        },
        HookCallbackDecision::Swallow {
            suppress_ve_modifier_toggle,
        } => VoiceDecisionEffect {
            suppress_mode_chord: suppress_ve_modifier_toggle,
            swallow: true,
        },
    }
}

/// Apply a [`HookCallbackDecision`] to `processor` and return whether the event must be swallowed.
pub fn apply_voice_decision(decision: HookCallbackDecision, processor: &mut HookProcessor) -> bool {
    let effect = map_voice_decision(decision);
    if effect.suppress_mode_chord {
        processor.suppress_mode_chord();
    }
    effect.swallow
}

/// Build a host-policy [`ModifierState`] from a snapshot of depressed [`LogicalKey`] modifiers.
pub fn modifier_state_from_logical_keys(keys: &[LogicalKey]) -> ModifierState {
    let mut state = ModifierState::NONE;
    for &key in keys {
        match key {
            LogicalKey::LCtrl => state.l_ctrl = true,
            LogicalKey::RCtrl => state.r_ctrl = true,
            LogicalKey::LAlt => state.l_alt = true,
            LogicalKey::RAlt => state.r_alt = true,
            LogicalKey::LShift => state.l_shift = true,
            LogicalKey::RShift => state.r_shift = true,
            LogicalKey::LMeta => state.l_meta = true,
            LogicalKey::RMeta => state.r_meta = true,
            _ => {}
        }
    }
    state
}

const HEALTH_UNKNOWN: u8 = 0;
const HEALTH_UNHEALTHY: u8 = 1;
const HEALTH_HEALTHY: u8 = 2;

/// Lock-free deduplicating reporter for [`VoiceHookPort::on_hook_health`].
///
/// Ensures identical consecutive health values are suppressed unless [`Self::reset`] was called in
/// between (such as after a wake resync), never holds a lock while invoking the port, and isolates
/// panics inside the port callback so typing cannot be disrupted.
#[derive(Debug, Default)]
pub struct HookHealthState {
    last: AtomicU8,
}

impl HookHealthState {
    pub const fn new() -> Self {
        Self {
            last: AtomicU8::new(HEALTH_UNKNOWN),
        }
    }

    /// Clear the remembered health state so the next report is emitted unconditionally.
    pub fn reset(&self) {
        self.last.store(HEALTH_UNKNOWN, Ordering::Release);
    }

    /// Notify `port` when `healthy` differs from the last reported value. Returns `true` if the
    /// port was invoked.
    pub fn report(&self, port: &dyn VoiceHookPort, healthy: bool) -> bool {
        let next = if healthy {
            HEALTH_HEALTHY
        } else {
            HEALTH_UNHEALTHY
        };
        if self.last.swap(next, Ordering::AcqRel) == next {
            return false;
        }
        if catch_unwind(AssertUnwindSafe(|| port.on_hook_health(healthy))).is_err() {
            log_hook("Recovered from panic inside VoiceHookPort::on_hook_health.");
        }
        true
    }
}

struct ActiveVoicePort {
    port: Arc<dyn VoiceHookPort>,
    word_reset: Option<Arc<WordResetSync>>,
}

/// Hot-swappable [`VoiceHookPort`] slot installed once into `PlatformInputHook::start`.
///
/// When empty (voice off), every callback passes through with zero overhead. The hook callback
/// path never blocks (`try_read`), treating lock contention as `PassThrough`. Clearing waits for
/// any in-flight reader and drops the inner port so no subsequent key-up can be left swallowed.
/// Setting a port immediately forwards the most recently reported OS hook health.
pub struct VoicePortSlot {
    inner: RwLock<Option<ActiveVoicePort>>,
    last_health: AtomicU8,
    reset_signal: RwLock<Option<Arc<VoiceResetSignal>>>,
}

impl Default for VoicePortSlot {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for VoicePortSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let active = self.inner.try_read().is_ok_and(|g| g.is_some());
        f.debug_struct("VoicePortSlot")
            .field("active", &active)
            .finish_non_exhaustive()
    }
}

impl VoicePortSlot {
    pub const fn new() -> Self {
        Self {
            inner: RwLock::new(None),
            last_health: AtomicU8::new(HEALTH_UNKNOWN),
            reset_signal: RwLock::new(None),
        }
    }

    /// Bind the active platform hook's pre-voice [`VoiceResetSignal`] so a `HostRuntime`
    /// [`WordResetSync`] request is forwarded atomically before the next real keystroke.
    pub fn bind_reset_signal(&self, signal: Arc<VoiceResetSignal>) {
        let mut guard = self.reset_signal.write().unwrap_or_else(|e| e.into_inner());
        *guard = Some(signal);
    }

    /// Install an inner [`VoiceHookPort`] and immediately forward the remembered hook health.
    pub fn set(&self, port: Arc<dyn VoiceHookPort>) {
        self.set_inner(port, None);
    }

    /// Install an inner [`VoiceHookPort`] along with its [`WordResetSync`] signal and immediately
    /// forward the remembered hook health.
    pub fn set_with_word_reset(
        &self,
        port: Arc<dyn VoiceHookPort>,
        word_reset: Arc<WordResetSync>,
    ) {
        self.set_inner(port, Some(word_reset));
    }

    fn set_inner(&self, port: Arc<dyn VoiceHookPort>, word_reset: Option<Arc<WordResetSync>>) {
        let port_for_health = Arc::clone(&port);
        let old = {
            let mut guard = self.inner.write().unwrap_or_else(|e| e.into_inner());
            guard.replace(ActiveVoicePort { port, word_reset })
        };
        if let Some(old_active) = old {
            self.forward_pending_word_reset_blocking(&old_active);
            drop(old_active);
        }

        let health = self.last_health.load(Ordering::SeqCst);
        if health != HEALTH_UNKNOWN {
            let healthy = health == HEALTH_HEALTHY;
            if catch_unwind(AssertUnwindSafe(|| port_for_health.on_hook_health(healthy))).is_err() {
                log_hook("Recovered from panic inside VoicePortSlot::set health forward.");
            }
        }
    }

    /// Detach the current inner port. Once this returns, any subsequent key event (including the
    /// key-up of a previously swallowed key-down) passes through untouched.
    pub fn clear(&self) {
        let old = {
            let mut guard = self.inner.write().unwrap_or_else(|e| e.into_inner());
            guard.take()
        };
        if let Some(old_active) = old {
            self.forward_pending_word_reset_blocking(&old_active);
            drop(old_active);
        }
    }

    /// Returns `true` when an inner voice port is currently installed.
    pub fn is_set(&self) -> bool {
        self.inner.try_read().is_ok_and(|g| g.is_some())
    }

    /// Returns the most recently reported hook health, or `None` if no health report arrived yet.
    pub fn current_health(&self) -> Option<bool> {
        match self.last_health.load(Ordering::Acquire) {
            HEALTH_HEALTHY => Some(true),
            HEALTH_UNHEALTHY => Some(false),
            _ => None,
        }
    }

    fn forward_pending_word_reset_nonblocking(&self, active: &ActiveVoicePort) {
        let Some(word_reset) = active.word_reset.as_deref() else {
            return;
        };
        if !word_reset.take_reset_request() {
            return;
        }
        if let Ok(guard) = self.reset_signal.try_read()
            && let Some(signal) = guard.as_ref()
        {
            signal.request_reset();
        } else {
            // Re-arm so the reset is not lost if `bind_reset_signal` briefly contended.
            word_reset.request_reset();
        }
    }

    fn forward_pending_word_reset_blocking(&self, active: &ActiveVoicePort) {
        let Some(word_reset) = active.word_reset.as_deref() else {
            return;
        };
        if word_reset.take_reset_request() {
            let guard = self.reset_signal.read().unwrap_or_else(|e| e.into_inner());
            if let Some(signal) = guard.as_ref() {
                signal.request_reset();
            }
        }
    }
}

impl VoiceHookPort for VoicePortSlot {
    fn on_key(&self, event: RawKeyEvent) -> HookCallbackDecision {
        let Ok(guard) = self.inner.try_read() else {
            return HookCallbackDecision::PassThrough;
        };
        let Some(active) = guard.as_ref() else {
            return HookCallbackDecision::PassThrough;
        };
        self.forward_pending_word_reset_nonblocking(active);
        catch_unwind(AssertUnwindSafe(|| active.port.on_key(event)))
            .unwrap_or(HookCallbackDecision::PassThrough)
    }

    fn on_pointer(&self) {
        let Ok(guard) = self.inner.try_read() else {
            return;
        };
        let Some(active) = guard.as_ref() else {
            return;
        };
        if catch_unwind(AssertUnwindSafe(|| active.port.on_pointer())).is_err() {
            log_hook("Recovered from panic inside VoicePortSlot::on_pointer.");
        }
    }

    fn on_hook_health(&self, healthy: bool) {
        let next = if healthy {
            HEALTH_HEALTHY
        } else {
            HEALTH_UNHEALTHY
        };
        self.last_health.store(next, Ordering::SeqCst);
        let Ok(guard) = self.inner.try_read() else {
            return;
        };
        let Some(active) = guard.as_ref() else {
            return;
        };
        if catch_unwind(AssertUnwindSafe(|| active.port.on_hook_health(healthy))).is_err() {
            log_hook("Recovered from panic inside VoicePortSlot::on_hook_health.");
        }
    }
}

/// Returns `true` when `exe` matches CakCak's Windows executable family or the running binary name.
pub fn is_own_family_exe(exe: &str, own_exe: Option<&str>) -> bool {
    exe.eq_ignore_ascii_case("seamora-key.exe")
        || exe.eq_ignore_ascii_case("CakCak.exe")
        || own_exe.is_some_and(|own| exe.eq_ignore_ascii_case(own))
}

#[cfg(target_os = "windows")]
fn own_exe_name() -> Option<&'static str> {
    static OWN_EXE: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    OWN_EXE
        .get_or_init(|| {
            std::env::current_exe()
                .ok()?
                .file_name()?
                .to_str()
                .map(|s| s.to_ascii_lowercase())
                .filter(|s| !s.is_empty())
        })
        .as_deref()
}

fn is_own_app_id(app_id: Option<&str>) -> bool {
    #[cfg(target_os = "windows")]
    {
        app_id.is_some_and(|id| is_own_family_exe(id, own_exe_name()))
    }
    #[cfg(target_os = "macos")]
    {
        app_id.is_some_and(|id| id.eq_ignore_ascii_case(seamora_core::i18n::BUNDLE_ID))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = app_id;
        false
    }
}

/// CakCak's [`AppPolicy`] backed by its live [`SettingsStore`].
#[derive(Clone)]
pub struct CakCakAppPolicy {
    pub settings: Arc<SettingsStore>,
}

impl fmt::Debug for CakCakAppPolicy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CakCakAppPolicy").finish_non_exhaustive()
    }
}

impl CakCakAppPolicy {
    pub fn new(settings: Arc<SettingsStore>) -> Self {
        Self { settings }
    }
}

impl AppPolicy for CakCakAppPolicy {
    fn app_context(&self, app_id: Option<&str>, pid: u32) -> AppContext {
        let is_own_app = pid == std::process::id() || is_own_app_id(app_id);
        let is_excluded_app = app_id.is_some_and(|id| self.settings.is_app_excluded(id));
        let is_terminal_app = app_id.is_some_and(is_terminal_app_id);
        let encoding_is_unicode = self
            .settings
            .effective_encoding_for_app((!is_own_app).then_some(app_id).flatten())
            .is_unicode();
        AppContext {
            app_id: app_id.map(str::to_owned),
            is_own_app,
            is_excluded_app,
            is_terminal_app,
            clipboard_paste_allowed: false,
            unicode_direct_allowed: true,
            encoding_is_unicode,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use seamora_host_policy::EventOrigin;
    use seamora_host_policy::hotkey::PolicyKey;

    struct AlwaysSwallowPort;

    impl VoiceHookPort for AlwaysSwallowPort {
        fn on_key(&self, _event: RawKeyEvent) -> HookCallbackDecision {
            HookCallbackDecision::Swallow {
                suppress_ve_modifier_toggle: true,
            }
        }

        fn on_pointer(&self) {}

        fn on_hook_health(&self, _healthy: bool) {}
    }

    #[test]
    fn voice_port_slot_contention_passes_through_without_blocking() {
        let slot = VoicePortSlot::new();
        slot.set(Arc::new(AlwaysSwallowPort));

        let raw = RawKeyEvent {
            key: PolicyKey::Other,
            pressed: true,
            is_repeat: false,
            modifiers: ModifierState::NONE,
            origin: EventOrigin::Physical,
            alt_gr_produces_text: false,
        };
        assert!(matches!(
            slot.on_key(raw),
            HookCallbackDecision::Swallow { .. }
        ));

        // Hold the write lock to simulate concurrent set/clear contention: callback must not block
        // and must return PassThrough immediately.
        let _write_guard = slot.inner.write().unwrap();
        assert_eq!(slot.on_key(raw), HookCallbackDecision::PassThrough);
        slot.on_pointer();
        slot.on_hook_health(false);
        assert_eq!(slot.current_health(), Some(false));
    }
}

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use seamora_core::app_rules::ExcludedApps;
use seamora_core::converter::Charset;
use seamora_core::settings::{MemoryStartupAdapter, SettingsStore};
use seamora_host_policy::hotkey::{
    ActivationMode, ComboModifiers, HookCallbackDecision, HotkeySignal, HotkeyTracker, ModifierKey,
    ModifierState, PolicyKey, RawKeyEvent, TriggerKey, VoiceHotkey,
};
use seamora_host_policy::{BoundedSignalQueue, EventOrigin};
use seamora_platform::hook::processor::{
    HookAction, HookProcessor, KeyInput, LogicalKey, TrailingAction,
};
use seamora_platform::voice::{
    AppPolicy, CakCakAppPolicy, HookHealthState, VoiceDecisionEffect, VoiceHookPort,
    apply_voice_decision, is_own_family_exe, map_voice_decision, modifier_state_from_logical_keys,
};

struct RecordingPort {
    health_events: Mutex<Vec<bool>>,
}

impl RecordingPort {
    fn new() -> Self {
        Self {
            health_events: Mutex::new(Vec::new()),
        }
    }

    fn take_health(&self) -> Vec<bool> {
        std::mem::take(&mut *self.health_events.lock().unwrap())
    }
}

impl VoiceHookPort for RecordingPort {
    fn on_key(&self, _event: RawKeyEvent) -> HookCallbackDecision {
        HookCallbackDecision::PassThrough
    }

    fn on_pointer(&self) {}

    fn on_hook_health(&self, healthy: bool) {
        self.health_events.lock().unwrap().push(healthy);
    }
}

struct PanickingPort {
    health_calls: AtomicUsize,
}

impl PanickingPort {
    fn new() -> Self {
        Self {
            health_calls: AtomicUsize::new(0),
        }
    }
}

impl VoiceHookPort for PanickingPort {
    fn on_key(&self, _event: RawKeyEvent) -> HookCallbackDecision {
        panic!("simulated port on_key panic");
    }

    fn on_pointer(&self) {
        panic!("simulated port on_pointer panic");
    }

    fn on_hook_health(&self, _healthy: bool) {
        self.health_calls.fetch_add(1, Ordering::SeqCst);
        panic!("simulated port on_hook_health panic");
    }
}

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("seamora-voice-policy-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self(dir)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn key_input(k: LogicalKey, raw: u32, pressed: bool, mods: ModifierState) -> KeyInput {
    KeyInput {
        key: k,
        raw_code: raw,
        pressed,
        shift_down: mods.shift(),
        caps_lock_on: false,
        ctrl_down: mods.ctrl(),
        alt_down: mods.alt(),
        meta_down: mods.meta(),
    }
}

#[test]
fn map_voice_decision_covers_all_variants() {
    assert_eq!(
        map_voice_decision(HookCallbackDecision::IgnoreSelfInjected),
        VoiceDecisionEffect {
            suppress_mode_chord: false,
            swallow: false,
        }
    );
    assert_eq!(
        map_voice_decision(HookCallbackDecision::PassThrough),
        VoiceDecisionEffect {
            suppress_mode_chord: false,
            swallow: false,
        }
    );
    assert_eq!(
        map_voice_decision(HookCallbackDecision::QueueOverflowCancel),
        VoiceDecisionEffect {
            suppress_mode_chord: false,
            swallow: false,
        }
    );
    assert_eq!(
        map_voice_decision(HookCallbackDecision::PassThroughSuppressVeToggle),
        VoiceDecisionEffect {
            suppress_mode_chord: true,
            swallow: false,
        }
    );
    assert_eq!(
        map_voice_decision(HookCallbackDecision::Swallow {
            suppress_ve_modifier_toggle: false,
        }),
        VoiceDecisionEffect {
            suppress_mode_chord: false,
            swallow: true,
        }
    );
    assert_eq!(
        map_voice_decision(HookCallbackDecision::Swallow {
            suppress_ve_modifier_toggle: true,
        }),
        VoiceDecisionEffect {
            suppress_mode_chord: true,
            swallow: true,
        }
    );
}

#[test]
fn ctrl_shift_space_voice_chord_suppresses_ve_toggle_without_sticking_modifiers() {
    let mut tracker = HotkeyTracker::new(
        VoiceHotkey::chord(
            ComboModifiers::new(true, false, true, false),
            TriggerKey::Space,
        ),
        ActivationMode::PushToTalk,
    );
    let mut queue = BoundedSignalQueue::new(16);
    let mut processor = HookProcessor::new();
    let opts = seamora_core::settings::Options::defaults();

    let ctrl_only = ModifierState {
        l_ctrl: true,
        ..ModifierState::NONE
    };
    let ctrl_shift = ModifierState {
        l_ctrl: true,
        l_shift: true,
        ..ModifierState::NONE
    };

    // Helper: route event through HotkeyTracker -> apply_voice_decision -> HookProcessor.
    let feed = |tracker: &mut HotkeyTracker,
                queue: &mut BoundedSignalQueue<HotkeySignal>,
                processor: &mut HookProcessor,
                raw: RawKeyEvent,
                lk: LogicalKey,
                code: u32|
     -> Option<HookAction> {
        let decision = tracker.handle_key_event(raw, false, queue);
        if apply_voice_decision(decision, processor) {
            return None;
        }
        Some(processor.handle_key(
            key_input(lk, code, raw.pressed, raw.modifiers),
            &opts,
            1,
            true,
        ))
    };

    // Press Ctrl, Shift, Space (swallowed -> PttDown), release Space (swallowed -> PttUp),
    // release Shift (PassThroughSuppressVeToggle), release Ctrl (PassThroughSuppressVeToggle).
    assert_eq!(
        feed(
            &mut tracker,
            &mut queue,
            &mut processor,
            RawKeyEvent {
                key: PolicyKey::Modifier(ModifierKey::LeftCtrl),
                pressed: true,
                is_repeat: false,
                modifiers: ctrl_only,
                origin: EventOrigin::Physical,
                alt_gr_produces_text: false,
            },
            LogicalKey::LCtrl,
            1,
        ),
        Some(HookAction::PassThrough)
    );
    assert_eq!(
        feed(
            &mut tracker,
            &mut queue,
            &mut processor,
            RawKeyEvent {
                key: PolicyKey::Modifier(ModifierKey::LeftShift),
                pressed: true,
                is_repeat: false,
                modifiers: ctrl_shift,
                origin: EventOrigin::Physical,
                alt_gr_produces_text: false,
            },
            LogicalKey::LShift,
            2,
        ),
        Some(HookAction::PassThrough)
    );
    assert_eq!(
        feed(
            &mut tracker,
            &mut queue,
            &mut processor,
            RawKeyEvent {
                key: PolicyKey::Trigger(TriggerKey::Space),
                pressed: true,
                is_repeat: false,
                modifiers: ctrl_shift,
                origin: EventOrigin::Physical,
                alt_gr_produces_text: false,
            },
            LogicalKey::Space,
            3,
        ),
        None
    );
    assert_eq!(
        feed(
            &mut tracker,
            &mut queue,
            &mut processor,
            RawKeyEvent {
                key: PolicyKey::Trigger(TriggerKey::Space),
                pressed: false,
                is_repeat: false,
                modifiers: ctrl_shift,
                origin: EventOrigin::Physical,
                alt_gr_produces_text: false,
            },
            LogicalKey::Space,
            3,
        ),
        None
    );
    assert_eq!(
        feed(
            &mut tracker,
            &mut queue,
            &mut processor,
            RawKeyEvent {
                key: PolicyKey::Modifier(ModifierKey::LeftShift),
                pressed: false,
                is_repeat: false,
                modifiers: ctrl_only,
                origin: EventOrigin::Physical,
                alt_gr_produces_text: false,
            },
            LogicalKey::LShift,
            2,
        ),
        Some(HookAction::PassThrough)
    );
    assert_eq!(
        feed(
            &mut tracker,
            &mut queue,
            &mut processor,
            RawKeyEvent {
                key: PolicyKey::Modifier(ModifierKey::LeftCtrl),
                pressed: false,
                is_repeat: false,
                modifiers: ModifierState::NONE,
                origin: EventOrigin::Physical,
                alt_gr_produces_text: false,
            },
            LogicalKey::LCtrl,
            1,
        ),
        Some(HookAction::PassThrough)
    );
    assert_eq!(
        queue.drain_all(),
        vec![HotkeySignal::PttDown, HotkeySignal::PttUp]
    );
    assert!(!processor.is_mod_down(LogicalKey::LCtrl));
    assert!(!processor.is_mod_down(LogicalKey::LShift));

    // A normal Ctrl+Shift chord afterwards still toggles V/E.
    assert_eq!(
        feed(
            &mut tracker,
            &mut queue,
            &mut processor,
            RawKeyEvent {
                key: PolicyKey::Modifier(ModifierKey::LeftCtrl),
                pressed: true,
                is_repeat: false,
                modifiers: ctrl_only,
                origin: EventOrigin::Physical,
                alt_gr_produces_text: false,
            },
            LogicalKey::LCtrl,
            1,
        ),
        Some(HookAction::PassThrough)
    );
    assert_eq!(
        feed(
            &mut tracker,
            &mut queue,
            &mut processor,
            RawKeyEvent {
                key: PolicyKey::Modifier(ModifierKey::LeftShift),
                pressed: true,
                is_repeat: false,
                modifiers: ctrl_shift,
                origin: EventOrigin::Physical,
                alt_gr_produces_text: false,
            },
            LogicalKey::LShift,
            2,
        ),
        Some(HookAction::PassThrough)
    );
    assert_eq!(
        feed(
            &mut tracker,
            &mut queue,
            &mut processor,
            RawKeyEvent {
                key: PolicyKey::Modifier(ModifierKey::LeftShift),
                pressed: false,
                is_repeat: false,
                modifiers: ctrl_only,
                origin: EventOrigin::Physical,
                alt_gr_produces_text: false,
            },
            LogicalKey::LShift,
            2,
        ),
        Some(HookAction::ToggleMode)
    );
    assert_eq!(
        feed(
            &mut tracker,
            &mut queue,
            &mut processor,
            RawKeyEvent {
                key: PolicyKey::Modifier(ModifierKey::LeftCtrl),
                pressed: false,
                is_repeat: false,
                modifiers: ModifierState::NONE,
                origin: EventOrigin::Physical,
                alt_gr_produces_text: false,
            },
            LogicalKey::LCtrl,
            1,
        ),
        Some(HookAction::PassThrough)
    );
}

#[test]
fn solo_modifier_ptt_tracker_between_telex_words_and_escape_cancel_preserve_word() {
    let opts = seamora_core::settings::Options::defaults();

    for (mod_key, lk) in [
        (ModifierKey::RightAlt, LogicalKey::RAlt),
        (ModifierKey::RightCtrl, LogicalKey::RCtrl),
    ] {
        let mut tracker = HotkeyTracker::new(
            VoiceHotkey::SoloModifier(mod_key),
            ActivationMode::PushToTalk,
        );
        let mut queue = BoundedSignalQueue::new(32);
        let mut processor = HookProcessor::new();
        let mut screen = String::new();

        let type_seq = |seq: &str,
                        tracker: &mut HotkeyTracker,
                        queue: &mut BoundedSignalQueue<HotkeySignal>,
                        processor: &mut HookProcessor,
                        screen: &mut String| {
            for ch in seq.chars() {
                let (pk, logical, raw_code) = match ch {
                    ' ' => (
                        PolicyKey::Trigger(TriggerKey::Space),
                        LogicalKey::Space,
                        0x31,
                    ),
                    c => (
                        PolicyKey::Trigger(TriggerKey::Letter(c.to_ascii_uppercase())),
                        LogicalKey::Letter(c.to_ascii_uppercase() as u8),
                        c.to_ascii_uppercase() as u32,
                    ),
                };
                let down = RawKeyEvent {
                    key: pk,
                    pressed: true,
                    is_repeat: false,
                    modifiers: ModifierState::NONE,
                    origin: EventOrigin::Physical,
                    alt_gr_produces_text: false,
                };
                let dec = tracker.handle_key_event(down, false, queue);
                assert!(!apply_voice_decision(dec, processor));
                match processor.handle_key(
                    key_input(logical, raw_code, true, ModifierState::NONE),
                    &opts,
                    1,
                    true,
                ) {
                    HookAction::PassThrough => screen.push(ch),
                    HookAction::Inject { edit, trailing } => {
                        for _ in 0..edit.delete {
                            screen.pop();
                        }
                        screen.push_str(&edit.insert);
                        if let TrailingAction::Char(t) = trailing {
                            screen.push(t);
                        }
                    }
                    HookAction::Swallow => {}
                    other => panic!("unexpected action {other:?}"),
                }
                let up = RawKeyEvent {
                    pressed: false,
                    ..down
                };
                let dec_up = tracker.handle_key_event(up, false, queue);
                assert!(!apply_voice_decision(dec_up, processor));
                let _ = processor.handle_key(
                    key_input(logical, raw_code, false, ModifierState::NONE),
                    &opts,
                    1,
                    true,
                );
            }
        };

        type_seq(
            "tieengs",
            &mut tracker,
            &mut queue,
            &mut processor,
            &mut screen,
        );
        assert_eq!(screen, "tiếng");

        let mut ptt_mods = ModifierState::NONE;
        match mod_key {
            ModifierKey::RightAlt => ptt_mods.r_alt = true,
            ModifierKey::RightCtrl => ptt_mods.r_ctrl = true,
            _ => unreachable!(),
        }
        let ptt_down = RawKeyEvent {
            key: PolicyKey::Modifier(mod_key),
            pressed: true,
            is_repeat: false,
            modifiers: ptt_mods,
            origin: EventOrigin::Physical,
            alt_gr_produces_text: false,
        };
        assert!(apply_voice_decision(
            tracker.handle_key_event(ptt_down, false, &mut queue),
            &mut processor,
        ));
        assert!(!processor.is_mod_down(lk));

        // Escape while voice session is active is swallowed without triggering EscRestore.
        let esc_down = RawKeyEvent {
            key: PolicyKey::Escape,
            pressed: true,
            is_repeat: false,
            modifiers: ptt_mods,
            origin: EventOrigin::Physical,
            alt_gr_produces_text: false,
        };
        assert!(apply_voice_decision(
            tracker.handle_key_event(esc_down, true, &mut queue),
            &mut processor,
        ));
        assert_eq!(processor.engine().word(), "tiếng");
        assert!(processor.take_last_esc_restored().is_none());

        let ptt_up = RawKeyEvent {
            key: PolicyKey::Modifier(mod_key),
            pressed: false,
            is_repeat: false,
            modifiers: ModifierState::NONE,
            origin: EventOrigin::Physical,
            alt_gr_produces_text: false,
        };
        assert!(apply_voice_decision(
            tracker.handle_key_event(ptt_up, false, &mut queue),
            &mut processor,
        ));
        assert!(!processor.is_mod_down(lk));
        assert_eq!(processor.engine().word(), "tiếng");

        type_seq(
            " vieejt",
            &mut tracker,
            &mut queue,
            &mut processor,
            &mut screen,
        );
        assert_eq!(screen, "tiếng việt");
    }
}

#[test]
fn modifier_state_from_logical_keys_maps_left_right_and_ignores_non_modifiers() {
    assert_eq!(modifier_state_from_logical_keys(&[]), ModifierState::NONE);

    let full = modifier_state_from_logical_keys(&[
        LogicalKey::LCtrl,
        LogicalKey::RCtrl,
        LogicalKey::LAlt,
        LogicalKey::RAlt,
        LogicalKey::LShift,
        LogicalKey::RShift,
        LogicalKey::LMeta,
        LogicalKey::RMeta,
        LogicalKey::CapsLock,
        LogicalKey::Letter(b'A'),
    ]);
    assert_eq!(
        full,
        ModifierState {
            l_ctrl: true,
            r_ctrl: true,
            l_alt: true,
            r_alt: true,
            l_shift: true,
            r_shift: true,
            l_meta: true,
            r_meta: true,
            fn_key: false,
            alt_gr: false,
        }
    );

    let partial = modifier_state_from_logical_keys(&[LogicalKey::RCtrl, LogicalKey::LShift]);
    assert!(!partial.l_ctrl);
    assert!(partial.r_ctrl);
    assert!(partial.l_shift);
    assert!(!partial.r_shift);
}

#[test]
fn hook_health_state_deduplicates_handles_reset_and_isolates_panics() {
    let port = RecordingPort::new();
    let health = HookHealthState::new();

    // First start -> true; repeated true is suppressed.
    assert!(health.report(&port, true));
    assert!(!health.report(&port, true));

    // Timeout / failed reinstall -> false; repeated false on second failure or exit is suppressed.
    assert!(health.report(&port, false));
    assert!(!health.report(&port, false));
    assert!(!health.report(&port, false));

    // Reinstalled / confirmed enabled -> true.
    assert!(health.report(&port, true));
    assert!(!health.report(&port, true));

    // Wake resync resets remembered state so confirmed-enabled true is delivered again.
    health.reset();
    assert!(health.report(&port, true));
    assert!(!health.report(&port, true));

    // Thread exit -> false.
    assert!(health.report(&port, false));
    assert!(!health.report(&port, false));

    assert_eq!(port.take_health(), vec![true, false, true, true, false]);

    // A panicking VoiceHookPort::on_hook_health must not unwind.
    let bad_port = PanickingPort::new();
    let bad_health = HookHealthState::new();
    assert!(bad_health.report(&bad_port, true));
    assert!(!bad_health.report(&bad_port, true));
    assert!(bad_health.report(&bad_port, false));
    assert_eq!(bad_port.health_calls.load(Ordering::SeqCst), 2);
}

#[test]
fn panicking_port_on_key_is_recoverable_as_passthrough() {
    let port: Arc<dyn VoiceHookPort> = Arc::new(PanickingPort::new());
    let raw = RawKeyEvent {
        key: PolicyKey::Other,
        pressed: true,
        is_repeat: false,
        modifiers: ModifierState::NONE,
        origin: EventOrigin::Physical,
        alt_gr_produces_text: false,
    };

    // Mirrors the outer catch_unwind inside macOS tap_callback and Windows on_keyboard.
    let swallowed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut p = HookProcessor::new();
        apply_voice_decision(port.on_key(raw), &mut p)
    }))
    .unwrap_or(false);
    assert!(!swallowed);
}

#[test]
fn cakcak_app_policy_reflects_settings_exclusions_terminals_charset_and_own_app() {
    let tmp = TempDirGuard::new("app-policy");
    let store = Arc::new(SettingsStore::open(
        tmp.0.clone(),
        Arc::new(MemoryStartupAdapter::new(false)),
    ));
    let policy = CakCakAppPolicy {
        settings: Arc::clone(&store),
    };

    // Debug output must not leak filesystem paths or PIDs.
    let dbg = format!("{policy:?}");
    assert!(!dbg.contains("seamora-voice-policy"));
    assert!(!dbg.contains(&std::process::id().to_string()));

    let foreign_pid = std::process::id().wrapping_add(1).max(1);

    // Default settings: Unicode NFC, no exclusions, clipboard paste disallowed, direct allowed.
    let editor = policy.app_context(Some("com.apple.TextEdit"), foreign_pid);
    assert_eq!(editor.app_id.as_deref(), Some("com.apple.TextEdit"));
    assert!(!editor.is_own_app);
    assert!(!editor.is_excluded_app);
    assert!(!editor.is_terminal_app);
    assert!(!editor.clipboard_paste_allowed);
    assert!(editor.unicode_direct_allowed);
    assert!(editor.encoding_is_unicode);

    // Unknown app_id fails closed cleanly (no exclusion, no terminal, not own for foreign pid).
    let none_ctx = policy.app_context(None, foreign_pid);
    assert_eq!(none_ctx.app_id, None);
    assert!(!none_ctx.is_own_app);
    assert!(!none_ctx.is_excluded_app);
    assert!(!none_ctx.is_terminal_app);
    assert!(!none_ctx.clipboard_paste_allowed);
    assert!(none_ctx.unicode_direct_allowed);
    assert!(none_ctx.encoding_is_unicode);

    // Own PID is always recognized as own app.
    let own_pid_ctx = policy.app_context(Some("com.example.other"), std::process::id());
    assert!(own_pid_ctx.is_own_app);

    // Platform own app_id recognition.
    #[cfg(target_os = "macos")]
    assert!(
        policy
            .app_context(Some(seamora_core::i18n::BUNDLE_ID), foreign_pid)
            .is_own_app
    );
    #[cfg(target_os = "windows")]
    {
        assert!(
            policy
                .app_context(Some("CakCak.exe"), foreign_pid)
                .is_own_app
        );
        assert!(
            policy
                .app_context(Some("seamora-key.exe"), foreign_pid)
                .is_own_app
        );
    }

    // Pure own-family exe matcher (tested cross-platform).
    assert!(is_own_family_exe("seamora-key.exe", None));
    assert!(is_own_family_exe("SEAMORA-KEY.EXE", None));
    assert!(is_own_family_exe("CakCak.exe", None));
    assert!(is_own_family_exe("cakcak.exe", None));
    assert!(is_own_family_exe(
        "custom-host.exe",
        Some("Custom-Host.exe")
    ));
    assert!(!is_own_family_exe("notepad.exe", Some("cakcak.exe")));

    // Terminal detection via is_terminal_app_id.
    for term in [
        "com.apple.Terminal",
        "com.googlecode.iterm2",
        "WindowsTerminal.exe",
        "pwsh.exe",
    ] {
        assert!(
            policy.app_context(Some(term), foreign_pid).is_terminal_app,
            "expected terminal for {term}"
        );
    }
    assert!(
        !policy
            .app_context(Some("notepad.exe"), foreign_pid)
            .is_terminal_app
    );

    // Excluded apps (exact, case-insensitive, wildcard prefix).
    let mut excluded = ExcludedApps::new();
    excluded.insert("com.example.Game");
    excluded.insert("com.jetbrains.*");
    excluded.insert("Valorant.exe");
    store.save_excluded_apps_only(excluded).unwrap();

    assert!(
        policy
            .app_context(Some("com.example.game"), foreign_pid)
            .is_excluded_app
    );
    assert!(
        policy
            .app_context(Some("com.jetbrains.intellij"), foreign_pid)
            .is_excluded_app
    );
    assert!(
        policy
            .app_context(Some("valorant.exe"), foreign_pid)
            .is_excluded_app
    );
    assert!(
        !policy
            .app_context(Some("com.apple.TextEdit"), foreign_pid)
            .is_excluded_app
    );

    // Output encoding: only Unicode NFC and NFD report encoding_is_unicode == true.
    for charset in Charset::ALL {
        let mut opts = (*store.current()).clone();
        opts.encoding = charset;
        store.set(opts);
        let ctx = policy.app_context(Some("com.apple.TextEdit"), foreign_pid);
        let expected_unicode = matches!(charset, Charset::UnicodeNfc | Charset::UnicodeNfd);
        assert_eq!(
            ctx.encoding_is_unicode, expected_unicode,
            "encoding_is_unicode mismatch for {charset:?}"
        );
        assert!(!ctx.clipboard_paste_allowed);
        assert!(ctx.unicode_direct_allowed);
    }

    // Per-app encoding override: only apps mapped to legacy charsets report encoding_is_unicode == false
    // while per_app_encoding is enabled; global Unicode apps stay enabled.
    let mut opts = (*store.current()).clone();
    opts.encoding = Charset::UnicodeNfc;
    opts.per_app_encoding = true;
    opts.app_profiles
        .set_encoding("vfp*.exe", Some(Charset::Tcvn3));
    store.set(opts);
    assert!(
        !policy
            .app_context(Some("vfp7.exe"), foreign_pid)
            .encoding_is_unicode
    );
    assert!(
        policy
            .app_context(Some("chrome.exe"), foreign_pid)
            .encoding_is_unicode
    );

    let mut disabled = (*store.current()).clone();
    disabled.per_app_encoding = false;
    store.set(disabled);
    assert!(
        policy
            .app_context(Some("vfp7.exe"), foreign_pid)
            .encoding_is_unicode
    );
}

#[cfg(target_os = "macos")]
#[test]
fn macos_native_key_event_integrates_with_voice_decision_and_ignores_external_synthetic() {
    use seamora_input_os::macos::capture::native_key_event;
    use seamora_input_os::macos::keymap::{FLAG_ALTERNATE, NX_DEVICERALTKEYMASK};

    let mut tracker = HotkeyTracker::new(
        VoiceHotkey::SoloModifier(ModifierKey::RightAlt),
        ActivationMode::PushToTalk,
    );
    let mut queue = BoundedSignalQueue::new(16);
    let mut processor = HookProcessor::new();

    // Synthetic event (source_pid != 0) never triggers PTT.
    let synth = native_key_event(
        true,
        false,
        0x3D,
        FLAG_ALTERNATE | NX_DEVICERALTKEYMASK,
        0,
        4242,
        false,
    );
    assert_eq!(synth.origin, EventOrigin::ExternalSynthetic);
    assert!(!apply_voice_decision(
        tracker.handle_key_event(synth, false, &mut queue),
        &mut processor,
    ));

    // Real physical Right Option down (source_pid == 0) is swallowed -> PttDown.
    let real_down = native_key_event(
        true,
        false,
        0x3D,
        FLAG_ALTERNATE | NX_DEVICERALTKEYMASK,
        0,
        0,
        false,
    );
    assert_eq!(real_down.origin, EventOrigin::Physical);
    assert!(apply_voice_decision(
        tracker.handle_key_event(real_down, false, &mut queue),
        &mut processor,
    ));

    // Real physical Right Option up -> swallowed -> PttUp.
    let real_up = native_key_event(true, false, 0x3D, 0, 0, 0, false);
    assert!(apply_voice_decision(
        tracker.handle_key_event(real_up, false, &mut queue),
        &mut processor,
    ));
    assert_eq!(
        queue.drain_all(),
        vec![HotkeySignal::PttDown, HotkeySignal::PttUp]
    );
}

#[cfg(target_os = "windows")]
#[test]
fn windows_native_key_event_and_tracker_resync_integrate_with_voice_decision() {
    use seamora_input_os::windows::capture::{KeyStateTracker, native_key_event};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_RCONTROL;
    use windows_sys::Win32::UI::WindowsAndMessaging::LLKHF_EXTENDED;

    let mut key_tracker = KeyStateTracker::new();
    key_tracker.resync_modifiers(modifier_state_from_logical_keys(&[]));

    let mut hotkey_tracker = HotkeyTracker::new(
        VoiceHotkey::SoloModifier(ModifierKey::RightCtrl),
        ActivationMode::PushToTalk,
    );
    let mut queue = BoundedSignalQueue::new(16);
    let mut processor = HookProcessor::new();

    let down = native_key_event(
        &mut key_tracker,
        u32::from(VK_RCONTROL),
        0x1D,
        LLKHF_EXTENDED,
        true,
        0,
    );
    assert_eq!(down.origin, EventOrigin::Physical);
    assert!(apply_voice_decision(
        hotkey_tracker.handle_key_event(down, false, &mut queue),
        &mut processor,
    ));

    // Autorepeat while held is swallowed without emitting a second PttDown.
    let repeat = native_key_event(
        &mut key_tracker,
        u32::from(VK_RCONTROL),
        0x1D,
        LLKHF_EXTENDED,
        true,
        0,
    );
    assert!(repeat.is_repeat);
    assert!(apply_voice_decision(
        hotkey_tracker.handle_key_event(repeat, false, &mut queue),
        &mut processor,
    ));

    let up = native_key_event(
        &mut key_tracker,
        u32::from(VK_RCONTROL),
        0x1D,
        LLKHF_EXTENDED,
        false,
        0,
    );
    assert!(apply_voice_decision(
        hotkey_tracker.handle_key_event(up, false, &mut queue),
        &mut processor,
    ));
    assert_eq!(
        queue.drain_all(),
        vec![HotkeySignal::PttDown, HotkeySignal::PttUp]
    );
}

#[test]
fn voice_port_slot_empty_passthrough_health_forward_and_panic_isolation() {
    use seamora_platform::voice::VoicePortSlot;

    let slot = VoicePortSlot::new();
    assert!(!slot.is_set());
    assert_eq!(slot.current_health(), None);

    let raw = RawKeyEvent {
        key: PolicyKey::Modifier(ModifierKey::RightAlt),
        pressed: true,
        is_repeat: false,
        modifiers: ModifierState {
            r_alt: true,
            ..ModifierState::NONE
        },
        origin: EventOrigin::Physical,
        alt_gr_produces_text: false,
    };
    assert_eq!(slot.on_key(raw), HookCallbackDecision::PassThrough);
    slot.on_pointer();

    // Unknown health before any hook report is not fabricated on set().
    let port_unknown = Arc::new(RecordingPort::new());
    slot.set(Arc::clone(&port_unknown) as Arc<dyn VoiceHookPort>);
    assert!(slot.is_set());
    assert!(port_unknown.take_health().is_empty());

    // Live health transitions are forwarded and remembered across clear -> set.
    slot.on_hook_health(true);
    assert_eq!(slot.current_health(), Some(true));
    assert_eq!(port_unknown.take_health(), vec![true]);

    slot.clear();
    assert!(!slot.is_set());

    let port_healthy = Arc::new(RecordingPort::new());
    slot.set(Arc::clone(&port_healthy) as Arc<dyn VoiceHookPort>);
    assert_eq!(port_healthy.take_health(), vec![true]);

    // Unhealthy transition while empty is forwarded immediately on next set().
    slot.clear();
    slot.on_hook_health(false);
    assert_eq!(slot.current_health(), Some(false));
    let port_unhealthy = Arc::new(RecordingPort::new());
    slot.set(Arc::clone(&port_unhealthy) as Arc<dyn VoiceHookPort>);
    assert_eq!(port_unhealthy.take_health(), vec![false]);

    // Panicking inner port never unwinds out of the hook callback.
    let bad = Arc::new(PanickingPort::new());
    slot.set(Arc::clone(&bad) as Arc<dyn VoiceHookPort>);
    assert_eq!(slot.on_key(raw), HookCallbackDecision::PassThrough);
    slot.on_pointer();
    slot.on_hook_health(true);
    assert_eq!(bad.health_calls.load(Ordering::SeqCst), 2);
}

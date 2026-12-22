use seamora_host_policy::hotkey::{
    ActivationMode, ComboModifiers, HookCallbackDecision, HostOs, HotkeyRejectReason, HotkeySignal,
    HotkeyTracker, HotkeyValidationContext, ModifierKey, ModifierState, PolicyKey, RawKeyEvent,
    TriggerKey, VoiceHotkey, validate_voice_hotkey,
};
use seamora_host_policy::{
    BoundedSignalQueue, EventOrigin, KEYBOARD_INJECTION_MARKER, SharedSignalQueue,
    VOICE_INJECTION_MARKER,
};

fn key_event(
    key: PolicyKey,
    pressed: bool,
    is_repeat: bool,
    modifiers: ModifierState,
    origin: EventOrigin,
) -> RawKeyEvent {
    RawKeyEvent {
        key,
        pressed,
        is_repeat,
        modifiers,
        origin,
        alt_gr_produces_text: false,
    }
}

#[test]
fn hotkey_validation_enforces_modifiers_os_altgr_ve_and_approval() {
    let mut mac = HotkeyValidationContext::for_os(HostOs::MacOs);
    let opt_z = VoiceHotkey::chord(
        ComboModifiers::new(false, true, false, false),
        TriggerKey::Letter('z'),
    );
    let opt_shift_f6 = VoiceHotkey::chord(
        ComboModifiers::new(false, true, true, false),
        TriggerKey::Function(6),
    );
    mac.ve_toggle_hotkeys.push(opt_z);
    mac.reserved_app_hotkeys.push(opt_shift_f6);

    // Suitable solo modifiers on macOS.
    let right_opt = VoiceHotkey::SoloModifier(ModifierKey::RightAlt);
    let fn_key = VoiceHotkey::SoloModifier(ModifierKey::Fn);
    let left_shift = VoiceHotkey::SoloModifier(ModifierKey::LeftShift);
    let left_alt = VoiceHotkey::SoloModifier(ModifierKey::LeftAlt);
    assert!(validate_voice_hotkey(right_opt, &mac).is_ok());
    assert!(validate_voice_hotkey(fn_key, &mac).is_ok());
    assert_eq!(
        validate_voice_hotkey(left_shift, &mac),
        Err(HotkeyRejectReason::ShiftOnlyNotAllowed)
    );
    assert_eq!(
        validate_voice_hotkey(left_alt, &mac),
        Err(HotkeyRejectReason::UnsuitableSoloModifier)
    );

    // Reject bare single key and Shift-only combo.
    let bare_a = VoiceHotkey::chord(ComboModifiers::NONE, TriggerKey::Letter('a'));
    let shift_space = VoiceHotkey::chord(
        ComboModifiers::new(false, false, true, false),
        TriggerKey::Space,
    );
    assert_eq!(
        validate_voice_hotkey(bare_a, &mac),
        Err(HotkeyRejectReason::SingleKeyNotAllowed)
    );
    assert_eq!(
        validate_voice_hotkey(shift_space, &mac),
        Err(HotkeyRejectReason::ShiftOnlyNotAllowed)
    );

    // Reject unapproved combo.
    let mut unapproved = mac.clone();
    unapproved.combo_approved = false;
    let opt_space = VoiceHotkey::chord(
        ComboModifiers::new(false, true, false, false),
        TriggerKey::Space,
    );
    assert_eq!(
        validate_voice_hotkey(opt_space, &unapproved),
        Err(HotkeyRejectReason::ComboNotApproved)
    );

    // Reject macOS OS shortcuts and dead keys.
    let cmd_c = VoiceHotkey::chord(
        ComboModifiers::new(false, false, false, true),
        TriggerKey::Letter('c'),
    );
    let opt_e = VoiceHotkey::chord(
        ComboModifiers::new(false, true, false, false),
        TriggerKey::Letter('e'),
    );
    let ctrl_space = VoiceHotkey::chord(
        ComboModifiers::new(true, false, false, false),
        TriggerKey::Space,
    );
    assert_eq!(
        validate_voice_hotkey(cmd_c, &mac),
        Err(HotkeyRejectReason::OsShortcutConflict)
    );
    assert_eq!(
        validate_voice_hotkey(opt_e, &mac),
        Err(HotkeyRejectReason::OsShortcutConflict)
    );
    assert_eq!(
        validate_voice_hotkey(ctrl_space, &mac),
        Err(HotkeyRejectReason::OsShortcutConflict)
    );

    // Reject V/E toggle conflict and reserved app hotkey conflict.
    let opt_upper_z = VoiceHotkey::chord(
        ComboModifiers::new(false, true, false, false),
        TriggerKey::Letter('Z'),
    );
    assert_eq!(
        validate_voice_hotkey(opt_upper_z, &mac),
        Err(HotkeyRejectReason::VeToggleConflict)
    );
    assert_eq!(
        validate_voice_hotkey(opt_shift_f6, &mac),
        Err(HotkeyRejectReason::AppHotkeyConflict)
    );

    // Windows AltGr text-entry and OS shortcut rejections.
    let mut win_altgr = HotkeyValidationContext::for_os(HostOs::Windows);
    win_altgr.alt_gr_produces_text = true;
    let ctrl_alt_e = VoiceHotkey::chord(
        ComboModifiers::new(true, true, false, false),
        TriggerKey::Letter('e'),
    );
    let right_ctrl = VoiceHotkey::SoloModifier(ModifierKey::RightCtrl);
    let ctrl_v = VoiceHotkey::chord(
        ComboModifiers::new(true, false, false, false),
        TriggerKey::Letter('v'),
    );
    let alt_f4 = VoiceHotkey::chord(
        ComboModifiers::new(false, true, false, false),
        TriggerKey::Function(4),
    );
    assert_eq!(
        validate_voice_hotkey(right_opt, &win_altgr),
        Err(HotkeyRejectReason::AltGrProducesText)
    );
    assert_eq!(
        validate_voice_hotkey(ctrl_alt_e, &win_altgr),
        Err(HotkeyRejectReason::AltGrProducesText)
    );
    assert!(validate_voice_hotkey(right_ctrl, &win_altgr).is_ok());
    assert_eq!(
        validate_voice_hotkey(ctrl_v, &win_altgr),
        Err(HotkeyRejectReason::OsShortcutConflict)
    );
    assert_eq!(
        validate_voice_hotkey(alt_f4, &win_altgr),
        Err(HotkeyRejectReason::OsShortcutConflict)
    );
}

#[test]
fn ptt_solo_modifier_pairs_down_up_drops_repeats_and_ignores_self_injected() {
    let mut tracker = HotkeyTracker::new(
        VoiceHotkey::SoloModifier(ModifierKey::RightAlt),
        ActivationMode::PushToTalk,
    );
    let mut queue = BoundedSignalQueue::new(8);
    let r_alt_mod = ModifierState {
        r_alt: true,
        ..ModifierState::NONE
    };
    let r_alt_key = PolicyKey::Modifier(ModifierKey::RightAlt);

    // Self-injected keyboard and voice events must be completely ignored.
    let kb_origin = EventOrigin::from_marker(Some(KEYBOARD_INJECTION_MARKER), true);
    let voice_origin = EventOrigin::from_marker(Some(VOICE_INJECTION_MARKER), true);
    let d_kb = tracker.handle_key_event(
        key_event(r_alt_key, true, false, r_alt_mod, kb_origin),
        false,
        &mut queue,
    );
    assert_eq!(d_kb, HookCallbackDecision::IgnoreSelfInjected);

    let d_voice = tracker.handle_key_event(
        key_event(
            PolicyKey::Other,
            true,
            false,
            ModifierState::NONE,
            voice_origin,
        ),
        false,
        &mut queue,
    );
    assert_eq!(d_voice, HookCallbackDecision::IgnoreSelfInjected);
    assert!(queue.is_empty());

    // Stray key-up without prior key-down is ignored.
    let d_stray = tracker.handle_key_event(
        key_event(
            r_alt_key,
            false,
            false,
            ModifierState::NONE,
            EventOrigin::Physical,
        ),
        false,
        &mut queue,
    );
    assert_eq!(d_stray, HookCallbackDecision::PassThrough);
    assert!(queue.is_empty());

    // Physical RightAlt down -> PttDown.
    let swallow_ve = HookCallbackDecision::Swallow {
        suppress_ve_modifier_toggle: true,
    };
    let d_down = tracker.handle_key_event(
        key_event(r_alt_key, true, false, r_alt_mod, EventOrigin::Physical),
        false,
        &mut queue,
    );
    assert_eq!(d_down, swallow_ve);

    // Repeat events are swallowed without emitting duplicate signals.
    let d_rep = tracker.handle_key_event(
        key_event(r_alt_key, true, true, r_alt_mod, EventOrigin::Physical),
        true,
        &mut queue,
    );
    assert_eq!(d_rep, swallow_ve);
    assert_eq!(queue.len(), 1);

    // Physical RightAlt up -> PttUp.
    let d_up = tracker.handle_key_event(
        key_event(
            r_alt_key,
            false,
            false,
            ModifierState::NONE,
            EventOrigin::Physical,
        ),
        true,
        &mut queue,
    );
    assert_eq!(d_up, swallow_ve);
    assert_eq!(
        queue.drain_all(),
        vec![HotkeySignal::PttDown, HotkeySignal::PttUp]
    );
}

#[test]
fn chord_hotkey_suppresses_ve_modifier_toggle_and_handles_early_modifier_release() {
    let hotkey = VoiceHotkey::chord(
        ComboModifiers::new(true, false, true, false),
        TriggerKey::Space,
    );
    let mut tracker = HotkeyTracker::new(hotkey, ActivationMode::PushToTalk);
    let mut queue = BoundedSignalQueue::new(8);

    let ctrl_shift = ModifierState {
        l_ctrl: true,
        l_shift: true,
        ..ModifierState::NONE
    };
    let shift_only = ModifierState {
        l_shift: true,
        ..ModifierState::NONE
    };
    let swallow_ve = HookCallbackDecision::Swallow {
        suppress_ve_modifier_toggle: true,
    };

    let d_down = tracker.handle_key_event(
        key_event(
            PolicyKey::Trigger(TriggerKey::Space),
            true,
            false,
            ctrl_shift,
            EventOrigin::Physical,
        ),
        false,
        &mut queue,
    );
    assert_eq!(d_down, swallow_ve);

    // User releases Ctrl before Space -> emits PttUp once and suppresses V/E toggle on release.
    let d_ctrl_up = tracker.handle_key_event(
        key_event(
            PolicyKey::Modifier(ModifierKey::LeftCtrl),
            false,
            false,
            shift_only,
            EventOrigin::Physical,
        ),
        true,
        &mut queue,
    );
    assert_eq!(d_ctrl_up, HookCallbackDecision::PassThroughSuppressVeToggle);

    // Subsequent Space up is swallowed cleanly without emitting a second PttUp.
    let d_space_up = tracker.handle_key_event(
        key_event(
            PolicyKey::Trigger(TriggerKey::Space),
            false,
            false,
            shift_only,
            EventOrigin::Physical,
        ),
        false,
        &mut queue,
    );
    assert_eq!(d_space_up, swallow_ve);

    // Final Shift up also passes through with V/E suppression and clears the flag.
    let d_shift_up = tracker.handle_key_event(
        key_event(
            PolicyKey::Modifier(ModifierKey::LeftShift),
            false,
            false,
            ModifierState::NONE,
            EventOrigin::Physical,
        ),
        false,
        &mut queue,
    );
    assert_eq!(
        d_shift_up,
        HookCallbackDecision::PassThroughSuppressVeToggle
    );
    assert!(!tracker.should_suppress_ve_modifier_toggle());
    assert_eq!(
        queue.drain_all(),
        vec![HotkeySignal::PttDown, HotkeySignal::PttUp]
    );
}

#[test]
fn escape_behavior_differs_inside_and_outside_session_and_queue_overflow_cancels() {
    let mut tracker = HotkeyTracker::new(
        VoiceHotkey::SoloModifier(ModifierKey::RightAlt),
        ActivationMode::PushToTalk,
    );
    let mut queue = BoundedSignalQueue::new(1);
    let r_alt_mod = ModifierState {
        r_alt: true,
        ..ModifierState::NONE
    };

    // Outside a session, Escape passes through for CakCak EscRestore / target app.
    let d_esc_idle = tracker.handle_key_event(
        key_event(
            PolicyKey::Escape,
            true,
            false,
            ModifierState::NONE,
            EventOrigin::Physical,
        ),
        false,
        &mut queue,
    );
    assert_eq!(d_esc_idle, HookCallbackDecision::PassThrough);
    assert!(queue.is_empty());

    // Fill the bounded queue (capacity 1) with PttDown.
    let d_down = tracker.handle_key_event(
        key_event(
            PolicyKey::Modifier(ModifierKey::RightAlt),
            true,
            false,
            r_alt_mod,
            EventOrigin::Physical,
        ),
        false,
        &mut queue,
    );
    assert_eq!(
        d_down,
        HookCallbackDecision::Swallow {
            suppress_ve_modifier_toggle: true,
        }
    );

    // Next signal overflows the bounded queue immediately without blocking.
    let d_overflow = tracker.handle_key_event(
        key_event(
            PolicyKey::Escape,
            true,
            false,
            r_alt_mod,
            EventOrigin::Physical,
        ),
        true,
        &mut queue,
    );
    assert_eq!(d_overflow, HookCallbackDecision::QueueOverflowCancel);
    assert!(queue.overflow_latched());
    assert_eq!(queue.dropped_count(), 1);

    // SharedSignalQueue also latches overflow without blocking.
    let shared = SharedSignalQueue::new(1);
    assert!(shared.try_push(HotkeySignal::PttDown).is_ok());
    assert!(shared.try_push(HotkeySignal::PttUp).is_err());
    assert!(shared.take_overflow_flag());
    assert!(!shared.take_overflow_flag());
}

#[test]
fn right_shift_validation_is_windows_only_and_left_shift_stays_rejected() {
    let mac = HotkeyValidationContext::for_os(HostOs::MacOs);
    let win = HotkeyValidationContext::for_os(HostOs::Windows);
    let rshift = VoiceHotkey::SoloModifier(ModifierKey::RightShift);
    let lshift = VoiceHotkey::SoloModifier(ModifierKey::LeftShift);
    let shift_chord = VoiceHotkey::chord(
        ComboModifiers::new(false, false, true, false),
        TriggerKey::Letter('a'),
    );

    assert_eq!(validate_voice_hotkey(rshift, &win), Ok(rshift));
    assert_eq!(
        validate_voice_hotkey(rshift, &mac),
        Err(HotkeyRejectReason::ShiftOnlyNotAllowed)
    );
    assert_eq!(
        validate_voice_hotkey(lshift, &win),
        Err(HotkeyRejectReason::ShiftOnlyNotAllowed)
    );
    assert_eq!(
        validate_voice_hotkey(lshift, &mac),
        Err(HotkeyRejectReason::ShiftOnlyNotAllowed)
    );
    assert_eq!(
        validate_voice_hotkey(shift_chord, &win),
        Err(HotkeyRejectReason::ShiftOnlyNotAllowed)
    );
}

#[test]
fn right_shift_ptt_activates_on_first_repeat_passes_through_and_supports_escape() {
    let mut tracker = HotkeyTracker::new(
        VoiceHotkey::SoloModifier(ModifierKey::RightShift),
        ActivationMode::PushToTalk,
    );
    let mut queue = BoundedSignalQueue::new(16);
    let rshift = PolicyKey::Modifier(ModifierKey::RightShift);
    let rshift_mod = ModifierState {
        r_shift: true,
        ..ModifierState::NONE
    };

    // Repeat without a prior tracked down never starts PTT.
    assert_eq!(
        tracker.handle_key_event(
            key_event(rshift, true, true, rshift_mod, EventOrigin::Physical),
            false,
            &mut queue,
        ),
        HookCallbackDecision::PassThrough
    );
    assert!(queue.is_empty());
    assert!(!tracker.is_active_down());

    // Quick tap (down + up without repeat) emits nothing and passes through.
    assert_eq!(
        tracker.handle_key_event(
            key_event(rshift, true, false, rshift_mod, EventOrigin::Physical),
            false,
            &mut queue,
        ),
        HookCallbackDecision::PassThrough
    );
    assert_eq!(
        tracker.handle_key_event(
            key_event(
                rshift,
                false,
                false,
                ModifierState::NONE,
                EventOrigin::Physical
            ),
            false,
            &mut queue,
        ),
        HookCallbackDecision::PassThrough
    );
    assert!(queue.is_empty());
    assert!(!tracker.should_suppress_ve_modifier_toggle());

    // Clean hold: down -> first repeat emits PttDown -> subsequent repeats silent -> up emits PttUp.
    assert_eq!(
        tracker.handle_key_event(
            key_event(rshift, true, false, rshift_mod, EventOrigin::Physical),
            false,
            &mut queue,
        ),
        HookCallbackDecision::PassThrough
    );
    assert!(queue.is_empty());
    assert!(!tracker.is_active_down());

    assert_eq!(
        tracker.handle_key_event(
            key_event(rshift, true, true, rshift_mod, EventOrigin::Physical),
            false,
            &mut queue,
        ),
        HookCallbackDecision::PassThrough
    );
    assert_eq!(queue.drain_all(), vec![HotkeySignal::PttDown]);
    assert!(tracker.is_active_down());
    assert!(!tracker.should_suppress_ve_modifier_toggle());

    // Second repeat emits nothing; ordinary key during hold emits UserKeyActivity; Escape cancels.
    assert_eq!(
        tracker.handle_key_event(
            key_event(rshift, true, true, rshift_mod, EventOrigin::Physical),
            true,
            &mut queue,
        ),
        HookCallbackDecision::PassThrough
    );
    assert_eq!(
        tracker.handle_key_event(
            key_event(
                PolicyKey::Other,
                true,
                false,
                rshift_mod,
                EventOrigin::Physical
            ),
            true,
            &mut queue,
        ),
        HookCallbackDecision::PassThrough
    );
    assert_eq!(
        tracker.handle_key_event(
            key_event(
                PolicyKey::Escape,
                true,
                false,
                rshift_mod,
                EventOrigin::Physical
            ),
            true,
            &mut queue,
        ),
        HookCallbackDecision::Swallow {
            suppress_ve_modifier_toggle: false,
        }
    );
    assert_eq!(
        tracker.handle_key_event(
            key_event(
                rshift,
                false,
                false,
                ModifierState::NONE,
                EventOrigin::Physical
            ),
            false,
            &mut queue,
        ),
        HookCallbackDecision::PassThrough
    );
    assert!(!tracker.is_active_down());
    assert!(!tracker.should_suppress_ve_modifier_toggle());
    assert_eq!(
        queue.drain_all(),
        vec![
            HotkeySignal::UserKeyActivity,
            HotkeySignal::EscapePressed,
            HotkeySignal::PttUp,
        ]
    );
}

#[test]
fn right_shift_disqualified_by_other_key_modifier_pointer_and_reset() {
    let mut tracker = HotkeyTracker::new(
        VoiceHotkey::SoloModifier(ModifierKey::RightShift),
        ActivationMode::PushToTalk,
    );
    let mut queue = BoundedSignalQueue::new(16);
    let rshift = PolicyKey::Modifier(ModifierKey::RightShift);
    let rshift_mod = ModifierState {
        r_shift: true,
        ..ModifierState::NONE
    };

    // Typing a capital letter disqualifies the hold until release.
    let _ = tracker.handle_key_event(
        key_event(rshift, true, false, rshift_mod, EventOrigin::Physical),
        false,
        &mut queue,
    );
    let _ = tracker.handle_key_event(
        key_event(
            PolicyKey::Trigger(TriggerKey::Letter('A')),
            true,
            false,
            rshift_mod,
            EventOrigin::Physical,
        ),
        false,
        &mut queue,
    );
    let _ = tracker.handle_key_event(
        key_event(rshift, true, true, rshift_mod, EventOrigin::Physical),
        false,
        &mut queue,
    );
    let _ = tracker.handle_key_event(
        key_event(
            rshift,
            false,
            false,
            ModifierState::NONE,
            EventOrigin::Physical,
        ),
        false,
        &mut queue,
    );
    assert_eq!(queue.drain_all(), vec![HotkeySignal::UserKeyActivity]);
    assert!(!tracker.is_active_down());

    // Other modifier already held at down (e.g. LShift + RShift) disqualifies the press.
    let both_shift = ModifierState {
        l_shift: true,
        r_shift: true,
        ..ModifierState::NONE
    };
    let _ = tracker.handle_key_event(
        key_event(rshift, true, false, both_shift, EventOrigin::Physical),
        false,
        &mut queue,
    );
    let _ = tracker.handle_key_event(
        key_event(rshift, true, true, both_shift, EventOrigin::Physical),
        false,
        &mut queue,
    );
    let _ = tracker.handle_key_event(
        key_event(
            rshift,
            false,
            false,
            ModifierState::NONE,
            EventOrigin::Physical,
        ),
        false,
        &mut queue,
    );
    assert!(queue.is_empty());

    // Other modifier pressed after RShift down (e.g. RShift then LShift) disqualifies.
    let _ = tracker.handle_key_event(
        key_event(rshift, true, false, rshift_mod, EventOrigin::Physical),
        false,
        &mut queue,
    );
    let _ = tracker.handle_key_event(
        key_event(
            PolicyKey::Modifier(ModifierKey::LeftShift),
            true,
            false,
            both_shift,
            EventOrigin::Physical,
        ),
        false,
        &mut queue,
    );
    let _ = tracker.handle_key_event(
        key_event(rshift, true, true, both_shift, EventOrigin::Physical),
        false,
        &mut queue,
    );
    let _ = tracker.handle_key_event(
        key_event(
            rshift,
            false,
            false,
            ModifierState::NONE,
            EventOrigin::Physical,
        ),
        false,
        &mut queue,
    );
    assert!(queue.is_empty());

    // Pointer activity (Shift+click) disqualifies until release.
    let _ = tracker.handle_key_event(
        key_event(rshift, true, false, rshift_mod, EventOrigin::Physical),
        false,
        &mut queue,
    );
    tracker.note_pointer_activity();
    let _ = tracker.handle_key_event(
        key_event(rshift, true, true, rshift_mod, EventOrigin::Physical),
        false,
        &mut queue,
    );
    let _ = tracker.handle_key_event(
        key_event(
            rshift,
            false,
            false,
            ModifierState::NONE,
            EventOrigin::Physical,
        ),
        false,
        &mut queue,
    );
    assert!(queue.is_empty());

    // Hook reset clears both candidate and active PTT states.
    let _ = tracker.handle_key_event(
        key_event(rshift, true, false, rshift_mod, EventOrigin::Physical),
        false,
        &mut queue,
    );
    assert!(!tracker.reset_on_hook_reset());
    let _ = tracker.handle_key_event(
        key_event(rshift, true, true, rshift_mod, EventOrigin::Physical),
        false,
        &mut queue,
    );
    assert!(queue.is_empty());

    let _ = tracker.handle_key_event(
        key_event(rshift, true, false, rshift_mod, EventOrigin::Physical),
        false,
        &mut queue,
    );
    let _ = tracker.handle_key_event(
        key_event(rshift, true, true, rshift_mod, EventOrigin::Physical),
        false,
        &mut queue,
    );
    assert_eq!(queue.drain_all(), vec![HotkeySignal::PttDown]);
    assert!(tracker.reset_on_hook_reset());
    assert!(!tracker.is_active_down());
    let _ = tracker.handle_key_event(
        key_event(
            rshift,
            false,
            false,
            ModifierState::NONE,
            EventOrigin::Physical,
        ),
        false,
        &mut queue,
    );
    assert!(queue.is_empty());
}

#[test]
fn right_shift_toggle_fires_only_on_clean_tap_release() {
    let mut tracker = HotkeyTracker::new(
        VoiceHotkey::SoloModifier(ModifierKey::RightShift),
        ActivationMode::Toggle,
    );
    let mut queue = BoundedSignalQueue::new(16);
    let rshift = PolicyKey::Modifier(ModifierKey::RightShift);
    let rshift_mod = ModifierState {
        r_shift: true,
        ..ModifierState::NONE
    };

    // Clean tap: down -> up emits TogglePressed on release.
    assert_eq!(
        tracker.handle_key_event(
            key_event(rshift, true, false, rshift_mod, EventOrigin::Physical),
            false,
            &mut queue,
        ),
        HookCallbackDecision::PassThrough
    );
    assert!(queue.is_empty());
    assert_eq!(
        tracker.handle_key_event(
            key_event(
                rshift,
                false,
                false,
                ModifierState::NONE,
                EventOrigin::Physical
            ),
            false,
            &mut queue,
        ),
        HookCallbackDecision::PassThrough
    );
    assert_eq!(queue.drain_all(), vec![HotkeySignal::TogglePressed]);

    // Hold with repeat disqualifies Toggle release.
    let _ = tracker.handle_key_event(
        key_event(rshift, true, false, rshift_mod, EventOrigin::Physical),
        false,
        &mut queue,
    );
    let _ = tracker.handle_key_event(
        key_event(rshift, true, true, rshift_mod, EventOrigin::Physical),
        false,
        &mut queue,
    );
    let _ = tracker.handle_key_event(
        key_event(
            rshift,
            false,
            false,
            ModifierState::NONE,
            EventOrigin::Physical,
        ),
        false,
        &mut queue,
    );
    assert!(queue.is_empty());

    // Pointer click in between disqualifies Toggle release.
    let _ = tracker.handle_key_event(
        key_event(rshift, true, false, rshift_mod, EventOrigin::Physical),
        false,
        &mut queue,
    );
    tracker.note_pointer_activity();
    let _ = tracker.handle_key_event(
        key_event(
            rshift,
            false,
            false,
            ModifierState::NONE,
            EventOrigin::Physical,
        ),
        false,
        &mut queue,
    );
    assert!(queue.is_empty());

    // Shift + Escape disqualifies Toggle release.
    let _ = tracker.handle_key_event(
        key_event(rshift, true, false, rshift_mod, EventOrigin::Physical),
        false,
        &mut queue,
    );
    let _ = tracker.handle_key_event(
        key_event(
            PolicyKey::Escape,
            true,
            false,
            rshift_mod,
            EventOrigin::Physical,
        ),
        false,
        &mut queue,
    );
    let _ = tracker.handle_key_event(
        key_event(
            rshift,
            false,
            false,
            ModifierState::NONE,
            EventOrigin::Physical,
        ),
        false,
        &mut queue,
    );
    assert!(queue.is_empty());

    // Reconfigure clears pending candidate so release emits nothing.
    let _ = tracker.handle_key_event(
        key_event(rshift, true, false, rshift_mod, EventOrigin::Physical),
        false,
        &mut queue,
    );
    tracker.reconfigure(
        VoiceHotkey::SoloModifier(ModifierKey::RightShift),
        ActivationMode::Toggle,
    );
    let _ = tracker.handle_key_event(
        key_event(
            rshift,
            false,
            false,
            ModifierState::NONE,
            EventOrigin::Physical,
        ),
        false,
        &mut queue,
    );
    assert!(queue.is_empty());
}

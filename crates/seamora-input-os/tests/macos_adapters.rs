#![cfg(target_os = "macos")]

use std::collections::HashSet;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use seamora_host_policy::EventOrigin;
use seamora_host_policy::hotkey::{
    HookCallbackDecision, ModifierKey, ModifierState, PolicyKey, RawKeyEvent, TriggerKey,
};
use seamora_host_policy::inject::{TextSinkError, VoiceTextSink};
use seamora_host_policy::target::{
    ImeCompositionState, IntegrityStatus, KeyboardLayoutKind, TargetProvider,
};
use seamora_input_os::hook_port::{DefaultAppPolicy, VoiceHookPort};
use seamora_input_os::macos::capture::{MacCaptureHook, native_key_event};
use seamora_input_os::macos::clipboard::MacClipboardBackend;
use seamora_input_os::macos::emit::{
    KEYCODE_ANSI_V, KEYCODE_COMMAND, MacTextSink, build_paste_events,
};
use seamora_input_os::macos::keymap::{
    self, FLAG_ALTERNATE, FLAG_COMMAND, FLAG_CONTROL, FLAG_SECONDARY_FN, FLAG_SHIFT,
    NX_DEVICELALTKEYMASK, NX_DEVICELCMDKEYMASK, NX_DEVICELCTLKEYMASK, NX_DEVICELSHIFTKEYMASK,
    NX_DEVICERALTKEYMASK, NX_DEVICERCMDKEYMASK, NX_DEVICERCTLKEYMASK, NX_DEVICERSHIFTKEYMASK,
};
use seamora_input_os::macos::system::SystemStateProbe;
use seamora_input_os::macos::target::{
    InputSourceProbe, MacTargetProvider, is_accessibility_trusted,
};
use seamora_input_os::system_state::SystemStateSource;
use seamora_input_os::{KEYBOARD_INJECTION_MARKER, VOICE_INJECTION_MARKER};

#[test]
fn keymap_maps_all_ansi_letters_digits_f1_to_f20_space_escape_and_modifiers() {
    let letters: &[(u16, char)] = &[
        (0x00, 'A'),
        (0x0B, 'B'),
        (0x08, 'C'),
        (0x02, 'D'),
        (0x0E, 'E'),
        (0x03, 'F'),
        (0x05, 'G'),
        (0x04, 'H'),
        (0x22, 'I'),
        (0x26, 'J'),
        (0x28, 'K'),
        (0x25, 'L'),
        (0x2E, 'M'),
        (0x2D, 'N'),
        (0x1F, 'O'),
        (0x23, 'P'),
        (0x0C, 'Q'),
        (0x0F, 'R'),
        (0x01, 'S'),
        (0x11, 'T'),
        (0x20, 'U'),
        (0x09, 'V'),
        (0x0D, 'W'),
        (0x07, 'X'),
        (0x10, 'Y'),
        (0x06, 'Z'),
    ];
    let mut seen_codes = HashSet::new();
    for &(code, ch) in letters {
        assert!(seen_codes.insert(code));
        assert_eq!(
            keymap::policy_key(code),
            PolicyKey::Trigger(TriggerKey::Letter(ch))
        );
    }

    let digits: &[(u16, u8)] = &[
        (0x1D, 0),
        (0x12, 1),
        (0x13, 2),
        (0x14, 3),
        (0x15, 4),
        (0x17, 5),
        (0x16, 6),
        (0x1A, 7),
        (0x1C, 8),
        (0x19, 9),
    ];
    for &(code, d) in digits {
        assert!(seen_codes.insert(code));
        assert_eq!(
            keymap::policy_key(code),
            PolicyKey::Trigger(TriggerKey::Digit(d))
        );
    }

    let fkeys: &[(u16, u8)] = &[
        (0x7A, 1),
        (0x78, 2),
        (0x63, 3),
        (0x76, 4),
        (0x60, 5),
        (0x61, 6),
        (0x62, 7),
        (0x64, 8),
        (0x65, 9),
        (0x6D, 10),
        (0x67, 11),
        (0x6F, 12),
        (0x69, 13),
        (0x6B, 14),
        (0x71, 15),
        (0x6A, 16),
        (0x40, 17),
        (0x4F, 18),
        (0x50, 19),
        (0x5A, 20),
    ];
    for &(code, n) in fkeys {
        assert!(seen_codes.insert(code));
        assert_eq!(
            keymap::policy_key(code),
            PolicyKey::Trigger(TriggerKey::Function(n))
        );
    }

    assert!(seen_codes.insert(0x31));
    assert_eq!(
        keymap::policy_key(0x31),
        PolicyKey::Trigger(TriggerKey::Space)
    );
    assert!(seen_codes.insert(0x35));
    assert_eq!(keymap::policy_key(0x35), PolicyKey::Escape);

    let modifiers: &[(u16, ModifierKey)] = &[
        (0x3B, ModifierKey::LeftCtrl),
        (0x3E, ModifierKey::RightCtrl),
        (0x3A, ModifierKey::LeftAlt),
        (0x3D, ModifierKey::RightAlt),
        (0x38, ModifierKey::LeftShift),
        (0x3C, ModifierKey::RightShift),
        (0x37, ModifierKey::LeftMeta),
        (0x36, ModifierKey::RightMeta),
        (0x3F, ModifierKey::Fn),
    ];
    for &(code, m) in modifiers {
        assert!(seen_codes.insert(code));
        assert_eq!(keymap::policy_key(code), PolicyKey::Modifier(m));
    }

    // Ordinary / non-trigger keys collapse to PolicyKey::Other.
    for code in [0x24u16, 0x30, 0x33, 0x39, 0x7B, 0xFF] {
        assert_eq!(keymap::policy_key(code), PolicyKey::Other);
    }
}

#[test]
fn modifier_state_decodes_device_dependent_left_right_and_fn_bits() {
    assert_eq!(keymap::modifier_state(0), ModifierState::NONE);

    let cases: &[(u64, ModifierState)] = &[
        (
            FLAG_CONTROL | NX_DEVICELCTLKEYMASK,
            ModifierState {
                l_ctrl: true,
                ..ModifierState::NONE
            },
        ),
        (
            FLAG_CONTROL | NX_DEVICERCTLKEYMASK,
            ModifierState {
                r_ctrl: true,
                ..ModifierState::NONE
            },
        ),
        (
            FLAG_ALTERNATE | NX_DEVICELALTKEYMASK,
            ModifierState {
                l_alt: true,
                ..ModifierState::NONE
            },
        ),
        (
            FLAG_ALTERNATE | NX_DEVICERALTKEYMASK,
            ModifierState {
                r_alt: true,
                ..ModifierState::NONE
            },
        ),
        (
            FLAG_SHIFT | NX_DEVICELSHIFTKEYMASK,
            ModifierState {
                l_shift: true,
                ..ModifierState::NONE
            },
        ),
        (
            FLAG_SHIFT | NX_DEVICERSHIFTKEYMASK,
            ModifierState {
                r_shift: true,
                ..ModifierState::NONE
            },
        ),
        (
            FLAG_COMMAND | NX_DEVICELCMDKEYMASK,
            ModifierState {
                l_meta: true,
                ..ModifierState::NONE
            },
        ),
        (
            FLAG_COMMAND | NX_DEVICERCMDKEYMASK,
            ModifierState {
                r_meta: true,
                ..ModifierState::NONE
            },
        ),
        (
            FLAG_SECONDARY_FN,
            ModifierState {
                fn_key: true,
                ..ModifierState::NONE
            },
        ),
    ];

    for &(flags, expected) in cases {
        assert_eq!(keymap::modifier_state(flags), expected);
    }

    // Both left and right held simultaneously remain distinct.
    let both_alt = FLAG_ALTERNATE | NX_DEVICELALTKEYMASK | NX_DEVICERALTKEYMASK;
    let state = keymap::modifier_state(both_alt);
    assert!(state.l_alt && state.r_alt && !state.alt_gr);

    // Device-independent fallback without side bits still reports the modifier held (fail-closed).
    let generic_shift = keymap::modifier_state(FLAG_SHIFT);
    assert!(generic_shift.shift() && generic_shift.any_held());
}

#[test]
fn native_key_event_handles_markers_synthetic_pid_and_flags_changed_sides() {
    // Physical key press + autorepeat.
    let phys = native_key_event(false, true, 0x00, 0, 0, 0, false);
    assert_eq!(phys.key, PolicyKey::Trigger(TriggerKey::Letter('A')));
    assert!(phys.pressed);
    assert!(!phys.is_repeat);
    assert_eq!(phys.origin, EventOrigin::Physical);

    let rep = native_key_event(false, true, 0x00, 0, 0, 0, true);
    assert!(rep.is_repeat);
    assert_eq!(rep.origin, EventOrigin::Physical);

    // Markers classify self-injected events even when source_pid is non-zero.
    let voice = native_key_event(
        false,
        true,
        0x00,
        0,
        VOICE_INJECTION_MARKER as i64,
        4242,
        false,
    );
    assert_eq!(voice.origin, EventOrigin::VoiceInjected);

    let kb = native_key_event(
        false,
        true,
        0x00,
        0,
        KEYBOARD_INJECTION_MARKER as i64,
        4242,
        false,
    );
    assert_eq!(kb.origin, EventOrigin::KeyboardInjected);

    // Unmarked event with a non-zero poster PID is ExternalSynthetic.
    let ext = native_key_event(false, true, 0x00, 0, 0, 999, false);
    assert_eq!(ext.origin, EventOrigin::ExternalSynthetic);

    // Negative user_data never aliases a marker.
    let neg_phys = native_key_event(false, true, 0x00, 0, -1, 0, false);
    assert_eq!(neg_phys.origin, EventOrigin::Physical);
    let neg_ext = native_key_event(false, true, 0x00, 0, -1, 999, false);
    assert_eq!(neg_ext.origin, EventOrigin::ExternalSynthetic);

    // FlagsChanged left-vs-right resolution.
    let r_alt_down = native_key_event(
        true,
        false,
        0x3D,
        FLAG_ALTERNATE | NX_DEVICERALTKEYMASK,
        0,
        0,
        false,
    );
    assert_eq!(r_alt_down.key, PolicyKey::Modifier(ModifierKey::RightAlt));
    assert!(r_alt_down.pressed);
    assert!(r_alt_down.modifiers.r_alt && !r_alt_down.modifiers.l_alt);

    // Right Option released while Left Option remains held -> RightAlt pressed must be false.
    let r_alt_up_while_l_held = native_key_event(
        true,
        false,
        0x3D,
        FLAG_ALTERNATE | NX_DEVICELALTKEYMASK,
        0,
        0,
        false,
    );
    assert_eq!(
        r_alt_up_while_l_held.key,
        PolicyKey::Modifier(ModifierKey::RightAlt)
    );
    assert!(!r_alt_up_while_l_held.pressed);
    assert!(r_alt_up_while_l_held.modifiers.l_alt && !r_alt_up_while_l_held.modifiers.r_alt);

    // Right Ctrl vs Left Ctrl device bits.
    let r_ctrl_down = native_key_event(
        true,
        false,
        0x3E,
        FLAG_CONTROL | NX_DEVICERCTLKEYMASK,
        0,
        0,
        false,
    );
    assert_eq!(r_ctrl_down.key, PolicyKey::Modifier(ModifierKey::RightCtrl));
    assert!(r_ctrl_down.pressed);
    assert!(r_ctrl_down.modifiers.r_ctrl && !r_ctrl_down.modifiers.l_ctrl);

    let l_ctrl_check_when_only_r_held = native_key_event(
        true,
        false,
        0x3B,
        FLAG_CONTROL | NX_DEVICERCTLKEYMASK,
        0,
        0,
        false,
    );
    assert!(!l_ctrl_check_when_only_r_held.pressed);

    // Fn key press & release.
    let fn_down = native_key_event(true, false, 0x3F, FLAG_SECONDARY_FN, 0, 0, true);
    assert_eq!(fn_down.key, PolicyKey::Modifier(ModifierKey::Fn));
    assert!(fn_down.pressed);
    assert!(!fn_down.is_repeat);
    assert!(fn_down.modifiers.fn_key);

    let fn_up = native_key_event(true, false, 0x3F, 0, 0, 0, false);
    assert!(!fn_up.pressed);
    assert!(!fn_up.modifiers.fn_key);
}

#[test]
fn emit_rejects_control_chars_oversize_batches_and_paste_without_posting() {
    let mut sink = MacTextSink::new();

    for bad in [
        "\0",
        "\n",
        "\r",
        "\t",
        "\x1b",
        "\x7f",
        "hello\nworld",
        "a\u{0085}b",
    ] {
        assert_eq!(
            sink.emit_unicode_batch(bad, VOICE_INJECTION_MARKER),
            Err(TextSinkError::UnicodeEmitFailed),
        );
    }

    // > 20 UTF-16 code units (ASCII, surrogate pairs, and mixed).
    let oversize_ascii = "a".repeat(21);
    let oversize_emoji = "😀".repeat(11); // 22 UTF-16 code units
    let oversize_mixed = format!("{}😀", "a".repeat(19)); // 21 UTF-16 code units
    for bad in [&oversize_ascii, &oversize_emoji, &oversize_mixed] {
        assert_eq!(
            sink.emit_unicode_batch(bad, VOICE_INJECTION_MARKER),
            Err(TextSinkError::UnicodeEmitFailed),
        );
    }

    // Empty batch is a no-op without posting.
    assert_eq!(sink.emit_unicode_batch("", VOICE_INJECTION_MARKER), Ok(()));

    // Marked Cmd+V paste events carry Command flags (`[true, true, true, false]`) and
    // VOICE_INJECTION_MARKER on all 4 events.
    let events = build_paste_events(VOICE_INJECTION_MARKER).expect("build Cmd+V paste events");
    let expected = [
        (KEYCODE_COMMAND, true),
        (KEYCODE_ANSI_V, true),
        (KEYCODE_ANSI_V, true),
        (KEYCODE_COMMAND, false),
    ];
    for (idx, &(expected_key, expected_cmd_flag)) in expected.iter().enumerate() {
        let ev = &events[idx];
        let kc = objc2_core_graphics::CGEvent::integer_value_field(
            Some(ev),
            objc2_core_graphics::CGEventField::KeyboardEventKeycode,
        ) as u16;
        let ud = objc2_core_graphics::CGEvent::integer_value_field(
            Some(ev),
            objc2_core_graphics::CGEventField::EventSourceUserData,
        );
        let flags = objc2_core_graphics::CGEvent::flags(Some(ev));
        assert_eq!(kc, expected_key);
        assert_eq!(ud, VOICE_INJECTION_MARKER as i64);
        assert_eq!(
            flags.contains(objc2_core_graphics::CGEventFlags::MaskCommand),
            expected_cmd_flag
        );
    }
}

#[test]
fn macos_clipboard_backend_unique_pasteboard_privacy_markers_tx_token_and_restore() {
    use seamora_host_policy::clipboard::{
        ClipboardBackend, ClipboardBackupError, ClipboardRestoreStatus,
        TRANSACTION_MARKER_FORMAT_MACOS,
    };

    let mut backend = MacClipboardBackend::new_unique();

    // 1. Multi-format (UTF-8 + RTF + PNG) backup -> guarded write -> privacy markers -> restore.
    let ver0 = backend.seed_single_item_for_test(&[
        ("public.utf8-plain-text", b"user notes"),
        ("public.rtf", b"{\\rtf1 rich}"),
        ("public.png", &[0x89, 0x50, 0x4E, 0x47]),
    ]);
    let snap = backend
        .backup_all_formats(1024 * 1024)
        .expect("backup multi-format");
    assert_eq!(snap.version, ver0);
    assert!(snap.items.len() >= 3);

    let tx = backend
        .write_transaction_if_version(snap.version, "line 1\n\nline 2", "seamora.voice.tx.test01")
        .expect("write guarded transaction");
    assert!(backend.verify_transaction(&tx).expect("verify tx"));

    let live_items = backend.debug_dump_items();
    let utis: Vec<&str> = live_items.iter().map(|(_, u, _)| u.as_str()).collect();
    assert!(utis.contains(&"public.utf8-plain-text"));
    assert!(utis.contains(&"org.nspasteboard.TransientType"));
    assert!(utis.contains(&"org.nspasteboard.AutoGeneratedType"));
    assert!(utis.contains(&"org.nspasteboard.ConcealedType"));
    assert!(utis.contains(&TRANSACTION_MARKER_FORMAT_MACOS));

    // Restore succeeds when both changeCount and tx_marker match.
    assert_eq!(
        backend.restore_if_transaction(&tx, &snap),
        ClipboardRestoreStatus::Restored
    );
    let restored = backend.debug_dump_items();
    assert!(
        restored
            .iter()
            .any(|(_, u, b)| u == "public.utf8-plain-text" && b == b"user notes")
    );
    assert!(
        restored
            .iter()
            .any(|(_, u, b)| u == "public.rtf" && b == b"{\\rtf1 rich}")
    );
    assert!(
        restored
            .iter()
            .any(|(_, u, b)| u == "public.png" && b == &[0x89, 0x50, 0x4E, 0x47])
    );

    // 2. External copy during settle window -> RestoreSkipped, 0 clobber.
    let snap2 = backend.backup_all_formats(1024 * 1024).unwrap();
    let tx2 = backend
        .write_transaction_if_version(snap2.version, "voice text", "seamora.voice.tx.test02")
        .unwrap();
    let _ = backend.seed_single_item_for_test(&[("public.utf8-plain-text", b"fresh user copy")]);
    assert!(!backend.verify_transaction(&tx2).unwrap());
    assert_eq!(
        backend.restore_if_transaction(&tx2, &snap2),
        ClipboardRestoreStatus::RestoreSkipped
    );
    let after_skip = backend.debug_dump_items();
    assert_eq!(after_skip[0].2, b"fresh user copy");

    // 3. Concealed / 1Password clipboard is rejected immediately with ConcealedFormat.
    let _ = backend.seed_single_item_for_test(&[
        ("public.utf8-plain-text", b"secret"),
        ("org.nspasteboard.ConcealedType", b""),
    ]);
    assert_eq!(
        backend.backup_all_formats(1024 * 1024),
        Err(ClipboardBackupError::ConcealedFormat)
    );
}

#[test]
fn mf03_mf04_macos_clipboard_nil_guard_real_tiff_preservation_rollback_promise_rejection_and_runner()
 {
    use std::ffi::c_void;
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc;

    use objc2_foundation::NSString;
    use seamora_host_policy::clipboard::{
        ClipboardBackend, ClipboardBackupError, ClipboardRestoreStatus, ClipboardWriteError,
    };
    use seamora_input_os::macos::clipboard::{
        MacFlavorDisposition, classify_mac_flavor_flags, is_pasteboard_access_always_denied,
        validate_pasteboard_items_presence,
    };

    type PasteboardRef = *mut c_void;
    type PasteboardItemID = *mut c_void;
    type OSStatus = i32;
    type PasteboardPromiseKeeperProcPtr = unsafe extern "C" fn(
        PasteboardRef,
        PasteboardItemID,
        *const c_void,
        *mut c_void,
    ) -> OSStatus;

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn PasteboardCreate(in_name: *const c_void, out_pb: *mut PasteboardRef) -> OSStatus;
        fn PasteboardClear(in_pb: PasteboardRef) -> OSStatus;
        fn PasteboardSetPromiseKeeper(
            in_pb: PasteboardRef,
            keeper: PasteboardPromiseKeeperProcPtr,
            ctx: *mut c_void,
        ) -> OSStatus;
        fn PasteboardPutItemFlavor(
            in_pb: PasteboardRef,
            in_item: PasteboardItemID,
            in_flavor_type: *const c_void,
            in_data: *const c_void,
            in_flags: u32,
        ) -> OSStatus;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(cf: *const c_void);
    }

    unsafe extern "C" fn counting_promise_keeper(
        _pb: PasteboardRef,
        _item: PasteboardItemID,
        _flavor: *const c_void,
        ctx: *mut c_void,
    ) -> OSStatus {
        if !ctx.is_null() {
            // SAFETY: `ctx` points to a live `AtomicUsize` for the duration of the test.
            let counter = unsafe { &*(ctx as *const AtomicUsize) };
            counter.fetch_add(1, Ordering::AcqRel);
        }
        -1
    }

    // 1. MF-03: `accessBehavior` dynamic selector guard & `pasteboardItems == nil` vs empty array.
    let mut backend = MacClipboardBackend::new_unique();
    let raw_pb = backend.raw_pasteboard();
    assert!(!MacClipboardBackend::with_pasteboard_api_lock_for_test(
        || is_pasteboard_access_always_denied(&raw_pb)
    ));
    assert_eq!(
        validate_pasteboard_items_presence::<Vec<u8>>(None),
        Err(ClipboardBackupError::ReadFailed)
    );
    let _ = backend.seed_single_item_for_test(&[]);
    let empty_snap = backend
        .backup_all_formats(1024 * 1024)
        .expect("cleared pasteboard has empty NSArray, not nil");
    assert!(empty_snap.items.is_empty());

    // 2. MF-04: Genuine `public.tiff` + `public.png` placed together MUST BOTH be backed up and
    //    restored byte-for-byte (never dropping real sender TIFF!).
    let tiff_bytes = b"II*\x00real-sender-tiff-payload";
    let png_bytes = b"\x89PNG\r\n\x1a\nreal-sender-png-payload";
    let _ = backend.seed_single_item_for_test(&[
        ("public.tiff", tiff_bytes),
        ("public.png", png_bytes),
        ("public.utf8-plain-text", b"dual image caption"),
    ]);
    let dual_snap = backend
        .backup_all_formats(1024 * 1024)
        .expect("backup real TIFF + PNG");
    assert!(
        dual_snap
            .items
            .iter()
            .any(|i| i.format_id == "public.tiff" && i.bytes == tiff_bytes),
        "real sender TIFF must never be dropped when PNG is also present"
    );
    assert!(
        dual_snap
            .items
            .iter()
            .any(|i| i.format_id == "public.png" && i.bytes == png_bytes)
    );

    // 3. MF-04: Atomic rollback when `writeObjects` fails AFTER `prepareForNewContentsWithOptions`.
    backend.arm_fail_next_write_after_clear_for_test();
    let rollback_err = backend
        .write_transaction_with_rollback(
            dual_snap.version,
            "voice transcript that fails to write",
            "seamora.voice.tx.rollback01",
            &dual_snap,
        )
        .expect_err("simulated post-clear writeObjects failure must error");
    assert_eq!(rollback_err, ClipboardWriteError::WriteFailedRolledBack);

    let after_rollback = backend.debug_dump_items();
    assert!(
        after_rollback
            .iter()
            .any(|(_, u, b)| u == "public.tiff" && b == tiff_bytes)
    );
    assert!(
        after_rollback
            .iter()
            .any(|(_, u, b)| u == "public.png" && b == png_bytes)
    );
    assert!(
        after_rollback
            .iter()
            .any(|(_, u, b)| u == "public.utf8-plain-text" && b == b"dual image caption")
    );

    // 4. MF-04: Dedicated owner-thread executor (`with_runner`) runs all pasteboard operations on
    //    the designated AppKit owner thread even when invoked from a worker thread.
    let (job_tx, job_rx) = mpsc::channel::<Box<dyn FnOnce() + Send>>();
    let owner_tid = Arc::new(AtomicUsize::new(0));
    let owner_tid_bg = Arc::clone(&owner_tid);
    let owner_thread = std::thread::spawn(move || {
        let tid = std::thread::current().id();
        owner_tid_bg.store(
            format!("{tid:?}").bytes().fold(0usize, |a, b| {
                a.wrapping_mul(31).wrapping_add(usize::from(b))
            }),
            Ordering::Release,
        );
        while let Ok(job) = job_rx.recv() {
            job();
        }
    });

    let executed_on_owner = Arc::new(AtomicUsize::new(0));
    let exec_count_cb = Arc::clone(&executed_on_owner);
    let runner_backend = MacClipboardBackend::new_unique().with_runner(Arc::new(move |job| {
        exec_count_cb.fetch_add(1, Ordering::AcqRel);
        job_tx.send(job).expect("owner thread running");
    }));

    let worker_res = std::thread::spawn(move || {
        let mut b = runner_backend;
        let _ = b.seed_single_item_for_test(&[("public.utf8-plain-text", b"runner-seed")]);
        let s = b.backup_all_formats(1024 * 1024).unwrap();
        let tx = b
            .write_transaction_with_rollback(
                s.version,
                "dispatched\ntext",
                "seamora.voice.tx.runner",
                &s,
            )
            .unwrap();
        assert!(b.verify_transaction(&tx).unwrap());
        assert_eq!(
            b.restore_if_transaction(&tx, &s),
            ClipboardRestoreStatus::Restored
        );
        b.debug_dump_items()
    })
    .join()
    .expect("worker using owner-thread runner must succeed without deadlock");
    assert!(
        worker_res
            .iter()
            .any(|(_, u, b)| u == "public.utf8-plain-text" && b == b"runner-seed")
    );
    assert!(executed_on_owner.load(Ordering::Acquire) >= 5);
    drop(owner_thread);

    // 5. MF-04: Unfulfilled lazy promise (`kPasteboardFlavorPromised`, NULL data in PasteboardPutItemFlavor)
    //    queried from a background thread MUST return `Err(ClipboardBackupError::UnpreservableFormat)`
    //    with ZERO invocations of the promise keeper (`0` synchronous background promise fulfillments!).
    assert_eq!(
        classify_mac_flavor_flags(1 << 8),
        MacFlavorDisposition::SkipSystemTranslated
    );
    assert_eq!(
        classify_mac_flavor_flags(1 << 9),
        MacFlavorDisposition::RejectUnpreservable
    );

    let promised_backend = MacClipboardBackend::new_unique();
    let pb_name = promised_backend.raw_pasteboard().name();
    let pb_name_ptr: *const NSString = &*pb_name;
    let keeper_calls = AtomicUsize::new(0);
    let sender_cf_pb = MacClipboardBackend::with_pasteboard_api_lock_for_test(|| {
        let mut cf_pb: PasteboardRef = std::ptr::null_mut();
        assert_eq!(
            unsafe { PasteboardCreate(pb_name_ptr.cast(), &mut cf_pb) },
            0
        );
        assert!(!cf_pb.is_null());
        unsafe {
            assert_eq!(PasteboardClear(cf_pb), 0);
            assert_eq!(
                PasteboardSetPromiseKeeper(
                    cf_pb,
                    counting_promise_keeper,
                    (&keeper_calls as *const AtomicUsize).cast_mut().cast(),
                ),
                0
            );
            let custom_uti = NSString::from_str("app.seamora.test.lazy-promise");
            let custom_uti_ptr: *const NSString = &*custom_uti;
            // Passing NULL `inData` registers an unfulfilled promised flavor (`kPasteboardFlavorPromised`).
            assert_eq!(
                PasteboardPutItemFlavor(
                    cf_pb,
                    1usize as PasteboardItemID,
                    custom_uti_ptr.cast(),
                    std::ptr::null(),
                    0,
                ),
                0
            );
        }
        cf_pb as usize
    });

    let bg_backup = std::thread::spawn(move || promised_backend.backup_all_formats(1024 * 1024))
        .join()
        .expect("background backup of promised pasteboard must not panic");
    assert_eq!(bg_backup, Err(ClipboardBackupError::UnpreservableFormat));
    assert_eq!(
        keeper_calls.load(Ordering::Acquire),
        0,
        "lazy promise keeper must NEVER be triggered synchronously from background backup"
    );

    // Clear before CFRelease so HIServices does not try to resolve the unkept test promise on drop.
    MacClipboardBackend::with_pasteboard_api_lock_for_test(|| unsafe {
        let cf_pb = sender_cf_pb as PasteboardRef;
        let _ = PasteboardClear(cf_pb);
        CFRelease(cf_pb.cast_const());
    });
}

#[test]
fn mf04a_mf04b_macos_clipboard_pending_vs_running_timeouts_and_external_copy_mid_write_protection()
{
    use std::sync::{Barrier, Condvar, Mutex, mpsc};
    use std::time::Duration;

    use objc2_foundation::{NSData, NSString};
    use seamora_host_policy::clipboard::{
        ClipboardBackend, ClipboardRestoreStatus, ClipboardWriteError,
    };
    use seamora_input_os::macos::clipboard::{
        K_PASTEBOARD_MODIFIED, is_pasteboard_transaction_owned,
    };

    // Subprocess helper mode: take ownership of the named pasteboard from a separate OS process
    // so the parent process loses ownership and its transaction marker is replaced!
    if let Ok(helper_pb_name) = std::env::var("SEAMORA_TEST_CHILD_PB_NAME") {
        let ns_name = NSString::from_str(&helper_pb_name);
        let mut child_backend = MacClipboardBackend::from_existing_name_for_test(&ns_name);
        let _ = child_backend
            .seed_single_item_for_test(&[("public.utf8-plain-text", b"child-process-owned")]);
        return;
    }

    // 1. MF-04B pure transaction-ownership guard:
    //    `expected > 0 && current == expected && MODIFIED == 0 && live_tx == expected_tx`.
    assert!(is_pasteboard_transaction_owned(
        7,
        7,
        0,
        Some(b"seamora.voice.tx.abc"),
        Some(b"seamora.voice.tx.abc"),
    ));
    // Negative cases: matching `changeCount` and `MODIFIED == 0`, but missing or mismatched
    // transaction nonce -> MUST reject (`false`)!
    assert!(!is_pasteboard_transaction_owned(
        7,
        7,
        0,
        Some(b"seamora.voice.tx.abc"),
        None,
    ));
    assert!(!is_pasteboard_transaction_owned(
        7,
        7,
        0,
        Some(b"seamora.voice.tx.abc"),
        Some(b"seamora.voice.tx.other"),
    ));
    assert!(!is_pasteboard_transaction_owned(
        7,
        7,
        K_PASTEBOARD_MODIFIED,
        Some(b"seamora.voice.tx.abc"),
        Some(b"seamora.voice.tx.abc"),
    ));
    assert!(!is_pasteboard_transaction_owned(
        7,
        8,
        0,
        Some(b"seamora.voice.tx.abc"),
        Some(b"seamora.voice.tx.abc"),
    ));
    assert!(!is_pasteboard_transaction_owned(0, 0, 0, None, None));

    // 2. OS-level `NSPasteboardContentsOptions::CurrentHostOnly` + live ownership negative tests:
    //    - Verify `prepareForNewContentsWithOptions(CurrentHostOnly)` is invoked on every write,
    //      privacy + tx UTIs precede `public.utf8-plain-text`, and `K_PASTEBOARD_MODIFIED == 0`.
    //    - Verify a non-owner `MacClipboardBackend` connected to the exact same pasteboard at the
    //      exact same `changeCount` is rejected (`RestoreSkipped`)!
    //    - Verify a separate OS child process taking over the pasteboard is rejected
    //      (`RestoreSkipped`) without clearing!
    let mut owner_backend = MacClipboardBackend::new_unique();
    let ns_pb_name = owner_backend.raw_pasteboard().name();
    let pb_name_str = ns_pb_name.to_string();
    let non_owner_same_pb = MacClipboardBackend::from_existing_name_for_test(&ns_pb_name);
    assert_eq!(owner_backend.debug_current_host_only_prepare_count(), 0);

    let _ = owner_backend.seed_single_item_for_test(&[("public.utf8-plain-text", b"user-seed")]);
    let seed_snap = owner_backend
        .backup_all_formats(1024 * 1024)
        .expect("backup user-seed");
    let tx_owned = owner_backend
        .write_transaction_with_rollback(
            seed_snap.version,
            "owned-voice-tx",
            "seamora.voice.tx.ownercheck",
            &seed_snap,
        )
        .expect("write owned tx");
    assert_eq!(
        owner_backend.debug_current_host_only_prepare_count(),
        1,
        "OS-level NSPasteboardContentsOptions::CurrentHostOnly must be invoked on write"
    );
    let owner_flags = owner_backend.debug_synchronize_flags();
    assert_eq!(owner_flags & K_PASTEBOARD_MODIFIED, 0);

    // Non-owner client at the EXACT SAME `changeCount` (`tx_owned.version`) MUST be rejected!
    let mut non_owner_same_pb = non_owner_same_pb;
    assert_eq!(
        non_owner_same_pb.current_version().unwrap(),
        tx_owned.version
    );
    assert_eq!(
        non_owner_same_pb.restore_if_version(tx_owned.version, &seed_snap),
        ClipboardRestoreStatus::RestoreSkipped,
        "non-owner client at matching changeCount must be rejected without clobbering owner tx"
    );
    assert!(
        owner_backend.verify_transaction(&tx_owned).unwrap(),
        "owner transaction must remain untouched after non-owner RestoreSkipped"
    );

    // Genuine owner restores cleanly once.
    assert_eq!(
        owner_backend.restore_if_transaction(&tx_owned, &seed_snap),
        ClipboardRestoreStatus::Restored
    );

    // Spawn a real separate OS process that takes ownership of `pb_name_str`.
    let child_status = std::process::Command::new(std::env::current_exe().unwrap())
        .env("SEAMORA_TEST_CHILD_PB_NAME", &pb_name_str)
        .arg("--exact")
        .arg("mf04a_mf04b_macos_clipboard_pending_vs_running_timeouts_and_external_copy_mid_write_protection")
        .arg("--nocapture")
        .status()
        .expect("spawn child pasteboard owner helper");
    assert!(child_status.success());

    // Synchronize twice so `MODIFIED == 0` while `current_version == child_ver`; without matching
    // transaction ownership, `restore_if_version(child_ver, ...)` MUST return `RestoreSkipped`!
    let _ = owner_backend.debug_synchronize_flags();
    let second_after_child = owner_backend.debug_synchronize_flags();
    assert_eq!(second_after_child & K_PASTEBOARD_MODIFIED, 0);
    let child_ver = owner_backend.current_version().unwrap();

    assert_eq!(
        owner_backend.restore_if_version(child_ver, &seed_snap),
        ClipboardRestoreStatus::RestoreSkipped,
        "child-process pasteboard at matching changeCount MUST reject destructive restore"
    );
    let child_items = owner_backend.debug_dump_items();
    assert!(
        child_items
            .iter()
            .any(|(_, u, b)| u == "public.utf8-plain-text" && b == b"child-process-owned"),
        "child process clipboard content must remain 100% intact"
    );

    // 3. MF-04B live regression: external copy racing BETWEEN `PasteboardClear` and write failure
    //    MUST skip rollback and preserve the external copy 100%!
    let mut backend = MacClipboardBackend::new_unique();
    let _ = backend.seed_single_item_for_test(&[("public.utf8-plain-text", b"before-voice")]);
    let snap = backend
        .backup_all_formats(1024 * 1024)
        .expect("backup before-voice");

    backend.arm_after_prepare_hook_for_test(|pb| {
        let _ = pb.clearContents();
        let uti = NSString::from_str("public.utf8-plain-text");
        let data = NSData::with_bytes(b"external-user-copy-mid-write");
        assert!(pb.setData_forType(Some(&data), &uti));
    });
    backend.arm_fail_next_write_after_clear_for_test();

    let mid_err = backend
        .write_transaction_with_rollback(
            snap.version,
            "voice-transcript-must-not-clobber",
            "seamora.voice.tx.mf04b",
            &snap,
        )
        .expect_err("lost ownership mid-write must abort without rolling back over external copy");
    assert_eq!(mid_err, ClipboardWriteError::VersionChanged);

    let preserved = backend.debug_dump_items();
    assert!(
        preserved
            .iter()
            .any(|(_, u, b)| u == "public.utf8-plain-text" && b == b"external-user-copy-mid-write"),
        "external user copy racing between clear and write failure must stay 100% intact"
    );

    // 4. MF-04A Branch A — Timeout while `Pending` (cancelled cleanly, 0 executions):
    let (runner_tx, runner_rx) = mpsc::channel::<Box<dyn FnOnce() + Send>>();
    let runner_worker = std::thread::spawn(move || {
        while let Ok(job) = runner_rx.recv() {
            job();
        }
    });
    let runner: seamora_input_os::macos::clipboard::PasteboardJobRunner = Arc::new(move |job| {
        let _ = runner_tx.send(job);
    });

    let mut timed_backend = MacClipboardBackend::new_unique()
        .with_runner(Arc::clone(&runner))
        .with_dispatch_timeouts_for_test(Duration::from_millis(25), Duration::from_millis(120));

    let _ = timed_backend
        .seed_single_item_for_test(&[("public.utf8-plain-text", b"untouched-on-pending-timeout")]);
    let base_snap = timed_backend
        .backup_all_formats(1024 * 1024)
        .expect("backup before pending timeout");

    let hold_gate = Arc::new((Mutex::new(false), Condvar::new()));
    let hold_gate_bg = Arc::clone(&hold_gate);
    let entered_blocker = Arc::new(Barrier::new(2));
    let entered_blocker_bg = Arc::clone(&entered_blocker);
    runner(Box::new(move || {
        entered_blocker_bg.wait();
        let (lock, cv) = &*hold_gate_bg;
        let mut go = lock.lock().unwrap();
        while !*go {
            go = cv.wait(go).unwrap();
        }
    }));
    entered_blocker.wait();

    let pending_err = timed_backend
        .write_transaction_with_rollback(
            base_snap.version,
            "orphan-if-pending-ran",
            "seamora.voice.tx.pending-timeout",
            &base_snap,
        )
        .expect_err("pending timeout must fail cleanly");
    assert_eq!(pending_err, ClipboardWriteError::WriteFailed);

    {
        let (lock, cv) = &*hold_gate;
        *lock.lock().unwrap() = true;
        cv.notify_all();
    }
    let after_pending = timed_backend
        .backup_all_formats(1024 * 1024)
        .expect("backup after pending timeout drain");
    assert_eq!(after_pending.version, base_snap.version);
    assert_eq!(after_pending.items, base_snap.items);

    // 5. MF-04A Branch B — Timeout while `Running` within grace -> atomic `CancelRequested` blocks
    //    commit and triggers conditional rollback (`WriteFailedRolledBack`):
    timed_backend.arm_after_write_hook_for_test(|_pb| {
        std::thread::sleep(Duration::from_millis(45));
    });
    let running_err = timed_backend
        .write_transaction_with_rollback(
            base_snap.version,
            "orphan-if-running-not-rolled-back",
            "seamora.voice.tx.running-timeout",
            &base_snap,
        )
        .expect_err("running timeout must trigger conditional rollback");
    assert_eq!(running_err, ClipboardWriteError::WriteFailedRolledBack);

    let after_running = timed_backend
        .backup_all_formats(1024 * 1024)
        .expect("backup after running timeout rollback");
    assert_eq!(after_running.items, base_snap.items);

    // 6. MF-04A Branch C — Commit-vs-`CancelRequested` atomic boundary AND executor exceeding grace:
    //    - First, fast commit with `grace == 0` commits atomically under one lock (`Ok(tx)`), never
    //      timing out after commit; restore back to `base_snap`.
    let mut zero_grace_backend = MacClipboardBackend::new_unique()
        .with_runner(Arc::clone(&runner))
        .with_dispatch_timeouts_for_test(Duration::from_millis(40), Duration::ZERO);
    let _ = zero_grace_backend
        .seed_single_item_for_test(&[("public.utf8-plain-text", b"grace-boundary-seed")]);
    let zg_snap = zero_grace_backend
        .backup_all_formats(1024 * 1024)
        .expect("backup zg_snap");
    let zg_tx = zero_grace_backend
        .write_transaction_with_rollback(
            zg_snap.version,
            "fast-atomic-commit",
            "seamora.voice.tx.fast-commit",
            &zg_snap,
        )
        .expect("atomic commit under single lock must succeed with zero grace");
    assert_eq!(
        zero_grace_backend.restore_if_transaction(&zg_tx, &zg_snap),
        ClipboardRestoreStatus::Restored
    );
    let zg_restored = zero_grace_backend
        .backup_all_formats(1024 * 1024)
        .expect("backup zg_restored");

    //    - Next, executor exceeds BOTH `dispatch_timeout` (15 ms) AND `cancel_grace_timeout` (10 ms)
    //      by sleeping 60 ms inside `after_write_hook`: caller returns `WriteFailedRollbackFailed`
    //      after ~25 ms, AND when the executor finishes at 60 ms, `try_commit_if_running` observes
    //      `CancelRequested` under the single lock and STILL rolls back the orphaned transcript!
    let mut over_grace_backend = zero_grace_backend
        .with_dispatch_timeouts_for_test(Duration::from_millis(15), Duration::from_millis(10));
    let done_notify = Arc::new((Mutex::new(false), Condvar::new()));
    let done_notify_bg = Arc::clone(&done_notify);
    over_grace_backend.arm_after_write_hook_for_test(move |_pb| {
        std::thread::sleep(Duration::from_millis(60));
        let (lock, cv) = &*done_notify_bg;
        *lock.lock().unwrap() = true;
        cv.notify_all();
    });
    let over_grace_err = over_grace_backend
        .write_transaction_with_rollback(
            zg_restored.version,
            "must-still-rollback-after-grace-expiry",
            "seamora.voice.tx.over-grace",
            &zg_restored,
        )
        .expect_err("exceeding grace period must return WriteFailedRollbackFailed");
    assert_eq!(
        over_grace_err,
        ClipboardWriteError::WriteFailedRollbackFailed
    );

    // Wait for the late executor hook to finish, then confirm the executor rolled back cleanly so
    // zero orphaned transcript was left behind!
    {
        let (lock, cv) = &*done_notify;
        let mut done = lock.lock().unwrap();
        while !*done {
            done = cv.wait(done).unwrap();
        }
    }
    let after_over_grace = over_grace_backend
        .backup_all_formats(1024 * 1024)
        .expect("backup after late executor self-rollback");
    assert_eq!(after_over_grace.items, zg_restored.items);

    drop(over_grace_backend);
    drop(timed_backend);
    drop(runner);
    runner_worker.join().expect("runner thread exits cleanly");
}

#[test]
fn system_probe_samples_without_panicking() {
    fn assert_send<T: Send>() {}
    assert_send::<SystemStateProbe>();

    let mut probe = SystemStateProbe::new();
    let first = probe.sample();
    let second = probe.sample();
    // Immediate consecutive samples with no system sleep cannot cross the 1 s threshold.
    assert!(!first.slept);
    assert!(!second.slept);
}

#[test]
fn target_provider_invariants_and_pending_epoch() {
    fn assert_send<T: Send>() {}
    assert_send::<MacTargetProvider>();

    let ime = Arc::new(InputSourceProbe::new());
    let pending = Arc::new(AtomicU64::new(3));
    let provider = MacTargetProvider::new(Arc::new(DefaultAppPolicy), ime, Arc::clone(&pending));

    let snap = provider.capture_snapshot(10);
    assert_eq!(snap.user_activity_epoch, 13);
    assert_eq!(snap.security.uipi, IntegrityStatus::Allowed);
    assert!(snap.security.secure_event_input.is_some());
    // Unrefreshed InputSourceProbe must fail closed.
    assert_eq!(snap.security.keyboard_layout, KeyboardLayoutKind::Unknown);
    assert_eq!(snap.security.macos_latin_input_source, None);
    assert_eq!(snap.security.ime_composition, ImeCompositionState::Unknown);

    pending.fetch_add(2, Ordering::Release);
    let snap2 = provider.capture_snapshot(10);
    assert_eq!(snap2.user_activity_epoch, 15);

    if !is_accessibility_trusted() {
        assert!(!snap.security.accessibility_granted);
        assert!(snap.process.is_none());
        assert!(snap.window.is_none());
        assert!(snap.focus.is_none());
        assert!(!snap.continuity.is_verifiable());
    } else {
        assert!(snap.security.accessibility_granted);
        if let Some(ref w) = snap.window {
            assert!(w.tab_or_document_token.is_none());
        }
        if snap.continuity.is_verifiable() {
            assert!(
                snap.process
                    .as_ref()
                    .and_then(|p| p.start_time_ticks)
                    .is_some()
            );
            assert!(snap.window.is_some());
            assert!(snap.focus.as_ref().and_then(|f| f.element_token).is_some());
        }
    }

    let mods = provider.active_modifiers();
    assert!(!mods.alt_gr);
}

struct NoOpPort;

impl VoiceHookPort for NoOpPort {
    fn on_key(&self, _event: RawKeyEvent) -> HookCallbackDecision {
        HookCallbackDecision::PassThrough
    }
    fn on_pointer(&self) {}
    fn on_hook_health(&self, _healthy: bool) {}
}

#[test]
fn capture_hook_denies_start_without_accessibility() {
    if !is_accessibility_trusted() {
        let err = MacCaptureHook::start(Arc::new(NoOpPort)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    }
}

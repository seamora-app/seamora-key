use seamora_core::settings::Options;
use seamora_core::viet::Edit;
use seamora_platform::hook::processor::{
    HookAction, HookProcessor, KeyInput, LogicalKey, PunctKey, TrailingAction,
};

#[allow(clippy::too_many_arguments)]
fn key(
    k: LogicalKey,
    raw: u32,
    pressed: bool,
    shift: bool,
    caps: bool,
    ctrl: bool,
    alt: bool,
    meta: bool,
) -> KeyInput {
    KeyInput {
        key: k,
        raw_code: raw,
        pressed,
        shift_down: shift,
        caps_lock_on: caps,
        ctrl_down: ctrl,
        alt_down: alt,
        meta_down: meta,
    }
}

#[test]
fn both_shift_chord_toggles_only_on_release() {
    let mut p = HookProcessor::new();
    let opts = Options::defaults();

    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::LShift,
                1,
                true,
                true,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::PassThrough
    );
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::RShift,
                2,
                true,
                true,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::PassThrough
    );
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::RShift,
                2,
                false,
                true,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::ToggleMode
    );
    // Releasing the remaining Shift does not toggle a second time.
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::LShift,
                1,
                false,
                false,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::PassThrough
    );
}

#[test]
fn ctrl_shift_t_does_not_toggle_mode() {
    let mut p = HookProcessor::new();
    let opts = Options::defaults();

    assert_eq!(
        p.handle_key(
            key(LogicalKey::LCtrl, 1, true, false, false, true, false, false),
            &opts,
            1,
            true
        ),
        HookAction::PassThrough
    );
    assert_eq!(
        p.handle_key(
            key(LogicalKey::LShift, 2, true, true, false, true, false, false),
            &opts,
            1,
            true
        ),
        HookAction::PassThrough
    );
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::Letter(b'T'),
                20,
                true,
                true,
                false,
                true,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::PassThrough
    );
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::Letter(b'T'),
                20,
                false,
                true,
                false,
                true,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::PassThrough
    );
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::LShift,
                2,
                false,
                false,
                false,
                true,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::PassThrough
    );
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::LCtrl,
                1,
                false,
                false,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::PassThrough
    );
}

#[test]
fn mouse_click_invalidates_chord_and_resets_word() {
    let mut p = HookProcessor::new();
    let opts = Options::defaults();

    p.handle_key(
        key(
            LogicalKey::Letter(b'A'),
            10,
            true,
            false,
            false,
            false,
            false,
            false,
        ),
        &opts,
        1,
        true,
    );
    assert_eq!(p.engine().word(), "a");

    p.handle_key(
        key(LogicalKey::LCtrl, 1, true, false, false, true, false, false),
        &opts,
        1,
        true,
    );
    p.handle_key(
        key(LogicalKey::LShift, 2, true, true, false, true, false, false),
        &opts,
        1,
        true,
    );
    p.on_mouse_event();
    assert_eq!(p.engine().word(), "");

    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::LShift,
                2,
                false,
                false,
                false,
                true,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::PassThrough
    );
}

#[test]
fn typing_injection_and_consumed_release_swallowing() {
    let mut p = HookProcessor::new();
    let opts = Options::defaults();

    // Type 'a' -> PassThrough
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::Letter(b'A'),
                10,
                true,
                false,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::PassThrough
    );
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::Letter(b'A'),
                10,
                false,
                false,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::PassThrough
    );

    // Type 's' -> Inject delete=1 insert="á", and release of 's' must be Swallowed!
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::Letter(b'S'),
                11,
                true,
                false,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::Inject {
            edit: Edit::new(1, "á"),
            trailing: TrailingAction::None,
        }
    );
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::Letter(b'S'),
                11,
                false,
                false,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::Swallow
    );
}

#[test]
fn deferred_english_shift_space_restores_word() {
    let mut p = HookProcessor::new();
    let mut opts = Options::defaults();
    opts.deferred_english = true;

    for (code, ch) in [(1, b'E'), (2, b'X'), (3, b'E')] {
        p.handle_key(
            key(
                LogicalKey::Letter(ch),
                code,
                true,
                true,
                false,
                false,
                false,
                false,
            ),
            &opts,
            1,
            true,
        );
        p.handle_key(
            key(
                LogicalKey::Letter(ch),
                code,
                false,
                true,
                false,
                false,
                false,
                false,
            ),
            &opts,
            1,
            true,
        );
    }
    assert_eq!(p.engine().word(), "Ễ");

    // Shift + Space commits deferred English restoration ("Ễ" -> "EXE ")
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::Space,
                49,
                true,
                true,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::Inject {
            edit: Edit::new(1, "EXE"),
            trailing: TrailingAction::Char(' '),
        }
    );
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::Space,
                49,
                false,
                true,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::Swallow
    );
}

#[test]
fn grave_accent_laf_with_key_rollover_produces_la_grave() {
    let mut p = HookProcessor::new();
    let opts = Options::defaults(); // SimpleTelex

    // l down, l up
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::Letter(b'L'),
                0x25,
                true,
                false,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::PassThrough
    );
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::Letter(b'L'),
                0x25,
                false,
                false,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::PassThrough
    );

    // a down (still held!)
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::Letter(b'A'),
                0x00,
                true,
                false,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::PassThrough
    );

    // f down while 'a' is still held -> delete 'a', insert 'à'
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::Letter(b'F'),
                0x03,
                true,
                false,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::Inject {
            edit: Edit::new(1, "à"),
            trailing: TrailingAction::None,
        }
    );
    assert_eq!(p.engine().word(), "là");

    // a up -> PassThrough (not consumed); f up -> Swallow (consumed)
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::Letter(b'A'),
                0x00,
                false,
                false,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::PassThrough
    );
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::Letter(b'F'),
                0x03,
                false,
                false,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::Swallow
    );
}

#[test]
fn punctuation_and_enter_commit_deferred_english_and_brackets_uppercase() {
    let mut p = HookProcessor::new();
    let mut opts = Options::defaults();
    opts.deferred_english = true;

    for (code, ch) in [(1, b'E'), (2, b'X'), (3, b'E')] {
        p.handle_key(
            key(
                LogicalKey::Letter(ch),
                code,
                true,
                false,
                false,
                false,
                false,
                false,
            ),
            &opts,
            1,
            true,
        );
    }
    assert_eq!(p.engine().word(), "ễ");
    // Period restores deferred English and appends '.'
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::Punctuation(PunctKey::Period),
                0x2F,
                true,
                false,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::Inject {
            edit: Edit::new(1, "exe"),
            trailing: TrailingAction::Char('.'),
        }
    );

    // Enter restores deferred English and emits TrailingAction::HardwareKey(Enter)
    for (code, ch) in [(1, b'E'), (2, b'X'), (3, b'E')] {
        p.handle_key(
            key(
                LogicalKey::Letter(ch),
                code,
                true,
                false,
                false,
                false,
                false,
                false,
            ),
            &opts,
            1,
            true,
        );
    }
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::Enter,
                0x24,
                true,
                false,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::Inject {
            edit: Edit::new(1, "exe"),
            trailing: TrailingAction::HardwareKey(LogicalKey::Enter),
        }
    );

    // Telex '{' -> 'Ơ', CapsLock + '[' -> 'Ơ', repeat '[' -> '['
    opts.method = seamora_core::viet::InputMethod::Telex;
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::LeftBracket,
                0x21,
                true,
                true,
                false,
                false,
                false,
                false
            ),
            &opts,
            2,
            true
        ),
        HookAction::Inject {
            edit: Edit::new(0, "Ơ"),
            trailing: TrailingAction::None,
        }
    );
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::LeftBracket,
                0x21,
                true,
                true,
                false,
                false,
                false,
                false
            ),
            &opts,
            2,
            true
        ),
        HookAction::Inject {
            edit: Edit::new(1, "{"),
            trailing: TrailingAction::None,
        }
    );
    p.reset_word();
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::LeftBracket,
                0x21,
                true,
                false,
                true,
                false,
                false,
                false
            ),
            &opts,
            2,
            true
        ),
        HookAction::Inject {
            edit: Edit::new(0, "Ơ"),
            trailing: TrailingAction::None,
        }
    );
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::LeftBracket,
                0x21,
                true,
                false,
                true,
                false,
                false,
                false
            ),
            &opts,
            2,
            true
        ),
        HookAction::Inject {
            edit: Edit::new(1, "["),
            trailing: TrailingAction::None,
        }
    );
}

#[test]
fn p2_esc_restore_and_auto_capitalize() {
    let mut p = HookProcessor::new();
    let mut opts = Options::defaults();
    assert!(opts.esc_restore, "EscRestore should be enabled by default");
    opts.auto_capitalize = true;

    // Type `laf` -> `là`, then press Esc -> restore `laf` (and swallow Esc KeyUp)
    for (code, ch) in [(1, b'L'), (2, b'A'), (3, b'F')] {
        p.handle_key(
            key(
                LogicalKey::Letter(ch),
                code,
                true,
                false,
                false,
                false,
                false,
                false,
            ),
            &opts,
            1,
            true,
        );
    }
    assert_eq!(p.engine().word(), "là");
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::Escape,
                0x35,
                true,
                false,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::Inject {
            edit: Edit::new(1, "af"),
            trailing: TrailingAction::None,
        }
    );
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::Escape,
                0x35,
                false,
                false,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::Swallow
    );
    // Pressing Esc again on an unmodified literal word passes through so dialogs/Vim still work.
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::Escape,
                0x35,
                true,
                false,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::PassThrough
    );

    // Sentence boundary `. ` triggers auto-capitalization of the next lowercase letter
    p.handle_key(
        key(
            LogicalKey::Punctuation(PunctKey::Period),
            0x2F,
            true,
            false,
            false,
            false,
            false,
            false,
        ),
        &opts,
        1,
        true,
    );
    p.handle_key(
        key(
            LogicalKey::Space,
            0x31,
            true,
            false,
            false,
            false,
            false,
            false,
        ),
        &opts,
        1,
        true,
    );
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::Letter(b'H'),
                0x04,
                true,
                false,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::Inject {
            edit: Edit::new(0, "H"),
            trailing: TrailingAction::None,
        }
    );
    // Next letter is normal lowercase passthrough
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::Letter(b'O'),
                0x1F,
                true,
                false,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::PassThrough
    );
    assert_eq!(p.engine().word(), "Ho");
}

#[test]
fn esc_restore_processor_edge_cases() {
    let press_letter = |p: &mut HookProcessor, opts: &Options, opts_gen: u64, ch: u8| {
        p.handle_key(
            key(
                LogicalKey::Letter(ch),
                ch as u32,
                true,
                false,
                false,
                false,
                false,
                false,
            ),
            opts,
            opts_gen,
            true,
        )
    };

    let mut p = HookProcessor::new();
    let opts = Options::defaults();

    // 1. Esc restores active word to English and subsequent letters pass through as English.
    for ch in *b"COF" {
        press_letter(&mut p, &opts, 1, ch);
    }
    assert_eq!(p.engine().word(), "cò");
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::Escape,
                0x35,
                true,
                false,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::Inject {
            edit: Edit::new(1, "of"),
            trailing: TrailingAction::None,
        }
    );
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::Escape,
                0x35,
                false,
                false,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::Swallow
    );
    for ch in *b"FEE" {
        assert_eq!(press_letter(&mut p, &opts, 1, ch), HookAction::PassThrough);
    }
    assert_eq!(p.engine().word(), "coffee");

    // 2. Backspace mid-word (`laf` -> `là` -> BS -> `l`) then Esc passes through (no phantom `a`).
    p.reset_word();
    for ch in *b"LAF" {
        press_letter(&mut p, &opts, 1, ch);
    }
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::Backspace,
                0x33,
                true,
                false,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::PassThrough
    );
    assert_eq!(p.engine().word(), "l");
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::Escape,
                0x35,
                true,
                false,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::PassThrough
    );

    // 3. RepeatKeyUndo (`verr` -> `ver`) then Esc passes through.
    p.reset_word();
    for ch in *b"VERR" {
        press_letter(&mut p, &opts, 1, ch);
    }
    assert_eq!(p.engine().word(), "ver");
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::Escape,
                0x35,
                true,
                false,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true
        ),
        HookAction::PassThrough
    );

    // 4. Shortcuts enabled: `caf` -> `cà` + Esc -> `caf` + Space does not expand shortcut.
    let mut sc_opts = Options::defaults();
    sc_opts.shortcuts_enabled = true;
    sc_opts.shortcut_map.insert("caf", "Cà phê");
    for ch in *b"CAF" {
        press_letter(&mut p, &sc_opts, 2, ch);
    }
    assert_eq!(p.engine().word(), "cà");
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::Escape,
                0x35,
                true,
                false,
                false,
                false,
                false,
                false
            ),
            &sc_opts,
            2,
            true
        ),
        HookAction::Inject {
            edit: Edit::new(1, "af"),
            trailing: TrailingAction::None,
        }
    );
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::Space,
                0x31,
                true,
                false,
                false,
                false,
                false,
                false
            ),
            &sc_opts,
            2,
            true
        ),
        HookAction::PassThrough
    );

    // 5. Shift+Esc or disabled `esc_restore` passes through and resets word.
    for ch in *b"LAF" {
        press_letter(&mut p, &opts, 3, ch);
    }
    assert_eq!(p.engine().word(), "là");
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::Escape,
                0x35,
                true,
                true,
                false,
                false,
                false,
                false
            ),
            &opts,
            3,
            true
        ),
        HookAction::PassThrough
    );
    assert_eq!(p.engine().word(), "");

    let mut disabled = Options::defaults();
    disabled.esc_restore = false;
    for ch in *b"LAF" {
        press_letter(&mut p, &disabled, 4, ch);
    }
    assert_eq!(p.engine().word(), "là");
    assert_eq!(
        p.handle_key(
            key(
                LogicalKey::Escape,
                0x35,
                true,
                false,
                false,
                false,
                false,
                false
            ),
            &disabled,
            4,
            true
        ),
        HookAction::PassThrough
    );
    assert_eq!(p.engine().word(), "");
}

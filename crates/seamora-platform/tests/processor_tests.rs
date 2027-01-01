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

fn pop_editor_unit(screen: &mut String, grapheme_mode: bool) {
    if grapheme_mode {
        use unicode_segmentation::UnicodeSegmentation;
        if let Some((idx, _)) = screen.grapheme_indices(true).next_back() {
            screen.truncate(idx);
        }
    } else {
        screen.pop();
    }
}

fn simulate_stream_with_nfd(
    opts: &Options,
    opts_gen: u64,
    seq: &[char],
    nfd_mode: seamora_platform::hook::processor::NfdBackspaceMode,
) -> (String, String) {
    use seamora_core::converter::Charset;
    use seamora_platform::hook::processor::NfdBackspaceMode;

    let grapheme_bs =
        opts.encoding == Charset::UnicodeNfd && nfd_mode == NfdBackspaceMode::GraphemeCluster;
    let mut p = HookProcessor::new();
    let mut screen = String::new();
    for &ch in seq {
        let (lk, raw, shift) = match ch {
            ' ' => (LogicalKey::Space, 0x31, false),
            '\'' => (LogicalKey::Punctuation(PunctKey::Quote), 0x27, false),
            '\x08' => (LogicalKey::Backspace, 0x33, false),
            '\x1B' => (LogicalKey::Escape, 0x35, false),
            c if c.is_ascii_alphabetic() => (
                LogicalKey::Letter(c.to_ascii_uppercase() as u8),
                c.to_ascii_uppercase() as u32,
                c.is_ascii_uppercase(),
            ),
            _ => panic!("unsupported test char {ch:?}"),
        };
        let action = p.handle_key_at_with_encoding_and_nfd(
            key(lk, raw, true, shift, false, false, false, false),
            opts,
            opts_gen,
            opts.encoding,
            nfd_mode,
            true,
            0,
            None,
        );
        match action {
            HookAction::PassThrough => match lk {
                LogicalKey::Backspace => {
                    pop_editor_unit(&mut screen, grapheme_bs);
                }
                LogicalKey::Escape => {}
                LogicalKey::Space => screen.push(' '),
                LogicalKey::Letter(_) | LogicalKey::Punctuation(_) => screen.push(ch),
                _ => {}
            },
            HookAction::Swallow | HookAction::ToggleMode => {}
            HookAction::Inject { edit, trailing } => {
                for _ in 0..edit.delete {
                    pop_editor_unit(&mut screen, grapheme_bs);
                }
                screen.push_str(&edit.insert);
                if let TrailingAction::Char(t) = trailing {
                    screen.push(t);
                }
            }
        }
    }
    (screen, p.engine().word().to_string())
}

fn simulate_stream(opts: &Options, opts_gen: u64, seq: &[char]) -> String {
    simulate_stream_with_nfd(
        opts,
        opts_gen,
        seq,
        seamora_platform::hook::processor::NfdBackspaceMode::GraphemeCluster,
    )
    .0
}

#[test]
fn p0_live_encoding_tcvn3_vni_nfd_viqr_with_backspace_esc_and_shortcuts() {
    use seamora_core::converter::{self, Charset};

    // 1. TCVN3 live typing: "tiếng việt" -> "tiÕng viÖt"
    let mut tcvn = Options::defaults();
    tcvn.encoding = Charset::Tcvn3;
    let out_tcvn = simulate_stream(&tcvn, 1, &"tieengs vieetj".chars().collect::<Vec<_>>());
    assert_eq!(
        out_tcvn,
        converter::encode("tiếng việt", Charset::Tcvn3).unwrap()
    );

    // 2. VNI Windows live typing (multi-char vowels): "tiếng việt" -> "tieáng vieät"
    let mut vni = Options::defaults();
    vni.encoding = Charset::VniWindows;
    let out_vni = simulate_stream(&vni, 2, &"tieengs vieetj".chars().collect::<Vec<_>>());
    assert_eq!(
        out_vni,
        converter::encode("tiếng việt", Charset::VniWindows).unwrap()
    );

    // 3. VNI Windows Backspace on 2-char encoded letter `aø` ("là" -> "laø") deletes BOTH chars cleanly
    let out_vni_bs = simulate_stream(&vni, 3, &['l', 'a', 'f', '\x08']);
    assert_eq!(out_vni_bs, "l");

    // 4. VNI Windows Esc restore on "là" ("laø") restores raw "laf" cleanly
    let out_vni_esc = simulate_stream(&vni, 4, &['l', 'a', 'f', '\x1B']);
    assert_eq!(out_vni_esc, "laf");

    // 5. Unicode NFD live typing, tone edits, Esc restore, and Backspace in both grapheme-cluster
    // editors (macOS, Chromium/Firefox/Electron) and scalar-backspace editors (Win32 Edit/RichEdit).
    let mut nfd = Options::defaults();
    nfd.encoding = Charset::UnicodeNfd;
    let out_nfd = simulate_stream(&nfd, 5, &"tieengs".chars().collect::<Vec<_>>());
    assert_eq!(
        out_nfd,
        converter::encode("tiếng", Charset::UnicodeNfd).unwrap()
    );
    let out_nfd_bs = simulate_stream(&nfd, 6, &['t', 'i', 'e', 'e', 's', '\x08']);
    assert_eq!(out_nfd_bs, "ti");
    // Grapheme-editor NFD tone replacement, tone movement, and Esc restore must never eat base letters.
    assert_eq!(
        simulate_stream(&nfd, 8, &['a', 's', 'f']),
        converter::encode("à", Charset::UnicodeNfd).unwrap()
    );
    assert_eq!(
        simulate_stream(&nfd, 9, &['t', 'i', 'e', 'e', 's', 'f']),
        converter::encode("tiề", Charset::UnicodeNfd).unwrap()
    );
    assert_eq!(
        simulate_stream(&nfd, 10, &['h', 'o', 'a', 's', 'n']),
        converter::encode("hoán", Charset::UnicodeNfd).unwrap()
    );
    assert_eq!(simulate_stream(&nfd, 11, &['l', 'a', 'f', '\x1B']), "laf");
    // Scalar-backspace NFD editor parity (Win32 Edit / RichEdit / Word).
    let (scalar_nfd_bs, _) = simulate_stream_with_nfd(
        &nfd,
        12,
        &['t', 'i', 'e', 'e', 's', '\x08'],
        seamora_platform::hook::processor::NfdBackspaceMode::UnicodeScalar,
    );
    assert_eq!(scalar_nfd_bs, "ti");
    let (scalar_nfd_tone, _) = simulate_stream_with_nfd(
        &nfd,
        13,
        &['h', 'o', 'a', 's', 'n'],
        seamora_platform::hook::processor::NfdBackspaceMode::UnicodeScalar,
    );
    assert_eq!(
        scalar_nfd_tone,
        converter::encode("hoán", Charset::UnicodeNfd).unwrap()
    );

    // 6. Shortcuts under TCVN3: "vn " expands directly into TCVN3 "ViÖt Nam "
    let mut sc_tcvn = Options::defaults();
    sc_tcvn.encoding = Charset::Tcvn3;
    sc_tcvn.shortcuts_enabled = true;
    let out_sc = simulate_stream(&sc_tcvn, 7, &['v', 'n', ' ']);
    assert_eq!(
        out_sc,
        format!(
            "{} ",
            converter::encode("Việt Nam", Charset::Tcvn3).unwrap()
        )
    );
}

#[test]
fn p1_caps_lock_press_toggles_once_for_tap_and_hold_and_shift_passes_through() {
    let mut p = HookProcessor::new();
    let mut opts = Options::defaults();
    opts.caps_lock_toggle = true;
    let caps = |pressed: bool, shift: bool| {
        key(
            LogicalKey::CapsLock,
            0x14,
            pressed,
            shift,
            false,
            false,
            false,
            false,
        )
    };

    // 1. Quick tap toggles immediately on press; matching release (after options_gen bumps from
    //    toggling VN/EN) is swallowed so OS Caps Lock never flips.
    assert_eq!(
        p.handle_key_at(caps(true, false), &opts, 1, true, 1_000, None),
        HookAction::ToggleMode
    );
    opts.vietnamese = false;
    assert_eq!(
        p.handle_key_at(caps(false, false), &opts, 2, true, 1_080, None),
        HookAction::Swallow
    );

    // 2. Long hold with OS auto-repeats toggles ONCE on initial press, swallows all auto-repeats
    //    even after options_gen bumps, and swallows release regardless of hold duration.
    assert_eq!(
        p.handle_key_at(caps(true, false), &opts, 2, true, 2_000, None),
        HookAction::ToggleMode
    );
    opts.vietnamese = true;
    for repeat_ms in [2_500, 2_540, 2_580, 2_620] {
        assert_eq!(
            p.handle_key_at(caps(true, false), &opts, 3, true, repeat_ms, None),
            HookAction::Swallow
        );
    }
    assert_eq!(
        p.handle_key_at(caps(false, false), &opts, 3, true, 2_650, None),
        HookAction::Swallow
    );

    // 3. Fast rollover (CapsLock DOWN -> Shift DOWN -> CapsLock UP) still swallows matching release.
    assert_eq!(
        p.handle_key_at(caps(true, false), &opts, 3, true, 3_000, None),
        HookAction::ToggleMode
    );
    opts.vietnamese = false;
    assert_eq!(
        p.handle_key_at(caps(false, true), &opts, 4, true, 3_040, None),
        HookAction::Swallow
    );

    // 4. Shift + CapsLock always passes through untouched (including auto-repeat and release even
    //    if Shift is lifted before Caps Lock is released).
    assert_eq!(
        p.handle_key_at(caps(true, true), &opts, 4, true, 4_000, None),
        HookAction::PassThrough
    );
    assert_eq!(
        p.handle_key_at(caps(true, false), &opts, 4, true, 4_520, None),
        HookAction::PassThrough
    );
    assert_eq!(
        p.handle_key_at(caps(false, false), &opts, 4, true, 4_600, None),
        HookAction::PassThrough
    );

    // 5. Next plain press after Shift+CapsLock release works cleanly again.
    assert_eq!(
        p.handle_key_at(caps(true, false), &opts, 4, true, 5_000, None),
        HookAction::ToggleMode
    );
    assert_eq!(
        p.handle_key_at(caps(false, false), &opts, 5, true, 5_060, None),
        HookAction::Swallow
    );

    // 6. Disabled option passes CapsLock press, auto-repeat, and release straight through even if
    //    toggled on mid-press.
    opts.caps_lock_toggle = false;
    assert_eq!(
        p.handle_key_at(caps(true, false), &opts, 6, true, 6_000, None),
        HookAction::PassThrough
    );
    opts.caps_lock_toggle = true;
    assert_eq!(
        p.handle_key_at(caps(true, false), &opts, 7, true, 6_500, None),
        HookAction::PassThrough
    );
    assert_eq!(
        p.handle_key_at(caps(false, false), &opts, 7, true, 6_550, None),
        HookAction::PassThrough
    );

    // 7. reset_caps_lock_state recovers cleanly if a Caps Lock release was lost (e.g. UAC/rehook).
    assert_eq!(
        p.handle_key_at(caps(true, false), &opts, 7, true, 7_000, None),
        HookAction::ToggleMode
    );
    p.reset_caps_lock_state();
    assert_eq!(
        p.handle_key_at(caps(true, false), &opts, 8, true, 7_200, None),
        HookAction::ToggleMode
    );
    assert_eq!(
        p.handle_key_at(caps(false, false), &opts, 9, true, 7_250, None),
        HookAction::Swallow
    );
}

#[test]
fn p1_shortcuts_in_english_mode_and_esc_restored_capture() {
    use seamora_core::model::DateTimeSnapshot;

    let mut p = HookProcessor::new();
    let mut opts = Options::defaults();
    opts.vietnamese = false;
    opts.shortcuts_enabled = true;
    opts.shortcuts_in_english = true;
    opts.shortcut_map
        .insert("dt", "Date: {date_iso}\\nTime: {HH}:{mm}");
    let dt = DateTimeSnapshot {
        year: 2026,
        month: 12,
        day: 18,
        hour: 14,
        minute: 5,
    };

    // Typing "dt " in English mode expands dynamic multi-line shortcut
    assert_eq!(
        p.handle_key_at(
            key(
                LogicalKey::Letter(b'D'),
                1,
                true,
                false,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true,
            10,
            Some(dt),
        ),
        HookAction::PassThrough
    );
    assert_eq!(
        p.handle_key_at(
            key(
                LogicalKey::Letter(b'T'),
                2,
                true,
                false,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true,
            20,
            Some(dt),
        ),
        HookAction::PassThrough
    );
    assert_eq!(
        p.handle_key_at(
            key(
                LogicalKey::Space,
                3,
                true,
                false,
                false,
                false,
                false,
                false
            ),
            &opts,
            1,
            true,
            30,
            Some(dt),
        ),
        HookAction::Inject {
            edit: Edit::new(2, "Date: 2026-12-18\nTime: 14:05"),
            trailing: TrailingAction::Char(' '),
        }
    );

    // When shortcuts_in_english is false, "vn " does NOT expand in English mode
    opts.shortcuts_in_english = false;
    for (c, code) in [(b'V', 10), (b'N', 11)] {
        p.handle_key_at(
            key(
                LogicalKey::Letter(c),
                code,
                true,
                false,
                false,
                false,
                false,
                false,
            ),
            &opts,
            2,
            true,
            40,
            Some(dt),
        );
    }
    assert_eq!(
        p.handle_key_at(
            key(
                LogicalKey::Space,
                12,
                true,
                false,
                false,
                false,
                false,
                false
            ),
            &opts,
            2,
            true,
            50,
            Some(dt),
        ),
        HookAction::PassThrough
    );

    // Esc restore records restored raw word for Personal Ignore Dictionary quick-add (P1.5)
    opts.vietnamese = true;
    for (c, code) in [(b'L', 20), (b'A', 21), (b'F', 22)] {
        p.handle_key_at(
            key(
                LogicalKey::Letter(c),
                code,
                true,
                false,
                false,
                false,
                false,
                false,
            ),
            &opts,
            3,
            true,
            60,
            None,
        );
    }
    assert_eq!(p.engine().word(), "là");
    assert_eq!(
        p.handle_key_at(
            key(
                LogicalKey::Escape,
                23,
                true,
                false,
                false,
                false,
                false,
                false
            ),
            &opts,
            3,
            true,
            70,
            None,
        ),
        HookAction::Inject {
            edit: Edit::new(1, "af"),
            trailing: TrailingAction::None,
        }
    );
    assert_eq!(p.take_last_esc_restored().as_deref(), Some("laf"));
    assert_eq!(p.take_last_esc_restored(), None);
}

fn mod_key(k: LogicalKey, raw: u32, dn: bool, sh: bool, ct: bool) -> KeyInput {
    key(k, raw, dn, sh, false, ct, false, false)
}

fn tap(p: &mut HookProcessor, opts: &Options, g: u64, k: LogicalKey, raw: u32) -> HookAction {
    p.handle_key(mod_key(k, raw, true, false, false), opts, g, true)
}

fn type_word(p: &mut HookProcessor, opts: &Options, g: u64, word: &[u8]) {
    for &ch in word {
        tap(p, opts, g, LogicalKey::Letter(ch), ch as u32);
    }
}

#[test]
fn voice_marker_never_authorizes_actions_and_resets_word_before_next_real_key() {
    use HookAction::PassThrough;
    use LogicalKey::{CapsLock, Escape, LCtrl, LShift, Letter, RShift};
    use seamora_platform::traits::{
        EventMarkerKind as Mk, INJECTION_MARKER, KEYBOARD_INJECTION_MARKER, VOICE_INJECTION_MARKER,
    };

    assert_eq!(INJECTION_MARKER, KEYBOARD_INJECTION_MARKER);
    assert_ne!(INJECTION_MARKER, VOICE_INJECTION_MARKER);
    assert!(!Mk::Keyboard.can_authorize_action() && !Mk::Voice.can_authorize_action());

    let mut p = HookProcessor::new();
    let mut opts = Options::defaults();
    opts.caps_lock_toggle = true;
    let send = |p: &mut HookProcessor, ev, mk| p.handle_marked_key(ev, mk, &opts, 1, true);
    let plain = |k, raw, dn| mod_key(k, raw, dn, false, false);
    let s = || plain(Letter(b'S'), 3, true);
    type_word(&mut p, &opts, 1, b"VI");
    assert!(send(&mut p, s(), Mk::Keyboard) == PassThrough && p.engine().word() == "vi");
    assert!(send(&mut p, s(), Mk::Voice) == PassThrough && p.engine().word().is_empty());
    assert!(p.is_voice_reset_pending());

    for (a, b, ct) in [(LShift, RShift, false), (LCtrl, LShift, true)] {
        for ev in [
            mod_key(a, 10, true, !ct, ct),
            mod_key(b, 11, true, true, ct),
            mod_key(b, 11, false, !ct, ct),
            mod_key(a, 10, false, false, false),
        ] {
            assert_eq!(send(&mut p, ev, Mk::Voice), PassThrough);
        }
    }
    assert!(!p.is_mod_down(LShift) && !p.is_mod_down(RShift) && !p.is_mod_down(LCtrl));
    for (dn, ms) in [(true, 100), (false, 150), (true, 200), (false, 700)] {
        let ev = plain(CapsLock, 20, dn);
        assert!(p.handle_marked_key_at(ev, Mk::Voice, &opts, 1, true, ms, None) == PassThrough);
    }

    assert!(send(&mut p, s(), Mk::None) == PassThrough && p.engine().word() == "s");
    assert!(!p.is_voice_reset_pending());
    p.reset_word();
    type_word(&mut p, &opts, 1, b"LAF");
    assert_eq!(p.engine().word(), "là");
    assert!(send(&mut p, plain(Escape, 0x35, true), Mk::Voice) == PassThrough);
    assert!(p.engine().word().is_empty() && p.take_last_esc_restored().is_none());
}

#[test]
fn voice_event_invalidates_active_modifier_chord_without_authorizing_toggle() {
    use HookAction::{PassThrough, ToggleMode};
    use LogicalKey::{LShift, RShift};
    use seamora_platform::traits::EventMarkerKind as Mk;

    let mut p = HookProcessor::new();
    let opts = Options::defaults();
    let ok = |p: &mut HookProcessor, ev| p.handle_key(ev, &opts, 1, true) == PassThrough;
    let ls = |dn, sh| mod_key(LShift, 1, dn, sh, false);
    let rs = |dn, sh| mod_key(RShift, 2, dn, sh, false);

    assert!(ok(&mut p, ls(true, true)) && ok(&mut p, rs(true, true)));
    let mid = p.handle_marked_key(rs(false, true), Mk::Voice, &opts, 1, true);
    assert!(mid == PassThrough && p.is_mod_down(RShift));
    assert!(ok(&mut p, rs(false, true)) && ok(&mut p, ls(false, false)));
    assert!(ok(&mut p, ls(true, true)) && ok(&mut p, rs(true, true)));
    assert_eq!(p.handle_key(rs(false, true), &opts, 1, true), ToggleMode);
}

#[test]
fn explicit_pre_paste_reset_signal_resets_word_before_next_real_key_without_hook_events() {
    use HookAction::PassThrough;
    use LogicalKey::{Escape, Letter, Space};
    use seamora_platform::traits::VoiceResetSignal;

    let sig = VoiceResetSignal::new();
    let mut p = HookProcessor::new();
    let mut opts = Options::defaults();
    opts.deferred_english = true;

    type_word(&mut p, &opts, 1, b"VI");
    assert_eq!(p.engine().word(), "vi");
    sig.request_reset();
    assert!(sig.is_pending() && p.sync_voice_reset_signal(&sig) && !sig.is_pending());
    assert!(tap(&mut p, &opts, 1, Letter(b'S'), 3) == PassThrough && p.engine().word() == "s");
    p.reset_word();
    type_word(&mut p, &opts, 1, b"EXE");
    assert_eq!(p.engine().word(), "ễ");
    sig.request_reset();
    assert!(p.sync_voice_reset_signal(&sig) && tap(&mut p, &opts, 1, Space, 49) == PassThrough);
    type_word(&mut p, &opts, 1, b"LAF");
    assert_eq!(p.engine().word(), "là");
    p.request_pre_paste_word_reset();
    assert_eq!(tap(&mut p, &opts, 1, Escape, 0x35), PassThrough);
    assert_eq!(p.take_last_esc_restored(), None);
    opts.vietnamese = false;
    opts.shortcuts_enabled = true;
    opts.shortcuts_in_english = true;
    opts.shortcut_map.insert("vn", "Việt Nam");
    type_word(&mut p, &opts, 2, b"VN");
    sig.request_reset();
    assert!(p.sync_voice_reset_signal(&sig) && tap(&mut p, &opts, 2, Space, 49) == PassThrough);
}

fn apply_screen_key(
    p: &mut HookProcessor,
    opts: &Options,
    opts_gen: u64,
    screen: &mut String,
    ch: char,
) -> HookAction {
    let (lk, raw, shift) = match ch {
        ' ' => (LogicalKey::Space, 0x31, false),
        c if c.is_ascii_alphabetic() => (
            LogicalKey::Letter(c.to_ascii_uppercase() as u8),
            c.to_ascii_uppercase() as u32,
            c.is_ascii_uppercase(),
        ),
        _ => panic!("unsupported test char {ch:?}"),
    };
    let action = p.handle_key(
        key(lk, raw, true, shift, false, false, false, false),
        opts,
        opts_gen,
        true,
    );
    match &action {
        HookAction::PassThrough => screen.push(ch),
        HookAction::Swallow | HookAction::ToggleMode => {}
        HookAction::Inject { edit, trailing } => {
            for _ in 0..edit.delete {
                screen.pop();
            }
            screen.push_str(&edit.insert);
            if let TrailingAction::Char(t) = trailing {
                screen.push(*t);
            }
        }
    }
    let _ = p.handle_key(
        key(lk, raw, false, shift, false, false, false, false),
        opts,
        opts_gen,
        true,
    );
    action
}

#[test]
fn suppress_mode_chord_invalidates_chords_without_resetting_word_or_sticking_modifiers() {
    use HookAction::{PassThrough, ToggleMode};
    use LogicalKey::{LCtrl, LShift, RShift};

    let mut p = HookProcessor::new();
    let opts = Options::defaults();

    // 1. LShift + RShift chord suppressed mid-word keeps active word and clears down_mods cleanly.
    type_word(&mut p, &opts, 1, b"TI");
    assert_eq!(p.engine().word(), "ti");
    assert_eq!(
        p.handle_key(mod_key(LShift, 1, true, true, false), &opts, 1, true),
        PassThrough
    );
    assert_eq!(
        p.handle_key(mod_key(RShift, 2, true, true, false), &opts, 1, true),
        PassThrough
    );
    p.suppress_mode_chord();
    assert_eq!(p.engine().word(), "ti");
    assert_eq!(
        p.handle_key(mod_key(RShift, 2, false, true, false), &opts, 1, true),
        PassThrough
    );
    assert!(!p.is_mod_down(RShift));
    assert!(p.is_mod_down(LShift));
    assert_eq!(
        p.handle_key(mod_key(LShift, 1, false, false, false), &opts, 1, true),
        PassThrough
    );
    assert!(!p.is_mod_down(LShift));
    assert_eq!(p.engine().word(), "ti");

    // Subsequent LShift + RShift toggles V/E normally once all modifiers were released.
    assert_eq!(
        p.handle_key(mod_key(LShift, 1, true, true, false), &opts, 1, true),
        PassThrough
    );
    assert_eq!(
        p.handle_key(mod_key(RShift, 2, true, true, false), &opts, 1, true),
        PassThrough
    );
    assert_eq!(
        p.handle_key(mod_key(RShift, 2, false, true, false), &opts, 1, true),
        ToggleMode
    );
    assert_eq!(
        p.handle_key(mod_key(LShift, 1, false, false, false), &opts, 1, true),
        PassThrough
    );

    // 2. Ctrl + Shift chord suppressed does not toggle and leaves no stuck modifiers.
    assert_eq!(
        p.handle_key(mod_key(LCtrl, 3, true, false, true), &opts, 1, true),
        PassThrough
    );
    assert_eq!(
        p.handle_key(mod_key(LShift, 1, true, true, true), &opts, 1, true),
        PassThrough
    );
    p.suppress_mode_chord();
    assert_eq!(
        p.handle_key(mod_key(LShift, 1, false, false, true), &opts, 1, true),
        PassThrough
    );
    assert!(!p.is_mod_down(LShift));
    assert_eq!(
        p.handle_key(mod_key(LCtrl, 3, false, false, false), &opts, 1, true),
        PassThrough
    );
    assert!(!p.is_mod_down(LCtrl));

    // Subsequent Ctrl + Shift toggles normally.
    assert_eq!(
        p.handle_key(mod_key(LCtrl, 3, true, false, true), &opts, 1, true),
        PassThrough
    );
    assert_eq!(
        p.handle_key(mod_key(LShift, 1, true, true, true), &opts, 1, true),
        PassThrough
    );
    assert_eq!(
        p.handle_key(mod_key(LShift, 1, false, false, true), &opts, 1, true),
        ToggleMode
    );
    assert_eq!(
        p.handle_key(mod_key(LCtrl, 3, false, false, false), &opts, 1, true),
        PassThrough
    );

    // 3. Calling suppress_mode_chord with no modifiers down must not break the next toggle chord.
    p.suppress_mode_chord();
    assert_eq!(
        p.handle_key(mod_key(LShift, 1, true, true, false), &opts, 1, true),
        PassThrough
    );
    assert_eq!(
        p.handle_key(mod_key(RShift, 2, true, true, false), &opts, 1, true),
        PassThrough
    );
    assert_eq!(
        p.handle_key(mod_key(RShift, 2, false, true, false), &opts, 1, true),
        ToggleMode
    );
    assert_eq!(
        p.handle_key(mod_key(LShift, 1, false, false, false), &opts, 1, true),
        PassThrough
    );
}

#[test]
fn swallowed_ptt_between_telex_words_preserves_composition_and_mode() {
    use seamora_host_policy::hotkey::HookCallbackDecision;
    use seamora_platform::voice::apply_voice_decision;

    let opts = Options::defaults();

    for ptt_mod in [LogicalKey::RAlt, LogicalKey::RCtrl] {
        let mut p = HookProcessor::new();
        let mut screen = String::new();

        for ch in "tieengs".chars() {
            let act = apply_screen_key(&mut p, &opts, 1, &mut screen, ch);
            assert_ne!(act, HookAction::ToggleMode);
        }
        assert_eq!(screen, "tiếng");
        assert_eq!(p.engine().word(), "tiếng");

        // PTT modifier press and release are swallowed before reaching HookProcessor.
        assert!(apply_voice_decision(
            HookCallbackDecision::Swallow {
                suppress_ve_modifier_toggle: true,
            },
            &mut p,
        ));
        assert!(!p.is_mod_down(ptt_mod));
        assert_eq!(p.engine().word(), "tiếng");

        assert!(apply_voice_decision(
            HookCallbackDecision::Swallow {
                suppress_ve_modifier_toggle: true,
            },
            &mut p,
        ));
        assert!(!p.is_mod_down(ptt_mod));
        assert_eq!(p.engine().word(), "tiếng");

        for ch in " vieejt".chars() {
            let act = apply_screen_key(&mut p, &opts, 1, &mut screen, ch);
            assert_ne!(act, HookAction::ToggleMode);
        }
        assert_eq!(screen, "tiếng việt");
        assert!(!p.is_mod_down(ptt_mod));
    }
}

#[test]
fn after_on_voice_event_next_telex_word_starts_clean() {
    let mut p = HookProcessor::new();
    let opts = Options::defaults();
    let mut screen = String::new();

    for ch in "tieengs".chars() {
        apply_screen_key(&mut p, &opts, 1, &mut screen, ch);
    }
    assert_eq!(screen, "tiếng");
    assert_eq!(p.engine().word(), "tiếng");

    p.on_voice_event();
    assert!(p.engine().word().is_empty());
    assert!(p.is_voice_reset_pending());

    let mut next_word = String::new();
    for ch in "vieejt".chars() {
        let act = apply_screen_key(&mut p, &opts, 1, &mut next_word, ch);
        assert_ne!(act, HookAction::ToggleMode);
    }
    assert_eq!(next_word, "việt");
    assert_eq!(p.engine().word(), "việt");
    assert!(!p.is_voice_reset_pending());
}

#[test]
fn handle_key_at_with_encoding_switches_cleanly_between_unicode_and_tcvn3() {
    use seamora_core::converter::{self, Charset};

    let mut p = HookProcessor::new();
    let opts = Options::defaults(); // global encoding stays UnicodeNfc

    let type_word = |p: &mut HookProcessor, encoding: Charset, keys: &str| -> String {
        let mut screen = String::new();
        for ch in keys.chars() {
            let logical = LogicalKey::Letter(ch.to_ascii_uppercase() as u8);
            let raw = ch as u32;
            let action = p.handle_key_at_with_encoding(
                key(logical, raw, true, false, false, false, false, false),
                &opts,
                1,
                encoding,
                true,
                0,
                None,
            );
            match action {
                HookAction::PassThrough => screen.push(ch),
                HookAction::Inject { edit, .. } => {
                    let chars: Vec<char> = screen.chars().collect();
                    let keep = chars.len().saturating_sub(edit.delete);
                    screen = chars[..keep].iter().collect();
                    screen.push_str(&edit.insert);
                }
                HookAction::Swallow => {}
                other => panic!("unexpected action: {other:?}"),
            }
            let _ = p.handle_key_at_with_encoding(
                key(logical, raw, false, false, false, false, false, false),
                &opts,
                1,
                encoding,
                true,
                0,
                None,
            );
        }
        screen
    };

    // Start typing a Unicode word, then switch directly to TCVN3 without bumping opts_gen:
    // HookProcessor resets the active word and encodes subsequent keystrokes in TCVN3.
    let uni = type_word(&mut p, Charset::UnicodeNfc, "tieengs");
    assert_eq!(uni, "tiếng");

    let tcvn = type_word(&mut p, Charset::Tcvn3, "vieejt");
    assert_eq!(tcvn, converter::encode_for_typing("việt", Charset::Tcvn3));

    // Switch back to UnicodeNfc on the same opts_gen -> clean Unicode output again.
    let uni_again = type_word(&mut p, Charset::UnicodeNfc, "nam");
    assert_eq!(uni_again, "nam");
}

#[test]
fn cancel_consumed_key_releases_keyup_and_clears_esc_restored() {
    let mut p = HookProcessor::new();
    let opts = Options::defaults();

    // Type "laf" -> "là" (raw code 0x46 for 'F' gets marked consumed).
    let l_down = key(
        LogicalKey::Letter(b'L'),
        0x4C,
        true,
        false,
        false,
        false,
        false,
        false,
    );
    let l_up = key(
        LogicalKey::Letter(b'L'),
        0x4C,
        false,
        false,
        false,
        false,
        false,
        false,
    );
    let a_down = key(
        LogicalKey::Letter(b'A'),
        0x41,
        true,
        false,
        false,
        false,
        false,
        false,
    );
    let a_up = key(
        LogicalKey::Letter(b'A'),
        0x41,
        false,
        false,
        false,
        false,
        false,
        false,
    );
    let f_down = key(
        LogicalKey::Letter(b'F'),
        0x46,
        true,
        false,
        false,
        false,
        false,
        false,
    );
    let f_up = key(
        LogicalKey::Letter(b'F'),
        0x46,
        false,
        false,
        false,
        false,
        false,
        false,
    );

    assert_eq!(
        p.handle_key(l_down, &opts, 1, true),
        HookAction::PassThrough
    );
    assert_eq!(p.handle_key(l_up, &opts, 1, true), HookAction::PassThrough);
    assert_eq!(
        p.handle_key(a_down, &opts, 1, true),
        HookAction::PassThrough
    );
    assert_eq!(p.handle_key(a_up, &opts, 1, true), HookAction::PassThrough);
    assert!(matches!(
        p.handle_key(f_down, &opts, 1, true),
        HookAction::Inject { .. }
    ));

    // Simulate focus changing / password field appearing before synthetic injection runs:
    // canceling the consumed key clears the word and lets the matching key-up pass through.
    p.cancel_consumed_key(0x46);
    assert!(p.engine().word().is_empty());
    assert_eq!(p.handle_key(f_up, &opts, 1, true), HookAction::PassThrough);

    // Esc restore followed by reset_word() (or disallowed target) clears last_esc_restored so
    // fragments from sensitive fields cannot leak to UI dictionary suggestions.
    let mut p2 = HookProcessor::new();
    for &ch in b"LAF" {
        let code = ch as u32;
        let _ = p2.handle_key(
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
        let _ = p2.handle_key(
            key(
                LogicalKey::Letter(ch),
                code,
                false,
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
    let esc_down = key(
        LogicalKey::Escape,
        0x1B,
        true,
        false,
        false,
        false,
        false,
        false,
    );
    assert!(matches!(
        p2.handle_key(esc_down, &opts, 1, true),
        HookAction::Inject { .. }
    ));
    p2.cancel_consumed_key(0x1B);
    assert_eq!(p2.take_last_esc_restored(), None);
}

#[test]
fn non_us_layout_punct_char_preserves_exact_trailing_character() {
    let mut p = HookProcessor::new();
    let opts = Options::defaults();
    for &ch in b"TOOI" {
        let _ = p.handle_key(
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
            &opts,
            1,
            true,
        );
    }
    assert_eq!(p.engine().word(), "tôi");

    // UK keyboard Shift+2 produces '"' instead of US '@' -> deferred/shortcut/boundary delivery
    // must preserve '"' verbatim.
    let mut sc_opts = Options::defaults();
    sc_opts.shortcuts_enabled = true;
    sc_opts.shortcut_map.insert("vn", "Việt Nam");
    let mut p2 = HookProcessor::new();
    for &ch in b"VN" {
        let _ = p2.handle_key(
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
            &sc_opts,
            2,
            true,
        );
    }
    let uk_quote = key(
        LogicalKey::PunctChar('"'),
        0x32,
        true,
        true,
        false,
        false,
        false,
        false,
    );
    assert_eq!(
        p2.handle_key(uk_quote, &sc_opts, 2, true),
        HookAction::Inject {
            edit: Edit {
                delete: 2,
                insert: "Việt Nam".to_string(),
            },
            trailing: TrailingAction::Char('"'),
        }
    );
}

#[test]
fn english_repeat_undo_backspace_stays_in_sync_between_screen_and_engine() {
    use seamora_platform::hook::processor::NfdBackspaceMode;

    let opts = Options::defaults();
    // 1. Post-boundary: pass -> Space -> BS -> BS => screen "pas" AND engine "pas" (then 't' -> "past").
    let (screen1, word1) = simulate_stream_with_nfd(
        &opts,
        1,
        &['p', 'a', 's', 's', ' ', '\x08', '\x08'],
        NfdBackspaceMode::GraphemeCluster,
    );
    assert_eq!(screen1, "pas");
    assert_eq!(word1, "pas");
    let (screen1b, word1b) = simulate_stream_with_nfd(
        &opts,
        2,
        &['p', 'a', 's', 's', ' ', '\x08', '\x08', 't'],
        NfdBackspaceMode::GraphemeCluster,
    );
    assert_eq!(screen1b, "past");
    assert_eq!(word1b, "past");

    // 2. Mid-word full_raw promotion: password -> BS => screen "passwor" AND engine "passwor".
    let (screen2, word2) = simulate_stream_with_nfd(
        &opts,
        3,
        &['p', 'a', 's', 's', 'w', 'o', 'r', 'd', '\x08'],
        NfdBackspaceMode::GraphemeCluster,
    );
    assert_eq!(screen2, "passwor");
    assert_eq!(word2, "passwor");

    // 3. Mid-word raw fallback: p-a-s-s-w -> BS => screen "pas" AND engine "pas" (not "pass").
    let (screen3, word3) = simulate_stream_with_nfd(
        &opts,
        4,
        &['p', 'a', 's', 's', 'w', '\x08'],
        NfdBackspaceMode::GraphemeCluster,
    );
    assert_eq!(screen3, "pas");
    assert_eq!(word3, "pas");
}

#[test]
fn auto_english_recovery_keeps_screen_and_engine_in_sync() {
    use seamora_platform::hook::processor::NfdBackspaceMode;

    let opts = Options::defaults();

    // Fast-typing rollover `did` + `nh` + `j` recovers from English `didn` -> `đinh` -> `định`.
    let (screen1, word1) = simulate_stream_with_nfd(
        &opts,
        1,
        &['d', 'i', 'd', 'n', 'h', 'j'],
        NfdBackspaceMode::GraphemeCluster,
    );
    assert_eq!(screen1, "định");
    assert_eq!(word1, "định");

    // Backspace after recovery stays synchronized between screen and engine.
    let (screen1b, word1b) = simulate_stream_with_nfd(
        &opts,
        2,
        &['d', 'i', 'd', 'n', 'h', 'j', '\x08', '\x08', 'n', 'h'],
        NfdBackspaceMode::GraphemeCluster,
    );
    assert_eq!(screen1b, "định");
    assert_eq!(word1b, "định");

    // Other short English prefixes (`dad` -> `đang`, `two` -> `tường`) recover cleanly.
    let (screen2, word2) = simulate_stream_with_nfd(
        &opts,
        3,
        &['d', 'a', 'd', 'n', 'g'],
        NfdBackspaceMode::GraphemeCluster,
    );
    assert_eq!(screen2, "đang");
    assert_eq!(word2, "đang");

    let (screen3, word3) = simulate_stream_with_nfd(
        &opts,
        4,
        &['t', 'w', 'o', 'n', 'g', 'f'],
        NfdBackspaceMode::GraphemeCluster,
    );
    assert_eq!(screen3, "tường");
    assert_eq!(word3, "tường");

    // Real English contraction / plural / inflection stays English on screen.
    let (screen4, word4) = simulate_stream_with_nfd(
        &opts,
        5,
        &['d', 'i', 'd', 'n', '\'', 't'],
        NfdBackspaceMode::GraphemeCluster,
    );
    assert_eq!(screen4, "didn't");
    assert_eq!(word4, "t");

    let (screen5, word5) = simulate_stream_with_nfd(
        &opts,
        6,
        &['d', 'a', 'd', 's'],
        NfdBackspaceMode::GraphemeCluster,
    );
    assert_eq!(screen5, "dads");
    assert_eq!(word5, "dads");

    let (screen6, word6) = simulate_stream_with_nfd(
        &opts,
        7,
        &['d', 'u', 'd', 'e'],
        NfdBackspaceMode::GraphemeCluster,
    );
    assert_eq!(screen6, "dude");
    assert_eq!(word6, "dude");
}

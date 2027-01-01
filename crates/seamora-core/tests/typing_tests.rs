use seamora_core::engine::Engine;
use seamora_core::model::{ShortcutMap, TypingOptions};
use seamora_core::rules::{RuleBook, RuleStage};
use seamora_core::viet::{self, Edit, InputMethod};

fn apply_edit(visible: &mut String, edit: &Edit) {
    let mut chars: Vec<char> = visible.chars().collect();
    let keep = chars.len().saturating_sub(edit.delete);
    chars.truncate(keep);
    *visible = chars.into_iter().collect();
    visible.push_str(&edit.insert);
}

fn type_seq(
    keys: &str,
    method: InputMethod,
    modern: bool,
    auto_english: bool,
    flexible_tone: bool,
    repeat_key_undo: bool,
    deferred_english: bool,
) -> String {
    let mut e = Engine::new();
    let mut visible = String::new();
    for c in keys.chars() {
        if c == '\x08' {
            e.backspace();
            visible.pop();
            continue;
        }
        if c == ' '
            || matches!(
                c,
                '\n' | '\t' | '.' | ',' | ';' | ':' | '!' | '?' | ')' | '"' | '\''
            )
        {
            let opts = TypingOptions::new(
                method,
                modern,
                auto_english,
                flexible_tone,
                repeat_key_undo,
                deferred_english,
                false,
                None,
            );
            if let Some(boundary_edit) = e.commit_boundary(c, &opts) {
                apply_edit(&mut visible, &boundary_edit);
            }
            visible.push(c);
            continue;
        }
        let letter = c.is_ascii_alphabetic();
        let digit = c.is_ascii_digit() && method == InputMethod::Vni;
        let bracket = method == InputMethod::Telex && matches!(c, '[' | ']' | '{' | '}');
        if !letter && !digit && !bracket {
            let opts = TypingOptions::new(
                method,
                modern,
                auto_english,
                flexible_tone,
                repeat_key_undo,
                deferred_english,
                false,
                None,
            );
            if let Some(boundary_edit) = e.commit_boundary(c, &opts) {
                apply_edit(&mut visible, &boundary_edit);
            }
            visible.push(c);
            continue;
        }
        if e.word_char_len() >= 48 {
            e.reset();
        }
        let old = e.word().to_string();
        let next = e.push_simple(
            c,
            method,
            modern,
            auto_english,
            flexible_tone,
            repeat_key_undo,
            deferred_english,
        );
        let edit = Edit::between(&old, &next);
        apply_edit(&mut visible, &edit);
        assert!(
            visible.ends_with(e.word()),
            "suffix consistency failed for keys=[{keys}]: visible=[{visible}], word=[{}]",
            e.word()
        );
    }
    visible
}

#[allow(clippy::too_many_arguments)]
fn typing_case(
    modern: bool,
    auto_english: bool,
    flexible_tone: bool,
    repeat_key_undo: bool,
    deferred_english: bool,
    method: InputMethod,
    keys: &str,
    expected: &str,
) {
    let actual = type_seq(
        keys,
        method,
        modern,
        auto_english,
        flexible_tone,
        repeat_key_undo,
        deferred_english,
    );
    assert_eq!(
        actual, expected,
        "FAILED typing [{keys}]: got [{actual}], expected [{expected}] (method={method:?}, modern={modern}, autoEn={auto_english}, flex={flexible_tone}, undo={repeat_key_undo}, deferred={deferred_english})"
    );
}

fn shift_caps_case_per_key(
    shift_at_step: &[bool],
    caps_lock_on: bool,
    deferred_english: bool,
    raw_keys: &str,
    expected: &str,
) {
    let mut e = Engine::new();
    let mut visible = String::new();
    let mut synthesized_release = false;
    for (i, raw) in raw_keys.chars().enumerate() {
        let shift_down = shift_at_step.get(i).copied().unwrap_or(false);
        if raw == ' ' {
            if shift_down {
                synthesized_release = true;
            }
            if let Some(space_edit) = e.commit_space() {
                apply_edit(&mut visible, &space_edit);
            }
            visible.push(' ');
            if shift_down {
                synthesized_release = false;
            }
            continue;
        }
        let effective_shift = shift_down && !synthesized_release;
        let lower = viet::to_lower_char(raw);
        let typed = if effective_shift ^ caps_lock_on {
            viet::to_upper_char(lower)
        } else {
            lower
        };
        if e.word_char_len() >= 48 {
            e.reset();
        }
        let old = e.word().to_string();
        let next = e.push_simple(
            typed,
            InputMethod::SimpleTelex,
            false,
            true,
            true,
            true,
            deferred_english,
        );
        let mut expected_append = old.clone();
        expected_append.push(typed);
        if next == expected_append {
            visible.push(typed);
        } else {
            if shift_down {
                synthesized_release = true;
            }
            let edit = Edit::between(&old, &next);
            apply_edit(&mut visible, &edit);
            if shift_down {
                synthesized_release = false;
            }
        }
    }
    assert_eq!(
        visible, expected,
        "ShiftCapsCase failed: caps={caps_lock_on}, deferred={deferred_english}, keys=[{raw_keys}]"
    );
}

fn shift_caps_case(
    hold_shift: bool,
    caps_lock_on: bool,
    deferred_english: bool,
    raw_keys: &str,
    expected: &str,
) {
    let per_key = vec![hold_shift; raw_keys.chars().count()];
    shift_caps_case_per_key(&per_key, caps_lock_on, deferred_english, raw_keys, expected);
}

#[test]
fn edit_between_minimal_diff() {
    let diff = Edit::between("dung", "dụng");
    assert_eq!(diff.delete, 3);
    assert_eq!(diff.insert, "ụng");

    let diff = Edit::between("bă", "bằ");
    assert_eq!(diff.delete, 1);
    assert_eq!(diff.insert, "ằ");

    let diff = Edit::between("go", "gõ");
    assert_eq!(diff.delete, 1);
    assert_eq!(diff.insert, "õ");
}

#[test]
fn shortcut_tests() {
    let mut sc = ShortcutMap::new();
    sc.insert("vn", "Việt Nam");
    sc.insert("hn", "Hà Nội");
    sc.insert("ko", "không");
    sc.insert("its", "its");

    let run = |seq: &str| {
        let mut e = Engine::new();
        let opts = TypingOptions::new(
            InputMethod::SimpleTelex,
            false,
            true,
            true,
            true,
            false,
            true,
            Some(&sc),
        );
        let mut visible = String::new();
        for c in seq.chars() {
            if Engine::is_typing_key(c, InputMethod::SimpleTelex) {
                let old = e.word().to_string();
                let next = e.push(c, &opts);
                let edit = Edit::between(&old, &next);
                apply_edit(&mut visible, &edit);
            } else {
                if let Some(edit) = e.commit_boundary(c, &opts) {
                    apply_edit(&mut visible, &edit);
                }
                visible.push(c);
            }
        }
        visible
    };

    // Shortcuts expand only on word boundaries, never mid-word (`vnexpress` stays literal).
    assert_eq!(run("vn"), "vn");
    assert_eq!(run("vn "), "Việt Nam ");
    assert_eq!(run("VN "), "VIỆT NAM ");
    assert_eq!(run("vn."), "Việt Nam.");
    assert_eq!(run("vnexpress "), "vnexpress ");
    assert_eq!(run("hn, "), "Hà Nội, ");
    assert_eq!(run("ko "), "không ");
    assert_eq!(run("Ko "), "Không ");
    assert_eq!(run("KO "), "KHÔNG ");
    assert_eq!(run("korea "), "korea ");
    assert_eq!(run("its "), "its ");
}

#[test]
fn typing_cases_all_groups() {
    // Group 1 & 2: flexibleTone=true, repeatKeyUndo=false, SimpleTelex & Telex
    for m in [InputMethod::SimpleTelex, InputMethod::Telex] {
        for (keys, exp) in [
            ("tooiss", "tối"),
            ("noosf", "nồ"),
            ("noosj", "nộ"),
            ("noosr", "nổ"),
            ("nooss", "nố"),
            ("noosx", "nỗ"),
            ("nooisf", "nồi"),
            ("nooisj", "nội"),
            ("nooisr", "nổi"),
            ("nooiss", "nối"),
            ("nooisx", "nỗi"),
            ("noosif", "nồi"),
            ("noosij", "nội"),
            ("noosir", "nổi"),
            ("noosis", "nối"),
            ("noosix", "nỗi"),
            ("noosmf", "nồm"),
            ("noosmj", "nộm"),
            ("noosmr", "nổm"),
            ("noosms", "nốm"),
            ("noosmx", "nỗm"),
            ("noomsf", "nồm"),
            ("noomsj", "nộm"),
            ("noomsr", "nổm"),
            ("noomss", "nốm"),
            ("noomsx", "nỗm"),
        ] {
            typing_case(false, false, true, false, false, m, keys, exp);
        }
    }

    // Group 2b & 2c: flexibleTone=false, repeatKeyUndo=false, SimpleTelex & Telex
    for m in [InputMethod::SimpleTelex, InputMethod::Telex] {
        for (keys, exp) in [
            ("noosf", "nồ"),
            ("noosj", "nộ"),
            ("noosr", "nổ"),
            ("nooss", "nố"),
            ("noosx", "nỗ"),
            ("nooisf", "nồi"),
            ("nooisj", "nội"),
            ("nooisr", "nổi"),
            ("nooiss", "nối"),
            ("nooisx", "nỗi"),
            ("noosif", "nồi"),
            ("noosij", "nội"),
            ("noosir", "nổi"),
            ("noosis", "nối"),
            ("noosix", "nỗi"),
            ("noosmf", "nốmf"),
            ("noosmj", "nốmj"),
            ("noosmr", "nốmr"),
            ("noosms", "nốms"),
            ("noosmx", "nốmx"),
            ("noomsf", "nômsf"),
            ("noomsj", "nômsj"),
            ("noomsr", "nômsr"),
            ("noomss", "nômss"),
            ("noomsx", "nômsx"),
        ] {
            typing_case(false, false, false, false, false, m, keys, exp);
        }
    }

    // Group 3 & 4
    typing_case(
        false,
        false,
        true,
        true,
        false,
        InputMethod::SimpleTelex,
        "versio",
        "véio",
    );
    typing_case(
        false,
        false,
        true,
        true,
        false,
        InputMethod::SimpleTelex,
        "version",
        "véion",
    );
    typing_case(
        false,
        false,
        true,
        true,
        true,
        InputMethod::SimpleTelex,
        "versio",
        "véio",
    );
    typing_case(
        false,
        false,
        true,
        true,
        true,
        InputMethod::SimpleTelex,
        "version",
        "véion",
    );

    // Group 5, 6, 7
    typing_case(
        false,
        true,
        false,
        true,
        false,
        InputMethod::SimpleTelex,
        "gisa",
        "gía",
    );
    typing_case(
        false,
        true,
        true,
        false,
        false,
        InputMethod::SimpleTelex,
        "Ddawtj username vaf password",
        "Đặt username và password",
    );
    typing_case(
        false,
        true,
        true,
        false,
        false,
        InputMethod::Telex,
        "version",
        "version",
    );

    // Group 8: SimpleTelex default options
    for (keys, exp) in [
        ("a\x08s", "s"),
        ("aaa eee ooo ass aff arr axx ajj", "aa ee oo as af ar ax aj"),
        ("annex", "annex"),
        ("answer", "answer"),
        ("apex", "apex"),
        ("aps dungj", "áp dụng"),
        ("as\x08a", "a"),
        ("asf az asz", "à az a"),
        ("BDDS", "BĐS"),
        ("BDDs", "BĐs"),
        ("bddS", "bđS"),
        ("bdds", "bđs"),
        ("bieenr dduwowcj", "biển được"),
        ("book", "book"),
        ("browser", "browser"),
        ("Cais nayf chayj treen Linux", "Cái này chạy trên Linux"),
        ("car", "cả"),
        ("certain", "certain"),
        ("course", "course"),
        ("cuarw", "cửa"),
        ("DDawks Lawks", "Đắk Lắk"),
        ("DDawksz", "Đăk"),
        ("Ddawtj username vaf passsword", "Đặt username và password"),
        ("dduocwj", "được"),
        ("dduowngf", "đường"),
        ("dduwocj \x08z", "đươc"),
        ("dduwocjz", "đươc"),
        ("dduwowngfz", "đương"),
        ("exit", "exit"),
        ("express", "express"),
        ("filter", "filter"),
        ("gias", "giá"),
        ("gionf", "giòn"),
        ("giongj", "giọng"),
        ("giongr", "giỏng"),
        ("giongs", "gióng"),
        ("Gioongj", "Giộng"),
        ("gis a", "gí a"),
        ("gisa", "giá"),
        ("google", "google"),
        ("Gox bawngf uwngs dungj VKey", "Gõ bằng ứng dụng VKey"),
        ("hoaf binhf", "hòa bình"),
        ("hoas nuf", "hóa nù"),
        ("hoasn", "hoán"),
        (
            "Hocj laapj trinhf Python vaf JavaScript",
            "Học lập trình Python và JavaScript",
        ),
        ("inbox", "inbox"),
        ("its", "ít"),
        ("khachs sanj", "khách sạn"),
        ("khuyur tay", "khuỷu tay"),
        ("LDD", "LĐ"),
        ("LDd", "LĐ"),
        ("LdD", "Lđ"),
        ("Ldd", "Lđ"),
        ("lDD", "lĐ"),
        ("lDd", "lĐ"),
        ("ldD", "lđ"),
        ("ldd", "lđ"),
        ("letter", "letter"),
        ("lex", "lẽ"),
        ("linux", "linux"),
        ("macos", "macos"),
        ("mark", "mark"),
        ("measure", "measure"),
        ("moon", "môn"),
        (
            "Mootj file EXE vaf mootj file DLL",
            "Một file EXE và một file DLL",
        ),
        ("morning", "morning"),
        (
            "Mowr GitHub, push code, rooif merge",
            "Mở GitHub, push code, rồi merge",
        ),
        ("music", "music"),
        ("navbar", "navbar"),
        ("nghieeng ngoawcj", "nghiêng ngoặc"),
        ("nguwowif cuwowif", "người cười"),
        (
            "Nhawns tin qua Telegram vaf Zalo",
            "Nhắn tin qua Telegram và Zalo",
        ),
        ("now", "nơ"),
        ("opera", "opera"),
        ("paper", "paper"),
        ("part", "part"),
        ("pattern", "pattern"),
        ("person", "person"),
        ("quar quyeets gias gieengs", "quả quyết giá giếng"),
        ("regex", "regex"),
        ("resource", "resource"),
        ("safari", "safari"),
        ("setting", "setting"),
        ("sex", "sẽ"),
        ("sidebar", "sidebar"),
        ("six", "sĩ"),
        ("source", "source"),
        ("Taoj project mowis vowis ASUS", "Tạo project mới với ASUS"),
        ("thread", "thread"),
        ("thuown ", "thươn "),
        ("thuown", "thươn"),
        ("thuowr", "thuở"),
        ("thuowwn", "thuown"),
        ("thuwcj tees", "thực tế"),
        ("thuwon ", "thươn "),
        ("thuwon \x08", "thươn"),
        ("thuwon \x08g ", "thương "),
        ("thuwon \x08g", "thương"),
        ("thuwon \x08w", "thươn"),
        ("thuwon", "thươn"),
        ("thuwonf ", "thườn "),
        ("thuwong ", "thương "),
        ("thuwongs ", "thướng "),
        ("thuwonw", "thươn"),
        ("thuwonww", "thươnw"),
        ("thuyeenf quyeets chuyeenj", "thuyền quyết chuyện"),
        ("Tieengs  \x08\x08z", "Tiêng"),
        ("Tieengs \x08z", "Tiêng"),
        ("TIEENGS VIEETJ", "TIẾNG VIỆT"),
        ("tienges", "tiếng"),
        ("together", "together"),
        ("toggle", "toggle"),
        (
            "Tooi dungf Firefox, Chrome vaf Edge",
            "Tôi dùng Firefox, Chrome và Edge",
        ),
        ("Tooi yeeu tieengs Vieetj", "Tôi yêu tiếng Việt"),
        ("Vaans ddeef", "Vấn đề"),
        ("ver", "vẻ"),
        ("verr", "ver"),
        ("verrs", "vers"),
        ("verrsion", "version"),
        ("version", "version"),
        ("vieet  \x08\x08j", "việt"),
        ("vieet \x08j", "việt"),
        ("Vieetjz", "Viêt"),
        ("w [ ]", "w [ ]"),
        (
            "w Windows windows VKey GitHub",
            "w Windows windows VKey GitHub",
        ),
        ("window", "window"),
        ("xin chaof, cacs banj!", "xin chào, các bạn!"),
    ] {
        typing_case(
            false,
            true,
            true,
            true,
            false,
            InputMethod::SimpleTelex,
            keys,
            exp,
        );
    }

    // Group 9: Telex
    for (keys, exp) in [
        ("cuarw", "cửa"),
        ("daau", "dâu"),
        ("ddaau", "đâu"),
        ("dduwowcj", "được"),
        ("duwowcj", "dược"),
        ("Gox bawngf uwngs dungj VKey", "Gõ bằng ứng dụng VKey"),
        ("nguow", "nguơ"),
        ("nguowi ", "ngươi "),
        ("nguowi", "ngươi"),
        ("nguowie ", "nguowie "),
        ("nguowie", "nguowie"),
        ("nguowif ", "người "),
        ("nguowif", "người"),
        ("nguowim ", "nguowim "),
        ("nguowim \x08\x08", "nguowi"),
        ("nguowim \x08\x08f", "nguowif"),
        ("nguowim", "nguowim"),
        ("nguowim\x08", "nguowi"),
        ("nguowim\x08f", "nguowif"),
        ("nguowio ", "nguôi "),
        ("nguowio", "nguôi"),
        ("nguowir ", "ngưởi "),
        ("nguowir \x08f ", "người "),
        ("nguowir \x08f", "người"),
        ("nguowir", "ngưởi"),
        ("nguowirf ", "người "),
        ("nguowirf", "người"),
        ("nguowis ", "ngưới "),
        ("nguowis \x08f ", "người "),
        ("nguowis \x08f", "người"),
        ("nguowis", "ngưới"),
        ("nguowisf ", "người "),
        ("nguowisf", "người"),
        ("nguowiw ", "ngươi "),
        ("nguowiw", "ngươi"),
        ("nguowix ", "ngưỡi "),
        ("nguowix \x08f ", "người "),
        ("nguowix \x08f", "người"),
        ("nguowix", "ngưỡi"),
        ("nguowixf ", "người "),
        ("nguowixf", "người"),
        ("nguowo", "nguô"),
        ("nguowoi", "nguôi"),
        ("quow", "quơ"),
        ("quowr", "quở"),
        ("quowrz", "quơ"),
        ("thuow", "thuơ"),
        ("thuown", "thươn"),
        ("thuowr", "thuở"),
        ("thuwon \x08w", "thươn"),
        ("version", "version"),
        ("w [ ]", "ư ơ ư"),
        ("w", "ư"),
        ("ww", "w"),
        ("www", "ww"),
        ("{ }", "Ơ Ư"),
        ("[[ ]] {{ }}", "[ ] { }"),
    ] {
        typing_case(
            false,
            true,
            true,
            true,
            false,
            InputMethod::Telex,
            keys,
            exp,
        );
    }

    // Group 10: VNI
    for (keys, exp) in [
        ("a11 a12 a10", "a1 à a"),
        ("a12 123 456", "à 123 456"),
        ("BD9S", "BĐS"),
        ("cua37", "cửa"),
        ("d9u7o7ng2", "đường"),
        ("d9u7o7ng20", "đương"),
        ("Go4 ba8ng2 u7ng1 dung5 VKey", "Gõ bằng ứng dụng VKey"),
        ("LD9", "LĐ"),
        ("thu7on ", "thươn "),
        ("thu7on", "thươn"),
        ("thu7ong ", "thương "),
        ("thuo73", "thuở"),
        ("Tie61ng Vie65t", "Tiếng Việt"),
        ("Vie65t0", "Viêt"),
    ] {
        typing_case(false, true, true, true, false, InputMethod::Vni, keys, exp);
    }

    // Group 11: SimpleTelex deferredEnglish=true
    for (keys, exp) in [
        ("caamsm ", "caamsm "),
        ("caamsm \x08", "caamsm"),
        ("caamsm", "cấmm"),
        ("caamsm\x08", "cấm"),
        ("caasmm ", "caasmm "),
        ("caasmm \x08", "caasmm"),
        ("caasmm", "cấmm"),
        ("caasmm\x08", "cấm"),
        ("caatsm ", "caatsm "),
        ("caatsm \x08", "caatsm"),
        ("caatsm", "cấtm"),
        ("caatsm\x08", "cất"),
        ("ddepjm ", "ddepjm "),
        ("ddepjm \x08", "ddepjm"),
        ("ddepjm", "đẹpm"),
        ("ddepjm\x08", "đẹp"),
        ("versi ", "versi "),
        ("versi \x08", "versi"),
        ("versi \x08o", "versio"),
        ("versi", "véi"),
        ("versio", "véio"),
        ("version ", "version "),
        ("version.", "version."),
        ("version,", "version,"),
        ("version\n", "version\n"),
        ("version \x08", "version"),
        ("version", "véion"),
    ] {
        typing_case(
            false,
            true,
            true,
            true,
            true,
            InputMethod::SimpleTelex,
            keys,
            exp,
        );
    }

    // Group 12: Telex deferredEnglish=true
    for (keys, exp) in [
        ("nguow", "nguơ"),
        ("nguowi ", "ngươi "),
        ("nguowi", "nguơi"),
        ("nguowie ", "nguowie "),
        ("nguowie", "nguơie"),
        ("nguowif ", "người "),
        ("nguowif", "nguời"),
        ("nguowim ", "nguowim "),
        ("nguowim \x08\x08", "nguowi"),
        ("nguowim \x08\x08f", "nguowif"),
        ("nguowim", "nguơim"),
        ("nguowim\x08 ", "ngươi "),
        ("nguowim\x08", "nguơi"),
        ("nguowim\x08f ", "người "),
        ("nguowim\x08f", "nguời"),
        ("nguowio ", "nguôi "),
        ("nguowio", "nguôi"),
        ("nguowir ", "ngưởi "),
        ("nguowir \x08f ", "người "),
        ("nguowir \x08f", "người"),
        ("nguowir", "ngưởi"),
        ("nguowirf ", "người "),
        ("nguowirf", "người"),
        ("nguowis ", "ngưới "),
        ("nguowis \x08f ", "người "),
        ("nguowis \x08f", "người"),
        ("nguowis", "ngưới"),
        ("nguowisf ", "người "),
        ("nguowisf", "người"),
        ("nguowiw ", "ngươi "),
        ("nguowiw", "ngươi"),
        ("nguowix ", "ngưỡi "),
        ("nguowix \x08f ", "người "),
        ("nguowix \x08f", "người"),
        ("nguowix", "ngưỡi"),
        ("nguowixf ", "người "),
        ("nguowixf", "người"),
        ("nguowo", "nguô"),
        ("nguowoi", "nguôi"),
        ("quow", "quơ"),
        ("quowr", "quở"),
        ("quowrz", "quơ"),
        ("thuow", "thuơ"),
        ("thuown", "thươn"),
        ("thuowr", "thuở"),
    ] {
        typing_case(false, true, true, true, true, InputMethod::Telex, keys, exp);
    }

    // Group 13: modern=true
    typing_case(
        true,
        true,
        true,
        true,
        false,
        InputMethod::SimpleTelex,
        "hoaf binhf",
        "hoà bình",
    );
    typing_case(
        true,
        true,
        true,
        true,
        false,
        InputMethod::SimpleTelex,
        "hoasn",
        "hoán",
    );

    // Loop-based RepeatKeyUndo on & off cases
    for m in [InputMethod::Telex, InputMethod::SimpleTelex] {
        for (keys, exp) in [
            ("ver", "vẻ"),
            ("verr", "ver"),
            ("verrs", "vers"),
            ("verrsion", "version"),
            ("version", "version"),
            ("VERR", "VER"),
            ("Verrsion", "Version"),
            ("verrr", "verr"),
            ("pass", "pas"),
            ("pass ", "pass "),
            ("passs", "pass"),
            ("passsword", "password"),
            ("password", "password"),
            ("password ", "password "),
            ("miss", "mis"),
            ("miss ", "miss "),
            ("misss", "miss"),
            ("off", "of"),
            ("offf", "off"),
            ("carry", "carry"),
            ("carrry", "carry"),
            ("mirror", "mirror"),
            ("mirrror", "mirror"),
            ("sorry", "sorry"),
            ("error", "error"),
            ("buffer", "buffer"),
            ("office", "office"),
            ("message", "message"),
            ("issue", "issue"),
            ("array", "array"),
            ("texxt", "text"),
            ("exxit", "exit"),
            ("Pass Class Miss ", "Pass Class Miss "),
            ("aaa", "aa"),
            ("aaaa", "aaa"),
            ("neee", "nee"),
            ("neeed", "need"),
            ("ddd", "dd"),
            ("aaa eee ooo ass aff arr axx ajj", "aa ee oo as af ar ax aj"),
            ("aszz", "az"),
            ("tieengss", "tiêngs"),
            ("tieengs", "tiếng"),
            ("thuowngf", "thường"),
            ("Vieetj Nam", "Việt Nam"),
            ("nguoiw", "ngươi"),
            ("nguoiw,", "ngươi,"),
            ("cuoiw.", "cươi."),
            ("tuoiw", "tươi"),
            ("huouw", "hươu"),
            ("ruouw.", "rươu."),
            ("nguoifw", "người"),
        ] {
            typing_case(false, true, true, true, false, m, keys, exp);
        }
    }

    let pairs = [
        ("xuaast", "xuất"),
        ("xuaast ", "xuất "),
        ("caasp", "cấp"),
        ("caasp ", "cấp "),
        ("caajp", "cập"),
        ("caajp ", "cập "),
    ];
    for deferred in [true, false] {
        for flex in [true, false] {
            for undo in [true, false] {
                for (k, exp) in pairs {
                    typing_case(
                        false,
                        true,
                        flex,
                        undo,
                        deferred,
                        InputMethod::SimpleTelex,
                        k,
                        exp,
                    );
                }
            }
        }
    }
    for flex in [true, false] {
        for undo in [true, false] {
            for (k, exp) in pairs {
                typing_case(
                    false,
                    false,
                    flex,
                    undo,
                    false,
                    InputMethod::SimpleTelex,
                    k,
                    exp,
                );
            }
        }
    }

    for m in [InputMethod::Telex, InputMethod::SimpleTelex] {
        for w in [
            "pass",
            "miss",
            "boss",
            "off",
            "diff",
            "carry",
            "sorry",
            "mirror",
            "horror",
            "class",
            "Pass Class Miss",
        ] {
            typing_case(false, true, true, false, false, m, w, w);
        }
        typing_case(false, true, true, false, false, m, "verr", "verr");
        typing_case(false, true, true, false, false, m, "verrsion", "verrsion");
        typing_case(false, true, true, false, false, m, "versi", "versi");
        typing_case(false, true, true, false, false, m, "version", "version");
        typing_case(
            false,
            true,
            true,
            false,
            false,
            m,
            "aaa eee ooo ass aff arr axx ajj",
            "aa ee oo as af ar ax aj",
        );
    }
    typing_case(
        false,
        true,
        true,
        false,
        false,
        InputMethod::Telex,
        "[[ ]] {{ }}",
        "[ ] { }",
    );
}

#[test]
fn shift_caps_cases_all_groups() {
    // Group 1
    shift_caps_case(false, false, false, "exe ", "exe ");
    shift_caps_case(false, false, false, "exe", "exe");
    shift_caps_case(false, false, false, "exxe ", "exe ");
    shift_caps_case(false, false, false, "exxe", "exe");
    shift_caps_case(false, false, false, "off ", "of ");
    shift_caps_case(false, false, false, "off", "of");
    shift_caps_case(false, false, false, "offf ", "off ");
    shift_caps_case(false, false, false, "offf", "off");

    // Group 2
    shift_caps_case(false, false, true, "exe ", "exe ");
    shift_caps_case(false, false, true, "exe", "ễ");
    shift_caps_case(false, false, true, "exxe ", "exe ");
    shift_caps_case(false, false, true, "exxe", "exe");
    shift_caps_case(false, false, true, "off ", "of ");
    shift_caps_case(false, false, true, "off", "of");
    shift_caps_case(false, false, true, "offf ", "off ");
    shift_caps_case(false, false, true, "offf", "off");

    // Group 3
    shift_caps_case(false, true, false, "EXE ", "EXE ");
    shift_caps_case(false, true, false, "EXE", "EXE");
    shift_caps_case(false, true, false, "EXXE ", "EXE ");
    shift_caps_case(false, true, false, "EXXE", "EXE");
    shift_caps_case(false, true, false, "OFF ", "OF ");
    shift_caps_case(false, true, false, "OFF", "OF");
    shift_caps_case(false, true, false, "OFFF ", "OFF ");
    shift_caps_case(false, true, false, "OFFF", "OFF");

    // Group 4
    shift_caps_case(false, true, true, "EXE ", "EXE ");
    shift_caps_case(false, true, true, "EXE", "Ễ");
    shift_caps_case(false, true, true, "EXXE ", "EXE ");
    shift_caps_case(false, true, true, "EXXE", "EXE");
    shift_caps_case(false, true, true, "OFF ", "OF ");
    shift_caps_case(false, true, true, "OFF", "OF");
    shift_caps_case(false, true, true, "OFFF ", "OFF ");
    shift_caps_case(false, true, true, "OFFF", "OFF");

    // Groups 5-8
    shift_caps_case_per_key(&[false, false, false, true], false, true, "exe ", "exe ");
    shift_caps_case_per_key(&[false, false, false, true], true, true, "EXE ", "EXE ");
    shift_caps_case_per_key(
        &[true, true, true, true, false],
        false,
        true,
        "exe ",
        "EXE ",
    );
    shift_caps_case_per_key(&[true, true, true, true, false], true, true, "EXE ", "exe ");

    // Group 9
    shift_caps_case(true, false, false, "exe ", "EXE ");
    shift_caps_case(true, false, false, "exe", "EXE");
    shift_caps_case(true, false, false, "exxe ", "EXE ");
    shift_caps_case(true, false, false, "exxe", "EXE");
    shift_caps_case(true, false, false, "off ", "OF ");
    shift_caps_case(true, false, false, "off", "OF");
    shift_caps_case(true, false, false, "offf ", "OFF ");
    shift_caps_case(true, false, false, "offf", "OFF");

    // Group 10
    shift_caps_case(true, false, true, "exe ", "EXE ");
    shift_caps_case(true, false, true, "exe", "Ễ");
    shift_caps_case(true, false, true, "exxe ", "EXE ");
    shift_caps_case(true, false, true, "exxe", "EXE");
    shift_caps_case(true, false, true, "OFF ", "OF ");
    shift_caps_case(true, false, true, "OFF", "OF");
    shift_caps_case(true, false, true, "OFFF ", "OFF ");
    shift_caps_case(true, false, true, "OFFF", "OFF");

    // Group 11
    shift_caps_case(true, true, false, "EXE ", "exe ");
    shift_caps_case(true, true, false, "EXE", "exe");
    shift_caps_case(true, true, false, "EXXE ", "exe ");
    shift_caps_case(true, true, false, "EXXE", "exe");
    shift_caps_case(true, true, false, "OFF ", "of ");
    shift_caps_case(true, true, false, "OFF", "of");
    shift_caps_case(true, true, false, "OFFF ", "off ");
    shift_caps_case(true, true, false, "OFFF", "off");

    // Group 12
    shift_caps_case(true, true, true, "EXE ", "exe ");
    shift_caps_case(true, true, true, "EXE", "ễ");
    shift_caps_case(true, true, true, "EXXE ", "exe ");
    shift_caps_case(true, true, true, "EXXE", "exe");
    shift_caps_case(true, true, true, "OFF ", "of ");
    shift_caps_case(true, true, true, "OFF", "of");
    shift_caps_case(true, true, true, "OFFF ", "off ");
    shift_caps_case(true, true, true, "OFFF", "off");
}

#[test]
fn rule_registry_and_conflict_resolution() {
    let all = RuleBook::all();
    assert!(all.len() >= 25);
    let mut seen = std::collections::HashSet::new();
    for (i, r) in all.iter().enumerate() {
        assert!(seen.insert(r.name()), "duplicate rule name {}", r.name());
        assert!(!r.summary().is_empty(), "empty summary for {}", r.name());
        if i > 0 {
            let p = &all[i - 1];
            assert!(
                p.stage() < r.stage() || (p.stage() == r.stage() && p.priority() > r.priority()),
                "bad rule order {} before {}",
                p.name(),
                r.name()
            );
        }
    }
    for stage in [
        RuleStage::Restore,
        RuleStage::Continue,
        RuleStage::Compose,
        RuleStage::Resolve,
    ] {
        assert!(all.iter().any(|r| r.stage() == stage));
    }
    let first_compose = all
        .iter()
        .find(|r| r.stage() == RuleStage::Compose)
        .unwrap();
    assert_eq!(first_compose.name(), "LiteralWord");
    assert_eq!(RuleBook::by_name("AppendKey").unwrap().priority(), 0);
    assert_eq!(RuleBook::by_name("AcceptComposed").unwrap().priority(), 0);
    assert!(
        RuleBook::by_name("LiteralWord").unwrap().priority()
            > RuleBook::by_name("VowelShape").unwrap().priority()
    );
    assert!(
        RuleBook::by_name("UoHornPair").unwrap().priority()
            > RuleBook::by_name("VowelShape").unwrap().priority()
    );
    assert!(
        RuleBook::by_name("VowelShape").unwrap().priority()
            > RuleBook::by_name("ToneSet").unwrap().priority()
    );
    assert!(
        RuleBook::by_name("ToneSet").unwrap().priority()
            > RuleBook::by_name("TonePlacement").unwrap().priority()
    );

    let mut sc = ShortcutMap::new();
    sc.insert("vn", "Viet Nam");
    let opts = |method, auto_en, flex, undo, deferred, shortcuts| {
        TypingOptions::new(
            method,
            true,
            auto_en,
            flex,
            undo,
            deferred,
            shortcuts,
            if shortcuts { Some(&sc) } else { None },
        )
    };

    assert!(
        RuleBook::by_name("RepeatKeyUndo")
            .unwrap()
            .is_enabled(&opts(InputMethod::Telex, true, true, true, false, false))
    );
    assert!(
        !RuleBook::by_name("RepeatKeyUndo")
            .unwrap()
            .is_enabled(&opts(InputMethod::Telex, true, true, false, false, false))
    );
    assert!(
        RuleBook::by_name("TelexBracketKeys")
            .unwrap()
            .is_enabled(&opts(InputMethod::Telex, true, true, true, false, false))
    );
    assert!(
        !RuleBook::by_name("TelexBracketKeys")
            .unwrap()
            .is_enabled(&opts(
                InputMethod::SimpleTelex,
                true,
                true,
                true,
                false,
                false
            ))
    );
    assert!(
        !RuleBook::by_name("TelexBracketKeys")
            .unwrap()
            .is_enabled(&opts(InputMethod::Vni, true, true, true, false, false))
    );
    assert!(
        RuleBook::by_name("ToneBlockedByCoda")
            .unwrap()
            .is_enabled(&opts(InputMethod::Telex, true, false, true, false, false))
    );
    assert!(
        !RuleBook::by_name("ToneBlockedByCoda")
            .unwrap()
            .is_enabled(&opts(InputMethod::Telex, true, true, true, false, false))
    );
    assert!(
        RuleBook::by_name("IncompleteHornAutoCorrect")
            .unwrap()
            .is_enabled(&opts(InputMethod::Telex, true, true, true, false, false))
    );
    assert!(
        !RuleBook::by_name("IncompleteHornAutoCorrect")
            .unwrap()
            .is_enabled(&opts(InputMethod::Telex, true, true, true, true, false))
    );
    assert!(
        !RuleBook::by_name("DeferredEnglish")
            .unwrap()
            .is_enabled(&opts(InputMethod::Telex, false, true, true, true, false))
    );
    assert!(
        !RuleBook::by_name("DeferredEnglish")
            .unwrap()
            .is_enabled(&opts(InputMethod::Telex, true, true, true, false, false))
    );
    assert!(
        RuleBook::by_name("DeferredEnglish")
            .unwrap()
            .is_enabled(&opts(InputMethod::Telex, true, true, true, true, false))
    );
    assert!(
        !RuleBook::by_name("EnglishRevert")
            .unwrap()
            .is_enabled(&opts(InputMethod::Telex, false, true, true, false, false))
    );
    assert!(
        RuleBook::by_name("TelexDoubleBracket")
            .unwrap()
            .is_enabled(&opts(InputMethod::Telex, true, true, false, false, false))
    );
    assert!(
        !RuleBook::by_name("TelexDoubleBracket")
            .unwrap()
            .is_enabled(&opts(InputMethod::Telex, true, true, true, false, false))
    );

    let winner =
        |keys: &str, method: InputMethod, flex: bool, undo: bool| -> Option<&'static str> {
            let mut e = Engine::new();
            let o = TypingOptions::new(method, true, true, flex, undo, false, false, None);
            for c in keys.chars() {
                e.push(c, &o);
            }
            e.last_compose_rule()
        };

    assert_eq!(
        winner("w", InputMethod::Telex, true, true),
        Some("TelexStandaloneW")
    );
    assert_eq!(
        winner("nhw", InputMethod::SimpleTelex2, true, true),
        Some("TelexStandaloneW")
    );
    assert_eq!(
        winner("w", InputMethod::SimpleTelex, true, true),
        Some("AppendKey")
    );
    assert_eq!(
        winner("[", InputMethod::Telex, true, true),
        Some("TelexBracketKeys")
    );
    assert_eq!(winner("dd", InputMethod::Telex, true, true), Some("Stroke"));
    assert_eq!(winner("d9", InputMethod::Vni, true, true), Some("Stroke"));
    assert_eq!(
        winner("Ddd", InputMethod::Telex, true, false),
        Some("StrokeUndo")
    );
    assert_eq!(
        winner("aw", InputMethod::Telex, true, true),
        Some("VowelShape")
    );
    assert_eq!(
        winner("a6", InputMethod::Vni, true, true),
        Some("VowelShape")
    );
    assert_eq!(
        winner("cuaw", InputMethod::Telex, true, true),
        Some("OpenUaHorn")
    );
    assert_eq!(
        winner("thuwon", InputMethod::Telex, true, true),
        Some("HornPairAutoCorrect")
    );
    assert_eq!(
        winner("as", InputMethod::Telex, true, true),
        Some("ToneSet")
    );
    assert_eq!(
        winner("ass", InputMethod::Telex, true, false),
        Some("ToneRepeat")
    );
    assert_eq!(
        winner("vieetz", InputMethod::Telex, true, true),
        Some("ToneRemove")
    );
    assert_eq!(
        winner("noosmf", InputMethod::Telex, false, false),
        Some("ToneBlockedByCoda")
    );
    assert_eq!(
        winner("ww", InputMethod::Telex, true, false),
        Some("TelexDoubleW")
    );
    assert_eq!(
        winner("uwwo", InputMethod::Telex, true, false),
        Some("LiteralWord")
    );
    assert_eq!(
        winner("viet", InputMethod::Telex, true, true),
        Some("AppendKey")
    );
}

#[test]
fn p1_modern_telex_parity_cases() {
    // P1.1: SimpleTelex2 (Telex W) & Telex standalone w after valid Vietnamese onsets
    for m in [InputMethod::Telex, InputMethod::SimpleTelex2] {
        for (keys, exp) in [
            ("w", "ư"),
            ("ww", "w"),
            ("nhw", "như"),
            ("nhww", "nhw"),
            ("tw", "tư"),
            ("twf", "từ"),
            ("chws", "chứ"),
            ("thw", "thư"),
            ("ngw", "ngư"),
            ("ngwoif", "người"),
            ("giwr", "giử"),
            ("giwx", "giữ"),
            ("giwongf", "giường"),
            ("ddwongf", "đường"),
            ("trwongf", "trường"),
            ("two", "two"),
            ("twin", "twin"),
            ("switch", "switch"),
            ("swim", "swim"),
        ] {
            typing_case(false, true, true, true, false, m, keys, exp);
        }
        // Also with repeat_key_undo = false
        typing_case(false, true, true, false, false, m, "nhww", "nhw");
        typing_case(false, true, true, false, false, m, "tww", "tw");
    }
    // SimpleTelex2 keeps brackets literal (unlike full Telex)
    typing_case(
        false,
        true,
        true,
        true,
        false,
        InputMethod::SimpleTelex2,
        "[test] {ok} nhw",
        "[test] {ok} như",
    );
    // SimpleTelex (1) keeps w after onset literal
    typing_case(
        false,
        true,
        true,
        true,
        false,
        InputMethod::SimpleTelex,
        "nhw tw",
        "nhw tw",
    );

    // P1.2: Free-style circumflex & free-style đ across all Telex methods
    for m in [
        InputMethod::Telex,
        InputMethod::SimpleTelex,
        InputMethod::SimpleTelex2,
    ] {
        for (keys, exp) in [
            ("toio", "tôi"),
            ("nguoio", "nguôi"),
            ("caua", "câu"),
            ("maya", "mây"),
            ("yeue", "yêu"),
            ("tieue", "tiêu"),
            ("keue", "kêu"),
            ("ngoeo", "ngoeo"),
            ("ngoeof", "ngoèo"),
            ("eye", "eye"),
            ("caia", "caia"),
            ("duongwd", "đương"),
            ("duongdwf", "đường"),
            ("dangd", "đang"),
            ("diened", "điên"),
            ("dinhd", "đinh"),
            ("dongd", "đong"),
            ("dongod", "đông"),
            ("duocwdj", "được"),
            ("daud", "đau"),
            ("dad", "dad"),
            ("dead", "dead"),
            ("deed", "deed"),
            ("did", "did"),
            ("died", "died"),
            ("dud", "dud"),
            ("download", "download"),
            ("disabled", "disabled"),
            // P1.3: Tighter phonology & toneless stop-coda restoration on boundary
            ("loop ", "loop "),
            ("root ", "root "),
            ("boot ", "boot "),
            ("keep ", "keep "),
            ("meet ", "meet "),
            ("beep.", "beep."),
            ("center", "center"),
            ("ghost", "ghost"),
            ("gentle", "gentle"),
            ("circle", "circle"),
            ("city", "city"),
        ] {
            typing_case(false, true, true, true, false, m, keys, exp);
        }
        // When auto_english is off, free-style `did` still produces `đi`.
        typing_case(false, false, true, true, false, m, "did", "đi");
    }
}

#[test]
fn p2_advanced_telex_and_history_cases() {
    let run_adv = |keys: &str,
                   method: InputMethod,
                   quick_telex: bool,
                   quick_start: bool,
                   quick_end: bool,
                   zfwj: bool| {
        let mut e = Engine::new();
        let opts = TypingOptions::new(method, false, true, true, true, false, false, None)
            .with_advanced(quick_telex, quick_start, quick_end, zfwj);
        let mut visible = String::new();
        for c in keys.chars() {
            if c == '\x08' {
                e.backspace();
                visible.pop();
                continue;
            }
            if Engine::is_typing_key(c, method) {
                let old = e.word().to_string();
                let next = e.push(c, &opts);
                let edit = Edit::between(&old, &next);
                apply_edit(&mut visible, &edit);
            } else {
                if let Some(edit) = e.commit_boundary(c, &opts) {
                    apply_edit(&mut visible, &edit);
                }
                visible.push(c);
            }
        }
        visible
    };

    // P2.2: Quick Telex
    assert_eq!(
        run_adv(
            "ccaof ttaayf khonnf khaccs ",
            InputMethod::SimpleTelex,
            true,
            false,
            false,
            false
        ),
        "chào thầy khòng khách "
    );
    assert_eq!(
        run_adv(
            "ggaof kkoong ppair qqas ",
            InputMethod::SimpleTelex,
            true,
            false,
            false,
            false
        ),
        "giào không phải quá "
    );
    // Repeat 3rd key undoes QuickTelex; English words with doubled letters still survive AutoEnglish
    assert_eq!(
        run_adv(
            "ccc ttt account letter button ",
            InputMethod::SimpleTelex,
            true,
            false,
            false,
            false
        ),
        "cc tt account letter button "
    );

    // P2.2: Quick start & quick end consonants (boundary expansion + casing)
    assert_eq!(
        run_adv(
            "fair jif was Fa FA ",
            InputMethod::SimpleTelex2,
            false,
            true,
            false,
            false
        ),
        "phải gì quá Pha PHA "
    );
    assert_eq!(
        run_adv(
            "khoog ah tihf khaks sakj AH ",
            InputMethod::SimpleTelex,
            false,
            false,
            true,
            false
        ),
        "không anh tình khách sạch ANH "
    );
    // Đắk stays Đắk (not Đắch) when quick_end is enabled
    assert_eq!(
        run_adv(
            "DDawks Lawks ",
            InputMethod::SimpleTelex,
            false,
            false,
            true,
            false
        ),
        "Đắk Lắk "
    );

    // P2.2: Allow f, z, w, j as initial consonants
    assert_eq!(
        run_adv(
            "fair zif jif was zui ",
            InputMethod::SimpleTelex2,
            false,
            false,
            false,
            true
        ),
        "fải zì jì wá zui "
    );

    // P2.3: Multi-word Backspace ring buffer across words & punctuation
    // Type "toi yeu, viet ", then backspace across "viet " + ", " and add circumflex 'e' -> "tôi yêu"
    let seq = "tooi yeu, viet \x08\x08\x08\x08\x08\x08\x08e";
    assert_eq!(
        run_adv(seq, InputMethod::SimpleTelex, false, false, false, false),
        "tôi yêu"
    );

    // P2.3: Single-word raw restore
    let mut e = Engine::new();
    let opts = TypingOptions::new(
        InputMethod::SimpleTelex,
        false,
        true,
        true,
        true,
        false,
        false,
        None,
    );
    for c in "laf".chars() {
        e.push(c, &opts);
    }
    assert_eq!(e.word(), "là");
    let edit = e.restore_raw_word().expect("should restore laf");
    assert_eq!(edit, Edit::new(1, "af"));
    assert_eq!(e.word(), "laf");
    assert_eq!(e.restore_raw_word(), None);
}

#[test]
fn esc_restore_edge_cases() {
    fn run_opts<'a>(
        method: InputMethod,
        repeat_key_undo: bool,
        deferred_english: bool,
        shortcuts: Option<&'a ShortcutMap>,
    ) -> TypingOptions<'a> {
        TypingOptions::new(
            method,
            false,
            true,
            true,
            repeat_key_undo,
            deferred_english,
            shortcuts.is_some(),
            shortcuts,
        )
    }

    // 1. Standard Telex + continued English typing + Backspace staying English
    {
        let mut e = Engine::new();
        let opts = run_opts(InputMethod::SimpleTelex, true, false, None);
        let mut visible = String::new();
        for c in "cof".chars() {
            let old = e.word().to_string();
            let next = e.push(c, &opts);
            apply_edit(&mut visible, &Edit::between(&old, &next));
        }
        assert_eq!(visible, "cò");
        let edit = e.restore_raw_word().expect("should restore cof");
        apply_edit(&mut visible, &edit);
        assert_eq!(visible, "cof");
        for c in "fee".chars() {
            let old = e.word().to_string();
            let next = e.push(c, &opts);
            apply_edit(&mut visible, &Edit::between(&old, &next));
        }
        assert_eq!(visible, "coffee");
        // Backspace after Esc stays in English mode
        e.backspace();
        visible.pop();
        let old = e.word().to_string();
        let next = e.push('s', &opts);
        apply_edit(&mut visible, &Edit::between(&old, &next));
        assert_eq!(visible, "coffes");
    }

    // 2. VNI + Uppercase + multi-mark words + DeferredEnglish + QuickTelex + ToneRemove
    {
        let mut e = Engine::new();
        let vni = run_opts(InputMethod::Vni, true, false, None);
        for c in "la2".chars() {
            e.push(c, &vni);
        }
        assert_eq!(e.word(), "là");
        assert_eq!(e.restore_raw_word(), Some(Edit::new(1, "a2")));
        assert_eq!(e.word(), "la2");
        assert_eq!(e.push('3', &vni), "la23");

        e.reset();
        let telex = run_opts(InputMethod::SimpleTelex, true, false, None);
        for c in "Tooi".chars() {
            e.push(c, &telex);
        }
        assert_eq!(e.word(), "Tôi");
        assert_eq!(e.restore_raw_word(), Some(Edit::new(2, "ooi")));
        assert_eq!(e.word(), "Tooi");

        e.reset();
        for c in "dduongwf".chars() {
            e.push(c, &telex);
        }
        assert_eq!(e.word(), "đường");
        assert_eq!(e.restore_raw_word(), Some(Edit::new(5, "dduongwf")));
        assert_eq!(e.word(), "dduongwf");

        // DeferredEnglish: pressing Esc mid-word restores immediately and Space does not re-edit
        e.reset();
        let deferred = run_opts(InputMethod::SimpleTelex, true, true, None);
        for c in "source".chars() {
            e.push(c, &deferred);
        }
        assert_ne!(e.word(), "source");
        assert!(e.restore_raw_word().is_some());
        assert_eq!(e.word(), "source");
        assert_eq!(e.commit_boundary(' ', &deferred), None);

        // QuickTelex (`cc` -> `ch`) restores `cc`
        e.reset();
        let qt = telex.clone().with_advanced(true, false, false, false);
        for c in "cc".chars() {
            e.push(c, &qt);
        }
        assert_eq!(e.word(), "ch");
        assert_eq!(e.restore_raw_word(), Some(Edit::new(1, "c")));
        assert_eq!(e.word(), "cc");

        // ToneRemove (`booze` -> `boe`) restores `booze`
        e.reset();
        for c in "booze".chars() {
            e.push(c, &telex);
        }
        assert_eq!(e.word(), "boe");
        assert_eq!(e.restore_raw_word(), Some(Edit::new(1, "oze")));
        assert_eq!(e.word(), "booze");
    }

    // 3. Bug 1 regression: Backspace mid-word then Esc
    {
        let mut e = Engine::new();
        let opts = run_opts(InputMethod::SimpleTelex, true, false, None);

        // `laf` -> `là`, Backspace -> `l`, Esc must NOT insert `a`!
        for c in "laf".chars() {
            e.push(c, &opts);
        }
        assert_eq!(e.word(), "là");
        e.backspace();
        assert_eq!(e.word(), "l");
        assert_eq!(e.restore_raw_word(), None);
        // Typing `as` after Backspace -> `lá`, Esc restores `las` (not `laas`)
        for c in "as".chars() {
            e.push(c, &opts);
        }
        assert_eq!(e.word(), "lá");
        assert_eq!(e.restore_raw_word(), Some(Edit::new(1, "as")));
        assert_eq!(e.word(), "las");

        // `toois` -> `tối`, Backspace -> `tố`, Esc restores `toos` (not `tooi`)
        e.reset();
        for c in "toois".chars() {
            e.push(c, &opts);
        }
        assert_eq!(e.word(), "tối");
        e.backspace();
        assert_eq!(e.word(), "tố");
        assert_eq!(e.restore_raw_word(), Some(Edit::new(1, "oos")));
        assert_eq!(e.word(), "toos");

        // Tone movement: `hoas` (`hóa`) + `n` (`hoán`) -> BS (`hoá`) -> Esc restores `hoas`
        e.reset();
        for c in "hoasn".chars() {
            e.push(c, &opts);
        }
        assert_eq!(e.word(), "hoán");
        e.backspace();
        assert_eq!(e.word(), "hoá");
        assert_eq!(e.restore_raw_word(), Some(Edit::new(1, "as")));
        assert_eq!(e.word(), "hoas");

        // Tone movement + 2x BS: `hoasn` (`hoán`) -> BS (`hoá`) -> BS (`ho`) -> Esc is None
        e.reset();
        for c in "hoasn".chars() {
            e.push(c, &opts);
        }
        e.backspace();
        e.backspace();
        assert_eq!(e.word(), "ho");
        assert_eq!(e.restore_raw_word(), None);

        // Flexible stroke at end: `duongwd` (`đương`) -> 4x BS (`đ`) -> Esc restores `dd`
        e.reset();
        for c in "duongwd".chars() {
            e.push(c, &opts);
        }
        assert_eq!(e.word(), "đương");
        for _ in 0..4 {
            e.backspace();
        }
        assert_eq!(e.word(), "đ");
        assert_eq!(e.restore_raw_word(), Some(Edit::new(1, "dd")));
        assert_eq!(e.word(), "dd");
    }

    // 4. Bug 2 regression: RepeatKeyUndo / literal undo + Esc
    {
        let mut e = Engine::new();
        let undo_on = run_opts(InputMethod::SimpleTelex, true, false, None);

        // `verr` -> `ver` (already plain ASCII): Esc passes through (does not turn into `verr`)
        for c in "verr".chars() {
            e.push(c, &undo_on);
        }
        assert_eq!(e.word(), "ver");
        assert_eq!(e.restore_raw_word(), None);

        // `tooiss` -> `tôis` (had RepeatKeyUndo on tone, still has circumflex): Esc restores `toois`
        e.reset();
        for c in "tooiss".chars() {
            e.push(c, &undo_on);
        }
        assert_eq!(e.word(), "tôis");
        assert_eq!(e.restore_raw_word(), Some(Edit::new(3, "oois")));
        assert_eq!(e.word(), "toois");

        // `pass` -> `pas` (known doubled English word after RepeatKeyUndo): Esc restores `pass`
        e.reset();
        for c in "pass".chars() {
            e.push(c, &undo_on);
        }
        assert_eq!(e.word(), "pas");
        assert_eq!(e.restore_raw_word(), Some(Edit::new(0, "s")));
        assert_eq!(e.word(), "pass");
        assert_eq!(e.restore_raw_word(), None);

        // `aszz` -> `az` (literal undo on tone-remove): Esc passes through
        e.reset();
        for c in "aszz".chars() {
            e.push(c, &undo_on);
        }
        assert_eq!(e.word(), "az");
        assert_eq!(e.restore_raw_word(), None);

        // `tooiss` (`tôis`) -> BS (`tôi`) -> Esc restores `tooi`
        e.reset();
        for c in "tooiss".chars() {
            e.push(c, &undo_on);
        }
        assert_eq!(e.word(), "tôis");
        e.backspace();
        assert_eq!(e.word(), "tôi");
        assert_eq!(e.restore_raw_word(), Some(Edit::new(2, "ooi")));
        assert_eq!(e.word(), "tooi");

        // RepeatKeyUndo OFF: `ddd` -> `dd`, `ww` -> `w`, `[[` -> `[`, `ass` -> `as` all pass through
        let undo_off = run_opts(InputMethod::Telex, false, false, None);
        for (seq, expected) in [("ddd", "dd"), ("ww", "w"), ("[[", "["), ("ass", "as")] {
            e.reset();
            for c in seq.chars() {
                e.push(c, &undo_off);
            }
            assert_eq!(e.word(), expected);
            assert_eq!(e.restore_raw_word(), None, "Esc should ignore {seq}");
        }
    }

    // 5. Bug 3 regression: Shortcuts do not re-expand after Esc
    {
        let mut sc = ShortcutMap::new();
        sc.insert("vn", "Việt Nam");
        sc.insert("caf", "Cà phê");
        sc.insert("tphcm", "TP. Hồ Chí Minh");
        let opts = run_opts(InputMethod::SimpleTelex, true, false, Some(&sc));

        // `caf` (`cà`) + Esc -> `caf` + Space -> stays `caf` (no shortcut expansion)
        let mut e = Engine::new();
        for c in "caf".chars() {
            e.push(c, &opts);
        }
        assert_eq!(e.word(), "cà");
        assert_eq!(e.restore_raw_word(), Some(Edit::new(1, "af")));
        assert_eq!(e.commit_boundary(' ', &opts), None);

        // `vn ` -> `Việt Nam ` -> BS (`Việt Nam`) -> Esc -> `vn` -> Space -> stays `vn`
        e.reset();
        for c in "vn".chars() {
            e.push(c, &opts);
        }
        assert_eq!(
            e.commit_boundary(' ', &opts),
            Some(Edit::new(2, "Việt Nam"))
        );
        e.backspace();
        assert_eq!(e.word(), "Việt Nam");
        assert_eq!(e.restore_raw_word(), Some(Edit::new(8, "vn")));
        assert_eq!(e.word(), "vn");
        assert_eq!(e.commit_boundary(' ', &opts), None);

        // `vn ` -> 2x BS (`Việt Na`) -> Esc passes through (does not wipe edited expansion)
        e.reset();
        for c in "vn".chars() {
            e.push(c, &opts);
        }
        assert_eq!(
            e.commit_boundary(' ', &opts),
            Some(Edit::new(2, "Việt Nam"))
        );
        e.backspace();
        e.backspace();
        assert_eq!(e.word(), "Việt Na");
        assert_eq!(e.restore_raw_word(), None);

        // Normal shortcut without Esc (`tphcm `) still expands cleanly
        e.reset();
        for c in "tphcm".chars() {
            e.push(c, &opts);
        }
        assert_eq!(
            e.commit_boundary(' ', &opts),
            Some(Edit::new(5, "TP. Hồ Chí Minh"))
        );
    }

    // 6. Backspace across Space into prior accented word then Esc
    {
        let mut e = Engine::new();
        let opts = run_opts(InputMethod::SimpleTelex, true, false, None);
        for c in "laf".chars() {
            e.push(c, &opts);
        }
        assert_eq!(e.commit_boundary(' ', &opts), None);
        e.backspace();
        assert_eq!(e.word(), "là");
        assert_eq!(e.restore_raw_word(), Some(Edit::new(1, "af")));
        assert_eq!(e.word(), "laf");
    }
}

#[test]
fn p1_user_dictionary_preserves_domain_terms_and_dynamic_multiline_shortcuts() {
    use seamora_core::english::UserDictionary;
    use seamora_core::model::DateTimeSnapshot;

    // 1. UserDictionary prevents Vietnamese accents on domain terms like `misa`, `vram`, `otofun`, `cad`
    let mut dict = UserDictionary::new();
    for term in ["misa", "vram", "otofun", "cad", "htkk"] {
        dict.insert(term);
    }

    let mut sc = ShortcutMap::new();
    sc.insert("hnay", "Hà Nội, {date_vi}");
    sc.insert("sig", "Trân trọng,\\nPhòng Kế toán ({date_iso})");

    let dt = DateTimeSnapshot {
        year: 2026,
        month: 12,
        day: 18,
        hour: 9,
        minute: 30,
    };

    let opts = TypingOptions {
        modern: false,
        auto_english: true,
        deferred_english: false,
        flexible_tone: true,
        repeat_key_undo: true,
        caps_lock: false,
        method: InputMethod::SimpleTelex,
        shortcuts_enabled: true,
        shortcuts: Some(&sc),
        user_english: Some(&dict),
        now: Some(dt),
        quick_telex: false,
        quick_start_consonant: false,
        quick_end_consonant: false,
        allow_consonant_zfwj: false,
    };

    let sim = |seq: &str| -> String {
        let mut e = Engine::new();
        let mut out = String::new();
        for ch in seq.chars() {
            if ch == ' ' {
                if let Some(ed) = e.commit_boundary(' ', &opts) {
                    apply_edit(&mut out, &ed);
                }
                out.push(' ');
            } else {
                let old = e.word().to_string();
                let next = e.push(ch, &opts);
                let ed = Edit::between(&old, &next);
                apply_edit(&mut out, &ed);
            }
        }
        out
    };

    // Custom domain words stay raw without accents even with Telex modifier letters (`s`, `r`, `f`, `d`)
    assert_eq!(sim("misa "), "misa ");
    assert_eq!(sim("MISA "), "MISA ");
    assert_eq!(sim("vram "), "vram ");
    assert_eq!(sim("otofun "), "otofun ");
    // Normal Vietnamese words still compose accurately
    assert_eq!(sim("tieengs vieetj "), "tiếng việt ");
    // Dynamic date & multi-line shortcuts expand cleanly
    assert_eq!(sim("hnay "), "Hà Nội, ngày 18 tháng 12 năm 2026 ");
    assert_eq!(sim("sig "), "Trân trọng,\nPhòng Kế toán (2026-12-18) ");
}

#[test]
fn shipped_defaults_telex_w_behavior() {
    use seamora_core::settings::Options;

    let defaults = Options::defaults();
    assert_eq!(defaults.method, InputMethod::Telex);
    assert!(!defaults.allow_consonant_zfwj);
    let opts = defaults.as_typing_options();

    let sim = |seq: &str| -> String {
        let mut e = Engine::new();
        let mut out = String::new();
        for ch in seq.chars() {
            if Engine::is_typing_key(ch, opts.method) {
                let old = e.word().to_string();
                let next = e.push(ch, &opts);
                let ed = Edit::between(&old, &next);
                apply_edit(&mut out, &ed);
            } else {
                if let Some(ed) = e.commit_boundary(ch, &opts) {
                    apply_edit(&mut out, &ed);
                }
                out.push(ch);
            }
        }
        out
    };

    assert_eq!(sim("w"), "ư");
    assert_eq!(sim("W"), "Ư");
    assert_eq!(sim("wng "), "ưng ");
    assert_eq!(sim("for "), "for ");
    assert_eq!(sim("was "), "was ");
    assert_eq!(sim("fix "), "fix ");
    assert_eq!(sim("uw"), "ư");
    assert_eq!(sim("nhw"), "như");
    assert_eq!(sim("tw"), "tư");
}

#[test]
fn english_backspace_rebases_raw_and_full_raw_after_repeat_undo() {
    let defaults = seamora_core::settings::Options::defaults();
    let opts = defaults.as_typing_options();

    // 1. pass -> Space -> BS -> BS
    let mut e = Engine::new();
    for ch in "pass".chars() {
        e.push(ch, &opts);
    }
    assert_eq!(e.word(), "pas");
    let boundary = e.commit_boundary(' ', &opts);
    assert_eq!(boundary, Some(Edit::new(0, "s")));
    e.backspace(); // back across space into "pass"
    assert_eq!(e.word(), "pass");
    e.backspace(); // deletes trailing 's' -> "pas" (must NOT shrink to "pa")
    assert_eq!(e.word(), "pas");
    assert_eq!(e.push('t', &opts), "past");

    // 2. password -> BS -> "passwor" (must NOT shrink to "paswor")
    let mut e2 = Engine::new();
    for ch in "password".chars() {
        e2.push(ch, &opts);
    }
    assert_eq!(e2.word(), "password");
    e2.backspace();
    assert_eq!(e2.word(), "passwor");

    // 3. pasw (typed p-a-s-s-w) -> BS -> "pas" (must NOT grow to "pass")
    let mut e3 = Engine::new();
    for ch in "passw".chars() {
        e3.push(ch, &opts);
    }
    assert_eq!(e3.word(), "pasw");
    e3.backspace();
    assert_eq!(e3.word(), "pas");
}

#[test]
fn auto_english_prefix_recovery_and_english_preservation() {
    let run_stream =
        |keys: &str,
         method: InputMethod,
         deferred_english: bool,
         user_dict: Option<&seamora_core::english::UserDictionary>| {
            let mut e = Engine::new();
            let opts = TypingOptions::new(
                method,
                false,
                true,
                true,
                true,
                deferred_english,
                false,
                None,
            )
            .with_user_english(user_dict);
            let mut visible = String::new();
            for c in keys.chars() {
                if c == '\x08' {
                    e.backspace();
                    visible.pop();
                    continue;
                }
                if Engine::is_typing_key(c, method) {
                    let old = e.word().to_string();
                    let next = e.push(c, &opts);
                    let edit = Edit::between(&old, &next);
                    apply_edit(&mut visible, &edit);
                    assert!(visible.ends_with(e.word()));
                } else {
                    if let Some(edit) = e.commit_boundary(c, &opts) {
                        apply_edit(&mut visible, &edit);
                    }
                    visible.push(c);
                }
            }
            visible
        };

    // 1. Vietnamese fast-typing rollover / flexible-order sequences that pass through
    //    short English dictionary prefixes (`did`, `dad`, `dud`, `deed`, `died`, `ties`, `life`, ...).
    let vi_cases = [
        ("didnh ", "đinh "),
        ("didnhj ", "định "),
        ("didnhf ", "đình "),
        ("didnhr ", "đỉnh "),
        ("didnhs ", "đính "),
        ("didnhx ", "đĩnh "),
        ("Didnhj ", "Định "),
        ("DIDNHJ ", "ĐỊNH "),
        ("didnjh ", "định "),
        ("didjnh ", "định "),
        ("dideen ", "điên "),
        ("dideenj ", "điện "),
        ("didenej ", "điện "),
        ("didaj ", "địa "),
        ("dadng ", "đang "),
        ("dadngs ", "đáng "),
        ("dadnhs ", "đánh "),
        ("dadsng ", "đáng "),
        ("dadij ", "đại "),
        ("dadauf ", "đầu "),
        ("dadayf ", "đầy "),
        ("dadwtj ", "đặt "),
        ("dudngs ", "đúng "),
        ("dudwngs ", "đứng "),
        ("dudowngf ", "đường "),
        ("dudowcj ", "được "),
        ("dudongwf ", "đường "),
        ("dudwa ", "đưa "),
        ("deedm ", "đêm "),
        ("deedns ", "đến "),
        ("deeduf ", "đều "),
        ("diedenj ", "điện "),
        ("diedeuf ", "điều "),
        ("tieseng ", "tiếng "),
        ("lifeen ", "liền "),
        ("hireeu ", "hiểu "),
        ("yeseu ", "yếu "),
        ("usee ", "uế "),
    ];
    for method in [
        InputMethod::Telex,
        InputMethod::SimpleTelex,
        InputMethod::SimpleTelex2,
    ] {
        for deferred in [false, true] {
            for (keys, exp) in vi_cases {
                assert_eq!(
                    run_stream(keys, method, deferred, None),
                    exp,
                    "VI recovery failed for [{keys}] ({method:?}, deferred={deferred})"
                );
            }
        }
    }

    // Standalone `w` (`two` -> `tươ` -> `tương`/`tươi`/`tước`) in Telex & SimpleTelex2.
    for method in [InputMethod::Telex, InputMethod::SimpleTelex2] {
        for deferred in [false, true] {
            for (keys, exp) in [
                ("twong ", "tương "),
                ("twongf ", "tường "),
                ("twoi ", "tươi "),
                ("twocs ", "tước "),
            ] {
                assert_eq!(
                    run_stream(keys, method, deferred, None),
                    exp,
                    "two->tươ recovery failed for [{keys}] ({method:?}, deferred={deferred})"
                );
            }
        }
    }

    // 2. Real English words, plurals, inflections, and `-n't` contractions MUST stay English.
    let en_cases = [
        "did ",
        "dad ",
        "dud ",
        "deed ",
        "died ",
        "two ",
        "didn't ",
        "doesn't ",
        "didnt ",
        "doesnt ",
        "dads ",
        "duds ",
        "deeds ",
        "twos ",
        "dude ",
        "dudes ",
        "daddy ",
        "seems ",
        "seemed ",
        "useful ",
        "user ",
        "users ",
        "lifestyle ",
        "lifetime ",
        "deadline ",
        "twofold ",
        "yesterday ",
        "hired ",
        "hires ",
        "tired ",
        "tires ",
        "used ",
        "uses ",
        "using ",
    ];
    for method in [
        InputMethod::Telex,
        InputMethod::SimpleTelex,
        InputMethod::SimpleTelex2,
    ] {
        for deferred in [false, true] {
            for word in en_cases {
                assert_eq!(
                    run_stream(word, method, deferred, None),
                    word,
                    "English preservation failed for [{word}] ({method:?}, deferred={deferred})"
                );
            }
        }
    }

    // 3. Explicit EscRestore and UserDictionary entries MUST stay literal and never recover.
    let mut e = Engine::new();
    let opts = TypingOptions::new(
        InputMethod::Telex,
        false,
        true,
        true,
        true,
        false,
        false,
        None,
    );
    for c in "ddi".chars() {
        e.push(c, &opts);
    }
    assert_eq!(e.word(), "đi");
    assert!(e.restore_raw_word().is_some());
    assert_eq!(e.word(), "ddi");
    for c in "nhj".chars() {
        e.push(c, &opts);
    }
    assert_eq!(e.word(), "ddinhj");

    let mut dict = seamora_core::english::UserDictionary::new();
    dict.insert("did");
    assert_eq!(
        run_stream("didnh ", InputMethod::Telex, false, Some(&dict)),
        "didnh "
    );

    // 4. Backspace right after recovery keeps raw_meta/full_raw_meta synchronized.
    assert_eq!(
        run_stream("didnhj\x08\x08nh ", InputMethod::Telex, false, None),
        "định "
    );
}

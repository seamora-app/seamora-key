use std::path::PathBuf;

use seamora_core::engine::Engine;
use seamora_core::viet::{self, Edit, InputMethod};

fn data_file(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("data")
        .join(name)
}

fn apply_edit(visible: &mut String, edit: &Edit) {
    let mut chars: Vec<char> = visible.chars().collect();
    let keep = chars.len().saturating_sub(edit.delete);
    chars.truncate(keep);
    *visible = chars.into_iter().collect();
    visible.push_str(&edit.insert);
}

fn type_word(keys: &str, method: InputMethod, modern: bool, repeat_key_undo: bool) -> String {
    let mut e = Engine::new();
    let mut visible = String::new();
    for c in keys.chars() {
        let old = e.word().to_string();
        let next = e.push_simple(c, method, modern, true, true, repeat_key_undo, false);
        let edit = Edit::between(&old, &next);
        apply_edit(&mut visible, &edit);
        assert!(visible.ends_with(e.word()));
    }
    visible
}

fn type_like_user(word: &str, method: InputMethod, modern: bool) -> String {
    let mut e = Engine::new();
    let mut visible = String::new();
    let chars: Vec<char> = word.chars().collect();
    for i in 0..chars.len() {
        let expected: String = chars[..=i].iter().collect();
        for _press in 0..2 {
            let old = e.word().to_string();
            let next = e.push_simple(chars[i], method, modern, true, true, true, false);
            let edit = Edit::between(&old, &next);
            apply_edit(&mut visible, &edit);
            if visible == expected {
                break;
            }
        }
        if visible != expected {
            return visible;
        }
    }
    visible
}

fn doubled_tone_keys(word: &str) -> usize {
    let chars: Vec<char> = word.chars().map(viet::to_lower_char).collect();
    let mut n = 0;
    for i in 1..chars.len() {
        let c = chars[i];
        let prev = chars[i - 1];
        if c == prev && "sfrxj".contains(c) {
            n += 1;
        }
        if c == 'z' && "aeiouy".contains(prev) {
            n += 1;
        }
        if "sfrxjz".contains(c) {
            n += 1;
        }
    }
    n
}

#[test]
fn vietnamese_syllable_corpus() {
    let text = std::fs::read_to_string(data_file("vi-syllables.tsv"))
        .expect("missing tests/data/vi-syllables.tsv");
    let mut count = 0usize;
    let mut failures = Vec::new();
    for line in text.lines() {
        let mut parts = line.split('\t');
        let Some(keys) = parts.next() else { continue };
        let Some(expected) = parts.next() else {
            continue;
        };
        let expected = expected.trim_end_matches('\r');
        count += 1;
        for m in [
            InputMethod::Telex,
            InputMethod::SimpleTelex,
            InputMethod::SimpleTelex2,
        ] {
            for undo in [false, true] {
                let old_style = type_word(keys, m, false, undo);
                let new_style = type_word(keys, m, true, undo);
                if old_style != expected && new_style != expected {
                    failures.push(format!(
                        "syllable {keys} ({m:?}, undo={undo}) -> expected [{expected}], got [{old_style}]/[{new_style}]"
                    ));
                }
            }
        }
    }
    assert!(count > 7000, "unexpected syllable count: {count}");
    assert!(
        failures.is_empty(),
        "{} syllable failures (first 10):\n{}",
        failures.len(),
        failures
            .iter()
            .take(10)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn english_word_corpus() {
    let text = std::fs::read_to_string(data_file("english-words.txt"))
        .expect("missing tests/data/english-words.txt");
    let mut count = 0usize;
    let mut failures = Vec::new();
    for line in text.lines() {
        let w = line.trim();
        if w.chars().count() < 3 {
            continue;
        }
        count += 1;
        let mut chars = w.chars();
        let first = chars.next().unwrap();
        let cap = format!("{}{}", viet::to_upper_char(first), chars.as_str());
        let up: String = w.chars().map(viet::to_upper_char).collect();
        for m in [
            InputMethod::Telex,
            InputMethod::SimpleTelex,
            InputMethod::SimpleTelex2,
        ] {
            for form in [w, cap.as_str(), up.as_str()] {
                let literal = type_word(form, m, false, false);
                if literal != form {
                    failures.push(format!(
                        "English literal [{form}] ({m:?}) -> got [{literal}]"
                    ));
                }
                let user = type_like_user(form, m, false);
                if user != form {
                    failures.push(format!(
                        "English TypeLikeUser [{form}] ({m:?}) -> got [{user}]"
                    ));
                }
                if doubled_tone_keys(form) == 0 {
                    let blind = type_word(form, m, false, true);
                    if blind != form {
                        failures.push(format!(
                            "English BlindUndo [{form}] ({m:?}) -> got [{blind}]"
                        ));
                    }
                }
            }
        }
    }
    assert!(count > 5000, "unexpected English word count: {count}");
    assert!(
        failures.is_empty(),
        "{} English corpus failures (first 10):\n{}",
        failures.len(),
        failures
            .iter()
            .take(10)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

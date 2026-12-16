use std::collections::VecDeque;

use crate::english;
use crate::model::{
    OwnedTypingOptions, ShortcutMap, TypingContext, TypingOptions, WordState, apply_shortcut_case,
};
use crate::orthography;
use crate::rules::{RuleBook, RuleStage};
use crate::viet::{Edit, InputMethod};

const MAX_HISTORY_WORDS: usize = 8;
const MAX_TRAILING_DELIMITERS: usize = 4;

/// Snapshot of a committed word used to restore state when Backspace walks back across delimiters/words.
#[derive(Debug, Clone)]
struct WordSnapshot {
    word: String,
    raw: String,
    full_raw: String,
    literal: bool,
    english_word: bool,
    shortcut_applied: bool,
    just_undid: bool,
    had_repeat_undo: bool,
    had_space_commit: bool,
    pre_transform_word: Option<String>,
    last_transform_key: Option<char>,
}

#[derive(Debug, Clone)]
struct HistoryEntry {
    snapshot: WordSnapshot,
    trailing_delimiters: Vec<char>,
}

fn is_shortcut_boundary(delimiter: char) -> bool {
    matches!(
        delimiter,
        ' ' | '\n' | '\t' | '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '"' | '\''
    )
}

/// Core Vietnamese typing engine: owns active word state, word boundaries (Space, punctuation,
/// Enter, Tab, Backspace, Reset), multi-word Backspace history ring buffer, sentence boundary
/// tracking, and drives every keystroke through `Restore -> record raw -> Continue -> Compose -> Resolve`.
#[derive(Debug, Default)]
pub struct Engine {
    st: WordState,
    history: VecDeque<HistoryEntry>,
    last_options: OwnedTypingOptions,
    last_compose_rule: Option<&'static str>,
    sentence_start: bool,
    pending_sentence_punct: bool,
}

impl Engine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn word(&self) -> &str {
        &self.st.word
    }

    pub fn word_char_len(&self) -> usize {
        self.st.word.chars().count()
    }

    /// Name of the Compose-stage rule that handled the most recent key (for tests and diagnostics).
    pub fn last_compose_rule(&self) -> Option<&'static str> {
        self.last_compose_rule
    }

    pub fn reset(&mut self) {
        self.st.clear();
        self.history.clear();
        self.sentence_start = false;
        self.pending_sentence_punct = false;
    }

    /// True when the next lowercase letter should be auto-capitalized (after `. `, `! `, `? `, or `Enter`).
    pub fn is_sentence_start(&self) -> bool {
        self.sentence_start
    }

    /// Restore the currently active word to its raw typed keys in a single step (for `EscRestore`).
    pub fn restore_raw_word(&mut self) -> Option<Edit> {
        if self.st.word.is_empty()
            || self.st.full_raw.is_empty()
            || self.st.word == self.st.full_raw
        {
            return None;
        }
        let edit = Edit::between(&self.st.word, &self.st.full_raw);
        self.st.word = self.st.full_raw.clone();
        self.st.raw = self.st.full_raw.clone();
        self.st.literal = true;
        self.st.english_word = true;
        self.st.pre_transform_word = None;
        self.st.last_transform_key = None;
        self.st.pending_deferred_english = false;
        self.st.deferred_raw_word = None;
        Some(edit)
    }

    /// Commit word boundary on Space (or Shift+Space).
    pub fn commit_space(&mut self) -> Option<Edit> {
        let opts_owned = self.last_options.clone();
        let opts = opts_owned.as_borrowed();
        self.commit_boundary(' ', &opts)
    }

    /// Commit word boundary on any delimiter (Space, Enter, Tab, punctuation):
    /// expand shortcuts or quick consonants, restore deferred/doubled/stop-coda English words,
    /// or auto-correct invalid "ưon"/"ưong"/"uơi" -> "ươn"/"ương"/"ươi".
    pub fn commit_boundary(
        &mut self,
        delimiter: char,
        options: &TypingOptions<'_>,
    ) -> Option<Edit> {
        self.last_options = OwnedTypingOptions::from_borrowed(options);
        if delimiter == '\n' {
            self.sentence_start = true;
            self.pending_sentence_punct = false;
        } else if matches!(delimiter, '.' | '!' | '?') {
            self.pending_sentence_punct = true;
            self.sentence_start = false;
        } else if delimiter == ' ' {
            if self.pending_sentence_punct {
                self.sentence_start = true;
                self.pending_sentence_punct = false;
            }
        } else {
            self.pending_sentence_punct = false;
            self.sentence_start = false;
        }

        if !self.st.word.is_empty() {
            let raw_text = self.st.raw.clone();
            let full_raw_text = self.st.full_raw.clone();
            let mut expanded_shortcut = false;
            let mut restored_english = false;

            let fixed_word = if options.has_shortcuts()
                && is_shortcut_boundary(delimiter)
                && let Some(map) = options.shortcuts
                && let Some((trigger, expansion)) = map
                    .get(&self.st.raw)
                    .filter(|s| !s.is_empty())
                    .map(|exp| (self.st.raw.as_str(), exp))
                    .or_else(|| {
                        map.get(&self.st.word)
                            .filter(|s| !s.is_empty())
                            .map(|exp| (self.st.word.as_str(), exp))
                    }) {
                expanded_shortcut = true;
                apply_shortcut_case(trigger, expansion)
            } else if self.st.pending_deferred_english
                && self
                    .st
                    .deferred_raw_word
                    .as_ref()
                    .is_some_and(|s| !s.is_empty())
            {
                restored_english = true;
                self.st.deferred_raw_word.clone().unwrap_or_default()
            } else if options.auto_english
                && self.st.had_repeat_undo
                && !self.st.english_word
                && !self.st.shortcut_applied
                && english::should_restore_doubled_on_boundary(&self.st.raw, &self.st.full_raw)
            {
                restored_english = true;
                self.st.full_raw.clone()
            } else if options.auto_english
                && options.method != InputMethod::Vni
                && !self.st.english_word
                && !self.st.literal
                && !self.st.shortcut_applied
                && orthography::should_restore_toneless_stop_coda(&self.st.word, &self.st.raw)
            {
                restored_english = true;
                english::choose_english_restore(&self.st.raw, &self.st.full_raw).to_string()
            } else {
                let step1 = orthography::auto_correct_horn_pair(&self.st.word, options.modern);
                let step2 = orthography::auto_correct_incomplete_horn(&step1, options.modern);
                if !self.st.english_word
                    && !self.st.literal
                    && (options.quick_start_consonant || options.quick_end_consonant)
                {
                    orthography::expand_quick_consonants(
                        &step2,
                        options.quick_start_consonant,
                        options.quick_end_consonant,
                        options.modern,
                    )
                } else {
                    step2
                }
            };

            let edit = if fixed_word != self.st.word {
                let e = Edit::between(&self.st.word, &fixed_word);
                self.st.word = fixed_word;
                Some(e)
            } else {
                None
            };

            if matches!(delimiter, '\n' | '\t') {
                self.history.clear();
            } else {
                let snap = WordSnapshot {
                    word: self.st.word.clone(),
                    raw: raw_text,
                    full_raw: full_raw_text,
                    literal: self.st.literal || restored_english || expanded_shortcut,
                    english_word: self.st.english_word || restored_english,
                    shortcut_applied: self.st.shortcut_applied || expanded_shortcut,
                    just_undid: self.st.just_undid,
                    had_repeat_undo: self.st.had_repeat_undo,
                    had_space_commit: delimiter == ' ',
                    pre_transform_word: self.st.pre_transform_word.clone(),
                    last_transform_key: self.st.last_transform_key,
                };
                if self.history.len() >= MAX_HISTORY_WORDS {
                    self.history.pop_front();
                }
                self.history.push_back(HistoryEntry {
                    snapshot: snap,
                    trailing_delimiters: vec![delimiter],
                });
            }
            self.st.clear();
            return edit;
        }
        if matches!(delimiter, '\n' | '\t') {
            self.history.clear();
        } else if let Some(entry) = self.history.back_mut() {
            if entry.trailing_delimiters.len() < MAX_TRAILING_DELIMITERS {
                entry.trailing_delimiters.push(delimiter);
            } else {
                self.history.clear();
            }
        }
        self.st.clear();
        None
    }

    /// Step back one character or walk back across trailing delimiters and prior words in the ring buffer.
    pub fn backspace(&mut self) {
        self.sentence_start = false;
        self.pending_sentence_punct = false;
        if self.st.word.is_empty() {
            if let Some(entry) = self.history.back_mut() {
                entry.trailing_delimiters.pop();
                if entry.trailing_delimiters.is_empty() {
                    let entry = self.history.pop_back().unwrap();
                    let snap = entry.snapshot;
                    self.st.word = snap.word;
                    self.st.raw = snap.raw;
                    self.st.full_raw = snap.full_raw;
                    self.st.literal = snap.literal;
                    self.st.english_word = snap.english_word;
                    self.st.shortcut_applied = snap.shortcut_applied;
                    self.st.just_undid = snap.just_undid;
                    self.st.had_repeat_undo = snap.had_repeat_undo;
                    self.st.had_space_commit = snap.had_space_commit;
                    self.st.pre_transform_word = snap.pre_transform_word;
                    self.st.last_transform_key = snap.last_transform_key;
                }
            }
            return;
        }
        self.st.raw.pop();
        self.st.full_raw.pop();
        self.st.word.pop();
        if self.st.word.is_empty() || self.st.raw.is_empty() {
            // Keep `self.history` intact so continuing to press Backspace walks into prior words!
            self.st.clear();
        } else if self.st.english_word {
            // Once a word has reverted to English, Backspace stays in English mode until the whole word is erased.
            self.st.literal = true;
            self.st.shortcut_applied = false;
            self.st.just_undid = false;
            self.st.pre_transform_word = None;
            self.st.last_transform_key = None;
            self.st.word = if self.st.had_repeat_undo {
                english::choose_english_restore(&self.st.raw, &self.st.full_raw).to_string()
            } else {
                self.st.raw.clone()
            };
        } else {
            self.st.literal = false;
            self.st.shortcut_applied = false;
            self.st.just_undid = false;
            self.st.pre_transform_word = None;
            self.st.last_transform_key = None;
            if self.st.pending_deferred_english {
                self.rebuild_deferred_word();
            }
        }
    }

    /// Rebuild the remaining prefix so deleting a trailing consonant (e.g. "đẹpm" -> "đẹp") restores valid Vietnamese state.
    fn rebuild_deferred_word(&mut self) {
        let rebuild_owned = OwnedTypingOptions {
            repeat_key_undo: false,
            ..self.last_options.clone()
        };
        let rebuild = rebuild_owned.as_borrowed();
        let remaining_raw = self.st.raw.clone();
        let remaining_full = self.st.full_raw.clone();
        let had_undo = self.st.had_repeat_undo;
        self.st.word.clear();
        self.st.raw.clear();
        self.st.full_raw.clear();
        self.st.pending_deferred_english = false;
        self.st.deferred_raw_word = None;
        for ch in remaining_raw.chars() {
            self.st.raw.push(ch);
            self.st.word = self.compose(ch, &rebuild);
        }
        self.st.full_raw = remaining_full;
        self.st.had_repeat_undo = had_undo;
        if english::is_english_word_token(&remaining_raw, &self.st.word, self.last_options.method) {
            self.st.pending_deferred_english = true;
            let restored = if had_undo {
                english::choose_english_restore(&remaining_raw, &self.st.full_raw).to_string()
            } else {
                remaining_raw
            };
            self.st.deferred_raw_word = Some(restored);
        }
    }

    fn compose(&mut self, typed: char, options: &TypingOptions<'_>) -> String {
        let mut c = TypingContext::new(&mut self.st, options, typed);
        if let Some(result) = RuleBook::run(RuleStage::Compose, &mut c) {
            self.last_compose_rule = c.applied_name;
            return result;
        }
        self.last_compose_rule = None;
        let mut out = c.word;
        out.push(typed);
        out
    }

    pub fn is_typing_key(typed: char, method: InputMethod) -> bool {
        let letter = typed.is_ascii_alphabetic();
        let digit = typed.is_ascii_digit();
        let bracket = method == InputMethod::Telex && matches!(typed, '[' | ']' | '{' | '}');
        letter || (digit && method == InputMethod::Vni) || bracket
    }

    /// Process one character using `TypingOptions` and return the resulting active word text.
    pub fn push(&mut self, typed: char, options: &TypingOptions<'_>) -> String {
        self.last_options = OwnedTypingOptions::from_borrowed(options);
        if !Self::is_typing_key(typed, options.method) {
            self.reset();
            return typed.to_string();
        }
        self.sentence_start = false;
        self.pending_sentence_punct = false;
        if self.st.word.chars().count() >= 48 {
            self.st.clear();
        }

        // Stage 0: Restore
        {
            let mut c = TypingContext::new(&mut self.st, options, typed);
            if let Some(result) = RuleBook::run(RuleStage::Restore, &mut c) {
                return result;
            }
        }

        // Record raw key
        self.st.raw.push(typed);
        self.st.full_raw.push(typed);
        let raw_snapshot = self.st.raw.clone();

        // Stage 1: Continue
        {
            let mut c = TypingContext::new(&mut self.st, options, typed);
            c.raw = raw_snapshot.clone();
            if let Some(result) = RuleBook::run(RuleStage::Continue, &mut c) {
                return result;
            }
        }

        // Stage 2: Compose
        let next = self.compose(typed, options);
        self.st.just_undid = false;

        // Stage 3: Resolve
        let mut c = TypingContext::new(&mut self.st, options, typed);
        c.raw = raw_snapshot;
        c.next = next;
        RuleBook::run(RuleStage::Resolve, &mut c).unwrap_or(c.next)
    }

    /// Convenience helper matching VKey.Net classic overload.
    #[allow(clippy::too_many_arguments)]
    pub fn push_simple(
        &mut self,
        typed: char,
        method: InputMethod,
        modern: bool,
        auto_english: bool,
        flexible_tone: bool,
        repeat_key_undo: bool,
        deferred_english: bool,
    ) -> String {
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
        self.push(typed, &opts)
    }

    /// Convenience helper matching VKey.Net shortcut overload.
    #[allow(clippy::too_many_arguments)]
    pub fn push_with_shortcuts(
        &mut self,
        typed: char,
        method: InputMethod,
        modern: bool,
        auto_english: bool,
        flexible_tone: bool,
        repeat_key_undo: bool,
        shortcuts_enabled: bool,
        shortcuts: Option<&ShortcutMap>,
        deferred_english: bool,
    ) -> String {
        let opts = TypingOptions::new(
            method,
            modern,
            auto_english,
            flexible_tone,
            repeat_key_undo,
            deferred_english,
            shortcuts_enabled,
            shortcuts,
        );
        self.push(typed, &opts)
    }
}

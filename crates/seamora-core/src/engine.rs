use std::collections::VecDeque;

use crate::english;
use crate::model::{
    OwnedTypingOptions, RawKeyMeta, ShortcutMap, TypingContext, TypingOptions, WordState,
    expand_shortcut_value,
};
use crate::orthography;
use crate::rules::{RuleBook, RuleStage};
use crate::viet::{self, Edit, InputMethod};

const MAX_HISTORY_WORDS: usize = 8;
const MAX_TRAILING_DELIMITERS: usize = 4;

/// Snapshot of a committed word used to restore state when Backspace walks back across delimiters/words.
#[derive(Debug, Clone)]
struct WordSnapshot {
    word: String,
    raw: String,
    full_raw: String,
    raw_meta: Vec<RawKeyMeta>,
    full_raw_meta: Vec<RawKeyMeta>,
    literal: bool,
    english_word: bool,
    recoverable_english: bool,
    english_revert_raw_len: usize,
    english_revert_syl_len: usize,
    english_revert_vowel_shape: bool,
    esc_restored: bool,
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

fn tone_char_index(chars: &[char]) -> Option<(usize, usize)> {
    for (i, &ch) in chars.iter().enumerate() {
        if let Some((_, tone)) = viet::info(ch)
            && tone != 0
        {
            return Some((i, tone));
        }
    }
    None
}

fn linear_meta(len: usize) -> Vec<RawKeyMeta> {
    (0..len)
        .map(|owner| RawKeyMeta {
            owner,
            is_tone: false,
        })
        .collect()
}

fn quick_start_expanded(old_word: &str, new_word: &str) -> bool {
    let old_chars: Vec<char> = old_word.chars().collect();
    let new_chars: Vec<char> = new_word.chars().collect();
    if new_chars.len() != old_chars.len() + 1 || old_chars.is_empty() || new_chars.len() < 2 {
        return false;
    }
    matches!(
        (
            viet::to_lower_char(old_chars[0]),
            viet::to_lower_char(new_chars[0]),
            viet::to_lower_char(new_chars[1]),
        ),
        ('f', 'p', 'h') | ('j', 'g', 'i') | ('w', 'q', 'u')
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
        if self.st.word.is_empty() || self.st.raw.is_empty() {
            return None;
        }
        // If the word was already locked to plain literal ASCII (e.g. RepeatKeyUndo on `aszz` -> `az`,
        // StrokeUndo `ddd` -> `dd`, TelexDoubleW `ww` -> `w`, AutoEnglish revert, or a previous Esc),
        // let Esc pass through instead of re-inserting undone keys.
        if self.st.literal
            && !self.st.shortcut_applied
            && !orthography::has_vietnamese_mark(&self.st.word)
        {
            return None;
        }
        let target = if self.st.had_repeat_undo {
            english::choose_english_restore(&self.st.raw, &self.st.full_raw).to_string()
        } else {
            self.st.raw.clone()
        };
        if target.is_empty() || self.st.word == target {
            return None;
        }
        let edit = Edit::between(&self.st.word, &target);
        let meta = linear_meta(target.chars().count());
        self.st.word = target.clone();
        self.st.raw = target.clone();
        self.st.full_raw = target;
        self.st.raw_meta = meta.clone();
        self.st.full_raw_meta = meta;
        self.st.literal = true;
        self.st.english_word = true;
        self.st.recoverable_english = false;
        self.st.english_revert_raw_len = 0;
        self.st.english_revert_syl_len = 0;
        self.st.english_revert_vowel_shape = false;
        self.st.esc_restored = true;
        self.st.shortcut_applied = false;
        self.st.had_repeat_undo = false;
        self.st.just_undid = false;
        self.st.pre_transform_word = None;
        self.st.last_transform_key = None;
        self.st.pending_deferred_english = false;
        self.st.deferred_raw_word = None;
        debug_assert_eq!(self.st.raw.chars().count(), self.st.raw_meta.len());
        debug_assert_eq!(
            self.st.full_raw.chars().count(),
            self.st.full_raw_meta.len()
        );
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
            let old_word = self.st.word.clone();
            let raw_text = self.st.raw.clone();
            let full_raw_text = self.st.full_raw.clone();
            let mut raw_meta_snap = self.st.raw_meta.clone();
            let mut full_raw_meta_snap = self.st.full_raw_meta.clone();
            let mut expanded_shortcut = false;
            let mut restored_english = false;

            let fixed_word = if options.has_shortcuts()
                && !self.st.esc_restored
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
                expand_shortcut_value(trigger, expansion, options.now)
            } else if options.auto_english
                && !self.st.english_word
                && !self.st.shortcut_applied
                && options.user_english.is_some_and(|dict| {
                    dict.contains(&self.st.raw)
                        || (self.st.had_repeat_undo && dict.contains(&self.st.full_raw))
                })
            {
                restored_english = true;
                if self.st.had_repeat_undo
                    && options
                        .user_english
                        .is_some_and(|d| d.contains(&self.st.full_raw))
                {
                    self.st.full_raw.clone()
                } else {
                    self.st.raw.clone()
                }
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

            let is_english = self.st.english_word || restored_english;
            let (raw_snap, full_raw_snap, had_repeat_undo_snap) = if is_english {
                let meta = linear_meta(self.st.word.chars().count());
                raw_meta_snap = meta.clone();
                full_raw_meta_snap = meta;
                (self.st.word.clone(), self.st.word.clone(), false)
            } else {
                if !expanded_shortcut
                    && options.quick_start_consonant
                    && quick_start_expanded(&old_word, &self.st.word)
                {
                    for m in &mut raw_meta_snap {
                        if m.owner >= 1 {
                            m.owner += 1;
                        }
                    }
                    for m in &mut full_raw_meta_snap {
                        if m.owner >= 1 {
                            m.owner += 1;
                        }
                    }
                }
                (raw_text, full_raw_text, self.st.had_repeat_undo)
            };

            if matches!(delimiter, '\n' | '\t') {
                self.history.clear();
            } else {
                let snap = WordSnapshot {
                    word: self.st.word.clone(),
                    raw: raw_snap,
                    full_raw: full_raw_snap,
                    raw_meta: raw_meta_snap,
                    full_raw_meta: full_raw_meta_snap,
                    literal: self.st.literal || is_english || expanded_shortcut,
                    english_word: is_english,
                    recoverable_english: self.st.recoverable_english && !restored_english,
                    english_revert_raw_len: if self.st.recoverable_english && !restored_english {
                        self.st.english_revert_raw_len
                    } else {
                        0
                    },
                    english_revert_syl_len: if self.st.recoverable_english && !restored_english {
                        self.st.english_revert_syl_len
                    } else {
                        0
                    },
                    english_revert_vowel_shape: self.st.recoverable_english
                        && !restored_english
                        && self.st.english_revert_vowel_shape,
                    esc_restored: self.st.esc_restored,
                    shortcut_applied: self.st.shortcut_applied || expanded_shortcut,
                    just_undid: self.st.just_undid,
                    had_repeat_undo: had_repeat_undo_snap,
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

    fn reanchor_moved_tone(
        old_chars: &[char],
        new_chars: &[char],
        raw_meta: &mut [RawKeyMeta],
        full_raw_meta: Option<&mut [RawKeyMeta]>,
    ) {
        if let (Some((oi, ot)), Some((ni, nt))) =
            (tone_char_index(old_chars), tone_char_index(new_chars))
            && ot == nt
            && oi != ni
        {
            for m in raw_meta.iter_mut() {
                if m.is_tone && m.owner == oi {
                    m.owner = ni;
                }
            }
            if let Some(full) = full_raw_meta {
                for m in full.iter_mut() {
                    if m.is_tone && m.owner == oi {
                        m.owner = ni;
                    }
                }
            }
        }
    }

    fn record_meta_step(
        old_chars: &[char],
        new_chars: &[char],
        raw_meta: &mut Vec<RawKeyMeta>,
        mut full_raw_meta: Option<&mut Vec<RawKeyMeta>>,
    ) {
        let old_tone = tone_char_index(old_chars);
        let new_tone = tone_char_index(new_chars);
        Self::reanchor_moved_tone(
            old_chars,
            new_chars,
            raw_meta,
            full_raw_meta.as_deref_mut().map(Vec::as_mut_slice),
        );

        let meta = if new_chars.len() > old_chars.len() {
            RawKeyMeta {
                owner: new_chars.len() - 1,
                is_tone: false,
            }
        } else if old_tone.map(|(_, t)| t) != new_tone.map(|(_, t)| t) {
            if let Some((ni, _)) = new_tone {
                RawKeyMeta {
                    owner: ni,
                    is_tone: true,
                }
            } else {
                let owner = old_tone
                    .map(|(oi, _)| oi)
                    .unwrap_or_else(|| new_chars.len().saturating_sub(1));
                RawKeyMeta {
                    owner,
                    is_tone: false,
                }
            }
        } else {
            let shared = old_chars.len().min(new_chars.len());
            let shape_changed = (0..shared)
                .rev()
                .find(|&i| viet::shape(old_chars[i]) != viet::shape(new_chars[i]));
            if let Some(idx) = shape_changed {
                RawKeyMeta {
                    owner: idx,
                    is_tone: false,
                }
            } else if let Some((ni, _)) = new_tone {
                RawKeyMeta {
                    owner: ni,
                    is_tone: true,
                }
            } else {
                RawKeyMeta {
                    owner: new_chars.len().saturating_sub(1),
                    is_tone: false,
                }
            }
        };

        raw_meta.push(meta);
        if let Some(full) = full_raw_meta {
            full.push(meta);
        }
    }

    fn retain_keys_before(text: &mut String, meta: &mut Vec<RawKeyMeta>, limit: usize) {
        let mut new_text = String::with_capacity(text.len());
        let mut new_meta = Vec::with_capacity(meta.len());
        for (ch, m) in text.chars().zip(meta.iter().copied()) {
            if m.owner < limit {
                new_text.push(ch);
                new_meta.push(m);
            }
        }
        *text = new_text;
        *meta = new_meta;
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
                    self.st.raw_meta = snap.raw_meta;
                    self.st.full_raw_meta = snap.full_raw_meta;
                    self.st.literal = snap.literal;
                    self.st.english_word = snap.english_word;
                    self.st.recoverable_english = snap.recoverable_english;
                    self.st.english_revert_raw_len = snap.english_revert_raw_len;
                    self.st.english_revert_syl_len = snap.english_revert_syl_len;
                    self.st.english_revert_vowel_shape = snap.english_revert_vowel_shape;
                    self.st.esc_restored = snap.esc_restored;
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
        let was_shortcut = self.st.shortcut_applied;
        self.st.word.pop();
        let new_len = self.st.word.chars().count();
        if new_len == 0 {
            // Keep `self.history` intact so continuing to press Backspace walks into prior words!
            self.st.clear();
            return;
        }
        if self.st.english_word {
            // Once a word has reverted to English, Backspace deletes 1 visible literal character
            // and rebases `raw` / `full_raw` 1:1 onto the displayed text so engine & screen stay
            // synchronized even after repeat-key undo restoration (`pass`, `password`, `pasw`).
            let meta = linear_meta(new_len);
            self.st.raw = self.st.word.clone();
            self.st.full_raw = self.st.word.clone();
            self.st.raw_meta = meta.clone();
            self.st.full_raw_meta = meta;
            self.st.literal = true;
            if new_len < self.st.english_revert_raw_len {
                self.st.recoverable_english = false;
                self.st.english_revert_raw_len = 0;
                self.st.english_revert_syl_len = 0;
                self.st.english_revert_vowel_shape = false;
            }
            self.st.shortcut_applied = false;
            self.st.just_undid = false;
            self.st.had_repeat_undo = false;
            self.st.pre_transform_word = None;
            self.st.last_transform_key = None;
        } else if was_shortcut {
            // Editing characters inside an already-expanded shortcut (e.g. "Việt Nam" -> "Việt Na")
            // detaches it from its short trigger so Esc will not replace the edited text with the trigger.
            self.st.raw = self.st.word.clone();
            self.st.full_raw = self.st.word.clone();
            let meta = linear_meta(new_len);
            self.st.raw_meta = meta.clone();
            self.st.full_raw_meta = meta;
            self.st.literal = false;
            self.st.shortcut_applied = false;
            self.st.just_undid = false;
            self.st.had_repeat_undo = false;
            self.st.pre_transform_word = None;
            self.st.last_transform_key = None;
        } else {
            Self::retain_keys_before(&mut self.st.raw, &mut self.st.raw_meta, new_len);
            Self::retain_keys_before(&mut self.st.full_raw, &mut self.st.full_raw_meta, new_len);
            if self.st.raw.is_empty() {
                self.st.clear();
                return;
            }
            if self.st.raw == self.st.full_raw {
                self.st.had_repeat_undo = false;
            }
            self.st.literal = false;
            self.st.shortcut_applied = false;
            self.st.just_undid = false;
            self.st.pre_transform_word = None;
            self.st.last_transform_key = None;
            if self.st.pending_deferred_english {
                self.rebuild_deferred_word();
            }
        }
        debug_assert_eq!(self.st.raw.chars().count(), self.st.raw_meta.len());
        debug_assert_eq!(
            self.st.full_raw.chars().count(),
            self.st.full_raw_meta.len()
        );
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
        let remaining_full_meta = self.st.full_raw_meta.clone();
        let had_undo = self.st.had_repeat_undo;
        self.st.word.clear();
        self.st.raw.clear();
        self.st.raw_meta.clear();
        self.st.full_raw.clear();
        self.st.full_raw_meta.clear();
        self.st.pending_deferred_english = false;
        self.st.deferred_raw_word = None;
        for ch in remaining_raw.chars() {
            let old_chars: Vec<char> = self.st.word.chars().collect();
            self.st.raw.push(ch);
            let next = self.compose(ch, &rebuild);
            let new_chars: Vec<char> = next.chars().collect();
            Self::record_meta_step(&old_chars, &new_chars, &mut self.st.raw_meta, None);
            self.st.word = next;
        }
        self.st.full_raw = remaining_full;
        self.st.full_raw_meta = remaining_full_meta;
        self.st.had_repeat_undo = had_undo;
        if self
            .last_options
            .user_english
            .as_ref()
            .is_some_and(|d| d.contains(&remaining_raw))
            || english::is_english_word_token(
                &remaining_raw,
                &self.st.word,
                self.last_options.method,
            )
        {
            self.st.pending_deferred_english = true;
            let restored = if had_undo {
                english::choose_english_restore(&remaining_raw, &self.st.full_raw).to_string()
            } else {
                remaining_raw
            };
            self.st.deferred_raw_word = Some(restored);
        }
        debug_assert_eq!(self.st.raw.chars().count(), self.st.raw_meta.len());
        debug_assert_eq!(
            self.st.full_raw.chars().count(),
            self.st.full_raw_meta.len()
        );
    }

    /// When an auto-reverted English prefix (e.g. `did`, `dad`, `dud`, `deed`, `died`, `two`)
    /// is extended with more keys that form a valid, non-English Vietnamese syllable (e.g.
    /// `did` + `nh` -> `đinh`, `dad` + `ng` -> `đang`, `two` + `ng` -> `tương`), replay the raw
    /// keystrokes through Compose and return to Vietnamese mode seamlessly.
    fn try_recover_from_english(&mut self, options: &TypingOptions<'_>) -> Option<String> {
        if !self.st.english_word
            || !self.st.recoverable_english
            || self.st.esc_restored
            || self.st.had_repeat_undo
            || self.st.shortcut_applied
            || !options.auto_english
            || self.st.raw.chars().count() > 12
        {
            return None;
        }
        let replay_opts = TypingOptions {
            auto_english: false,
            repeat_key_undo: false,
            deferred_english: false,
            ..options.clone()
        };
        let mut temp = WordState::default();
        let mut last_rule = None;
        for ch in self.st.raw.chars() {
            let old_chars: Vec<char> = temp.word.chars().collect();
            temp.raw.push(ch);
            temp.full_raw.push(ch);
            let next = {
                let mut c = TypingContext::new(&mut temp, &replay_opts, ch);
                if let Some(res) = RuleBook::run(RuleStage::Compose, &mut c) {
                    last_rule = c.applied_name;
                    res
                } else {
                    last_rule = None;
                    let mut out = c.word;
                    out.push(ch);
                    out
                }
            };
            let new_chars: Vec<char> = next.chars().collect();
            Self::record_meta_step(&old_chars, &new_chars, &mut temp.raw_meta, None);
            temp.word = next;
        }

        let cand = &temp.word;
        if !orthography::has_vietnamese_mark(cand)
            || !orthography::can_be_vietnamese_syllable_ext(
                cand,
                options.allow_consonant_zfwj,
                options.quick_start_consonant,
                options.quick_end_consonant,
            )
        {
            return None;
        }
        let cand_chars: Vec<char> = cand.chars().collect();
        let cand_v = orthography::nucleus_chars(&cand_chars);
        if !orthography::syllable_chars_ext(
            &cand_chars,
            &cand_v,
            options.allow_consonant_zfwj,
            options.quick_start_consonant,
            options.quick_end_consonant,
        ) || !orthography::is_exact_nucleus_chars(&cand_chars, &cand_v)
        {
            return None;
        }
        // Require structural growth (new vowel/coda) or a newly formed vowel shape (`â, ă, ê, ô, ơ, ư`)
        // so English `-s`/`-r`/`-f` inflections (e.g. `dads`, `deeds`, `seems`, `twos`, `useful`, `lifestyle`)
        // never falsely bounce back into Vietnamese.
        let grew_structurally = cand_chars.len() > self.st.english_revert_syl_len;
        let gained_vowel_shape =
            !self.st.english_revert_vowel_shape && orthography::has_vowel_shape_mark(cand);
        if !grew_structurally && !gained_vowel_shape {
            return None;
        }
        if options
            .user_english
            .is_some_and(|dict| dict.contains(&self.st.raw))
            || english::is_english_word_token_ext(
                &self.st.raw,
                cand,
                options.method,
                options.quick_telex,
                options.allow_consonant_zfwj,
                options.quick_start_consonant,
                options.quick_end_consonant,
            )
        {
            return None;
        }

        let recovered = temp.word;
        self.st.word = recovered.clone();
        self.st.raw_meta = temp.raw_meta.clone();
        self.st.full_raw_meta = temp.raw_meta;
        self.st.english_word = false;
        self.st.literal = false;
        self.st.recoverable_english = false;
        self.st.english_revert_raw_len = 0;
        self.st.english_revert_syl_len = 0;
        self.st.english_revert_vowel_shape = false;
        self.st.just_undid = false;
        self.st.pre_transform_word = None;
        self.st.last_transform_key = None;
        self.st.pending_deferred_english = false;
        self.st.deferred_raw_word = None;
        self.last_compose_rule = last_rule;
        debug_assert_eq!(self.st.raw.chars().count(), self.st.raw_meta.len());
        debug_assert_eq!(
            self.st.full_raw.chars().count(),
            self.st.full_raw_meta.len()
        );
        Some(recovered)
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

        let old_chars: Vec<char> = self.st.word.chars().collect();

        // Stage 0: Restore
        {
            let mut c = TypingContext::new(&mut self.st, options, typed);
            let is_tone_remove_undo = c.tone_key() == 0;
            if let Some(result) = RuleBook::run(RuleStage::Restore, &mut c) {
                drop(c);
                let new_chars: Vec<char> = result.chars().collect();
                let new_idx = new_chars.len().saturating_sub(1);
                if is_tone_remove_undo {
                    self.st.full_raw_meta.push(RawKeyMeta {
                        owner: new_idx,
                        is_tone: false,
                    });
                } else {
                    Self::reanchor_moved_tone(
                        &old_chars,
                        &new_chars,
                        &mut self.st.raw_meta,
                        Some(&mut self.st.full_raw_meta),
                    );
                    if let Some(last) = self.st.raw_meta.last_mut() {
                        last.owner = new_idx;
                        last.is_tone = false;
                    }
                    if let Some(last) = self.st.full_raw_meta.last_mut() {
                        last.owner = new_idx;
                        last.is_tone = false;
                    }
                    self.st.full_raw_meta.push(RawKeyMeta {
                        owner: new_idx,
                        is_tone: false,
                    });
                }
                debug_assert_eq!(self.st.raw.chars().count(), self.st.raw_meta.len());
                debug_assert_eq!(
                    self.st.full_raw.chars().count(),
                    self.st.full_raw_meta.len()
                );
                return result;
            }
        }

        // Record raw key
        self.st.raw.push(typed);
        self.st.full_raw.push(typed);
        let raw_snapshot = self.st.raw.clone();

        // Allow an auto-reverted English prefix (e.g. `did` + `nh` -> `đinh`) to re-enter
        // Vietnamese composition when the extended sequence is no longer English.
        if let Some(recovered) = self.try_recover_from_english(options) {
            return recovered;
        }

        // Stage 1: Continue
        {
            let mut c = TypingContext::new(&mut self.st, options, typed);
            c.raw = raw_snapshot.clone();
            if let Some(result) = RuleBook::run(RuleStage::Continue, &mut c) {
                drop(c);
                let meta = RawKeyMeta {
                    owner: result.chars().count().saturating_sub(1),
                    is_tone: false,
                };
                self.st.raw_meta.push(meta);
                self.st.full_raw_meta.push(meta);
                debug_assert_eq!(self.st.raw.chars().count(), self.st.raw_meta.len());
                debug_assert_eq!(
                    self.st.full_raw.chars().count(),
                    self.st.full_raw_meta.len()
                );
                return result;
            }
        }

        // Stage 2: Compose
        let next = self.compose(typed, options);
        self.st.just_undid = false;

        // Stage 3: Resolve
        let result = {
            let mut c = TypingContext::new(&mut self.st, options, typed);
            c.raw = raw_snapshot;
            c.next = next;
            RuleBook::run(RuleStage::Resolve, &mut c).unwrap_or(c.next)
        };
        if self.st.english_word {
            self.st.raw_meta = linear_meta(self.st.raw.chars().count());
            self.st.full_raw_meta = linear_meta(self.st.full_raw.chars().count());
        } else {
            let new_chars: Vec<char> = result.chars().collect();
            Self::record_meta_step(
                &old_chars,
                &new_chars,
                &mut self.st.raw_meta,
                Some(&mut self.st.full_raw_meta),
            );
        }
        debug_assert_eq!(self.st.raw.chars().count(), self.st.raw_meta.len());
        debug_assert_eq!(
            self.st.full_raw.chars().count(),
            self.st.full_raw_meta.len()
        );
        result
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

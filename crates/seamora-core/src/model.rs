use std::cell::{Cell, OnceCell};
use std::collections::HashMap;

use crate::english::{self, UserDictionary};
use crate::orthography;
use crate::viet::{self, InputMethod};

/// Pure-Rust local civil date/time snapshot passed into `TypingOptions` for dynamic macro tokens
/// (`{dd}`, `{MM}`, `{yyyy}`, `{HH}`, `{mm}`, `{date_iso}`, `{date_vi}`, P1.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DateTimeSnapshot {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
}

impl DateTimeSnapshot {
    /// Convert Unix timestamp seconds + local timezone offset seconds into a civil date/time
    /// using Howard Hinnant's civil-from-days algorithm (zero OS or crate dependencies).
    pub fn from_unix_secs_offset(unix_secs: i64, tz_offset_secs: i32) -> Self {
        let local = unix_secs + tz_offset_secs as i64;
        let days = local.div_euclid(86_400);
        let secs_of_day = local.rem_euclid(86_400);
        let hour = (secs_of_day / 3_600) as u8;
        let minute = ((secs_of_day % 3_600) / 60) as u8;

        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = (z - era * 146_097) as u64;
        let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
        let y = (yoe as i64) + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
        let month = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
        let year = (y + if month <= 2 { 1 } else { 0 }) as i32;

        Self {
            year,
            month,
            day,
            hour,
            minute,
        }
    }
}

/// Unescape `\n` (newline) and `\\` in single-line `shortcuts.ini` values for multi-line snippets (P1.4).
pub fn unescape_shortcut_value(raw: &str) -> String {
    if !raw.contains('\\') {
        return raw.to_string();
    }
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// Expand a shortcut template with optional multi-line unescaping, dynamic date/time tokens,
/// and trigger-based case matching (P1.4).
pub fn expand_shortcut_value(typed: &str, template: &str, now: Option<DateTimeSnapshot>) -> String {
    let mut expanded = unescape_shortcut_value(template);
    let mut had_token = false;
    if let Some(dt) = now
        && expanded.contains('{')
    {
        let dd = format!("{:02}", dt.day);
        let mm = format!("{:02}", dt.month);
        let yyyy = format!("{:04}", dt.year);
        let hh = format!("{:02}", dt.hour);
        let min = format!("{:02}", dt.minute);
        let date_iso = format!("{yyyy}-{mm}-{dd}");
        let date_vi = format!(
            "ngày {:02} tháng {:02} năm {:04}",
            dt.day, dt.month, dt.year
        );
        for (tok, val) in [
            ("{date_vi}", date_vi.as_str()),
            ("{date_iso}", date_iso.as_str()),
            ("{yyyy}", yyyy.as_str()),
            ("{MM}", mm.as_str()),
            ("{dd}", dd.as_str()),
            ("{HH}", hh.as_str()),
            ("{mm}", min.as_str()),
        ] {
            if expanded.contains(tok) {
                expanded = expanded.replace(tok, val);
                had_token = true;
            }
        }
    }
    if had_token && expanded.contains('\n') {
        expanded
    } else {
        apply_shortcut_case(typed, &expanded)
    }
}

/// Case-insensitive shortcut dictionary (lowercase key -> `(original_key, expansion)`),
/// preserving original key casing and insertion order when saved.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ShortcutMap {
    entries: Vec<(String, String)>,
    index: HashMap<String, usize>,
}

impl ShortcutMap {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, key: impl Into<String>, value: impl Into<String>) {
        let key = key.into();
        let value = value.into();
        let lower: String = key.chars().map(viet::to_lower_char).collect();
        if let Some(&idx) = self.index.get(&lower) {
            self.entries[idx] = (key, value);
        } else {
            let idx = self.entries.len();
            self.entries.push((key, value));
            self.index.insert(lower, idx);
        }
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        let lower: String = key.chars().map(viet::to_lower_char).collect();
        self.index
            .get(&lower)
            .map(|&idx| self.entries[idx].1.as_str())
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.entries.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }

    /// Compare two shortcut maps semantically (case-insensitive keys, exact values), matching VKey.Net `OptionsEqual`.
    pub fn semantic_eq(&self, other: &Self) -> bool {
        if self.len() != other.len() {
            return false;
        }
        for (lower, &idx) in &self.index {
            match other.index.get(lower) {
                Some(&other_idx) if self.entries[idx].1 == other.entries[other_idx].1 => {}
                _ => return false,
            }
        }
        true
    }
}

/// Match shortcut expansion casing to the typed trigger (`vn` -> `Việt Nam`, `VN` -> `VIỆT NAM`,
/// `Ko` -> `Không` when expansion starts lowercase).
pub fn apply_shortcut_case(typed: &str, expansion: &str) -> String {
    let mut alpha_count = 0usize;
    let mut upper_count = 0usize;
    let mut first_alpha_upper = false;
    for ch in typed.chars() {
        if ch.is_alphabetic() {
            if alpha_count == 0 {
                first_alpha_upper = ch.is_uppercase();
            }
            alpha_count += 1;
            if ch.is_uppercase() {
                upper_count += 1;
            }
        }
    }
    if alpha_count >= 2 && upper_count == alpha_count {
        return expansion.chars().map(viet::to_upper_char).collect();
    }
    if first_alpha_upper
        && upper_count == 1
        && let Some(first) = expansion.chars().next()
        && first.is_lowercase()
    {
        let mut out = String::with_capacity(expansion.len());
        out.push(viet::to_upper_char(first));
        out.push_str(&expansion[first.len_utf8()..]);
        return out;
    }
    expansion.to_string()
}

/// Immutable set of typing options that can influence a single keystroke.
#[derive(Debug, Clone)]
pub struct TypingOptions<'a> {
    pub method: InputMethod,
    pub modern: bool,
    pub auto_english: bool,
    pub flexible_tone: bool,
    pub repeat_key_undo: bool,
    pub deferred_english: bool,
    pub shortcuts_enabled: bool,
    pub shortcuts: Option<&'a ShortcutMap>,
    pub user_english: Option<&'a UserDictionary>,
    pub now: Option<DateTimeSnapshot>,
    pub caps_lock: bool,
    pub quick_telex: bool,
    pub quick_start_consonant: bool,
    pub quick_end_consonant: bool,
    pub allow_consonant_zfwj: bool,
}

impl<'a> TypingOptions<'a> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        method: InputMethod,
        modern: bool,
        auto_english: bool,
        flexible_tone: bool,
        repeat_key_undo: bool,
        deferred_english: bool,
        shortcuts_enabled: bool,
        shortcuts: Option<&'a ShortcutMap>,
    ) -> Self {
        Self {
            method,
            modern,
            auto_english,
            flexible_tone,
            repeat_key_undo,
            deferred_english,
            shortcuts_enabled,
            shortcuts,
            user_english: None,
            now: None,
            caps_lock: false,
            quick_telex: false,
            quick_start_consonant: false,
            quick_end_consonant: false,
            allow_consonant_zfwj: false,
        }
    }

    pub fn with_user_english(mut self, dict: Option<&'a UserDictionary>) -> Self {
        self.user_english = dict;
        self
    }

    pub fn with_now(mut self, now: Option<DateTimeSnapshot>) -> Self {
        self.now = now;
        self
    }

    pub fn has_shortcuts(&self) -> bool {
        self.shortcuts_enabled && self.shortcuts.is_some_and(|s| !s.is_empty())
    }

    pub fn with_repeat_key_undo(&self, value: bool) -> Self {
        Self {
            repeat_key_undo: value,
            ..self.clone()
        }
    }

    pub fn with_caps_lock(mut self, value: bool) -> Self {
        self.caps_lock = value;
        self
    }

    pub fn with_advanced(
        mut self,
        quick_telex: bool,
        quick_start_consonant: bool,
        quick_end_consonant: bool,
        allow_consonant_zfwj: bool,
    ) -> Self {
        self.quick_telex = quick_telex;
        self.quick_start_consonant = quick_start_consonant;
        self.quick_end_consonant = quick_end_consonant;
        self.allow_consonant_zfwj = allow_consonant_zfwj;
        self
    }
}

/// Owned snapshot of typing options kept by `Engine` for Space/Backspace re-evaluation.
#[derive(Debug, Clone)]
pub struct OwnedTypingOptions {
    pub method: InputMethod,
    pub modern: bool,
    pub auto_english: bool,
    pub flexible_tone: bool,
    pub repeat_key_undo: bool,
    pub deferred_english: bool,
    pub shortcuts_enabled: bool,
    pub shortcuts: Option<ShortcutMap>,
    pub user_english: Option<UserDictionary>,
    pub now: Option<DateTimeSnapshot>,
    pub caps_lock: bool,
    pub quick_telex: bool,
    pub quick_start_consonant: bool,
    pub quick_end_consonant: bool,
    pub allow_consonant_zfwj: bool,
}

impl Default for OwnedTypingOptions {
    fn default() -> Self {
        Self {
            method: InputMethod::Telex,
            modern: false,
            auto_english: false,
            flexible_tone: false,
            repeat_key_undo: false,
            deferred_english: false,
            shortcuts_enabled: false,
            shortcuts: None,
            user_english: None,
            now: None,
            caps_lock: false,
            quick_telex: false,
            quick_start_consonant: false,
            quick_end_consonant: false,
            allow_consonant_zfwj: false,
        }
    }
}

impl OwnedTypingOptions {
    pub fn from_borrowed(o: &TypingOptions<'_>) -> Self {
        Self {
            method: o.method,
            modern: o.modern,
            auto_english: o.auto_english,
            flexible_tone: o.flexible_tone,
            repeat_key_undo: o.repeat_key_undo,
            deferred_english: o.deferred_english,
            shortcuts_enabled: o.shortcuts_enabled,
            shortcuts: o.shortcuts.cloned(),
            user_english: o.user_english.cloned(),
            now: o.now,
            caps_lock: o.caps_lock,
            quick_telex: o.quick_telex,
            quick_start_consonant: o.quick_start_consonant,
            quick_end_consonant: o.quick_end_consonant,
            allow_consonant_zfwj: o.allow_consonant_zfwj,
        }
    }

    pub fn as_borrowed(&self) -> TypingOptions<'_> {
        TypingOptions {
            method: self.method,
            modern: self.modern,
            auto_english: self.auto_english,
            flexible_tone: self.flexible_tone,
            repeat_key_undo: self.repeat_key_undo,
            deferred_english: self.deferred_english,
            shortcuts_enabled: self.shortcuts_enabled,
            shortcuts: self.shortcuts.as_ref(),
            user_english: self.user_english.as_ref(),
            now: self.now,
            caps_lock: self.caps_lock,
            quick_telex: self.quick_telex,
            quick_start_consonant: self.quick_start_consonant,
            quick_end_consonant: self.quick_end_consonant,
            allow_consonant_zfwj: self.allow_consonant_zfwj,
        }
    }
}

/// Ownership metadata for a single keystroke recorded in `raw` / `full_raw`,
/// allowing `Backspace` to drop only the keystrokes belonging to the deleted visible character.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawKeyMeta {
    /// Character index in `WordState::word` created or modified by this keystroke.
    pub owner: usize,
    /// True when this keystroke applied or moved a tone mark (so tone movement re-anchors it).
    pub is_tone: bool,
}

/// Mutable state of the word currently being typed.
#[derive(Debug, Clone, Default)]
pub struct WordState {
    pub word: String,
    pub raw: String,
    /// Unfiltered raw keystrokes including keys consumed by `RepeatKeyUndo`.
    pub full_raw: String,
    pub raw_meta: Vec<RawKeyMeta>,
    pub full_raw_meta: Vec<RawKeyMeta>,
    pub literal: bool,
    pub english_word: bool,
    /// True when `english_word` came from automatic `EnglishRevertRule` on a word whose composed
    /// Vietnamese form was still orthographically valid (e.g. `did` -> `đi`, `dad` -> `đa`,
    /// `two` -> `tươ`), so further Vietnamese keys (e.g. `did` + `nh` -> `đinh`) can recover cleanly.
    pub recoverable_english: bool,
    /// Raw char length at the moment `EnglishRevertRule` fired (used to gate Backspace recovery).
    pub english_revert_raw_len: usize,
    /// Composed Vietnamese syllable char length before `EnglishRevertRule` reverted the word.
    pub english_revert_syl_len: usize,
    /// Whether the composed Vietnamese word already had a vowel shape mark (`â, ă, ê, ô, ơ, ư`)
    /// before `EnglishRevertRule` reverted it.
    pub english_revert_vowel_shape: bool,
    /// True after `restore_raw_word()` (`EscRestore`) so boundary commits do not re-expand shortcuts.
    pub esc_restored: bool,
    pub shortcut_applied: bool,
    pub just_undid: bool,
    pub had_repeat_undo: bool,
    pub had_space_commit: bool,
    pub pre_transform_word: Option<String>,
    pub last_transform_key: Option<char>,
    pub pending_deferred_english: bool,
    pub deferred_raw_word: Option<String>,
}

impl WordState {
    pub fn clear(&mut self) {
        self.word.clear();
        self.raw.clear();
        self.full_raw.clear();
        self.raw_meta.clear();
        self.full_raw_meta.clear();
        self.literal = false;
        self.english_word = false;
        self.recoverable_english = false;
        self.english_revert_raw_len = 0;
        self.english_revert_syl_len = 0;
        self.english_revert_vowel_shape = false;
        self.esc_restored = false;
        self.shortcut_applied = false;
        self.just_undid = false;
        self.had_repeat_undo = false;
        self.had_space_commit = false;
        self.pre_transform_word = None;
        self.last_transform_key = None;
        self.pending_deferred_english = false;
        self.deferred_raw_word = None;
    }
}

/// Everything a typing rule inspects while one key is processed. Derived values are computed lazily and cached.
pub struct TypingContext<'a, 'b> {
    pub state: &'a mut WordState,
    pub options: &'a TypingOptions<'b>,
    pub typed: char,
    /// Typed key in lowercase.
    pub key: char,
    /// Active word before this key.
    pub word: String,
    /// Pre-split characters of `word` for O(1) character indexing.
    pub word_chars: Vec<char>,
    /// All raw keys of the active word including this key (valid from the Continue stage on).
    pub raw: String,
    /// Word text produced by the Compose stage (valid in the Resolve stage).
    pub next: String,
    /// Name of the rule that decided the most recent `RuleBook::run` call on this context.
    pub applied_name: Option<&'static str>,

    tone_cache: Cell<Option<usize>>,
    vowels_cache: OnceCell<Vec<usize>>,
    syllable_cache: Cell<Option<bool>>,
    english_cache: Cell<Option<bool>>,
}

impl<'a, 'b> TypingContext<'a, 'b> {
    pub fn new(state: &'a mut WordState, options: &'a TypingOptions<'b>, typed: char) -> Self {
        let word = state.word.clone();
        let word_chars = word.chars().collect();
        Self {
            state,
            options,
            typed,
            key: viet::to_lower_char(typed),
            word,
            word_chars,
            raw: String::new(),
            next: String::new(),
            applied_name: None,
            tone_cache: Cell::new(None),
            vowels_cache: OnceCell::new(),
            syllable_cache: Cell::new(None),
            english_cache: Cell::new(None),
        }
    }

    /// Tone (0..=5) carried by the word before this key.
    pub fn tone(&self) -> usize {
        if let Some(t) = self.tone_cache.get() {
            return t;
        }
        let t = viet::tone_chars(&self.word_chars);
        self.tone_cache.set(Some(t));
        t
    }

    /// Char indices of the vowel nucleus of the word before this key.
    pub fn vowels(&self) -> &[usize] {
        self.vowels_cache
            .get_or_init(|| orthography::nucleus_chars(&self.word_chars))
    }

    /// True when the word before this key is already a structurally valid syllable.
    pub fn is_syllable(&self) -> bool {
        if let Some(s) = self.syllable_cache.get() {
            return s;
        }
        let s = orthography::syllable_chars_ext(
            &self.word_chars,
            self.vowels(),
            self.options.allow_consonant_zfwj,
            self.options.quick_start_consonant,
            self.options.quick_end_consonant,
        );
        self.syllable_cache.set(Some(s));
        s
    }

    /// True when the word may still receive a tone or shape mark.
    pub fn can_mark(&self) -> bool {
        self.is_syllable()
            || (self.options.flexible_tone && !self.vowels().is_empty() && !self.state.just_undid)
    }

    pub fn is_vni(&self) -> bool {
        self.options.method == InputMethod::Vni
    }

    pub fn is_telex(&self) -> bool {
        self.options.method == InputMethod::Telex
    }

    pub fn allows_bracket_keys(&self) -> bool {
        self.options.method == InputMethod::Telex
    }

    pub fn allows_standalone_w(&self) -> bool {
        matches!(
            self.options.method,
            InputMethod::Telex | InputMethod::SimpleTelex2
        )
    }

    pub fn is_shape_key(&self) -> bool {
        if self.is_vni() {
            matches!(self.key, '6'..='8')
        } else {
            matches!(self.key, 'a' | 'e' | 'o' | 'w')
        }
    }

    pub fn is_horn_key(&self) -> bool {
        if self.is_vni() {
            self.key == '7'
        } else {
            self.key == 'w'
        }
    }

    pub fn is_stroke_key(&self) -> bool {
        if self.is_vni() {
            self.key == '9'
        } else {
            self.key == 'd'
        }
    }

    pub fn tone_key(&self) -> i32 {
        orthography::tone_key(self.key, self.options.method)
    }

    /// True when the English detector (or user exception dictionary) classifies the raw word.
    pub fn looks_english(&self) -> bool {
        if let Some(e) = self.english_cache.get() {
            return e;
        }
        let user_hit = self.options.user_english.is_some_and(|dict| {
            dict.contains(&self.raw)
                || (self.state.had_repeat_undo && dict.contains(&self.state.full_raw))
        });
        let e = user_hit
            || english::is_english_word_token_ext(
                &self.raw,
                &self.next,
                self.options.method,
                self.options.quick_telex,
                self.options.allow_consonant_zfwj,
                self.options.quick_start_consonant,
                self.options.quick_end_consonant,
            )
            || (self.state.had_repeat_undo
                && self.state.full_raw.chars().count() >= 5
                && english::should_restore_doubled_on_boundary(&self.raw, &self.state.full_raw));
        self.english_cache.set(Some(e));
        e
    }
}

use std::sync::OnceLock;

use crate::compose;
use crate::english;
use crate::model::{TypingContext, TypingOptions};
use crate::orthography;
use crate::viet;

/// Stages of the typing pipeline. Every key goes through the stages in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum RuleStage {
    /// Before the key is recorded: a repeated signal key undoes the previous transformation (ver + r -> ver).
    Restore = 0,
    /// The raw key is recorded; words that already left Vietnamese typing (shortcut or English word) simply take the key.
    Continue = 1,
    /// The key is applied to the Vietnamese word: marks, tones, stroke, plain letters.
    Compose = 2,
    /// The composed word is judged: shortcut expansion, English detection, or acceptance as Vietnamese.
    Resolve = 3,
}

/// One typing rule. Rules of the same stage are tried from highest `priority` to lowest; the first rule that applies wins.
pub trait TypingRule: Send + Sync {
    fn stage(&self) -> RuleStage;
    fn priority(&self) -> i32;
    fn name(&self) -> &'static str;
    fn summary(&self) -> &'static str;

    fn is_enabled(&self, _options: &TypingOptions<'_>) -> bool {
        true
    }

    fn try_apply(&self, c: &mut TypingContext<'_, '_>) -> Option<String>;
}

struct Registry {
    all: Vec<Box<dyn TypingRule>>,
    by_stage: [Vec<usize>; 4],
}

fn registry() -> &'static Registry {
    static REG: OnceLock<Registry> = OnceLock::new();
    REG.get_or_init(|| {
        let mut list: Vec<Box<dyn TypingRule>> = vec![
            Box::new(RepeatKeyUndoRule),
            Box::new(ShortcutContinuationRule),
            Box::new(EnglishContinuationRule),
            Box::new(compose::LiteralWordRule),
            Box::new(compose::TelexBracketKeysRule),
            Box::new(compose::TelexDoubleBracketRule),
            Box::new(compose::TelexStandaloneWRule),
            Box::new(compose::TelexDoubleWRule),
            Box::new(compose::QuickTelexRule),
            Box::new(compose::StrokeRule),
            Box::new(compose::StrokeUndoRule),
            Box::new(compose::HornCompletionRule),
            Box::new(compose::UoHornPairRule),
            Box::new(compose::OpenUaHornRule),
            Box::new(compose::VowelShapeRule),
            Box::new(compose::ToneRemoveRule),
            Box::new(compose::ToneBlockedByCodaRule),
            Box::new(compose::ToneRepeatRule),
            Box::new(compose::ToneSetRule),
            Box::new(compose::HornPairAutoCorrectRule),
            Box::new(compose::IncompleteHornAutoCorrectRule),
            Box::new(compose::TonePlacementRule),
            Box::new(compose::AppendKeyRule),
            Box::new(DeferredEnglishRule),
            Box::new(EnglishRevertRule),
            Box::new(AcceptComposedRule),
        ];
        list.sort_by(|a, b| {
            a.stage()
                .cmp(&b.stage())
                .then_with(|| b.priority().cmp(&a.priority()))
        });
        for i in 1..list.len() {
            if list[i].stage() == list[i - 1].stage()
                && list[i].priority() == list[i - 1].priority()
            {
                panic!(
                    "Typing rules {} and {} share priority {} in stage {:?}.",
                    list[i - 1].name(),
                    list[i].name(),
                    list[i].priority(),
                    list[i].stage()
                );
            }
        }
        let mut by_stage: [Vec<usize>; 4] = Default::default();
        for (idx, rule) in list.iter().enumerate() {
            by_stage[rule.stage() as usize].push(idx);
        }
        Registry {
            all: list,
            by_stage,
        }
    })
}

/// Registry of every typing rule, sorted by stage and descending priority.
pub struct RuleBook;

impl RuleBook {
    pub fn all() -> &'static [Box<dyn TypingRule>] {
        &registry().all
    }

    pub fn by_name(name: &str) -> Option<&'static dyn TypingRule> {
        registry()
            .all
            .iter()
            .find(|r| r.name() == name)
            .map(|b| b.as_ref())
    }

    /// Runs the rules of one stage from highest priority down and returns `Some(result)` when one applies.
    pub fn run(stage: RuleStage, c: &mut TypingContext<'_, '_>) -> Option<String> {
        let reg = registry();
        for &idx in &reg.by_stage[stage as usize] {
            let rule = reg.all[idx].as_ref();
            if rule.is_enabled(c.options)
                && let Some(result) = rule.try_apply(c)
            {
                c.applied_name = Some(rule.name());
                return Some(result);
            }
        }
        c.applied_name = None;
        None
    }
}

// -------------------------------------------------------------------------------------------------
// Stage Restore
// -------------------------------------------------------------------------------------------------

struct RepeatKeyUndoRule;

impl TypingRule for RepeatKeyUndoRule {
    fn stage(&self) -> RuleStage {
        RuleStage::Restore
    }
    fn priority(&self) -> i32 {
        900
    }
    fn name(&self) -> &'static str {
        "RepeatKeyUndo"
    }
    fn summary(&self) -> &'static str {
        "Typing the last signal key again restores the letters before the transformation and keeps typing them literally."
    }
    fn is_enabled(&self, options: &TypingOptions<'_>) -> bool {
        options.repeat_key_undo
    }
    fn try_apply(&self, c: &mut TypingContext<'_, '_>) -> Option<String> {
        if c.state.english_word
            || c.state.shortcut_applied
            || c.state.last_transform_key != Some(c.key)
        {
            return None;
        }
        let pre = c.state.pre_transform_word.as_ref()?;
        // Record every keystroke into full_raw so doubled English words (pass, password, error, message)
        // can still be recovered cleanly without breaking manual undo (verrsion, passsword).
        c.state.full_raw.push(c.typed);
        c.state.had_repeat_undo = true;
        // Repeating the tone-removal key (`z` / VNI `0`) after stripping a tone appends a literal `z`
        // onto the stripped word (`aszz` -> `az`) instead of restoring the removed tone (`áz`).
        if c.tone_key() == 0 {
            let mut literal_out = String::with_capacity(c.word.len() + c.typed.len_utf8());
            literal_out.push_str(&c.word);
            literal_out.push(c.typed);
            c.state.pre_transform_word = None;
            c.state.last_transform_key = None;
            c.state.literal = true;
            c.state.just_undid = true;
            c.state.word = literal_out.clone();
            return Some(literal_out);
        }
        // The repeated signal key is not added to `raw`, so further typing (e.g. "verrsion") keeps the right raw word.
        let mut restored = String::with_capacity(pre.len() + c.typed.len_utf8());
        restored.push_str(pre);
        restored.push(c.typed);
        c.state.pre_transform_word = None;
        c.state.last_transform_key = None;
        c.state.literal = false;
        c.state.just_undid = true;
        c.state.word = restored.clone();
        Some(restored)
    }
}

// -------------------------------------------------------------------------------------------------
// Stage Continue
// -------------------------------------------------------------------------------------------------

struct ShortcutContinuationRule;

impl TypingRule for ShortcutContinuationRule {
    fn stage(&self) -> RuleStage {
        RuleStage::Continue
    }
    fn priority(&self) -> i32 {
        800
    }
    fn name(&self) -> &'static str {
        "ShortcutContinuation"
    }
    fn summary(&self) -> &'static str {
        "After a shortcut expansion every key is appended as typed."
    }
    fn try_apply(&self, c: &mut TypingContext<'_, '_>) -> Option<String> {
        if !c.state.shortcut_applied {
            return None;
        }
        c.state.just_undid = false;
        let mut out = c.word.clone();
        out.push(c.typed);
        c.state.word = out.clone();
        Some(out)
    }
}

struct EnglishContinuationRule;

impl TypingRule for EnglishContinuationRule {
    fn stage(&self) -> RuleStage {
        RuleStage::Continue
    }
    fn priority(&self) -> i32 {
        700
    }
    fn name(&self) -> &'static str {
        "EnglishContinuation"
    }
    fn summary(&self) -> &'static str {
        "Once a word was reverted to English the word is the raw key sequence."
    }
    fn try_apply(&self, c: &mut TypingContext<'_, '_>) -> Option<String> {
        if !c.state.english_word {
            return None;
        }
        c.state.just_undid = false;
        let restored = if c.state.had_repeat_undo {
            english::choose_english_restore(&c.raw, &c.state.full_raw).to_string()
        } else {
            c.raw.clone()
        };
        c.state.word = restored.clone();
        Some(restored)
    }
}

// -------------------------------------------------------------------------------------------------
// Stage Resolve
// -------------------------------------------------------------------------------------------------

struct DeferredEnglishRule;

impl DeferredEnglishRule {
    /// When the tone moved to another vowel, keep it where it already was so the visible word does not jump around.
    fn keep_tone_position(old: &str, kept: &str) -> String {
        let t = viet::tone(old);
        let old_chars: Vec<char> = old.chars().collect();
        let mut kept_chars: Vec<char> = kept.chars().collect();
        let old_idx = old_chars
            .iter()
            .position(|&ch| viet::info(ch).is_some_and(|(_, t0)| t0 == t));
        let new_idx = kept_chars
            .iter()
            .position(|&ch| viet::info(ch).is_some_and(|(_, t1)| t1 == t));
        if let (Some(oi), Some(ni)) = (old_idx, new_idx)
            && oi < kept_chars.len()
            && oi != ni
            && let (Some((r_old, _)), Some((r_new, _))) =
                (viet::info(kept_chars[oi]), viet::info(kept_chars[ni]))
        {
            kept_chars[ni] = viet::letter(r_new, 0, kept_chars[ni].is_uppercase());
            kept_chars[oi] = viet::letter(r_old, t, kept_chars[oi].is_uppercase());
            return kept_chars.into_iter().collect();
        }
        kept.to_string()
    }
}

impl TypingRule for DeferredEnglishRule {
    fn stage(&self) -> RuleStage {
        RuleStage::Resolve
    }
    fn priority(&self) -> i32 {
        300
    }
    fn name(&self) -> &'static str {
        "DeferredEnglish"
    }
    fn summary(&self) -> &'static str {
        "An English-looking word with Vietnamese marks stays marked until Space restores the raw keys."
    }
    fn is_enabled(&self, options: &TypingOptions<'_>) -> bool {
        options.auto_english && options.deferred_english
    }
    fn try_apply(&self, c: &mut TypingContext<'_, '_>) -> Option<String> {
        let still_deferred = c.looks_english()
            || (c.state.pending_deferred_english && {
                let normalized = orthography::auto_correct_incomplete_horn(
                    &orthography::auto_correct_horn_pair(&c.next, c.options.modern),
                    c.options.modern,
                );
                let next_chars: Vec<char> = normalized.chars().collect();
                let next_v = orthography::nucleus_chars(&next_chars);
                let valid_exact = orthography::can_be_vietnamese_syllable_ext(
                    &normalized,
                    c.options.allow_consonant_zfwj,
                    c.options.quick_start_consonant,
                    c.options.quick_end_consonant,
                ) && orthography::syllable_chars_ext(
                    &next_chars,
                    &next_v,
                    c.options.allow_consonant_zfwj,
                    c.options.quick_start_consonant,
                    c.options.quick_end_consonant,
                ) && orthography::is_exact_nucleus_chars(&next_chars, &next_v);
                let grew = next_chars.len() > c.word_chars.len();
                let gained_vowel_shape = !orthography::has_vowel_shape_mark(&c.word)
                    && orthography::has_vowel_shape_mark(&normalized);
                !(valid_exact && (grew || gained_vowel_shape))
            });
        if !still_deferred
            || !(orthography::has_vietnamese_mark(&c.next) || c.state.pending_deferred_english)
        {
            return None;
        }
        let old = &c.word;
        let mut kept = c.next.clone();
        if c.state.pending_deferred_english
            && viet::tone(old) != 0
            && viet::tone(&kept) == viet::tone(old)
        {
            kept = Self::keep_tone_position(old, &kept);
        }
        c.state.pending_deferred_english = true;
        let deferred_target = if c.state.had_repeat_undo {
            english::choose_english_restore(&c.raw, &c.state.full_raw).to_string()
        } else {
            c.raw.clone()
        };
        c.state.deferred_raw_word = Some(deferred_target);
        let mut expected_append = old.clone();
        expected_append.push(c.typed);
        if kept != expected_append && !c.state.literal {
            c.state.pre_transform_word = Some(old.clone());
            c.state.last_transform_key = Some(c.key);
        } else {
            c.state.pre_transform_word = None;
            c.state.last_transform_key = None;
        }
        c.state.word = kept.clone();
        Some(kept)
    }
}

struct EnglishRevertRule;

impl TypingRule for EnglishRevertRule {
    fn stage(&self) -> RuleStage {
        RuleStage::Resolve
    }
    fn priority(&self) -> i32 {
        200
    }
    fn name(&self) -> &'static str {
        "EnglishRevert"
    }
    fn summary(&self) -> &'static str {
        "An English-looking word is reverted to its raw keys and stays literal until the word ends."
    }
    fn is_enabled(&self, options: &TypingOptions<'_>) -> bool {
        options.auto_english
    }
    fn try_apply(&self, c: &mut TypingContext<'_, '_>) -> Option<String> {
        if !c.looks_english() {
            return None;
        }
        let user_hit = c.options.user_english.is_some_and(|dict| {
            dict.contains(&c.raw) || (c.state.had_repeat_undo && dict.contains(&c.state.full_raw))
        });
        let restored = if c.state.had_repeat_undo {
            english::choose_english_restore(&c.raw, &c.state.full_raw).to_string()
        } else {
            c.raw.clone()
        };
        let recoverable = !user_hit
            && !c.state.had_repeat_undo
            && !c.state.esc_restored
            && orthography::has_vietnamese_mark(&c.next)
            && orthography::can_be_vietnamese_syllable_ext(
                &c.next,
                c.options.allow_consonant_zfwj,
                c.options.quick_start_consonant,
                c.options.quick_end_consonant,
            );
        c.state.english_word = true;
        c.state.literal = true;
        c.state.recoverable_english = recoverable;
        if recoverable {
            c.state.english_revert_raw_len = restored.chars().count();
            c.state.english_revert_syl_len = c.next.chars().count();
            c.state.english_revert_vowel_shape = orthography::has_vowel_shape_mark(&c.next);
        } else {
            c.state.english_revert_raw_len = 0;
            c.state.english_revert_syl_len = 0;
            c.state.english_revert_vowel_shape = false;
        }
        c.state.pre_transform_word = None;
        c.state.last_transform_key = None;
        c.state.pending_deferred_english = false;
        c.state.deferred_raw_word = None;
        c.state.word = restored.clone();
        Some(restored)
    }
}

struct AcceptComposedRule;

impl TypingRule for AcceptComposedRule {
    fn stage(&self) -> RuleStage {
        RuleStage::Resolve
    }
    fn priority(&self) -> i32 {
        0
    }
    fn name(&self) -> &'static str {
        "AcceptComposed"
    }
    fn summary(&self) -> &'static str {
        "The composed word is accepted; the key is remembered for RepeatKeyUndo when it changed the word."
    }
    fn try_apply(&self, c: &mut TypingContext<'_, '_>) -> Option<String> {
        c.state.pending_deferred_english = false;
        c.state.deferred_raw_word = None;
        let mut expected_append = c.word.clone();
        expected_append.push(c.typed);
        if c.next != expected_append && !c.state.literal {
            c.state.pre_transform_word = Some(c.word.clone());
            c.state.last_transform_key = Some(c.key);
        } else {
            c.state.pre_transform_word = None;
            c.state.last_transform_key = None;
        }
        c.state.word = c.next.clone();
        Some(c.next.clone())
    }
}

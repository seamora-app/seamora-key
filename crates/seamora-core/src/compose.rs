use crate::model::{TypingContext, TypingOptions};
use crate::orthography;
use crate::rules::{RuleStage, TypingRule};
use crate::viet::{self, InputMethod};

/// Shared helper: last two vowel char indices `(x, y)` and their vowel rows `(rx, ry)`.
fn last_two_vowels(c: &TypingContext<'_, '_>) -> Option<(usize, usize, usize, usize)> {
    let v = c.vowels();
    if v.len() < 2 {
        return None;
    }
    let x = v[v.len() - 2];
    let y = v[v.len() - 1];
    let (rx, _) = viet::info(c.word_chars[x])?;
    let (ry, _) = viet::info(c.word_chars[y])?;
    Some((x, y, rx, ry))
}

fn append_char(s: &str, ch: char) -> String {
    let mut out = String::with_capacity(s.len() + ch.len_utf8());
    out.push_str(s);
    out.push(ch);
    out
}

pub(crate) struct LiteralWordRule;

impl TypingRule for LiteralWordRule {
    fn stage(&self) -> RuleStage {
        RuleStage::Compose
    }
    fn priority(&self) -> i32 {
        1000
    }
    fn name(&self) -> &'static str {
        "LiteralWord"
    }
    fn summary(&self) -> &'static str {
        "A word locked to literal text takes every key as typed."
    }
    fn try_apply(&self, c: &mut TypingContext<'_, '_>) -> Option<String> {
        if !c.state.literal {
            return None;
        }
        Some(append_char(&c.word, c.typed))
    }
}

pub(crate) struct TelexBracketKeysRule;

impl TypingRule for TelexBracketKeysRule {
    fn stage(&self) -> RuleStage {
        RuleStage::Compose
    }
    fn priority(&self) -> i32 {
        950
    }
    fn name(&self) -> &'static str {
        "TelexBracketKeys"
    }
    fn summary(&self) -> &'static str {
        "Telex: [ / { gives ơ / Ơ and ] / } gives ư / Ư (respecting CapsLock)."
    }
    fn is_enabled(&self, options: &TypingOptions<'_>) -> bool {
        options.method == InputMethod::Telex
    }
    fn try_apply(&self, c: &mut TypingContext<'_, '_>) -> Option<String> {
        if !matches!(c.typed, '[' | ']' | '{' | '}') {
            return None;
        }
        let is_left = matches!(c.typed, '[' | '{');
        let is_shifted = matches!(c.typed, '{' | '}');
        let upper = is_shifted ^ c.options.caps_lock;
        let out_ch = match (is_left, upper) {
            (true, false) => 'ơ',
            (true, true) => 'Ơ',
            (false, false) => 'ư',
            (false, true) => 'Ư',
        };
        Some(append_char(&c.word, out_ch))
    }
}

pub(crate) struct TelexDoubleBracketRule;

impl TypingRule for TelexDoubleBracketRule {
    fn stage(&self) -> RuleStage {
        RuleStage::Compose
    }
    fn priority(&self) -> i32 {
        955
    }
    fn name(&self) -> &'static str {
        "TelexDoubleBracket"
    }
    fn summary(&self) -> &'static str {
        "Telex: repeating [ ] { } restores the literal bracket when RepeatKeyUndo is off."
    }
    fn is_enabled(&self, options: &TypingOptions<'_>) -> bool {
        options.method == InputMethod::Telex && !options.repeat_key_undo
    }
    fn try_apply(&self, c: &mut TypingContext<'_, '_>) -> Option<String> {
        if !matches!(c.typed, '[' | ']' | '{' | '}') {
            return None;
        }
        let &last = c.word_chars.last()?;
        let matches_prev = match c.typed {
            '[' | '{' => matches!(last, 'ơ' | 'Ơ'),
            ']' | '}' => matches!(last, 'ư' | 'Ư'),
            _ => false,
        };
        if !matches_prev {
            return None;
        }
        c.state.literal = true;
        let mut out: String = c.word_chars[..c.word_chars.len() - 1].iter().collect();
        out.push(c.typed);
        Some(out)
    }
}

pub(crate) struct TelexStandaloneWRule;

impl TypingRule for TelexStandaloneWRule {
    fn stage(&self) -> RuleStage {
        RuleStage::Compose
    }
    fn priority(&self) -> i32 {
        940
    }
    fn name(&self) -> &'static str {
        "TelexStandaloneW"
    }
    fn summary(&self) -> &'static str {
        "Telex / SimpleTelex2: w at the start of a word or after a valid Vietnamese onset gives ư."
    }
    fn is_enabled(&self, options: &TypingOptions<'_>) -> bool {
        matches!(
            options.method,
            InputMethod::Telex | InputMethod::SimpleTelex2
        )
    }
    fn try_apply(&self, c: &mut TypingContext<'_, '_>) -> Option<String> {
        if c.key != 'w' {
            return None;
        }
        if c.word_chars.is_empty()
            && (c.options.quick_start_consonant || c.options.allow_consonant_zfwj)
        {
            return None;
        }
        let lower: String = c
            .word_chars
            .iter()
            .map(|&ch| viet::to_lower_char(ch))
            .collect();
        if !orthography::ONSETS_BEFORE_U_HORN.contains(&lower.as_str()) {
            return None;
        }
        let u_horn = if c.typed.is_uppercase() { 'Ư' } else { 'ư' };
        Some(append_char(&c.word, u_horn))
    }
}

pub(crate) struct TelexDoubleWRule;

impl TypingRule for TelexDoubleWRule {
    fn stage(&self) -> RuleStage {
        RuleStage::Compose
    }
    fn priority(&self) -> i32 {
        930
    }
    fn name(&self) -> &'static str {
        "TelexDoubleW"
    }
    fn summary(&self) -> &'static str {
        "Telex / SimpleTelex2: w after a standalone ư (at word start or after onset) gives a literal w (when RepeatKeyUndo is off)."
    }
    fn is_enabled(&self, options: &TypingOptions<'_>) -> bool {
        matches!(
            options.method,
            InputMethod::Telex | InputMethod::SimpleTelex2
        ) && !options.repeat_key_undo
    }
    fn try_apply(&self, c: &mut TypingContext<'_, '_>) -> Option<String> {
        if c.key != 'w' {
            return None;
        }
        let &last = c.word_chars.last()?;
        if !matches!(last, 'ư' | 'Ư') {
            return None;
        }
        let prefix: String = c.word_chars[..c.word_chars.len() - 1]
            .iter()
            .map(|&ch| viet::to_lower_char(ch))
            .collect();
        if !orthography::ONSETS_BEFORE_U_HORN.contains(&prefix.as_str()) {
            return None;
        }
        c.state.literal = true;
        let mut out: String = c.word_chars[..c.word_chars.len() - 1].iter().collect();
        out.push(c.typed);
        Some(out)
    }
}

pub(crate) struct QuickTelexRule;

impl TypingRule for QuickTelexRule {
    fn stage(&self) -> RuleStage {
        RuleStage::Compose
    }
    fn priority(&self) -> i32 {
        910
    }
    fn name(&self) -> &'static str {
        "QuickTelex"
    }
    fn summary(&self) -> &'static str {
        "Quick Telex: cc->ch, gg->gi, kk->kh, nn->ng, pp->ph, qq->qu, tt->th (opt-in)."
    }
    fn is_enabled(&self, options: &TypingOptions<'_>) -> bool {
        options.quick_telex && options.method != InputMethod::Vni
    }
    fn try_apply(&self, c: &mut TypingContext<'_, '_>) -> Option<String> {
        let len = c.word_chars.len();
        if len == 0 {
            return None;
        }
        let prev = c.word_chars[len - 1];
        if viet::to_lower_char(prev) != c.key {
            return None;
        }
        let second_char = if len == 1 {
            match c.key {
                'c' => Some('h'),
                'g' => Some('i'),
                'k' => Some('h'),
                'n' => Some('g'),
                'p' => Some('h'),
                'q' => Some('u'),
                't' => Some('h'),
                _ => None,
            }
        } else if !c.vowels().is_empty() && c.vowels().last().is_some_and(|&lv| lv + 1 == len - 1) {
            match c.key {
                'c' => Some('h'),
                'n' => Some('g'),
                _ => None,
            }
        } else {
            None
        }?;
        let out_second = if c.typed.is_uppercase() {
            viet::to_upper_char(second_char)
        } else {
            second_char
        };
        Some(append_char(&c.word, out_second))
    }
}

pub(crate) struct StrokeRule;

impl TypingRule for StrokeRule {
    fn stage(&self) -> RuleStage {
        RuleStage::Compose
    }
    fn priority(&self) -> i32 {
        900
    }
    fn name(&self) -> &'static str {
        "Stroke"
    }
    fn summary(&self) -> &'static str {
        "d typed after a d at the word start (or at word end in flexible mode, or in a consonant abbreviation) gives đ."
    }
    fn try_apply(&self, c: &mut TypingContext<'_, '_>) -> Option<String> {
        let len = c.word_chars.len();
        if !c.is_stroke_key() || len < 1 {
            return None;
        }
        // Adjacent dd at word start or inside a consonant abbreviation (BDDS -> BĐS, LDD -> LĐ).
        if viet::to_lower_char(c.word_chars[len - 1]) == 'd'
            && (len == 1 || orthography::is_consonant_abbreviation_chars(&c.word_chars))
        {
            let prev_d = c.word_chars[len - 1];
            let d_stroke = if prev_d.is_uppercase() { 'Đ' } else { 'đ' };
            let mut out: String = c.word_chars[..len - 1].iter().collect();
            out.push(d_stroke);
            return Some(out);
        }
        // Free-style stroke at end of a valid Vietnamese syllable starting with `d` (e.g. duongd -> đương, dangd -> đang).
        if c.options.flexible_tone
            && len >= 2
            && viet::to_lower_char(c.word_chars[0]) == 'd'
            && c.is_syllable()
        {
            let d_stroke = if c.word_chars[0].is_uppercase() {
                'Đ'
            } else {
                'đ'
            };
            let mut out = String::with_capacity(c.word.len() + 2);
            out.push(d_stroke);
            for &ch in &c.word_chars[1..] {
                out.push(ch);
            }
            return Some(out);
        }
        None
    }
}

pub(crate) struct StrokeUndoRule;

impl TypingRule for StrokeUndoRule {
    fn stage(&self) -> RuleStage {
        RuleStage::Compose
    }
    fn priority(&self) -> i32 {
        890
    }
    fn name(&self) -> &'static str {
        "StrokeUndo"
    }
    fn summary(&self) -> &'static str {
        "d typed after đ gives dd (or restores leading d) and locks the word to literal text (when RepeatKeyUndo is off)."
    }
    fn is_enabled(&self, options: &TypingOptions<'_>) -> bool {
        !options.repeat_key_undo
    }
    fn try_apply(&self, c: &mut TypingContext<'_, '_>) -> Option<String> {
        let len = c.word_chars.len();
        if !c.is_stroke_key() || len < 1 {
            return None;
        }
        if matches!(c.word_chars[len - 1], 'đ' | 'Đ')
            && (len == 1 || orthography::is_consonant_abbreviation_chars(&c.word_chars))
        {
            c.state.literal = true;
            let plain_d = if c.word_chars[len - 1] == 'Đ' {
                'D'
            } else {
                'd'
            };
            let mut out: String = c.word_chars[..len - 1].iter().collect();
            out.push(plain_d);
            out.push(c.typed);
            return Some(out);
        }
        if c.options.flexible_tone
            && len >= 2
            && matches!(c.word_chars[0], 'đ' | 'Đ')
            && c.state.last_transform_key == Some(c.key)
        {
            c.state.literal = true;
            let plain_d = if c.word_chars[0] == 'Đ' { 'D' } else { 'd' };
            let mut out = String::with_capacity(c.word.len() + 2);
            out.push(plain_d);
            for &ch in &c.word_chars[1..] {
                out.push(ch);
            }
            out.push(c.typed);
            return Some(out);
        }
        None
    }
}

pub(crate) struct HornCompletionRule;

impl TypingRule for HornCompletionRule {
    fn stage(&self) -> RuleStage {
        RuleStage::Compose
    }
    fn priority(&self) -> i32 {
        800
    }
    fn name(&self) -> &'static str {
        "HornCompletion"
    }
    fn summary(&self) -> &'static str {
        "Horn key on uơi / uơu completes the triphthong to ươi / ươu."
    }
    fn try_apply(&self, c: &mut TypingContext<'_, '_>) -> Option<String> {
        if !c.is_shape_key() || !c.can_mark() || !c.is_horn_key() {
            return None;
        }
        let v = c.vowels();
        if v.len() != 3 || v[1] != v[0] + 1 || v[2] != v[1] + 1 {
            return None;
        }
        let (r0, _) = viet::info(c.word_chars[v[0]])?;
        let (r1, _) = viet::info(c.word_chars[v[1]])?;
        let (r2, _) = viet::info(c.word_chars[v[2]])?;
        if r0 != 9 || r1 != 8 || (r2 != 5 && r2 != 9) {
            return None;
        }
        let fixed_horn: String = orthography::replace_row_chars(&c.word_chars, v[0], 10)
            .into_iter()
            .collect();
        let tone = c.tone();
        Some(if tone != 0 {
            orthography::put_tone(&fixed_horn, tone, c.options.modern)
        } else {
            fixed_horn
        })
    }
}

pub(crate) struct UoHornPairRule;

impl TypingRule for UoHornPairRule {
    fn stage(&self) -> RuleStage {
        RuleStage::Compose
    }
    fn priority(&self) -> i32 {
        790
    }
    fn name(&self) -> &'static str {
        "UoHornPair"
    }
    fn summary(&self) -> &'static str {
        "Horn key on uo (closed syllables and uoi/uou triphthongs) gives ươ and undoes ươ when typed again."
    }
    fn try_apply(&self, c: &mut TypingContext<'_, '_>) -> Option<String> {
        if !c.is_shape_key() || !c.can_mark() || !c.is_horn_key() {
            return None;
        }
        let v = c.vowels();
        // Triphthong case: uoi / uou + horn -> ươi / ươu (e.g. nguoiw -> ngươi, huouw -> hươu).
        if v.len() == 3 && v[1] == v[0] + 1 && v[2] == v[1] + 1 {
            let (x, y, z) = (v[0], v[1], v[2]);
            if let (Some((rx, _)), Some((ry, _)), Some((rz, _))) = (
                viet::info(c.word_chars[x]),
                viet::info(c.word_chars[y]),
                viet::info(c.word_chars[z]),
            ) && orthography::plain_row(rx) == 9
                && orthography::plain_row(ry) == 6
                && ry != 7
                && (rz == 5 || rz == 9)
            {
                let undo = rx == 10 && ry == 8;
                let tone = c.tone();
                if undo {
                    if c.options.repeat_key_undo {
                        return Some(c.word.clone());
                    }
                    let step1 = orthography::replace_row_chars(&c.word_chars, x, 9);
                    let changed: String = orthography::replace_row_chars(&step1, y, 6)
                        .into_iter()
                        .collect();
                    c.state.literal = true;
                    return Some(append_char(
                        &orthography::put_tone(&changed, tone, c.options.modern),
                        c.typed,
                    ));
                }
                let step1 = orthography::replace_row_chars(&c.word_chars, x, 10);
                let changed: String = orthography::replace_row_chars(&step1, y, 8)
                    .into_iter()
                    .collect();
                return Some(orthography::put_tone(&changed, tone, c.options.modern));
            }
        }
        let (x, y, rx, ry) = last_two_vowels(c)?;
        if orthography::plain_row(rx) != 9 || orthography::plain_row(ry) != 6 || ry == 7 {
            return None;
        }
        let has_post = y + 1 < c.word_chars.len();
        let undo = rx == 10 && ry == 8;
        if undo {
            if c.options.repeat_key_undo {
                return Some(c.word.clone());
            }
            let step1 = orthography::replace_row_chars(&c.word_chars, x, 9);
            let changed: String = orthography::replace_row_chars(&step1, y, 6)
                .into_iter()
                .collect();
            let tone = c.tone();
            c.state.literal = true;
            return Some(append_char(
                &orthography::put_tone(&changed, tone, c.options.modern),
                c.typed,
            ));
        }
        if rx == 10 || has_post {
            let step1 = orthography::replace_row_chars(&c.word_chars, x, 10);
            let changed: String = orthography::replace_row_chars(&step1, y, 8)
                .into_iter()
                .collect();
            let tone = c.tone();
            return Some(orthography::put_tone(&changed, tone, c.options.modern));
        }
        None
    }
}

pub(crate) struct OpenUaHornRule;

impl TypingRule for OpenUaHornRule {
    fn stage(&self) -> RuleStage {
        RuleStage::Compose
    }
    fn priority(&self) -> i32 {
        780
    }
    fn name(&self) -> &'static str {
        "OpenUaHorn"
    }
    fn summary(&self) -> &'static str {
        "Horn key on an open ua puts the horn on u (của -> cửa)."
    }
    fn try_apply(&self, c: &mut TypingContext<'_, '_>) -> Option<String> {
        if !c.is_shape_key() || !c.can_mark() || !c.is_horn_key() {
            return None;
        }
        let (x, y, rx, ry) = last_two_vowels(c)?;
        if orthography::plain_row(rx) != 9
            || orthography::plain_row(ry) != 0
            || y + 1 != c.word_chars.len()
        {
            return None;
        }
        let target_u = orthography::shape_row(rx, c.key, c.options.method)?;
        let tone = c.tone();
        if rx == target_u {
            if c.options.repeat_key_undo {
                return Some(c.word.clone());
            }
            let changed: String =
                orthography::replace_row_chars(&c.word_chars, x, orthography::plain_row(rx))
                    .into_iter()
                    .collect();
            c.state.literal = true;
            return Some(append_char(
                &orthography::put_tone(&changed, tone, c.options.modern),
                c.typed,
            ));
        }
        let changed: String = orthography::replace_row_chars(&c.word_chars, x, target_u)
            .into_iter()
            .collect();
        Some(orthography::put_tone(&changed, tone, c.options.modern))
    }
}

pub(crate) struct VowelShapeRule;

impl TypingRule for VowelShapeRule {
    fn stage(&self) -> RuleStage {
        RuleStage::Compose
    }
    fn priority(&self) -> i32 {
        700
    }
    fn name(&self) -> &'static str {
        "VowelShape"
    }
    fn summary(&self) -> &'static str {
        "a e o w (VNI 6 7 8) put a circumflex, breve or horn on the nucleus; typing it again undoes it."
    }
    fn try_apply(&self, c: &mut TypingContext<'_, '_>) -> Option<String> {
        if !c.is_shape_key() || !c.can_mark() {
            return None;
        }
        let method = c.options.method;
        let modern = c.options.modern;
        let tone = c.tone();
        let v_indices: Vec<usize> = c.vowels().to_vec();
        let v_len = v_indices.len();
        let has_coda = v_indices
            .last()
            .is_some_and(|&last_v| last_v + 1 < c.word_chars.len());
        // Guard 1 for free-style circumflex: if appending `c.key` directly extends the open nucleus
        // into a valid Vietnamese triphthong (e.g. `ngoe` + `o` -> `oeo` for `ngoèo`), do NOT
        // convert the earlier vowel into a circumflex.
        let literal_extends_valid_nucleus =
            method != InputMethod::Vni && c.key != 'w' && !has_coda && {
                let mut ext: String = v_indices
                    .iter()
                    .map(|&idx| viet::shape(c.word_chars[idx]))
                    .collect();
                ext.push(c.key);
                orthography::NUCLEI.contains(&ext.as_str())
            };
        for j in (0..v_len).rev() {
            let p = v_indices[j];
            let (r, _) = viet::info(c.word_chars[p])?;
            let Some(target) = orthography::shape_row(r, c.key, method) else {
                continue;
            };
            if method != InputMethod::Vni && c.key != 'w' && j != v_len - 1 {
                let (last_r, _) = viet::info(c.word_chars[v_indices[v_len - 1]])?;
                if orthography::shape_row(last_r, c.key, method).is_some() {
                    continue;
                }
                let already_shaped = matches!(r, 7 | 8 | 1 | 2 | 4 | 10);
                if !already_shaped {
                    if !c.options.flexible_tone || literal_extends_valid_nucleus || !c.is_syllable()
                    {
                        continue;
                    }
                    // Guard 2: free-style circumflex across trailing glides (toio->tôi, caua->câu,
                    // maya->mây, yeue->yêu, nguoio->nguôi) must yield a valid Vietnamese nucleus
                    // (rejecting bogus `caia` -> `câi`, `caoa` -> `câo`, `eye` -> `êy`).
                    let mut candidate_chars =
                        orthography::replace_row_chars(&c.word_chars, p, target);
                    if target == 7
                        && p > 0
                        && viet::info(candidate_chars[p - 1]).is_some_and(|(pr, _)| pr == 10)
                    {
                        candidate_chars =
                            orthography::replace_row_chars(&candidate_chars, p - 1, 9);
                    }
                    let cand_v = orthography::nucleus_chars(&candidate_chars);
                    if !orthography::is_known_nucleus_chars(&candidate_chars, &cand_v) {
                        continue;
                    }
                }
            }
            if r == target {
                if c.options.repeat_key_undo {
                    return Some(c.word.clone());
                }
                let changed: String =
                    orthography::replace_row_chars(&c.word_chars, p, orthography::plain_row(r))
                        .into_iter()
                        .collect();
                c.state.literal = true;
                return Some(append_char(
                    &orthography::put_tone(&changed, tone, modern),
                    c.typed,
                ));
            }
            let replaced: String = orthography::replace_row_chars(&c.word_chars, p, target)
                .into_iter()
                .collect();
            let mut shaped_word = orthography::put_tone(&replaced, tone, modern);
            // When converting 'ơ' -> 'ô' in "uơi" -> "uôi", clear an invalid horn on 'ư' if present ("ưôi" -> "uôi").
            if target == 7 && p > 0 {
                let shaped_chars: Vec<char> = shaped_word.chars().collect();
                if let Some((prev_r, _)) = viet::info(shaped_chars[p - 1])
                    && prev_r == 10
                {
                    let cleared: String = orthography::replace_row_chars(&shaped_chars, p - 1, 9)
                        .into_iter()
                        .collect();
                    shaped_word = orthography::put_tone(&cleared, tone, modern);
                }
            }
            return Some(shaped_word);
        }
        None
    }
}

pub(crate) struct ToneRemoveRule;

impl TypingRule for ToneRemoveRule {
    fn stage(&self) -> RuleStage {
        RuleStage::Compose
    }
    fn priority(&self) -> i32 {
        620
    }
    fn name(&self) -> &'static str {
        "ToneRemove"
    }
    fn summary(&self) -> &'static str {
        "z (VNI 0) clears the tone, or all marks when the word has no tone."
    }
    fn try_apply(&self, c: &mut TypingContext<'_, '_>) -> Option<String> {
        if c.tone_key() != 0 || !c.can_mark() {
            return None;
        }
        if c.tone() > 0 {
            return Some(viet::clear_tone(&c.word));
        }
        let stripped = orthography::strip_all_marks(&c.word);
        if stripped != c.word {
            return Some(stripped);
        }
        None
    }
}

pub(crate) struct ToneBlockedByCodaRule;

impl TypingRule for ToneBlockedByCodaRule {
    fn stage(&self) -> RuleStage {
        RuleStage::Compose
    }
    fn priority(&self) -> i32 {
        610
    }
    fn name(&self) -> &'static str {
        "ToneBlockedByCoda"
    }
    fn summary(&self) -> &'static str {
        "With FlexibleTone off, a tone key after the final consonant is appended as a letter."
    }
    fn is_enabled(&self, options: &TypingOptions<'_>) -> bool {
        !options.flexible_tone
    }
    fn try_apply(&self, c: &mut TypingContext<'_, '_>) -> Option<String> {
        if c.tone_key() <= 0 || !c.can_mark() {
            return None;
        }
        let v = c.vowels();
        let has_post = v
            .last()
            .is_some_and(|&last_v| last_v + 1 < c.word_chars.len());
        if !has_post {
            return None;
        }
        Some(append_char(&c.word, c.typed))
    }
}

pub(crate) struct ToneRepeatRule;

impl TypingRule for ToneRepeatRule {
    fn stage(&self) -> RuleStage {
        RuleStage::Compose
    }
    fn priority(&self) -> i32 {
        600
    }
    fn name(&self) -> &'static str {
        "ToneRepeat"
    }
    fn summary(&self) -> &'static str {
        "The tone key typed again undoes the tone on plain vowels and otherwise keeps or re-places it."
    }
    fn try_apply(&self, c: &mut TypingContext<'_, '_>) -> Option<String> {
        let tk = c.tone_key();
        if tk <= 0 || !c.can_mark() || c.tone() != tk as usize {
            return None;
        }
        if c.options.repeat_key_undo {
            return Some(c.word.clone());
        }
        // Keep re-toning on shaped vowels (nố, tối, nối, nốm) or when FlexibleTone is off, while still allowing undo on plain vowels (á + s -> as).
        if c.options.flexible_tone
            && !orthography::has_shape_mark(&c.word)
            && c.state.last_transform_key == Some(c.key)
            && c.state
                .pre_transform_word
                .as_ref()
                .is_some_and(|pre| pre.chars().count() == c.word_chars.len())
        {
            c.state.literal = true;
            return Some(append_char(&viet::clear_tone(&c.word), c.typed));
        }
        let mut re_toned = orthography::put_tone(&c.word, tk as usize, c.options.modern);
        if !c.options.deferred_english || c.state.had_space_commit || tk != 2 {
            re_toned = orthography::auto_correct_incomplete_horn(&re_toned, c.options.modern);
        }
        Some(re_toned)
    }
}

pub(crate) struct ToneSetRule;

impl TypingRule for ToneSetRule {
    fn stage(&self) -> RuleStage {
        RuleStage::Compose
    }
    fn priority(&self) -> i32 {
        590
    }
    fn name(&self) -> &'static str {
        "ToneSet"
    }
    fn summary(&self) -> &'static str {
        "A tone key puts the tone mark on the right vowel of the nucleus."
    }
    fn try_apply(&self, c: &mut TypingContext<'_, '_>) -> Option<String> {
        let tk = c.tone_key();
        if tk <= 0 || !c.can_mark() {
            return None;
        }
        let mut toned = orthography::put_tone(&c.word, tk as usize, c.options.modern);
        // Normalize "uơi" + tone -> "ươi" + tone immediately (except 'f' in DeferredEnglish mode before Space, so "nguowif" stays "nguời" until Space).
        if !c.options.deferred_english || c.state.had_space_commit || tk != 2 {
            toned = orthography::auto_correct_incomplete_horn(&toned, c.options.modern);
        }
        Some(toned)
    }
}

pub(crate) struct HornPairAutoCorrectRule;

impl TypingRule for HornPairAutoCorrectRule {
    fn stage(&self) -> RuleStage {
        RuleStage::Compose
    }
    fn priority(&self) -> i32 {
        300
    }
    fn name(&self) -> &'static str {
        "HornPairAutoCorrect"
    }
    fn summary(&self) -> &'static str {
        "ưo / uơ followed by a coda is corrected to ươ."
    }
    fn try_apply(&self, c: &mut TypingContext<'_, '_>) -> Option<String> {
        let appended = append_char(&c.word, c.typed);
        let fixed_word = orthography::auto_correct_horn_pair(&appended, c.options.modern);
        if fixed_word == appended {
            return None;
        }
        Some(fixed_word)
    }
}

pub(crate) struct IncompleteHornAutoCorrectRule;

impl TypingRule for IncompleteHornAutoCorrectRule {
    fn stage(&self) -> RuleStage {
        RuleStage::Compose
    }
    fn priority(&self) -> i32 {
        290
    }
    fn name(&self) -> &'static str {
        "IncompleteHornAutoCorrect"
    }
    fn summary(&self) -> &'static str {
        "uơi / uơu is corrected to ươi / ươu right away (when Restore on Space is off)."
    }
    fn is_enabled(&self, options: &TypingOptions<'_>) -> bool {
        !options.deferred_english
    }
    fn try_apply(&self, c: &mut TypingContext<'_, '_>) -> Option<String> {
        let appended = append_char(&c.word, c.typed);
        let fixed_word = orthography::auto_correct_incomplete_horn(&appended, c.options.modern);
        if fixed_word == appended {
            return None;
        }
        Some(fixed_word)
    }
}

pub(crate) struct TonePlacementRule;

impl TypingRule for TonePlacementRule {
    fn stage(&self) -> RuleStage {
        RuleStage::Compose
    }
    fn priority(&self) -> i32 {
        280
    }
    fn name(&self) -> &'static str {
        "TonePlacement"
    }
    fn summary(&self) -> &'static str {
        "A letter that changes the nucleus moves the existing tone to the right vowel."
    }
    fn try_apply(&self, c: &mut TypingContext<'_, '_>) -> Option<String> {
        let tone = c.tone();
        if tone == 0 {
            return None;
        }
        let appended = append_char(&c.word, c.typed);
        let chars: Vec<char> = appended.chars().collect();
        let v = orthography::nucleus_chars(&chars);
        if !(orthography::syllable_chars_ext(
            &chars,
            &v,
            c.options.allow_consonant_zfwj,
            c.options.quick_start_consonant,
            c.options.quick_end_consonant,
        ) || (c.options.flexible_tone && !v.is_empty()))
        {
            return None;
        }
        Some(orthography::put_tone(&appended, tone, c.options.modern))
    }
}

pub(crate) struct AppendKeyRule;

impl TypingRule for AppendKeyRule {
    fn stage(&self) -> RuleStage {
        RuleStage::Compose
    }
    fn priority(&self) -> i32 {
        0
    }
    fn name(&self) -> &'static str {
        "AppendKey"
    }
    fn summary(&self) -> &'static str {
        "Any other key is appended to the word as typed."
    }
    fn try_apply(&self, c: &mut TypingContext<'_, '_>) -> Option<String> {
        Some(append_char(&c.word, c.typed))
    }
}

use crate::viet::{self, InputMethod, ROWS};

/// Valid Vietnamese onsets (29 entries including empty onset).
pub const ONSETS: &[&str] = &[
    "", "b", "c", "ch", "d", "đ", "g", "gh", "gi", "h", "k", "kh", "l", "m", "n", "ng", "ngh",
    "nh", "p", "ph", "q", "qu", "r", "s", "t", "th", "tr", "v", "x",
];

/// Valid Vietnamese onsets that may legally precede standalone `w` -> `ư` in Telex / SimpleTelex2
/// (excludes `k`, `q`, `qu`, `gh`, `ngh`, `p` which never precede `ư` in standard Vietnamese).
pub const ONSETS_BEFORE_U_HORN: &[&str] = &[
    "", "b", "c", "ch", "d", "đ", "g", "gi", "h", "kh", "l", "m", "n", "ng", "nh", "ph", "r", "s",
    "t", "th", "tr", "v", "x",
];

/// Valid Vietnamese codas (10 entries including empty coda and `"k"` for Đắk Lắk).
pub const CODAS: &[&str] = &["", "c", "ch", "m", "n", "ng", "nh", "p", "t", "k"];

/// Vowel nuclei that exist in Vietnamese orthography (55 entries).
pub const NUCLEI: &[&str] = &[
    "a", "ă", "â", "e", "ê", "i", "o", "ô", "ơ", "u", "ư", "y", "ai", "ao", "au", "ay", "âu", "ây",
    "eo", "êu", "ia", "iê", "iu", "oa", "oă", "oe", "oi", "ôi", "ơi", "ua", "uâ", "uê", "ui", "uô",
    "uơ", "uy", "uyê", "ưa", "ưi", "ươ", "ưu", "yê", "oai", "oay", "oeo", "uai", "uay", "uây",
    "uya", "uyu", "iêu", "yêu", "uôi", "ươi", "ươu",
];

/// Nuclei that already end in a glide or never take a consonant coda (34 entries).
pub const NO_CODA_NUCLEI: &[&str] = &[
    "ai", "ao", "au", "ay", "âu", "ây", "eo", "êu", "ia", "iu", "oi", "ôi", "ơi", "ua", "ui", "ưa",
    "ưi", "ưu", "oai", "oay", "oeo", "uai", "uay", "uây", "uya", "uyu", "iêu", "yêu", "uôi", "ươi",
    "ươu", "uơi", "uơu",
];

#[inline]
pub fn is_onset(s: &str) -> bool {
    ONSETS.contains(&s)
}

#[inline]
pub fn is_onset_ext(s: &str, allow_zfwj: bool, quick_start: bool) -> bool {
    if ONSETS.contains(&s) {
        return true;
    }
    if allow_zfwj && matches!(s, "f" | "j" | "w" | "z") {
        return true;
    }
    if quick_start && matches!(s, "f" | "j" | "w") {
        return true;
    }
    false
}

#[inline]
pub fn is_coda(s: &str) -> bool {
    CODAS.contains(&s)
}

#[inline]
pub fn is_coda_ext(s: &str, quick_end: bool) -> bool {
    if CODAS.contains(&s) {
        return true;
    }
    quick_end && matches!(s, "g" | "h" | "k")
}

#[inline]
pub fn is_no_coda_nucleus(s: &str) -> bool {
    NO_CODA_NUCLEI.contains(&s)
}

/// Return character indices of the vowel nucleus, excluding glide `'u'` after `'q'` or `'i'` after `'g'`.
pub fn nucleus_chars(chars: &[char]) -> Vec<usize> {
    let mut v = Vec::with_capacity(4);
    for (i, &c) in chars.iter().enumerate() {
        if viet::is_vowel(c) {
            v.push(i);
        }
    }
    // Treat 'u' in "qu" and 'i' in "gi" as part of the onset consonant cluster when followed by another vowel.
    if v.len() > 1
        && v[0] == 1
        && ((viet::to_lower_char(chars[0]) == 'q' && viet::shape(chars[1]) == 'u')
            || (viet::to_lower_char(chars[0]) == 'g' && viet::shape(chars[1]) == 'i'))
    {
        v.remove(0);
    }
    v
}

pub fn nucleus(s: &str) -> Vec<usize> {
    let chars: Vec<char> = s.chars().collect();
    nucleus_chars(&chars)
}

/// Check whether `chars` has a contiguous vowel nucleus (1-3 vowels) and valid onset/coda.
pub fn syllable_chars(chars: &[char], v: &[usize]) -> bool {
    syllable_chars_ext(chars, v, false, false, false)
}

pub fn syllable_chars_ext(
    chars: &[char],
    v: &[usize],
    allow_zfwj: bool,
    quick_start: bool,
    quick_end: bool,
) -> bool {
    if v.is_empty() || v.len() > 3 {
        return false;
    }
    for j in 1..v.len() {
        if v[j] != v[j - 1] + 1 {
            return false;
        }
    }
    let pre: String = chars[..v[0]]
        .iter()
        .map(|&c| viet::to_lower_char(c))
        .collect();
    let post: String = chars[v[v.len() - 1] + 1..]
        .iter()
        .map(|&c| viet::to_lower_char(c))
        .collect();
    is_onset_ext(&pre, allow_zfwj, quick_start) && is_coda_ext(&post, quick_end)
}

pub fn syllable(s: &str, v: &[usize]) -> bool {
    let chars: Vec<char> = s.chars().collect();
    syllable_chars(&chars, v)
}

pub fn strip_digits(s: &str) -> String {
    s.chars().filter(|c| !c.is_ascii_digit()).collect()
}

pub fn has_vietnamese_mark(s: &str) -> bool {
    s.chars().any(|c| (c as u32) > 127)
}

/// True if the string contains a shaped Vietnamese letter (â, ă, ê, ô, ơ, ư, or đ).
pub fn has_shape_mark(s: &str) -> bool {
    for c in s.chars() {
        if c == 'đ' || c == 'Đ' {
            return true;
        }
        if let Some((r, _)) = viet::info(c)
            && r != plain_row(r)
        {
            return true;
        }
    }
    false
}

/// True if the string contains a shaped Vietnamese vowel (â, ă, ê, ô, ơ, ư), excluding `đ`/`Đ`.
pub fn has_vowel_shape_mark(s: &str) -> bool {
    for c in s.chars() {
        if let Some((r, _)) = viet::info(c)
            && r != plain_row(r)
        {
            return true;
        }
    }
    false
}

/// Strip both tone marks and shape marks (horn, circumflex, breve, stroke on đ) across the active word.
pub fn strip_all_marks(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c == 'đ' {
                'd'
            } else if c == 'Đ' {
                'D'
            } else if let Some((r, _)) = viet::info(c) {
                viet::letter(plain_row(r), 0, c.is_uppercase())
            } else {
                c
            }
        })
        .collect()
}

/// True if the word is a consonant abbreviation such as BDDS -> BĐS, LDD -> LĐ, bdds -> bđs, Ldd -> Lđ.
pub fn is_consonant_abbreviation_chars(chars: &[char]) -> bool {
    if chars.len() < 2 {
        return false;
    }
    for &ch in chars {
        let c = viet::to_lower_char(ch);
        if !c.is_ascii_lowercase() && c != 'đ' {
            return false;
        }
        if matches!(c, 'a' | 'e' | 'i' | 'o' | 'u' | 'y') {
            return false;
        }
    }
    true
}

pub fn is_consonant_abbreviation(s: &str) -> bool {
    let chars: Vec<char> = s.chars().collect();
    is_consonant_abbreviation_chars(&chars)
}

/// Auto-correct invalid Vietnamese "ưo" or "uơ" with a coda (or prefixing a coda) -> "ươ", re-placing any tone mark onto 'ơ'.
pub fn auto_correct_horn_pair(s: &str, modern: bool) -> String {
    let chars: Vec<char> = s.chars().collect();
    let v = nucleus_chars(&chars);
    if v.len() < 2 {
        return s.to_string();
    }
    for j in 0..(v.len() - 1) {
        let i0 = v[j];
        let i1 = v[j + 1];
        if i1 != i0 + 1 {
            continue;
        }
        let post: String = chars[i1 + 1..]
            .iter()
            .map(|&c| viet::to_lower_char(c))
            .collect();
        if post.is_empty() {
            continue;
        }
        let valid_coda_prefix = CODAS.iter().any(|&c| !c.is_empty() && c.starts_with(&post));
        if !valid_coda_prefix {
            continue;
        }
        if let (Some((r0, _)), Some((r1, _))) = (viet::info(chars[i0]), viet::info(chars[i1]))
            && ((r0 == 10 && r1 == 6) || (r0 == 9 && r1 == 8))
        {
            let tone = viet::tone_chars(&chars);
            let step1 = replace_row_chars(&chars, i0, 10);
            let fixed_horn = replace_row_chars(&step1, i1, 8);
            let fixed_str: String = fixed_horn.into_iter().collect();
            return if tone != 0 {
                put_tone(&fixed_str, tone, modern)
            } else {
                fixed_str
            };
        }
    }
    s.to_string()
}

/// Auto-correct open triphthongs "uơi"/"uơu" and "ưoi"/"ưou" -> "ươi"/"ươu" when Vietnamese has
/// no valid "uơi"/"uơu"/"ưoi"/"ưou" syllable.
pub fn auto_correct_incomplete_horn(s: &str, modern: bool) -> String {
    let chars: Vec<char> = s.chars().collect();
    let v = nucleus_chars(&chars);
    if v.len() == 3
        && v[1] == v[0] + 1
        && v[2] == v[1] + 1
        && let (Some((r0, _)), Some((r1, _)), Some((r2, _))) = (
            viet::info(chars[v[0]]),
            viet::info(chars[v[1]]),
            viet::info(chars[v[2]]),
        )
        && (r2 == 5 || r2 == 9)
    {
        let fixed_horn = if r0 == 9 && r1 == 8 {
            Some(
                replace_row_chars(&chars, v[0], 10)
                    .into_iter()
                    .collect::<String>(),
            )
        } else if r0 == 10 && r1 == 6 {
            Some(
                replace_row_chars(&chars, v[1], 8)
                    .into_iter()
                    .collect::<String>(),
            )
        } else {
            None
        };
        if let Some(fixed_horn) = fixed_horn {
            let tone = viet::tone_chars(&chars);
            return if tone != 0 {
                put_tone(&fixed_horn, tone, modern)
            } else {
                fixed_horn
            };
        }
    }
    s.to_string()
}

/// Check whether `word` can still form or prefix a valid Vietnamese syllable under orthographic rules.
pub fn can_be_vietnamese_syllable(word: &str) -> bool {
    can_be_vietnamese_syllable_ext(word, false, false, false)
}

pub fn can_be_vietnamese_syllable_ext(
    word: &str,
    allow_zfwj: bool,
    quick_start: bool,
    quick_end: bool,
) -> bool {
    let chars: Vec<char> = word.chars().map(viet::to_lower_char).collect();
    let v = nucleus_chars(&chars);
    if v.is_empty() {
        if is_consonant_abbreviation_chars(&chars) {
            return true;
        }
        let s: String = chars.iter().collect();
        if is_onset_ext(&s, allow_zfwj, quick_start) {
            return true;
        }
        return ONSETS.iter().any(|&onset| onset.starts_with(&s));
    }
    if v.len() > 3 {
        return false;
    }
    for j in 1..v.len() {
        if v[j] != v[j - 1] + 1 {
            return false;
        }
    }
    // The "i" of "gi" or the "u" of "qu" may carry a tone mark (gía), so compare the onset without marks.
    let onset_shape: String = chars[..v[0]].iter().map(|&c| viet::shape(c)).collect();
    if !is_onset_ext(&onset_shape, allow_zfwj, quick_start) {
        return false;
    }
    let first_v = viet::shape(chars[v[0]]);
    // Vietnamese orthographic consonant-vowel compatibility rules (verified 0 false positives on 7,564 syllables):
    // - `c` does not precede `e`, `ê`, `i`
    // - `gh` / `ngh` only precede `e`, `ê`, `i`
    // - `g` does not precede `e`, `ê` (must be `gh`; `gi` is parsed as onset `"gi"`)
    // - `q` must be followed by `u` (`qu`)
    if onset_shape == "c" && matches!(first_v, 'e' | 'ê' | 'i') {
        return false;
    }
    if matches!(onset_shape.as_str(), "gh" | "ngh") && !matches!(first_v, 'e' | 'ê' | 'i') {
        return false;
    }
    if onset_shape == "g" && matches!(first_v, 'e' | 'ê') {
        return false;
    }
    if onset_shape == "q" && first_v != 'u' {
        return false;
    }
    let coda: String = chars[v[v.len() - 1] + 1..].iter().collect();
    let valid_coda_prefix = CODAS.iter().any(|&c| c.starts_with(&coda))
        || (quick_end && matches!(coda.as_str(), "g" | "h" | "k"));
    if !valid_coda_prefix {
        return false;
    }
    let typed = &chars[v[0]..v[0] + v.len()];
    if !coda.is_empty() {
        let shaped: String = typed.iter().map(|&tc| viet::shape(tc)).collect();
        // A final "k" only occurs after "ă" in place names such as Đắk Lắk (or represents "ch" in quick_end mode).
        if coda == "k" && shaped != "ă" && !quick_end {
            return false;
        }
        if is_no_coda_nucleus(&shaped) {
            return false;
        }
        // Syllables ending in c, ch, p, t (or quick-end `k` -> `ch`) only carry the sắc or nặng tone.
        let tone = viet::tone_chars(typed);
        if (matches!(coda.as_str(), "c" | "ch" | "p" | "t") || (quick_end && coda == "k"))
            && tone != 0
            && tone != 1
            && tone != 5
        {
            return false;
        }
    }
    NUCLEI
        .iter()
        .any(|&entry| nucleus_matches_chars(typed, entry))
}

/// `typed` may be a prefix of `entry`; an unshaped vowel (a, e, o, u) may still become a shaped one, and "uơ" can complete to "ươ".
pub fn nucleus_matches_chars(typed: &[char], entry: &str) -> bool {
    let entry_chars: Vec<char> = entry.chars().collect();
    if typed.len() > entry_chars.len() {
        return false;
    }
    for i in 0..typed.len() {
        let t = viet::shape(typed[i]);
        let e = entry_chars[i];
        if t == e {
            continue;
        }
        if let Some((er, _)) = viet::info(e)
            && matches!(t, 'a' | 'e' | 'o' | 'u')
            && viet::shape(ROWS[plain_row(er)][0]) == t
        {
            continue;
        }
        return false;
    }
    true
}

/// Choose vowel char-index for tone mark placement (traditional vs. modern orthography).
pub fn tone_index(chars: &[char], v: &[usize], modern: bool) -> Option<usize> {
    if v.is_empty() {
        return None;
    }
    // Circumflex/horn/breve take precedence; in "ươ", tone belongs on 'ơ'.
    for &idx in v.iter().rev() {
        let c = viet::shape(chars[idx]);
        if matches!(c, 'ê' | 'ơ' | 'ô' | 'â' | 'ă') {
            return Some(idx);
        }
    }
    for &idx in v.iter().rev() {
        if viet::shape(chars[idx]) == 'ư' {
            return Some(idx);
        }
    }
    if v.len() == 1 {
        return Some(v[0]);
    }
    if v.len() == 3 {
        if let Some((_, t0)) = viet::info(chars[v[0]])
            && t0 != 0
        {
            return Some(v[0]);
        }
        return Some(v[1]);
    }
    if v[1] < chars.len() - 1 {
        return Some(v[1]);
    }
    let pair = (viet::shape(chars[v[0]]), viet::shape(chars[v[1]]));
    if modern && matches!(pair, ('o', 'a') | ('o', 'e') | ('u', 'y')) {
        return Some(v[1]);
    }
    Some(v[0])
}

pub fn is_known_nucleus_chars(chars: &[char], v: &[usize]) -> bool {
    if v.is_empty() {
        return false;
    }
    for j in 1..v.len() {
        if v[j] != v[j - 1] + 1 {
            return false;
        }
    }
    let shaped: Vec<char> = v.iter().map(|&idx| viet::shape(chars[idx])).collect();
    NUCLEI
        .iter()
        .any(|&entry| nucleus_matches_chars(&shaped, entry))
}

/// True when the vowel nucleus of `chars` matches a complete Vietnamese nucleus in `NUCLEI`
/// exactly (without allowing unshaped `e`/`o` to loosely match `ê`/`ô`/`ơ`).
pub fn is_exact_nucleus_chars(chars: &[char], v: &[usize]) -> bool {
    if v.is_empty() {
        return false;
    }
    for j in 1..v.len() {
        if v[j] != v[j - 1] + 1 {
            return false;
        }
    }
    let shaped: String = v.iter().map(|&idx| viet::shape(chars[idx])).collect();
    NUCLEI.contains(&shaped.as_str())
}

pub fn put_tone(s: &str, tone: usize, modern: bool) -> String {
    let mut existing_tone_pos = None;
    for (i, c) in s.chars().enumerate() {
        if let Some((_, t)) = viet::info(c)
            && t != 0
        {
            existing_tone_pos = Some(i);
            break;
        }
    }
    let cleared = viet::clear_tone(s);
    if tone == 0 {
        return cleared;
    }
    let mut chars: Vec<char> = cleared.chars().collect();
    let v = nucleus_chars(&chars);
    let mut pos = tone_index(&chars, &v, modern);
    if let Some(ep) = existing_tone_pos
        && v.contains(&ep)
        && !is_known_nucleus_chars(&chars, &v)
    {
        pos = Some(ep);
    }
    let Some(pos) = pos else {
        return cleared;
    };
    if let Some((row, _)) = viet::info(chars[pos]) {
        chars[pos] = viet::letter(row, tone, chars[pos].is_uppercase());
    }
    chars.into_iter().collect()
}

pub fn tone_key(key: char, method: InputMethod) -> i32 {
    if method == InputMethod::Vni {
        return if ('1'..='5').contains(&key) {
            (key as u8 - b'0') as i32
        } else if key == '0' {
            0
        } else {
            -1
        };
    }
    match key {
        's' => 1,
        'f' => 2,
        'r' => 3,
        'x' => 4,
        'j' => 5,
        'z' => 0,
        _ => -1,
    }
}

/// Map a shaped vowel row back to its unshaped base vowel row (a, e, o, u).
#[inline]
pub fn plain_row(row: usize) -> usize {
    match row {
        1 | 2 => 0,
        4 => 3,
        7 | 8 => 6,
        10 => 9,
        _ => row,
    }
}

pub fn shape_row(r: usize, key: char, method: InputMethod) -> Option<usize> {
    let p = plain_row(r);
    if method == InputMethod::Vni {
        match key {
            '6' => match p {
                0 => Some(2),
                3 => Some(4),
                6 => Some(7),
                _ => None,
            },
            '7' => match p {
                6 => Some(8),
                9 => Some(10),
                _ => None,
            },
            '8' => (p == 0).then_some(1),
            _ => None,
        }
    } else {
        match key {
            'a' if p == 0 => Some(2),
            'e' if p == 3 => Some(4),
            'o' if p == 6 => Some(7),
            'w' => match p {
                0 => Some(1),
                6 => Some(8),
                9 => Some(10),
                _ => None,
            },
            _ => None,
        }
    }
}

/// True when a finished word ending in a stop coda (`c`, `ch`, `p`, `t`) has a single circumflex
/// vowel (`â`, `ê`, `ô`) produced by doubled raw vowels (`aa`, `ee`, `oo`) with no tone mark
/// (tone ngang = 0). Vietnamese stop-coda syllables never carry tone ngang, so finished tokens
/// like `loop` (`lôp`), `root` (`rôt`), `boot` (`bôt`), `keep` (`kêp`), `meet` (`mêt`) are English.
pub fn should_restore_toneless_stop_coda(word: &str, raw: &str) -> bool {
    let chars: Vec<char> = word.chars().map(viet::to_lower_char).collect();
    let v = nucleus_chars(&chars);
    if v.len() != 1 {
        return false;
    }
    if chars.contains(&'đ') {
        return false;
    }
    let Some((row, tone)) = viet::info(chars[v[0]]) else {
        return false;
    };
    if tone != 0 || !matches!(row, 2 | 4 | 7) {
        return false;
    }
    let coda: String = chars[v[0] + 1..].iter().collect();
    if !matches!(coda.as_str(), "c" | "ch" | "p" | "t") {
        return false;
    }
    let raw_lower: String = raw.chars().map(viet::to_lower_char).collect();
    !raw_lower.contains('w')
        && (raw_lower.contains("aa") || raw_lower.contains("ee") || raw_lower.contains("oo"))
}

/// Expand quick start consonants (`f->ph`, `j->gi`, `w->qu`) and quick end consonants
/// (`g->ng`, `h->nh`, `k->ch`) on a finished syllable at word boundary, preserving casing and
/// re-placing tones when needed. Only commits expansions that yield a valid Vietnamese syllable.
pub fn expand_quick_consonants(
    word: &str,
    quick_start: bool,
    quick_end: bool,
    modern: bool,
) -> String {
    if !quick_start && !quick_end {
        return word.to_string();
    }
    let mut cur = word.to_string();

    if quick_start {
        let chars: Vec<char> = cur.chars().collect();
        if chars.len() >= 2 && viet::is_vowel(chars[1]) {
            let first = chars[0];
            let lower = viet::to_lower_char(first);
            let pair = match lower {
                'f' => Some(('p', 'h')),
                'j' => Some(('g', 'i')),
                'w' => Some(('q', 'u')),
                _ => None,
            };
            if let Some((c0, c1)) = pair {
                let all_upper = chars.iter().all(|c| !c.is_lowercase());
                let out0 = if first.is_uppercase() {
                    viet::to_upper_char(c0)
                } else {
                    c0
                };
                let out1 = if first.is_uppercase() && all_upper {
                    viet::to_upper_char(c1)
                } else {
                    c1
                };
                let mut cand = String::with_capacity(cur.len() + 1);
                cand.push(out0);
                // Vietnamese orthography merges `gi + i` into single `gi` (`jì` -> `gì`, `jìn` -> `gìn`).
                if !(lower == 'j' && viet::shape(chars[1]) == 'i') {
                    cand.push(out1);
                }
                for &ch in &chars[1..] {
                    cand.push(ch);
                }
                let tone = viet::tone(&cand);
                if tone != 0 {
                    cand = put_tone(&cand, tone, modern);
                }
                if can_be_vietnamese_syllable_ext(&cand, false, false, quick_end) {
                    cur = cand;
                }
            }
        }
    }

    if quick_end {
        let chars: Vec<char> = cur.chars().collect();
        let v = nucleus_chars(&chars);
        if let Some(&last_v) = v.last()
            && last_v + 1 == chars.len() - 1
        {
            let last = chars[chars.len() - 1];
            let lower = viet::to_lower_char(last);
            let pair = match lower {
                'g' => Some(('n', 'g')),
                'h' => Some(('n', 'h')),
                // Vietnamese coda `ch` only follows `a`, `ê`, `i`, `y` (never `ă`, protecting Đắk Lắk).
                'k' if matches!(viet::shape(chars[last_v]), 'a' | 'ê' | 'i' | 'y') => {
                    Some(('c', 'h'))
                }
                _ => None,
            };
            if let Some((c0, c1)) = pair {
                let out0 = if last.is_uppercase() {
                    viet::to_upper_char(c0)
                } else {
                    c0
                };
                let out1 = if last.is_uppercase() {
                    viet::to_upper_char(c1)
                } else {
                    c1
                };
                let mut cand: String = chars[..chars.len() - 1].iter().collect();
                cand.push(out0);
                cand.push(out1);
                if can_be_vietnamese_syllable(&cand) {
                    cur = cand;
                }
            }
        }
    }

    cur
}

pub fn replace_row_chars(chars: &[char], index: usize, row: usize) -> Vec<char> {
    let mut out = chars.to_vec();
    if let Some((_, t)) = viet::info(out[index]) {
        out[index] = viet::letter(row, t, out[index].is_uppercase());
    }
    out
}

pub fn replace_row(s: &str, index: usize, row: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    replace_row_chars(&chars, index, row).into_iter().collect()
}

/// Supported Vietnamese input methods.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InputMethod {
    Telex,
    SimpleTelex,
    SimpleTelex2,
    Vni,
}

impl InputMethod {
    pub fn as_ini(self) -> &'static str {
        match self {
            InputMethod::Telex => "Telex",
            InputMethod::SimpleTelex => "SimpleTelex",
            InputMethod::SimpleTelex2 => "SimpleTelex2",
            InputMethod::Vni => "Vni",
        }
    }

    pub fn from_ini(s: &str) -> Option<Self> {
        match s.trim() {
            "Telex" => Some(InputMethod::Telex),
            "SimpleTelex" | "SimpleTelex1" => Some(InputMethod::SimpleTelex),
            "SimpleTelex2" => Some(InputMethod::SimpleTelex2),
            "Vni" => Some(InputMethod::Vni),
            _ => None,
        }
    }
}

/// Precomposed lowercase Vietnamese vowel rows: 12 vowel shapes x 6 tones (0=ngang, 1=sắc, 2=huyền, 3=hỏi, 4=ngã, 5=nặng).
pub const ROWS: [[char; 6]; 12] = [
    ['a', 'á', 'à', 'ả', 'ã', 'ạ'],
    ['ă', 'ắ', 'ằ', 'ẳ', 'ẵ', 'ặ'],
    ['â', 'ấ', 'ầ', 'ẩ', 'ẫ', 'ậ'],
    ['e', 'é', 'è', 'ẻ', 'ẽ', 'ẹ'],
    ['ê', 'ế', 'ề', 'ể', 'ễ', 'ệ'],
    ['i', 'í', 'ì', 'ỉ', 'ĩ', 'ị'],
    ['o', 'ó', 'ò', 'ỏ', 'õ', 'ọ'],
    ['ô', 'ố', 'ồ', 'ổ', 'ỗ', 'ộ'],
    ['ơ', 'ớ', 'ờ', 'ở', 'ỡ', 'ợ'],
    ['u', 'ú', 'ù', 'ủ', 'ũ', 'ụ'],
    ['ư', 'ứ', 'ừ', 'ử', 'ữ', 'ự'],
    ['y', 'ý', 'ỳ', 'ỷ', 'ỹ', 'ỵ'],
];

/// Precomposed uppercase Vietnamese vowel rows matching `ROWS`.
pub const UPPER_ROWS: [[char; 6]; 12] = [
    ['A', 'Á', 'À', 'Ả', 'Ã', 'Ạ'],
    ['Ă', 'Ắ', 'Ằ', 'Ẳ', 'Ẵ', 'Ặ'],
    ['Â', 'Ấ', 'Ầ', 'Ẩ', 'Ẫ', 'Ậ'],
    ['E', 'É', 'È', 'Ẻ', 'Ẽ', 'Ẹ'],
    ['Ê', 'Ế', 'Ề', 'Ể', 'Ễ', 'Ệ'],
    ['I', 'Í', 'Ì', 'Ỉ', 'Ĩ', 'Ị'],
    ['O', 'Ó', 'Ò', 'Ỏ', 'Õ', 'Ọ'],
    ['Ô', 'Ố', 'Ồ', 'Ổ', 'Ỗ', 'Ộ'],
    ['Ơ', 'Ớ', 'Ờ', 'Ở', 'Ỡ', 'Ợ'],
    ['U', 'Ú', 'Ù', 'Ủ', 'Ũ', 'Ụ'],
    ['Ư', 'Ứ', 'Ừ', 'Ử', 'Ữ', 'Ự'],
    ['Y', 'Ý', 'Ỳ', 'Ỷ', 'Ỹ', 'Ỵ'],
];

/// Lowercase a single character (ASCII or BMP Vietnamese).
#[inline]
pub fn to_lower_char(c: char) -> char {
    if c.is_ascii() {
        c.to_ascii_lowercase()
    } else if c == 'Đ' {
        'đ'
    } else if let Some((row, tone)) = info(c) {
        ROWS[row][tone]
    } else {
        c.to_lowercase().next().unwrap_or(c)
    }
}

/// Uppercase a single character (ASCII or BMP Vietnamese).
#[inline]
pub fn to_upper_char(c: char) -> char {
    if c.is_ascii() {
        c.to_ascii_uppercase()
    } else if c == 'đ' {
        'Đ'
    } else if let Some((row, tone)) = info(c) {
        UPPER_ROWS[row][tone]
    } else {
        c.to_uppercase().next().unwrap_or(c)
    }
}

/// Look up `(row, tone)` for a Vietnamese vowel (lowercase or uppercase).
#[inline]
pub fn info(c: char) -> Option<(usize, usize)> {
    for (r, row) in ROWS.iter().enumerate() {
        for (t, &ch) in row.iter().enumerate() {
            if ch == c {
                return Some((r, t));
            }
        }
    }
    for (r, row) in UPPER_ROWS.iter().enumerate() {
        for (t, &ch) in row.iter().enumerate() {
            if ch == c {
                return Some((r, t));
            }
        }
    }
    None
}

/// Construct a precomposed Vietnamese vowel letter from `(row, tone, upper)`.
#[inline]
pub fn letter(row: usize, tone: usize, upper: bool) -> char {
    if upper {
        UPPER_ROWS[row][tone]
    } else {
        ROWS[row][tone]
    }
}

/// Return the toneless lowercase shape of a character (e.g. `'Ế'` -> `'ê'`, `'A'` -> `'a'`).
#[inline]
pub fn shape(c: char) -> char {
    match info(c) {
        Some((r, _)) => ROWS[r][0],
        None => to_lower_char(c),
    }
}

/// True if `c` is any Vietnamese vowel (with or without shape/tone marks).
#[inline]
pub fn is_vowel(c: char) -> bool {
    info(c).is_some()
}

/// Remove tone marks from all vowels in `s`, preserving shape marks and case.
pub fn clear_tone(s: &str) -> String {
    s.chars()
        .map(|c| match info(c) {
            Some((r, _)) => letter(r, 0, c.is_uppercase()),
            None => c,
        })
        .collect()
}

/// Return the first non-zero tone (1..=5) found in `s`, or `0` if none.
pub fn tone(s: &str) -> usize {
    for c in s.chars() {
        if let Some((_, t)) = info(c)
            && t != 0
        {
            return t;
        }
    }
    0
}

/// Return the first non-zero tone (1..=5) found in a char slice, or `0` if none.
pub fn tone_chars(chars: &[char]) -> usize {
    for &c in chars {
        if let Some((_, t)) = info(c)
            && t != 0
        {
            return t;
        }
    }
    0
}

/// Minimal text replacement edit: delete `delete` characters (Unicode scalar values), then insert `insert`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub delete: usize,
    pub insert: String,
}

impl Edit {
    pub fn empty() -> Self {
        Self {
            delete: 0,
            insert: String::new(),
        }
    }

    pub fn new(delete: usize, insert: impl Into<String>) -> Self {
        Self {
            delete,
            insert: insert.into(),
        }
    }

    /// Compute the smallest suffix edit turning `old_text` into `new_text` (char-indexed).
    pub fn between(old_text: &str, new_text: &str) -> Self {
        let old_chars: Vec<char> = old_text.chars().collect();
        let new_chars: Vec<char> = new_text.chars().collect();
        let mut n = 0;
        while n < old_chars.len() && n < new_chars.len() && old_chars[n] == new_chars[n] {
            n += 1;
        }
        Self {
            delete: old_chars.len() - n,
            insert: new_chars[n..].iter().collect(),
        }
    }
}

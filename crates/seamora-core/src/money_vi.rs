use std::fmt;

use crate::viet;

/// Quick office/accounting/technical symbol entry (P2.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuickSymbol {
    pub symbol: &'static str,
    pub macro_key: &'static str,
    pub label_vi: &'static str,
    pub label_en: &'static str,
}

pub const QUICK_SYMBOLS: &[QuickSymbol] = &[
    QuickSymbol {
        symbol: "₫",
        macro_key: "kdong",
        label_vi: "Đồng Việt Nam",
        label_en: "Vietnamese Dong",
    },
    QuickSymbol {
        symbol: "°",
        macro_key: "kdeg",
        label_vi: "Độ",
        label_en: "Degree",
    },
    QuickSymbol {
        symbol: "±",
        macro_key: "kpm",
        label_vi: "Cộng trừ",
        label_en: "Plus-minus",
    },
    QuickSymbol {
        symbol: "²",
        macro_key: "km2",
        label_vi: "Bình phương",
        label_en: "Squared",
    },
    QuickSymbol {
        symbol: "³",
        macro_key: "km3",
        label_vi: "Lập phương",
        label_en: "Cubed",
    },
    QuickSymbol {
        symbol: "×",
        macro_key: "kmul",
        label_vi: "Dấu nhân",
        label_en: "Multiply",
    },
    QuickSymbol {
        symbol: "÷",
        macro_key: "kdiv",
        label_vi: "Dấu chia",
        label_en: "Divide",
    },
    QuickSymbol {
        symbol: "—",
        macro_key: "kngang",
        label_vi: "Gạch ngang dài",
        label_en: "Em dash",
    },
    QuickSymbol {
        symbol: "…",
        macro_key: "kdot",
        label_vi: "Ba chấm",
        label_en: "Ellipsis",
    },
    QuickSymbol {
        symbol: "≤",
        macro_key: "kle",
        label_vi: "Nhỏ hơn hoặc bằng",
        label_en: "Less or equal",
    },
    QuickSymbol {
        symbol: "≥",
        macro_key: "kge",
        label_vi: "Lớn hơn hoặc bằng",
        label_en: "Greater or equal",
    },
    QuickSymbol {
        symbol: "≠",
        macro_key: "kne",
        label_vi: "Khác",
        label_en: "Not equal",
    },
    QuickSymbol {
        symbol: "→",
        macro_key: "kmt",
        label_vi: "Mũi tên phải",
        label_en: "Right arrow",
    },
    QuickSymbol {
        symbol: "©",
        macro_key: "kcpr",
        label_vi: "Bản quyền",
        label_en: "Copyright",
    },
    QuickSymbol {
        symbol: "®",
        macro_key: "kreg",
        label_vi: "Nhãn hiệu đã đăng ký",
        label_en: "Registered",
    },
    QuickSymbol {
        symbol: "™",
        macro_key: "ktm",
        label_vi: "Thương hiệu",
        label_en: "Trademark",
    },
];

/// Formatting options for Vietnamese accounting amount-to-words conversion (P2.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MoneyFormatOptions {
    /// Append `"đồng"` at the end (default `true`).
    pub currency_suffix: bool,
    /// Append `"chẵn"` after `"đồng"` when there is no fractional part (default `true`).
    pub chan_suffix: bool,
    /// Capitalize the first Vietnamese letter (default `true`).
    pub capitalize_first: bool,
    /// Use Southern `"lẻ"` instead of standard Northern `"linh"` (default `false` -> `"linh"`).
    pub use_le: bool,
}

impl Default for MoneyFormatOptions {
    fn default() -> Self {
        Self {
            currency_suffix: true,
            chan_suffix: true,
            capitalize_first: true,
            use_le: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MoneyParseError {
    Empty,
    InvalidFormat,
    TooLarge,
}

impl fmt::Display for MoneyParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MoneyParseError::Empty => write!(f, "Empty number input."),
            MoneyParseError::InvalidFormat => write!(f, "Invalid number format."),
            MoneyParseError::TooLarge => write!(f, "Number exceeds 18 integer digits."),
        }
    }
}

const DIGITS: [&str; 10] = [
    "không", "một", "hai", "ba", "bốn", "năm", "sáu", "bảy", "tám", "chín",
];

fn read_triplet(hundreds: u8, tens: u8, ones: u8, full_hundreds: bool, use_le: bool) -> String {
    let mut parts: Vec<&'static str> = Vec::with_capacity(6);
    if full_hundreds || hundreds > 0 {
        parts.push(DIGITS[hundreds as usize]);
        parts.push("trăm");
    }
    if tens > 1 {
        parts.push(DIGITS[tens as usize]);
        parts.push("mươi");
        match ones {
            0 => {}
            1 => parts.push("mốt"),
            4 => parts.push("tư"),
            5 => parts.push("lăm"),
            _ => parts.push(DIGITS[ones as usize]),
        }
    } else if tens == 1 {
        parts.push("mười");
        match ones {
            0 => {}
            5 => parts.push("lăm"),
            _ => parts.push(DIGITS[ones as usize]),
        }
    } else if ones > 0 {
        if full_hundreds || hundreds > 0 {
            parts.push(if use_le { "lẻ" } else { "linh" });
        }
        parts.push(DIGITS[ones as usize]);
    }
    parts.join(" ")
}

fn read_integer_digits(digits: &str, use_le: bool) -> String {
    let trimmed = digits.trim_start_matches('0');
    if trimmed.is_empty() {
        return "không".to_string();
    }
    // Split into 3-digit groups from right to left.
    let bytes = trimmed.as_bytes();
    let mut groups: Vec<(u8, u8, u8)> = Vec::new();
    let mut end = bytes.len();
    while end > 0 {
        let start = end.saturating_sub(3);
        let chunk = &bytes[start..end];
        let mut arr = [0u8; 3];
        let offset = 3 - chunk.len();
        for (idx, &b) in chunk.iter().enumerate() {
            arr[offset + idx] = b - b'0';
        }
        groups.push((arr[0], arr[1], arr[2]));
        end = start;
    }
    groups.reverse();

    const UNITS: [&str; 6] = ["", "nghìn", "triệu", "tỷ", "nghìn tỷ", "triệu tỷ"];
    let mut out_parts: Vec<String> = Vec::new();
    let total = groups.len();
    for (idx, &(h, t, o)) in groups.iter().enumerate() {
        if h == 0 && t == 0 && o == 0 {
            continue;
        }
        let is_first = out_parts.is_empty();
        let text = read_triplet(h, t, o, !is_first, use_le);
        let unit_idx = total - 1 - idx;
        let unit = UNITS[unit_idx];
        if unit.is_empty() {
            out_parts.push(text);
        } else {
            out_parts.push(format!("{text} {unit}"));
        }
    }
    out_parts.join(" ")
}

fn parse_normalized_number(raw: &str) -> Result<(bool, String, Option<String>), MoneyParseError> {
    let mut s = raw.trim();
    if s.is_empty() {
        return Err(MoneyParseError::Empty);
    }
    // Strip common Vietnamese currency labels around the number.
    for suffix in ["vnđ", "VNĐ", "vnd", "VND", "đồng", "ĐỒNG", "₫", "đ", "Đ"] {
        if let Some(stripped) = s.strip_suffix(suffix) {
            s = stripped.trim();
        }
        if let Some(stripped) = s.strip_prefix(suffix) {
            s = stripped.trim();
        }
    }
    let negative = if let Some(rest) = s.strip_prefix('-') {
        s = rest.trim();
        true
    } else if let Some(rest) = s.strip_prefix('+') {
        s = rest.trim();
        false
    } else {
        false
    };
    if s.is_empty() {
        return Err(MoneyParseError::InvalidFormat);
    }

    // Remove spaces and underscores.
    let compact: String = s
        .chars()
        .filter(|&c| !c.is_whitespace() && c != '_')
        .collect();
    if !compact
        .chars()
        .all(|c| c.is_ascii_digit() || c == '.' || c == ',')
    {
        return Err(MoneyParseError::InvalidFormat);
    }

    let dot_count = compact.matches('.').count();
    let comma_count = compact.matches(',').count();

    let (int_raw, frac_raw): (&str, Option<&str>) = match (dot_count, comma_count) {
        (0, 0) => (compact.as_str(), None),
        (d, 0) if d > 1 => {
            // Multiple dots -> thousand separators (`1.250.000`).
            (compact.as_str(), None)
        }
        (0, c) if c > 1 => {
            // Multiple commas -> thousand separators (`1,250,000`).
            (compact.as_str(), None)
        }
        (1, 0) => {
            let pos = compact.find('.').unwrap();
            let after = &compact[pos + 1..];
            if after.len() == 3 && (1..=3).contains(&pos) {
                // `1.250` -> thousand separator in Vietnamese accounting.
                (compact.as_str(), None)
            } else {
                (&compact[..pos], Some(after))
            }
        }
        (0, 1) => {
            let pos = compact.find(',').unwrap();
            let after = &compact[pos + 1..];
            if after.len() == 3 && (1..=3).contains(&pos) {
                // `1,250` -> thousand separator.
                (compact.as_str(), None)
            } else {
                (&compact[..pos], Some(after))
            }
        }
        _ => {
            // Both `.` and `,` present: whichever occurs last is the decimal separator.
            let last_dot = compact.rfind('.').unwrap();
            let last_comma = compact.rfind(',').unwrap();
            let dec_pos = last_dot.max(last_comma);
            (&compact[..dec_pos], Some(&compact[dec_pos + 1..]))
        }
    };

    let int_digits: String = int_raw.chars().filter(char::is_ascii_digit).collect();
    if int_digits.is_empty() {
        return Err(MoneyParseError::InvalidFormat);
    }
    if int_digits.trim_start_matches('0').len() > 18 {
        return Err(MoneyParseError::TooLarge);
    }

    let frac_digits = match frac_raw {
        Some(f) => {
            let clean: String = f.chars().filter(char::is_ascii_digit).collect();
            let trimmed = clean.trim_end_matches('0').to_string();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            }
        }
        None => None,
    };

    Ok((negative, int_digits, frac_digits))
}

/// Convert a numeric amount string (e.g. `"1.250.000"`, `"1250000"`, `"15,5"`) into standard
/// Vietnamese accounting words (e.g. `"Một triệu hai trăm năm mươi nghìn đồng chẵn"`).
pub fn number_to_vietnamese_words(
    input: &str,
    opts: MoneyFormatOptions,
) -> Result<String, MoneyParseError> {
    let (negative, int_digits, frac_digits) = parse_normalized_number(input)?;
    let mut words = read_integer_digits(&int_digits, opts.use_le);
    if negative && words != "không" {
        words = format!("âm {words}");
    }
    if let Some(ref frac) = frac_digits {
        let frac_words = if frac.len() <= 3 && !frac.starts_with('0') {
            read_integer_digits(frac, opts.use_le)
        } else {
            frac.bytes()
                .map(|b| DIGITS[(b - b'0') as usize])
                .collect::<Vec<_>>()
                .join(" ")
        };
        words.push_str(" phẩy ");
        words.push_str(&frac_words);
    }
    if opts.currency_suffix {
        words.push_str(" đồng");
        if opts.chan_suffix && frac_digits.is_none() {
            words.push_str(" chẵn");
        }
    }
    if opts.capitalize_first
        && let Some(first) = words.chars().next()
    {
        let mut cap = String::with_capacity(words.len() + 2);
        cap.push(viet::to_upper_char(first));
        cap.push_str(&words[first.len_utf8()..]);
        words = cap;
    }
    Ok(words)
}

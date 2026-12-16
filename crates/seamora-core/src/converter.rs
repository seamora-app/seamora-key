use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use unicode_normalization::UnicodeNormalization;

use crate::legacy_tables::{CP1258_HIGH, TCVN, TCVN_UPPER_BASE, VISCII};
use crate::viet::{self, ROWS};

pub const MAX_FILE_BYTES: u64 = 20 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Charset {
    UnicodeNfc = 0,
    UnicodeNfd = 1,
    Tcvn3 = 2,
    VniWindows = 3,
    Viqr = 4,
    Cp1258 = 5,
    Viscii = 6,
}

impl Charset {
    pub const ALL: [Charset; 7] = [
        Charset::UnicodeNfc,
        Charset::UnicodeNfd,
        Charset::Tcvn3,
        Charset::VniWindows,
        Charset::Viqr,
        Charset::Cp1258,
        Charset::Viscii,
    ];

    pub const NAMES: [&'static str; 7] = [
        "Unicode (NFC)",
        "Unicode (NFD)",
        "TCVN3 (ABC)",
        "VNI Windows",
        "VIQR",
        "Windows-1258 (CP1258)",
        "VISCII",
    ];

    pub fn display_name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    pub fn as_ini(self) -> &'static str {
        match self {
            Charset::UnicodeNfc => "UnicodeNfc",
            Charset::UnicodeNfd => "UnicodeNfd",
            Charset::Tcvn3 => "Tcvn3",
            Charset::VniWindows => "VniWindows",
            Charset::Viqr => "Viqr",
            Charset::Cp1258 => "Cp1258",
            Charset::Viscii => "Viscii",
        }
    }

    pub fn from_ini(s: &str) -> Option<Self> {
        match s.trim() {
            "UnicodeNfc" => Some(Charset::UnicodeNfc),
            "UnicodeNfd" => Some(Charset::UnicodeNfd),
            "Tcvn3" => Some(Charset::Tcvn3),
            "VniWindows" => Some(Charset::VniWindows),
            "Viqr" => Some(Charset::Viqr),
            "Cp1258" => Some(Charset::Cp1258),
            "Viscii" => Some(Charset::Viscii),
            _ => None,
        }
    }

    pub fn is_unicode(self) -> bool {
        matches!(self, Charset::UnicodeNfc | Charset::UnicodeNfd)
    }
}

impl fmt::Display for Charset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.display_name())
    }
}

#[derive(Debug)]
pub enum ConvertError {
    InvalidLatin1Char(char),
    InvalidCp1258Byte(u8),
    UnencodableCp1258Char(char),
    InvalidUnicodeBytes(String),
    SameSourceAndDestination,
    FileTooLarge(u64),
    Io(std::io::Error),
}

impl fmt::Display for ConvertError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConvertError::InvalidLatin1Char(c) => {
                write!(
                    f,
                    "Character '{}' (U+{:04X}) cannot be represented in Latin-1.",
                    c, *c as u32
                )
            }
            ConvertError::InvalidCp1258Byte(b) => {
                write!(f, "Byte 0x{:02X} is not valid in Windows-1258 (CP1258).", b)
            }
            ConvertError::UnencodableCp1258Char(c) => {
                write!(
                    f,
                    "Character '{}' (U+{:04X}) cannot be encoded in Windows-1258 (CP1258).",
                    c, *c as u32
                )
            }
            ConvertError::InvalidUnicodeBytes(msg) => write!(f, "Invalid Unicode data: {msg}"),
            ConvertError::SameSourceAndDestination => {
                write!(f, "Source and destination must be different files.")
            }
            ConvertError::FileTooLarge(_) => write!(f, "Input exceeds 20 MiB."),
            ConvertError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ConvertError {}

impl From<std::io::Error> for ConvertError {
    fn from(e: std::io::Error) -> Self {
        ConvertError::Io(e)
    }
}

struct LegacyMap {
    encode: HashMap<char, String>,
    decode: HashMap<String, char>,
    max_len: usize,
}

impl LegacyMap {
    fn new() -> Self {
        Self {
            encode: HashMap::new(),
            decode: HashMap::new(),
            max_len: 1,
        }
    }

    fn add(&mut self, unicode: char, legacy: String, decode: bool) {
        if decode {
            let len = legacy.chars().count();
            if len > self.max_len {
                self.max_len = len;
            }
            self.decode.insert(legacy.clone(), unicode);
        }
        self.encode.insert(unicode, legacy);
    }
}

struct Maps {
    tcvn: LegacyMap,
    vni: LegacyMap,
    viqr: LegacyMap,
    viscii: LegacyMap,
    cp1258_encode: HashMap<char, u8>,
}

const TONE_MARKS: [char; 6] = [
    '\0', '\u{0301}', '\u{0300}', '\u{0309}', '\u{0303}', '\u{0323}',
];
const VIQR_MARKS: [char; 6] = ['\0', '\'', '`', '?', '~', '.'];
const ESCAPE_VIQR: &str = "\\^('+`?~.";

fn maps() -> &'static Maps {
    static MAPS: OnceLock<Maps> = OnceLock::new();
    MAPS.get_or_init(|| {
        let mut tcvn = LegacyMap::new();
        let mut vni = LegacyMap::new();
        let mut viqr = LegacyMap::new();
        let mut viscii = LegacyMap::new();

        let vni_base = ["a", "a", "a", "e", "e", "i", "o", "o", "ô", "u", "ö", "y"];
        let normal = ['\0', 'ù', 'ø', 'û', 'õ', 'ï'];
        let circum = ['â', 'á', 'à', 'å', 'ã', 'ä'];
        let breve = ['ê', 'é', 'è', 'ú', 'ü', 'ë'];
        let i_toned = ['\0', 'í', 'ì', 'æ', 'ó', 'ò'];
        let viqr_base = [
            "a", "a(", "a^", "e", "e^", "i", "o", "o^", "o+", "u", "u+", "y",
        ];

        for r in 0..ROWS.len() {
            for t in 0..6 {
                for cap in 0..2 {
                    let upper = cap == 1;
                    let c = viet::letter(r, t, upper);
                    let tc = if upper && t == 0 {
                        TCVN_UPPER_BASE[r]
                    } else {
                        TCVN[r][t]
                    };
                    tcvn.add(c, (tc as char).to_string(), !upper || t == 0);
                    viscii.add(c, (VISCII[r + cap * 12][t] as char).to_string(), true);

                    let mut code = vni_base[r].to_string();
                    if r == 1 {
                        code.push(breve[t]);
                    } else if r == 2 || r == 4 || r == 7 {
                        code.push(circum[t]);
                    } else if r == 5 && t > 0 {
                        code = i_toned[t].to_string();
                    } else if r == 11 && t == 5 {
                        code = "î".to_string();
                    } else if t > 0 {
                        code.push(normal[t]);
                    }
                    if upper {
                        code = code.to_uppercase();
                    }
                    vni.add(c, code, true);

                    let mut q = viqr_base[r].to_string();
                    if t != 0 {
                        q.push(VIQR_MARKS[t]);
                    }
                    if upper {
                        let mut q_chars = q.chars();
                        if let Some(first) = q_chars.next() {
                            q = format!("{}{}", first.to_ascii_uppercase(), q_chars.as_str());
                        }
                    }
                    viqr.add(c, q, true);
                }
            }
        }
        tcvn.add('đ', "®".to_string(), true);
        tcvn.add('Đ', "§".to_string(), true);
        vni.add('đ', "ñ".to_string(), true);
        vni.add('Đ', "Ñ".to_string(), true);
        viqr.add('đ', "dd".to_string(), true);
        viqr.add('Đ', "DD".to_string(), true);
        viqr.decode.insert("Dd".to_string(), 'Đ');
        viqr.decode.insert("dD".to_string(), 'đ');
        viscii.add('đ', "ð".to_string(), true);
        viscii.add('Đ', "Ð".to_string(), true);

        let mut cp1258_encode = HashMap::with_capacity(256);
        for b in 0u8..=0x7F {
            cp1258_encode.insert(b as char, b);
        }
        for (i, ch_opt) in CP1258_HIGH.iter().enumerate() {
            if let Some(ch) = ch_opt {
                cp1258_encode.insert(*ch, (0x80 + i) as u8);
            }
        }

        Maps {
            tcvn,
            vni,
            viqr,
            viscii,
            cp1258_encode,
        }
    })
}

fn latin1_to_string(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| b as char).collect()
}

fn string_to_latin1(s: &str) -> Result<Vec<u8>, ConvertError> {
    let mut out = Vec::with_capacity(s.len());
    for c in s.chars() {
        let code = c as u32;
        if code > 0xFF {
            return Err(ConvertError::InvalidLatin1Char(c));
        }
        out.push(code as u8);
    }
    Ok(out)
}

fn cp1258_decode(bytes: &[u8]) -> Result<String, ConvertError> {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        if b < 0x80 {
            out.push(b as char);
        } else if let Some(ch) = CP1258_HIGH[(b - 0x80) as usize] {
            out.push(ch);
        } else {
            return Err(ConvertError::InvalidCp1258Byte(b));
        }
    }
    Ok(out)
}

fn cp1258_encode(s: &str) -> Result<Vec<u8>, ConvertError> {
    let map = &maps().cp1258_encode;
    let mut out = Vec::with_capacity(s.len());
    for c in s.chars() {
        if let Some(&b) = map.get(&c) {
            out.push(b);
        } else {
            return Err(ConvertError::UnencodableCp1258Char(c));
        }
    }
    Ok(out)
}

fn decode_map(text: &str, map: &LegacyMap, viqr: bool) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        if viqr && chars[i] == '\\' && i + 1 < chars.len() {
            out.push(chars[i + 1]);
            i += 2;
            continue;
        }
        let max_n = map.max_len.min(chars.len() - i);
        let mut matched = None;
        for n in (1..=max_n).rev() {
            let slice: String = chars[i..i + n].iter().collect();
            if let Some(&ch) = map.decode.get(&slice) {
                matched = Some((n, ch));
                break;
            }
        }
        if let Some((n, ch)) = matched {
            out.push(ch);
            i += n;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

pub fn decode(text: &str, source: Charset) -> Result<String, ConvertError> {
    match source {
        Charset::UnicodeNfc | Charset::UnicodeNfd => Ok(text.nfc().collect()),
        Charset::Cp1258 => {
            let raw = string_to_latin1(text)?;
            let decoded = cp1258_decode(&raw)?;
            Ok(decoded.nfc().collect())
        }
        Charset::Tcvn3 => Ok(decode_map(text, &maps().tcvn, false).nfc().collect()),
        Charset::VniWindows => Ok(decode_map(text, &maps().vni, false).nfc().collect()),
        Charset::Viqr => Ok(decode_map(text, &maps().viqr, true).nfc().collect()),
        Charset::Viscii => Ok(decode_map(text, &maps().viscii, false).nfc().collect()),
    }
}

pub fn encode(unicode: &str, target: Charset) -> Result<String, ConvertError> {
    let s: String = unicode.nfc().collect();
    match target {
        Charset::UnicodeNfc => Ok(s),
        Charset::UnicodeNfd => Ok(s.nfd().collect()),
        Charset::Cp1258 => {
            let mut cp = String::with_capacity(s.len() * 2);
            for c in s.chars() {
                if let Some((r, t)) = viet::info(c)
                    && t > 0
                {
                    cp.push(viet::letter(r, 0, c.is_uppercase()));
                    cp.push(TONE_MARKS[t]);
                } else {
                    cp.push(c);
                }
            }
            let bytes = cp1258_encode(&cp)?;
            Ok(latin1_to_string(&bytes))
        }
        Charset::Tcvn3 | Charset::VniWindows | Charset::Viqr | Charset::Viscii => {
            let m = match target {
                Charset::Tcvn3 => &maps().tcvn,
                Charset::VniWindows => &maps().vni,
                Charset::Viqr => &maps().viqr,
                Charset::Viscii => &maps().viscii,
                _ => unreachable!(),
            };
            let chars: Vec<char> = s.chars().collect();
            let mut out = String::with_capacity(s.len() * 2);
            for i in 0..chars.len() {
                let c = chars[i];
                if target == Charset::Viqr {
                    let next_is_d =
                        i + 1 < chars.len() && matches!(chars[i + 1], 'd' | 'D' | 'đ' | 'Đ');
                    if ESCAPE_VIQR.contains(c) || (matches!(c, 'd' | 'D') && next_is_d) {
                        out.push('\\');
                        out.push(c);
                        continue;
                    }
                }
                if let Some(code) = m.encode.get(&c) {
                    out.push_str(code);
                } else {
                    out.push(c);
                }
            }
            Ok(out)
        }
    }
}

pub fn convert_text(text: &str, source: Charset, target: Charset) -> Result<String, ConvertError> {
    encode(&decode(text, source)?, target)
}

fn has_bom(b: &[u8]) -> bool {
    (b.len() >= 3 && b[0] == 0xEF && b[1] == 0xBB && b[2] == 0xBF)
        || (b.len() >= 2 && ((b[0] == 0xFF && b[1] == 0xFE) || (b[0] == 0xFE && b[1] == 0xFF)))
        || (b.len() >= 4 && b[0] == 0 && b[1] == 0 && b[2] == 0xFE && b[3] == 0xFF)
}

fn read_unicode(b: &[u8]) -> Result<String, ConvertError> {
    // Check UTF-32LE before UTF-16LE since both start with FF FE.
    if b.len() >= 4 && b[0] == 0xFF && b[1] == 0xFE && b[2] == 0x00 && b[3] == 0x00 {
        return decode_utf32(&b[4..], false);
    }
    if b.len() >= 4 && b[0] == 0x00 && b[1] == 0x00 && b[2] == 0xFE && b[3] == 0xFF {
        return decode_utf32(&b[4..], true);
    }
    if b.len() >= 2 && b[0] == 0xFF && b[1] == 0xFE {
        return decode_utf16(&b[2..], false);
    }
    if b.len() >= 2 && b[0] == 0xFE && b[1] == 0xFF {
        return decode_utf16(&b[2..], true);
    }
    let slice = if b.len() >= 3 && b[0] == 0xEF && b[1] == 0xBB && b[2] == 0xBF {
        &b[3..]
    } else {
        b
    };
    String::from_utf8(slice.to_vec()).map_err(|e| ConvertError::InvalidUnicodeBytes(e.to_string()))
}

fn decode_utf16(bytes: &[u8], big_endian: bool) -> Result<String, ConvertError> {
    if !bytes.len().is_multiple_of(2) {
        return Err(ConvertError::InvalidUnicodeBytes(
            "Odd byte count in UTF-16 input".to_string(),
        ));
    }
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| {
            if big_endian {
                u16::from_be_bytes(pair)
            } else {
                u16::from_le_bytes(pair)
            }
        })
        .collect();
    String::from_utf16(&units).map_err(|e| ConvertError::InvalidUnicodeBytes(e.to_string()))
}

fn decode_utf32(bytes: &[u8], big_endian: bool) -> Result<String, ConvertError> {
    if !bytes.len().is_multiple_of(4) {
        return Err(ConvertError::InvalidUnicodeBytes(
            "Byte count not divisible by 4 in UTF-32 input".to_string(),
        ));
    }
    let mut out = String::with_capacity(bytes.len() / 4);
    for &quad in bytes.as_chunks::<4>().0 {
        let code = if big_endian {
            u32::from_be_bytes(quad)
        } else {
            u32::from_le_bytes(quad)
        };
        let ch = char::from_u32(code).ok_or_else(|| {
            ConvertError::InvalidUnicodeBytes(format!("Invalid UTF-32 code point U+{code:04X}"))
        })?;
        out.push(ch);
    }
    Ok(out)
}

pub fn convert_bytes(
    bytes: &[u8],
    source: Charset,
    target: Charset,
) -> Result<Vec<u8>, ConvertError> {
    let text = if source.is_unicode() || has_bom(bytes) {
        read_unicode(bytes)?
    } else {
        latin1_to_string(bytes)
    };
    let converted = convert_text(&text, source, target)?;
    if target.is_unicode() {
        Ok(converted.into_bytes())
    } else {
        string_to_latin1(&converted)
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    if let (Ok(ca), Ok(cb)) = (fs::canonicalize(a), fs::canonicalize(b)) {
        return ca == cb;
    }
    let sa = a.to_string_lossy();
    let sb = b.to_string_lossy();
    sa.eq_ignore_ascii_case(&sb)
}

pub fn convert_file(
    input: &Path,
    output: &Path,
    source: Charset,
    target: Charset,
) -> Result<(), ConvertError> {
    if same_path(input, output) {
        return Err(ConvertError::SameSourceAndDestination);
    }
    let meta = fs::metadata(input)?;
    if meta.len() > MAX_FILE_BYTES {
        return Err(ConvertError::FileTooLarge(meta.len()));
    }
    let raw = fs::read(input)?;
    let data = convert_bytes(&raw, source, target)?;
    let parent = output.parent().unwrap_or_else(|| Path::new("."));
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = parent.join(format!(
        ".seamora-convert-{}-{nanos}.tmp",
        std::process::id()
    ));
    let write_res = fs::write(&tmp, &data).and_then(|()| fs::rename(&tmp, output));
    if write_res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    write_res?;
    Ok(())
}

use crate::converter::{
    Charset, ConvertError, ConvertOptions, convert_text_with_options, detect_charset,
};

const SKIP_RTF_DESTINATIONS: &[&str] = &[
    "colortbl",
    "stylesheet",
    "info",
    "pict",
    "object",
    "listtable",
    "listoverridetable",
    "revtbl",
    "rsidtbl",
    "themedata",
    "colorschememapping",
    "latentstyles",
    "datastore",
    "xmlnstbl",
    "generator",
    "mmathPr",
    "pgdsctbl",
    "header",
    "footer",
    "headerl",
    "headerr",
    "headerf",
    "footerl",
    "footerr",
    "footerf",
];

/// Map legacy Vietnamese font names (`.VnTime`, `.VnArial`, `VNI-Times`, etc.) to standard
/// Unicode equivalents when converting RTF/HTML documents to Unicode (P1.1).
pub fn remap_legacy_font_names(text: &str) -> String {
    const EXACT_REPLACEMENTS: &[(&str, &str)] = &[
        (".VnTimeH", "Times New Roman"),
        (".VnTime", "Times New Roman"),
        (".VnArialH", "Arial"),
        (".VnArial", "Arial"),
        (".VnAvantH", "Arial"),
        (".VnAvant", "Arial"),
        (".VnHelvetIns", "Arial"),
        (".VnCourierH", "Courier New"),
        (".VnCourier", "Courier New"),
        (".VnBookH", "Georgia"),
        (".VnBook", "Georgia"),
        (".VnUniverseH", "Times New Roman"),
        (".VnUniverse", "Times New Roman"),
        ("VNI-Times", "Times New Roman"),
        ("VNI-Aptima", "Times New Roman"),
        ("VNI-Helve-Condense", "Arial"),
        ("VNI-Helve", "Arial"),
        ("VNI-Avant", "Arial"),
        ("VNI-Courier", "Courier New"),
        ("VNI-Book", "Georgia"),
        ("VNI-Top", "Arial"),
        ("VNI-Avo", "Arial"),
        ("VNI-Univer", "Times New Roman"),
    ];

    let mut out = text.to_string();
    for &(from, to) in EXACT_REPLACEMENTS {
        out = replace_ascii_case_insensitive(&out, from, to);
    }
    out
}

fn replace_ascii_case_insensitive(haystack: &str, needle: &str, replacement: &str) -> String {
    if needle.is_empty() || haystack.len() < needle.len() {
        return haystack.to_string();
    }
    let hay_bytes = haystack.as_bytes();
    let ned_bytes = needle.as_bytes();
    let mut out = String::with_capacity(haystack.len());
    let mut i = 0;
    while i < hay_bytes.len() {
        if i + ned_bytes.len() <= hay_bytes.len()
            && hay_bytes[i..i + ned_bytes.len()].eq_ignore_ascii_case(ned_bytes)
        {
            out.push_str(replacement);
            i += ned_bytes.len();
        } else {
            let ch = haystack[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

#[derive(Debug, Clone, Copy)]
struct RtfGroupState {
    skip: bool,
    in_fonttbl: bool,
    uc: usize,
}

enum RtfPiece {
    Raw(String),
    Text(String),
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn skip_rtf_fallback_chars(bytes: &[u8], pos: &mut usize, count: usize) {
    for _ in 0..count {
        if *pos >= bytes.len() {
            break;
        }
        if bytes[*pos] == b'\\' {
            if *pos + 3 < bytes.len() && bytes[*pos + 1] == b'\'' {
                *pos += 4;
            } else if *pos + 1 < bytes.len() {
                *pos += 2;
            } else {
                *pos += 1;
            }
        } else if bytes[*pos] == b'{' || bytes[*pos] == b'}' {
            break;
        } else {
            *pos += 1;
        }
    }
}

fn encode_rtf_text(text: &str, target: Charset) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    let mut utf16_buf = [0u16; 2];
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            '\n' => out.push_str("\\par "),
            '\r' => {}
            '\t' => out.push_str("\\tab "),
            c if c.is_ascii() => out.push(c),
            c if !target.is_unicode() && (c as u32) <= 0xFF => {
                out.push_str(&format!("\\'{:02x}", c as u8));
            }
            c => {
                for unit in c.encode_utf16(&mut utf16_buf).iter().copied() {
                    let signed = unit as i16;
                    out.push_str(&format!("\\u{signed}?"));
                }
            }
        }
    }
    out
}

/// Convert Vietnamese text inside an RTF payload while preserving all formatting, tables,
/// styles, color tables, and embedded objects (P1.1).
pub fn convert_rtf(
    rtf: &str,
    opts: ConvertOptions,
    remap_legacy_fonts: bool,
) -> Result<(String, Charset), ConvertError> {
    let bytes = rtf.as_bytes();
    let mut stack = vec![RtfGroupState {
        skip: false,
        in_fonttbl: false,
        uc: 1,
    }];
    let mut pieces: Vec<RtfPiece> = Vec::new();
    let mut raw_buf = String::new();
    let mut text_buf = String::new();
    let mut pending_high_surrogate: Option<u16> = None;

    let flush_raw = |pieces: &mut Vec<RtfPiece>, buf: &mut String| {
        if !buf.is_empty() {
            pieces.push(RtfPiece::Raw(std::mem::take(buf)));
        }
    };
    let flush_text = |pieces: &mut Vec<RtfPiece>, buf: &mut String| {
        if !buf.is_empty() {
            pieces.push(RtfPiece::Text(std::mem::take(buf)));
        }
    };

    let mut i = 0usize;
    while i < bytes.len() {
        let state = *stack.last().unwrap();
        let b = bytes[i];
        match b {
            b'{' => {
                pending_high_surrogate = None;
                flush_text(&mut pieces, &mut text_buf);
                stack.push(state);
                raw_buf.push('{');
                i += 1;
            }
            b'}' => {
                pending_high_surrogate = None;
                flush_text(&mut pieces, &mut text_buf);
                if stack.len() > 1 {
                    stack.pop();
                }
                raw_buf.push('}');
                i += 1;
            }
            b'\\' => {
                if i + 1 >= bytes.len() {
                    raw_buf.push('\\');
                    i += 1;
                    continue;
                }
                let next = bytes[i + 1];
                if next == b'*' {
                    pending_high_surrogate = None;
                    flush_text(&mut pieces, &mut text_buf);
                    if let Some(top) = stack.last_mut() {
                        top.skip = true;
                    }
                    raw_buf.push_str("\\*");
                    i += 2;
                    continue;
                }
                if !state.skip && !state.in_fonttbl {
                    if matches!(next, b'\\' | b'{' | b'}') {
                        pending_high_surrogate = None;
                        flush_raw(&mut pieces, &mut raw_buf);
                        text_buf.push(next as char);
                        i += 2;
                        continue;
                    }
                    if next == b'\''
                        && i + 3 < bytes.len()
                        && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 2]), hex_val(bytes[i + 3]))
                    {
                        pending_high_surrogate = None;
                        flush_raw(&mut pieces, &mut raw_buf);
                        let byte_val = (hi << 4) | lo;
                        text_buf.push(byte_val as char);
                        i += 4;
                        continue;
                    }
                }
                if next.is_ascii_alphabetic() {
                    let start = i;
                    i += 1;
                    let word_start = i;
                    while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    let word = &rtf[word_start..i];
                    let param_start = i;
                    if i < bytes.len() && bytes[i] == b'-' {
                        i += 1;
                    }
                    while i < bytes.len() && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                    let param_str = &rtf[param_start..i];
                    if i < bytes.len() && bytes[i] == b' ' {
                        i += 1;
                    }

                    if word == "fonttbl" {
                        pending_high_surrogate = None;
                        flush_text(&mut pieces, &mut text_buf);
                        if let Some(top) = stack.last_mut() {
                            top.in_fonttbl = true;
                        }
                        raw_buf.push_str(&rtf[start..i]);
                        continue;
                    }
                    if SKIP_RTF_DESTINATIONS.contains(&word) {
                        pending_high_surrogate = None;
                        flush_text(&mut pieces, &mut text_buf);
                        if let Some(top) = stack.last_mut() {
                            top.skip = true;
                        }
                        raw_buf.push_str(&rtf[start..i]);
                        continue;
                    }
                    if word == "uc"
                        && let Ok(n) = param_str.parse::<usize>()
                    {
                        pending_high_surrogate = None;
                        flush_text(&mut pieces, &mut text_buf);
                        if let Some(top) = stack.last_mut() {
                            top.uc = n;
                        }
                        raw_buf.push_str(&rtf[start..i]);
                        continue;
                    }
                    if !state.skip
                        && !state.in_fonttbl
                        && word == "u"
                        && let Ok(num) = param_str.parse::<i32>()
                    {
                        flush_raw(&mut pieces, &mut raw_buf);
                        let unit = if num < 0 {
                            (num + 65_536) as u16
                        } else {
                            num as u16
                        };
                        skip_rtf_fallback_chars(bytes, &mut i, state.uc);
                        if (0xD800..=0xDBFF).contains(&unit) {
                            pending_high_surrogate = Some(unit);
                        } else if (0xDC00..=0xDFFF).contains(&unit)
                            && let Some(hi) = pending_high_surrogate.take()
                        {
                            let pair = [hi, unit];
                            if let Ok(s) = String::from_utf16(&pair) {
                                text_buf.push_str(&s);
                            }
                        } else {
                            pending_high_surrogate = None;
                            if let Some(ch) = char::from_u32(unit as u32) {
                                text_buf.push(ch);
                            }
                        }
                        continue;
                    }

                    pending_high_surrogate = None;
                    flush_text(&mut pieces, &mut text_buf);
                    raw_buf.push_str(&rtf[start..i]);
                } else {
                    pending_high_surrogate = None;
                    flush_text(&mut pieces, &mut text_buf);
                    raw_buf.push_str(&rtf[i..i + 2]);
                    i += 2;
                }
            }
            b'\r' | b'\n' => {
                pending_high_surrogate = None;
                flush_text(&mut pieces, &mut text_buf);
                raw_buf.push(b as char);
                i += 1;
            }
            _ => {
                pending_high_surrogate = None;
                let ch = rtf[i..].chars().next().unwrap();
                if state.skip || state.in_fonttbl {
                    flush_text(&mut pieces, &mut text_buf);
                    raw_buf.push(ch);
                } else {
                    flush_raw(&mut pieces, &mut raw_buf);
                    text_buf.push(ch);
                }
                i += ch.len_utf8();
            }
        }
    }
    flush_text(&mut pieces, &mut text_buf);
    flush_raw(&mut pieces, &mut raw_buf);

    // Detect source charset once across all visible text runs combined.
    let mut combined_sample = String::new();
    for piece in &pieces {
        if let RtfPiece::Text(t) = piece {
            if !combined_sample.is_empty() {
                combined_sample.push(' ');
            }
            combined_sample.push_str(t);
        }
    }
    let resolved_source = opts
        .source
        .or_else(|| detect_charset(&combined_sample))
        .unwrap_or(Charset::UnicodeNfc);
    let fixed_opts = ConvertOptions {
        source: Some(resolved_source),
        ..opts
    };

    let mut output = String::with_capacity(rtf.len() + 64);
    for piece in pieces {
        match piece {
            RtfPiece::Raw(raw) => {
                if remap_legacy_fonts && opts.target.is_unicode() {
                    output.push_str(&remap_legacy_font_names(&raw));
                } else {
                    output.push_str(&raw);
                }
            }
            RtfPiece::Text(t) => {
                let converted = convert_text_with_options(&t, fixed_opts)?.text;
                output.push_str(&encode_rtf_text(&converted, opts.target));
            }
        }
    }

    Ok((output, resolved_source))
}

enum HtmlPiece {
    Tag(String),
    Text(String),
}

fn decode_html_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'&'
            && let Some(rel_end) = s[i..].find(';')
            && rel_end <= 12
        {
            let entity = &s[i + 1..i + rel_end];
            let decoded = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some('\u{00A0}'),
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    u32::from_str_radix(&entity[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                }
                _ if entity.starts_with('#') => {
                    entity[1..].parse::<u32>().ok().and_then(char::from_u32)
                }
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                i += rel_end + 1;
                continue;
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn encode_html_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

fn find_closing_tag(haystack: &str, start: usize, tag_name: &str) -> Option<usize> {
    let closing = format!("</{tag_name}");
    let hay = haystack.as_bytes();
    let ned = closing.as_bytes();
    let mut i = start;
    while i + ned.len() <= hay.len() {
        if hay[i..i + ned.len()].eq_ignore_ascii_case(ned)
            && let Some(gt) = haystack[i + ned.len()..].find('>')
        {
            return Some(i + ned.len() + gt + 1);
        }
        i += 1;
    }
    None
}

/// Convert Vietnamese text inside HTML markup (e.g., Word/Excel/browser clipboard HTML)
/// while preserving all tags, table layout, styles, and attributes (P1.1).
pub fn convert_html(
    html: &str,
    opts: ConvertOptions,
    remap_legacy_fonts: bool,
) -> Result<(String, Charset), ConvertError> {
    let bytes = html.as_bytes();
    let mut pieces: Vec<HtmlPiece> = Vec::new();
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'<' {
            if html[i..].starts_with("<!--") {
                let end = html[i + 4..]
                    .find("-->")
                    .map(|off| i + 4 + off + 3)
                    .unwrap_or(bytes.len());
                pieces.push(HtmlPiece::Tag(html[i..end].to_string()));
                i = end;
                continue;
            }
            // Scan until matching '>' outside quotes.
            let start = i;
            i += 1;
            let mut quote: Option<u8> = None;
            while i < bytes.len() {
                let c = bytes[i];
                if let Some(q) = quote {
                    if c == q {
                        quote = None;
                    }
                } else if c == b'"' || c == b'\'' {
                    quote = Some(c);
                } else if c == b'>' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            let tag = &html[start..i];
            let lower_tag = tag.to_ascii_lowercase();
            if lower_tag.starts_with("<style") && !lower_tag.ends_with("/>") {
                let end = find_closing_tag(html, i, "style").unwrap_or(bytes.len());
                pieces.push(HtmlPiece::Tag(html[start..end].to_string()));
                i = end;
            } else if lower_tag.starts_with("<script") && !lower_tag.ends_with("/>") {
                let end = find_closing_tag(html, i, "script").unwrap_or(bytes.len());
                pieces.push(HtmlPiece::Tag(html[start..end].to_string()));
                i = end;
            } else {
                pieces.push(HtmlPiece::Tag(tag.to_string()));
            }
        } else {
            let start = i;
            while i < bytes.len() && bytes[i] != b'<' {
                i += 1;
            }
            pieces.push(HtmlPiece::Text(decode_html_entities(&html[start..i])));
        }
    }

    let mut combined_sample = String::new();
    for piece in &pieces {
        if let HtmlPiece::Text(t) = piece
            && !t.trim().is_empty()
        {
            if !combined_sample.is_empty() {
                combined_sample.push(' ');
            }
            combined_sample.push_str(t);
        }
    }
    let resolved_source = opts
        .source
        .or_else(|| detect_charset(&combined_sample))
        .unwrap_or(Charset::UnicodeNfc);
    let fixed_opts = ConvertOptions {
        source: Some(resolved_source),
        ..opts
    };

    let mut out = String::with_capacity(html.len() + 32);
    for piece in pieces {
        match piece {
            HtmlPiece::Tag(tag) => {
                if remap_legacy_fonts && opts.target.is_unicode() {
                    out.push_str(&remap_legacy_font_names(&tag));
                } else {
                    out.push_str(&tag);
                }
            }
            HtmlPiece::Text(t) => {
                if t.trim().is_empty() {
                    out.push_str(&encode_html_text(&t));
                } else {
                    let converted = convert_text_with_options(&t, fixed_opts)?.text;
                    out.push_str(&encode_html_text(&converted));
                }
            }
        }
    }

    Ok((out, resolved_source))
}

/// Extract the HTML payload portion from a Windows `CF_HTML` (`HTML Format`) clipboard string.
pub fn unwrap_windows_cf_html(cf_html: &str) -> &str {
    for line in cf_html.lines() {
        if let Some(rest) = line.strip_prefix("StartHTML:")
            && let Ok(offset) = rest.trim().parse::<usize>()
            && offset < cf_html.len()
            && cf_html.is_char_boundary(offset)
        {
            return &cf_html[offset..];
        }
        if line.starts_with('<') {
            break;
        }
    }
    if let Some(idx) = cf_html.find('<') {
        &cf_html[idx..]
    } else {
        cf_html
    }
}

/// Wrap an HTML document/fragment with valid Windows `CF_HTML` (`HTML Format`) byte-offset headers.
pub fn wrap_windows_cf_html(html: &str) -> String {
    const START_MARK: &str = "<!--StartFragment-->";
    const END_MARK: &str = "<!--EndFragment-->";
    let body = if html.contains(START_MARK) && html.contains(END_MARK) {
        html.to_string()
    } else {
        format!("<html><body>{START_MARK}{html}{END_MARK}</body></html>")
    };
    // Fixed-width 10-digit header guarantees exact byte offsets after formatting.
    let header_template = "Version:0.9\r\nStartHTML:0000000000\r\nEndHTML:0000000000\r\nStartFragment:0000000000\r\nEndFragment:0000000000\r\n";
    let start_html = header_template.len();
    let end_html = start_html + body.len();
    let start_frag = body
        .find(START_MARK)
        .map(|i| start_html + i + START_MARK.len())
        .unwrap_or(start_html);
    let end_frag = body
        .find(END_MARK)
        .map(|i| start_html + i)
        .unwrap_or(end_html);
    format!(
        "Version:0.9\r\nStartHTML:{start_html:010}\r\nEndHTML:{end_html:010}\r\nStartFragment:{start_frag:010}\r\nEndFragment:{end_frag:010}\r\n{body}"
    )
}

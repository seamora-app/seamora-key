use seamora_core::converter::{self, Charset, ConvertError};
use seamora_core::viet::ROWS;

#[test]
fn conversion_roundtrips_and_known_examples() {
    let lower = "Tiếng Việt có dấu: đặng, đường, ứng dụng, kỹ thuật.";
    let mut all = String::from("đĐ");
    for row in ROWS {
        for ch in row {
            all.push(ch);
        }
        for ch in row {
            all.push(seamora_core::viet::to_upper_char(ch));
        }
    }

    for c in [
        Charset::UnicodeNfc,
        Charset::UnicodeNfd,
        Charset::VniWindows,
        Charset::Viqr,
        Charset::Cp1258,
        Charset::Viscii,
    ] {
        let enc_all = converter::convert_text(&all, Charset::UnicodeNfc, c).unwrap();
        let back_all = converter::convert_text(&enc_all, c, Charset::UnicodeNfc).unwrap();
        assert_eq!(
            back_all, all,
            "all Vietnamese letters roundtrip failed for {c:?}"
        );

        let enc_s = converter::convert_text(lower, Charset::UnicodeNfc, c).unwrap();
        let back_s = converter::convert_text(&enc_s, c, Charset::UnicodeNfc).unwrap();
        assert_eq!(back_s, lower, "sentence roundtrip failed for {c:?}");

        let bytes = converter::convert_bytes(lower.as_bytes(), Charset::UnicodeNfc, c).unwrap();
        let back_bytes = converter::convert_bytes(&bytes, c, Charset::UnicodeNfc).unwrap();
        assert_eq!(
            String::from_utf8(back_bytes).unwrap(),
            lower,
            "file bytes roundtrip failed for {c:?}"
        );
    }

    assert_eq!(
        converter::encode("Tiếng Việt", Charset::Tcvn3).unwrap(),
        "TiÕng ViÖt"
    );
    assert_eq!(
        converter::decode("TiÕng ViÖt", Charset::Tcvn3).unwrap(),
        "Tiếng Việt"
    );
    assert_eq!(
        converter::decode(
            &converter::encode("Á", Charset::Tcvn3).unwrap(),
            Charset::Tcvn3
        )
        .unwrap(),
        "á"
    );
    assert_eq!(
        converter::encode("Tiếng Việt", Charset::VniWindows).unwrap(),
        "Tieáng Vieät"
    );
    assert_eq!(
        converter::decode("Tieáng Vieät", Charset::VniWindows).unwrap(),
        "Tiếng Việt"
    );
    assert_eq!(converter::encode("ắ", Charset::Viscii).unwrap(), "\u{00a1}");
    assert_eq!(
        converter::decode(
            &converter::encode("a. ddo? \\ (a)", Charset::Viqr).unwrap(),
            Charset::Viqr
        )
        .unwrap(),
        "a. ddo? \\ (a)"
    );
    assert_eq!(
        converter::decode("e\u{0323}\u{0302}", Charset::UnicodeNfd).unwrap(),
        "ệ"
    );

    // UTF-16LE BOM
    let utf16_le = [0xff, 0xfe, 0xc7, 0x1e];
    let out =
        converter::convert_bytes(&utf16_le, Charset::UnicodeNfc, Charset::UnicodeNfc).unwrap();
    assert_eq!(String::from_utf8(out).unwrap(), "ệ");

    // UTF-16BE BOM
    let utf16_be = [0xfe, 0xff, 0x1e, 0xc7];
    let out =
        converter::convert_bytes(&utf16_be, Charset::UnicodeNfc, Charset::UnicodeNfc).unwrap();
    assert_eq!(String::from_utf8(out).unwrap(), "ệ");

    // UTF-32LE BOM (must not be misread as UTF-16LE!)
    let utf32_le = [0xff, 0xfe, 0x00, 0x00, 0xc7, 0x1e, 0x00, 0x00];
    let out =
        converter::convert_bytes(&utf32_le, Charset::UnicodeNfc, Charset::UnicodeNfc).unwrap();
    assert_eq!(String::from_utf8(out).unwrap(), "ệ");

    // UTF-32BE BOM
    let utf32_be = [0x00, 0x00, 0xfe, 0xff, 0x00, 0x00, 0x1e, 0xc7];
    let out =
        converter::convert_bytes(&utf32_be, Charset::UnicodeNfc, Charset::UnicodeNfc).unwrap();
    assert_eq!(String::from_utf8(out).unwrap(), "ệ");

    // UTF-8 BOM
    let mut utf8_bom = vec![0xef, 0xbb, 0xbf];
    utf8_bom.extend_from_slice("ệ".as_bytes());
    let out =
        converter::convert_bytes(&utf8_bom, Charset::UnicodeNfc, Charset::UnicodeNfc).unwrap();
    assert_eq!(String::from_utf8(out).unwrap(), "ệ");

    // Strict CP1258 undefined byte fails
    assert!(matches!(
        converter::decode("\u{0081}", Charset::Cp1258),
        Err(ConvertError::InvalidCp1258Byte(0x81))
    ));
    // Strict CP1258 unencodable char fails
    assert!(matches!(
        converter::encode("漢字", Charset::Cp1258),
        Err(ConvertError::UnencodableCp1258Char(_))
    ));
}

#[test]
fn convert_file_roundtrip_and_same_file_guard() {
    let dir = std::env::temp_dir().join(format!("seamora-conv-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let src = dir.join("in.txt");
    let dst = dir.join("out.txt");
    std::fs::write(&src, "Tiếng Việt").unwrap();

    assert!(matches!(
        converter::convert_file(&src, &src, Charset::UnicodeNfc, Charset::VniWindows),
        Err(ConvertError::SameSourceAndDestination)
    ));

    converter::convert_file(&src, &dst, Charset::UnicodeNfc, Charset::VniWindows).unwrap();
    let vni_bytes = std::fs::read(&dst).unwrap();
    let back =
        converter::convert_bytes(&vni_bytes, Charset::VniWindows, Charset::UnicodeNfc).unwrap();
    assert_eq!(String::from_utf8(back).unwrap(), "Tiếng Việt");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn p0_strip_diacritics_and_case_transforms() {
    use seamora_core::converter::{CaseTransform, ConvertOptions};

    assert_eq!(
        converter::strip_diacritics("Cộng hòa Xã hội Chủ nghĩa Việt Nam — Đặng Ứng Dụng"),
        "Cong hoa Xa hoi Chu nghia Viet Nam — Dang Ung Dung"
    );
    assert_eq!(
        converter::strip_diacritics("e\u{0302}\u{0323} đĐ Ươ Ắẳ"),
        "e dD Uo Aa"
    );

    let sample = "bảng cân đối kế toán. hóa đơn giá trị gia tăng! đặng văn a";
    assert_eq!(
        converter::transform_case(sample, CaseTransform::Uppercase),
        "BẢNG CÂN ĐỐI KẾ TOÁN. HÓA ĐƠN GIÁ TRỊ GIA TĂNG! ĐẶNG VĂN A"
    );
    assert_eq!(
        converter::transform_case("HÓA ĐƠN GIÁ TRỊ GIA TĂNG — ĐẶNG", CaseTransform::Lowercase),
        "hóa đơn giá trị gia tăng — đặng"
    );
    assert_eq!(
        converter::transform_case(sample, CaseTransform::SentenceCase),
        "Bảng cân đối kế toán. Hóa đơn giá trị gia tăng! Đặng văn a"
    );
    assert_eq!(
        converter::transform_case(
            "cộng hòa xã hội chủ nghĩa việt nam (tp. hồ chí minh)",
            CaseTransform::TitleCase
        ),
        "Cộng Hòa Xã Hội Chủ Nghĩa Việt Nam (Tp. Hồ Chí Minh)"
    );

    // Combined pipeline: TCVN3 -> Unicode NFC + strip diacritics + uppercase (accounting bank transfer list)
    let tcvn_name =
        converter::encode("Nguyễn Văn Đạt — Tiền lương tháng 12", Charset::Tcvn3).unwrap();
    let res = converter::convert_text_with_options(
        &tcvn_name,
        ConvertOptions {
            source: None,
            target: Charset::UnicodeNfc,
            strip_diacritics: true,
            case_transform: CaseTransform::Uppercase,
        },
    )
    .unwrap();
    assert_eq!(res.resolved_source, Charset::Tcvn3);
    assert_eq!(res.text, "NGUYEN VAN DAT — TIEN LUONG THANG 12");
}

#[test]
fn p0_auto_detect_all_seven_charsets() {
    let phrases = [
        "Cộng hòa xã hội chủ nghĩa Việt Nam",
        "Bảng cân đối kế toán — Hóa đơn giá trị gia tăng",
        "Tiếng Việt có dấu: đặng, đường, ứng dụng, kỹ thuật.",
    ];

    for phrase in phrases {
        for charset in Charset::ALL {
            let encoded = converter::encode(phrase, charset).unwrap();
            let detected = converter::detect_charset(&encoded);
            assert_eq!(
                detected,
                Some(charset),
                "auto-detect failed for {charset:?} on phrase [{phrase}] (encoded: [{encoded}])"
            );
        }
    }

    // Pure Latin-1 Vietnamese NFC (no chars > 0xFF) still detects as UnicodeNfc
    assert_eq!(
        converter::detect_charset("bàn trà cô ba cà phê"),
        Some(Charset::UnicodeNfc)
    );
    // Plain English ASCII returns None (no false positive as VIQR)
    assert_eq!(
        converter::detect_charset("Hello world! Invoice #1234, total: 500 USD."),
        None
    );
    // Live typing fallback handles unencodable CP1258 characters gracefully
    let fallback = converter::encode_for_typing("Tiếng 漢字", Charset::Cp1258);
    assert!(fallback.contains('漢'));
    assert!(fallback.contains('字'));
}

#[test]
fn p1_richtext_rtf_preserves_formatting_and_remaps_legacy_fonts() {
    use seamora_core::converter::{CaseTransform, ConvertOptions};
    use seamora_core::richtext;

    // Encode "Cộng hòa — Tiếng Việt" into TCVN3 and format as RTF \'xx escapes inside a bold table cell.
    let tcvn_bytes =
        converter::convert_bytes("Tiếng Việt".as_bytes(), Charset::UnicodeNfc, Charset::Tcvn3)
            .unwrap();
    let mut rtf_escaped = String::new();
    for b in tcvn_bytes {
        if b < 0x80 {
            rtf_escaped.push(b as char);
        } else {
            rtf_escaped.push_str(&format!("\\'{b:02x}"));
        }
    }
    let sample_rtf = format!(
        "{{\\rtf1\\ansi{{\\fonttbl{{\\f0 .VnTime;}}{{\\f1 VNI-Helve;}}}}\\trowd\\b {rtf_escaped}\\b0\\cell\\row}}"
    );

    let opts = ConvertOptions {
        source: Some(Charset::Tcvn3),
        target: Charset::UnicodeNfc,
        strip_diacritics: false,
        case_transform: CaseTransform::Keep,
    };
    let (converted, resolved) = richtext::convert_rtf(&sample_rtf, opts, true).unwrap();
    assert_eq!(resolved, Charset::Tcvn3);
    // Formatting and table tags must remain intact.
    assert!(converted.contains("\\trowd\\b "));
    assert!(converted.contains("\\b0\\cell\\row"));
    // Legacy fonts remapped to standard Unicode equivalents.
    assert!(converted.contains("Times New Roman;"));
    assert!(converted.contains("Arial;"));
    assert!(!converted.contains(".VnTime"));
    assert!(!converted.contains("VNI-Helve"));
    // Unicode RTF escapes (\u7871? for ế, \u7879? for ệ) emitted for non-ASCII Vietnamese letters.
    assert!(converted.contains("\\u7871?"));
    assert!(converted.contains("\\u7879?"));

    // Roundtrip: decoding Unicode \uN? back from RTF with strip_diacritics=true works cleanly.
    let strip_opts = ConvertOptions {
        source: Some(Charset::UnicodeNfc),
        target: Charset::UnicodeNfc,
        strip_diacritics: true,
        case_transform: CaseTransform::Uppercase,
    };
    let (stripped, _) = richtext::convert_rtf(&converted, strip_opts, false).unwrap();
    assert!(stripped.contains("TIENG VIET"));
}

#[test]
fn p1_richtext_html_and_windows_cf_html_preserve_tables_and_styles() {
    use seamora_core::converter::{CaseTransform, ConvertOptions};
    use seamora_core::richtext;

    let tcvn_cell = converter::encode("Bảng cân đối & Báo cáo", Charset::Tcvn3).unwrap();
    let html_cell = tcvn_cell.replace('&', "&amp;");
    let sample_html = format!(
        "<html><head><style>td {{ font-family: '.VnTime'; font-weight: bold; }}</style></head><body><table><tr><td style=\"font-family: VNI-Times\">{html_cell}</td></tr></table></body></html>"
    );

    let opts = ConvertOptions {
        source: Some(Charset::Tcvn3),
        target: Charset::UnicodeNfc,
        strip_diacritics: false,
        case_transform: CaseTransform::Keep,
    };
    let (converted, resolved) = richtext::convert_html(&sample_html, opts, true).unwrap();
    assert_eq!(resolved, Charset::Tcvn3);
    assert!(converted.contains("<table><tr><td style=\"font-family: Times New Roman\">"));
    assert!(converted.contains("font-family: 'Times New Roman'"));
    assert!(converted.contains("Bảng cân đối &amp; Báo cáo"));

    // Windows CF_HTML wrap & unwrap roundtrip with exact byte offsets.
    let wrapped = richtext::wrap_windows_cf_html(&converted);
    assert!(wrapped.starts_with("Version:0.9\r\nStartHTML:"));
    let unwrapped = richtext::unwrap_windows_cf_html(&wrapped);
    assert!(unwrapped.contains("Bảng cân đối &amp; Báo cáo"));
    assert!(unwrapped.contains("<!--StartFragment-->"));
    assert!(unwrapped.contains("<!--EndFragment-->"));
}

#[test]
fn p2_money_vi_accounting_words_edge_cases() {
    use seamora_core::money_vi::{
        MoneyFormatOptions, MoneyParseError, QUICK_SYMBOLS, number_to_vietnamese_words,
    };

    let def = MoneyFormatOptions::default();
    assert_eq!(
        number_to_vietnamese_words("0", def).unwrap(),
        "Không đồng chẵn"
    );
    assert_eq!(
        number_to_vietnamese_words("15", def).unwrap(),
        "Mười lăm đồng chẵn"
    );
    assert_eq!(
        number_to_vietnamese_words("21", def).unwrap(),
        "Hai mươi mốt đồng chẵn"
    );
    assert_eq!(
        number_to_vietnamese_words("24", def).unwrap(),
        "Hai mươi tư đồng chẵn"
    );
    assert_eq!(
        number_to_vietnamese_words("105", def).unwrap(),
        "Một trăm linh năm đồng chẵn"
    );
    assert_eq!(
        number_to_vietnamese_words("1.250.000", def).unwrap(),
        "Một triệu hai trăm năm mươi nghìn đồng chẵn"
    );
    assert_eq!(
        number_to_vietnamese_words("1.005.000.000 VNĐ", def).unwrap(),
        "Một tỷ không trăm linh năm triệu đồng chẵn"
    );
    assert_eq!(
        number_to_vietnamese_words("-500.000₫", def).unwrap(),
        "Âm năm trăm nghìn đồng chẵn"
    );
    // Decimals omit "chẵn"
    assert_eq!(
        number_to_vietnamese_words("15,5", def).unwrap(),
        "Mười lăm phẩy năm đồng"
    );

    // Southern "lẻ" & no currency suffix
    let southern = MoneyFormatOptions {
        currency_suffix: false,
        chan_suffix: false,
        capitalize_first: true,
        use_le: true,
    };
    assert_eq!(
        number_to_vietnamese_words("105", southern).unwrap(),
        "Một trăm lẻ năm"
    );

    // Validation errors
    assert_eq!(
        number_to_vietnamese_words("   ", def),
        Err(MoneyParseError::Empty)
    );
    assert_eq!(
        number_to_vietnamese_words("12ab34", def),
        Err(MoneyParseError::InvalidFormat)
    );
    assert_eq!(
        number_to_vietnamese_words("10000000000000000000", def),
        Err(MoneyParseError::TooLarge)
    );

    // Quick symbols table integrity: all triggers are non-empty ASCII alphanumeric
    assert_eq!(QUICK_SYMBOLS.len(), 16);
    for sym in QUICK_SYMBOLS {
        assert!(!sym.symbol.is_empty());
        assert!(
            sym.macro_key.chars().all(|c| c.is_ascii_alphanumeric()),
            "macro_key {} must be ASCII alphanumeric for engine/EN-macro triggering",
            sym.macro_key
        );
    }
}

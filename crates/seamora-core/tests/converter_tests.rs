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

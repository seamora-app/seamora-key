use std::io::Cursor;

#[cfg(target_os = "macos")]
const VN_TRAY_PNG: &[u8] = include_bytes!("../../../assets/icons/VN_36.png");
#[cfg(target_os = "macos")]
const EN_TRAY_PNG: &[u8] = include_bytes!("../../../assets/icons/EN_36.png");
#[cfg(target_os = "macos")]
const VN_MONO_TRAY_PNG: &[u8] = include_bytes!("../../../assets/icons/VN_mono_36.png");
#[cfg(target_os = "macos")]
const EN_MONO_TRAY_PNG: &[u8] = include_bytes!("../../../assets/icons/EN_mono_36.png");

#[cfg(not(target_os = "macos"))]
const VN_TRAY_PNG: &[u8] = include_bytes!("../../../assets/icons/VN_32.png");
#[cfg(not(target_os = "macos"))]
const EN_TRAY_PNG: &[u8] = include_bytes!("../../../assets/icons/EN_32.png");
#[cfg(not(target_os = "macos"))]
const VN_MONO_TRAY_PNG: &[u8] = include_bytes!("../../../assets/icons/VN_mono_32.png");
#[cfg(not(target_os = "macos"))]
const EN_MONO_TRAY_PNG: &[u8] = include_bytes!("../../../assets/icons/EN_mono_32.png");

const WINDOW_ICON_PNG: &[u8] = include_bytes!("../../../assets/icons/AppIcon_64.png");

// macOS menu items render into an 18x18pt slot (36x36 physical pixels at @2x Retina).
// Embedding pixel-snapped 36x36 PNGs maps 1:1 with zero fractional resampling.
#[cfg(target_os = "macos")]
const MENU_FLAG_VN_PNG: &[u8] = include_bytes!("../../../assets/icons/menu/menu_flag_vn_36.png");
#[cfg(target_os = "macos")]
const MENU_FLAG_EN_PNG: &[u8] = include_bytes!("../../../assets/icons/menu/menu_flag_en_36.png");
#[cfg(target_os = "macos")]
const MENU_PANEL_PNG: &[u8] = include_bytes!("../../../assets/icons/menu/menu_panel_36.png");
#[cfg(target_os = "macos")]
const MENU_CONVERT_PNG: &[u8] = include_bytes!("../../../assets/icons/menu/menu_convert_36.png");
#[cfg(target_os = "macos")]
const MENU_CLIPBOARD_PNG: &[u8] =
    include_bytes!("../../../assets/icons/menu/menu_clipboard_36.png");
#[cfg(target_os = "macos")]
const MENU_MIC_PNG: &[u8] = include_bytes!("../../../assets/icons/menu/menu_mic_36.png");
#[cfg(target_os = "macos")]
const MENU_MIC_STOP_PNG: &[u8] = include_bytes!("../../../assets/icons/menu/menu_mic_stop_36.png");
#[cfg(target_os = "macos")]
const MENU_SHIELD_PNG: &[u8] = include_bytes!("../../../assets/icons/menu/menu_shield_36.png");
#[cfg(target_os = "macos")]
const MENU_EXIT_PNG: &[u8] = include_bytes!("../../../assets/icons/menu/menu_exit_36.png");

#[cfg(not(target_os = "macos"))]
const MENU_FLAG_VN_PNG: &[u8] = include_bytes!("../../../assets/icons/VN_32.png");
#[cfg(not(target_os = "macos"))]
const MENU_FLAG_EN_PNG: &[u8] = include_bytes!("../../../assets/icons/EN_32.png");
#[cfg(not(target_os = "macos"))]
const MENU_PANEL_PNG: &[u8] = include_bytes!("../../../assets/icons/menu/menu_panel.png");
#[cfg(not(target_os = "macos"))]
const MENU_CONVERT_PNG: &[u8] = include_bytes!("../../../assets/icons/menu/menu_convert.png");
#[cfg(not(target_os = "macos"))]
const MENU_CLIPBOARD_PNG: &[u8] = include_bytes!("../../../assets/icons/menu/menu_clipboard.png");
#[cfg(not(target_os = "macos"))]
const MENU_MIC_PNG: &[u8] = include_bytes!("../../../assets/icons/menu/menu_mic.png");
#[cfg(not(target_os = "macos"))]
const MENU_MIC_STOP_PNG: &[u8] = include_bytes!("../../../assets/icons/menu/menu_mic_stop.png");
#[cfg(not(target_os = "macos"))]
const MENU_EXIT_PNG: &[u8] = include_bytes!("../../../assets/icons/menu/menu_exit.png");

pub struct RgbaImage {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

fn decode_png_rgba(bytes: &[u8]) -> RgbaImage {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().expect("embedded PNG header valid");
    let mut buf = vec![0u8; reader.output_buffer_size().expect("PNG buffer size")];
    let info = reader
        .next_frame(&mut buf)
        .expect("embedded PNG frame valid");
    buf.truncate(info.buffer_size());

    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for &[r, g, b] in buf.as_chunks::<3>().0 {
                out.extend_from_slice(&[r, g, b, 255]);
            }
            out
        }
        other => panic!("Unsupported embedded icon color type: {other:?}"),
    };

    RgbaImage {
        rgba,
        width: info.width,
        height: info.height,
    }
}

fn load_tray_icon(bytes: &[u8]) -> tray_icon::Icon {
    let img = decode_png_rgba(bytes);
    #[cfg(target_os = "macos")]
    {
        // 36x36px at scale 2.0 => crisp 18x18pt (18x13.5pt flag) matching native macOS menu bar items.
        tray_icon::Icon::from_rgba_with_scale(img.rgba, img.width, img.height, 2.0)
            .expect("macOS Retina tray icon valid")
    }
    #[cfg(not(target_os = "macos"))]
    {
        tray_icon::Icon::from_rgba(img.rgba, img.width, img.height).expect("tray icon valid")
    }
}

pub fn vn_tray_icon() -> tray_icon::Icon {
    load_tray_icon(VN_TRAY_PNG)
}

pub fn en_tray_icon() -> tray_icon::Icon {
    load_tray_icon(EN_TRAY_PNG)
}

pub fn vn_mono_tray_icon() -> tray_icon::Icon {
    load_tray_icon(VN_MONO_TRAY_PNG)
}

pub fn en_mono_tray_icon() -> tray_icon::Icon {
    load_tray_icon(EN_MONO_TRAY_PNG)
}

pub fn window_icon() -> Option<iced::window::Icon> {
    let img = decode_png_rgba(WINDOW_ICON_PNG);
    iced::window::icon::from_rgba(img.rgba, img.width, img.height).ok()
}

/// Pre-decoded icon set for every native tray context-menu item.
pub struct MenuIcons {
    pub flag_vn: tray_icon::menu::Icon,
    pub flag_en: tray_icon::menu::Icon,
    pub mic: tray_icon::menu::Icon,
    pub mic_stop: tray_icon::menu::Icon,
    pub panel: tray_icon::menu::Icon,
    pub convert: tray_icon::menu::Icon,
    pub clipboard: tray_icon::menu::Icon,
    #[cfg(target_os = "macos")]
    pub shield: tray_icon::menu::Icon,
    #[cfg(target_os = "macos")]
    pub shield_alert: tray_icon::menu::Icon,
    pub exit: tray_icon::menu::Icon,
}

fn menu_rgba_icon(bytes: &[u8]) -> tray_icon::menu::Icon {
    let img = decode_png_rgba(bytes);
    tray_icon::menu::Icon::from_rgba(img.rgba, img.width, img.height).expect("menu icon valid")
}

/// Recolor a pure alpha-mask PNG to a solid RGB tint while preserving anti-aliased alpha.
fn menu_tinted_icon(bytes: &[u8], rgb: [u8; 3]) -> tray_icon::menu::Icon {
    let mut img = decode_png_rgba(bytes);
    for px in img.rgba.as_chunks_mut::<4>().0 {
        if px[3] > 0 {
            px[0] = rgb[0];
            px[1] = rgb[1];
            px[2] = rgb[2];
        }
    }
    tray_icon::menu::Icon::from_rgba(img.rgba, img.width, img.height)
        .expect("tinted menu icon valid")
}

/// On macOS, action icons are pure-black alpha masks passed to `set_icon_templated` so AppKit
/// adapts them automatically for Light/Dark Mode and hover selection. On Windows/Linux, tint
/// them to crisp neutral slate `#4B5563` for balanced visibility across light & dark menus.
fn menu_action_icon(bytes: &[u8]) -> tray_icon::menu::Icon {
    #[cfg(target_os = "macos")]
    {
        menu_rgba_icon(bytes)
    }
    #[cfg(not(target_os = "macos"))]
    {
        menu_tinted_icon(bytes, [0x4B, 0x55, 0x63])
    }
}

pub fn menu_icons() -> MenuIcons {
    MenuIcons {
        flag_vn: menu_rgba_icon(MENU_FLAG_VN_PNG),
        flag_en: menu_rgba_icon(MENU_FLAG_EN_PNG),
        mic: menu_action_icon(MENU_MIC_PNG),
        mic_stop: menu_tinted_icon(MENU_MIC_STOP_PNG, [0xDC, 0x26, 0x26]),
        panel: menu_action_icon(MENU_PANEL_PNG),
        convert: menu_action_icon(MENU_CONVERT_PNG),
        clipboard: menu_action_icon(MENU_CLIPBOARD_PNG),
        #[cfg(target_os = "macos")]
        shield: menu_action_icon(MENU_SHIELD_PNG),
        #[cfg(target_os = "macos")]
        shield_alert: menu_tinted_icon(MENU_SHIELD_PNG, [0xD9, 0x77, 0x06]),
        exit: menu_action_icon(MENU_EXIT_PNG),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_tray_and_mono_icons_decode_with_alpha() {
        for (name, bytes) in [
            ("VN", VN_TRAY_PNG),
            ("EN", EN_TRAY_PNG),
            ("VN_mono", VN_MONO_TRAY_PNG),
            ("EN_mono", EN_MONO_TRAY_PNG),
        ] {
            let img = decode_png_rgba(bytes);
            assert_eq!(img.width, img.height, "{name} should be square");
            assert_eq!(
                img.rgba.len(),
                (img.width * img.height * 4) as usize,
                "{name} RGBA buffer length mismatch"
            );
            // Top-left corner outside the 4:3 flag tile must be transparent
            assert_eq!(img.rgba[3], 0, "{name} corner should be transparent");
            assert!(
                img.rgba.as_chunks::<4>().0.iter().any(|p| p[3] == 255),
                "{name} must contain opaque pixels"
            );
        }

        // Monochrome VN star center must be cut out (alpha == 0)
        let vn_mono = decode_png_rgba(VN_MONO_TRAY_PNG);
        let center_idx = ((vn_mono.height / 2) * vn_mono.width + (vn_mono.width / 2)) as usize * 4;
        assert_eq!(
            vn_mono.rgba[center_idx + 3],
            0,
            "VN monochrome star center should be transparent cutout"
        );
    }

    #[test]
    fn embedded_menu_icons_decode_as_expected_rgba() {
        let expected_size = if cfg!(target_os = "macos") { 36 } else { 32 };
        let mut items: Vec<(&str, &[u8])> = vec![
            ("flag_vn", MENU_FLAG_VN_PNG),
            ("flag_en", MENU_FLAG_EN_PNG),
            ("panel", MENU_PANEL_PNG),
            ("convert", MENU_CONVERT_PNG),
            ("clipboard", MENU_CLIPBOARD_PNG),
            ("mic", MENU_MIC_PNG),
            ("mic_stop", MENU_MIC_STOP_PNG),
            ("exit", MENU_EXIT_PNG),
        ];
        #[cfg(target_os = "macos")]
        items.push(("shield", MENU_SHIELD_PNG));

        for (name, bytes) in items {
            let img = decode_png_rgba(bytes);
            assert_eq!(
                (img.width, img.height),
                (expected_size, expected_size),
                "{name} must be {expected_size}x{expected_size}"
            );
            assert_eq!(
                img.rgba[3], 0,
                "{name} top-left corner should be transparent"
            );
            assert!(
                img.rgba.as_chunks::<4>().0.iter().any(|p| p[3] > 200),
                "{name} must contain visible icon strokes"
            );
        }

        // Ensure MenuIcons constructs cleanly without panicking
        let _icons = menu_icons();
    }
}

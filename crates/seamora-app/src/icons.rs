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
const VN_TRAY_PNG: &[u8] = include_bytes!("../../../assets/icons/VN_64.png");
#[cfg(not(target_os = "macos"))]
const EN_TRAY_PNG: &[u8] = include_bytes!("../../../assets/icons/EN_64.png");
#[cfg(not(target_os = "macos"))]
const VN_MONO_TRAY_PNG: &[u8] = include_bytes!("../../../assets/icons/VN_mono_64.png");
#[cfg(not(target_os = "macos"))]
const EN_MONO_TRAY_PNG: &[u8] = include_bytes!("../../../assets/icons/EN_mono_64.png");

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
const MENU_FLAG_VN_PNG: &[u8] = include_bytes!("../../../assets/icons/VN_64.png");
#[cfg(not(target_os = "macos"))]
const MENU_FLAG_EN_PNG: &[u8] = include_bytes!("../../../assets/icons/EN_64.png");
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

/// Resample a square RGBA image to `target × target` in premultiplied alpha space
/// (area-box averaging for downscaling, bilinear interpolation for upscaling) so icons stay
/// crisp with zero dark fringes across every Windows DPI scale (100%–300%).
#[cfg(any(not(target_os = "macos"), test))]
pub fn resample_rgba_square(src: &RgbaImage, target: u32) -> RgbaImage {
    if src.width == target && src.height == target {
        return RgbaImage {
            rgba: src.rgba.clone(),
            width: src.width,
            height: src.height,
        };
    }
    let sw = src.width as f32;
    let sh = src.height as f32;
    let dw = target as usize;
    let mut out = vec![0u8; dw * dw * 4];

    if target < src.width {
        let scale_x = sw / target as f32;
        let scale_y = sh / target as f32;
        for dy in 0..dw {
            let sy0 = dy as f32 * scale_y;
            let sy1 = (dy + 1) as f32 * scale_y;
            let iy0 = (sy0.floor() as usize).min(src.height as usize - 1);
            let iy1 = (sy1.ceil() as usize).min(src.height as usize);
            for dx in 0..dw {
                let sx0 = dx as f32 * scale_x;
                let sx1 = (dx + 1) as f32 * scale_x;
                let ix0 = (sx0.floor() as usize).min(src.width as usize - 1);
                let ix1 = (sx1.ceil() as usize).min(src.width as usize);

                let mut acc_r = 0.0f32;
                let mut acc_g = 0.0f32;
                let mut acc_b = 0.0f32;
                let mut acc_a = 0.0f32;
                let mut total_w = 0.0f32;

                for sy in iy0..iy1 {
                    let wy = (sy1.min((sy + 1) as f32) - sy0.max(sy as f32)).max(0.0);
                    for sx in ix0..ix1 {
                        let wx = (sx1.min((sx + 1) as f32) - sx0.max(sx as f32)).max(0.0);
                        let w = wx * wy;
                        if w <= 0.0 {
                            continue;
                        }
                        let off = (sy * src.width as usize + sx) * 4;
                        let a = src.rgba[off + 3] as f32 / 255.0;
                        acc_r += (src.rgba[off] as f32) * a * w;
                        acc_g += (src.rgba[off + 1] as f32) * a * w;
                        acc_b += (src.rgba[off + 2] as f32) * a * w;
                        acc_a += a * w;
                        total_w += w;
                    }
                }
                let out_off = (dy * dw + dx) * 4;
                if total_w > 0.0 && acc_a > 1e-6 {
                    let a_norm = (acc_a / total_w).clamp(0.0, 1.0);
                    out[out_off] = (acc_r / acc_a).round().clamp(0.0, 255.0) as u8;
                    out[out_off + 1] = (acc_g / acc_a).round().clamp(0.0, 255.0) as u8;
                    out[out_off + 2] = (acc_b / acc_a).round().clamp(0.0, 255.0) as u8;
                    out[out_off + 3] = (a_norm * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    } else {
        for dy in 0..dw {
            let fy = ((dy as f32 + 0.5) * sh / target as f32 - 0.5).clamp(0.0, sh - 1.0);
            let y0 = fy.floor() as usize;
            let y1 = (y0 + 1).min(src.height as usize - 1);
            let ty = fy - y0 as f32;
            for dx in 0..dw {
                let fx = ((dx as f32 + 0.5) * sw / target as f32 - 0.5).clamp(0.0, sw - 1.0);
                let x0 = fx.floor() as usize;
                let x1 = (x0 + 1).min(src.width as usize - 1);
                let tx = fx - x0 as f32;

                let samples = [
                    (x0, y0, (1.0 - tx) * (1.0 - ty)),
                    (x1, y0, tx * (1.0 - ty)),
                    (x0, y1, (1.0 - tx) * ty),
                    (x1, y1, tx * ty),
                ];
                let mut acc_r = 0.0f32;
                let mut acc_g = 0.0f32;
                let mut acc_b = 0.0f32;
                let mut acc_a = 0.0f32;
                for (sx, sy, w) in samples {
                    let off = (sy * src.width as usize + sx) * 4;
                    let a = src.rgba[off + 3] as f32 / 255.0;
                    acc_r += (src.rgba[off] as f32) * a * w;
                    acc_g += (src.rgba[off + 1] as f32) * a * w;
                    acc_b += (src.rgba[off + 2] as f32) * a * w;
                    acc_a += a * w;
                }
                let out_off = (dy * dw + dx) * 4;
                if acc_a > 1e-6 {
                    out[out_off] = (acc_r / acc_a).round().clamp(0.0, 255.0) as u8;
                    out[out_off + 1] = (acc_g / acc_a).round().clamp(0.0, 255.0) as u8;
                    out[out_off + 2] = (acc_b / acc_a).round().clamp(0.0, 255.0) as u8;
                    out[out_off + 3] = (acc_a * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }

    RgbaImage {
        rgba: out,
        width: target,
        height: target,
    }
}

#[cfg(not(target_os = "macos"))]
fn target_tray_icon_size() -> u32 {
    #[cfg(target_os = "windows")]
    {
        seamora_platform::windows::tray_menu::small_icon_size()
    }
    #[cfg(not(target_os = "windows"))]
    {
        32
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
        let resized = resample_rgba_square(&img, target_tray_icon_size());
        tray_icon::Icon::from_rgba(resized.rgba, resized.width, resized.height)
            .expect("tray icon valid")
    }
}

#[cfg(not(target_os = "macos"))]
fn load_tinted_tray_icon(bytes: &[u8], rgb: [u8; 3]) -> tray_icon::Icon {
    let img = decode_png_rgba(bytes);
    let mut resized = resample_rgba_square(&img, target_tray_icon_size());
    for px in resized.rgba.as_chunks_mut::<4>().0 {
        if px[3] > 0 {
            px[0] = rgb[0];
            px[1] = rgb[1];
            px[2] = rgb[2];
        }
    }
    tray_icon::Icon::from_rgba(resized.rgba, resized.width, resized.height)
        .expect("tinted tray icon valid")
}

pub fn vn_tray_icon() -> tray_icon::Icon {
    load_tray_icon(VN_TRAY_PNG)
}

pub fn en_tray_icon() -> tray_icon::Icon {
    load_tray_icon(EN_TRAY_PNG)
}

#[cfg(target_os = "macos")]
pub fn vn_mono_tray_icon() -> tray_icon::Icon {
    load_tray_icon(VN_MONO_TRAY_PNG)
}

#[cfg(target_os = "macos")]
pub fn en_mono_tray_icon() -> tray_icon::Icon {
    load_tray_icon(EN_MONO_TRAY_PNG)
}

/// Monochrome tray icon pre-tinted for light or dark taskbars on Windows/Linux
/// (macOS uses `set_icon_templated` directly on the pure-black alpha mask).
#[cfg(not(target_os = "macos"))]
pub fn vn_mono_tray_icon_for_dark_bg(dark_bg: bool) -> tray_icon::Icon {
    let rgb = if dark_bg {
        [0xFF, 0xFF, 0xFF]
    } else {
        [0x11, 0x18, 0x27]
    };
    load_tinted_tray_icon(VN_MONO_TRAY_PNG, rgb)
}

#[cfg(not(target_os = "macos"))]
pub fn en_mono_tray_icon_for_dark_bg(dark_bg: bool) -> tray_icon::Icon {
    let rgb = if dark_bg {
        [0xFF, 0xFF, 0xFF]
    } else {
        [0x11, 0x18, 0x27]
    };
    load_tinted_tray_icon(EN_MONO_TRAY_PNG, rgb)
}

pub fn window_icon() -> Option<iced::window::Icon> {
    let img = decode_png_rgba(WINDOW_ICON_PNG);
    iced::window::icon::from_rgba(img.rgba, img.width, img.height).ok()
}

/// Pre-decoded icon set for native tray context-menu items on non-Windows platforms.
#[cfg(not(target_os = "windows"))]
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

#[cfg(not(target_os = "windows"))]
fn menu_rgba_icon(bytes: &[u8]) -> tray_icon::menu::Icon {
    let img = decode_png_rgba(bytes);
    tray_icon::menu::Icon::from_rgba(img.rgba, img.width, img.height).expect("menu icon valid")
}

/// Recolor a pure alpha-mask PNG to a solid RGB tint while preserving anti-aliased alpha.
#[cfg(not(target_os = "windows"))]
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
/// adapts them automatically for Light/Dark Mode and hover selection. On Linux, tint them to
/// neutral slate `#4B5563`.
#[cfg(not(target_os = "windows"))]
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

#[cfg(not(target_os = "windows"))]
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

/// Pre-decoded DPI-aware `PARGB32` Win32 `HBITMAP` icon set for native `HMENU` context-menu items
/// on Windows (bypasses `muda`'s hardcoded 16×16 menu icon crush on HiDPI displays).
#[cfg(target_os = "windows")]
pub struct WinMenuBitmaps {
    pub flag_vn: seamora_platform::windows::tray_menu::WinMenuBitmap,
    pub flag_en: seamora_platform::windows::tray_menu::WinMenuBitmap,
    pub mic: seamora_platform::windows::tray_menu::WinMenuBitmap,
    pub mic_stop: seamora_platform::windows::tray_menu::WinMenuBitmap,
    pub panel: seamora_platform::windows::tray_menu::WinMenuBitmap,
    pub convert: seamora_platform::windows::tray_menu::WinMenuBitmap,
    pub clipboard: seamora_platform::windows::tray_menu::WinMenuBitmap,
    pub exit: seamora_platform::windows::tray_menu::WinMenuBitmap,
}

#[cfg(target_os = "windows")]
fn win_menu_bitmap(
    bytes: &[u8],
    tint: Option<[u8; 3]>,
    size: u32,
) -> seamora_platform::windows::tray_menu::WinMenuBitmap {
    let decoded = decode_png_rgba(bytes);
    let mut resized = resample_rgba_square(&decoded, size);
    if let Some(rgb) = tint {
        for px in resized.rgba.as_chunks_mut::<4>().0 {
            if px[3] > 0 {
                px[0] = rgb[0];
                px[1] = rgb[1];
                px[2] = rgb[2];
            }
        }
    }
    seamora_platform::windows::tray_menu::WinMenuBitmap::from_rgba(
        &resized.rgba,
        resized.width,
        resized.height,
    )
    .expect("Windows HiDPI menu HBITMAP valid")
}

#[cfg(target_os = "windows")]
pub fn win_menu_bitmaps() -> WinMenuBitmaps {
    let size = seamora_platform::windows::tray_menu::small_icon_size();
    let slate = Some([0x37, 0x41, 0x51]);
    WinMenuBitmaps {
        flag_vn: win_menu_bitmap(MENU_FLAG_VN_PNG, None, size),
        flag_en: win_menu_bitmap(MENU_FLAG_EN_PNG, None, size),
        mic: win_menu_bitmap(MENU_MIC_PNG, slate, size),
        mic_stop: win_menu_bitmap(MENU_MIC_STOP_PNG, Some([0xDC, 0x26, 0x26]), size),
        panel: win_menu_bitmap(MENU_PANEL_PNG, slate, size),
        convert: win_menu_bitmap(MENU_CONVERT_PNG, slate, size),
        clipboard: win_menu_bitmap(MENU_CLIPBOARD_PNG, slate, size),
        exit: win_menu_bitmap(MENU_EXIT_PNG, slate, size),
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
        let items: &[(&str, &[u8], u32)] = &[
            (
                "flag_vn",
                MENU_FLAG_VN_PNG,
                if cfg!(target_os = "macos") { 36 } else { 64 },
            ),
            (
                "flag_en",
                MENU_FLAG_EN_PNG,
                if cfg!(target_os = "macos") { 36 } else { 64 },
            ),
            (
                "panel",
                MENU_PANEL_PNG,
                if cfg!(target_os = "macos") { 36 } else { 32 },
            ),
            (
                "convert",
                MENU_CONVERT_PNG,
                if cfg!(target_os = "macos") { 36 } else { 32 },
            ),
            (
                "clipboard",
                MENU_CLIPBOARD_PNG,
                if cfg!(target_os = "macos") { 36 } else { 32 },
            ),
            (
                "mic",
                MENU_MIC_PNG,
                if cfg!(target_os = "macos") { 36 } else { 32 },
            ),
            (
                "mic_stop",
                MENU_MIC_STOP_PNG,
                if cfg!(target_os = "macos") { 36 } else { 32 },
            ),
            #[cfg(target_os = "macos")]
            ("shield", MENU_SHIELD_PNG, 36),
            (
                "exit",
                MENU_EXIT_PNG,
                if cfg!(target_os = "macos") { 36 } else { 32 },
            ),
        ];

        for &(name, bytes, expected_size) in items {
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

        // Verify premultiplied resampling across all Windows DPI icon sizes (100%..300%)
        let vn = decode_png_rgba(VN_TRAY_PNG);
        for target in [16u32, 20, 24, 32, 40, 48] {
            let r = resample_rgba_square(&vn, target);
            assert_eq!((r.width, r.height), (target, target));
            assert_eq!(r.rgba.len(), (target * target * 4) as usize);
            assert_eq!(r.rgba[3], 0, "corner stays transparent at {target}px");
            assert!(
                r.rgba.as_chunks::<4>().0.iter().any(|p| p[3] > 220),
                "flag remains opaque at {target}px"
            );
        }

        // Ensure menu icon resources construct cleanly without panicking
        #[cfg(not(target_os = "windows"))]
        let _icons = menu_icons();
        #[cfg(target_os = "windows")]
        let _bitmaps = win_menu_bitmaps();
    }
}

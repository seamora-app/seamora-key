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

const SECURE_INPUT_BADGE_RGB: [u8; 3] = [0xD9, 0x77, 0x06];

struct BadgeGeometry {
    cx: f32,
    cy: f32,
    r_disc: f32,
    r_outer: f32,
    y_top: f32,
    y_bot: f32,
    r_stem: f32,
    y_dot: f32,
    r_dot: f32,
}

fn badge_geometry(width: u32, height: u32) -> BadgeGeometry {
    let w = width as f32;
    let h = height as f32;
    let size = w.min(h);
    // Disc diameter is 51% of icon height so the "!" reads clearly at 16-18pt while keeping
    // the base V/E glyph recognizable.
    let r_disc = 0.255 * size;
    let ring_width = (0.042 * size).max(1.15);
    let r_outer = r_disc + ring_width;
    let margin = 0.35;
    let cx = w - r_disc - margin;
    let cy = h - r_disc - margin;

    let y_top = cy - 0.50 * r_disc;
    let y_bot = cy + 0.02 * r_disc;
    let r_stem = (0.14 * r_disc).max(0.60);
    let y_dot = cy + 0.52 * r_disc;
    let r_dot = (0.15 * r_disc).max(0.70);

    BadgeGeometry {
        cx,
        cy,
        r_disc,
        r_outer,
        y_top,
        y_bot,
        r_stem,
        y_dot,
        r_dot,
    }
}

/// Overlay an antialiased bottom-right exclamation badge (with a thin transparent separating
/// ring) onto a tray icon's straight-alpha RGBA pixels.
///
/// When `monochrome` is `true` (macOS template / monochrome alpha mask), the badge disc is opaque
/// black with the `"!"` glyph cut out as transparent alpha so template tinting renders it cleanly.
pub fn add_secure_input_badge(src: &RgbaImage, monochrome: bool) -> RgbaImage {
    let expected = (src.width as usize)
        .checked_mul(src.height as usize)
        .and_then(|n| n.checked_mul(4));
    if src.width == 0 || src.height == 0 || expected != Some(src.rgba.len()) {
        return RgbaImage {
            rgba: src.rgba.clone(),
            width: src.width,
            height: src.height,
        };
    }

    let g = badge_geometry(src.width, src.height);
    let mut out = src.rgba.clone();
    let w = src.width as usize;
    let [badge_r, badge_g, badge_b] = SECURE_INPUT_BADGE_RGB.map(f32::from);

    for y in 0..src.height as usize {
        let py = y as f32 + 0.5;
        let dy = py - g.cy;
        for x in 0..w {
            let px = x as f32 + 0.5;
            let dx = px - g.cx;
            let dist_c = dx.hypot(dy);
            let ring_cov = (0.5 - (dist_c - g.r_outer)).clamp(0.0, 1.0);
            if ring_cov <= 0.0 {
                continue;
            }

            let disc_cov = (0.5 - (dist_c - g.r_disc)).clamp(0.0, 1.0);
            let sd_stem = dx.hypot(py - py.clamp(g.y_top, g.y_bot)) - g.r_stem;
            let sd_dot = dx.hypot(py - g.y_dot) - g.r_dot;
            let glyph_cov = (0.5 - sd_stem.min(sd_dot)).clamp(0.0, 1.0);

            let off = (y * w + x) * 4;
            let src_r = f32::from(src.rgba[off]);
            let src_g = f32::from(src.rgba[off + 1]);
            let src_b = f32::from(src.rgba[off + 2]);
            let base_a = (f32::from(src.rgba[off + 3]) / 255.0) * (1.0 - ring_cov);

            let (fg_r, fg_g, fg_b, fg_a) = if monochrome {
                (0.0, 0.0, 0.0, disc_cov * (1.0 - glyph_cov))
            } else {
                let r = badge_r * (1.0 - glyph_cov) + 255.0 * glyph_cov;
                let gr = badge_g * (1.0 - glyph_cov) + 255.0 * glyph_cov;
                let b = badge_b * (1.0 - glyph_cov) + 255.0 * glyph_cov;
                (r, gr, b, disc_cov)
            };

            let out_a = fg_a + base_a * (1.0 - fg_a);
            if out_a <= 1e-6 {
                out[off..off + 4].copy_from_slice(&[0, 0, 0, 0]);
            } else {
                let base_w = base_a * (1.0 - fg_a);
                out[off] = ((fg_r * fg_a + src_r * base_w) / out_a)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                out[off + 1] = ((fg_g * fg_a + src_g * base_w) / out_a)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                out[off + 2] = ((fg_b * fg_a + src_b * base_w) / out_a)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                out[off + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }

    RgbaImage {
        rgba: out,
        width: src.width,
        height: src.height,
    }
}

/// On/off switch glyph for a two-state menu item. It sits in the icon column, so the item's text
/// lines up with its neighbours (a native check mark lives in a different column).
///
/// On is an accent pill with a white knob on the right; off is an outline with the knob on the left.
fn switch_glyph(size: u32, on: bool, off_rgb: [u8; 3]) -> RgbaImage {
    const ON_RGB: [u8; 3] = [0x0F, 0x6C, 0xBD];
    let n = size as f32;
    let (half_w, r) = (0.46 * n, 0.27 * n);
    let stroke = (0.075 * n).max(1.2);
    let c = n / 2.0;
    let knob_x = if on { c + half_w - r } else { c - half_w + r };
    let knob_r = if on { r - stroke } else { r - 2.0 * stroke };
    let coverage = |distance: f32| (0.5 - distance).clamp(0.0, 1.0);
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let axis_x = px.clamp(c - half_w + r, c + half_w - r);
            let pill = (px - axis_x).hypot(py - c) - r;
            let knob = coverage((px - knob_x).hypot(py - c) - knob_r);
            let (rgb, alpha) = if on {
                let mix = |ch: u8| (f32::from(ch) * (1.0 - knob) + 255.0 * knob).round() as u8;
                (ON_RGB.map(mix), coverage(pill))
            } else {
                let outline = coverage(pill) - coverage(pill + stroke);
                (off_rgb, outline.max(knob))
            };
            rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], (alpha * 255.0).round() as u8]);
        }
    }
    RgbaImage {
        rgba,
        width: size,
        height: size,
    }
}

#[cfg(not(target_os = "windows"))]
fn menu_switch_icon(on: bool) -> tray_icon::menu::Icon {
    // Off is a template mask on macOS and slate elsewhere, like the other action icons.
    let off_rgb = if cfg!(target_os = "macos") {
        [0, 0, 0]
    } else {
        [0x4B, 0x55, 0x63]
    };
    let img = switch_glyph(36, on, off_rgb);
    tray_icon::menu::Icon::from_rgba(img.rgba, img.width, img.height).expect("switch icon valid")
}

#[cfg(target_os = "windows")]
fn win_switch_bitmap(on: bool, size: u32) -> seamora_platform::windows::tray_menu::WinMenuBitmap {
    let img = switch_glyph(size, on, [0x37, 0x41, 0x51]);
    seamora_platform::windows::tray_menu::WinMenuBitmap::from_rgba(&img.rgba, size, size)
        .expect("switch HBITMAP valid")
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

fn prepare_tray_rgba(bytes: &[u8]) -> RgbaImage {
    let img = decode_png_rgba(bytes);
    #[cfg(target_os = "macos")]
    {
        img
    }
    #[cfg(not(target_os = "macos"))]
    {
        resample_rgba_square(&img, target_tray_icon_size())
    }
}

fn build_tray_icon(img: RgbaImage) -> tray_icon::Icon {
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

fn load_tray_icon(bytes: &[u8]) -> tray_icon::Icon {
    build_tray_icon(prepare_tray_rgba(bytes))
}

fn load_badged_tray_icon(bytes: &[u8], monochrome: bool) -> tray_icon::Icon {
    let base = prepare_tray_rgba(bytes);
    build_tray_icon(add_secure_input_badge(&base, monochrome))
}

#[cfg(not(target_os = "macos"))]
fn load_tinted_tray_icon(bytes: &[u8], rgb: [u8; 3], badged: bool) -> tray_icon::Icon {
    let mut img = prepare_tray_rgba(bytes);
    if badged {
        img = add_secure_input_badge(&img, true);
    }
    for px in img.rgba.as_chunks_mut::<4>().0 {
        if px[3] > 0 {
            px[0] = rgb[0];
            px[1] = rgb[1];
            px[2] = rgb[2];
        }
    }
    build_tray_icon(img)
}

pub fn vn_tray_icon() -> tray_icon::Icon {
    load_tray_icon(VN_TRAY_PNG)
}

pub fn en_tray_icon() -> tray_icon::Icon {
    load_tray_icon(EN_TRAY_PNG)
}

pub fn vn_badged_tray_icon() -> tray_icon::Icon {
    load_badged_tray_icon(VN_TRAY_PNG, false)
}

pub fn en_badged_tray_icon() -> tray_icon::Icon {
    load_badged_tray_icon(EN_TRAY_PNG, false)
}

#[cfg(target_os = "macos")]
pub fn vn_mono_tray_icon() -> tray_icon::Icon {
    load_tray_icon(VN_MONO_TRAY_PNG)
}

#[cfg(target_os = "macos")]
pub fn en_mono_tray_icon() -> tray_icon::Icon {
    load_tray_icon(EN_MONO_TRAY_PNG)
}

#[cfg(target_os = "macos")]
pub fn vn_mono_badged_tray_icon() -> tray_icon::Icon {
    load_badged_tray_icon(VN_MONO_TRAY_PNG, true)
}

#[cfg(target_os = "macos")]
pub fn en_mono_badged_tray_icon() -> tray_icon::Icon {
    load_badged_tray_icon(EN_MONO_TRAY_PNG, true)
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
    load_tinted_tray_icon(VN_MONO_TRAY_PNG, rgb, false)
}

#[cfg(not(target_os = "macos"))]
pub fn en_mono_tray_icon_for_dark_bg(dark_bg: bool) -> tray_icon::Icon {
    let rgb = if dark_bg {
        [0xFF, 0xFF, 0xFF]
    } else {
        [0x11, 0x18, 0x27]
    };
    load_tinted_tray_icon(EN_MONO_TRAY_PNG, rgb, false)
}

#[cfg(not(target_os = "macos"))]
pub fn vn_mono_badged_tray_icon_for_dark_bg(dark_bg: bool) -> tray_icon::Icon {
    let rgb = if dark_bg {
        [0xFF, 0xFF, 0xFF]
    } else {
        [0x11, 0x18, 0x27]
    };
    load_tinted_tray_icon(VN_MONO_TRAY_PNG, rgb, true)
}

#[cfg(not(target_os = "macos"))]
pub fn en_mono_badged_tray_icon_for_dark_bg(dark_bg: bool) -> tray_icon::Icon {
    let rgb = if dark_bg {
        [0xFF, 0xFF, 0xFF]
    } else {
        [0x11, 0x18, 0x27]
    };
    load_tinted_tray_icon(EN_MONO_TRAY_PNG, rgb, true)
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
    pub panel: tray_icon::menu::Icon,
    pub convert: tray_icon::menu::Icon,
    pub clipboard: tray_icon::menu::Icon,
    #[cfg(target_os = "macos")]
    pub shield: tray_icon::menu::Icon,
    #[cfg(target_os = "macos")]
    pub shield_alert: tray_icon::menu::Icon,
    pub switch_on: tray_icon::menu::Icon,
    pub switch_off: tray_icon::menu::Icon,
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
        panel: menu_action_icon(MENU_PANEL_PNG),
        convert: menu_action_icon(MENU_CONVERT_PNG),
        clipboard: menu_action_icon(MENU_CLIPBOARD_PNG),
        #[cfg(target_os = "macos")]
        shield: menu_action_icon(MENU_SHIELD_PNG),
        #[cfg(target_os = "macos")]
        shield_alert: menu_tinted_icon(MENU_SHIELD_PNG, SECURE_INPUT_BADGE_RGB),
        switch_on: menu_switch_icon(true),
        switch_off: menu_switch_icon(false),
        exit: menu_action_icon(MENU_EXIT_PNG),
    }
}

/// Pre-decoded DPI-aware `PARGB32` Win32 `HBITMAP` icon set for native `HMENU` context-menu items
/// on Windows (bypasses `muda`'s hardcoded 16×16 menu icon crush on HiDPI displays).
#[cfg(target_os = "windows")]
pub struct WinMenuBitmaps {
    pub flag_vn: seamora_platform::windows::tray_menu::WinMenuBitmap,
    pub flag_en: seamora_platform::windows::tray_menu::WinMenuBitmap,
    pub panel: seamora_platform::windows::tray_menu::WinMenuBitmap,
    pub convert: seamora_platform::windows::tray_menu::WinMenuBitmap,
    pub clipboard: seamora_platform::windows::tray_menu::WinMenuBitmap,
    pub switch_on: seamora_platform::windows::tray_menu::WinMenuBitmap,
    pub switch_off: seamora_platform::windows::tray_menu::WinMenuBitmap,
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
        panel: win_menu_bitmap(MENU_PANEL_PNG, slate, size),
        convert: win_menu_bitmap(MENU_CONVERT_PNG, slate, size),
        clipboard: win_menu_bitmap(MENU_CLIPBOARD_PNG, slate, size),
        switch_on: win_switch_bitmap(true, size),
        switch_off: win_switch_bitmap(false, size),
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

    #[test]
    fn switch_glyph_shows_the_knob_on_the_side_of_its_state() {
        for size in [16u32, 20, 24, 32, 36, 48] {
            let on = switch_glyph(size, true, [0; 3]);
            let off = switch_glyph(size, false, [0; 3]);
            let px = |img: &RgbaImage, fx: f32| {
                let (x, y) = ((fx * size as f32) as usize, size as usize / 2);
                let o = (y * size as usize + x) * 4;
                [
                    img.rgba[o],
                    img.rgba[o + 1],
                    img.rgba[o + 2],
                    img.rgba[o + 3],
                ]
            };
            assert_eq!(px(&on, 0.69), [255; 4], "{size}: on knob is right");
            assert_eq!(px(&on, 0.3), [0x0F, 0x6C, 0xBD, 255], "{size}: on fill");
            assert_eq!(px(&off, 0.31)[3], 255, "{size}: off knob is left");
            assert_eq!(px(&off, 0.65)[3], 0, "{size}: off is hollow");
        }
    }

    #[test]
    fn secure_input_badge_renders_color_and_mono_variants_accurately() {
        let cases = [
            ("VN", VN_TRAY_PNG, false),
            ("EN", EN_TRAY_PNG, false),
            ("VN_mono", VN_MONO_TRAY_PNG, true),
            ("EN_mono", EN_MONO_TRAY_PNG, true),
        ];

        for (name, bytes, monochrome) in cases {
            let base = decode_png_rgba(bytes);
            let badged = add_secure_input_badge(&base, monochrome);

            assert_eq!(
                (badged.width, badged.height),
                (base.width, base.height),
                "{name}: dimensions must stay unchanged"
            );
            assert_eq!(
                badged.rgba.len(),
                base.rgba.len(),
                "{name}: RGBA buffer length must stay unchanged"
            );
            assert_ne!(
                badged.rgba, base.rgba,
                "{name}: badged icon must differ from base"
            );

            let g = badge_geometry(base.width, base.height);
            let w = base.width as usize;

            // Every pixel outside the badge + transparent ring must be byte-for-byte untouched.
            let mut untouched_count = 0usize;
            let mut disc_pixels = 0usize;
            let mut ring_cutout_pixels = 0usize;
            let mut white_glyph_pixels = 0usize;
            let mut mono_hole_pixels = 0usize;

            for y in 0..base.height as usize {
                let py = y as f32 + 0.5;
                for x in 0..w {
                    let px = x as f32 + 0.5;
                    let off = (y * w + x) * 4;
                    let dist_c = (px - g.cx).hypot(py - g.cy);
                    if dist_c >= g.r_outer + 0.5 {
                        assert_eq!(
                            &badged.rgba[off..off + 4],
                            &base.rgba[off..off + 4],
                            "{name}: pixel ({x},{y}) outside badge+ring must remain untouched"
                        );
                        untouched_count += 1;
                    } else if dist_c > g.r_disc + 0.5 && dist_c < g.r_outer - 0.5 {
                        if base.rgba[off + 3] > 200 {
                            assert_eq!(
                                badged.rgba[off + 3],
                                0,
                                "{name}: separating ring pixel ({x},{y}) must be transparent"
                            );
                            ring_cutout_pixels += 1;
                        }
                    } else if dist_c < g.r_disc - 0.5 {
                        let sd_stem = (px - g.cx).hypot(py - py.clamp(g.y_top, g.y_bot)) - g.r_stem;
                        let sd_dot = (px - g.cx).hypot(py - g.y_dot) - g.r_dot;
                        let sd_glyph = sd_stem.min(sd_dot);
                        let p = &badged.rgba[off..off + 4];
                        if sd_glyph <= -0.5 {
                            if monochrome {
                                assert_eq!(
                                    p[3], 0,
                                    "{name}: mono glyph pixel ({x},{y}) must be a transparent hole"
                                );
                                mono_hole_pixels += 1;
                            } else {
                                assert_eq!(
                                    p,
                                    &[255, 255, 255, 255],
                                    "{name}: color glyph pixel ({x},{y}) must be opaque white"
                                );
                                white_glyph_pixels += 1;
                            }
                        } else if sd_glyph >= 0.5 {
                            assert_eq!(p[3], 255, "{name}: disc pixel ({x},{y}) must be opaque");
                            if !monochrome {
                                assert_eq!(
                                    &p[..3],
                                    &SECURE_INPUT_BADGE_RGB,
                                    "{name}: color disc pixel ({x},{y}) must match badge RGB"
                                );
                            }
                            disc_pixels += 1;
                        }
                    }
                }
            }

            assert!(
                untouched_count > (w * w) / 2,
                "{name}: most of icon should stay untouched"
            );
            assert!(disc_pixels > 0, "{name}: badge disc pixels must be present");
            assert!(
                ring_cutout_pixels > 0,
                "{name}: transparent ring must carve out base flag pixels"
            );
            if monochrome {
                assert!(
                    mono_hole_pixels > 0,
                    "{name}: mono '!' glyph must cut transparent hole pixels"
                );
            } else {
                assert!(
                    white_glyph_pixels > 0,
                    "{name}: color '!' glyph must render white pixels"
                );
            }

            // Verify both stem center and dot center individually (gap in between stays opaque).
            let stem_px = (
                g.cx.floor() as usize,
                ((g.y_top + g.y_bot) * 0.5).floor() as usize,
            );
            let dot_px = (g.cx.floor() as usize, g.y_dot.floor() as usize);
            for (part, (px, py)) in [("stem", stem_px), ("dot", dot_px)] {
                let off = (py * w + px) * 4;
                if monochrome {
                    assert_eq!(
                        badged.rgba[off + 3],
                        0,
                        "{name}: mono '!' {part} must be a transparent hole"
                    );
                } else {
                    assert_eq!(
                        &badged.rgba[off..off + 4],
                        &[255, 255, 255, 255],
                        "{name}: color '!' {part} must be opaque white"
                    );
                }
            }
        }

        // Verify badge works cleanly across resampled tray icon sizes and degenerate empty input.
        let vn = decode_png_rgba(VN_TRAY_PNG);
        for target in [16u32, 24, 32, 48] {
            let resized = resample_rgba_square(&vn, target);
            let badged = add_secure_input_badge(&resized, false);
            assert_eq!((badged.width, badged.height), (target, target));
            assert_ne!(badged.rgba, resized.rgba);
        }
        let empty = RgbaImage {
            rgba: Vec::new(),
            width: 0,
            height: 0,
        };
        let empty_out = add_secure_input_badge(&empty, false);
        assert_eq!((empty_out.width, empty_out.height), (0, 0));
        assert!(empty_out.rgba.is_empty());

        // Construct all badged tray icons to verify they build cleanly without panicking.
        let _vn = vn_badged_tray_icon();
        let _en = en_badged_tray_icon();
        #[cfg(target_os = "macos")]
        {
            let _vn_m = vn_mono_badged_tray_icon();
            let _en_m = en_mono_badged_tray_icon();
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _vn_d = vn_mono_badged_tray_icon_for_dark_bg(true);
            let _en_d = en_mono_badged_tray_icon_for_dark_bg(true);
            let _vn_l = vn_mono_badged_tray_icon_for_dark_bg(false);
            let _en_l = en_mono_badged_tray_icon_for_dark_bg(false);
        }
    }

    #[test]
    fn window_icon_has_transparent_corners() {
        let img = decode_png_rgba(WINDOW_ICON_PNG);
        assert_eq!((img.width, img.height), (64, 64));
        let w = img.width as usize;
        let h = img.height as usize;
        for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
            let off = (y * w + x) * 4;
            assert_eq!(
                img.rgba[off + 3],
                0,
                "AppIcon_64.png corner ({x},{y}) must be transparent, got {:?}",
                &img.rgba[off..off + 4]
            );
        }
        let mid_off = ((h / 2) * w + (w / 2)) * 4;
        assert_eq!(
            img.rgba[mid_off + 3],
            255,
            "AppIcon_64.png center must be opaque"
        );
    }
}

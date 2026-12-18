use std::io::Cursor;

#[cfg(target_os = "macos")]
const VN_TRAY_PNG: &[u8] = include_bytes!("../../../assets/icons/VN_44.png");
#[cfg(target_os = "macos")]
const EN_TRAY_PNG: &[u8] = include_bytes!("../../../assets/icons/EN_44.png");

#[cfg(not(target_os = "macos"))]
const VN_TRAY_PNG: &[u8] = include_bytes!("../../../assets/icons/VN_32.png");
#[cfg(not(target_os = "macos"))]
const EN_TRAY_PNG: &[u8] = include_bytes!("../../../assets/icons/EN_32.png");

const WINDOW_ICON_PNG: &[u8] = include_bytes!("../../../assets/icons/AppIcon_64.png");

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

pub fn vn_tray_icon() -> tray_icon::Icon {
    let img = decode_png_rgba(VN_TRAY_PNG);
    tray_icon::Icon::from_rgba(img.rgba, img.width, img.height).expect("VN tray icon valid")
}

pub fn en_tray_icon() -> tray_icon::Icon {
    let img = decode_png_rgba(EN_TRAY_PNG);
    tray_icon::Icon::from_rgba(img.rgba, img.width, img.height).expect("EN tray icon valid")
}

/// Convert the crisp anti-aliased colored badge (with white letter inside) into a native
/// monochrome template mask (black badge with transparent anti-aliased letter cutout) for macOS menu bar (P2.2).
fn to_monochrome_template(img: RgbaImage) -> tray_icon::Icon {
    let mut mono = Vec::with_capacity(img.rgba.len());
    for &[r, g, b, a] in img.rgba.as_chunks::<4>().0 {
        let min_rgb = r.min(g).min(b) as u32;
        let cutout_alpha = ((a as u32) * (255 - min_rgb) / 255) as u8;
        mono.extend_from_slice(&[0, 0, 0, cutout_alpha]);
    }
    tray_icon::Icon::from_rgba(mono, img.width, img.height).expect("monochrome tray icon valid")
}

pub fn vn_mono_tray_icon() -> tray_icon::Icon {
    to_monochrome_template(decode_png_rgba(VN_TRAY_PNG))
}

pub fn en_mono_tray_icon() -> tray_icon::Icon {
    to_monochrome_template(decode_png_rgba(EN_TRAY_PNG))
}

pub fn window_icon() -> Option<iced::window::Icon> {
    let img = decode_png_rgba(WINDOW_ICON_PNG);
    iced::window::icon::from_rgba(img.rgba, img.width, img.height).ok()
}

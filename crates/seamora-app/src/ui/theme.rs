use std::sync::atomic::{AtomicBool, Ordering};

use iced::mouse;
use iced::overlay::menu;
use iced::theme;
use iced::widget::{
    button, canvas, checkbox, container, pick_list, rule, text, text_editor, toggler,
};
use iced::{
    Background, Border, Color, Element, Font, Length, Point, Rectangle, Renderer, Shadow, Theme,
    border,
};
use seamora_core::settings::ThemeMode;

// =============================================================================
// CakCak — Flat Light & Dark Theme Palettes (zero shadows, crisp 1px borders)
// =============================================================================

#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub canvas_bg: Color,
    pub surface_bg: Color,
    pub subtle_bg: Color,
    pub hover_bg: Color,
    pub border_hairline: Color,
    pub border_control: Color,
    pub divider: Color,
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub text_disabled: Color,
    pub accent_blue: Color,
    pub accent_hover: Color,
    pub accent_soft: Color,
    pub accent_selection: Color,
    pub mode_vi_red: Color,
    pub ok_text: Color,
    pub ok_soft: Color,
    pub ok_border: Color,
    pub warn_text: Color,
    pub warn_soft: Color,
    pub warn_border: Color,
    pub danger_text: Color,
    pub danger_soft: Color,
    pub danger_border: Color,
}

pub const LIGHT_PALETTE: ThemePalette = ThemePalette {
    canvas_bg: Color::from_rgb(0.969, 0.973, 0.980), // #F7F8FA
    surface_bg: Color::WHITE,                        // #FFFFFF
    subtle_bg: Color::from_rgb(0.953, 0.961, 0.973), // #F3F5F8
    hover_bg: Color::from_rgb(0.945, 0.957, 0.973),  // #F1F4F8
    border_hairline: Color::from_rgb(0.898, 0.910, 0.933), // #E5E8EE
    border_control: Color::from_rgb(0.820, 0.839, 0.875), // #D1D6DF
    divider: Color::from_rgb(0.933, 0.941, 0.957),   // #EEF0F4
    text_primary: Color::from_rgb(0.067, 0.094, 0.153), // #111827
    text_secondary: Color::from_rgb(0.294, 0.333, 0.388), // #4B5563
    text_muted: Color::from_rgb(0.420, 0.447, 0.502), // #6B7280
    text_disabled: Color::from_rgb(0.612, 0.639, 0.686), // #9CA3AF
    accent_blue: Color::from_rgb(0.059, 0.424, 0.741), // #0F6CBD
    accent_hover: Color::from_rgb(0.047, 0.353, 0.627), // #0C5AA0
    accent_soft: Color::from_rgb(0.929, 0.961, 0.988), // #EDF5FC
    accent_selection: Color::from_rgb(0.741, 0.851, 0.949), // #BDD9F2
    mode_vi_red: Color::from_rgb(0.784, 0.118, 0.118), // #C81E1E
    ok_text: Color::from_rgb(0.016, 0.471, 0.341),   // #047857
    ok_soft: Color::from_rgb(0.925, 0.992, 0.961),   // #ECFDF5
    ok_border: Color::from_rgb(0.655, 0.953, 0.816), // #A7F3D0
    warn_text: Color::from_rgb(0.706, 0.325, 0.035), // #B45309
    warn_soft: Color::from_rgb(1.000, 0.984, 0.922), // #FFFBEB
    warn_border: Color::from_rgb(0.992, 0.902, 0.541), // #FDE68A
    danger_text: Color::from_rgb(0.725, 0.110, 0.110), // #B91C1C
    danger_soft: Color::from_rgb(0.996, 0.949, 0.949), // #FEF2F2
    danger_border: Color::from_rgb(0.996, 0.792, 0.792), // #FECACA
};

pub const DARK_PALETTE: ThemePalette = ThemePalette {
    canvas_bg: Color::from_rgb(0.078, 0.090, 0.114), // #14171D
    surface_bg: Color::from_rgb(0.110, 0.129, 0.161), // #1C2129
    subtle_bg: Color::from_rgb(0.137, 0.161, 0.204), // #232934
    hover_bg: Color::from_rgb(0.169, 0.200, 0.251),  // #2B3340
    border_hairline: Color::from_rgb(0.176, 0.204, 0.259), // #2D3442
    border_control: Color::from_rgb(0.247, 0.286, 0.357), // #3F495B
    divider: Color::from_rgb(0.153, 0.176, 0.224),   // #272D39
    text_primary: Color::from_rgb(0.953, 0.957, 0.965), // #F3F4F6
    text_secondary: Color::from_rgb(0.780, 0.808, 0.855), // #C7CEDB
    text_muted: Color::from_rgb(0.612, 0.639, 0.686), // #9CA3AF
    text_disabled: Color::from_rgb(0.420, 0.447, 0.502), // #6B7280
    accent_blue: Color::from_rgb(0.231, 0.620, 1.000), // #3B9EFF
    accent_hover: Color::from_rgb(0.369, 0.698, 1.000), // #5EB2FF
    accent_soft: Color::from_rgb(0.102, 0.184, 0.282), // #1A2F48
    accent_selection: Color::from_rgb(0.161, 0.306, 0.482), // #294E7B
    mode_vi_red: Color::from_rgb(0.937, 0.267, 0.267), // #EF4444
    ok_text: Color::from_rgb(0.204, 0.827, 0.600),   // #34D399
    ok_soft: Color::from_rgb(0.078, 0.204, 0.161),   // #143429
    ok_border: Color::from_rgb(0.118, 0.357, 0.271), // #1E5B45
    warn_text: Color::from_rgb(0.984, 0.749, 0.141), // #FBBF24
    warn_soft: Color::from_rgb(0.224, 0.176, 0.082), // #392D15
    warn_border: Color::from_rgb(0.420, 0.3176, 0.118), // #6B511E
    danger_text: Color::from_rgb(0.973, 0.443, 0.443), // #F87171
    danger_soft: Color::from_rgb(0.243, 0.114, 0.125), // #3E1D20
    danger_border: Color::from_rgb(0.482, 0.180, 0.196), // #7B2E32
};

static IS_DARK_MODE: AtomicBool = AtomicBool::new(false);

pub fn set_dark_mode(dark: bool) {
    IS_DARK_MODE.store(dark, Ordering::Release);
}

#[inline]
pub fn p() -> &'static ThemePalette {
    if IS_DARK_MODE.load(Ordering::Acquire) {
        &DARK_PALETTE
    } else {
        &LIGHT_PALETTE
    }
}

/// OS built-in sans-serif UI font (`.SF NS` on macOS, `Segoe UI` on Windows).
pub const FONT_REGULAR: Font = Font::DEFAULT;
pub const FONT_BOLD: Font = Font {
    weight: iced::font::Weight::Bold,
    ..Font::DEFAULT
};

pub fn app_theme() -> Theme {
    let pal = p();
    Theme::custom(
        "CakCak",
        theme::Palette {
            background: pal.canvas_bg,
            text: pal.text_primary,
            primary: pal.accent_blue,
            success: pal.ok_text,
            warning: pal.warn_text,
            danger: pal.danger_text,
        },
    )
}

// =============================================================================
// Containers & Structural Surfaces
// =============================================================================

pub fn canvas_style(_theme: &Theme) -> container::Style {
    let pal = p();
    container::Style {
        background: Some(Background::Color(pal.canvas_bg)),
        text_color: Some(pal.text_primary),
        ..Default::default()
    }
}

pub fn surface_bar_style(_theme: &Theme) -> container::Style {
    let pal = p();
    container::Style {
        background: Some(Background::Color(pal.surface_bg)),
        text_color: Some(pal.text_primary),
        ..Default::default()
    }
}

pub fn card_style(_theme: &Theme) -> container::Style {
    let pal = p();
    container::Style {
        background: Some(Background::Color(pal.surface_bg)),
        text_color: Some(pal.text_primary),
        border: Border {
            color: pal.border_hairline,
            width: 1.0,
            radius: 8.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn subrow_style(_theme: &Theme) -> container::Style {
    let pal = p();
    container::Style {
        background: Some(Background::Color(pal.subtle_bg)),
        text_color: Some(pal.text_primary),
        ..Default::default()
    }
}

pub fn subrow_accent_bar(_theme: &Theme) -> container::Style {
    let pal = p();
    container::Style {
        background: Some(Background::Color(pal.border_control)),
        ..Default::default()
    }
}

pub fn pill_track_style(_theme: &Theme) -> container::Style {
    let pal = p();
    container::Style {
        background: Some(Background::Color(pal.subtle_bg)),
        border: Border {
            color: pal.border_hairline,
            width: 1.0,
            radius: 6.0.into(),
        },
        snap: true,
        ..Default::default()
    }
}

pub fn version_pill_style(_theme: &Theme) -> container::Style {
    let pal = p();
    container::Style {
        background: Some(Background::Color(pal.subtle_bg)),
        border: Border {
            color: pal.border_hairline,
            width: 1.0,
            radius: 999.0.into(),
        },
        snap: true,
        ..Default::default()
    }
}

pub fn accent_pill_style(_theme: &Theme) -> container::Style {
    let pal = p();
    container::Style {
        background: Some(Background::Color(pal.accent_soft)),
        border: Border {
            color: pal.accent_selection,
            width: 1.0,
            radius: 999.0.into(),
        },
        snap: true,
        ..Default::default()
    }
}

pub fn auto_saved_pill_style(_theme: &Theme) -> container::Style {
    let pal = p();
    container::Style {
        background: Some(Background::Color(pal.ok_soft)),
        border: Border {
            color: pal.ok_border,
            width: 1.0,
            radius: 999.0.into(),
        },
        snap: true,
        ..Default::default()
    }
}

pub fn kbd_pill_style(_theme: &Theme) -> container::Style {
    let pal = p();
    container::Style {
        background: Some(Background::Color(pal.subtle_bg)),
        border: Border {
            color: pal.border_hairline,
            width: 1.0,
            radius: 4.0.into(),
        },
        snap: true,
        ..Default::default()
    }
}

pub fn perm_banner_style(_theme: &Theme) -> container::Style {
    let pal = p();
    container::Style {
        background: Some(Background::Color(pal.danger_soft)),
        border: Border {
            color: pal.danger_border,
            width: 1.0,
            radius: 8.0.into(),
        },
        snap: true,
        ..Default::default()
    }
}

pub fn warn_banner_style(_theme: &Theme) -> container::Style {
    let pal = p();
    container::Style {
        background: Some(Background::Color(pal.warn_soft)),
        border: Border {
            color: pal.warn_border,
            width: 1.0,
            radius: 8.0.into(),
        },
        snap: true,
        ..Default::default()
    }
}

pub fn hud_card_style(_theme: &Theme) -> container::Style {
    let pal = p();
    let radius = if cfg!(target_os = "windows") {
        4.0
    } else {
        10.0
    };
    container::Style {
        background: Some(Background::Color(pal.surface_bg)),
        text_color: Some(pal.text_primary),
        border: Border {
            color: pal.border_control,
            width: 1.5,
            radius: radius.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn disabled_key_box_style(_theme: &Theme) -> container::Style {
    let pal = p();
    container::Style {
        background: Some(Background::Color(pal.subtle_bg)),
        border: Border {
            color: pal.border_hairline,
            width: 1.0,
            radius: 6.0.into(),
        },
        snap: true,
        ..Default::default()
    }
}

pub fn color_dot<'a, M: 'a>(color: Color, size: f32) -> Element<'a, M> {
    container(text(""))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(move |_theme: &Theme| container::Style {
            background: Some(Background::Color(color)),
            border: Border {
                radius: (size / 2.0).into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .into()
}

/// Pure-vector CakCak "Seam Ribbon" app mark rendered at infinite resolution via `canvas`.
pub fn app_mark<'a, M: 'a>(size: f32) -> Element<'a, M> {
    canvas::Canvas::new(SeamRibbonMark)
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .into()
}

/// Pure-vector icon for the compact header theme toggle button (Sun / Moon / Half-circle).
pub fn theme_mode_icon<'a, M: 'a>(mode: ThemeMode, size: f32) -> Element<'a, M> {
    canvas::Canvas::new(ThemeModeGlyph(mode))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .into()
}

struct ThemeModeGlyph(ThemeMode);

impl<M> canvas::Program<M> for ThemeModeGlyph {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let pal = p();
        let s = bounds.width.min(bounds.height) / 24.0;
        let pt = |x: f32, y: f32| Point::new(x * s, y * s);
        let stroke = canvas::Stroke::default()
            .with_color(pal.text_secondary)
            .with_width((1.8 * s).max(1.2))
            .with_line_cap(canvas::LineCap::Round);

        match self.0 {
            ThemeMode::Light => {
                // Sun circle + 8 rays
                let sun = canvas::Path::circle(pt(12.0, 12.0), 4.2 * s);
                frame.stroke(&sun, stroke);
                let rays: [(f32, f32, f32, f32); 8] = [
                    (12.0, 2.5, 12.0, 5.0),
                    (12.0, 19.0, 12.0, 21.5),
                    (2.5, 12.0, 5.0, 12.0),
                    (19.0, 12.0, 21.5, 12.0),
                    (5.3, 5.3, 7.1, 7.1),
                    (16.9, 16.9, 18.7, 18.7),
                    (18.7, 5.3, 16.9, 7.1),
                    (7.1, 16.9, 5.3, 18.7),
                ];
                for (x1, y1, x2, y2) in rays {
                    let ray = canvas::Path::line(pt(x1, y1), pt(x2, y2));
                    frame.stroke(&ray, stroke);
                }
            }
            ThemeMode::Dark => {
                // Crescent moon
                let moon = canvas::Path::new(|b| {
                    b.move_to(pt(13.2, 3.2));
                    b.bezier_curve_to(pt(7.6, 3.5), pt(3.5, 8.2), pt(3.8, 13.8));
                    b.bezier_curve_to(pt(4.1, 18.8), pt(8.4, 21.8), pt(13.5, 21.0));
                    b.bezier_curve_to(pt(16.9, 20.5), pt(19.6, 18.3), pt(20.6, 15.2));
                    b.bezier_curve_to(pt(16.5, 16.0), pt(12.3, 13.2), pt(11.6, 9.0));
                    b.bezier_curve_to(pt(11.3, 6.9), pt(11.9, 4.8), pt(13.2, 3.2));
                    b.close();
                });
                frame.stroke(&moon, stroke);
            }
            ThemeMode::System => {
                // Split contrast circle (System theme)
                let ring = canvas::Path::circle(pt(12.0, 12.0), 8.2 * s);
                frame.stroke(&ring, stroke);
                let half = canvas::Path::new(|b| {
                    b.move_to(pt(12.0, 3.8));
                    b.bezier_curve_to(pt(16.5, 3.8), pt(20.2, 7.5), pt(20.2, 12.0));
                    b.bezier_curve_to(pt(20.2, 16.5), pt(16.5, 20.2), pt(12.0, 20.2));
                    b.close();
                });
                frame.fill(&half, pal.text_secondary);
            }
        }

        vec![frame.into_geometry()]
    }
}

struct SeamRibbonMark;

impl<M> canvas::Program<M> for SeamRibbonMark {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let s = bounds.width.min(bounds.height) / 512.0;

        let pt = |x: f32, y: f32| Point::new(x * s, y * s);
        // -9 deg forward kinetic slant around (256, 256)
        let skew_k = (-9.0_f32).to_radians().tan();
        let sk = |x: f32, y: f32| Point::new((x + (y - 256.0) * skew_k) * s, y * s);

        // 1. Apple-style continuous squircle background (#1782DE -> #0B5CA5)
        let squircle = canvas::Path::new(|b| {
            let a = 152.58;
            let c1 = 81.92;
            let d = 50.18;
            let e = 10.24;
            let m = 28.67;
            let w = 512.0;

            b.move_to(pt(a, 0.0));
            b.line_to(pt(w - a, 0.0));
            b.bezier_curve_to(pt(w - c1, 0.0), pt(w - d, e), pt(w - m, m));
            b.bezier_curve_to(pt(w - e, d), pt(w, c1), pt(w, a));
            b.line_to(pt(w, w - a));
            b.bezier_curve_to(pt(w, w - c1), pt(w - e, w - d), pt(w - m, w - m));
            b.bezier_curve_to(pt(w - d, w - e), pt(w - c1, w), pt(w - a, w));
            b.line_to(pt(a, w));
            b.bezier_curve_to(pt(c1, w), pt(d, w - e), pt(m, w - m));
            b.bezier_curve_to(pt(e, w - d), pt(0.0, w - c1), pt(0.0, w - a));
            b.line_to(pt(0.0, a));
            b.bezier_curve_to(pt(0.0, c1), pt(e, d), pt(m, m));
            b.bezier_curve_to(pt(d, e), pt(c1, 0.0), pt(a, 0.0));
            b.close();
        });

        let bg_grad = canvas::gradient::Linear::new(pt(0.0, 0.0), pt(0.0, 512.0))
            .add_stop(0.0, Color::from_rgb8(0x17, 0x82, 0xDE))
            .add_stop(1.0, Color::from_rgb8(0x0B, 0x5C, 0xA5));
        frame.fill(&squircle, bg_grad);

        // Exact 90-deg cubic Bezier constant for circular arcs (preserved exactly under affine skew)
        const KAPPA: f32 = 0.552_284_8;

        let arc_right =
            |b: &mut canvas::path::Builder, cx: f32, cy: f32, r: f32, top_to_bottom: bool| {
                let kr = KAPPA * r;
                if top_to_bottom {
                    b.bezier_curve_to(sk(cx + kr, cy - r), sk(cx + r, cy - kr), sk(cx + r, cy));
                    b.bezier_curve_to(sk(cx + r, cy + kr), sk(cx + kr, cy + r), sk(cx, cy + r));
                } else {
                    b.bezier_curve_to(sk(cx + kr, cy + r), sk(cx + r, cy + kr), sk(cx + r, cy));
                    b.bezier_curve_to(sk(cx + r, cy - kr), sk(cx + kr, cy - r), sk(cx, cy - r));
                }
            };

        let arc_left =
            |b: &mut canvas::path::Builder, cx: f32, cy: f32, r: f32, top_to_bottom: bool| {
                let kr = KAPPA * r;
                if top_to_bottom {
                    b.bezier_curve_to(sk(cx - kr, cy - r), sk(cx - r, cy - kr), sk(cx - r, cy));
                    b.bezier_curve_to(sk(cx - r, cy + kr), sk(cx - kr, cy + r), sk(cx, cy + r));
                } else {
                    b.bezier_curve_to(sk(cx - kr, cy + r), sk(cx - r, cy + kr), sk(cx - r, cy));
                    b.bezier_curve_to(sk(cx - r, cy - kr), sk(cx - kr, cy - r), sk(cx, cy - r));
                }
            };

        // 2. Lower ribbon fold (#5EB5FA -> #9CD5FF -> #D9EEFF)
        let ribbon_lower = canvas::Path::new(|b| {
            b.move_to(sk(208.0, 228.0));
            b.line_to(sk(304.0, 228.0));
            arc_right(b, 304.0, 312.0, 84.0, true);
            b.line_to(sk(150.0, 396.0));
            b.quadratic_curve_to(sk(137.0, 396.0), sk(142.0, 384.0));
            b.line_to(sk(156.0, 351.0));
            b.quadratic_curve_to(sk(161.0, 340.0), sk(174.0, 340.0));
            b.line_to(sk(304.0, 340.0));
            arc_right(b, 304.0, 312.0, 28.0, false);
            b.line_to(sk(208.0, 284.0));
            b.close();
        });

        let low_grad = canvas::gradient::Linear::new(sk(300.0, 236.0), sk(162.0, 388.0))
            .add_stop(0.0, Color::from_rgb8(0x5E, 0xB5, 0xFA))
            .add_stop(0.45, Color::from_rgb8(0x9C, 0xD5, 0xFF))
            .add_stop(1.0, Color::from_rgb8(0xD9, 0xEE, 0xFF));
        frame.fill(&ribbon_lower, low_grad);

        // 3. Upper continuous ribbon fold (#FFFFFF -> #EDF6FF)
        let ribbon_upper = canvas::Path::new(|b| {
            b.move_to(sk(362.0, 116.0));
            b.quadratic_curve_to(sk(375.0, 116.0), sk(370.0, 128.0));
            b.line_to(sk(356.0, 161.0));
            b.quadratic_curve_to(sk(351.0, 172.0), sk(338.0, 172.0));
            b.line_to(sk(208.0, 172.0));
            arc_left(b, 208.0, 200.0, 28.0, true);
            b.line_to(sk(304.0, 228.0));
            arc_right(b, 304.0, 256.0, 28.0, true);
            b.line_to(sk(208.0, 284.0));
            arc_left(b, 208.0, 200.0, 84.0, false);
            b.close();
        });

        let up_grad = canvas::gradient::Linear::new(sk(124.0, 116.0), sk(370.0, 284.0))
            .add_stop(0.0, Color::WHITE)
            .add_stop(1.0, Color::from_rgb8(0xED, 0xF6, 0xFF));
        frame.fill(&ribbon_upper, up_grad);

        vec![frame.into_geometry()]
    }
}

// =============================================================================
// Dividers
// =============================================================================

pub fn flat_divider(_theme: &Theme) -> rule::Style {
    rule::Style {
        color: p().divider,
        radius: border::Radius::default(),
        fill_mode: rule::FillMode::Full,
        snap: true,
    }
}

pub fn border_divider(_theme: &Theme) -> rule::Style {
    rule::Style {
        color: p().border_hairline,
        radius: border::Radius::default(),
        fill_mode: rule::FillMode::Full,
        snap: true,
    }
}

// =============================================================================
// Flat Buttons
// =============================================================================

pub fn btn_primary(_theme: &Theme, status: button::Status) -> button::Style {
    let pal = p();
    match status {
        button::Status::Active => button::Style {
            background: Some(Background::Color(pal.accent_blue)),
            text_color: Color::WHITE,
            border: Border {
                color: pal.accent_blue,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        },
        button::Status::Hovered | button::Status::Pressed => button::Style {
            background: Some(Background::Color(pal.accent_hover)),
            text_color: Color::WHITE,
            border: Border {
                color: pal.accent_hover,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        },
        button::Status::Disabled => button::Style {
            background: Some(Background::Color(pal.subtle_bg)),
            text_color: pal.text_disabled,
            border: Border {
                color: pal.border_hairline,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        },
    }
}

pub fn btn_secondary(_theme: &Theme, status: button::Status) -> button::Style {
    let pal = p();
    match status {
        button::Status::Active => button::Style {
            background: Some(Background::Color(pal.surface_bg)),
            text_color: pal.text_primary,
            border: Border {
                color: pal.border_control,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        },
        button::Status::Hovered | button::Status::Pressed => button::Style {
            background: Some(Background::Color(pal.hover_bg)),
            text_color: pal.text_primary,
            border: Border {
                color: pal.text_muted,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        },
        button::Status::Disabled => button::Style {
            background: Some(Background::Color(pal.subtle_bg)),
            text_color: pal.text_disabled,
            border: Border {
                color: pal.border_hairline,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        },
    }
}

pub fn btn_ghost(_theme: &Theme, status: button::Status) -> button::Style {
    let pal = p();
    match status {
        button::Status::Active => button::Style {
            background: None,
            text_color: pal.text_secondary,
            border: Border {
                color: Color::TRANSPARENT,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        },
        button::Status::Hovered | button::Status::Pressed => button::Style {
            background: Some(Background::Color(pal.hover_bg)),
            text_color: pal.text_primary,
            border: Border {
                color: Color::TRANSPARENT,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        },
        button::Status::Disabled => button::Style {
            background: None,
            text_color: pal.text_disabled,
            border: Border {
                color: Color::TRANSPARENT,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        },
    }
}

pub fn btn_link(_theme: &Theme, status: button::Status) -> button::Style {
    let pal = p();
    let color = match status {
        button::Status::Active => pal.accent_blue,
        button::Status::Hovered | button::Status::Pressed => pal.accent_hover,
        button::Status::Disabled => pal.text_disabled,
    };
    button::Style {
        background: None,
        text_color: color,
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn btn_link_muted(_theme: &Theme, status: button::Status) -> button::Style {
    let pal = p();
    let color = match status {
        button::Status::Active => pal.text_muted,
        button::Status::Hovered | button::Status::Pressed => pal.text_primary,
        button::Status::Disabled => pal.text_disabled,
    };
    button::Style {
        background: None,
        text_color: color,
        border: Border::default(),
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn btn_danger_ghost(_theme: &Theme, status: button::Status) -> button::Style {
    let pal = p();
    match status {
        button::Status::Active => button::Style {
            background: None,
            text_color: pal.text_secondary,
            border: Border {
                color: Color::TRANSPARENT,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        },
        button::Status::Hovered | button::Status::Pressed => button::Style {
            background: Some(Background::Color(pal.danger_soft)),
            text_color: pal.danger_text,
            border: Border {
                color: pal.danger_border,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        },
        button::Status::Disabled => button::Style {
            background: None,
            text_color: pal.text_disabled,
            border: Border::default(),
            shadow: Shadow::default(),
            snap: true,
        },
    }
}

pub fn btn_icon(_theme: &Theme, status: button::Status) -> button::Style {
    let pal = p();
    match status {
        button::Status::Active => button::Style {
            background: Some(Background::Color(pal.surface_bg)),
            text_color: pal.text_muted,
            border: Border {
                color: pal.border_hairline,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        },
        button::Status::Hovered | button::Status::Pressed => button::Style {
            background: Some(Background::Color(pal.hover_bg)),
            text_color: pal.text_primary,
            border: Border {
                color: pal.border_control,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        },
        button::Status::Disabled => button::Style {
            background: Some(Background::Color(pal.subtle_bg)),
            text_color: pal.text_disabled,
            border: Border {
                color: pal.border_hairline,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        },
    }
}

pub fn btn_segment(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let pal = p();
        if active {
            button::Style {
                background: Some(Background::Color(pal.surface_bg)),
                text_color: pal.text_primary,
                border: Border {
                    color: pal.border_control,
                    width: 1.0,
                    radius: 4.5.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            }
        } else {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: None,
                text_color: if hovered {
                    pal.text_primary
                } else {
                    pal.text_muted
                },
                border: Border {
                    color: Color::TRANSPARENT,
                    width: 1.0,
                    radius: 4.5.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            }
        }
    }
}

pub fn btn_mod_chip(
    active: bool,
    enabled: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let pal = p();
        if !enabled {
            return button::Style {
                background: Some(Background::Color(if active {
                    pal.accent_soft
                } else {
                    pal.subtle_bg
                })),
                text_color: pal.text_disabled,
                border: Border {
                    color: pal.border_hairline,
                    width: 1.0,
                    radius: 5.0.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            };
        }
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        if active {
            button::Style {
                background: Some(Background::Color(pal.accent_soft)),
                text_color: pal.accent_blue,
                border: Border {
                    color: if hovered {
                        pal.accent_hover
                    } else {
                        pal.accent_blue
                    },
                    width: 1.0,
                    radius: 5.0.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            }
        } else {
            button::Style {
                background: Some(Background::Color(if hovered {
                    pal.hover_bg
                } else {
                    pal.surface_bg
                })),
                text_color: if hovered {
                    pal.text_primary
                } else {
                    pal.text_secondary
                },
                border: Border {
                    color: if hovered {
                        pal.text_muted
                    } else {
                        pal.border_control
                    },
                    width: 1.0,
                    radius: 5.0.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            }
        }
    }
}

// =============================================================================
// Form Controls (Toggler, Checkbox, PickList, TextEditor)
// =============================================================================

pub fn flat_toggler(_theme: &Theme, status: toggler::Status) -> toggler::Style {
    let pal = p();
    let (bg, knob) = match status {
        toggler::Status::Active { is_toggled } => {
            if is_toggled {
                (pal.accent_blue, Color::WHITE)
            } else {
                (pal.border_control, Color::WHITE)
            }
        }
        toggler::Status::Hovered { is_toggled } => {
            if is_toggled {
                (pal.accent_hover, Color::WHITE)
            } else {
                (pal.text_muted, Color::WHITE)
            }
        }
        toggler::Status::Disabled { is_toggled } => {
            if is_toggled {
                (pal.accent_selection, Color::WHITE)
            } else {
                (pal.border_hairline, pal.subtle_bg)
            }
        }
    };

    toggler::Style {
        background: Background::Color(bg),
        background_border_width: 0.0,
        background_border_color: Color::TRANSPARENT,
        foreground: Background::Color(knob),
        foreground_border_width: 0.0,
        foreground_border_color: Color::TRANSPARENT,
        text_color: Some(pal.text_primary),
        border_radius: None,
        padding_ratio: 0.14,
    }
}

pub fn flat_checkbox(_theme: &Theme, status: checkbox::Status) -> checkbox::Style {
    let pal = p();
    match status {
        checkbox::Status::Active { is_checked } => checkbox::Style {
            background: Background::Color(if is_checked {
                pal.accent_blue
            } else {
                pal.surface_bg
            }),
            icon_color: Color::WHITE,
            border: Border {
                color: if is_checked {
                    pal.accent_blue
                } else {
                    pal.border_control
                },
                width: 1.5,
                radius: 4.0.into(),
            },
            text_color: Some(pal.text_primary),
        },
        checkbox::Status::Hovered { is_checked } => checkbox::Style {
            background: Background::Color(if is_checked {
                pal.accent_hover
            } else {
                pal.surface_bg
            }),
            icon_color: Color::WHITE,
            border: Border {
                color: if is_checked {
                    pal.accent_hover
                } else {
                    pal.accent_blue
                },
                width: 1.5,
                radius: 4.0.into(),
            },
            text_color: Some(pal.text_primary),
        },
        checkbox::Status::Disabled { is_checked } => checkbox::Style {
            background: Background::Color(if is_checked {
                pal.accent_selection
            } else {
                pal.subtle_bg
            }),
            icon_color: Color::WHITE,
            border: Border {
                color: pal.border_hairline,
                width: 1.5,
                radius: 4.0.into(),
            },
            text_color: Some(pal.text_disabled),
        },
    }
}

pub fn flat_pick_list(_theme: &Theme, status: pick_list::Status) -> pick_list::Style {
    let pal = p();
    let border_color = match status {
        pick_list::Status::Active => pal.border_control,
        pick_list::Status::Hovered => pal.text_muted,
        pick_list::Status::Opened { .. } => pal.accent_blue,
    };

    pick_list::Style {
        text_color: pal.text_primary,
        placeholder_color: pal.text_muted,
        handle_color: pal.text_muted,
        background: Background::Color(pal.surface_bg),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 6.0.into(),
        },
    }
}

pub fn flat_menu(_theme: &Theme) -> menu::Style {
    let pal = p();
    menu::Style {
        background: Background::Color(pal.surface_bg),
        border: Border {
            color: pal.border_control,
            width: 1.0,
            radius: 6.0.into(),
        },
        text_color: pal.text_primary,
        selected_text_color: pal.accent_blue,
        selected_background: Background::Color(pal.accent_soft),
        shadow: Shadow::default(),
    }
}

pub fn flat_editor(_theme: &Theme, status: text_editor::Status) -> text_editor::Style {
    let pal = p();
    let border_color = match status {
        text_editor::Status::Active => pal.border_control,
        text_editor::Status::Hovered => pal.text_muted,
        text_editor::Status::Focused { .. } => pal.accent_blue,
        text_editor::Status::Disabled => pal.border_hairline,
    };

    text_editor::Style {
        background: Background::Color(pal.surface_bg),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 6.0.into(),
        },
        placeholder: pal.text_disabled,
        value: pal.text_primary,
        selection: pal.accent_selection,
    }
}

pub fn flat_editor_readonly(_theme: &Theme, _status: text_editor::Status) -> text_editor::Style {
    let pal = p();
    text_editor::Style {
        background: Background::Color(pal.subtle_bg),
        border: Border {
            color: pal.border_hairline,
            width: 1.0,
            radius: 6.0.into(),
        },
        placeholder: pal.text_disabled,
        value: pal.text_primary,
        selection: pal.accent_selection,
    }
}

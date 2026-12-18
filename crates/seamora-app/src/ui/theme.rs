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

// =============================================================================
// Seamora Key — Flat Light Theme Palette (zero shadows, crisp 1px borders)
// =============================================================================

pub const CANVAS_BG: Color = Color::from_rgb(0.969, 0.973, 0.980); // #F7F8FA
pub const SURFACE_BG: Color = Color::WHITE; // #FFFFFF
pub const SUBTLE_BG: Color = Color::from_rgb(0.953, 0.961, 0.973); // #F3F5F8
pub const HOVER_BG: Color = Color::from_rgb(0.945, 0.957, 0.973); // #F1F4F8

pub const BORDER_HAIRLINE: Color = Color::from_rgb(0.898, 0.910, 0.933); // #E5E8EE
pub const BORDER_CONTROL: Color = Color::from_rgb(0.820, 0.839, 0.875); // #D1D6DF
pub const DIVIDER: Color = Color::from_rgb(0.933, 0.941, 0.957); // #EEF0F4

pub const TEXT_PRIMARY: Color = Color::from_rgb(0.067, 0.094, 0.153); // #111827
pub const TEXT_SECONDARY: Color = Color::from_rgb(0.294, 0.333, 0.388); // #4B5563
pub const TEXT_MUTED: Color = Color::from_rgb(0.420, 0.447, 0.502); // #6B7280
pub const TEXT_DISABLED: Color = Color::from_rgb(0.612, 0.639, 0.686); // #9CA3AF

pub const ACCENT_BLUE: Color = Color::from_rgb(0.059, 0.424, 0.741); // #0F6CBD
pub const ACCENT_HOVER: Color = Color::from_rgb(0.047, 0.353, 0.627); // #0C5AA0
pub const ACCENT_SOFT: Color = Color::from_rgb(0.929, 0.961, 0.988); // #EDF5FC
pub const ACCENT_SELECTION: Color = Color::from_rgb(0.741, 0.851, 0.949); // #BDD9F2

pub const MODE_VI_RED: Color = Color::from_rgb(0.784, 0.118, 0.118); // #C81E1E

pub const OK_TEXT: Color = Color::from_rgb(0.016, 0.471, 0.341); // #047857
pub const OK_SOFT: Color = Color::from_rgb(0.925, 0.992, 0.961); // #ECFDF5
pub const OK_BORDER: Color = Color::from_rgb(0.655, 0.953, 0.816); // #A7F3D0

pub const WARN_TEXT: Color = Color::from_rgb(0.706, 0.325, 0.035); // #B45309

pub const DANGER_TEXT: Color = Color::from_rgb(0.725, 0.110, 0.110); // #B91C1C
pub const DANGER_SOFT: Color = Color::from_rgb(0.996, 0.949, 0.949); // #FEF2F2
pub const DANGER_BORDER: Color = Color::from_rgb(0.996, 0.792, 0.792); // #FECACA

/// OS built-in sans-serif UI font (`.SF NS` on macOS, `Segoe UI` on Windows).
pub const FONT_REGULAR: Font = Font::DEFAULT;
pub const FONT_BOLD: Font = Font {
    weight: iced::font::Weight::Bold,
    ..Font::DEFAULT
};

pub fn app_theme() -> Theme {
    Theme::custom(
        "Seamora Key",
        theme::Palette {
            background: CANVAS_BG,
            text: TEXT_PRIMARY,
            primary: ACCENT_BLUE,
            success: OK_TEXT,
            warning: WARN_TEXT,
            danger: DANGER_TEXT,
        },
    )
}

// =============================================================================
// Containers & Structural Surfaces
// =============================================================================

pub fn canvas_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(CANVAS_BG)),
        text_color: Some(TEXT_PRIMARY),
        ..Default::default()
    }
}

pub fn surface_bar_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SURFACE_BG)),
        text_color: Some(TEXT_PRIMARY),
        ..Default::default()
    }
}

pub fn card_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SURFACE_BG)),
        text_color: Some(TEXT_PRIMARY),
        border: Border {
            color: BORDER_HAIRLINE,
            width: 1.0,
            radius: 8.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn subrow_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SUBTLE_BG)),
        text_color: Some(TEXT_PRIMARY),
        ..Default::default()
    }
}

pub fn subrow_accent_bar(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BORDER_CONTROL)),
        ..Default::default()
    }
}

pub fn pill_track_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SUBTLE_BG)),
        border: Border {
            color: BORDER_HAIRLINE,
            width: 1.0,
            radius: 6.0.into(),
        },
        snap: true,
        ..Default::default()
    }
}

pub fn version_pill_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SUBTLE_BG)),
        border: Border {
            color: BORDER_HAIRLINE,
            width: 1.0,
            radius: 999.0.into(),
        },
        snap: true,
        ..Default::default()
    }
}

pub fn auto_saved_pill_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(OK_SOFT)),
        border: Border {
            color: OK_BORDER,
            width: 1.0,
            radius: 999.0.into(),
        },
        snap: true,
        ..Default::default()
    }
}

pub fn kbd_pill_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SUBTLE_BG)),
        border: Border {
            color: BORDER_HAIRLINE,
            width: 1.0,
            radius: 4.0.into(),
        },
        snap: true,
        ..Default::default()
    }
}

pub fn perm_banner_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(DANGER_SOFT)),
        border: Border {
            color: DANGER_BORDER,
            width: 1.0,
            radius: 8.0.into(),
        },
        snap: true,
        ..Default::default()
    }
}

pub fn disabled_key_box_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SUBTLE_BG)),
        border: Border {
            color: BORDER_HAIRLINE,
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

/// Pure-vector Seamora Key "Seam Ribbon" app mark rendered at infinite resolution via `canvas`.
pub fn app_mark<'a, M: 'a>(size: f32) -> Element<'a, M> {
    canvas::Canvas::new(SeamRibbonMark)
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .into()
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
        color: DIVIDER,
        radius: border::Radius::default(),
        fill_mode: rule::FillMode::Full,
        snap: true,
    }
}

pub fn border_divider(_theme: &Theme) -> rule::Style {
    rule::Style {
        color: BORDER_HAIRLINE,
        radius: border::Radius::default(),
        fill_mode: rule::FillMode::Full,
        snap: true,
    }
}

// =============================================================================
// Flat Buttons
// =============================================================================

pub fn btn_primary(_theme: &Theme, status: button::Status) -> button::Style {
    match status {
        button::Status::Active => button::Style {
            background: Some(Background::Color(ACCENT_BLUE)),
            text_color: Color::WHITE,
            border: Border {
                color: ACCENT_BLUE,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        },
        button::Status::Hovered | button::Status::Pressed => button::Style {
            background: Some(Background::Color(ACCENT_HOVER)),
            text_color: Color::WHITE,
            border: Border {
                color: ACCENT_HOVER,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        },
        button::Status::Disabled => button::Style {
            background: Some(Background::Color(SUBTLE_BG)),
            text_color: TEXT_DISABLED,
            border: Border {
                color: BORDER_HAIRLINE,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        },
    }
}

pub fn btn_secondary(_theme: &Theme, status: button::Status) -> button::Style {
    match status {
        button::Status::Active => button::Style {
            background: Some(Background::Color(SURFACE_BG)),
            text_color: TEXT_PRIMARY,
            border: Border {
                color: BORDER_CONTROL,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        },
        button::Status::Hovered | button::Status::Pressed => button::Style {
            background: Some(Background::Color(HOVER_BG)),
            text_color: TEXT_PRIMARY,
            border: Border {
                color: TEXT_MUTED,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        },
        button::Status::Disabled => button::Style {
            background: Some(Background::Color(SUBTLE_BG)),
            text_color: TEXT_DISABLED,
            border: Border {
                color: BORDER_HAIRLINE,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        },
    }
}

pub fn btn_ghost(_theme: &Theme, status: button::Status) -> button::Style {
    match status {
        button::Status::Active => button::Style {
            background: None,
            text_color: TEXT_SECONDARY,
            border: Border {
                color: Color::TRANSPARENT,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        },
        button::Status::Hovered | button::Status::Pressed => button::Style {
            background: Some(Background::Color(HOVER_BG)),
            text_color: TEXT_PRIMARY,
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
            text_color: TEXT_DISABLED,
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
    let color = match status {
        button::Status::Active => ACCENT_BLUE,
        button::Status::Hovered | button::Status::Pressed => ACCENT_HOVER,
        button::Status::Disabled => TEXT_DISABLED,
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
    match status {
        button::Status::Active => button::Style {
            background: None,
            text_color: TEXT_SECONDARY,
            border: Border {
                color: Color::TRANSPARENT,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        },
        button::Status::Hovered | button::Status::Pressed => button::Style {
            background: Some(Background::Color(DANGER_SOFT)),
            text_color: DANGER_TEXT,
            border: Border {
                color: DANGER_BORDER,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        },
        button::Status::Disabled => button::Style {
            background: None,
            text_color: TEXT_DISABLED,
            border: Border::default(),
            shadow: Shadow::default(),
            snap: true,
        },
    }
}

pub fn btn_icon(_theme: &Theme, status: button::Status) -> button::Style {
    match status {
        button::Status::Active => button::Style {
            background: Some(Background::Color(SURFACE_BG)),
            text_color: TEXT_MUTED,
            border: Border {
                color: BORDER_HAIRLINE,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        },
        button::Status::Hovered | button::Status::Pressed => button::Style {
            background: Some(Background::Color(HOVER_BG)),
            text_color: TEXT_PRIMARY,
            border: Border {
                color: BORDER_CONTROL,
                width: 1.0,
                radius: 6.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        },
        button::Status::Disabled => button::Style {
            background: Some(Background::Color(SUBTLE_BG)),
            text_color: TEXT_DISABLED,
            border: Border {
                color: BORDER_HAIRLINE,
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
        if active {
            button::Style {
                background: Some(Background::Color(SURFACE_BG)),
                text_color: TEXT_PRIMARY,
                border: Border {
                    color: BORDER_CONTROL,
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
                text_color: if hovered { TEXT_PRIMARY } else { TEXT_MUTED },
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
        if !enabled {
            return button::Style {
                background: Some(Background::Color(if active {
                    ACCENT_SOFT
                } else {
                    SUBTLE_BG
                })),
                text_color: TEXT_DISABLED,
                border: Border {
                    color: BORDER_HAIRLINE,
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
                background: Some(Background::Color(ACCENT_SOFT)),
                text_color: ACCENT_BLUE,
                border: Border {
                    color: if hovered { ACCENT_HOVER } else { ACCENT_BLUE },
                    width: 1.0,
                    radius: 5.0.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            }
        } else {
            button::Style {
                background: Some(Background::Color(if hovered {
                    HOVER_BG
                } else {
                    SURFACE_BG
                })),
                text_color: if hovered {
                    TEXT_PRIMARY
                } else {
                    TEXT_SECONDARY
                },
                border: Border {
                    color: if hovered { TEXT_MUTED } else { BORDER_CONTROL },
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
    let (bg, knob) = match status {
        toggler::Status::Active { is_toggled } => {
            if is_toggled {
                (ACCENT_BLUE, Color::WHITE)
            } else {
                (BORDER_CONTROL, Color::WHITE)
            }
        }
        toggler::Status::Hovered { is_toggled } => {
            if is_toggled {
                (ACCENT_HOVER, Color::WHITE)
            } else {
                (TEXT_MUTED, Color::WHITE)
            }
        }
        toggler::Status::Disabled { is_toggled } => {
            if is_toggled {
                (ACCENT_SELECTION, Color::WHITE)
            } else {
                (BORDER_HAIRLINE, SUBTLE_BG)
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
        text_color: Some(TEXT_PRIMARY),
        border_radius: None,
        padding_ratio: 0.14,
    }
}

pub fn flat_checkbox(_theme: &Theme, status: checkbox::Status) -> checkbox::Style {
    match status {
        checkbox::Status::Active { is_checked } => checkbox::Style {
            background: Background::Color(if is_checked { ACCENT_BLUE } else { SURFACE_BG }),
            icon_color: Color::WHITE,
            border: Border {
                color: if is_checked {
                    ACCENT_BLUE
                } else {
                    BORDER_CONTROL
                },
                width: 1.5,
                radius: 4.0.into(),
            },
            text_color: Some(TEXT_PRIMARY),
        },
        checkbox::Status::Hovered { is_checked } => checkbox::Style {
            background: Background::Color(if is_checked { ACCENT_HOVER } else { SURFACE_BG }),
            icon_color: Color::WHITE,
            border: Border {
                color: if is_checked {
                    ACCENT_HOVER
                } else {
                    ACCENT_BLUE
                },
                width: 1.5,
                radius: 4.0.into(),
            },
            text_color: Some(TEXT_PRIMARY),
        },
        checkbox::Status::Disabled { is_checked } => checkbox::Style {
            background: Background::Color(if is_checked {
                ACCENT_SELECTION
            } else {
                SUBTLE_BG
            }),
            icon_color: Color::WHITE,
            border: Border {
                color: BORDER_HAIRLINE,
                width: 1.5,
                radius: 4.0.into(),
            },
            text_color: Some(TEXT_DISABLED),
        },
    }
}

pub fn flat_pick_list(_theme: &Theme, status: pick_list::Status) -> pick_list::Style {
    let border_color = match status {
        pick_list::Status::Active => BORDER_CONTROL,
        pick_list::Status::Hovered => TEXT_MUTED,
        pick_list::Status::Opened { .. } => ACCENT_BLUE,
    };

    pick_list::Style {
        text_color: TEXT_PRIMARY,
        placeholder_color: TEXT_MUTED,
        handle_color: TEXT_MUTED,
        background: Background::Color(SURFACE_BG),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 6.0.into(),
        },
    }
}

pub fn flat_menu(_theme: &Theme) -> menu::Style {
    menu::Style {
        background: Background::Color(SURFACE_BG),
        border: Border {
            color: BORDER_CONTROL,
            width: 1.0,
            radius: 6.0.into(),
        },
        text_color: TEXT_PRIMARY,
        selected_text_color: ACCENT_BLUE,
        selected_background: Background::Color(ACCENT_SOFT),
        shadow: Shadow::default(),
    }
}

pub fn flat_editor(_theme: &Theme, status: text_editor::Status) -> text_editor::Style {
    let border_color = match status {
        text_editor::Status::Active => BORDER_CONTROL,
        text_editor::Status::Hovered => TEXT_MUTED,
        text_editor::Status::Focused { .. } => ACCENT_BLUE,
        text_editor::Status::Disabled => BORDER_HAIRLINE,
    };

    text_editor::Style {
        background: Background::Color(SURFACE_BG),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 6.0.into(),
        },
        placeholder: TEXT_DISABLED,
        value: TEXT_PRIMARY,
        selection: ACCENT_SELECTION,
    }
}

pub fn flat_editor_readonly(_theme: &Theme, _status: text_editor::Status) -> text_editor::Style {
    text_editor::Style {
        background: Background::Color(SUBTLE_BG),
        border: Border {
            color: BORDER_HAIRLINE,
            width: 1.0,
            radius: 6.0.into(),
        },
        placeholder: TEXT_DISABLED,
        value: TEXT_PRIMARY,
        selection: ACCENT_SELECTION,
    }
}

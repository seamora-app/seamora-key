use std::fmt;

use iced::widget::{
    button, checkbox, column, container, pick_list, row, rule, scrollable, space, text, toggler,
};
use iced::{Alignment, Color, Element, Length, Padding};
use seamora_core::converter::Charset;
use seamora_core::hotkey::TargetOs;
use seamora_core::i18n::{
    APP_VERSION, accessibility_banner, alt_modifier_label, hide_to_tray_label, hotkey_hint_label,
    open_system_settings_label, recheck_permission_label, start_to_tray_label, startup_label, t,
};
use seamora_core::settings::{Options, PasswordDetectionMode, ThemeMode};
use seamora_core::viet::InputMethod;
use seamora_platform::traits::{PermissionStatus, SecureInputInfo};

use crate::app::Message;
use crate::ui::about::{self, AboutInfo};
use crate::ui::theme::{self, FONT_BOLD, FONT_REGULAR};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MainTab {
    #[default]
    General,
    Extension,
    Advanced,
    About,
}

/// Ordered control-panel tabs shown in the main window header.
pub fn visible_tabs(has_extension: bool) -> Vec<MainTab> {
    if has_extension {
        vec![
            MainTab::General,
            MainTab::Extension,
            MainTab::Advanced,
            MainTab::About,
        ]
    } else {
        vec![MainTab::General, MainTab::Advanced, MainTab::About]
    }
}

pub struct ExtensionTabView<'a> {
    pub label: String,
    pub content: Option<Element<'a, Message>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MethodItem {
    method: InputMethod,
    english: bool,
}

impl fmt::Display for MethodItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.method {
            InputMethod::Telex => f.write_str("Telex"),
            InputMethod::SimpleTelex => {
                f.write_str(t(self.english, "Telex giản lược 1", "Simple Telex 1"))
            }
            InputMethod::SimpleTelex2 => f.write_str(t(
                self.english,
                "Telex giản lược 2 (Telex W)",
                "Simple Telex 2 (Telex W)",
            )),
            InputMethod::Vni => f.write_str("VNI"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ThemeItem {
    mode: ThemeMode,
    english: bool,
}

impl fmt::Display for ThemeItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self.mode {
            ThemeMode::Light => t(self.english, "Sáng", "Light"),
            ThemeMode::Dark => t(self.english, "Tối", "Dark"),
            ThemeMode::System => t(self.english, "Hệ thống", "System"),
        };
        f.write_str(label)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HotkeyKeyItem(char);

impl fmt::Display for HotkeyKeyItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0 == ' ' {
            f.write_str("Space")
        } else {
            write!(f, "{}", self.0)
        }
    }
}

const HOTKEY_KEYS: [HotkeyKeyItem; 27] = [
    HotkeyKeyItem(' '),
    HotkeyKeyItem('A'),
    HotkeyKeyItem('B'),
    HotkeyKeyItem('C'),
    HotkeyKeyItem('D'),
    HotkeyKeyItem('E'),
    HotkeyKeyItem('F'),
    HotkeyKeyItem('G'),
    HotkeyKeyItem('H'),
    HotkeyKeyItem('I'),
    HotkeyKeyItem('J'),
    HotkeyKeyItem('K'),
    HotkeyKeyItem('L'),
    HotkeyKeyItem('M'),
    HotkeyKeyItem('N'),
    HotkeyKeyItem('O'),
    HotkeyKeyItem('P'),
    HotkeyKeyItem('Q'),
    HotkeyKeyItem('R'),
    HotkeyKeyItem('S'),
    HotkeyKeyItem('T'),
    HotkeyKeyItem('U'),
    HotkeyKeyItem('V'),
    HotkeyKeyItem('W'),
    HotkeyKeyItem('X'),
    HotkeyKeyItem('Y'),
    HotkeyKeyItem('Z'),
];

fn count_active_advanced(opts: &Options, os: TargetOs) -> usize {
    let mut count = [
        opts.smart_switch,
        opts.per_app_encoding,
        opts.quick_telex,
        opts.quick_start_consonant,
        opts.quick_end_consonant,
        opts.allow_consonant_zfwj,
        opts.esc_restore,
        opts.auto_capitalize,
        opts.always_use_clipboard,
        opts.mode_hud,
        opts.monochrome_tray_icon,
    ]
    .into_iter()
    .filter(|&v| v)
    .count();
    if os == TargetOs::Windows {
        if opts.run_as_admin {
            count += 1;
        }
        if opts.password_detection == PasswordDetectionMode::Web {
            count += 1;
        }
    }
    count
}

/// Minimal transient floating pill shown briefly when toggling VN/EN mode (P2.2).
pub fn hud_view(vietnamese: bool, english: bool) -> Element<'static, Message> {
    let pal = theme::p();
    let (dot_color, code, label) = if vietnamese {
        (
            pal.mode_vi_red,
            "VN",
            t(english, "Tiếng Việt", "Vietnamese"),
        )
    } else {
        (pal.accent_blue, "EN", t(english, "Tiếng Anh", "English"))
    };

    let content = row![
        theme::color_dot(dot_color, 9.0),
        text(code).size(13.5).font(FONT_BOLD).color(dot_color),
        text("·").size(12.5).color(pal.text_muted),
        text(label).size(13).font(FONT_BOLD).color(pal.text_primary),
    ]
    .spacing(7)
    .align_y(Alignment::Center);

    container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .padding([6, 14])
        .style(theme::hud_card_style)
        .into()
}

#[allow(clippy::too_many_arguments)]
pub fn view<'a>(
    opts: &'a Options,
    extension_tab: Option<ExtensionTabView<'a>>,
    about_info: Option<AboutInfo>,
    save_enabled: bool,
    startup_saved_notice: bool,
    active_tab: MainTab,
    permission: PermissionStatus,
    elevation_required_app: Option<&'a str>,
    secure_input_blocker: Option<&'a SecureInputInfo>,
    competing_imes: &'a [String],
    is_elevated: bool,
    error_text: Option<&'a str>,
) -> Element<'a, Message> {
    let pal = theme::p();
    let en = opts.english_ui;
    let os = TargetOs::current();

    // -------------------------------------------------------------------------
    // Header Bar: Brand + Version | Segmented Tabs | Tools + Theme + VI/EN
    // -------------------------------------------------------------------------
    let version_pill = container(
        text(format!("v{APP_VERSION}"))
            .size(11)
            .color(pal.text_muted),
    )
    .padding([2, 8])
    .style(theme::version_pill_style);

    let mut identity = row![
        theme::app_mark(28.0),
        text(seamora_core::i18n::app_name(en))
            .size(16.5)
            .font(FONT_BOLD)
            .color(pal.text_primary),
        version_pill,
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if seamora_platform::paths::is_portable_mode() {
        identity = identity.push(
            container(
                text("Portable")
                    .size(10.5)
                    .font(FONT_BOLD)
                    .color(pal.ok_text),
            )
            .padding([2, 7])
            .style(theme::auto_saved_pill_style),
        );
    }

    let has_extension = extension_tab.is_some();
    let is_general = active_tab == MainTab::General;
    let is_extension = active_tab == MainTab::Extension;
    let is_advanced = active_tab == MainTab::Advanced;
    let is_about = active_tab == MainTab::About;
    let adv_active_count = count_active_advanced(opts, os);
    let adv_tab_label = if adv_active_count > 0 {
        format!("{} ({adv_active_count})", t(en, "Nâng cao", "Advanced"))
    } else {
        t(en, "Nâng cao", "Advanced").to_string()
    };

    let ext_label = extension_tab.as_ref().map(|ext| ext.label.clone());
    let mut nav_row = row![].spacing(2);
    for tab in visible_tabs(has_extension) {
        let btn: Element<'a, Message> = match tab {
            MainTab::General => button(
                text(t(en, "Cơ bản", "General"))
                    .size(12)
                    .font(if is_general { FONT_BOLD } else { FONT_REGULAR }),
            )
            .padding([4, 13])
            .style(theme::btn_segment(is_general))
            .on_press(Message::SetMainTab(MainTab::General))
            .into(),
            MainTab::Extension => button(
                text(ext_label.clone().unwrap_or_default())
                    .size(12)
                    .font(if is_extension {
                        FONT_BOLD
                    } else {
                        FONT_REGULAR
                    }),
            )
            .padding([4, 13])
            .style(theme::btn_segment(is_extension))
            .on_press(Message::SetMainTab(MainTab::Extension))
            .into(),
            MainTab::Advanced => {
                button(text(adv_tab_label.clone()).size(12).font(if is_advanced {
                    FONT_BOLD
                } else {
                    FONT_REGULAR
                }))
                .padding([4, 13])
                .style(theme::btn_segment(is_advanced))
                .on_press(Message::SetMainTab(MainTab::Advanced))
                .into()
            }
            MainTab::About => button(
                text(t(en, "Giới thiệu", "About"))
                    .size(12)
                    .font(if is_about { FONT_BOLD } else { FONT_REGULAR }),
            )
            .padding([4, 13])
            .style(theme::btn_segment(is_about))
            .on_press(Message::SetMainTab(MainTab::About))
            .into(),
        };
        nav_row = nav_row.push(btn);
    }
    let nav_tabs = container(nav_row).padding(2).style(theme::pill_track_style);

    let convert_btn = button(text(t(en, "Công cụ →", "Tools →")).size(12))
        .padding([5, 10])
        .style(theme::btn_secondary)
        .on_press(Message::OpenConverter);

    let theme_items = [
        ThemeItem {
            mode: ThemeMode::Light,
            english: en,
        },
        ThemeItem {
            mode: ThemeMode::Dark,
            english: en,
        },
        ThemeItem {
            mode: ThemeMode::System,
            english: en,
        },
    ];
    let selected_theme = ThemeItem {
        mode: opts.theme_mode,
        english: en,
    };
    let theme_picker = pick_list(theme_items, Some(selected_theme), |item| {
        Message::SetThemeMode(item.mode)
    })
    .width(Length::Fixed(80.0))
    .padding([4, 8])
    .text_size(11.5)
    .style(theme::flat_pick_list)
    .menu_style(theme::flat_menu);

    // VI first (Vietnamese is the default interface language)
    let lang_vi_btn =
        button(
            text("VI")
                .size(11.5)
                .font(if !en { FONT_BOLD } else { FONT_REGULAR }),
        )
        .padding([3, 8])
        .style(theme::btn_segment(!en))
        .on_press(Message::SetEnglishUi(false));

    let lang_en_btn = button(
        text("EN")
            .size(11.5)
            .font(if en { FONT_BOLD } else { FONT_REGULAR }),
    )
    .padding([3, 8])
    .style(theme::btn_segment(en))
    .on_press(Message::SetEnglishUi(true));

    let lang_pill = container(row![lang_vi_btn, lang_en_btn].spacing(2))
        .padding(2)
        .style(theme::pill_track_style);

    let header_bar = container(
        row![
            identity,
            space::horizontal(),
            nav_tabs,
            space::horizontal(),
            row![convert_btn, theme_picker, lang_pill]
                .spacing(6)
                .align_y(Alignment::Center),
        ]
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([10, 16])
    .style(theme::surface_bar_style);

    // -------------------------------------------------------------------------
    // Main Body (Zero vertical scrolling — balanced horizontal 2-column grid)
    // -------------------------------------------------------------------------
    let mut body_col = column![].spacing(10).padding([12, 16]).height(Length::Fill);

    if permission != PermissionStatus::Granted {
        let perm_box = container(
            row![
                text(accessibility_banner(en))
                    .size(11.5)
                    .color(pal.danger_text)
                    .width(Length::Fill),
                row![
                    button(text(open_system_settings_label(en)).size(11.5))
                        .padding([5, 11])
                        .style(theme::btn_primary)
                        .on_press(Message::OpenAccessibilitySettings),
                    button(text(recheck_permission_label(en)).size(11.5))
                        .padding([5, 11])
                        .style(theme::btn_secondary)
                        .on_press(Message::RecheckPermissions),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        )
        .padding([9, 12])
        .width(Length::Fill)
        .style(theme::perm_banner_style);
        body_col = body_col.push(perm_box);
    }

    if let Some(app_id) = elevation_required_app {
        let elev_msg = if en {
            format!(
                "{app_id} runs with Administrator privileges. Restart as Administrator to type Vietnamese in elevated apps."
            )
        } else {
            format!(
                "{app_id} đang chạy quyền Quản trị (Admin). Khởi động lại ở quyền Quản trị để gõ tiếng Việt."
            )
        };
        let elev_box = container(
            row![
                text(elev_msg)
                    .size(11.5)
                    .color(pal.danger_text)
                    .width(Length::Fill),
                button(text(t(en, "Khởi động lại quyền Admin", "Restart as Admin")).size(11.5))
                    .padding([5, 11])
                    .style(theme::btn_primary)
                    .on_press(Message::RestartAsAdmin),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        )
        .padding([8, 12])
        .width(Length::Fill)
        .style(theme::perm_banner_style);
        body_col = body_col.push(elev_box);
    }

    if let Some(blocker) = secure_input_blocker {
        let sec_msg = if blocker.is_background_stuck {
            if en {
                format!(
                    "Background app {} is holding macOS Secure Input — macOS blocks Vietnamese typing in all apps until it releases the lock.",
                    blocker.app_name
                )
            } else {
                format!(
                    "Ứng dụng chạy nền {} đang giữ khóa Secure Input — macOS chặn gõ tiếng Việt ở mọi ứng dụng cho tới khi gỡ kẹt.",
                    blocker.app_name
                )
            }
        } else if en {
            format!(
                "macOS Secure Input is active in {} — Vietnamese typing is safely paused in password fields.",
                blocker.app_name
            )
        } else {
            format!(
                "Secure Input đang bật tại {} — bộ gõ tự tạm dừng an toàn cho ô mật khẩu.",
                blocker.app_name
            )
        };
        let sec_box = container(
            row![
                text(sec_msg)
                    .size(11.5)
                    .color(pal.warn_text)
                    .width(Length::Fill),
                button(text(t(en, "Hướng dẫn gỡ kẹt…", "How to fix…")).size(11))
                    .padding([4, 9])
                    .style(theme::btn_secondary)
                    .on_press(Message::ShowSecureInputHelp),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .padding([8, 12])
        .width(Length::Fill)
        .style(theme::warn_banner_style);
        body_col = body_col.push(sec_box);
    }

    if !competing_imes.is_empty() {
        let names = competing_imes.join(", ");
        let ime_msg = if en {
            format!(
                "Competing Vietnamese IME detected ({names}). Disable or exit it to prevent doubled letters or shortcut conflicts."
            )
        } else {
            format!(
                "Phát hiện bộ gõ tiếng Việt khác đang chạy ({names}). Nên tắt để tránh lặp chữ hoặc xung đột phím tắt."
            )
        };
        let ime_box = container(
            row![
                text(ime_msg)
                    .size(11.5)
                    .color(pal.warn_text)
                    .width(Length::Fill),
                button(text(t(en, "Ẩn", "Dismiss")).size(11))
                    .padding([4, 9])
                    .style(theme::btn_secondary)
                    .on_press(Message::DismissImeConflictBanner),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .padding([8, 12])
        .width(Length::Fill)
        .style(theme::warn_banner_style);
        body_col = body_col.push(ime_box);
    }

    if let Some(err) = error_text {
        let err_box = container(text(err).size(11.5).color(pal.danger_text))
            .padding([7, 12])
            .width(Length::Fill)
            .style(theme::perm_banner_style);
        body_col = body_col.push(err_box);
    }

    let tab_content: Element<'a, Message> = match active_tab {
        MainTab::General => general_tab(opts, os, en),
        MainTab::Extension => match extension_tab.and_then(|ext| ext.content) {
            Some(content) => scrollable(container(content).width(Length::Fill))
                .width(Length::Fill)
                .height(Length::Fill)
                .into(),
            None => general_tab(opts, os, en),
        },
        MainTab::Advanced => {
            scrollable(container(advanced_tab(opts, os, is_elevated, en)).width(Length::Fill))
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        }
        MainTab::About => about::view(en, about_info.unwrap_or_default()),
    };
    body_col = body_col.push(tab_content);

    // -------------------------------------------------------------------------
    // Anchored Footer Bar: Live Status | Window Controls | Persistence Actions
    // -------------------------------------------------------------------------
    let (dot_color, status_color, status_label) = if startup_saved_notice {
        (
            pal.ok_text,
            pal.ok_text,
            t(en, "Đã lưu ngay mục khởi động", "Startup saved immediately"),
        )
    } else if save_enabled {
        (
            pal.warn_text,
            pal.warn_text,
            t(en, "Chưa lưu · Đang áp dụng", "Unsaved · Applied live"),
        )
    } else {
        (
            pal.ok_text,
            pal.text_muted,
            t(
                en,
                "Đã lưu · Thay đổi áp dụng ngay",
                "Saved · Changes apply live",
            ),
        )
    };

    let status_indicator = row![
        theme::color_dot(dot_color, 7.0),
        text(status_label).size(12).color(status_color),
    ]
    .spacing(7)
    .align_y(Alignment::Center);

    let hide_btn = button(text(hide_to_tray_label(os, en)).size(12.5))
        .padding([6, 12])
        .style(theme::btn_secondary)
        .on_press(Message::HideToTray);

    let exit_btn = button(text(t(en, "Thoát", "Exit")).size(12.5))
        .padding([6, 11])
        .style(theme::btn_danger_ghost)
        .on_press(Message::ExitApp);

    let footer_sep = container(rule::vertical(1).style(theme::flat_divider))
        .height(Length::Fixed(20.0))
        .padding([0, 4]);

    let defaults_btn = button(text(t(en, "Mặc định", "Defaults")).size(12.5))
        .padding([6, 10])
        .style(theme::btn_ghost)
        .on_press(Message::ApplyDefaults);

    let mut revert_btn = button(text(t(en, "Hoàn lại", "Revert")).size(12.5))
        .padding([6, 12])
        .style(theme::btn_secondary);
    if save_enabled {
        revert_btn = revert_btn.on_press(Message::RevertToSaved);
    }

    let mut save_btn = button(
        text(t(en, "Lưu lại", "Save"))
            .size(12.5)
            .font(if save_enabled {
                FONT_BOLD
            } else {
                FONT_REGULAR
            }),
    )
    .padding([6, 15])
    .style(theme::btn_primary);
    if save_enabled {
        save_btn = save_btn.on_press(Message::SaveOptions);
    }

    let footer_bar = container(
        row![
            status_indicator,
            space::horizontal(),
            row![
                hide_btn,
                exit_btn,
                footer_sep,
                defaults_btn,
                revert_btn,
                save_btn,
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        ]
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([10, 16])
    .style(theme::surface_bar_style);

    // -------------------------------------------------------------------------
    // Full Window Layout
    // -------------------------------------------------------------------------
    let root = column![
        header_bar,
        rule::horizontal(1).style(theme::border_divider),
        body_col,
        rule::horizontal(1).style(theme::border_divider),
        footer_bar,
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    container(root)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(theme::canvas_style)
        .into()
}

// =============================================================================
// Tab 1: General — Horizontal 2-Column Layout + Bottom Full-Width System Strip
// =============================================================================

fn general_tab<'a>(opts: &'a Options, os: TargetOs, en: bool) -> Element<'a, Message> {
    let pal = theme::p();

    // --- Left Column: Card 1 (Input & Encoding) + Card 2 (Switch Hotkeys) ---
    let input_header = container(
        text(t(en, "CẤU HÌNH GÕ", "INPUT"))
            .size(10.5)
            .font(FONT_BOLD)
            .color(pal.text_muted),
    )
    .padding([7, 13]);

    let vi_dot_color = if opts.vietnamese {
        pal.mode_vi_red
    } else {
        Color {
            a: 0.35,
            ..pal.mode_vi_red
        }
    };
    let en_dot_color = if !opts.vietnamese {
        pal.accent_blue
    } else {
        Color {
            a: 0.35,
            ..pal.accent_blue
        }
    };

    let mode_vi_btn = button(
        row![
            theme::color_dot(vi_dot_color, 7.0),
            text(t(en, "Tiếng Việt", "Vietnamese"))
                .size(12.5)
                .font(if opts.vietnamese {
                    FONT_BOLD
                } else {
                    FONT_REGULAR
                }),
        ]
        .spacing(7)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([5, 8])
    .style(theme::btn_segment(opts.vietnamese))
    .on_press(Message::SetVietnamese(true));

    let mode_en_btn = button(
        row![
            theme::color_dot(en_dot_color, 7.0),
            text(t(en, "Tiếng Anh", "English"))
                .size(12.5)
                .font(if !opts.vietnamese {
                    FONT_BOLD
                } else {
                    FONT_REGULAR
                }),
        ]
        .spacing(7)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([5, 8])
    .style(theme::btn_segment(!opts.vietnamese))
    .on_press(Message::SetVietnamese(false));

    let mode_segmented = container(row![mode_vi_btn, mode_en_btn].spacing(2))
        .width(Length::Fixed(234.0))
        .padding(2)
        .style(theme::pill_track_style);

    let mode_row = container(
        row![
            text(t(en, "Chế độ gõ", "Input mode"))
                .size(12.5)
                .color(pal.text_primary),
            space::horizontal(),
            mode_segmented,
        ]
        .align_y(Alignment::Center),
    )
    .padding([7, 13]);

    let methods = [
        MethodItem {
            method: InputMethod::Telex,
            english: en,
        },
        MethodItem {
            method: InputMethod::SimpleTelex,
            english: en,
        },
        MethodItem {
            method: InputMethod::SimpleTelex2,
            english: en,
        },
        MethodItem {
            method: InputMethod::Vni,
            english: en,
        },
    ];
    let selected_method = MethodItem {
        method: opts.method,
        english: en,
    };

    let method_row = container(
        row![
            text(t(en, "Kiểu gõ", "Input method"))
                .size(12.5)
                .color(pal.text_primary),
            space::horizontal(),
            pick_list(methods, Some(selected_method), |item| {
                Message::SetMethod(item.method)
            })
            .width(Length::Fixed(234.0))
            .padding([5, 10])
            .text_size(12.5)
            .style(theme::flat_pick_list)
            .menu_style(theme::flat_menu),
        ]
        .align_y(Alignment::Center),
    )
    .padding([7, 13]);

    let encoding_row = container(
        row![
            text(t(en, "Bảng mã", "Encoding"))
                .size(12.5)
                .color(pal.text_primary),
            space::horizontal(),
            pick_list(
                Charset::ALL.as_slice(),
                Some(opts.encoding),
                Message::SetEncoding,
            )
            .width(Length::Fixed(234.0))
            .padding([5, 10])
            .text_size(12.5)
            .style(theme::flat_pick_list)
            .menu_style(theme::flat_menu),
        ]
        .align_y(Alignment::Center),
    )
    .padding([7, 13]);

    let input_card = container(column![
        input_header,
        rule::horizontal(1).style(theme::flat_divider),
        mode_row,
        rule::horizontal(1).style(theme::flat_divider),
        method_row,
        rule::horizontal(1).style(theme::flat_divider),
        encoding_row,
    ])
    .width(Length::Fill)
    .style(theme::card_style);

    // Card 2: Switch Input Mode Shortcuts
    let hotkey_header = container(
        row![
            text(t(en, "PHÍM TẮT CHUYỂN CHẾ ĐỘ", "SWITCH INPUT MODE"))
                .size(10.5)
                .font(FONT_BOLD)
                .color(pal.text_muted),
            space::horizontal(),
            text(hotkey_hint_label(os, en))
                .size(11)
                .color(pal.text_muted),
        ]
        .align_y(Alignment::Center),
    )
    .padding([7, 13]);

    let caps_hint = match os {
        TargetOs::MacOs => t(en, "Shift+Caps để viết hoa", "Shift+Caps for Caps"),
        TargetOs::Windows => t(
            en,
            "Giữ / Shift+Caps để viết hoa",
            "Hold / Shift+Caps for Caps",
        ),
    };

    let preset_hotkeys = container(
        column![
            row![
                row![
                    checkbox(opts.both_shift)
                        .size(16)
                        .style(theme::flat_checkbox)
                        .on_toggle(Message::SetBothShift),
                    container(text("L-Shift + R-Shift").size(12).color(pal.text_primary))
                        .padding([2, 7])
                        .style(theme::kbd_pill_style),
                ]
                .spacing(7)
                .align_y(Alignment::Center),
                row![
                    checkbox(opts.ctrl_shift)
                        .size(16)
                        .style(theme::flat_checkbox)
                        .on_toggle(Message::SetCtrlShift),
                    container(text("Ctrl + Shift").size(12).color(pal.text_primary))
                        .padding([2, 7])
                        .style(theme::kbd_pill_style),
                ]
                .spacing(7)
                .align_y(Alignment::Center),
            ]
            .spacing(16)
            .align_y(Alignment::Center),
            row![
                checkbox(opts.caps_lock_toggle)
                    .size(16)
                    .style(theme::flat_checkbox)
                    .on_toggle(Message::SetCapsLockToggle),
                container(text("Caps Lock").size(12).color(pal.text_primary))
                    .padding([2, 7])
                    .style(theme::kbd_pill_style),
                text(caps_hint).size(11).color(pal.text_muted),
            ]
            .spacing(7)
            .align_y(Alignment::Center),
        ]
        .spacing(7),
    )
    .padding([8, 13]);

    let hk_on = opts.hotkey_enabled;
    let plus_color = if hk_on {
        pal.text_muted
    } else {
        pal.text_disabled
    };

    let mut chip_alt = button(text(alt_modifier_label(os)).size(12))
        .padding([4, 9])
        .style(theme::btn_mod_chip(opts.hotkey.alt, hk_on));
    let mut chip_ctrl = button(text("Ctrl").size(12))
        .padding([4, 9])
        .style(theme::btn_mod_chip(opts.hotkey.ctrl, hk_on));
    let mut chip_shift = button(text("Shift").size(12))
        .padding([4, 9])
        .style(theme::btn_mod_chip(opts.hotkey.shift, hk_on));

    if hk_on {
        chip_alt = chip_alt.on_press(Message::ToggleHotkeyAlt(!opts.hotkey.alt));
        chip_ctrl = chip_ctrl.on_press(Message::ToggleHotkeyCtrl(!opts.hotkey.ctrl));
        chip_shift = chip_shift.on_press(Message::ToggleHotkeyShift(!opts.hotkey.shift));
    }

    let selected_key = HotkeyKeyItem(opts.hotkey.key.to_ascii_uppercase());
    let hk_key_widget: Element<'a, Message> = if hk_on {
        pick_list(HOTKEY_KEYS.as_slice(), Some(selected_key), |item| {
            Message::SetHotkeyKey(item.0)
        })
        .width(Length::Fixed(84.0))
        .padding([4, 8])
        .text_size(12)
        .style(theme::flat_pick_list)
        .menu_style(theme::flat_menu)
        .into()
    } else {
        container(
            text(selected_key.to_string())
                .size(12)
                .color(pal.text_disabled),
        )
        .width(Length::Fixed(84.0))
        .center_x(Length::Fixed(84.0))
        .padding([4, 8])
        .style(theme::disabled_key_box_style)
        .into()
    };

    let custom_hotkey_block = container(
        column![
            checkbox(hk_on)
                .label(t(en, "Phím tắt tùy chỉnh", "Custom shortcut"))
                .size(16)
                .text_size(12.5)
                .style(theme::flat_checkbox)
                .on_toggle(Message::ToggleHotkeyEnabled),
            container(
                row![
                    chip_alt,
                    text("+").size(11.5).color(plus_color),
                    chip_ctrl,
                    text("+").size(11.5).color(plus_color),
                    chip_shift,
                    text("+").size(11.5).color(plus_color),
                    hk_key_widget,
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding(Padding {
                top: 0.0,
                right: 0.0,
                bottom: 0.0,
                left: 24.0,
            }),
        ]
        .spacing(7),
    )
    .padding([8, 13]);

    let hotkey_card = container(column![
        hotkey_header,
        rule::horizontal(1).style(theme::flat_divider),
        preset_hotkeys,
        rule::horizontal(1).style(theme::flat_divider),
        custom_hotkey_block,
    ])
    .width(Length::Fill)
    .style(theme::card_style);

    let left_col = column![input_card, hotkey_card]
        .spacing(10)
        .width(Length::FillPortion(46));

    // --- Right Column: Card 3 (Typing Options) ---
    let typing_header = container(
        text(t(en, "TÙY CHỌN GÕ", "TYPING OPTIONS"))
            .size(10.5)
            .font(FONT_BOLD)
            .color(pal.text_muted),
    )
    .padding([7, 13]);

    let modern_row = setting_toggle_row(
        t(en, "Đặt dấu kiểu hiện đại", "Modern tone placement"),
        Some(t(
            en,
            "hoà, khoẻ, thuỷ  thay vì  hòa, khỏe, thủy",
            "hoà, khoẻ, thuỷ  instead of  hòa, khỏe, thủy",
        )),
        opts.modern,
        Message::SetModern,
    );

    let auto_en_row = setting_toggle_row(
        t(
            en,
            "Tự nhận diện gõ tiếng Anh",
            "Auto-detect English typing",
        ),
        None,
        opts.auto_english,
        Message::SetAutoEnglish,
    );

    let mut deferred_chk = checkbox(opts.deferred_english)
        .label(t(
            en,
            "Khôi phục chữ gốc khi kết thúc từ (Space, dấu câu, Enter)",
            "Restore English on word boundary (Space, punctuation, Enter)",
        ))
        .size(15)
        .text_size(11.5)
        .style(theme::flat_checkbox);
    if opts.auto_english {
        deferred_chk = deferred_chk.on_toggle(Message::SetDeferredEnglish);
    }

    let deferred_subrow = container(
        row![
            container(text(""))
                .width(Length::Fixed(2.0))
                .height(Length::Fixed(18.0))
                .style(theme::subrow_accent_bar),
            deferred_chk,
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding(Padding {
        top: 6.0,
        right: 13.0,
        bottom: 7.0,
        left: 16.0,
    })
    .style(theme::subrow_style);

    let flexible_row = setting_toggle_row(
        t(en, "Bỏ dấu linh động", "Flexible tone placement"),
        Some("gisa → giá  ·  toio → tôi  ·  duongwd → đương  ·  hoanf → hoàn"),
        opts.flexible_tone,
        Message::SetFlexibleTone,
    );

    let repeat_row = setting_toggle_row(
        t(
            en,
            "Gõ lặp phím dấu/mũ/móc để hoàn tác",
            "Repeat tone, mark, or horn key to undo",
        ),
        Some("verr → ver  ·  vooo → voo"),
        opts.repeat_key_undo,
        Message::SetRepeatKeyUndo,
    );

    let shortcuts_hint = if opts.shortcuts_in_english {
        t(
            en,
            "vn → Việt Nam · Đang bật cả ở chế độ Tiếng Anh",
            "vn → Việt Nam · Enabled in English mode too",
        )
    } else {
        "vn → Việt Nam"
    };

    let shortcuts_row = container(
        row![
            column![
                text(t(en, "Gõ tắt văn bản", "Text shortcuts"))
                    .size(12.5)
                    .color(pal.text_primary),
                text(shortcuts_hint).size(11).color(pal.text_muted),
            ]
            .spacing(1),
            space::horizontal(),
            row![
                button(text(t(en, "Soạn danh sách →", "Edit list →")).size(12))
                    .padding([4, 10])
                    .style(theme::btn_secondary)
                    .on_press(Message::OpenShortcuts),
                toggler(opts.shortcuts_enabled)
                    .size(18.0)
                    .style(theme::flat_toggler)
                    .on_toggle(Message::SetShortcutsEnabled),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        ]
        .align_y(Alignment::Center),
    )
    .padding([8, 13]);

    let typing_card = container(column![
        typing_header,
        rule::horizontal(1).style(theme::flat_divider),
        modern_row,
        rule::horizontal(1).style(theme::flat_divider),
        auto_en_row,
        rule::horizontal(1).style(theme::flat_divider),
        deferred_subrow,
        rule::horizontal(1).style(theme::flat_divider),
        flexible_row,
        rule::horizontal(1).style(theme::flat_divider),
        repeat_row,
        rule::horizontal(1).style(theme::flat_divider),
        shortcuts_row,
    ])
    .width(Length::FillPortion(54))
    .style(theme::card_style);

    let top_grid = row![left_col, typing_card]
        .spacing(12)
        .align_y(Alignment::Start);

    // --- Bottom Full-Width Horizontal System Strip ---
    let auto_saved_badge = container(
        text(t(en, "Tự động lưu", "Auto-saved"))
            .size(10.5)
            .font(FONT_BOLD)
            .color(pal.ok_text),
    )
    .padding([1, 7])
    .style(theme::auto_saved_pill_style);

    let start_tray_cell = container(
        row![
            text(start_to_tray_label(os, en))
                .size(12.5)
                .color(pal.text_primary),
            space::horizontal(),
            toggler(opts.start_to_tray)
                .size(18.0)
                .style(theme::flat_toggler)
                .on_toggle(Message::SetStartToTray),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([9, 14]);

    let startup_cell = container(
        row![
            row![
                text(startup_label(os, en))
                    .size(12.5)
                    .color(pal.text_primary),
                auto_saved_badge,
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            space::horizontal(),
            toggler(opts.startup)
                .size(18.0)
                .style(theme::flat_toggler)
                .on_toggle(Message::ToggleStartupImmediate),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([9, 14]);

    let system_card = container(
        row![
            start_tray_cell,
            container(rule::vertical(1).style(theme::flat_divider)).height(Length::Fixed(40.0)),
            startup_cell,
        ]
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .style(theme::card_style);

    column![top_grid, system_card]
        .spacing(10)
        .width(Length::Fill)
        .into()
}

// =============================================================================
// Tab 2: Advanced — Smart Switch Card + Speed Telex & Rules + Display Strip
// =============================================================================

fn advanced_tab<'a>(
    opts: &'a Options,
    os: TargetOs,
    is_elevated: bool,
    en: bool,
) -> Element<'a, Message> {
    let pal = theme::p();

    // Top Card: Smart Switch + Excluded Apps & Delivery Profiles & User Dict + Clipboard / Admin
    let rules_count = opts.excluded_apps.len() + opts.app_profiles.len() + opts.user_english.len();
    let rules_btn_label = if rules_count > 0 {
        format!(
            "{} ({rules_count}) →",
            t(en, "Ứng dụng & Từ điển", "Apps & Dict")
        )
    } else {
        t(en, "Ứng dụng & Từ điển →", "Apps & Dict →").to_string()
    };

    let smart_header = container(
        text(t(
            en,
            "SMART SWITCH, HỒ SƠ ỨNG DỤNG & TƯƠNG THÍCH",
            "SMART SWITCH, APP PROFILES & COMPATIBILITY",
        ))
        .size(10.5)
        .font(FONT_BOLD)
        .color(pal.text_muted),
    )
    .padding([7, 13]);

    let smart_row = container(
        row![
            column![
                text(t(
                    en,
                    "Smart Switch (nhớ Việt/Anh theo ứng dụng)",
                    "Smart Switch (remember VN/EN per app)",
                ))
                .size(12.5)
                .color(pal.text_primary),
                text(t(
                    en,
                    "Tự đổi chế độ theo app · Cấu hình loại trừ, hồ sơ gõ & từ điển giữ nguyên",
                    "Auto-switch mode per app · Configure exclusions, profiles & personal ignore dictionary",
                ))
                .size(11)
                .color(pal.text_muted),
            ]
            .spacing(1)
            .width(Length::Fill),
            row![
                button(text(rules_btn_label).size(12))
                    .padding([5, 11])
                    .style(theme::btn_secondary)
                    .on_press(Message::OpenExcludedApps),
                toggler(opts.smart_switch)
                    .size(18.0)
                    .style(theme::flat_toggler)
                    .on_toggle(Message::SetSmartSwitch),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    )
    .padding([8, 13]);

    let encoding_rules_count = opts.app_profiles.encoding_count();
    let encoding_btn_label = if encoding_rules_count > 0 {
        format!(
            "{} ({encoding_rules_count}) →",
            t(en, "Chọn ứng dụng", "Select apps")
        )
    } else {
        t(en, "Chọn ứng dụng →", "Select apps →").to_string()
    };

    let per_app_encoding_row = container(
        row![
            column![
                text(t(
                    en,
                    "Chuyển bảng mã theo ứng dụng",
                    "Per-app encoding switch",
                ))
                .size(12.5)
                .color(pal.text_primary),
                text(t(
                    en,
                    "Tự đổi bảng mã (TCVN3, VNI Windows…) khi chuyển sang ứng dụng đã chọn",
                    "Auto-switch output charset (TCVN3, VNI Windows…) for selected apps",
                ))
                .size(11)
                .color(pal.text_muted),
            ]
            .spacing(1)
            .width(Length::Fill),
            row![
                button(text(encoding_btn_label).size(12))
                    .padding([5, 11])
                    .style(theme::btn_secondary)
                    .on_press(Message::OpenAppProfiles),
                toggler(opts.per_app_encoding)
                    .size(18.0)
                    .style(theme::flat_toggler)
                    .on_toggle(Message::SetPerAppEncoding),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    )
    .padding([8, 13]);

    let clipboard_row = setting_toggle_row(
        t(
            en,
            "Luôn dùng Clipboard để gõ Unicode",
            "Always use Clipboard for Unicode typing",
        ),
        Some(t(
            en,
            "Tương thích HTKK, MISA, ứng dụng cũ (ưu tiên sau hồ sơ từng ứng dụng)",
            "Compatibility fallback for HTKK, MISA, legacy apps (per-app profiles take precedence)",
        )),
        opts.always_use_clipboard,
        Message::SetAlwaysUseClipboard,
    );

    let mut smart_col = column![
        smart_header,
        rule::horizontal(1).style(theme::flat_divider),
        smart_row,
        rule::horizontal(1).style(theme::flat_divider),
        per_app_encoding_row,
        rule::horizontal(1).style(theme::flat_divider),
        clipboard_row,
    ];

    if os == TargetOs::Windows {
        let web_password_row = setting_toggle_row(
            t(
                en,
                "Tạm dừng gõ tiếng Việt trong ô mật khẩu trên web",
                "Pause Vietnamese typing in web password fields",
            ),
            Some(t(
                en,
                "Hỗ trợ Chrome, Edge, Firefox, WebView2 & Electron (có thể tăng nhẹ RAM trình duyệt)",
                "Supports Chrome, Edge, Firefox, WebView2 & Electron (may slightly increase browser memory)",
            )),
            opts.password_detection == PasswordDetectionMode::Web,
            Message::SetWebPasswordDetection,
        );

        let admin_status_widget: Element<'a, Message> = if is_elevated {
            container(
                text(t(en, "Đang chạy Admin", "Elevated"))
                    .size(10.5)
                    .font(FONT_BOLD)
                    .color(pal.ok_text),
            )
            .padding([2, 8])
            .style(theme::auto_saved_pill_style)
            .into()
        } else {
            button(text(t(en, "Khởi động lại Admin", "Restart as Admin")).size(11.5))
                .padding([4, 10])
                .style(theme::btn_secondary)
                .on_press(Message::RestartAsAdmin)
                .into()
        };

        let admin_row = container(
            row![
                column![
                    text(t(
                        en,
                        "Chạy với quyền Quản trị (Administrator)",
                        "Run with Administrator privileges",
                    ))
                    .size(12.5)
                    .color(pal.text_primary),
                    text(t(
                        en,
                        "Gõ được trong HTKK, MISA, app Admin & tự khởi động không hiện UAC (Task Scheduler)",
                        "Enables typing in HTKK, MISA, elevated apps & UAC-free autostart via Task Scheduler",
                    ))
                    .size(11)
                    .color(pal.text_muted),
                ]
                .spacing(1)
                .width(Length::Fill),
                row![
                    admin_status_widget,
                    toggler(opts.run_as_admin)
                        .size(18.0)
                        .style(theme::flat_toggler)
                        .on_toggle(Message::ToggleRunAsAdminImmediate),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        )
        .padding([8, 13]);

        smart_col = smart_col
            .push(rule::horizontal(1).style(theme::flat_divider))
            .push(web_password_row)
            .push(rule::horizontal(1).style(theme::flat_divider))
            .push(admin_row);
    }

    let smart_card = container(smart_col)
        .width(Length::Fill)
        .style(theme::card_style);

    // Middle Left Card: Speed Telex (Telex tốc ký)
    let speed_header = container(
        text(t(en, "TELEX TỐC KÝ", "SPEED TELEX"))
            .size(10.5)
            .font(FONT_BOLD)
            .color(pal.text_muted),
    )
    .padding([7, 13]);

    let quick_telex_row = setting_toggle_row(
        t(en, "Gõ nhanh phụ âm kép (Quick Telex)", "Quick Telex"),
        Some("cc → ch · gg → gi · kk → kh · nn → ng · pp → ph · qq → qu · tt → th"),
        opts.quick_telex,
        Message::SetQuickTelex,
    );
    let quick_start_row = setting_toggle_row(
        t(en, "Gõ tắt phụ âm đầu", "Quick start consonants"),
        Some("f → ph  ·  j → gi  ·  w → qu"),
        opts.quick_start_consonant,
        Message::SetQuickStartConsonant,
    );
    let quick_end_row = setting_toggle_row(
        t(en, "Gõ tắt phụ âm cuối", "Quick end consonants"),
        Some("g → ng  ·  h → nh  ·  k → ch"),
        opts.quick_end_consonant,
        Message::SetQuickEndConsonant,
    );

    let speed_card = container(column![
        speed_header,
        rule::horizontal(1).style(theme::flat_divider),
        quick_telex_row,
        rule::horizontal(1).style(theme::flat_divider),
        quick_start_row,
        rule::horizontal(1).style(theme::flat_divider),
        quick_end_row,
    ])
    .width(Length::Fill)
    .style(theme::card_style);

    // Middle Right Card: Advanced Typing Behavior
    let rules_header = container(
        text(t(en, "HÀNH VI GÕ NÂNG CAO", "ADVANCED TYPING"))
            .size(10.5)
            .font(FONT_BOLD)
            .color(pal.text_muted),
    )
    .padding([7, 13]);

    let zfwj_row = setting_toggle_row(
        t(
            en,
            "Cho phép dùng f, z, w, j làm phụ âm đầu",
            "Allow f, z, w, j as initial consonants",
        ),
        Some("fải  ·  zì  ·  jì  ·  wá"),
        opts.allow_consonant_zfwj,
        Message::SetAllowConsonantZfwj,
    );
    let esc_row = setting_toggle_row(
        t(
            en,
            "Bấm Esc khôi phục chữ gốc của từ đang gõ",
            "Press Esc to restore raw keys of active word",
        ),
        Some("là + Esc → laf"),
        opts.esc_restore,
        Message::SetEscRestore,
    );
    let auto_cap_row = setting_toggle_row(
        t(
            en,
            "Tự động viết hoa chữ cái đầu câu",
            "Auto-capitalize first letter of sentences",
        ),
        Some(t(
            en,
            "Sau dấu chấm, chấm hỏi, chấm than hoặc Enter",
            "After period, question mark, exclamation mark, or Enter",
        )),
        opts.auto_capitalize,
        Message::SetAutoCapitalize,
    );

    let rules_card = container(column![
        rules_header,
        rule::horizontal(1).style(theme::flat_divider),
        zfwj_row,
        rule::horizontal(1).style(theme::flat_divider),
        esc_row,
        rule::horizontal(1).style(theme::flat_divider),
        auto_cap_row,
    ])
    .width(Length::Fill)
    .style(theme::card_style);

    let bottom_grid = row![speed_card, rules_card]
        .spacing(12)
        .align_y(Alignment::Start);

    // Bottom Strip: HUD & Monochrome Tray Icon (P2.2)
    let hud_cell = container(
        row![
            text(t(
                en,
                "Thông báo nổi (HUD) khi đổi Việt/Anh",
                "Show transient HUD on VN/EN switch",
            ))
            .size(12.5)
            .color(pal.text_primary),
            space::horizontal(),
            toggler(opts.mode_hud)
                .size(18.0)
                .style(theme::flat_toggler)
                .on_toggle(Message::SetModeHud),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([8, 14]);

    let mono_label = match os {
        TargetOs::MacOs => t(
            en,
            "Biểu tượng menu bar đơn sắc (Template)",
            "Monochrome menu bar icon (Template)",
        ),
        TargetOs::Windows => t(
            en,
            "Biểu tượng khay hệ thống đơn sắc",
            "Monochrome system tray icon",
        ),
    };
    let mono_cell = container(
        row![
            text(mono_label).size(12.5).color(pal.text_primary),
            space::horizontal(),
            toggler(opts.monochrome_tray_icon)
                .size(18.0)
                .style(theme::flat_toggler)
                .on_toggle(Message::SetMonochromeTrayIcon),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([8, 14]);

    let display_strip = container(
        row![
            hud_cell,
            container(rule::vertical(1).style(theme::flat_divider)).height(Length::Fixed(38.0)),
            mono_cell,
        ]
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .style(theme::card_style);

    column![smart_card, bottom_grid, display_strip]
        .spacing(10)
        .width(Length::Fill)
        .into()
}

fn setting_toggle_row<'a>(
    title: &'a str,
    hint: Option<&'a str>,
    is_on: bool,
    on_toggle: impl Fn(bool) -> Message + 'a,
) -> Element<'a, Message> {
    let pal = theme::p();
    let info: Element<'a, Message> = match hint {
        Some(h) => column![
            text(title).size(12.5).color(pal.text_primary),
            text(h).size(11).color(pal.text_muted),
        ]
        .spacing(1)
        .width(Length::Fill)
        .into(),
        None => text(title)
            .size(12.5)
            .color(pal.text_primary)
            .width(Length::Fill)
            .into(),
    };

    container(
        row![
            info,
            toggler(is_on)
                .size(18.0)
                .style(theme::flat_toggler)
                .on_toggle(on_toggle),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    )
    .padding([8, 13])
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_tabs_order_with_and_without_extension() {
        assert_eq!(
            visible_tabs(false),
            vec![MainTab::General, MainTab::Advanced, MainTab::About]
        );
        assert_eq!(
            visible_tabs(true),
            vec![
                MainTab::General,
                MainTab::Extension,
                MainTab::Advanced,
                MainTab::About,
            ]
        );
    }

    #[test]
    fn hotkey_keys_start_with_space_followed_by_alphabet() {
        assert_eq!(HOTKEY_KEYS.len(), 27);
        assert_eq!(HOTKEY_KEYS[0], HotkeyKeyItem(' '));
        assert_eq!(HOTKEY_KEYS[0].to_string(), "Space");
        for (idx, letter) in ('A'..='Z').enumerate() {
            assert_eq!(HOTKEY_KEYS[idx + 1], HotkeyKeyItem(letter));
            assert_eq!(HOTKEY_KEYS[idx + 1].to_string(), letter.to_string());
        }
    }
}

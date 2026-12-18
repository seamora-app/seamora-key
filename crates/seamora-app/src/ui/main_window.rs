use std::fmt;

use iced::widget::{
    button, checkbox, column, container, pick_list, row, rule, space, text, toggler,
};
use iced::{Alignment, Color, Element, Length, Padding};
use seamora_core::converter::Charset;
use seamora_core::hotkey::TargetOs;
use seamora_core::i18n::{
    APP_VERSION, accessibility_banner, alt_modifier_label, hide_to_tray_label, hotkey_hint_label,
    open_system_settings_label, recheck_permission_label, start_to_tray_label, startup_label, t,
};
use seamora_core::settings::Options;
use seamora_core::viet::InputMethod;
use seamora_platform::traits::PermissionStatus;
use seamora_voice_api::{Edition, VoicePermissionStatus, VoiceStatus};

use crate::app::Message;
use crate::ui::theme::{
    self, ACCENT_BLUE, DANGER_TEXT, FONT_BOLD, FONT_REGULAR, MODE_VI_RED, OK_TEXT, TEXT_DISABLED,
    TEXT_MUTED, TEXT_PRIMARY, WARN_TEXT,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MainTab {
    #[default]
    General,
    Advanced,
    /// Shown only in the Pro edition (`Edition::Pro`).
    Voice,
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

const LETTERS: [char; 26] = [
    'A', 'B', 'C', 'D', 'E', 'F', 'G', 'H', 'I', 'J', 'K', 'L', 'M', 'N', 'O', 'P', 'Q', 'R', 'S',
    'T', 'U', 'V', 'W', 'X', 'Y', 'Z',
];

fn count_active_advanced(opts: &Options) -> usize {
    [
        opts.smart_switch,
        opts.quick_telex,
        opts.quick_start_consonant,
        opts.quick_end_consonant,
        opts.allow_consonant_zfwj,
        opts.esc_restore,
        opts.auto_capitalize,
    ]
    .into_iter()
    .filter(|&v| v)
    .count()
}

#[allow(clippy::too_many_arguments)]
pub fn view<'a>(
    edition: Edition,
    opts: &'a Options,
    save_enabled: bool,
    startup_saved_notice: bool,
    active_tab: MainTab,
    permission: PermissionStatus,
    voice_status: VoiceStatus,
    voice_permission: VoicePermissionStatus,
    error_text: Option<&'a str>,
) -> Element<'a, Message> {
    let en = opts.english_ui;
    let os = TargetOs::current();

    // -------------------------------------------------------------------------
    // Header Bar: Brand + Version | Segmented Tabs (Cơ bản / Nâng cao [/ Giọng nói]) | Tools + VI/EN + About
    // -------------------------------------------------------------------------
    let version_pill = container(text(format!("v{APP_VERSION}")).size(11).color(TEXT_MUTED))
        .padding([2, 8])
        .style(theme::version_pill_style);

    let identity = row![
        theme::app_mark(28.0),
        text(edition.display_name(en))
            .size(16.5)
            .font(FONT_BOLD)
            .color(TEXT_PRIMARY),
        version_pill,
    ]
    .spacing(9)
    .align_y(Alignment::Center);

    let is_general = active_tab == MainTab::General;
    let is_advanced = active_tab == MainTab::Advanced;
    let is_voice = active_tab == MainTab::Voice;
    let adv_active_count = count_active_advanced(opts);
    let adv_tab_label = if adv_active_count > 0 {
        format!("{} ({adv_active_count})", t(en, "Nâng cao", "Advanced"))
    } else {
        t(en, "Nâng cao", "Advanced").to_string()
    };

    let tab_general_btn = button(
        text(t(en, "Cơ bản", "General"))
            .size(12)
            .font(if is_general { FONT_BOLD } else { FONT_REGULAR }),
    )
    .padding([4, 14])
    .style(theme::btn_segment(is_general))
    .on_press(Message::SetMainTab(MainTab::General));

    let tab_advanced_btn = button(text(adv_tab_label).size(12).font(if is_advanced {
        FONT_BOLD
    } else {
        FONT_REGULAR
    }))
    .padding([4, 14])
    .style(theme::btn_segment(is_advanced))
    .on_press(Message::SetMainTab(MainTab::Advanced));

    let mut nav_row = row![tab_general_btn, tab_advanced_btn].spacing(2);
    if edition.is_pro() {
        let tab_voice_btn = button(
            text(t(en, "Giọng nói", "Voice"))
                .size(12)
                .font(if is_voice { FONT_BOLD } else { FONT_REGULAR }),
        )
        .padding([4, 14])
        .style(theme::btn_segment(is_voice))
        .on_press(Message::SetMainTab(MainTab::Voice));
        nav_row = nav_row.push(tab_voice_btn);
    }

    let nav_tabs = container(nav_row).padding(2).style(theme::pill_track_style);

    let convert_btn = button(text(t(en, "Chuyển mã →", "Convert →")).size(12))
        .padding([5, 11])
        .style(theme::btn_secondary)
        .on_press(Message::OpenConverter);

    // VI first (Vietnamese is the default interface language)
    let lang_vi_btn =
        button(
            text("VI")
                .size(11.5)
                .font(if !en { FONT_BOLD } else { FONT_REGULAR }),
        )
        .padding([3, 9])
        .style(theme::btn_segment(!en))
        .on_press(Message::SetEnglishUi(false));

    let lang_en_btn = button(
        text("EN")
            .size(11.5)
            .font(if en { FONT_BOLD } else { FONT_REGULAR }),
    )
    .padding([3, 9])
    .style(theme::btn_segment(en))
    .on_press(Message::SetEnglishUi(true));

    let lang_pill = container(row![lang_vi_btn, lang_en_btn].spacing(2))
        .padding(2)
        .style(theme::pill_track_style);

    let info_btn = button(
        container(text("i").size(13).font(FONT_BOLD))
            .width(Length::Fixed(26.0))
            .height(Length::Fixed(26.0))
            .center_x(Length::Fixed(26.0))
            .center_y(Length::Fixed(26.0)),
    )
    .padding(0)
    .style(theme::btn_icon)
    .on_press(Message::OpenAbout);

    let header_bar = container(
        row![
            identity,
            space::horizontal(),
            nav_tabs,
            space::horizontal(),
            row![convert_btn, lang_pill, info_btn]
                .spacing(8)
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
                    .color(DANGER_TEXT)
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

    if let Some(err) = error_text {
        let err_box = container(text(err).size(11.5).color(DANGER_TEXT))
            .padding([7, 12])
            .width(Length::Fill)
            .style(theme::perm_banner_style);
        body_col = body_col.push(err_box);
    }

    let tab_content: Element<'a, Message> = match active_tab {
        MainTab::General => general_tab(opts, os, en),
        MainTab::Advanced => advanced_tab(opts, en),
        MainTab::Voice if edition.is_pro() => voice_tab(voice_status, voice_permission, en),
        MainTab::Voice => general_tab(opts, os, en),
    };
    body_col = body_col.push(tab_content);

    // -------------------------------------------------------------------------
    // Anchored Footer Bar: Live Status | Window Controls | Persistence Actions
    // -------------------------------------------------------------------------
    let (dot_color, status_color, status_label) = if startup_saved_notice {
        (
            OK_TEXT,
            OK_TEXT,
            t(en, "Đã lưu ngay mục khởi động", "Startup saved immediately"),
        )
    } else if save_enabled {
        (
            WARN_TEXT,
            WARN_TEXT,
            t(en, "Chưa lưu · Đang áp dụng", "Unsaved · Applied live"),
        )
    } else {
        (
            OK_TEXT,
            TEXT_MUTED,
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
    // --- Left Column: Card 1 (Input & Encoding) + Card 2 (Switch Hotkeys) ---
    let input_header = container(
        text(t(en, "CẤU HÌNH GÕ", "INPUT"))
            .size(10.5)
            .font(FONT_BOLD)
            .color(TEXT_MUTED),
    )
    .padding([7, 13]);

    let vi_dot_color = if opts.vietnamese {
        MODE_VI_RED
    } else {
        Color {
            a: 0.35,
            ..MODE_VI_RED
        }
    };
    let en_dot_color = if !opts.vietnamese {
        ACCENT_BLUE
    } else {
        Color {
            a: 0.35,
            ..ACCENT_BLUE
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
                .color(TEXT_PRIMARY),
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
                .color(TEXT_PRIMARY),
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
                .color(TEXT_PRIMARY),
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
                .color(TEXT_MUTED),
            space::horizontal(),
            text(hotkey_hint_label(os, en)).size(11).color(TEXT_MUTED),
        ]
        .align_y(Alignment::Center),
    )
    .padding([7, 13]);

    let preset_hotkeys = container(
        row![
            row![
                checkbox(opts.both_shift)
                    .size(16)
                    .style(theme::flat_checkbox)
                    .on_toggle(Message::SetBothShift),
                container(text("L-Shift + R-Shift").size(12).color(TEXT_PRIMARY))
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
                container(text("Ctrl + Shift").size(12).color(TEXT_PRIMARY))
                    .padding([2, 7])
                    .style(theme::kbd_pill_style),
            ]
            .spacing(7)
            .align_y(Alignment::Center),
        ]
        .spacing(16)
        .align_y(Alignment::Center),
    )
    .padding([9, 13]);

    let hk_on = opts.hotkey_enabled;
    let plus_color = if hk_on { TEXT_MUTED } else { TEXT_DISABLED };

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

    let hk_key_widget: Element<'a, Message> = if hk_on {
        pick_list(
            LETTERS.as_slice(),
            Some(opts.hotkey.key),
            Message::SetHotkeyKey,
        )
        .width(Length::Fixed(54.0))
        .padding([4, 8])
        .text_size(12)
        .style(theme::flat_pick_list)
        .menu_style(theme::flat_menu)
        .into()
    } else {
        container(
            text(opts.hotkey.key.to_string())
                .size(12)
                .color(TEXT_DISABLED),
        )
        .width(Length::Fixed(54.0))
        .center_x(Length::Fixed(54.0))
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
            .color(TEXT_MUTED),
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

    let shortcuts_row = container(
        row![
            column![
                text(t(en, "Gõ tắt văn bản", "Text shortcuts"))
                    .size(12.5)
                    .color(TEXT_PRIMARY),
                text("vn → Việt Nam").size(11).color(TEXT_MUTED),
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
            .color(OK_TEXT),
    )
    .padding([1, 7])
    .style(theme::auto_saved_pill_style);

    let start_tray_cell = container(
        row![
            text(start_to_tray_label(os, en))
                .size(12.5)
                .color(TEXT_PRIMARY),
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
                text(startup_label(os, en)).size(12.5).color(TEXT_PRIMARY),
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
// Tab 2: Advanced — Smart Switch Card + Horizontal 2-Column Speed Telex & Rules
// =============================================================================

fn advanced_tab<'a>(opts: &'a Options, en: bool) -> Element<'a, Message> {
    // Top Card: Smart Switch + Excluded Apps
    let excluded_count = opts.excluded_apps.len();
    let excluded_btn_label = if excluded_count > 0 {
        format!(
            "{} ({excluded_count}) →",
            t(en, "Loại trừ app", "Excluded apps")
        )
    } else {
        t(en, "Loại trừ app →", "Excluded apps →").to_string()
    };

    let smart_header = container(
        text(t(en, "SMART SWITCH & ỨNG DỤNG", "SMART SWITCH & APPS"))
            .size(10.5)
            .font(FONT_BOLD)
            .color(TEXT_MUTED),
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
                .color(TEXT_PRIMARY),
                text(t(
                    en,
                    "Tự đổi chế độ khi chuyển giữa Terminal, IDE, trình duyệt…",
                    "Automatically switches mode across terminals, IDEs, browsers…",
                ))
                .size(11)
                .color(TEXT_MUTED),
            ]
            .spacing(1)
            .width(Length::Fill),
            row![
                button(text(excluded_btn_label).size(12))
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
    .padding([9, 13]);

    let smart_card = container(column![
        smart_header,
        rule::horizontal(1).style(theme::flat_divider),
        smart_row,
    ])
    .width(Length::Fill)
    .style(theme::card_style);

    // Bottom Left Card: Speed Telex (Telex tốc ký)
    let speed_header = container(
        text(t(en, "TELEX TỐC KÝ", "SPEED TELEX"))
            .size(10.5)
            .font(FONT_BOLD)
            .color(TEXT_MUTED),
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

    // Bottom Right Card: Advanced Typing Behavior
    let rules_header = container(
        text(t(en, "HÀNH VI GÕ NÂNG CAO", "ADVANCED TYPING"))
            .size(10.5)
            .font(FONT_BOLD)
            .color(TEXT_MUTED),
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

    column![smart_card, bottom_grid]
        .spacing(10)
        .width(Length::Fill)
        .into()
}

// =============================================================================
// Tab 3: Voice (Pro edition extension slot)
// =============================================================================

fn voice_tab<'a>(
    status: VoiceStatus,
    permission: VoicePermissionStatus,
    en: bool,
) -> Element<'a, Message> {
    let status_text = match status {
        VoiceStatus::Unavailable => t(en, "Chưa kích hoạt", "Unavailable"),
        VoiceStatus::Idle => t(
            en,
            "Sẵn sàng (khung kiến trúc Pro)",
            "Ready (Pro extension slot)",
        ),
        VoiceStatus::Listening => t(en, "Đang lắng nghe…", "Listening…"),
        VoiceStatus::Processing => t(en, "Đang xử lý…", "Processing…"),
        VoiceStatus::Error => t(en, "Lỗi tạm thời", "Temporary error"),
    };
    let perm_text = match permission {
        VoicePermissionStatus::NotRequired => t(en, "Chưa yêu cầu", "Not required yet"),
        VoicePermissionStatus::Granted => t(en, "Đã cấp quyền Micro", "Microphone granted"),
        VoicePermissionStatus::NeedsMicrophone => {
            t(en, "Cần cấp quyền Micro", "Microphone permission required")
        }
        VoicePermissionStatus::Denied => t(en, "Đã từ chối quyền Micro", "Microphone denied"),
    };

    let header = container(
        text(t(
            en,
            "NHẬP LIỆU BẰNG GIỌNG NÓI (PRO)",
            "VOICE TYPING (PRO)",
        ))
        .size(10.5)
        .font(FONT_BOLD)
        .color(TEXT_MUTED),
    )
    .padding([7, 13]);

    let status_row = container(
        row![
            text(t(en, "Trạng thái mô-đun", "Module status"))
                .size(12.5)
                .color(TEXT_PRIMARY),
            space::horizontal(),
            text(status_text).size(12).color(TEXT_MUTED),
        ]
        .align_y(Alignment::Center),
    )
    .padding([9, 13]);

    let perm_row = container(
        row![
            text(t(en, "Quyền Micro", "Microphone permission"))
                .size(12.5)
                .color(TEXT_PRIMARY),
            space::horizontal(),
            text(perm_text).size(12).color(TEXT_MUTED),
        ]
        .align_y(Alignment::Center),
    )
    .padding([9, 13]);

    let cfg_row = container(
        row![
            text(t(en, "Tệp cấu hình riêng", "Dedicated config file"))
                .size(12.5)
                .color(TEXT_PRIMARY),
            space::horizontal(),
            text("voice.ini").size(12).color(TEXT_MUTED),
        ]
        .align_y(Alignment::Center),
    )
    .padding([9, 13]);

    let note_row = container(
        text(t(
            en,
            "Phiên bản Pro đã tách biệt hoàn toàn không gian cấu hình (voice.ini), quyền hệ điều hành và cổng chèn văn bản an toàn để sẵn sàng tích hợp bộ máy nhập liệu bằng giọng nói mà không ảnh hưởng tới bản Lite.",
            "The Pro edition isolates its configuration (voice.ini), OS permissions, and secure text-injection port so the voice typing engine can plug in cleanly without impacting Lite.",
        ))
        .size(12)
        .color(TEXT_MUTED),
    )
    .padding([10, 13]);

    let voice_card = container(column![
        header,
        rule::horizontal(1).style(theme::flat_divider),
        status_row,
        rule::horizontal(1).style(theme::flat_divider),
        perm_row,
        rule::horizontal(1).style(theme::flat_divider),
        cfg_row,
        rule::horizontal(1).style(theme::flat_divider),
        note_row,
    ])
    .width(Length::Fill)
    .style(theme::card_style);

    column![voice_card].spacing(10).width(Length::Fill).into()
}

fn setting_toggle_row<'a>(
    title: &'a str,
    hint: Option<&'a str>,
    is_on: bool,
    on_toggle: impl Fn(bool) -> Message + 'a,
) -> Element<'a, Message> {
    let info: Element<'a, Message> = match hint {
        Some(h) => column![
            text(title).size(12.5).color(TEXT_PRIMARY),
            text(h).size(11).color(TEXT_MUTED),
        ]
        .spacing(1)
        .width(Length::Fill)
        .into(),
        None => text(title)
            .size(12.5)
            .color(TEXT_PRIMARY)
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

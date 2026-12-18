use std::fmt;

use iced::widget::{
    button, checkbox, column, container, pick_list, row, rule, space, text, text_editor,
};
use iced::{Alignment, Element, Length};
use seamora_core::converter::{CaseTransform, Charset, ConvertOptions};
use seamora_core::hotkey::TargetOs;
use seamora_core::i18n::t;
use seamora_core::money_vi::{MoneyFormatOptions, QUICK_SYMBOLS, number_to_vietnamese_words};
use seamora_core::settings::Options;
use seamora_platform::clipboard::RichClipboardData;

use crate::app::Message;
use crate::ui::theme::{self, FONT_BOLD, FONT_REGULAR};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConverterTab {
    #[default]
    Encoding,
    MoneyAndSymbols,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SourceCharsetChoice {
    #[default]
    Auto,
    Explicit(Charset),
}

impl SourceCharsetChoice {
    pub fn as_option(self) -> Option<Charset> {
        match self {
            SourceCharsetChoice::Auto => None,
            SourceCharsetChoice::Explicit(c) => Some(c),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SourceItem {
    choice: SourceCharsetChoice,
    english: bool,
}

impl fmt::Display for SourceItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.choice {
            SourceCharsetChoice::Auto => {
                f.write_str(t(self.english, "Tự nhận diện (Auto)", "Auto-detect"))
            }
            SourceCharsetChoice::Explicit(c) => f.write_str(c.display_name()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CaseItem {
    mode: CaseTransform,
    english: bool,
}

impl fmt::Display for CaseItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self.mode {
            CaseTransform::Keep => t(self.english, "Giữ nguyên chữ", "Keep case"),
            CaseTransform::Uppercase => t(self.english, "CHỮ HOA", "UPPERCASE"),
            CaseTransform::Lowercase => t(self.english, "chữ thường", "lowercase"),
            CaseTransform::SentenceCase => t(self.english, "Viết hoa đầu câu", "Sentence case"),
            CaseTransform::TitleCase => t(self.english, "Viết Hoa Mỗi Từ", "Title Case"),
        };
        f.write_str(label)
    }
}

pub struct ConverterState {
    pub tab: ConverterTab,
    pub source: SourceCharsetChoice,
    pub detected_source: Option<Charset>,
    pub target: Charset,
    pub strip_diacritics: bool,
    pub case_transform: CaseTransform,
    pub preserve_formatting: bool,
    pub remap_legacy_fonts: bool,
    pub loaded_rich: Option<RichClipboardData>,
    pub converted_rich: Option<RichClipboardData>,
    pub input: text_editor::Content,
    pub output: text_editor::Content,
    pub money_input: text_editor::Content,
    pub money_opts: MoneyFormatOptions,
    pub status: String,
}

impl Default for ConverterState {
    fn default() -> Self {
        Self {
            tab: ConverterTab::Encoding,
            source: SourceCharsetChoice::Auto,
            detected_source: None,
            target: Charset::UnicodeNfc,
            strip_diacritics: false,
            case_transform: CaseTransform::Keep,
            preserve_formatting: true,
            remap_legacy_fonts: true,
            loaded_rich: None,
            converted_rich: None,
            input: text_editor::Content::new(),
            output: text_editor::Content::new(),
            money_input: text_editor::Content::with_text("1.250.000"),
            money_opts: MoneyFormatOptions::default(),
            status: String::new(),
        }
    }
}

impl ConverterState {
    pub fn convert_options(&self) -> ConvertOptions {
        ConvertOptions {
            source: self.source.as_option(),
            target: self.target,
            strip_diacritics: self.strip_diacritics,
            case_transform: self.case_transform,
        }
    }

    pub fn money_output(&self) -> Result<String, String> {
        let raw = self.money_input.text();
        number_to_vietnamese_words(&raw, self.money_opts).map_err(|e| e.to_string())
    }
}

pub fn view<'a>(
    state: &'a ConverterState,
    opts: &'a Options,
    english: bool,
) -> Element<'a, Message> {
    let pal = theme::p();
    let os = TargetOs::current();
    let is_enc = state.tab == ConverterTab::Encoding;

    let tab_enc = button(
        text(t(english, "Chuyển mã", "Converter"))
            .size(12)
            .font(if is_enc { FONT_BOLD } else { FONT_REGULAR }),
    )
    .padding([4, 12])
    .style(theme::btn_segment(is_enc))
    .on_press(Message::ConverterSetTab(ConverterTab::Encoding));

    let tab_money = button(
        text(t(english, "Số tiền & Ký hiệu", "Money & Symbols"))
            .size(12)
            .font(if !is_enc { FONT_BOLD } else { FONT_REGULAR }),
    )
    .padding([4, 12])
    .style(theme::btn_segment(!is_enc))
    .on_press(Message::ConverterSetTab(ConverterTab::MoneyAndSymbols));

    let tabs = container(row![tab_enc, tab_money].spacing(2))
        .padding(2)
        .style(theme::pill_track_style);

    let mut header_row = row![
        text(t(english, "Công cụ văn bản", "Text tools"))
            .size(15)
            .font(FONT_BOLD)
            .color(pal.text_primary),
        space::horizontal(),
        tabs,
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    if is_enc {
        header_row = header_row.push(space::horizontal()).push(
            row![
                button(text(t(english, "1 file →", "File →")).size(11.5))
                    .padding([5, 9])
                    .style(theme::btn_secondary)
                    .on_press(Message::ConverterFile),
                button(text(t(english, "Nhiều file →", "Batch →")).size(11.5))
                    .padding([5, 9])
                    .style(theme::btn_secondary)
                    .on_press(Message::ConverterBatchFiles),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        );
    }

    let header = container(header_row)
        .width(Length::Fill)
        .padding([10, 16])
        .style(theme::surface_bar_style);

    let body: Element<'a, Message> = if is_enc {
        encoding_tab(state, opts, os, english)
    } else {
        money_and_symbols_tab(state, english)
    };

    // Anchored Footer
    let status_text = if state.status.is_empty() {
        t(english, "Sẵn sàng", "Ready").to_string()
    } else {
        state.status.clone()
    };

    let mut footer_buttons = row![
        button(text(t(english, "Đóng", "Close")).size(12.5))
            .padding([6, 13])
            .style(theme::btn_secondary)
            .on_press(Message::CloseConverter),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    if is_enc {
        footer_buttons = footer_buttons.push(
            button(
                text(t(english, "Chuyển mã", "Convert"))
                    .size(12.5)
                    .font(FONT_BOLD),
            )
            .padding([6, 16])
            .style(theme::btn_primary)
            .on_press(Message::ConverterConvert),
        );
    }

    let footer = container(
        row![
            text(status_text).size(12).color(pal.text_muted),
            space::horizontal(),
            footer_buttons,
        ]
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([10, 16])
    .style(theme::surface_bar_style);

    let root = column![
        header,
        rule::horizontal(1).style(theme::border_divider),
        body,
        rule::horizontal(1).style(theme::border_divider),
        footer,
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    container(root)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(theme::canvas_style)
        .into()
}

fn encoding_tab<'a>(
    state: &'a ConverterState,
    opts: &'a Options,
    os: TargetOs,
    english: bool,
) -> Element<'a, Message> {
    let pal = theme::p();

    let mut source_items = Vec::with_capacity(Charset::ALL.len() + 1);
    source_items.push(SourceItem {
        choice: SourceCharsetChoice::Auto,
        english,
    });
    for &c in &Charset::ALL {
        source_items.push(SourceItem {
            choice: SourceCharsetChoice::Explicit(c),
            english,
        });
    }
    let selected_source = SourceItem {
        choice: state.source,
        english,
    };

    let src_label_row = if state.source == SourceCharsetChoice::Auto
        && let Some(det) = state.detected_source
    {
        row![
            text(t(english, "Bảng mã nguồn", "Source encoding"))
                .size(11.5)
                .color(pal.text_muted),
            space::horizontal(),
            text(format!(
                "{}: {}",
                t(english, "Nhận diện", "Detected"),
                det.display_name()
            ))
            .size(10.5)
            .font(FONT_BOLD)
            .color(pal.accent_blue),
        ]
        .align_y(Alignment::Center)
    } else {
        row![
            text(t(english, "Bảng mã nguồn", "Source encoding"))
                .size(11.5)
                .color(pal.text_muted),
        ]
    };

    let src_col = column![
        src_label_row,
        pick_list(source_items, Some(selected_source), |item| {
            Message::ConverterSourceChanged(item.choice)
        })
        .width(Length::Fill)
        .padding([6, 10])
        .text_size(12.5)
        .style(theme::flat_pick_list)
        .menu_style(theme::flat_menu),
    ]
    .spacing(4)
    .width(Length::Fill);

    let swap_btn = button(
        container(text("⇄").size(14))
            .width(Length::Fixed(30.0))
            .height(Length::Fixed(30.0))
            .center_x(Length::Fixed(30.0))
            .center_y(Length::Fixed(30.0)),
    )
    .padding(0)
    .style(theme::btn_icon)
    .on_press(Message::ConverterSwapEncodings);

    let dst_col = column![
        text(t(english, "Bảng mã đích", "Target encoding"))
            .size(11.5)
            .color(pal.text_muted),
        pick_list(
            Charset::ALL.as_slice(),
            Some(state.target),
            Message::ConverterTargetChanged,
        )
        .width(Length::Fill)
        .padding([6, 10])
        .text_size(12.5)
        .style(theme::flat_pick_list)
        .menu_style(theme::flat_menu),
    ]
    .spacing(4)
    .width(Length::Fill);

    let case_items: Vec<CaseItem> = CaseTransform::ALL
        .iter()
        .map(|&mode| CaseItem { mode, english })
        .collect();
    let selected_case = CaseItem {
        mode: state.case_transform,
        english,
    };

    let mut remap_font_chk = checkbox(state.remap_legacy_fonts)
        .label(t(english, "Đổi font cũ → Unicode", "Remap legacy fonts"))
        .size(15)
        .text_size(11.5)
        .style(theme::flat_checkbox);
    if state.preserve_formatting {
        remap_font_chk = remap_font_chk.on_toggle(Message::ConverterRemapLegacyFontsChanged);
    }

    let toolkit_options_row = column![
        row![
            checkbox(state.strip_diacritics)
                .label(t(english, "Loại bỏ dấu", "Remove accents"))
                .size(15)
                .text_size(11.5)
                .style(theme::flat_checkbox)
                .on_toggle(Message::ConverterStripDiacriticsChanged),
            space::horizontal(),
            pick_list(case_items, Some(selected_case), |item| {
                Message::ConverterCaseTransformChanged(item.mode)
            })
            .width(Length::Fixed(164.0))
            .padding([4, 9])
            .text_size(11.5)
            .style(theme::flat_pick_list)
            .menu_style(theme::flat_menu),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
        row![
            checkbox(state.preserve_formatting)
                .label(t(english, "Giữ định dạng (Word/Excel)", "Keep RTF/HTML"))
                .size(15)
                .text_size(11.5)
                .style(theme::flat_checkbox)
                .on_toggle(Message::ConverterPreserveFormattingChanged),
            remap_font_chk,
        ]
        .spacing(14)
        .align_y(Alignment::Center),
    ]
    .spacing(6);

    let open_hk_label = opts.convert_hotkey.display_for(os);
    let quick_hk_label = opts.quick_convert_hotkey.display_for(os);

    let hotkeys_row = row![
        row![
            checkbox(opts.convert_hotkey_enabled)
                .label(t(english, "Mở từ Clipboard", "Open clipboard"))
                .size(15)
                .text_size(11.5)
                .style(theme::flat_checkbox)
                .on_toggle(Message::ToggleConvertHotkey),
            container(text(open_hk_label).size(11).color(pal.text_primary))
                .padding([2, 6])
                .style(theme::kbd_pill_style),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
        space::horizontal(),
        row![
            checkbox(opts.quick_convert_hotkey_enabled)
                .label(t(english, "Chuyển nhanh", "Quick convert"))
                .size(15)
                .text_size(11.5)
                .style(theme::flat_checkbox)
                .on_toggle(Message::ToggleQuickConvertHotkey),
            container(text(quick_hk_label).size(11).color(pal.text_primary))
                .padding([2, 6])
                .style(theme::kbd_pill_style),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    let rich_badge_text = if state
        .loaded_rich
        .as_ref()
        .is_some_and(RichClipboardData::has_rich_format)
    {
        t(
            english,
            "Đã phát hiện định dạng RTF/HTML (Word/Excel) — giữ nguyên bảng & tự đổi tên font cũ khi chuyển sang Unicode.",
            "Rich RTF/HTML (Word/Excel) detected — preserves tables/styling and remaps legacy font names to Unicode.",
        )
    } else {
        t(
            english,
            "Hỗ trợ văn bản thuần & định dạng Word/Excel (RTF/HTML). TCVN3 không giữ được chữ hoa có dấu thanh.",
            "Supports plain text and Word/Excel formatting (RTF/HTML). TCVN3 loses uppercase tone marks' case.",
        )
    };
    let note = text(rich_badge_text).size(11).color(pal.text_muted);

    let encodings_card = container(
        column![
            row![src_col, swap_btn, dst_col]
                .spacing(10)
                .align_y(Alignment::End),
            rule::horizontal(1).style(theme::flat_divider),
            toolkit_options_row,
            rule::horizontal(1).style(theme::flat_divider),
            hotkeys_row,
            note,
        ]
        .spacing(8),
    )
    .width(Length::Fill)
    .padding([10, 12])
    .style(theme::card_style);

    let input_header = row![
        text(t(english, "Văn bản nguồn", "Source text"))
            .size(11.5)
            .font(FONT_BOLD)
            .color(pal.text_muted),
        space::horizontal(),
        button(text(t(english, "Đọc Clipboard", "Read clipboard")).size(11.5))
            .padding([4, 10])
            .style(theme::btn_secondary)
            .on_press(Message::ConverterReadClipboard),
    ]
    .align_y(Alignment::Center);

    let input_box = text_editor(&state.input)
        .height(Length::Fill)
        .padding(8)
        .style(theme::flat_editor)
        .on_action(Message::ConverterInputAction);

    let input_card = container(column![input_header, input_box].spacing(6))
        .width(Length::Fill)
        .height(Length::Fill)
        .padding([9, 12])
        .style(theme::card_style);

    let output_header = row![
        text(t(english, "Kết quả", "Result"))
            .size(11.5)
            .font(FONT_BOLD)
            .color(pal.text_muted),
        space::horizontal(),
        button(text(t(english, "Chép kết quả", "Copy result")).size(11.5))
            .padding([4, 10])
            .style(theme::btn_secondary)
            .on_press(Message::ConverterRequestCopy),
    ]
    .align_y(Alignment::Center);

    let output_box = text_editor(&state.output)
        .height(Length::Fill)
        .padding(8)
        .style(theme::flat_editor_readonly)
        .on_action(Message::ConverterOutputAction);

    let output_card = container(column![output_header, output_box].spacing(6))
        .width(Length::Fill)
        .height(Length::Fill)
        .padding([9, 12])
        .style(theme::card_style);

    column![encodings_card, input_card, output_card]
        .spacing(9)
        .padding([11, 16])
        .height(Length::Fill)
        .into()
}

fn money_and_symbols_tab<'a>(state: &'a ConverterState, english: bool) -> Element<'a, Message> {
    let pal = theme::p();

    // Card 1: Vietnamese Accounting Amount-to-Words (P2.5)
    let money_res = state.money_output();
    let (res_text, res_color) = match &money_res {
        Ok(words) => (words.clone(), pal.text_primary),
        Err(_) => (
            t(
                english,
                "Nhập số tiền hợp lệ (VD: 1.250.000 hoặc 25000000)",
                "Enter a valid amount (e.g. 1.250.000 or 25000000)",
            )
            .to_string(),
            pal.text_muted,
        ),
    };

    let mut copy_money_btn = button(text(t(english, "Chép kết quả", "Copy words")).size(11.5))
        .padding([4, 10])
        .style(theme::btn_primary);
    if let Ok(words) = money_res {
        copy_money_btn = copy_money_btn.on_press(Message::CopyQuickText(words));
    }

    let money_header = row![
        text(t(
            english,
            "ĐỔI SỐ TIỀN THÀNH CHỮ (KẾ TOÁN)",
            "VIETNAMESE AMOUNT TO WORDS (ACCOUNTING)"
        ))
        .size(10.5)
        .font(FONT_BOLD)
        .color(pal.text_muted),
        space::horizontal(),
        row![
            button(text(t(english, "Đọc Clipboard", "From clipboard")).size(11.5))
                .padding([4, 10])
                .style(theme::btn_secondary)
                .on_press(Message::MoneyReadClipboard),
            copy_money_btn,
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    ]
    .align_y(Alignment::Center);

    let money_editor = text_editor(&state.money_input)
        .height(Length::Fixed(42.0))
        .padding(8)
        .style(theme::flat_editor)
        .on_action(Message::MoneyInputAction);

    let money_opts_row = row![
        checkbox(state.money_opts.currency_suffix)
            .label(t(english, "Thêm “đồng”", "Append “đồng”"))
            .size(15)
            .text_size(11.5)
            .style(theme::flat_checkbox)
            .on_toggle(Message::MoneyToggleCurrency),
        checkbox(state.money_opts.chan_suffix)
            .label(t(english, "Thêm “chẵn”", "Append “chẵn”"))
            .size(15)
            .text_size(11.5)
            .style(theme::flat_checkbox)
            .on_toggle(Message::MoneyToggleChan),
        checkbox(state.money_opts.use_le)
            .label(t(
                english,
                "Dùng “lẻ” thay “linh”",
                "Use “lẻ” instead of “linh”"
            ))
            .size(15)
            .text_size(11.5)
            .style(theme::flat_checkbox)
            .on_toggle(Message::MoneyToggleUseLe),
    ]
    .spacing(14)
    .align_y(Alignment::Center);

    let result_box = container(text(res_text).size(13.5).font(FONT_BOLD).color(res_color))
        .width(Length::Fill)
        .padding([10, 12])
        .style(theme::subrow_style);

    let money_card =
        container(column![money_header, money_editor, money_opts_row, result_box].spacing(8))
            .width(Length::Fill)
            .padding([11, 13])
            .style(theme::card_style);

    // Card 2: Quick Office & Accounting Symbols (P2.5)
    let sym_header = row![
        text(t(
            english,
            "KÝ HIỆU VĂN PHÒNG & KỸ THUẬT (BẤM ĐỂ CHÉP NHANH)",
            "OFFICE & TECHNICAL SYMBOLS (CLICK TO COPY)"
        ))
        .size(10.5)
        .font(FONT_BOLD)
        .color(pal.text_muted),
    ];

    let mut sym_rows = column![].spacing(6);
    for chunk in QUICK_SYMBOLS.chunks(4) {
        let mut r = row![].spacing(6);
        for sym in chunk {
            let label = if english { sym.label_en } else { sym.label_vi };
            let btn = button(
                column![
                    text(sym.symbol)
                        .size(16)
                        .font(FONT_BOLD)
                        .color(pal.text_primary),
                    text(label).size(10).color(pal.text_muted),
                ]
                .spacing(2)
                .align_x(Alignment::Center)
                .width(Length::Fill),
            )
            .width(Length::Fill)
            .padding([7, 6])
            .style(theme::btn_secondary)
            .on_press(Message::CopyQuickText(sym.symbol.to_string()));
            r = r.push(btn);
        }
        sym_rows = sym_rows.push(r);
    }

    let sym_card = container(column![sym_header, sym_rows].spacing(9))
        .width(Length::Fill)
        .height(Length::Fill)
        .padding([11, 13])
        .style(theme::card_style);

    column![money_card, sym_card]
        .spacing(10)
        .padding([12, 16])
        .height(Length::Fill)
        .into()
}

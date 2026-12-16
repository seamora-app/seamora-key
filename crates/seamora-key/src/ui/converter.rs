use iced::widget::{button, column, container, pick_list, row, rule, space, text, text_editor};
use iced::{Alignment, Element, Length};
use seamora_core::converter::Charset;
use seamora_core::i18n::t;

use crate::app::Message;
use crate::ui::theme::{self, FONT_BOLD, TEXT_MUTED, TEXT_PRIMARY};

pub struct ConverterState {
    pub source: Charset,
    pub target: Charset,
    pub input: text_editor::Content,
    pub output: text_editor::Content,
    pub status: String,
}

impl Default for ConverterState {
    fn default() -> Self {
        Self {
            source: Charset::Tcvn3,
            target: Charset::UnicodeNfc,
            input: text_editor::Content::new(),
            output: text_editor::Content::new(),
            status: String::new(),
        }
    }
}

pub fn view<'a>(state: &'a ConverterState, english: bool) -> Element<'a, Message> {
    // Header bar
    let header = container(
        row![
            text(t(english, "Chuyển mã văn bản", "Encoding converter"))
                .size(15)
                .font(FONT_BOLD)
                .color(TEXT_PRIMARY),
            space::horizontal(),
            button(text(t(english, "Chuyển file →", "Convert file →")).size(12))
                .padding([5, 11])
                .style(theme::btn_secondary)
                .on_press(Message::ConverterFile),
        ]
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([10, 16])
    .style(theme::surface_bar_style);

    // Card 1: Source <-> Target encoding selector pair
    let src_col = column![
        text(t(english, "Bảng mã nguồn", "Source encoding"))
            .size(11.5)
            .color(TEXT_MUTED),
        pick_list(
            Charset::ALL.as_slice(),
            Some(state.source),
            Message::ConverterSourceChanged,
        )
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
            .color(TEXT_MUTED),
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

    let note = text(t(
        english,
        "Chỉ văn bản thuần. TCVN3 không giữ được chữ hoa có dấu thanh. CP1258/VISCII dùng dạng byte Latin-1.",
        "Plain text only. TCVN3 loses uppercase tone marks' case. CP1258/VISCII use a Latin-1 byte view.",
    ))
    .size(11)
    .color(TEXT_MUTED);

    let encodings_card = container(
        column![
            row![src_col, swap_btn, dst_col]
                .spacing(10)
                .align_y(Alignment::End),
            note,
        ]
        .spacing(8),
    )
    .width(Length::Fill)
    .padding([10, 12])
    .style(theme::card_style);

    // Card 2: Source text input
    let input_header = row![
        text(t(english, "Văn bản nguồn", "Source text"))
            .size(11.5)
            .font(FONT_BOLD)
            .color(TEXT_MUTED),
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

    // Card 3: Converted output (read-only)
    let output_header = row![
        text(t(english, "Kết quả", "Result"))
            .size(11.5)
            .font(FONT_BOLD)
            .color(TEXT_MUTED),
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

    let body = column![encodings_card, input_card, output_card]
        .spacing(9)
        .padding([11, 16])
        .height(Length::Fill);

    // Anchored Footer
    let status_text = if state.status.is_empty() {
        t(english, "Sẵn sàng", "Ready").to_string()
    } else {
        state.status.clone()
    };

    let footer = container(
        row![
            text(status_text).size(12).color(TEXT_MUTED),
            space::horizontal(),
            row![
                button(text(t(english, "Đóng", "Close")).size(12.5))
                    .padding([6, 13])
                    .style(theme::btn_secondary)
                    .on_press(Message::CloseConverter),
                button(
                    text(t(english, "Chuyển mã", "Convert"))
                        .size(12.5)
                        .font(FONT_BOLD)
                )
                .padding([6, 16])
                .style(theme::btn_primary)
                .on_press(Message::ConverterConvert),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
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

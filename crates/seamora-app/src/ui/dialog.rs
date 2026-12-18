use iced::widget::{button, column, container, row, rule, space, text};
use iced::{Alignment, Element, Length, Padding};
use seamora_core::i18n::t;

use crate::app::Message;
use crate::ui::theme::{self, FONT_BOLD};

#[derive(Debug, Clone)]
pub enum DialogKind {
    Notice,
    Confirm(ConfirmAction),
    Choice {
        primary_label: String,
        primary: ConfirmAction,
        secondary_label: String,
        secondary: ConfirmAction,
    },
}

#[derive(Debug, Clone)]
pub enum ConfirmAction {
    AcceptHotkeyConflict(seamora_core::hotkey::HotkeySpec),
    OverwriteClipboard(seamora_platform::clipboard::RichClipboardData),
    ImportShortcutsMerge(seamora_core::model::ShortcutMap),
    ImportShortcutsReplace(seamora_core::model::ShortcutMap),
}

#[derive(Debug, Clone)]
pub struct DialogState {
    pub english: bool,
    pub intro: Option<String>,
    pub bullets: Vec<String>,
    pub outro: Option<String>,
    pub question: Option<String>,
    pub kind: DialogKind,
}

pub fn view(state: &DialogState) -> Element<'_, Message> {
    let en = state.english;
    let pal = theme::p();
    let mut body = column![].spacing(8);

    if let Some(intro) = &state.intro
        && !intro.is_empty()
    {
        body = body.push(text(intro.clone()).size(13.5).color(pal.text_primary));
    }

    if !state.bullets.is_empty() {
        let mut list = column![].spacing(4);
        for item in &state.bullets {
            let bullet_row = row![
                container(text("\u{2022}").size(13).color(pal.text_muted))
                    .width(Length::Fixed(14.0)),
                text(item.clone())
                    .size(12.5)
                    .color(pal.text_primary)
                    .width(Length::Fill),
            ]
            .spacing(4)
            .align_y(Alignment::Start);
            list = list.push(bullet_row);
        }
        body = body.push(container(list).padding(Padding {
            top: 2.0,
            right: 0.0,
            bottom: 2.0,
            left: 8.0,
        }));
    }

    if let Some(outro) = &state.outro
        && !outro.is_empty()
    {
        body = body.push(text(outro.clone()).size(12.5).color(pal.text_muted));
    }

    if let Some(question) = &state.question
        && !question.is_empty()
    {
        let q = if state.intro.is_some() {
            text(question.clone())
                .size(13.5)
                .font(FONT_BOLD)
                .color(pal.text_primary)
        } else {
            text(question.clone()).size(13.5).color(pal.text_primary)
        };
        body = body.push(container(q).padding(Padding {
            top: 4.0,
            right: 0.0,
            bottom: 0.0,
            left: 0.0,
        }));
    }

    let message_card = container(body)
        .width(Length::Fill)
        .padding([14, 16])
        .style(theme::card_style);

    let content_area = container(message_card)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding([14, 16]);

    let buttons: Element<'_, Message> = match &state.kind {
        DialogKind::Confirm(_) => row![
            button(text(t(en, "Chọn", "Yes")).size(12.5))
                .padding([6, 16])
                .style(theme::btn_secondary)
                .on_press(Message::DialogConfirm),
            button(text(t(en, "Hủy", "No")).size(12.5).font(FONT_BOLD))
                .padding([6, 16])
                .style(theme::btn_primary)
                .on_press(Message::DialogDismiss),
        ]
        .spacing(8)
        .into(),
        DialogKind::Choice {
            primary_label,
            secondary_label,
            ..
        } => row![
            button(text(primary_label.clone()).size(12.5).font(FONT_BOLD))
                .padding([6, 14])
                .style(theme::btn_primary)
                .on_press(Message::DialogConfirm),
            button(text(secondary_label.clone()).size(12.5))
                .padding([6, 14])
                .style(theme::btn_secondary)
                .on_press(Message::DialogSecondaryConfirm),
            button(text(t(en, "Hủy", "Cancel")).size(12.5))
                .padding([6, 13])
                .style(theme::btn_ghost)
                .on_press(Message::DialogDismiss),
        ]
        .spacing(8)
        .into(),
        DialogKind::Notice => button(text(t(en, "Đóng", "Close")).size(12.5).font(FONT_BOLD))
            .padding([6, 18])
            .style(theme::btn_primary)
            .on_press(Message::DialogDismiss)
            .into(),
    };

    let footer = container(row![space::horizontal(), buttons].align_y(Alignment::Center))
        .width(Length::Fill)
        .padding([10, 16])
        .style(theme::surface_bar_style);

    let root = column![
        content_area,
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

use iced::widget::{button, checkbox, column, container, row, rule, space, text, text_editor};
use iced::{Alignment, Element, Length};
use seamora_core::i18n::t;

use crate::app::Message;
use crate::ui::theme::{self, FONT_BOLD, FONT_REGULAR};

pub struct ShortcutsEditorState {
    pub content: text_editor::Content,
    pub saved_text: String,
    pub dirty: bool,
}

impl ShortcutsEditorState {
    pub fn new(initial: String) -> Self {
        let content = text_editor::Content::with_text(&initial);
        Self {
            content,
            saved_text: initial,
            dirty: false,
        }
    }

    pub fn perform(&mut self, action: text_editor::Action) {
        self.content.perform(action);
        self.recompute_dirty();
    }

    pub fn set_draft_text(&mut self, next: String) {
        self.content = text_editor::Content::with_text(&next);
        self.recompute_dirty();
    }

    pub fn mark_saved(&mut self) {
        self.saved_text = self.content.text();
        self.dirty = false;
    }

    pub fn reload(&mut self, text: String) {
        self.content = text_editor::Content::with_text(&text);
        self.saved_text = text;
        self.dirty = false;
    }

    fn recompute_dirty(&mut self) {
        let current = self.content.text();
        self.dirty = current.trim_end_matches('\n') != self.saved_text.trim_end_matches('\n');
    }

    fn item_count(&self) -> usize {
        self.content
            .text()
            .lines()
            .filter(|line| {
                let s = line.trim();
                !s.is_empty() && !s.starts_with('#') && !s.starts_with(';') && s.contains('=')
            })
            .count()
    }
}

pub fn view<'a>(
    state: &'a ShortcutsEditorState,
    shortcuts_in_english: bool,
    multiline_shift_enter: bool,
    english: bool,
) -> Element<'a, Message> {
    let pal = theme::p();
    let count = state.item_count();
    let count_pill = container(
        text(format!("{count} {}", t(english, "mục", "items")))
            .size(11)
            .color(pal.text_muted),
    )
    .padding([2, 8])
    .style(theme::version_pill_style);

    let header = container(
        row![
            row![
                text(t(english, "Gõ tắt văn bản", "Text shortcuts"))
                    .size(15)
                    .font(FONT_BOLD)
                    .color(pal.text_primary),
                count_pill,
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            space::horizontal(),
            row![
                button(text(t(english, "+ Ký hiệu", "+ Symbols")).size(11.5))
                    .padding([4, 9])
                    .style(theme::btn_secondary)
                    .on_press(Message::ShortcutsAppendQuickSymbols),
                button(text(t(english, "Nhập…", "Import…")).size(11.5))
                    .padding([4, 9])
                    .style(theme::btn_secondary)
                    .on_press(Message::ShortcutsImport),
                button(text(t(english, "Xuất…", "Export…")).size(11.5))
                    .padding([4, 9])
                    .style(theme::btn_secondary)
                    .on_press(Message::ShortcutsExport),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        ]
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([10, 16])
    .style(theme::surface_bar_style);

    let en_macro_row = row![
        checkbox(shortcuts_in_english)
            .label(t(
                english,
                "Dùng cả ở chế độ Tiếng Anh (EN Macro)",
                "Enable in English mode (EN Macro)",
            ))
            .size(15)
            .text_size(11.5)
            .style(theme::flat_checkbox)
            .on_toggle(Message::SetShortcutsInEnglish),
        space::horizontal(),
        checkbox(multiline_shift_enter)
            .label(t(
                english,
                "Xuống dòng (\\n) bằng Shift+Enter",
                "Use Shift+Enter for \\n (Chat)",
            ))
            .size(15)
            .text_size(11.5)
            .style(theme::flat_checkbox)
            .on_toggle(Message::SetMultilineShiftEnter),
    ]
    .spacing(12)
    .align_y(Alignment::Center);

    let guide = text(if english {
        "Format: key=value (use \\n for multi-line; dynamic tokens: {date_vi}, {date_iso}, {dd}/{MM}/{yyyy}, {HH}:{mm}). Import supports UniKey/EVKey/OpenKey."
    } else {
        "Định dạng: khóa=giá trị (dùng \\n để xuống dòng; biến động: {date_vi}, {date_iso}, {dd}/{MM}/{yyyy}, {HH}:{mm}). Hỗ trợ nhập file từ UniKey/EVKey/OpenKey."
    })
    .size(11)
    .color(pal.text_muted);

    let editor = text_editor(&state.content)
        .height(Length::Fill)
        .padding(10)
        .style(theme::flat_editor)
        .on_action(Message::ShortcutsEditorAction);

    let editor_card = container(
        column![
            en_macro_row,
            rule::horizontal(1).style(theme::flat_divider),
            guide,
            editor
        ]
        .spacing(8),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .padding(12)
    .style(theme::card_style);

    let body = container(editor_card)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding([12, 16]);

    let (dot_color, status_color, status_text) = if state.dirty {
        (
            pal.warn_text,
            pal.warn_text,
            t(english, "Có thay đổi chưa lưu", "Unsaved changes"),
        )
    } else {
        (pal.ok_text, pal.text_muted, t(english, "Đã lưu", "Saved"))
    };

    let status = row![
        theme::color_dot(dot_color, 7.0),
        text(status_text).size(12).color(status_color),
    ]
    .spacing(7)
    .align_y(Alignment::Center);

    let mut restore_btn = button(text(t(english, "Phục hồi", "Restore")).size(12.5))
        .padding([6, 13])
        .style(theme::btn_secondary);
    let mut save_btn = button(
        text(t(english, "Lưu lại", "Save"))
            .size(12.5)
            .font(if state.dirty { FONT_BOLD } else { FONT_REGULAR }),
    )
    .padding([6, 16])
    .style(theme::btn_primary);

    if state.dirty {
        restore_btn = restore_btn.on_press(Message::ShortcutsRestore);
        save_btn = save_btn.on_press(Message::ShortcutsSave);
    }

    let footer = container(
        row![
            status,
            space::horizontal(),
            row![restore_btn, save_btn]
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

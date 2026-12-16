use iced::widget::{button, column, container, row, rule, space, text, text_editor};
use iced::{Alignment, Element, Length};
use seamora_core::hotkey::TargetOs;
use seamora_core::i18n::t;

use crate::app::Message;
use crate::ui::theme::{self, FONT_BOLD, OK_TEXT, TEXT_MUTED, TEXT_PRIMARY, WARN_TEXT};

pub struct ExcludedAppsEditorState {
    pub content: text_editor::Content,
    pub saved_text: String,
    pub dirty: bool,
}

impl ExcludedAppsEditorState {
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

    pub fn append_app_id(&mut self, app_id: &str) {
        let trimmed = app_id.trim();
        if trimmed.is_empty() {
            return;
        }
        let current = self.content.text();
        let already = current
            .lines()
            .any(|l| l.trim().eq_ignore_ascii_case(trimmed));
        if already {
            return;
        }
        let next = if current.trim().is_empty() {
            trimmed.to_string()
        } else {
            format!("{}\n{trimmed}", current.trim_end_matches('\n'))
        };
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
                !s.is_empty() && !s.starts_with('#') && !s.starts_with(';')
            })
            .count()
    }
}

pub fn view<'a>(
    state: &'a ExcludedAppsEditorState,
    last_app_id: Option<&'a str>,
    english: bool,
) -> Element<'a, Message> {
    let count = state.item_count();
    let count_pill = container(
        text(format!("{count} {}", t(english, "ứng dụng", "apps")))
            .size(11)
            .color(TEXT_MUTED),
    )
    .padding([2, 8])
    .style(theme::version_pill_style);

    let header = container(
        row![
            text(t(english, "Ứng dụng loại trừ", "Excluded applications"))
                .size(15)
                .font(FONT_BOLD)
                .color(TEXT_PRIMARY),
            space::horizontal(),
            count_pill,
        ]
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([11, 16])
    .style(theme::surface_bar_style);

    let example = match TargetOs::current() {
        TargetOs::MacOs => "com.apple.Terminal, com.googlecode.iterm2, com.jetbrains.*",
        TargetOs::Windows => "WindowsTerminal.exe, Code.exe, powershell.exe",
    };
    let guide = text(if english {
        format!("One app identifier per line (trailing * allowed). Example: {example}")
    } else {
        format!("Mỗi dòng một định danh ứng dụng (hỗ trợ * ở cuối). Ví dụ: {example}")
    })
    .size(11.5)
    .color(TEXT_MUTED);

    let mut card_col = column![guide].spacing(8);
    if let Some(app_id) = last_app_id {
        let add_row = row![
            text(format!(
                "{}: {app_id}",
                t(english, "Ứng dụng gần nhất", "Recent app")
            ))
            .size(11.5)
            .color(TEXT_PRIMARY),
            space::horizontal(),
            button(text(t(english, "+ Thêm vào danh sách", "+ Add to list")).size(11.5))
                .padding([3, 9])
                .style(theme::btn_secondary)
                .on_press(Message::ExcludedAppsAddRecent),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        card_col = card_col.push(add_row);
    }

    let editor = text_editor(&state.content)
        .height(Length::Fill)
        .padding(10)
        .style(theme::flat_editor)
        .on_action(Message::ExcludedAppsEditorAction);
    card_col = card_col.push(editor);

    let editor_card = container(card_col)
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
            WARN_TEXT,
            WARN_TEXT,
            t(english, "Có thay đổi chưa lưu", "Unsaved changes"),
        )
    } else {
        (OK_TEXT, TEXT_MUTED, t(english, "Đã lưu", "Saved"))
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
    let mut save_btn = button(text(t(english, "Lưu lại", "Save")).size(12.5).font(
        if state.dirty {
            FONT_BOLD
        } else {
            theme::FONT_REGULAR
        },
    ))
    .padding([6, 16])
    .style(theme::btn_primary);

    if state.dirty {
        restore_btn = restore_btn.on_press(Message::ExcludedAppsRestore);
        save_btn = save_btn.on_press(Message::ExcludedAppsSave);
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

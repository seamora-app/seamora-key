use iced::widget::{button, column, container, row, rule, scrollable, space, text};
use iced::{Alignment, Element, Length};
use seamora_core::i18n::{
    APP_COPYRIGHT, APP_EMAIL, APP_LICENSE, APP_LICENSE_URL, APP_SOURCE_URL, APP_VERSION,
    APP_WEBSITE, t,
};

use crate::app::Message;
use crate::ui::theme::{self, FONT_BOLD};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AboutInfo {
    pub has_extension: bool,
    pub edition: Option<&'static str>,
    pub privacy_note: Option<String>,
}

const MAILTO_EMAIL: &str = "mailto:connect@seamora.app";

const OPEN_SOURCE_LIBS: [(&str, &str); 7] = [
    ("iced (0.14)", "MIT"),
    ("tray-icon & muda", "MIT / Apache-2.0"),
    ("global-hotkey", "MIT / Apache-2.0"),
    ("unicode-normalization", "MIT / Apache-2.0 / Unicode-3.0"),
    ("arboard, rfd, png, futures", "MIT / Apache-2.0"),
    ("objc2 suite & libc", "MIT / Zlib / Apache-2.0"),
    ("windows-sys & winresource", "MIT / Apache-2.0"),
];

pub fn edition_label(extension_edition: Option<&'static str>) -> &'static str {
    extension_edition
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("Lite")
}

pub fn resolved_privacy_note(override_note: Option<String>, english: bool) -> String {
    override_note.unwrap_or_else(|| {
        t(
            english,
            "100% xử lý cục bộ (offline): không gửi dữ liệu qua mạng và không thu thập nội dung gõ phím.",
            "100% local and offline: no network requests and no keystroke collection.",
        )
        .to_string()
    })
}

fn identity_description(has_extension: bool, english: bool) -> &'static str {
    if has_extension {
        t(
            english,
            "Bộ gõ tiếng Việt của Seamora, gõ tiếng Việt và tiếng Anh liền mạch.",
            "Vietnamese keyboard by Seamora for seamless Vietnamese and English typing.",
        )
    } else {
        t(
            english,
            "Bộ gõ tiếng Việt mã nguồn mở của Seamora, gõ tiếng Việt và tiếng Anh liền mạch.",
            "Open-source Vietnamese keyboard by Seamora for seamless Vietnamese and English typing.",
        )
    }
}

pub fn view<'a>(english: bool, info: AboutInfo) -> Element<'a, Message> {
    let pal = theme::p();

    // --- Left Column: Identity Card + Information Card + Privacy Card ---
    let edition_pill = container(
        text(edition_label(info.edition))
            .size(11)
            .font(FONT_BOLD)
            .color(pal.accent_blue),
    )
    .padding([2, 8])
    .style(theme::version_pill_style);

    let version_pill = container(
        text(format!("v{APP_VERSION}"))
            .size(11)
            .color(pal.text_muted),
    )
    .padding([2, 8])
    .style(theme::version_pill_style);

    let mut title_row = row![
        text(seamora_core::i18n::app_name(english))
            .size(17)
            .font(FONT_BOLD)
            .color(pal.text_primary),
        edition_pill,
        version_pill,
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    if seamora_platform::paths::is_portable_mode() {
        title_row = title_row.push(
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

    let identity_top = container(
        row![
            theme::app_mark(40.0),
            column![
                title_row,
                text(identity_description(info.has_extension, english))
                    .size(11.5)
                    .color(pal.text_muted),
            ]
            .spacing(4)
            .width(Length::Fill),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    )
    .padding([12, 13]);

    let update_row = container(
        button(text(t(english, "Kiểm tra bản mới…", "Check for updates…")).size(12))
            .padding([5, 11])
            .style(theme::btn_secondary)
            .on_press(Message::CheckUpdatesManual),
    )
    .padding([8, 13]);

    let identity_card = container(column![
        identity_top,
        rule::horizontal(1).style(theme::flat_divider),
        update_row,
    ])
    .width(Length::Fill)
    .style(theme::card_style);

    let mut info_col = column![
        section_header(t(english, "THÔNG TIN", "INFORMATION")),
        rule::horizontal(1).style(theme::flat_divider),
        meta_row(t(english, "Bản quyền", "Copyright"), APP_COPYRIGHT),
    ];

    if !info.has_extension {
        info_col = info_col
            .push(rule::horizontal(1).style(theme::flat_divider))
            .push(link_row(
                t(english, "Giấy phép", "License"),
                APP_LICENSE,
                APP_LICENSE_URL,
            ))
            .push(rule::horizontal(1).style(theme::flat_divider))
            .push(link_row(
                t(english, "Mã nguồn", "Source"),
                "github.com/seamora-app/seamora-key",
                APP_SOURCE_URL,
            ));
    }

    info_col = info_col
        .push(rule::horizontal(1).style(theme::flat_divider))
        .push(link_row(
            t(english, "Trang web", "Website"),
            APP_WEBSITE,
            APP_WEBSITE,
        ))
        .push(rule::horizontal(1).style(theme::flat_divider))
        .push(link_row(
            t(english, "Liên hệ", "Email"),
            APP_EMAIL,
            MAILTO_EMAIL,
        ));

    let info_card = container(info_col)
        .width(Length::Fill)
        .style(theme::card_style);

    let privacy_card = container(column![
        section_header(t(english, "QUYỀN RIÊNG TƯ", "PRIVACY")),
        rule::horizontal(1).style(theme::flat_divider),
        container(
            text(resolved_privacy_note(info.privacy_note, english))
                .size(11.5)
                .color(pal.text_primary),
        )
        .padding([7, 13]),
    ])
    .width(Length::Fill)
    .style(theme::card_style);

    let left_col = column![identity_card, info_card, privacy_card]
        .spacing(10)
        .width(Length::FillPortion(46));

    // --- Right Column: Origin Card + Open-Source Libraries Card ---
    let origin_card = container(column![
        section_header(t(english, "NGUỒN GỐC & NỀN TẢNG", "ORIGIN & PLATFORMS")),
        rule::horizontal(1).style(theme::flat_divider),
        container(
            column![
                text(t(
                    english,
                    "Kế thừa nhân VKey (.NET) của tác giả Vũ Xuân Hạ, được viết lại hoàn toàn bằng Rust để chạy nhanh và nhẹ hơn.",
                    "Evolved from the VKey (.NET) engine by Vu Xuan Ha, rewritten from scratch in Rust for native performance.",
                ))
                .size(11.5)
                .color(pal.text_primary),
                text(t(
                    english,
                    "Toàn bộ dự án được xây dựng bằng coding agent, từ kiến trúc, bộ máy gõ, giao diện đến kiểm thử.",
                    "Built entirely with coding agents, from architecture and typing engine to desktop UI and tests.",
                ))
                .size(11.5)
                .color(pal.text_muted),
            ]
            .spacing(4),
        )
        .padding([7, 13]),
        rule::horizontal(1).style(theme::flat_divider),
        meta_row(
            t(english, "Nền tảng hỗ trợ", "Supported platforms"),
            "Windows · macOS (Apple Silicon & Intel)",
        ),
    ])
    .width(Length::Fill)
    .style(theme::card_style);

    let mut libs_col = column![section_header(t(
        english,
        "THƯ VIỆN MÃ NGUỒN MỞ (RUST)",
        "OPEN-SOURCE LIBRARIES (RUST)",
    ))];

    for (name, license) in OPEN_SOURCE_LIBS {
        libs_col = libs_col
            .push(rule::horizontal(1).style(theme::flat_divider))
            .push(library_row(name, license));
    }

    libs_col = libs_col
        .push(rule::horizontal(1).style(theme::flat_divider))
        .push(
            container(
                text(t(
                    english,
                    "Cùng các thư viện phụ thuộc có giấy phép tương thích (BSD, ISC, BSL-1.0, MPL-2.0) và phông chữ gốc của hệ điều hành.",
                    "Plus compatible transitive libraries (BSD, ISC, BSL-1.0, MPL-2.0) and native system fonts.",
                ))
                .size(10.5)
                .color(pal.text_muted),
            )
            .padding([5, 13]),
        );

    let libs_card = container(libs_col)
        .width(Length::Fill)
        .style(theme::card_style);

    let right_col = column![origin_card, libs_card]
        .spacing(10)
        .width(Length::FillPortion(54));

    let grid = row![left_col, right_col]
        .spacing(12)
        .align_y(Alignment::Start)
        .width(Length::Fill);

    scrollable(container(grid).width(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn section_header<'a>(title: &'static str) -> Element<'a, Message> {
    container(
        text(title)
            .size(10.5)
            .font(FONT_BOLD)
            .color(theme::p().text_muted),
    )
    .padding([5, 13])
    .into()
}

fn meta_row<'a>(label: &'static str, value: &'static str) -> Element<'a, Message> {
    let pal = theme::p();
    container(
        row![
            text(label).size(12).color(pal.text_muted),
            space::horizontal(),
            text(value).size(12).color(pal.text_primary),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .padding([7, 13])
    .into()
}

fn link_row<'a>(
    label: &'static str,
    display: &'static str,
    url: &'static str,
) -> Element<'a, Message> {
    container(
        row![
            text(label).size(12).color(theme::p().text_muted),
            space::horizontal(),
            button(text(display).size(12))
                .padding(0)
                .style(theme::btn_link)
                .on_press(Message::OpenExternalUrl(url)),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .padding([7, 13])
    .into()
}

fn library_row<'a>(name: &'static str, license: &'static str) -> Element<'a, Message> {
    let pal = theme::p();
    let badge = container(text(license).size(10).color(pal.text_muted))
        .padding([1, 6])
        .style(theme::version_pill_style);

    container(
        row![
            text(name)
                .size(11.5)
                .font(FONT_BOLD)
                .color(pal.text_primary)
                .width(Length::Fill),
            badge,
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([4, 13])
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_description_does_not_claim_open_source() {
        for english in [false, true] {
            let with_ext = identity_description(true, english).to_lowercase();
            assert!(!with_ext.contains("open-source"));
            assert!(!with_ext.contains("open source"));
            assert!(!with_ext.contains("mã nguồn mở"));
        }
    }

    #[test]
    fn edition_and_privacy_helpers_preserve_defaults_and_overrides() {
        assert_eq!(edition_label(None), "Lite");
        assert_eq!(edition_label(Some("   ")), "Lite");
        assert_eq!(edition_label(Some("Pro")), "Pro");
        assert!(resolved_privacy_note(None, true).contains("offline"));
        assert_eq!(
            resolved_privacy_note(Some("Custom".to_string()), true),
            "Custom"
        );
    }
}

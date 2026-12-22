use iced::widget::{button, column, container, row, rule, scrollable, space, text};
use iced::{Alignment, Element, Length};
use seamora_core::i18n::{
    APP_COPYRIGHT, APP_EMAIL, APP_LICENSE, APP_LICENSE_URL, APP_SOURCE_URL, APP_VERSION,
    APP_WEBSITE, about_description, t,
};

use crate::app::Message;
use crate::ui::theme::{self, FONT_BOLD, FONT_REGULAR};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AboutTab {
    #[default]
    Overview,
    Introduction,
    OpenSource,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AboutInfo {
    pub has_extension: bool,
    pub edition: Option<&'static str>,
    pub privacy_note: Option<String>,
}

const MAILTO_EMAIL: &str = "mailto:connect@seamora.app";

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

pub fn view(tab: AboutTab, english: bool, info: AboutInfo) -> Element<'static, Message> {
    let pal = theme::p();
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
            .size(18)
            .font(FONT_BOLD)
            .color(pal.text_primary),
        edition_pill,
        version_pill,
    ]
    .spacing(8)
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

    let desc = text(about_description(english))
        .size(12)
        .color(pal.text_muted);

    let is_overview = tab == AboutTab::Overview;
    let is_intro = tab == AboutTab::Introduction;
    let is_oss = tab == AboutTab::OpenSource;

    let overview_btn = button(
        text(t(english, "Thông tin", "Overview"))
            .size(12)
            .font(if is_overview { FONT_BOLD } else { FONT_REGULAR })
            .width(Length::Fill)
            .align_x(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([4, 8])
    .style(theme::btn_segment(is_overview))
    .on_press(Message::SetAboutTab(AboutTab::Overview));

    let intro_btn = button(
        text(t(english, "Giới thiệu", "Introduction"))
            .size(12)
            .font(if is_intro { FONT_BOLD } else { FONT_REGULAR })
            .width(Length::Fill)
            .align_x(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([4, 8])
    .style(theme::btn_segment(is_intro))
    .on_press(Message::SetAboutTab(AboutTab::Introduction));

    let oss_btn = button(
        text(t(english, "Mã nguồn mở", "Open Source"))
            .size(12)
            .font(if is_oss { FONT_BOLD } else { FONT_REGULAR })
            .width(Length::Fill)
            .align_x(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([4, 8])
    .style(theme::btn_segment(is_oss))
    .on_press(Message::SetAboutTab(AboutTab::OpenSource));

    let tab_bar = container(row![overview_btn, intro_btn, oss_btn].spacing(2))
        .width(Length::Fixed(356.0))
        .padding(2)
        .style(theme::pill_track_style);

    let header = container(
        column![theme::app_mark(42.0), title_row, desc, tab_bar]
            .spacing(7)
            .align_x(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([16, 18]);

    let content: Element<'static, Message> = match tab {
        AboutTab::Overview => overview_content(english, info),
        AboutTab::Introduction => introduction_content(english, info.has_extension),
        AboutTab::OpenSource => open_source_content(english),
    };

    let footer = container(
        row![
            button(text(t(english, "Kiểm tra bản mới…", "Check for updates…")).size(12))
                .padding([6, 12])
                .style(theme::btn_secondary)
                .on_press(Message::CheckUpdatesManual),
            space::horizontal(),
            button(text(t(english, "Đóng", "Close")).size(12.5).font(FONT_BOLD))
                .padding([6, 18])
                .style(theme::btn_primary)
                .on_press(Message::CloseAbout),
        ]
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([10, 16])
    .style(theme::surface_bar_style);

    let root = column![
        header,
        content,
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

fn overview_content(english: bool, info: AboutInfo) -> Element<'static, Message> {
    let mut meta_col = column![meta_row(
        t(english, "Bản quyền", "Copyright"),
        APP_COPYRIGHT
    )];

    if !info.has_extension {
        meta_col = meta_col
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

    meta_col = meta_col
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
        ))
        .push(rule::horizontal(1).style(theme::flat_divider))
        .push(meta_row(
            t(english, "Bộ máy gõ", "Typing engine"),
            t(
                english,
                "Kế thừa từ VKey (Vũ Xuân Hạ)",
                "Based on VKey (Vu Xuan Ha)",
            ),
        ))
        .push(rule::horizontal(1).style(theme::flat_divider))
        .push(meta_row(
            t(english, "Nền tảng", "Platform"),
            "Rust · Windows & macOS",
        ));

    let meta_card = container(meta_col)
        .width(Length::Fill)
        .style(theme::card_style);

    let privacy_card = container(column![
        section_header(t(english, "QUYỀN RIÊNG TƯ", "PRIVACY")),
        rule::horizontal(1).style(theme::flat_divider),
        container(
            text(resolved_privacy_note(info.privacy_note, english))
                .size(11.5)
                .color(theme::p().text_primary),
        )
        .padding([8, 13]),
    ])
    .width(Length::Fill)
    .style(theme::card_style);

    let note = text(t(
        english,
        "Sử dụng các thư viện mã nguồn mở tương thích (MIT, Apache-2.0, BSD, ISC, Zlib, BSL-1.0, MPL-2.0, Unicode-3.0) và phông chữ gốc của hệ điều hành.",
        "Built with compatible open-source libraries (MIT, Apache-2.0, BSD, ISC, Zlib, BSL-1.0, MPL-2.0, Unicode-3.0) and native system fonts.",
    ))
    .size(11)
    .color(theme::p().text_muted);

    let list = column![meta_card, privacy_card, note]
        .spacing(8)
        .padding([0, 18]);

    scrollable(container(list).padding(iced::Padding {
        top: 0.0,
        right: 0.0,
        bottom: 12.0,
        left: 0.0,
    }))
    .height(Length::Fill)
    .into()
}

fn introduction_content(english: bool, has_extension: bool) -> Element<'static, Message> {
    let about_text = if has_extension {
        t(
            english,
            "CakCak là bộ gõ tiếng Việt của Seamora, giúp bạn gõ tiếng Việt và tiếng Anh trong cùng một ứng dụng.",
            "CakCak is a Vietnamese keyboard by Seamora. You can type Vietnamese and English in the same app.",
        )
    } else {
        t(
            english,
            "CakCak là bộ gõ tiếng Việt mã nguồn mở của Seamora, giúp bạn gõ tiếng Việt và tiếng Anh trong cùng một ứng dụng.",
            "CakCak is an open-source Vietnamese keyboard by Seamora. You can type Vietnamese and English in the same app.",
        )
    };
    let meaning_card = container(column![
        section_header(t(english, "VỀ ỨNG DỤNG", "ABOUT THE APP")),
        rule::horizontal(1).style(theme::flat_divider),
        intro_paragraphs(vec![about_text]),
    ])
    .width(Length::Fill)
    .style(theme::card_style);

    let origin_card = container(column![
        section_header(t(english, "NGUỒN GỐC & PHÁT TRIỂN", "ORIGIN & DEVELOPMENT")),
        rule::horizontal(1).style(theme::flat_divider),
        intro_paragraphs(vec![
            t(
                english,
                "Ứng dụng được phát triển từ nhân VKey viết bằng .NET do tác giả Vũ Xuân Hạ xây dựng cho Windows, sau đó được viết lại hoàn toàn bằng ngôn ngữ Rust để tối ưu hiệu năng và hoạt động mượt mà trên nhiều hệ điều hành.",
                "Evolved from the VKey (.NET) engine originally built for Windows by Vu Xuan Ha, the application has been rewritten from scratch in Rust for native performance and cross-platform reliability.",
            ),
            t(
                english,
                "Toàn bộ dự án được xây dựng 100% bằng coding agent — từ kiến trúc, bộ máy xử lý tiếng Việt, giao diện cho đến kiểm thử tự động.",
                "The entire project is developed 100% using coding agents — spanning architecture, the Vietnamese typing engine, desktop UI, and automated testing.",
            ),
        ]),
    ])
    .width(Length::Fill)
    .style(theme::card_style);

    let roadmap_card = container(column![
        section_header(t(english, "NỀN TẢNG & ĐỊNH HƯỚNG", "PLATFORMS & ROADMAP")),
        rule::horizontal(1).style(theme::flat_divider),
        intro_paragraphs(vec![t(
            english,
            "• Đa nền tảng: Hiện hỗ trợ Windows và macOS (Apple Silicon & Intel), dự kiến mở rộng sang Linux trong thời gian tới.",
            "• Cross-platform: Currently supports Windows and macOS (Apple Silicon & Intel), with Linux support planned for upcoming releases.",
        )]),
    ])
    .width(Length::Fill)
    .style(theme::card_style);

    let list = column![meaning_card, origin_card, roadmap_card]
        .spacing(8)
        .padding([0, 18]);

    scrollable(container(list).padding(iced::Padding {
        top: 0.0,
        right: 0.0,
        bottom: 12.0,
        left: 0.0,
    }))
    .height(Length::Fill)
    .into()
}

fn intro_paragraphs(paragraphs: Vec<&'static str>) -> Element<'static, Message> {
    let mut col = column![].spacing(6);
    for p in paragraphs {
        col = col.push(text(p).size(12).color(theme::p().text_primary));
    }
    container(col).padding([9, 13]).into()
}

fn open_source_content(english: bool) -> Element<'static, Message> {
    let origin_card = container(column![
        section_header(t(english, "NGUỒN THAM CHIẾU", "ACKNOWLEDGMENTS")),
        rule::horizontal(1).style(theme::flat_divider),
        credit_row(
            "VKey (.NET)",
            t(
                english,
                "Vũ Xuân Hạ — Nguồn tham chiếu lõi gõ & chuyển mã",
                "Vu Xuan Ha — Original typing engine & converter reference",
            ),
            "Ref",
        ),
    ])
    .width(Length::Fill)
    .style(theme::card_style);

    let libs_card = container(column![
        section_header(t(
            english,
            "THƯ VIỆN MÃ NGUỒN MỞ (RUST)",
            "OPEN-SOURCE LIBRARIES (RUST)"
        )),
        rule::horizontal(1).style(theme::flat_divider),
        credit_row(
            "iced (0.14)",
            t(
                english,
                "Giao diện người dùng (tiny-skia)",
                "Desktop GUI framework (tiny-skia)"
            ),
            "MIT",
        ),
        rule::horizontal(1).style(theme::flat_divider),
        credit_row(
            "tray-icon & muda",
            t(
                english,
                "Biểu tượng khay hệ thống & menu",
                "System tray icon & native menus"
            ),
            "MIT / Apache-2.0",
        ),
        rule::horizontal(1).style(theme::flat_divider),
        credit_row(
            "global-hotkey",
            t(
                english,
                "Đăng ký phím tắt toàn hệ thống",
                "Global system hotkey registration"
            ),
            "MIT / Apache-2.0",
        ),
        rule::horizontal(1).style(theme::flat_divider),
        credit_row(
            "unicode-normalization",
            t(
                english,
                "Chuẩn hóa Unicode NFC/NFD",
                "Unicode NFC/NFD normalization"
            ),
            "MIT / Apache-2.0 / Unicode-3.0",
        ),
        rule::horizontal(1).style(theme::flat_divider),
        credit_row(
            "arboard, rfd, png, futures",
            t(
                english,
                "Clipboard, hộp thoại tệp, giải mã PNG, kênh bất đồng bộ",
                "Clipboard, native file dialogs, PNG decoding, async channels",
            ),
            "MIT / Apache-2.0",
        ),
        rule::horizontal(1).style(theme::flat_divider),
        credit_row(
            "objc2 suite & libc",
            t(
                english,
                "Tích hợp hệ thống macOS",
                "macOS Cocoa / CoreGraphics / POSIX bindings"
            ),
            "MIT / Zlib / Apache-2.0",
        ),
        rule::horizontal(1).style(theme::flat_divider),
        credit_row(
            "windows-sys & winresource",
            t(
                english,
                "Tích hợp Win32 API & tài nguyên Windows",
                "Windows API & executable resources"
            ),
            "MIT / Apache-2.0",
        ),
    ])
    .width(Length::Fill)
    .style(theme::card_style);

    let list = column![origin_card, libs_card].spacing(8).padding([0, 18]);

    scrollable(container(list).padding(iced::Padding {
        top: 0.0,
        right: 0.0,
        bottom: 12.0,
        left: 0.0,
    }))
    .height(Length::Fill)
    .into()
}

fn section_header(title: &'static str) -> Element<'static, Message> {
    container(
        text(title)
            .size(10.5)
            .font(FONT_BOLD)
            .color(theme::p().text_muted),
    )
    .padding([6, 12])
    .into()
}

fn meta_row(label: &'static str, value: &'static str) -> Element<'static, Message> {
    let pal = theme::p();
    container(
        row![
            text(label).size(12).color(pal.text_muted),
            space::horizontal(),
            text(value).size(12).color(pal.text_primary),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    )
    .padding([8, 13])
    .into()
}

fn link_row(
    label: &'static str,
    display: &'static str,
    url: &'static str,
) -> Element<'static, Message> {
    container(
        row![
            text(label).size(12).color(theme::p().text_muted),
            space::horizontal(),
            button(text(display).size(12))
                .padding(0)
                .style(theme::btn_link)
                .on_press(Message::OpenExternalUrl(url)),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    )
    .padding([8, 13])
    .into()
}

fn credit_row(
    name: &'static str,
    desc: &'static str,
    license: &'static str,
) -> Element<'static, Message> {
    let pal = theme::p();
    let badge = container(text(license).size(10).color(pal.text_muted))
        .padding([2, 6])
        .style(theme::version_pill_style);

    container(
        row![
            column![
                text(name).size(12).font(FONT_BOLD).color(pal.text_primary),
                text(desc).size(11).color(pal.text_muted),
            ]
            .spacing(1)
            .width(Length::Fill),
            badge,
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([7, 12])
    .into()
}

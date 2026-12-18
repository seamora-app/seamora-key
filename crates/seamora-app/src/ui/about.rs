use iced::widget::{button, column, container, row, rule, scrollable, space, text};
use iced::{Alignment, Element, Length};
use seamora_core::i18n::{
    APP_COPYRIGHT, APP_EMAIL, APP_LICENSE, APP_LICENSE_URL, APP_VERSION, APP_WEBSITE,
    about_description, t,
};
use seamora_voice_api::Edition;

use crate::app::Message;
use crate::ui::theme::{self, FONT_BOLD, FONT_REGULAR};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AboutTab {
    #[default]
    Overview,
    Introduction,
    OpenSource,
}

const MAILTO_EMAIL: &str = "mailto:connect@seamora.app";

pub fn view(edition: Edition, tab: AboutTab, english: bool) -> Element<'static, Message> {
    let pal = theme::p();
    let version_pill = container(
        text(format!("v{APP_VERSION} · {}", edition.badge_label()))
            .size(11)
            .color(pal.text_muted),
    )
    .padding([2, 8])
    .style(theme::version_pill_style);

    let mut title_row = row![
        text(edition.display_name(english))
            .size(18)
            .font(FONT_BOLD)
            .color(pal.text_primary),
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
        AboutTab::Overview => overview_content(english),
        AboutTab::Introduction => introduction_content(english),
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

fn overview_content(english: bool) -> Element<'static, Message> {
    let meta_card = container(column![
        meta_row(t(english, "Bản quyền", "Copyright"), APP_COPYRIGHT),
        rule::horizontal(1).style(theme::flat_divider),
        link_row(
            t(english, "Giấy phép", "License"),
            APP_LICENSE,
            APP_LICENSE_URL,
        ),
        rule::horizontal(1).style(theme::flat_divider),
        link_row(t(english, "Trang web", "Website"), APP_WEBSITE, APP_WEBSITE),
        rule::horizontal(1).style(theme::flat_divider),
        link_row(t(english, "Liên hệ", "Email"), APP_EMAIL, MAILTO_EMAIL),
        rule::horizontal(1).style(theme::flat_divider),
        meta_row(
            t(english, "Bộ máy gõ", "Typing engine"),
            t(
                english,
                "Kế thừa từ VKey (Vũ Xuân Hạ)",
                "Based on VKey (Vu Xuan Ha)",
            ),
        ),
        rule::horizontal(1).style(theme::flat_divider),
        meta_row(t(english, "Nền tảng", "Platform"), "Rust · Windows & macOS",),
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

    container(column![meta_card, note].spacing(10))
        .width(Length::Fill)
        .height(Length::Fill)
        .padding([0, 18])
        .into()
}

fn introduction_content(english: bool) -> Element<'static, Message> {
    let meaning_card = container(column![
        section_header(t(english, "VỀ ỨNG DỤNG", "ABOUT THE APP")),
        rule::horizontal(1).style(theme::flat_divider),
        intro_paragraphs(vec![t(
            english,
            "CacCac (tên tiếng Anh: Seamora Key) là bộ gõ tiếng Việt mã nguồn mở, nhỏ gọn và tốc độ cao. Tên gọi \"Seamora Key\" mang ý nghĩa gõ phím liền mạch — giữ nhịp gõ tự nhiên, không gián đoạn giữa tiếng Việt và tiếng Anh trên mọi ứng dụng.",
            "Seamora Key (Vietnamese name: CacCac) is a compact, fast, open-source Vietnamese input method. \"Seamora Key\" means seamless typing — delivering a smooth, uninterrupted typing flow across Vietnamese and English in every app.",
        )]),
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
        intro_paragraphs(vec![
            t(
                english,
                "• Đa nền tảng: Hiện hỗ trợ Windows và macOS (Apple Silicon & Intel), dự kiến mở rộng sang Linux trong thời gian tới.",
                "• Cross-platform: Currently supports Windows and macOS (Apple Silicon & Intel), with Linux support planned for upcoming releases.",
            ),
            t(
                english,
                "• Nhập liệu bằng giọng nói: Định hướng bổ sung khả năng nhập liệu bằng giọng nói thay vì chỉ gõ phím, tiếp tục tinh thần nhập liệu liền mạch.",
                "• Voice input: Future releases aim to add voice dictation alongside or instead of typing, extending the seamless input experience.",
            ),
        ]),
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

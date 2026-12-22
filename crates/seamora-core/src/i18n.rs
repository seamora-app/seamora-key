use crate::hotkey::TargetOs;

/// Filesystem/registry/binary slug (kept stable across upgrades so config paths persist).
pub const PRODUCT_NAME: &str = "seamora-key";
/// User-facing application display name (English).
pub const APP_NAME: &str = "CakCak";
/// User-facing application display name (Vietnamese).
pub const APP_NAME_VI: &str = "CakCak";
pub const BUNDLE_ID: &str = "vn.key.seamora.app";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const APP_OWNER: &str = "Daniel Do";
pub const APP_COPYRIGHT: &str = "© 2026 Daniel Do";
pub const APP_LICENSE: &str = env!("CARGO_PKG_LICENSE");
pub const APP_LICENSE_URL: &str = "https://www.gnu.org/licenses/gpl-3.0.html";
pub const APP_SOURCE_URL: &str = "https://github.com/seamora-app/seamora-key";
pub const APP_WEBSITE: &str = "https://seamora.app";
pub const APP_EMAIL: &str = "connect@seamora.app";

/// Bilingual text selector (`en` when `english` is true, otherwise `vi`).
#[inline]
pub fn t<'a>(english: bool, vi: &'a str, en: &'a str) -> &'a str {
    if english { en } else { vi }
}

/// Localized application display name (`"CakCak"` in Vietnamese, `"CakCak"` in English).
#[inline]
pub fn app_name(english: bool) -> &'static str {
    t(english, APP_NAME_VI, APP_NAME)
}

pub fn alt_modifier_label(os: TargetOs) -> &'static str {
    match os {
        TargetOs::Windows => "Alt",
        TargetOs::MacOs => "Option",
    }
}

pub fn startup_label(os: TargetOs, english: bool) -> &'static str {
    match os {
        TargetOs::Windows => t(
            english,
            "Khởi động cùng Windows (Tài khoản này)",
            "Start with Windows (Current User)",
        ),
        TargetOs::MacOs => t(
            english,
            "Khởi động cùng macOS (Tài khoản này)",
            "Start at login (Current User)",
        ),
    }
}

pub fn start_to_tray_label(os: TargetOs, english: bool) -> &'static str {
    match os {
        TargetOs::Windows => t(
            english,
            "Khởi động thu nhỏ xuống khay hệ thống",
            "Start minimized to system tray",
        ),
        TargetOs::MacOs => t(
            english,
            "Khởi động thu gọn trên thanh menu",
            "Start minimized to menu bar",
        ),
    }
}

pub fn hide_to_tray_label(os: TargetOs, english: bool) -> &'static str {
    match os {
        TargetOs::Windows => t(english, "Ẩn vào khay", "Hide to tray"),
        TargetOs::MacOs => t(english, "Ẩn vào menu", "Hide to menu bar"),
    }
}

pub fn hotkey_section_label(os: TargetOs, english: bool) -> &'static str {
    match os {
        TargetOs::Windows => t(
            english,
            "Bấm icon trên khay hệ thống\nhoặc dùng tổ hợp phím tắt\nđể chuyển chế độ gõ:",
            "Click the system tray icon\nor use keyboard shortcuts\nto switch the input mode:",
        ),
        TargetOs::MacOs => t(
            english,
            "Bấm icon trên thanh menu\nhoặc dùng tổ hợp phím tắt\nđể chuyển chế độ gõ:",
            "Click the menu bar icon\nor use keyboard shortcuts\nto switch the input mode:",
        ),
    }
}

pub fn hotkey_hint_label(os: TargetOs, english: bool) -> &'static str {
    match os {
        TargetOs::Windows => t(
            english,
            "Hoặc bấm icon trên khay hệ thống",
            "Or click the system tray icon",
        ),
        TargetOs::MacOs => t(
            english,
            "Hoặc bấm icon trên thanh menu",
            "Or click the menu bar icon",
        ),
    }
}

pub fn duplicate_instance_notice(os: TargetOs) -> String {
    match os {
        TargetOs::Windows => format!(
            "{APP_NAME_VI} đang chạy thu gọn trong khay hệ thống.\n{APP_NAME} is already running in the system tray."
        ),
        TargetOs::MacOs => format!(
            "{APP_NAME_VI} đang chạy trên thanh menu.\n{APP_NAME} is already running in the menu bar."
        ),
    }
}

pub fn accessibility_banner(english: bool) -> &'static str {
    t(
        english,
        "Cần cấp quyền Trợ năng (Accessibility) trong Cài đặt Hệ thống để CakCak có thể gõ tiếng Việt. Sau khi bật, bộ gõ sẽ tự động hoạt động.",
        "Accessibility permission is required in System Settings so CakCak can type Vietnamese. Once granted, typing starts automatically.",
    )
}

pub fn open_system_settings_label(english: bool) -> &'static str {
    t(english, "Mở Cài đặt Hệ thống", "Open System Settings")
}

pub fn recheck_permission_label(english: bool) -> &'static str {
    t(english, "Kiểm tra lại", "Recheck")
}

pub fn injection_failed_notice(os: TargetOs, english: bool) -> &'static str {
    match os {
        TargetOs::Windows => t(
            english,
            "Windows hoặc ứng dụng không nhận đủ phím thay thế. Hãy kiểm tra văn bản vừa gõ.",
            "Windows or the target did not accept all replacement keys. Check the text just typed.",
        ),
        TargetOs::MacOs => t(
            english,
            "macOS hoặc ứng dụng không nhận đủ phím thay thế. Hãy kiểm tra văn bản vừa gõ.",
            "macOS or the target did not accept all replacement keys. Check the text just typed.",
        ),
    }
}

pub fn about_description(english: bool) -> &'static str {
    t(
        english,
        "Bộ gõ tiếng Việt cho Windows và macOS",
        "Vietnamese keyboard for Windows and macOS",
    )
}

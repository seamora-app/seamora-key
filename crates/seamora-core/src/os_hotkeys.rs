use std::sync::OnceLock;

use crate::hotkey::{HotkeySpec, TargetOs};
use crate::i18n::{APP_NAME, APP_NAME_VI};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WindowsEdition {
    Windows10 = 10,
    Windows11 = 11,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WindowsEditions(u8);

impl WindowsEditions {
    pub const NONE: Self = Self(0);
    pub const WINDOWS10: Self = Self(1);
    pub const WINDOWS11: Self = Self(2);
    pub const BOTH: Self = Self(3);

    pub fn contains(self, edition: WindowsEdition) -> bool {
        let flag = match edition {
            WindowsEdition::Windows10 => Self::WINDOWS10.0,
            WindowsEdition::Windows11 => Self::WINDOWS11.0,
        };
        (self.0 & flag) != 0
    }
}

/// Essential shortcuts must never be taken over; Normal conflicts require user confirmation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HotkeyImportance {
    Normal = 0,
    Essential = 1,
}

#[derive(Debug, Clone)]
pub struct WindowsHotkey {
    pub combo: HotkeySpec,
    pub editions: WindowsEditions,
    pub importance: HotkeyImportance,
    pub action_en: &'static str,
    pub action_vi: &'static str,
}

impl WindowsHotkey {
    fn new(
        combo: &str,
        editions: WindowsEditions,
        importance: HotkeyImportance,
        action_en: &'static str,
        action_vi: &'static str,
    ) -> Self {
        let parsed = HotkeySpec::try_parse(combo)
            .unwrap_or_else(|| panic!("Invalid hotkey in Windows shortcut table: {combo}"));
        Self {
            combo: parsed,
            editions,
            importance,
            action_en,
            action_vi,
        }
    }

    pub fn applies_to(&self, edition: WindowsEdition) -> bool {
        self.editions.contains(edition)
    }

    pub fn action(&self, english: bool) -> &'static str {
        if english {
            self.action_en
        } else {
            self.action_vi
        }
    }
}

#[derive(Debug, Clone)]
pub struct MacOsHotkey {
    pub combo: HotkeySpec,
    pub importance: HotkeyImportance,
    pub action_en: &'static str,
    pub action_vi: &'static str,
}

impl MacOsHotkey {
    fn new(
        combo: &str,
        importance: HotkeyImportance,
        action_en: &'static str,
        action_vi: &'static str,
    ) -> Self {
        let parsed = HotkeySpec::try_parse(combo)
            .unwrap_or_else(|| panic!("Invalid hotkey in macOS shortcut table: {combo}"));
        Self {
            combo: parsed,
            importance,
            action_en,
            action_vi,
        }
    }

    pub fn action(&self, english: bool) -> &'static str {
        if english {
            self.action_en
        } else {
            self.action_vi
        }
    }
}

/// Structured bilingual hotkey warning message (intro + hanging-indent bullets + outro).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotkeyMessage {
    pub intro: String,
    pub bullets: Vec<String>,
    pub outro: String,
}

/// Result of checking a hotkey against the OS shortcut table (Windows 10/11 or macOS).
#[derive(Debug, Clone)]
pub struct HotkeyAdvice {
    pub spec: HotkeySpec,
    pub os: TargetOs,
    pub windows_edition: Option<WindowsEdition>,
    pub is_blocked: bool,
    pub bullets_en: Vec<String>,
    pub bullets_vi: Vec<String>,
}

impl HotkeyAdvice {
    pub fn has_conflict(&self) -> bool {
        !self.bullets_en.is_empty()
    }

    pub fn parts(&self, english: bool) -> HotkeyMessage {
        let display = self.spec.display_for(self.os);
        let os_label = match self.os {
            TargetOs::Windows => "Windows",
            TargetOs::MacOs => "macOS",
        };
        let intro = if self.is_blocked {
            if english {
                format!(
                    "{display} is an essential {os_label} shortcut and cannot be used as a toggle hotkey:"
                )
            } else {
                format!(
                    "{display} là phím tắt thiết yếu của {os_label} nên không thể dùng làm phím nóng chuyển chế độ gõ:"
                )
            }
        } else if english {
            format!("{display} is already a {os_label} shortcut:")
        } else {
            format!("{display} đã là phím tắt của {os_label}:")
        };

        let bullets = if english {
            self.bullets_en.clone()
        } else {
            self.bullets_vi.clone()
        };

        let outro = if self.is_blocked {
            if english {
                "Please choose another combination.".to_string()
            } else {
                "Hãy chọn tổ hợp khác.".to_string()
            }
        } else {
            match self.os {
                TargetOs::Windows => {
                    let ed_name = WindowsHotkeys::edition_name(
                        self.windows_edition.unwrap_or(WindowsEdition::Windows11),
                    );
                    if english {
                        format!(
                            "This computer runs {ed_name}. If you continue, {APP_NAME} takes {display} for itself and that Windows shortcut stops working while {APP_NAME} is running."
                        )
                    } else {
                        format!(
                            "Máy này đang chạy {ed_name}. Nếu tiếp tục, {APP_NAME_VI} sẽ chiếm tổ hợp {display} và phím tắt đó của Windows sẽ không dùng được khi {APP_NAME_VI} đang chạy."
                        )
                    }
                }
                TargetOs::MacOs => {
                    if english {
                        format!(
                            "If you continue, {APP_NAME} takes {display} for itself and that macOS shortcut stops working while {APP_NAME} is running."
                        )
                    } else {
                        format!(
                            "Nếu tiếp tục, {APP_NAME_VI} sẽ chiếm tổ hợp {display} và phím tắt đó của macOS sẽ không dùng được khi {APP_NAME_VI} đang chạy."
                        )
                    }
                }
            }
        };

        HotkeyMessage {
            intro,
            bullets,
            outro,
        }
    }

    pub fn message(&self, english: bool) -> String {
        let p = self.parts(english);
        let mut s = String::new();
        s.push_str(&p.intro);
        s.push('\n');
        for b in &p.bullets {
            s.push_str("\n\u{2022} ");
            s.push_str(b);
        }
        s.push_str("\n\n");
        s.push_str(&p.outro);
        s
    }

    pub fn confirm_question(&self, english: bool) -> String {
        let display = self.spec.display_for(self.os);
        if english {
            format!("Use {display} anyway?")
        } else {
            format!("Vẫn dùng {display}?")
        }
    }
}

pub struct WindowsHotkeys;

impl WindowsHotkeys {
    pub fn all() -> &'static [WindowsHotkey] {
        static TABLE: OnceLock<Vec<WindowsHotkey>> = OnceLock::new();
        TABLE.get_or_init(|| {
            let both = WindowsEditions::BOTH;
            let w10 = WindowsEditions::WINDOWS10;
            let w11 = WindowsEditions::WINDOWS11;
            let essential = HotkeyImportance::Essential;
            let normal = HotkeyImportance::Normal;
            vec![
                // Essential
                WindowsHotkey::new("Ctrl+A", both, essential, "Select all", "Chọn tất cả"),
                WindowsHotkey::new("Ctrl+C", both, essential, "Copy", "Sao chép"),
                WindowsHotkey::new("Ctrl+V", both, essential, "Paste", "Dán"),
                WindowsHotkey::new("Ctrl+X", both, essential, "Cut", "Cắt"),
                WindowsHotkey::new("Ctrl+Y", both, essential, "Redo", "Làm lại"),
                WindowsHotkey::new("Ctrl+Z", both, essential, "Undo", "Hoàn tác"),
                // Text editing
                WindowsHotkey::new(
                    "Ctrl+B",
                    both,
                    normal,
                    "Text editing: bold",
                    "Soạn thảo văn bản: in đậm",
                ),
                WindowsHotkey::new(
                    "Ctrl+H",
                    both,
                    normal,
                    "Text editing: find and replace",
                    "Soạn thảo văn bản: tìm và thay thế",
                ),
                WindowsHotkey::new(
                    "Ctrl+I",
                    both,
                    normal,
                    "Text editing: italic",
                    "Soạn thảo văn bản: in nghiêng",
                ),
                WindowsHotkey::new(
                    "Ctrl+U",
                    both,
                    normal,
                    "Text editing: underline",
                    "Soạn thảo văn bản: gạch chân",
                ),
                WindowsHotkey::new(
                    "Ctrl+Shift+V",
                    w11,
                    normal,
                    "Text editing: paste as plain text",
                    "Soạn thảo văn bản: dán dưới dạng văn bản thuần",
                ),
                // Desktop, File Explorer and general shortcuts
                WindowsHotkey::new(
                    "Alt+A",
                    w11,
                    normal,
                    "Suggested actions: focus the first icon",
                    "Suggested actions: chuyển tới biểu tượng đầu tiên",
                ),
                WindowsHotkey::new(
                    "Alt+D",
                    both,
                    normal,
                    "File Explorer: select the address bar",
                    "File Explorer: chọn thanh địa chỉ",
                ),
                WindowsHotkey::new(
                    "Alt+P",
                    both,
                    normal,
                    "File Explorer: show or hide the preview pane",
                    "File Explorer: hiện hoặc ẩn ngăn xem trước",
                ),
                WindowsHotkey::new(
                    "Alt+Shift+P",
                    both,
                    normal,
                    "File Explorer: show or hide the details pane",
                    "File Explorer: hiện hoặc ẩn ngăn chi tiết",
                ),
                WindowsHotkey::new(
                    "Ctrl+D",
                    both,
                    normal,
                    "File Explorer: delete the selected item (to the Recycle Bin)",
                    "File Explorer: xóa mục đã chọn (vào Thùng rác)",
                ),
                WindowsHotkey::new(
                    "Ctrl+E",
                    both,
                    normal,
                    "File Explorer: select the search box",
                    "File Explorer: chọn ô tìm kiếm",
                ),
                WindowsHotkey::new(
                    "Ctrl+F",
                    both,
                    normal,
                    "File Explorer and text editing: find",
                    "File Explorer và soạn thảo văn bản: tìm kiếm",
                ),
                WindowsHotkey::new(
                    "Ctrl+L",
                    both,
                    normal,
                    "File Explorer: focus the address bar",
                    "File Explorer: chuyển tới thanh địa chỉ",
                ),
                WindowsHotkey::new(
                    "Ctrl+N",
                    both,
                    normal,
                    "File Explorer: open a new window",
                    "File Explorer: mở cửa sổ mới",
                ),
                WindowsHotkey::new(
                    "Ctrl+R",
                    both,
                    normal,
                    "Refresh the current window",
                    "Làm mới cửa sổ hiện tại",
                ),
                WindowsHotkey::new(
                    "Ctrl+T",
                    w11,
                    normal,
                    "File Explorer: open a new tab",
                    "File Explorer: mở tab mới",
                ),
                WindowsHotkey::new(
                    "Ctrl+W",
                    both,
                    normal,
                    "File Explorer: close the tab or window",
                    "File Explorer: đóng tab hoặc cửa sổ",
                ),
                WindowsHotkey::new(
                    "Ctrl+Shift+E",
                    both,
                    normal,
                    "File Explorer: expand all folders in the navigation pane",
                    "File Explorer: mở rộng mọi thư mục trong ngăn điều hướng",
                ),
                WindowsHotkey::new(
                    "Ctrl+Shift+N",
                    both,
                    normal,
                    "File Explorer: create a new folder",
                    "File Explorer: tạo thư mục mới",
                ),
                // Window menu and IME
                WindowsHotkey::new(
                    "Alt+Space",
                    both,
                    normal,
                    "Open the window menu for the active window",
                    "Mở menu của cửa sổ hiện tại",
                ),
                WindowsHotkey::new(
                    "Ctrl+Space",
                    both,
                    normal,
                    "Chinese IME: turn input method on or off",
                    "Bộ gõ tiếng Trung (IME): bật hoặc tắt",
                ),
                // Command Prompt
                WindowsHotkey::new(
                    "Ctrl+M",
                    both,
                    normal,
                    "Command Prompt: enter Mark mode",
                    "Command Prompt: vào chế độ Mark",
                ),
                // Magnifier
                WindowsHotkey::new(
                    "Ctrl+Alt+D",
                    both,
                    normal,
                    "Magnifier: docked view",
                    "Magnifier: chế độ gắn cố định (docked)",
                ),
                WindowsHotkey::new(
                    "Ctrl+Alt+F",
                    both,
                    normal,
                    "Magnifier: full screen view",
                    "Magnifier: chế độ toàn màn hình",
                ),
                WindowsHotkey::new(
                    "Ctrl+Alt+I",
                    both,
                    normal,
                    "Magnifier: invert colors",
                    "Magnifier: đảo màu",
                ),
                WindowsHotkey::new(
                    "Ctrl+Alt+L",
                    both,
                    normal,
                    "Magnifier: lens view",
                    "Magnifier: chế độ kính lúp (lens)",
                ),
                WindowsHotkey::new(
                    "Ctrl+Alt+M",
                    both,
                    normal,
                    "Magnifier: cycle through the views",
                    "Magnifier: chuyển vòng quanh các chế độ xem",
                ),
                WindowsHotkey::new(
                    "Ctrl+Alt+H",
                    w11,
                    normal,
                    "Magnifier reading: previous sentence",
                    "Magnifier đọc to: câu trước",
                ),
                WindowsHotkey::new(
                    "Ctrl+Alt+K",
                    w11,
                    normal,
                    "Magnifier reading: next sentence",
                    "Magnifier đọc to: câu sau",
                ),
                WindowsHotkey::new(
                    "Ctrl+Alt+P",
                    w11,
                    normal,
                    "Magnifier: lock or unlock the view (alternate shortcut)",
                    "Magnifier: khóa hoặc mở khóa khung nhìn (phím thay thế)",
                ),
                WindowsHotkey::new(
                    "Ctrl+Alt+R",
                    w10,
                    normal,
                    "Magnifier: resize the lens with the mouse",
                    "Magnifier: đổi kích thước kính lúp bằng chuột",
                ),
            ]
        })
    }

    pub fn edition_name(edition: WindowsEdition) -> &'static str {
        match edition {
            WindowsEdition::Windows10 => "Windows 10",
            WindowsEdition::Windows11 => "Windows 11",
        }
    }

    pub fn editions_text(editions: WindowsEditions, english: bool) -> &'static str {
        if editions == WindowsEditions::BOTH {
            "Windows 10, Windows 11"
        } else if editions == WindowsEditions::WINDOWS11 {
            if english {
                "Windows 11 only"
            } else {
                "chỉ Windows 11"
            }
        } else if editions == WindowsEditions::WINDOWS10 {
            if english {
                "Windows 10 only"
            } else {
                "chỉ Windows 10"
            }
        } else {
            ""
        }
    }

    pub fn check(spec: HotkeySpec, edition: WindowsEdition) -> HotkeyAdvice {
        let found: Vec<&WindowsHotkey> = Self::all()
            .iter()
            .filter(|h| h.combo == spec && h.applies_to(edition))
            .collect();
        let is_blocked = found
            .iter()
            .any(|h| h.importance == HotkeyImportance::Essential);
        let mut bullets_en = Vec::new();
        let mut bullets_vi = Vec::new();
        for h in found {
            if is_blocked && h.importance != HotkeyImportance::Essential {
                continue;
            }
            bullets_en.push(format!(
                "{} ({})",
                h.action(true),
                Self::editions_text(h.editions, true)
            ));
            bullets_vi.push(format!(
                "{} ({})",
                h.action(false),
                Self::editions_text(h.editions, false)
            ));
        }
        HotkeyAdvice {
            spec,
            os: TargetOs::Windows,
            windows_edition: Some(edition),
            is_blocked,
            bullets_en,
            bullets_vi,
        }
    }
}

pub struct MacOsHotkeys;

impl MacOsHotkeys {
    pub fn all() -> &'static [MacOsHotkey] {
        static TABLE: OnceLock<Vec<MacOsHotkey>> = OnceLock::new();
        TABLE.get_or_init(|| {
            let normal = HotkeyImportance::Normal;
            vec![
                // Terminal / POSIX signals
                MacOsHotkey::new(
                    "Ctrl+C",
                    normal,
                    "Terminal: interrupt process (SIGINT)",
                    "Terminal: ngắt tiến trình (SIGINT)",
                ),
                MacOsHotkey::new(
                    "Ctrl+D",
                    normal,
                    "Terminal & text editing: end of input (EOF) / delete forward",
                    "Terminal và soạn thảo: kết thúc đầu vào (EOF) / xóa ký tự phía trước",
                ),
                MacOsHotkey::new(
                    "Ctrl+Z",
                    normal,
                    "Terminal: suspend process (SIGTSTP)",
                    "Terminal: tạm dừng tiến trình (SIGTSTP)",
                ),
                MacOsHotkey::new(
                    "Ctrl+L",
                    normal,
                    "Terminal: clear screen",
                    "Terminal: xóa màn hình",
                ),
                MacOsHotkey::new(
                    "Ctrl+R",
                    normal,
                    "Terminal: reverse search command history",
                    "Terminal: tìm kiếm lịch sử lệnh",
                ),
                // Cocoa / Emacs system-wide text navigation
                MacOsHotkey::new(
                    "Ctrl+A",
                    normal,
                    "Text editing: move to beginning of line",
                    "Soạn thảo văn bản: về đầu dòng",
                ),
                MacOsHotkey::new(
                    "Ctrl+E",
                    normal,
                    "Text editing: move to end of line",
                    "Soạn thảo văn bản: tới cuối dòng",
                ),
                MacOsHotkey::new(
                    "Ctrl+K",
                    normal,
                    "Text editing: delete to end of line",
                    "Soạn thảo văn bản: xóa đến cuối dòng",
                ),
                MacOsHotkey::new(
                    "Ctrl+F",
                    normal,
                    "Text editing: move cursor forward",
                    "Soạn thảo văn bản: di chuyển con trỏ tới trước",
                ),
                MacOsHotkey::new(
                    "Ctrl+B",
                    normal,
                    "Text editing: move cursor backward",
                    "Soạn thảo văn bản: di chuyển con trỏ về sau",
                ),
                MacOsHotkey::new(
                    "Ctrl+N",
                    normal,
                    "Text editing: move down one line",
                    "Soạn thảo văn bản: xuống một dòng",
                ),
                MacOsHotkey::new(
                    "Ctrl+P",
                    normal,
                    "Text editing: move up one line",
                    "Soạn thảo văn bản: lên một dòng",
                ),
                MacOsHotkey::new(
                    "Ctrl+H",
                    normal,
                    "Text editing: delete backward",
                    "Soạn thảo văn bản: xóa lùi",
                ),
                MacOsHotkey::new(
                    "Ctrl+T",
                    normal,
                    "Text editing: transpose characters",
                    "Soạn thảo văn bản: đảo hai ký tự",
                ),
                // macOS US/ABC Option dead keys
                MacOsHotkey::new(
                    "Alt+E",
                    normal,
                    "US/ABC keyboard: acute accent dead key (´)",
                    "Bàn phím US/ABC: phím dead key dấu sắc (´)",
                ),
                MacOsHotkey::new(
                    "Alt+I",
                    normal,
                    "US/ABC keyboard: circumflex dead key (ˆ)",
                    "Bàn phím US/ABC: phím dead key dấu mũ (ˆ)",
                ),
                MacOsHotkey::new(
                    "Alt+N",
                    normal,
                    "US/ABC keyboard: tilde dead key (˜)",
                    "Bàn phím US/ABC: phím dead key dấu ngã (˜)",
                ),
                MacOsHotkey::new(
                    "Alt+U",
                    normal,
                    "US/ABC keyboard: umlaut dead key (¨)",
                    "Bàn phím US/ABC: phím dead key dấu umlaut (¨)",
                ),
                // Input source switching
                MacOsHotkey::new(
                    "Ctrl+Space",
                    normal,
                    "Input Sources: select the previous input source (can be turned off in System Settings > Keyboard > Keyboard Shortcuts > Input Sources)",
                    "Nguồn đầu vào: chọn nguồn đầu vào trước đó (có thể tắt trong System Settings > Keyboard > Keyboard Shortcuts > Input Sources)",
                ),
                MacOsHotkey::new(
                    "Ctrl+Alt+Space",
                    normal,
                    "Input Sources: select the next input source (can be turned off in System Settings > Keyboard > Keyboard Shortcuts > Input Sources)",
                    "Nguồn đầu vào: chọn nguồn đầu vào tiếp theo (có thể tắt trong System Settings > Keyboard > Keyboard Shortcuts > Input Sources)",
                ),
            ]
        })
    }

    pub fn check(spec: HotkeySpec) -> HotkeyAdvice {
        let found: Vec<&MacOsHotkey> = Self::all().iter().filter(|h| h.combo == spec).collect();
        let is_blocked = found
            .iter()
            .any(|h| h.importance == HotkeyImportance::Essential);
        let mut bullets_en = Vec::new();
        let mut bullets_vi = Vec::new();
        for h in found {
            if is_blocked && h.importance != HotkeyImportance::Essential {
                continue;
            }
            bullets_en.push(h.action(true).to_string());
            bullets_vi.push(h.action(false).to_string());
        }
        HotkeyAdvice {
            spec,
            os: TargetOs::MacOs,
            windows_edition: None,
            is_blocked,
            bullets_en,
            bullets_vi,
        }
    }
}

/// Bilingual texts for hotkey registration failures.
pub struct HotkeyText;

impl HotkeyText {
    pub fn register_failed(
        spec: HotkeySpec,
        os: TargetOs,
        already_registered: bool,
        error_code: Option<i32>,
        english: bool,
    ) -> String {
        let os_name = match os {
            TargetOs::Windows => "Windows",
            TargetOs::MacOs => "macOS",
        };
        let display = spec.display_for(os);
        if already_registered {
            if english {
                format!(
                    "{os_name} could not register {display} as a hotkey because another program (or {os_name} itself) already uses it.\n\nPlease choose another combination."
                )
            } else {
                format!(
                    "{os_name} không đăng ký được {display} làm phím nóng vì một chương trình khác (hoặc chính {os_name}) đã dùng tổ hợp này.\n\nHãy chọn tổ hợp khác."
                )
            }
        } else {
            let code = error_code.unwrap_or(-1);
            if english {
                format!(
                    "{os_name} could not register {display} as a hotkey (error code {code}).\n\nPlease choose another combination."
                )
            } else {
                format!(
                    "{os_name} không đăng ký được {display} làm phím nóng (mã lỗi {code}).\n\nHãy chọn tổ hợp khác."
                )
            }
        }
    }

    pub fn turned_off(spec: HotkeySpec, os: TargetOs, essential: bool, english: bool) -> String {
        let os_name = match os {
            TargetOs::Windows => "Windows",
            TargetOs::MacOs => "macOS",
        };
        let display = spec.display_for(os);
        if essential {
            if english {
                format!(
                    "The custom hotkey {display} was turned off because it is an essential {os_name} shortcut. Choose another combination in the control panel."
                )
            } else {
                format!(
                    "Phím nóng tùy chỉnh {display} đã bị tắt vì đây là phím tắt thiết yếu của {os_name}. Hãy chọn tổ hợp khác trong bảng điều khiển."
                )
            }
        } else if english {
            format!(
                "The custom hotkey {display} was turned off because {os_name} could not register it (another program may already use it). Choose another combination in the control panel."
            )
        } else {
            format!(
                "Phím nóng tùy chỉnh {display} đã bị tắt vì {os_name} không đăng ký được (có thể chương trình khác đang dùng). Hãy chọn tổ hợp khác trong bảng điều khiển."
            )
        }
    }
}

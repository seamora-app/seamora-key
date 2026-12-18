use seamora_core::i18n::t;
use seamora_core::settings::Options;
use seamora_platform::traits::PermissionStatus;
use seamora_voice_api::{Edition, VoiceStatus};
use tray_icon::menu::{Menu, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::icons;

pub struct TrayMenuIds {
    pub toggle: MenuId,
    pub voice: Option<MenuId>,
    pub show: MenuId,
    pub convert: MenuId,
    pub exit: MenuId,
}

/// Owns the native system tray / macOS menu bar icon and its bilingual context menu.
pub struct TrayController {
    edition: Edition,
    tray: TrayIcon,
    viet_icon: Icon,
    eng_icon: Icon,
    toggle_item: MenuItem,
    voice_item: Option<MenuItem>,
    show_item: MenuItem,
    convert_item: MenuItem,
    exit_item: MenuItem,
}

impl TrayController {
    pub fn create(
        edition: Edition,
        opts: &Options,
        hook_ok: bool,
        permission: PermissionStatus,
        voice_status: VoiceStatus,
    ) -> Result<(Self, TrayMenuIds), String> {
        let viet_icon = icons::vn_tray_icon();
        let eng_icon = icons::en_tray_icon();

        let toggle_item = MenuItem::new("", true, None);
        let voice_item = edition.is_pro().then(|| MenuItem::new("", true, None));
        let show_item = MenuItem::new("", true, None);
        let convert_item = MenuItem::new("", true, None);
        let exit_item = MenuItem::new("", true, None);

        let ids = TrayMenuIds {
            toggle: toggle_item.id().clone(),
            voice: voice_item.as_ref().map(|item| item.id().clone()),
            show: show_item.id().clone(),
            convert: convert_item.id().clone(),
            exit: exit_item.id().clone(),
        };

        let menu = Menu::new();
        menu.append(&toggle_item).map_err(|e| e.to_string())?;
        if let Some(ref item) = voice_item {
            menu.append(item).map_err(|e| e.to_string())?;
        }
        menu.append(&show_item).map_err(|e| e.to_string())?;
        menu.append(&convert_item).map_err(|e| e.to_string())?;
        menu.append(&PredefinedMenuItem::separator())
            .map_err(|e| e.to_string())?;
        menu.append(&exit_item).map_err(|e| e.to_string())?;

        let initial_icon = if opts.vietnamese {
            viet_icon.clone()
        } else {
            eng_icon.clone()
        };

        let tray = TrayIconBuilder::new()
            .with_id(format!("{}-tray", edition.binary_slug()))
            .with_menu(Box::new(menu))
            .with_icon(initial_icon)
            .with_tooltip(edition.display_name(opts.english_ui))
            .with_menu_on_left_click(false)
            .with_menu_on_right_click(true)
            .with_autosave_name(format!("{}.tray", edition.bundle_id()))
            .build()
            .map_err(|e| e.to_string())?;

        let ctrl = Self {
            edition,
            tray,
            viet_icon,
            eng_icon,
            toggle_item,
            voice_item,
            show_item,
            convert_item,
            exit_item,
        };
        ctrl.refresh(opts, hook_ok, permission, None, voice_status);
        Ok((ctrl, ids))
    }

    pub fn refresh(
        &self,
        opts: &Options,
        hook_ok: bool,
        permission: PermissionStatus,
        excluded_app: Option<&str>,
        voice_status: VoiceStatus,
    ) {
        let en = opts.english_ui;
        let icon = if opts.vietnamese {
            self.viet_icon.clone()
        } else {
            self.eng_icon.clone()
        };
        let _ = self.tray.set_icon(Some(icon));

        let status_suffix = if permission != PermissionStatus::Granted {
            t(
                en,
                " (cần quyền Accessibility)",
                " (Accessibility required)",
            )
            .to_string()
        } else if !hook_ok {
            " (hook error)".to_string()
        } else if let Some(app) = excluded_app {
            format!(" ({}: {app})", t(en, "loại trừ", "excluded"))
        } else if voice_status == VoiceStatus::Listening {
            format!(" ({})", t(en, "đang nghe", "listening"))
        } else {
            String::new()
        };
        let mode_text = if opts.vietnamese {
            t(en, "Tiếng Việt", "Vietnamese")
        } else {
            t(en, "Tiếng Anh", "English")
        };
        let tooltip = format!(
            "{} — {mode_text}{status_suffix}",
            self.edition.display_name(en)
        );
        let _ = self.tray.set_tooltip(Some(tooltip));

        self.toggle_item.set_text(if opts.vietnamese {
            t(en, "Chuyển sang tiếng Anh", "Switch to English")
        } else {
            t(en, "Chuyển sang tiếng Việt", "Switch to Vietnamese")
        });
        if let Some(ref item) = self.voice_item {
            let label = match voice_status {
                VoiceStatus::Listening => t(en, "Dừng nhập bằng giọng nói", "Stop voice typing"),
                _ => t(en, "Nhập liệu bằng giọng nói…", "Voice typing…"),
            };
            item.set_text(label);
        }
        self.show_item
            .set_text(t(en, "Bảng điều khiển…", "Control panel…"));
        self.convert_item
            .set_text(t(en, "Công cụ chuyển mã…", "Encoding converter…"));
        self.exit_item.set_text(t(en, "Thoát", "Exit"));
    }
}

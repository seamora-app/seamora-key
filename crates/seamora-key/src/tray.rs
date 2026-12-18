use seamora_core::i18n::{BUNDLE_ID, app_name, t};
use seamora_core::settings::Options;
use seamora_platform::traits::PermissionStatus;
use tray_icon::menu::{Menu, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::icons;

pub struct TrayMenuIds {
    pub toggle: MenuId,
    pub show: MenuId,
    pub convert: MenuId,
    pub exit: MenuId,
}

/// Owns the native system tray / macOS menu bar icon and its bilingual context menu.
pub struct TrayController {
    tray: TrayIcon,
    viet_icon: Icon,
    eng_icon: Icon,
    toggle_item: MenuItem,
    show_item: MenuItem,
    convert_item: MenuItem,
    exit_item: MenuItem,
}

impl TrayController {
    pub fn create(
        opts: &Options,
        hook_ok: bool,
        permission: PermissionStatus,
    ) -> Result<(Self, TrayMenuIds), String> {
        let viet_icon = icons::vn_tray_icon();
        let eng_icon = icons::en_tray_icon();

        let toggle_item = MenuItem::new("", true, None);
        let show_item = MenuItem::new("", true, None);
        let convert_item = MenuItem::new("", true, None);
        let exit_item = MenuItem::new("", true, None);

        let ids = TrayMenuIds {
            toggle: toggle_item.id().clone(),
            show: show_item.id().clone(),
            convert: convert_item.id().clone(),
            exit: exit_item.id().clone(),
        };

        let menu = Menu::new();
        menu.append(&toggle_item).map_err(|e| e.to_string())?;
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
            .with_id("seamora-key-tray")
            .with_menu(Box::new(menu))
            .with_icon(initial_icon)
            .with_tooltip(app_name(opts.english_ui))
            .with_menu_on_left_click(false)
            .with_menu_on_right_click(true)
            .with_autosave_name(format!("{BUNDLE_ID}.tray"))
            .build()
            .map_err(|e| e.to_string())?;

        let ctrl = Self {
            tray,
            viet_icon,
            eng_icon,
            toggle_item,
            show_item,
            convert_item,
            exit_item,
        };
        ctrl.refresh(opts, hook_ok, permission, None);
        Ok((ctrl, ids))
    }

    pub fn refresh(
        &self,
        opts: &Options,
        hook_ok: bool,
        permission: PermissionStatus,
        excluded_app: Option<&str>,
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
        } else {
            String::new()
        };
        let mode_text = if opts.vietnamese {
            t(en, "Tiếng Việt", "Vietnamese")
        } else {
            t(en, "Tiếng Anh", "English")
        };
        let tooltip = format!("{} — {mode_text}{status_suffix}", app_name(en));
        let _ = self.tray.set_tooltip(Some(tooltip));

        self.toggle_item.set_text(if opts.vietnamese {
            t(en, "Chuyển sang tiếng Anh", "Switch to English")
        } else {
            t(en, "Chuyển sang tiếng Việt", "Switch to Vietnamese")
        });
        self.show_item
            .set_text(t(en, "Bảng điều khiển…", "Control panel…"));
        self.convert_item
            .set_text(t(en, "Công cụ chuyển mã…", "Encoding converter…"));
        self.exit_item.set_text(t(en, "Thoát", "Exit"));
    }
}

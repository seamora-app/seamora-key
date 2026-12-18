use seamora_core::i18n::t;
use seamora_core::settings::Options;
use seamora_platform::traits::{PermissionStatus, SecureInputInfo};
use seamora_voice_api::{Edition, VoiceStatus};
use tray_icon::menu::{IconMenuItem, Menu, MenuId, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::icons::{self, MenuIcons};

/// Attach an action icon to a menu item: macOS uses native template mode (auto Light/Dark/hover),
/// while Windows/Linux renders the pre-tinted RGBA icon directly.
fn set_menu_action_icon(item: &IconMenuItem, icon: tray_icon::menu::Icon) {
    #[cfg(target_os = "macos")]
    item.set_icon_templated(Some(icon));
    #[cfg(not(target_os = "macos"))]
    item.set_icon(Some(icon));
}

pub struct TrayMenuIds {
    pub toggle: MenuId,
    pub voice: Option<MenuId>,
    pub show: MenuId,
    pub convert: MenuId,
    pub quick_convert: MenuId,
    pub secure_input_help: Option<MenuId>,
    pub exit: MenuId,
}

/// Owns the native system tray / macOS menu bar icon and its bilingual context menu.
pub struct TrayController {
    edition: Edition,
    tray: TrayIcon,
    viet_icon: Icon,
    eng_icon: Icon,
    viet_mono_icon: Icon,
    eng_mono_icon: Icon,
    menu_icons: MenuIcons,
    toggle_item: IconMenuItem,
    voice_item: Option<IconMenuItem>,
    show_item: IconMenuItem,
    convert_item: IconMenuItem,
    quick_convert_item: IconMenuItem,
    #[cfg(target_os = "macos")]
    secure_input_help_item: IconMenuItem,
    exit_item: IconMenuItem,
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
        let viet_mono_icon = icons::vn_mono_tray_icon();
        let eng_mono_icon = icons::en_mono_tray_icon();
        let menu_icons = icons::menu_icons();

        let toggle_item = IconMenuItem::new("", true, None, None);
        let voice_item = edition
            .is_pro()
            .then(|| IconMenuItem::new("", true, None, None));
        let show_item = IconMenuItem::new("", true, None, None);
        let convert_item = IconMenuItem::new("", true, None, None);
        let quick_convert_item = IconMenuItem::new("", true, None, None);
        #[cfg(target_os = "macos")]
        let secure_input_help_item = IconMenuItem::new("", true, None, None);
        let exit_item = IconMenuItem::new("", true, None, None);

        set_menu_action_icon(&show_item, menu_icons.panel.clone());
        set_menu_action_icon(&convert_item, menu_icons.convert.clone());
        set_menu_action_icon(&quick_convert_item, menu_icons.clipboard.clone());
        set_menu_action_icon(&exit_item, menu_icons.exit.clone());

        let ids = TrayMenuIds {
            toggle: toggle_item.id().clone(),
            voice: voice_item.as_ref().map(|item| item.id().clone()),
            show: show_item.id().clone(),
            convert: convert_item.id().clone(),
            quick_convert: quick_convert_item.id().clone(),
            #[cfg(target_os = "macos")]
            secure_input_help: Some(secure_input_help_item.id().clone()),
            #[cfg(not(target_os = "macos"))]
            secure_input_help: None,
            exit: exit_item.id().clone(),
        };

        let menu = Menu::new();
        menu.append(&toggle_item).map_err(|e| e.to_string())?;
        if let Some(ref item) = voice_item {
            menu.append(item).map_err(|e| e.to_string())?;
        }
        menu.append(&show_item).map_err(|e| e.to_string())?;
        menu.append(&convert_item).map_err(|e| e.to_string())?;
        menu.append(&quick_convert_item)
            .map_err(|e| e.to_string())?;
        #[cfg(target_os = "macos")]
        menu.append(&secure_input_help_item)
            .map_err(|e| e.to_string())?;
        menu.append(&PredefinedMenuItem::separator())
            .map_err(|e| e.to_string())?;
        menu.append(&exit_item).map_err(|e| e.to_string())?;

        // macOS 27+ hides NSMenuItem images by default unless preferredImageVisibility = .visible.
        #[cfg(target_os = "macos")]
        {
            use tray_icon::menu::ContextMenu;
            // SAFETY: `menu` is a live `muda::Menu` created on the main thread and `ns_menu()`
            // returns its backing `NSMenu*`.
            unsafe {
                seamora_platform::macos::dock::show_menu_item_images(menu.ns_menu());
            }
        }

        let initial_icon = match (opts.vietnamese, opts.monochrome_tray_icon) {
            (true, true) => viet_mono_icon.clone(),
            (false, true) => eng_mono_icon.clone(),
            (true, false) => viet_icon.clone(),
            (false, false) => eng_icon.clone(),
        };

        let mut builder = TrayIconBuilder::new()
            .with_id(format!("{}-tray", edition.binary_slug()))
            .with_menu(Box::new(menu))
            .with_tooltip(edition.display_name(opts.english_ui))
            .with_menu_on_left_click(false)
            .with_menu_on_right_click(true)
            .with_autosave_name(format!("{}.tray", edition.bundle_id()));
        #[cfg(target_os = "macos")]
        {
            builder = if opts.monochrome_tray_icon {
                builder.with_icon_templated(initial_icon)
            } else {
                builder.with_icon(initial_icon)
            };
        }
        #[cfg(not(target_os = "macos"))]
        {
            builder = builder.with_icon(initial_icon);
        }
        let tray = builder.build().map_err(|e| e.to_string())?;

        let ctrl = Self {
            edition,
            tray,
            viet_icon,
            eng_icon,
            viet_mono_icon,
            eng_mono_icon,
            menu_icons,
            toggle_item,
            voice_item,
            show_item,
            convert_item,
            quick_convert_item,
            #[cfg(target_os = "macos")]
            secure_input_help_item,
            exit_item,
        };
        ctrl.refresh(opts, hook_ok, permission, None, None, None, voice_status);
        Ok((ctrl, ids))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn refresh(
        &self,
        opts: &Options,
        hook_ok: bool,
        permission: PermissionStatus,
        excluded_app: Option<&str>,
        elevation_app: Option<&str>,
        secure_input_blocker: Option<&SecureInputInfo>,
        voice_status: VoiceStatus,
    ) {
        let en = opts.english_ui;
        let icon = match (opts.vietnamese, opts.monochrome_tray_icon) {
            (true, true) => self.viet_mono_icon.clone(),
            (false, true) => self.eng_mono_icon.clone(),
            (true, false) => self.viet_icon.clone(),
            (false, false) => self.eng_icon.clone(),
        };
        #[cfg(target_os = "macos")]
        {
            if opts.monochrome_tray_icon {
                let _ = self.tray.set_icon_templated(Some(icon));
            } else {
                let _ = self.tray.set_icon(Some(icon));
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = self.tray.set_icon(Some(icon));
        }

        let status_suffix = if permission != PermissionStatus::Granted {
            t(
                en,
                " (cần quyền Accessibility)",
                " (Accessibility required)",
            )
            .to_string()
        } else if !hook_ok {
            " (hook error)".to_string()
        } else if let Some(blocker) = secure_input_blocker {
            if blocker.is_background_stuck {
                format!(
                    " ({}: {})",
                    t(en, "kẹt Secure Input nền", "stuck Secure Input"),
                    blocker.app_name
                )
            } else {
                format!(" (Secure Input: {})", blocker.app_name)
            }
        } else if let Some(app) = elevation_app {
            format!(" ({}: {app})", t(en, "cần quyền Admin", "Admin required"))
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
        self.toggle_item.set_icon(Some(if opts.vietnamese {
            self.menu_icons.flag_en.clone()
        } else {
            self.menu_icons.flag_vn.clone()
        }));
        if let Some(ref item) = self.voice_item {
            let label = match voice_status {
                VoiceStatus::Listening => t(en, "Dừng nhập bằng giọng nói", "Stop voice typing"),
                _ => t(en, "Nhập liệu bằng giọng nói…", "Voice typing…"),
            };
            item.set_text(label);
            match voice_status {
                VoiceStatus::Listening => item.set_icon(Some(self.menu_icons.mic_stop.clone())),
                _ => set_menu_action_icon(item, self.menu_icons.mic.clone()),
            }
        }
        self.show_item
            .set_text(t(en, "Bảng điều khiển…", "Control panel…"));
        self.convert_item
            .set_text(t(en, "Công cụ chuyển mã…", "Encoding converter…"));
        self.quick_convert_item.set_text(t(
            en,
            "Chuyển mã nhanh Clipboard",
            "Quick convert clipboard",
        ));
        #[cfg(target_os = "macos")]
        {
            if let Some(blocker) = secure_input_blocker {
                let label = if blocker.is_background_stuck {
                    format!(
                        "{} ({})…",
                        t(
                            en,
                            "Hướng dẫn gỡ kẹt Secure Input",
                            "Fix stuck Secure Input"
                        ),
                        blocker.app_name
                    )
                } else {
                    format!("Secure Input: {}…", blocker.app_name)
                };
                self.secure_input_help_item.set_text(label);
                self.secure_input_help_item
                    .set_icon(Some(self.menu_icons.shield_alert.clone()));
            } else {
                self.secure_input_help_item.set_text(t(
                    en,
                    "Hướng dẫn gỡ kẹt Secure Input…",
                    "Secure Input troubleshooting…",
                ));
                set_menu_action_icon(&self.secure_input_help_item, self.menu_icons.shield.clone());
            }
        }
        self.exit_item.set_text(t(en, "Thoát", "Exit"));
    }
}

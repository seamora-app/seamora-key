use seamora_core::i18n::t;
use seamora_core::settings::Options;
use seamora_platform::traits::{PermissionStatus, SecureInputInfo};
use tray_icon::menu::{IconMenuItem, Menu, MenuId, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::extension::{ExtensionMenu, MenuEntry, extension_menu_changed, extension_menu_id};
use crate::icons;
#[cfg(not(target_os = "windows"))]
use crate::icons::MenuIcons;
#[cfg(target_os = "windows")]
use crate::icons::WinMenuBitmaps;

/// Top-level native tray menu slot indices for macOS and Windows, with or without an extension
/// submenu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrayMenuLayout {
    pub toggle_pos: usize,
    pub show_pos: usize,
    pub convert_pos: usize,
    pub quick_convert_pos: usize,
    pub secure_input_help_pos: Option<usize>,
    pub first_separator_pos: usize,
    pub extension_submenu_pos: Option<usize>,
    pub extension_separator_pos: Option<usize>,
    pub exit_pos: usize,
    pub total_items: usize,
}

/// Pure menu-position arithmetic for both macOS (which includes the Secure Input item) and
/// Windows/Linux, with and without an extension submenu.
pub const fn tray_menu_layout(is_macos: bool, has_extension_menu: bool) -> TrayMenuLayout {
    let secure_input_help_pos = if is_macos { Some(4) } else { None };
    let first_separator_pos = if is_macos { 5 } else { 4 };
    let (extension_submenu_pos, extension_separator_pos, exit_pos) = if has_extension_menu {
        (
            Some(first_separator_pos + 1),
            Some(first_separator_pos + 2),
            first_separator_pos + 3,
        )
    } else {
        (None, None, first_separator_pos + 1)
    };
    TrayMenuLayout {
        toggle_pos: 0,
        show_pos: 1,
        convert_pos: 2,
        quick_convert_pos: 3,
        secure_input_help_pos,
        first_separator_pos,
        extension_submenu_pos,
        extension_separator_pos,
        exit_pos,
        total_items: exit_pos + 1,
    }
}

/// Attach an action icon to a menu item: macOS uses native template mode (auto Light/Dark/hover),
/// Linux renders the pre-tinted RGBA icon directly, and Windows attaches DPI-scaled `PARGB32`
/// `HBITMAP`s directly to `HMENU` (bypassing `muda`'s hardcoded 16×16 bitmap size).
#[cfg(not(target_os = "windows"))]
fn set_menu_action_icon(item: &IconMenuItem, icon: tray_icon::menu::Icon) {
    #[cfg(target_os = "macos")]
    item.set_icon_templated(Some(icon));
    #[cfg(not(target_os = "macos"))]
    item.set_icon(Some(icon));
}

fn populate_extension_submenu(submenu: &Submenu, spec: &ExtensionMenu) {
    submenu.set_text(&spec.title);
    while submenu.remove_at(0).is_some() {}
    for entry in &spec.entries {
        match entry {
            MenuEntry::Label(label) => {
                let item = MenuItem::new(label, false, None);
                let _ = submenu.append(&item);
            }
            MenuEntry::Action { id, label } => {
                let item = MenuItem::with_id(extension_menu_id(id), label, true, None);
                let _ = submenu.append(&item);
            }
            MenuEntry::Separator => {
                let _ = submenu.append(&PredefinedMenuItem::separator());
            }
        }
    }
}

struct ExtensionSubmenuSlot {
    submenu: Submenu,
    separator: PredefinedMenuItem,
}

pub struct TrayMenuIds {
    pub toggle: MenuId,
    pub show: MenuId,
    pub convert: MenuId,
    pub quick_convert: MenuId,
    pub secure_input_help: Option<MenuId>,
    pub exit: MenuId,
}

/// Owns the native system tray / macOS menu bar icon and its bilingual context menu.
pub struct TrayController {
    tray: TrayIcon,
    menu: Menu,
    viet_icon: Icon,
    eng_icon: Icon,
    #[cfg(target_os = "macos")]
    viet_mono_icon: Icon,
    #[cfg(target_os = "macos")]
    eng_mono_icon: Icon,
    #[cfg(not(target_os = "macos"))]
    viet_mono_dark_icon: Icon,
    #[cfg(not(target_os = "macos"))]
    eng_mono_dark_icon: Icon,
    #[cfg(not(target_os = "macos"))]
    viet_mono_light_icon: Icon,
    #[cfg(not(target_os = "macos"))]
    eng_mono_light_icon: Icon,
    #[cfg(not(target_os = "windows"))]
    menu_icons: MenuIcons,
    // Declared AFTER `tray` and `menu` so the `HMENU` is destroyed before our GDI `HBITMAP`s.
    #[cfg(target_os = "windows")]
    win_hmenu: isize,
    #[cfg(target_os = "windows")]
    win_menu_bitmaps: WinMenuBitmaps,
    #[cfg(target_os = "windows")]
    win_pos_toggle: u32,
    toggle_item: IconMenuItem,
    show_item: IconMenuItem,
    convert_item: IconMenuItem,
    quick_convert_item: IconMenuItem,
    #[cfg(target_os = "macos")]
    secure_input_help_item: IconMenuItem,
    ext_slot: Option<ExtensionSubmenuSlot>,
    last_extension_menu: Option<ExtensionMenu>,
    exit_item: IconMenuItem,
}

impl TrayController {
    pub fn create(
        opts: &Options,
        hook_ok: bool,
        permission: PermissionStatus,
        extension_menu: Option<ExtensionMenu>,
    ) -> Result<(Self, TrayMenuIds), String> {
        let viet_icon = icons::vn_tray_icon();
        let eng_icon = icons::en_tray_icon();
        #[cfg(target_os = "macos")]
        let viet_mono_icon = icons::vn_mono_tray_icon();
        #[cfg(target_os = "macos")]
        let eng_mono_icon = icons::en_mono_tray_icon();
        #[cfg(not(target_os = "macos"))]
        let viet_mono_dark_icon = icons::vn_mono_tray_icon_for_dark_bg(true);
        #[cfg(not(target_os = "macos"))]
        let eng_mono_dark_icon = icons::en_mono_tray_icon_for_dark_bg(true);
        #[cfg(not(target_os = "macos"))]
        let viet_mono_light_icon = icons::vn_mono_tray_icon_for_dark_bg(false);
        #[cfg(not(target_os = "macos"))]
        let eng_mono_light_icon = icons::en_mono_tray_icon_for_dark_bg(false);
        #[cfg(not(target_os = "windows"))]
        let menu_icons = icons::menu_icons();
        #[cfg(target_os = "windows")]
        let win_menu_bitmaps = icons::win_menu_bitmaps();

        let toggle_item = IconMenuItem::new("", true, None, None);
        let show_item = IconMenuItem::new("", true, None, None);
        let convert_item = IconMenuItem::new("", true, None, None);
        let quick_convert_item = IconMenuItem::new("", true, None, None);
        #[cfg(target_os = "macos")]
        let secure_input_help_item = IconMenuItem::new("", true, None, None);
        let exit_item = IconMenuItem::new("", true, None, None);

        #[cfg(not(target_os = "windows"))]
        {
            set_menu_action_icon(&show_item, menu_icons.panel.clone());
            set_menu_action_icon(&convert_item, menu_icons.convert.clone());
            set_menu_action_icon(&quick_convert_item, menu_icons.clipboard.clone());
            set_menu_action_icon(&exit_item, menu_icons.exit.clone());
        }

        let ids = TrayMenuIds {
            toggle: toggle_item.id().clone(),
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
        menu.append(&show_item).map_err(|e| e.to_string())?;
        menu.append(&convert_item).map_err(|e| e.to_string())?;
        menu.append(&quick_convert_item)
            .map_err(|e| e.to_string())?;
        #[cfg(target_os = "macos")]
        menu.append(&secure_input_help_item)
            .map_err(|e| e.to_string())?;
        menu.append(&PredefinedMenuItem::separator())
            .map_err(|e| e.to_string())?;

        let ext_slot = if let Some(spec) = &extension_menu {
            let submenu = Submenu::new(&spec.title, true);
            populate_extension_submenu(&submenu, spec);
            let separator = PredefinedMenuItem::separator();
            menu.append(&submenu).map_err(|e| e.to_string())?;
            menu.append(&separator).map_err(|e| e.to_string())?;
            Some(ExtensionSubmenuSlot { submenu, separator })
        } else {
            None
        };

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

        // Windows HiDPI menu icons: attach native DPI-scaled PARGB32 `HBITMAP`s directly to the
        // `HMENU` (`SM_CXSMICON × SM_CYSMICON`) instead of `muda`'s hardcoded 16×16 bitmaps.
        #[cfg(target_os = "windows")]
        let (win_hmenu, win_pos_toggle) = {
            use seamora_platform::windows::tray_menu::set_hmenu_item_bitmap;
            use tray_icon::menu::ContextMenu;

            let layout = tray_menu_layout(false, ext_slot.is_some());
            let hmenu = menu.hpopupmenu();
            // SAFETY: `hmenu` is a live `HMENU` owned by `menu` and each `WinMenuBitmap` outlives
            // `tray` and `menu` (struct field declaration order ensures `tray`/`menu` drop first).
            unsafe {
                set_hmenu_item_bitmap(hmenu, layout.show_pos as u32, &win_menu_bitmaps.panel);
                set_hmenu_item_bitmap(hmenu, layout.convert_pos as u32, &win_menu_bitmaps.convert);
                set_hmenu_item_bitmap(
                    hmenu,
                    layout.quick_convert_pos as u32,
                    &win_menu_bitmaps.clipboard,
                );
                set_hmenu_item_bitmap(hmenu, layout.exit_pos as u32, &win_menu_bitmaps.exit);
            }
            (hmenu, layout.toggle_pos as u32)
        };

        #[cfg(target_os = "macos")]
        let initial_icon = match (opts.vietnamese, opts.monochrome_tray_icon) {
            (true, true) => viet_mono_icon.clone(),
            (false, true) => eng_mono_icon.clone(),
            (true, false) => viet_icon.clone(),
            (false, false) => eng_icon.clone(),
        };
        #[cfg(not(target_os = "macos"))]
        let initial_icon = {
            let dark_tb = seamora_platform::conflicts::is_system_taskbar_dark();
            match (opts.vietnamese, opts.monochrome_tray_icon, dark_tb) {
                (true, true, true) => viet_mono_dark_icon.clone(),
                (false, true, true) => eng_mono_dark_icon.clone(),
                (true, true, false) => viet_mono_light_icon.clone(),
                (false, true, false) => eng_mono_light_icon.clone(),
                (true, false, _) => viet_icon.clone(),
                (false, false, _) => eng_icon.clone(),
            }
        };

        let mut builder = TrayIconBuilder::new()
            .with_id(format!("{}-tray", seamora_core::i18n::PRODUCT_NAME))
            .with_menu(Box::new(menu.clone()))
            .with_tooltip(seamora_core::i18n::app_name(opts.english_ui))
            .with_menu_on_left_click(false)
            .with_menu_on_right_click(true)
            .with_autosave_name(format!("{}.tray", seamora_core::i18n::BUNDLE_ID));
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

        let mut ctrl = Self {
            tray,
            menu,
            viet_icon,
            eng_icon,
            #[cfg(target_os = "macos")]
            viet_mono_icon,
            #[cfg(target_os = "macos")]
            eng_mono_icon,
            #[cfg(not(target_os = "macos"))]
            viet_mono_dark_icon,
            #[cfg(not(target_os = "macos"))]
            eng_mono_dark_icon,
            #[cfg(not(target_os = "macos"))]
            viet_mono_light_icon,
            #[cfg(not(target_os = "macos"))]
            eng_mono_light_icon,
            #[cfg(not(target_os = "windows"))]
            menu_icons,
            #[cfg(target_os = "windows")]
            win_hmenu,
            #[cfg(target_os = "windows")]
            win_menu_bitmaps,
            #[cfg(target_os = "windows")]
            win_pos_toggle,
            toggle_item,
            show_item,
            convert_item,
            quick_convert_item,
            #[cfg(target_os = "macos")]
            secure_input_help_item,
            ext_slot,
            last_extension_menu: extension_menu,
            exit_item,
        };
        ctrl.refresh_host_items(opts, hook_ok, permission, None, None, None);
        Ok((ctrl, ids))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn refresh(
        &mut self,
        opts: &Options,
        hook_ok: bool,
        permission: PermissionStatus,
        excluded_app: Option<&str>,
        elevation_app: Option<&str>,
        secure_input_blocker: Option<&SecureInputInfo>,
        extension_menu: Option<ExtensionMenu>,
    ) {
        self.refresh_host_items(
            opts,
            hook_ok,
            permission,
            excluded_app,
            elevation_app,
            secure_input_blocker,
        );
        self.refresh_extension_menu(extension_menu);
    }

    fn refresh_host_items(
        &mut self,
        opts: &Options,
        hook_ok: bool,
        permission: PermissionStatus,
        excluded_app: Option<&str>,
        elevation_app: Option<&str>,
        secure_input_blocker: Option<&SecureInputInfo>,
    ) {
        let en = opts.english_ui;
        #[cfg(target_os = "macos")]
        {
            let icon = match (opts.vietnamese, opts.monochrome_tray_icon) {
                (true, true) => self.viet_mono_icon.clone(),
                (false, true) => self.eng_mono_icon.clone(),
                (true, false) => self.viet_icon.clone(),
                (false, false) => self.eng_icon.clone(),
            };
            if opts.monochrome_tray_icon {
                let _ = self.tray.set_icon_templated(Some(icon));
            } else {
                let _ = self.tray.set_icon(Some(icon));
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let dark_tb = seamora_platform::conflicts::is_system_taskbar_dark();
            let icon = match (opts.vietnamese, opts.monochrome_tray_icon, dark_tb) {
                (true, true, true) => self.viet_mono_dark_icon.clone(),
                (false, true, true) => self.eng_mono_dark_icon.clone(),
                (true, true, false) => self.viet_mono_light_icon.clone(),
                (false, true, false) => self.eng_mono_light_icon.clone(),
                (true, false, _) => self.viet_icon.clone(),
                (false, false, _) => self.eng_icon.clone(),
            };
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
            seamora_core::i18n::app_name(en)
        );
        let _ = self.tray.set_tooltip(Some(tooltip));

        self.toggle_item.set_text(if opts.vietnamese {
            t(en, "Chuyển sang tiếng Anh", "Switch to English")
        } else {
            t(en, "Chuyển sang tiếng Việt", "Switch to Vietnamese")
        });
        #[cfg(not(target_os = "windows"))]
        self.toggle_item.set_icon(Some(if opts.vietnamese {
            self.menu_icons.flag_en.clone()
        } else {
            self.menu_icons.flag_vn.clone()
        }));
        #[cfg(target_os = "windows")]
        {
            let bmp = if opts.vietnamese {
                &self.win_menu_bitmaps.flag_en
            } else {
                &self.win_menu_bitmaps.flag_vn
            };
            // SAFETY: `self.win_hmenu` is a live `HMENU` owned by `self.menu` and
            // `self.win_menu_bitmaps` outlives both `self.tray` and `self.menu`.
            unsafe {
                seamora_platform::windows::tray_menu::set_hmenu_item_bitmap(
                    self.win_hmenu,
                    self.win_pos_toggle,
                    bmp,
                );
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

    pub fn refresh_extension_menu(&mut self, next: Option<ExtensionMenu>) {
        if !extension_menu_changed(self.last_extension_menu.as_ref(), next.as_ref()) {
            return;
        }
        match &next {
            Some(spec) => {
                let inserted = if let Some(slot) = &self.ext_slot {
                    populate_extension_submenu(&slot.submenu, spec);
                    false
                } else {
                    let layout = tray_menu_layout(cfg!(target_os = "macos"), true);
                    let submenu = Submenu::new(&spec.title, true);
                    populate_extension_submenu(&submenu, spec);
                    let separator = PredefinedMenuItem::separator();
                    if let (Some(sub_pos), Some(sep_pos)) =
                        (layout.extension_submenu_pos, layout.extension_separator_pos)
                    {
                        let _ = self.menu.insert(&submenu, sub_pos);
                        let _ = self.menu.insert(&separator, sep_pos);
                    }
                    self.ext_slot = Some(ExtensionSubmenuSlot { submenu, separator });
                    true
                };
                #[cfg(target_os = "windows")]
                if inserted {
                    self.sync_windows_exit_bitmap(true);
                }
                #[cfg(not(target_os = "windows"))]
                let _ = inserted;
            }
            None => {
                if let Some(slot) = self.ext_slot.take() {
                    let _ = self.menu.remove(&slot.separator);
                    let _ = self.menu.remove(&slot.submenu);
                    #[cfg(target_os = "windows")]
                    self.sync_windows_exit_bitmap(false);
                }
            }
        }
        self.last_extension_menu = next;
    }

    #[cfg(target_os = "windows")]
    fn sync_windows_exit_bitmap(&self, has_extension_menu: bool) {
        let layout = tray_menu_layout(false, has_extension_menu);
        // SAFETY: `self.win_hmenu` is a live `HMENU` owned by `self.menu`, `layout.exit_pos` is
        // the current 0-based index of `self.exit_item`, and `self.win_menu_bitmaps` outlives both
        // `self.tray` and `self.menu`.
        unsafe {
            seamora_platform::windows::tray_menu::set_hmenu_item_bitmap(
                self.win_hmenu,
                layout.exit_pos as u32,
                &self.win_menu_bitmaps.exit,
            );
        }
    }
}

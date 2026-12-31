use seamora_core::converter::Charset;
use seamora_core::i18n::t;
use seamora_core::settings::Options;
use seamora_platform::traits::{PermissionStatus, SecureInputInfo};
use tray_icon::menu::{IconMenuItem, Menu, MenuId, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::extension::{ExtensionMenu, extension_menu_changed, extension_menu_id};
use crate::icons;
#[cfg(not(target_os = "windows"))]
use crate::icons::MenuIcons;
#[cfg(target_os = "windows")]
use crate::icons::WinMenuBitmaps;

/// Top-level native tray menu slot indices for macOS and Windows, with or without an extension
/// item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrayMenuLayout {
    pub toggle_pos: usize,
    pub show_pos: usize,
    pub convert_pos: usize,
    pub quick_convert_pos: usize,
    pub secure_input_help_pos: Option<usize>,
    pub first_separator_pos: usize,
    pub extension_item_pos: Option<usize>,
    pub extension_separator_pos: Option<usize>,
    pub exit_pos: usize,
    pub total_items: usize,
}

/// Pure menu-position arithmetic for both macOS (which includes the Secure Input item) and
/// Windows/Linux, with and without an extension item.
pub const fn tray_menu_layout(is_macos: bool, has_extension_menu: bool) -> TrayMenuLayout {
    let secure_input_help_pos = if is_macos { Some(4) } else { None };
    let first_separator_pos = if is_macos { 5 } else { 4 };
    let (extension_item_pos, extension_separator_pos, exit_pos) = if has_extension_menu {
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
        extension_item_pos,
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

fn new_extension_item(spec: &ExtensionMenu) -> IconMenuItem {
    IconMenuItem::with_id(
        extension_menu_id(spec.id),
        &spec.label,
        spec.enabled,
        None,
        None,
    )
}

struct ExtensionItemSlot {
    id: &'static str,
    item: IconMenuItem,
    separator: PredefinedMenuItem,
}

struct TrayIconSet {
    viet: Icon,
    eng: Icon,
    #[cfg(target_os = "macos")]
    viet_mono: Icon,
    #[cfg(target_os = "macos")]
    eng_mono: Icon,
    #[cfg(not(target_os = "macos"))]
    viet_mono_dark: Icon,
    #[cfg(not(target_os = "macos"))]
    eng_mono_dark: Icon,
    #[cfg(not(target_os = "macos"))]
    viet_mono_light: Icon,
    #[cfg(not(target_os = "macos"))]
    eng_mono_light: Icon,
}

impl TrayIconSet {
    fn normal() -> Self {
        Self {
            viet: icons::vn_tray_icon(),
            eng: icons::en_tray_icon(),
            #[cfg(target_os = "macos")]
            viet_mono: icons::vn_mono_tray_icon(),
            #[cfg(target_os = "macos")]
            eng_mono: icons::en_mono_tray_icon(),
            #[cfg(not(target_os = "macos"))]
            viet_mono_dark: icons::vn_mono_tray_icon_for_dark_bg(true),
            #[cfg(not(target_os = "macos"))]
            eng_mono_dark: icons::en_mono_tray_icon_for_dark_bg(true),
            #[cfg(not(target_os = "macos"))]
            viet_mono_light: icons::vn_mono_tray_icon_for_dark_bg(false),
            #[cfg(not(target_os = "macos"))]
            eng_mono_light: icons::en_mono_tray_icon_for_dark_bg(false),
        }
    }

    fn badged() -> Self {
        Self {
            viet: icons::vn_badged_tray_icon(),
            eng: icons::en_badged_tray_icon(),
            #[cfg(target_os = "macos")]
            viet_mono: icons::vn_mono_badged_tray_icon(),
            #[cfg(target_os = "macos")]
            eng_mono: icons::en_mono_badged_tray_icon(),
            #[cfg(not(target_os = "macos"))]
            viet_mono_dark: icons::vn_mono_badged_tray_icon_for_dark_bg(true),
            #[cfg(not(target_os = "macos"))]
            eng_mono_dark: icons::en_mono_badged_tray_icon_for_dark_bg(true),
            #[cfg(not(target_os = "macos"))]
            viet_mono_light: icons::vn_mono_badged_tray_icon_for_dark_bg(false),
            #[cfg(not(target_os = "macos"))]
            eng_mono_light: icons::en_mono_badged_tray_icon_for_dark_bg(false),
        }
    }

    fn select(&self, opts: &Options) -> Icon {
        #[cfg(target_os = "macos")]
        {
            match (opts.vietnamese, opts.monochrome_tray_icon) {
                (true, true) => self.viet_mono.clone(),
                (false, true) => self.eng_mono.clone(),
                (true, false) => self.viet.clone(),
                (false, false) => self.eng.clone(),
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let dark_tb = seamora_platform::conflicts::is_system_taskbar_dark();
            match (opts.vietnamese, opts.monochrome_tray_icon, dark_tb) {
                (true, true, true) => self.viet_mono_dark.clone(),
                (false, true, true) => self.eng_mono_dark.clone(),
                (true, true, false) => self.viet_mono_light.clone(),
                (false, true, false) => self.eng_mono_light.clone(),
                (true, false, _) => self.viet.clone(),
                (false, false, _) => self.eng.clone(),
            }
        }
    }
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
    normal_icons: TrayIconSet,
    badged_icons: TrayIconSet,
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
    ext_slot: Option<ExtensionItemSlot>,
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
        let normal_icons = TrayIconSet::normal();
        let badged_icons = TrayIconSet::badged();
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
            let item = new_extension_item(spec);
            let separator = PredefinedMenuItem::separator();
            menu.append(&item).map_err(|e| e.to_string())?;
            menu.append(&separator).map_err(|e| e.to_string())?;
            Some(ExtensionItemSlot {
                id: spec.id,
                item,
                separator,
            })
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

        let initial_icon = normal_icons.select(opts);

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
            normal_icons,
            badged_icons,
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
        ctrl.refresh_host_items(opts, hook_ok, permission, None, None, false, None, None);
        ctrl.sync_extension_switch();
        Ok((ctrl, ids))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn refresh(
        &mut self,
        opts: &Options,
        hook_ok: bool,
        permission: PermissionStatus,
        excluded_app: Option<&str>,
        active_encoding_override: Option<(&str, Charset)>,
        password_field_active: bool,
        elevation_app: Option<&str>,
        secure_input_blocker: Option<&SecureInputInfo>,
        extension_menu: Option<ExtensionMenu>,
    ) {
        self.refresh_host_items(
            opts,
            hook_ok,
            permission,
            excluded_app,
            active_encoding_override,
            password_field_active,
            elevation_app,
            secure_input_blocker,
        );
        self.refresh_extension_menu(extension_menu);
    }

    #[allow(clippy::too_many_arguments)]
    fn refresh_host_items(
        &mut self,
        opts: &Options,
        hook_ok: bool,
        permission: PermissionStatus,
        excluded_app: Option<&str>,
        active_encoding_override: Option<(&str, Charset)>,
        password_field_active: bool,
        elevation_app: Option<&str>,
        secure_input_blocker: Option<&SecureInputInfo>,
    ) {
        let en = opts.english_ui;
        let icon_set = if secure_input_blocker.is_some() {
            &self.badged_icons
        } else {
            &self.normal_icons
        };
        let icon = icon_set.select(opts);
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
        } else if password_field_active && opts.vietnamese {
            format!(
                " ({})",
                t(en, "tạm dừng: ô mật khẩu", "paused: password field")
            )
        } else if opts.vietnamese
            && let Some((app, charset)) = active_encoding_override
        {
            format!(" · {} ({app})", charset.display_name())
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
                let mut layout_mutated = false;
                if let Some(slot) = &mut self.ext_slot {
                    if slot.id == spec.id {
                        slot.item.set_text(&spec.label);
                        slot.item.set_enabled(spec.enabled);
                    } else {
                        let layout = tray_menu_layout(cfg!(target_os = "macos"), true);
                        let item = new_extension_item(spec);
                        let _ = self.menu.remove(&slot.item);
                        if let Some(item_pos) = layout.extension_item_pos {
                            let _ = self.menu.insert(&item, item_pos);
                        }
                        slot.id = spec.id;
                        slot.item = item;
                        layout_mutated = true;
                    }
                } else {
                    let layout = tray_menu_layout(cfg!(target_os = "macos"), true);
                    let item = new_extension_item(spec);
                    let separator = PredefinedMenuItem::separator();
                    if let (Some(item_pos), Some(sep_pos)) =
                        (layout.extension_item_pos, layout.extension_separator_pos)
                    {
                        let _ = self.menu.insert(&item, item_pos);
                        let _ = self.menu.insert(&separator, sep_pos);
                    }
                    self.ext_slot = Some(ExtensionItemSlot {
                        id: spec.id,
                        item,
                        separator,
                    });
                    layout_mutated = true;
                }
                #[cfg(target_os = "windows")]
                if layout_mutated {
                    self.sync_windows_exit_bitmap(true);
                }
                #[cfg(not(target_os = "windows"))]
                let _ = layout_mutated;
            }
            None => {
                if let Some(slot) = self.ext_slot.take() {
                    let _ = self.menu.remove(&slot.separator);
                    let _ = self.menu.remove(&slot.item);
                    #[cfg(target_os = "windows")]
                    self.sync_windows_exit_bitmap(false);
                }
            }
        }
        self.last_extension_menu = next;
        self.sync_extension_switch();
    }

    /// Draw the extension item's on/off state in the menu's icon column.
    fn sync_extension_switch(&self) {
        let (Some(slot), Some(spec)) = (&self.ext_slot, &self.last_extension_menu) else {
            return;
        };
        #[cfg(not(target_os = "windows"))]
        {
            if spec.checked {
                slot.item.set_icon(Some(self.menu_icons.switch_on.clone()));
            } else {
                set_menu_action_icon(&slot.item, self.menu_icons.switch_off.clone());
            }
            #[cfg(target_os = "macos")]
            {
                use tray_icon::menu::ContextMenu;
                // SAFETY: `self.menu` is a live `muda::Menu` used on the main thread and
                // `ns_menu()` returns its backing `NSMenu*`.
                unsafe {
                    seamora_platform::macos::dock::show_menu_item_images(self.menu.ns_menu());
                }
            }
        }
        #[cfg(target_os = "windows")]
        {
            let _ = slot;
            let bitmap = if spec.checked {
                &self.win_menu_bitmaps.switch_on
            } else {
                &self.win_menu_bitmaps.switch_off
            };
            if let Some(pos) = tray_menu_layout(false, true).extension_item_pos {
                // SAFETY: `self.win_hmenu` is a live `HMENU` owned by `self.menu`, `pos` is the
                // extension item's index, and `self.win_menu_bitmaps` outlives the menu.
                unsafe {
                    seamora_platform::windows::tray_menu::set_hmenu_item_bitmap(
                        self.win_hmenu,
                        pos as u32,
                        bitmap,
                    );
                }
            }
        }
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

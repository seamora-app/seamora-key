use std::ffi::c_void;

use objc2::runtime::NSObjectProtocol;
use objc2::{MainThreadMarker, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSMenu, NSWindowCollectionBehavior,
};

const NS_STATUS_WINDOW_LEVEL: isize = 25;
/// `NSMenuItemImageVisibilityVisible` (introduced in macOS 27.0 SDK).
const NS_MENU_ITEM_IMAGE_VISIBILITY_VISIBLE: isize = 1;

/// Switch macOS app presence between Dock/Cmd+Tab (`Regular`, when `show_in_dock` is true)
/// and menu-bar-only (`Accessory`, when `show_in_dock` is false).
/// Does nothing if already in the desired policy or called off the main thread.
pub fn set_activation_policy(show_in_dock: bool) {
    if let Some(mtm) = MainThreadMarker::new() {
        let app = NSApplication::sharedApplication(mtm);
        let desired = if show_in_dock {
            NSApplicationActivationPolicy::Regular
        } else {
            NSApplicationActivationPolicy::Accessory
        };
        if app.activationPolicy() != desired {
            app.setActivationPolicy(desired);
        }
    }
}

/// Bring `seamora-key` windows to the foreground when opened from the menu bar.
#[allow(deprecated)]
pub fn activate_app() {
    if let Some(mtm) = MainThreadMarker::new() {
        let app = NSApplication::sharedApplication(mtm);
        app.activateIgnoringOtherApps(true);
    }
}

/// Configure a transient V/E mode HUD window on macOS to be click-through, always-on-top above
/// full-screen apps, and excluded from Cmd+Tab/Mission Control cycling (P2.2).
pub fn configure_hud_window(title: &str) {
    if let Some(mtm) = MainThreadMarker::new() {
        let app = NSApplication::sharedApplication(mtm);
        for win in app.windows().iter() {
            if win.title().to_string() == title {
                win.setIgnoresMouseEvents(true);
                win.setLevel(NS_STATUS_WINDOW_LEVEL);
                win.setCollectionBehavior(
                    NSWindowCollectionBehavior::CanJoinAllSpaces
                        | NSWindowCollectionBehavior::Stationary
                        | NSWindowCollectionBehavior::IgnoresCycle,
                );
            }
        }
    }
}

/// On macOS 27+, AppKit defaults `NSMenuItem.preferredImageVisibility` to `.automatic` (0) and
/// hides menu item images unless `.visible` (1) is explicitly requested. Walk every item in the
/// given `NSMenu*` and request `.visible` when the selector exists (safe no-op on macOS 12–26).
///
/// # Safety
/// `ns_menu` must be null or point to a valid `NSMenu` instance on the main thread.
pub unsafe fn show_menu_item_images(ns_menu: *mut c_void) {
    if MainThreadMarker::new().is_none() || ns_menu.is_null() {
        return;
    }
    let menu = unsafe { &*ns_menu.cast::<NSMenu>() };
    apply_visible_images_recursive(menu);
}

fn apply_visible_images_recursive(menu: &NSMenu) {
    for item in menu.itemArray().iter() {
        if item.respondsToSelector(sel!(setPreferredImageVisibility:)) {
            let _: () = unsafe {
                msg_send![&item, setPreferredImageVisibility: NS_MENU_ITEM_IMAGE_VISIBILITY_VISIBLE]
            };
        }
        if let Some(sub) = item.submenu() {
            apply_visible_images_recursive(&sub);
        }
    }
}

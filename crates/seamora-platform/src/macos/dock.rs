use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSWindowCollectionBehavior};

const NS_STATUS_WINDOW_LEVEL: isize = 25;

/// Hide the Dock icon and Cmd+Tab entry when running as a macOS menu-bar accessory app.
/// Safe no-op if called off the main thread.
pub fn set_activation_policy_accessory() {
    if let Some(mtm) = MainThreadMarker::new() {
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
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

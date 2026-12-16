use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};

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

#![allow(unsafe_code)]

pub mod capture;
pub mod clipboard;
pub mod emit;
pub mod keymap;
pub mod system;
pub mod target;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn IsSecureEventInputEnabled() -> u8;
}

/// Returns `true` when macOS Secure Event Input is currently active (for example in password
/// fields, `sudo` prompts, or Keychain dialogs).
pub fn is_secure_event_input_enabled() -> bool {
    // SAFETY: `IsSecureEventInputEnabled` takes no arguments and is safe to call from any thread.
    unsafe { IsSecureEventInputEnabled() != 0 }
}

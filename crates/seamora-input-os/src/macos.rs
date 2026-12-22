#![allow(unsafe_code)]

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn IsSecureEventInputEnabled() -> u8;
}

/// Returns `true` when macOS Secure Event Input is currently active (for example in password
/// fields, `sudo` prompts, or Keychain dialogs).
pub fn is_secure_event_input_enabled() -> bool {
    unsafe { IsSecureEventInputEnabled() != 0 }
}

#![cfg(target_os = "macos")]

use seamora_platform::hook::processor::{LogicalKey, PunctKey};
use seamora_platform::macos::context::delivery_mode_for_bundle;
use seamora_platform::macos::keymap::{
    self, FLAG_ALPHA_SHIFT, FLAG_SHIFT, NX_DEVICELSHIFTKEYMASK, NX_DEVICERSHIFTKEYMASK,
};
use seamora_platform::traits::DeliveryMode;

#[test]
fn macos_ansi_keycode_mapping_covers_letters_digits_brackets_and_mods() {
    assert_eq!(keymap::map_keycode(0x00), LogicalKey::Letter(b'A'));
    assert_eq!(keymap::map_keycode(0x06), LogicalKey::Letter(b'Z'));
    assert_eq!(keymap::map_keycode(0x0D), LogicalKey::Letter(b'W'));
    assert_eq!(keymap::map_keycode(0x12), LogicalKey::Digit(b'1'));
    assert_eq!(keymap::map_keycode(0x1D), LogicalKey::Digit(b'0'));
    assert_eq!(keymap::map_keycode(0x52), LogicalKey::Digit(b'0'));
    assert_eq!(keymap::map_keycode(0x21), LogicalKey::LeftBracket);
    assert_eq!(keymap::map_keycode(0x1E), LogicalKey::RightBracket);
    assert_eq!(
        keymap::map_keycode(0x2F),
        LogicalKey::Punctuation(PunctKey::Period)
    );
    assert_eq!(
        keymap::map_keycode(0x2B),
        LogicalKey::Punctuation(PunctKey::Comma)
    );
    assert_eq!(keymap::map_keycode(0x24), LogicalKey::Enter);
    assert_eq!(keymap::map_keycode(0x30), LogicalKey::Tab);
    assert_eq!(keymap::map_keycode(0x35), LogicalKey::Escape);
    assert_eq!(keymap::map_keycode(0x31), LogicalKey::Space);
    assert_eq!(keymap::map_keycode(0x33), LogicalKey::Backspace);
    assert_eq!(keymap::map_keycode(0x38), LogicalKey::LShift);
    assert_eq!(keymap::map_keycode(0x3C), LogicalKey::RShift);
    assert_eq!(keymap::map_keycode(0x39), LogicalKey::CapsLock);
}

#[test]
fn macos_device_modifier_flags_distinguish_left_and_right_shift() {
    let left_only = FLAG_SHIFT | NX_DEVICELSHIFTKEYMASK;
    assert!(keymap::modifier_is_pressed(LogicalKey::LShift, left_only));
    assert!(!keymap::modifier_is_pressed(LogicalKey::RShift, left_only));

    let both = FLAG_SHIFT | NX_DEVICELSHIFTKEYMASK | NX_DEVICERSHIFTKEYMASK;
    assert!(keymap::modifier_is_pressed(LogicalKey::LShift, both));
    assert!(keymap::modifier_is_pressed(LogicalKey::RShift, both));

    assert!(keymap::modifier_is_pressed(
        LogicalKey::CapsLock,
        FLAG_ALPHA_SHIFT
    ));
    assert!(!keymap::modifier_is_pressed(LogicalKey::CapsLock, 0));
}

#[test]
fn text_carrier_keycode_avoids_held_and_trigger_keys() {
    // Nothing held and trigger is 'f' (0x03) -> defaults to 0x00.
    assert_eq!(keymap::choose_text_carrier_keycode(0x03, |_| false), 0x00);

    // Typing `laf` with rollover: 'a' (0x00) still held when 'f' (0x03) is pressed -> avoids 0x00, picks 'b' (0x0B).
    assert_eq!(
        keymap::choose_text_carrier_keycode(0x03, |k| k == 0x00 || k == 0x03),
        0x0B
    );

    // Typing `aa`: trigger itself is 0x00 -> avoids 0x00, picks 'b' (0x0B).
    assert_eq!(keymap::choose_text_carrier_keycode(0x00, |_| false), 0x0B);

    // Multi-key rollover (`baf` with 'b' + 'a' both held) -> skips 0x00 and 0x0B, picks 'v' (0x09).
    assert_eq!(
        keymap::choose_text_carrier_keycode(0x03, |k| k == 0x00 || k == 0x0B),
        0x09
    );

    // If every pool key is held, deterministically falls back to pool[0].
    assert_eq!(keymap::choose_text_carrier_keycode(0x03, |_| true), 0x00);
}

#[test]
fn delivery_mode_matches_browsers_and_keeps_safari_webapps_direct() {
    assert_eq!(
        delivery_mode_for_bundle(Some("com.google.Chrome")),
        DeliveryMode::GuardChar
    );
    assert_eq!(
        delivery_mode_for_bundle(Some("com.google.Chrome.beta")),
        DeliveryMode::GuardChar
    );
    assert_eq!(
        delivery_mode_for_bundle(Some("com.apple.Safari")),
        DeliveryMode::GuardChar
    );
    assert_eq!(
        delivery_mode_for_bundle(Some("com.apple.SafariTechnologyPreview")),
        DeliveryMode::GuardChar
    );
    assert_eq!(
        delivery_mode_for_bundle(Some(
            "com.apple.Safari.WebApp.A2D21A3A-38CE-4EFC-99F5-E614A50B0F88"
        )),
        DeliveryMode::Direct
    );
    assert_eq!(
        delivery_mode_for_bundle(Some("com.apple.Terminal")),
        DeliveryMode::Direct
    );
    assert_eq!(
        delivery_mode_for_bundle(Some("com.vng.zalo")),
        DeliveryMode::GuardChar
    );
    assert_eq!(
        delivery_mode_for_bundle(Some("notion.id")),
        DeliveryMode::GuardChar
    );
    assert_eq!(
        delivery_mode_for_bundle(Some("com.figma.Desktop")),
        DeliveryMode::GuardChar
    );
    assert_eq!(
        delivery_mode_for_bundle(Some("com.jetbrains.intellij")),
        DeliveryMode::GuardChar
    );
    assert_eq!(delivery_mode_for_bundle(None), DeliveryMode::Direct);

    // Per-app profile override and global always_use_clipboard priority
    use seamora_core::app_rules::AppDeliveryOverride;
    use seamora_core::settings::Options;
    use seamora_platform::macos::context::resolve_delivery_mode;

    let mut opts = Options::defaults();
    opts.always_use_clipboard = true;
    opts.app_profiles
        .set("com.apple.Terminal", AppDeliveryOverride::Direct);
    assert_eq!(
        resolve_delivery_mode(Some("com.apple.Terminal"), &opts),
        DeliveryMode::Direct
    );
    assert_eq!(
        resolve_delivery_mode(Some("com.google.Chrome"), &opts),
        DeliveryMode::Clipboard
    );
}

#[test]
fn keyboard_startup_leaves_other_agents_untouched() {
    use seamora_platform::macos::startup::MacOsStartup;
    let dir = std::env::temp_dir().join(format!("cakcak-startup-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let other = dir.join("app.seamora.key.plist");
    std::fs::write(&other, "unchanged").unwrap();
    let startup = MacOsStartup::default();
    let exe = "/Applications/CakCak.app/Contents/MacOS/CakCak";
    for enabled in [true, false] {
        startup.set_enabled_in(&dir, exe, enabled).unwrap();
        assert_eq!(startup.is_enabled_in(&dir), enabled);
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "unchanged");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn macos_input_os_adapters_preserve_markers_and_secure_input_api() {
    use seamora_platform::macos::context::is_secure_event_input_enabled;
    use seamora_platform::traits::{
        INJECTION_MARKER, KEYBOARD_INJECTION_MARKER, VOICE_INJECTION_MARKER,
    };

    assert_eq!(INJECTION_MARKER, KEYBOARD_INJECTION_MARKER);
    assert_eq!(
        INJECTION_MARKER,
        seamora_input_os::KEYBOARD_INJECTION_MARKER
    );
    assert_eq!(
        VOICE_INJECTION_MARKER,
        seamora_input_os::VOICE_INJECTION_MARKER
    );
    assert_ne!(INJECTION_MARKER, VOICE_INJECTION_MARKER);

    let _platform_secure: bool = is_secure_event_input_enabled();
    let _primitive_secure: bool = seamora_input_os::macos::is_secure_event_input_enabled();
}

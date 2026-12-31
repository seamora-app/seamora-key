//! Edition and privacy metadata helpers.
//!
//! The long-form product introduction, origin story, privacy policy, and open-source
//! attributions are hosted on the official website (`seamora_core::i18n::APP_WEBSITE`) and
//! linked directly from the control panel footer.

use seamora_core::i18n::t;

pub fn edition_label(extension_edition: Option<&'static str>) -> &'static str {
    extension_edition
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("Lite")
}

pub fn resolved_privacy_note(override_note: Option<String>, english: bool) -> String {
    override_note.unwrap_or_else(|| {
        t(
            english,
            "100% xử lý cục bộ (offline): không gửi dữ liệu qua mạng và không thu thập nội dung gõ phím.",
            "100% local and offline: no network requests and no keystroke collection.",
        )
        .to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edition_and_privacy_helpers_preserve_defaults_and_overrides() {
        assert_eq!(edition_label(None), "Lite");
        assert_eq!(edition_label(Some("   ")), "Lite");
        assert_eq!(edition_label(Some("Pro")), "Pro");
        assert!(resolved_privacy_note(None, true).contains("offline"));
        assert!(resolved_privacy_note(None, false).contains("offline"));
        assert_eq!(
            resolved_privacy_note(Some("Custom".to_string()), true),
            "Custom"
        );
    }
}

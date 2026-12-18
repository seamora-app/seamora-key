#![forbid(unsafe_code)]

use std::sync::Arc;

/// Product edition selected at compile time by the binary entry crate (`seamora-key` vs `seamora-key-pro`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Edition {
    /// Compact Vietnamese keyboard & encoding converter without voice dependencies or microphone permissions.
    #[default]
    Lite,
    /// Full edition extending Lite with the pluggable voice typing module (`seamora-voice`).
    Pro,
}

impl Edition {
    #[inline]
    pub const fn is_lite(self) -> bool {
        matches!(self, Self::Lite)
    }

    #[inline]
    pub const fn is_pro(self) -> bool {
        matches!(self, Self::Pro)
    }

    /// Binary / package / Windows Run value slug.
    #[inline]
    pub const fn binary_slug(self) -> &'static str {
        match self {
            Self::Lite => "seamora-key",
            Self::Pro => "seamora-key-pro",
        }
    }

    /// Sibling edition's binary / Windows Run value slug (used for clean autostart handoff).
    #[inline]
    pub const fn sibling_binary_slug(self) -> &'static str {
        match self {
            Self::Lite => "seamora-key-pro",
            Self::Pro => "seamora-key",
        }
    }

    /// Reverse-DNS macOS bundle identifier & LaunchAgent label.
    #[inline]
    pub const fn bundle_id(self) -> &'static str {
        match self {
            Self::Lite => "vn.key.seamora.app",
            Self::Pro => "vn.key.seamora.pro",
        }
    }

    /// Sibling edition's macOS bundle identifier & LaunchAgent label (used for clean autostart handoff).
    #[inline]
    pub const fn sibling_bundle_id(self) -> &'static str {
        match self {
            Self::Lite => "vn.key.seamora.pro",
            Self::Pro => "vn.key.seamora.app",
        }
    }

    /// Localized user-facing application name (`CacCac` / `Seamora Key` for Lite, `CacCac Pro` / `Seamora Key Pro` for Pro).
    #[inline]
    pub const fn display_name(self, english: bool) -> &'static str {
        match (self, english) {
            (Self::Lite, false) => "CacCac",
            (Self::Lite, true) => "Seamora Key",
            (Self::Pro, false) => "CacCac Pro",
            (Self::Pro, true) => "Seamora Key Pro",
        }
    }

    /// Short edition badge label.
    #[inline]
    pub const fn badge_label(self) -> &'static str {
        match self {
            Self::Lite => "Lite",
            Self::Pro => "Pro",
        }
    }
}

/// High-level runtime state of the voice input subsystem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VoiceStatus {
    /// Voice subsystem is not compiled into this edition (Lite) or disabled.
    #[default]
    Unavailable,
    /// Ready and waiting for activation.
    Idle,
    /// Actively capturing audio input.
    Listening,
    /// Finalizing recognized text.
    Processing,
    /// Recoverable error state (details sent via `VoiceEvent::Error`).
    Error,
}

/// OS microphone / audio permission state for Pro voice input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VoicePermissionStatus {
    /// Edition does not request microphone permissions (Lite).
    #[default]
    NotRequired,
    /// Microphone permission is granted (or not gated by the OS).
    Granted,
    /// User has not yet granted microphone permission.
    NeedsMicrophone,
    /// Microphone permission was explicitly denied in OS settings.
    Denied,
}

/// Asynchronous events pushed from a `VoiceController` implementation to the shared app loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceEvent {
    StatusChanged(VoiceStatus),
    PermissionChanged(VoicePermissionStatus),
    /// Recognized text ready to be injected into the active target application via `TextInjector`.
    TextReady(String),
    Error(String),
}

pub type VoiceEventSink = Arc<dyn Fn(VoiceEvent) + Send + Sync>;

/// Abstract port connecting the shared `seamora-app` shell to a pluggable voice engine.
///
/// Lite binds `NoopVoiceController` (zero overhead, zero extra dependencies).
/// Pro binds the concrete implementation from `seamora-voice`.
pub trait VoiceController: Send + Sync {
    /// True when a real Pro voice subsystem is present.
    fn is_available(&self) -> bool;

    /// Current high-level voice state.
    fn status(&self) -> VoiceStatus;

    /// Current OS microphone permission status.
    fn permission_status(&self) -> VoicePermissionStatus;

    /// Initialize background resources and attach the event sink.
    fn start(&self, sink: VoiceEventSink) -> Result<(), String>;

    /// Stop active listening/processing without tearing down the controller.
    fn stop(&self);

    /// Toggle between `Idle` and `Listening`.
    fn toggle_listening(&self) -> Result<(), String>;

    /// Cancel an in-progress utterance without committing text.
    fn cancel(&self);

    /// Reload Pro voice configuration from `voice.ini`.
    fn reload_config(&self) -> Result<(), String>;

    /// Release all resources cleanly during application exit.
    fn shutdown(&self);
}

/// Zero-sized no-op implementation used by the Lite edition (`seamora-key`).
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopVoiceController;

impl VoiceController for NoopVoiceController {
    fn is_available(&self) -> bool {
        false
    }

    fn status(&self) -> VoiceStatus {
        VoiceStatus::Unavailable
    }

    fn permission_status(&self) -> VoicePermissionStatus {
        VoicePermissionStatus::NotRequired
    }

    fn start(&self, _sink: VoiceEventSink) -> Result<(), String> {
        Ok(())
    }

    fn stop(&self) {}

    fn toggle_listening(&self) -> Result<(), String> {
        Err("Voice typing is not available in the Lite edition.".to_string())
    }

    fn cancel(&self) {}

    fn reload_config(&self) -> Result<(), String> {
        Ok(())
    }

    fn shutdown(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edition_metadata_is_distinct_and_symmetric() {
        assert!(Edition::Lite.is_lite());
        assert!(!Edition::Lite.is_pro());
        assert!(Edition::Pro.is_pro());
        assert!(!Edition::Pro.is_lite());

        assert_eq!(Edition::Lite.binary_slug(), "seamora-key");
        assert_eq!(Edition::Pro.binary_slug(), "seamora-key-pro");
        assert_eq!(
            Edition::Lite.sibling_binary_slug(),
            Edition::Pro.binary_slug()
        );
        assert_eq!(
            Edition::Pro.sibling_binary_slug(),
            Edition::Lite.binary_slug()
        );

        assert_eq!(Edition::Lite.bundle_id(), "vn.key.seamora.app");
        assert_eq!(Edition::Pro.bundle_id(), "vn.key.seamora.pro");
        assert_eq!(Edition::Lite.sibling_bundle_id(), Edition::Pro.bundle_id());
        assert_eq!(Edition::Pro.sibling_bundle_id(), Edition::Lite.bundle_id());

        assert_eq!(Edition::Lite.display_name(false), "CacCac");
        assert_eq!(Edition::Lite.display_name(true), "Seamora Key");
        assert_eq!(Edition::Pro.display_name(false), "CacCac Pro");
        assert_eq!(Edition::Pro.display_name(true), "Seamora Key Pro");
    }

    #[test]
    fn noop_voice_controller_is_unavailable_and_safe() {
        let ctrl = NoopVoiceController;
        assert!(!ctrl.is_available());
        assert_eq!(ctrl.status(), VoiceStatus::Unavailable);
        assert_eq!(ctrl.permission_status(), VoicePermissionStatus::NotRequired);
        assert!(ctrl.start(Arc::new(|_| {})).is_ok());
        assert!(ctrl.toggle_listening().is_err());
        assert!(ctrl.reload_config().is_ok());
        ctrl.cancel();
        ctrl.stop();
        ctrl.shutdown();
    }
}

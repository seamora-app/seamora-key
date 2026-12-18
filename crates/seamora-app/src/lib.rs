pub mod app;
mod icons;
mod tray;
mod ui;

use std::sync::Arc;

use seamora_core::hotkey::TargetOs;
use seamora_core::i18n::duplicate_instance_notice;
use seamora_platform::SingleInstanceGuard;
use seamora_voice_api::{Edition, NoopVoiceController, VoiceController};

/// Launch configuration injected by the thin edition binary (`seamora-key` Lite vs `seamora-key-pro` Pro).
pub struct AppConfig {
    pub edition: Edition,
    pub voice: Arc<dyn VoiceController>,
}

impl AppConfig {
    /// Lite edition configuration (`NoopVoiceController`, zero voice overhead).
    pub fn lite() -> Self {
        Self {
            edition: Edition::Lite,
            voice: Arc::new(NoopVoiceController),
        }
    }

    /// Pro edition configuration with a concrete `VoiceController` implementation from `seamora-voice`.
    pub fn pro(voice: Arc<dyn VoiceController>) -> Self {
        Self {
            edition: Edition::Pro,
            voice,
        }
    }
}

/// Entry point shared by both `seamora-key` (Lite) and `seamora-key-pro` (Pro) binaries.
/// Enforces a single active keyboard-hook instance across both editions on the same OS session.
pub fn run(config: AppConfig) -> iced::Result {
    let silent = std::env::args().any(|a| a == "--tray");
    let cli_portable = std::env::args().any(|a| a == "--portable");
    seamora_platform::paths::init_portable_mode(cli_portable);
    let dialog_title = format!(
        "{} / {}",
        config.edition.display_name(false),
        config.edition.display_name(true)
    );

    let guard = match SingleInstanceGuard::acquire() {
        Ok(Some(g)) => g,
        Ok(None) => {
            rfd::MessageDialog::new()
                .set_title(&dialog_title)
                .set_description(duplicate_instance_notice(TargetOs::current()))
                .set_level(rfd::MessageLevel::Info)
                .set_buttons(rfd::MessageButtons::Ok)
                .show();
            return Ok(());
        }
        Err(e) => {
            rfd::MessageDialog::new()
                .set_title(&dialog_title)
                .set_description(e.to_string())
                .set_level(rfd::MessageLevel::Error)
                .set_buttons(rfd::MessageButtons::Ok)
                .show();
            return Ok(());
        }
    };

    app::init_globals(silent, guard, config);

    iced::daemon(app::App::boot, app::App::update, app::App::view)
        .title(app::App::title)
        .theme(app::App::theme)
        .subscription(app::App::subscription)
        .default_font(ui::FONT_REGULAR)
        .run()
}

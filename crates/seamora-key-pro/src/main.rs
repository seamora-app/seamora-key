#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::Arc;

use seamora_app::AppConfig;
use seamora_platform::paths;
use seamora_voice::ProVoiceController;

fn main() -> iced::Result {
    let voice = Arc::new(ProVoiceController::new(
        paths::voice_config_path(),
        paths::voice_data_dir(),
    ));
    seamora_app::run(AppConfig::pro(voice))
}

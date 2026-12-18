#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use seamora_app::AppConfig;

fn main() -> iced::Result {
    seamora_app::run(AppConfig::lite())
}

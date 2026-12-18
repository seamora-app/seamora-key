#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod icons;
mod tray;
mod ui;

use seamora_core::hotkey::TargetOs;
use seamora_core::i18n::{APP_NAME, APP_NAME_VI, duplicate_instance_notice};
use seamora_platform::SingleInstanceGuard;

fn main() -> iced::Result {
    let silent = std::env::args().any(|a| a == "--tray");

    let guard = match SingleInstanceGuard::acquire() {
        Ok(Some(g)) => g,
        Ok(None) => {
            let title = format!("{APP_NAME_VI} / {APP_NAME}");
            rfd::MessageDialog::new()
                .set_title(&title)
                .set_description(duplicate_instance_notice(TargetOs::current()))
                .set_level(rfd::MessageLevel::Info)
                .set_buttons(rfd::MessageButtons::Ok)
                .show();
            return Ok(());
        }
        Err(e) => {
            let title = format!("{APP_NAME_VI} / {APP_NAME}");
            rfd::MessageDialog::new()
                .set_title(&title)
                .set_description(e.to_string())
                .set_level(rfd::MessageLevel::Error)
                .set_buttons(rfd::MessageButtons::Ok)
                .show();
            return Ok(());
        }
    };

    app::init_globals(silent, guard);

    iced::daemon(app::App::boot, app::App::update, app::App::view)
        .title(app::App::title)
        .theme(app::App::theme)
        .subscription(app::App::subscription)
        .default_font(ui::FONT_REGULAR)
        .run()
}

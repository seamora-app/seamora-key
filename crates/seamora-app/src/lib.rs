pub mod app;
pub mod extension;
mod icons;
mod tray;
pub mod ui;

use seamora_core::hotkey::TargetOs;
use seamora_core::i18n::duplicate_instance_notice;
use seamora_platform::SingleInstanceGuard;

use crate::extension::ExtensionFactory;

pub fn run() -> iced::Result {
    run_inner(None)
}

pub fn run_with(factory: ExtensionFactory) -> iced::Result {
    run_inner(Some(factory))
}

fn run_inner(factory: Option<ExtensionFactory>) -> iced::Result {
    let silent = std::env::args().any(|a| a == "--tray");
    let cli_portable = std::env::args().any(|a| a == "--portable");
    seamora_platform::paths::init_portable_mode(cli_portable);
    let dialog_title = seamora_core::i18n::APP_NAME;

    let guard = match SingleInstanceGuard::acquire() {
        Ok(Some(g)) => g,
        Ok(None) => {
            rfd::MessageDialog::new()
                .set_title(dialog_title)
                .set_description(duplicate_instance_notice(TargetOs::current()))
                .set_level(rfd::MessageLevel::Info)
                .set_buttons(rfd::MessageButtons::Ok)
                .show();
            return Ok(());
        }
        Err(e) => {
            rfd::MessageDialog::new()
                .set_title(dialog_title)
                .set_description(e.to_string())
                .set_level(rfd::MessageLevel::Error)
                .set_buttons(rfd::MessageButtons::Ok)
                .show();
            return Ok(());
        }
    };

    app::init_globals(silent, guard, factory);

    iced::daemon(app::App::boot, app::App::update, app::App::view)
        .title(app::App::title)
        .theme(app::App::theme)
        .subscription(app::App::subscription)
        .default_font(ui::FONT_REGULAR)
        .run()
}

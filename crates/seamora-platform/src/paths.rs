use std::path::PathBuf;

use seamora_core::i18n::PRODUCT_NAME;

/// Platform-appropriate user configuration directory for `seamora-key`.
/// - Windows: `%LOCALAPPDATA%\seamora-key`
/// - macOS:   `~/Library/Application Support/seamora-key`
/// - Other:   `~/.config/seamora-key`
pub fn config_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA")
            && !local.is_empty()
        {
            return PathBuf::from(local).join(PRODUCT_NAME);
        }
        if let Ok(profile) = std::env::var("USERPROFILE")
            && !profile.is_empty()
        {
            return PathBuf::from(profile)
                .join("AppData")
                .join("Local")
                .join(PRODUCT_NAME);
        }
        PathBuf::from(PRODUCT_NAME)
    }

    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME")
            && !home.is_empty()
        {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join(PRODUCT_NAME);
        }
        PathBuf::from(PRODUCT_NAME)
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
            && !xdg.is_empty()
        {
            return PathBuf::from(xdg).join(PRODUCT_NAME);
        }
        if let Ok(home) = std::env::var("HOME")
            && !home.is_empty()
        {
            return PathBuf::from(home).join(".config").join(PRODUCT_NAME);
        }
        PathBuf::from(PRODUCT_NAME)
    }
}

pub fn settings_path() -> PathBuf {
    config_dir().join("settings.ini")
}

pub fn shortcuts_path() -> PathBuf {
    config_dir().join("shortcuts.ini")
}

pub fn hook_log_path() -> PathBuf {
    config_dir().join("hook.log")
}

pub fn lock_file_path() -> PathBuf {
    config_dir().join(format!("{PRODUCT_NAME}.lock"))
}

/// Separate INI configuration file owned exclusively by the Pro voice module so Lite
/// never reads, parses, or overwrites Pro voice settings when saving `settings.ini`.
pub fn voice_config_path() -> PathBuf {
    config_dir().join("voice.ini")
}

/// Dedicated subdirectory under the shared config directory for Pro voice runtime data/cache.
pub fn voice_data_dir() -> PathBuf {
    config_dir().join("voice")
}

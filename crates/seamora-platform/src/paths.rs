use std::path::PathBuf;
use std::sync::OnceLock;

use seamora_core::i18n::PRODUCT_NAME;

static PORTABLE_DIR: OnceLock<Option<PathBuf>> = OnceLock::new();

/// Initialize Portable Mode detection (P2.1).
/// Activates when `--portable` is passed or `seamora-key.portable` exists next to the executable,
/// redirecting all INI files and logs to `<exe_dir>/config/`.
pub fn init_portable_mode(cli_portable: bool) -> bool {
    PORTABLE_DIR
        .get_or_init(|| {
            let exe = std::env::current_exe().ok()?;
            let dir = exe.parent()?;
            let marker = dir.join("seamora-key.portable");
            if cli_portable || marker.exists() {
                Some(dir.join("config"))
            } else {
                None
            }
        })
        .is_some()
}

/// Returns `true` when running in Portable Mode (`<exe_dir>/config/`).
pub fn is_portable_mode() -> bool {
    PORTABLE_DIR.get().and_then(|opt| opt.as_ref()).is_some()
}

/// Platform-appropriate user configuration directory for `seamora-key`.
/// - Portable mode: `<exe_dir>/config`
/// - Windows: `%LOCALAPPDATA%\seamora-key`
/// - macOS:   `~/Library/Application Support/seamora-key`
/// - Other:   `~/.config/seamora-key`
pub fn config_dir() -> PathBuf {
    if let Some(Some(portable)) = PORTABLE_DIR.get() {
        return portable.clone();
    }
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

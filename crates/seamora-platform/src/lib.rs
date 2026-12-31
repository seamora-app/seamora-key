pub mod apps;
pub mod clipboard;
pub mod clipboard_chain;
pub mod conflicts;
pub mod hook;
pub mod hotkey;
pub mod logger;
pub mod paths;
pub mod time;
pub mod traits;
pub mod voice;

#[cfg(target_os = "macos")]
pub mod macos;

#[cfg(target_os = "windows")]
pub mod windows;

use std::io;
use std::sync::Arc;

use seamora_core::hotkey::{HotkeySpec, TargetOs};
use seamora_core::os_hotkeys::{HotkeyAdvice, MacOsHotkeys, WindowsHotkeys};
use seamora_core::settings::{SettingsStore, StartupAdapter};
use seamora_input_os::hook_port::VoiceHookPort;

use crate::traits::{HookEventSink, PermissionStatus, SecureInputInfo};

/// Cross-platform single-instance lock guard.
pub struct SingleInstanceGuard {
    #[cfg(target_os = "macos")]
    _inner: macos::instance::SingleInstanceGuard,
    #[cfg(target_os = "windows")]
    _inner: windows::instance::SingleInstanceGuard,
}

impl SingleInstanceGuard {
    pub fn acquire() -> io::Result<Option<Self>> {
        #[cfg(target_os = "macos")]
        {
            Ok(
                macos::instance::SingleInstanceGuard::acquire()?
                    .map(|inner| Self { _inner: inner }),
            )
        }
        #[cfg(target_os = "windows")]
        {
            Ok(windows::instance::SingleInstanceGuard::acquire()?
                .map(|inner| Self { _inner: inner }))
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            Ok(Some(Self {}))
        }
    }
}

/// Platform startup registration adapter for the current OS.
pub fn platform_startup() -> Arc<dyn StartupAdapter> {
    #[cfg(target_os = "macos")]
    {
        Arc::new(macos::startup::MacOsStartup::default())
    }
    #[cfg(target_os = "windows")]
    {
        Arc::new(windows::startup::WindowsStartup::default())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Arc::new(seamora_core::settings::MemoryStartupAdapter::new(false))
    }
}

/// Check OS-specific hotkey conflicts for the current platform.
pub fn check_hotkey_conflicts(spec: HotkeySpec) -> HotkeyAdvice {
    match TargetOs::current() {
        TargetOs::MacOs => MacOsHotkeys::check(spec),
        TargetOs::Windows => {
            #[cfg(target_os = "windows")]
            let ed = windows::edition::current_windows_edition();
            #[cfg(not(target_os = "windows"))]
            let ed = seamora_core::os_hotkeys::WindowsEdition::Windows11;
            WindowsHotkeys::check(spec, ed)
        }
    }
}

/// Check input interception permission state (always `Granted` on Windows).
pub fn check_permissions() -> PermissionStatus {
    #[cfg(target_os = "macos")]
    {
        macos::permissions::check_permissions()
    }
    #[cfg(not(target_os = "macos"))]
    {
        PermissionStatus::Granted
    }
}

pub fn open_accessibility_settings() {
    #[cfg(target_os = "macos")]
    {
        macos::permissions::open_accessibility_settings();
    }
}

/// Open an external `https://` or `mailto:` URL with the OS default handler.
pub fn open_external_url(url: &str) {
    if !(url.starts_with("https://") || url.starts_with("mailto:")) {
        return;
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
}

pub fn prompt_accessibility_permission() -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::permissions::prompt_accessibility_permission()
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

/// Returns `true` when the current process runs with Administrator privileges (Windows only;
/// returns `false` on macOS/other platforms).
pub fn is_process_elevated() -> bool {
    #[cfg(target_os = "windows")]
    {
        windows::elevation::is_process_elevated()
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

/// Relaunch the current binary with Windows UAC Administrator elevation (`ShellExecuteW` `"runas"`).
/// Returns an unsupported error on non-Windows platforms.
pub fn restart_as_admin(tray_mode: bool) -> io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        windows::elevation::restart_as_admin(tray_mode)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = tray_mode;
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Administrator relaunch is only supported on Windows.",
        ))
    }
}

/// Configure platform dock/background behavior and sleep/wake observers on the main UI thread.
pub fn configure_background_app_on_main_thread() {
    #[cfg(target_os = "macos")]
    {
        macos::dock::set_activation_policy(false);
        macos::hook::register_wake_observers_on_main_thread();
    }
}

/// Register an immediate macOS frontmost-application switch callback on the main UI thread so
/// Excluded Apps, DeliveryMode, and Smart Switch update without waiting for the 250 ms poll.
pub fn register_macos_app_activate_callback(cb: Arc<dyn Fn() + Send + Sync>) {
    #[cfg(target_os = "macos")]
    {
        macos::hook::register_app_activate_callback(cb);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = cb;
    }
}

/// Show the app in the macOS Dock and Cmd+Tab (`show_in_dock = true`) or return to a
/// menu-bar-only accessory (`show_in_dock = false`). Main thread only; no-op on other OSes.
pub fn set_dock_presence_on_main_thread(show_in_dock: bool) {
    #[cfg(target_os = "macos")]
    {
        macos::dock::set_activation_policy(show_in_dock);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = show_in_dock;
    }
}

/// Configure a transient V/E mode HUD window to be click-through and non-activating (P2.2).
pub fn configure_hud_window_on_main_thread(title: &str) {
    #[cfg(target_os = "macos")]
    {
        macos::dock::configure_hud_window(title);
    }
    #[cfg(target_os = "windows")]
    {
        windows::window::configure_hud_window(title);
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = title;
    }
}

/// Bring app windows forward when opened from the system tray / menu bar.
pub fn activate_app_on_main_thread() {
    #[cfg(target_os = "macos")]
    {
        macos::dock::activate_app();
    }
    #[cfg(target_os = "windows")]
    {
        windows::window::activate_app();
    }
}

/// Cross-platform background input hook handle.
pub struct PlatformInputHook {
    #[cfg(target_os = "macos")]
    hook: macos::hook::MacOsInputHook,
    #[cfg(target_os = "macos")]
    app_ctx: Arc<macos::context::MacOsContextCache>,
    #[cfg(target_os = "macos")]
    settings: Arc<SettingsStore>,
    #[cfg(target_os = "windows")]
    hook: windows::hook::WindowsInputHook,
}

impl PlatformInputHook {
    pub fn start(
        settings: Arc<SettingsStore>,
        sink: HookEventSink,
        voice: Option<Arc<dyn VoiceHookPort>>,
    ) -> Result<Self, String> {
        #[cfg(target_os = "macos")]
        {
            let app_ctx = Arc::new(macos::context::MacOsContextCache::new());
            let _ = app_ctx.refresh_on_main_thread(&settings);
            let hook = macos::hook::MacOsInputHook::start(
                Arc::clone(&settings),
                Arc::clone(&app_ctx),
                sink,
                voice,
            );
            Ok(Self {
                hook,
                app_ctx,
                settings,
            })
        }
        #[cfg(target_os = "windows")]
        {
            let hook = windows::hook::WindowsInputHook::start(settings, sink, voice)?;
            Ok(Self { hook })
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            let _ = (settings, sink, voice);
            Err("Unsupported platform".to_string())
        }
    }

    /// Refresh frontmost app / input source / Secure Input cache and verify tap health on the main UI thread (macOS).
    /// Returns `Some((app_id, excluded, mode_changed, secure_input_blocker))` whenever state changes.
    pub fn refresh_context_on_main_thread(
        &self,
    ) -> Option<(String, bool, bool, Option<SecureInputInfo>)> {
        #[cfg(target_os = "macos")]
        {
            self.hook.verify_tap_alive();
            self.app_ctx
                .refresh_on_main_thread(&self.settings)
                .map(|sw| {
                    (
                        sw.app_id,
                        sw.excluded,
                        sw.mode_changed,
                        sw.secure_input_blocker,
                    )
                })
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    }

    /// Most recent non-seamora-key application identifier (`bundle_id` on macOS, `name.exe` on Windows).
    pub fn last_external_app_id(&self) -> Option<String> {
        #[cfg(target_os = "macos")]
        {
            self.app_ctx.last_external_app_id()
        }
        #[cfg(target_os = "windows")]
        {
            self.hook.last_external_app_id()
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            None
        }
    }

    /// Shared pre-paste / voice word-reset signal observed by the active platform hook before
    /// processing the next real keystroke.
    pub fn voice_reset_signal(&self) -> Arc<seamora_input_os::VoiceResetSignal> {
        #[cfg(target_os = "macos")]
        {
            self.hook.voice_reset_signal()
        }
        #[cfg(target_os = "windows")]
        {
            self.hook.voice_reset_signal()
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            Arc::new(seamora_input_os::VoiceResetSignal::new())
        }
    }

    /// Arm an explicit pre-paste word reset before voice text emission or clipboard paste so
    /// CakCak calls `reset_word()` before the next real keystroke even if paste bypasses the hook.
    pub fn request_voice_word_reset(&self) {
        #[cfg(target_os = "macos")]
        {
            self.hook.request_voice_word_reset();
        }
        #[cfg(target_os = "windows")]
        {
            self.hook.request_voice_word_reset();
        }
    }
}

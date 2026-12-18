use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use seamora_core::i18n::BUNDLE_ID;
use seamora_core::settings::StartupAdapter;

/// Manages Current-User Login Startup on macOS via `~/Library/LaunchAgents/<label>.plist`,
/// optionally removing the sibling edition's LaunchAgent when enabling so Lite & Pro never both autostart.
#[derive(Debug, Clone, Copy)]
pub struct MacOsStartup {
    label: &'static str,
    sibling_label: Option<&'static str>,
}

impl Default for MacOsStartup {
    fn default() -> Self {
        Self {
            label: BUNDLE_ID,
            sibling_label: None,
        }
    }
}

impl MacOsStartup {
    pub const fn for_edition(label: &'static str, sibling_label: &'static str) -> Self {
        Self {
            label,
            sibling_label: Some(sibling_label),
        }
    }

    pub fn launch_agents_dir() -> io::Result<PathBuf> {
        let home = std::env::var("HOME")
            .map_err(|_| io::Error::new(io::ErrorKind::NotFound, "HOME not set"))?;
        Ok(PathBuf::from(home).join("Library").join("LaunchAgents"))
    }

    pub fn plist_path() -> io::Result<PathBuf> {
        Ok(Self::launch_agents_dir()?.join(format!("{BUNDLE_ID}.plist")))
    }

    fn plist_path_in(dir: &Path, label: &str) -> PathBuf {
        dir.join(format!("{label}.plist"))
    }

    fn xml_escape(s: &str) -> String {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
            .replace('\'', "&apos;")
    }

    fn build_plist(label: &str, exe_path: &str) -> String {
        let escaped_label = Self::xml_escape(label);
        let escaped_exe = Self::xml_escape(exe_path);
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>{escaped_label}</string>
	<key>ProgramArguments</key>
	<array>
		<string>{escaped_exe}</string>
		<string>--tray</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
	<key>KeepAlive</key>
	<false/>
</dict>
</plist>
"#
        )
    }

    fn remove_if_exists(path: &Path) -> io::Result<()> {
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }

    pub fn is_enabled_in(&self, dir: &Path) -> bool {
        Self::plist_path_in(dir, self.label).exists()
    }

    pub fn set_enabled_in(&self, dir: &Path, exe_path: &str, enabled: bool) -> io::Result<()> {
        let path = Self::plist_path_in(dir, self.label);
        if !enabled {
            return Self::remove_if_exists(&path);
        }
        fs::create_dir_all(dir)?;
        let content = Self::build_plist(self.label, exe_path);
        let needs_write = match fs::read_to_string(&path) {
            Ok(existing) => existing != content,
            Err(_) => true,
        };
        if needs_write {
            let tmp = path.with_extension("plist.tmp");
            fs::write(&tmp, content.as_bytes())?;
            let res = fs::rename(&tmp, &path);
            if res.is_err() {
                let _ = fs::remove_file(&tmp);
                return res;
            }
        }
        if let Some(sibling) = self.sibling_label {
            let _ = Self::remove_if_exists(&Self::plist_path_in(dir, sibling));
        }
        Ok(())
    }
}

impl StartupAdapter for MacOsStartup {
    fn is_enabled(&self) -> bool {
        Self::launch_agents_dir().is_ok_and(|dir| self.is_enabled_in(&dir))
    }

    fn set_enabled(&self, enabled: bool) -> io::Result<()> {
        let dir = Self::launch_agents_dir()?;
        let exe = if enabled {
            std::env::current_exe()?.to_string_lossy().into_owned()
        } else {
            String::new()
        };
        self.set_enabled_in(&dir, &exe, enabled)
    }
}

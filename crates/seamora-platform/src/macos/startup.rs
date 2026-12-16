use std::fs;
use std::io;
use std::path::PathBuf;

use seamora_core::i18n::BUNDLE_ID;
use seamora_core::settings::StartupAdapter;

/// Manages Current-User Login Startup on macOS via `~/Library/LaunchAgents/vn.key.seamora.app.plist`.
#[derive(Debug, Default)]
pub struct MacOsStartup;

impl MacOsStartup {
    pub fn plist_path() -> io::Result<PathBuf> {
        let home = std::env::var("HOME")
            .map_err(|_| io::Error::new(io::ErrorKind::NotFound, "HOME not set"))?;
        Ok(PathBuf::from(home)
            .join("Library")
            .join("LaunchAgents")
            .join(format!("{BUNDLE_ID}.plist")))
    }

    fn xml_escape(s: &str) -> String {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
            .replace('\'', "&apos;")
    }

    fn build_plist(exe_path: &str) -> String {
        let escaped = Self::xml_escape(exe_path);
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>{BUNDLE_ID}</string>
	<key>ProgramArguments</key>
	<array>
		<string>{escaped}</string>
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
}

impl StartupAdapter for MacOsStartup {
    fn is_enabled(&self) -> bool {
        Self::plist_path().is_ok_and(|p| p.exists())
    }

    fn set_enabled(&self, enabled: bool) -> io::Result<()> {
        let path = Self::plist_path()?;
        if !enabled {
            match fs::remove_file(&path) {
                Ok(()) => return Ok(()),
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
                Err(e) => return Err(e),
            }
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let exe = std::env::current_exe()?;
        let content = Self::build_plist(&exe.to_string_lossy());
        if let Ok(existing) = fs::read_to_string(&path)
            && existing == content
        {
            return Ok(());
        }
        let tmp = path.with_extension("plist.tmp");
        fs::write(&tmp, content.as_bytes())?;
        let res = fs::rename(&tmp, &path);
        if res.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        res
    }
}

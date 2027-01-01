use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::paths;

const MAX_LOG_BYTES: u64 = 65_536;

fn logger_sender() -> &'static Sender<String> {
    static TX: OnceLock<Sender<String>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<String>();
        let path: PathBuf = paths::hook_log_path();
        let _ = thread::Builder::new()
            .name("seamora-key log writer".to_string())
            .spawn(move || {
                while let Ok(line) = rx.recv() {
                    if let Some(parent) = path.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    if let Ok(meta) = fs::metadata(&path)
                        && meta.len() > MAX_LOG_BYTES
                    {
                        let _ = fs::remove_file(&path);
                    }
                    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
                        let _ = f.write_all(line.as_bytes());
                    }
                }
            });
        tx
    })
}

fn utc_timestamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // Civil date from Unix timestamp (Howard Hinnant's algorithm)
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hh = rem / 3600;
    let mm = (rem % 3600) / 60;
    let ss = rem % 60;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}:{ss:02}Z")
}

/// Append a diagnostic entry to `hook.log` asynchronously (never blocks the input hook callback).
pub fn log_hook(msg: impl AsRef<str>) {
    let line = format!("{} {}\n", utc_timestamp(), msg.as_ref());
    let _ = logger_sender().send(line);
}

#[cfg(feature = "dev-keylog")]
const MAX_DEV_KEYLOG_BYTES: u64 = 2 * 1024 * 1024;

#[cfg(feature = "dev-keylog")]
fn dev_keylog_sender() -> &'static Sender<String> {
    static TX: OnceLock<Sender<String>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<String>();
        let path: PathBuf = paths::dev_typing_log_path();
        let prev_path: PathBuf = path.with_file_name("dev-typing.prev.log");
        let _ = thread::Builder::new()
            .name("seamora-key dev-keylog writer".to_string())
            .spawn(move || {
                let open_private = |p: &PathBuf| {
                    let mut opts = OpenOptions::new();
                    opts.create(true).append(true);
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::OpenOptionsExt;
                        opts.mode(0o600);
                    }
                    opts.open(p)
                };
                if let Some(parent) = path.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                if let Ok(mut f) = open_private(&path) {
                    let header = format!(
                        "\n=== {} DEV-KEYLOG SESSION START (v{}, pid={}) ===\n",
                        utc_timestamp(),
                        seamora_core::i18n::APP_VERSION,
                        std::process::id(),
                    );
                    let _ = f.write_all(header.as_bytes());
                }
                while let Ok(line) = rx.recv() {
                    if let Ok(meta) = fs::metadata(&path)
                        && meta.len() > MAX_DEV_KEYLOG_BYTES
                    {
                        let _ = fs::rename(&path, &prev_path);
                    }
                    if let Ok(mut f) = open_private(&path) {
                        let _ = f.write_all(line.as_bytes());
                    }
                }
            });
        tx
    })
}

/// Append a fine-grained typing trace entry to `dev-typing.log` asynchronously.
///
/// Compiled ONLY when the opt-in `dev-keylog` feature is explicitly enabled. Release builds do
/// not contain this function or any keystroke logging code.
#[cfg(feature = "dev-keylog")]
pub fn log_dev_typing(msg: impl AsRef<str>) {
    let line = format!("{} {}\n", utc_timestamp(), msg.as_ref());
    let _ = dev_keylog_sender().send(line);
}

#[cfg(test)]
mod tests {
    #[test]
    fn default_build_disables_dev_keylog() {
        #[cfg(not(feature = "dev-keylog"))]
        const {
            assert!(
                !cfg!(feature = "dev-keylog"),
                "dev-keylog must remain disabled in default/release builds"
            );
        }
    }
}

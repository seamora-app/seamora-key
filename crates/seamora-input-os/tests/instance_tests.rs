//! Hermetic tests for single-instance locking and main loop behavior.

use std::time::{Duration, Instant};

use seamora_input_os::instance::InstanceLock;
use seamora_input_os::main_loop::run_main_loop;

#[test]
fn second_acquire_is_none_and_released_on_drop() {
    let name = "seamora-test-instance-lock";

    let first = InstanceLock::acquire(name)
        .expect("first acquire should succeed")
        .expect("first acquire should hold lock");

    let second = InstanceLock::acquire(name).expect("second acquire should not error");
    assert!(second.is_none(), "second acquire must return None");

    drop(first);

    let third = InstanceLock::acquire(name)
        .expect("acquire after drop should succeed")
        .expect("lock must be released on drop");
    drop(third);
}

#[test]
fn invalid_lock_names_are_rejected() {
    for bad in ["", ".", "..", "a/b", "a\\b", "a\0b", "has space"] {
        assert!(
            InstanceLock::acquire(bad).is_err(),
            "invalid name should be rejected"
        );
    }
}

#[test]
fn main_loop_ticks_and_stops_promptly_when_tick_returns_false() {
    let mut ticks = 0u32;
    let started = Instant::now();
    run_main_loop(Duration::from_millis(15), || {
        ticks += 1;
        ticks < 3
    });
    assert_eq!(ticks, 3);
    let elapsed = started.elapsed();
    assert!(
        elapsed >= Duration::from_millis(20),
        "loop should wait between ticks instead of busy-spinning: {elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_millis(500),
        "loop should stop promptly when tick returns false: {elapsed:?}"
    );
}

#[cfg(target_os = "macos")]
mod macos_tests {
    use std::fs;
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use seamora_input_os::instance::InstanceLock;

    static DIR_SEQ: AtomicU64 = AtomicU64::new(1);

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(tag: &str) -> Self {
            let seq = DIR_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!("smk-lck-{tag}-{seq}"));
            let _ = fs::remove_dir_all(&path);
            Self(path)
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn macos_lock_creates_0600_file_in_0700_dir_and_rejects_symlinks() {
        let dir = TempDirGuard::new("perm");
        let first = InstanceLock::acquire_in_dir(&dir.0, "host")
            .expect("acquire in private dir should succeed")
            .expect("first acquire should hold lock");

        let dir_meta = fs::symlink_metadata(&dir.0).expect("dir exists");
        assert_eq!(dir_meta.mode() & 0o777, 0o700);

        let lock_path = dir.0.join("host.lock");
        let file_meta = fs::symlink_metadata(&lock_path).expect("lock file exists");
        assert_eq!(file_meta.mode() & 0o777, 0o600);

        assert!(
            InstanceLock::acquire_in_dir(&dir.0, "host")
                .expect("second acquire should not error")
                .is_none()
        );
        drop(first);

        assert!(
            InstanceLock::acquire_in_dir(&dir.0, "host")
                .expect("acquire after drop should succeed")
                .is_some()
        );

        // Symlinked lock file must be refused by O_NOFOLLOW.
        let target = dir.0.join("real.txt");
        fs::write(&target, b"").expect("create target");
        let link = dir.0.join("sym.lock");
        symlink(&target, &link).expect("create symlink");
        assert!(InstanceLock::acquire_in_dir(&dir.0, "sym").is_err());

        // Directory with loose permissions must be refused.
        let bad_dir = TempDirGuard::new("badmode");
        fs::create_dir(&bad_dir.0).expect("mkdir");
        fs::set_permissions(&bad_dir.0, fs::Permissions::from_mode(0o755)).expect("chmod");
        assert!(InstanceLock::acquire_in_dir(&bad_dir.0, "host").is_err());
    }
}

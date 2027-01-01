//! Hermetic tests for single-instance locking and main loop behavior.

use std::time::{Duration, Instant};

use seamora_input_os::instance::{
    HotkeyLeaseError, InstanceLock, VoiceHotkeyLease, sanitize_hotkey_lease_name,
};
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

#[test]
fn voice_hotkey_lease_detects_conflict_releases_on_drop_and_allows_distinct_hotkeys() {
    assert_eq!(
        sanitize_hotkey_lease_name("ctrl+alt+space"),
        Ok("ctrl-alt-space".to_string())
    );
    assert_eq!(
        sanitize_hotkey_lease_name("Right_Alt"),
        Ok("right_alt".to_string())
    );
    for bad in [
        "",
        ".",
        "..",
        "+space",
        "ctrl+",
        "ctrl++space",
        "a/b",
        "a b",
    ] {
        assert_eq!(
            VoiceHotkeyLease::try_acquire(bad).unwrap_err(),
            HotkeyLeaseError::InvalidHotkey,
            "expected InvalidHotkey for {bad:?}"
        );
    }

    let hk_a = format!("ctrl+shift+f19+pid{}", std::process::id());
    let hk_b = format!("ctrl+alt+f20+pid{}", std::process::id());

    // 1. Acquire hk_a; second acquire on hk_a MUST return Conflict.
    let lease_a1 = VoiceHotkeyLease::try_acquire(&hk_a).expect("first lease acquire");
    assert!(lease_a1.lease_key().starts_with("ctrl-shift-f19-pid"));

    let conflict = VoiceHotkeyLease::try_acquire(&hk_a).unwrap_err();
    assert_eq!(conflict, HotkeyLeaseError::Conflict);

    // 2. Distinct hotkey hk_b acquires simultaneously without conflict.
    let lease_b = VoiceHotkeyLease::try_acquire(&hk_b).expect("distinct hotkey lease acquire");
    assert!(lease_b.lease_key().starts_with("ctrl-alt-f20-pid"));

    // 3. Dropping lease_a1 immediately frees hk_a for re-acquisition.
    drop(lease_a1);
    let lease_a2 = VoiceHotkeyLease::try_acquire(&hk_a).expect("re-acquire after drop");
    drop(lease_a2);
    drop(lease_b);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_voice_hotkey_lease_enforces_0700_0600_and_rejects_symlinks() {
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};

    let dir = std::env::temp_dir().join(format!("smk-hk-lease-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);

    let l1 = VoiceHotkeyLease::try_acquire_in_dir(&dir, "ctrl+alt+space").expect("acquire l1");
    assert_eq!(
        VoiceHotkeyLease::try_acquire_in_dir(&dir, "ctrl+alt+space").unwrap_err(),
        HotkeyLeaseError::Conflict
    );

    let dir_mode = fs::symlink_metadata(&dir).unwrap().permissions().mode() & 0o777;
    assert_eq!(dir_mode, 0o700);
    let file_mode = fs::symlink_metadata(dir.join("ctrl-alt-space.lease"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(file_mode, 0o600);

    let real = dir.join("target.txt");
    fs::write(&real, b"").unwrap();
    symlink(&real, dir.join("right_alt.lease")).unwrap();
    assert!(matches!(
        VoiceHotkeyLease::try_acquire_in_dir(&dir, "right_alt"),
        Err(HotkeyLeaseError::Io(_))
    ));

    drop(l1);
    let _l2 = VoiceHotkeyLease::try_acquire_in_dir(&dir, "ctrl+alt+space")
        .expect("re-acquire after drop");
    let _ = fs::remove_dir_all(&dir);
}

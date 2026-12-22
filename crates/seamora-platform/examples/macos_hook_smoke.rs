#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("This smoke test is macOS-only.");
}

#[cfg(target_os = "macos")]
fn main() {
    use std::sync::Arc;
    use std::time::Duration;

    use seamora_core::settings::{MemoryStartupAdapter, SettingsStore};
    use seamora_platform::macos::context::MacOsContextCache;
    use seamora_platform::macos::hook::MacOsInputHook;
    use seamora_platform::macos::permissions;

    println!("seamora-key macOS hook smoke test");
    println!("Permissions: {:?}", permissions::check_permissions());

    let tmp = std::env::temp_dir().join("seamora-key-smoke");
    let store = Arc::new(SettingsStore::open(
        tmp,
        Arc::new(MemoryStartupAdapter::new(false)),
    ));
    let app_ctx = Arc::new(MacOsContextCache::new());
    let _ = app_ctx.refresh_on_main_thread(&store);

    let _hook = MacOsInputHook::start(
        Arc::clone(&store),
        Arc::clone(&app_ctx),
        Arc::new(|ev| println!("HookEvent: {ev:?}")),
        None,
    );

    println!("Running for 30s (Ctrl+C to stop). Try typing in TextEdit / Terminal / Safari...");
    for _ in 0..150 {
        let _ = app_ctx.refresh_on_main_thread(&store);
        std::thread::sleep(Duration::from_millis(200));
    }
}

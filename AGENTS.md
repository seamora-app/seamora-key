# AGENTS.md

Guidance for coding agents working in the **seamora-key** repository.

## Project Overview

**CakCak** (`vn.key.seamora.app`) is a lightweight, fast, cross-platform Vietnamese typing engine and text encoding converter for **macOS** and **Windows**, written in Rust (Edition 2024, MSRV `1.92`). It preserves behavioral parity with `VKey.Net` while adding modern Telex improvements and native macOS support.

Core product principles: **seamless** (liền mạch), **compact/lightweight** (nhỏ gọn), and **fast** (nhanh).

## Workspace Layout

- `crates/seamora-core` — Pure Rust core library (`#![forbid(unsafe_code)]`, zero OS dependencies; only depends on `unicode-normalization`).
  - Typing engine: `viet.rs`, `model.rs`, `orthography.rs`, `compose.rs`, `rules.rs`, `engine.rs`, `english.rs`
  - Per-app exclusion / smart-switch rules: `app_rules.rs`
  - 7-charset encoding converter (`Unicode NFC/NFD`, `TCVN3`, `VNI Windows`, `VIQR`, `CP1258`, `VISCII`): `converter.rs`, `legacy_tables.rs`
  - Hotkeys & OS conflict tables: `hotkey.rs`, `os_hotkeys.rs`
  - INI settings & shortcuts store: `settings.rs`
  - Bilingual VI/EN strings: `i18n.rs`
- `crates/seamora-platform` — OS abstraction, shared `HookProcessor` state machine (`src/hook/processor.rs`), logging (`logger.rs`), config paths (`paths.rs`), and native backends:
  - `src/macos/*`: `CGEventTap` + `CGEventKeyboardSetUnicodeString`, Accessibility permission flow, `IsSecureEventInputEnabled` password guard, Latin/ABC input source guard, per-app `DeliveryMode` (`GuardChar` vs `Direct`), LaunchAgent (`~/Library/LaunchAgents/vn.key.seamora.app.plist`), `flock` single-instance lock, Dock presence (`LSUIElement` menu-bar accessory that becomes a regular Dock/Cmd+Tab app while a normal window is open).
  - `src/windows/*`: `WH_KEYBOARD_LL` + `WH_MOUSE_LL`, atomic `SendInput` + `GuardChar`, UIPI integrity & `ES_PASSWORD` guards, stale-key recovery, 2s `GetLastInputInfo` watchdog, WTS/Power resume resync, `HKCU\...\Run` startup, named Mutex (`Local\vn.key.seamora.app.2026`).
- `crates/cakcak` — Keyboard binary entry point and Windows build resources.
- `crates/seamora-app` — Desktop GUI & tray daemon (`iced::daemon` with `tiny-skia` software renderer, 0 open windows when hidden in tray/menu bar).
  - Entry & app state: `src/app.rs`, `src/tray.rs`, `src/icons.rs`
  - UI screens: `src/ui/` (`theme.rs`, `main_window.rs`, `about.rs`, `converter.rs`, `shortcuts.rs`, `excluded_apps.rs`, `dialog.rs`)
- `assets/` — Brand icons (`icons/AppIcon*`), live mode tray icons (`icons/VN_*`, `icons/EN_*`), `macos/Info.plist`, `windows/app.manifest`.
- `scripts/` — Packaging scripts: `build-macos-app.sh` (`.app` / `.icns` / `.dmg`) and `build-windows.ps1` (`.exe` + SHA-256).

## Build, Lint & Test Commands

Run from the repository root (`seamora-key/`):

```bash
# Format check (rustfmt.toml: edition 2024, max_width = 100, use_field_init_shorthand = true)
cargo fmt --check

# Strict lint across all crates and test targets
cargo clippy --workspace --all-targets -- -D warnings

# Full test suite (ALWAYS use --release because corpus_tests runs ~886k assertions)
cargo test --workspace --release

# Targeted crate tests
cargo test -p seamora-core --release
cargo test -p seamora-platform --release

# Run app locally
cargo run -p cakcak
cargo run -p cakcak -- --tray

# Build macOS .app bundle (dev arch or universal + DMG)
./scripts/build-macos-app.sh --dev
./scripts/build-macos-app.sh --universal --dmg
```

On Windows PowerShell:

```powershell
.\scripts\build-windows.ps1
```

## Architecture & Quality Invariants

1. **Zero `unsafe` and zero OS deps in `seamora-core`:** Never remove `#![forbid(unsafe_code)]` or add platform crates to `seamora-core`. Keep typing, conversion, hotkey parsing, and settings logic 100% testable cross-platform.
2. **Keep the binary tiny and CPU-rendered:** `iced` intentionally uses `default-features = false` with `tiny-skia` and `canvas` (lightweight `lyon_path` only). Do **not** enable `wgpu`, `naga`, `resvg`, or full `image` codec features. Verify `cargo tree -p cakcak` stays free of `wgpu`/`naga`.
3. **Protect typing corpus parity:** Any change to typing rules (`rules.rs`, `compose.rs`, `orthography.rs`, `engine.rs`, `english.rs`) must pass `cargo test -p seamora-core --release` (all ~886k syllable/word assertions) and include focused regression tests in `crates/seamora-core/tests/typing_tests.rs` or `crates/seamora-platform/tests/processor_tests.rs`.
4. **Never weaken OS security guards:** Preserve `IsSecureEventInputEnabled` & Accessibility checks on macOS, `ES_PASSWORD` & UIPI integrity guards on Windows, and single-instance locking on both OSes.
5. **Cross-platform gating:** Keep OS-specific code cleanly isolated behind `#[cfg(target_os = "macos")]` / `#[cfg(target_os = "windows")]` so changes on one OS do not break compilation or tests on the other.
6. **UI & Brand consistency:**
   - Maintain the flat, clean light palette in `crates/seamora-app/src/ui/theme.rs` (`#F7F8FA` canvas, `#FFFFFF` cards, `#E5E8EE`/`#D1D6DF` 1px borders, `#0F6CBD` Seamora Ocean Blue accent, zero drop shadows).
   - Keep all UI text bilingual (Vietnamese + English) using `seamora_core::i18n::t`.
   - Keep the **Seam Ribbon** app logo (`theme::app_mark`, `AppIcon.ico`, `AppIcon_macos_1024.png`, `AppIcon_64.png`) separate from the `VN_*`/`EN_*` live tray mode icons so `V`/`E` status stays immediately recognizable.
7. **Before finishing any change:** Run `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace --release`.

## Local Runtime Paths

- **macOS:** `~/Library/Application Support/seamora-key/` (`settings.ini`, `shortcuts.ini`, `hook.log`, `seamora-key.lock`)
- **Windows:** `%LOCALAPPDATA%\seamora-key\` (`settings.ini`, `shortcuts.ini`, `hook.log`)
- **macOS dev codesigning:** Pass `CODESIGN_IDENTITY="seamora-key Local Dev"` to `./scripts/build-macos-app.sh --dev` to preserve Accessibility permission across rebuilds.

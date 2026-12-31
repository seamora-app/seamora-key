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

## Release Bundle & GitHub Release Rules (CakCak)

> **Master Multi-Channel Release SOP:** Follow [docs/RELEASE_PLAYBOOK.md](docs/RELEASE_PLAYBOOK.md) for the complete end-to-end **CakCak Pro** release workflow (GitHub Release, GitHub Actions Windows x64/ARM64 Static CRT, Apple Notarized macOS DMGs, Cloudflare R2, Homebrew tap, Microsoft Store MSIX + Microsoft-signed Web Installer, and `Seamora-IndieLaunch` website + `/app/seamora-key/download`). When the user asks to release version `<YYYYMMDD>` using that playbook, execute every step in order.

When building a **CakCak** release bundle and publishing/updating a GitHub Release (`seamora-app/seamora-key`, tag `cakcak-<version>`), **all** of the following steps are mandatory (see [packaging/README.md](packaging/README.md) for full channel procedures):

1. **Align version & write Changelog (`CHANGELOG.md`):**
   - Align `[workspace.package].version` in `Cargo.toml`, `CFBundleShortVersionString` and `CFBundleVersion` in `assets/macos/Info.plist` (and pass `<version>.0` to `scripts/build-windows-msix.ps1` if also building Store MSIX).
   - Move unreleased entries in `CHANGELOG.md` into a dated release section `## [<version>] — <YYYY-MM-DD> (Build <YYYYMMDD>)` with concise user-facing highlights (features, Windows fixes, macOS fixes).
2. **Build all 5 required release artifacts + `SHA256SUMS.txt`:**
   - **macOS Apple Silicon (`arm64`):** `cakcak-<version>-macos-arm64.dmg` — Developer ID signed & Apple Notarized + Stapled (`./scripts/build-macos-app.sh --arm64 --dmg --notarize`).
   - **macOS Intel (`x86_64`):** `cakcak-<version>-macos-x86_64.dmg` — Developer ID signed & Apple Notarized + Stapled (`./scripts/build-macos-app.sh --x86_64 --dmg --notarize`).
   - **Windows Intel/AMD 64-bit (`x64`):** `cakcak-<version>-windows-x64.zip` (`.\scripts\build-windows.ps1 -Arch x64`) — must contain **only** `CakCak.exe` and `LICENSE` (required by `scripts/render-packages.py`, WinGet, and Scoop).
   - **Windows ARM64 (`arm64`):** `cakcak-<version>-windows-arm64.zip` (`.\scripts\build-windows.ps1 -Arch arm64`) — must contain **only** `CakCak.exe` and `LICENSE`.
   - **Windows Portable Intel (`x64`):** `cakcak-<version>-windows-x64-portable.zip` — packaged from the final `x64` `CakCak.exe`, containing `CakCak.exe`, `LICENSE`, and an empty `cakcak.portable` marker file so users can unzip and run directly in Portable Mode (`<exe_dir>\config\`, no Registry/Task Scheduler writes).
   - **Checksums:** Generate `SHA256SUMS.txt` covering all 5 final artifacts above (never publish ad-hoc/unsigned CI artifacts), and upload all 5 archives + `SHA256SUMS.txt` to the GitHub Release.
3. **Write complete GitHub Release notes:**
   - Include release highlights matching `CHANGELOG.md`, a clear download table listing all 5 artifacts + `SHA256SUMS.txt`, the SHA-256 checksums block, and the full changelog compare link.
   - **macOS Homebrew install/upgrade guide (required):**
     - Install: `brew install --cask seamora-app/tap/cakcak`
     - Upgrade: `brew upgrade --cask cakcak` (note automatic rename/upgrade from `seamora-key` without losing settings).
     - Direct `.dmg` fallback: pick `arm64` (Apple Silicon) or `x86_64` (Intel), drag `CakCak.app` into `Applications`, and grant **Accessibility** (*System Settings → Privacy & Security → Accessibility*).
   - **Windows download, standard run & portable guide (required):**
     - Explain which file to pick: `windows-x64.zip` (Windows 10/11 Intel/AMD 64-bit), `windows-arm64.zip` (Windows 11 ARM64 / Snapdragon), or `windows-x64-portable.zip` (Windows 10/11 Intel/AMD 64-bit ready-to-run Portable).
     - **Standard install/run:** Unzip `windows-x64.zip` (or `windows-arm64.zip`) to a permanent folder and run `CakCak.exe` (settings stored in `%LOCALAPPDATA%\seamora-key\`).
     - **Portable run:** Unzip `cakcak-<version>-windows-x64-portable.zip` and run `CakCak.exe` directly (`cakcak.portable` is pre-included so config/logs stay in `<folder>\config\` without modifying Registry or Task Scheduler); or from either standard `.zip`, create an empty `cakcak.portable` file next to `CakCak.exe` or run `CakCak.exe --portable`.
4. **Update Homebrew tap (`seamora-app/homebrew-tap`):**
   - Run `python3 scripts/render-packages.py <version> <YYYY-MM-DD> --dist <staging>` (against the four core artifacts in `<staging>`) and `python3 scripts/test-packages.py` to generate and verify manifests.
   - After the GitHub Release assets are live, update `seamora-app/homebrew-tap`:
     - Update `Casks/cakcak.rb` with the new `version` and exact `sha256` hashes for both `arm` (`macos-arm64.dmg`) and `intel` (`macos-x86_64.dmg`).
     - Ensure `cask_renames.json` maps `"seamora-key": "cakcak"` (merged into any existing entries; retire legacy `Casks/seamora-key.rb` on migration) and keep the tap `README.md` aligned with `seamora-app/tap/cakcak`.
     - Verify the published download URLs, hashes, and upgrade path from `seamora-key` without `--zap`.

## Local Runtime Paths

- **macOS:** `~/Library/Application Support/seamora-key/` (`settings.ini`, `shortcuts.ini`, `hook.log`, `seamora-key.lock`)
- **Windows:** `%LOCALAPPDATA%\seamora-key\` (`settings.ini`, `shortcuts.ini`, `hook.log`)
- **macOS dev codesigning:** Pass `CODESIGN_IDENTITY="seamora-key Local Dev"` to `./scripts/build-macos-app.sh --dev` to preserve Accessibility permission across rebuilds.

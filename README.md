# CakCak (`seamora-key`)

**CakCak** (`vn.key.seamora.app`) is an open-source, lightweight, fast, cross-platform Vietnamese keyboard and text encoding converter for **macOS** and **Windows**, written in Rust (Edition 2024, MSRV `1.92`). It preserves behavioral parity with `VKey.Net` while adding modern Telex improvements, Smart Switch, Excluded Apps, and native macOS support.

CakCak runs 100% locally and offline: it uses **no microphone**, makes **no network requests**, and includes no telemetry. See [PRIVACY.md](PRIVACY.md) for details (Vietnamese & English).

## Installation

The Vietnamese keyboard is now called CakCak. The existing Homebrew token below refers to the previously published keyboard. The new name takes effect on the tap after the release migration. See the [packaging guide](packaging/README.md).

### macOS (Homebrew)

```bash
brew install --cask seamora-app/tap/seamora-key
```

Upgrade to new releases anytime:

```bash
brew upgrade --cask seamora-key
```

Direct `.dmg` downloads (Apple Silicon & Intel, Developer ID signed & Apple notarized) and portable Windows `.zip` builds (`x64` & `ARM64`) are also available on [GitHub Releases](https://github.com/seamora-app/seamora-key/releases/latest).

## Workspace Layout

- `crates/seamora-core` — `#![forbid(unsafe_code)]` pure Rust core: 4-stage / 25-rule Vietnamese typing engine (Telex, Simple Telex 1 & 2, VNI), English word detector, per-app Smart Switch & Excluded Apps rules, 7-charset encoding converter (`Unicode NFC/NFD`, `TCVN3`, `VNI Windows`, `VIQR`, `CP1258`, `VISCII`), custom hotkey spec & Windows/macOS conflict tables, INI settings store, and bilingual VI/EN texts.
- `crates/seamora-platform` — OS abstraction + shared `HookProcessor` state machine + native backends:
  - **macOS:** `CGEventTap` + `CGEventKeyboardSetUnicodeString`, Accessibility permission flow, `IsSecureEventInputEnabled` password guard, Latin/ABC input source guard, per-app `DeliveryMode` (`GuardChar` for browsers/Spotlight/Electron vs `Direct` for terminals/Cocoa), LaunchAgent (`~/Library/LaunchAgents/vn.key.seamora.app.plist`), `flock` single-instance lock.
  - **Windows:** `WH_KEYBOARD_LL` + `WH_MOUSE_LL`, live `EVENT_SYSTEM_FOREGROUND` app tracking (with UWP `ApplicationFrameHost` unwrapping), atomic `SendInput` + `GuardChar`, Latin HKL guard, UIPI integrity & `ES_PASSWORD` guards, stale-key recovery, 2s `GetLastInputInfo` watchdog, WTS/Power resume resync, `HKCU\...\Run` startup, named Mutex (`Local\vn.key.seamora.app.2026`).
- `crates/cakcak` — Keyboard binary entry point and Windows build resources.
- `crates/seamora-app` — Desktop application using `iced::daemon` (`tiny-skia` CPU renderer, 0 open windows when hidden in tray/menu bar), `tray-icon` + `muda`, `global-hotkey`, `arboard`, and `rfd`.

## Prerequisites

- **Rust toolchain:** `rustc` & `cargo` **1.92+** (Edition 2024) via [rustup](https://rustup.rs/).
- **macOS:**
  - Xcode Command Line Tools (`xcode-select --install`).
  - For Universal binaries (`--universal`), install both targets:
    ```bash
    rustup target add aarch64-apple-darwin x86_64-apple-darwin
    ```
  - For notarized releases (`--notarize`), a `Developer ID Application` certificate in Keychain and a `notarytool` profile (`NOTARY_PROFILE`, defaults to `seamora-notary`). See [docs/appstore/apple-signing-config.md](docs/appstore/apple-signing-config.md).
- **Windows:**
  - Visual Studio or Visual Studio Build Tools with the **Desktop development with C++** workload (MSVC `x86_64-pc-windows-msvc` linker and Windows SDK `rc.exe` so `winresource` embeds `AppIcon.ico`, the `PerMonitorV2` DPI manifest, and version metadata).

## Development, Linting & Testing

Run from the repository root (`seamora-key/`):

```bash
# Format & strict lint checks
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings

# Full test suite (always use --release; corpus_tests runs ~886k assertions)
cargo test --workspace --release

# Run directly in dev mode (or start minimized to tray/menu bar)
cargo run -p cakcak
cargo run -p cakcak -- --tray
```

## Building Release Packages

### macOS (`.app` bundle & `.dmg`)

Use [scripts/build-macos-app.sh](scripts/build-macos-app.sh):

```bash
# Local dev build (current architecture, ad-hoc signed)
./scripts/build-macos-app.sh --dev

# Preserve macOS Accessibility permission across local rebuilds using a self-signed Keychain cert
CODESIGN_IDENTITY="seamora-key Local Dev" ./scripts/build-macos-app.sh --dev

# Universal release build (Apple Silicon + Intel) + DMG
./scripts/build-macos-app.sh --universal --dmg

# Signed & Apple-notarized Universal release + DMG
./scripts/build-macos-app.sh --universal --dmg --notarize
```

Supported flags & environment variables:
- `--dev` (default) or `--universal` (`aarch64-apple-darwin` + `x86_64-apple-darwin`)
- `--dmg` — packages `CakCak.app`, `LICENSE`, and `/Applications` symlink into a compressed DMG + `.sha256`
- `--notarize` — submits to Apple Notary Service and staples tickets (`CODESIGN_IDENTITY`, `NOTARY_PROFILE`)

**Outputs (`dist/`):**
- `dist/CakCak.app`
- `dist/cakcak-<version>-universal.dmg` and `.sha256` (with `--dmg`)

### Windows (`.exe`)

Use [scripts/build-windows.ps1](scripts/build-windows.ps1) in PowerShell (close any running `CakCak.exe` first so Windows does not lock the binary):

```powershell
# Full release build (runs `cargo test --workspace --release`, builds release `.exe`, generates SHA-256)
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\build-windows.ps1

# If script execution policy is already enabled:
.\scripts\build-windows.ps1

# Optional flags:
.\scripts\build-windows.ps1 -SkipTests   # Skip test suite for faster rebuilds
.\scripts\build-windows.ps1 -Clean       # Clean only this architecture’s keyboard outputs
```

To build the release executable directly without packaging into `dist\`:

```powershell
cargo build -p cakcak --release
# Output: target\release\cakcak.exe
```

**Outputs (`dist/`):**
- `dist\CakCak.exe` — standalone portable release executable (with embedded `AppIcon.ico`, `assets/windows/app.manifest` `PerMonitorV2` DPI manifest, and file version info)
- `dist\CakCak.exe@Hash.txt` — SHA-256 checksum
- `dist\LICENSE`

The distribution profile is `distribution`. The Windows script also generates a versioned ZIP and SHA-256 file. Use `-Arch x64` or `-Arch arm64` for explicit targets. See [release channels](packaging/README.md) for MSIX and package-manager manifests.

## Configuration Paths

- **macOS:** `~/Library/Application Support/seamora-key/` (`settings.ini`, `shortcuts.ini`, `excluded_apps.ini`, `app_modes.ini`, `hook.log`, `seamora-key.lock`)
- **Windows:** `%LOCALAPPDATA%\seamora-key\` (`settings.ini`, `shortcuts.ini`, `excluded_apps.ini`, `app_modes.ini`, `hook.log`)

## License

Copyright © 2026 Daniel Do.

CakCak is free software: you can redistribute it and/or modify it under the terms of the **GNU General Public License** as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version (`GPL-3.0-or-later`). See [LICENSE](LICENSE) for the full text.

# seamora-key

**seamora-key** (`vn.key.seamora.app`) is a lightweight, cross-platform Vietnamese typing tool and text encoding converter for **macOS** and **Windows**, written in Rust. It preserves 100% behavioral parity with the `VKey.Net` (v0.8.2) typing engine and adds native macOS support.

## Workspace Layout

- `crates/seamora-core` — `#![forbid(unsafe_code)]` pure Rust core: 4-stage / 25-rule Vietnamese typing engine (Telex, Simplified Telex, VNI), English word detector, 7-charset encoding converter (`Unicode NFC/NFD`, `TCVN3`, `VNI Windows`, `VIQR`, `CP1258`, `VISCII`), custom hotkey spec & Windows/macOS conflict tables, INI settings store, and bilingual VI/EN texts.
- `crates/seamora-platform` — OS abstraction + shared `HookProcessor` state machine + native backends:
  - **macOS:** `CGEventTap` + `CGEventKeyboardSetUnicodeString`, Accessibility permission flow, `IsSecureEventInputEnabled` password guard, Latin/ABC input source guard, per-app `DeliveryMode` (`GuardChar` for browsers/Spotlight/Electron vs `Direct` for terminals/Cocoa), LaunchAgent (`~/Library/LaunchAgents/vn.key.seamora.app.plist`), `flock` single-instance lock.
  - **Windows:** `WH_KEYBOARD_LL` + `WH_MOUSE_LL`, atomic `SendInput` + `GuardChar`, UIPI integrity & `ES_PASSWORD` guards, stale-key recovery, 2s `GetLastInputInfo` watchdog, WTS/Power resume resync, `HKCU\...\Run` startup, named Mutex (`Local\vn.key.seamora.app.2026`).
- `crates/seamora-key` — Desktop application using `iced::daemon` (`tiny-skia` software renderer, 0 open windows when hidden in tray/menu bar), `tray-icon` + `muda`, `global-hotkey`, `arboard`, and `rfd`.

## Building & Testing

```bash
# Run all tests including ~886k Vietnamese syllable & English word corpus assertions
cargo test --workspace --release

# Lint & format checks
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings

# Run directly in dev mode
cargo run -p seamora-key
cargo run -p seamora-key -- --tray
```

## Packaging

### macOS (`.app` bundle & `.dmg`)

```bash
# Local dev build (current architecture)
./scripts/build-macos-app.sh --dev

# Universal build (Apple Silicon + Intel) + DMG
./scripts/build-macos-app.sh --universal --dmg

# Preserve macOS Accessibility permission across rebuilds using a local Keychain cert:
CODESIGN_IDENTITY="seamora-key Local Dev" ./scripts/build-macos-app.sh --dev
```

### Windows (`.exe`)

```powershell
.\scripts\build-windows.ps1
```

## Configuration Paths

- **macOS:** `~/Library/Application Support/seamora-key/` (`settings.ini`, `shortcuts.ini`, `hook.log`, `seamora-key.lock`)
- **Windows:** `%LOCALAPPDATA%\seamora-key\` (`settings.ini`, `shortcuts.ini`, `hook.log`)

## License

Copyright © 2026 Daniel Do.

`seamora-key` is free software: you can redistribute it and/or modify it under the terms of the **GNU General Public License** as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version (`GPL-3.0-or-later`). See [LICENSE](LICENSE) for the full text.

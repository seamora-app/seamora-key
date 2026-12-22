# CakCak distribution

The checkout builds the Vietnamese keyboard only. The former Lite and Pro switches are retired. No command in this directory publishes a release, edits the public tap or submits a package.

## Identities and upgrades

| Channel | CakCak | Migration |
|---|---|---|
| macOS | `CakCak.app/Contents/MacOS/CakCak` | Retain `vn.key.seamora.app`, Team ID and LaunchAgent label. Quit the previous copy before upgrading. Verify Accessibility on a signed upgrade. |
| Windows portable | `CakCak.exe` | Retain mutex, Run value `seamora-key`, Task `SeamoraKeyAutostart`, config directory and `seamora-key.portable`. Also accept `cakcak.portable`. |
| MSIX | CakCak display name | Keep Store identity, publisher, application ID and StartupTask ID for in-place updates. |
| Homebrew tap | `cakcak` | Apply the keyboard rename in the tap alongside the new cask. Merge the rename mapping into any existing entries. Test upgrades from `seamora-key` without zap. |
| Scoop | `seamora-key.json` | Keep the bucket key and persisted config. Update the binary and Start menu link. |
| WinGet | Proposed `Seamora.CakCak` | Check [PR 510341](https://github.com/microsoft/winget-pkgs/pull/510341) before submitting. If the original keyboard ID has shipped, retain that ID for upgrades and update the templates accordingly. |

The existing manifests under `homebrew/`, `scoop/` and `winget/` describe the previous 2026.12.18 binaries. Leave their hashes and download paths unchanged. Never redirect a keyboard upgrade to a voice binary.

## Prepare a release

1. Choose a **new** numeric release version. Align the workspace version (`Cargo.toml`), `CFBundleShortVersionString` and `CFBundleVersion` (`assets/macos/Info.plist`), and pass `<version>.0` to the MSIX script when packaging for Microsoft Store. Update `CHANGELOG.md` by moving unreleased items into `## [<version>] — <YYYY-MM-DD> (Build <YYYYMMDD>)`. Use a GitHub release tag of `cakcak-<version>` in `seamora-app/seamora-key`.
2. On macOS run `./scripts/build-macos-app.sh --arm64 --dmg --notarize` and repeat with `--x86_64`. Preserve both signed, notarized, stapled DMGs (`cakcak-<version>-macos-arm64.dmg` and `cakcak-<version>-macos-x86_64.dmg`). The optional universal bundle is a separate output. Ad-hoc CI artifacts are for testing only.
3. On Windows run `.\scripts\build-windows.ps1 -Arch x64` and repeat with `-Arch arm64` on a machine with the matching Rust targets and MSVC linkers. Each standard ZIP (`cakcak-<version>-windows-{x64,arm64}.zip`) must contain **only** `CakCak.exe` and `LICENSE`. Also package a ready-to-run Intel Portable archive `cakcak-<version>-windows-x64-portable.zip` from the final `x64` binary containing `CakCak.exe`, `LICENSE`, and an empty `cakcak.portable` marker file. For Store packaging run `.\scripts\build-windows-msix.ps1 -Version <version>.0` after both builds and verify the package identity and both architectures.
4. Collect the five final GitHub Release archives in a clean staging directory: `cakcak-<version>-macos-arm64.dmg`, `cakcak-<version>-macos-x86_64.dmg`, `cakcak-<version>-windows-x64.zip`, `cakcak-<version>-windows-arm64.zip`, and `cakcak-<version>-windows-x64-portable.zip`. Verify final signed/notarized binaries before generating `SHA256SUMS.txt` across all five files.
5. Run `python3 scripts/render-packages.py <version> <YYYY-MM-DD> --dist <staging>` (reads the four core DMG/ZIP artifacts) and `python3 scripts/test-packages.py`. Review `manifests/<version>/` under staging to validate the Homebrew cask (`Casks/cakcak.rb` + `cask_renames.json`), Scoop persistence, and WinGet manifests.
6. Publish the GitHub Release (`cakcak-<version>`) with all five archives + `SHA256SUMS.txt`. The release body must include:
   - Changelog highlights matching `CHANGELOG.md` and the full compare link.
   - A downloads table and `SHA-256` checksums block for all five archives.
   - **macOS Homebrew install & upgrade instructions:** `brew install --cask seamora-app/tap/cakcak` and `brew upgrade --cask cakcak` (noting migration from `seamora-key`), plus direct `.dmg` install and Accessibility permission steps.
   - **Windows download, standard run & portable instructions:** explain `windows-x64.zip` (Intel/AMD 64-bit), `windows-arm64.zip` (ARM64), and `windows-x64-portable.zip` (ready-to-run Intel x64 portable with `cakcak.portable` storing config in `<folder>\config\` without Registry/Task Scheduler writes), plus manual portable options (`cakcak.portable` or `CakCak.exe --portable`).
7. Update `seamora-app/homebrew-tap` after the GitHub Release URLs are live: update `Casks/cakcak.rb` (`version`, `arm`/`intel` `sha256`), ensure `cask_renames.json` maps `"seamora-key": "cakcak"` (retiring `Casks/seamora-key.rb` on migration), and align the tap `README.md`.
8. Verify a clean install, in-place upgrade (including `brew upgrade` from `seamora-key` without `--zap`), autostart enabled and disabled, portable mode (both `windows-x64-portable.zip` and `--portable`), and a second launch. Check the published sources match the release tag. On failure retain the previous channel metadata and restore the previous signed build without deleting user data.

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

1. Choose a **new** numeric release version. Align the workspace version, CFBundleShortVersionString and CFBundleVersion. Pass the corresponding four-part version to the MSIX script. Use a GitHub release tag of `cakcak-<version>` in the existing repository.
2. On macOS run `./scripts/build-macos-app.sh --arm64 --dmg --notarize` and repeat with `--x86_64`. Preserve both DMGs. The optional universal bundle is a separate output. Ad-hoc CI artifacts are for testing only.
3. On Windows run `.\scripts\build-windows.ps1 -Arch x64` and repeat with `-Arch arm64` on a machine with the matching Rust targets and MSVC linkers. Each ZIP contains only `CakCak.exe` and `LICENSE`. For Store packaging run `.\scripts\build-windows-msix.ps1 -Version <version>.0` after both builds. Verify the package identity and both architectures.
4. Collect the four final files in a clean staging directory. Use the exact names `cakcak-<version>-macos-{arm64,x86_64}.dmg` and `cakcak-<version>-windows-{x64,arm64}.zip`. Include final signed binaries before calculating hashes.
5. Run `python3 scripts/render-packages.py <version> <YYYY-MM-DD> --dist <staging>`. Review `manifests/<version>/` under staging. Validate the Homebrew cask, Scoop persistence and WinGet manifests against the actual release downloads before submission. Run `python3 scripts/test-packages.py` to exercise generation with disposable fixtures.
6. Verify a clean install, in-place upgrade, autostart enabled and disabled, portable mode, and a second launch. Check the published sources match the release tag. On failure retain the previous channel metadata and restore the previous signed build without deleting user data.

# CakCak Pro Release Playbook (Multi-Channel SOP)

Tài liệu quy trình & quy định phát hành chuẩn cho **CakCak (CakCak Pro — `vn.key.seamora.app`)** trên toàn bộ các kênh: **GitHub Releases**, **Cloudflare R2**, **Homebrew Tap**, **Microsoft Store (MSIX)** và **Website `seamora.app`**.

> **Cách gọi lại cho lần phát hành sau:**
> Chỉ cần yêu cầu agent:
> *"Thực hiện phát hành CakCak Pro theo `docs/RELEASE_PLAYBOOK.md` cho version `<YYYYMMDD>` (ví dụ `20270115`)."*

---

## 1. Quy ước đánh số phiên bản & Đường dẫn cố định

Từ số phiên bản đầu vào dạng ngày **`<BUILD>` = `YYYYMMDD`** (ví dụ `20261231`), suy ra bộ định danh thống nhất trên mọi hệ thống:

| Biến | Quy ước | Ví dụ (`20261231`) | Nơi sử dụng |
| :--- | :--- | :--- | :--- |
| `VERSION` | `YYYY.MM.DD` (SemVer / CalendarVer) | `2026.12.31` | `Cargo.toml`, `crates/cakcak-pro/Cargo.toml`, `CFBundleShortVersionString`, tên file, Homebrew cask |
| `BUILD` | `YYYYMMDD` | `20261231` | `CFBundleVersion`, `CHANGELOG.md`, thư mục R2 |
| `MSIX_VERSION` | `YYYY.<M*100+D>.0.0` (đơn điệu tăng, `> 2026.1218.1210.0`, mỗi phần `0..=65535`) | `2026.1231.0.0` | `AppxManifest.xml`, `cakcak-<MSIX_VERSION>.msixbundle` (Microsoft Store yêu cầu lớn hơn bản live `2026.1218.1210.0`) |
| `RELEASE_DATE` | `YYYY-MM-DD` | `2026-12-31` | `CHANGELOG.md`, `render-packages.py`, website |
| `GIT_TAG` | `cakcak-<VERSION>` | `cakcak-2026.12.31` | Tag & GitHub Release tại `seamora-app/seamora-key` |
| `R2_BUCKET` | `vn-seamora-app-asset` | `vn-seamora-app-asset` | Cloudflare R2 (APAC) |
| `R2_PREFIX` | `cakcak/download/v<BUILD>` | `cakcak/download/v20261231` | `https://vn-asset.seamora.app/cakcak/download/v20261231/` |
| `MS_STORE_ID` | `9NKQ1D21TRNQ` | `9NKQ1D21TRNQ` | `https://apps.microsoft.com/detail/9NKQ1D21TRNQ` |
| `MS_DIRECT_EXE` | `https://get.microsoft.com/installer/download/9NKQ1D21TRNQ?ocid=seamora_web` | `CakCak-Installer.exe` | Bộ cài trực tiếp Windows do **Microsoft Corporation** ký số (0 cảnh báo SmartScreen) |
| `GOOGLE_PLAY` | `https://play.google.com/store/apps/details?id=vn.key.seamora.app` | `vn.key.seamora.app` | Trang sản phẩm & trang tải về |

---

## 2. Quy định sản phẩm & hạ tầng cố định

1. **Phiên bản phát hành chính thức là CakCak Pro (`cakcak-pro`):**
   - Toàn bộ binary phân phối trên **GitHub Releases**, **Microsoft Store**, **Cloudflare R2** và **Homebrew** được biên dịch từ `crates/cakcak-pro` trong repo anh em `../seamora-key-voice` (gộp bộ gõ tiếng Việt + Nhập liệu giọng nói ngoại tuyến TinyASR, người dùng chỉ thấy tên **CakCak**).
   - Repo `seamora-app/seamora-key` tiếp tục duy trì lõi bộ gõ mã nguồn mở `GPL-3.0-or-later` (`#![forbid(unsafe_code)]` trong `seamora-core`).
   - Toàn bộ 4 nền tảng (`macos-arm64`, `macos-x86_64`, `windows-x64`, `windows-arm64`) **phải dùng chung 1 cặp `SEAMORA_BUILD_UNIX` / `SEAMORA_EXPIRES_AT`** (`BUILD_UNIX + 90 * 86400`) để cửa sổ Early Access 90 ngày đồng nhất.
2. **Chính sách không cảnh báo SmartScreen trên Windows:**
   - **Kênh chính (cả trong và ngoài Store):**
     - **Microsoft Store (`9NKQ1D21TRNQ`):** Upload `.msixbundle` (`x64` + `arm64`) chưa ký lên Partner Center; Microsoft tự ký (Store-signed) khi duyệt.
     - **Tải trực tiếp ngoài Store (`CakCak-Installer.exe`):** Dùng bộ cài web chính thức từ Microsoft (`https://get.microsoft.com/installer/download/9NKQ1D21TRNQ?ocid=seamora_web`) — tệp `.exe` được ký số bởi `CN=Microsoft Corporation` (`Microsoft Marketplace CA`), không bị SmartScreen và tự tải/cài gói MSIX đã ký của Store.
   - **Gói `.zip` / Portable độc lập (`windows-x64.zip`, `windows-arm64.zip`, `windows-x64-portable.zip`):**
     - Biên dịch với **Static CRT** (`RUSTFLAGS="-C target-feature=+crt-static"`) để loại bỏ hoàn toàn phụ thuộc `VCRUNTIME140.dll`.
     - *(Tùy chọn mở rộng tương lai: nếu cần ký riêng bản `.exe` trong `.zip` Portable, cấu hình thêm Microsoft Trusted Signing / Azure Artifact Signing hoặc chứng chỉ OV/EV.)*
3. **Danh sách 7 tệp bắt buộc trên GitHub Release & Cloudflare R2:**
   1. `cakcak-<VERSION>-macos-arm64.dmg` (Developer ID Signed + Apple Notarized + Stapled)
   2. `cakcak-<VERSION>-macos-x86_64.dmg` (Developer ID Signed + Apple Notarized + Stapled)
   3. `cakcak-<VERSION>-windows-x64.zip` (**chỉ** gồm `CakCak.exe` + `LICENSE`)
   4. `cakcak-<VERSION>-windows-arm64.zip` (**chỉ** gồm `CakCak.exe` + `LICENSE`)
   5. `cakcak-<VERSION>-windows-x64-portable.zip` (`CakCak.exe` + `LICENSE` + tệp trống `cakcak.portable`)
   6. `CakCak-Installer.exe` (Microsoft-signed Store Web Installer stub)
   7. `SHA256SUMS.txt` (SHA-256 cho cả 6 tệp trên)
4. **Các kho mã nguồn & máy chủ liên quan:**
   - macOS build & signing host: Mac mini local (`Developer ID Application: Nguyen Do Hoang (DUSBV7SFSK)`, notary profile `seamora-notary`).
   - Windows x64 & ARM64 build: GitHub Actions workflow `.github/workflows/build-cakcak-pro-windows.yml` tại `seamora-app/seamora-key-voice` (ưu tiên GitHub).
   - Windows MSIX packaging host: `winnative` (`192.168.68.106`, Windows SDK `makeappx.exe` / `makepri.exe`).
   - Microsoft Partner Center browser host: `debianagent` (`192.168.68.114`, SeamoraBrowser profile `main`, MCP `http://127.0.0.1:8100/mcp/main`).
   - Website repo: `/Volumes/SS1T/RepoDev/Seamora-IndieLaunch` (`https://seamora.app`, deploy qua `wrangler deploy`).
   - Homebrew tap repo: `seamora-app/homebrew-tap`.

---

## 3. Quy trình triển khai chi tiết (9 bước)

### Bước 1 — Đồng bộ phiên bản, cập nhật Changelog, kiểm thử & push 2 repo

1. **Trong `/Volumes/SS1T/RepoDev/seamora-key`:**
   - Cập nhật `version = "<VERSION>"` trong `Cargo.toml`.
   - Cập nhật `CFBundleShortVersionString` = `<VERSION>` và `CFBundleVersion` = `<BUILD>` trong `assets/macos/Info.plist`.
   - Cập nhật `version="<VERSION>.0"` trong `assets/windows/app.manifest`.
   - Cập nhật giá trị mặc định `$Version = "<MSIX_VERSION>"` (`YYYY.<M*100+D>.0.0`) trong `scripts/build-windows-msix.ps1`.
   - Đảm bảo `packaging/msix/AppxManifest.template.xml` giữ `<Properties><DisplayName>Seamora Key</DisplayName></Properties>` (khớp tên đã reserve trên Partner Center; `<uap:VisualElements DisplayName="CakCak">` giữ tên CakCak ở Start Menu) và khai báo đúng thứ tự XSD:
     `<Capability Name="internetClient" />`, `<rescap:Capability Name="runFullTrust" />`, `<DeviceCapability Name="microphone" />`.
   - Thêm mục `## [<VERSION>] — <RELEASE_DATE> (Build <BUILD>)` lên đầu `CHANGELOG.md`.
   - Làm mới `Cargo.lock` và chạy đầy đủ kiểm tra:
     ```bash
     cd /Volumes/SS1T/RepoDev/seamora-key
     cargo metadata --format-version 1 >/dev/null
     cargo fmt --check
     cargo clippy --locked --workspace --all-targets -- -D warnings
     cargo test --locked --workspace --release
     python3 scripts/test-packages.py
     ```
   - Chỉ stage các tệp phát hành sạch (không trộn tài liệu nháp nội bộ chưa theo dõi), commit và push `main`, ghi lại `KEY_SHA=$(git rev-parse HEAD)`.

2. **Trong `/Volumes/SS1T/RepoDev/seamora-key-voice`:**
   - Cập nhật `version = "<VERSION>"` trong `crates/cakcak-pro/Cargo.toml`.
   - Cập nhật `version="<VERSION>.0"` trong `crates/seamora-input-host/windows/app.manifest`.
   - Ghi đúng 40 ký tự `<KEY_SHA>` vào `HOST_REV`.
   - Làm mới `Cargo.lock` và kiểm tra toàn bộ workspace + giấy phép:
     ```bash
     cd /Volumes/SS1T/RepoDev/seamora-key-voice
     cargo metadata --format-version 1 >/dev/null
     export SEAMORA_PROTOCOL_FIXTURES="$PWD/crates/seamora-protocol/tests/fixtures/v1"
     cargo fmt --check
     cargo clippy --locked --workspace --all-targets -- -D warnings
     cargo test --locked --workspace --release
     python3 scripts/check-licenses.py seamora-key-app
     python3 scripts/check-licenses.py cakcak-pro
     ```
   - Commit và push `main`, ghi lại `VOICE_SHA=$(git rev-parse HEAD)`.

---

### Bước 2 — Khởi tạo mốc thời gian chung & chạy song song build macOS + Windows

```bash
STAGE="/tmp/cakcak-release-<BUILD>"
rm -rf "$STAGE" && mkdir -p "$STAGE/dist" "$STAGE/src"
BUILD_UNIX="$(date -u +%s)"
EXPIRES_AT="$((BUILD_UNIX + 90 * 86400))"
printf 'BUILD_UNIX=%s\nEXPIRES_AT=%s\n' "$BUILD_UNIX" "$EXPIRES_AT" > "$STAGE/release.env"
```

1. **Kích hoạt GitHub Actions build Windows `x64` & `arm64` (Pro, Static CRT):**
   ```bash
   gh workflow run build-cakcak-pro-windows.yml \
     -R seamora-app/seamora-key-voice \
     --ref main \
     -f "build_unix=$BUILD_UNIX" \
     -f "expires_at=$EXPIRES_AT"
   ```
   Sau khi chạy xong, tải artifact về `$STAGE/gh-win/`:
   ```bash
   RUN_ID="$(gh run list -R seamora-app/seamora-key-voice --workflow build-cakcak-pro-windows.yml --limit 1 --json databaseId -q '.[0].databaseId')"
   gh run watch "$RUN_ID" -R seamora-app/seamora-key-voice --exit-status
   gh run download "$RUN_ID" -R seamora-app/seamora-key-voice --dir "$STAGE/gh-win"
   ```
   *(Workflow đã tự kiểm tra: PE machine `0x8664`/`0xAA64`, `InternalName=vn.key.seamora.app`, `dumpbin /dependents` không còn `VCRUNTIME140.dll`, và đóng gói sẵn `windows-x64.zip`, `windows-arm64.zip`, `windows-x64-portable.zip`.)*

2. **Build, ký Developer ID và công chứng Apple cho macOS `arm64` & `x86_64` trên bản clone sạch:**
   ```bash
   git clone --quiet /Volumes/SS1T/RepoDev/seamora-key "$STAGE/src/seamora-key"
   git -C "$STAGE/src/seamora-key" checkout --quiet "$KEY_SHA"
   git clone --quiet /Volumes/SS1T/RepoDev/seamora-key-voice "$STAGE/src/seamora-key-voice"
   git -C "$STAGE/src/seamora-key-voice" checkout --quiet "$VOICE_SHA"

   export SEAMORA_BUILD_UNIX="$BUILD_UNIX"
   export SEAMORA_EXPIRES_AT="$EXPIRES_AT"
   export CARGO_TARGET_DIR="/Volumes/SS1T/DevStorage/cargo-target"

   "$STAGE/src/seamora-key-voice/scripts/package-macos.sh" \
     --product cakcak-pro --arm64 --notarize \
     --dmg-filename "cakcak-<VERSION>-macos-arm64.dmg" \
     --host-repo "$STAGE/src/seamora-key" --out "$STAGE/dist"

   "$STAGE/src/seamora-key-voice/scripts/package-macos.sh" \
     --product cakcak-pro --x86_64 --notarize \
     --dmg-filename "cakcak-<VERSION>-macos-x86_64.dmg" \
     --host-repo "$STAGE/src/seamora-key" --out "$STAGE/dist"
   ```

3. **Tải bộ cài trực tiếp Windows do Microsoft ký số (`CakCak-Installer.exe`):**
   ```bash
   curl -fsSL "https://get.microsoft.com/installer/download/9NKQ1D21TRNQ?ocid=seamora_web" \
     -o "$STAGE/dist/CakCak-Installer.exe"
   ```

---

### Bước 3 — Đóng gói `.msixbundle` dual-arch (`x64` + `arm64`) trên `winnative`

> **Lưu ý quan trọng trên macOS:** Luôn đặt `COPYFILE_DISABLE=1` khi tạo file `.tar.gz` (và xóa sạch `._*` trên Windows) để không lọt tệp AppleDouble vào gói MSIX!

```bash
rm -rf "$STAGE/msix-stage"
mkdir -p "$STAGE/msix-stage/dist" "$STAGE/msix-stage/scripts" "$STAGE/msix-stage/packaging"
cp "$STAGE/gh-win/cakcak-pro-windows-x64/CakCak.exe" "$STAGE/msix-stage/dist/CakCak.exe"
cp "$STAGE/gh-win/cakcak-pro-windows-arm64/CakCak-arm64.exe" "$STAGE/msix-stage/dist/CakCak-arm64.exe"
cp "$STAGE/src/seamora-key/LICENSE" "$STAGE/msix-stage/LICENSE"
cp "$STAGE/src/seamora-key/scripts/build-windows-msix.ps1" "$STAGE/msix-stage/scripts/"
cp -R "$STAGE/src/seamora-key/packaging/msix" "$STAGE/msix-stage/packaging/"
COPYFILE_DISABLE=1 tar --no-xattrs -czf "$STAGE/msix-src.tar.gz" -C "$STAGE/msix-stage" .

scp -q "$STAGE/msix-src.tar.gz" "winnative:C:/Users/Nguye/cakcak-msix-src.tar.gz"
```

Trên `winnative` (dùng `-ExecutionPolicy Bypass` và kiểm tra alpha 4 góc icon `A=(0,0,0,0)`):
- Giải nén vào `C:\Users\Nguye\cakcak-msix-<BUILD>`, chạy `scripts\build-windows-msix.ps1 -Version <MSIX_VERSION>`.
- Xác nhận log `makeappx` đóng đúng **18 file** cho mỗi kiến trúc (`x64` và `arm64`, không có `._*`).
- Tải `cakcak-<MSIX_VERSION>.msixbundle` về `$STAGE/dist/`.

---

### Bước 4 — Tạo `SHA256SUMS.txt` & sinh manifest kiểm chứng

```bash
cp "$STAGE/gh-win/cakcak-pro-windows-x64/cakcak-<VERSION>-windows-x64.zip" "$STAGE/dist/"
cp "$STAGE/gh-win/cakcak-pro-windows-x64/cakcak-<VERSION>-windows-x64-portable.zip" "$STAGE/dist/"
cp "$STAGE/gh-win/cakcak-pro-windows-arm64/cakcak-<VERSION>-windows-arm64.zip" "$STAGE/dist/"

cd "$STAGE/dist"
shasum -a 256 \
  "cakcak-<VERSION>-macos-arm64.dmg" \
  "cakcak-<VERSION>-macos-x86_64.dmg" \
  "cakcak-<VERSION>-windows-x64.zip" \
  "cakcak-<VERSION>-windows-arm64.zip" \
  "cakcak-<VERSION>-windows-x64-portable.zip" \
  "CakCak-Installer.exe" > SHA256SUMS.txt

python3 /Volumes/SS1T/RepoDev/seamora-key/scripts/render-packages.py "<VERSION>" "<RELEASE_DATE>" --dist "$STAGE/dist"
python3 /Volumes/SS1T/RepoDev/seamora-key/scripts/test-packages.py
```

---

### Bước 5 — Upload lên Cloudflare R2 (`vn-asset.seamora.app`) & kiểm tra live

> **Bắt buộc truyền cờ `--remote`** cho `wrangler r2 object put` (Wrangler v4 mặc định ghi local nếu thiếu `--remote`).

```bash
BUCKET="vn-seamora-app-asset"
PREFIX="cakcak/download/v<BUILD>"
DIST="$STAGE/dist"

npx --yes wrangler r2 object put "$BUCKET/$PREFIX/cakcak-<VERSION>-macos-arm64.dmg" --file "$DIST/cakcak-<VERSION>-macos-arm64.dmg" --content-type "application/x-apple-diskimage" --remote
npx --yes wrangler r2 object put "$BUCKET/$PREFIX/cakcak-<VERSION>-macos-x86_64.dmg" --file "$DIST/cakcak-<VERSION>-macos-x86_64.dmg" --content-type "application/x-apple-diskimage" --remote
npx --yes wrangler r2 object put "$BUCKET/$PREFIX/cakcak-<VERSION>-windows-x64.zip" --file "$DIST/cakcak-<VERSION>-windows-x64.zip" --content-type "application/zip" --remote
npx --yes wrangler r2 object put "$BUCKET/$PREFIX/cakcak-<VERSION>-windows-arm64.zip" --file "$DIST/cakcak-<VERSION>-windows-arm64.zip" --content-type "application/zip" --remote
npx --yes wrangler r2 object put "$BUCKET/$PREFIX/cakcak-<VERSION>-windows-x64-portable.zip" --file "$DIST/cakcak-<VERSION>-windows-x64-portable.zip" --content-type "application/zip" --remote
npx --yes wrangler r2 object put "$BUCKET/$PREFIX/CakCak-Installer.exe" --file "$DIST/CakCak-Installer.exe" --content-type "application/vnd.microsoft.portable-executable" --remote
npx --yes wrangler r2 object put "$BUCKET/$PREFIX/SHA256SUMS.txt" --file "$DIST/SHA256SUMS.txt" --content-type "text/plain; charset=utf-8" --remote
```

Kiểm tra toàn bộ 7 URL trên `https://vn-asset.seamora.app/cakcak/download/v<BUILD>/` trả về `HTTP 200` đúng `Content-Length`.

---

### Bước 6 — Phát hành GitHub Release & cập nhật Homebrew Tap

1. **Push tag `cakcak-<VERSION>` trước, sau đó tạo GitHub Release** (tránh lỗi API 500 khi vừa tạo tag vừa upload 7 tệp lớn cùng lúc):
   ```bash
   git -C /Volumes/SS1T/RepoDev/seamora-key tag -f "cakcak-<VERSION>" "$KEY_SHA"
   git -C /Volumes/SS1T/RepoDev/seamora-key push origin "cakcak-<VERSION>"

   gh release create "cakcak-<VERSION>" \
     -R seamora-app/seamora-key \
     --title "CakCak <VERSION> (Pro · Build <BUILD>)" \
     --notes-file "$STAGE/release-notes.md" \
     "$STAGE/dist/cakcak-<VERSION>-macos-arm64.dmg" \
     "$STAGE/dist/cakcak-<VERSION>-macos-x86_64.dmg" \
     "$STAGE/dist/cakcak-<VERSION>-windows-x64.zip" \
     "$STAGE/dist/cakcak-<VERSION>-windows-arm64.zip" \
     "$STAGE/dist/cakcak-<VERSION>-windows-x64-portable.zip" \
     "$STAGE/dist/CakCak-Installer.exe" \
     "$STAGE/dist/SHA256SUMS.txt"
   ```
   - Nội dung `release-notes.md` **bắt buộc** đầy đủ theo `AGENTS.md`: highlights khớp `CHANGELOG.md`, bảng tải 7 tệp + link R2 + link Microsoft Store / `CakCak-Installer.exe`, hướng dẫn macOS Homebrew (`brew install --cask seamora-app/tap/cakcak` / `brew upgrade --cask cakcak`) + `.dmg`, hướng dẫn Windows (bộ cài Microsoft không SmartScreen + `.zip` tiêu chuẩn + Portable `cakcak.portable`), khối SHA-256 và link so sánh full changelog.
   - Xác nhận cả 7 URL tải từ GitHub Release đều trả về `HTTP 200`.

2. **Cập nhật `seamora-app/homebrew-tap`:**
   ```bash
   git clone https://github.com/seamora-app/homebrew-tap.git "$STAGE/homebrew-tap"
   cp "$STAGE/dist/manifests/<VERSION>/homebrew/Casks/cakcak.rb" "$STAGE/homebrew-tap/Casks/cakcak.rb"
   cd "$STAGE/homebrew-tap"
   git add Casks/cakcak.rb
   git commit -m "cakcak: bump to <VERSION> (Pro)"
   git push origin main
   ```
   *(Giữ nguyên `cask_renames.json` ánh xạ `"seamora-key": "cakcak"` để người dùng cũ nâng cấp không cần `--zap`.)*

---

### Bước 7 — Cập nhật bản phát hành lên Microsoft Store qua `debianagent` (`main` profile)

1. Copy gói `.msixbundle` sang thư mục uploads của profile `main` trên `debianagent`:
   ```bash
   ssh debianagent 'mkdir -p ~/.config/camou/uploads/main ~/releases'
   scp -q "$STAGE/dist/cakcak-<MSIX_VERSION>.msixbundle" \
     "debianagent:~/.config/camou/uploads/main/cakcak-<MSIX_VERSION>.msixbundle"
   ```
2. Tạo token MCP tạm theo đúng CLI chính thức của SeamoraBrowser trên `debianagent`:
   ```bash
   ~/.local/bin/node ~/.local/share/SeamoraBrowser/bin/camou-profile.mjs token add cakcak-release --profiles main
   ```
3. Kết nối tới `http://127.0.0.1:8100/mcp/main` bằng `@modelcontextprotocol/sdk` (luôn gọi `session_close` trong khối `finally` để không khóa phiên `main` cho các lần gọi sau; `session_close` giữ nguyên cửa sổ & các tab của người dùng):
   - Mở `https://partner.microsoft.com/en-us/dashboard/products/9NKQ1D21TRNQ/overview`.
   - **Quy tắc an toàn:** Nếu Partner Center yêu cầu đăng nhập / 2FA / CAPTCHA, dừng ngay và báo chủ dự án xác nhận thủ công.
   - Tạo bản cập nhật submission mới (hoặc mở submission nháp hiện có), vào mục **Packages**, dùng `upload_file` với `files: ["cakcak-<MSIX_VERSION>.msixbundle"]`, xóa gói phiên bản cũ khỏi submission nếu cần, cập nhật **What's new in this version** (Store listings `vi-VN` / `en-US`) và bấm **Submit to the Store**.
4. Dọn dẹp token tạm sau khi hoàn tất:
   ```bash
   ~/.local/bin/node ~/.local/share/SeamoraBrowser/bin/camou-profile.mjs token revoke cakcak-release
   rm -rf ~/.cache/cakcak-release
   ```

---

### Bước 8 — Cập nhật website `Seamora-IndieLaunch` (`seamora.app`) & Deploy

Trong `/Volumes/SS1T/RepoDev/Seamora-IndieLaunch` *(tuân thủ nghiêm `AGENTS.md`: **không dùng em-dash `—`**, giữ đủ 3 ngôn ngữ `en` / `fr` / `vi`, giữ `trailingSlash: "always"`)*:

1. Cập nhật block `keyRelease` tập trung trong `src/i18n/key.ts` (`version`, `build`, `date`, `tag`, `githubTagUrl`, `r2Base`, các link `.dmg`/`.zip`/`SHA256SUMS.txt` mới).
2. Thêm mục bản phát hành `<VERSION>` lên đầu mảng `changelog.entries` của cả `en`, `fr`, `vi` trong `src/i18n/key.ts`, và cập nhật chuỗi phiên bản trong `src/i18n/products.ts` (kèm tính năng mới nếu có).
3. Đảm bảo trang kiểm tra cập nhật `/[...lang]/app/seamora-key/download/` (`src/pages/[...lang]/app/seamora-key/download.astro`) và redirect không dấu `/` cuối (`src/middleware.ts`) hoạt động trơn tru.
4. Kiểm tra, commit, push và deploy:
   ```bash
   cd /Volumes/SS1T/RepoDev/Seamora-IndieLaunch
   npm run check
   git add -A
   git commit -m "release(seamora-key): update CakCak Pro to v<VERSION>"
   git push origin main
   npm run deploy
   curl -sIL "https://seamora.app/vi/app/seamora-key/download?v=<PREV_VERSION>" | grep -iE "^HTTP/|^location:"
   npm run check:indexability -- https://seamora.app
   ```

---

### Bước 9 — Kiểm tra sau phát hành & Dọn dẹp

- [ ] Toàn bộ 7 URL trên Cloudflare R2 (`https://vn-asset.seamora.app/cakcak/download/v<BUILD>/...`) trả về `HTTP 200`.
- [ ] Toàn bộ 7 URL trên GitHub Release `cakcak-<VERSION>` trả về `HTTP 200`.
- [ ] `seamora-app/homebrew-tap` (`Casks/cakcak.rb`) có đúng `version` & `sha256` (`arm` / `intel`).
- [ ] Microsoft Partner Center (`9NKQ1D21TRNQ`) đã nhận gói `cakcak-<MSIX_VERSION>.msixbundle` (`x64` + `arm64`) và chuyển sang trạng thái **In certification** (hoặc chờ chủ dự án xác nhận 2FA nếu bị chặn đăng nhập).
- [ ] `https://seamora.app/vi/products/seamora-key/` và `https://seamora.app/vi/app/seamora-key/download?v=...` hiển thị đúng `<VERSION>`, đủ link R2, Microsoft-signed `.exe`, Microsoft Store, Google Play (`vn.key.seamora.app`), Homebrew và Changelog.
- [ ] Đã thu hồi token tạm `cakcak-release` trên `debianagent` và dọn thư mục tạm trên `winnative` / `/tmp/cakcak-release-<BUILD>` nếu không cần giữ log.

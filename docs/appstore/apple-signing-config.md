# Cấu hình Ký số & Công chứng Apple (macOS)

Tài liệu này lưu lại toàn bộ **thông tin định danh công khai** và quy trình ký số / công chứng (Notarization) của **Seamora Key** trên hệ sinh thái Apple Developer để tái sử dụng cho các bản phát hành sau.

> **Bảo mật:** Tài liệu này **không chứa bất kỳ khóa bí mật nào** (private key `.key`, `.p12`, `.p8` hoặc mật khẩu). Toàn bộ khóa bí mật chỉ lưu cục bộ trong macOS Keychain và thư mục bảo vệ riêng `~/.config/seamora-signing/` (`chmod 700` / `600`, nằm ngoài Git repo).

---

## 1. Thông tin Tài khoản & Ứng dụng

| Mục | Giá trị |
| :--- | :--- |
| **Apple Developer Account** | Nguyen Do Hoang (Individual) |
| **Team ID** | `DUSBV7SFSK` |
| **App Name** | Seamora Key |
| **Bundle ID (App ID)** | `vn.key.seamora.app` *(đã đăng ký Explicit App ID)* |
| **Category** | `public.app-category.utilities` (Utilities / Tiện ích) |
| **Min macOS** | macOS 12.0 Monterey (Universal: Apple Silicon `arm64` + Intel `x86_64`) |
| **Kênh phát hành macOS** | Developer ID Distribution + Apple Notarization (`.dmg` Universal) |
| **Giấy phép** | `GPL-3.0-or-later` |

> **Ghi chú kiến trúc:** Bộ gõ dùng `CGEventTap` + `CGEventPost` và `LaunchAgent` nên phát hành qua **Developer ID + Apple Notarization** thay vì Mac App Store (App Sandbox chặn `CGEventPost` theo Guideline 2.4.5).

---

## 2. Chứng chỉ Ký mã (Developer ID Application)

| Mục | Giá trị |
| :--- | :--- |
| **Loại chứng chỉ** | `Developer ID Application` (G2 Sub-CA) |
| **Common Name (`CN`)** | `Developer ID Application: Nguyen Do Hoang (DUSBV7SFSK)` |
| **Apple Certificate ID** | `SK6ZVGYGT8` |
| **Issuer** | `Developer ID Certification Authority` (`OU=G2, O=Apple Inc.`) |
| **Serial Number** | `77CB38ACE92F6E44043EAA6501CC09B2` |
| **Hiệu lực** | `2026-12-16 20:09:25 UTC` → `2028-01-15 20:09:24 UTC` |
| **SHA-1 Fingerprint** | `59:B8:0E:A2:1A:6F:E3:65:8E:79:96:83:15:C0:68:E7:A7:9B:1D:D2` |
| **SHA-256 Fingerprint** | `AE:FD:EF:B6:98:2C:D3:67:8B:83:97:32:A6:EF:42:D3:31:B4:12:2E:21:26:EC:C3:2D:5D:C6:66:9A:79:B6:44` |
| **Entitlements** | `assets/macos/entitlements.plist` (Hardened Runtime, không bật App Sandbox) |
| **Vị trí khóa cục bộ** | Keychain `login.keychain-db` + bản sao lưu tại `~/.config/seamora-signing/` |

---

## 3. Khóa API Công chứng Apple (App Store Connect API / Notary Service)

| Mục | Giá trị |
| :--- | :--- |
| **Tên khóa** | `Seamora Key Notary` |
| **Quyền (Access Role)** | `Developer` |
| **Key ID** | `FP37DMW53L` |
| **Issuer ID** | `69a6de97-3215-47e3-e053-5b8c7c11a4d1` |
| **Notarytool Keychain Profile** | `seamora-notary` |
| **Đường dẫn file `.p8` cục bộ** | `~/.config/seamora-signing/AuthKey_FP37DMW53L.p8` *(chỉ tải 1 lần từ Apple — cần sao lưu an toàn ngoài Git)* |

---

## 4. Lệnh Tái sử dụng cho Các Bản Phát hành Sau

### Kiểm tra chứng chỉ & cấu hình notary trên máy hiện tại

```bash
security find-identity -v -p codesigning
xcrun notarytool history --keychain-profile "seamora-notary"
```

### Build Universal + Ký Developer ID + Công chứng Apple + Staple `.dmg`

```bash
./scripts/build-macos-app.sh --universal --dmg --notarize
```

*(Script tự nhận diện chứng chỉ `Developer ID Application: Nguyen Do Hoang (DUSBV7SFSK)` và profile `seamora-notary`. Có thể ghi đè bằng `CODESIGN_IDENTITY="..." NOTARY_PROFILE="..."`.)*

### Kiểm tra sau khi ký & công chứng

```bash
codesign --verify --deep --strict --verbose=2 dist/CakCak.app
xcrun stapler validate dist/CakCak.app
xcrun stapler validate dist/cakcak-<VERSION>-universal.dmg
spctl --assess -vv --type execute dist/CakCak.app
spctl --assess -vv --type open --context context:primary-signature dist/cakcak-<VERSION>-universal.dmg
```

### Khôi phục cấu hình trên máy Mac mới (hoặc CI Runner)

1. Xuất `.p12` từ Keychain hoặc ghép lại từ bản sao lưu cục bộ `~/.config/seamora-signing/` (`developer-id-app.key` + `developerID_application.pem`) rồi import vào Keychain:

```bash
security import developer-id-app.p12 -k ~/Library/Keychains/login.keychain-db -P "<PASSWORD>" \
  -T /usr/bin/codesign -T /usr/bin/productsign -T /usr/bin/security
```

2. Nạp lại profile `notarytool`:

```bash
xcrun notarytool store-credentials "seamora-notary" \
  --key "$HOME/.config/seamora-signing/AuthKey_FP37DMW53L.p8" \
  --key-id "FP37DMW53L" \
  --issuer "69a6de97-3215-47e3-e053-5b8c7c11a4d1"
```

### Biến Secrets gợi ý nếu đưa lên GitHub Actions

- `APPLE_DEVELOPER_ID_P12_BASE64` — nội dung base64 của file `.p12`
- `APPLE_DEVELOPER_ID_P12_PASSWORD` — mật khẩu mở file `.p12`
- `APPLE_NOTARY_KEY_BASE64` — nội dung base64 của `AuthKey_FP37DMW53L.p8`
- `APPLE_NOTARY_KEY_ID` = `FP37DMW53L`
- `APPLE_NOTARY_ISSUER_ID` = `69a6de97-3215-47e3-e053-5b8c7c11a4d1`

---

## 5. Lịch sử Công chứng (Notarization Log)

| Phiên bản | Build / Tag | Tệp `.dmg` | Submission ID | Kết quả | SHA-256 |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `2026.12.16` | `20261216` | `seamora-key-2026.12.16-universal.dmg` | `93c7c7b7-d8c5-4903-8aa4-f96f57fa5b4d` | `Accepted` (Stapled + `spctl` OK) | `675c4b2c264187dc4033ab51a784da996d18d2157755e2191d36ccd0738a962f` |
| `2026.12.18` | `20261218` | `seamora-key-2026.12.18-macos-arm64.dmg` | `5e802ea4-7251-4015-8c4f-3e2361c21bf9` | `Accepted` (Stapled + `spctl` OK) | `1d01711f96b6a5d8c6b38a3cb73be105893835eb8984eaabcd439e085e1fdab6` |
| `2026.12.18` | `20261218` | `seamora-key-2026.12.18-macos-x86_64.dmg` | `7869e9c4-0198-4cc3-b9b6-0cfd1baf06f0` | `Accepted` (Stapled + `spctl` OK) | `bca04d7a0e3625426f8356c0c5af998cb31d13bed5948acad56ab4dde9908f0d` |
| `2026.12.22` | `20261222` | `cakcak-2026.12.22-macos-arm64.dmg` | `c3d71301-751b-491a-aade-5f175c5cc6b0` | `Accepted` (Stapled + `spctl` OK) | `9b717c8ee5738442626381e3b4e950142482e0592d021342430d56aa21e2cb7b` |
| `2026.12.22` | `20261222` | `cakcak-2026.12.22-macos-x86_64.dmg` | `a5bf7b56-513c-4ef9-a5d4-01a8895fa579` | `Accepted` (Stapled + `spctl` OK) | `7341c882440c9f22fbd8c418526689beb770b60c35dcfbdc55f2ebf28e55feda` |

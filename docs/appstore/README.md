# Tài nguyên Phát hành macOS — Seamora Key (`2026.12.16` / Build `20261216`)

Thư mục này lưu trữ trọn bộ tài liệu giới thiệu tiếng Việt, ảnh chụp màn hình thật, ảnh quảng bá độ phân giải 2560×1600 (chuẩn 16:10), biểu tượng ứng dụng và thông tin cấu hình ký số / công chứng Apple cho **Seamora Key**.

## Cấu trúc Thư mục

| Đường dẫn | Nội dung |
| :--- | :--- |
| [listing-vi.md](listing-vi.md) | Văn bản giới thiệu sản phẩm đầy đủ bằng tiếng Việt (Tên, Phụ đề, Promotional Text, Từ khóa, Mô tả chi tiết, Có gì mới `2026.12.16`, Hướng dẫn cài đặt, Quyền riêng tư) |
| [apple-signing-config.md](apple-signing-config.md) | Thông tin định danh Apple Developer (Team ID, Bundle ID, chứng chỉ `Developer ID Application`, khóa API `notarytool`, biên nhận công chứng và lệnh tái sử dụng — **không chứa khóa bí mật**) |
| `assets/app-icon-1024.png` | Biểu tượng macOS 1024×1024 (Seam Ribbon) |
| `assets/app-icon-flat-1024.png` | Biểu tượng phẳng 1024×1024 |
| `assets/banner-01-hero-vi.png` | Banner giới thiệu chính 2560×1600 — Tổng quan Seamora Key |
| `assets/banner-02-smart-typing-vi.png` | Banner 2560×1600 — Smart Switch & Telex tốc ký |
| `assets/banner-03-converter-shortcuts-vi.png` | Banner 2560×1600 — Chuyển mã 7 bảng mã & Gõ tắt văn bản |
| `assets/banner-04-excluded-apps-vi.png` | Banner 2560×1600 — Loại trừ ứng dụng & tối ưu lập trình viên |
| `assets/banner-05-opensource-security-vi.png` | Banner 2560×1600 — Bảo mật, Apple Notarized & Mã nguồn mở GPL-3.0 |
| `screenshots/01-main-basic-vi.png` | Ảnh chụp thật cửa sổ chính — Tab Cơ bản |
| `screenshots/02-main-advanced-vi.png` | Ảnh chụp thật cửa sổ chính — Tab Nâng cao |
| `screenshots/03-converter-vi.png` | Ảnh chụp thật Công cụ chuyển mã |
| `screenshots/04-shortcuts-vi.png` | Ảnh chụp thật Trình soạn gõ tắt văn bản |
| `screenshots/05-excluded-apps-vi.png` | Ảnh chụp thật Quản lý Ứng dụng loại trừ |
| `screenshots/06-about-vi.png` | Ảnh chụp thật Cửa sổ Thông tin (`v2026.12.16`, `GPL-3.0-or-later`) |

## Biên nhận Bản Phát hành `2026.12.16` (Build `20261216`)

- **Gói phân phối macOS:** `seamora-key-2026.12.16-universal.dmg` (Apple Silicon `arm64` + Intel `x86_64`, ~5.88 MB)
- **SHA-256:** `675c4b2c264187dc4033ab51a784da996d18d2157755e2191d36ccd0738a962f`
- **Chữ ký mã:** `Developer ID Application: Nguyen Do Hoang (DUSBV7SFSK)` (`SK6ZVGYGT8`, Hardened Runtime)
- **Apple Notarization Submission ID:** `93c7c7b7-d8c5-4903-8aa4-f96f57fa5b4d` — **Status: `Accepted`** (đã staple ticket vào cả `.dmg` và `.app`)
- **Kiểm định Gatekeeper (`spctl`):** `accepted` · `source=Notarized Developer ID`
- **Git Tag:** `20261216`

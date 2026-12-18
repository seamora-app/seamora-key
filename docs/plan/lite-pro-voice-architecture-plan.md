# seamora-key — Kế hoạch Kiến trúc Tách biệt Bản Lite & Bản Pro (Chuẩn bị cho Voice Typing)

> **Phạm vi tài liệu:** Chỉ thiết kế **kiến trúc tách biệt giữa bản Lite và bản Pro**, ranh giới module/crate, cổng kết nối trừu tượng (port/trait), cấu hình build profile, đóng gói phân phối và quy tắc đồng tồn tại giữa 2 bản trên macOS, Windows (và tương thích sẵn với kế hoạch Linux).
> **Ngoài phạm vi:** **Chưa đề cập chi tiết triển khai tính năng Voice Typing** (không đi sâu vào thu âm, VAD, lựa chọn mô hình/engine nhận dạng giọng nói, định dạng model, xử lý âm thanh hay giao diện chi tiết của voice). Phần đó sẽ nằm ở một bản kế hoạch riêng cắm thẳng vào crate của bản Pro.
> **Mục tiêu cốt lõi:**
> - **Bản Lite (`CacCac` / `Seamora Key`):** Giữ nguyên 100% hành vi, dung lượng siêu nhỏ (~5 MB), không kéo bất kỳ thư viện âm thanh/ML/mạng nào, không xin thêm quyền hệ điều hành (không có quyền Microphone).
> - **Bản Pro (`CacCac Pro` / `Seamora Key Pro`):** Kế thừa toàn bộ lõi gõ tiếng Việt và giao diện của bản Lite, đồng thời mở sẵn phần mở rộng (extension crate + UI slot + quyền OS + build profile riêng) để tích hợp **Nhập liệu bằng giọng nói (Voice Typing)** mà không làm phình dung lượng hay ảnh hưởng độ ổn định của bản Lite.

---

## 1. Phân tích & So sánh Các Phương án Tách Bản Lite / Pro

Trong hệ sinh thái Cargo/Rust, có 4 hướng phổ biến để phát hành 2 phiên bản từ cùng một mã nguồn:

| Tiêu chí | **A. Shared App Lib (`seamora-app`) + 2 Binary Crates (`seamora-key` Lite & `seamora-key-pro` Pro)** | B. Một binary crate duy nhất với Cargo Feature (`--features pro`) | C. Plugin động (`.dylib` / `.dll`) tải lúc chạy | D. Tách 2 repository riêng |
|---|---|---|---|---|
| **Chống rò rỉ dependency sang Lite** | **Tuyệt đối** — `crates/seamora-key/Cargo.toml` không hề khai báo `seamora-voice`; kể cả `cargo test --workspace` cũng không thể hợp nhất feature vào bản Lite | Dễ vướng *Cargo feature unification* trong workspace nếu một member hoặc test vô tình bật `pro` | Tách được ở tầng đóng gói nhưng phức tạp khi kiểm soát phụ thuộc | Tách hoàn toàn nhưng lặp code |
| **Độ sạch mã nguồn** | **Rất cao** — dùng Dependency Inversion (trait) thay vì rải `#[cfg(feature = "pro")]` khắp UI/App | Dễ phát sinh nhiều nhánh `#[cfg(feature = "pro")]` đan xen trong `app.rs` và `ui/` | Cần lớp FFI C-ABI, dễ vỡ ABI giữa các bản build Rust | Trùng lặp code, dễ lệch bug fix |
| **Build song song 2 profile** | **Rất thuận tiện** — 2 target binary riêng (`seamora-key` và `seamora-key-pro`) + 2 Cargo profile riêng (`release-lite`, `release-pro`), cache không đè nhau | Dùng cùng tên binary nên build 2 bản liên tiếp dễ ghi đè nhau trong `target/` | Cần quy trình ký & đóng gói nhiều file nhị phân riêng lẻ | Nhân đôi pipeline CI |
| **Ký mã & Notarization (macOS/Win)** | **Đơn giản, chuẩn OS** — mỗi bản có `Info.plist`, `entitlements.plist` và `build.rs` riêng biệt | Phải rẽ nhánh `CARGO_FEATURE_PRO` trong `build.rs` và script đóng gói | Phức tạp với macOS Hardened Runtime (`library validation`) | Tốn công đồng bộ |
| **Quyết định** | **CHỌN (Kiến trúc chính)** | Không chọn làm cơ chế chính | Loại bỏ | Loại bỏ |

> **Kết luận kiến trúc:** Áp dụng **Phương án A — Shared Library + Thin Edition Binaries (Hexagonal / Ports & Adapters)**:
> - Tách phần dùng chung thành thư viện `seamora-app`, giao tiếp với tính năng giọng nói chỉ qua một **contract crate siêu nhẹ không phụ thuộc ngoài** (`seamora-voice-api`).
> - Bản **Lite** (`crates/seamora-key`) là binary mỏng (~30 dòng) chỉ gắn `NoopVoiceController` — **0 byte code voice, 0 dependency ngoài**.
> - Bản **Pro** (`crates/seamora-key-pro`) là binary mỏng (~40 dòng) gắn triển khai thật từ `crates/seamora-voice` — mọi phụ thuộc nặng của voice bị cô lập hoàn toàn trong `crates/seamora-voice`.

---

## 2. Sơ đồ Workspace & Ranh giới Phụ thuộc (Dependency Firewall)

### 2.1 Cấu trúc thư mục Workspace mới

```text
seamora-key/
├── Cargo.toml                         # Workspace + [profile.release-lite] & [profile.release-pro]
├── crates/
│   ├── seamora-core/                  # (Giữ nguyên) #![forbid(unsafe_code)], 0 OS dep, chỉ unicode-normalization
│   ├── seamora-voice-api/             # (Mới) #![forbid(unsafe_code)], 0 dep — Edition, trait & DTO trừu tượng
│   ├── seamora-platform/              # (Mở rộng nhẹ) OS hook, startup, lock, + TextInjector tái sử dụng
│   ├── seamora-app/                   # (Mới — tách từ seamora-key) Thư viện GUI iced + daemon dùng chung
│   ├── seamora-key/                   # (Lite binary — giữ nguyên tên gói) Binary mỏng gắn NoopVoiceController
│   ├── seamora-voice/                 # (Mới — Pro-only) Crate cài đặt voice (stub ở giai đoạn kiến trúc)
│   └── seamora-key-pro/               # (Mới — Pro binary) Binary mỏng gắn ProVoiceController từ seamora-voice
├── assets/
│   ├── macos/
│   │   ├── Info.plist                 # Metadata bản Lite (KHÔNG có quyền Microphone)
│   │   ├── Info.pro.plist             # Metadata bản Pro (có NSMicrophoneUsageDescription)
│   │   ├── entitlements.plist         # Entitlements bản Lite (Hardened Runtime tối giản)
│   │   └── entitlements.pro.plist     # Entitlements bản Pro (+ com.apple.security.device.audio-input)
│   └── windows/
│       └── app.manifest               # PerMonitorV2 DPI manifest (dùng chung)
└── scripts/
    ├── build-macos-app.sh             # Hỗ trợ --edition lite|pro|both
    └── build-windows.ps1              # Hỗ trợ -Edition Lite|Pro|Both
```

### 2.2 Biểu đồ phụ thuộc giữa các Crate

```mermaid
flowchart TD
    Core["seamora-core (pure Rust, #![forbid(unsafe_code)])"]
    VoiceApi["seamora-voice-api (pure Rust, 0 deps)"]
    Platform["seamora-platform (OS hooks + TextInjector)"]
    App["seamora-app (Shared iced GUI + Daemon)"]
    VoiceImpl["seamora-voice (Pro-only crate — Voice Engine)"]
    LiteBin["seamora-key (Lite Binary — release-lite)"]
    ProBin["seamora-key-pro (Pro Binary — release-pro)"]

    Platform --> Core
    App --> Core
    App --> Platform
    App --> VoiceApi

    LiteBin --> App
    LiteBin --> VoiceApi

    VoiceImpl --> VoiceApi
    ProBin --> App
    ProBin --> VoiceApi
    ProBin --> VoiceImpl
```

### 2.3 Các bất biến kiến trúc (Invariants)

1. **`seamora-core` bất biến tuyệt đối:** Không bao giờ thêm phụ thuộc OS, không thêm khái niệm voice/audio, giữ `#![forbid(unsafe_code)]` và toàn bộ ~886k corpus assertions.
2. **Tường lửa phụ thuộc cho bản Lite:** `cargo tree -p seamora-key` **tuyệt đối không được chứa** `seamora-voice`, `wgpu`, `naga`, `resvg`, hay bất kỳ crate âm thanh/ML/HTTP nào.
3. **Không dùng `#[cfg(feature = "...")]` rải rác trong nghiệp vụ:** `seamora-app` chỉ dựa vào `Edition` và trait từ `seamora-voice-api` để hiển thị hoặc ẩn hoàn toàn phần mở rộng Pro.
4. **Giữ nguyên tên crate/binary bản Lite (`seamora-key`):** Toàn bộ lệnh dev hiện tại (`cargo run -p seamora-key`), đường dẫn cấu hình cũ và trải nghiệm nâng cấp của người dùng hiện tại không bị phá vỡ.

---

## 3. Ranh giới Giao tiếp (Ports & Extension Points)

> Mục này chỉ định nghĩa **hợp đồng giao tiếp** ở tầng kiến trúc để tách hoàn toàn `seamora-app` khỏi cách triển khai cụ thể của Voice Typing sau này.

### 3.1 `crates/seamora-voice-api` — Hợp đồng Trừu tượng (0 dependency)

Định nghĩa tối thiểu 4 khái niệm để `seamora-app` làm việc đồng nhất cho cả Lite và Pro:

- **`Edition`:** `Lite | Pro` — xác định nhãn sản phẩm, tiêu đề cửa sổ, thẻ phiên bản, đường dẫn tài nguyên và phần UI mở rộng.
- **`VoiceStatus` & `VoicePermissionStatus`:** Trạng thái cấp cao hiển thị trên UI/tray (vd: `Unavailable`, `Idle`, `Active`, `Busy`, `Error`) và trạng thái quyền OS (`NotRequired`, `Granted`, `NeedsMicrophone`, `Denied`).
- **`VoiceEvent`:** Kênh sự kiện đẩy ngược từ `seamora-voice` về vòng lặp chính của `seamora-app` (chuyển trạng thái, thay đổi quyền, yêu cầu chèn văn bản hoàn chỉnh `TextReady(String)`, hoặc báo lỗi).
- **`VoiceController` (trait):** Cổng điều khiển vòng đời (`start`, `stop`, `toggle`, `reload_settings`, `status`, `permission_status`, `is_available`).
  - Bản **Lite** dùng `NoopVoiceController` (zero-sized struct, `is_available() == false`, mọi hàm là no-op).
  - Bản **Pro** dùng triển khai thật từ `crates/seamora-voice`.

### 3.2 `crates/seamora-platform` — Tái sử dụng `TextInjector` An toàn

Hiện tại logic bơm văn bản vào ứng dụng đích nằm bên trong `macos/hook.rs` (`CGEventKeyboardSetUnicodeString`) và `windows/hook.rs` (`SendInput` + `KEYEVENTF_UNICODE`). Để bản Pro có thể đưa kết quả từ giọng nói vào bất kỳ ô nhập liệu nào mà **không viết lại cơ chế bơm phím và không đánh mất bảo vệ bảo mật**:

- Tách một cổng **`TextInjector`** dùng chung trong `seamora-platform`:
  - Tái sử dụng cùng `INJECTION_MARKER` để keyboard hook không bao giờ bắt nhầm chuỗi vừa bơm.
  - Tôn trọng cùng bộ **bảo vệ an ninh OS**: chặn bơm văn bản vào ô mật khẩu (`IsSecureEventInputEnabled` trên macOS, `ES_PASSWORD` & kiểm tra UIPI integrity trên Windows) và tôn trọng danh sách ứng dụng loại trừ (`ExcludedApps`) nếu cần.
  - Phối hợp trạng thái với `HookProcessor`: tự động gọi `reset_word()` trước khi bơm chuỗi từ giọng nói để bộ đệm từ đang gõ dở bằng bàn phím không bị dính/lệch ký tự.

### 3.3 Điểm mở rộng Giao diện trong `seamora-app`

| Vị trí UI | Bản Lite (`Edition::Lite`) | Bản Pro (`Edition::Pro`) |
|---|---|---|
| **Tên hiển thị (VI / EN)** | `CacCac` / `Seamora Key` | `CacCac Pro` / `Seamora Key Pro` (hoặc nhãn pill `PRO` bên cạnh phiên bản) |
| **Thanh tab cửa sổ chính** | `Cơ bản` \| `Nâng cao` *(giữ nguyên 100%)* | `Cơ bản` \| `Nâng cao` \| `Giọng nói` *(tab thứ 3 gọi vào slot UI của Pro)* |
| **Khay hệ thống / Menu bar** | Menu hiện tại *(giữ nguyên 100%)* | Bổ sung mục trạng thái / bật-tắt nhanh cho Voice |
| **Banner quyền OS (macOS)** | Chỉ kiểm tra Accessibility | Tổng hợp Accessibility + trạng thái quyền từ `VoiceController` (khi cần) |
| **Màn hình About** | Ghi nhận bản `Lite` (hoặc chuẩn) | Ghi nhận bản `Pro` + danh mục thư viện mở rộng (khi có) |

---

## 4. Thiết kế 2 Build Profile & Tối ưu Dung lượng

### 4.1 Cấu hình Cargo Profiles trong `Cargo.toml` gốc

Tạo 2 profile riêng biệt kế thừa từ `[profile.release]` để tối ưu đúng mục tiêu của từng phiên bản và **tách thư mục build cache** (`target/release-lite` vs `target/release-pro`):

```toml
# Profile mặc định (giữ tương thích lệnh `cargo test --workspace --release`)
[profile.release]
lto = "thin"
codegen-units = 1
strip = "symbols"
panic = "unwind"

# Profile 1: Bản Lite — ưu tiên dung lượng bundle nhỏ nhất, khởi động tức thì
[profile.release-lite]
inherits = "release"
opt-level = "s"          # Tối ưu kích thước binary (kiểm chứng benchmark với "z" và 3)
lto = "fat"              # Loại bỏ tối đa mã thừa giữa các crate
codegen-units = 1
strip = "symbols"
panic = "unwind"         # Bắt buộc giữ unwind vì CGEventTap / WH_KEYBOARD_LL dùng catch_unwind

# Giữ hot-path xử lý gõ phím ở mức tốc độ tối đa ngay cả trong bản Lite
[profile.release-lite.package.seamora-core]
opt-level = 3

# Profile 2: Bản Pro — ưu tiên hiệu năng thực thi thời gian thực & tốc độ link cho dependency lớn
[profile.release-pro]
inherits = "release"
opt-level = 3
lto = "thin"
codegen-units = 1
strip = "symbols"
panic = "unwind"
```

### 4.2 Ma trận Lệnh Build & Mục tiêu Dung lượng

| Phiên bản | Lệnh Cargo | Thư mục output Cargo | Định hướng dung lượng bundle |
|---|---|---|---|
| **Lite** | `cargo build -p seamora-key --profile release-lite` | `target/release-lite/seamora-key(.exe)` | **Siêu gọn** (~4–6 MB đơn kiến trúc, ~9–11 MB macOS Universal) — tương đương hoặc nhỏ hơn hiện tại |
| **Pro** | `cargo build -p seamora-key-pro --profile release-pro` | `target/release-pro/seamora-key-pro(.exe)` | **Lớn hơn** (chứa thêm phần mở rộng `seamora-voice` và tài nguyên/runtime đi kèm của Pro) |

> **Lưu ý về tài sản nặng của Pro (nếu phát sinh về sau):** Kiến trúc thư mục dữ liệu người dùng (`<config_dir>/voice/` hoặc `<cache_dir>/seamora-key/voice/`) cho phép bản Pro tách rõ *binary ứng dụng* với *dữ liệu tải thêm* nếu cần, hoàn toàn không liên quan tới bản Lite.

---

## 5. Định danh Hệ điều hành, Quyền hạn & Đồng tồn tại (Lite ↔ Pro)

Đây là điểm quyết định để người dùng có thể dùng thử, nâng cấp từ Lite lên Pro, hoặc quay lại Lite mà không mất dữ liệu và không xung đột hệ thống.

### 5.1 Bảng Định danh & Đóng gói

| Thuộc tính | Bản Lite | Bản Pro |
|---|---|---|
| **Binary / Package** | `seamora-key` (`seamora-key.exe`) | `seamora-key-pro` (`seamora-key-pro.exe`) |
| **macOS Bundle ID** | `vn.key.seamora.app` *(giữ nguyên)* | `vn.key.seamora.pro` |
| **macOS App / DMG** | `seamora-key.app` / `seamora-key-<ver>-universal.dmg` | `seamora-key-pro.app` / `seamora-key-pro-<ver>-universal.dmg` |
| **macOS Entitlements** | `assets/macos/entitlements.plist` *(không quyền Mic)* | `assets/macos/entitlements.pro.plist` *(+ `com.apple.security.device.audio-input`)* |
| **macOS Privacy Keys** | Không có `NSMicrophoneUsageDescription` | Có `NSMicrophoneUsageDescription` trong `Info.pro.plist` |
| **Windows Executable** | `dist\seamora-key.exe` (+ SHA-256) | `dist\seamora-key-pro.exe` (+ SHA-256) |
| **Windows File Metadata** | `ProductName = Seamora Key` (`crates/seamora-key/build.rs`) | `ProductName = Seamora Key Pro` (`crates/seamora-key-pro/build.rs`) |
| **Autostart Entry** | macOS: `vn.key.seamora.app.plist`<br>Win: `HKCU\...\Run\seamora-key` | macOS: `vn.key.seamora.pro.plist`<br>Win: `HKCU\...\Run\seamora-key-pro` |

### 5.2 Quy tắc Dùng chung Cấu hình & Chống Chạy Song song

1. **Dùng chung thư mục cấu hình lõi (`seamora-key/`):**
   - macOS: `~/Library/Application Support/seamora-key/`
   - Windows: `%LOCALAPPDATA%\seamora-key\`
   - Các tệp lõi (`settings.ini`, `shortcuts.ini`, `excluded_apps.ini`, `app_modes.ini`) dùng chung 100%. Người dùng chuyển từ Lite sang Pro (hoặc ngược lại) giữ nguyên toàn bộ kiểu gõ, gõ tắt, Smart Switch và danh sách loại trừ.
2. **Tách riêng tệp cấu hình Pro (`voice.ini`):**
   - Mọi tùy chọn riêng của Pro nằm trong `voice.ini` (chỉ được đọc/ghi bởi bản Pro).
   - Bản Lite **không đọc và không ghi đè `voice.ini`**, đảm bảo lưu cài đặt ở bản Lite không làm mất thiết lập của bản Pro.
3. **Khóa đơn tiến trình dùng chung giữa Lite và Pro (Mutual Exclusion):**
   - Tuyệt đối **không cho phép Lite và Pro chạy đồng thời** trên cùng một phiên người dùng vì 2 hook bàn phím toàn cục (`CGEventTap` / `WH_KEYBOARD_LL`) sẽ tranh chấp và nhân đôi ký tự.
   - Cả 2 bản cùng sử dụng **chung một khóa đơn tiến trình** (`seamora-key.lock` trên macOS, `Local\vn.key.seamora.app.2026` trên Windows). Nếu bản kia đang chạy, hiển thị thông báo rõ ràng thay vì chạy song song.
4. **Bàn giao Autostart sạch sẽ:**
   - Khi người dùng bật *"Khởi động cùng hệ thống"* ở bản Pro, `StartupAdapter` đồng thời gỡ đăng ký autostart của bản Lite (nếu đang bật) và ngược lại — tránh tình trạng khởi động lại máy sinh ra 2 tiến trình cạnh tranh khóa.

---

## 6. Kịch bản Đóng gói & Pipeline CI/CD

### 6.1 Mở rộng Script Đóng gói

- **macOS (`scripts/build-macos-app.sh`):**
  - Thêm cờ `--edition lite|pro|both` (mặc định `lite` để tương thích ngược):
    - `lite`: build `-p seamora-key --profile release-lite`, dùng `Info.plist` + `entitlements.plist` → `dist/seamora-key.app` & `dist/seamora-key-<ver>-<arch>.dmg`.
    - `pro`: build `-p seamora-key-pro --profile release-pro`, dùng `Info.pro.plist` + `entitlements.pro.plist` → `dist/seamora-key-pro.app` & `dist/seamora-key-pro-<ver>-<arch>.dmg`.
    - `both`: lần lượt build, ký và đóng gói cả 2 bản vào `dist/`.
- **Windows (`scripts/build-windows.ps1`):**
  - Thêm tham số `-Edition Lite|Pro|Both` (mặc định `Lite`):
    - `Lite`: build `-p seamora-key --profile release-lite` → `dist\seamora-key.exe` + `dist\seamora-key.exe@Hash.txt`.
    - `Pro`: build `-p seamora-key-pro --profile release-pro` → `dist\seamora-key-pro.exe` + `dist\seamora-key-pro.exe@Hash.txt`.
    - `Both`: build cả 2 bản và xuất checksum riêng cho từng file.

### 6.2 Cập nhật CI (`.github/workflows/ci.yml`)

- **Job `check`:**
  - `cargo fmt --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - **Cổng kiểm định tường lửa Lite (Dependency Firewall Gate):** Kiểm tra `cargo tree -p seamora-key` không chứa `seamora-voice`, `wgpu`, `naga`.
- **Job `test-core`:** Giữ nguyên `cargo test -p seamora-core --release` (~886k assertions).
- **Job `build-macos` & `build-windows`:**
  - Chạy `cargo test --workspace --release`.
  - Build ma trận 2 phiên bản (`lite` và `pro`), ghi log kích thước binary từng bản và tải lên 2 artifact tách biệt (`seamora-key-*` và `seamora-key-pro-*`).

---

## 7. Lộ trình Triển khai Kiến trúc (Trước khi Implement Voice Typing)

Lộ trình chia 4 pha nhỏ, độc lập kiểm thử và giữ 100% ổn định bản Lite sau từng pha:

| Pha | Mục tiêu | Đầu ra chính | Tiêu chí nghiệm thu |
|---|---|---|---|
| **Phase 0** | Tạo lớp hợp đồng & cấu hình mở rộng | `crates/seamora-voice-api` (`Edition`, `VoiceController`, `NoopVoiceController`, `VoiceEvent`, `VoiceStatus`), helper đường dẫn `voice_config_path()` trong `seamora-platform` | `cargo clippy` + `cargo test --workspace --release` xanh; `seamora-voice-api` có 0 dependency |
| **Phase 1** | Tách `seamora-app` & dựng 2 binary Lite/Pro | Chuyển GUI/daemon sang `crates/seamora-app`; giữ `crates/seamora-key` làm Lite binary; thêm `crates/seamora-voice` (stub) và `crates/seamora-key-pro` (Pro binary + slot tab *Giọng nói* placeholder) | Bản Lite hoạt động y hệt hiện tại; bản Pro chạy được với nhãn Pro & stub; `cargo tree -p seamora-key` không chứa `seamora-voice` |
| **Phase 2** | Cổng `TextInjector` & đồng tồn tại Lite/Pro | Tách `TextInjector` dùng chung trong `seamora-platform` (kèm `reset_word()` & OS security guards); xác minh shared lock giữa Lite & Pro; bàn giao autostart sạch | Không thể mở đồng thời Lite và Pro; chuyển qua lại Lite ↔ Pro giữ nguyên `settings.ini` và không xóa `voice.ini`; test `TextInjector` qua unit/integration tests |
| **Phase 3** | 2 Cargo profiles, script đóng gói & CI | `[profile.release-lite]` & `[profile.release-pro]`; `Info.pro.plist` & `entitlements.pro.plist`; `--edition lite\|pro\|both` trên macOS & Windows; cập nhật CI + size check | Build ra đủ 2 bộ artifact Lite và Pro độc lập trên macOS và Windows; Lite không có quyền Microphone và dung lượng giữ ở mức tối ưu |

> **Điểm bàn giao sang kế hoạch tiếp theo (Phase 4 — Ngoài phạm vi tài liệu này):**
> Sau khi hoàn tất Phase 0–3, việc triển khai tính năng **Voice Typing** thực tế sẽ chỉ tập trung bên trong `crates/seamora-voice` (và UI chi tiết của tab *Giọng nói* trên bản Pro), không cần sửa kiến trúc lõi `seamora-core` và không làm thay đổi dù chỉ 1 byte của bản Lite.

# seamora-key — Kế hoạch Mở rộng Tính năng theo Nhu cầu Cộng đồng (Tinh tế, VOZ, Kế toán, Otofun)

> **Phạm vi tài liệu:** Workspace Rust `seamora-key/` (`seamora-core`, `seamora-platform`, `seamora-app`, `seamora-key`, `seamora-key-pro`, `scripts/`, `docs/featues/index.html`).
> **Mục tiêu:** Bổ sung có chọn lọc các tính năng thiết thực nhất mà người dùng Việt Nam trên **Tinh tế** (macOS/Tech/Power Users), **VOZ** (IT/Dev/Game thủ/AutoCAD/Windows chuyên sâu), **Cộng đồng Kế toán** (Webketoan/HTKK/MISA/Fast/Excel) và **Otofun** (Văn phòng/Doanh nghiệp/Thực dụng) mong muốn — đưa **CacCac / Seamora Key** đạt mức sẵn sàng thay thế trọn vẹn UniKey, EVKey và OpenKey trong mọi bối cảnh làm việc.
> **Ngoài phạm vi:**
> - Chi tiết kỹ thuật của **Voice Typing (Pro)** (xem `docs/plan/lite-pro-voice-architecture-plan.md`).
> - Chi tiết hỗ trợ **Linux (Wayland/X11)** (xem `docs/plan/linux-support-plan.md`).
>
> **Bất biến kiến trúc (khớp `AGENTS.md`):**
> - Giữ vững 3 nguyên tắc sản phẩm: **liền mạch (seamless)** — **nhỏ gọn (compact)** — **nhanh (fast)**.
> - `seamora-core` duy trì `#![forbid(unsafe_code)]`, 0 phụ thuộc OS và tối giản dependency ngoài (chỉ `unicode-normalization`).
> - Không kéo `wgpu`, `naga`, `resvg`, `tokio`, hay HTTP client tự chạy nền vào bản Lite; giữ nguyên `iced` (`tiny-skia` + `canvas`) thuần CPU, 0 cửa sổ khi ẩn xuống khay, mặc định **0 kết nối mạng**.
> - Bảo toàn **100% pass trên corpus tiếng Việt/Anh (~886k assertions)** trong `cargo test -p seamora-core --release`.
> - **Không làm suy yếu bảo vệ bảo mật OS:** giữ `IsSecureEventInputEnabled` & Accessibility (macOS), `ES_PASSWORD` & kiểm tra UIPI (Windows), single-instance lock.
> - Tương thích ngược 100% với cấu hình `settings.ini`, `shortcuts.ini`, `excluded_apps.ini`, `app_modes.ini` hiện có (mọi key mới đều có giá trị mặc định an toàn).
> - Toàn bộ giao diện mới phải hỗ trợ **song ngữ VI / EN** (`seamora_core::i18n::t`) và cô lập mã đặc thù OS sau `#[cfg(target_os = "...")]`.
> - Mọi Phase phải đạt đủ 4 cổng kiểm định:
>   1. `cargo fmt --check`
>   2. `cargo clippy --workspace --all-targets -- -D warnings`
>   3. `cargo test --workspace --release`
>   4. `cargo tree -p seamora-key` không chứa `wgpu`, `naga`, `resvg`, `seamora-voice`

---

## 1. Đánh giá Hiện trạng & Bản đồ Nhu cầu 4 Cộng đồng

### 1.1 Hai khoảng trống kỹ thuật cần xử lý sớm trong mã nguồn hiện tại

Qua đối chiếu `docs/featues/index.html` với mã nguồn thực tế, có 2 khoảng trống đang tác động trực tiếp đến khả năng sử dụng thực tế của kế toán, kỹ sư và dân văn phòng:

1. **Tùy chọn `Bảng mã` (`Options::encoding`) chưa nối vào luồng gõ trực tiếp:**
   - Hiện `crates/seamora-app/src/ui/main_window.rs` hiển thị chọn 7 bảng mã (`Unicode NFC/NFD`, `TCVN3`, `VNI Windows`, `VIQR`, `CP1258`, `VISCII`) và `crates/seamora-core/src/settings.rs` lưu `Encoding=...`.
   - Tuy nhiên, `HookProcessor` (`crates/seamora-platform/src/hook/processor.rs`) và 2 hook OS (`windows/hook.rs`, `macos/hook.rs`) hiện luôn bơm thẳng chuỗi Unicode NFC mà chưa chuyển đổi theo `options.encoding`. Người dùng kế toán/AutoCAD chọn `TCVN3 (ABC)` hay `VNI Windows` để gõ vào biểu mẫu `.VnTime` / `VNI-Times` sẽ vẫn nhận Unicode.
2. **Chiến lược chèn phím (`DeliveryMode`) còn cứng nhắc & chưa cho cấu hình theo app:**
   - **macOS (`crates/seamora-platform/src/macos/context.rs`):** `GUARD_CHAR_BUNDLE_PREFIXES` đang hardcode, thiếu nhiều app phổ biến tại Việt Nam (Zalo, Notion, Figma, Obsidian, JetBrains, Cursor, Zed, Telegram) và người dùng không thể tự điều chỉnh khi gặp lỗi đúp chữ/nuốt phím.
   - **Windows (`crates/seamora-platform/src/windows/hook.rs`):** Mọi cửa sổ không thuộc lớp `Edit`/`RichEdit` đều dùng `DeliveryMode::GuardChar` (`U+202F`), bao gồm cả Terminal, AutoCAD, HTKK, Remote Desktop — dễ gây ký tự ô vuông/lệch con trỏ trên phần mềm cũ; đồng thời chưa có chế độ chèn qua **Clipboard** cho HTKK/MISA/Java/VB6.

### 1.2 Tổng hợp nhu cầu thiếu theo từng cộng đồng

| Cộng đồng | Nỗi đau & nhu cầu đặc trưng | Tính năng mục tiêu trong kế hoạch | Phiên bản |
|---|---|---|---|
| **Tinh tế** *(macOS, MacBook, Tech Power Users)* | Gõ V/E bằng `Caps Lock`; kẹt `Secure Input` không rõ app nào khóa; lỗi không gõ được sau Sleep/Wake; giao diện sáng chưa tệp Dark Mode & icon màu nổi trên menu bar; HUD V/E khi Full-screen; cài/cập nhật qua Homebrew Cask | `P1.2`, `P1.3`, `P2.2`, `P2.4` | Lite |
| **VOZ** *(IT, Dev, Game thủ, CAD, Windows chuyên sâu)* | Không gõ được trong app chạy Admin; thích bản Portable bỏ USB/OneDrive; hay bị bỏ dấu từ kỹ thuật/biến riêng; cần gõ tắt chạy cả ở chế độ EN & nhiều dòng; cần chọn nhanh app loại trừ (Game/IDE/CAD) + chế độ `Direct`; tải chính chủ qua `winget`/`scoop` | `P0.1`, `P0.2`, `P0.3`, `P1.4`, `P1.5`, `P2.1`, `P2.3`, `P2.4` | Lite |
| **Kế toán** *(Webketoan, HTKK, MISA, Fast, Excel)* | Bắt buộc cần **Run as Admin** + **chèn qua Clipboard** cho HTKK/MISA; gõ trực tiếp `TCVN3`/`VNI`; chuyển mã Clipboard 1 chạm (`Ctrl+Shift+F9`), **giữ nguyên định dạng Word/Excel (RTF/HTML)**, **loại bỏ dấu**, **đổi HOA/thường**, **tự nhận diện bảng mã nguồn**; import gõ tắt từ UniKey/EVKey; biến ngày/tháng & đổi số tiền thành chữ | `P0.1`, `P0.2`, `P0.3`, `P0.4`, `P1.1`, `P1.4`, `P2.5` | Lite *(+ tùy chọn Pro cho tiện ích mở rộng nếu cần)* |
| **Otofun** *(Văn phòng, Quản lý, Doanh nghiệp)* | Cài phát ăn ngay trên Zalo PC, Excel, Chrome, Cổng Dịch vụ công; tự báo khi bị xung đột với UniKey/EVKey/IME mặc định; chuyển mã & bỏ dấu/HOA-thường 1 chạm cho hợp đồng/công văn; bản cài ký số sạch SmartScreen; gõ tắt nhiều dòng + Voice Typing (Pro) | `P0.2`, `P0.4`, `P1.1`, `P1.3`, `P1.4`, `P2.2`, `P2.4` | Lite + Pro |

---

## 2. Lộ trình Tổng quan (Phase P0 → P2) & Schema Cấu hình

```text
Phase P0 (Nền tảng Tương thích Doanh nghiệp, Kế toán & Chuyển mã Nhanh)
 ├── P0.1: Nối `Options::encoding` vào luồng gõ trực tiếp (7 bảng mã, tính đúng `delete` theo đơn vị đã mã hóa)
 ├── P0.2: Thêm `DeliveryMode::Clipboard` + Cấu hình chế độ chèn theo từng app (`app_profiles.ini`) & preset Zalo/Excel/HTKK/Terminal/CAD
 ├── P0.3: Chạy quyền Administrator & Tự khởi động không UAC (Windows Task Scheduler) + cảnh báo UIPI
 └── P0.4: Nâng cấp Converter ngang UniKey Toolkit (Loại bỏ dấu, Đổi HOA/thường, Auto-detect nguồn, phím tắt `Ctrl+Shift+F6`/`F9`, chuyển nhiều file)

Phase P1 (Trải nghiệm macOS Đỉnh cao, Giữ định dạng & Tùy biến Chuyên sâu)
 ├── P1.1: Chuyển mã giữ định dạng Rich Text (`RTF` / `HTML` Clipboard cho Word & Excel)
 ├── P1.2: Đổi chế độ V/E bằng phím `Caps Lock` (Nhấn nhanh đổi V/E, nhấn giữ bật Caps Lock thật)
 ├── P1.3: Chẩn đoán đích danh app khóa `Secure Input` (macOS) + Tự phục hồi Sleep/Wake + Cảnh báo xung đột bộ gõ khác
 ├── P1.4: Gõ tắt (Macro) nâng cao (chạy ở chế độ EN, nhiều dòng, biến ngày/giờ, Import/Export UniKey/EVKey/OpenKey)
 └── P1.5: Từ điển ngoại lệ / tiếng Anh cá nhân (`user_english.txt`) + Lưu nhanh từ vừa bấm `Esc`

Phase P2 (Hệ sinh thái, Giao diện Hiện đại & Phân phối Tin cậy)
 ├── P2.1: Chế độ Portable thực thụ trên Windows (`seamora-key.portable` / `--portable`)
 ├── P2.2: Dark Mode (System/Light/Dark), Icon menu bar đơn sắc (macOS), HUD trạng thái V/E thoáng qua
 ├── P2.3: Trình chọn ứng dụng đang chạy trực quan + Bộ preset (Game / IDE / Kế toán / CAD)
 ├── P2.4: Đóng gói & phân phối chính thức (Homebrew Cask, Winget, Scoop, Installer Windows ký số) + Kiểm tra cập nhật thủ công (opt-in)
 └── P2.5: Tiện ích văn phòng/kế toán gọn nhẹ (Đổi số tiền thành chữ tiếng Việt & Chèn nhanh ký hiệu `₫`, `°`, `±`, `²`, `³`)
```

### Bảng tương thích Schema Cấu hình (100% tương thích ngược)

| Phase | File | Key / Định dạng mới | Mặc định | Ghi chú tương thích ngược |
|---|---|---|---|---|
| P0.1 | `settings.ini` | *(dùng lại `Encoding=` đã có)* | `UnicodeNfc` | Đã có sẵn trong `settings.rs`, chỉ nối vào luồng gõ |
| P0.2 | `settings.ini` | `AlwaysUseClipboard=False` | `False` | Chế độ toàn cục (ưu tiên cấu hình riêng theo app nếu có) |
| P0.2 | `app_profiles.ini` | `<app_id>=Direct\|GuardChar\|Clipboard` | Rỗng | Tự động kết hợp với bảng mặc định tích hợp sẵn |
| P0.3 | `settings.ini` | `RunAsAdmin=False` | `False` | Chỉ có hiệu lực trên Windows; bị bỏ qua trên macOS/Linux |
| P0.4 | `settings.ini` | `ConvertHotkeyEnabled=False`, `ConvertHotkeyKeys=Ctrl+Shift+F6`, `QuickConvertHotkeyEnabled=False`, `QuickConvertHotkeyKeys=Ctrl+Shift+F9` | `False` | Tôn trọng kiểm tra trùng phím OS (`os_hotkeys.rs`) |
| P1.2 | `settings.ini` | `CapsLockToggle=False` | `False` | Opt-in để không ảnh hưởng thói quen gõ chữ HOA mặc định |
| P1.4 | `settings.ini` | `ShortcutsInEnglish=False` | `False` | Cho phép bung gõ tắt ngay cả khi chế độ đang là `EN` |
| P1.4 | `shortcuts.ini` | Hỗ trợ `\n` (xuống dòng) và token `{date_vi}`, `{dd}`, `{MM}`, `{yyyy}`, `{HH}`, `{mm}` | *(tương thích cũ)* | File `key=value` cũ đọc không đổi |
| P1.5 | `user_english.txt` | Mỗi dòng 1 từ/tiền tố tiếng Anh hoặc kỹ thuật | Rỗng | Nạp hợp nhất với từ điển tĩnh trong `english.rs` |
| P2.1 | `<exe_dir>/seamora-key.portable` | File đánh dấu (có thể rỗng) hoặc cờ `--portable` | Không có | Khi tồn tại, `paths::config_dir()` trỏ sang `<exe_dir>/config/` |
| P2.2 | `settings.ini` | `ThemeMode=System`, `MonochromeTrayIcon=False`, `ModeHud=False` | `Light` *(hoặc `System`)*, `False`, `False` | Giữ nguyên trải nghiệm mặc định sạch sẽ |

---

## 3. Phase P0 — Tương thích Doanh nghiệp, Kế toán & Chuyển mã Tốc độ cao

> **Mục tiêu Phase P0:** Giải quyết 4 rào cản lớn nhất khiến dân kế toán (HTKK/MISA/Excel), kỹ sư (AutoCAD) và dân văn phòng (Zalo/Word) chưa thể thay thế hoàn toàn UniKey/EVKey.

### P0.1 — Nối `Options::encoding` vào luồng gõ trực tiếp (7 bảng mã)

**Vấn đề kỹ thuật cốt lõi:**
Trong `seamora-core`, `Engine` xử lý âm vị tiếng Việt ở dạng **Unicode NFC** (`Edit::between(&old_nfc, &new_nfc)`). Tuy nhiên, khi xuất sang bảng mã khác như **VNI Windows** (`à` = `aø`, 2 ký tự), **Unicode NFD** (`à` = `a` + `U+0300`, 2 codepoints), hay **VIQR** (`à` = ``a` ``, 2 ký tự), số lượng ký tự thực tế trên màn hình **khác** với số lượng ký tự NFC! Nếu chỉ encode `edit.insert`, số phím `Backspace` (`edit.delete`) sẽ bị thiếu và để lại ký tự rác.

**Thiết kế chi tiết:**
1. **File sửa:**
   - `crates/seamora-core/src/converter.rs`
   - `crates/seamora-platform/src/hook/processor.rs`
   - `crates/seamora-core/tests/converter_tests.rs` & `crates/seamora-platform/tests/processor_tests.rs`
2. **Hàm chuyển đổi an toàn cho chuỗi đang gõ (`converter::encode_for_typing(word: &str, charset: Charset) -> String`):**
   - `UnicodeNfc` → trả trực tiếp (fast-path, 0 cấp phát thừa).
   - `UnicodeNfd`, `Tcvn3`, `VniWindows`, `Viqr`, `Viscii`, `Cp1258` → gọi `converter::encode(word, charset)`, fallback giữ nguyên ký tự gốc nếu gặp ký tự ngoài bảng mã (không bao giờ lỗi làm đứt gõ).
3. **Tính `Edit` chính xác theo chuỗi đã mã hóa trong `HookProcessor`:**
   - Thêm trường `emitted_word: String` trong `HookProcessor` lưu đúng chuỗi ký tự cuối cùng đã gửi ra ứng dụng đích theo `options.encoding`.
   - Khi `options.encoding == Charset::UnicodeNfc`: giữ nguyên đường nhanh hiện tại.
   - Khi `options.encoding != Charset::UnicodeNfc`:
     - Với mỗi lần `push()`, `commit_boundary()`, hoặc `restore_raw_word()`: tính `next_encoded = encode_for_typing(engine.word(), options.encoding)`, sau đó tạo `edit = Edit::between(&self.emitted_word, &next_encoded)` (đếm `delete` theo số codepoint/cluster tương thích Backspace của từng OS: lưu ý với `UnicodeNfd`, 1 phím `Backspace` trên macOS/Windows xóa 1 combining mark, khớp chính xác số `char` trong Rust!).
     - Cập nhật `self.emitted_word = next_encoded` và xử lý đồng bộ khi `Backspace` / `reset_word()`.
4. **Kiểm chứng:**
   - Test gõ đầy đủ chuỗi tiếng Việt (kể cả sửa dấu, undo lặp phím, `Esc` khôi phục, `Backspace`) trên cả `Tcvn3`, `VniWindows`, `UnicodeNfd`, `Viqr`.

### P0.2 — Thêm `DeliveryMode::Clipboard` & Hồ sơ ứng dụng (`app_profiles.ini`)

**Vấn đề:**
- Phần mềm kế toán/thuế cũ (**HTKK**, một số màn hình **MISA/Fast**, app VB6/Java/Citrix) không nhận `SendInput` (`KEYEVENTF_UNICODE`) hoặc làm mất dấu.
- Trên Windows, áp dụng `GuardChar` (`U+202F`) đại trà cho mọi app không phải `Edit`/`RichEdit` gây ký tự lạ trong Terminal, AutoCAD, Remote Desktop.
- Trên macOS, danh sách `GUARD_CHAR_BUNDLE_PREFIXES` thiếu Zalo, Notion, Figma, Obsidian, JetBrains, Cursor, Zed, Telegram.

**Thiết kế chi tiết:**
1. **Mở rộng `crates/seamora-core/src/app_rules.rs`:**
   - Thêm enum `AppDeliveryOverride { Auto, Direct, GuardChar, Clipboard }` và struct `AppProfileMap` lưu tại `app_profiles.ini` (hỗ trợ wildcard `*` ở cuối giống `ExcludedApps`).
2. **Mở rộng `crates/seamora-platform/src/traits.rs`:**
   - Bổ sung `DeliveryMode::Clipboard` bên cạnh `Direct` và `GuardChar`.
3. **Cập nhật bảng mặc định tích hợp sẵn (Built-in Profiles):**
   - **macOS (`macos/context.rs`):** Bổ sung `GuardChar` cho `com.vng.zalo`, `notion.id`, `com.figma.Desktop`, `md.obsidian`, `com.jetbrains.`, `com.todesktop.230313mzl4w4u92` (Cursor), `dev.zed.Zed`, `ru.keepcoder.Telegram`; giữ `Direct` cho Terminal/iTerm2/Warp/Ghostty/Alacritty/Kitty/Safari PWA.
   - **Windows (`windows/hook.rs`):**
     - `Direct` mặc định cho nhóm Terminal (`windowsterminal.exe`, `cmd.exe`, `powershell.exe`, `pwsh.exe`, `conhost.exe`, `alacritty.exe`, `wezterm-gui.exe`, `mintty.exe`), CAD (`acad.exe`, `revit.exe`), Remote Desktop (`mstsc.exe`).
     - `Clipboard` mặc định (khi bật cấu hình tương thích hoặc qua preset) cho `htkk.exe`, `itaxviewer.exe`.
     - `GuardChar` cho trình duyệt (`chrome.exe`, `msedge.exe`, `firefox.exe`, `brave.exe`, `arc.exe`), `excel.exe`, `winword.exe`, `powerpnt.exe`, `zalo.exe`, `code.exe`, `notion.exe`, `slack.exe`, `discord.exe`.
   - Thứ tự ưu tiên: `app_profiles.ini` (người dùng chỉ định) → `AlwaysUseClipboard` (nếu bật) → Built-in Profile → Fallback OS.
4. **Cơ chế bơm phím `DeliveryMode::Clipboard` an toàn (không làm mất dữ liệu Clipboard của người dùng):**
   - **Windows (`windows/input.rs` + `windows/hook.rs`):**
     1. Nếu `edit.insert` chỉ gồm ASCII không dấu (ví dụ `Esc` restore hoặc từ thuần ASCII), rơi về `Direct` để đạt tốc độ tối đa và không chạm Clipboard.
     2. Ghi nhận `seq_before = GetClipboardSequenceNumber()`, sao lưu dữ liệu text cũ (chỉ text UTF-16 gọn dưới 64 KB; nếu Clipboard đang chứa file/ảnh lớn hoặc rỗng thì đánh dấu để bỏ qua hoặc cẩn trọng khôi phục).
     3. Ghi `insert_text` (`CF_UNICODETEXT`), gửi `Back x edit.delete` + `Ctrl+V` (hoặc `Shift+Insert` với app cũ) có gắn `INJECTION_MARKER`.
     4. Sau trễ ngắn (~40–60 ms trên luồng nền có debounce), chỉ khôi phục Clipboard cũ nếu `GetClipboardSequenceNumber()` vẫn trùng với giá trị do app vừa ghi (tránh ghi đè nếu người dùng vừa bấm `Ctrl+C`).
   - **macOS (`macos/hook.rs`):** Cơ chế tương tự dùng `NSPasteboard` + kiểm tra `changeCount` + gửi `Cmd+V` (chỉ dùng khi người dùng chọn `Clipboard` cho app đặc thù như ứng dụng Java/Wine/Remote Desktop).
5. **UI (`crates/seamora-app/src/ui/main_window.rs`):**
   - Trong tab **Nâng cao**, bổ sung tùy chọn *"Luôn dùng Clipboard để gõ Unicode (tương thích HTKK / ứng dụng cũ)"* và nút mở trình cấu hình ứng dụng (kết hợp Loại trừ + Chế độ gõ theo app).

### P0.3 — Chạy quyền Administrator & Tự khởi động không UAC (Windows)

**Vấn đề:**
Trên Windows, cơ chế UIPI chặn ứng dụng Medium Integrity bơm phím vào cửa sổ High Integrity (HTKK, MISA, Fast, PowerShell Admin, Task Manager, AutoCAD, một số game). Hiện `assets/windows/app.manifest` là `asInvoker` (tốt cho người dùng phổ thông không muốn pop-up UAC), nhưng chưa có lựa chọn nâng quyền có kiểm soát cho người cần.

**Thiết kế chi tiết:**
1. **Giữ nguyên `asInvoker` mặc định trong `assets/windows/app.manifest`:** Không ép mọi người dùng phải bấm Yes UAC khi cài app.
2. **Kiểm tra trạng thái quyền & cảnh báo UIPI (`crates/seamora-platform/src/windows/hook.rs`):**
   - Thêm hàm `is_process_elevated() -> bool` (đọc `TokenElevation` từ process token).
   - Khi `il > st.own_integrity` (cửa sổ đang focus chạy quyền Admin cao hơn Seamora Key): đẩy sự kiện `HookEvent::ElevationRequired { app_id }` (chống spam theo từng `app_id`) để tooltip khay hệ thống / banner cửa sổ hiển thị rõ: *"Ứng dụng [HTKK.exe] đang chạy quyền Quản trị — bật chế độ Quản trị để gõ tiếng Việt"*.
3. **Tùy chọn "Chạy với quyền Quản trị (Administrator)" trên Windows (`crates/seamora-platform/src/windows/startup.rs` + `elevation.rs`):**
   - Khi người dùng bật tùy chọn trong UI (hoặc bấm nút *"Khởi động lại với quyền Quản trị"*):
     - Gọi `ShellExecuteW` với verb `"runas"` để khởi động lại bản thân kèm cờ `--tray --elevated` và nhả Mutex cũ trước khi thoát bản thường.
   - **Tự khởi động cùng Windows ở quyền Admin không hiện UAC:**
     - Khi cả `Startup=True` và `RunAsAdmin=True`: đăng ký Scheduled Task mang tên `SeamoraKeyAutostart` (hoặc `SeamoraKeyProAutostart`) cho user hiện tại với `RunLevel = Highest` (thực thi lúc bật option khi đang có quyền Admin) và gỡ khóa `HKCU\...\Run` tương ứng.
     - Khi tắt `RunAsAdmin` hoặc tắt `Startup`: xóa Scheduled Task sạch sẽ và khôi phục về `HKCU\...\Run` (nếu `Startup=True`).

### P0.4 — Nâng cấp Công cụ Chuyển mã (UniKey Toolkit Parity)

**Vấn đề:**
Cửa sổ `Chuyển mã văn bản` hiện tại ([converter.rs](file:///Volumes/SS1T/RepoDev/seamora-key/crates/seamora-app/src/ui/converter.rs)) chỉ chuyển đổi giữa 7 bảng mã dạng text thuần qua thao tác chuột nhiều bước. Dân kế toán và văn phòng cần tốc độ 1 chạm như `Ctrl+Shift+F6` / `Ctrl+Shift+F9` của UniKey, kèm bỏ dấu, đổi HOA/thường và tự nhận diện bảng mã.

**Thiết kế chi tiết:**
1. **Mở rộng thuật toán thuần Rust trong `crates/seamora-core/src/converter.rs` (`#![forbid(unsafe_code)]`):**
   - `pub enum CaseTransform { Keep, Uppercase, Lowercase, SentenceCase, TitleCase }`:
     - Chuyển chuẩn chữ tiếng Việt (`đ↔Đ`, `ă↔Ă`, nguyên âm có dấu thanh) mà không phụ thuộc locale OS.
   - `pub fn strip_diacritics(text: &str) -> String`:
     - Chuẩn hóa NFC, map toàn bộ 134 ký tự nguyên âm tiếng Việt về chữ cái gốc ASCII và `đ → d`, `Đ → D`.
   - `pub fn detect_charset(text: &str) -> Option<Charset>`:
     - Chấm điểm heuristic đặc trưng theo tần suất ký tự:
       - Dấu kết hợp Unicode `U+0300..U+0323` → `UnicodeNfd`.
       - Ký tự tiếng Việt dựng sẵn `U+00C0..U+1EF9` → `UnicodeNfc`.
       - Cặp dấu đặc trưng VNI (`aù`, `aø`, `aû`, `aõ`, `aï`, `ñ`, `Ñ`, `ö`, `ô` đi kèm hậu tố) → `VniWindows`.
       - Mã byte đặc trưng TCVN3 (`¸`, `µ`, `¶`, `·`, `¹`, `®`, `§`, `¨`, `©`, `ª`, `«`, `¬`, `­`) → `Tcvn3`.
       - Chuỗi VIQR (`a'`, `a\``, `a?`, `a~`, `a.`, `dd`, `o+`, `u+`) → `Viqr`.
   - `pub struct ConvertPipeline { pub source: Option<Charset> /* None = Auto */, pub target: Charset, pub strip_diacritics: bool, pub case_transform: CaseTransform }` và hàm `convert_with_options(...)`.
2. **Phím tắt toàn cục cho Chuyển mã (`crates/seamora-app/src/app.rs` + `seamora-platform/src/hotkey.rs`):**
   - Mở rộng `HotkeySpec` (`crates/seamora-core/src/hotkey.rs`) hỗ trợ thêm phím chức năng `F1..F12` (ngoài `A..Z`) để hỗ trợ quen thuộc `Ctrl+Shift+F6` và `Ctrl+Shift+F9` (trên macOS gợi ý `Option+Shift+F6` / `Option+Shift+F9` để tránh trùng hệ thống).
   - **Chuyển mã nhanh Clipboard (`QuickConvert`):** Đọc Clipboard → chạy `ConvertPipeline` đang cấu hình → ghi lại Clipboard → phát âm báo nhẹ / thông báo trạng thái ngắn (không làm mất focus cửa sổ Word/Excel đang làm việc!).
   - **Mở hộp thoại chuyển mã (`OpenConvert`):** Mở cửa sổ Converter và tự nạp sẵn nội dung Clipboard.
3. **Nâng cấp UI Converter (`crates/seamora-app/src/ui/converter.rs`):**
   - Thêm mục `"Tự nhận diện (Auto)"` ở đầu danh sách Bảng mã nguồn (hiển thị badge bảng mã vừa đoán được, VD: *Đã nhận diện: TCVN3*).
   - Thêm hàng tùy chọn gọn: checkbox **Loại bỏ dấu**, pick_list **Chữ HOA / thường** (`Giữ nguyên`, `CHỮ HOA`, `chữ thường`, `Viết hoa đầu câu`, `Viết Hoa Mỗi Từ`).
   - Hỗ trợ chọn **nhiều file cùng lúc** (`rfd::FileDialog::pick_files`) xuất ra thư mục đích kèm hậu tố `_converted` (giữ nguyên file gốc an toàn).

---

## 4. Phase P1 — Trải nghiệm macOS Đỉnh cao, Giữ định dạng & Tùy biến Chuyên sâu

> **Mục tiêu Phase P1:** Tạo lợi thế vượt trội trên macOS (Tinh tế), hoàn thiện chuyển mã có định dạng cho Word/Excel (Kế toán/Otofun) và mở khóa tùy biến chuyên sâu (VOZ).

### P1.1 — Chuyển mã giữ nguyên định dạng Rich Text (`RTF` / `HTML` Clipboard)

**Vấn đề:**
Khi kế toán/văn phòng copy một bảng Excel hoặc đoạn văn bản Word đang dùng font `.VnTime` (TCVN3) hoặc `VNI-Times` rồi chuyển mã dạng plain text, toàn bộ khung bảng, màu nền, in đậm, cỡ chữ bị xóa sạch.

**Thiết kế chi tiết:**
1. **Tầng chuyển đổi định dạng thuần Rust trong `crates/seamora-core/src/richtext.rs` (`#![forbid(unsafe_code)]`, 0 dependency mới):**
   - **Bộ chuyển đổi RTF (`convert_rtf`):**
     - Phân tích luồng token RTF: giữ nguyên toàn bộ control word (`\b`, `\i`, `\fs24`, `\trowd`, `\cell`, bảng màu, bảng định dạng), chỉ chuyển đổi các run văn bản hiển thị (bao gồm escape `\'xx` 1-byte của TCVN3/VNI và `\uN?` của Unicode).
     - Khi đích là `UnicodeNfc`, tự động chuyển tên font cũ trong `\fonttbl` (VD: `.VnTime` / `.VnArial` / `VNI-Times` → `Times New Roman` / `Arial`) bằng tùy chọn *"Tự đổi tên font cũ sang font Unicode"* (mặc định bật) để dán vào Word/Excel hiển thị đẹp ngay không cần đổi tay!
   - **Bộ chuyển đổi HTML Clipboard (`convert_html`):**
     - Giữ nguyên thẻ HTML, thuộc tính, CSS và bảng `<table>/<tr>/<td>` (Excel & trình duyệt copy bảng dạng `HTML Format` / `public.html`); chỉ chuyển đổi phần text node nằm ngoài thẻ `<...>`, xử lý HTML entities (`&amp;`, `&#...;`) và ánh xạ `font-family` cũ sang font Unicode tương ứng.
2. **Đọc/ghi Clipboard đa định dạng trong `crates/seamora-platform/`:**
   - **Windows (`windows/clipboard.rs`):** Dùng Win32 `OpenClipboard` / `GetClipboardData` / `SetClipboardData` đọc & ghi đồng thời `CF_UNICODETEXT`, `Rich Text Format` (`RegisterClipboardFormatW("Rich Text Format")`), và `HTML Format` (cập nhật lại đúng byte offsets `StartHTML`/`EndHTML`/`StartFragment`/`EndFragment` trong header CF_HTML).
   - **macOS (`macos/clipboard.rs`):** Dùng `NSPasteboard` (`objc2_app_kit` đã có sẵn) đọc & ghi đồng thời `public.utf8-plain-text`, `public.rtf`, và `public.html`.
3. **Tùy chọn UI:** Checkbox *"Giữ nguyên định dạng (Word / Excel)"* trong cửa sổ Converter (bật mặc định khi nguồn/đích hỗ trợ).

### P1.2 — Đổi chế độ V/E bằng phím `Caps Lock` (Tap vs Hold)

**Vấn đề:**
Rất nhiều người dùng macOS (Tinh tế) và một bộ phận người dùng Windows quen dùng `Caps Lock` làm phím chuyển V/E (1 ngón út, cực nhanh, không trùng phím tắt ứng dụng nào).

**Thiết kế chi tiết:**
1. **Logic nền tảng chung trong `crates/seamora-platform/src/hook/processor.rs`:**
   - Bổ sung trường cấu hình `caps_lock_toggle: bool` (mặc định `false`).
   - Khi `caps_lock_toggle == true`:
     - Ghi nhận mốc thời gian `caps_down_at: Option<Instant>` khi `LogicalKey::CapsLock` được nhấn xuống (chỉ khi không giữ kèm `Shift`/`Ctrl`/`Alt`/`Meta`).
     - Nếu trong lúc giữ `Caps Lock` có phím khác được nhấn → hủy trạng thái Tap (coi như dùng Caps bình thường).
     - Nếu thả `Caps Lock` sau `< 280 ms` → phát `HookAction::ToggleMode` và khôi phục trạng thái đèn LED Caps Lock về trạng thái trước khi nhấn.
     - Nếu giữ `>= 280 ms` hoặc bấm `Shift + Caps Lock` → cho phép bật/tắt Caps Lock thật của hệ điều hành.
2. **Xử lý đặc thù OS:**
   - **macOS (`macos/hook.rs`):** Trên macOS, phím `Caps Lock` đi qua `FlagsChanged` (có độ trễ phần cứng của Apple); hỗ trợ chặn `kCGEventFlagsChanged` + đồng bộ đèn LED qua `IOHIDSetModifierLockState` (IOKit) hoặc dùng `Shift+CapsLock` / giữ lâu để bật Caps thật, đảm bảo không kẹt đèn LED.
   - **Windows (`windows/hook.rs`):** Nuốt `VK_CAPITAL` KeyDown/KeyUp khi Tap để đèn LED Caps Lock không nhấp nháy; chỉ bơm `VK_CAPITAL` thật (có `INJECTION_MARKER`) khi người dùng giữ quá ngưỡng hoặc bấm `Shift+CapsLock`.

### P1.3 — Chẩn đoán `Secure Input` (macOS), Phục hồi Sleep/Wake & Cảnh báo Xung đột Bộ gõ

**Thiết kế chi tiết:**
1. **Truy tìm ứng dụng đang khóa `Secure Input` (macOS — `crates/seamora-platform/src/macos/context.rs`):**
   - Khi `IsSecureEventInputEnabled() != 0`, đọc thuộc tính `kCGSSessionSecureInputPID` từ `IORegistryEntry` (`IOServiceMatching("IOHIDSystem")`, bằng IOKit C-ABI không cần spawn lệnh `ioreg` ngoài!).
   - Ánh xạ PID → tên ứng dụng qua `NSRunningApplication::runningApplicationWithProcessIdentifier(pid)`.
   - Nếu PID này **khác** với ứng dụng đang focus (tức là bị kẹt Secure Input từ app nền như Chrome/1Password/Zalo/iTerm2), hiển thị rõ trên tooltip/menu bar: *"Tạm dừng: [Tên App] đang giữ Secure Input"* kèm mục menu *"Hướng dẫn gỡ kẹt…"*.
2. **Tự phục hồi sau Sleep/Wake & Mở khóa màn hình (macOS — `crates/seamora-platform/src/macos/hook.rs`):**
   - Đăng ký observer `NSWorkspaceDidWakeNotification` và `NSWorkspaceSessionDidBecomeActiveNotification` trên `NSWorkspace.sharedWorkspace().notificationCenter()`.
   - Khi máy thức dậy: chủ động gọi `CGEvent::tap_enable(port, true)`, kiểm tra `CGEvent::tap_is_enabled(port)` (nếu bị hệ thống thu hồi thì tái tạo tap), reset `held_keys` và gọi `processor.resync_modifiers(&[])`.
3. **Phát hiện xung đột bộ gõ khác (Windows & macOS):**
   - **Windows:** Quét nhẹ danh sách process (chỉ lúc khởi động & khi mở cửa sổ Control Panel, không polling liên tục) phát hiện `UniKeyNT.exe`, `EVKey64.exe`, `EVKey32.exe`, `OpenKey64.exe`, `OpenKey32.exe`, `GoTiengViet.exe`, hoặc kiểm tra nếu người dùng đang bật bàn phím `LANG_VIETNAMESE` của Windows.
   - **macOS:** Kiểm tra `NSWorkspace.runningApplications()` phát hiện `org.tuyenvm.OpenKey`, `com.lamquangminh.EVKey`, `com.trankynam.GoTiengViet`, hoặc Input Source `com.apple.inputmethod.VietnameseIM.*`.
   - Hiển thị 1 banner cảnh báo gọn, có nút ẩn, giải thích nguyên nhân tránh nhảy chữ/đúp dấu cho người dùng mới (rất hữu ích cho cộng đồng Otofun & Tinh tế).

### P1.4 — Gõ tắt (Macro) Nâng cao & Import/Export từ UniKey / EVKey / OpenKey

**Thiết kế chi tiết:**
1. **Gõ tắt chạy cả ở chế độ Tiếng Anh (`ShortcutsInEnglish`):**
   - Trong `crates/seamora-platform/src/hook/processor.rs`: khi `!options.vietnamese` nhưng `options.shortcuts_enabled && options.shortcuts_in_english && target_allowed`, ghi nhận bộ đệm ASCII đơn giản (`raw` word không bỏ dấu) và chỉ kích hoạt `ShortcutMap` tại ranh giới từ (`Space`, dấu câu, `Enter`, `Tab`).
2. **Hỗ trợ gõ tắt nhiều dòng & biến động thời gian (`crates/seamora-core/src/model.rs`):**
   - Cho phép chuỗi thay thế chứa `\n` (khi bơm phím, chuyển `\n` thành `Shift+Enter` hoặc `Enter` tùy tùy chọn / `TrailingAction::HardwareKey`, hoặc bơm trực tiếp qua Clipboard nếu nhiều dòng dài > 32 ký tự để tránh lag).
   - Mở rộng biến động opt-in (không phụ thuộc OS trong `seamora-core` bằng cách truyền struct `DateTimeSnapshot { year, month, day, hour, minute }` từ `seamora-platform`):
     - `{dd}`, `{MM}`, `{yyyy}`, `{HH}`, `{mm}`
     - `{date_vi}` → `ngày 18 tháng 12 năm 2026`
     - `{date_iso}` → `2026-12-18`
3. **Import / Export tương thích (`crates/seamora-core/src/settings.rs` + `crates/seamora-app/src/ui/shortcuts.rs`):**
   - Hỗ trợ đọc các định dạng phổ biến:
     - Seamora Key: `key=value`
     - UniKey / EVKey / OpenKey (`ukmacro.txt`): bỏ dòng header `;DO NOT DELETE THIS LINE*** version=1 ***`, tách cặp `key:value` (xử lý đúng dấu `:` đầu tiên).
   - Thêm 2 nút **Nhập (Import)…** (có tùy chọn *Gộp vào danh sách hiện tại* hoặc *Thay thế*) và **Xuất (Export)…** ngay trên thanh tiêu đề cửa sổ `Gõ tắt văn bản`.

### P1.5 — Từ điển Ngoại lệ / Tiếng Anh Cá nhân (`user_english.txt`)

**Thiết kế chi tiết:**
1. **Core (`crates/seamora-core/src/english.rs` & `settings.rs`):**
   - Thêm `UserDictionary` (lưu tại `user_english.txt`, mỗi dòng 1 từ chữ thường, hỗ trợ `#` comment) vào `Options` & `TypingOptions`.
   - Khi kiểm tra từ tiếng Anh trong `english.rs`, kiểm tra cả `english_words()` tĩnh và `user_dictionary`.
2. **Luồng trải nghiệm "Bấm `Esc` là nhớ" (`crates/seamora-app/src/`):**
   - Ghi lại tối đa 10 từ gần nhất mà người dùng vừa dùng `Esc` khôi phục (chỉ lưu trong RAM phiên chạy, không ghi log nhạy cảm ra đĩa).
   - Trong cửa sổ **Từ điển bỏ qua (Không bỏ dấu)** (mở từ tab *Nâng cao*), hiển thị danh sách từ vừa bấm `Esc` kèm nút `+ Thêm` một chạm (ví dụ: `k8s`, `vram`, `misa`, `htkk`, `ofers`, tên riêng khách hàng/dự án).

---

## 5. Phase P2 — Hoàn thiện Hệ sinh thái, Giao diện Hiện đại & Phân phối Tin cậy

> **Mục tiêu Phase P2:** Đánh bóng trải nghiệm cao cấp, thuận tiện triển khai trên nhiều máy và xây dựng niềm tin tuyệt đối qua kênh phân phối chính thức.

### P2.1 — Chế độ Portable thực thụ trên Windows

- Trong `crates/seamora-platform/src/paths.rs`:
  - Kiểm tra cờ dòng lệnh `--portable` hoặc sự tồn tại của file đánh dấu `seamora-key.portable` nằm cùng thư mục với file `.exe`.
  - Khi ở chế độ Portable: dùng `<exe_dir>/config/` làm `config_dir()` (chứa toàn bộ `settings.ini`, `shortcuts.ini`, `excluded_apps.ini`, `app_profiles.ini`, `app_modes.ini`, `user_english.txt`, `hook.log`), đảm bảo 0 ghi rác vào `%LOCALAPPDATA%`.
  - Hiển thị huy hiệu nhỏ `Portable` trên thanh tiêu đề hoặc tab Thông tin.

### P2.2 — Dark Mode, Icon Menu Bar Đơn sắc (macOS) & HUD Trạng thái V/E

1. **Dark Mode (`crates/seamora-app/src/ui/theme.rs`):**
   - Chuyển hằng màu tĩnh thành struct `ThemePalette` với 2 bảng màu phẳng (0 drop shadow, viền 1px sắc nét):
     - **Light:** giữ nguyên bảng màu hiện tại (`#F7F8FA`, `#FFFFFF`, `#0F6CBD`).
     - **Dark:** canvas `#14171D`, card `#1C2129`, subtle `#232934`, border `#2D3442`, text `#F3F4F6`/`#9CA3AF`, accent `#3B9EFF`, VI red `#EF4444`.
   - Hỗ trợ `ThemeMode`: `System` (tự nhận biết macOS `AppleInterfaceStyle` / Windows `AppsUseLightTheme`), `Light`, `Dark`.
2. **Icon thanh menu đơn sắc trên macOS (`crates/seamora-app/src/icons.rs` & `tray.rs`):**
   - Bổ sung bộ icon template trắng/đen gọn sắc nét (`VN_mono`, `EN_mono`) với `set_icon_as_template(true)` của `tray-icon`, để macOS tự đổi màu theo hình nền/Dark Mode menu bar.
3. **Thông báo nổi HUD V/E thoáng qua (Opt-in `ModeHud`):**
   - Khi đổi V↔E bằng phím tắt hoặc Smart Switch, hiển thị một cửa sổ overlay cực nhỏ (không cướp focus, click-through, bo góc gọn, nền mờ/phẳng) hiện chữ **`V`** (đỏ) hoặc **`E`** (xanh) trong ~650 ms rồi tự đóng hoàn toàn (trở về 0 window khi nhàn rỗi).

### P2.3 — Trình chọn Ứng dụng Đang chạy & Bộ Preset Nhanh

- Nâng cấp cửa sổ `excluded_apps.rs` thành **Quản lý ứng dụng (`AppRules`)** gồm 2 phần:
  1. **Chọn từ ứng dụng đang mở:**
     - macOS: liệt kê từ `NSWorkspace.runningApplications()` (lọc app có giao diện `NSApplicationActivationPolicyRegular`).
     - Windows: liệt kê top-level visible windows qua `EnumWindows` + `QueryFullProcessImageNameW`.
     - Cho phép chọn ngay từng app là **Loại trừ (Tắt bộ gõ)**, **Direct**, **GuardChar**, hoặc **Clipboard** chỉ bằng 1 click.
  2. **Bộ Preset 1 chạm (Opt-in):**
     - *Lập trình & Terminal* (`Terminal`, `iTerm2`, `WindowsTerminal.exe`, `Code.exe`, `com.jetbrains.*` → `Direct` hoặc Smart Switch `EN`).
     - *Kế toán & Thuế (Windows)* (`HTKK.exe` → `Clipboard`, gợi ý bật Admin).
     - *CAD & Đồ họa* (`acad.exe`, `Photoshop.exe` → `Direct` hoặc Loại trừ).
     - *Game* (mẫu nhận diện thư mục/launcher phổ biến → Loại trừ).

### P2.4 — Phân phối Chính thức (Homebrew, Winget, Scoop, Installer) & Kiểm tra Cập nhật Tùy chọn

1. **Kênh phân phối chính chủ (xây dựng niềm tin chống phần mềm giả mạo):**
   - **macOS:** Đóng gói universal `.dmg` đã ký Developer ID & Apple Notarized → tạo công thức **Homebrew Cask** (`brew install --cask seamora-key` hoặc tap chính thức `seamorapp/homebrew-tap`).
   - **Windows:** Ký mã Authenticode cho bản portable `.exe` và bộ cài `.msi` (WiX / Inno Setup) → phát hành manifest lên **Windows Package Manager (`winget`)** và **Scoop**.
2. **Kiểm tra cập nhật thủ công (giữ 100% cam kết 0 kết nối mạng tự động):**
   - Tuyệt đối **không** tự gửi request ngầm khi khởi động.
   - Chỉ thêm nút **"Kiểm tra bản mới…"** trong hộp thoại *Thông tin (About)* — phương án siêu gọn không kéo thêm HTTP/TLS crate vào binary: mở trang release/changelog qua trình duyệt mặc định kèm tham số phiên bản hiện tại (VD: `https://seamora.app/releases?current=2026.12.16`), hoặc tùy chọn dùng lệnh OS có sẵn. Nhờ đó bản Lite giữ **0 crate mạng, 0 TLS stack**.

### P2.5 — Tiện ích Kế toán / Văn phòng Bổ sung (Thuần Rust, Siêu gọn)

- **Đổi số tiền thành chữ tiếng Việt (`crates/seamora-core/src/money_vi.rs`, `#![forbid(unsafe_code)]`):**
  - Chuyển chính xác mọi số nguyên/thập phân đến hàng triệu tỷ theo chuẩn chính tả kế toán Việt Nam (*linh/lẻ*, *mốt*, *tư/bốn*, *lăm*, *không trăm*, tùy chọn hậu tố *"đồng"* / *"đồng chẵn"*).
  - Tích hợp gọn như một tab phụ trong cửa sổ *Công cụ* (cùng với Chuyển mã) hoặc kích hoạt nhanh bằng chuỗi gõ tắt/clipboard.
- **Chèn nhanh ký hiệu văn phòng/kỹ thuật:**
  - Bộ gõ tắt gợi ý có sẵn (tùy người dùng bật/nhập): `;vnd` → `₫`, `;deg` → `°`, `;pm` → `±`, `;m2` → `m²`, `;m3` → `m³`, `;x` → `×`, `;--` → `—`.

---

## 6. Chiến lược Kiểm thử, Ngân sách Dung lượng & Cập nhật Tài liệu

### 6.1 Ma trận Kiểm thử bắt buộc

| Phạm vi | Bộ test cần bổ sung | Cổng bắt buộc |
|---|---|---|
| `seamora-core` | - Corpus ~886k assertions không đổi 100%<br>- Unit tests `strip_diacritics`, `transform_case`, `detect_charset` (7 bảng mã)<br>- Unit tests `convert_rtf`, `convert_html` (giữ bảng, bold/italic, đổi tên font)<br>- Unit tests `UserDictionary`, multi-line shortcuts, UniKey/EVKey macro parser, `money_vi` | `cargo test -p seamora-core --release` |
| `seamora-platform` | - `HookProcessor` tests: gõ trực tiếp trên `Tcvn3`/`VniWindows`/`UnicodeNfd`/`Viqr` (kể cả Backspace & `Esc`)<br>- `HookProcessor` tests: `CapsLock` Tap vs Hold, `ShortcutsInEnglish`<br>- Tests `AppProfileMap` priority & fallback | `cargo test -p seamora-platform --release` |
| Thủ công đa nền tảng | Mở rộng `docs/MANUAL-TEST-CROSSPLATFORM.md` với kịch bản:<br>- **Windows:** HTKK (Admin + Clipboard), MISA, Excel (Formula bar + AutoComplete + Copy/Paste RTF bảng `.VnTime`), Zalo PC, AutoCAD, Windows Terminal, Portable mode, Task Scheduler reboot<br>- **macOS:** Zalo, Notion, Figma, Chrome/Safari, Excel for Mac, CapsLock Tap/Hold, kẹt `Secure Input` từ 1Password/Chrome, gập/mở nắp MacBook (Sleep/Wake), Dark Mode & Monochrome menu bar icon | Checklist pass 100% trước khi tag release |

### 6.2 Ngân sách Dung lượng & Hiệu năng (Bản Lite)

| Chỉ số | Ngưỡng bắt buộc cho bản Lite (`seamora-key`) |
|---|---|
| Dung lượng binary/bundle (`release-lite`) | macOS universal `.app` ≤ 7 MB (single-arch ≤ 4.5 MB); Windows `.exe` ≤ 5 MB |
| RAM khi ẩn xuống khay / menu bar | 0 cửa sổ mở; RSS ≤ 15–20 MB; CPU nhàn rỗi ~0% |
| Độ trễ xử lý 1 phím (`HookProcessor::handle_key`) | < 100 µs (fast-path Unicode NFC không cấp phát thừa) |
| Cây phụ thuộc (`cargo tree -p seamora-key`) | **Không** có `wgpu`, `naga`, `resvg`, `tokio`, `reqwest`, `rustls`, `seamora-voice` |

### 6.3 Đồng bộ tài liệu công khai (`docs/featues/index.html`)

Sau khi duyệt kế hoạch này (và theo tiến độ hoàn thành từng Phase), cập nhật mục **Tính năng dự định (Roadmap)** và **Tính năng hiện có** trong `docs/featues/index.html` (song ngữ VI/EN) theo các nhóm dễ hiểu với người dùng cuối:
- **Giai đoạn gần (P0):** Tương thích HTKK/MISA/Zalo/Excel (Admin + Clipboard + Hồ sơ theo ứng dụng), Gõ trực tiếp đa bảng mã, Bộ công cụ Chuyển mã nhanh 1 chạm (Loại bỏ dấu, Đổi HOA/thường, Tự nhận diện bảng mã).
- **Giai đoạn kế tiếp (P1):** Chuyển mã giữ định dạng Word/Excel (RTF/HTML), Đổi V/E bằng `Caps Lock`, Cảnh báo kẹt `Secure Input` & xung đột bộ gõ, Gõ tắt nâng cao (nhập từ UniKey/EVKey, nhiều dòng, chạy ở chế độ EN) & Từ điển bỏ qua cá nhân.
- **Hệ sinh thái (P2):** Chế độ Portable, Dark Mode & Icon thanh menu tối giản, Phân phối Homebrew / Winget / Scoop, cùng **Voice Typing (Pro)** và **Linux (Wayland/X11)** đã có sẵn trên lộ trình.

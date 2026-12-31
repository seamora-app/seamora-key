# Kế hoạch triển khai: Tự động nhận diện ô mật khẩu (Form & Web) cho bộ gõ CakCak

- **Ngày lập:** 2026-12-31
- **Trạng thái:** Đã thống nhất qua Committee phản biện 2 vòng (**GPT-6.2-Astra / medium** & **Opus 5.6 / high**)
- **Phạm vi:** Tự động tạm dừng bỏ dấu tiếng Việt (truyền phím nguyên bản) khi người dùng nhập vào ô mật khẩu trên cả **desktop form** và **web (`<input type="password">`)** trên **Windows** và **macOS**, giữ nguyên các bất biến về độ nhẹ, tốc độ và bảo mật của CakCak (`AGENTS.md`).

---

## 1. Mục tiêu & Nguyên tắc thiết kế

1. **Tự động hỗ trợ nhập mật khẩu an toàn:** Tạm dừng bỏ dấu Telex/VNI và gõ tắt khi focus ở ô mật khẩu (không thay đổi trạng thái VN/EN toàn cục, không ghi đè Smart Switch hay Per-App Encoding).
2. **Không bao giờ block hook bàn phím:**
   - Windows `WH_KEYBOARD_LL`: tuyệt đối không gọi COM/UIA đồng bộ (tránh `LowLevelHooksTimeout` gây lag hoặc Windows tự gỡ hook).
   - macOS `CGEventTap`: tuyệt đối không gọi `AXUIElement*` đồng bộ trong callback (tránh `TapDisabledByTimeout`).
3. **Fail-open cho bàn phím với trạng thái `Unknown`:** Khác với Voice Typing (fail-closed), bộ gõ bàn phím **không được** chặn gõ tiếng Việt trên các control không rõ (`Unknown`) như FoxPro `PasswordChar`, game, control tự vẽ hoặc khi provider timeout.
4. **Quyền riêng tư nghiêm ngặt:** Không bao giờ đọc `Value`, `Name`, placeholder, URL; không log phím hay tên ô; không đưa văn bản nhạy cảm vào `EscRestoredWord`, clipboard staging hay bộ đệm gõ tắt.
5. **Tách rõ phạm vi thực tế:** Đây là tính năng *hỗ trợ tự động tạm dừng bỏ dấu trong ô mật khẩu được hệ điều hành/trình duyệt khai báo*, không cam kết 100% với các ô mật khẩu tự vẽ bằng JS/Canvas/RDP.

---

## 2. Kết quả đồng thuận từ Committee (Astra/medium & Opus 5.6)

### 2.1 macOS: Không thêm mã detect AX ở v1
- Kiểm chứng trực tiếp mã nguồn **Chromium** (`render_widget_host_view_mac.mm`), **Firefox** (`TextInputHandler.mm`), và **WebKit** (`WebViewImpl.mm`): cả 3 engine đều tự bật `EnableSecureEventInput()` đồng bộ khi focus `<input type="password">` (Chromium bao gồm cả trường hợp từng là password và custom-masked).
- [context.rs](../../crates/seamora-platform/src/macos/context.rs) hiện đã kiểm tra `is_secure_event_input_enabled()` trực tiếp (live) trên từng phím trong `is_target_allowed()`.
- **Quyết định:** Không thêm `AXObserver` worker và tuyệt đối không set `AXManualAccessibility` từ bộ gõ ở v1. Mở rộng ma trận kiểm thử thủ công (Chrome, Firefox, Electron, Qt, Swing, Flutter) và xử lý edge case reset từ đệm khi Secure Event Input chặn toàn bộ callback.
- Nếu tương lai chứng minh được một app cụ thể lộ `AXSecureTextField` mà không bật Secure Input: chỉ thêm passive AX theo đúng bundle đó và chỉ đặt timeout trên app/element (không gọi `AXUIElementSetMessagingTimeout` trên `system-wide` để tránh đổi timeout toàn tiến trình dùng chung với Voice Typing).

### 2.2 Windows: Phân tầng nhận diện & kiểm tra phạm vi trước khi gọi UIA

> **Phát hiện quan trọng trên Chromium/Firefox Windows:** Gọi `UIA_IsPassword` hoặc `ControlType` trên nội dung web của Chromium (`ax_platform_node_win.cc`) sẽ kích hoạt `kAXModeBasic | kAXModeExtendedProperties` cho toàn bộ tiến trình trình duyệt (chỉ giải phóng tab ẩn sau ~5 phút), và Firefox bật toàn bộ accessibility engine. Do đó **phải phân loại target trước khi chạm UIA** và **tuyệt đối không gọi `TextPattern`** từ bộ gõ (tránh đủ cờ `kAXModeComplete` làm VS Code bật screen-reader mode).

| Tầng | Phạm vi | Cơ chế | Mặc định |
|---|---|---|---|
| **Tier 0** | Win32 `Edit`/`RichEdit` & superclassed edits (`WindowsForms10.EDIT.*`, `ThunderRT6TextBox`, `TEdit`) | Đọc `GWL_STYLE & ES_PASSWORD` trực tiếp (live) trên từng phím in được | **Luôn bật** (không thể tắt) |
| **Tier 1** | Ứng dụng native UIA (WPF, WinUI, UWP, Qt…) | WinEvent listener + MTA UIA worker (`GetFocusedElementBuildCache`) | **Bật mặc định** |
| **Tier 2** | Trình duyệt (Chrome, Edge, Brave, Cốc Cốc, Firefox), WebView2, và Electron login apps *(loại trừ code editor: `Code.exe`, Cursor, Windsurf…)* | Dùng cùng MTA UIA worker (`IsPassword`, `RuntimeId`, `ProcessId`, `ControlType` — không `TextPattern`) | **Bật mặc định** (`PasswordDetection=Web`, kèm 1 nút tắt toàn cục trên tab Nâng cao) |
| **Bỏ qua** | Terminal, `mstsc.exe`/RDP, game, app loại trừ, app Admin (UIPI), cửa sổ của CakCak | Không gọi UIA | n/a |

### 2.3 Kiến trúc bất đồng bộ Windows (chống treo & hỗ trợ đa PID WebView2/UWP)
- **Tách 2 thread riêng khỏi `WH_KEYBOARD_LL`:**
  1. **WinEvent Focus Listener thread** (nhẹ, có message pump): đăng ký `SetWinEventHook(EVENT_OBJECT_FOCUS, EVENT_OBJECT_FOCUS, ..., 0, 0, WINEVENT_OUTOFCONTEXT)` cho duy nhất 1 event đó; trong callback lọc tức thì `GetAncestor(hwnd, GA_ROOT) == foreground_root`, bỏ qua sự kiện ngoài cửa sổ foreground và gửi tín hiệu coalesced (~15 ms) sang UIA worker. (Không dùng `AddFocusChangedEventHandler` vì tạo COM callback toàn hệ thống).
  2. **MTA UIA Worker thread** (khởi tạo lười khi bật tính năng và gặp target thuộc phạm vi): giữ `IUIAutomation2` với `ConnectionTimeout = 150–200 ms`, `TransactionTimeout = 150–200 ms`, chạy 1 lệnh `GetFocusedElementBuildCache` duy nhất (lấy `ProcessId`, `RuntimeId`, `IsPassword`, `ControlType`).
- **Xác thực sở hữu tiến trình đa PID:** Chấp nhận UIA element nếu PID khớp foreground PID, khớp focused HWND PID, hoặc thuộc một cửa sổ con có cùng `GA_ROOT` với foreground root. Sai lệch → `Unknown` (không bao giờ đánh dấu là `Ordinary`).
- **Bảo vệ tiến trình treo:** Nếu 1 PID timeout liên tiếp 2–3 lần → backoff 30 s. Nếu worker bị kẹt quá lâu, hook vẫn không bao giờ chờ (luôn đọc atomic lock-free); không bao giờ `TerminateThread` COM thread.

### 2.4 Mô hình 3 trạng thái, xử lý Race phím đầu & Bẫy “ô cũ”
- **Phân loại 3 trạng thái (`PasswordFieldState`):** `Password` | `Ordinary` | `Unknown`, đi kèm `focus_generation`, `hwnd/root_hwnd`, `element_token` (hash `RuntimeId`), timestamp và deadline chuyển tiếp; xuất bản nguyên tử (lock-free / versioned) sang hook.
- **Bỏ `Defer` (speculative Engine tracking) ở v1:** Quá phức tạp và dễ lệch đồng bộ với Backspace NFC, ký tự biên và bảng mã cũ.
- **Xử lý Race & Bẫy “ô cũ” (Old-field trap):**
  - Vì hook nhận `Tab` *trước* khi app chuyển focus, probe 2 nhịp (~25 ms và ~120 ms). Trước nhịp 2, chỉ chấp nhận kết quả `Ordinary` sớm nếu `RuntimeId` đã đổi so với trước khi bấm `Tab`; kết quả `Password` chấp nhận ngay.
  - **Cửa sổ pass-through ngắn ≤ 35 ms** (kết thúc sớm ngay khi có verdict đáng tin cậy), chỉ áp cho target thuộc phạm vi UIA sau `Tab`, click chuột hoặc `EVENT_OBJECT_FOCUS` (**không** áp cho `Enter`).
  - **Sticky Password:** Khi đang ở `Password` mà xảy ra click/Tab trong cùng HWND chưa có verdict mới → giữ `Password` tối đa 1 s (xóa ngay khi nhận `Ordinary` mới hoặc đổi cửa sổ/app).
  - **Không bao giờ sửa ngược ô mật khẩu:** Nếu phát hiện muộn sau khi đã lỡ bỏ dấu, chỉ reset bộ đệm và dừng bỏ dấu từ phím kế tiếp — không gửi Backspace.
- **Nút “Hiện mật khẩu” (👁️):** Latch theo `element_token` (`RuntimeId`) đã xác nhận là password trong suốt thời gian phần tử đó giữ focus (không bao giờ latch cả cửa sổ trình duyệt).

### 2.5 Tích hợp `HookProcessor`, Smart Switch, Caps Lock & UI
- **Caps Lock:** Giữ nguyên hành vi đã cấu hình ở v1 (không đổi ngữ nghĩa Caps Lock riêng trong ô mật khẩu).
- **Smart Switch & Per-App Encoding:** Tách `base_allowed` và trạng thái password bypass; không gọi `set_vietnamese()`, không làm thay đổi `app_modes.ini` hay `app_profiles.ini`.
- **Tray UI:** Giữ nguyên icon `V`/`E` thể hiện chế độ người dùng chọn; chỉ cập nhật tooltip khi đang tạm dừng trong ô mật khẩu (`Tạm dừng: ô mật khẩu` / `Paused: password field`). Không bật HUD hay âm thanh.
- **Cấu hình (`settings.ini`):** Thêm tùy chọn bật/tắt nhận diện ô mật khẩu nâng cao (`PasswordDetection=Basic|Native|Web` hoặc `EnhancedPasswordDetection=True|False` kết hợp 1 checkbox rõ ràng trong tab **Nâng cao** trên Windows; Tier 0 + macOS Secure Input luôn bật không thể tắt).

---

## 3. Phân rã Module

| Crate | Trách nhiệm |
|---|---|
| `seamora-core` | Thêm tùy chọn cấu hình vào `Options` (`settings.rs`), `semantic_eq`, parse/ghi INI, chuỗi song ngữ VI/EN (`#![forbid(unsafe_code)]`, 0 OS deps). |
| `seamora-host-policy` | State machine thuần `password_guard.rs` (`PasswordFieldState`, `focus_generation`, sticky Password, `RuntimeId` latch, transition pass-through ≤ 35 ms, old-field trap, PID backoff) kiểm thử 100% bằng fake clock. |
| `seamora-input-os` | Giữ nguyên API cũ cho repo Voice; thêm `is_password_capable_edit_class()` / `is_live_classic_password()` (phủ `WindowsForms10.EDIT.*`, `ThunderRT6TextBox`, `TEdit`) và minimal UIA probe (`probe_focused_password_minimal`) không gọi `TextPattern`. |
| `seamora-platform` | Sửa rollback `consumed` + thứ tự `stage -> verify -> release Shift -> send` + xóa `last_esc_restored`; chạy WinEvent listener + MTA UIA worker trên Windows; phát `HookEvent::PasswordFieldChanged(bool)`. |
| `seamora-app` | Hiển thị checkbox cấu hình trên tab **Nâng cao** (Windows) và cập nhật tooltip khay hệ thống. |

---

## 4. Lộ trình triển khai 4 Phase

### Phase 1 — Sửa 4 lỗi tồn đọng & hoàn thiện Tier 0 (Rủi ro thấp, làm ngay)
1. **Rollback `consumed` khi hủy inject ([windows/hook.rs](../../crates/seamora-platform/src/windows/hook.rs)):**
   - Thêm `HookProcessor::cancel_consumed_key(raw_code)` (reset word + xóa `raw_code` khỏi `consumed` + xóa `last_esc_restored`), tránh nuốt key-up khi `verify_focus_unchanged()` thất bại.
   - Đổi thứ tự trong `inject_edit`: `stage clipboard → verify focus/password → release Shift → send` để không để sót Shift key-up nếu clipboard staging mất thời gian và focus vừa đổi.
2. **Kiểm tra `ES_PASSWORD` live + mở rộng lớp edit mật khẩu ([seamora-input-os](../../crates/seamora-input-os/src/lib.rs)):**
   - Thêm `is_password_capable_edit_class()` và `is_password_capable_edit_style()` bao gồm `Edit`, `RichEdit*`, `WindowsForms10.EDIT.*`, `ThunderRT6TextBox`, `TEdit` (giữ nguyên `is_classic_edit_class()` cho delivery mode).
   - Kiểm tra `is_live_classic_password(focus_hwnd)` trực tiếp trên phím in được thay vì chỉ dựa vào cache trong `validate_target()`.
3. **Chặn rò rỉ `EscRestoredWord` ([processor.rs](../../crates/seamora-platform/src/hook/processor.rs)):**
   - `reset_word()` và khi chuyển sang trạng thái không được phép / password phải xóa `last_esc_restored`.
4. **Unit tests đầy đủ** cho `is_password_capable_edit_class`, `cancel_consumed_key`, `EscRestoredWord` clearance, và cập nhật ma trận kiểm thử macOS.

### Phase 2 — Spike đo đạc thực tế trên `winnative`
- Chạy probe UIA tối giản (`GetFocusedElementBuildCache`: `IsPassword`, `RuntimeId`, `ProcessId`, `ControlType`) trên `winnative` với:
  - Win32 / WinForms / WPF / WinUI / WebView2 / Edge / Chrome / Firefox / Electron (nếu có cài).
- Đo:
  - Độ trễ focus → verdict (warm & cold), hành vi `EVENT_OBJECT_FOCUS` + `GA_ROOT` cho WebView2/WPF/trình duyệt.
  - Tính ổn định của `RuntimeId` khi bấm nút mắt 👁️ (`type="password"` ↔ `type="text"`).
  - Mức tăng RAM/CPU trình duyệt và kiểm chứng VS Code không vào screen-reader mode.
- Chốt ngưỡng mặc định cho Tier 2 (mặc định bật hay opt-in).

### Phase 3 — Core State Machine + WinEvent Listener + MTA UIA Worker (Tier 1)
- Cài đặt `seamora-host-policy::password_guard` kèm bộ unit test fake-clock (epoch, sticky, latch, old-field trap, backoff).
- Cài đặt `seamora-input-os::windows::password_probe` (minimal UIA `GetFocusedElementBuildCache`, xác thực `GA_ROOT`/đa PID).
- Cài đặt `seamora-platform::windows::password_monitor` (WinEvent listener thread + MTA UIA worker thread + atomic snapshot) và nối vào `windows/hook.rs` + `HookEvent::PasswordFieldChanged(bool)`.

### Phase 4 — Tier 2 (Web & Electron), Cấu hình UI & Kiểm thử chéo
- Bổ sung cài đặt `PasswordDetection` trong `seamora-core::settings`, checkbox UI song ngữ VI/EN trong `main_window.rs`, và tooltip `Tạm dừng: ô mật khẩu` trong `tray.rs`.
- Chạy đầy đủ `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` (macOS + cross Windows + `seamora-key-voice`), `cargo test --workspace --release`, và build kiểm thử trực tiếp trên `winnative`.

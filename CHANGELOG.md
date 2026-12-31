# Changelog

Tất cả thay đổi đáng chú ý của **CakCak** (`vn.key.seamora.app`) được ghi nhận tại đây.

---

## [2026.12.31] — 2026-12-31 (Build 20261231)

Bản phát hành **CakCak 2026.12.31 (Pro)** phát hành thống nhất phiên bản **CakCak Pro** tích hợp **Nhập liệu giọng nói ngoại tuyến ngay trên thiết bị (TinyASR)**, thiết kế lại **Bảng điều khiển (Control Panel)** tinh gọn 1 màn hình, bổ sung cơ chế bảo vệ ô mật khẩu xuyên nền tảng, chuyển bảng mã tự động theo từng ứng dụng, đồng nhất hành vi `Caps Lock` trên macOS & Windows và tinh chỉnh toàn bộ bộ biểu tượng trong suốt sắc nét.

### Tính năng mới & Thay đổi nổi bật / Highlights

- **Nhập liệu giọng nói trên máy — CakCak Pro (On-device Voice Typing):** Tích hợp động cơ nhận dạng giọng nói **TinyASR** chạy hoàn toàn trên thiết bị (100% cục bộ, không gửi âm thanh lên đám mây, tải mô hình đã xác minh SHA-256 từ CDN `vn-asset.seamora.app` khi sử dụng lần đầu). Gộp toàn bộ bước thiết lập (Quyền truy cập → Ngôn ngữ & Dữ liệu trên máy → Micro & kiểm tra 2 giây → Phím tắt kích hoạt) vào **một màn hình duy nhất**, không sub-tab rườm rà.
- **Thiết kế lại Bảng điều khiển (Control Panel) tinh gọn:** Lược bỏ tab Giới thiệu rời (chuyển sang liên kết trang sản phẩm `seamora.app/vi/products/seamora-key/` và kiểm tra cập nhật `seamora.app/vi/app/seamora-key/download?v=`), nút chuyển nhanh giao diện Sáng / Tối / Theo hệ thống ngay góc trên, đặt mặc định **Theo hệ thống (System Theme)** cho cài đặt mới và gọn hóa nhãn bảng mã (**Unicode**, **Unicode tổng hợp (NFD)**).
- **Tự động chuyển bảng mã theo từng ứng dụng (`app_profiles.ini`):** Cho phép cấu hình bảng mã đầu ra riêng cho từng ứng dụng (ví dụ TCVN3 / VNI Windows cho ứng dụng đặc thù, Unicode cho ứng dụng hiện đại).
- **Bỏ qua ô mật khẩu xuyên nền tảng:** Tự động tạm ngưng bỏ dấu khi người dùng gõ vào ô mật khẩu ở cả ứng dụng desktop lẫn biểu mẫu web, tăng cường độ an toàn và tránh gõ sai mật khẩu.
- **Biểu tượng ứng dụng trong suốt sắc nét:** Tái dựng toàn bộ `AppIcon.ico` (9 kích thước), PNG macOS và 14 asset MSIX trên nền trong suốt chuẩn, khắc phục hoàn toàn viền trắng 4 góc trên Windows Taskbar / Alt+Tab / Start Menu.

### Sửa lỗi & Cải thiện macOS / macOS Improvements & Fixes

- **Sửa chuyển chế độ bằng `Caps Lock` & đồng nhất hành vi:** Cải thiện cơ chế nhấn nhanh `Caps Lock` để chuyển Việt/Anh ổn định trên macOS, thống nhất với Windows.
- **Sửa nhận diện tiêu điểm Electron & ứng dụng ngoài AppKit:** Cải thiện độ chính xác khi nhận diện tiêu điểm và chèn văn bản giọng nói trên các ứng dụng Electron (VS Code, Slack, Notion, Discord…) và ứng dụng không thuần AppKit.
- **Cổng build `#[cfg(target_os = "macos")]` sạch:** Cách ly callback kích hoạt ứng dụng macOS khỏi bản build đa nền tảng.

### Sửa lỗi & Cải thiện Windows / Windows Improvements & Fixes

- **Sửa truyền ký tự ANSI / TCVN3:** Bỏ `GuardChar` không cần thiết, ánh xạ lại mã trang ANSI và ghi đúng `CF_TEXT` khi dán bảng mã cũ trên Windows.
- **Tăng cường độ ổn định hook, clipboard & trình giám sát mật khẩu:** Siết chặt xử lý hook bàn phím, cơ chế giao chữ qua clipboard và tự phục hồi khi chuyển đổi cửa sổ nhanh.
- **Build tĩnh CRT (`+crt-static`) cho cả x64 & ARM64:** Loại bỏ phụ thuộc động vào `VCRUNTIME140.dll`, giúp gói `.zip` / Portable chạy độc lập trên mọi máy Windows 10/11 sạch.
- **Phân phối không cảnh báo SmartScreen:** Hỗ trợ cài trực tiếp qua **Bộ cài Windows chính thức do Microsoft ký** (`get.microsoft.com/installer/download/9NKQ1D21TRNQ`) và **Microsoft Store**, đồng thời khai báo đầy đủ quyền `microphone` & `internetClient` trong gói MSIX cho tính năng Voice Typing Pro.

---

## [2026.12.22] — 2026-12-22 (Build 20261222)

Bản phát hành **CakCak 2026.12.22** đánh dấu tên gọi chính thức **CakCak** cho bộ gõ tiếng Việt mã nguồn mở (tách gọn hoàn toàn khỏi nhánh Lite/Pro cũ), giữ nguyên toàn bộ cấu hình và đường dẫn nâng cấp liền mạch từ **Seamora Key 2026.12.18**, đồng thời cải thiện trải nghiệm giao diện, phím tắt và độ ổn định trên **macOS** và **Windows**.

### Tính năng mới & Thay đổi nổi bật / Highlights

- **Tên gọi mới CakCak & nâng cấp liền mạch:** Đổi tên gói phát hành thành **CakCak** (`CakCak.app` / `CakCak.exe`), giữ nguyên định danh `vn.key.seamora.app`, thư mục cấu hình `seamora-key`, khóa chạy đơn và cấu hình khởi động cùng hệ thống; bảo toàn các khóa INI chưa biết khi lưu cài đặt.
- **Kiểu gõ mặc định Telex & phím tắt Space:** Đặt kiểu gõ mặc định cho cài đặt mới là **Telex** (tắt mặc định phụ âm đầu `f/z/w/j`, giữ nguyên cài đặt của người dùng cũ). Bổ sung hỗ trợ phím **Space** trong phím tắt chuyển nhanh (ví dụ `Ctrl + Space`) kèm cảnh báo trùng phím tắt hệ thống.
- **Tab Giới thiệu tích hợp:** Thay cửa sổ Thông tin tách rời bằng tab **Giới thiệu** ngay trong cửa sổ chính (sau tab Nâng cao) với bố cục gọn gàng, cân đối.
- **Chế độ Portable mở rộng & gói Windows Portable riêng:** Hỗ trợ cả hai tệp đánh dấu `cakcak.portable` và `seamora-key.portable`; phát hành thêm gói `windows-x64-portable.zip` có sẵn `cakcak.portable` để giải nén và chạy ngay không cần cài đặt.
- **Đóng gói gọn nhẹ & kênh Homebrew mới:** Gói phát hành chỉ gồm bộ gõ thuần túy, nâng cấp kênh Homebrew sang `seamora-app/tap/cakcak` (tự động chuyển đổi khi nâng cấp từ `seamora-key`).

### Sửa lỗi & Cải thiện macOS / macOS Improvements & Fixes

- **Hiển thị trên Dock & `Cmd+Tab` khi mở cửa sổ:** Khi có cửa sổ đang mở, CakCak xuất hiện trên Dock và trình chuyển ứng dụng; khi đóng hết cửa sổ, tự động thu gọn về chỉ còn trên thanh menu.
- **Cảnh báo Secure Input trực tiếp trên thanh menu:** Biểu tượng thanh menu hiển thị thêm dấu chấm than khi Secure Input của macOS đang chặn bộ gõ.
- **Menu khay hệ thống gọn gàng hơn:** Gộp mục mở rộng thành một dòng bật/tắt kèm biểu tượng trạng thái switch ngay ở cột icon.

### Sửa lỗi & Cải thiện Windows / Windows Improvements & Fixes

- **Hỗ trợ phím giữ Right Shift ổn định:** Cho phép dùng `Right Shift` dạng nhấn giữ mà không ảnh hưởng gõ chữ hoa hay `Shift+Click`, tự tạm tắt phím tắt Filter Keys / Sticky Keys trong bộ nhớ khi giữ phím.
- **Sửa lỗi tái nhập hook (`hook re-entrancy`):** Ngăn panic khi `SendInput` bên trong keyboard hook cấp thấp kích hoạt lại callback đồng thời.

---

## [2026.12.18] — 2026-12-18 (Build 20261218)

Bản phát hành **Seamora Key Lite 2026.12.18** mang đến toàn bộ lộ trình tính năng cộng đồng (P0–P2), bộ biểu tượng cờ Việt/Mỹ và menu tray HiDPI sắc nét, tối ưu kích thước gói Lite và nâng cấp độ ổn định toàn diện trên **Windows 10/11** và **macOS**.

### Tính năng mới / New Features

- **Gõ trực tiếp 7 bảng mã (Live Encodings):** Hỗ trợ gõ trực tiếp theo `Unicode (NFC)`, `Unicode tổ hợp (NFD)`, `TCVN3 (ABC)`, `VNI Windows`, `VIQR`, `Windows-1258`, và `VISCII`.
- **Chuyển mã nâng cao & giữ nguyên định dạng Word/Excel (RTF/HTML):**
  - Chuyển mã giữ định dạng RTF/HTML (bảng biểu, in đậm/nghiêng, kích thước chữ) và tự ánh xạ phông chữ cũ (`.VnTime`, `VNI-Times` → `Times New Roman`).
  - Tự nhận diện bảng mã nguồn, bỏ dấu tiếng Việt, đổi hoa/thường (`HOA`, `thường`, `Đầu Câu`, `Viết Hoa Từng Từ`), chuyển đổi hàng loạt tệp, phím tắt nhanh `F6` / `F9`.
- **Hồ sơ truyền phím theo ứng dụng (`DeliveryMode`):** Hỗ trợ chế độ `GuardChar`, `Direct`, và `Clipboard` (cho ứng dụng đặc thù như HTKK/CAD/game), kèm bộ chọn ứng dụng đang chạy và preset 1-click (`Dev`, `HTKK`, `CAD`, `Games`).
- **Caps Lock chuyển Việt/Anh & khôi phục phím `Esc`:**
  - Bật mặc định tính năng khôi phục từ gốc bằng `Esc` (`EscRestore`), cải thiện xử lý các trường hợp biên.
  - Tùy chọn dùng phím `Caps Lock` để chuyển nhanh chế độ Việt/Anh (nhấn giữ hoặc Shift+CapsLock vẫn bật/tắt chữ hoa bình thường).
- **Gõ tắt nâng cao & Từ điển cá nhân:**
  - Hỗ trợ gõ tắt nhiều dòng, token động ngày/giờ, gõ tắt ngay trong chế độ tiếng Anh, và nhập/xuất bảng gõ tắt tương thích **UniKey / EVKey**.
  - Thêm từ điển từ loại trừ cá nhân (`user_english.txt`) và tự học từ vừa khôi phục bằng `Esc`.
- **Công cụ kế toán & Ký hiệu nhanh:** Đọc số tiền thành chữ tiếng Việt (chuẩn kế toán) và bảng 16 ký hiệu phổ biến chèn nhanh.
- **Chế độ Portable thực sự:** Chạy với cờ `--portable` hoặc tệp đánh dấu `seamora-key.portable` bên cạnh tệp thực thi để lưu toàn bộ cấu hình ngay trong thư mục ứng dụng mà không ghi vào Registry/Task Scheduler/LaunchAgent.
- **Giao diện tối (Dark Mode), HUD V/E & Biểu tượng mới:**
  - Hỗ trợ Dark Mode (tự động theo hệ thống hoặc chọn thủ công) và thẻ thông báo nhanh `V / E` (Mode HUD) không chiếm tiêu điểm (click-through).
  - Thiết kế lại biểu tượng khay hệ thống dạng cờ Việt Nam / Mỹ tối giản (bản màu và bản đơn sắc monochrome) cùng icon cho toàn bộ mục menu chuột phải.
  - Bổ sung tab **Giới thiệu** trong hộp thoại Thông tin, Việt hóa tên hiển thị và liên kết kiểm tra bản mới không cần mạng nền.
- **Tách kiến trúc bản Lite:** Tối ưu profile `release-lite` nhỏ gọn (`opt-level = "s"`, `lto = "fat"` với `seamora-core` ở `O3`), đảm bảo 0 crate nặng (`wgpu`, `naga`, `resvg`, voice stack).

### Sửa lỗi & Cải thiện Windows / Windows Improvements & Fixes

- **HiDPI Tray & Context Menu:** Gắn trực tiếp `PARGB32` `HBITMAP` theo đúng kích thước `SM_CXSMICON` của Windows (100%–300% DPI) vào `HMENU`, khắc phục hoàn toàn tình trạng icon menu bị thu nhỏ còn `16×16` trên màn hình HiDPI; nâng nguồn icon tray lên `64×64` resample mượt theo DPI.
- **Hiển thị icon đơn sắc chuẩn trên Taskbar tối:** Đọc riêng `SystemUsesLightTheme` (tách biệt với `AppsUseLightTheme`) để chọn màu trắng/tối phù hợp cho thanh tác vụ Windows.
- **UIPI & Khởi động quyền Quản trị (Admin):**
  - Phát hiện chính xác ứng dụng đích đang chạy ở quyền cao hơn (`AccessDenied` / `High IL`), giữ cảnh báo UIPI khi mở Bảng điều khiển, và tự nhả mutex trước khi khởi động lại với quyền Admin (bảo toàn cờ `--portable`).
  - Lên lịch khởi động cùng Windows bằng **Task Scheduler** (`RunLevel=HighestAvailable`, cho phép chạy bằng pin và không giới hạn thời gian).
  - Dùng `CreateToolhelp32Snapshot` làm phương án dự phòng khi liệt kê ứng dụng đang chạy ở quyền cao hơn, đồng thời mở bọc ứng dụng UWP (`ApplicationFrameHost.exe`).
- **Tương đồng hành vi với macOS:**
  - Theo dõi đổi cửa sổ tức thì qua `EVENT_SYSTEM_FOREGROUND` cho Smart Switch và ứng dụng loại trừ; chống double-click tray làm đổi nhầm chế độ Việt/Anh.
  - Mode HUD trên Windows cấu hình `WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST` để không bao giờ cướp tiêu điểm gõ.
  - Dán clipboard an toàn với cờ bỏ qua Clipboard History / Cloud Clipboard và độ trễ khôi phục ổn định (`150ms`).
  - Hỗ trợ rộng các bố cục bàn phím Latin (US/UK/AU/CA/US-International/Boot Camp/Dvorak/Colemak) và tự bỏ UTF-8 BOM khi đọc tệp INI sửa từ Notepad/PowerShell.

### Sửa lỗi & Cải thiện macOS / macOS Improvements & Fixes

- Theo dõi sự kiện Sleep/Wake để tự phục hồi `CGEventTap` sau khi máy thức dậy.
- Chẩn đoán chi tiết tiến trình đang giữ **Secure Input** (kể cả tiến trình nền bị kẹt) và cảnh báo xung đột với bộ gõ hệ thống khác.
- Hiển thị icon menu tray sắc nét chuẩn `@2x` Retina (`36×36px`) và bật `NSMenuItem.preferredImageVisibility = .visible` cho macOS thế hệ mới.
- Tách gói phát hành `.dmg` riêng cho **Apple Silicon (`arm64`)** và **Intel (`x86_64`)** giúp giảm dung lượng tải xuống cho từng dòng máy, ký số `Developer ID` và công chứng (Notarized + Stapled) bởi Apple.

---

## [2026.12.16] — 2026-12-16 (Build 20261216)

- Bản phát hành đầu tiên viết lại hoàn toàn bằng Rust (Edition 2024): bộ gõ tiếng Việt 4 giai đoạn / 25 quy tắc (Telex, Simple Telex 1/2, VNI), kiểm tra chính tả & bảo toàn từ tiếng Anh (~886k ca kiểm thử), chuyển mã 7 bảng mã, Smart Switch, ứng dụng loại trừ, phím tắt tùy chỉnh và bản phát hành macOS Universal ký số + công chứng Apple dưới giấy phép `GPL-3.0-or-later`.

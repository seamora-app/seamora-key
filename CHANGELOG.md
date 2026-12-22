# Changelog

Tất cả thay đổi đáng chú ý của **CakCak** (`vn.key.seamora.app`) được ghi nhận tại đây.

---

## Chưa phát hành

- Kiểu gõ mặc định là **Telex**; mặc định bật "Cho phép dùng f, z, w, j làm phụ âm đầu". Cài đặt đã lưu của người dùng cũ được giữ nguyên.
- macOS: khi có cửa sổ đang mở, CakCak hiện trên Dock và trong trình chuyển ứng dụng (Cmd+Tab); đóng hết cửa sổ thì trở về chỉ còn trên thanh menu.
- Phím tắt tùy chỉnh có thêm phím **Space** (ví dụ Ctrl + Space), kèm cảnh báo khi trùng phím tắt hệ thống.
- Biểu tượng trên thanh menu có thêm dấu chấm than khi Secure Input đang chặn bộ gõ.
- Cửa sổ Thông tin được thay bằng tab **Giới thiệu** sau tab Nâng cao.
- Đổi tên bộ gõ thành CakCak. Giữ định danh ứng dụng, cấu hình, khóa chạy đơn và đăng ký khởi động cũ.
- Bỏ hai bản Lite/Pro và các thành phần giọng nói trong workspace bộ gõ. Gói mới chỉ chứa bộ gõ.
- Giữ khóa INI chưa biết khi lưu. Hỗ trợ cả hai marker portable.
- Đóng gói CakCak cho macOS và Windows. Giữ manifest lịch sử của bản 2026.12.18.
- Nâng số phiên bản lên 2026.12.22 để bộ cài gộp cập nhật được bản 2026.12.18.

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

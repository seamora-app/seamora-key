# Nội dung Giới thiệu & Phát hành Seamora Key (Tiếng Việt)

Tài liệu lưu trữ trọn bộ văn bản giới thiệu sản phẩm bằng tiếng Việt (chuẩn cấu trúc Store Listing / Trang phát hành / GitHub Release) cho phiên bản **2026.12.16 (Build 20261216)**.

---

## Thông tin Cơ bản

- **Tên ứng dụng (App Name):** Seamora Key
- **Phụ đề (Subtitle — ≤ 30 ký tự):** Bộ gõ tiếng Việt siêu nhẹ
- **Danh mục (Category):** Tiện ích (Utilities)
- **Phiên bản (Version):** `2026.12.16` (Build `20261216`)
- **Nền tảng:** macOS 12.0+ (Universal: Apple Silicon & Intel) · Windows 10/11
- **Giấy phép:** Mã nguồn mở `GPL-3.0-or-later`
- **Trang chủ:** https://seamora.app
- **Mã nguồn:** https://github.com/seamorapp/seamora-key
- **Liên hệ / Hỗ trợ:** connect@seamora.app

---

## Văn bản Quảng bá (Promotional Text — ≤ 170 ký tự)

Gõ tiếng Việt mượt mà, không gạch chân, tự nhận diện tiếng Anh khi lập trình hay làm việc. Viết bằng Rust, siêu nhẹ, ký & công chứng Apple, mã nguồn mở GPLv3.

---

## Từ khóa (Keywords — ≤ 100 ký tự)

```
bo go tieng viet,telex,vni,go tieng viet,mac,chuyen ma,unicode,unikey,openkey,seamora
```

---

## Mô tả Đầy đủ (Full Description)

**Seamora Key** là bộ gõ tiếng Việt và công cụ chuyển mã văn bản **liền mạch – nhỏ gọn – tốc độ cao** dành cho macOS và Windows, được viết hoàn toàn bằng **Rust** và phát hành mã nguồn mở theo giấy phép **GPL-3.0-or-later**.

Được thiết kế cho người làm việc hàng ngày với cả tiếng Việt lẫn tiếng Anh (lập trình viên, biên tập viên, văn phòng), Seamora Key loại bỏ cảm giác khựng chữ, gạch chân khó chịu trên trình duyệt và tự động bảo vệ các từ tiếng Anh khỏi bị biến dạng dấu.

### Điểm nổi bật

- **Gõ tiếng Việt mượt mà, không gạch chân**
  Hỗ trợ đầy đủ **Telex**, **Telex đơn giản (Simple Telex)** và **VNI**. Tối ưu riêng cho Chrome, Safari, Firefox, Spotlight, ứng dụng Electron (VS Code, Slack, Notion…) lẫn Terminal và ứng dụng macOS gốc mà không bị nuốt phím hay nhảy chữ trên thanh địa chỉ.

- **Tự nhận diện gõ tiếng Anh thông minh**
  Tự động nhận diện hàng nghìn từ tiếng Anh và thuật ngữ lập trình (`GitHub`, `Firefox`, `server`, `version`, `commit`, `password`…) để giữ nguyên chữ gốc ngay cả khi đang bật chế độ Tiếng Việt. Hỗ trợ chế độ **Khôi phục chữ gốc khi kết thúc từ** (Space, dấu câu, Enter) và phím **Esc** để khôi phục nhanh từ đang gõ.

- **Bỏ dấu linh động & Telex tốc ký hiện đại**
  - Đặt dấu kiểu **cũ** (`hòa, khỏe, thủy`) hoặc **hiện đại** (`hoà, khoẻ, thuỷ`).
  - **Bỏ dấu linh động** ở bất kỳ vị trí nào trong âm tiết (`gisa → giá`, `hoanf → hoàn`, `duongwd → đương`).
  - **Gõ lặp để hoàn tác** (`verr → ver`, `vooo → voo`).
  - **Telex tốc ký:** gõ nhanh phụ âm kép (`cc → ch`, `gg → gi`, `tt → th`…), gõ tắt phụ âm đầu (`f → ph`, `j → gi`, `w → qu`) và phụ âm cuối (`g → ng`, `h → nh`, `k → ch`).
  - **Tự động viết hoa chữ cái đầu câu** sau dấu chấm, dấu hỏi, dấu chấm than hoặc Enter.

- **Smart Switch & Loại trừ ứng dụng**
  Tự động ghi nhớ chế độ **Việt / Anh** riêng cho từng ứng dụng (ví dụ: luôn gõ tiếng Anh trong Terminal / IDE, gõ tiếng Việt trong trình duyệt / ứng dụng chat) và cho phép cấu hình danh sách **Loại trừ ứng dụng**.

- **Gõ tắt văn bản & Chuyển mã 7 bảng mã**
  - Trình soạn thảo **Gõ tắt văn bản** trực quan (`vn → Việt Nam`, `hcm → TP. Hồ Chí Minh`…).
  - Công cụ **Chuyển mã văn bản / Clipboard / Tệp tin** hỗ trợ 7 bảng mã: `Unicode (NFC)`, `Unicode (NFD)`, `TCVN3 (ABC)`, `VNI Windows`, `VIQR`, `CP1258`, `VISCII`.

- **Siêu nhẹ, riêng tư & An toàn tuyệt đối**
  - Giao diện CPU-rendered tối giản, **0 cửa sổ mở** khi thu gọn trên thanh menu macOS, tiêu thụ RAM cực thấp.
  - **Tự động tạm dừng trong ô nhập mật khẩu** (`IsSecureEventInputEnabled` trên macOS) và khi chuyển sang bộ gõ hệ thống khác.
  - **100% xử lý cục bộ trên máy**, không kết nối mạng, không thu thập dữ liệu gõ phím, mã nguồn mở công khai **GPL-3.0-or-later**.
  - Đã được **ký số Developer ID** và **công chứng chính thức bởi Apple (Notarized)** — hỗ trợ cả Apple Silicon (M1/M2/M3/M4) và Intel.

---

## Có gì mới trong Phiên bản `2026.12.16` (Build `20261216`)

- **Bản phát hành chính thức cho macOS (Universal: Apple Silicon & Intel)** đã được ký số **Developer ID Application** và **công chứng bởi Apple (Notarized)**, sẵn sàng cài đặt qua `.dmg` không bị cảnh báo Gatekeeper.
- **Mở mã nguồn theo giấy phép `GPL-3.0-or-later`** và bổ sung đầy đủ thông tin bản quyền, giấy phép trong cửa sổ **Thông tin (About)**.
- Hoàn thiện bộ máy gõ 4 giai đoạn viết bằng Rust (`seamora-core`) đạt độ chính xác trên ~886.000 kiểm thử âm tiết tiếng Việt & từ vựng tiếng Anh.
- Đầy đủ tính năng nâng cao: **Smart Switch theo ứng dụng**, **Loại trừ ứng dụng**, **Telex tốc ký**, **Esc khôi phục từ**, **Tự động viết hoa đầu câu**, **Gõ tắt văn bản** và **Chuyển mã 7 bảng mã**.

---

## Hướng dẫn Cài đặt trên macOS

1. Tải tệp `seamora-key-2026.12.16-universal.dmg` và mở lên.
2. Kéo **Seamora Key** vào thư mục **Applications**.
3. Mở **Seamora Key** lần đầu và cấp quyền **Trợ năng (Accessibility)** tại *Cài đặt Hệ thống → Quyền riêng tư & Bảo mật → Trợ năng* để bộ gõ hoạt động trên toàn hệ thống.
4. Nhấp biểu tượng **V / E** trên thanh menu hoặc dùng phím tắt (`Ctrl + Shift`, `Shift Trái + Shift Phải`, hoặc phím tắt tùy chỉnh) để chuyển nhanh Việt / Anh.

---

## Quyền riêng tư (Privacy Summary)

- **Dữ liệu thu thập:** Không thu thập bất kỳ dữ liệu nào (*Data Not Collected*).
- **Kết nối mạng:** Không sử dụng kết nối Internet; mọi xử lý gõ phím và chuyển mã diễn ra hoàn toàn ngoại tuyến trong bộ nhớ cục bộ.
- **Bảo vệ mật khẩu:** Tự động bỏ qua hoàn toàn các trường nhập mật khẩu được hệ điều hành đánh dấu bảo mật (`IsSecureEventInputEnabled`).

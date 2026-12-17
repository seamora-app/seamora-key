# seamora-key — Kế hoạch Hỗ trợ Linux (Wayland & X11)

> **Phạm vi:** Workspace Rust `seamora-key/` (`seamora-core`, `seamora-platform`, `seamora-key`, và tùy chọn `seamora-ffi` + addon C++17 mỏng cho Fcitx5 ở Phase 4).
> **Đích đến:** Hỗ trợ đầy đủ **Linux Desktop (x86_64 & aarch64)** ngang hàng hành vi với **macOS** và **Windows** trên cả **Wayland** (mặc định Ubuntu 24.04/26.04, Fedora GNOME/KDE, Arch/Hyprland/Sway) và **X11** (Linux Mint Cinnamon, XFCE, MATE, i3).
> **Định danh sản phẩm cố định:**
> - **Binary / Package Name:** `seamora-key`
> - **App ID / Reverse-DNS / D-Bus Name:** `vn.key.seamora.app`
> - **Cấu hình người dùng (XDG):** `$XDG_CONFIG_HOME/seamora-key/` (mặc định `~/.config/seamora-key/`)
> **Bất biến kiến trúc (khớp `AGENTS.md`):**
> - Giữ nguyên triết lý **liền mạch (seamless) — nhỏ gọn (compact) — nhanh (fast)**.
> - `seamora-core` duy trì `#![forbid(unsafe_code)]`, 0 phụ thuộc OS và chỉ phụ thuộc duy nhất `unicode-normalization`.
> - **Không kéo `wgpu`, `naga`, `resvg`, `tokio`, hay `gtk3`/`libappindicator`** vào binary chính `seamora-key`; giữ `iced 0.14` (`tiny-skia` + `canvas`) thuần CPU, hỗ trợ Wayland + X11 gốc và giữ dung lượng release binary < ~8 MB, RAM khi ẩn vào khay < ~15–20 MB, CPU nhàn rỗi ~0%.
> - **Không dùng giải pháp xâm lấn bảo mật** (không yêu cầu `root`/`sudo`, không thêm user vào nhóm `input` để sniff `/dev/input` toàn hệ thống, không vô hiệu hóa cách ly Wayland).
> - Tương thích 100% schema `settings.ini`, `shortcuts.ini`, `excluded_apps.ini`, `app_modes.ini` với Windows và macOS.
> - Mọi Phase phải vượt qua đầy đủ cổng kiểm định trên Linux, macOS và Windows:
>   1. `cargo fmt --check`
>   2. `cargo clippy --workspace --all-targets -- -D warnings`
>   3. `cargo test --workspace --release` (toàn bộ ~886k assertions + unit tests Linux/macOS/Windows)
>   4. `cargo tree -p seamora-key` không chứa `wgpu`, `naga`, `gtk-sys`

---

## 1. Phân tích Kiến trúc Linux & Quyết định Kỹ thuật Cốt lõi

### 1.1 Tại sao mô hình Hook toàn cục (như Windows/macOS) không phù hợp với Linux hiện đại?

Trên Windows (`WH_KEYBOARD_LL` + `SendInput`) và macOS (`CGEventTap` + `CGEventKeyboardSetUnicodeString`), hệ điều hành cung cấp cơ chế chặn/bơm phím toàn cục. Tuy nhiên, trên **Linux năm 2026**:

1. **Wayland là mặc định trên đa số distro phổ biến** (Ubuntu GNOME, Fedora GNOME & KDE Plasma 6, openSUSE, Arch/Hyprland/Sway/COSMIC). Theo thiết kế bảo mật của Wayland, ứng dụng thường **bị cấm tuyệt đối** nghe lén bàn phím toàn cục hoặc bơm phím sang cửa sổ khác.
2. **Linux đã có sẵn kiến trúc IME chuẩn hóa cho cả Wayland lẫn X11** là **IBus** và **Fcitx5** (giao tiếp trực tiếp với compositor qua `zwp_input_method_v1/v2`, `zwp_text_input_v3`, GTK/Qt immodule và XIM).
3. Với IME chuẩn (IBus/Fcitx5), bộ gõ sở hữu **Preedit buffer** trong lúc gõ một từ → **không cần gửi Backspace tổng hợp**, **không cần hack `GuardChar` (`U+202F`)**, **không bị nhấp nháy xanh trên thanh địa chỉ Chrome/Firefox/VS Code**, và **nhận cờ ô mật khẩu (`Password`/`Pin`) trực tiếp từ hệ điều hành**.

### 1.2 So sánh các Phương án Input Backend trên Linux

| Tiêu chí | **A. IBus Engine thuần Rust (`zbus` D-Bus)** | **B. Fcitx5 Addon (C++17 shim + Rust `seamora-core`)** | C. `evdev` + `uinput` daemon | D. X11 `XRecord` + `XTest` |
|---|---|---|---|---|
| **Wayland** | **Gốc (Native)** — cài sẵn trên Ubuntu, Fedora, Debian, GNOME | **Gốc (Native)** — KDE Plasma 6 khuyến nghị chính thức, chuẩn trên Arch/Hyprland/Sway | Chạy ở tầng kernel nhưng vỡ UX | **Không chạy** (chỉ XWayland) |
| **X11** | **Gốc (Native)** — Mint Cinnamon, XFCE, MATE, i3 | **Gốc (Native)** — mọi DE X11 | Kém ổn định | Chạy được nhưng lỗi Chrome/Electron |
| **Chất lượng gõ tiếng Việt** | **Xuất sắc:** Preedit 0 nhấp nháy + fallback `CommitBackspace` cho app đặc thù | **Xuất sắc:** Preedit siêu mượt trên Qt6/KDE/Electron/Steam/Wine | **Rất kém:** `uinput` chỉ gửi keycode vật lý, không gửi được Unicode `ế`/`ự` trực tiếp (phải hack `Ctrl+Shift+U` chậm & hay vỡ) | Trung bình (phải mượn tạm keycode trống trong XKB map) |
| **Bảo vệ ô mật khẩu** | **100% chuẩn OS** (`InputPurpose::Password` / `Pin`) | **100% chuẩn OS** (`CapabilityFlag::Password`) | **Không có** (nguy cơ lộ mật khẩu) | **Không có** |
| **Quyền & Cài đặt** | **Không cần `root`/udev** — cài gói `.deb`/`.rpm`/AUR xong chọn ngay trong Settings | **Không cần `root`/udev** — cài gói `fcitx5-seamora-key` | Cần `udev` + nhóm `input` (bề mặt keylogger toàn hệ thống) | Chỉ chạy X11 |
| **Quyết định** | **BACKEND CHÍNH #1 (Phase 1–3)** | **BACKEND CHÍNH #2 (Phase 4)** | **LOẠI BỎ** | **LOẠI BỎ** |

> **Chiến lược 2 tầng (Dual-IME, Một lõi duy nhất):**
> - **Giai đoạn 1 (MVP → GA cho đa số người dùng Linux):** **IBus Engine thuần Rust** tích hợp ngay trong binary `seamora-key` (`seamora-key --ibus`) — bao phủ **Ubuntu, Fedora, Debian, Pop!_OS, Linux Mint, XFCE, GNOME (Wayland & X11)** mà không cần bất kỳ thư viện C `libibus` nào.
> - **Giai đoạn 2 (Mở rộng hoàn chỉnh cho KDE/Arch/Tiling WM):** **Fcitx5 Addon** (`fcitx5-seamora-key`, ~350 dòng C++17 liên kết tĩnh tới `seamora-ffi` chứa `seamora-core`) — dùng chung **100% file cấu hình `~/.config/seamora-key/`**, **100% giao diện Control Panel `seamora-key`**, và **100% giao thức điều khiển D-Bus `vn.key.seamora.Engine`**.

---

### 1.3 Kiến trúc Tiến trình & Giao tiếp (Zero-GTK3, Zero-Tokio)

Trên Linux, `ibus-daemon` tự quản lý vòng đời tiến trình engine (spawn theo file component XML), trong khi người dùng có thể mở/đóng Bảng điều khiển hoặc chạy biểu tượng khay hệ thống độc lập. Do đó, binary `seamora-key` vận hành theo kiến trúc **Single Binary, Multi-Mode**:

```text
┌─────────────────────────────────────────────────────────────────────────┐
│                        seamora-key (Single Binary)                      │
├───────────────────────────────────┬─────────────────────────────────────┤
│  Mode 1: `seamora-key --ibus`     │  Mode 2: `seamora-key [--tray]`     │
│  (do ibus-daemon tự khởi chạy)    │  (GUI Control Panel + Tray Daemon)  │
│                                   │                                     │
│  • Headless (~3–5 MB RSS)         │  • iced::daemon (tiny-skia, CPU)    │
│  • Không khởi tạo iced/Wayland    │    chạy gốc trên Wayland & X11      │
│  • Kết nối IBus bus qua `zbus`    │  • Tray: `ksni` (StatusNotifierItem │
│  • Sở hữu `ImeSession` (shared    │    thuần Rust D-Bus, KHÔNG GTK3!)    │
│    preedit state machine)         │  • File dialogs: `rfd` xdg-portal   │
│  • Đẩy Properties lên Top Bar     │  • Clipboard: `arboard`             │
│    GNOME (VN/EN, Bảng ĐK, Chuyển  │    (+ wayland-data-control)         │
│    mã) — chạy tốt cả khi GNOME    │  • Single-instance: `flock` tại     │
│    không cài AppIndicator!        │    `$XDG_RUNTIME_DIR/seamora-key`   │
│                                   │                                     │
│  • Cung cấp D-Bus Service         │  • Gọi/Lắng nghe D-Bus Service      │
│    `vn.key.seamora.Engine`   ◄────┼──► `vn.key.seamora.Engine`          │
│    trên Session Bus:              │    - ReloadConfig() (< 1ms live)    │
│    - GetState()                   │    - SetVietnamese(bool)            │
│    - SetVietnamese(bool)          │    - Signal: ModeChanged(bool)      │
│    - ReloadConfig()               │    - Signal: ActiveAppChanged(id,ex)│
│    - Signal: ModeChanged          │    - Ping() → kiểm tra IME đã bật   │
│    - Signal: ActiveAppChanged     │      chưa để hiện banner hướng dẫn  │
└───────────────────────────────────┴─────────────────────────────────────┘
                                    ▲
                                    │ (Phase 4 — dùng chung D-Bus + INI)
                     ┌──────────────┴──────────────┐
                     │   fcitx5-seamora-key (.so)  │
                     │  C++17 shim + `seamora-ffi` │
                     └─────────────────────────────┘
```

### 1.4 Stack Dependency Linux (Giữ Binary Siêu Nhỏ & Sạch)

| Thành phần | Windows / macOS hiện tại | Linux mới | Ghi chú bất biến |
|---|---|---|---|
| **GUI** | `iced 0.14` (`tiny-skia`, `canvas`) | `iced 0.14` (`tiny-skia`, `canvas`, hỗ trợ sẵn Wayland + X11 qua `winit`/`softbuffer`) | 0 `wgpu`, 0 `naga` |
| **System Tray** | `tray-icon 0.28` + `muda` | **`ksni`** (StatusNotifierItem thuần Rust qua D-Bus) + **IBus Panel Properties** (cho vanilla GNOME) | **Loại bỏ hoàn toàn `gtk3` / `libayatana-appindicator3`** (tránh xung đột event loop GTK vs `winit`!) |
| **D-Bus (IBus + Control IPC)** | — | **`zbus`** (`default-features = false`, chỉ bật `blocking` hoặc executor tối giản; **không kéo `tokio`**) | Thuần Rust, không cần `libdbus-1` hay `libibus-1.0` |
| **File Dialogs** | `rfd 0.18` (native Win32/Cocoa) | `rfd 0.18` với `default-features = false, features = ["xdg-portal"]` | Native GNOME/KDE portal, **không kéo `gtk3`** |
| **Clipboard** | `arboard 3` | `arboard 3` với feature `wayland-data-control` | Chạy cả Wayland và X11 |
| **Global Hotkey** | `global-hotkey 0.11` | **Xử lý trực tiếp trong `ImeSession`** (chạy 100% trên cả Wayland & X11 cho mọi tổ hợp `L-Shift+R-Shift`, `Ctrl+Shift`, `Alt+Z`, `Ctrl+Shift+K`…) + tùy chọn `org.freedesktop.portal.GlobalShortcuts` | Không dùng `global-hotkey` (chỉ hỗ trợ X11) trên Linux |
| **Single-Instance** | Mutex (Win) / `flock` (macOS) | Chia sẻ `flock(LOCK_EX \| LOCK_NB)` từ `macos/instance.rs` thành `unix/instance.rs` | 0 dependency mới (`libc` đã có sẵn) |
| **Autostart** | Registry `Run` / `LaunchAgents` | XDG Autostart `~/.config/autostart/vn.key.seamora.app.desktop` | Chuẩn Freedesktop cho mọi DE |
| **Mở URL ngoài** | `rundll32` / `open` | `xdg-open` | Chuẩn Freedesktop |

> **Lưu ý quan trọng về `Cargo.toml`:** Chuyển `tray-icon` và `global-hotkey` từ `[dependencies]` chung sang `[target.'cfg(any(target_os = "macos", target_os = "windows"))'.dependencies]` trong `crates/seamora-key/Cargo.toml` và `crates/seamora-platform/Cargo.toml`, và đưa `ksni` + `zbus` vào `[target.'cfg(target_os = "linux")'.dependencies]`. Điều này bảo đảm:
> - Build Windows & macOS **không đổi 1 byte dependency nào**.
> - Build Linux **không bị kéo GTK3 / X11-only crates**.

---

## 2. Thiết kế State Machine `ImeSession` Dùng Chung (IBus & Fcitx5)

### 2.1 Tại sao cần `ImeSession` riêng bên cạnh `HookProcessor`?

- `HookProcessor` (`crates/seamora-platform/src/hook/processor.rs`) được thiết kế cho mô hình **OS Hook**: ứng dụng đích đang giữ các ký tự gõ dở, nên khi đổi `to` + `o` → `tô`, nó phải tính `Edit::between("to", "tô") = delete 1, insert "ô"` và gửi `Backspace` + Unicode.
- Trên Linux IME (IBus & Fcitx5), bộ gõ hỗ trợ **2 chế độ delivery** (tương đương `Direct` vs `GuardChar` trên macOS/Windows):
  1. **`LinuxDeliveryMode::Preedit` (Mặc định — khuyến nghị):** Bộ gõ giữ từ đang gõ trong **Preedit** (gạch chân nhẹ) cho đến khi gặp phím ngắt từ (`Space`, dấu câu, `Enter`, `Tab`) hoặc mất focus (`FocusOut` / `Reset`). Khi commit chỉ gửi đúng chuỗi hoàn chỉnh một lần → **0 Backspace, 0 nhấp nháy, hoạt động chuẩn trên 99% ứng dụng Wayland/X11**.
  2. **`LinuxDeliveryMode::CommitBackspace` (Dự phòng cho ứng dụng kỵ Preedit):** Dùng `delete_surrounding_text` (nếu app khai báo `IBUS_CAP_SURROUNDING_TEXT`) hoặc `forward_key_event(BackSpace)` + `commit_text` (giống `HookProcessor` trên macOS/Windows), hữu ích với một số game Steam/Wine hoặc editor cũ không thích gạch chân preedit.

### 2.2 Contract của `crates/seamora-platform/src/hook/ime.rs`

Tạo module thuần Rust (0 OS deps, 100% unit-testable trên cả 3 OS):

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinuxDeliveryMode {
    Preedit,
    CommitBackspace,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImeAction {
    /// Trả phím nguyên bản cho ứng dụng đích.
    PassThrough,
    /// Nuốt phím (không thay đổi văn bản).
    Consume,
    /// Đã kích hoạt phím tắt đổi chế độ VN/EN (L-Shift+R-Shift, Ctrl+Shift, hoặc Custom Hotkey).
    ToggleMode {
        /// Nếu đang có preedit dở dang khi đổi sang EN, commit sạch trước khi tắt.
        commit_before_toggle: Option<String>,
    },
    /// Cập nhật chuỗi gạch chân preedit hiện tại.
    UpdatePreedit { text: String },
    /// Ẩn & xóa preedit (khi Backspace hết ký tự cuối cùng trong preedit).
    HidePreedit,
    /// Kết thúc từ: ẩn preedit, commit `text` (đã qua bộ chuyển bảng mã nếu != UnicodeNfc),
    /// và nếu `pass_key == true` thì để ứng dụng tự xử lý phím gốc (Enter, Tab, phím mũi tên...).
    Commit { text: String, pass_key: bool },
    /// Chế độ fallback CommitBackspace (cho app không dùng Preedit).
    BackspaceCommit {
        delete: usize,
        insert: String,
        pass_key: bool,
    },
}
```

**Xử lý toàn bộ tính năng của `seamora-core` trong `ImeSession`:**

| Tính năng | Cách hoạt động trong `ImeSession` (Preedit Mode) |
|---|---|
| Gõ Telex / Simple Telex 1 / Simple Telex 2 / VNI | `engine.push(ch, &opts)` → trả `UpdatePreedit { text: engine.word() }` |
| `Backspace` | Nếu preedit không rỗng: `engine.backspace()` → nếu vẫn còn chữ thì `UpdatePreedit`, nếu rỗng thì `HidePreedit` (nuốt Backspace). Nếu preedit đã rỗng: `PassThrough` (app tự xóa ký tự đã commit; có thể mở rộng `surrounding_text` về sau). |
| `Space`, dấu câu (`.`, `,`, `;`, `!`, `?`…), `Enter`, `Tab` | Nếu preedit rỗng: cập nhật `sentence_start` qua `commit_boundary` rồi `PassThrough`. Nếu preedit không rỗng: chạy `engine.commit_boundary(delimiter, &opts)` để kích hoạt **Deferred English**, **Full-raw doubled English (`pass`/`error`)**, **Shortcut Expansion (`vn` → `Việt Nam`)**, sửa **`ươ`**; sau đó áp `opts.encoding` (`converter::convert_text` nếu `!= UnicodeNfc`) rồi trả `Commit { text: final_word + delimiter_if_char, pass_key: is_enter_or_tab }`. |
| `EscRestore` (`là` + `Esc` → `laf`) | Khi `opts.esc_restore` bật và từ đã biến đổi: gọi `engine.restore_raw_word()` → `UpdatePreedit { text: raw }` (hoặc `Commit` + `Consume`). Nếu từ chưa biến đổi → `PassThrough` để Vim/Dialog dùng `Esc` bình thường! |
| `AutoCapitalize` | Đọc `engine.is_sentence_start()` khi `engine.word().is_empty()` → tự nâng chữ hoa đầu câu hệt Windows/macOS. |
| Phím tắt đổi chế độ (`L-Shift+R-Shift`, `Ctrl+Shift`, `Alt+Z` / custom hotkey) | Kiểm tra ngay trong `ImeSession::handle_key` (gồm cả `opts.hotkey_enabled` + `opts.hotkey`, chặn auto-repeat bằng trạng thái held) → chạy được trên **cả Wayland và X11** mà không cần `XGrabKey`! |
| `FocusOut` / `Reset` / Chuột bấm sang vị trí khác | `ime.flush_preedit()` trả `Option<String>` để commit sạch từ đang gõ dở rồi `engine.reset()`, không bao giờ làm mất từ đang gõ khi bấm chuột hoặc chuyển cửa sổ. |
| Ô mật khẩu (`Password` / `Pin`) & Ứng dụng loại trừ | Gọi `ime.set_bypassed(true)` → flush preedit nếu có và trả `PassThrough` cho mọi phím (vẫn cho phép phím tắt chuyển chế độ VN/EN hoạt động). |

---

## 3. Chiến lược Xử lý Chi tiết Hệ sinh thái Linux

### 3.1 Phát hiện Ứng dụng Active cho Smart Switch & Excluded Apps (Minh bạch giữa X11 & Wayland)

Do giới hạn bảo mật khác nhau giữa các compositor Linux, sử dụng chuỗi **Provider ưu tiên giảm dần (`LinuxAppTracker`)**:

1. **Tầng 1 — Trực tiếp từ IME Context (Ưu tiên cao nhất, 0 quyền đặc biệt):**
   - **Fcitx5 (Phase 4):** `InputContext::program()` trả chính xác tên tiến trình (`"firefox"`, `"code"`, `"kitty"`, `"konsole"`) trên **cả Wayland và X11**.
   - **IBus:** Dùng `FocusInId` / `client` / `object_path` kết hợp thông tin từ IBus 1.5.29+ (nếu có). Khi một ứng dụng mở context mới, theo dõi theo `InputContext` ID để ít nhất giữ chế độ theo từng cửa sổ ngay cả trên compositor khép kín.
2. **Tầng 2 — X11 EWMH (khi `$XDG_SESSION_TYPE == "x11"`):**
   - Đọc `_NET_ACTIVE_WINDOW` → `_NET_WM_PID` → `/proc/<pid>/comm` (hoặc `WM_CLASS` chuẩn hóa lowercase, VD `firefox`, `code`, `gnome-terminal`) — chính xác 100%, không cần tool ngoài.
3. **Tầng 3 — Compositor IPC chỉ-đọc (khi `$XDG_SESSION_TYPE == "wayland"`):**
   - **Hyprland** (`$HYPRLAND_INSTANCE_SIGNATURE`): đọc `activewindow` qua socket `$XDG_RUNTIME_DIR/hypr/<sig>/.socket.sock` (thuần Rust `UnixStream`, < 0.2ms, lấy chính xác `class`).
   - **Sway** (`$SWAYSOCK`): gửi `GET_TREE` qua IPC socket (thuần Rust `UnixStream`).
   - **GNOME Wayland / KDE Plasma 6 Wayland:** Không dùng hack không chính thức; ghi nhận rõ trạng thái trong UI (Smart Switch trên KDE dùng Fcitx5 `ic->program()` là đầy đủ 100%; trên GNOME Wayland dùng per-InputContext tracking + thông báo rõ nếu bị giới hạn đọc tên app toàn cục).
4. **Quy tắc định danh ứng dụng trên Linux (`excluded_apps.ini` & `app_modes.ini`):**
   - Chuẩn hóa lowercase theo tên binary/WM_CLASS (VD: `kitty`, `alacritty`, `wezterm`, `code`, `firefox`, `jetbrains-*`), hoàn toàn tương thích với logic wildcard `*` có sẵn trong `seamora_core::app_rules::ExcludedApps`.

### 3.2 Bản đồ Phím X11/XKB Keysym → `LogicalKey` (`crates/seamora-platform/src/linux/keymap.rs`)

IBus và Fcitx5 đều truyền `(keyval: X11 Keysym, keycode: hardware evdev/XKB keycode, state: modifier bitmask)`.

- **Ưu tiên ánh xạ theo hardware `keycode`** (evdev keycode: `KEY_A = 30`, `KEY_Q = 16`, ..., `KEY_BACKSPACE = 14`, `KEY_ENTER = 28`, `KEY_SPACE = 57`, `KEY_ESC = 1`, `KEY_LEFTSHIFT = 42`, `KEY_RIGHTSHIFT = 54`, `KEY_LEFTCTRL = 29`, `KEY_RIGHTCTRL = 97`, `KEY_LEFTALT = 56`, `KEY_RIGHTALT = 100`, `KEY_LEFTMETA = 125`, `KEY_RIGHTMETA = 126`, `KEY_CAPSLOCK = 58`) để giữ chính xác cả `LShift` vs `RShift`, `LCtrl` vs `RCtrl`, và dấu `[`/`]`/`{`/`}` giống `macos/keymap.rs`!
- Fallback kiểm tra `keyval` (`XK_a..=XK_z`, `XK_A..=XK_Z`, `XK_0..=XK_9`, dấu câu) cho bố cục phi-QWERTY (Dvorak/Colemak) — đảm bảo gõ `tooi` đúng cả trên Dvorak/Colemak!
- Lưu ý: Trên IBus, `keycode` là **evdev keycode** (khác X11 keycode 8 đơn vị: `x11_keycode = evdev_keycode + 8`). Cần viết unit tests khóa chặt bảng ánh xạ này để không bao giờ lệch offset `+8`.

### 3.3 Bảng Xung đột Phím tắt Linux (`LinuxHotkeys` trong `seamora-core/src/os_hotkeys.rs`)

- **Cấm cứng (`HotkeyImportance::Essential`):** `Ctrl+A`, `Ctrl+C`, `Ctrl+V`, `Ctrl+X`, `Ctrl+Y`, `Ctrl+Z` (đồng nhất Windows & chuẩn desktop Linux).
- **Cảnh báo cần xác nhận (`HotkeyImportance::Normal`):**
  - `Ctrl+Shift+U` — *GTK / IBus: nhập ký tự Unicode theo mã hex* (xung đột đặc thù cực kỳ phổ biến trên Linux!)
  - `Ctrl+Shift+C` / `Ctrl+Shift+V` — *Terminal: sao chép / dán*
  - `Ctrl+Alt+T` — *GNOME / Ubuntu / Mint: mở Terminal*
  - `Ctrl+Alt+L` — *GNOME / KDE / Cinnamon: khóa màn hình*
  - `Ctrl+Alt+D` — *GNOME / KDE: hiện màn hình nền (Desktop)*
  - `Ctrl+Alt+N` / `Ctrl+Shift+N` — *File manager: tạo thư mục mới / cửa sổ ẩn danh*
  - `Ctrl+D`, `Ctrl+L`, `Ctrl+R`, `Ctrl+W`, `Ctrl+T`, `Ctrl+N`, `Ctrl+F`, `Ctrl+H`, `Alt+D`, `Alt+A`.

### 3.4 Font chữ & Hiển thị HiDPI trên Linux

- `iced 0.14` (`cosmic-text` + `fontdb`) tự đọc cấu hình `fontconfig` của hệ điều hành (`sans-serif` → thường ánh xạ sang `Ubuntu`, `Noto Sans`, `Cantarell`, `DejaVu Sans`, `Liberation Sans`).
- Các glyph cần kiểm chứng trên font mặc định của Ubuntu/Fedora/Arch: toàn bộ nguyên âm tiếng Việt NFC (`ắ`, `ặ`, `ể`, `ữ`, `ỷ`, `đ`, `Đ`) + các ký tự UI (`→`, `⇄`, `·`, `•`, `…`, `©`).
- Lưu ý: Trên một số bản cài Linux tối giản (Arch/Sway) chỉ cài `DejaVu Sans` hoặc thiếu font mũi tên `⇄` (`U+21C4`), cần kiểm thử thực tế; nếu thiếu glyph ở môi trường tối giản, khuyến nghị dependency gói `.deb`/`.rpm` thêm `Recommends: fonts-noto-core` (Debian/Ubuntu) / `google-noto-sans-fonts` (Fedora) thay vì phình binary bằng font nhúng trừ khi thật sự cần thiết.

### 3.5 Đường dẫn Runtime & Config theo Chuẩn XDG

Cập nhật `crates/seamora-platform/src/paths.rs`:
- **Config (`settings.ini`, `shortcuts.ini`, `excluded_apps.ini`, `app_modes.ini`):** `$XDG_CONFIG_HOME/seamora-key/` (fallback `~/.config/seamora-key/`) — **đã có sẵn trong `paths.rs`!**
- **Lock file (`seamora-key.lock`):** Trên Linux ưu tiên `$XDG_RUNTIME_DIR/seamora-key.lock` (RAM tmpfs, tự dọn sạch khi reboot, không nằm trên NFS home) với fallback về `config_dir().join("seamora-key.lock")`.
- **Log (`hook.log`):** `$XDG_STATE_HOME/seamora-key/hook.log` hoặc giữ đồng nhất trong `config_dir().join("hook.log")` (khuyến nghị giữ trong `config_dir()` để người dùng tìm log ở 1 chỗ duy nhất giống macOS & Windows).
- **Autostart:** `$XDG_CONFIG_HOME/autostart/vn.key.seamora.app.desktop` (fallback `~/.config/autostart/vn.key.seamora.app.desktop`).

---

## 4. Cấu trúc Module Dự kiến trong Workspace

```text
seamora-key/
├── Cargo.toml                              # Thêm zbus, ksni (chỉ target linux); chỉnh rfd/arboard features cho linux
├── assets/
│   └── linux/                              # MỚI
│       ├── vn.key.seamora.app.desktop      # Desktop entry (Control Panel)
│       ├── vn.key.seamora.app.metainfo.xml # AppStream metadata
│       ├── ibus/
│       │   └── seamora-key.xml             # IBus component manifest
│       └── fcitx5/                         # Phase 4
│           ├── seamora-key.conf
│           └── seamora-key-addon.conf
├── crates/
│   ├── seamora-core/                       # #![forbid(unsafe_code)], 0 OS deps
│   │   └── src/
│   │       ├── hotkey.rs                   # + TargetOs::Linux
│   │       ├── os_hotkeys.rs               # + LinuxHotkeys
│   │       └── i18n.rs                     # + Chuỗi song ngữ VI/EN cho TargetOs::Linux + Linux IME setup banner
│   ├── seamora-platform/
│   │   └── src/
│   │       ├── hook/
│   │       │   ├── mod.rs
│   │       │   ├── processor.rs            # Giữ nguyên (Windows/macOS)
│   │       │   └── ime.rs                  # MỚI: ImeSession + LinuxDeliveryMode + ImeAction (0 OS deps, shared IBus/Fcitx5)
│   │       ├── unix/                       # MỚI: Shared POSIX utilities (macOS + Linux)
│   │       │   ├── mod.rs
│   │       │   └── instance.rs             # Chuyển flock SingleInstanceGuard từ macos/instance.rs dùng chung
│   │       ├── linux/                      # MỚI (#[cfg(target_os = "linux")])
│   │       │   ├── mod.rs
│   │       │   ├── keymap.rs               # X11/XKB keysym & evdev keycode -> LogicalKey
│   │       │   ├── startup.rs              # LinuxStartup (~/.config/autostart/vn.key.seamora.app.desktop)
│   │       │   ├── dbus_control.rs         # Session D-Bus service & client `vn.key.seamora.Engine`
│   │       │   ├── ibus.rs                 # IBus D-Bus Factory + Engine (`seamora-key --ibus`) thuần Rust
│   │       │   ├── active_app.rs           # LinuxAppTracker (X11 EWMH / Hyprland / Sway / graceful fallback)
│   │       │   └── status.rs               # Kiểm tra IBus/Fcitx5 đang chạy & engine đã kích hoạt chưa
│   │       └── lib.rs                      # Gắn cfg(target_os = "linux") cho Startup, Hotkeys, URL (xdg-open), Hook/Engine bridge
│   ├── seamora-key/
│   │   └── src/
│   │       ├── main.rs                     # Xử lý `--ibus` trước SingleInstanceGuard GUI; giữ `--tray`
│   │       ├── tray.rs                     # Tách backend: `tray-icon` (macOS/Win) vs `ksni` (Linux) chung 1 Trait/API
│   │       ├── app.rs                      # Tích hợp Linux Engine D-Bus client + banner hướng dẫn bật IBus/Fcitx5
│   │       └── ui/
│   │           ├── main_window.rs          # Banner hướng dẫn Linux IME (tương tự Accessibility banner trên macOS)
│   │           ├── excluded_apps.rs        # Ví dụ app Linux (`firefox, code, kitty, Alacritty`)
│   │           └── about.rs                # Cập nhật nền tảng "Rust · Windows, macOS & Linux" + credit `zbus`, `ksni`
│   └── seamora-ffi/                        # Phase 4 (tùy chọn): C-ABI staticlib bọc `ImeSession` cho Fcitx5 addon
├── extras/
│   └── fcitx5-seamora-key/                 # Phase 4: CMake + ~350 LOC C++17 Fcitx5 addon liên kết tĩnh `libseamora_ffi.a`
├── scripts/
│   └── build-linux.sh                      # MỚI: Build release + .deb + .rpm + portable .tar.gz + SHA-256
└── .github/workflows/ci.yml                # Thêm job `build-linux` (ubuntu-24.04)
```

---

## 5. Lộ trình Triển khai Chi tiết theo từng Phase

### Phase 0: Chuẩn hóa Core & Cross-Platform Abstractions (Không phụ thuộc Linux daemon)

**Mục tiêu:** Mọi crate biên dịch sạch trên `x86_64-unknown-linux-gnu` và `aarch64-unknown-linux-gnu`; không phá macOS & Windows.

**Công việc cụ thể:**
1. **`seamora-core`:**
   - Thêm `TargetOs::Linux` trong `crates/seamora-core/src/hotkey.rs` (`#[cfg(target_os = "linux")]` → `TargetOs::Linux`).
   - Thêm bảng `LinuxHotkeys` trong `crates/seamora-core/src/os_hotkeys.rs` + mở rộng `crates/seamora-core/tests/hotkey_tests.rs`.
   - Thêm toàn bộ chuỗi song ngữ VI/EN cho `TargetOs::Linux` trong `crates/seamora-core/src/i18n.rs`:
     - `alt_modifier_label` → `"Alt"`
     - `startup_label` → `"Khởi động cùng Linux (Tài khoản này)"` / `"Start at login (Current User)"`
     - `start_to_tray_label`, `hide_to_tray_label`, `hotkey_hint_label`, `duplicate_instance_notice`
     - `linux_ime_banner` (hướng dẫn bật bộ gõ Seamora Key trong Cài đặt bàn phím / IBus).
2. **`seamora-platform`:**
   - Chuyển `macos/instance.rs` (`flock`) thành `unix/instance.rs` (`#[cfg(unix)]`) dùng chung cho macOS và Linux; cập nhật `paths::lock_file_path()` dùng `$XDG_RUNTIME_DIR` trên Linux.
   - Thêm `crates/seamora-platform/src/linux/startup.rs` triển khai `StartupAdapter` qua `~/.config/autostart/vn.key.seamora.app.desktop` (atomic write + đọc kiểm tra `Hidden=true`/`X-GNOME-Autostart-enabled=false`).
   - Cập nhật `open_external_url` hỗ trợ `xdg-open` trên Linux.
   - Bổ sung `PermissionStatus::NeedsLinuxImeSetup` (hoặc tổng quát hóa `SetupStatus`) để tái sử dụng cơ chế banner hướng dẫn có sẵn trên Control Panel.
3. **`seamora-platform/src/hook/ime.rs`:**
   - Triển khai trọn vẹn `ImeSession` hỗ trợ cả `LinuxDeliveryMode::Preedit` và `LinuxDeliveryMode::CommitBackspace`, bao gồm:
     - Gõ 4 kiểu gõ (Telex, Simple Telex 1/2, VNI), AutoEnglish, DeferredEnglish, FlexibleTone, RepeatKeyUndo, ShortcutExpansion, QuickTelex, QuickStart/EndConsonant, AllowZfwj, EscRestore, AutoCapitalize, Encoding conversion.
     - Modifier chords (`L-Shift+R-Shift`, `Ctrl+Shift`) + Custom Toggle Hotkey (`Alt+Z`, `Ctrl+Shift+K`…) xử lý nội tại không cần `XGrabKey`.
     - `flush_preedit()` và `set_bypassed(bool)` (cho Password/Pin và Excluded Apps).
   - Viết bộ unit test đầy đủ `crates/seamora-platform/tests/ime_session_tests.rs` (chạy trên cả 3 OS).

**Verification Gate Phase 0:**
```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --release
```
Pass 100% trên macOS, Windows và Linux (`ubuntu-24.04` trong CI hoặc VM/Docker).

---

### Phase 1: IBus Engine Thuần Rust (`seamora-key --ibus`) & Giao thức Điều khiển D-Bus

**Mục tiêu:** Gõ tiếng Việt hoàn chỉnh trên GNOME Wayland, GNOME X11, Cinnamon, XFCE, KDE (khi chọn IBus) chỉ bằng một lệnh `seamora-key --ibus` mà không phụ thuộc `libibus` C.

**Công việc cụ thể:**
1. **`crates/seamora-platform/src/linux/keymap.rs`:**
   - Ánh xạ chính xác `(keyval, keycode, state)` từ IBus → `KeyInput` (`LogicalKey`, `shift_down`, `caps_lock_on`, `ctrl_down`, `alt_down`, `meta_down`, `pressed = (state & IBUS_RELEASE_MASK) == 0`).
   - Unit tests kiểm tra toàn bộ chữ cái A–Z, số 0–9, dấu câu, ngoặc `[]{}`, phím điều khiển (`Backspace`, `Enter`, `Tab`, `Esc`, `Space`), phím modifier trái/phải, và bố cục Dvorak/Colemak.
2. **`crates/seamora-platform/src/linux/ibus.rs`:**
   - Đọc địa chỉ IBus socket từ `$IBUS_ADDRESS` hoặc file `~/.config/ibus/bus/<machine-id>-<unix|wayland>-<display>` (theo đúng chuẩn `ibus-daemon`).
   - Kết nối tới IBus bus bằng `zbus`, yêu cầu tên `vn.key.seamora.app` (hoặc `org.freedesktop.IBus.SeamoraKey`) và gọi `RegisterComponent` nếu chạy standalone debug, hoặc đăng ký `org.freedesktop.IBus.Factory` tại `/org/freedesktop/IBus/Factory` khi được `ibus-daemon --ibus` spawn.
   - Triển khai đầy đủ interface `org.freedesktop.IBus.Engine` tại `/org/freedesktop/IBus/Engine/<id>`:
     - `ProcessKeyEvent(keyval, keycode, state) -> bool` (bọc `catch_unwind` — tuyệt đối không crash engine!)
     - `FocusIn` / `FocusInId` / `FocusOut` / `FocusOutId` / `Reset` / `Enable` / `Disable`
     - `SetContentType(purpose, hints)` → tự động bypass khi `purpose == Password (5) | Pin (6)`
     - `SetCapabilities(caps)` → ghi nhận `IBUS_CAP_PREEDIT_TEXT`, `IBUS_CAP_SURROUNDING_TEXT`
     - `PropertyActivate(prop_name, prop_state)` → bật/tắt `VN ↔ EN`, mở Bảng điều khiển (`seamora-key`), mở Công cụ chuyển mã (`seamora-key --converter`) trực tiếp từ thanh Top Bar GNOME!
     - Phát signals: `UpdatePreeditText`, `HidePreeditText`, `CommitText`, `DeleteSurroundingText`, `ForwardKeyEvent`, `RegisterProperties`, `UpdateProperty`.
3. **`crates/seamora-platform/src/linux/dbus_control.rs`:**
   - Khởi chạy song song trên User Session D-Bus service `vn.key.seamora.Engine` (`/vn/key/seamora/Engine`):
     - Methods: `GetState() -> (vietnamese, active_app_id, excluded, engine_kind)`, `SetVietnamese(bool)`, `ReloadConfig()`, `Ping() -> String`.
     - Signals: `ModeChanged(bool)`, `ActiveAppChanged(String, bool)`.
   - Kết nối live giữa `--ibus` engine và GUI `seamora-key` với độ trễ < 1ms, không cần polling ổ đĩa.
4. **Cài đặt component manifest (`assets/linux/ibus/seamora-key.xml`):**
   - Khai báo engine `seamora-key` thuộc ngôn ngữ `vi`, layout `us`, display name `Vietnamese (Seamora Key)`, icon `vn.key.seamora.app`, `<exec>/usr/bin/seamora-key --ibus</exec>`, `<setup>/usr/bin/seamora-key</setup>`.
5. **Tích hợp CLI flags trong `crates/seamora-key/src/main.rs`:**
   - `--ibus`: chạy thẳng IBus engine loop (không tạo GUI/tray, không tranh chấp `SingleInstanceGuard` của GUI).
   - `--converter`: nếu GUI đang chạy thì gửi tín hiệu mở cửa sổ Converter (hoặc mở trực tiếp).

**Verification Gate Phase 1:**
- Trên Ubuntu 24.04 (GNOME Wayland) và Linux Mint (Cinnamon X11):
  - `ibus list-engine | grep seamora-key` hiển thị `seamora-key - Vietnamese (Seamora Key)`.
  - Gõ bộ câu test chuẩn trong Firefox (URL bar + Google Docs), Chrome, VS Code, GNOME Terminal, LibreOffice Writer:
    - `Tooi yeeu tieengs Vieetj` → `Tôi yêu tiếng Việt`
    - `dduowngf dduocwj` → `đường được`, `DDawks Lawks` → `Đắk Lắk`
    - `verr` → `ver`, `passsword` → `password`, `Firefox`, `GitHub`
    - Không mất chữ, không lặp chữ, không nhấp nháy xanh.
  - Focus ô nhập mật khẩu (`sudo` trong Terminal / ô `<input type="password">` trên Firefox/Chrome / hộp thoại Polkit): tự động bypass 100%.

---

### Phase 2: GUI Control Panel, Tray (`ksni`), Clipboard, File Dialog & UX Parity

**Mục tiêu:** Trải nghiệm ứng dụng desktop Linux giống hệt macOS và Windows — nhẹ, 0 GTK3, chạy mượt trên cả Wayland và X11.

**Công việc cụ thể:**
1. **Tách abstraction cho Tray (`crates/seamora-key/src/tray.rs`):**
   - `#[cfg(any(target_os = "macos", target_os = "windows"))]`: giữ nguyên `tray-icon` + `muda` không đổi hành vi.
   - `#[cfg(target_os = "linux")]`: triển khai qua **`ksni`** (StatusNotifierItem thuần Rust qua D-Bus):
     - Icon RGBA động `VN_32.png` / `EN_32.png` (tự động hỗ trợ HiDPI trên Plasma/Waybar/AppIndicator).
     - `activate()` (left-click) → đảo `VN ↔ EN` ngay (trên SNI không có double-click tách biệt ở nhiều panel như Waybar/GNOME AppIndicator, nên single-click đảo chế độ và menu có mục `Bảng điều khiển…` ở trên cùng, hoặc hỗ trợ `secondary_activate` middle-click mở Control Panel).
     - Context menu song ngữ VI/EN y hệt Windows/macOS: `Chuyển sang tiếng Anh/Việt`, `Bảng điều khiển…`, `Công cụ chuyển mã…`, separator, `Thoát`.
     - Fallback êm ái nếu desktop không có StatusNotifierWatcher (ví dụ vanilla GNOME không cài extension AppIndicator): không báo lỗi đỏ, không crash — người dùng điều khiển qua IBus Top Bar Properties và phím tắt; mở lại `seamora-key` từ App Launcher sẽ gửi D-Bus signal đưa cửa sổ Control Panel đang chạy lên foreground!
2. **Nâng cấp Single-Instance trên Linux:**
   - Khi chạy `seamora-key` lần 2 trên Linux (vd bấm icon trong App Launcher hoặc bấm `Preferences` từ IBus Top Bar): thay vì chỉ hiện hộp thoại báo trùng lặp, gọi D-Bus `vn.key.seamora.Ui.ShowMain()` (hoặc `ShowConverter()` nếu có `--converter`) để **mở & focus ngay Bảng điều khiển của instance đang chạy** rồi thoát êm! (Nếu đang `--tray` thì vẫn giữ nguyên hành vi thoát êm).
3. **Banner hướng dẫn cài đặt IME trên Linux (`crates/seamora-key/src/ui/main_window.rs`):**
   - Tương tự banner đỏ Accessibility trên macOS: nếu `linux::status::check_ime_status()` thấy `vn.key.seamora.Engine` chưa kết nối D-Bus (người dùng chưa chọn Seamora Key trong GNOME Settings / KDE Settings / IBus):
     - Hiển thị banner hướng dẫn rõ ràng song ngữ VI/EN + nút **"Mở cài đặt bàn phím"** (gọi `gnome-control-center keyboard` / `systemsettings kcm_kded` / `ibus-setup` tùy `$XDG_CURRENT_DESKTOP`) + nút **"Kiểm tra lại"**.
     - Tự động ẩn banner ngay khi nhận kết nối từ engine (`vn.key.seamora.Engine`).
4. **Cấu hình `rfd` (`xdg-portal`) & `arboard` (`wayland-data-control`):**
   - Kiểm thử đầy đủ **Công cụ chuyển mã**: `Đọc Clipboard`, `Chép kết quả` (xác nhận modal), `Chuyển file →` (native Portal open/save dialog, chặn file > 20 MiB).
5. **Tích hợp `LinuxAppTracker` cho Smart Switch & Excluded Apps:**
   - Kết nối X11 EWMH / Hyprland IPC / Sway IPC + IBus context tracking → phát `ActiveAppChanged` qua D-Bus về GUI để `Ứng dụng gần nhất` và Smart Switch hoạt động liền mạch.
   - Bổ sung tùy chọn chọn chế độ gửi chữ trên Linux (`Preedit` mặc định vs `Backspace/Surrounding` cho app tương thích đặc thù) nếu cần ở tab Nâng cao (chỉ hiện trên Linux).

**Verification Gate Phase 2:**
- Kiểm tra `cargo tree -p seamora-key` trên Linux: **0 `wgpu`, 0 `naga`, 0 `gtk-sys`**.
- Kiểm tra mọi màn hình UI trên Ubuntu Wayland (HiDPI 200% & 100%) và KDE Plasma 6:
  - Cơ bản, Nâng cao, Chuyển mã, Gõ tắt, Ứng dụng loại trừ, Thông tin (`About`), Hộp thoại xác nhận xung đột phím tắt.
  - Chuyển ngôn ngữ VI ↔ EN trực tiếp cập nhật ngay cả tray `ksni` lẫn IBus Top Bar Properties.
  - Đóng cửa sổ Control Panel → 0 cửa sổ mở, CPU ~0%, RAM < 20 MB.

---

### Phase 3: Đóng gói, Cài đặt & CI Tự động cho Linux

**Mục tiêu:** Người dùng cài được trong 1 lệnh trên Ubuntu/Debian/Mint, Fedora/RHEL/openSUSE, Arch Linux; CI tự kiểm thử & xuất artifact cho cả 3 hệ điều hành.

**Công việc cụ thể:**
1. **Tạo tài nguyên Freedesktop trong `assets/linux/`:**
   - `vn.key.seamora.app.desktop` (icon, `Exec=/usr/bin/seamora-key`, `StartupWMClass=seamora-key`, `Keywords=vietnamese;telex;vni;ime;keyboard;`).
   - `vn.key.seamora.app.metainfo.xml` (GPL-3.0-or-later, mô tả song ngữ, screenshot URLs, release tags).
   - Bộ icon hicolor (`16`, `24`, `32`, `48`, `64`, `128`, `256`, `512` từ `assets/icons/AppIcon_*.png` + `scalable/apps/vn.key.seamora.app.svg`).
2. **Tạo script đóng gói `scripts/build-linux.sh`:**
   - Build `cargo build -p seamora-key --release` (hỗ trợ `--arch x86_64|aarch64`, `--deb`, `--rpm`, `--tarball`).
   - **Gói `.deb`** (dùng `cargo-deb` hoặc `dpkg-deb` thuần không cần tool lạ):
     - Cài `/usr/bin/seamora-key`, `/usr/share/ibus/component/seamora-key.xml`, `/usr/share/applications/vn.key.seamora.app.desktop`, `/usr/share/metainfo/vn.key.seamora.app.metainfo.xml`, `/usr/share/icons/hicolor/...`, `/usr/share/licenses/seamora-key/LICENSE`.
     - Script `postinst`: chạy `ibus write-cache --system` (nếu có `ibus`) và `update-desktop-database` / `gtk-update-icon-cache` (không báo lỗi nếu thiếu).
   - **Gói `.rpm`** (dùng `rpmbuild` hoặc `cargo-generate-rpm`) với bố cục file tương tự cho Fedora / RHEL / openSUSE.
   - **Gói `.tar.gz` + `install.sh` / `uninstall.sh`** cho các distro khác + mẫu **`PKGBUILD` (AUR)** cho Arch Linux.
   - Xuất checksum `.sha256` đồng nhất với macOS và Windows.
3. **Cập nhật `.github/workflows/ci.yml`:**
   - Thêm job `build-linux` trên `ubuntu-24.04`:
     - Cài gói build tối thiểu (`libxkbcommon-dev`, `libwayland-dev` nếu `winit` cần link động; **không cần `libgtk-3-dev` hay `libibus-1.0-dev`**!).
     - Chạy `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace --release`.
     - Kiểm tra `cargo tree -p seamora-key` không chứa `wgpu|naga|gtk-sys`.
     - Chạy `./scripts/build-linux.sh --deb --tarball` và upload artifact `.deb` + `.tar.gz` + `.sha256`.

**Verification Gate Phase 3:**
- Cài sạch gói `.deb` trên Ubuntu 24.04 mới tinh (chưa cài Rust/dev libs): cài xong xuất hiện ngay trong **Settings → Keyboard → Input Sources → Vietnamese (Seamora Key)** và trong Application Menu; gỡ cài đặt `apt remove seamora-key` sạch 100%.

---

### Phase 4: Hỗ trợ Fcitx5 Native (`fcitx5-seamora-key`) — Dành cho KDE Plasma 6, Arch, Hyprland & Sway

**Mục tiêu:** Đạt trải nghiệm hạng nhất trên KDE Plasma 6 Wayland (nơi KDE khuyến nghị Fcitx5 thay vì IBus) và các compositor wlroots (Hyprland/Sway/Niri), chia sẻ **100% lõi Rust `seamora-core` + `ImeSession`** và **100% Control Panel `seamora-key`**.

**Công việc cụ thể:**
1. **Tạo crate mỏng `crates/seamora-ffi` (`crate-type = ["staticlib"]`):**
   - Xuất C-ABI siêu gọn (~15 hàm `extern "C"` trong header tự sinh hoặc viết tay `seamora_ffi.h`):
     - `seamora_engine_new(config_dir_utf8) -> *mut SeamoraEngine`
     - `seamora_engine_free(ptr)`
     - `seamora_engine_reload_config(ptr)`
     - `seamora_engine_set_vietnamese(ptr, bool)` / `seamora_engine_is_vietnamese(ptr) -> bool`
     - `seamora_engine_set_app(ptr, app_id_utf8) -> bool` (áp Smart Switch & Excluded Apps ngay từ `ic->program()` của Fcitx5!)
     - `seamora_engine_set_password_mode(ptr, bool)`
     - `seamora_engine_process_key(ptr, keyval, keycode, state, is_release, out_action)`
     - `seamora_engine_flush_preedit(ptr, out_buf)` / `seamora_engine_reset(ptr)`
   - Bọc `catch_unwind` ở mọi biên giới FFI (tuân thủ `panic = "unwind"`).
2. **Tạo addon C++17 tối giản `extras/fcitx5-seamora-key/` (~350 LOC):**
   - Kế thừa `fcitx::InputMethodEngineV2`, liên kết tĩnh `libseamora_ffi.a`.
   - Đọc `ic->program()` → gọi `seamora_engine_set_app()` → **Smart Switch & Excluded Apps hoạt động 100% chính xác trên KDE Plasma 6 Wayland, Hyprland và Sway!**
   - Đọc `ic->capabilityFlags().test(fcitx::CapabilityFlag::Password)` → tự động bypass ô mật khẩu.
   - Phối hợp với Control Panel `seamora-key` qua cùng D-Bus interface `vn.key.seamora.Engine` (đồng bộ icon khay hệ thống, nút `Lưu lại` áp dụng live).
3. **Đóng gói tách gói phụ `fcitx5-seamora-key`** (`.deb`, `.rpm`, AUR `fcitx5-seamora-key`) phụ thuộc `seamora-key` + `fcitx5` để người dùng GNOME không bị kéo thư viện Fcitx5 và ngược lại.

**Verification Gate Phase 4:**
- Trên Fedora KDE Plasma 6 (Wayland) và Arch + Hyprland (Wayland):
  - Chọn `Seamora Key` trong Fcitx5 Configuration → gõ mượt trong Konsole, Dolphin, Kate, Firefox, Chromium, VS Code, Electron (Slack/Discord/Telegram), Steam/Wine.
  - Chuyển giữa Konsole (EN) và Firefox (VN) với Smart Switch bật → chế độ tự đổi tức thì theo `ic->program()`, không cần gõ phím trước.

---

## 6. Ma trận Kiểm thử Thủ công Linux (Bổ sung vào `docs/MANUAL-TEST-CROSSPLATFORM.md`)

| Môi trường thử nghiệm | Display Server | IME Backend | Hạng mục trọng tâm |
|---|---|---|---|
| **Ubuntu 24.04 / 26.04 LTS (GNOME)** | Wayland + X11 | IBus (`--ibus`) | Cài `.deb`, IBus Top Bar indicator (không cần extension), Preedit trong Firefox/Chrome/VS Code/GNOME Terminal/LibreOffice, ô password, Portal FileChooser, Wayland clipboard |
| **Fedora Workstation (GNOME)** | Wayland | IBus (`--ibus`) | Cài `.rpm`, SELinux compatibility (không bị AVCs khi chạy `--ibus` & D-Bus), HiDPI 150%/200% |
| **Linux Mint (Cinnamon) / XFCE** | X11 | IBus (`--ibus`) | Tray `ksni` / X11 EWMH Smart Switch, `Alt+Z` / `Ctrl+Shift` / `L-Shift+R-Shift`, XDG Autostart |
| **Fedora KDE / Kubuntu (Plasma 6)** | Wayland | Fcitx5 + IBus | Native Plasma StatusNotifierItem (`ksni`), `ic->program()` Smart Switch & Excluded Apps, Qt6/Konsole/Kate/Chromium |
| **Arch Linux (Hyprland / Sway)** | Wayland | Fcitx5 + IBus | Waybar tray (`ksni`), IPC active window (`hyprctl`/sway socket), Kitty/Ghostty/Alacritty/Neovim (`EscRestore`), không cần GTK3 |

---

## 7. Rủi ro Kỹ thuật & Cách Giảm thiểu

| Rủi ro | Mức độ | Giải pháp thiết kế |
|---|---|---|
| **IBus D-Bus binary protocol / variant signature khắt khe** (`IBusText`, `IBusPropList`, `IBusAttributeList` dùng cấu trúc `zvariant` lồng `sa{sv}` đặc thù của IBus) | Cao | Tách riêng module codec `ibus_types.rs` kèm unit test serialize/deserialize đối chiếu chính xác với `ibus-daemon` thật trên Ubuntu 24.04 ngay từ Phase 1. |
| **Ứng dụng Electron/Chromium chạy XWayland vs Native Wayland xử lý Preedit khác nhau** (VD cờ `--enable-wayland-ime` trên Electron cũ) | Trung bình | Mặc định dùng `Preedit`, đồng thời có sẵn `LinuxDeliveryMode::CommitBackspace` (sử dụng `DeleteSurroundingText` hoặc `ForwardKeyEvent(BackSpace)`) có thể bật theo từng app hoặc làm tùy chọn dự phòng. |
| **Vanilla GNOME mặc định ẩn System Tray (SNI)** | Trung bình | Không phụ thuộc duy nhất vào tray `ksni`: luôn đăng ký **IBus Panel Properties** hiện ngay trên Top Bar của GNOME (bật/tắt VN/EN + mở Control Panel + mở Converter), và bấm icon App Launcher sẽ focus ngay Control Panel của instance đang chạy. |
| **Xung đột `Ctrl+Shift+U` của GTK/IBus** | Thấp | Đưa `Ctrl+Shift+U` vào bảng cảnh báo `LinuxHotkeys` ngay từ Phase 0 để người dùng không chọn nhầm. |
| **Flatpak / Snap sandbox chặn truy cập `~/.config/seamora-key` hoặc IBus component XML** | Trung bình | Ưu tiên phát hành native `.deb` / `.rpm` / AUR làm kênh chính (tất cả IME Linux như `ibus-bamboo`, `fcitx5-unikey` đều phân phối qua native package vì `ibus-daemon` cần đọc `/usr/share/ibus/component/`). |

---

## 8. Thứ tự Ưu tiên Thực thi Đề xuất

1. **Bước 1 (Phase 0 — ~2–3 ngày):** `TargetOs::Linux`, `LinuxHotkeys`, `i18n`, `unix/instance.rs`, `linux/startup.rs`, và state machine **`ImeSession`** kèm bộ test đầy đủ.
2. **Bước 2 (Phase 1 — ~4–5 ngày):** `seamora-key --ibus` (`zbus` D-Bus IBus Engine + `keymap.rs` + `dbus_control.rs`), chạy gõ tiếng Việt thực tế trên Ubuntu GNOME Wayland & X11.
3. **Bước 3 (Phase 2 — ~3–4 ngày):** Tray `ksni`, `rfd` (`xdg-portal`), `arboard` (`wayland-data-control`), banner hướng dẫn IME trong Control Panel, `LinuxAppTracker` (X11/Hyprland/Sway), kiểm thử toàn bộ 6 màn hình UI.
4. **Bước 4 (Phase 3 — ~2 ngày):** `assets/linux/*`, `scripts/build-linux.sh` (`.deb`, `.rpm`, `.tar.gz`), thêm job `build-linux` vào `.github/workflows/ci.yml`.
5. **Bước 5 (Phase 4 — ~3–4 ngày):** `crates/seamora-ffi` + `extras/fcitx5-seamora-key` cho cộng đồng KDE Plasma 6 / Arch / Hyprland / Sway.

# CakCak — Cross-Platform Manual Test Checklist

Use this checklist to verify `CakCak` (`vn.key.seamora.app`) on real **macOS** and **Windows** desktops.
Automated tests (`cargo test --workspace --release`) already cover all 25 typing rules, ~886k corpus assertions, 7-charset live & batch encoding conversion, RTF/HTML rich-text preservation, Vietnamese accounting amount-to-words, hotkey parsing/conflict tables, settings/dictionary persistence, and `HookProcessor` state machine logic.

---

## 0. Before Starting

1. Close other Vietnamese typing tools (UniKey, EVKey, OpenKey, GoTiengViet, legacy `VKey.exe`, macOS built-in Vietnamese Telex) — except during Section 2.3 (Competing IME conflict detection test).
2. Run `cargo test --workspace --release` and confirm **0 failures** across all crates (`seamora-core`, `seamora-platform`, `seamora-app`, `seamora-voice`, `seamora-voice-api`).
3. Optionally back up and clear the config folder for a clean first-run test:
   - **macOS:** `~/Library/Application Support/seamora-key/`
   - **Windows:** `%LOCALAPPDATA%\seamora-key\`

---

## 1. Startup, Single-Instance, Portable Mode & Resource Budget

1. **Normal tray launch (`CakCak --tray`):**
   - **macOS:** Starts directly on the Menu Bar (0 windows open, **no Dock icon**, absent from `Cmd+Tab`).
   - **Windows:** Starts directly in the System Tray (0 windows open, no taskbar button).
2. **Single-instance guard:** Launch a second instance of `CakCak` → bilingual duplicate-instance notice appears and the second process exits cleanly.
3. **First-run defaults:** Confirm `settings.ini` and `shortcuts.ini` are created with defaults (`Telex`, `AllowConsonantZfwj=False`, `UnicodeNfc`, `Vietnamese`, `AutoEnglish=True`, `FlexibleTone=True`, `RepeatKeyUndo=True`, `EscRestore=True`, `StartToTray=True`, `Startup=True`).
4. **True Portable Mode (P2.1):**
   - Create an empty `seamora-key.portable` file next to the binary (or run `CakCak --portable`).
   - Verify the green `Portable` pill badge appears in Control Panel and About.
   - Save settings & shortcuts → verify all files (`settings.ini`, `shortcuts.ini`, `excluded_apps.ini`, `app_profiles.ini`, `user_english.txt`, `hook.log`) are stored strictly inside `<exe_dir>/config/` with zero writes to `%LOCALAPPDATA%` / `~/Library/Application Support`.
5. **Idle resource budget:** When hidden to tray/menu bar, confirm 0 open windows, RSS ≤ 20 MB, and idle CPU ~0%.

---

## 2. macOS Permissions, Sleep/Wake, Secure Input & IME Conflict Diagnostics (P1.3)

1. **Accessibility permission flow:**
   - Launch `CakCak.app` **before** granting Accessibility permission → Control Panel opens automatically with red Accessibility banner (`Open System Settings` / `Recheck`), no crash.
   - Grant Accessibility in **Privacy & Security → Accessibility** → within 1–2 seconds the banner clears and Vietnamese typing works **without restarting**.
2. **Sleep/Wake & Screen Lock recovery:**
   - Lock the Mac (`Ctrl+Cmd+Q`) or close/reopen the MacBook lid (sleep/wake).
   - Verify `NSWorkspaceDidWakeNotification` / `NSWorkspaceSessionDidBecomeActiveNotification` restores typing immediately, with no stuck modifiers and `CGEventTap` active.
3. **Secure Input blocker diagnostics:**
   - Focus a Safari password field, 1Password unlock prompt, or Terminal `sudo` prompt → verify Vietnamese typing safely pauses (`IsSecureEventInputEnabled`) and tray tooltip/banner names the exact locking app & PID.
   - Simulate a background stuck lock (e.g., leave a password/login prompt open in another app while switching to Notes) → verify banner & menu bar explicitly flag background stuck Secure Input and clicking **Fix stuck Secure Input…** opens the bilingual troubleshooting guide.
4. **Competing IME conflict banner:**
   - Start OpenKey/EVKey/UniKey (or switch to macOS built-in Vietnamese Telex / Windows Vietnamese Keyboard) and open Control Panel.
   - Verify the yellow conflict alert banner names the competing IME and can be dismissed cleanly.
5. **macOS LaunchAgent:** Toggle **Start at login (Current User)** → `~/Library/LaunchAgents/vn.key.seamora.app.plist` is created/removed immediately without marking `Save` dirty.

---

## 3. Tray / Menu Bar, Caps Lock, Hotkeys & Mode HUD (P1.2, P2.2)

1. **Tray / Menu Bar interactions:**
   - Single left-click toggles `VN` ↔ `EN` (updating icon, tooltip, and menu item).
   - Double left-click opens Control Panel without leaving the mode toggled.
   - Right-click opens context menu (`Switch to English/Vietnamese`, `Control panel…`, `Text tools…`, `Quick convert clipboard`, `[macOS] Secure Input troubleshooting…`, `Exit`).
2. **Monochrome tray / menu bar icon (P2.2):**
   - Enable **Monochrome menu bar icon (Template)** in Advanced → verify crisp white/black template `V`/`E` icon adapts automatically to macOS light/dark wallpapers and Windows dark taskbar.
3. **Transient V/E Mode HUD (P2.2):**
   - Enable **Show transient HUD on VN/EN switch** in Advanced.
   - Switch mode while typing in an editor or full-screen macOS app → verify compact `VN · Tiếng Việt` / `EN · English` pill appears for ~750ms, **never steals keyboard focus**, is **click-through**, and closes cleanly back to 0 open windows.
4. **Caps Lock VN/EN toggle (P1.2):**
   - Enable `Caps Lock` under Switch Input Mode.
   - **macOS:** Tap `Caps Lock` → toggles `VN` ↔ `EN` and resets Caps Lock LED off; press `Shift + Caps Lock` → toggles real OS Caps Lock.
   - **Windows:** Quick tap (< 280ms) → toggles `VN` ↔ `EN` without flashing Caps Lock LED; long hold (≥ 280ms) or `Shift + Caps Lock` → toggles real OS Caps Lock.
5. **Built-in chords & Custom toggle hotkey:**
   - `L-Shift + R-Shift` and `Ctrl + Shift` toggle on release; `Ctrl + Shift + T` does **not** toggle.
   - Custom hotkey (`Alt+Z` Windows / `Option+Z` macOS) toggles once without key-repeat; OS conflict guard blocks/warns appropriately.

---

## 4. Target Applications Matrix, Delivery Profiles & Windows Admin (P0.1, P0.2, P0.3, P2.3)

Type the core suite in each app:
- `Tooi yeeu tieengs Vieetj` → `Tôi yêu tiếng Việt`
- `dduowngf dduocwj` → `đường được`, `DDawks Lawks` → `Đắk Lắk`
- `verr` → `ver`, `passsword` → `password`, `Firefox`, `GitHub`
- Live non-Unicode typing test (P0.1): switch Encoding to `TCVN3 (ABC)` and `VNI Windows`, type `tieengs vieetj`, test `Backspace` and `Esc` restore → verify exact encoded output and zero leftover characters.

### 4.1 macOS Matrix

| App Category | Targets | Default Profile | Result |
| --- | --- | --- | --- |
| Apple Native | Notes, TextEdit | `Direct` | |
| Inline Autocomplete | Safari address bar, Spotlight (`Cmd+Space`), Raycast | `GuardChar` | |
| Browsers | Chrome, Firefox, Edge, Arc, Brave (address bar + Google Docs) | `GuardChar` | |
| Terminals | Terminal.app, iTerm2, Ghostty, Warp, Alacritty, Kitty | `Direct` | |
| Chat / Editors / Office | Zalo, Notion, Figma, Obsidian, VS Code, Cursor, JetBrains, Word/Excel for Mac | `GuardChar` | |
| Security & IME Guards | Safari password field, 1Password, `sudo`, Japanese/macOS Telex | Bypass (`PassThrough`) | |

### 4.2 Windows Matrix

| App Category | Targets | Default Profile | Result |
| --- | --- | --- | --- |
| Classic Edit | Notepad, Run dialog, classic password box (`ES_PASSWORD` bypassed) | `Direct` | |
| Accounting / Tax | **HTKK**, **iTaxViewer**, **MISA**, **Fast** (with **Run as Admin** + `Clipboard`) | `Clipboard` | |
| Office | Word, Excel (cell + formula bar + AutoComplete), PowerPoint | `GuardChar` | |
| Browsers & Chat | Chrome, Edge, Firefox, Zalo PC, Slack, Discord | `GuardChar` | |
| Dev / CAD / Remote | Windows Terminal, PowerShell, VS Code, **AutoCAD**, Revit, Remote Desktop (`mstsc`) | `Direct` | |
| UIPI & Elevation (P0.3) | Focus Admin PowerShell/HTKK while un-elevated → verify UIPI Admin banner appears; click **Restart as Admin** → UAC prompt → relaunches elevated and types smoothly. Enable **Run as Admin** + **Startup** → reboot Windows → confirms UAC-free elevated autostart via Task Scheduler (`SeamoraKeyAutostart`). | Elevated | |

### 4.3 Visual Running-App Picker & 1-Click Presets (P2.3)

1. Open **Apps & Dict** → confirm **Excluded** and **Profiles** tabs list currently running desktop apps via the dropdown and **Refresh** updates live.
2. Click `+ Game & Launcher` in **Excluded** and `+ Dev / Terminal`, `+ Kế toán / HTKK`, `+ CAD / Thiết kế` in **Profiles** → confirm rules append without duplicates and persist across restart.

---

## 5. Advanced Macros, Personal Ignore Dictionary & Dark Mode (P1.4, P1.5, P2.2)

1. **EN Macro, Multi-line & Dynamic Date/Time (P1.4):**
   - Enable **Enable in English mode (EN Macro)** and add `sig=Trân trọng,\nNgày {date_vi} ({HH}:{mm})`.
   - Switch to `EN` mode and type `sig ` → expands multi-line with current local date/time.
   - Toggle **Use Shift+Enter for `\n` (Chat)** and test in Zalo/Slack → lines break cleanly without submitting the message.
   - Test a long multi-line snippet (> 32 chars) with Shift+Enter off → expands instantaneously via safe Clipboard staging.
2. **Import / Export UniKey / EVKey / OpenKey:**
   - Click **Import…**, select a UniKey `ukmacro.txt` (`key:value`) → when list is non-empty, verify the 3-way dialog offers **Merge**, **Replace all**, and **Cancel**.
   - Click **Export…** as `.txt` (UniKey format) and `.ini` (Seamora format) → verify valid UTF-8 output.
   - Click **+ Symbols** → verify all 16 office/technical symbol macros (`kdong`, `kdeg`, `kpm`, `km2`, `km3`, …) append cleanly.
3. **Personal Ignore Dictionary & Esc Capture (P1.5):**
   - In Vietnamese mode, type `laf` (`là`) and press `Esc` → restores `laf`.
   - Open **Apps & Dict → Ignore dict** → verify `+ laf` chip appears under *Recent Esc*; click it, save, then type `laf ` → stays `laf` without accents.
4. **Dark Mode / System Theme (P2.2):**
   - Switch header theme picker between **Light**, **Dark**, and **System** across Main, Tools, Shortcuts, Apps & Dict, About, and Dialog windows → verify crisp 1px borders, readable contrast, and persistence after restart.

---

## 6. Text Tools: Rich-Text Converter, Amount-to-Words & Quick Symbols (P0.4, P1.1, P2.5)

1. **Plain-text & Batch Conversion (P0.4):**
   - Test `Auto-detect` across all 7 charsets (`Unicode NFC/NFD`, `TCVN3`, `VNI Windows`, `VIQR`, `CP1258`, `VISCII`).
   - Test **Remove accents**, **UPPERCASE / lowercase / Sentence case / Title Case**, **1 File →**, and **Batch →** (multiple `.txt`/`.csv` files).
   - Enable global hotkeys (`Ctrl+Shift+F6` / `F9` on Windows, `Option+Shift+F6` / `F9` on macOS) and test one-shot clipboard conversion without leaving Word/Excel.
2. **Word/Excel RTF & HTML Formatting Preservation (P1.1):**
   - Copy a formatted table/bold text using legacy `.VnTime` (TCVN3) or `VNI-Times` from Word or Excel.
   - Press Quick Convert (`F9`) or use **Read clipboard → Convert → Copy result** with **Keep RTF/HTML** and **Remap legacy fonts** checked.
   - Paste back into Word/Excel → confirm table borders, bold/italic styling, and font sizes remain intact, Vietnamese displays cleanly in Unicode, and font name remapped to `Times New Roman`/`Arial`.
   - Uncheck **Remap legacy fonts** and confirm original font name is preserved.
3. **Accounting Amount-to-Words & Quick Symbols (P2.5):**
   - Switch to **Money & Symbols** tab.
   - Copy `1.250.000` in Excel, click **From clipboard** → confirms `Một triệu hai trăm năm mươi nghìn đồng chẵn`; toggle `đồng`, `chẵn`, and `lẻ`/`linh`; click **Copy words** and paste.
   - Click symbols in the 16-symbol grid (`₫`, `°`, `±`, `²`, `³`, `×`, `÷`, `—`, `≤`, `≥`, `≠`, `→`, …) → confirms immediate clipboard copy.
4. **About & Manual Update Check (P2.4):**
   - Open the **About** tab (last tab, after Advanced), verify version, edition badge, and click **Check for updates…** → opens browser to `https://seamora.app/releases?v=...` only on explicit click (0 background network traffic).


## Keyboard upgrade

- Install over a previous keyboard build with autostart on, then repeat with it off. Verify the path, shortcuts, personal dictionary, exclusions, app rules and single-instance behavior.
- Verify that a separate login item remains unchanged. Check both portable markers independently. Portable startup must not modify OS login entries.
- Verify CakCak has no microphone prompt, voice menu or voice configuration writes. Test the signed macOS upgrade with Accessibility already granted and with access revoked.

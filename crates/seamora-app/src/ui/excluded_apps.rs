use std::fmt;

use iced::widget::{button, column, container, pick_list, row, rule, space, text, text_editor};
use iced::{Alignment, Element, Length};
use seamora_core::app_rules::{AppDeliveryOverride, AppProfile};
use seamora_core::converter::Charset;
use seamora_core::hotkey::TargetOs;
use seamora_core::i18n::t;
use seamora_platform::apps::RunningAppInfo;

use crate::app::Message;
use crate::ui::theme::{self, FONT_BOLD, FONT_REGULAR};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AppRulesTab {
    #[default]
    Excluded,
    Profiles,
    UserDictionary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppRulePreset {
    DevTerminals,
    AccountingHtkk,
    CadDesign,
    FoxProTcvn3,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningAppChoice {
    pub app_id: String,
    pub display_name: String,
}

impl From<RunningAppInfo> for RunningAppChoice {
    fn from(info: RunningAppInfo) -> Self {
        Self {
            app_id: info.app_id,
            display_name: info.display_name,
        }
    }
}

impl fmt::Display for RunningAppChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.display_name.eq_ignore_ascii_case(&self.app_id) {
            f.write_str(&self.app_id)
        } else {
            write!(f, "{} ({})", self.display_name, self.app_id)
        }
    }
}

pub struct ExcludedAppsEditorState {
    pub tab: AppRulesTab,
    pub content: text_editor::Content,
    pub saved_text: String,
    pub dirty: bool,
    pub profiles_content: text_editor::Content,
    pub profiles_saved_text: String,
    pub profiles_dirty: bool,
    pub user_dict_content: text_editor::Content,
    pub user_dict_saved_text: String,
    pub user_dict_dirty: bool,
    pub running_apps: Vec<RunningAppChoice>,
    pub selected_running: Option<RunningAppChoice>,
    pub selected_encoding: Charset,
}

impl ExcludedAppsEditorState {
    pub fn new(
        initial_excluded: String,
        initial_profiles: String,
        initial_user_dict: String,
    ) -> Self {
        let content = text_editor::Content::with_text(&initial_excluded);
        let profiles_content = text_editor::Content::with_text(&initial_profiles);
        let user_dict_content = text_editor::Content::with_text(&initial_user_dict);
        Self {
            tab: AppRulesTab::Excluded,
            content,
            saved_text: initial_excluded,
            dirty: false,
            profiles_content,
            profiles_saved_text: initial_profiles,
            profiles_dirty: false,
            user_dict_content,
            user_dict_saved_text: initial_user_dict,
            user_dict_dirty: false,
            running_apps: Vec::new(),
            selected_running: None,
            selected_encoding: Charset::Tcvn3,
        }
    }

    pub fn set_running_apps(&mut self, apps: Vec<RunningAppInfo>) {
        let prev_id = self.selected_running.as_ref().map(|a| a.app_id.clone());
        self.running_apps = apps.into_iter().map(RunningAppChoice::from).collect();
        self.selected_running = prev_id
            .and_then(|id| {
                self.running_apps
                    .iter()
                    .find(|a| a.app_id.eq_ignore_ascii_case(&id))
                    .cloned()
            })
            .or_else(|| self.running_apps.first().cloned());
    }

    pub fn perform(&mut self, action: text_editor::Action) {
        self.content.perform(action);
        self.recompute_dirty();
    }

    pub fn perform_profiles(&mut self, action: text_editor::Action) {
        self.profiles_content.perform(action);
        self.recompute_profiles_dirty();
    }

    pub fn perform_user_dict(&mut self, action: text_editor::Action) {
        self.user_dict_content.perform(action);
        self.recompute_user_dict_dirty();
    }

    pub fn append_app_id(&mut self, app_id: &str) {
        let trimmed = app_id.trim();
        if trimmed.is_empty() {
            return;
        }
        let current = self.content.text();
        let already = current
            .lines()
            .any(|l| l.trim().eq_ignore_ascii_case(trimmed));
        if already {
            return;
        }
        let next = if current.trim().is_empty() {
            trimmed.to_string()
        } else {
            format!("{}\n{trimmed}", current.trim_end_matches('\n'))
        };
        self.content = text_editor::Content::with_text(&next);
        self.recompute_dirty();
    }

    fn upsert_profile_entry(&mut self, app_id: &str, update: impl FnOnce(&mut AppProfile)) {
        let trimmed = app_id.trim();
        if trimmed.is_empty() {
            return;
        }
        let current = self.profiles_content.text();
        let mut lines: Vec<String> = Vec::new();
        let mut replaced = false;
        let mut update_opt = Some(update);
        for line in current.lines() {
            let t = line.trim();
            if !t.is_empty()
                && !t.starts_with('#')
                && !t.starts_with(';')
                && let Some(eq) = t.find('=')
                && t[..eq].trim().eq_ignore_ascii_case(trimmed)
            {
                if !replaced {
                    let mut profile = AppProfile::from_ini(&t[eq + 1..]).unwrap_or_default();
                    if let Some(f) = update_opt.take() {
                        f(&mut profile);
                    }
                    if !profile.is_empty() {
                        lines.push(format!("{trimmed}={}", profile.as_ini()));
                    }
                    replaced = true;
                }
                continue;
            }
            lines.push(line.to_string());
        }
        if !replaced {
            let mut profile = AppProfile::default();
            if let Some(f) = update_opt.take() {
                f(&mut profile);
            }
            if !profile.is_empty() {
                while lines.last().is_some_and(|l| l.trim().is_empty()) {
                    lines.pop();
                }
                lines.push(format!("{trimmed}={}", profile.as_ini()));
            }
        }
        let next = lines.join("\n");
        self.profiles_content = text_editor::Content::with_text(&next);
        self.recompute_profiles_dirty();
    }

    pub fn set_profile_app_id(&mut self, app_id: &str, mode: AppDeliveryOverride) {
        self.upsert_profile_entry(app_id, |profile| {
            profile.delivery = Some(mode);
        });
    }

    pub fn set_profile_app_encoding(&mut self, app_id: &str, encoding: Charset) {
        self.upsert_profile_entry(app_id, |profile| {
            profile.encoding = Some(encoding);
        });
    }

    pub fn apply_games_preset(&mut self, os: TargetOs) {
        let entries: &[&str] = match os {
            TargetOs::MacOs => &[
                "com.valvesoftware.steam",
                "com.epicgames.EpicGamesLauncher",
                "net.battle.app",
                "com.riotgames.*",
                "com.mojang.minecraftlauncher",
                "com.roblox.RobloxPlayer",
            ],
            TargetOs::Windows => &[
                "steam*.exe",
                "EpicGamesLauncher.exe",
                "RiotClient*.exe",
                "VALORANT*.exe",
                "League of Legends.exe",
                "cs2.exe",
                "dota2.exe",
                "GenshinImpact.exe",
                "RobloxPlayerBeta.exe",
            ],
        };
        for app_id in entries {
            self.append_app_id(app_id);
        }
    }

    pub fn apply_preset(&mut self, preset: AppRulePreset, os: TargetOs) {
        if preset == AppRulePreset::FoxProTcvn3 {
            self.set_profile_app_encoding("vfp*.exe", Charset::Tcvn3);
            return;
        }
        let entries: &[(&str, AppDeliveryOverride)] = match (preset, os) {
            (AppRulePreset::DevTerminals, TargetOs::MacOs) => &[
                ("com.apple.Terminal", AppDeliveryOverride::Direct),
                ("com.googlecode.iterm2", AppDeliveryOverride::Direct),
                ("com.mitchellh.ghostty", AppDeliveryOverride::Direct),
                ("dev.warp.Warp-Stable", AppDeliveryOverride::Direct),
                ("com.microsoft.VSCode", AppDeliveryOverride::Direct),
                ("com.jetbrains.*", AppDeliveryOverride::GuardChar),
            ],
            (AppRulePreset::DevTerminals, TargetOs::Windows) => &[
                ("WindowsTerminal.exe", AppDeliveryOverride::Direct),
                ("powershell.exe", AppDeliveryOverride::Direct),
                ("pwsh.exe", AppDeliveryOverride::Direct),
                ("cmd.exe", AppDeliveryOverride::Direct),
                ("Code.exe", AppDeliveryOverride::Direct),
                ("alacritty.exe", AppDeliveryOverride::Direct),
            ],
            (AppRulePreset::AccountingHtkk, TargetOs::MacOs) => &[
                ("com.microsoft.Excel", AppDeliveryOverride::GuardChar),
                ("com.microsoft.Word", AppDeliveryOverride::GuardChar),
                ("com.oracle.java*", AppDeliveryOverride::Clipboard),
                ("org.libreoffice.script", AppDeliveryOverride::GuardChar),
            ],
            (AppRulePreset::AccountingHtkk, TargetOs::Windows) => &[
                ("HTKK.exe", AppDeliveryOverride::Clipboard),
                ("iTaxViewer.exe", AppDeliveryOverride::Clipboard),
                ("MISA*.exe", AppDeliveryOverride::Clipboard),
                ("FAST*.exe", AppDeliveryOverride::Clipboard),
                ("Bravo*.exe", AppDeliveryOverride::Clipboard),
                ("EXCEL.EXE", AppDeliveryOverride::GuardChar),
            ],
            (AppRulePreset::CadDesign, TargetOs::MacOs) => &[
                ("com.autodesk.*", AppDeliveryOverride::Direct),
                ("org.blenderfoundation.blender", AppDeliveryOverride::Direct),
                ("com.figma.Desktop", AppDeliveryOverride::GuardChar),
                ("com.adobe.*", AppDeliveryOverride::GuardChar),
            ],
            (AppRulePreset::CadDesign, TargetOs::Windows) => &[
                ("acad.exe", AppDeliveryOverride::Direct),
                ("Revit.exe", AppDeliveryOverride::Direct),
                ("SketchUp.exe", AppDeliveryOverride::Direct),
                ("SLDWORKS.exe", AppDeliveryOverride::Direct),
                ("blender.exe", AppDeliveryOverride::Direct),
                ("Figma.exe", AppDeliveryOverride::GuardChar),
            ],
            (AppRulePreset::FoxProTcvn3, _) => &[],
        };
        for &(app_id, mode) in entries {
            self.set_profile_app_id(app_id, mode);
        }
    }

    pub fn append_user_word(&mut self, word: &str) {
        let trimmed = word.trim();
        if trimmed.is_empty() {
            return;
        }
        let lowered = trimmed.to_ascii_lowercase();
        let current = self.user_dict_content.text();
        let already = current
            .lines()
            .any(|l| l.trim().eq_ignore_ascii_case(&lowered));
        if already {
            return;
        }
        let next = if current.trim().is_empty() {
            lowered
        } else {
            format!("{}\n{lowered}", current.trim_end_matches('\n'))
        };
        self.user_dict_content = text_editor::Content::with_text(&next);
        self.recompute_user_dict_dirty();
    }

    pub fn mark_saved(&mut self) {
        self.saved_text = self.content.text();
        self.dirty = false;
    }

    pub fn mark_profiles_saved(&mut self) {
        self.profiles_saved_text = self.profiles_content.text();
        self.profiles_dirty = false;
    }

    pub fn mark_user_dict_saved(&mut self) {
        self.user_dict_saved_text = self.user_dict_content.text();
        self.user_dict_dirty = false;
    }

    pub fn reload(&mut self, excluded_text: String, profiles_text: String, user_dict_text: String) {
        self.reload_excluded(excluded_text);
        self.reload_profiles(profiles_text);
        self.reload_user_dict(user_dict_text);
    }

    pub fn reload_excluded(&mut self, text: String) {
        self.content = text_editor::Content::with_text(&text);
        self.saved_text = text;
        self.dirty = false;
    }

    pub fn reload_profiles(&mut self, text: String) {
        self.profiles_content = text_editor::Content::with_text(&text);
        self.profiles_saved_text = text;
        self.profiles_dirty = false;
    }

    pub fn reload_user_dict(&mut self, text: String) {
        self.user_dict_content = text_editor::Content::with_text(&text);
        self.user_dict_saved_text = text;
        self.user_dict_dirty = false;
    }

    fn recompute_dirty(&mut self) {
        let current = self.content.text();
        self.dirty = current.trim_end_matches('\n') != self.saved_text.trim_end_matches('\n');
    }

    fn recompute_profiles_dirty(&mut self) {
        let current = self.profiles_content.text();
        self.profiles_dirty =
            current.trim_end_matches('\n') != self.profiles_saved_text.trim_end_matches('\n');
    }

    fn recompute_user_dict_dirty(&mut self) {
        let current = self.user_dict_content.text();
        self.user_dict_dirty =
            current.trim_end_matches('\n') != self.user_dict_saved_text.trim_end_matches('\n');
    }

    fn item_count(&self) -> usize {
        self.content
            .text()
            .lines()
            .filter(|line| {
                let s = line.trim();
                !s.is_empty() && !s.starts_with('#') && !s.starts_with(';')
            })
            .count()
    }

    fn profile_count(&self) -> usize {
        self.profiles_content
            .text()
            .lines()
            .filter(|line| {
                let s = line.trim();
                !s.is_empty() && !s.starts_with('#') && !s.starts_with(';') && s.contains('=')
            })
            .count()
    }

    fn user_dict_count(&self) -> usize {
        self.user_dict_content
            .text()
            .lines()
            .filter(|line| {
                let s = line.trim();
                !s.is_empty() && !s.starts_with('#') && !s.starts_with(';')
            })
            .count()
    }
}

pub fn view<'a>(
    state: &'a ExcludedAppsEditorState,
    last_app_id: Option<&'a str>,
    recent_esc_words: &'a [String],
    english: bool,
) -> Element<'a, Message> {
    let pal = theme::p();
    let excl_count = state.item_count();
    let prof_count = state.profile_count();
    let dict_count = state.user_dict_count();
    let is_excl = state.tab == AppRulesTab::Excluded;
    let is_prof = state.tab == AppRulesTab::Profiles;
    let is_dict = state.tab == AppRulesTab::UserDictionary;

    let tab_excl = button(
        text(format!(
            "{} ({excl_count})",
            t(english, "Loại trừ", "Excluded")
        ))
        .size(11.5)
        .font(if is_excl { FONT_BOLD } else { FONT_REGULAR }),
    )
    .padding([4, 10])
    .style(theme::btn_segment(is_excl))
    .on_press(Message::SetAppRulesTab(AppRulesTab::Excluded));

    let tab_prof = button(
        text(format!(
            "{} ({prof_count})",
            t(english, "Hồ sơ gõ", "Profiles")
        ))
        .size(11.5)
        .font(if is_prof { FONT_BOLD } else { FONT_REGULAR }),
    )
    .padding([4, 10])
    .style(theme::btn_segment(is_prof))
    .on_press(Message::SetAppRulesTab(AppRulesTab::Profiles));

    let tab_dict = button(
        text(format!(
            "{} ({dict_count})",
            t(english, "Từ điển riêng", "Ignore dict")
        ))
        .size(11.5)
        .font(if is_dict { FONT_BOLD } else { FONT_REGULAR }),
    )
    .padding([4, 10])
    .style(theme::btn_segment(is_dict))
    .on_press(Message::SetAppRulesTab(AppRulesTab::UserDictionary));

    let tabs = container(row![tab_excl, tab_prof, tab_dict].spacing(2))
        .padding(2)
        .style(theme::pill_track_style);

    let header = container(
        row![
            text(t(english, "Ứng dụng & Từ điển", "Apps & Dictionary"))
                .size(14.5)
                .font(FONT_BOLD)
                .color(pal.text_primary),
            space::horizontal(),
            tabs,
        ]
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([10, 16])
    .style(theme::surface_bar_style);

    let mut card_col = column![].spacing(8);

    match state.tab {
        AppRulesTab::Excluded => {
            let example = match TargetOs::current() {
                TargetOs::MacOs => "com.apple.Terminal, com.googlecode.iterm2, com.jetbrains.*",
                TargetOs::Windows => "WindowsTerminal.exe, Code.exe, powershell.exe",
            };
            let guide = text(if english {
                format!("One app identifier per line (trailing * allowed). Example: {example}")
            } else {
                format!("Mỗi dòng một định danh ứng dụng (hỗ trợ * ở cuối). Ví dụ: {example}")
            })
            .size(11.5)
            .color(pal.text_muted);
            card_col = card_col.push(guide);

            // Visual running-app picker (P2.3)
            let mut add_selected_btn =
                button(text(t(english, "+ Loại trừ", "+ Exclude")).size(11.5))
                    .padding([4, 10])
                    .style(theme::btn_primary);
            if state.selected_running.is_some() {
                add_selected_btn = add_selected_btn.on_press(Message::ExcludedAppsAddSelected);
            }
            let picker_row = row![
                pick_list(
                    state.running_apps.as_slice(),
                    state.selected_running.as_ref(),
                    Message::AppRulesSelectRunning,
                )
                .placeholder(t(
                    english,
                    "Chọn ứng dụng đang chạy…",
                    "Pick a running app…"
                ))
                .width(Length::Fill)
                .padding([4, 9])
                .text_size(11.5)
                .style(theme::flat_pick_list)
                .menu_style(theme::flat_menu),
                button(text(t(english, "Làm mới", "Refresh")).size(11.5))
                    .padding([4, 9])
                    .style(theme::btn_secondary)
                    .on_press(Message::AppRulesRefreshRunning),
                add_selected_btn,
            ]
            .spacing(6)
            .align_y(Alignment::Center);
            card_col = card_col.push(picker_row);

            let game_preset_row = row![
                text(t(english, "Bộ mẫu nhanh:", "Presets:"))
                    .size(11)
                    .font(FONT_BOLD)
                    .color(pal.text_muted),
                button(text(t(english, "+ Game & Launcher", "+ Games & Launchers")).size(11))
                    .padding([3, 8])
                    .style(theme::btn_secondary)
                    .on_press(Message::ExcludedAppsApplyGamesPreset),
            ]
            .spacing(6)
            .align_y(Alignment::Center);
            card_col = card_col.push(game_preset_row);

            if let Some(app_id) = last_app_id {
                let add_row = row![
                    text(format!(
                        "{}: {app_id}",
                        t(english, "Ứng dụng gần nhất", "Recent app")
                    ))
                    .size(11.5)
                    .color(pal.text_primary),
                    space::horizontal(),
                    button(text(t(english, "+ Thêm gần nhất", "+ Add recent")).size(11))
                        .padding([3, 9])
                        .style(theme::btn_secondary)
                        .on_press(Message::ExcludedAppsAddRecent),
                ]
                .spacing(8)
                .align_y(Alignment::Center);
                card_col = card_col.push(add_row);
            }

            let editor = text_editor(&state.content)
                .height(Length::Fill)
                .padding(10)
                .style(theme::flat_editor)
                .on_action(Message::ExcludedAppsEditorAction);
            card_col = card_col.push(editor);
        }
        AppRulesTab::Profiles => {
            let example = match TargetOs::current() {
                TargetOs::MacOs => {
                    "com.vng.zalo=GuardChar, com.apple.Terminal=Direct, com.example.app=Tcvn3"
                }
                TargetOs::Windows => "vfp*.exe=Tcvn3, HTKK.exe=Clipboard, fast.exe=Direct,Tcvn3",
            };
            let defaults_hint = match TargetOs::current() {
                TargetOs::MacOs => t(
                    english,
                    "Mặc định sẵn: GuardChar cho trình duyệt/Zalo/Notion/Figma/Office/JetBrains; Direct cho Terminal.",
                    "Built-in defaults: GuardChar for browsers/Zalo/Notion/Figma/Office/JetBrains; Direct for Terminals.",
                ),
                TargetOs::Windows => t(
                    english,
                    "Mặc định sẵn: Clipboard cho HTKK/iTaxViewer; Direct cho Terminal/AutoCAD/RDP; GuardChar cho trình duyệt/Excel/Zalo.",
                    "Built-in defaults: Clipboard for HTKK/iTaxViewer; Direct for Terminals/AutoCAD/RDP; GuardChar for browsers/Excel/Zalo.",
                ),
            };
            let guide = column![
                text(if english {
                    format!(
                        "Format: app_id=Delivery,Charset (either or both; trailing * allowed). Example: {example}"
                    )
                } else {
                    format!(
                        "Định dạng: app_id=Chế_độ,Bảng_mã (1 hoặc cả 2; hỗ trợ * ở cuối). Ví dụ: {example}"
                    )
                })
                .size(11.5)
                .color(pal.text_muted),
                text(defaults_hint).size(11).color(pal.text_muted),
            ]
            .spacing(2);
            card_col = card_col.push(guide);

            // Visual running-app picker + mode buttons (P2.3)
            let has_sel = state.selected_running.is_some();
            let mut btn_direct = button(text("+ Direct").size(11))
                .padding([4, 7])
                .style(theme::btn_secondary);
            let mut btn_guard = button(text("+ GuardChar").size(11))
                .padding([4, 7])
                .style(theme::btn_secondary);
            let mut btn_clip = button(text("+ Clipboard").size(11))
                .padding([4, 7])
                .style(theme::btn_secondary);
            let mut btn_encoding =
                button(text(format!("+ {}", t(english, "Đặt bảng mã", "Set encoding"))).size(11))
                    .padding([4, 9])
                    .style(theme::btn_secondary);
            if has_sel {
                btn_direct = btn_direct
                    .on_press(Message::AppProfilesAddSelected(AppDeliveryOverride::Direct));
                btn_guard = btn_guard.on_press(Message::AppProfilesAddSelected(
                    AppDeliveryOverride::GuardChar,
                ));
                btn_clip = btn_clip.on_press(Message::AppProfilesAddSelected(
                    AppDeliveryOverride::Clipboard,
                ));
                btn_encoding = btn_encoding.on_press(Message::AppProfilesAddSelectedEncoding(
                    state.selected_encoding,
                ));
            }

            let picker_row = row![
                pick_list(
                    state.running_apps.as_slice(),
                    state.selected_running.as_ref(),
                    Message::AppRulesSelectRunning,
                )
                .placeholder(t(
                    english,
                    "Chọn ứng dụng đang chạy…",
                    "Pick a running app…"
                ))
                .width(Length::Fill)
                .padding([4, 9])
                .text_size(11.5)
                .style(theme::flat_pick_list)
                .menu_style(theme::flat_menu),
                button(text("↻").size(12))
                    .padding([4, 8])
                    .style(theme::btn_secondary)
                    .on_press(Message::AppRulesRefreshRunning),
                btn_direct,
                btn_guard,
                btn_clip,
            ]
            .spacing(5)
            .align_y(Alignment::Center);
            card_col = card_col.push(picker_row);

            let encoding_row = row![
                text(t(
                    english,
                    "Bảng mã cho app đang chọn:",
                    "Encoding for selected app:"
                ))
                .size(11)
                .font(FONT_BOLD)
                .color(pal.text_muted),
                pick_list(
                    Charset::ALL.as_slice(),
                    Some(state.selected_encoding),
                    Message::AppProfilesSelectEncoding,
                )
                .width(Length::Fill)
                .padding([4, 9])
                .text_size(11.5)
                .style(theme::flat_pick_list)
                .menu_style(theme::flat_menu),
                btn_encoding,
            ]
            .spacing(6)
            .align_y(Alignment::Center);
            card_col = card_col.push(encoding_row);

            // 1-click profile presets (P2.3)
            let mut preset_row = row![
                text(t(english, "Bộ mẫu nhanh:", "Presets:"))
                    .size(11)
                    .font(FONT_BOLD)
                    .color(pal.text_muted),
                button(text(t(english, "+ Dev / Terminal", "+ Dev / Terminal")).size(11))
                    .padding([3, 8])
                    .style(theme::btn_secondary)
                    .on_press(Message::AppProfilesApplyPreset(AppRulePreset::DevTerminals)),
                button(text(t(english, "+ Kế toán / HTKK", "+ Accounting / HTKK")).size(11))
                    .padding([3, 8])
                    .style(theme::btn_secondary)
                    .on_press(Message::AppProfilesApplyPreset(
                        AppRulePreset::AccountingHtkk,
                    )),
                button(text(t(english, "+ CAD / Thiết kế", "+ CAD / Design")).size(11))
                    .padding([3, 8])
                    .style(theme::btn_secondary)
                    .on_press(Message::AppProfilesApplyPreset(AppRulePreset::CadDesign)),
            ]
            .spacing(6)
            .align_y(Alignment::Center);
            if TargetOs::current() == TargetOs::Windows {
                preset_row = preset_row.push(
                    button(text("+ FoxPro (TCVN3)").size(11))
                        .padding([3, 8])
                        .style(theme::btn_secondary)
                        .on_press(Message::AppProfilesApplyPreset(AppRulePreset::FoxProTcvn3)),
                );
            }
            card_col = card_col.push(preset_row);

            if let Some(app_id) = last_app_id {
                let enc_short = state.selected_encoding.short_label();
                let add_row = row![
                    text(format!("{}: {app_id}", t(english, "Gần nhất", "Recent")))
                        .size(11.5)
                        .color(pal.text_primary),
                    space::horizontal(),
                    row![
                        button(text("+ Direct").size(11))
                            .padding([3, 7])
                            .style(theme::btn_secondary)
                            .on_press(Message::AppProfilesAddRecent(AppDeliveryOverride::Direct)),
                        button(text("+ GuardChar").size(11))
                            .padding([3, 7])
                            .style(theme::btn_secondary)
                            .on_press(Message::AppProfilesAddRecent(
                                AppDeliveryOverride::GuardChar
                            )),
                        button(text("+ Clipboard").size(11))
                            .padding([3, 7])
                            .style(theme::btn_secondary)
                            .on_press(Message::AppProfilesAddRecent(
                                AppDeliveryOverride::Clipboard
                            )),
                        button(text(format!("+ {enc_short}")).size(11))
                            .padding([3, 7])
                            .style(theme::btn_secondary)
                            .on_press(Message::AppProfilesAddRecentEncoding(
                                state.selected_encoding,
                            )),
                    ]
                    .spacing(5)
                    .align_y(Alignment::Center),
                ]
                .spacing(8)
                .align_y(Alignment::Center);
                card_col = card_col.push(add_row);
            }

            let editor = text_editor(&state.profiles_content)
                .height(Length::Fill)
                .padding(10)
                .style(theme::flat_editor)
                .on_action(Message::AppProfilesEditorAction);
            card_col = card_col.push(editor);
        }
        AppRulesTab::UserDictionary => {
            let guide = text(t(
                english,
                "Mỗi dòng một từ chuyên ngành / thương hiệu không bỏ dấu tiếng Việt (VD: htkk, misa, k8s, vram, otofun). Áp dụng khi bật Tự nhận diện tiếng Anh.",
                "One domain term or brand per line to keep verbatim without Vietnamese accents (e.g. htkk, misa, k8s, vram). Applies when Auto-detect English is enabled.",
            ))
            .size(11.5)
            .color(pal.text_muted);
            card_col = card_col.push(guide);

            if !recent_esc_words.is_empty() {
                let mut chips = row![
                    text(t(english, "Vừa bấm Esc:", "Recent Esc:"))
                        .size(11)
                        .font(FONT_BOLD)
                        .color(pal.text_muted),
                ]
                .spacing(5)
                .align_y(Alignment::Center);
                for w in recent_esc_words.iter().take(6) {
                    chips = chips.push(
                        button(text(format!("+ {w}")).size(11))
                            .padding([2, 8])
                            .style(theme::btn_secondary)
                            .on_press(Message::UserDictAddWord(w.clone())),
                    );
                }
                card_col = card_col.push(chips);
            }

            let editor = text_editor(&state.user_dict_content)
                .height(Length::Fill)
                .padding(10)
                .style(theme::flat_editor)
                .on_action(Message::UserDictEditorAction);
            card_col = card_col.push(editor);
        }
    }

    let editor_card = container(card_col)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(12)
        .style(theme::card_style);

    let body = container(editor_card)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding([12, 16]);

    let active_dirty = match state.tab {
        AppRulesTab::Excluded => state.dirty,
        AppRulesTab::Profiles => state.profiles_dirty,
        AppRulesTab::UserDictionary => state.user_dict_dirty,
    };

    let (dot_color, status_color, status_text) = if active_dirty {
        (
            pal.warn_text,
            pal.warn_text,
            t(english, "Có thay đổi chưa lưu", "Unsaved changes"),
        )
    } else {
        (pal.ok_text, pal.text_muted, t(english, "Đã lưu", "Saved"))
    };

    let status = row![
        theme::color_dot(dot_color, 7.0),
        text(status_text).size(12).color(status_color),
    ]
    .spacing(7)
    .align_y(Alignment::Center);

    let mut restore_btn = button(text(t(english, "Phục hồi", "Restore")).size(12.5))
        .padding([6, 13])
        .style(theme::btn_secondary);
    let mut save_btn = button(text(t(english, "Lưu lại", "Save")).size(12.5).font(
        if active_dirty {
            FONT_BOLD
        } else {
            FONT_REGULAR
        },
    ))
    .padding([6, 16])
    .style(theme::btn_primary);

    if active_dirty {
        restore_btn = restore_btn.on_press(match state.tab {
            AppRulesTab::Excluded => Message::ExcludedAppsRestore,
            AppRulesTab::Profiles => Message::AppProfilesRestore,
            AppRulesTab::UserDictionary => Message::UserDictRestore,
        });
        save_btn = save_btn.on_press(match state.tab {
            AppRulesTab::Excluded => Message::ExcludedAppsSave,
            AppRulesTab::Profiles => Message::AppProfilesSave,
            AppRulesTab::UserDictionary => Message::UserDictSave,
        });
    }

    let footer = container(
        row![
            status,
            space::horizontal(),
            row![restore_btn, save_btn]
                .spacing(8)
                .align_y(Alignment::Center),
        ]
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([10, 16])
    .style(theme::surface_bar_style);

    let root = column![
        header,
        rule::horizontal(1).style(theme::border_divider),
        body,
        rule::horizontal(1).style(theme::border_divider),
        footer,
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    container(root)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(theme::canvas_style)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_editor_merges_delivery_and_encoding_without_clobbering() {
        let mut state = ExcludedAppsEditorState::new(
            String::new(),
            "fast.exe=Clipboard\nvfp7.exe=Tcvn3".to_string(),
            String::new(),
        );
        state.set_profile_app_encoding("fast.exe", Charset::Tcvn3);
        state.set_profile_app_id("vfp7.exe", AppDeliveryOverride::Direct);
        state.apply_preset(AppRulePreset::FoxProTcvn3, TargetOs::Windows);

        let text = state.profiles_content.text();
        assert_eq!(
            text,
            "fast.exe=Clipboard,Tcvn3\nvfp7.exe=Direct,Tcvn3\nvfp*.exe=Tcvn3"
        );
        assert!(state.profiles_dirty);
    }
}

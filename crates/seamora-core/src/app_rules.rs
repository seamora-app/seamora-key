use std::collections::{HashMap, HashSet};

use crate::converter::Charset;

/// Persistent per-application Vietnamese/English input mode map (`app_modes.ini`).
/// Keys are normalized to lowercase (`com.apple.terminal` on macOS, `code.exe` on Windows).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SmartSwitchMap {
    entries: HashMap<String, bool>,
}

impl SmartSwitchMap {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, app_id: &str) -> Option<bool> {
        let key = normalize_app_id(app_id);
        if key.is_empty() {
            return None;
        }
        self.entries.get(&key).copied()
    }

    /// Record `vietnamese` mode for `app_id`. Returns `true` if the stored value changed.
    pub fn set(&mut self, app_id: &str, vietnamese: bool) -> bool {
        let key = normalize_app_id(app_id);
        if key.is_empty() {
            return false;
        }
        if self.entries.get(&key) == Some(&vietnamese) {
            return false;
        }
        self.entries.insert(key, vietnamese);
        true
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn parse_ini(text: &str) -> Self {
        let mut map = Self::new();
        for raw in text.strip_prefix('\u{FEFF}').unwrap_or(text).lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if let Some(eq) = line.find('=')
                && eq > 0
            {
                let key = normalize_app_id(&line[..eq]);
                let val = line[eq + 1..].trim();
                let mode = if val.eq_ignore_ascii_case("VN") || val.eq_ignore_ascii_case("true") {
                    Some(true)
                } else if val.eq_ignore_ascii_case("EN") || val.eq_ignore_ascii_case("false") {
                    Some(false)
                } else {
                    None
                };
                if !key.is_empty()
                    && let Some(m) = mode
                {
                    map.entries.insert(key, m);
                }
            }
        }
        map
    }

    pub fn format_ini(&self) -> String {
        let mut pairs: Vec<(&str, bool)> =
            self.entries.iter().map(|(k, &v)| (k.as_str(), v)).collect();
        pairs.sort_by(|a, b| a.0.cmp(b.0));
        let mut lines = Vec::with_capacity(pairs.len() + 1);
        lines.push("# seamora-key Smart Switch per-app input modes (app_id=VN|EN)".to_string());
        for (k, v) in pairs {
            lines.push(format!("{k}={}", if v { "VN" } else { "EN" }));
        }
        let mut out = lines.join("\n");
        out.push('\n');
        out
    }
}

/// Ordered, case-insensitive list of excluded application identifiers (`excluded_apps.ini`).
/// Vietnamese typing is bypassed whenever a matching application is frontmost.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExcludedApps {
    entries: Vec<String>,
    lower_set: HashSet<String>,
}

impl ExcludedApps {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, app_id: impl Into<String>) -> bool {
        let trimmed = app_id.into().trim().to_string();
        let lower = normalize_app_id(&trimmed);
        if lower.is_empty() || !self.lower_set.insert(lower) {
            return false;
        }
        self.entries.push(trimmed);
        true
    }

    pub fn remove(&mut self, app_id: &str) -> bool {
        let lower = normalize_app_id(app_id);
        if !self.lower_set.remove(&lower) {
            return false;
        }
        self.entries.retain(|e| normalize_app_id(e) != lower);
        true
    }

    /// True if `app_id` matches any excluded entry (exact case-insensitive match, or wildcard `*`
    /// match such as `com.jetbrains.*` or `steam*.exe`).
    pub fn contains(&self, app_id: &str) -> bool {
        let lower = normalize_app_id(app_id);
        if lower.is_empty() {
            return false;
        }
        if self.lower_set.contains(&lower) {
            return true;
        }
        self.entries.iter().any(|entry| {
            let e_low = normalize_app_id(entry);
            wildcard_match_specificity(&e_low, &lower).is_some()
        })
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(String::as_str)
    }

    pub fn semantic_eq(&self, other: &Self) -> bool {
        self.lower_set == other.lower_set
    }

    pub fn parse_text(text: &str) -> Self {
        let mut out = Self::new();
        for raw in text.strip_prefix('\u{FEFF}').unwrap_or(text).lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            out.insert(line);
        }
        out
    }

    pub fn format_text(&self) -> String {
        self.entries.join("\n")
    }

    pub fn format_file(&self) -> String {
        let mut lines = Vec::with_capacity(self.entries.len() + 1);
        lines.push(
            "# seamora-key excluded applications (one bundle ID on macOS or .exe name on Windows per line; trailing * allowed)"
                .to_string(),
        );
        for e in &self.entries {
            lines.push(e.clone());
        }
        let mut out = lines.join("\n");
        out.push('\n');
        out
    }
}

pub fn normalize_app_id(app_id: &str) -> String {
    app_id.trim().to_ascii_lowercase()
}

/// Match `value` against `pattern` where `*` matches zero or more characters (e.g. `vfp*.exe`,
/// `com.jetbrains.*`). Returns `Some(specificity)` equal to the number of literal characters when
/// matched, or `None` if `pattern` has no `*`, has no literal characters, or does not match.
fn wildcard_match_specificity(pattern: &str, value: &str) -> Option<usize> {
    if !pattern.contains('*') {
        return None;
    }
    let parts: Vec<&str> = pattern.split('*').collect();
    let mut rest = value;
    if let Some(&first) = parts.first()
        && !first.is_empty()
    {
        rest = rest.strip_prefix(first)?;
    }
    if parts.len() > 1
        && let Some(&last) = parts.last()
        && !last.is_empty()
    {
        rest = rest.strip_suffix(last)?;
    }
    if parts.len() > 2 {
        for &mid in &parts[1..parts.len() - 1] {
            if mid.is_empty() {
                continue;
            }
            let pos = rest.find(mid)?;
            rest = &rest[pos + mid.len()..];
        }
    }
    let literal_len: usize = parts.iter().map(|p| p.len()).sum();
    (literal_len > 0).then_some(literal_len)
}

/// Per-application text-injection strategy override (`app_profiles.ini`, P0.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AppDeliveryOverride {
    /// Plain Backspace x N + Unicode characters (best for terminals, AutoCAD, native Edit controls).
    Direct,
    /// GuardChar (`U+202F`) + Backspace x (N + 1) + Unicode characters (best for browsers, Excel, Electron, Zalo).
    GuardChar,
    /// Clipboard-assisted paste fallback (best for legacy Win32/Java/VB6 apps such as HTKK, MISA, Citrix).
    Clipboard,
}

impl AppDeliveryOverride {
    pub fn as_ini(self) -> &'static str {
        match self {
            AppDeliveryOverride::Direct => "Direct",
            AppDeliveryOverride::GuardChar => "GuardChar",
            AppDeliveryOverride::Clipboard => "Clipboard",
        }
    }

    pub fn from_ini(s: &str) -> Option<Self> {
        let t = s.trim();
        if t.eq_ignore_ascii_case("Direct") {
            Some(AppDeliveryOverride::Direct)
        } else if t.eq_ignore_ascii_case("GuardChar") || t.eq_ignore_ascii_case("Guard") {
            Some(AppDeliveryOverride::GuardChar)
        } else if t.eq_ignore_ascii_case("Clipboard") {
            Some(AppDeliveryOverride::Clipboard)
        } else {
            None
        }
    }
}

/// Combined per-application overrides stored in `app_profiles.ini`.
/// Each entry may specify a text-injection delivery override, an output encoding override, or both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct AppProfile {
    pub delivery: Option<AppDeliveryOverride>,
    pub encoding: Option<Charset>,
}

impl AppProfile {
    pub const fn new(delivery: Option<AppDeliveryOverride>, encoding: Option<Charset>) -> Self {
        Self { delivery, encoding }
    }

    pub const fn is_empty(self) -> bool {
        self.delivery.is_none() && self.encoding.is_none()
    }

    pub fn as_ini(self) -> String {
        match (self.delivery, self.encoding) {
            (Some(d), Some(e)) => format!("{},{}", d.as_ini(), e.as_ini()),
            (Some(d), None) => d.as_ini().to_string(),
            (None, Some(e)) => e.as_ini().to_string(),
            (None, None) => String::new(),
        }
    }

    pub fn from_ini(s: &str) -> Option<Self> {
        let mut profile = AppProfile::default();
        for raw_token in s.split(',') {
            let tok = raw_token.trim();
            if tok.is_empty() {
                continue;
            }
            if let Some(delivery) = AppDeliveryOverride::from_ini(tok) {
                profile.delivery = Some(delivery);
            } else {
                profile.encoding = Some(parse_profile_charset(tok)?);
            }
        }
        (!profile.is_empty()).then_some(profile)
    }
}

fn parse_profile_charset(tok: &str) -> Option<Charset> {
    if let Some(c) = Charset::from_ini(tok) {
        return Some(c);
    }
    let t = tok.trim();
    if t.eq_ignore_ascii_case("Unicode") {
        Some(Charset::UnicodeNfc)
    } else if t.eq_ignore_ascii_case("ABC") {
        Some(Charset::Tcvn3)
    } else if t.eq_ignore_ascii_case("Vni") {
        Some(Charset::VniWindows)
    } else {
        None
    }
}

/// Ordered, case-insensitive per-application overrides (`app_profiles.ini`).
/// Supports delivery overrides, output encoding overrides, or both (`app_id=Direct,Tcvn3`),
/// with exact matches and trailing `*` prefix wildcards (exact matches take precedence,
/// followed by the longest matching `*` prefix for each dimension).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AppProfileMap {
    entries: Vec<(String, AppProfile)>,
    lower_map: HashMap<String, AppProfile>,
}

impl AppProfileMap {
    pub fn new() -> Self {
        Self::default()
    }

    /// Set a delivery-mode override for `app_id`, preserving any existing encoding override.
    pub fn set(&mut self, app_id: impl Into<String>, mode: AppDeliveryOverride) -> bool {
        self.set_delivery(app_id, Some(mode))
    }

    /// Update the delivery-mode override for `app_id`, preserving any existing encoding override.
    /// Removes the entry if both delivery and encoding become `None`.
    pub fn set_delivery(
        &mut self,
        app_id: impl Into<String>,
        mode: Option<AppDeliveryOverride>,
    ) -> bool {
        let trimmed = app_id.into().trim().to_string();
        let lower = normalize_app_id(&trimmed);
        if lower.is_empty() {
            return false;
        }
        let mut next = self.lower_map.get(&lower).copied().unwrap_or_default();
        next.delivery = mode;
        self.set_profile(trimmed, next)
    }

    /// Update the output encoding override for `app_id`, preserving any existing delivery override.
    /// Removes the entry if both delivery and encoding become `None`.
    pub fn set_encoding(&mut self, app_id: impl Into<String>, encoding: Option<Charset>) -> bool {
        let trimmed = app_id.into().trim().to_string();
        let lower = normalize_app_id(&trimmed);
        if lower.is_empty() {
            return false;
        }
        let mut next = self.lower_map.get(&lower).copied().unwrap_or_default();
        next.encoding = encoding;
        self.set_profile(trimmed, next)
    }

    /// Replace the full [`AppProfile`] for `app_id`. Removes the entry if `profile.is_empty()`.
    pub fn set_profile(&mut self, app_id: impl Into<String>, profile: AppProfile) -> bool {
        let trimmed = app_id.into().trim().to_string();
        let lower = normalize_app_id(&trimmed);
        if lower.is_empty() {
            return false;
        }
        if profile.is_empty() {
            return self.remove(&trimmed);
        }
        if self.lower_map.get(&lower) == Some(&profile) {
            return false;
        }
        if self.lower_map.insert(lower.clone(), profile).is_some() {
            if let Some(slot) = self
                .entries
                .iter_mut()
                .find(|(k, _)| normalize_app_id(k) == lower)
            {
                slot.1 = profile;
            }
        } else {
            self.entries.push((trimmed, profile));
        }
        true
    }

    pub fn remove(&mut self, app_id: &str) -> bool {
        let lower = normalize_app_id(app_id);
        if self.lower_map.remove(&lower).is_none() {
            return false;
        }
        self.entries.retain(|(k, _)| normalize_app_id(k) != lower);
        true
    }

    /// Lookup the effective delivery-mode override for `app_id`.
    pub fn get(&self, app_id: &str) -> Option<AppDeliveryOverride> {
        let lower = normalize_app_id(app_id);
        if lower.is_empty() {
            return None;
        }
        if let Some(delivery) = self.lower_map.get(&lower).and_then(|p| p.delivery) {
            return Some(delivery);
        }
        let mut best: Option<(usize, AppDeliveryOverride)> = None;
        for (pattern, profile) in &self.entries {
            let Some(delivery) = profile.delivery else {
                continue;
            };
            let p_low = normalize_app_id(pattern);
            if let Some(spec) = wildcard_match_specificity(&p_low, &lower)
                && best.is_none_or(|(best_spec, _)| spec > best_spec)
            {
                best = Some((spec, delivery));
            }
        }
        best.map(|(_, d)| d)
    }

    /// Lookup the effective output encoding override for `app_id`.
    pub fn get_encoding(&self, app_id: &str) -> Option<Charset> {
        let lower = normalize_app_id(app_id);
        if lower.is_empty() {
            return None;
        }
        if let Some(encoding) = self.lower_map.get(&lower).and_then(|p| p.encoding) {
            return Some(encoding);
        }
        let mut best: Option<(usize, Charset)> = None;
        for (pattern, profile) in &self.entries {
            let Some(encoding) = profile.encoding else {
                continue;
            };
            let p_low = normalize_app_id(pattern);
            if let Some(spec) = wildcard_match_specificity(&p_low, &lower)
                && best.is_none_or(|(best_spec, _)| spec > best_spec)
            {
                best = Some((spec, encoding));
            }
        }
        best.map(|(_, e)| e)
    }

    /// Lookup the combined effective [`AppProfile`] for `app_id`.
    pub fn get_profile(&self, app_id: &str) -> Option<AppProfile> {
        let profile = AppProfile {
            delivery: self.get(app_id),
            encoding: self.get_encoding(app_id),
        };
        (!profile.is_empty()).then_some(profile)
    }

    pub fn encoding_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|(_, p)| p.encoding.is_some())
            .count()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, AppProfile)> {
        self.entries.iter().map(|(k, v)| (k.as_str(), *v))
    }

    pub fn semantic_eq(&self, other: &Self) -> bool {
        self.lower_map == other.lower_map
    }

    pub fn parse_ini(text: &str) -> Self {
        let mut map = Self::new();
        for raw in text.strip_prefix('\u{FEFF}').unwrap_or(text).lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if let Some(eq) = line.find('=')
                && eq > 0
                && let Some(profile) = AppProfile::from_ini(&line[eq + 1..])
            {
                map.set_profile(&line[..eq], profile);
            }
        }
        map
    }

    pub fn format_text(&self) -> String {
        self.entries
            .iter()
            .map(|(k, v)| format!("{k}={}", v.as_ini()))
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn format_file(&self) -> String {
        let mut lines = Vec::with_capacity(self.entries.len() + 1);
        lines.push(
            "# seamora-key per-application overrides (app_id=Direct|GuardChar|Clipboard and/or UnicodeNfc|UnicodeNfd|Tcvn3|VniWindows|Viqr|Cp1258|Viscii; comma-separated; trailing * allowed)"
                .to_string(),
        );
        for (k, v) in &self.entries {
            lines.push(format!("{k}={}", v.as_ini()));
        }
        let mut out = lines.join("\n");
        out.push('\n');
        out
    }
}

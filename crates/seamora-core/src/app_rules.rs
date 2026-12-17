use std::collections::{HashMap, HashSet};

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

    /// True if `app_id` matches any excluded entry (exact case-insensitive match, or prefix match
    /// when an entry ends with `*`, e.g. `com.jetbrains.*`).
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
            e_low
                .strip_suffix('*')
                .is_some_and(|prefix| !prefix.is_empty() && lower.starts_with(prefix))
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

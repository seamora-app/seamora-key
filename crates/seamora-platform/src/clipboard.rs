/// Multi-format clipboard snapshot for Rich Text (Word/Excel RTF & HTML) encoding conversion (P1.1).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RichClipboardData {
    pub plain: Option<String>,
    pub rtf: Option<String>,
    pub html: Option<String>,
}

impl RichClipboardData {
    pub fn has_rich_format(&self) -> bool {
        self.rtf.is_some() || self.html.is_some()
    }
}

/// Read plain text alongside RTF and HTML clipboard representations when available.
pub fn read_rich_clipboard() -> Result<RichClipboardData, String> {
    #[cfg(target_os = "macos")]
    {
        crate::macos::clipboard::read_rich_clipboard()
    }
    #[cfg(target_os = "windows")]
    {
        crate::windows::clipboard::read_rich_clipboard()
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Err("Rich clipboard is not supported on this platform.".to_string())
    }
}

/// Write plain text together with converted RTF and/or HTML payloads atomically to the OS clipboard.
pub fn write_rich_clipboard(data: &RichClipboardData) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        crate::macos::clipboard::write_rich_clipboard(data)
    }
    #[cfg(target_os = "windows")]
    {
        crate::windows::clipboard::write_rich_clipboard(data)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = data;
        Err("Rich clipboard is not supported on this platform.".to_string())
    }
}

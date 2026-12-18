use objc2_app_kit::{
    NSPasteboard, NSPasteboardTypeHTML, NSPasteboardTypeRTF, NSPasteboardTypeString,
};
use objc2_foundation::{NSData, NSString};

use crate::clipboard::RichClipboardData;

pub fn read_rich_clipboard() -> Result<RichClipboardData, String> {
    let pb = NSPasteboard::generalPasteboard();
    let plain = pb
        .stringForType(unsafe { NSPasteboardTypeString })
        .map(|s| s.to_string());
    let rtf = pb
        .dataForType(unsafe { NSPasteboardTypeRTF })
        .map(|d| String::from_utf8_lossy(&d.to_vec()).into_owned());
    let html = pb
        .dataForType(unsafe { NSPasteboardTypeHTML })
        .map(|d| String::from_utf8_lossy(&d.to_vec()).into_owned());
    if plain.is_none() && rtf.is_none() && html.is_none() {
        return Err("Clipboard has no text or rich-text content.".to_string());
    }
    Ok(RichClipboardData { plain, rtf, html })
}

pub fn write_rich_clipboard(data: &RichClipboardData) -> Result<(), String> {
    let pb = NSPasteboard::generalPasteboard();
    pb.clearContents();
    let mut wrote_any = false;
    if let Some(ref rtf) = data.rtf {
        let ns_data = NSData::with_bytes(rtf.as_bytes());
        if pb.setData_forType(Some(&ns_data), unsafe { NSPasteboardTypeRTF }) {
            wrote_any = true;
        }
    }
    if let Some(ref html) = data.html {
        let ns_data = NSData::with_bytes(html.as_bytes());
        if pb.setData_forType(Some(&ns_data), unsafe { NSPasteboardTypeHTML }) {
            wrote_any = true;
        }
    }
    if let Some(ref plain) = data.plain {
        let ns_str = NSString::from_str(plain);
        if pb.setString_forType(&ns_str, unsafe { NSPasteboardTypeString }) {
            wrote_any = true;
        }
    }
    if wrote_any {
        Ok(())
    } else {
        Err("Failed to write rich clipboard contents on macOS.".to_string())
    }
}

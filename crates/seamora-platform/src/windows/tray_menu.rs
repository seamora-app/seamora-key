use std::mem::size_of;
use std::ptr;

use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateDIBSection, DIB_RGB_COLORS, DeleteObject, HBITMAP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, HMENU, MENUITEMINFOW, MIIM_BITMAP, SM_CXSMICON, SM_CYSMICON, SetMenuItemInfoW,
};

/// Query the native Windows DPI-scaled small icon dimension (`SM_CXSMICON` / `SM_CYSMICON`),
/// used for both system tray icons and context-menu item bitmaps (16px @ 100%, 20px @ 125%,
/// 24px @ 150%, 32px @ 200%, 40px @ 250%, 48px @ 300%).
pub fn small_icon_size() -> u32 {
    let cx = unsafe { GetSystemMetrics(SM_CXSMICON) };
    let cy = unsafe { GetSystemMetrics(SM_CYSMICON) };
    cx.max(cy).clamp(16, 64) as u32
}

/// Owned Win32 32-bit premultiplied-BGRA top-down `HBITMAP` for native HiDPI `HMENU` items.
/// Automatically frees the GDI handle with `DeleteObject` when dropped.
pub struct WinMenuBitmap {
    handle: HBITMAP,
}

impl WinMenuBitmap {
    /// Build a top-down `PARGB32` `HBITMAP` from straight-alpha RGBA bytes (`width * height * 4`).
    pub fn from_rgba(rgba: &[u8], width: u32, height: u32) -> Option<Self> {
        let expected = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        if width == 0 || height == 0 || rgba.len() != expected {
            return None;
        }

        let mut bmi: BITMAPINFO = unsafe { std::mem::zeroed() };
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = width as i32;
        // Negative height creates a top-down DIB matching PNG row order directly.
        bmi.bmiHeader.biHeight = -(height as i32);
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        let mut bits: *mut core::ffi::c_void = ptr::null_mut();
        let hbitmap = unsafe {
            CreateDIBSection(
                ptr::null_mut(),
                &bmi,
                DIB_RGB_COLORS,
                &mut bits,
                ptr::null_mut(),
                0,
            )
        };
        if hbitmap.is_null() || bits.is_null() {
            if !hbitmap.is_null() {
                unsafe { DeleteObject(hbitmap.cast()) };
            }
            return None;
        }

        // Convert straight RGBA into Win32 premultiplied BGRA (PARGB32) for crisp menu alpha.
        let dst = unsafe { std::slice::from_raw_parts_mut(bits.cast::<u8>(), expected) };
        for (src_px, dst_px) in rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(dst.as_chunks_mut::<4>().0.iter_mut())
        {
            let a = src_px[3] as u32;
            dst_px[0] = ((src_px[2] as u32 * a + 127) / 255) as u8; // B
            dst_px[1] = ((src_px[1] as u32 * a + 127) / 255) as u8; // G
            dst_px[2] = ((src_px[0] as u32 * a + 127) / 255) as u8; // R
            dst_px[3] = src_px[3]; // A
        }

        Some(Self { handle: hbitmap })
    }

    pub fn as_raw(&self) -> HBITMAP {
        self.handle
    }
}

impl Drop for WinMenuBitmap {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                DeleteObject(self.handle.cast());
            }
            self.handle = ptr::null_mut();
        }
    }
}

/// Attach a DPI-scaled `WinMenuBitmap` to the `HMENU` item at 0-based `position`, bypassing
/// `muda`'s hardcoded 16×16 menu icon scaling on HiDPI Windows displays.
///
/// # Safety
/// `hmenu` must be a live Win32 `HMENU` handle (e.g., from `muda::ContextMenu::hpopupmenu()`),
/// and `bitmap` must outlive the menu (or be replaced before being dropped).
pub unsafe fn set_hmenu_item_bitmap(hmenu: isize, position: u32, bitmap: &WinMenuBitmap) -> bool {
    if hmenu == 0 || bitmap.as_raw().is_null() {
        return false;
    }
    let mut info: MENUITEMINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = size_of::<MENUITEMINFOW>() as u32;
    info.fMask = MIIM_BITMAP;
    info.hbmpItem = bitmap.as_raw();
    unsafe { SetMenuItemInfoW(hmenu as HMENU, position, 1, &info) != 0 }
}

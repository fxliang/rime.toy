//! Screen capture for the explicit click_to_capture option. Clipboard writes
//! happen only on a user click, never on model refresh or pointer movement.
use crate::protocol::model::Rect;
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Ole::CF_BITMAP;
use windows::core::{Error, Result};

pub(super) fn physical_rect(rect: Rect, origin: (f32, f32), scale: f32) -> (i32, i32, i32, i32) {
    let left = (origin.0 + rect.x * scale).floor() as i32;
    let top = (origin.1 + rect.y * scale).floor() as i32;
    let right = (origin.0 + (rect.x + rect.width) * scale).ceil() as i32;
    let bottom = (origin.1 + (rect.y + rect.height) * scale).ceil() as i32;
    (left, top, right - left, bottom - top)
}

struct ScreenDc(HDC);
impl Drop for ScreenDc {
    fn drop(&mut self) {
        unsafe {
            ReleaseDC(None, self.0);
        }
    }
}
struct MemoryDc(HDC);
impl Drop for MemoryDc {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.0);
        }
    }
}
struct Bitmap(HBITMAP);
impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.0.into());
        }
    }
}
struct Clipboard;
impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

fn copy_bitmap(source: HDC, x: i32, y: i32, width: i32, height: i32) -> Result<Bitmap> {
    if width <= 0 || height <= 0 {
        return Err(Error::from_thread());
    }
    unsafe {
        let memory = MemoryDc(CreateCompatibleDC(Some(source)));
        if memory.0.is_invalid() {
            return Err(Error::from_thread());
        }
        let bitmap = Bitmap(CreateCompatibleBitmap(source, width, height));
        if bitmap.0.is_invalid() {
            return Err(Error::from_thread());
        }
        let old = SelectObject(memory.0, bitmap.0.into());
        if old.is_invalid() {
            return Err(Error::from_thread());
        }
        let copied = BitBlt(
            memory.0,
            0,
            0,
            width,
            height,
            Some(source),
            x,
            y,
            SRCCOPY | CAPTUREBLT,
        );
        let restored = SelectObject(memory.0, old);
        if restored.is_invalid() {
            // Unselect the bitmap even on restoration failure before deleting it.
            drop(memory);
            return Err(Error::from_thread());
        }
        copied?;
        Ok(bitmap)
    }
}

pub(crate) fn copy_to_clipboard(
    hwnd: HWND,
    rect: Rect,
    origin: (f32, f32),
    scale: f32,
) -> Result<()> {
    let (x, y, width, height) = physical_rect(rect, origin, scale);
    unsafe {
        let screen = ScreenDc(GetDC(None));
        if screen.0.is_invalid() {
            return Err(Error::from_thread());
        }
        let bitmap = copy_bitmap(screen.0, x, y, width, height)?;
        // Prepare all image resources before clearing the clipboard.
        OpenClipboard(Some(hwnd))?;
        let _clipboard = Clipboard;
        EmptyClipboard()?;
        SetClipboardData(CF_BITMAP.0 as u32, Some(HANDLE(bitmap.0.0)))?;
        // Ownership transfers to Windows only after SetClipboardData succeeds.
        std::mem::forget(bitmap);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_bitmap_copy_crops_pixels_without_touching_the_clipboard() {
        unsafe {
            let source = MemoryDc(CreateCompatibleDC(None));
            assert!(!source.0.is_invalid());
            // A monochrome offscreen source is sufficient for crop and GDI
            // ownership checks; no user screen contents or clipboard are read.
            let pixels = Bitmap(CreateBitmap(8, 6, 1, 1, None));
            assert!(!pixels.0.is_invalid());
            let old = SelectObject(source.0, pixels.0.into());
            assert!(!old.is_invalid());
            PatBlt(source.0, 0, 0, 8, 6, BLACKNESS).unwrap();
            PatBlt(source.0, 3, 2, 2, 2, WHITENESS).unwrap();
            let copied = copy_bitmap(source.0, 2, 1, 4, 4).unwrap();
            let target = MemoryDc(CreateCompatibleDC(Some(source.0)));
            assert!(!target.0.is_invalid());
            let previous = SelectObject(target.0, copied.0.into());
            assert!(!previous.is_invalid());
            assert_eq!(GetPixel(target.0, 0, 0).0, 0);
            assert_eq!(GetPixel(target.0, 1, 1).0, 0xffffff);
            assert_eq!(GetPixel(target.0, 2, 2).0, 0xffffff);
            assert_eq!(GetPixel(target.0, 3, 3).0, 0);
            SelectObject(target.0, previous);
            SelectObject(source.0, old);
            assert!(copy_bitmap(source.0, 0, 0, 0, 10).is_err());
        }
    }
    #[test]
    fn screen_bounds_round_outwards_at_negative_coordinates_and_fractional_dpi() {
        let rect = Rect {
            x: 1.25,
            y: 2.5,
            width: 20.5,
            height: 10.25,
        };
        assert_eq!(
            physical_rect(rect, (-1000.0, -200.0), 1.5),
            (-999, -197, 32, 17)
        );
        assert_eq!(physical_rect(rect, (0.0, 0.0), 2.0), (2, 5, 42, 21));
    }
}

//! Embedded ICO decoder shared by the tray and the candidate window.
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconFromResourceEx, DestroyIcon, HICON, IMAGE_ICON, LR_DEFAULTCOLOR, LR_LOADFROMFILE,
    LoadImageW,
};
use windows::core::PCWSTR;

pub(crate) struct OwnedIcon(pub HICON);

impl OwnedIcon {
    pub fn from_file(path: &Path, pixels: u32) -> Option<Self> {
        let path: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let handle = unsafe {
            LoadImageW(
                None,
                PCWSTR(path.as_ptr()),
                IMAGE_ICON,
                pixels as i32,
                pixels as i32,
                LR_LOADFROMFILE,
            )
        }
        .ok()?;
        Some(Self(HICON(handle.0)))
    }

    pub fn from_ico(bytes: &[u8], pixels: u32) -> windows::core::Result<Self> {
        let image = icon_image(bytes, pixels).ok_or_else(windows::core::Error::from_thread)?;
        let handle = unsafe {
            CreateIconFromResourceEx(
                image,
                true,
                0x00030000,
                pixels as i32,
                pixels as i32,
                LR_DEFAULTCOLOR,
            )?
        };
        Ok(Self(handle))
    }
}

impl Drop for OwnedIcon {
    fn drop(&mut self) {
        let _ = unsafe { DestroyIcon(self.0) };
    }
}

// CreateIconFromResourceEx expects a single PNG/DIB, not the ICO directory.
fn icon_image(bytes: &[u8], pixels: u32) -> Option<&[u8]> {
    if bytes.get(..4)? != [0, 0, 1, 0] {
        return None;
    }
    let count = u16::from_le_bytes(bytes.get(4..6)?.try_into().ok()?) as usize;
    let extent = |n: u8| if n == 0 { 256 } else { u32::from(n) };
    let entry = bytes
        .get(6..6 + count * 16)?
        .as_chunks::<16>()
        .0
        .iter()
        .min_by_key(|entry| {
            let distance = extent(entry[0]).abs_diff(pixels) + extent(entry[1]).abs_diff(pixels);
            (
                distance,
                std::cmp::Reverse(u16::from_le_bytes([entry[6], entry[7]])),
            )
        })?;
    let length = u32::from_le_bytes(entry[8..12].try_into().ok()?) as usize;
    let start = u32::from_le_bytes(entry[12..16].try_into().ok()?) as usize;
    bytes.get(start..start.checked_add(length)?)
}

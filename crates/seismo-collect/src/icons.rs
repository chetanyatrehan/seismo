//! App icons, read from each exe the way Task Manager shows them.
//!
//! The icon is drawn by Windows into a bitmap and copied out as plain RGBA pixels, so the UI
//! crate does not need any Windows code. Every Windows object is released before returning.

use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, HBITMAP, HDC,
};
use windows::Win32::UI::Shell::SHDefExtractIconW;
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};
use windows::core::HSTRING;

/// Size of the icons Seismo asks for, in pixels. 32 px stays sharp when the 16 px slot in the
/// table is drawn at 200% display scaling.
pub const ICON_SIZE: u32 = 32;

/// An icon as straight (not premultiplied) RGBA pixels, row by row from the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconPixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Reads the first icon of an exe. `None` if the file has no icon.
pub fn exe_icon(path: &str) -> Option<IconPixels> {
    let wide = HSTRING::from(path);
    let mut icon = HICON::default();
    // SAFETY: `wide` is a NUL-terminated path that outlives the call; Windows writes one icon
    // handle to `icon`, which is destroyed below.
    let found = unsafe { SHDefExtractIconW(&wide, 0, 0, Some(&mut icon), None, ICON_SIZE) };
    if found.is_err() || icon.is_invalid() {
        return None;
    }
    let pixels = icon_pixels(icon);
    // SAFETY: `icon` was created for this call and is destroyed exactly once.
    let _ = unsafe { DestroyIcon(icon) };
    pixels
}

fn icon_pixels(icon: HICON) -> Option<IconPixels> {
    let mut info = ICONINFO::default();
    // SAFETY: `icon` is a valid icon handle and `info` a live local. The two bitmaps it
    // returns are owned by us and deleted below.
    unsafe { GetIconInfo(icon, &mut info) }.ok()?;
    // SAFETY: a memory device context compatible with the screen, deleted below.
    let dc = unsafe { CreateCompatibleDC(None) };
    let color = read_bitmap(dc, info.hbmColor);
    let mask = read_bitmap(dc, info.hbmMask);
    // SAFETY: `dc` was created above and is deleted once.
    let _ = unsafe { DeleteDC(dc) };
    for bitmap in [info.hbmColor, info.hbmMask] {
        if !bitmap.is_invalid() {
            // SAFETY: both bitmaps came from GetIconInfo and are deleted once.
            let _ = unsafe { DeleteObject(bitmap.into()) };
        }
    }
    let mut bgra = color?;
    // Old icons have no alpha channel: use the mask instead (black in the mask = visible).
    if bgra.as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
        let mask = mask?;
        for (pixel, m) in bgra
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(mask.as_chunks::<4>().0.iter())
        {
            pixel[3] = if m[0] == 0 { 255 } else { 0 };
        }
    }
    for pixel in bgra.as_chunks_mut::<4>().0.iter_mut() {
        pixel.swap(0, 2); // BGRA -> RGBA
    }
    Some(IconPixels {
        width: ICON_SIZE,
        height: ICON_SIZE,
        rgba: bgra,
    })
}

/// Copies a bitmap as 32-bit top-down pixels of ICON_SIZE x ICON_SIZE.
fn read_bitmap(dc: HDC, bitmap: HBITMAP) -> Option<Vec<u8>> {
    if bitmap.is_invalid() {
        return None;
    }
    let size = ICON_SIZE as usize;
    let mut pixels = vec![0u8; size * size * 4];
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: ICON_SIZE as i32,
            // Negative height: rows from the top down.
            biHeight: -(ICON_SIZE as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: `pixels` holds exactly ICON_SIZE rows of ICON_SIZE 32-bit pixels, the format
    // `info` asks for; `dc` and `bitmap` are valid for the whole call.
    let lines = unsafe {
        GetDIBits(
            dc,
            bitmap,
            0,
            ICON_SIZE,
            Some(pixels.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        )
    };
    (lines == ICON_SIZE as i32).then_some(pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_icon_of_explorer() {
        let path = format!("{}\\explorer.exe", crate::system::windows_dir());
        let icon = exe_icon(&path).expect("Explorer has an icon");
        assert_eq!((icon.width, icon.height), (ICON_SIZE, ICON_SIZE));
        assert_eq!(icon.rgba.len(), (ICON_SIZE * ICON_SIZE * 4) as usize);
        let visible = icon
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[3] > 0)
            .count();
        assert!(visible > 100, "only {visible} visible pixels");
        let transparent = icon
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[3] == 0)
            .count();
        assert!(transparent > 0, "an app icon has transparent corners");
    }

    #[test]
    fn a_missing_file_has_no_icon() {
        assert_eq!(exe_icon(r"C:\no\such\file.exe"), None);
    }
}

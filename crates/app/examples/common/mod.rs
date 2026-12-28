//! Helpers shared by the measuring tools.

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Saves a part of the screen as a bitmap, optionally with the native pointer, which is not part of
/// the screen content.
pub fn capture(area: RECT, file: &str, pointer: bool) {
    let (w, h) = (area.right - area.left, area.bottom - area.top);
    let mut pixels = vec![0u8; (w * h * 4) as usize];
    let header = BITMAPINFOHEADER {
        biSize: 40,
        biWidth: w,
        biHeight: h,
        biPlanes: 1,
        biBitCount: 32,
        ..Default::default()
    };
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(dc, bitmap.into());
        BitBlt(dc, 0, 0, w, h, Some(screen), area.left, area.top, SRCCOPY | CAPTUREBLT).unwrap();
        let mut info = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
        let mut icon = ICONINFO::default();
        if pointer
            && GetCursorInfo(&mut info).is_ok()
            && GetIconInfo(HICON(info.hCursor.0), &mut icon).is_ok()
        {
            let x = info.ptScreenPos.x - area.left - icon.xHotspot as i32;
            let y = info.ptScreenPos.y - area.top - icon.yHotspot as i32;
            let _ = DrawIconEx(dc, x, y, HICON(info.hCursor.0), 0, 0, 0, None, DI_NORMAL);
        }
        SelectObject(dc, old);
        let mut info = BITMAPINFO { bmiHeader: header, ..Default::default() };
        GetDIBits(dc, bitmap, 0, h as u32, Some(pixels.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
    }
    let mut out = b"BM".to_vec();
    out.extend((54 + pixels.len() as u32).to_le_bytes());
    out.extend([0; 4]);
    out.extend(54u32.to_le_bytes());
    out.extend(40u32.to_le_bytes());
    out.extend(w.to_le_bytes());
    out.extend(h.to_le_bytes());
    out.extend([1, 0, 32, 0]);
    out.extend([0; 24]);
    out.extend(pixels);
    std::fs::write(file, out).unwrap();
}

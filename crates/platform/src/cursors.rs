//! Applies cursor designs with `SetSystemCursor` and reads back what Windows shows.
//!
//! The cursor settings in the registry are never written. `SPI_SETCURSORS` therefore always brings
//! back exactly what the user chose in Windows, and so does signing out.

use crate::registry::{self, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use crate::store::Store;
use crate::wide;
use glint_core::config::{Profile, Rgb};
use glint_core::designs::{self, Design};
use glint_core::raster::{CursorImage, Image};
use glint_core::{curfile, pack, CursorRole};
use std::path::PathBuf;
use windows::core::PCWSTR;
use windows::Win32::Foundation::HINSTANCE;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const USER_KEY: &str = r"Control Panel\Cursors";
const SCHEMES: [(registry::HKEY, &str); 2] = [
    (HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Control Panel\Cursors\Schemes"),
    (HKEY_CURRENT_USER, r"Control Panel\Cursors\Schemes"),
];

/// Edge length of cursors at 96 DPI as chosen in the Windows accessibility settings.
pub fn base_size() -> u32 {
    registry::read_u32(HKEY_CURRENT_USER, USER_KEY, "CursorBaseSize").unwrap_or(32).clamp(32, 256)
}

/// Brings back the cursors configured in Windows.
pub fn restore() -> bool {
    unsafe { SystemParametersInfoW(SPI_SETCURSORS, 0, None, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)).is_ok() }
}

/// Names of the cursor schemes installed in Windows.
pub fn schemes() -> Vec<String> {
    let mut names: Vec<_> =
        SCHEMES.iter().flat_map(|(root, key)| registry::value_names(*root, key)).collect();
    names.retain(|n| !n.is_empty());
    names.sort();
    names.dedup();
    names
}

/// Where the image for a cursor role comes from.
pub enum Source {
    /// Whatever is configured in Windows.
    Native,
    Design(&'static Design),
    File(PathBuf),
}

/// Resolves a source string. Anything unknown falls back to the Windows cursor.
pub fn resolve(source: &str, role: CursorRole, store: &Store) -> Source {
    let file = match source.split_once(':') {
        Some(("builtin", id)) => return designs::find(id).map_or(Source::Native, Source::Design),
        Some(("scheme", name)) => SCHEMES
            .iter()
            .find_map(|(root, key)| registry::read_string(*root, key, name))
            .and_then(|value| pack::parse_scheme(&value).into_iter().find(|(r, _)| *r == role))
            .map(|(_, path)| PathBuf::from(expand(&path))),
        Some(("pack", id)) => store.pack(id).and_then(|p| p.files.get(&role).cloned()),
        _ => None,
    };
    file.filter(|f| f.is_file()).map_or(Source::Native, Source::File)
}

fn expand(path: &str) -> String {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let lower = path.to_lowercase();
    match lower.find("%systemroot%") {
        Some(at) => format!("{}{root}{}", &path[..at], &path[at + 12..]),
        None => path.into(),
    }
}

/// Loads a cursor at a pixel size. Returns `None` for native cursors.
pub fn load(source: &Source, role: CursorRole, size: u32, accent: Rgb) -> Option<HCURSOR> {
    match source {
        Source::Native => None,
        Source::Design(design) if design.is_animated(role) => {
            animated_from_bytes(&designs::to_file(design, role, size, accent), size)
        }
        Source::Design(design) => from_image(&design.render(role, size, accent, 0)),
        Source::File(path) => load_file(path, size),
    }
}

/// Loads a cursor file at a pixel size.
pub fn load_file(path: &std::path::Path, size: u32) -> Option<HCURSOR> {
    let path = wide(&path.to_string_lossy());
    let size = size as i32;
    let handle =
        unsafe { LoadImageW(None, PCWSTR(path.as_ptr()), IMAGE_CURSOR, size, size, LR_LOADFROMFILE).ok()? };
    Some(HCURSOR(handle.0))
}

/// The file behind a cursor configured in Windows. Roles without one use a cursor built into
/// Windows, for which the matching file of the Windows folder is returned.
pub fn native_file(role: CursorRole) -> Option<PathBuf> {
    let configured = registry::read_string(HKEY_CURRENT_USER, USER_KEY, role.registry_name());
    let default = match role {
        CursorRole::Text => "beam_i.cur",
        CursorRole::Crosshair => "cross_i.cur",
        CursorRole::Pin => "aero_pin.cur",
        CursorRole::Person => "aero_person.cur",
        _ => "aero_arrow.cur",
    };
    let path = match configured.filter(|p| !p.is_empty()) {
        Some(path) => PathBuf::from(expand(&path)),
        None => PathBuf::from(expand(r"%SystemRoot%\Cursors")).join(default),
    };
    path.is_file().then_some(path)
}

fn animated_from_bytes(bytes: &[u8], size: u32) -> Option<HCURSOR> {
    debug_assert!(curfile::inspect(bytes).is_ok());
    let size = size as i32;
    let icon =
        unsafe { CreateIconFromResourceEx(bytes, false, 0x0003_0000, size, size, LR_DEFAULTCOLOR).ok()? };
    Some(HCURSOR(icon.0))
}

/// Creates a cursor from pixels.
pub fn from_image(cursor: &CursorImage) -> Option<HCURSOR> {
    create(cursor, false).map(|icon| HCURSOR(icon.0))
}

/// Creates an icon from pixels, for the notification area and window titles.
pub fn icon_from_image(image: &Image) -> Option<HICON> {
    create(&CursorImage { image: image.clone(), hotspot: (0, 0) }, true)
}

fn create(cursor: &CursorImage, icon: bool) -> Option<HICON> {
    let (w, h) = (cursor.image.width as i32, cursor.image.height as i32);
    unsafe {
        let (color, bits) = dib(w, h)?;
        std::ptr::copy_nonoverlapping(cursor.image.pixels.as_ptr(), bits, cursor.image.pixels.len());
        // The mask is ignored for images with alpha but still has to exist.
        let empty = vec![0u8; (w as usize).div_ceil(16) * 2 * h as usize];
        let mask = CreateBitmap(w, h, 1, 1, Some(empty.as_ptr() as *const _));
        let info = ICONINFO {
            fIcon: icon.into(),
            xHotspot: cursor.hotspot.0,
            yHotspot: cursor.hotspot.1,
            hbmMask: mask,
            hbmColor: color,
        };
        let handle = CreateIconIndirect(&info).ok();
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        handle
    }
}

unsafe fn dib(w: i32, h: i32) -> Option<(HBITMAP, *mut u8)> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
    Some((bitmap, bits as *mut u8))
}

/// Copies the pixels of any cursor, including monochrome ones that invert the screen. A cursor its
/// owner destroyed in the meantime yields `None`.
pub fn capture(cursor: HCURSOR, frame: u32) -> Option<CursorImage> {
    // CopyIcon would protect against that too, but it only keeps the first frame of an animation.
    unsafe { capture_icon(HICON(cursor.0), frame) }
}

unsafe fn capture_icon(icon: HICON, frame: u32) -> Option<CursorImage> {
    let mut info = ICONINFO::default();
    GetIconInfo(icon, &mut info).ok()?;
    let mut bitmap = BITMAP::default();
    let monochrome = info.hbmColor.is_invalid();
    let source = if monochrome { info.hbmMask } else { info.hbmColor };
    GetObjectW(source.into(), size_of::<BITMAP>() as i32, Some(&mut bitmap as *mut _ as *mut _));
    let _ = DeleteObject(info.hbmMask.into());
    if !monochrome {
        let _ = DeleteObject(info.hbmColor.into());
    }
    let (w, h) = (bitmap.bmWidth, if monochrome { bitmap.bmHeight / 2 } else { bitmap.bmHeight });
    if !(1..=512).contains(&w) || !(1..=512).contains(&h) {
        return None;
    }
    // Drawing over black and over white reveals the alpha of every cursor format alike.
    let draw = |background: u8| -> Option<Vec<u8>> {
        let (target, bits) = dib(w, h)?;
        let length = (w * h * 4) as usize;
        std::ptr::write_bytes(bits, background, length);
        let dc = CreateCompatibleDC(None);
        let old = SelectObject(dc, target.into());
        let drawn = DrawIconEx(dc, 0, 0, icon, w, h, frame, None, DI_NORMAL);
        let _ = GdiFlush();
        let pixels = std::slice::from_raw_parts(bits, length).to_vec();
        SelectObject(dc, old);
        let _ = DeleteDC(dc);
        let _ = DeleteObject(target.into());
        drawn.is_ok().then_some(pixels)
    };
    let (black, white) = (draw(0)?, draw(255)?);
    let mut image = Image::new(w as u32, h as u32);
    for ((out, b), w) in
        image.pixels.chunks_exact_mut(4).zip(black.chunks_exact(4)).zip(white.chunks_exact(4))
    {
        let passed = (0..3).map(|c| w[c] as i32 - b[c] as i32).max().unwrap_or(0);
        if passed < -32 {
            // Inverting pixels have no color of their own. Gray is readable on every background.
            out.copy_from_slice(&[128, 128, 128, 255]);
            continue;
        }
        let alpha = 255 - passed.max(0);
        if alpha > 0 {
            for c in 0..3 {
                out[c] = (b[c] as i32 * 255 / alpha).min(255) as u8;
            }
            out[3] = alpha as u8;
        }
    }
    Some(CursorImage { image, hotspot: (info.xHotspot, info.yHotspot) })
}

/// Handles of the shared system cursors, used to recognize the type of the current cursor.
pub struct RoleMap([(isize, CursorRole); 17]);

impl Default for RoleMap {
    fn default() -> Self {
        Self(CursorRole::ALL.map(|role| {
            let handle = unsafe { LoadCursorW(None, PCWSTR(role.system_id() as usize as *const u16)) };
            (handle.map_or(0, |h| h.0 as isize), role)
        }))
    }
}

impl RoleMap {
    pub fn role(&self, cursor: HCURSOR) -> Option<CursorRole> {
        self.0.iter().find(|(h, _)| *h != 0 && *h == cursor.0 as isize).map(|(_, r)| *r)
    }
}

/// Shows one role of a profile at another size. Reports whether Windows accepted it.
pub fn show_sized(profile: &Profile, store: &Store, role: CursorRole, size: u32, accent: Rgb) -> bool {
    let source = resolve(profile.source_for(role), role, store);
    let cursor = load(&source, role, size, accent).or_else(|| load_file(&native_file(role)?, size));
    // SetSystemCursor takes ownership of the handle.
    cursor.is_some_and(|c| unsafe { SetSystemCursor(c, SYSTEM_CURSOR_ID(role.system_id())) }.is_ok())
}

/// Tracks which system cursors are replaced.
#[derive(Default)]
pub struct SystemCursors {
    replaced: Vec<CursorRole>,
}

impl SystemCursors {
    /// Shows the cursors of a profile. `size` is the edge length in pixels.
    pub fn apply(&mut self, profile: &Profile, store: &Store, size: u32, accent: Rgb) {
        let loaded: Vec<_> = CursorRole::ALL
            .into_iter()
            .filter_map(|role| {
                let source = resolve(profile.source_for(role), role, store);
                load(&source, role, size, accent).map(|cursor| (role, cursor))
            })
            .collect();
        if self.replaced.iter().any(|r| loaded.iter().all(|(l, _)| l != r)) {
            restore();
        }
        self.replaced.clear();
        for (role, cursor) in loaded {
            // SetSystemCursor takes ownership of the handle.
            if unsafe { SetSystemCursor(cursor, SYSTEM_CURSOR_ID(role.system_id())) }.is_ok() {
                self.replaced.push(role);
            }
        }
    }

    pub fn restore(&mut self) {
        if !self.replaced.is_empty() {
            restore();
            self.replaced.clear();
        }
    }
}

/// The module handle of the running executable.
pub fn instance() -> HINSTANCE {
    unsafe {
        windows::Win32::System::LibraryLoader::GetModuleHandleW(None).map(Into::into).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glint_core::designs::DESIGNS;

    #[test]
    fn designs_survive_the_round_trip_through_windows() {
        for role in [CursorRole::Arrow, CursorRole::Link, CursorRole::Wait] {
            let cursor = load(&Source::Design(&DESIGNS[0]), role, 48, [0, 120, 215]).expect("cursor loads");
            let expected = DESIGNS[0].render(role, 48, [0, 120, 215], 0);
            let read = capture(cursor, 0).expect("cursor is readable");
            assert_eq!(read.hotspot, expected.hotspot, "{role:?}");
            assert_eq!(read.image.width, 48);
            let difference = read.image.pixels.iter().zip(&expected.image.pixels).enumerate();
            let alpha = difference.filter(|(i, _)| i % 4 == 3).map(|(_, (a, b))| a.abs_diff(*b)).max();
            assert!(alpha.unwrap() <= 3, "{role:?} alpha differs by {alpha:?}");
            unsafe { DestroyCursor(cursor).unwrap() };
        }
    }

    #[test]
    fn busy_cursors_are_animated() {
        let cursor = load(&Source::Design(&DESIGNS[0]), CursorRole::Wait, 32, [0; 3]).unwrap();
        assert!(capture(cursor, 0).unwrap() != capture(cursor, 12).unwrap(), "frames are identical");
        unsafe { DestroyCursor(cursor).unwrap() };
    }

    #[test]
    fn inverting_cursors_stay_visible() {
        // A 32 pixel wide mask with one inverted column: AND 1, XOR 1.
        let (and, mut xor) = ([0xFFu8; 128], [0u8; 128]);
        xor.chunks_exact_mut(4).for_each(|row| row[1] = 0x80);
        let cursor = unsafe {
            CreateCursor(None, 8, 8, 32, 32, and.as_ptr() as *const _, xor.as_ptr() as *const _).unwrap()
        };
        let image = capture(cursor, 0).unwrap().image;
        assert_eq!((image.alpha(8, 5), image.alpha(9, 5)), (255, 0));
        unsafe { DestroyCursor(cursor).unwrap() };
    }

    #[test]
    fn unknown_sources_fall_back_to_windows() {
        let store = Store::new(std::env::temp_dir().join("glint-missing"));
        for source in ["", "windows", "builtin:nope", "pack:nope", "scheme:nope", "file:x"] {
            assert!(matches!(resolve(source, CursorRole::Arrow, &store), Source::Native), "{source}");
        }
    }
}

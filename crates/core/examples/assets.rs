//! Regenerates the application icon and the design overview used by the README.
//! Run with `cargo run -p glint-core --example assets`.

use glint_core::curfile::write_cur;
use glint_core::designs::{app_icon, DESIGNS};
use glint_core::raster::{CursorImage, Image};
use glint_core::CursorRole;
use std::path::Path;

fn main() -> std::io::Result<()> {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    std::fs::create_dir_all(&assets)?;
    let icons: Vec<_> = [16, 20, 24, 32, 40, 48, 64, 128]
        .map(|s| CursorImage { image: app_icon(s, false), hotspot: (0, 0) })
        .into();
    std::fs::write(assets.join("glint.ico"), write_cur(&icons, true))?;
    std::fs::write(assets.join("icon.png"), app_icon(256, false).to_png())?;

    let cell = 64;
    let mut sheet = Image::new(cell * 17, cell * DESIGNS.len() as u32);
    for (row, design) in DESIGNS.iter().enumerate() {
        for (column, role) in CursorRole::ALL.into_iter().enumerate() {
            let cursor = design.render(role, 48, [0, 120, 215], 6).image;
            // Both halves of the sheet prove that a design works on light and on dark content.
            let shade = if column % 2 == 0 { 0xF3 } else { 0x2B };
            for y in 0..cell {
                for x in 0..cell {
                    let to =
                        (((row as u32 * cell + y) * sheet.width + column as u32 * cell + x) * 4) as usize;
                    let inside = (8..56).contains(&x) && (8..56).contains(&y);
                    let from = if inside { (((y - 8) * 48 + x - 8) * 4) as usize } else { 0 };
                    let a = if inside { cursor.pixels[from + 3] as u32 } else { 0 };
                    for c in 0..3 {
                        let v = cursor.pixels[from + c] as u32;
                        sheet.pixels[to + c] = ((v * a + shade * (255 - a)) / 255) as u8;
                    }
                    sheet.pixels[to + 3] = 255;
                }
            }
        }
    }
    std::fs::write(assets.join("designs.png"), sheet.to_png())?;
    Ok(())
}

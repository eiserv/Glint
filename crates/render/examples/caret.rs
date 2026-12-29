//! Draws the caret smear as a film strip: typing, a word jump, a jump to the start of the line and
//! one to another line.
//! Run with `cargo run --release -p glint-render --example caret -- <file.png>`.

use glint_core::caret::Rect;
use glint_core::config::Profile;
use glint_core::raster::Image;
use glint_render::effects::CaretEffect;
use glint_render::{Adapter, Gpu, Region, Renderer};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

const WIDTH: u32 = 330;
const HEIGHT: u32 = 78;
const ROWS: u32 = 11;

fn main() -> windows::core::Result<()> {
    let file = std::env::args().nth(1).expect("path of the picture");
    let gpu = Gpu::new(Adapter::Software)?;
    let mut renderer = Renderer::new(&gpu)?;
    let profile = Profile::default();
    let caret = |x: f32, y: f32| Rect { x, y, w: 2.0, h: 20.0 };
    // Moves as time in milliseconds and position. Each column starts at its first entry.
    let typing: Vec<_> = (0..12).map(|i| (i as f32 * 95.0, 60.0 + i as f32 * 9.0, 14.0)).collect();
    let word = vec![(0.0, 60.0, 14.0), (20.0, 130.0, 14.0)];
    let line = vec![(0.0, 290.0, 14.0), (20.0, 20.0, 14.0)];
    let turn = vec![(0.0, 40.0, 10.0), (20.0, 200.0, 10.0), (75.0, 90.0, 46.0)];
    let columns = [(typing, 700.0, 22.0), (word, 20.0, 16.0), (line, 20.0, 16.0), (turn, 20.0, 16.0)];
    let mut sheet = Image::new(WIDTH * columns.len() as u32, HEIGHT * ROWS);
    for (column, (moves, from, every)) in columns.into_iter().enumerate() {
        let mut effect = CaretEffect::default();
        let (mut at, mut next) = (moves[0], 0);
        for ms in 0..(from + every * ROWS as f32) as usize {
            while next < moves.len() && moves[next].0 <= ms as f32 {
                at = moves[next];
                effect.move_to(caret(at.1, at.2), &profile.caret);
                next += 1;
            }
            effect.update(0.001, &profile, [96, 160, 255], true, 1.0);
            let row = (ms as f32 - from) / every;
            if row < 0.0 || row.fract() >= 1.0 / every {
                continue;
            }
            let target = gpu.target(WIDTH, HEIGHT, DXGI_FORMAT_B8G8R8A8_UNORM)?;
            let region = Region { left: 0, top: 0, right: WIDTH as i32, bottom: HEIGHT as i32 };
            renderer.render(
                &gpu,
                &target.rtv,
                (0, 0),
                (region.width(), region.height()),
                region,
                &effect.scene(),
            )?;
            for (i, p) in gpu.read(&target)?.chunks_exact(4).enumerate() {
                let (x, y) = (i as u32 % WIDTH, i as u32 / WIDTH);
                let native = (x as f32 - at.1).abs() < 1.0 && (0.0..20.0).contains(&(y as f32 - at.2));
                let to = (((row as u32 * HEIGHT + y) * sheet.width + column as u32 * WIDTH + x) * 4) as usize;
                for c in 0..3 {
                    let below = if y == HEIGHT - 1 { 70 } else { 0x2F * (255 - p[3] as u32) / 255 };
                    sheet.pixels[to + c] = if native { 255 } else { (p[c] as u32 + below).min(255) as u8 };
                }
                sheet.pixels[to + 3] = 255;
            }
        }
    }
    std::fs::write(file, sheet.to_png()).unwrap();
    Ok(())
}

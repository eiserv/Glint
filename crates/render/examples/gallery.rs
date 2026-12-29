//! Draws every blur style along the same curve into one picture.
//! Run with `cargo run --release -p glint-render --example gallery -- <file.png>`.

use glint_core::config::{BlurStyle, Motion};
use glint_core::designs;
use glint_core::motion::{Stamp, Trail, TrailParams};
use glint_core::CursorRole;
use glint_render::{Adapter, Gpu, Region, Renderer, Scene, Sprite};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

const WIDTH: u32 = 560;
const HEIGHT: u32 = 130;

fn main() -> windows::core::Result<()> {
    let file = std::env::args().nth(1).expect("path of the picture");
    let gpu = Gpu::new(Adapter::Software)?;
    let mut renderer = Renderer::new(&gpu)?;
    let accent = [96, 160, 255];
    let styles = BlurStyle::ALL.len() as u32;
    let mut sheet = glint_core::raster::Image::new(WIDTH * 2, HEIGHT * styles);
    for (row, style) in BlurStyle::ALL.into_iter().enumerate() {
        for (column, (shade, design)) in [(0xF5u32, "aurora"), (0x20, "aurora")].into_iter().enumerate() {
            let cursor = designs::find(design).unwrap().render(CursorRole::Arrow, 32, accent, 0);
            let sprite = Sprite::new(&gpu, &cursor)?;
            let motion = Motion { style, prediction: 0.0, ..Default::default() };
            let params = TrailParams::new(&motion, 1.0, 1.0, sprite.visible_width);
            let frame = 1.0 / 144.0;
            let mut trail = Trail::default();
            let steps = 24;
            let at = |i: usize| {
                let t = i as f32 / steps as f32;
                (40.0 + 440.0 * t, 108.0 - 86.0 * (t * 2.6).sin())
            };
            for i in 0..=steps {
                let (x, y) = at(i);
                trail.push(x.round(), y.round(), i as f64 * frame, frame);
            }
            let mut stamps = Vec::new();
            trail.stamps(steps as f64 * frame, frame, &params, &mut stamps);
            let (x, y) = at(steps);
            let head = Stamp { x: x.round(), y: y.round(), scale: 1.0, weight: 1.0, ..Default::default() };
            let scene = Scene {
                sprite: Some(&sprite),
                stamps: &stamps,
                opacity: motion.opacity,
                cursor: Some((&sprite, head)),
                ..Default::default()
            };
            let target = gpu.target(WIDTH, HEIGHT, DXGI_FORMAT_B8G8R8A8_UNORM)?;
            let region = Region { left: 0, top: 0, right: WIDTH as i32, bottom: HEIGHT as i32 };
            renderer.render(&gpu, &target.rtv, (0, 0), (WIDTH, HEIGHT), region, &scene)?;
            for (i, p) in gpu.read(&target)?.chunks_exact(4).enumerate() {
                let (px, py) = (i as u32 % WIDTH, i as u32 / WIDTH);
                let to = (((row as u32 * HEIGHT + py) * WIDTH * 2 + column as u32 * WIDTH + px) * 4) as usize;
                for c in 0..3 {
                    sheet.pixels[to + c] = (p[c] as u32 + shade * (255 - p[3] as u32) / 255).min(255) as u8;
                }
                sheet.pixels[to + 3] = 255;
            }
        }
    }
    std::fs::write(file, sheet.to_png()).unwrap();
    Ok(())
}

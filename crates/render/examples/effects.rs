//! Draws the click animations, sparks, the find effect and a gradient at several moments.
//! Run with `cargo run --release -p glint-render --example effects -- <file.png>`.

use glint_core::config::{BlurStyle, ClickStyle, Effects, Motion, Profile, Tint};
use glint_core::motion::Stamp;
use glint_core::raster::Image;
use glint_core::{designs, CursorRole};
use glint_render::effects::{Frame, PointerEffects};
use glint_render::{Adapter, Gpu, Region, Renderer, Sprite};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

const SIZE: u32 = 330;
const FRAME: f64 = 1.0 / 144.0;
/// Seconds after the start of the effect.
const MOMENTS: [f64; 4] = [0.06, 0.14, 0.24, 0.42];

fn main() -> windows::core::Result<()> {
    let file = std::env::args().nth(1).expect("path of the picture");
    let gpu = Gpu::new(Adapter::Software)?;
    let mut renderer = Renderer::new(&gpu)?;
    let accent = [96, 160, 255];
    let cursor = designs::find("glint").unwrap().render(CursorRole::Arrow, 32, accent, 0);
    let sprite = Sprite::new(&gpu, &cursor)?;
    let click = |click_style| Effects { click: true, click_style, click_size: 40.0, ..Default::default() };
    let gradient = Motion { style: BlurStyle::Comet, tint: Tint::Gradient, ..Default::default() };
    let rows = [
        (click(ClickStyle::Ring), Motion::default()),
        (click(ClickStyle::Ripple), Motion::default()),
        (click(ClickStyle::Burst), Motion::default()),
        (Effects { sparks: true, ..Default::default() }, gradient),
        (Effects::default(), Motion::default()),
    ];
    let mut sheet = Image::new(SIZE * MOMENTS.len() as u32, SIZE * rows.len() as u32);
    for (row, (effects, motion)) in rows.into_iter().enumerate() {
        let profile = Profile { effects, motion, ..Default::default() };
        let mut state = PointerEffects::default();
        let (mut now, mut column) = (0.0, 0);
        if row == 4 {
            state.find(0.0);
        }
        while column < MOMENTS.len() {
            now += FRAME;
            let position = if profile.effects.sparks {
                let t = now as f32 * 5.0;
                ((165.0 - 110.0 * t.cos()).round(), (165.0 - 90.0 * (t * 1.3).sin()).round())
            } else {
                (165.0, 165.0)
            };
            if profile.effects.click && now < FRAME * 1.5 {
                state.click(position, now);
            }
            state.update(&Frame {
                now,
                dt: FRAME as f32,
                interval: FRAME,
                position,
                scale: 1.0,
                profile: &profile,
                role: None,
                accent,
                economical: false,
                sprite: Some(&sprite),
            });
            if now < MOMENTS[column] {
                continue;
            }
            let target = gpu.target(SIZE, SIZE, DXGI_FORMAT_B8G8R8A8_UNORM)?;
            let region = Region { left: 0, top: 0, right: SIZE as i32, bottom: SIZE as i32 };
            let mut scene = state.scene(Some(&sprite), None);
            let head = Stamp { x: position.0, y: position.1, scale: 1.0, weight: 1.0, ..Default::default() };
            scene.cursor = Some((&sprite, head));
            renderer.render(&gpu, &target.rtv, (0, 0), (SIZE, SIZE), region, &scene)?;
            // Both columns of a pair prove that an effect works on light and on dark content.
            let shade = if column % 2 == 0 { 0x20 } else { 0xF5u32 };
            for (i, p) in gpu.read(&target)?.chunks_exact(4).enumerate() {
                let (x, y) = (i as u32 % SIZE, i as u32 / SIZE);
                let to = (((row as u32 * SIZE + y) * sheet.width + column as u32 * SIZE + x) * 4) as usize;
                for c in 0..3 {
                    sheet.pixels[to + c] = (p[c] as u32 + shade * (255 - p[3] as u32) / 255).min(255) as u8;
                }
                sheet.pixels[to + 3] = 255;
            }
            column += 1;
        }
    }
    std::fs::write(file, sheet.to_png()).unwrap();
    Ok(())
}

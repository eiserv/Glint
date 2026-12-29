//! The live preview. A simulated pointer or caret runs through the same effects as the desktop.

use crate::gfx::{Align, Bitmap, Font, Gfx, Rect};
use crate::library;
use crate::theme::Theme;
use glint_core::caret::Rect as CaretRect;
use glint_core::config::{Profile, Rgb};
use glint_core::motion::Stamp;
use glint_core::CursorRole;
use glint_platform::cursors::base_size;
use glint_platform::store::Store;
use glint_render::effects::{CaretEffect, Frame, PointerEffects};
use glint_render::{Region, Renderer, Scene, Sprite, Target};
use windows::core::Result;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Motion,
    Effects,
    Caret,
}

/// Stops of the simulated pointer relative to the preview, with travel and rest time in seconds.
const PATH: [(f32, f32, f64, f64); 7] = [
    (0.14, 0.68, 0.34, 0.30),
    (0.80, 0.26, 0.30, 0.25),
    (0.52, 0.78, 0.24, 0.10),
    (0.30, 0.22, 0.24, 0.40),
    (0.88, 0.70, 0.42, 0.30),
    (0.66, 0.30, 0.55, 0.20),
    (0.40, 0.60, 0.30, 0.35),
];
const SHAKE_TIME: f64 = 1.1;

const TEXT: [&str; 4] =
    ["fn main() {", "    let message = \"smooth by design\";", "    println!(\"{message}\");", "}"];

/// Caret stops as line, column and rest time. The start reads like typing, then come jumps by
/// word, line and paragraph.
const CARET: [(usize, usize, f64); 22] = [
    (1, 4, 0.5),
    (1, 5, 0.09),
    (1, 6, 0.08),
    (1, 7, 0.1),
    (1, 8, 0.08),
    (1, 9, 0.09),
    (1, 10, 0.1),
    (1, 11, 0.08),
    (1, 12, 0.35),
    (1, 18, 0.28),
    (1, 27, 0.28),
    (1, 30, 0.28),
    (1, 37, 0.45),
    (2, 25, 0.4),
    (2, 13, 0.3),
    (2, 4, 0.4),
    (3, 1, 0.45),
    (0, 11, 0.45),
    (0, 0, 0.4),
    (2, 25, 0.5),
    (1, 37, 0.4),
    (1, 0, 0.5),
];

pub struct Preview {
    renderer: Renderer,
    target: Option<(Target, Bitmap)>,
    sprite: Option<(String, Sprite)>,
    large: Option<(Sprite, f32)>,
    pointer: PointerEffects,
    caret: CaretEffect,
    kind: Kind,
    started: f64,
    last: f64,
    clicked: usize,
    stop: usize,
}

impl Preview {
    pub fn new(gfx: &Gfx) -> Result<Self> {
        Ok(Self {
            renderer: Renderer::new(&gfx.gpu)?,
            target: None,
            sprite: None,
            large: None,
            pointer: PointerEffects::default(),
            caret: CaretEffect::default(),
            kind: Kind::Motion,
            started: 0.0,
            last: 0.0,
            clicked: usize::MAX,
            stop: usize::MAX,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        gfx: &mut Gfx,
        theme: &Theme,
        store: &Store,
        kind: Kind,
        profile: &Profile,
        area: Rect,
        now: f64,
    ) -> Result<()> {
        gfx.fill(area, 6.0, theme.card);
        let mut dots = theme.faint;
        dots.a *= 0.22;
        for y in 1..(area.h / 22.0) as i32 {
            for x in 1..(area.w / 22.0) as i32 {
                gfx.circle((area.x + x as f32 * 22.0, area.y + y as f32 * 22.0), 0.8, dots);
            }
        }
        if self.kind != kind {
            self.kind = kind;
            self.started = now;
            self.pointer.reset();
            self.caret.reset();
            self.stop = usize::MAX;
        }
        let size = ((area.w * gfx.scale) as u32, (area.h * gfx.scale) as u32);
        if size.0 < 8 || size.1 < 8 {
            return Ok(());
        }
        if !self.target.as_ref().is_some_and(|(t, _)| (t.width, t.height) == size) {
            let target = gfx.gpu.target(size.0, size.1, DXGI_FORMAT_B8G8R8A8_UNORM)?;
            let bitmap = gfx.wrap(&target)?;
            self.target = Some((target, bitmap));
        }
        let dt = (now - self.last).clamp(0.001, 0.05);
        self.last = now;
        let time = now - self.started;
        if kind == Kind::Caret {
            self.caret_frame(gfx, theme, profile, area, time, dt)?;
        } else {
            self.pointer_frame(gfx, theme, store, profile, area, time, dt)?;
        }
        gfx.stroke(area, 6.0, 1.0, theme.border);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn pointer_frame(
        &mut self,
        gfx: &mut Gfx,
        theme: &Theme,
        store: &Store,
        profile: &Profile,
        area: Rect,
        time: f64,
        dt: f64,
    ) -> Result<()> {
        self.load_sprite(gfx, store, profile, theme.accent_rgb);
        let (x, y, arrivals) = pointer_at(time, self.kind == Kind::Effects && profile.effects.shake);
        let at = ((x * area.w * gfx.scale).round(), (y * area.h * gfx.scale).round());
        if self.clicked != arrivals {
            // The first value only marks the start.
            if self.clicked != usize::MAX && self.kind == Kind::Effects && profile.effects.click {
                self.pointer.click(at, time);
            }
            self.clicked = arrivals;
        }
        // The motion page shows the blur alone, without effects from another page.
        let mut shown = profile.clone();
        if self.kind == Kind::Motion {
            shown.effects = glint_core::config::Effects { shake: false, ..Default::default() };
        }
        let sprite = self.sprite.as_ref().map(|(_, s)| s);
        self.pointer.update(&Frame {
            now: time,
            dt: dt as f32,
            interval: dt,
            position: at,
            scale: gfx.scale,
            profile: &shown,
            role: Some(CursorRole::Arrow),
            accent: theme.accent_rgb,
            economical: false,
            sprite,
        });
        let mut scene = self.pointer.scene(sprite, self.large.as_ref());
        if scene.cursor.is_none() {
            // On the desktop this is the native cursor on top of the overlay.
            scene.cursor = sprite
                .map(|s| (s, Stamp { x: at.0, y: at.1, scale: 1.0, weight: 1.0, ..Default::default() }));
        }
        present(&mut self.renderer, &self.target, gfx, &scene, area)
    }

    fn load_sprite(&mut self, gfx: &Gfx, store: &Store, profile: &Profile, accent: Rgb) {
        let source = profile.source_for(CursorRole::Arrow);
        let size = (base_size() as f32 * profile.size * gfx.scale).round().clamp(16.0, 256.0);
        let shake = profile.effects.shake_scale;
        let key = format!("{source} {size} {shake} {accent:?}");
        if self.sprite.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        let load = |size: f32| {
            let image = library::image(store, source, CursorRole::Arrow, size as u32, accent)?;
            Sprite::new(&gfx.gpu, &image).ok()
        };
        self.sprite = load(size).map(|s| (key, s));
        let large = (size * shake).round().min(256.0);
        self.large = load(large).map(|s| (s, large / size));
    }

    fn caret_frame(
        &mut self,
        gfx: &mut Gfx,
        theme: &Theme,
        profile: &Profile,
        area: Rect,
        time: f64,
        dt: f64,
    ) -> Result<()> {
        const LINE: f32 = 28.0;
        let advance = gfx.measure("MMMMMMMMMM", Font::Mono, 1000.0).0 / 10.0;
        let left = area.x + (area.w - 44.0 * advance).max(40.0) / 2.0;
        let top = area.y + (area.h - LINE * TEXT.len() as f32) / 2.0;
        for (i, line) in TEXT.iter().enumerate() {
            let r = Rect::new(left, top + i as f32 * LINE, area.right() - left - 8.0, LINE);
            gfx.text(line, r, Font::Mono, Align::Left, theme.secondary);
        }
        let total: f64 = CARET.iter().map(|c| c.2).sum();
        let mut rest = time.rem_euclid(total);
        let stop = CARET.iter().position(|c| {
            rest -= c.2;
            rest < 0.0
        });
        let stop = stop.unwrap_or(0);
        let (line, column, _) = CARET[stop];
        let native =
            Rect::new(left + column as f32 * advance, top + line as f32 * LINE + 4.0, 1.5, LINE - 8.0);
        let scale = gfx.scale;
        let rect = CaretRect {
            x: (native.x - area.x) * scale,
            y: (native.y - area.y) * scale,
            w: native.w * scale,
            h: native.h * scale,
        };
        if self.stop != stop {
            if self.stop == usize::MAX || !profile.caret.enabled {
                self.caret.snap(rect);
            } else {
                self.caret.move_to(rect, &profile.caret);
            }
            self.stop = stop;
        }
        if self.caret.update(dt as f32, profile, theme.accent_rgb, theme.dark, gfx.scale) {
            present(&mut self.renderer, &self.target, gfx, &self.caret.scene(), area)?;
        }
        gfx.fill(native, 0.0, theme.text);
        Ok(())
    }
}

/// Draws a scene over the preview area.
fn present(
    renderer: &mut Renderer,
    target: &Option<(Target, Bitmap)>,
    gfx: &Gfx,
    scene: &Scene,
    area: Rect,
) -> Result<()> {
    let Some((target, bitmap)) = target else { return Ok(()) };
    gfx.flush();
    let region = Region { left: 0, top: 0, right: target.width as i32, bottom: target.height as i32 };
    renderer.render(&gfx.gpu, &target.rtv, (0, 0), (target.width, target.height), region, scene)?;
    gfx.draw(bitmap, area);
    Ok(())
}

/// Position of the simulated pointer and the number of stops it reached so far.
fn pointer_at(time: f64, shake: bool) -> (f32, f32, usize) {
    let round: f64 = PATH.iter().map(|p| p.2 + p.3).sum();
    let total = round + if shake { SHAKE_TIME } else { 0.0 };
    let rounds = (time / total) as usize;
    let mut t = time.rem_euclid(total);
    let mut from = PATH[PATH.len() - 1];
    for (i, to) in PATH.iter().enumerate() {
        if t < to.2 + to.3 {
            let s = (t / to.2).min(1.0) as f32;
            // Minimum jerk, the profile of deliberate hand movement.
            let e = s * s * s * (10.0 - 15.0 * s + 6.0 * s * s);
            // A slight arc, because nobody moves in straight lines.
            let bow = (s * std::f32::consts::PI).sin() * 0.07;
            let (dx, dy) = (to.0 - from.0, to.1 - from.1);
            let reached = rounds * PATH.len() + i + (s >= 1.0) as usize;
            return (from.0 + dx * e + dy * bow, from.1 + dy * e - dx * bow, reached);
        }
        t -= to.2 + to.3;
        from = *to;
    }
    let envelope = ((t / SHAKE_TIME) as f32 * std::f32::consts::PI).sin().min(0.7) / 0.7;
    let swing = (t as f32 * 5.5 * std::f32::consts::TAU).sin() * 0.11 * envelope;
    (from.0 + swing, from.1, (rounds + 1) * PATH.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simulated_pointer_never_jumps() {
        for shake in [false, true] {
            let mut last = pointer_at(0.0, shake);
            for i in 1..12_000 {
                let at = pointer_at(i as f64 / 1000.0, shake);
                assert!((at.0 - last.0).hypot(at.1 - last.1) < 0.02, "jump at {i} ms");
                assert!((0.0..1.0).contains(&at.0) && (0.0..1.0).contains(&at.1));
                assert!(at.2 >= last.2);
                last = at;
            }
        }
    }

    #[test]
    fn caret_stops_exist_in_the_text() {
        assert!(CARET.iter().all(|(line, column, _)| *column <= TEXT[*line].len()));
    }
}

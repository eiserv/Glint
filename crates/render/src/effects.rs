//! Combines the motion logic into scenes. The overlay and the settings preview both use this
//! module, so the preview shows exactly what the desktop will show.

use crate::{Ribbon, Scene, Shape, Sprite};
use glint_core::caret::{Rect, RibbonPoint, Smear};
use glint_core::config::{Antialiasing, Caret, Profile, Rgb, Tint};
use glint_core::motion::{Eased, Stamp, Trail, TrailParams};
use glint_core::shake::ShakeDetector;
use glint_core::CursorRole;

/// The surroundings of one frame.
pub struct Frame<'a> {
    /// Seconds since any fixed point in time.
    pub now: f64,
    /// Seconds since the previous frame.
    pub dt: f32,
    /// Expected seconds between frames.
    pub interval: f64,
    pub position: (f32, f32),
    /// Pixels per design pixel, 1.0 at 96 DPI.
    pub scale: f32,
    pub profile: &'a Profile,
    pub role: Option<CursorRole>,
    pub accent: Rgb,
    pub economical: bool,
    pub sprite: Option<&'a Sprite>,
}

struct Click {
    at: (f32, f32),
    start: f64,
}

/// Motion blur, click rings, glow and the shake effect.
pub struct PointerEffects {
    trail: Trail,
    stamps: Vec<Stamp>,
    shake: ShakeDetector,
    shaken_until: f64,
    growth: Eased,
    clicks: Vec<Click>,
    under: Vec<Shape>,
    over: Vec<Shape>,
    position: (f32, f32),
    opacity: f32,
    tint: [f32; 4],
    nearest: bool,
}

impl Default for PointerEffects {
    fn default() -> Self {
        Self {
            trail: Trail::default(),
            stamps: Vec::new(),
            shake: ShakeDetector::default(),
            shaken_until: 0.0,
            growth: Eased::new(0.0),
            clicks: Vec::new(),
            under: Vec::new(),
            over: Vec::new(),
            position: (0.0, 0.0),
            opacity: 0.0,
            tint: [0.0; 4],
            nearest: false,
        }
    }
}

impl PointerEffects {
    /// Forgets all movement, for example because the pointer is hidden.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn click(&mut self, at: (f32, f32), now: f64) {
        if self.clicks.len() < 16 {
            self.clicks.push(Click { at, start: now });
        }
    }

    pub fn speed(&self, now: f64) -> f32 {
        self.trail.speed(now)
    }

    /// Progress of the shake effect, from 0 for the normal to 1 for the full size.
    pub fn growth(&self) -> f32 {
        self.growth.value
    }

    /// Advances all effects and returns whether something still moves.
    pub fn update(&mut self, f: &Frame) -> bool {
        let (profile, effects) = (f.profile, &f.profile.effects);
        let speed = profile.animation_speed;
        self.position = f.position;
        let (x, y) = f.position;

        let motion = profile.motion_for(f.role);
        let params = TrailParams::new(&motion, speed, f.scale, f.sprite.map_or(16.0, |s| s.visible_width));
        self.trail.push(x, y, f.now, f.interval);
        self.trail.prune(f.now, params.persistence);
        self.stamps.clear();
        let mut active = false;
        if motion.enabled {
            active = self.trail.is_active(f.now, params.persistence);
            self.trail.stamps(f.now, f.interval, &params, &mut self.stamps);
        }
        self.opacity = motion.opacity;
        self.nearest = motion.antialiasing == Antialiasing::Off;
        if self.nearest {
            for stamp in &mut self.stamps {
                (stamp.x, stamp.y) = (stamp.x.round(), stamp.y.round());
            }
        }
        self.tint = match motion.tint {
            Tint::Cursor => [0.0; 4],
            tint => color(tint, motion.color, f.accent, 1.0),
        };

        if effects.shake {
            if self.shake.push(x, y, f.now, f.scale, effects.shake_sensitivity) {
                self.shaken_until = f.now + 0.45;
            }
            self.growth.target = if f.now < self.shaken_until { 1.0 } else { 0.0 };
            active |= self.growth.step(14.0 * speed, f.dt) || self.growth.target > 0.0;
        } else {
            self.growth = Eased::new(0.0);
        }

        self.under.clear();
        if effects.glow && !f.economical {
            let glow = color(effects.glow_tint, effects.glow_color, f.accent, effects.glow_strength);
            self.under.push(Shape::glow(f.position, effects.glow_size * f.scale, glow));
        }
        self.over.clear();
        let duration = 0.42 / speed as f64;
        self.clicks.retain(|c| f.now - c.start < duration);
        for click in &self.clicks {
            let t = ((f.now - click.start) / duration) as f32;
            let eased = 1.0 - (1.0 - t).powi(3);
            let radius = effects.click_size * f.scale * (0.25 + 0.75 * eased);
            let fade = 0.75 * (1.0 - t) * (1.0 - t);
            let ring = color(effects.click_tint, effects.click_color, f.accent, fade);
            self.over.push(Shape::ring(click.at, radius, (2.6 - 1.4 * t) * f.scale, ring));
        }
        active || !self.clicks.is_empty()
    }

    /// The scene of the last update. The preview has no native cursor that could grow, so it passes
    /// a bigger rendition as `large` together with its factor.
    pub fn scene<'a>(&'a self, sprite: Option<&'a Sprite>, large: Option<&'a (Sprite, f32)>) -> Scene<'a> {
        let cursor = large.filter(|_| self.growth.value > 0.0).map(|(sprite, full)| {
            // Growth starts at the size of the native cursor, which it covers from then on.
            (sprite, anchored(sprite, self.position, (1.0 + (full - 1.0) * self.growth.value) / full))
        });
        Scene {
            sprite,
            stamps: &self.stamps,
            opacity: self.opacity,
            tint: self.tint,
            nearest: self.nearest,
            under: &self.under,
            cursor,
            over: &self.over,
            ..Default::default()
        }
    }
}

/// A scaled stamp whose hotspot stays in place, because scaling itself is centered.
fn anchored(sprite: &Sprite, at: (f32, f32), scale: f32) -> Stamp {
    let shift = |size: f32, hot: f32| (hot - size / 2.0) * (1.0 - scale);
    Stamp {
        x: at.0 + shift(sprite.size.0, sprite.hotspot.0),
        y: at.1 + shift(sprite.size.1, sprite.hotspot.1),
        scale,
        weight: 1.0,
        soft: 0.0,
    }
}

/// The smear that connects the text caret with where it came from.
#[derive(Default)]
pub struct CaretEffect {
    smear: Smear,
    points: Vec<RibbonPoint>,
    ribbon: Option<Ribbon>,
}

impl CaretEffect {
    pub fn reset(&mut self) {
        self.smear.reset();
    }

    pub fn snap(&mut self, rect: Rect) {
        self.smear.snap(rect);
    }

    pub fn move_to(&mut self, rect: Rect, caret: &Caret) {
        self.smear.move_to(rect, caret);
    }

    pub fn is_moving(&self) -> bool {
        self.smear.is_moving()
    }

    /// Advances the smear and returns whether it still moves. `on_dark` tells whether the text field
    /// is dark, which decides the automatic color.
    pub fn update(&mut self, dt: f32, profile: &Profile, accent: Rgb, on_dark: bool, scale: f32) -> bool {
        let caret = &profile.caret;
        self.smear.step(dt, caret, profile.animation_speed);
        let strength = self.smear.ribbon(&mut self.points) * caret.opacity;
        let paint = match caret.tint {
            Tint::Cursor if on_dark => [0.95, 0.96, 1.0, strength],
            Tint::Cursor => [0.08, 0.09, 0.11, strength],
            tint => color(tint, caret.color, accent, strength),
        };
        self.ribbon = Ribbon::new(&self.points, paint, caret.blur * 9.0 * scale);
        self.smear.is_moving()
    }

    pub fn scene(&self) -> Scene<'_> {
        Scene { ribbon: self.ribbon.as_ref(), ..Default::default() }
    }
}

/// Resolves a color choice. The cursor itself has no single color, so effects use the accent.
fn color(tint: Tint, custom: Rgb, accent: Rgb, alpha: f32) -> [f32; 4] {
    let rgb = if tint == Tint::Custom { custom } else { accent };
    [rgb[0] as f32 / 255.0, rgb[1] as f32 / 255.0, rgb[2] as f32 / 255.0, alpha]
}

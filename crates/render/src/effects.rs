//! Combines the motion logic into scenes. The overlay and the settings preview both use this
//! module, so the preview shows exactly what the desktop will show.

use crate::{Ribbon, Scene, Shape, Sprite};
use glint_core::caret::{Rect, RibbonPoint, Smear};
use glint_core::config::{Antialiasing, Caret, ClickStyle, Effects, Profile, Rgb, Tint};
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

/// A small light that drifts away and fades.
struct Spark {
    at: (f32, f32),
    velocity: (f32, f32),
    size: f32,
    born: f64,
    life: f32,
}

/// Sparks at the same time. The oldest ones have faded far enough to disappear for new ones.
const MAX_SPARKS: usize = 96;
/// Seconds in which the rings of the find effect close in on the pointer.
const FIND_TIME: f64 = 0.9;

/// Motion blur, click animations, glow, sparks, the shake and the find effect.
pub struct PointerEffects {
    trail: Trail,
    stamps: Vec<Stamp>,
    shake: ShakeDetector,
    shaken_until: f64,
    growth: Eased,
    clicks: Vec<Click>,
    sparks: Vec<Spark>,
    /// Distance in pixels until the next spark.
    next_spark: f32,
    random: u32,
    finding: Option<f64>,
    under: Vec<Shape>,
    over: Vec<Shape>,
    position: (f32, f32),
    opacity: f32,
    tint: [f32; 4],
    tint_end: [f32; 3],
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
            sparks: Vec::new(),
            next_spark: 0.0,
            random: 0x9E37_79B9,
            finding: None,
            under: Vec::new(),
            over: Vec::new(),
            position: (0.0, 0.0),
            opacity: 0.0,
            tint: [0.0; 4],
            tint_end: [0.0; 3],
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

    /// Lets rings close in on the pointer, for someone who lost it.
    pub fn find(&mut self, now: f64) {
        self.finding = Some(now);
    }

    pub fn is_finding(&self) -> bool {
        self.finding.is_some()
    }

    /// Whether there is something to show around a resting pointer.
    pub fn is_announcing(&self) -> bool {
        self.finding.is_some() || !self.clicks.is_empty()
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
        let previous = std::mem::replace(&mut self.position, f.position);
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
        self.tint_end = match motion.tint {
            Tint::Gradient => motion.color_end.map(|c| c as f32 / 255.0),
            _ => [self.tint[0], self.tint[1], self.tint[2]],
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
        if effects.sparks && !f.economical {
            self.shed_sparks(previous, f);
        }
        self.draw_sparks(f, speed);
        self.over.clear();
        let duration = 0.42 / speed as f64;
        self.clicks.retain(|c| f.now - c.start < duration);
        for click in &self.clicks {
            let t = ((f.now - click.start) / duration) as f32;
            draw_click(click.at, t, effects, f, &mut self.over);
        }
        let find_time = FIND_TIME / speed as f64;
        self.finding = self.finding.filter(|start| f.now - start < find_time);
        if let Some(start) = self.finding {
            let t = ((f.now - start) / find_time) as f32;
            draw_find(f, t, &mut self.over);
        }
        active || !self.clicks.is_empty() || !self.sparks.is_empty() || self.finding.is_some()
    }

    /// A random number from 0 to 1. Sparks need no better ones.
    fn random(&mut self) -> f32 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
        (self.random >> 8) as f32 / (1u32 << 24) as f32
    }

    /// Leaves sparks at even distances along the way since the last frame.
    fn shed_sparks(&mut self, from: (f32, f32), f: &Frame) {
        let (dx, dy) = (f.position.0 - from.0, f.position.1 - from.1);
        let distance = dx.hypot(dy);
        // Slow movement stays clean like the blur. Without a trail the pointer has just appeared.
        if distance <= 0.0 || self.trail.speed(f.now) < 250.0 * f.scale {
            return;
        }
        let every = (34.0 - 27.0 * f.profile.effects.sparks_amount) * f.scale;
        let mut travelled = self.next_spark;
        // Very fast movement spreads the sparks of one frame instead of adding more.
        let step = every.max(distance / 8.0);
        while travelled < distance {
            let t = travelled / distance;
            let (angle, drift) = (self.random() * std::f32::consts::TAU, 8.0 + 26.0 * self.random());
            let spread = 5.0 * self.random();
            let spark = Spark {
                // The body of the cursor lies below and to the right of the hotspot.
                at: (
                    from.0 + dx * t + (5.0 + spread * angle.cos()) * f.scale,
                    from.1 + dy * t + (8.0 + spread * angle.sin()) * f.scale,
                ),
                velocity: (
                    (angle.cos() * drift + (dx / distance) * 30.0) * f.scale,
                    (angle.sin() * drift + (dy / distance) * 30.0) * f.scale,
                ),
                size: (4.5 + 5.5 * self.random()) * f.scale,
                born: f.now,
                life: 0.35 + 0.4 * self.random(),
            };
            if self.sparks.len() >= MAX_SPARKS {
                self.sparks.remove(0);
            }
            self.sparks.push(spark);
            travelled += step * (0.6 + 0.8 * self.random());
        }
        self.next_spark = travelled - distance;
    }

    fn draw_sparks(&mut self, f: &Frame, speed: f32) {
        let e = &f.profile.effects;
        self.sparks.retain(|s| (f.now - s.born) as f32 * speed < s.life);
        for spark in &mut self.sparks {
            let t = (f.now - spark.born) as f32 * speed / spark.life;
            // They slow down in the air and sink a little.
            let drag = (-3.0 * f.dt).exp();
            spark.velocity = (spark.velocity.0 * drag, spark.velocity.1 * drag + 40.0 * f.scale * f.dt);
            spark.at.0 += spark.velocity.0 * f.dt;
            spark.at.1 += spark.velocity.1 * f.dt;
            let paint = color(e.sparks_tint, e.sparks_color, f.accent, 0.9 * (1.0 - t).powf(1.4));
            self.under.push(Shape::spark(spark.at, spark.size * (1.0 - 0.55 * t), paint));
        }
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
            tint_end: self.tint_end,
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
        ..Default::default()
    }
}

/// Draws a click animation at its progress from 0 to 1.
fn draw_click(at: (f32, f32), t: f32, e: &Effects, f: &Frame, out: &mut Vec<Shape>) {
    let eased = 1.0 - (1.0 - t).powi(3);
    let left = 1.0 - t;
    let size = e.click_size * f.scale;
    let paint = |alpha: f32| color(e.click_tint, e.click_color, f.accent, alpha);
    match e.click_style {
        ClickStyle::Ring => {
            let radius = size * (0.25 + 0.75 * eased);
            out.push(Shape::ring(at, radius, (2.6 - 1.4 * t) * f.scale, paint(0.75 * left * left)));
        }
        ClickStyle::Ripple => {
            let radius = size * (0.2 + 0.95 * eased);
            out.push(Shape::glow(at, radius * 1.25, paint(0.5 * left * left)));
            out.push(Shape::ring(at, radius, (1.8 - t) * f.scale, paint(0.55 * left * left)));
        }
        ClickStyle::Burst => {
            const RAYS: usize = 9;
            for i in 0..RAYS {
                // The golden angle looks scattered and still covers every direction.
                let angle = i as f32 * 2.399_963;
                let reach = size * (0.3 + 0.9 * eased) * (0.72 + 0.28 * (i as f32 * 1.7).sin().abs());
                let center = (at.0 + angle.cos() * reach, at.1 + angle.sin() * reach);
                out.push(Shape::spark(center, (8.5 - 4.5 * t) * f.scale, paint(0.95 * left.powf(1.3))));
            }
        }
    }
}

/// Draws rings that close in on the pointer one after the other.
fn draw_find(f: &Frame, t: f32, out: &mut Vec<Shape>) {
    for i in 0..3 {
        let t = (t * 1.5 - i as f32 * 0.25).clamp(0.0, 1.0);
        if t > 0.0 && t < 1.0 {
            let radius = (150.0 * (1.0 - t).powf(1.6) + 12.0) * f.scale;
            let alpha = 0.85 * (t * 5.0).min(1.0) * ((1.0 - t) * 5.0).min(1.0);
            out.push(Shape::ring(
                f.position,
                radius,
                3.0 * f.scale,
                color(Tint::Accent, [0; 3], f.accent, alpha),
            ));
        }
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
    let rgb = if matches!(tint, Tint::Custom | Tint::Gradient) { custom } else { accent };
    [rgb[0] as f32 / 255.0, rgb[1] as f32 / 255.0, rgb[2] as f32 / 255.0, alpha]
}

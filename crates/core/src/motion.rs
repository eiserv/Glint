//! Turns pointer positions into the stamps of a motion blur.
//!
//! The renderer adds up one weighted copy of the cursor per stamp. With the copies spread evenly
//! along the travelled path this is the integral a camera shutter would record.

use crate::config::{Antialiasing, BlurStyle, Interpolation, Motion};
use std::collections::VecDeque;

/// More copies than this cannot be told apart, so longer paths get wider spacing instead.
pub const MAX_STAMPS: usize = 2048;
const MAX_POINTS: usize = 512;
/// Faster movement is a program placing the cursor, not a hand moving it.
const TELEPORT_SPEED: f32 = 60_000.0;

/// One copy of the cursor. The layout is shared with the vertex shader.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stamp {
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    pub weight: f32,
    /// 0 draws the sharp cursor, 1 a diffused version of it.
    pub soft: f32,
    /// Position in a color gradient, 0 at the pointer and 1 at the end of the trail.
    pub along: f32,
}

/// Motion settings resolved to physical pixels and seconds.
#[derive(Clone, Copy, Debug)]
pub struct TrailParams {
    pub style: BlurStyle,
    pub intensity: f32,
    pub length: f32,
    pub persistence: f64,
    pub smooth: bool,
    pub spacing: f32,
    pub taper: f32,
    pub prediction: f32,
    /// Pixels per design pixel, 1.0 at 96 DPI.
    pub scale: f32,
    /// Typical width of the cursor image, which normalizes the density.
    pub cursor_width: f32,
}

impl TrailParams {
    pub fn new(motion: &Motion, speed: f32, scale: f32, cursor_width: f32) -> Self {
        let cursor_width = cursor_width.max(4.0);
        // Diffused copies hide the gaps between them, sharp ones have to be closer together. Both
        // values stay within 5 of 255 steps of a picture with many times the copies.
        let spacing = match motion.style {
            BlurStyle::Silk | BlurStyle::Comet | BlurStyle::Ink | BlurStyle::Mist => {
                (cursor_width / 6.0).clamp(1.0, 3.0)
            }
            _ => (cursor_width / 12.0).clamp(1.0, 2.0),
        };
        Self {
            style: motion.style,
            intensity: motion.intensity,
            length: motion.length * scale,
            persistence: (motion.persistence_ms / speed) as f64 / 1000.0,
            smooth: motion.interpolation == Interpolation::Smooth,
            spacing: match motion.antialiasing {
                Antialiasing::Off => 3.0,
                Antialiasing::Standard => spacing,
                Antialiasing::High => spacing / 2.0,
            },
            taper: motion.taper,
            prediction: motion.prediction,
            scale,
            cursor_width,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Node {
    x: f32,
    y: f32,
    t: f64,
    /// Smoothed speed in pixels per second.
    speed: f32,
}

#[derive(Default)]
pub struct Trail {
    /// Oldest first.
    nodes: VecDeque<Node>,
    /// Scratch space for the path of a frame, newest first.
    path: Vec<Node>,
}

impl Trail {
    pub fn clear(&mut self) {
        self.nodes.clear();
    }

    /// Records the pointer position of a frame. `frame` is the expected time between frames.
    pub fn push(&mut self, x: f32, y: f32, t: f64, frame: f64) {
        let mut smoothed = 0.0;
        if let Some(&last) = self.nodes.back() {
            if last.x == x && last.y == y {
                return;
            }
            // The pointer rested at the last node, so the movement started only one frame ago.
            let start = if t - last.t > frame * 2.0 { t - frame } else { last.t };
            let speed = (x - last.x).hypot(y - last.y) / (t - start).max(1e-3) as f32;
            // Whole pixels and report rates make the raw speed jitter, which would flicker.
            smoothed = speed;
            if speed > TELEPORT_SPEED {
                self.nodes.clear();
            } else if start != last.t {
                self.nodes.push_back(Node { t: start, speed, ..last });
            } else {
                smoothed = last.speed + (speed - last.speed) * 0.35;
            }
        }
        self.nodes.push_back(Node { x, y, t, speed: smoothed });
        while self.nodes.len() > MAX_POINTS {
            self.nodes.pop_front();
        }
    }

    /// Forgets nodes that can no longer influence a visible stamp.
    pub fn prune(&mut self, now: f64, persistence: f64) {
        // One expired node stays behind, because the path fades out between two nodes.
        while self.nodes.len() > 1 && now - self.nodes[1].t > persistence {
            self.nodes.pop_front();
        }
    }

    pub fn is_active(&self, now: f64, persistence: f64) -> bool {
        self.nodes.len() > 1 && self.nodes.back().is_some_and(|n| now - n.t <= persistence)
    }

    /// Pointer speed in pixels per second over the most recent step.
    pub fn speed(&self, now: f64) -> f32 {
        let n = self.nodes.len();
        if n < 2 || now - self.nodes[n - 1].t > 0.05 {
            return 0.0;
        }
        self.nodes[n - 1].speed
    }

    /// Where the pointer will probably be after `latency`. Braking and turning cancel the guess,
    /// so the blur does not shoot past a target.
    fn predict(&self, now: f64, frame: f64, amount: f32) -> Option<Node> {
        let n = self.nodes.len();
        if amount <= 0.0 || n < 3 || now - self.nodes[n - 1].t > frame * 0.5 {
            return None;
        }
        let (a, b, c) = (self.nodes[n - 3], self.nodes[n - 2], self.nodes[n - 1]);
        let velocity = |p: Node, q: Node| {
            let dt = (q.t - p.t).max(1e-3) as f32;
            ((q.x - p.x) / dt, (q.y - p.y) / dt)
        };
        let (v0, v1) = (velocity(a, b), velocity(b, c));
        let (s0, s1) = (v0.0.hypot(v0.1), v1.0.hypot(v1.1));
        if s0 < 1.0 || s1 < 1.0 {
            return None;
        }
        let straight = ((v0.0 * v1.0 + v0.1 * v1.1) / (s0 * s1)).max(0.0);
        let braking = (s1 / s0).min(1.0);
        let ahead = frame as f32 * 1.5 * amount * straight * braking * braking;
        Some(Node { x: c.x + v1.0 * ahead, y: c.y + v1.1 * ahead, ..c })
    }

    /// Fills `out` with stamps, newest first.
    pub fn stamps(&mut self, now: f64, frame: f64, p: &TrailParams, out: &mut Vec<Stamp>) {
        out.clear();
        if self.nodes.len() < 2 || p.intensity <= 0.0 {
            return;
        }
        let predicted = self.predict(now, frame, p.prediction);
        let mut path = std::mem::take(&mut self.path);
        path.clear();
        path.extend(predicted.into_iter().chain(self.nodes.iter().rev().copied()));
        // Removes the staircase of whole pixel positions. Both ends stay where they are.
        if p.smooth && p.style != BlurStyle::FrameBlend {
            for _ in 0..2 {
                let mut previous = path[0];
                for i in 1..path.len() - 1 {
                    let (current, next) = (path[i], path[i + 1]);
                    path[i].x = (previous.x + 2.0 * current.x + next.x) / 4.0;
                    path[i].y = (previous.y + 2.0 * current.y + next.y) / 4.0;
                    previous = current;
                }
            }
        }
        match p.style {
            BlurStyle::FrameBlend => frame_copies(&path, now, p, out),
            BlurStyle::Echo => {
                let every = (p.cursor_width * 0.9).max(8.0 * p.scale);
                let mut next = every;
                walk(&path, now, p, 1.0f32.max(p.spacing), |at| {
                    if at.travelled >= next {
                        next += every;
                        let alpha = 0.75 * p.intensity * at.fade.powf(1.2) * at.gate;
                        out.push(at.stamp(opaque(alpha), 0.0, p.taper * 0.5));
                    }
                    out.len() < MAX_STAMPS
                });
            }
            style => {
                let length: f32 = path.windows(2).map(|w| distance(w[0], w[1])).sum();
                let spacing = p.spacing.max(length.min(p.length) / MAX_STAMPS as f32 * 1.1);
                // The sum over a straight, fast trail reaches the density of the style.
                let unit = p.intensity / p.cursor_width;
                walk(&path, now, p, spacing, |at| {
                    let u = at.progress;
                    let stamp = match style {
                        // Softness grows quickly at first, so no hard stripes of the outline remain.
                        BlurStyle::Silk => at.stamp(
                            2.3 * unit * at.step * at.fade.powf(1.35),
                            0.78 + 0.22 * u.sqrt(),
                            p.taper,
                        ),
                        BlurStyle::Comet => {
                            let slim = 1.0 - (0.45 + 0.5 * p.taper) * u.sqrt();
                            // Smaller copies overlap less, the weight makes up for it.
                            let weight = 3.2 * unit * at.step * at.fade.powf(1.1) / slim.max(0.2);
                            Stamp { scale: slim.max(0.06), ..at.stamp(weight, 1.0, 0.0) }
                        }
                        BlurStyle::Ink => {
                            // The nib presses down in slow curves and lifts in fast strokes.
                            let pressure = 1.0 / (1.0 + at.speed / 1600.0);
                            let nib = (0.24 + 0.62 * pressure) * at.fade.powf(0.35 * p.taper);
                            let weight = 3.4 * unit * at.step * at.fade.powf(0.55) / nib.max(0.2);
                            Stamp { scale: nib.max(0.06), ..at.stamp(weight, 1.0, 0.0) }
                        }
                        BlurStyle::Mist => {
                            let spread = 0.8 + (1.7 - 0.9 * p.taper) * u;
                            // The same amount of color covers more and more area.
                            let weight = 1.9 * unit * at.step * at.fade.powf(1.1) / spread;
                            Stamp { scale: spread, ..at.stamp(weight, 1.0, 0.0) }
                        }
                        _ => at.stamp(1.9 * unit * at.step * at.fade.sqrt(), 0.0, p.taper * 0.4),
                    };
                    out.push(Stamp { weight: stamp.weight * at.gate, ..stamp });
                    out.len() < MAX_STAMPS
                });
            }
        }
        self.path = path;
    }
}

/// A point on the path behind the pointer.
struct At {
    x: f32,
    y: f32,
    /// Distance covered since the previous point.
    step: f32,
    travelled: f32,
    /// 1 at the pointer, 0 where the trail ends in space or time.
    fade: f32,
    /// 0 at the pointer, 1 at the end.
    progress: f32,
    /// Keeps slow, precise movement perfectly clean.
    gate: f32,
    /// Pixels per second at 100% scaling.
    speed: f32,
}

impl At {
    fn stamp(&self, weight: f32, soft: f32, taper: f32) -> Stamp {
        let scale = 1.0 - taper * 0.85 * self.progress;
        Stamp { x: self.x, y: self.y, scale, weight, soft, along: self.progress }
    }
}

/// The weight that makes a single copy reach the given alpha after the exponential resolve.
fn opaque(alpha: f32) -> f32 {
    -(1.0 - alpha.clamp(0.0, 0.98)).ln()
}

/// Copies of the cursor exactly where previous frames showed it.
fn frame_copies(path: &[Node], now: f64, p: &TrailParams, out: &mut Vec<Stamp>) {
    let mut travelled = 0.0;
    for w in path.windows(2) {
        travelled += distance(w[0], w[1]);
        let age = ((now - w[1].t) / p.persistence) as f32;
        if age >= 1.0 || travelled > p.length || out.len() >= MAX_STAMPS {
            return;
        }
        let alpha = 0.6 * p.intensity * (-3.0 * age.max(0.0)).exp() * (1.0 - age.max(0.0));
        let gate = smoothstep(60.0, 420.0, w[1].speed / p.scale);
        let weight = opaque(alpha) * gate;
        out.push(Stamp { x: w[1].x, y: w[1].y, scale: 1.0, weight, soft: 0.0, along: age.max(0.0) });
    }
}

/// Visits points at even distances along the path until it ends or `visit` returns false.
fn walk(path: &[Node], now: f64, p: &TrailParams, spacing: f32, mut visit: impl FnMut(At) -> bool) {
    let count = path.len();
    let mut travelled = 0.0;
    for i in 1..count {
        let (a, b) = (path[i - 1], path[i]);
        let chord = distance(a, b);
        if chord <= 0.0 {
            continue;
        }
        let (before, after) = (path[i.saturating_sub(2)], path[(i + 1).min(count - 1)]);
        let steps = (chord / spacing).ceil().max(1.0);
        let mut previous = (a.x, a.y);
        let mut half = true;
        for step in 0..steps as usize {
            // The middle of each piece stands for all of it, which needs far fewer copies than its end.
            let t = (step as f32 + 0.5) / steps;
            let at = if p.smooth { catmull_rom(before, a, b, after, t) } else { lerp(a, b, t) };
            let moved = (at.0 - previous.0).hypot(at.1 - previous.1);
            let ds = if std::mem::take(&mut half) { moved * 2.0 } else { moved };
            previous = at;
            travelled += moved;
            let age = ((now - (a.t + (b.t - a.t) * t as f64)) / p.persistence).max(0.0) as f32;
            if travelled > p.length || age >= 1.0 {
                return;
            }
            let speed = (a.speed + (b.speed - a.speed) * t) / p.scale;
            let gate = smoothstep(60.0, 420.0, speed);
            if gate <= 0.0 {
                continue;
            }
            let fade = (1.0 - age) * (1.0 - travelled / p.length);
            if !visit(At { x: at.0, y: at.1, step: ds, travelled, fade, progress: 1.0 - fade, gate, speed }) {
                return;
            }
        }
        travelled += (b.x - previous.0).hypot(b.y - previous.1);
    }
}

fn distance(a: Node, b: Node) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

fn lerp(a: Node, b: Node, t: f32) -> (f32, f32) {
    (a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

fn catmull_rom(p0: Node, p1: Node, p2: Node, p3: Node, t: f32) -> (f32, f32) {
    let axis = |a: f32, b: f32, c: f32, d: f32| {
        0.5 * (2.0 * b
            + (c - a) * t
            + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t
            + (3.0 * b - a - 3.0 * c + d) * t * t * t)
    };
    (axis(p0.x, p1.x, p2.x, p3.x), axis(p0.y, p1.y, p2.y, p3.y))
}

pub fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A value that eases towards its target at a rate independent of the frame rate.
#[derive(Clone, Copy, Debug)]
pub struct Eased {
    pub value: f32,
    pub target: f32,
}

impl Eased {
    pub fn new(value: f32) -> Self {
        Self { value, target: value }
    }

    /// Returns whether the value is still moving.
    pub fn step(&mut self, rate: f32, dt: f32) -> bool {
        self.value += (self.target - self.value) * (1.0 - (-rate * dt).exp());
        if (self.target - self.value).abs() < 0.004 {
            self.value = self.target;
        }
        self.value != self.target
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f64 = 1.0 / 144.0;

    fn params(motion: &Motion) -> TrailParams {
        TrailParams::new(motion, 1.0, 1.0, 16.0)
    }

    fn line(speed: f32, frames: usize) -> (Trail, f64) {
        let mut trail = Trail::default();
        for i in 0..frames {
            trail.push(100.0 + speed * (i as f64 * FRAME) as f32, 50.0, i as f64 * FRAME, FRAME);
        }
        (trail, (frames - 1) as f64 * FRAME)
    }

    fn total(motion: &Motion, trail: &mut Trail, now: f64) -> (f32, Vec<Stamp>) {
        let mut stamps = Vec::new();
        trail.stamps(now, FRAME, &params(motion), &mut stamps);
        (stamps.iter().map(|s| s.weight).sum(), stamps)
    }

    #[test]
    fn slow_movement_stays_clean_and_speed_adds_blur() {
        let motion = Motion::default();
        let weight = |speed| {
            let (mut trail, now) = line(speed, 40);
            total(&motion, &mut trail, now).0
        };
        assert_eq!(weight(40.0), 0.0);
        assert!(weight(3000.0) > weight(800.0) * 1.5);
    }

    #[test]
    fn every_style_fades_towards_the_end() {
        for style in BlurStyle::ALL {
            let motion = Motion { style, ..Default::default() };
            let (mut trail, now) = line(3000.0, 60);
            let (_, stamps) = total(&motion, &mut trail, now);
            assert!(stamps.len() >= 5, "{style:?}");
            let half = stamps.len() / 2;
            let sum = |s: &[Stamp]| s.iter().map(|s| s.weight).sum::<f32>();
            assert!(sum(&stamps[..half]) > sum(&stamps[half..]) * 1.5, "{style:?}");
            assert!(stamps.iter().all(|s| s.weight.is_finite() && s.scale > 0.0), "{style:?}");
        }
    }

    #[test]
    fn whole_pixel_positions_do_not_show_in_the_path() {
        let motion = Motion { prediction: 0.0, ..Default::default() };
        let mut trail = Trail::default();
        // A shallow diagonal, which rounding turns into a staircase.
        for i in 0..40 {
            let x = i as f64 * 9.0;
            trail.push(x as f32, (x * 0.07).round() as f32, i as f64 * FRAME, FRAME);
        }
        let (_, stamps) = total(&motion, &mut trail, 39.0 * FRAME);
        let error = stamps.iter().map(|s| (s.y - s.x * 0.07).abs()).fold(0.0, f32::max);
        assert!(error < 0.55, "{error}");
    }

    #[test]
    fn blur_follows_the_path_behind_the_pointer() {
        let motion = Motion { prediction: 0.0, ..Default::default() };
        let (mut trail, now) = line(2000.0, 40);
        let head = 100.0 + 2000.0 * now as f32;
        let (_, stamps) = total(&motion, &mut trail, now);
        assert!(stamps.iter().all(|s| s.x <= head + 0.01 && (s.y - 50.0).abs() < 0.01));
        assert!(stamps.iter().all(|s| head - s.x <= motion.length + 1.0));
        assert!(stamps.first().unwrap().weight > stamps.last().unwrap().weight);
    }

    #[test]
    fn density_does_not_depend_on_sampling() {
        let (mut trail, now) = line(2500.0, 40);
        let mut at = |antialiasing| total(&Motion { antialiasing, ..Default::default() }, &mut trail, now).0;
        let (low, high) = (at(Antialiasing::Off), at(Antialiasing::High));
        assert!((low / high - 1.0).abs() < 0.05, "{low} vs {high}");
    }

    #[test]
    fn ink_is_finer_and_mist_wider_along_the_way() {
        let scale = |style, speed, at: fn(&[Stamp]) -> f32| {
            let motion = Motion { style, prediction: 0.0, ..Default::default() };
            let (mut trail, now) = line(speed, 60);
            at(&total(&motion, &mut trail, now).1)
        };
        let first = |s: &[Stamp]| s[0].scale;
        let last = |s: &[Stamp]| s[s.len() - 1].scale;
        assert!(scale(BlurStyle::Ink, 4000.0, first) < scale(BlurStyle::Ink, 700.0, first) * 0.8);
        assert!(scale(BlurStyle::Mist, 2000.0, last) > scale(BlurStyle::Mist, 2000.0, first) * 1.5);
    }

    #[test]
    fn trail_ends_after_its_persistence() {
        let motion = Motion::default();
        let (mut trail, now) = line(2000.0, 20);
        let p = params(&motion);
        assert!(trail.is_active(now, p.persistence));
        let later = now + p.persistence + 0.01;
        assert!(!trail.is_active(later, p.persistence));
        assert!(total(&motion, &mut trail, later).1.is_empty());
        trail.prune(later, p.persistence);
        assert_eq!(trail.nodes.len(), 1);
    }

    #[test]
    fn rest_does_not_age_the_next_movement() {
        let motion = Motion::default();
        let mut trail = Trail::default();
        trail.push(0.0, 0.0, 0.0, FRAME);
        trail.push(20.0, 0.0, 5.0, FRAME);
        assert!(total(&motion, &mut trail, 5.0).0 > 0.0);
    }

    #[test]
    fn programmatic_jumps_leave_no_trail() {
        let mut trail = Trail::default();
        trail.push(0.0, 0.0, 0.0, FRAME);
        trail.push(2500.0, 900.0, FRAME, FRAME);
        assert!(!trail.is_active(FRAME, 1.0));
    }

    #[test]
    fn stamp_count_is_bounded() {
        let motion = Motion {
            length: 1200.0,
            persistence_ms: 600.0,
            antialiasing: Antialiasing::High,
            ..Default::default()
        };
        let (mut trail, now) = line(20_000.0, 200);
        let mut stamps = Vec::new();
        trail.stamps(now, FRAME, &TrailParams::new(&motion, 0.25, 3.0, 16.0), &mut stamps);
        assert!(stamps.len() <= MAX_STAMPS);
        let reach = stamps[0].x - stamps.last().unwrap().x;
        assert!(reach > 3000.0, "the full length has to be covered, got {reach}");
    }
}

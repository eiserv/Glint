//! Smear of the text caret, inspired by smear-cursor.nvim.
//!
//! The caret drawn by the application is already at its destination, and the front of the smear is
//! always attached to it. Behind it hangs a chain of masses, each pulled by the one before. The
//! chain stretches with the movement, bends with changes of direction and snaps back at rest.

use crate::config::Caret;
use crate::motion::smoothstep;

const LINKS: usize = 9;
/// Points of the finished outline.
pub const RIBBON_POINTS: usize = 28;
/// Integration step in seconds, small enough for the stiffest setting.
const STEP: f32 = 0.0005;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    fn center(self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
}

/// A cross section of the smear.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RibbonPoint {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    /// 0 at the caret, 1 at the tip.
    pub u: f32,
}

#[derive(Clone, Copy, Debug, Default)]
struct Mass {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
}

#[derive(Default)]
pub struct Smear {
    /// The first mass is pinned to the caret.
    chain: [Mass; LINKS],
    target: Option<Rect>,
    moving: bool,
}

impl Smear {
    pub fn reset(&mut self) {
        self.target = None;
        self.moving = false;
    }

    pub fn is_moving(&self) -> bool {
        self.moving
    }

    /// Places the caret without an animation, for example after focus moved to another window.
    pub fn snap(&mut self, rect: Rect) {
        let (x, y) = rect.center();
        self.chain = [Mass { x, y, ..Default::default() }; LINKS];
        self.target = Some(rect);
        self.moving = false;
    }

    /// Animates to a new caret rectangle.
    pub fn move_to(&mut self, rect: Rect, caret: &Caret) {
        let Some(old) = self.target else { return self.snap(rect) };
        let (dx, dy) = (rect.x - old.x, rect.y - old.y);
        if dx.abs() < 1.0 && dy.abs() < 1.0 {
            // Resizing in place, for example when the font size changes, is not a movement.
            if !self.moving {
                self.snap(rect);
            }
            return;
        }
        let same_line = dy.abs() < rect.h * 0.5;
        if !caret.while_typing && same_line && dx.abs() < rect.h * 1.5 {
            return self.snap(rect);
        }
        (self.chain[0].x, self.chain[0].y) = rect.center();
        self.target = Some(rect);
        self.moving = true;
    }

    /// Advances the simulation.
    pub fn step(&mut self, dt: f32, caret: &Caret, speed: f32) {
        if !self.moving {
            return;
        }
        // Time the tip needs to follow, spread over all links.
        let lag = (0.30 - 0.22 * caret.stiffness) * (0.45 + 0.85 * caret.trail) / speed;
        let damping = 1.0 - 0.5 * caret.elasticity;
        let omega = 2.0 * damping * (LINKS - 1) as f32 / lag;
        let steps = (dt / STEP).ceil().max(1.0);
        let h = dt / steps;
        for _ in 0..steps as usize {
            for i in 1..LINKS {
                let pull = self.chain[i - 1];
                let m = &mut self.chain[i];
                m.vx += (omega * omega * (pull.x - m.x) - 2.0 * damping * omega * m.vx) * h;
                m.vy += (omega * omega * (pull.y - m.y) - 2.0 * damping * omega * m.vy) * h;
                m.x += m.vx * h;
                m.y += m.vy * h;
            }
        }
        let head = self.chain[0];
        let at_rest = |m: &Mass| (m.x - head.x).hypot(m.y - head.y) < 0.4 && m.vx.hypot(m.vy) < 20.0;
        if self.chain.iter().all(at_rest) {
            if let Some(rect) = self.target {
                self.snap(rect);
            }
        }
    }

    /// Writes the outline from the caret to the tip and returns its strength, from 0 to 1.
    pub fn ribbon(&self, out: &mut Vec<RibbonPoint>) -> f32 {
        out.clear();
        let Some(rect) = self.target.filter(|_| self.moving) else { return 0.0 };
        let node = |i: isize| self.chain[i.clamp(0, LINKS as isize - 1) as usize];
        let mut length = 0.0;
        for n in 0..RIBBON_POINTS {
            let t = n as f32 / (RIBBON_POINTS - 1) as f32 * (LINKS - 1) as f32;
            let i = (t as usize).min(LINKS - 2) as isize;
            let (a, b, c, d) = (node(i - 1), node(i), node(i + 1), node(i + 2));
            let f = t - i as f32;
            let curve = |a: f32, b: f32, c: f32, d: f32| {
                0.5 * (2.0 * b
                    + (c - a) * f
                    + (2.0 * a - 5.0 * b + 4.0 * c - d) * f * f
                    + (3.0 * b - a - 3.0 * c + d) * f * f * f)
            };
            let (x, y) = (curve(a.x, b.x, c.x, d.x), curve(a.y, b.y, c.y, d.y));
            if let Some(last) = out.last() {
                length += (x - last.x).hypot(y - last.y);
            }
            // Holds the distance until the total is known.
            out.push(RibbonPoint { x, y, radius: 0.0, u: length });
        }
        if length < 0.5 {
            out.clear();
            return 0.0;
        }
        // A stretched body gets thinner, as if its volume stayed the same.
        let thin = 1.0 / (1.0 + length / (rect.h.max(1.0) * 22.0));
        for i in 0..RIBBON_POINTS {
            let (a, b) = (out[i.saturating_sub(1)], out[(i + 1).min(RIBBON_POINTS - 1)]);
            let (tx, ty) = (b.x - a.x, b.y - a.y);
            let norm = tx.hypot(ty).max(1e-3);
            // The caret is tall and thin, so its silhouette depends on the direction of travel.
            // Vertical movement gets a minimum, a hairline would not be visible.
            let side = (tx.abs() / norm * rect.h + ty.abs() / norm * rect.w) / 2.0;
            let side = side.max(rect.h * 0.15);
            let p = &mut out[i];
            p.u /= length;
            // At the caret itself the full height remains, so both always look connected.
            let slim = 1.0 + (thin - 1.0) * p.u.sqrt();
            p.radius = (side * slim * (1.0 - p.u).powf(0.85)).max(0.3);
        }
        // The first and the last pixels of a movement fade instead of flashing up.
        smoothstep(0.0, 5.0, length)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32) -> Rect {
        Rect { x, y, w: 2.0, h: 20.0 }
    }

    fn settle(smear: &mut Smear, caret: &Caret) -> f32 {
        let mut time = 0.0;
        while smear.is_moving() {
            smear.step(1.0 / 144.0, caret, 1.0);
            time += 1.0 / 144.0;
            assert!(time < 2.0, "the animation has to end");
        }
        time
    }

    #[test]
    fn the_smear_is_attached_to_the_caret_and_tapers() {
        let (mut smear, caret, mut ribbon) = (Smear::default(), Caret::default(), Vec::new());
        smear.move_to(rect(10.0, 10.0), &caret);
        assert!(!smear.is_moving(), "the first position is not a movement");
        smear.move_to(rect(310.0, 10.0), &caret);
        for _ in 0..6 {
            smear.step(1.0 / 144.0, &caret, 1.0);
            assert!(smear.ribbon(&mut ribbon) > 0.0);
            assert_eq!((ribbon[0].x, ribbon[0].y), (311.0, 20.0), "no gap to the caret");
            assert!(ribbon.windows(2).all(|w| w[1].radius <= w[0].radius && w[1].u >= w[0].u));
        }
        assert!(ribbon.last().unwrap().x < 260.0, "the tip lags behind");
        assert!((0.05..0.6).contains(&settle(&mut smear, &caret)));
    }

    #[test]
    fn typing_leaves_a_connected_trail() {
        let (mut smear, caret, mut ribbon) = (Smear::default(), Caret::default(), Vec::new());
        smear.snap(rect(0.0, 0.0));
        for i in 1..=8 {
            smear.move_to(rect(i as f32 * 8.0, 0.0), &caret);
            for _ in 0..13 {
                smear.step(1.0 / 144.0, &caret, 1.0);
            }
        }
        smear.move_to(rect(72.0, 0.0), &caret);
        smear.ribbon(&mut ribbon);
        let length = ribbon[0].x - ribbon.last().unwrap().x;
        assert!((8.0..60.0).contains(&length), "{length}");
    }

    #[test]
    fn a_change_of_direction_bends_the_trail() {
        let (mut smear, caret, mut ribbon) = (Smear::default(), Caret::default(), Vec::new());
        smear.snap(rect(0.0, 0.0));
        smear.move_to(rect(200.0, 0.0), &caret);
        (0..5).for_each(|_| smear.step(1.0 / 144.0, &caret, 1.0));
        smear.move_to(rect(200.0, 120.0), &caret);
        (0..3).for_each(|_| smear.step(1.0 / 144.0, &caret, 1.0));
        smear.ribbon(&mut ribbon);
        let (a, b) = (ribbon[0], *ribbon.last().unwrap());
        // Distance of the points from the straight line between both ends.
        let off = |p: &RibbonPoint| {
            ((b.x - a.x) * (a.y - p.y) - (a.x - p.x) * (b.y - a.y)).abs() / (b.x - a.x).hypot(b.y - a.y)
        };
        assert!(ribbon.iter().map(off).fold(0.0, f32::max) > 8.0);
    }

    #[test]
    fn extreme_settings_stay_stable() {
        for (stiffness, trail, elasticity, speed) in
            [(1.0, 0.0, 1.0, 3.0), (0.0, 1.0, 1.0, 0.25), (1.0, 0.0, 0.0, 3.0)]
        {
            let caret = Caret { stiffness, trail, elasticity, ..Default::default() };
            let mut smear = Smear::default();
            smear.snap(rect(0.0, 0.0));
            smear.move_to(rect(2000.0, 900.0), &caret);
            for _ in 0..400 {
                smear.step(0.05, &caret, speed);
                assert!(smear.chain.iter().all(|m| m.x.abs() < 5000.0 && m.y.abs() < 5000.0));
            }
            assert!(!smear.is_moving());
        }
    }

    #[test]
    fn typing_can_be_excluded() {
        let caret = Caret { while_typing: false, ..Default::default() };
        let mut smear = Smear::default();
        smear.snap(rect(10.0, 10.0));
        smear.move_to(rect(19.0, 10.0), &caret);
        assert!(!smear.is_moving());
        smear.move_to(rect(19.0, 34.0), &caret);
        assert!(smear.is_moving());
    }
}

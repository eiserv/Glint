//! Detects the back and forth movement people make when they lost their pointer.

use std::collections::VecDeque;

const WINDOW: f64 = 0.65;

#[derive(Default)]
pub struct ShakeDetector {
    extreme: Option<(f32, f32)>,
    last: (f32, f32),
    direction: f32,
    reversals: VecDeque<f64>,
}

impl ShakeDetector {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Feeds a pointer position and returns whether the pointer is being shaken.
    pub fn push(&mut self, x: f32, y: f32, t: f64, scale: f32, sensitivity: f32) -> bool {
        let travel = (90.0 - 50.0 * sensitivity) * scale;
        let needed = if sensitivity > 0.66 {
            4
        } else if sensitivity > 0.33 {
            5
        } else {
            6
        };
        let Some(start) = self.extreme else {
            self.extreme = Some((x, y));
            self.last = (x, y);
            return false;
        };
        let step = x - self.last.0;
        if step != 0.0 && step.signum() != self.direction {
            let (dx, dy) = (self.last.0 - start.0, self.last.1 - start.1);
            // Mostly horizontal, because scanning text or drawing produces vertical turns too.
            if dx.abs() >= travel && dx.abs() > dy.abs() * 1.2 {
                self.reversals.push_back(t);
            }
            self.extreme = Some(self.last);
            self.direction = step.signum();
        }
        self.last = (x, y);
        while self.reversals.front().is_some_and(|r| t - r > WINDOW) {
            self.reversals.pop_front();
        }
        self.reversals.len() >= needed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(amplitude: f32, hz: f32) -> bool {
        let mut detector = ShakeDetector::default();
        (0..200).any(|i| {
            let t = i as f64 / 144.0;
            let x = amplitude * (t as f32 * hz * std::f32::consts::TAU).sin();
            detector.push(500.0 + x, 300.0, t, 1.0, 0.5)
        })
    }

    #[test]
    fn only_wide_and_quick_shaking_counts() {
        assert!(run(120.0, 5.0));
        assert!(!run(120.0, 1.5));
        assert!(!run(10.0, 8.0));
    }
}

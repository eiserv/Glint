//! Decides when the keep awake mode has to act. Times are ticks in milliseconds that wrap around, as
//! Windows counts them.

use crate::config::Awake;

/// Windows may note input a little after it was sent.
const TOLERANCE: i32 = 250;

#[derive(Default)]
pub struct Schedule {
    /// When Glint itself acted last.
    acted: Option<u32>,
}

impl Schedule {
    /// Remembers an attempt, no matter whether Windows accepted it.
    pub fn acted(&mut self, now: u32) {
        self.acted = Some(now);
    }

    /// Whether the latest input came from somebody else.
    pub fn is_foreign(&self, last_input: u32) -> bool {
        self.acted.is_none_or(|t| last_input.wrapping_sub(t) as i32 > TOLERANCE)
    }

    /// Milliseconds until the next action, 0 when it is due. Any input of the user starts the long
    /// wait again, own input only the short one.
    pub fn due_in(&self, now: u32, last_input: u32, settings: &Awake) -> u32 {
        let (from, wait) = match self.acted {
            Some(t) if !self.is_foreign(last_input) => (t, settings.interval_s),
            _ => (last_input, settings.after_s),
        };
        (wait * 1000).saturating_sub(now.wrapping_sub(from))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTINGS: Awake =
        Awake { enabled: true, after_s: 120, interval_s: 60, move_pointer: true, click: false };

    #[test]
    fn waits_for_the_user_to_leave() {
        let schedule = Schedule::default();
        assert_eq!(schedule.due_in(50_000, 40_000, &SETTINGS), 110_000);
        assert_eq!(schedule.due_in(160_000, 40_000, &SETTINGS), 0);
    }

    #[test]
    fn repeats_until_the_user_returns() {
        let mut schedule = Schedule::default();
        schedule.acted(200_000);
        // Own input is noted slightly before or after the action.
        for noted in [199_990, 200_015] {
            assert_eq!(schedule.due_in(210_000, noted, &SETTINGS), 50_000);
        }
        assert_eq!(schedule.due_in(210_000, 209_000, &SETTINGS), 119_000);
    }

    #[test]
    fn rejected_input_does_not_cause_a_rush() {
        let mut schedule = Schedule::default();
        schedule.acted(200_000);
        // Windows still reports the input from long ago.
        assert_eq!(schedule.due_in(200_001, 1_000, &SETTINGS), 59_999);
    }

    #[test]
    fn survives_the_overflow_of_the_tick_counter() {
        let schedule = Schedule::default();
        assert_eq!(schedule.due_in(5_000, u32::MAX - 4_999, &SETTINGS), 110_000);
    }
}

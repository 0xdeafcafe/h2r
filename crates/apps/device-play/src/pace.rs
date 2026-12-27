//! How often a game on a device sends a picture of itself. Each is work for
//! the device: its frame is read back, made smaller and packed. The game
//! comes first, so where its own frames take longer for it, fewer come.

use std::time::Duration;

/// Fifteen a second, and one a second.
pub const OFTEN: Duration = Duration::from_micros(66_667);
pub const SELDOM: Duration = Duration::from_secs(1);
/// The first few: what the game does with hardly a picture is heard before
/// more are asked for.
const FIRST: Duration = Duration::from_millis(500);
/// Its frames take this much longer than they could.
const SUFFERS: f32 = 1.15;
/// Seconds of a slow game with hardly a picture, after which it is not the
/// pictures that make it slow.
const NOT_THEM: u32 = 5;

/// Takes the game's frame times, one each second, and says how long to leave
/// it alone between two pictures.
#[derive(Clone, Debug)]
pub struct Pace {
    rest: Duration,
    /// The shortest its frames took, in milliseconds.
    best: Option<f32>,
    /// It suffered once: from then on the way back is slower.
    careful: bool,
    slow: u32,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            rest: FIRST,
            best: None,
            careful: false,
            slow: 0,
        }
    }
}

impl Pace {
    /// A second went by in which each frame took `ms`.
    pub fn heard(&mut self, ms: f32) {
        let best = self.best.map_or(ms, |best| best.min(ms));
        self.best = Some(best);
        if ms <= best * SUFFERS {
            self.slow = 0;
            let less = if self.careful { 0.9 } else { 0.6 };
            self.rest = self.rest.mul_f32(less).max(OFTEN);
            return;
        }
        self.careful = true;
        if self.rest < SELDOM {
            self.rest = (self.rest * 2).min(SELDOM);
            return;
        }
        self.slow += 1;
        if self.slow == NOT_THEM {
            // It is the place the game is in: that is how fast it goes now.
            self.slow = 0;
            self.best = Some(ms);
        }
    }

    /// From one picture's start to the next one's.
    pub fn rest(&self) -> Duration {
        self.rest
    }

    /// Fewer come than could, for the game's sake.
    pub fn holds(&self) -> bool {
        self.careful && self.rest > OFTEN
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seconds(pace: &mut Pace, n: usize, ms: f32) {
        (0..n).for_each(|_| pace.heard(ms));
    }

    #[test]
    fn a_game_that_does_not_mind_soon_sends_fifteen_a_second() {
        let mut pace = Pace::default();
        assert_eq!((pace.rest(), pace.holds()), (FIRST, false));
        seconds(&mut pace, 4, 16.7);
        assert_eq!((pace.rest(), pace.holds()), (OFTEN, false));
        seconds(&mut pace, 9, 17.4);
        assert_eq!(pace.rest(), OFTEN, "a little is nothing");
    }

    #[test]
    fn a_game_that_suffers_sends_fewer_and_more_again_later() {
        let mut pace = Pace::default();
        seconds(&mut pace, 5, 16.7);
        pace.heard(24.0);
        assert_eq!((pace.rest(), pace.holds()), (OFTEN * 2, true));
        pace.heard(24.0);
        assert_eq!(pace.rest(), OFTEN * 4);
        pace.heard(16.7);
        assert!(pace.rest() > OFTEN * 3, "not all at once");
        seconds(&mut pace, 20, 16.7);
        assert_eq!((pace.rest(), pace.holds()), (OFTEN, false));
        seconds(&mut pace, 9, 60.0);
        assert_eq!(pace.rest(), SELDOM, "and never none");
    }

    #[test]
    fn a_place_that_is_slow_by_itself_does_not_end_the_picture() {
        let mut pace = Pace::default();
        seconds(&mut pace, 5, 16.7);
        seconds(&mut pace, 4 + NOT_THEM as usize, 33.3);
        assert_eq!(pace.rest(), SELDOM);
        seconds(&mut pace, 30, 33.3);
        assert_eq!((pace.rest(), pace.holds()), (OFTEN, false));
    }
}

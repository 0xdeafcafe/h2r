//! How large the level is drawn while the camera moves: smaller where the
//! whole of it holds up the screen, and at the pane's own pixels again as
//! soon as the camera rests. The camera itself never waits.
//!
//! ```text
//!  frames of a move come late ─> a step smaller ─> no sooner? ─> back, and left alone
//!  the camera rests ─> every pixel
//! ```

use std::time::{Duration, Instant};

/// The sides drawn, of the pane's.
const STEPS: [f32; 3] = [1.0, 0.75, 0.5];
/// A move whose frames come further apart than this on average is held up: a
/// 60 Hz screen has one every 16.7 ms.
const LATE: Duration = Duration::from_millis(20);
/// How many frames say how a step does.
const FRAMES: u32 = 12;
/// One slow frame is no slow move: no gap counts for more.
const LONGEST: Duration = Duration::from_millis(100);
/// The camera rests once it has not moved for this long.
const REST: Duration = Duration::from_millis(150);
/// How long a step is remembered from one move to the next, and how long a
/// step that did not help is not tried again.
const REMEMBER: Duration = Duration::from_secs(30);

#[derive(Debug, Default)]
pub(super) struct Pace {
    step: usize,
    /// When the camera last moved, and when the last frame was asked for.
    moved: Option<Instant>,
    asked: Option<Instant>,
    /// The frames of this move at this step, and the time they took.
    frames: u32,
    time: Duration,
    /// How far apart they were a step larger.
    before: Option<Duration>,
    /// When `step` was last found to be needed.
    needed: Option<Instant>,
    /// What holds the frames up is not the size of the picture.
    useless: Option<Instant>,
}

impl Pace {
    /// The side to draw the frame of `now` at, of the pane's. `moves` says
    /// that its camera is another than the last one's.
    pub fn side(&mut self, moves: bool, now: Instant) -> f32 {
        let since = |t: Option<Instant>| t.map(|t| now.saturating_duration_since(t));
        let moving = since(self.moved).is_some_and(|by| by < REST);
        let gap = since(self.asked.replace(now));
        if moves {
            self.moved = Some(now);
        } else if !moving {
            (self.frames, self.time, self.before) = (0, Duration::ZERO, None);
            return 1.0;
        }
        if !moving {
            // A move begins as the last one ended.
            if since(self.needed).is_none_or(|by| by > REMEMBER) {
                self.step = 0;
            }
            return STEPS[self.step];
        }
        if let Some(gap) = gap {
            self.frames += 1;
            self.time += gap.min(LONGEST);
        }
        if self.frames >= FRAMES {
            self.judge(self.time / self.frames, now);
            (self.frames, self.time) = (0, Duration::ZERO);
        }
        STEPS[self.step]
    }

    fn judge(&mut self, apart: Duration, now: Instant) {
        if let Some(before) = self.before.take()
            && apart * 10 > before * 9
        {
            // The larger one was as quick.
            self.step -= 1;
            self.useless = Some(now);
            return;
        }
        let useless = self.useless.is_some_and(|t| now.saturating_duration_since(t) < REMEMBER);
        if apart > LATE && !useless && self.step + 1 < STEPS.len() {
            self.step += 1;
            self.before = Some(apart);
            self.needed = Some(now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Flies `n` frames, each `apart(side)` after the last. Returns the side
    /// of the last one.
    fn fly(pace: &mut Pace, now: &mut Instant, n: u32, apart: impl Fn(f32) -> u64) -> f32 {
        let mut side = 1.0;
        for _ in 0..n {
            side = pace.side(true, *now);
            *now += Duration::from_millis(apart(side));
        }
        side
    }

    #[test]
    fn a_heavy_level_is_drawn_smaller_while_it_moves_and_whole_at_rest() {
        let (mut pace, mut now) = (Pace::default(), Instant::now());
        // The time goes by the pixels: 40 ms for all of them.
        let heavy = |side: f32| (40.0 * side * side) as u64;
        assert_eq!(fly(&mut pace, &mut now, 5, heavy), 1.0, "a few late frames are none");
        assert_eq!(fly(&mut pace, &mut now, 60, heavy), 0.5);
        assert_eq!(pace.side(false, now), 0.5, "between two moves");
        now += REST * 2;
        assert_eq!(pace.side(false, now), 1.0);
        now += Duration::from_secs(1);
        assert_eq!(pace.side(true, now), 0.5, "the next move begins as this one ended");
        now += REMEMBER * 2;
        pace.side(false, now);
        assert_eq!(pace.side(true, now), 1.0);
    }

    #[test]
    fn a_level_that_keeps_up_or_is_not_helped_is_drawn_whole() {
        let (mut pace, mut now) = (Pace::default(), Instant::now());
        assert_eq!(fly(&mut pace, &mut now, 600, |_| 16), 1.0);
        // Something else takes the time.
        assert_eq!(fly(&mut pace, &mut now, 60, |_| 50), 1.0);
        // One slow frame among many.
        let mut other = Pace::default();
        fly(&mut other, &mut now, 30, |_| 8);
        now += Duration::from_millis(100);
        assert_eq!(fly(&mut other, &mut now, 30, |_| 8), 1.0);
    }
}

//! When he makes a sound, and how much of one: a soft swell as somebody deals
//! with him or he flies to another place. He is silent while he only hangs
//! there.

/// A part of the sound he flies with, in and out again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swell {
    /// 0 to 1 of the sound as the game has it.
    pub loud: f32,
    pub seconds: f32,
}

/// He is pressed, or begins to talk.
pub const CALLED: Swell = Swell { loud: 0.34, seconds: 1.5 };
/// He goes to another place on the page.
pub const FLIES: Swell = Swell { loud: 0.30, seconds: 1.7 };
/// The pointer comes to him.
pub const MET: Swell = Swell { loud: 0.16, seconds: 0.9 };

/// A move of his place this far, in points, is a flight. A window being
/// sized moves it by less a frame.
const FAR: f32 = 80.0;
/// The least time between two of one loudness, in seconds.
const REST: f32 = 1.8;
/// The least time after any before the pointer alone makes one.
const REST_MET: f32 = 6.0;

/// How things are with him in one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moment {
    /// Where he belongs.
    pub home: [f32; 2],
    /// The pointer is on him.
    pub met: bool,
    /// His box is open.
    pub talks: bool,
}

/// What he sounded like last.
#[derive(Debug, Default)]
pub struct Sound {
    was: Option<Moment>,
    last: f32,
    rest: f32,
}

impl Sound {
    /// `dt` later things are as `now` says: the swell to play, if any.
    pub fn step(&mut self, dt: f32, now: Moment) -> Option<Swell> {
        // One who has just come was not talking before.
        let was = self.was.replace(now).unwrap_or(Moment { talks: false, met: false, ..now });
        self.rest += dt;
        let far = (now.home[0] - was.home[0]).hypot(now.home[1] - was.home[1]) > FAR;
        let swell = if now.talks && !was.talks {
            CALLED
        } else if far {
            FLIES
        } else if now.met && !was.met && self.rest > REST_MET {
            MET
        } else {
            return None;
        };
        if self.rest < REST && swell.loud <= self.last {
            return None;
        }
        (self.last, self.rest) = (swell.loud, 0.0);
        Some(swell)
    }

    /// He was sent away.
    pub fn gone(&mut self) {
        self.was = None;
    }
}

impl Swell {
    /// How loud it is `t` of the way through, 0 to 1.
    pub fn at(&self, t: f32) -> f32 {
        let soft = |t: f32| {
            let t = t.clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        self.loud * soft(t / 0.22) * soft((1.0 - t) / 0.55)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f32 = 1.0 / 60.0;
    const HOME: Moment = Moment { home: [900.0, 600.0], met: false, talks: false };

    /// The swells of `seconds` of `now`.
    fn run(sound: &mut Sound, now: Moment, seconds: f32) -> Vec<Swell> {
        (0..(seconds / FRAME) as usize).filter_map(|_| sound.step(FRAME, now)).collect()
    }

    #[test]
    fn he_is_silent_while_he_hangs_there() {
        assert!(run(&mut Sound::default(), HOME, 600.0).is_empty());
    }

    #[test]
    fn a_press_a_flight_and_the_pointer_each_sound_once() {
        let mut s = Sound::default();
        run(&mut s, HOME, 10.0);
        assert_eq!(run(&mut s, Moment { met: true, ..HOME }, 10.0), [MET]);
        // Pressed at once after the pointer came: the louder one still comes.
        let talks = Moment { met: true, talks: true, ..HOME };
        assert_eq!(run(&mut s, talks, 10.0), [CALLED]);
        assert_eq!(run(&mut s, Moment { home: [200.0, 600.0], ..talks }, 10.0), [FLIES]);
    }

    #[test]
    fn a_pointer_that_goes_to_and_fro_is_not_answered_each_time() {
        let mut s = Sound::default();
        run(&mut s, HOME, 10.0);
        let mut all = 0;
        for n in 0..40 {
            all += run(&mut s, Moment { met: n % 2 == 0, ..HOME }, 0.25).len();
        }
        assert!(all <= 2, "{all} in ten seconds");
    }

    #[test]
    fn a_window_being_sized_is_no_flight() {
        let mut s = Sound::default();
        for n in 0..300 {
            let home = [900.0 - n as f32 * 2.0, 600.0];
            assert_eq!(s.step(FRAME, Moment { home, ..HOME }), None);
        }
    }

    #[test]
    fn called_back_he_sounds_and_a_swell_begins_and_ends_at_nothing() {
        let mut s = Sound::default();
        let talks = Moment { talks: true, ..HOME };
        assert_eq!(run(&mut s, talks, 5.0), [CALLED]);
        s.gone();
        assert_eq!(run(&mut s, talks, 5.0), [CALLED]);
        assert_eq!([CALLED.at(0.0), CALLED.at(1.0)], [0.0; 2]);
        assert!((CALLED.at(0.4) - CALLED.loud).abs() < 1e-6);
    }
}

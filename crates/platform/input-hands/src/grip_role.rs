//! What a grip squeeze is for (docs/platform/input/input.md, "Grips"): a
//! grab when the hand was within reach of something it can grab at the
//! press, otherwise the game's trigger (fire, grenade, the left weapon).
//! The decision is made once per squeeze, at the press, and kept until the
//! release: a squeeze that began as a grab never fires, and one that began
//! as a fire never grabs, however the hand moves. [`Squeeze::decide`] is
//! the one function; the pad output and every grab path ask the headset's
//! copy of it (`Headset::grabs`, `Headset::set_near`).

/// A hand's squeeze.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Squeeze {
    /// Not squeezing.
    #[default]
    Open,
    /// Began within reach of a grab target: the grab paths see the grip,
    /// the game's trigger does not.
    Grab,
    /// Began out of reach: the game's trigger, the grab paths do not see it.
    Act,
}

/// The analog level a squeeze starts at, 0 to 1 (below the pressed bit's
/// 0.6, so a fire or a grab decides as early as the trigger moves).
pub const PRESS: f32 = 0.1;
/// The analog level below which a squeeze ends (hysteresis under [`PRESS`]).
pub const LET_GO: f32 = 0.05;

impl Squeeze {
    /// The squeeze after one sample: `bit` is the grip's pressed bit,
    /// `analog` its 0 to 1 level, `near` whether the hand is within reach
    /// of something it can grab. `near` counts only at the press.
    pub fn decide(self, bit: bool, analog: f32, near: bool) -> Squeeze {
        let level = if self == Squeeze::Open { PRESS } else { LET_GO };
        if !(bit || analog > level) {
            return Squeeze::Open;
        }
        match self {
            Squeeze::Open if near => Squeeze::Grab,
            Squeeze::Open => Squeeze::Act,
            kept => kept,
        }
    }

    /// The grab paths read this squeeze as the grip.
    pub fn grabs(self) -> bool {
        self == Squeeze::Grab
    }

    /// The game's trigger reads this squeeze.
    pub fn acts(self) -> bool {
        self == Squeeze::Act
    }
}

/// The two hands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hand {
    Left,
    Right,
}

impl Hand {
    pub(crate) fn index(self) -> usize {
        self as usize
    }
}

/// Who says a hand is within reach.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// A weapon the retail pickup marked (left hand, `hand_interact`).
    Pickup,
    /// A shield item (left hand).
    Shield,
    /// A Grunt to carry (right hand).
    Grunt,
}

pub(crate) const SOURCES: usize = 3;

impl Source {
    pub(crate) fn index(self) -> usize {
        self as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A hand's squeeze fed samples `(analog, near)`; the bit follows 0.6.
    fn run(steps: &[(f32, bool)]) -> Vec<Squeeze> {
        let mut s = Squeeze::Open;
        steps
            .iter()
            .map(|&(a, near)| {
                s = s.decide(a >= 0.6, a, near);
                s
            })
            .collect()
    }

    #[test]
    fn a_squeeze_in_reach_grabs_and_never_acts() {
        let r = run(&[(0.0, true), (0.3, true), (1.0, true), (1.0, false)]);
        assert_eq!(r, [Squeeze::Open, Squeeze::Grab, Squeeze::Grab, Squeeze::Grab]);
        assert!(r.iter().all(|s| !s.acts()));
    }

    #[test]
    fn a_squeeze_away_acts() {
        let r = run(&[(0.0, false), (0.5, false), (1.0, false)]);
        assert_eq!(r, [Squeeze::Open, Squeeze::Act, Squeeze::Act]);
    }

    #[test]
    fn walking_into_reach_mid_squeeze_keeps_acting() {
        let r = run(&[(0.5, false), (1.0, true), (1.0, true)]);
        assert!(r.iter().all(|s| s.acts() && !s.grabs()));
    }

    #[test]
    fn a_release_resets_and_the_next_squeeze_decides_again() {
        let r = run(&[(1.0, true), (0.0, false), (1.0, false), (0.0, true), (1.0, true)]);
        assert_eq!(r, [Squeeze::Grab, Squeeze::Open, Squeeze::Act, Squeeze::Open, Squeeze::Grab]);
    }

    #[test]
    fn easing_off_between_the_two_levels_stays_one_squeeze() {
        let r = run(&[(0.5, false), (0.07, true), (0.5, true)]);
        assert!(r.iter().all(|s| s.acts()), "{r:?}");
    }
}

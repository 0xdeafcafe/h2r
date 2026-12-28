//! Whether a thing keeps to the ground as it is moved, and to its slope.

use crate::V3;

/// What a move does about the ground under it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Footing {
    pub ground: bool,
    /// Turned to the slope it stands on. Only what is on the ground is.
    pub slope: bool,
}

impl Footing {
    /// What it stands on is matched.
    pub fn matches(self) -> bool {
        self.ground && self.slope
    }

    /// The key that puts it on the ground, or lets it off.
    pub fn press_ground(&mut self) {
        self.ground = !self.ground;
    }

    /// The key that turns it to the slope, or stands it up again. One in the
    /// air goes to the ground for it.
    pub fn press_slope(&mut self) {
        self.slope = !self.matches();
        self.ground |= self.slope;
    }

    /// Whether going from `was` to this leaves something to take back: a
    /// height or a tilt the ground gave.
    pub fn lets_go_of(self, was: Self) -> bool {
        (was.ground && !self.ground) || (was.matches() && !self.matches())
    }
}

/// How steep the ground is there, degrees from level.
pub fn steepness(normal: V3) -> f32 {
    let long = normal.iter().map(|v| v * v).sum::<f32>().sqrt();
    if long < 1e-6 { 0.0 } else { (normal[2] / long).clamp(-1.0, 1.0).acos().to_degrees() }
}

/// The chip on the ground's own arrow: how steep it is, and whether what
/// stands there is turned to it.
pub fn slope(normal: V3, matched: bool) -> (String, String) {
    let words = if matched { "slope, matched" } else { "slope" };
    (format!("{:.0}°", steepness(normal)), words.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slope_key_takes_a_thing_to_the_ground_for_it() {
        let mut on = Footing::default();
        on.press_slope();
        assert_eq!(on, Footing { ground: true, slope: true });
        on.press_slope();
        assert_eq!(on, Footing { ground: true, slope: false }, "it stands up where it is");
        on.press_slope();
        on.press_ground();
        assert!(!on.matches(), "one in the air is turned to nothing");
        on.press_slope();
        assert!(on.matches(), "and the key means what it says there");
    }

    #[test]
    fn only_what_the_ground_gave_is_taken_back() {
        let (off, ground, both) = (Footing::default(), Footing { ground: true, slope: false }, Footing { ground: true, slope: true });
        assert!(off.lets_go_of(ground) && ground.lets_go_of(both) && off.lets_go_of(both));
        assert!(!ground.lets_go_of(off) && !both.lets_go_of(ground) && !both.lets_go_of(both));
    }

    #[test]
    fn a_slope_reads_as_drawn() {
        let r = 13f32.to_radians();
        assert_eq!(slope([r.sin(), 0.0, r.cos()], true), ("13°".into(), "slope, matched".into()));
        assert_eq!(slope([0.0, 0.0, 2.0], false), ("0°".into(), "slope".into()));
        assert_eq!(steepness([0.0; 3]), 0.0);
    }
}

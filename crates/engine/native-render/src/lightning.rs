//! When lightning strikes, and how bright it is from one moment to the next
//! (docs/engine/native-render/post/weather.md, "Lightning").
//!
//! A strike is worked out from the clock and a seed and nothing is kept, so
//! everyone in a game, whose clock is the same tick, sees the same one. The
//! rule is the sky document's own (`sky_edit::Sky::strikes`): each second has
//! one strike or none, thrown by a hash of the second.

/// Sound goes so many world units a second: 343 metres.
pub const SOUND: f32 = 112.5;
/// How long a strike is seen, in seconds, and how long one is when flashes are
/// softened.
pub const LASTS: f64 = 0.6;
pub const SOFT_LASTS: f64 = 1.4;
/// How bright a softened strike is of a plain one.
pub const SOFT: f32 = 0.25;
/// The most strikes seen at once: a softened one is still going when the
/// second after the next begins.
pub const AT_ONCE: usize = 3;

/// How often it strikes, and how.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Storm {
    /// Strikes a minute: 60 at most.
    pub often: f32,
    /// How bright one is, of full daylight.
    pub strength: f32,
    /// How far off they are, in world units.
    pub near: f32,
    pub far: f32,
    pub seed: u32,
}

/// One strike.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Strike {
    /// Seconds into play.
    pub at: f64,
    /// Its azimuth in radians and how far off it is, seen from anywhere.
    pub azimuth: f32,
    pub distance: f32,
    pub strength: f32,
    /// What its bolt's shape and its flicker are thrown by.
    pub shape: u32,
}

/// `forge_shapes::noise::hash`, which the document's strikes are thrown by.
fn hash(seed: u32, x: i32, y: i32, z: i32) -> u32 {
    let mut h = seed ^ 0x9e37_79b9;
    for v in [x as u32, y as u32, z as u32] {
        h = (h ^ v).wrapping_mul(0x85eb_ca6b);
        h ^= h >> 15;
        h = h.wrapping_mul(0xc2b2_ae35);
        h ^= h >> 13;
    }
    h
}

fn unit(h: u32) -> f32 {
    (h >> 8) as f32 / 16_777_216.0
}

impl Storm {
    /// Whether it can strike at all.
    pub fn usable(&self) -> bool {
        let numbers = [self.often, self.strength, self.near, self.far];
        numbers.iter().all(|v| v.is_finite()) && self.often > 0.0 && self.strength > 0.0 && self.far >= self.near && self.near >= 0.0
    }

    /// The strike of a second of play, when it has one.
    pub fn strike(&self, second: i64) -> Option<Strike> {
        if second < 0 {
            return None;
        }
        let of = |k: i32| unit(hash(self.seed, second as i32, k, 3));
        if of(1) >= self.often / 60.0 {
            return None;
        }
        Some(Strike {
            at: second as f64 + f64::from(of(0)),
            azimuth: (of(3) * 360.0 - 180.0).to_radians(),
            distance: self.near + (self.far - self.near) * of(2),
            strength: self.strength * (0.5 + 0.5 * of(4)),
            shape: hash(self.seed, second as i32, 5, 3),
        })
    }

    /// The strikes from one moment up to another, an hour of them at most.
    pub fn between(&self, start: f64, end: f64) -> impl Iterator<Item = Strike> + '_ {
        let first = start.max(0.0).floor() as i64;
        let last = (end.ceil() as i64).min(first + 3_600);
        (first..last).filter_map(|s| self.strike(s)).filter(move |s| s.at >= start && s.at < end)
    }

    /// The strikes that are seen at a moment, the last one first, each with
    /// how bright it is now ([`Strike::glow`]).
    pub fn seen(&self, seconds: f64, soft: bool) -> [Option<(Strike, f32)>; AT_ONCE] {
        let mut out = [None; AT_ONCE];
        let second = seconds.floor() as i64;
        let lit = (0..AT_ONCE as i64).filter_map(|back| {
            let strike = self.strike(second - back)?;
            let glow = strike.glow(seconds, soft);
            (glow > 0.0).then_some((strike, glow))
        });
        for (slot, one) in out.iter_mut().zip(lit) {
            *slot = Some(one);
        }
        out
    }
}

impl Strike {
    /// How bright it is at a moment, of daylight. It goes up and down two to
    /// four times in the first third of a second and fades; softened, it
    /// swells and goes once, a quarter as bright.
    pub fn glow(&self, seconds: f64, soft: bool) -> f32 {
        let age = seconds - self.at;
        let lasts = if soft { SOFT_LASTS } else { LASTS };
        if !(0.0..lasts).contains(&age) {
            return 0.0;
        }
        let share = (age / lasts) as f32;
        if soft {
            let up = (share / 0.35).min(1.0);
            let down = ((1.0 - share) / 0.65).min(1.0);
            let v = up.min(down);
            return SOFT * self.strength * v * v * (3.0 - 2.0 * v);
        }
        let age = age as f32;
        let strokes = 2 + self.shape % 3;
        let mut light = 0.0f32;
        let mut at = 0.0;
        for k in 0..strokes {
            let thrown = unit(hash(self.shape, k as i32, 0, 1));
            if age >= at {
                let peak = if k == 0 { 1.0 } else { 0.4 + 0.5 * thrown };
                light = light.max(peak * (-(age - at) * 16.0).exp());
            }
            at += 0.06 + 0.07 * thrown;
        }
        // What the cloud holds of it, and out at the end.
        (light + 0.12 * (1.0 - share)).min(1.0) * (4.0 * (1.0 - share)).min(1.0) * self.strength
    }

    /// The seconds until it is heard, so far off as it is.
    pub fn heard_after(&self) -> f64 {
        f64::from(self.distance / SOUND)
    }

    /// How loud it is, 1 right here.
    pub fn loud(&self) -> f32 {
        1.0 / (1.0 + self.distance / 250.0)
    }

    /// How much of its light comes to where it is seen from: less from
    /// further off.
    pub fn reaches(&self) -> f32 {
        1.0 / (1.0 + self.distance / 600.0)
    }

    /// The way to it over the ground.
    pub fn way(&self) -> [f32; 2] {
        [self.azimuth.cos(), self.azimuth.sin()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STORM: Storm = Storm { often: 12.0, strength: 0.6, near: 150.0, far: 900.0, seed: 7 };

    #[test]
    fn the_same_clock_has_the_same_strikes_and_another_seed_has_others() {
        let all: Vec<_> = STORM.between(0.0, 600.0).collect();
        assert_eq!(all, STORM.between(0.0, 600.0).collect::<Vec<_>>());
        let halves: Vec<_> = STORM.between(0.0, 277.7).chain(STORM.between(277.7, 600.0)).collect();
        assert_eq!(all, halves, "however the time is cut");
        assert!((80..=160).contains(&all.len()), "{} strikes in ten minutes of twelve a minute", all.len());
        assert!(all.iter().all(|s| (150.0..=900.0).contains(&s.distance)));
        let other = Storm { seed: 8, ..STORM };
        assert_ne!(all, other.between(0.0, 600.0).collect::<Vec<_>>());
    }

    #[test]
    fn a_strike_is_dark_before_it_and_after_it() {
        let s = STORM.between(0.0, 600.0).next().unwrap();
        for soft in [false, true] {
            assert_eq!(s.glow(s.at - 0.01, soft), 0.0);
            assert_eq!(s.glow(s.at + SOFT_LASTS + 0.01, soft), 0.0);
        }
        assert!(s.glow(s.at + 0.001, false) > 0.9 * s.strength);
        let seen = STORM.seen(s.at + 0.05, false);
        assert!(seen.iter().flatten().any(|(one, _)| *one == s));
    }

    /// How many times a strike gets brighter as it goes.
    fn rises(s: &Strike, soft: bool) -> usize {
        let light: Vec<f32> = (0..240).map(|i| s.glow(s.at + f64::from(i) / 120.0, soft)).collect();
        light.windows(3).filter(|w| w[1] > w[0] + 1e-4 && w[1] >= w[2]).count()
    }

    #[test]
    fn a_softened_strike_swells_once_and_is_never_bright() {
        for s in STORM.between(0.0, 600.0) {
            assert_eq!(rises(&s, true), 1);
            assert!((0..240).all(|i| s.glow(s.at + f64::from(i) / 120.0, true) <= SOFT * s.strength + 1e-6));
        }
        assert!(STORM.between(0.0, 600.0).any(|s| rises(&s, false) >= 1), "a plain one flickers");
    }

    #[test]
    fn thunder_comes_after_by_how_far_it_is() {
        let of = |distance| Strike { distance, ..Strike::default() };
        assert!((of(225.0).heard_after() - 2.0).abs() < 1e-6);
        assert!(of(900.0).loud() < of(150.0).loud());
    }

    #[test]
    fn no_storm_strikes_that_has_no_strikes_a_minute() {
        assert!(!Storm { often: 0.0, ..STORM }.usable() && STORM.usable());
        assert!(!Storm { strength: f32::NAN, ..STORM }.usable());
    }
}

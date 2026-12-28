//! What a stage's lights give at a place, and the two lights and the light
//! from all round that the game's own materials take for a whole body.
//!
//! ```text
//!  lights ─> at the body's middle ─> the two strongest: a way and a colour each
//!                                └─> the rest: a quarter of each, from all round
//! ```

use crate::math::{Vec3, add, angle, far, scale, sub, unit};
use crate::moment::{Ambient, Light, LightKind};

/// How many lights a picture draws, and how many of those cast shadows.
pub const DRAWN: usize = 8;
pub const CASTING: usize = 4;

/// The way to a light from a place, one long, and what it gives there.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Given {
    pub way: Vec3,
    pub colour: Vec3,
}

/// How bright a colour looks.
pub fn bright(colour: Vec3) -> f32 {
    colour[0] * 0.299 + colour[1] * 0.587 + colour[2] * 0.114
}

/// How much of a spot `wide` degrees across is left `off` radians from its
/// middle: whole in the inner two thirds, none past its edge.
pub fn in_spot(off: f32, wide: f32) -> f32 {
    let edge = (wide.clamp(1.0, 179.0) * 0.5).to_radians();
    let part = ((edge - off) / (edge / 3.0)).clamp(0.0, 1.0);
    part * part * (3.0 - 2.0 * part)
}

/// How much of a round light is left `off` from it: whole to half its reach.
pub fn in_reach(off: f32, reach: f32) -> f32 {
    let part = ((reach - off) / (reach * 0.5).max(1e-3)).clamp(0.0, 1.0);
    part * part * (3.0 - 2.0 * part)
}

impl Light {
    /// What the light gives at `p`, with nothing between.
    pub fn at_place(&self, p: Vec3) -> Given {
        let Some(way) = unit(sub(self.at, p)) else { return Given::default() };
        let left = match self.kind {
            LightKind::Spot { toward, wide } => in_spot(angle(sub(toward, self.at), scale(way, -1.0)), wide),
            LightKind::Round { reach } => in_reach(far(self.at, p), reach),
        };
        Given { way, colour: scale(self.colour, self.strength.max(0.0) * left) }
    }
}

/// The lights of a picture, the strongest first, at most [`DRAWN`].
pub fn drawn(lights: &[Light]) -> Vec<&Light> {
    let mut on: Vec<&Light> = lights.iter().filter(|l| l.strength > 0.0 && bright(l.colour) > 0.0).collect();
    on.sort_by(|a, b| (b.strength * bright(b.colour)).total_cmp(&(a.strength * bright(a.colour))));
    on.truncate(DRAWN);
    on
}

/// What a whole body is lit by.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OnBody {
    pub ambient: Vec3,
    pub main: Given,
    pub second: Given,
}

/// The light on a body whose middle is `p`.
pub fn on_body(lights: &[Light], ambient: Ambient, p: Vec3) -> OnBody {
    let mut given: Vec<Given> = drawn(lights).iter().map(|l| l.at_place(p)).filter(|g| bright(g.colour) > 1e-4).collect();
    given.sort_by(|a, b| bright(b.colour).total_cmp(&bright(a.colour)));
    let mut given = given.into_iter();
    let (main, second) = (given.next().unwrap_or_default(), given.next().unwrap_or_default());
    let all_round = scale(ambient.colour, ambient.strength.max(0.0));
    OnBody { ambient: given.fold(all_round, |sum, g| add(sum, scale(g.colour, 0.25))), main, second }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn light(at: Vec3, colour: Vec3, strength: f32) -> Light {
        Light { at, colour, strength, kind: LightKind::Spot { toward: [0.0; 3], wide: 60.0 }, ..Light::default() }
    }

    #[test]
    fn a_body_takes_the_two_strongest_and_some_of_the_rest() {
        let lights = [
            light([0.0, 0.0, 3.0], [0.0, 0.0, 1.0], 0.3),
            light([3.0, 0.0, 0.0], [1.0, 0.8, 0.6], 1.0),
            light([0.0, 3.0, 0.0], [0.6, 0.7, 1.0], 0.8),
        ];
        let on = on_body(&lights, Ambient { colour: [1.0; 3], strength: 0.1 }, [0.0; 3]);
        assert_eq!((on.main.way, on.second.way), ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]));
        assert!((on.ambient[2] - 0.175).abs() < 1e-4 && (on.ambient[0] - 0.1).abs() < 1e-4);
    }

    #[test]
    fn a_spot_lights_what_it_shines_at_alone() {
        let one = light([0.0, 0.0, 2.0], [1.0; 3], 1.0);
        assert_eq!(one.at_place([0.0; 3]).colour, [1.0; 3]);
        assert_eq!(one.at_place([5.0, 0.0, 0.0]).colour, [0.0; 3]);
        let edge = one.at_place([1.0, 0.0, 0.0]).colour[0];
        assert!((0.0..1.0).contains(&edge) && edge > 0.0);
        let round = Light { kind: LightKind::Round { reach: 16.0 / 3.0 }, ..one };
        assert!((round.at_place([0.0, 0.0, -2.0]).colour[0] - 0.5).abs() < 1e-4);
        assert!(drawn(&[Light { strength: 0.0, ..light([1.0; 3], [1.0; 3], 0.0) }]).is_empty());
    }
}

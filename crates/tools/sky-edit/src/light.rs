//! The light a sky gives the map: taken from the sky one sees, so the two
//! match.

use serde::Serialize;

use crate::doc::Lit;
use crate::now::luma as bright;
use crate::{Now, Number, Vec3, day, dot, mix3, plus, scaled, times, way};

/// A light from one way.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Lamp {
    /// The way to it.
    pub way: Vec3,
    /// Its colour and strength.
    pub colour: Vec3,
}

/// The light on a map, in linear light. White ground facing a lamp of 1 is
/// white.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Light {
    /// None when the sun is down, or clouds take it all.
    pub sun: Option<Lamp>,
    /// None by day, and with no moon up.
    pub moon: Option<Lamp>,
    /// What ground facing straight up gets beside the lamps.
    pub above: Vec3,
    /// What a surface facing straight down gets: sky under a map in space,
    /// or the light of the ground.
    pub below: Vec3,
    /// The sky's mean colour just over the horizon: fog that follows the
    /// sky has it.
    pub horizon: Vec3,
}

/// Ways the sky is asked in, spread evenly.
const WAYS: usize = 192;
/// How much of its light ground gives back.
const GROUND: f32 = 0.18;
/// The light of a white moon is bluer than it looks, as the game's night is.
/// A coloured one gives its own.
const MOONLIGHT: Vec3 = [0.62, 0.78, 1.0];

fn moonlight(tint: Vec3) -> Vec3 {
    let (low, high) = (tint.into_iter().fold(f32::MAX, f32::min), tint.into_iter().fold(0.0, f32::max));
    if high > 0.0 { times(tint, mix3([1.0; 3], MOONLIGHT, low / high)) } else { tint }
}

impl Light {
    /// The lamp that casts the shadow: the brighter.
    pub fn casts(&self) -> Option<Lamp> {
        match (self.sun, self.moon) {
            (Some(sun), Some(moon)) => Some(if bright(sun.colour) >= bright(moon.colour) { sun } else { moon }),
            (sun, moon) => sun.or(moon),
        }
    }

    /// The light on a surface that faces a way, with nothing in between.
    pub fn on(&self, facing: Vec3) -> Vec3 {
        let around = mix3(self.below, self.above, facing[2].clamp(-1.0, 1.0) / 2.0 + 0.5);
        [self.sun, self.moon]
            .into_iter()
            .flatten()
            .fold(around, |sum, lamp| plus(sum, scaled(lamp.colour, dot(facing, lamp.way).max(0.0))))
    }
}

impl Now<'_> {
    pub fn light(&self) -> Light {
        let Lit { strength, above, below, moon, moon_colour, .. } = &self.sky.light;
        let of = |n: &Number| day::at(n, self.hour);
        let lamp = |to: Vec3, colour: Vec3| (bright(colour) > 1e-5).then_some(Lamp { way: to, colour });
        let sun = lamp(self.sun, scaled(self.sunlight, self.through_clouds));
        // The first that is up and lights the ground.
        let lights = |disc: &crate::now::Disc, share: f32| share > 0.0 && (!self.sky.horizon || disc.way[2] > 0.0);
        let moon = self.moons().find(|(disc, _, share)| lights(disc, *share)).and_then(|(disc, tint, share)| {
            // It comes up over a few degrees, as the sun does.
            let risen = if self.sky.horizon { (disc.way[2] * 12.0).min(1.0) } else { 1.0 };
            let much = of(moon) * share * disc.full() * (1.0 - self.day) * risen * self.through_clouds;
            let colour = moon_colour.as_ref().map_or_else(|| moonlight(tint), |c| day::at(c, self.hour));
            lamp(disc.way, scaled(colour, much))
        });
        // An even spiral from straight up to straight down.
        let (mut up, mut down, mut weight) = ([0.0; 3], [0.0; 3], [0.0f32; 2]);
        for k in 0..WAYS {
            let z = 1.0 - (k as f32 + 0.5) * 2.0 / WAYS as f32;
            let (s, c) = (k as f32 * 2.399_963).sin_cos();
            let flat = (1.0 - z * z).sqrt();
            let seen = scaled(self.colour_without_sun([flat * c, flat * s, z]), z.abs());
            let side = usize::from(z < 0.0);
            weight[side] += z.abs();
            if z >= 0.0 { up = plus(up, seen) } else { down = plus(down, seen) }
        }
        let much = of(strength);
        let up = above.as_ref().map_or(scaled(up, 1.0 / weight[0]), |c| day::at(c, self.hour));
        let up = scaled(up, much);
        let ground = || {
            let lit = [sun, moon].into_iter().flatten().fold(up, |s, l| plus(s, scaled(l.colour, l.way[2].max(0.0))));
            scaled(lit, GROUND)
        };
        let down = match below {
            Some(c) => scaled(day::at(c, self.hour), much),
            None if self.sky.horizon => ground(),
            None => scaled(down, much / weight[1]),
        };
        /// Ways round the horizon.
        const ROUND: usize = 24;
        let round = (0..ROUND).map(|k| self.haze(way(k as f32 * 360.0 / ROUND as f32, 1.0)));
        let horizon = scaled(round.fold([0.0; 3], plus), 1.0 / ROUND as f32);
        Light { sun, moon, above: up, below: down, horizon }
    }
}

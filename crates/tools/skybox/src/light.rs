//! A sky's light as a level of the game's has it: the one light of its sky
//! tag, the light all round, and what its baked light is to be multiplied by
//! to go from one sky to another.
//!
//! A level's baked colours are in the bytes a picture is in, and the game
//! multiplies the two. So the light is worked out in those levels, as
//! `starter_map::sky::lamp` does for a map made here.

use sky_edit::{Light, angles};

/// The least and the most a baked colour is multiplied by.
const LEAST: f32 = 0.02;
const MOST: f32 = 4.0;
/// The lowest a sky tag's light stands, in degrees.
const LOWEST: f32 = 1.0;
/// How much of a lamp square to it the ground of a level gets on the whole.
/// A low one still lights its slopes and walls.
const FACED: f32 = 0.35;

/// A light as a sky tag has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LevelLight {
    /// Degrees counter-clockwise from north, and up.
    pub azimuth: f32,
    pub up: f32,
    /// The largest part 1.
    pub colour: [f32; 3],
    /// 0 when nothing is up.
    pub power: f32,
    /// What faces no lamp gets.
    pub fill: [f32; 3],
    /// It is the sun's, and no moon's.
    pub sun: bool,
}

fn shown(v: f32) -> f32 {
    v.max(0.0).powf(1.0 / 2.2)
}

impl LevelLight {
    pub fn of(light: &Light) -> LevelLight {
        let fill = light.above.map(shown);
        let none = LevelLight { azimuth: 0.0, up: 45.0, colour: [1.0; 3], power: 0.0, fill, sun: false };
        let Some(lamp) = light.casts() else { return none };
        let over: [f32; 3] = std::array::from_fn(|i| shown(lamp.colour[i] + light.above[i]) - fill[i]);
        let power = over.into_iter().fold(0.0, f32::max);
        if power < 1e-3 {
            return none;
        }
        let [azimuth, up] = angles(lamp.way);
        let colour = over.map(|v| (v / power).max(0.0));
        LevelLight { azimuth, up: up.max(LOWEST), colour, power, fill, sun: light.sun == Some(lamp) }
    }

    /// What the ground of a level gets.
    fn ground(&self) -> [f32; 3] {
        let faced = self.power * self.up.to_radians().sin().max(FACED);
        std::array::from_fn(|i| self.fill[i] + self.colour[i] * faced)
    }

    /// What light baked under `was` is multiplied by to look baked under
    /// this. Its shadows stay as they lie.
    pub fn over(&self, was: &LevelLight) -> [f32; 3] {
        let (is, was) = (self.ground(), was.ground());
        std::array::from_fn(|i| (is[i] / was[i].max(0.02)).clamp(LEAST, MOST))
    }

    /// One nobody would tell from this.
    pub fn is(&self, other: &LevelLight) -> bool {
        let near = |a: f32, b: f32, by: f32| (a - b).abs() <= by;
        let all = |a: [f32; 3], b: [f32; 3]| (0..3).all(|i| near(a[i], b[i], 0.004));
        let turned = (self.azimuth - other.azimuth + 180.0).rem_euclid(360.0) - 180.0;
        all(self.fill, other.fill)
            && all(self.colour.map(|v| v * self.power), other.colour.map(|v| v * other.power))
            && (self.power == 0.0 || turned.abs() <= 0.1 && near(self.up, other.up, 0.1))
    }
}

#[cfg(test)]
mod tests {
    use sky_edit::{Backdrop, Kind, Layer, Orb, Place, Sky, presets};

    use super::*;

    fn at(sky: &Sky, hour: f32) -> LevelLight {
        LevelLight::of(&sky.at(hour, 0.0, None).unwrap().light())
    }

    fn night() -> Sky {
        let orb = Orb { lit: false, ..Orb::new(Place::At { azimuth: 75.0.into(), up: 30.0.into() }, 6.0) };
        let moon = Layer { tint: [0.8, 0.15, 0.04].into(), ..Layer::new("moon", Kind::Moon(orb)) };
        let mut sky = Sky { backdrop: Backdrop::Plain([0.01, 0.015, 0.02].into()), layers: vec![moon], ..Sky::default() };
        sky.sun.glow = 0.0.into();
        sky.light.moon = 0.6.into();
        sky
    }

    #[test]
    fn a_days_light_goes_dim_and_warm_under_a_low_orange_moon() {
        let (day, moon) = (at(&presets::named("clear day").unwrap(), 13.0), at(&night(), 0.0));
        assert!(day.sun && !moon.sun && moon.power > 0.05);
        assert!(day.over(&day).iter().all(|v| (v - 1.0).abs() < 1e-5) && day.is(&day) && !day.is(&moon));
        let [r, g, b] = moon.over(&day);
        assert!((0.15..0.75).contains(&r) && r > g * 1.2 && r > b * 1.2, "{r} {g} {b}");
        assert!((moon.azimuth - 75.0).abs() < 0.1 && (moon.up - 30.0).abs() < 0.1);
    }

    #[test]
    fn a_sky_with_nothing_up_still_gives_its_own_light() {
        let mut sky = night();
        sky.layers.clear();
        let light = at(&sky, 0.0);
        assert_eq!(light.power, 0.0);
        for (got, want) in light.fill.into_iter().zip([0.01, 0.015, 0.02].map(shown)) {
            assert!((got - want).abs() < 1e-5, "{light:?}");
        }
    }
}

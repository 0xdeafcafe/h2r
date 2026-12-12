//! The night's dials and their preset
//! (docs/engine/native-render/lighting/day-night.md, "The night look"):
//! one table of every value that makes the night, with its default (the
//! preset, from Halo's own night levels:
//! docs/engine/native-render/notes/2026-12-12-halo-night-reference.md), its
//! range and the reference each default comes from.
//!
//! The table is the one place the preset is written. The renderer's
//! `day_cycle::Night` is built from it, its `render.param` dials are
//! declared from it, and a map's saved environment
//! ([`crate::environment::EnvDoc::night`]) holds only the dials the map
//! sets over it, by name; a map that sets none has the preset. Game-neutral:
//! the values are colours, strengths and sun elevations, read from Halo 1,
//! 2 and 3 alike, and carry no per-game table.

use std::collections::BTreeMap;

/// One night dial.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dial {
    /// The `render.param` name, and the key a saved environment holds it by.
    pub name: &'static str,
    /// The preset. NaN is "the world's own" (`moon.strength`).
    pub default: f32,
    /// The least a map may set.
    pub min: f32,
    /// The most a map may set.
    pub max: f32,
    /// What it is, its unit, and the reference its default comes from.
    pub doc: &'static str,
}

/// The moonlight's colour, blue-teal. Halo's night lights measure
/// R:G:B 0.37:0.43:1.0 over blue on average (H1 a50 and c10's zenith
/// fills, H2 Sentinel Walls' light, H3 010_jungle's moon setting); the
/// preset lifts green towards teal for readable silhouettes (reference
/// note, "Moon").
pub const MOON_COLOUR: [f32; 3] = [0.40, 0.52, 1.0];

/// Every night dial, in the order the Studio panel shows them.
pub const DIALS: &[Dial] = &[
    Dial { name: "moon.on", default: 1.0, min: 0.0, max: 1.0, doc: "the moon lights the night (1 on, 0 off)" },
    Dial { name: "moon.strength", default: f32::NAN, min: 0.0, max: 1.0, doc: "the moon's strength over the sun's (NaN: the world's own, 1/70 a planet's, 1/150 a ring's planet-shine)" },
    Dial { name: "moon.colour", default: 1.0, min: 0.0, max: 2.0, doc: "the moonlight's colour, 0 white to 1 blue-teal (2 twice as far)" },
    Dial { name: "moon.offset", default: 0.0, min: -180.0, max: 180.0, doc: "the moon's degrees past the sun's opposite" },
    Dial { name: "ring.shine", default: 1.0, min: 0.0, max: 4.0, doc: "the light the 3D sky's sunlit ring sends the level, over its own (0 off)" },
    Dial { name: "night.floor", default: 0.03, min: 0.0, max: 0.2, doc: "the night sky's least light over the authored sky's" },
    Dial { name: "night.sky.up.r", default: 0.036, min: 0.0, max: 1.0, doc: "the open sky's light from above at night, red (linear, the sky tag's fallback units)" },
    Dial { name: "night.sky.up.g", default: 0.045, min: 0.0, max: 1.0, doc: "the open sky's light from above at night, green" },
    Dial { name: "night.sky.up.b", default: 0.085, min: 0.0, max: 1.0, doc: "the open sky's light from above at night, blue" },
    Dial { name: "night.sky.down.r", default: 0.016, min: 0.0, max: 1.0, doc: "the ground's bounce from below at night, red" },
    Dial { name: "night.sky.down.g", default: 0.022, min: 0.0, max: 1.0, doc: "the ground's bounce from below at night, green" },
    Dial { name: "night.sky.down.b", default: 0.034, min: 0.0, max: 1.0, doc: "the ground's bounce from below at night, blue" },
    Dial { name: "night.fog.r", default: 0.095, min: 0.0, max: 1.0, doc: "the fog's colour at night, red (linear)" },
    Dial { name: "night.fog.g", default: 0.115, min: 0.0, max: 1.0, doc: "the fog's colour at night, green" },
    Dial { name: "night.fog.b", default: 0.190, min: 0.0, max: 1.0, doc: "the fog's colour at night, blue" },
    Dial { name: "night.dusk.day", default: 8.0, min: -20.0, max: 30.0, doc: "dusk: the sun's elevation, degrees, at which the night begins to come" },
    Dial { name: "night.dusk.night", default: -8.0, min: -30.0, max: 20.0, doc: "dusk: the sun's elevation, degrees, at which it is full night" },
    Dial { name: "night.dawn.night", default: -10.0, min: -30.0, max: 20.0, doc: "dawn: the sun's elevation, degrees, at which the night begins to go" },
    Dial { name: "night.dawn.day", default: 6.0, min: -20.0, max: 30.0, doc: "dawn: the sun's elevation, degrees, at which it is full day" },
];

/// The dial named `name`.
pub fn dial(name: &str) -> Option<&'static Dial> {
    DIALS.iter().find(|d| d.name == name)
}

/// A map's saved night: the dials it sets over the preset, by name.
pub type Set = BTreeMap<String, f32>;

/// Refuses a name that is no dial and a value that is out of its range or
/// not a number.
pub fn check(set: &Set) -> Result<(), String> {
    for (name, v) in set {
        let d = dial(name).ok_or_else(|| format!("night.{name} is no night dial"))?;
        if !(v.is_finite() && (d.min..=d.max).contains(v)) {
            return Err(format!("{name} is {} to {}", d.min, d.max));
        }
    }
    Ok(())
}

/// What the dial `name` holds under `set`: its value there, else the preset.
pub fn value(set: &Set, name: &str) -> Option<f32> {
    dial(name).map(|d| set.get(name).copied().unwrap_or(d.default))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_default_is_in_its_range_and_every_name_is_once() {
        for (i, d) in DIALS.iter().enumerate() {
            assert!(d.default.is_nan() || (d.min..=d.max).contains(&d.default), "{}", d.name);
            assert!(DIALS[i + 1..].iter().all(|o| o.name != d.name), "{} twice", d.name);
        }
    }

    #[test]
    fn a_set_is_checked_by_name_and_range() {
        assert!(check(&Set::new()).is_ok());
        assert!(check(&Set::from([("night.floor".into(), 0.05)])).is_ok());
        assert!(check(&Set::from([("night.floor".into(), 0.5)])).is_err());
        assert!(check(&Set::from([("night.glow".into(), 0.0)])).is_err());
        assert!(check(&Set::from([("night.floor".into(), f32::NAN)])).is_err());
        assert_eq!(value(&Set::new(), "night.floor"), Some(0.03));
        assert_eq!(value(&Set::from([("night.floor".into(), 0.05)]), "night.floor"), Some(0.05));
    }

    /// The preset is written once, here, and once more in the page's
    /// table (docs/engine/native-render/lighting/day-night.md, "The night
    /// look"): the two agree on every dial's default and range.
    #[test]
    fn the_preset_is_this_table() {
        let page = include_str!("../../../../docs/engine/native-render/lighting/day-night.md");
        let rows: Vec<Vec<&str>> = page
            .lines()
            .filter(|l| l.starts_with("| `"))
            .map(|l| l.trim_matches('|').split('|').map(str::trim).collect())
            .collect();
        for d in DIALS {
            let row = rows
                .iter()
                .find(|r| r[0].trim_matches('`') == d.name)
                .unwrap_or_else(|| panic!("{} has no row in the page's table", d.name));
            let preset: f32 = row[1].parse().unwrap_or_else(|_| panic!("{}: {:?}", d.name, row[1]));
            assert!(preset == d.default || (preset.is_nan() && d.default.is_nan()), "{}: page {preset}, table {}", d.name, d.default);
            let (lo, hi) = row[2].split_once(" to ").unwrap_or_else(|| panic!("{}: {:?}", d.name, row[2]));
            assert_eq!((lo.parse::<f32>().unwrap(), hi.parse::<f32>().unwrap()), (d.min, d.max), "{}: range", d.name);
        }
    }
}

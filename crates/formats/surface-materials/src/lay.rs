//! How large the picture of a ground's layer is and which way it is turned,
//! as the end of its material's name (docs/apps/studio/ground.md, "In the
//! built map"): the running game and Studio's own picture know a material by
//! its name alone, so two sizes of one material have two names.
//!
//! ```text
//!  ground/coagulation_grass?times=4&turns=1
//!  └ the material ────────┘       │       └ quarter turns
//!                                 └ how often it repeats in a square of TILE
//! ```

use crate::ground::TILE;

/// What the end of a name begins with.
pub const MARK: char = '?';
/// The most a picture repeats along a [`TILE`].
pub const MOST_TIMES: u8 = 16;

/// How a picture lies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lay {
    /// How often it repeats along a [`TILE`], 1 to [`MOST_TIMES`]. `None` is
    /// as the material comes.
    pub times: Option<u8>,
    /// Quarter turns, 0 to 3.
    pub turns: u8,
}

/// The material a name is of, and how it lies.
pub fn read(name: &str) -> (&str, Lay) {
    let Some((name, end)) = name.split_once(MARK) else { return (name, Lay::default()) };
    let mut lay = Lay::default();
    for (key, value) in end.split('&').filter_map(|part| part.split_once('=')) {
        match (key, value.parse::<u8>()) {
            ("times", Ok(n)) if (1..=MOST_TIMES).contains(&n) => lay.times = Some(n),
            ("turns", Ok(n)) => lay.turns = n % 4,
            _ => {}
        }
    }
    (name, lay)
}

/// `name` with the end that says it lies as `lay` does.
pub fn write(name: &str, lay: Lay) -> String {
    let times = lay.times.map(|n| format!("times={n}"));
    let turns = (lay.turns > 0).then(|| format!("turns={}", lay.turns));
    let end: Vec<String> = times.into_iter().chain(turns).collect();
    if end.is_empty() { name.to_owned() } else { format!("{name}{MARK}{}", end.join("&")) }
}

/// The world units one repeat is across, `times` along a [`TILE`].
pub fn across(times: u8) -> f32 {
    TILE / f32::from(times.max(1))
}

/// How often a picture `units` across repeats along a [`TILE`]: a whole
/// number, so that the square meets itself.
pub fn times(units: f32) -> u8 {
    (TILE / units.max(0.01)).round().clamp(1.0, f32::from(MOST_TIMES)) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_says_how_its_picture_lies_and_reads_back() {
        let grass = "ground/coagulation_grass";
        assert_eq!(write(grass, Lay::default()), grass);
        for lay in [Lay { times: Some(4), turns: 0 }, Lay { times: None, turns: 3 }, Lay { times: Some(16), turns: 1 }] {
            let name = write(grass, lay);
            assert_eq!(read(&name), (grass, lay), "{name}");
            assert_eq!(crate::sources::source(&name), crate::sources::source(grass), "it is still that material");
        }
        assert_eq!(read("dev?times=0&turns=5&else"), ("dev", Lay { times: None, turns: 1 }));
    }

    #[test]
    fn a_size_is_a_whole_number_of_repeats() {
        assert_eq!([16.0, 4.0, 5.0, 0.0, 90.0].map(times), [1, 4, 3, 16, 1]);
        assert_eq!((across(4), across(times(1.0))), (4.0, 1.0));
    }
}

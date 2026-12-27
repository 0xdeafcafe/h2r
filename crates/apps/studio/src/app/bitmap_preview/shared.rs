//! Which places of a thing wear the same dots of its picture
//! (docs/apps/studio/design/picture.md, "Both sides"): a mirrored weapon has
//! one picture for both its flanks, and what is painted on one is on both.

use super::{Met, Skin};

/// Places of one dot that are looked for.
const MOST: usize = 9;
/// How many faces say whether what is shared is one side and the other.
const ASKED: usize = 64;
/// How far two places are from straight across the thing and still are its
/// two sides, as a share of its longest side.
const ACROSS: f32 = 0.01;

/// What of the picture is worn in more places than one.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Shared {
    /// The faces whose dots another place wears too.
    pub faces: Vec<u32>,
    /// All of them do.
    pub all: bool,
    /// In how many places the dots that are worn most are.
    pub most: u32,
    /// They are the two sides of the thing.
    pub sides: bool,
}

impl Shared {
    /// In words, and what is said after them.
    pub(crate) fn words(&self) -> (String, &'static str) {
        let rest = if self.all {
            ""
        } else {
            "the rest is worn once"
        };
        match (self.faces.is_empty(), self.sides) {
            (true, _) => ("Every dot is worn once".to_owned(), ""),
            (_, true) => ("Both sides wear these dots".to_owned(), rest),
            _ => (
                format!("Up to {} places wear the same dots", self.most),
                rest,
            ),
        }
    }
}

impl Skin {
    /// What of the picture is worn in more places than one; `None` on ground
    /// it repeats over.
    pub(crate) fn shared(&self) -> Option<&Shared> {
        self.shared.as_ref()
    }

    pub(super) fn count_shared(&self) -> Option<Shared> {
        let worn = self.map.worn()?;
        let of = (0u32..).zip(&worn).filter(|(_, n)| **n > 1);
        let faces: Vec<u32> = of.map(|(n, _)| n).collect();
        let asked = faces.iter().step_by(faces.len().div_ceil(ASKED).max(1));
        let (mut sides, mut all) = (0, 0);
        for face in asked {
            all += 1;
            let hit = bitmap_edit::MeshHit {
                face: *face,
                bary: [1.0 / 3.0; 3],
                pressure: 1.0,
            };
            if let Some(met) = self.place(&hit)
                && let [a, b] = self.worn_at(met.pixel)[..]
                && self.opposite(&a, &b)
            {
                sides += 1;
            }
        }
        Some(Shared {
            all: worn.iter().all(|n| *n != 1),
            most: worn.iter().copied().max().unwrap_or_default(),
            // A bolt that is on both sides twice does not make it another
            // kind of thing.
            sides: all > 0 && sides * 10 >= all * 9,
            faces,
        })
    }

    /// Everywhere the dot at `pixel` of the picture is worn.
    pub(crate) fn worn_at(&self, pixel: [f32; 2]) -> Vec<Met> {
        let hits = self.map.hits_at(pixel, MOST);
        hits.iter().filter_map(|hit| self.place(hit)).collect()
    }

    /// Whether `a` and `b` are straight across the thing from one another.
    fn opposite(&self, a: &Met, b: &Met) -> bool {
        let (lo, hi) = self.bounds;
        let long = (0..3).map(|k| hi[k] - lo[k]).fold(0.0, f32::max);
        let apart = |k: usize| (a.at[k] - b.at[k]).abs() > long * ACROSS;
        (0..3usize).filter(|k| apart(*k)).count() == 1
    }

    /// Where the dot under `places` is worn, in words.
    pub(crate) fn worn_words(&self, places: &[Met]) -> String {
        match places {
            [] | [_] => "This dot is worn once".to_owned(),
            [a, b] if self.opposite(a, b) => "Both sides wear this dot".to_owned(),
            all if all.len() >= MOST => format!("{MOST} places or more wear this dot"),
            all => format!("{} places wear this dot", all.len()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Mesh;
    use super::*;

    /// Two flanks of a box with one place on the picture, and with `top` a
    /// top that has its own.
    fn thing(top: bool, second: f32) -> Skin {
        let flank = |y: f32| [[0.0, y, 0.0], [4.0, y, 0.0], [4.0, y, 1.0], [0.0, y, 1.0]];
        let across = |x: f32| [[x, 0.0], [x + 0.375, 0.0], [x + 0.375, 0.375], [x, 0.375]];
        let moved = flank(1.0).map(|[x, y, z]| [x + second, y, z]);
        let mut positions = [flank(0.0), moved].concat();
        let mut uvs = across(0.0625).repeat(2);
        if top {
            positions.extend([
                [0.0, 0.0, 1.0],
                [4.0, 0.0, 1.0],
                [4.0, 1.0, 1.0],
                [0.0, 1.0, 1.0],
            ]);
            uvs.extend(across(0.5625));
        }
        let quads = positions.len() as u32 / 4;
        let mesh = Mesh {
            triangles: (0..quads)
                .flat_map(|q| {
                    let at = q * 4;
                    [[at, at + 1, at + 2], [at, at + 2, at + 3]]
                })
                .map(|t| (t, Some(0)))
                .collect(),
            positions,
            uvs,
            normals: Vec::new(),
        };
        Skin::new(&mesh, &[0], [64, 64]).unwrap()
    }

    #[test]
    fn what_two_places_share_is_said_of_the_whole_and_of_a_dot() {
        let skin = thing(true, 0.0);
        let shared = skin.shared().unwrap();
        assert_eq!(shared.faces, [0, 1, 2, 3]);
        assert_eq!((shared.sides, shared.all, shared.most), (true, false, 2));
        assert_eq!(shared.words().0, "Both sides wear these dots");
        assert_eq!(shared.words().1, "the rest is worn once");
        let on = skin.worn_at([20.0, 6.0]);
        assert_eq!(on.len(), 2);
        assert!((on[0].at[1] - on[1].at[1]).abs() > 0.9, "{on:?}");
        assert_eq!(skin.worn_words(&on), "Both sides wear this dot");
        let alone = skin.worn_at([50.0, 6.0]);
        assert_eq!(skin.worn_words(&alone), "This dot is worn once");

        // One that is not straight across is only another place.
        let skin = thing(false, 2.0);
        let shared = skin.shared().unwrap();
        assert_eq!((shared.sides, shared.all), (false, true));
        assert_eq!(shared.words().0, "Up to 2 places wear the same dots");
        let on = skin.worn_at([20.0, 6.0]);
        assert_eq!(skin.worn_words(&on), "2 places wear this dot");
    }
}

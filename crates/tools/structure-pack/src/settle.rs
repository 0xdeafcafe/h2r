//! What is done to each structure once it is chosen: its cut moved to the
//! level's own edges, its ground line measured, its holes closed, and its
//! collision and the things on it brought along.

use building_kit::Library;

use crate::along::{Along, along};
use crate::cap::cap;
use crate::close::{Closed, close};
use crate::collide::{Collided, collide};
use crate::foot::{Foot, foot};
use crate::joint::{Joint, joints};
use crate::level::Level;
use crate::matter::Words;
use crate::recipe::{Kind, Recipe, Volume, fine};
use crate::rim::{OpenEdge, rim};
use crate::snap::snap;
use crate::take::{Taken, take};

/// A ground line this near the recipe's is the same.
const SAME: f32 = 0.01;

/// A structure's open edges and what became of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settled {
    pub edges: Vec<OpenEdge>,
    pub foot: Foot,
    pub closed: Closed,
    /// The holes another piece can join at, which are not in `closed.left`.
    pub joints: Vec<Joint>,
    pub collided: Collided,
    pub along: Along,
}

/// Takes a structure out and closes it, just as its recipe says.
pub fn settle(
    level: &Level,
    recipe: &Recipe,
    words: &Words,
    library: &Library,
) -> (Taken, Settled) {
    let words = &words.of(recipe.kind);
    let taken = take(level, recipe, words);
    let edges = rim(level, &taken, words);
    let foot = foot(level, recipe, &taken, &edges, words);
    let mut closed = close(level, &taken, &edges, &foot, library);
    let joints = joints(level, recipe, &edges, &mut closed);
    let mut settled = Settled {
        edges,
        foot,
        closed,
        joints,
        along: along(level, recipe, &taken, words),
        ..Settled::default()
    };
    cap(level, recipe, &taken, words, &mut settled);
    settled.collided = collide(level, recipe, &taken, &settled.closed, words);
    (taken, settled)
}

/// A recipe with its cut on the level's own edges, the rest as it was.
pub fn snapped(level: &Level, recipe: &Recipe, words: &Words) -> Recipe {
    let words = &words.of(recipe.kind);
    let mut out = if take(level, recipe, words).cuts.is_empty() {
        recipe.clone()
    } else {
        snap(level, recipe, words)
    };
    // As the file has them, so that a recipe read back cuts the same.
    for volume in &mut out.cut {
        if let Volume::Prism { prism, from, to } = volume {
            prism.iter_mut().for_each(|p| *p = p.map(fine));
            (*from, *to) = (fine(*from), fine(*to));
        }
    }
    out
}

/// A proposed recipe with its cut on the level's own edges and its ground
/// line where ground met it.
pub fn moved(level: &Level, recipe: &Recipe, words: &Words) -> Recipe {
    let mut out = snapped(level, recipe, words);
    let words = &words.of(recipe.kind);
    if out.kind != Kind::Room {
        let taken = take(level, &out, words);
        let edges = rim(level, &taken, words);
        let line = foot(level, &out, &taken, &edges, words);
        match line.height() {
            Some(z) if (z - out.ground).abs() > SAME => out.ground = fine(z),
            Some(_) => {}
            None => {
                out.ground = fine(taken.bounds[0][2]);
                out.note = [out.note.as_str(), "It met no ground."]
                    .join(" ")
                    .trim()
                    .into();
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{STONE, Sketch, recipe};
    use building_kit::{Settings, Style};

    fn round(from: f32) -> Recipe {
        recipe(vec![Volume::Prism {
            prism: vec![[-1.0, -1.0], [9.0, -1.0], [9.0, 7.0], [-1.0, 7.0]],
            from,
            to: 9.0,
        }])
    }

    #[test]
    fn the_ground_line_is_where_ground_met_it() {
        let mut s = Sketch::new();
        s.ground([-20.0, -20.0], [20.0, 20.0], 0.5);
        s.cuboid([0.0, 0.0, -1.0], [8.0, 6.0, 4.0], STONE);
        let (level, words) = (s.level(), Words::default());
        let there = moved(&level, &round(-2.0), &words);
        assert_eq!((there.ground, there.note.as_str()), (0.5, ""));
        assert_eq!(there.cut, round(-2.0).cut);

        let library = Library::read(
            &Style::new("invented", "Invented", &["invented"], &[]),
            std::slice::from_ref(&level.structure),
            &Settings::default(),
        );
        let (taken, settled) = settle(&level, &there, &words, &library.unwrap());
        assert_eq!(taken.faces.len(), 12);
        assert_eq!(settled.foot.rims.len(), 1);
        assert!(settled.edges.is_empty() && settled.closed.left.is_empty());
    }

    #[test]
    fn what_hangs_in_the_air_says_so() {
        let mut s = Sketch::new();
        s.cuboid([0.0, 0.0, 2.0], [8.0, 6.0, 4.0], STONE);
        let there = moved(&s.level(), &round(0.0), &Words::default());
        assert_eq!(
            (there.ground, there.note.as_str()),
            (2.0, "It met no ground.")
        );
    }
}

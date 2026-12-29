//! What is done to each structure once it is chosen: its cut moved to the
//! level's own edges, its ground line measured, its holes closed, and its
//! collision and the things on it brought along.

use building_kit::Library;

use crate::along::{Along, along};
use crate::cap::cap;
use crate::close::{Closed, close};
use crate::collide::{Collided, collide};
use crate::foot::{Foot, Stood};
use crate::joint::{Joint, joints};
use crate::level::Level;
use crate::matter::Words;
use crate::recipe::{Kind, Recipe, Volume, fine};
use crate::rim::{Across, OpenEdge, rim};
use crate::snap::snap;
use crate::take::{Taken, take};

/// A ground line this near the recipe's is the same.
const SAME: f32 = 0.01;

/// How much of a structure is worked out.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Extent {
    /// All of [`Settled`], as the pack keeps it.
    Whole,
    /// What is drawn of it, its joints and the line ground met it in. Its
    /// collision, what is placed along it and the ways round its foot are
    /// left empty: a building made of it brings none of them.
    Drawn,
}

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
    if recipe.is_half() {
        let settled = half(level, recipe, &taken, words);
        return (taken, settled);
    }
    let edges = rim(level, &taken, words);
    let stood = Stood::new(level, &taken, words);
    let foot = stood.foot(stood.met(recipe, &stood.crossed(), &edges));
    let settled = closed(level, recipe, &taken, edges, foot, words, library);
    let settled = with_the_rest(level, recipe, &taken, settled, words);
    (taken, settled)
}

/// The same of a proposed recipe, once its cut is on the level's own edges
/// and its ground line where ground met it. Gives that recipe as well.
pub fn settle_moved(
    level: &Level,
    recipe: &Recipe,
    words: &Words,
    library: &Library,
    extent: Extent,
) -> (Recipe, Taken, Settled) {
    let words = &words.of(recipe.kind);
    let (mut out, taken) = cut(level, recipe, words);
    if recipe.is_half() {
        let settled = half(level, recipe, &taken, words);
        return (out, taken, settled);
    }
    let edges = rim(level, &taken, words);
    let stood = Stood::new(level, &taken, words);
    let crossed = stood.crossed();
    let mut met = stood.met(&out, &crossed, &edges);
    if out.kind != Kind::Room && find_ground(&mut out, &taken, met.height()) {
        // Paving counts by how near the ground line it lies.
        met = stood.met(&out, &crossed, &edges);
    }
    let foot = match extent {
        Extent::Whole => stood.foot(met),
        Extent::Drawn => met.line(),
    };
    let mut settled = closed(level, &out, &taken, edges, foot, words, library);
    if extent == Extent::Whole {
        settled = with_the_rest(level, &out, &taken, settled, words);
    }
    (out, taken, settled)
}

/// A half of a level: its edges stay open. Where its recipe says so the sides
/// of its cut are covered, and nothing else is.
fn half(level: &Level, recipe: &Recipe, taken: &Taken, words: &Words) -> Settled {
    let mut settled = Settled::default();
    if recipe.capped {
        settled.edges = rim(level, taken, words);
        settled.edges.retain(|e| matches!(e.across, Across::Cut(_)));
        settled.foot.grounded = vec![false; settled.edges.len()];
        cap(level, recipe, taken, words, &mut settled);
    }
    with_the_rest(level, recipe, taken, settled, words)
}

/// Closes the holes of a structure that was taken out.
fn closed(
    level: &Level,
    recipe: &Recipe,
    taken: &Taken,
    edges: Vec<OpenEdge>,
    foot: Foot,
    words: &Words,
    library: &Library,
) -> Settled {
    let mut closed = close(level, taken, &edges, &foot, library);
    let joints = joints(level, recipe, &edges, &mut closed);
    let mut settled = Settled {
        edges,
        foot,
        closed,
        joints,
        ..Settled::default()
    };
    cap(level, recipe, taken, words, &mut settled);
    settled
}

/// Its collision and the things on it.
fn with_the_rest(
    level: &Level,
    recipe: &Recipe,
    taken: &Taken,
    settled: Settled,
    words: &Words,
) -> Settled {
    Settled {
        along: along(level, recipe, taken, words),
        collided: collide(level, recipe, taken, &settled.closed, words),
        ..settled
    }
}

/// A recipe with its cut on the level's own edges, the rest as it was.
pub fn snapped(level: &Level, recipe: &Recipe, words: &Words) -> Recipe {
    cut(level, recipe, &words.of(recipe.kind)).0
}

/// The same, with what it takes.
fn cut(level: &Level, recipe: &Recipe, words: &Words) -> (Recipe, Taken) {
    let taken = take(level, recipe, words);
    let mut out = if taken.cuts.is_empty() {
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
    let taken = if out.cut == recipe.cut {
        taken
    } else {
        take(level, &out, words)
    };
    (out, taken)
}

/// Puts the ground line of a recipe where ground met it, or at its lowest
/// point. False when it was there.
fn find_ground(recipe: &mut Recipe, taken: &Taken, met: Option<f32>) -> bool {
    match met {
        Some(z) if (z - recipe.ground).abs() > SAME => recipe.ground = fine(z),
        Some(_) => return false,
        None => {
            recipe.ground = fine(taken.bounds[0][2]);
            recipe.note = [recipe.note.as_str(), "It met no ground."]
                .join(" ")
                .trim()
                .into();
        }
    }
    true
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

    fn library(level: &Level) -> Library {
        Library::read(
            &Style::new("invented", "Invented", &["invented"], &[]),
            std::slice::from_ref(&level.structure),
            &Settings::default(),
        )
        .unwrap()
    }

    #[test]
    fn the_ground_line_is_where_ground_met_it() {
        let mut s = Sketch::new();
        s.ground([-20.0, -20.0], [20.0, 20.0], 0.5);
        s.cuboid([0.0, 0.0, -1.0], [8.0, 6.0, 4.0], STONE);
        let (level, words) = (s.level(), Words::default());
        let library = library(&level);
        let whole = |r: &Recipe| settle_moved(&level, r, &words, &library, Extent::Whole);
        let (there, taken, settled) = whole(&round(-2.0));
        assert_eq!((there.ground, there.note.as_str()), (0.5, ""));
        assert_eq!(there.cut, round(-2.0).cut);
        assert_eq!(taken.faces.len(), 12);
        assert_eq!(settled.foot.rims.len(), 1);
        assert!(settled.edges.is_empty() && settled.closed.left.is_empty());
    }

    #[test]
    fn what_hangs_in_the_air_says_so() {
        let mut s = Sketch::new();
        s.cuboid([0.0, 0.0, 2.0], [8.0, 6.0, 4.0], STONE);
        let level = s.level();
        let (library, words) = (library(&level), Words::default());
        let (there, ..) = settle_moved(&level, &round(0.0), &words, &library, Extent::Drawn);
        assert_eq!(
            (there.ground, there.note.as_str()),
            (2.0, "It met no ground.")
        );
    }

    /// A building in ground with paving level with it, and a wall that runs
    /// on from its corner.
    fn walled() -> Level {
        let mut s = Sketch::new();
        s.ground([-20.0, -20.0], [20.0, 20.0], 0.5);
        s.cuboid([0.0, 0.0, -1.0], [8.0, 6.0, 4.0], STONE);
        let wall = [[8.0, 0.0], [16.0, 0.0]].map(|[x, y]| [[x, y, 0.0], [x, y, 3.0]]);
        let [[a, b], [c, d]] = wall;
        s.quad([a, c, d, b], STONE);
        let paving = [[8.0, 1.0], [16.0, 1.0], [16.0, 5.0], [8.0, 5.0]];
        s.quad(paving.map(|[x, y]| [x, y, 0.5]), STONE);
        s.level()
    }

    #[test]
    fn a_moved_recipe_settles_as_it_does_read_back() {
        let level = walled();
        let (library, words) = (library(&level), Words::default());
        // Its cut goes through the wall, and it says the ground is lower.
        let cuts = [
            [[-1.0, -1.0], [9.5, -1.0], [9.5, 7.0], [-1.0, 7.0]],
            [[-1.0, -1.0], [12.0, -1.0], [12.0, 7.0], [-1.0, 7.0]],
        ];
        for prism in cuts {
            let asked = recipe(vec![Volume::Prism {
                prism: prism.to_vec(),
                from: -2.0,
                to: 9.0,
            }]);
            let (there, taken, settled) =
                settle_moved(&level, &asked, &words, &library, Extent::Whole);
            assert_eq!(there.ground, 0.5);
            let again = settle(&level, &there, &words, &library);
            assert_eq!((taken, settled), again);
        }
    }

    #[test]
    fn what_is_drawn_of_it_is_the_same_without_the_rest() {
        let level = walled();
        let (library, words) = (library(&level), Words::default());
        let of = |extent| settle_moved(&level, &round(-2.0), &words, &library, extent);
        let (whole, drawn) = (of(Extent::Whole), of(Extent::Drawn));
        assert_eq!((&whole.0, &whole.1), (&drawn.0, &drawn.1));
        assert_eq!(whole.2.foot.line, drawn.2.foot.line);
        assert_eq!(whole.2.foot.grounded, drawn.2.foot.grounded);
        let left = Settled {
            foot: whole.2.foot.clone(),
            collided: whole.2.collided.clone(),
            along: whole.2.along.clone(),
            ..drawn.2.clone()
        };
        assert_eq!(left, whole.2);
        assert!(drawn.2.foot.rims.is_empty() && !whole.2.foot.rims.is_empty());
    }
}

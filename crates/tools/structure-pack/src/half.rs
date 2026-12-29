//! A half of a level: everything on one side of a straight line that a person
//! drew on the level from above (docs/apps/studio/half-levels.md).
//!
//! It is a recipe like any other, so a map names it, a shared map is cut again
//! from the receiver's disc, and a half in a map is moved and turned without
//! another cut. What it takes is not a structure's: its ground, plants and
//! water come, every object across the line is split at it, and so is all that
//! stops things, seen or not. Two halves by the same line add up to the level.

use std::collections::BTreeSet;

use mesh_edit::math::Vec3;
use serde::Serialize;

use crate::along::{Along, ThingKind};
use crate::level::{EMPTY, Level, grow, points};
use crate::matter::{Matter, Words, matter};
use crate::pack::Packed;
use crate::recipe::{Keep, Kind, Recipe, State, Style, Volume, fine};
use crate::settle::Settled;
use crate::take::{Taken, take};
use crate::volume::Convex;
use crate::{along, collide};

/// How far up a face looks to be seen from above.
const UP: f32 = 0.1;

/// A cut as a person drew it.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Slice {
    /// Two places on the line, from above.
    pub line: [[f32; 2]; 2],
    pub keep: Keep,
    /// Nothing below this height comes, and nothing above `to`.
    pub from: Option<f32>,
    pub to: Option<f32>,
    /// Where players start, flags, weapons and vehicles come along too.
    pub played: bool,
    /// The sides of the cut are covered where something was solid. They are
    /// open without it.
    pub covered: bool,
}

/// The level a half is of.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Of<'a> {
    /// As a recipe names it.
    pub level: &'a str,
    pub title: &'a str,
    pub bsp: u32,
    pub style: Style,
    /// The height a half of it stands at ([`floor`]).
    pub ground: f32,
}

impl Slice {
    /// Straight through the middle of `bounds`, across its longer way.
    pub fn middle(bounds: [Vec3; 2]) -> Slice {
        let [low, high] = bounds;
        let [x, y] = [0, 1].map(|k| 0.5 * (low[k] + high[k]));
        let line = if high[0] - low[0] >= high[1] - low[1] {
            [[x, low[1]], [x, high[1]]]
        } else {
            [[low[0], y], [high[0], y]]
        };
        Slice {
            line,
            keep: Keep::Left,
            from: None,
            to: None,
            played: false,
            covered: false,
        }
    }

    /// What it leaves behind.
    pub fn other(&self) -> Slice {
        Slice {
            keep: self.keep.other(),
            ..*self
        }
    }

    /// The recipe of it. The same cut has the same key, and another cut has
    /// another.
    pub fn recipe(&self, of: &Of<'_>) -> Recipe {
        let cut = Volume::Half {
            line: self.line.map(|p| p.map(fine)),
            keep: self.keep,
            from: self.from.map(fine),
            to: self.to.map(fine),
            played: self.played,
        };
        let ground = fine(of.ground);
        let said = format!("{} {} {cut:?} {} {ground}", of.level, of.bsp, self.covered);
        let plain = |c: char| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        };
        let level: String = of.level.chars().map(plain).collect();
        Recipe {
            key: format!("half-{level}-{:08x}", sum(&said)),
            name: format!("{}, {} half", of.title, self.way()),
            part_of: None,
            level: of.level.into(),
            bsp: of.bsp,
            style: of.style,
            kind: Kind::Level,
            tags: vec!["half".into()],
            state: State::Named,
            ground,
            front: 0.0,
            keep_ground: true,
            placements: None,
            cut: vec![cut],
            leave: Default::default(),
            capped: self.covered,
            close: Vec::new(),
            note: String::new(),
        }
    }

    /// Which way from the line it is, with north towards +y.
    pub fn way(&self) -> &'static str {
        let [a, b] = self.line;
        let [mut x, mut y] = [a[1] - b[1], b[0] - a[0]];
        if self.keep == Keep::Right {
            (x, y) = (-x, -y);
        }
        match (x.abs() > y.abs(), x > 0.0, y > 0.0) {
            (true, true, _) => "east",
            (true, false, _) => "west",
            (false, _, true) => "north",
            (false, _, false) => "south",
        }
    }
}

/// FNV-1a, folded to 32 bits.
fn sum(text: &str) -> u32 {
    let sum = text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |sum, b| {
        (sum ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    (sum ^ (sum >> 32)) as u32
}

/// The height people walk at in a level: the middle one of the places a game
/// is played with, or the lowest thing drawn where there are none.
pub fn floor(level: &Level) -> f32 {
    let mut heights: Vec<f32> = level.played.iter().map(|p| p[2]).collect();
    heights.sort_by(f32::total_cmp);
    if let Some(middle) = heights.get(heights.len() / 2) {
        return fine(*middle);
    }
    let corners = level.structure.faces.iter().flat_map(points);
    let low = corners.map(|p| p[2]).fold(f32::INFINITY, f32::min);
    if low.is_finite() { fine(low) } else { 0.0 }
}

/// A face of a level that is seen from above.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Seen {
    pub at: [Vec3; 3],
    /// Into the level's materials.
    pub material: u16,
    pub matter: Matter,
}

/// A level from above.
#[derive(Clone, Debug, PartialEq)]
pub struct Top {
    /// Round everything that is drawn, the sky left out.
    pub bounds: [Vec3; 2],
    /// The lowest first, so that drawing them in order gives the picture.
    pub faces: Vec<Seen>,
}

/// The faces of `level` that look up. `below` leaves out what is wholly above
/// that height, to see under a roof.
pub fn top(level: &Level, words: &Words, below: Option<f32>) -> Top {
    let materials = &level.structure.materials;
    let matters: Vec<Matter> = materials.iter().map(|m| matter(m, words)).collect();
    let mut out = Top {
        bounds: EMPTY,
        faces: Vec::new(),
    };
    for face in &level.structure.faces {
        let is = matters.get(usize::from(face.material)).copied();
        let is = is.unwrap_or(Matter::Unseen);
        if is == Matter::Unseen {
            continue;
        }
        let at = points(face);
        at.into_iter().for_each(|p| grow(&mut out.bounds, p));
        let up: f32 = face.corners.iter().map(|c| c.normal[2]).sum();
        let low = at.iter().map(|p| p[2]).fold(f32::INFINITY, f32::min);
        if up < 3.0 * UP || below.is_some_and(|b| low > b) {
            continue;
        }
        out.faces.push(Seen {
            at,
            material: face.material,
            matter: is,
        });
    }
    let height = |f: &Seen| f.at.iter().map(|p| p[2]).fold(f32::NEG_INFINITY, f32::max);
    out.faces.sort_by(|a, b| height(a).total_cmp(&height(b)));
    if out.bounds == EMPTY {
        out.bounds = [[0.0; 3]; 2];
    }
    out
}

/// How high a level is, place by place.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Heights {
    /// The lowest corner of the first cell.
    pub corner: [f32; 2],
    /// How wide a cell is.
    pub cell: f32,
    pub across: usize,
    pub deep: usize,
    /// The highest face at the middle of each cell, `None` where there is
    /// nothing: along +x, then +y.
    pub at: Vec<Option<f32>>,
}

impl Top {
    /// Its heights, with `most` cells along its longer way.
    pub fn heights(&self, most: usize) -> Heights {
        let [low, high] = self.bounds;
        let size = [high[0] - low[0], high[1] - low[1]];
        let cell = (size[0].max(size[1]) / most.max(1) as f32).max(1e-3);
        let count = |x: f32| ((x / cell).ceil() as usize).clamp(1, most.max(1));
        let [across, deep] = size.map(count);
        let mut at = vec![None; across * deep];
        for face in &self.faces {
            let near = |k: usize, n: usize| {
                let of = face.at.map(|p| (p[k] - low[k]) / cell);
                let from = of.into_iter().fold(f32::INFINITY, f32::min);
                let to = of.into_iter().fold(f32::NEG_INFINITY, f32::max);
                (from.floor().max(0.0) as usize)..((to.ceil().max(0.0) as usize).min(n))
            };
            for j in near(1, deep) {
                for i in near(0, across) {
                    let middle = [i, j].map(|n| (n as f32 + 0.5) * cell);
                    let p = [low[0] + middle[0], low[1] + middle[1]];
                    let Some(z) = height_at(face.at, p) else {
                        continue;
                    };
                    let had: &mut Option<f32> = &mut at[j * across + i];
                    *had = Some(had.map_or(z, |h| h.max(z)));
                }
            }
        }
        Heights {
            corner: [low[0], low[1]],
            cell,
            across,
            deep,
            at,
        }
    }
}

/// The height of a face over or under `p`, if it is there.
fn height_at([a, b, c]: [Vec3; 3], p: [f32; 2]) -> Option<f32> {
    let twice = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| {
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    };
    let flat = |p: Vec3| [p[0], p[1]];
    let all = twice(flat(a), flat(b), flat(c));
    if all.abs() < 1e-9 {
        return None;
    }
    let of = [
        twice(flat(b), flat(c), p) / all,
        twice(flat(c), flat(a), p) / all,
        twice(flat(a), flat(b), p) / all,
    ];
    let inside = of.iter().all(|x| *x >= -1e-4);
    inside.then(|| of[0] * a[2] + of[1] * b[2] + of[2] * c[2])
}

/// What a half holds, in numbers.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Holds {
    /// Width, depth and height, in world units.
    pub size: Vec3,
    pub triangles: usize,
    /// Of what is drawn.
    pub materials: usize,
    /// Faces that stop things, as the level has them. The map's build joins
    /// some of them.
    pub solids: usize,
    /// Of those, the ones that are never drawn.
    pub unseen_solids: usize,
    pub things: Vec<(ThingKind, usize)>,
    /// Doors, switches and teleporters whose other half is left behind.
    pub parted: usize,
}

impl Holds {
    /// What a cut would hold, without cutting it into the pack.
    pub fn of(level: &Level, recipe: &Recipe, words: &Words) -> Holds {
        let words = &words.of(recipe.kind);
        let taken = take(level, recipe, words);
        let settled = Settled {
            collided: collide(level, recipe, &taken, &Default::default(), words),
            along: along(level, recipe, &taken, words),
            ..Settled::default()
        };
        Holds::settled(level, &taken, &settled)
    }

    fn settled(level: &Level, taken: &Taken, settled: &Settled) -> Holds {
        let used: BTreeSet<u16> = taken.faces.iter().map(|f| f.face.material).collect();
        let solids = &settled.collided.collision.solids;
        let along: &Along = &settled.along;
        Holds {
            size: taken.size(),
            triangles: taken.faces.len(),
            materials: used.len(),
            solids: solids.len(),
            unseen_solids: unseen(solids),
            things: along.counts(level),
            parted: along.one_ended.len() + along.parted.len(),
        }
    }

    /// What one in the pack holds.
    pub fn packed(packed: &Packed) -> Holds {
        let s = &packed.summary;
        Holds {
            size: s.size,
            triangles: s.triangles,
            materials: packed.materials.len(),
            solids: s.solid_faces,
            unseen_solids: unseen(&packed.collision.solids),
            things: s.things.clone(),
            parted: s.parted,
        }
    }
}

fn unseen(solids: &[collide::Solid]) -> usize {
    let is = |s: &&collide::Solid| s.flags & collide::INVISIBLE != 0;
    solids.iter().filter(is).count()
}

/// Whether `p` is on the side a half keeps.
pub fn owns(recipe: &Recipe, p: Vec3) -> bool {
    let half = recipe.cut.iter().find_map(Convex::new);
    half.is_some_and(|h| h.owns(p))
}

#[cfg(test)]
#[path = "half_tests.rs"]
mod tests;

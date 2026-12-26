//! What of the level's collision comes along with a structure
//! (docs/apps/studio/structure-pack.md, "Collision").
//!
//! The level's own collision, never one made from the picture: a structure
//! keeps its ramps over stairs, its ladders and its low walls. Only the
//! pieces that close a hole are solid as they are drawn, since a piece has
//! no collision of its own.

use std::collections::{BTreeMap, BTreeSet};

use building_kit::Material;
use mesh_edit::math::{Vec3, add, scale};

use crate::close::Closed;
use crate::level::{Level, placement, points};
use crate::matter::{Matter, Words, matter};
use crate::near::{Near, places};
use crate::recipe::Recipe;
use crate::take::{Taken, Volumes};
use crate::volume::{Node, area, ring, whole};

/// A solid face shows from both sides.
pub const TWO_SIDED: u8 = 0x01;
/// It stops things and is never drawn.
pub const INVISIBLE: u8 = 0x02;
/// A ladder.
pub const CLIMBABLE: u8 = 0x04;
/// It can break.
pub const BREAKABLE: u8 = 0x08;

/// A solid this near a face of the structure is the structure's.
const ITS_OWN: f32 = 0.5;
/// A drawn face with nothing solid this near can be walked through.
const BEHIND: f32 = 0.3;

/// A flat face that stops things.
#[derive(Clone, Debug, PartialEq)]
pub struct Solid {
    /// Its corners in order, convex.
    pub ring: Vec<Vec3>,
    /// Into [`Collision::materials`]; none has no shader.
    pub material: Option<u16>,
    /// As the level has them.
    pub flags: u8,
    /// The placed object it belongs to.
    pub placement: Option<u32>,
}

impl Solid {
    fn is(&self, flag: u8) -> bool {
        self.flags & flag != 0
    }

    fn middle(&self) -> Vec3 {
        let sum = self.ring.iter().fold([0.0; 3], |sum, p| add(sum, *p));
        scale(sum, 1.0 / self.ring.len().max(1) as f32)
    }

    fn triangles(&self) -> impl Iterator<Item = [Vec3; 3]> + '_ {
        (1..self.ring.len().saturating_sub(1))
            .map(|k| [self.ring[0], self.ring[k], self.ring[k + 1]])
    }
}

/// What stops things in a level, or in a structure.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Collision {
    /// Shaders, by path.
    pub materials: Vec<String>,
    pub solids: Vec<Solid>,
}

/// A solid inside the volume with nothing of the structure near it.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Apart {
    pub at: Vec3,
    pub area: f32,
    pub invisible: bool,
}

/// A structure's collision and what is wrong with it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Collided {
    pub collision: Collision,
    /// Solids of the level that were split.
    pub split: usize,
    /// Solids of ground inside the volume, left behind.
    pub ground: usize,
    /// Left behind: most are the walls that keep players in the level.
    pub apart: Vec<Apart>,
    pub ladders: usize,
    pub breakable: usize,
    /// How much of what is drawn can be walked through, the objects that
    /// are not solid at all left out.
    pub open: f32,
    /// The placed objects that are not solid.
    pub open_objects: Vec<u32>,
}

/// The collision of a structure taken out of `level` as `recipe` says. A
/// level read without collision gives none, and no complaints.
pub fn collide(
    level: &Level,
    recipe: &Recipe,
    taken: &Taken,
    closed: &Closed,
    words: &Words,
) -> Collided {
    let mut out = Collided::default();
    if level.collision.solids.is_empty() {
        return out;
    }
    let ground: Vec<bool> = level
        .collision
        .materials
        .iter()
        .map(|m| {
            let is = matter(&Material::new(m, false), words);
            matches!(is, Matter::Ground | Matter::Plant | Matter::Water)
        })
        .collect();
    let cut = Volumes::new(level, &recipe.cut, false);
    let leave = Volumes::new(level, &recipe.leave.volumes, true);
    let objects: BTreeSet<u32> = taken.placements.iter().copied().collect();
    let its_own = Near::new(ITS_OWN, taken.faces.iter().map(|f| points(&f.face)));
    let mut names = Names::new(&level.collision.materials);

    for solid in &level.collision.solids {
        if let Some(number) = solid.placement {
            if objects.contains(&number) {
                out.keep(solid, solid.ring.clone(), &mut names);
            }
            continue;
        }
        let whole_ring = ring(&solid.ring);
        let inside = if cut.in_a_room(level, solid.middle()) {
            vec![whole_ring]
        } else {
            cut.split(whole_ring).0
        };
        let inside: Vec<Vec<Node>> = inside
            .into_iter()
            .flat_map(|p| leave.split(p).1)
            .filter(|p| !leave.in_a_room(level, middle(p)))
            .collect();
        if inside.is_empty() {
            continue;
        }
        let is_ground = solid.material.and_then(|m| ground.get(usize::from(m)));
        if is_ground == Some(&true) && !recipe.keep_ground {
            out.ground += 1;
            continue;
        }
        let mut parts = 0;
        for part in &inside {
            if area(part) < 1e-6 {
                continue;
            }
            if near(part, &its_own) {
                parts += 1;
                out.keep(solid, part.iter().map(|n| n.at).collect(), &mut names);
            } else {
                out.apart.push(Apart {
                    at: middle(part),
                    area: area(part),
                    invisible: solid.is(INVISIBLE),
                });
            }
        }
        out.split += usize::from(parts > 0 && inside.iter().flatten().any(|n| n.cut.is_some()));
    }
    let patches = closed.closed.iter().flat_map(|(_, patches)| patches);
    for patch in patches.flat_map(|p| &p.faces) {
        let drawn = &level.structure.materials[usize::from(patch.face.material)];
        if !matter(drawn, words).belongs() {
            continue;
        }
        let material = Some(names.of(&drawn.name));
        out.collision.solids.push(Solid {
            ring: points(&patch.face).to_vec(),
            material,
            flags: 0,
            placement: None,
        });
    }
    out.collision.materials = names.used;
    out.look_behind(level, taken, words);
    out
}

fn middle(part: &[Node]) -> Vec3 {
    let sum = part.iter().fold([0.0; 3], |sum, n| add(sum, n.at));
    scale(sum, 1.0 / part.len().max(1) as f32)
}

/// Whether some of a solid is beside a face of the structure.
fn near(part: &[Node], faces: &Near) -> bool {
    let fan = (1..part.len().saturating_sub(1)).map(|k| [part[0].at, part[k].at, part[k + 1].at]);
    fan.flat_map(places).any(|p| faces.to(p).is_some())
}

impl Collided {
    fn keep(&mut self, of: &Solid, ring: Vec<Vec3>, names: &mut Names) {
        self.ladders += usize::from(of.is(CLIMBABLE));
        self.breakable += usize::from(of.is(BREAKABLE));
        self.collision.solids.push(Solid {
            ring,
            material: of.material.and_then(|m| names.kept(m)),
            ..*of
        });
    }

    /// Measures what is drawn with nothing solid behind it.
    fn look_behind(&mut self, level: &Level, taken: &Taken, words: &Words) {
        let solid = self.collision.solids.iter().flat_map(Solid::triangles);
        let solid = Near::new(BEHIND, solid);
        // By object: all of it, and what is not solid.
        let mut objects: BTreeMap<u32, [f32; 2]> = BTreeMap::new();
        for f in &taken.faces {
            let is = matter(
                &level.structure.materials[usize::from(f.face.material)],
                words,
            );
            if !matches!(is, Matter::Built | Matter::Glass) {
                continue;
            }
            let p = points(&f.face);
            let at = places(p);
            let open = at.iter().filter(|p| solid.to(**p).is_none()).count();
            let all = area(&whole(p));
            let open = all * open as f32 / at.len().max(1) as f32;
            match placement(&f.face) {
                None => self.open += open,
                Some(number) => {
                    let of = objects.entry(number).or_default();
                    of[0] += all;
                    of[1] += open;
                }
            }
        }
        for (number, [all, open]) in objects {
            if open > 0.9 * all {
                self.open_objects.push(number);
            } else {
                self.open += open;
            }
        }
    }
}

/// The materials a structure uses, numbered as they come.
struct Names<'a> {
    level: &'a [String],
    used: Vec<String>,
}

impl<'a> Names<'a> {
    fn new(level: &'a [String]) -> Names<'a> {
        Names {
            level,
            used: Vec::new(),
        }
    }

    fn of(&mut self, name: &str) -> u16 {
        let had = self.used.iter().position(|n| n == name);
        had.unwrap_or_else(|| {
            self.used.push(name.to_string());
            self.used.len() - 1
        }) as u16
    }

    fn kept(&mut self, material: u16) -> Option<u16> {
        let level = self.level;
        level.get(usize::from(material)).map(|name| self.of(name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{STONE, Sketch, recipe};
    use crate::recipe::Volume;
    use crate::take::take;
    use building_kit::Part;

    const WALL: &str = r"shaders\human\stone_wall";

    fn solid(ring: &[Vec3], material: Option<u16>, flags: u8) -> Solid {
        Solid {
            ring: ring.to_vec(),
            material,
            flags,
            placement: None,
        }
    }

    /// A wall along x with its collision, some ground and one invisible wall
    /// far off.
    fn wall() -> Level {
        let mut s = Sketch::new();
        let across = |to: f32| {
            [
                [0.0, 0.0, 0.0],
                [to, 0.0, 0.0],
                [to, 0.0, 3.0],
                [0.0, 0.0, 3.0],
            ]
        };
        s.quad(across(10.0), STONE);
        let mut level = s.level();
        level.collision.materials = vec![r"shaders\rough_ground".into(), WALL.into()];
        let flat = [
            [-5.0, -5.0, 0.0],
            [15.0, -5.0, 0.0],
            [15.0, 5.0, 0.0],
            [-5.0, 5.0, 0.0],
        ];
        let far = across(10.0).map(|p| [p[0], 3.0, p[2]]);
        level.collision.solids = vec![
            solid(&flat, Some(0), 0),
            solid(&across(10.0), Some(1), TWO_SIDED),
            solid(&far, None, INVISIBLE),
        ];
        level
    }

    fn volume(to: f32) -> Recipe {
        recipe(vec![Volume::Prism {
            prism: vec![[-1.0, -4.0], [to, -4.0], [to, 4.0], [-1.0, 4.0]],
            from: -1.0,
            to: 5.0,
        }])
    }

    fn collided(level: &Level, recipe: &Recipe) -> Collided {
        let words = Words::default();
        let taken = take(level, recipe, &words);
        collide(level, recipe, &taken, &Closed::default(), &words)
    }

    #[test]
    fn a_wall_brings_its_collision_and_leaves_the_grounds() {
        let level = wall();
        let c = collided(&level, &volume(4.0));
        assert_eq!((c.ground, c.split, c.collision.solids.len()), (1, 1, 1));
        let kept = &c.collision.solids[0];
        assert_eq!((kept.material, kept.flags), (Some(0), TWO_SIDED));
        assert_eq!(c.collision.materials, [WALL]);
        assert!(kept.ring.iter().all(|p| p[0] <= 4.0 + 1e-4));
        assert_eq!(kept.ring.len(), 4);
        // The far wall keeps players in the level: it is no part of this.
        assert_eq!(c.apart.len(), 1);
        assert!(c.apart[0].invisible && (c.apart[0].area - 12.0).abs() < 1e-3);
        assert_eq!(c.open, 0.0);
    }

    #[test]
    fn what_can_be_walked_through_is_measured() {
        let mut level = wall();
        level.collision.solids.remove(1);
        let c = collided(&level, &volume(12.0));
        assert!((c.open - 30.0).abs() < 1e-3, "{}", c.open);
        // A level read without collision has nothing to say.
        level.collision = Collision::default();
        assert_eq!(collided(&level, &volume(12.0)), Collided::default());
    }

    #[test]
    fn an_object_brings_all_of_its_own() {
        let mut s = Sketch::new();
        s.part = Part::Object(4);
        s.cuboid([0.0; 3], [2.0, 2.0, 2.0], STONE);
        s.part = Part::Object(9);
        s.cuboid([5.0, 0.0, 0.0], [7.0, 2.0, 2.0], STONE);
        let mut level = s.level();
        let ladder = [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [2.0, 0.0, 2.0]];
        level.collision.materials = vec![WALL.into()];
        level.collision.solids = vec![
            Solid {
                placement: Some(4),
                ..solid(&ladder, Some(0), CLIMBABLE)
            },
            Solid {
                placement: Some(30),
                ..solid(&ladder, Some(0), 0)
            },
        ];
        let c = collided(&level, &volume(9.0));
        assert_eq!((c.collision.solids.len(), c.ladders), (1, 1));
        assert_eq!(c.open_objects, [9]);
        assert!(c.open > 15.0);
    }
}

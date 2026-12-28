//! A building as a level takes one: the same as a structure of the player's
//! pack, and how the ground meets it.

use std::collections::BTreeMap;

use building_kit::geom::{Vec2, Vec3};
use building_kit::{Face, Material, MaterialKind, Part};
use structure_pack::collide::{Collision, Solid};
use structure_pack::pack::{Drawn, Look, Packed, Summary};
use structure_pack::recipe::Recipe;

use crate::grow::Styled;
use crate::hold::Held;
use crate::judge::{judge, stops};
use crate::mass::{Mass, crossing};
use crate::walk::{self, WayIn};

/// How far over the ground its walls are measured, so that one that begins
/// at the ground is found.
const OVER: f32 = 0.01;
/// Two ends nearer than this are one.
const SAME: f32 = 1.0 / 256.0;
/// A smaller way round, in square units, is a post or a pipe: the ground
/// runs through it.
const POST: f32 = 1.0;
/// A corner nearer than this to the line past it is none.
const STRAIGHT: f32 = 0.005;
/// A floor from this far under the ground to this far over it is one that
/// takes the ground's place.
const FLOOR: [f32; 2] = [-6.0, 1.5];
/// Places a side looked at for a floor, at most, and how far apart at least.
const LOOKED: usize = 32;
const APART: f32 = 0.5;
/// The share of the rooms that may lack a floor.
const BARE: f32 = 0.02;

/// How the ground meets a building: ways round it, level with the ground.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Footing {
    /// It has a floor of its own inside: the ground ends here.
    pub rims: Vec<Vec<Vec3>>,
    /// The ground is the floor inside, or it is open there: the ground is
    /// made level and runs through.
    pub pads: Vec<Vec<Vec3>>,
}

/// Where a building's own space lies when it stands: its middle over 0,0 and
/// its front to +x.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Frame {
    pub middle: Vec2,
    /// Level and one long.
    pub front: Vec2,
}

impl Frame {
    /// A direction of the building's.
    pub fn vector(&self, [x, y, z]: Vec3) -> Vec3 {
        let [c, s] = self.front;
        [c * x + s * y, c * y - s * x, z]
    }

    /// A place of the building's.
    pub fn point(&self, [x, y, z]: Vec3) -> Vec3 {
        self.vector([x - self.middle[0], y - self.middle[1], z])
    }

    /// The building's own direction for one of [`Frame::vector`]'s.
    pub fn own_vector(&self, [x, y, z]: Vec3) -> Vec3 {
        let [c, s] = self.front;
        [c * x - s * y, s * x + c * y, z]
    }

    /// The building's own place for one of [`Frame::point`]'s.
    pub fn own(&self, p: Vec3) -> Vec3 {
        let [x, y, z] = self.own_vector(p);
        [x + self.middle[0], y + self.middle[1], z]
    }
}

/// A building ready to stand in a level.
#[derive(Clone, Debug)]
pub struct Standing {
    pub packed: Packed,
    /// The [`Footing::pads`], in the same space.
    pub pads: Vec<Vec<Vec3>>,
}

impl Styled {
    /// The materials a building is made of.
    pub fn materials_of(&self, held: &Held) -> Vec<u16> {
        used(&held.mass)
    }

    pub fn frame(&self, held: &Held) -> Frame {
        let [low, high] = held.mass.bounds();
        Frame {
            middle: [0, 1].map(|k| 0.5 * (low[k] + high[k])),
            front: self.sources[held.base].front,
        }
    }

    /// Where a player goes into a building, as it stands: its middle over 0,0
    /// and its front to +x. `None` when there is no way in.
    pub fn way_in(&self, held: &Held) -> Option<WayIn> {
        let way = walk::way_in(&held.mass, &stops(&self.materials))?;
        let frame = self.frame(held);
        let [x, y, _] = frame.vector([way.to[0], way.to[1], 0.0]);
        Some(WayIn {
            door: frame.point(way.door),
            to: [x, y],
            path: way.path.into_iter().map(|p| frame.point(p)).collect(),
            beside: frame.point(way.beside),
        })
    }

    /// A building as the pack holds a structure: on the ground, its middle
    /// over 0,0 and its front to +x. `key` is its own name in the player's
    /// folder, and `picture` what each material is drawn with.
    pub fn standing(
        &self,
        held: &Held,
        key: &str,
        name: &str,
        picture: &dyn Fn(u16) -> Option<Drawn>,
    ) -> Standing {
        let mut recipe = self.sources[held.base].recipe.clone();
        (recipe.key, recipe.name) = (key.into(), name.into());
        recipe.part_of = None;
        packed(&held.mass, &self.materials, &self.frame(held), recipe, picture)
    }
}

fn used(mass: &Mass) -> Vec<u16> {
    let mut out: Vec<u16> = mass.skins.iter().map(|s| s.material).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// A building's faces as the pack holds a structure: on the ground, moved to
/// `frame`. `recipe` is what it goes by, `all` its materials and `picture`
/// what each is drawn with.
pub fn packed(
    mass: &Mass,
    all: &[Material],
    frame: &Frame,
    recipe: Recipe,
    picture: &dyn Fn(u16) -> Option<Drawn>,
) -> Standing {
    let [low, high] = mass.bounds();
    let turned = |v: Vec3| frame.vector(v);
    let placed = |p: Vec3| frame.point(p);

    let used = used(mass);
    let number = |id: u16| used.binary_search(&id).unwrap_or(0) as u16;
    let look = |id: &u16| Look::new(&all[usize::from(*id)], picture(*id));
    let materials: Vec<Look> = used.iter().map(look).collect();
    let mut faces = Vec::with_capacity(mass.skins.len());
    let mut solids = Vec::new();
    for skin in &mass.skins {
        let mut corners = skin.corners;
        for at in &mut corners {
            at.position = placed(at.position);
            at.normal = turned(at.normal);
        }
        let material = number(skin.material);
        if is_solid(&materials[usize::from(material)]) {
            solids.push(Solid {
                ring: corners.map(|c| c.position).to_vec(),
                material: Some(material),
                flags: 0,
                placement: None,
            });
        }
        faces.push(Face {
            corners,
            material,
            part: skin.object.map_or(Part::Room(0), Part::Object),
        });
    }
    let rings = |list: Vec<Vec<Vec3>>| -> Vec<Vec<Vec3>> {
        let ring = |r: Vec<Vec3>| r.into_iter().map(placed).collect();
        list.into_iter().map(ring).collect()
    };
    let Footing { rims, pads } = footing(mass);
    let (rims, pads) = (rings(rims), rings(pads));
    let sides = [0, 1, 2].map(|k| high[k] - low[k]);
    let size = turned(sides).map(f32::abs);
    let missing = materials.iter().filter(|m| m.picture.is_none());
    let summary = Summary {
        recipe,
        from: "The Building tool".into(),
        size,
        triangles: faces.len(),
        objects: 0,
        holes_closed: 0,
        holes_left: usize::from(judge(mass, all).holes > 0.0),
        joints: 0,
        rims: rims.len(),
        solid_faces: solids.len(),
        ladders: 0,
        open: 0.0,
        open_objects: 0,
        things: Vec::new(),
        parted: 0,
        missing: missing.map(|m| m.shader.clone()).collect(),
    };
    let packed = Packed {
        summary,
        faces,
        openings: Vec::new(),
        collision: Collision {
            materials: materials.iter().map(|m| m.shader.clone()).collect(),
            solids,
        },
        materials,
        things: Vec::new(),
        rims,
        joints: Vec::new(),
    };
    Standing { packed, pads }
}

/// Plants, cracks and what is only seen through are walked through, but not
/// glass.
fn is_solid(look: &Look) -> bool {
    match look.kind {
        MaterialKind::Dressing => false,
        MaterialKind::Clear => look.shader.to_ascii_lowercase().contains("glass"),
        _ => true,
    }
}

/// How the ground meets a building.
pub fn footing(mass: &Mass) -> Footing {
    let rings = rings(mass);
    let mut outer: Vec<&Vec<Vec2>> = rings.iter().filter(|r| area(r) >= POST).collect();
    outer.sort_by(|a, b| area(b).total_cmp(&area(a)));
    let mut kept: Vec<&Vec<Vec2>> = Vec::new();
    for ring in outer {
        // One that is in another, or runs through it, meets no ground.
        let is_apart = |k: &&Vec<Vec2>| {
            !ring.iter().any(|p| is_inside(k, *p)) && !k.iter().any(|p| is_inside(ring, *p))
        };
        if kept.iter().all(is_apart) {
            kept.push(ring);
        }
    }
    let mut out = Footing::default();
    for ring in kept {
        let level = ring.iter().map(|[x, y]| [*x, *y, 0.0]).collect();
        if has_floor(mass, ring, &rings) {
            out.rims.push(level);
        } else {
            out.pads.push(level);
        }
    }
    if out == Footing::default()
        && let Some(([low, high], _)) = mass.standing()
    {
        let [x, y, u, v] = [low[0], low[1], high[0], high[1]];
        out.pads
            .push(vec![[x, y, 0.0], [u, y, 0.0], [u, v, 0.0], [x, v, 0.0]]);
    }
    out
}

/// Whether the rooms inside `outer` have a floor that takes the ground's
/// place. A wall's own thickness needs none.
fn has_floor(mass: &Mass, outer: &[Vec2], rings: &[Vec<Vec2>]) -> bool {
    let (low, high) = around(outer);
    let step = [0, 1].map(|k| ((high[k] - low[k]) / LOOKED as f32).max(APART));
    let mut bare = Vec::new();
    let mut all = 0;
    for j in 0..LOOKED {
        for i in 0..LOOKED {
            let p = [
                low[0] + (i as f32 + 0.5) * step[0],
                low[1] + (j as f32 + 0.5) * step[1],
            ];
            if p[0] > high[0] || p[1] > high[1] || !is_inside(outer, p) {
                continue;
            }
            all += 1;
            let deep: i32 = rings
                .iter()
                .filter(|r| is_inside(r, p))
                .map(|r| if area(r) > 0.0 { 1 } else { -1 })
                .sum();
            if deep <= 0 {
                bare.push(p);
            }
        }
    }
    for s in &mass.skins {
        let [a, b, c] = s.points();
        let n = s.normal();
        let is_floor = n[2] > 0.7 * (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt()
            && [a, b, c]
                .iter()
                .all(|p| p[2] >= FLOOR[0] && p[2] <= FLOOR[1]);
        if is_floor {
            let on = [[a[0], a[1]], [b[0], b[1]], [c[0], c[1]]];
            bare.retain(|p| !is_inside(&on, *p));
        }
    }
    bare.len() as f32 <= BARE * all as f32
}

/// Twice nothing round a ring clockwise is below 0: a hole.
fn area(ring: &[Vec2]) -> f32 {
    let next = |i: usize| ring[(i + 1) % ring.len()];
    let twice = |(i, p): (usize, &Vec2)| p[0] * next(i)[1] - next(i)[0] * p[1];
    0.5 * ring.iter().enumerate().map(twice).sum::<f32>()
}

fn around(ring: &[Vec2]) -> (Vec2, Vec2) {
    let (mut low, mut high) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
    for p in ring {
        for k in 0..2 {
            low[k] = low[k].min(p[k]);
            high[k] = high[k].max(p[k]);
        }
    }
    (low, high)
}

fn is_inside(ring: &[Vec2], p: Vec2) -> bool {
    let mut inside = false;
    for (i, a) in ring.iter().enumerate() {
        let b = ring[(i + 1) % ring.len()];
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let x = a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
            inside ^= p[0] < x;
        }
    }
    inside
}

/// The ways round a building where the ground cuts it, counter-clockwise
/// round what is solid.
fn rings(mass: &Mass) -> Vec<Vec<Vec2>> {
    let key = |p: Vec2| p.map(|x| (x / SAME).round() as i64);
    let mut from: BTreeMap<[i64; 2], Vec<[Vec2; 2]>> = BTreeMap::new();
    for s in &mass.skins {
        let c = &s.corners;
        let mut ends = Vec::new();
        for i in 0..3 {
            let (a, b) = (&c[i], &c[(i + 1) % 3]);
            if (a.position[2] > OVER) != (b.position[2] > OVER) {
                let p = crossing(a, b, 2, OVER).position;
                ends.push([p[0], p[1]]);
            }
        }
        let [a, b] = ends[..] else { continue };
        if key(a) == key(b) {
            continue;
        }
        // The solid is on the left of whoever walks it.
        let n = s.normal();
        let along = (b[0] - a[0]) * -n[1] + (b[1] - a[1]) * n[0];
        let [a, b] = if along >= 0.0 { [a, b] } else { [b, a] };
        from.entry(key(a)).or_default().push([a, b]);
    }
    let mut out = Vec::new();
    while let Some(start) = from.keys().next().copied() {
        let mut walk: Vec<Vec2> = Vec::new();
        let mut been: Vec<[i64; 2]> = Vec::new();
        let mut at = start;
        loop {
            if let Some(i) = been.iter().position(|b| *b == at) {
                out.push(walk.split_off(i));
                been.truncate(i);
            }
            let Some(next) = from.get_mut(&at).and_then(Vec::pop) else {
                break;
            };
            walk.push(next[0]);
            been.push(at);
            at = key(next[1]);
        }
        from.retain(|_, list| !list.is_empty());
    }
    let mut out: Vec<Vec<Vec2>> = out.into_iter().map(straightened).collect();
    out.retain(|r| r.len() > 2);
    out
}

/// A ring without the corners its triangles left along a straight wall.
fn straightened(mut ring: Vec<Vec2>) -> Vec<Vec2> {
    let mut i = 0;
    while ring.len() > 2 && i < ring.len() {
        let n = ring.len();
        let (a, p, b) = (ring[(i + n - 1) % n], ring[i], ring[(i + 1) % n]);
        let [x, y] = [b[0] - a[0], b[1] - a[1]];
        let long = (x * x + y * y).sqrt();
        let off = (x * (p[1] - a[1]) - y * (p[0] - a[0])).abs();
        if off <= STRAIGHT * long {
            ring.remove(i);
        } else {
            i += 1;
        }
    }
    ring
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{BAY, hall, quad, source};
    use building_kit::Material;

    /// Four walls half a unit thick, 10 by 8, with a roof and no floor.
    fn room() -> Mass {
        let mut m = Mass::default();
        let out = [[0.0, 0.0], [10.0, 0.0], [10.0, 8.0], [0.0, 8.0]];
        let within = [[0.5, 0.5], [0.5, 7.5], [9.5, 7.5], [9.5, 0.5]];
        for ring in [out, within] {
            for i in 0..4 {
                let ([a, b], [c, d]) = (ring[i], ring[(i + 1) % 4]);
                quad(
                    &mut m,
                    [[a, b, -1.0], [c, d, -1.0], [c, d, 4.0], [a, b, 4.0]],
                );
            }
        }
        m
    }

    fn floor(m: &mut Mass, z: f32) {
        quad(
            m,
            [[0.5, 0.5, z], [9.5, 0.5, z], [9.5, 7.5, z], [0.5, 7.5, z]],
        );
    }

    #[test]
    fn ground_runs_through_a_room_with_no_floor_and_ends_at_one_that_has() {
        let mut m = room();
        let bare = footing(&m);
        assert_eq!((bare.rims.len(), bare.pads.len()), (0, 1));
        assert_eq!(bare.pads[0].len(), 4, "{:?}", bare.pads);
        // One far up is a gallery, and the ground is still the floor.
        floor(&mut m, 3.0);
        assert_eq!(footing(&m), bare);
        floor(&mut m, 0.2);
        let laid = footing(&m);
        assert_eq!(laid.rims, bare.pads);
        assert!(laid.pads.is_empty());
        assert!(laid.rims[0].iter().all(|p| p[2] == 0.0));
    }

    #[test]
    fn a_solid_body_ends_the_ground_and_nothing_at_all_levels_it() {
        let solid = footing(&source("hall", hall(2)).mass);
        assert_eq!((solid.rims.len(), solid.pads.len()), (1, 0));
        // A roof on nothing: the ground under it is made level.
        let mut m = Mass::default();
        floor(&mut m, 3.0);
        let pad = footing(&m);
        assert_eq!((pad.rims.len(), pad.pads.len()), (0, 1));
    }

    #[test]
    fn it_stands_as_a_structure_of_the_pack_does() {
        let stone = Material::new("stone_wall", false);
        let styled = Styled::new(vec![source("hall-1", hall(3))], vec![stone]);
        let held = styled.hold(0, &[]).unwrap();
        let of = |m: u16| {
            (m == 0).then(|| Drawn {
                file: "textures/a.png".into(),
                cut_out: true,
            })
        };
        let made = styled.standing(&held, "temple-1", "Temple", &of);
        let p = &made.packed;
        assert_eq!(p.faces.len(), held.mass.skins.len());
        assert_eq!(p.collision.solids.len(), p.faces.len());
        assert_eq!(p.summary.recipe.key, "temple-1");
        assert_eq!(p.materials[0].picture.as_deref(), Some("textures/a.png"));
        assert!(p.materials[0].cut_out);
        assert!(p.summary.missing.is_empty());
        let long = p.summary.size[0].max(p.summary.size[1]);
        assert!((long - 3.0 * BAY).abs() < 1e-3);
        let points = p.faces.iter().flat_map(|f| f.corners).map(|c| c.position);
        let far = points
            .map(|p| p[0].abs().max(p[1].abs()))
            .fold(0.0, f32::max);
        assert!((far - 0.5 * long).abs() < 1e-3, "{far}");
        let read = Packed::decode(&p.encode()).unwrap();
        assert_eq!(&read, p);
    }
}

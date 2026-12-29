//! A recipe's faces out of a level.
//!
//! A room's faces are split where the volume ends. A placed object comes
//! whole or not at all. Ground, plants, water and sky stay behind. A
//! whole level is all of it but the sky. Every
//! edge a split made is kept with the side of the volume that made it, so
//! closing the cut later never mistakes it for an edge that was open in the
//! level already.

use std::collections::{BTreeMap, BTreeSet};

use building_kit::{Corner, Face, Part};
use mesh_edit::math::{Vec3, cross, length, normalize, sub};

use crate::hang::flat_sides;
use crate::level::{EMPTY, Level, Light, grow, placement, points};
use crate::matter::{Matter, Words, matter};
use crate::recipe::{Recipe, Volume};
use crate::volume::{Convex, Node, Side, area, whole};

/// A face of a structure.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TakenFace {
    pub face: Face,
    /// The level's face it is, or is part of.
    pub from: u32,
    /// How much of each corner of that face each corner is; `None` for the
    /// face as it was.
    pub of: Option<[Vec3; 3]>,
}

/// An edge a split made, with the structure on one side of it only.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct CutEdge {
    /// Into [`Taken::faces`].
    pub face: u32,
    /// From this corner of it to the next.
    pub corner: u8,
    pub side: Side,
}

/// A structure, in the level's own space.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Taken {
    pub faces: Vec<TakenFace>,
    pub cuts: Vec<CutEdge>,
    /// The placed objects that came along.
    pub placements: Vec<u32>,
    /// Placed objects partly inside and left behind.
    pub straddling: Vec<u32>,
    /// Faces of the level that were split.
    pub split: usize,
    /// Faces of ground inside the volume, left behind.
    pub ground: usize,
    /// The box round it.
    pub bounds: [Vec3; 2],
    /// The box round it and the ground that was left behind.
    pub around: [Vec3; 2],
    pub area: f32,
}

impl Taken {
    /// How the level lights a face, when it does.
    pub fn lightmap(&self, level: &Level, face: usize) -> Option<Light> {
        let taken = &self.faces[face];
        let whole = (*level.lightmap.get(taken.from as usize)?)?;
        Some(match &taken.of {
            None => whole,
            Some(of) => Light {
                at: of.map(|of| mix(&of, &whole.at)),
                ..whole
            },
        })
    }

    pub fn size(&self) -> Vec3 {
        std::array::from_fn(|k| (self.bounds[1][k] - self.bounds[0][k]).max(0.0))
    }
}

/// A value at a corner, from its value at each corner of the whole face.
fn mix<const N: usize>(of: &Vec3, values: &[[f32; N]; 3]) -> [f32; N] {
    std::array::from_fn(|k| of[0] * values[0][k] + of[1] * values[1][k] + of[2] * values[2][k])
}

/// The volumes of one of a recipe's lists, and the rooms it names.
pub(crate) struct Volumes {
    shapes: Vec<(u16, Convex)>,
    rooms: BTreeSet<u32>,
    /// Into the level's faces.
    flats: BTreeSet<u32>,
    leave: bool,
}

impl Volumes {
    pub fn new(level: &Level, volumes: &[Volume], leave: bool) -> Volumes {
        let mut out = Volumes {
            shapes: Vec::new(),
            rooms: BTreeSet::new(),
            flats: BTreeSet::new(),
            leave,
        };
        for (i, v) in volumes.iter().enumerate() {
            match v {
                Volume::Rooms { rooms } => out.rooms.extend(rooms),
                Volume::Flats { flats } => out.flats.extend(flat_sides(level, flats)),
                _ => out.shapes.extend(Convex::new(v).map(|c| (i as u16, c))),
            }
        }
        out
    }

    /// Whether a room's face comes whole: its room is named, or the flat side
    /// it is of.
    fn holds(&self, room: u32, face: u32) -> bool {
        self.rooms.contains(&room) || self.flats.contains(&face)
    }

    /// Whether `p` is in one of the rooms.
    pub fn in_a_room(&self, level: &Level, p: Vec3) -> bool {
        let mut rooms = self.rooms.iter();
        rooms.any(|r| {
            let room = level.clusters.get(*r as usize);
            room.is_some_and(|c| c.holds(p, 0.0))
        })
    }

    /// Whether `p` is in any of them, or no more than `slack` outside.
    pub fn nearly_hold(&self, level: &Level, p: Vec3, slack: f32) -> bool {
        self.in_a_room(level, p) || self.shapes.iter().any(|(_, s)| s.nearly_holds(p, slack))
    }

    /// What of `polygon` is inside any of them, and what is in none.
    pub fn split(&self, polygon: Vec<Node>) -> (Vec<Vec<Node>>, Vec<Vec<Node>>) {
        let (mut inside, mut rest) = (Vec::new(), vec![polygon]);
        for (volume, shape) in &self.shapes {
            let side = |plane| Side {
                leave: self.leave,
                volume: *volume,
                plane,
            };
            let mut left = Vec::new();
            for p in rest {
                let (within, beyond) = shape.split(p, side);
                inside.extend(within);
                left.extend(beyond);
            }
            rest = left;
        }
        (inside, rest)
    }

    /// How much of a face's area is inside.
    fn held(&self, p: [Vec3; 3]) -> f32 {
        self.split(whole(p)).0.iter().map(|n| area(n)).sum()
    }
}

/// A placed object's area by what it is made of, and how much of it the
/// volumes hold.
#[derive(Default)]
struct Placed {
    all: f32,
    built: f32,
    inside: f32,
    left: f32,
}

/// Takes `recipe`'s structure out of `level`. The recipe is one of this
/// level's: the caller has matched the name and the BSP.
pub fn take(level: &Level, recipe: &Recipe, words: &Words) -> Taken {
    let words = &words.of(recipe.kind);
    let matters: Vec<Matter> = level
        .structure
        .materials
        .iter()
        .map(|m| matter(m, words))
        .collect();
    let left: Vec<bool> = level
        .structure
        .materials
        .iter()
        .map(|m| {
            let name = m.name.to_ascii_lowercase();
            let name = name.rsplit('\\').next().unwrap_or(&name);
            recipe
                .leave
                .materials
                .iter()
                .any(|w| name.contains(w.as_str()))
        })
        .collect();
    let cut = Volumes::new(level, &recipe.cut, false);
    let leave = Volumes::new(level, &recipe.leave.volumes, true);

    let mut out = Taken {
        bounds: EMPTY,
        around: EMPTY,
        ..Taken::default()
    };
    let everything = recipe.is_whole();
    let mut objects = if everything {
        BTreeSet::new()
    } else {
        objects(level, recipe, &matters, &cut, &leave, &mut out.straddling)
    };
    // Edges made by a split, by where they run, to drop those with the
    // structure on both sides.
    let mut made: Vec<(CutEdge, [Vec3; 2])> = Vec::new();
    for (from, face) in level.structure.faces.iter().enumerate() {
        let material = usize::from(face.material);
        let is = matters.get(material).copied().unwrap_or(Matter::Unseen);
        if left.get(material).copied().unwrap_or(false) || is == Matter::Unseen {
            continue;
        }
        let pieces = match face.part {
            Part::Object(number) if everything => {
                if recipe.leave.placements.contains(&number) {
                    continue;
                }
                cut.split(whole(points(face))).0
            }
            Part::Object(number) => {
                if objects.contains(&number) {
                    out.keep(TakenFace {
                        face: *face,
                        from: from as u32,
                        of: None,
                    });
                }
                continue;
            }
            Part::Room(room) if leave.holds(room, from as u32) => continue,
            Part::Room(room) if cut.holds(room, from as u32) => vec![whole(points(face))],
            Part::Room(_) => cut.split(whole(points(face))).0,
        };
        let pieces: Vec<Vec<Node>> = pieces.into_iter().flat_map(|p| leave.split(p).1).collect();
        if pieces.is_empty() {
            continue;
        }
        let is_nature = matches!(is, Matter::Ground | Matter::Plant | Matter::Water);
        if everything && is_nature && !recipe.keep_ground {
            points(face).into_iter().for_each(|p| grow(&mut out.around, p));
            out.ground += 1;
            continue;
        }
        if everything && let Part::Object(number) = face.part {
            objects.insert(number);
        }
        if !everything && !is.belongs() && !(recipe.keep_ground && is == Matter::Ground) {
            out.ground += usize::from(is == Matter::Ground);
            continue;
        }
        let untouched = |p: &[Node]| p.len() == 3 && p.iter().all(|n| n.of.contains(&1.0));
        if let [only] = pieces.as_slice()
            && untouched(only)
        {
            out.keep(TakenFace {
                face: *face,
                from: from as u32,
                of: None,
            });
            continue;
        }
        out.split += 1;
        for polygon in &pieces {
            out.keep_part(face, from as u32, polygon, &mut made);
        }
    }

    let run = |[a, b]: [Vec3; 2]| [a.map(f32::to_bits), b.map(f32::to_bits)];
    let mut runs: BTreeMap<[[u32; 3]; 2], usize> = BTreeMap::new();
    for (_, ends) in &made {
        *runs.entry(run(*ends)).or_default() += 1;
    }
    out.cuts = made
        .iter()
        .filter(|(_, [a, b])| !runs.contains_key(&run([*b, *a])))
        .map(|(edge, _)| *edge)
        .collect();
    out.placements = objects.into_iter().collect();
    out
}

impl Taken {
    fn keep(&mut self, face: TakenFace) {
        let p = points(&face.face);
        p.into_iter().for_each(|p| {
            grow(&mut self.bounds, p);
            grow(&mut self.around, p);
        });
        self.area += 0.5 * length(cross(sub(p[1], p[0]), sub(p[2], p[0])));
        self.faces.push(face);
    }

    /// A part of a face, as triangles round its first corner.
    fn keep_part(
        &mut self,
        face: &Face,
        from: u32,
        polygon: &[Node],
        made: &mut Vec<(CutEdge, [Vec3; 2])>,
    ) {
        let n = polygon.len();
        for i in 1..n.saturating_sub(1) {
            let of = [polygon[0].of, polygon[i].of, polygon[i + 1].of];
            let at = [polygon[0].at, polygon[i].at, polygon[i + 1].at];
            let values = |k: usize| -> Corner {
                let c = &face.corners;
                Corner {
                    position: at[k],
                    normal: normalize(mix(&of[k], &c.map(|c| c.normal))),
                    uv: mix(&of[k], &c.map(|c| c.uv)),
                }
            };
            let number = self.faces.len() as u32;
            self.keep(TakenFace {
                face: Face {
                    corners: std::array::from_fn(values),
                    ..*face
                },
                from,
                of: Some(of),
            });
            // Which of the triangle's edges are the polygon's own.
            let edges = [
                (i == 1).then_some(0),
                Some(i),
                (i == n - 2).then_some(n - 1),
            ];
            for (corner, edge) in edges.into_iter().enumerate() {
                if let Some(side) = edge.and_then(|e| polygon[e].cut) {
                    let ends = [at[corner], at[(corner + 1) % 3]];
                    made.push((
                        CutEdge {
                            face: number,
                            corner: corner as u8,
                            side,
                        },
                        ends,
                    ));
                }
            }
        }
    }
}

/// The placed objects a recipe takes.
fn objects(
    level: &Level,
    recipe: &Recipe,
    matters: &[Matter],
    cut: &Volumes,
    leave: &Volumes,
    straddling: &mut Vec<u32>,
) -> BTreeSet<u32> {
    let named: Option<BTreeSet<u32>> = recipe
        .placements
        .as_ref()
        .map(|p| p.iter().copied().collect());
    let behind: BTreeSet<u32> = recipe.leave.placements.iter().copied().collect();
    let mut placed: BTreeMap<u32, Placed> = BTreeMap::new();
    for face in &level.structure.faces {
        let Some(number) = placement(face) else {
            continue;
        };
        if behind.contains(&number) || named.as_ref().is_some_and(|n| !n.contains(&number)) {
            continue;
        }
        let p = points(face);
        let size = area(&whole(p));
        let is = matters
            .get(usize::from(face.material))
            .copied()
            .unwrap_or(Matter::Unseen);
        let of = placed.entry(number).or_default();
        of.all += size;
        if is.belongs() {
            of.built += size;
        }
        if named.is_none() {
            of.inside += cut.held(p);
            of.left += leave.held(p);
        }
    }
    let mut taken = BTreeSet::new();
    for (number, of) in placed {
        if named.is_some() {
            taken.insert(number);
            continue;
        }
        if of.built < 0.5 * of.all && !recipe.keep_ground {
            continue;
        }
        let inside = of.inside - of.left;
        if inside > 0.5 * of.all {
            taken.insert(number);
        } else if inside > 0.02 * of.all {
            straddling.push(number);
        }
    }
    taken
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{GLASS, GROUND, STONE, Sketch, recipe};
    use crate::recipe::Leave;

    fn prism(x: [f32; 2], y: [f32; 2], from: f32, to: f32) -> Volume {
        Volume::Prism {
            prism: vec![[x[0], y[0]], [x[1], y[0]], [x[1], y[1]], [x[0], y[1]]],
            from,
            to,
        }
    }

    fn took(level: &Level, r: &Recipe) -> Taken {
        take(level, r, &Words::default())
    }

    #[test]
    fn a_wall_is_split_where_the_volume_ends_and_the_ground_stays() {
        let mut s = Sketch::new();
        // A wall 10 long and 2 tall, on ground.
        s.quad(
            [
                [0.0, 0.0, 0.0],
                [10.0, 0.0, 0.0],
                [10.0, 0.0, 2.0],
                [0.0, 0.0, 2.0],
            ],
            STONE,
        );
        s.quad(
            [
                [-9.0, -9.0, 0.0],
                [19.0, -9.0, 0.0],
                [19.0, 9.0, 0.0],
                [-9.0, 9.0, 0.0],
            ],
            GROUND,
        );
        let level = s.level();
        let t = took(
            &level,
            &recipe(vec![prism([-1.0, 4.0], [-1.0, 1.0], -1.0, 3.0)]),
        );
        assert!((t.area - 8.0).abs() < 1e-4, "{}", t.area);
        assert_eq!((t.split, t.ground), (2, 2));
        assert!(t.bounds[0][0] == 0.0 && (t.bounds[1][0] - 4.0).abs() < 1e-5);
        // The new edge runs up the wall, two units, on the prism's second side.
        let up: f32 = t
            .cuts
            .iter()
            .map(|c| {
                let p = points(&t.faces[c.face as usize].face);
                let (a, b) = (p[usize::from(c.corner)], p[(usize::from(c.corner) + 1) % 3]);
                assert!((a[0] - 4.0).abs() < 1e-5 && (b[0] - 4.0).abs() < 1e-5);
                assert_eq!(
                    c.side,
                    Side {
                        leave: false,
                        volume: 0,
                        plane: 1
                    }
                );
                length(sub(b, a))
            })
            .sum();
        assert!((up - 2.0).abs() < 1e-4);
    }

    #[test]
    fn a_split_corner_has_the_values_of_where_it_lies() {
        let mut s = Sketch::new();
        s.quad(
            [
                [0.0, 0.0, 0.0],
                [10.0, 0.0, 0.0],
                [10.0, 0.0, 2.0],
                [0.0, 0.0, 2.0],
            ],
            STONE,
        );
        let mut level = s.level();
        // Lightmap coordinates that are the position, scaled.
        let faces = &level.structure.faces;
        level.lightmap = faces
            .iter()
            .map(|f| {
                Some(Light {
                    page: 3,
                    palette: 1,
                    at: points(f).map(|p| [0.1 * p[0], 0.5 * p[2]]),
                })
            })
            .collect();
        let t = took(
            &level,
            &recipe(vec![prism([1.0, 4.0], [-1.0, 1.0], -1.0, 1.5)]),
        );
        for (i, f) in t.faces.iter().enumerate() {
            let light = t.lightmap(&level, i).unwrap();
            assert_eq!((light.page, light.palette), (3, 1));
            for (c, l) in f.face.corners.iter().zip(light.at) {
                let p = c.position;
                assert!((l[0] - 0.1 * p[0]).abs() < 1e-4 && (l[1] - 0.5 * p[2]).abs() < 1e-4);
                assert!((c.uv[0] - p[0]).abs() < 1e-4 && (c.uv[1] - p[2]).abs() < 1e-4);
                assert_eq!(c.normal, [0.0, -1.0, 0.0]);
            }
        }
        assert!((t.area - 4.5).abs() < 1e-4);
    }

    #[test]
    fn two_volumes_side_by_side_leave_no_cut_between_them() {
        let mut s = Sketch::new();
        s.quad(
            [
                [0.0, 0.0, 0.0],
                [10.0, 0.0, 0.0],
                [10.0, 0.0, 2.0],
                [0.0, 0.0, 2.0],
            ],
            STONE,
        );
        let level = s.level();
        let both = vec![
            prism([-1.0, 4.0], [-1.0, 1.0], -1.0, 3.0),
            prism([4.0, 20.0], [-1.0, 1.0], -1.0, 3.0),
        ];
        let t = took(&level, &recipe(both));
        assert!((t.area - 20.0).abs() < 1e-3);
        assert!(t.cuts.is_empty());
    }

    #[test]
    fn an_object_comes_whole_or_not_at_all() {
        let mut s = Sketch::new();
        for (number, x) in [(3, 0.0), (5, 3.5), (6, 8.0)] {
            s.part = Part::Object(number);
            s.cuboid([x, 0.0, 0.0], [x + 1.0, 1.0, 1.0], STONE);
        }
        let level = s.level();
        let mut r = recipe(vec![prism([-1.0, 3.8], [-1.0, 2.0], -1.0, 3.0)]);
        let t = took(&level, &r);
        assert_eq!(
            (t.placements.as_slice(), t.straddling.as_slice()),
            (&[3][..], &[5][..])
        );
        assert_eq!((t.faces.len(), t.split, t.cuts.len()), (12, 0, 0));
        // Named ones come wherever they stand.
        r.placements = Some(vec![5, 6]);
        assert_eq!(took(&level, &r).placements, [5, 6]);
        r.leave = Leave {
            placements: vec![5],
            ..Leave::default()
        };
        assert_eq!(took(&level, &r).placements, [6]);
    }

    #[test]
    fn a_loose_rock_is_a_structure_of_one_piece() {
        let mut s = Sketch::new();
        s.ground([-9.0, -9.0], [9.0, 9.0], 0.0);
        for (number, x) in [(4, 0.0), (5, 3.0)] {
            s.part = Part::Object(number);
            s.cuboid([x, 0.0, -0.5], [x + 1.0, 1.0, 1.0], GROUND);
        }
        let level = s.level();
        // No volume, and ground stays behind: its number is enough.
        let mut r = recipe(Vec::new());
        r.placements = Some(vec![5]);
        let t = took(&level, &r);
        assert_eq!((t.placements.as_slice(), t.faces.len()), (&[5][..], 12));
        assert_eq!((t.split, t.cuts.len(), t.ground), (0, 0, 0));
        assert_eq!(t.bounds, [[3.0, 0.0, -0.5], [4.0, 1.0, 1.0]]);
    }

    #[test]
    fn rooms_glass_and_what_is_left_out() {
        let mut s = Sketch::new();
        for (room, x) in [(0, 0.0), (1, 10.0)] {
            s.part = Part::Room(room);
            s.cuboid([x, 0.0, 0.0], [x + 4.0, 4.0, 2.0], STONE);
            s.quad(
                [
                    [x, 5.0, 0.0],
                    [x + 1.0, 5.0, 0.0],
                    [x + 1.0, 5.0, 1.0],
                    [x, 5.0, 1.0],
                ],
                GLASS,
            );
        }
        let level = s.level();
        let mut r = recipe(vec![Volume::Rooms { rooms: vec![1] }]);
        let t = took(&level, &r);
        assert_eq!((t.faces.len(), t.bounds[0][0]), (14, 10.0));
        r.leave.materials = vec!["glass".into()];
        assert_eq!(took(&level, &r).faces.len(), 12);
        // A volume left out of a room makes edges of its own.
        r.leave.volumes = vec![prism([9.0, 12.0], [-1.0, 9.0], -1.0, 3.0)];
        let t = took(&level, &r);
        assert_eq!(t.bounds[0][0], 12.0);
        assert!(!t.cuts.is_empty() && t.cuts.iter().all(|c| c.side.leave && c.side.plane == 1));
    }
}

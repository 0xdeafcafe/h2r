//! A building as faces, and cutting it in two.
//!
//! It stands square to the axes on level ground at height 0. Faces are cut
//! where the cut runs, each corner's texture place and normal with it. A
//! placed object that is small along the cut goes to one side whole.

use std::collections::{BTreeMap, BTreeSet};

use building_kit::geom::{Transform, Vec2, Vec3, add, cross, dot, length, normalize, scale, sub};
use building_kit::{Corner, Material};
use serde::{Deserialize, Serialize};

/// A placed object that measures less than this along an axis is not cut
/// across it.
const LOOSE: f32 = 2.0;
/// How near a cut an edge it made lies.
const ON: f32 = 1e-3;

/// The materials of every structure of a style, each once.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Palette {
    pub materials: Vec<Material>,
    by_name: BTreeMap<String, u16>,
}

impl Palette {
    /// A material's place here, put here when it is new.
    pub fn id(&mut self, material: &Material) -> u16 {
        if let Some(id) = self.by_name.get(&material.name) {
            return *id;
        }
        let id = self.materials.len() as u16;
        self.materials.push(material.clone());
        self.by_name.insert(material.name.clone(), id);
        id
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    X,
    Y,
    /// Up.
    Z,
}

impl Axis {
    pub const ALL: [Axis; 3] = [Axis::X, Axis::Y, Axis::Z];

    pub fn index(self) -> usize {
        self as usize
    }

    /// Its own direction.
    pub fn unit(self) -> Vec3 {
        std::array::from_fn(|k| if k == self.index() { 1.0 } else { 0.0 })
    }

    /// Where a point is in a cut across it: along the wall and up, or along
    /// x and y.
    pub fn flat(self, p: Vec3) -> Vec2 {
        match self {
            Axis::X => [p[1], p[2]],
            Axis::Y => [p[0], p[2]],
            Axis::Z => [p[0], p[1]],
        }
    }

    /// The point of a cut at `at` that [`Axis::flat`] puts at `p`.
    pub fn deep(self, at: f32, p: Vec2) -> Vec3 {
        match self {
            Axis::X => [at, p[0], p[1]],
            Axis::Y => [p[0], at, p[1]],
            Axis::Z => [p[0], p[1], at],
        }
    }
}

/// Of a cut: towards the low or the high end of its axis.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Low,
    High,
}

impl Side {
    pub fn other(self) -> Side {
        match self {
            Side::Low => Side::High,
            Side::High => Side::Low,
        }
    }
}

/// A face, its corners counter-clockwise from the side that shows.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Skin {
    pub corners: [Corner; 3],
    /// Into [`Palette::materials`].
    pub material: u16,
    /// The placed object it is of.
    pub object: Option<u32>,
}

impl Skin {
    pub fn points(&self) -> [Vec3; 3] {
        self.corners.map(|c| c.position)
    }

    /// Towards the side that shows, as long as twice its area.
    pub fn normal(&self) -> Vec3 {
        let [a, b, c] = self.points();
        cross(sub(b, a), sub(c, a))
    }

    /// The height of its middle, and its area.
    pub(crate) fn height(&self) -> (f32, f32) {
        let [a, b, c] = self.points();
        ((a[2] + b[2] + c[2]) / 3.0, 0.5 * length(self.normal()))
    }

    fn moved(&self, at: &Transform) -> Skin {
        let corners = self.corners.map(|c| Corner {
            position: at.point(c.position),
            normal: at.vector(c.normal),
            uv: c.uv,
        });
        let [a, b, c] = corners;
        Skin {
            corners: if at.mirror { [a, c, b] } else { corners },
            ..*self
        }
    }
}

/// A building.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mass {
    pub skins: Vec<Skin>,
    /// Edges with nothing beside them that something of the level closed.
    pub open: Vec<[Vec3; 2]>,
    /// Where ground met it.
    pub foot: Vec<[Vec3; 2]>,
    /// One more than the highest object number.
    pub objects: u32,
}

/// Where the edge between two corners crosses a height along `k`. The same
/// whichever way round it is asked, so faces beside each other still meet.
pub(crate) fn crossing(a: &Corner, b: &Corner, k: usize, at: f32) -> Corner {
    let order = (0..3)
        .map(|i| a.position[i].total_cmp(&b.position[i]))
        .find(|o| o.is_ne());
    let (a, b) = if order.is_some_and(|o| o.is_gt()) {
        (b, a)
    } else {
        (a, b)
    };
    let t = (at - a.position[k]) / (b.position[k] - a.position[k]);
    let mix3 = |p: Vec3, q: Vec3| add(p, scale(sub(q, p), t));
    let mut position = mix3(a.position, b.position);
    position[k] = at;
    Corner {
        position,
        normal: normalize(mix3(a.normal, b.normal)),
        uv: [0, 1].map(|i| a.uv[i] + t * (b.uv[i] - a.uv[i])),
    }
}

/// The part of a face, or of a part of one, on one side of a cut.
pub(crate) fn half(corners: &[Corner], k: usize, at: f32, side: Side) -> Vec<Corner> {
    let off = |c: &Corner| match side {
        Side::Low => c.position[k] - at,
        Side::High => at - c.position[k],
    };
    let mut out = Vec::with_capacity(corners.len() + 1);
    for i in 0..corners.len() {
        let (a, b) = (&corners[i], &corners[(i + 1) % corners.len()]);
        let (da, db) = (off(a), off(b));
        if da <= 0.0 {
            out.push(*a);
        }
        if da * db < 0.0 {
            out.push(crossing(a, b, k, at));
        }
    }
    out
}

impl Mass {
    /// The box round all of it.
    pub fn bounds(&self) -> [Vec3; 2] {
        let mut out = [[f32::INFINITY; 3], [f32::NEG_INFINITY; 3]];
        for p in self.skins.iter().flat_map(Skin::points) {
            for k in 0..3 {
                out[0][k] = out[0][k].min(p[k]);
                out[1][k] = out[1][k].max(p[k]);
            }
        }
        out
    }

    pub fn area(&self) -> f32 {
        self.skins.iter().map(|s| 0.5 * length(s.normal())).sum()
    }

    /// The box round what stands above the ground, and the area of that.
    /// `None` when nothing does.
    pub fn standing(&self) -> Option<([Vec3; 2], f32)> {
        let mut bounds = [[f32::INFINITY; 3], [f32::NEG_INFINITY; 3]];
        let mut area = 0.0;
        for s in &self.skins {
            let p = s.points();
            let part: Vec<Vec3> = if p.iter().all(|p| p[2] >= 0.0) {
                p.to_vec()
            } else if p.iter().all(|p| p[2] <= 0.0) {
                continue;
            } else {
                let part = half(&s.corners, 2, 0.0, Side::High);
                part.iter().map(|c| c.position).collect()
            };
            for i in 1..part.len().saturating_sub(1) {
                let (a, b) = (sub(part[i], part[0]), sub(part[i + 1], part[0]));
                area += 0.5 * length(cross(a, b));
            }
            for p in part {
                for k in 0..3 {
                    bounds[0][k] = bounds[0][k].min(p[k]);
                    bounds[1][k] = bounds[1][k].max(p[k]);
                }
            }
        }
        (area > 0.0).then_some((bounds, area))
    }

    /// The placed objects a cut across `axis` leaves whole.
    pub fn loose(&self, axis: Axis) -> BTreeSet<u32> {
        let spans = self.spans(axis).into_iter();
        spans
            .filter(|(_, [low, high])| high - low < LOOSE)
            .map(|(object, _)| object)
            .collect()
    }

    /// How far each placed object reaches along `axis`.
    pub(crate) fn spans(&self, axis: Axis) -> BTreeMap<u32, [f32; 2]> {
        let k = axis.index();
        let mut out: BTreeMap<u32, [f32; 2]> = BTreeMap::new();
        for s in &self.skins {
            let Some(object) = s.object else { continue };
            let span = out
                .entry(object)
                .or_insert([f32::INFINITY, f32::NEG_INFINITY]);
            for p in s.points() {
                *span = [span[0].min(p[k]), span[1].max(p[k])];
            }
        }
        out
    }

    /// What of it is on one side of a cut. Objects in `whole` go to the side
    /// their middle is on.
    pub fn part(&self, axis: Axis, at: f32, side: Side, whole: &BTreeSet<u32>) -> Mass {
        let k = axis.index();
        let within = |x: f32| match side {
            Side::Low => x <= at,
            Side::High => x > at,
        };
        let spans = self.spans(axis);
        let kept: BTreeSet<u32> = whole
            .iter()
            .filter(|o| spans.get(*o).is_some_and(|[a, b]| within(0.5 * (a + b))))
            .copied()
            .collect();
        let mut out = Mass {
            objects: self.objects,
            ..Mass::default()
        };
        for s in &self.skins {
            if let Some(object) = s.object
                && whole.contains(&object)
            {
                if kept.contains(&object) {
                    out.skins.push(*s);
                }
                continue;
            }
            out.fan(&half(&s.corners, k, at, side), s);
        }
        let clip = |edges: &[[Vec3; 2]]| -> Vec<[Vec3; 2]> {
            let half = |[a, b]: &[Vec3; 2]| {
                let (ia, ib) = (within(a[k]), within(b[k]));
                if !ia && !ib {
                    return None;
                }
                let t = (at - a[k]) / (b[k] - a[k]);
                let mid = add(*a, scale(sub(*b, *a), t));
                Some([if ia { *a } else { mid }, if ib { *b } else { mid }])
            };
            edges.iter().filter_map(half).collect()
        };
        out.open = clip(&self.open);
        out.foot = clip(&self.foot);
        out
    }

    /// Adds a polygon that is part of the face `of`.
    pub(crate) fn fan(&mut self, polygon: &[Corner], of: &Skin) {
        for i in 1..polygon.len().saturating_sub(1) {
            let skin = Skin {
                corners: [polygon[0], polygon[i], polygon[i + 1]],
                ..*of
            };
            if length(skin.normal()) > 1e-9 {
                self.skins.push(skin);
            }
        }
    }

    pub fn moved(&self, at: &Transform) -> Mass {
        let edges = |list: &[[Vec3; 2]]| list.iter().map(|e| e.map(|p| at.point(p))).collect();
        Mass {
            skins: self.skins.iter().map(|s| s.moved(at)).collect(),
            open: edges(&self.open),
            foot: edges(&self.foot),
            objects: self.objects,
        }
    }

    pub fn along(&self, axis: Axis, by: f32) -> Mass {
        self.moved(&Transform {
            offset: scale(axis.unit(), by),
            ..Transform::default()
        })
    }

    /// Its mirror image across the cut at `at`.
    pub fn mirrored(&self, axis: Axis, at: f32) -> Mass {
        // A transform mirrors x; half a turn makes that y.
        let turn = match axis {
            Axis::Y => [-1.0, 0.0],
            Axis::X | Axis::Z => [1.0, 0.0],
        };
        self.moved(&Transform {
            mirror: true,
            turn,
            offset: scale(axis.unit(), 2.0 * at),
        })
    }

    /// Puts another building beside it, its objects numbered after its own.
    pub fn add(&mut self, other: Mass) {
        let first = self.objects;
        self.skins.extend(other.skins.into_iter().map(|s| Skin {
            object: s.object.map(|o| o + first),
            ..s
        }));
        self.open.extend(other.open);
        self.foot.extend(other.foot);
        self.objects += other.objects;
    }

    /// The edges that lie in a cut above the ground, of the faces on each
    /// side of it, with where each face shows.
    pub fn at_cut(&self, axis: Axis, at: f32) -> [Vec<([Vec3; 2], Vec3)>; 2] {
        let k = axis.index();
        let mut out = [Vec::new(), Vec::new()];
        for s in &self.skins {
            let p = s.points();
            let off = p.map(|p| p[k] - at);
            for i in 0..3 {
                let next = (i + 1) % 3;
                let beyond = off[(i + 2) % 3];
                if off[i].abs() < ON && off[next].abs() < ON && beyond.abs() > ON {
                    let ends = [p[i], p[next]];
                    if axis == Axis::Z || ends.iter().any(|p| p[2] > 0.0) {
                        out[usize::from(beyond > 0.0)].push((ends, normalize(s.normal())));
                    }
                }
            }
        }
        out
    }
}

/// How far a point is from a stretch.
pub(crate) fn far(p: Vec2, [a, b]: [Vec2; 2]) -> f32 {
    let (d, e) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let long = d[0] * d[0] + d[1] * d[1];
    let t = if long > 0.0 {
        ((d[0] * e[0] + d[1] * e[1]) / long).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let off = [e[0] - t * d[0], e[1] - t * d[1]];
    (off[0] * off[0] + off[1] * off[1]).sqrt()
}

/// How level a face shows: 1 straight up or down, 0 for an upright one.
pub(crate) fn level(normal: Vec3) -> f32 {
    let long = length(normal);
    if long > 0.0 {
        dot(normal, [0.0, 0.0, 1.0]).abs() / long
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::hall;

    fn volume(m: &Mass) -> f32 {
        // Six times it, by the faces' own corners.
        let of = |s: &Skin| {
            let [a, b, c] = s.points();
            dot(a, cross(b, c))
        };
        m.skins.iter().map(of).sum::<f32>() / 6.0
    }

    #[test]
    fn the_two_sides_of_a_cut_make_the_whole() {
        let hall = hall(3);
        let none = BTreeSet::new();
        for axis in Axis::ALL {
            let sides = [Side::Low, Side::High].map(|s| hall.part(axis, 1.3, s, &none));
            let area: f32 = sides.iter().map(Mass::area).sum();
            assert!((area - hall.area()).abs() < 1e-2, "{axis:?}");
            let [low, high] = [sides[0].bounds()[1], sides[1].bounds()[0]];
            let k = axis.index();
            assert!((low[k] - 1.3).abs() < 1e-5 && (high[k] - 1.3).abs() < 1e-5);
        }
    }

    #[test]
    fn a_mirror_image_still_shows_the_same_side() {
        let hall = hall(3);
        for axis in [Axis::X, Axis::Y] {
            let image = hall.mirrored(axis, 0.0);
            assert!((volume(&image) - volume(&hall)).abs() < 1e-2, "{axis:?}");
            let (a, b) = (hall.bounds(), image.bounds());
            let k = axis.index();
            assert!((a[0][k] + b[1][k]).abs() < 1e-4);
            assert!((a[0][2] - b[0][2]).abs() < 1e-6);
        }
    }

    #[test]
    fn a_small_object_goes_to_one_side_whole() {
        let mut hall = hall(3);
        let post = |x: f32| Corner {
            position: [x, -1.0, 0.5],
            normal: [0.0, -1.0, 0.0],
            uv: [0.0; 2],
        };
        let mut corners = [post(1.0), post(1.8), post(1.4)];
        corners[2].position[2] = 2.0;
        hall.skins.push(Skin {
            corners,
            material: 0,
            object: Some(0),
        });
        hall.objects = 1;
        let whole = hall.loose(Axis::X);
        assert_eq!(whole, BTreeSet::from([0]));
        let of = |m: Mass| m.skins.iter().filter(|s| s.object == Some(0)).count();
        assert_eq!(of(hall.part(Axis::X, 1.5, Side::Low, &whole)), 1);
        assert_eq!(of(hall.part(Axis::X, 1.5, Side::High, &whole)), 0);
    }

    #[test]
    fn a_buildings_objects_stay_apart_from_the_one_beside_it() {
        let mut a = Mass {
            objects: 2,
            ..Mass::default()
        };
        let mut b = hall(1);
        b.skins[0].object = Some(1);
        b.objects = 2;
        a.add(b);
        assert_eq!((a.skins[0].object, a.objects), (Some(3), 4));
    }
}

//! Shapes made into solids and faces: windows opened in walls, ends trimmed
//! to the edges, and pictures laid at the level's own size.

use building_kit::{Corner, Face, Part};
use mesh_edit::math::{Vec3, add, cross, dot, normalize, scale, sub};
use serde::Serialize;

use crate::answer::{Answer, Shape, What};
use crate::frame::Frame;
use crate::materials::Materials;
use crate::solid::Solid;

/// An end this near its edge is taken to it.
const SNAP: f32 = 0.25;
/// Up to this is no gap.
pub const MEETS: f32 = 0.05;
/// What is left of a wall beside a window is a piece from this on.
const SLIVER: f32 = 0.02;

/// Where a connection ends on one side.
#[derive(Copy, Clone, Debug, PartialEq, Serialize)]
pub struct Meets {
    /// How far it stops short of the edge.
    pub short: f32,
    /// How much higher than the edge its floor is there.
    pub step: f32,
}

impl Meets {
    pub fn is_met(&self) -> bool {
        self.short <= MEETS
    }
}

/// A connection, ready to be stood in the map.
#[derive(Clone, Debug, PartialEq)]
pub struct Made {
    /// What it was made from, in the frame.
    pub answer: Answer,
    /// In the map, into [`Made::materials`].
    pub faces: Vec<Face>,
    /// Shaders, by path. All of them are worn.
    pub materials: Vec<String>,
    /// Each flat, convex side of it and what it wears: what stops a player.
    pub solids: Vec<(Vec<Vec3>, u16)>,
    /// What is left at the first side and at the second.
    pub ends: [Meets; 2],
}

/// One solid of a connection, in the frame.
pub(crate) struct Piece {
    /// Which shape it is of.
    pub shape: usize,
    pub what: What,
    pub material: usize,
    pub solid: Solid,
}

fn turned(side: Vec3, up: Vec3, degrees: f32) -> [Vec3; 2] {
    let (s, c) = degrees.to_radians().sin_cos();
    // The top goes to the left.
    [sub(scale(side, c), scale(up, s)), add(scale(up, c), scale(side, s))]
}

/// Which ways are left and up across `shape`.
fn section(shape: &Shape) -> [Vec3; 2] {
    let along = normalize(sub(shape.to, shape.from));
    let level = normalize([along[0], along[1], 0.0]);
    let is_upright = along[2].abs() > 0.98;
    let side = if is_upright { [0.0, 1.0, 0.0] } else { cross([0.0, 0.0, 1.0], level) };
    // A wall or a floor that climbs still ends upright; a beam is a bar.
    let up = match shape.what {
        What::Beam => cross(along, side),
        _ if is_upright => cross(along, side),
        _ => [0.0, 0.0, 1.0],
    };
    turned(side, up, shape.slope)
}

/// How far it reaches to the left and up from the line it is given by.
fn reach(shape: &Shape) -> [[f32; 2]; 2] {
    let [a, b] = shape.size;
    match shape.what {
        What::Floor | What::Ramp => [[-0.5 * a, 0.5 * a], [-b, 0.0]],
        What::Beam => [[-0.5 * a, 0.5 * a], [-0.5 * b, 0.5 * b]],
        What::Roof | What::Wall | What::Window => [[-0.5 * a, 0.5 * a], [0.0, b]],
    }
}

/// The corners across one end of `shape`.
fn end(at: Vec3, [side, up]: [Vec3; 2], [across, high]: [[f32; 2]; 2]) -> [Vec3; 4] {
    let place = |s: f32, u: f32| add(at, add(scale(side, s), scale(up, u)));
    [
        place(across[0], high[0]),
        place(across[1], high[0]),
        place(across[1], high[1]),
        place(across[0], high[1]),
    ]
}

/// `shape` with an end that nearly reaches an edge taken past it, so that all
/// of that end is there once the edge has cut it.
fn taken_to_the_edges(mut shape: Shape, frame: &Frame) -> Shape {
    let (section, reach) = (section(&shape), reach(&shape));
    let along = normalize(sub(shape.to, shape.from));
    let mut ends = [(shape.from, scale(along, -1.0)), (shape.to, along)];
    for (at, out) in &mut ends {
        for side in 0..2 {
            let gains = frame.inside(side, add(*at, *out)) - frame.inside(side, *at);
            if gains > -0.3 || frame.inside(side, *at) >= SNAP {
                continue;
            }
            let left = end(*at, section, reach).map(|p| frame.inside(side, p));
            let left = left.into_iter().fold(0.0, f32::max);
            if left > 0.0 {
                *at = add(*at, scale(*out, (left + 0.01) / -gains));
            }
        }
    }
    [shape.from, shape.to] = ends.map(|(at, _)| at);
    shape
}

/// A window as a piece of `wall` has it: from where to where along it, and
/// from what height to what. None when it is not in it.
fn within(wall: &Shape, window: &Shape) -> Option<[[f32; 2]; 2]> {
    let along = sub(wall.to, wall.from);
    let long = dot(along, along).sqrt();
    let along = scale(along, 1.0 / long);
    let other = normalize(sub(window.to, window.from));
    if dot(along, other).abs() < 0.998 || (wall.slope - window.slope * dot(along, other).signum()).abs() > 2.0 {
        return None;
    }
    let [_, up] = section(wall);
    let square = normalize(cross(up, along));
    let [from, to] = [window.from, window.to].map(|p| sub(p, wall.from));
    let off = dot(from, square).abs().max(dot(to, square).abs());
    if off > 0.5 * (wall.size[0] + window.size[0]) + 0.05 {
        return None;
    }
    // Up is not square to a wall that climbs: what is along it is taken off.
    let climbs = dot(along, up);
    let at = |p: Vec3| {
        let (a, u) = (dot(p, along), dot(p, up));
        let high = (u - a * climbs) / (1.0 - climbs * climbs).max(0.01);
        [a - high * climbs, high]
    };
    let ([a, low], [b, _]) = (at(from), at(to));
    let x = [a.min(b).max(0.0), a.max(b).min(long)];
    let z = [low.max(0.0), (low + window.size[1]).min(wall.size[1])];
    (x[1] - x[0] > SLIVER && z[1] - z[0] > SLIVER).then_some([x, z])
}

/// `wall` without where `window` is: up to four walls.
fn opened(wall: Shape, window: &Shape) -> Vec<Shape> {
    let Some([x, z]) = within(&wall, window) else { return vec![wall] };
    let along = sub(wall.to, wall.from);
    let long = dot(along, along).sqrt();
    let along = scale(along, 1.0 / long);
    let [_, up] = section(&wall);
    let part = |from: f32, to: f32, low: f32, high: f32| {
        let at = |a: f32| add(wall.from, add(scale(along, a), scale(up, low)));
        let is_there = to - from > SLIVER && high - low > SLIVER;
        is_there.then(|| Shape { from: at(from), to: at(to), size: [wall.size[0], high - low], ..wall.clone() })
    };
    let high = wall.size[1];
    let parts = [
        part(0.0, x[0], 0.0, high),
        part(x[1], long, 0.0, high),
        part(x[0], x[1], 0.0, z[0]),
        part(x[0], x[1], z[1], high),
    ];
    parts.into_iter().flatten().collect()
}

/// Every solid of `answer`, trimmed to the edges of `frame`.
pub(crate) fn pieces(answer: &Answer, frame: &Frame, materials: &Materials) -> Vec<Piece> {
    let windows: Vec<&Shape> = answer.shapes.iter().filter(|s| s.what == What::Window).collect();
    let mut out = Vec::new();
    for (i, shape) in answer.shapes.iter().enumerate() {
        // With no glass in the level a window is a hole.
        let Some(material) = materials.find(&shape.material).filter(|_| !shape.material.is_empty()).or_else(|| materials.usual(shape.what)) else {
            continue;
        };
        let mut parts = vec![taken_to_the_edges(shape.clone(), frame)];
        if shape.what == What::Wall {
            for window in &windows {
                parts = parts.into_iter().flat_map(|wall| opened(wall, window)).collect();
            }
        }
        for part in parts {
            let (section, reach) = (section(&part), reach(&part));
            let solid = Solid::between(end(part.from, section, reach), end(part.to, section, reach));
            let solid = (0..2).fold(solid, |solid, side| {
                let (way, from) = frame.plane(side);
                solid?.cut(way, from)
            });
            if let Some(solid) = solid {
                out.push(Piece { shape: i, what: shape.what, material, solid });
            }
        }
    }
    out
}

/// What `pieces` leave at each edge.
pub(crate) fn ends(pieces: &[Piece], frame: &Frame) -> [Meets; 2] {
    let has_floor = pieces.iter().any(|p| p.what.is_floor());
    std::array::from_fn(|side| {
        let (way, from) = frame.plane(side);
        let far = |p: Vec3| dot(p, way) - from;
        let of = || pieces.iter().filter(|p| !has_floor || p.what.is_floor()).flat_map(|p| p.solid.corners());
        let short = of().map(far).fold(f32::MAX, f32::min);
        let there = of().filter(|p| far(*p) <= short + 0.02).map(|p| p[2]).fold(f32::MIN, f32::max);
        let short = if short < 0.005 || short == f32::MAX { 0.0 } else { short };
        let step = if has_floor { there - frame.ends[side].z } else { 0.0 };
        Meets { short, step: if step.abs() < 0.005 { 0.0 } else { step } }
    })
}

/// Where the floor of `pieces` stops at side `end`, from its right to its
/// left, how high it is there and which shape it is of.
pub(crate) fn stops(pieces: &[Piece], frame: &Frame, end: usize) -> Option<([f32; 2], f32, usize)> {
    let (way, from) = frame.plane(end);
    let far = |p: Vec3| dot(p, way) - from;
    let of = || pieces.iter().filter(|p| p.what.is_floor()).flat_map(|p| p.solid.corners().map(move |at| (p.shape, at)));
    let short = of().map(|(_, p)| far(p)).fold(f32::MAX, f32::min);
    let last: Vec<(usize, Vec3)> = of().filter(|(_, p)| far(*p) <= short + 0.02).collect();
    let shape = last.first()?.0;
    let across = last.iter().map(|(_, p)| p[1]);
    let wide = [across.clone().fold(f32::MAX, f32::min), across.fold(f32::MIN, f32::max)];
    Some((wide, last.iter().map(|(_, p)| p[2]).fold(f32::MIN, f32::max), shape))
}

/// Where a picture goes on a side that faces `n`: across it and down it.
fn laid(n: Vec3) -> [Vec3; 2] {
    if n[2].abs() > 0.999 {
        return [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0]];
    }
    let across = normalize(cross([0.0, 0.0, 1.0], n));
    [across, scale(cross(n, across), -1.0)]
}

impl Made {
    pub(crate) fn new(answer: Answer, pieces: &[Piece], frame: &Frame, materials: &Materials) -> Made {
        let mut out = Made {
            ends: ends(pieces, frame),
            answer,
            faces: Vec::new(),
            materials: Vec::new(),
            solids: Vec::new(),
        };
        let mut numbers: Vec<Option<u16>> = vec![None; materials.paths.len()];
        for piece in pieces {
            let worn = &mut out.materials;
            let number = *numbers[piece.material].get_or_insert_with(|| {
                worn.push(materials.paths[piece.material].clone());
                (worn.len() - 1) as u16
            });
            let size = materials.scale(piece.material);
            for (i, side) in piece.solid.sides.iter().enumerate() {
                let n = piece.solid.normal(i);
                let axes = laid(n);
                let normal = frame.vector(n);
                let ring: Vec<Vec3> = side.iter().map(|p| frame.world(*p)).collect();
                let corner = |k: usize| Corner {
                    position: ring[k],
                    normal,
                    uv: axes.map(|axis| dot(side[k], axis) * size),
                };
                for k in 1..side.len() - 1 {
                    out.faces.push(Face {
                        corners: [corner(0), corner(k), corner(k + 1)],
                        material: number,
                        part: Part::Object(0),
                    });
                }
                out.solids.push((ring, number));
            }
        }
        out
    }

    /// Its corners, round them.
    pub fn bounds(&self) -> [Vec3; 2] {
        let all = || self.faces.iter().flat_map(|f| f.corners).map(|c| c.position);
        let least = |k: usize| all().map(|p| p[k]).fold(f32::MAX, f32::min);
        let most = |k: usize| all().map(|p| p[k]).fold(f32::MIN, f32::max);
        [std::array::from_fn(least), std::array::from_fn(most)]
    }
}

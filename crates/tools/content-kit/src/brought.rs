//! A model brought in from a file as the tags a map holds a model by
//! (docs/apps/studio/structure-import.md, "A model of its own").
//!
//! [`Brought`] is the model in the game's own axes and units: its bones, its
//! materials with a picture each, and its parts. [`install`] adds its tags to
//! a map's tag set:
//!
//! - **`bitm`** and **`shad`**, one of each a material, at
//!   `<path>\<material>`: the picture on a shader template the map has
//!   ([`Shading`]);
//! - **`mode`** at `<path>`: a region a part, triangle lists, up to four
//!   bones a vertex;
//! - **`coll`**: what shots hit, the same faces, a BSP a part and bone;
//! - **`phmo`**: what it bumps by, one body of convex pieces;
//! - **`hlmt`**: the model that names them.
//!
//! What the file's shape can't give is made simpler and said in the notes
//! ([`Shapes::notes`]): nothing is left out in silence.

use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::{Context, Result, anyhow, ensure};
use collision_build::from_render::{FromRender, from_render};
use collision_build::{Polygon, verify};
use h1_assets::models::h1 as src;
use h1_assets::models::mode::{ExtraInfluences, ModelOptions, convert_model_skinned, hlmt_nodes, world_transforms};
use h1_convert::shad::{self, Bound, Role};
use h1_objects::coll::sid_name;
use h1_objects::physics::{self, Hull, MAX_PIECES, Transform};
use h1_objects::rebuild::{self, Body, BodyWords, ModelMaterial, size_class};
use map::build::{Block, TagPayload, TagSet};
use map::{FourCC, TagId};
use tags::collision::{BSP_SIZE, Bsp, COLL_ROOT_SIZE};

use crate::blockout::collision::bsp_element;
use crate::kit::{Shading, groups};
use crate::texture::{self, Rgba};

mod damage;
mod graph;

pub use graph::Motion;

/// The parts a model takes: an object keeps which version of each it shows
/// in sixteen bytes.
pub const MAX_PARTS: usize = 16;
/// The bones a part's vertices may name.
pub const MAX_BONES: usize = 255;
/// The triangles one part draws: its list of corners is counted in 16 bits.
pub const PART_TRIANGLES: usize = 0xffff / 3;
/// The vertices one part holds.
pub const PART_VERTICES: usize = 0xffff;
/// Longest name of a bone, part or material.
pub const NAME_LEN: usize = 31;
/// What a cubic world unit weighs when the file says nothing: about 100 a
/// cubic metre, the warthog's.
const DENSITY: f32 = 2800.0;
const MASS: [f32; 2] = [5.0, 20_000.0];
/// The faces a collision is built again without when two lie on one plane.
const OVERLAPS: usize = 24;
/// The half thickness a flat thing bumps by, in world units.
const THIN: f32 = 0.02;

/// A bone, placed in its parent.
#[derive(Clone, Debug, PartialEq)]
pub struct Bone {
    pub name: String,
    /// The bone it hangs from, one before it or after it in the list.
    pub parent: Option<usize>,
    /// `i, j, k, w`.
    pub rotation: [f32; 4],
    pub translation: [f32; 3],
}

/// A material: its name, and its picture with sides that are powers of two.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paint {
    pub name: String,
    pub picture: Rgba,
}

/// A corner, in the model's space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    /// `v` running down the picture.
    pub uv: [f32; 2],
    /// The bones that move it and how much, most first; -1 for none.
    pub bones: [(i16, f32); 4],
}

/// A triangle, anticlockwise from its front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Face {
    pub vertices: [u32; 3],
    pub paint: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub name: String,
    pub vertices: Vec<Vertex>,
    pub faces: Vec<Face>,
}

/// A model in the game's axes (`+X` ahead, `+Z` up) and world units.
#[derive(Clone, Debug, PartialEq)]
pub struct Brought {
    pub name: String,
    pub bones: Vec<Bone>,
    pub paints: Vec<Paint>,
    pub parts: Vec<Part>,
    /// Its weight; by its size when none.
    pub mass: Option<f32>,
}

/// What a model is made into, before any of it is a tag.
pub struct Shapes {
    pub render: src::Model,
    /// Each vertex's third and fourth bones, as the `mode` writer takes them.
    extra: Vec<Vec<Vec<ExtraInfluences>>>,
    /// What shots hit: for each part of the file, the shapes that follow a
    /// bone, in that bone's space.
    pub shots: Vec<Vec<(usize, Bsp)>>,
    /// The part of the file each drawn region is of.
    of: Vec<usize>,
    /// What it bumps by, in the model's space.
    pub bumps: Vec<Hull>,
    pub mass: f32,
    /// What was made simpler, a line each.
    pub notes: Vec<String>,
}

impl Brought {
    /// Whether the lists agree and nothing is over what the game holds.
    pub fn check(&self) -> Result<()> {
        ensure!(!self.bones.is_empty(), "it has no bone, not even its root");
        ensure!(self.bones.len() <= MAX_BONES, "{} bones, and a model takes {MAX_BONES}", self.bones.len());
        ensure!(!self.parts.is_empty(), "it has no parts");
        ensure!(self.parts.len() <= MAX_PARTS, "{} parts, and a model takes {MAX_PARTS}", self.parts.len());
        for (i, b) in self.bones.iter().enumerate() {
            ensure!(b.parent.is_none_or(|p| p < self.bones.len() && p != i), "{} hangs from a bone it hasn't", b.name);
        }
        for p in &self.parts {
            ensure!(!p.faces.is_empty(), "{} has no triangles", p.name);
            for f in &p.faces {
                ensure!(f.vertices.iter().all(|v| (*v as usize) < p.vertices.len()), "{}: a triangle names a vertex it hasn't", p.name);
                ensure!(f.paint < self.paints.len(), "{}: a triangle names a material it hasn't", p.name);
            }
            let bone = |(b, w): (i16, f32)| b < self.bones.len() as i16 && w.is_finite();
            let fine = |v: &Vertex| v.position.iter().chain(&v.normal).chain(&v.uv).all(|c| c.is_finite()) && v.bones.iter().all(|b| bone(*b)) && v.bones[0].0 >= 0;
            ensure!(p.vertices.iter().all(fine), "{}: a vertex has no place, or names a bone it hasn't", p.name);
        }
        Ok(())
    }

    /// The box round it, least corner first.
    pub fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        let mut at = ([f32::MAX; 3], [f32::MIN; 3]);
        for v in self.parts.iter().flat_map(|p| &p.vertices) {
            for k in 0..3 {
                at.0[k] = at.0[k].min(v.position[k]);
                at.1[k] = at.1[k].max(v.position[k]);
            }
        }
        at
    }

    pub fn triangles(&self) -> usize {
        self.parts.iter().map(|p| p.faces.len()).sum()
    }

    /// Where each bone is in the model's space.
    pub fn places(&self) -> Vec<Transform> {
        let nodes: Vec<_> = self.bones.iter().map(|b| (b.parent.map_or(-1, |p| p as i16), b.rotation, b.translation)).collect();
        world_transforms(&nodes).into_iter().map(|(r, t)| Transform { r, t }).collect()
    }
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|k| a[k] - b[k])
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(v: [f32; 3]) -> Option<[f32; 3]> {
    let len = dot(v, v).sqrt();
    (len > 1e-12 && len.is_finite()).then(|| v.map(|c| c / len))
}

/// The way each vertex's picture runs: along `u`, then along `v`, both at
/// right angles to its normal.
fn frames(vertices: &[Vertex], faces: &[[u32; 3]]) -> Vec<([f32; 3], [f32; 3])> {
    let mut sums = vec![([0.0f32; 3], [0.0f32; 3]); vertices.len()];
    for f in faces {
        let [a, b, c] = f.map(|i| &vertices[i as usize]);
        let (e, g) = (sub(b.position, a.position), sub(c.position, a.position));
        let (s, t) = ([b.uv[0] - a.uv[0], b.uv[1] - a.uv[1]], [c.uv[0] - a.uv[0], c.uv[1] - a.uv[1]]);
        let det = s[0] * t[1] - t[0] * s[1];
        if det.abs() < 1e-12 {
            continue;
        }
        let along: [f32; 3] = std::array::from_fn(|k| (e[k] * t[1] - g[k] * s[1]) / det);
        let down: [f32; 3] = std::array::from_fn(|k| (g[k] * s[0] - e[k] * t[0]) / det);
        for i in f {
            let sum = &mut sums[*i as usize];
            for k in 0..3 {
                sum.0[k] += along[k];
                sum.1[k] += down[k];
            }
        }
    }
    let flat = |v: [f32; 3], n: [f32; 3]| {
        let d = dot(v, n);
        unit(std::array::from_fn(|k| v[k] - n[k] * d))
    };
    vertices
        .iter()
        .zip(sums)
        .map(|(v, (along, down))| {
            let n = v.normal;
            let across = if n[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
            let along = flat(along, n).or_else(|| unit(cross(across, n))).unwrap_or([1.0, 0.0, 0.0]);
            (along, flat(down, n).unwrap_or_else(|| cross(n, along)))
        })
        .collect()
}

/// `part` in pieces that each fit one drawn part.
fn split(part: &Part) -> Vec<Part> {
    if part.faces.len() <= PART_TRIANGLES && part.vertices.len() <= PART_VERTICES {
        return vec![part.clone()];
    }
    let mut out: Vec<Part> = Vec::new();
    let mut seen: HashMap<u32, u32> = HashMap::new();
    for f in &part.faces {
        let full = out.last().is_none_or(|p| p.faces.len() >= PART_TRIANGLES || p.vertices.len() + 3 > PART_VERTICES);
        if full {
            seen.clear();
            let name = if out.is_empty() { part.name.clone() } else { numbered(&part.name, out.len() + 1) };
            out.push(Part { name, vertices: Vec::new(), faces: Vec::new() });
        }
        let to = out.last_mut().expect("just made");
        let vertices = f.vertices.map(|v| {
            *seen.entry(v).or_insert_with(|| {
                to.vertices.push(part.vertices[v as usize]);
                to.vertices.len() as u32 - 1
            })
        });
        to.faces.push(Face { vertices, ..*f });
    }
    out
}

/// `name` with a number after it, no longer than a name may be.
pub fn numbered(name: &str, n: usize) -> String {
    let end = format!("_{n}");
    let keep: String = name.chars().take(NAME_LEN.saturating_sub(end.len())).collect();
    format!("{keep}{end}")
}

/// The parts of `model` as the `mode` writer takes them.
fn render(model: &Brought, drawn: &[Part]) -> (src::Model, Vec<Vec<Vec<ExtraInfluences>>>) {
    let index = |i: Option<usize>| i.map_or(-1, |i| i as i16);
    let nodes = model.bones.iter().enumerate().map(|(i, b)| src::Node {
        name: b.name.clone(),
        next_sibling: index((i + 1..model.bones.len()).find(|n| b.parent.is_some() && model.bones[*n].parent == b.parent)),
        first_child: index(model.bones.iter().position(|c| c.parent == Some(i))),
        parent: index(b.parent),
        translation: b.translation,
        rotation: b.rotation,
        distance_from_parent: dot(b.translation, b.translation).sqrt(),
    });
    let mut extra = Vec::new();
    let mut geometries = Vec::new();
    for part in drawn {
        let all: Vec<[u32; 3]> = part.faces.iter().map(|f| f.vertices).collect();
        let frames = frames(&part.vertices, &all);
        let mut by_paint: BTreeMap<usize, Vec<[u32; 3]>> = BTreeMap::new();
        for f in &part.faces {
            by_paint.entry(f.paint).or_default().push(f.vertices);
        }
        let (mut parts, mut more) = (Vec::new(), Vec::new());
        for (paint, faces) in by_paint {
            let mut at: HashMap<u32, u16> = HashMap::new();
            let (mut vertices, mut rest) = (Vec::new(), Vec::new());
            let triangles: Vec<[u16; 3]> = faces
                .iter()
                .map(|f| {
                    f.map(|i| {
                        *at.entry(i).or_insert_with(|| {
                            let (v, (tangent, binormal)) = (&part.vertices[i as usize], frames[i as usize]);
                            let [a, b, c, d] = v.bones;
                            vertices.push(src::Vertex {
                                position: v.position,
                                normal: v.normal,
                                binormal,
                                tangent,
                                texcoord: v.uv,
                                nodes: [a.0, b.0],
                                weights: [a.1, b.1],
                            });
                            rest.push([c, d]);
                            vertices.len() as u16 - 1
                        })
                    })
                })
                .collect();
            let n = vertices.len().max(1) as f32;
            let centroid = std::array::from_fn(|k| vertices.iter().map(|v: &src::Vertex| v.position[k]).sum::<f32>() / n);
            let node = vertices.first().map_or(0, |v| v.nodes[0]);
            parts.push(src::Part {
                flags: 0,
                shader: paint as i16,
                centroid_nodes: [node, -1],
                centroid_weights: [1.0, 0.0],
                centroid,
                vertices,
                strip: src::triangles_strip(&triangles),
            });
            more.push(rest);
        }
        geometries.push(src::Geometry { flags: 0, parts });
        extra.push(more);
    }
    let regions = drawn.iter().enumerate().map(|(i, p)| src::Region {
        name: p.name.clone(),
        permutations: vec![src::Permutation { name: BASE.to_owned(), flags: 0, lods: [i as i16; 5] }],
    });
    let shader = src::ShaderRef { group: h1_map::Group::new(b"soso"), tag: h1_map::TagId(0), permutation: 0 };
    let render = src::Model {
        flags: 0,
        node_list_checksum: 0,
        lod_cutoffs: [0.0; 5],
        base_map_scale: [1.0, 1.0],
        markers: Vec::new(),
        nodes: nodes.collect(),
        regions: regions.collect(),
        geometries,
        shaders: vec![shader; model.paints.len()],
    };
    (render, extra)
}

/// The one version of each part.
pub const BASE: &str = "base";

/// Whether every edge of `polygons` has the same edge the other way round.
fn closed(polygons: &[Polygon]) -> bool {
    let key = |p: [f32; 3]| p.map(f32::to_bits);
    let edges: HashSet<_> = polygons
        .iter()
        .flat_map(|p| (0..p.points.len()).map(|i| (key(p.points[i]), key(p.points[(i + 1) % p.points.len()]))))
        .collect();
    polygons.iter().all(|p| p.flags & collision_build::TWO_SIDED == 0) && edges.iter().all(|(a, b)| edges.contains(&(*b, *a)))
}

/// `polygons` compiled and checked, without the few that lie on another.
fn compile(mut polygons: Vec<Polygon>, materials: usize) -> Option<(Bsp, usize)> {
    for lost in 0..=OVERLAPS {
        match collision_build::build(&polygons) {
            Ok(c) => return verify::check(&c.bsp, materials).is_empty().then_some((c.bsp, lost)),
            Err(collision_build::Error::Overlap { b, .. }) if b < polygons.len() => drop(polygons.remove(b)),
            Err(_) => return None,
        }
    }
    None
}

/// The convex shape round `points`, thickened when they lie flat.
fn round(points: &[[f32; 3]]) -> Option<Hull> {
    let of = |vertices: Vec<[f32; 3]>| {
        physics::enclosing(&[Hull { vertices, planes: Vec::new(), volume: 0.0, centroid: [0.0; 3], inertia: [[0.0; 3]; 3] }])
    };
    of(points.to_vec()).filter(|h| h.volume > 1e-7).or_else(|| {
        let thick = points.iter().flat_map(|p| [-THIN, THIN].map(|d| p.map(|c| c + d)).into_iter().chain((0..3).flat_map(move |k| {
            [-THIN, THIN].map(|d| std::array::from_fn(|a| if a == k { p[a] + d } else { p[a] }))
        })));
        of(thick.collect())
    })
}

/// The faces of `hull`, each a ring anticlockwise from outside.
fn faces_of(hull: &Hull, material: u16) -> Vec<Polygon> {
    let (_, half) = hull.aabb();
    let near = half.iter().fold(0.0f32, |a, b| a.max(*b)) * 1e-3 + 1e-5;
    let mut out = Vec::new();
    for p in &hull.planes {
        let n = [p[0], p[1], p[2]];
        let ring: Vec<[f32; 3]> = hull.vertices.iter().copied().filter(|v| (dot(n, *v) + p[3]).abs() <= near).collect();
        if ring.len() < 3 {
            continue;
        }
        let middle: [f32; 3] = std::array::from_fn(|k| ring.iter().map(|v| v[k]).sum::<f32>() / ring.len() as f32);
        let Some(x) = unit(sub(ring[0], middle)) else { continue };
        let y = cross(n, x);
        let mut turned: Vec<(f32, [f32; 3])> = ring.into_iter().map(|v| (dot(sub(v, middle), y).atan2(dot(sub(v, middle), x)), v)).collect();
        turned.sort_by(|a, b| a.0.total_cmp(&b.0));
        out.push(Polygon::new(turned.into_iter().map(|(_, v)| v).collect(), material));
    }
    out
}

/// `t` the other way: from the model's space into the bone's.
fn into_bone(t: &Transform) -> Transform {
    let r = std::array::from_fn(|a| std::array::from_fn(|b| t.r[b][a]));
    let back = Transform { r, t: [0.0; 3] };
    Transform { r, t: back.vector(t.t).map(|c| -c) }
}

/// The tags' shapes of `model`: what is drawn, what shots hit and what it
/// bumps by.
pub fn shapes(model: &Brought) -> Result<Shapes> {
    shapes_with_hull(model, &[])
}

fn shapes_with_hull(model: &Brought, excluded_hull_parts: &[&str]) -> Result<Shapes> {
    model.check()?;
    for name in excluded_hull_parts {
        ensure!(model.parts.iter().any(|p| p.name == *name), "{name}: no such part to exclude from the solid hull");
    }
    let mut notes = Vec::new();
    let (mut drawn, mut of) = (Vec::new(), Vec::new());
    for (i, part) in model.parts.iter().enumerate() {
        let pieces = split(part);
        if pieces.len() > 1 {
            notes.push(format!("{} has {} triangles and a part takes {PART_TRIANGLES}: it is {} parts", part.name, part.faces.len(), pieces.len()));
        }
        of.extend(std::iter::repeat_n(i, pieces.len()));
        drawn.extend(pieces);
    }
    ensure!(
        drawn.len() <= MAX_PARTS,
        "it has {} triangles in {} parts: more than {MAX_PARTS} parts of {PART_TRIANGLES} hold. Give it fewer",
        model.triangles(),
        model.parts.len()
    );
    let (render, extra) = render(model, &drawn);

    let places = model.places();
    let (mut shots, mut bumps) = (Vec::new(), Vec::new());
    let solid_parts = model.parts.iter().filter(|p| !excluded_hull_parts.contains(&p.name.as_str())).count();
    for part in &model.parts {
        let solid = !excluded_hull_parts.contains(&part.name.as_str());
        // A face follows the bone that moves its first corner most.
        let mut by_bone: BTreeMap<usize, (Vec<[u32; 3]>, Vec<u16>)> = BTreeMap::new();
        for f in &part.faces {
            let bone = part.vertices[f.vertices[0] as usize].bones[0].0.max(0) as usize;
            let to = by_bone.entry(bone).or_default();
            to.0.push(f.vertices);
            to.1.push(f.paint as u16);
        }
        let mut hits = Vec::new();
        for (bone, (faces, paints)) in by_bone {
            let back = into_bone(&places[bone]);
            let points: Vec<[f32; 3]> = part.vertices.iter().map(|v| back.point(v.position)).collect();
            let polygons = from_render(&points, &faces, &paints, &FromRender::default());
            let whole = solid && closed(&polygons);
            let used: Vec<[f32; 3]> = faces.iter().flatten().map(|i| points[*i as usize]).collect();
            let simple = round(&used);
            let built = compile(polygons, model.paints.len());
            if solid {
                let cells = built.as_ref().filter(|(_, lost)| whole && *lost == 0).map(|(bsp, _)| physics::solid_cells(bsp));
                let pieces = cells.filter(|c| !c.is_empty() && c.len() <= MAX_PIECES / solid_parts).or_else(|| simple.clone().map(|h| vec![h]));
                bumps.extend(pieces.unwrap_or_default().iter().map(|h| h.transformed(&places[bone])));
            }
            match (built, &simple) {
                (Some((bsp, lost)), _) => {
                    if lost > 0 {
                        notes.push(format!("{}: {lost} faces lie on others, and shots pass them by", part.name));
                    }
                    hits.push((bone, bsp));
                }
                (None, Some(h)) => {
                    let paint = paints.first().copied().unwrap_or(0);
                    if let Some((bsp, _)) = compile(faces_of(h, paint), model.paints.len()) {
                        notes.push(format!("{}: its faces make no solid shape, so shots hit a plain one round it", part.name));
                        hits.push((bone, bsp));
                    } else {
                        notes.push(format!("{}: shots pass through it, as its faces make no shape", part.name));
                    }
                }
                (None, None) => notes.push(format!("{}: it is a point or a line, and shots pass through it", part.name)),
            }
        }
        shots.push(hits);
    }
    if bumps.len() > MAX_PIECES {
        bumps = physics::enclosed(bumps);
        notes.push("It bumps by one plain shape round the whole of it, as it has too many pieces".into());
    }
    ensure!(!bumps.is_empty(), "it is a point or a line: there is nothing to bump into");
    let volume: f32 = bumps.iter().map(|h| h.volume).sum();
    let mass = model.mass.filter(|m| m.is_finite() && *m > 0.0).unwrap_or_else(|| (volume * DENSITY).clamp(MASS[0], MASS[1]));
    Ok(Shapes { render, extra, shots, of, bumps, mass, notes })
}

/// `elements` end to end, their fixups moved with them.
fn array(elements: Vec<Block>, stride: usize) -> Block {
    let mut out = Block::zeroed(elements.len() * stride);
    for (i, e) in elements.into_iter().enumerate() {
        out.bytes[i * stride..(i + 1) * stride].copy_from_slice(&e.bytes);
        for mut f in e.fixups {
            f.offset += (i * stride) as u32;
            out.fixups.push(f);
        }
    }
    out
}

fn list(root: &mut Block, at: u32, elements: Vec<Block>, stride: usize) {
    if !elements.is_empty() {
        root.block(at, elements.len() as u32, array(elements, stride));
    }
}

/// The `coll`: a region a part of the file, one version, a BSP a bone.
fn coll(model: &Brought, shapes: &Shapes, variants: &[damage::Hits]) -> Block {
    let named = |name: &str, size: usize| {
        let mut b = Block::zeroed(size);
        b.string_id(0, name);
        b
    };
    let mut root = Block::zeroed(COLL_ROOT_SIZE);
    list(&mut root, 0x14, model.paints.iter().map(|p| named(&p.name, 4)).collect(), 4);
    let regions = model.parts.iter().zip(&shapes.shots).enumerate().map(|(i, (part, hits))| {
        let version = |name: &str, hits: &[(usize, Bsp)]| {
            let mut version = named(name, 0x14);
            list(&mut version, 4, hits.iter().map(|(bone, bsp)| bsp_element(bsp, *bone as u32)).collect(), BSP_SIZE);
            version
        };
        let mut versions = vec![version(BASE, hits)];
        versions.extend(variants.iter().map(|variant| version(&variant.name, &variant.parts[i])));
        let mut region = named(&part.name, 12);
        list(&mut region, 4, versions, 0x14);
        region
    });
    list(&mut root, 0x1c, regions.collect(), 12);
    let nodes = shapes.render.nodes.iter().map(|n| {
        let mut b = named(&n.name, 12);
        b.put_u16(4, u16::MAX).put_u16(6, n.parent as u16).put_u16(8, n.next_sibling as u16).put_u16(10, n.first_child as u16);
        b
    });
    list(&mut root, 0x2c, nodes.collect(), 12);
    root
}

/// The tags [`install`] added: group, path and id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Added {
    pub tags: Vec<(FourCC, String, TagId)>,
    pub model: TagId,
}

/// Every tag `model` is made into at `path`, before any is made: what must
/// be free.
pub fn paths(model: &Brought, path: &str) -> Vec<(FourCC, String)> {
    let shaders = model.paints.iter().flat_map(|p| [b"bitm", b"shad"].map(|g| (FourCC(*g), format!("{path}\\{}", p.name))));
    shaders.chain([b"mode", b"coll", b"phmo", b"jmad", b"hlmt"].map(|g| (FourCC(*g), path.to_owned()))).collect()
}

/// Adds `model`'s tags to `set` at `path`, drawn with `shading`. `animation`
/// is the graph of the skeleton its bones are of, when they are a game
/// model's; a model with none gets a graph of its own.
pub fn install(set: &mut TagSet, shading: &Shading, path: &str, model: &Brought, animation: Option<TagId>) -> Result<(Added, Vec<String>)> {
    install_rigged(set, shading, path, model, animation.map(|id| Motion { id, graph: None }), &[], &[])
}

/// A marker in the space of one of the model's bones. Markers with the
/// same name go in one group available in every permutation.
#[derive(Clone, Debug, PartialEq)]
pub struct RigMarker {
    pub name: String,
    pub node: usize,
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
}

/// Adds a brought model with its rig's markers. Parts with their own
/// ground contacts stay in the render and shot tags and out of the solid
/// physics hull.
pub fn install_rigged(
    set: &mut TagSet,
    shading: &Shading,
    path: &str,
    model: &Brought,
    animation: Option<Motion<'_>>,
    markers: &[RigMarker],
    excluded_hull_parts: &[&str],
) -> Result<(Added, Vec<String>)> {
    install_rigged_variants(set, shading, path, model, animation, markers, excluded_hull_parts, &[], &BTreeMap::new())
}

/// As [`install_rigged`], with render and shot permutations of the same rig.
/// A part absent in an alternate has no visible or shootable faces there.
/// The physics hull continues to come from the original mesh.
pub fn install_rigged_variants(
    set: &mut TagSet,
    shading: &Shading,
    path: &str,
    model: &Brought,
    animation: Option<Motion<'_>>,
    markers: &[RigMarker],
    excluded_hull_parts: &[&str],
    variants: &[(String, Brought)],
    borrowed_shaders: &BTreeMap<String, TagId>,
) -> Result<(Added, Vec<String>)> {
    let mut shapes = shapes_with_hull(model, excluded_hull_parts)?;
    let mut with_paints;
    let (model, hits) = if variants.is_empty() {
        (model, Vec::new())
    } else {
        with_paints = model.clone();
        let hits = damage::merge(&mut with_paints, &mut shapes, variants)?;
        (&with_paints as &Brought, hits)
    };
    let mut groups_by_name = BTreeMap::<&str, Vec<src::MarkerInstance>>::new();
    for marker in markers {
        ensure!(marker.node < model.bones.len(), "{}: its marker's bone is missing", marker.name);
        ensure!(!marker.name.is_empty(), "a marker has no name");
        ensure!(marker.translation.iter().chain(&marker.rotation).all(|c| c.is_finite()), "{}: its marker pose needs finite numbers", marker.name);
        groups_by_name.entry(&marker.name).or_default().push(src::MarkerInstance {
            region: -1,
            permutation: -1,
            node: marker.node as i8,
            translation: marker.translation,
            rotation: marker.rotation,
        });
    }
    shapes.render.markers = groups_by_name.into_iter().map(|(name, instances)| src::Marker {
        name: name.to_owned(),
        instances,
    }).collect();
    groups(set);
    set.add_group(FourCC(*b"coll"), None, None);
    for (group, path) in paths(model, path) {
        ensure!(set.find(group, &path).is_none(), "the map already has {path}.{group}");
    }
    let mut tags = Vec::new();
    let mut shaders = Vec::new();
    for paint in &model.paints {
        if let Some(&shader) = borrowed_shaders.get(&paint.name) {
            shaders.push(shader);
            continue;
        }
        let at = format!("{path}\\{}", paint.name);
        let bitmap = texture::bitmap(&paint.picture)
            .with_context(|| paint.name.clone())?
            .install(set, &at)
            .map_err(|e| anyhow!("{at}.bitm: {e}"))?;
        let bound = Bound { id: bitmap, scale: [1.0, 1.0], lod_offset: shad::lod_offset(paint.picture.width as u16, paint.picture.height as u16) };
        let shader = shading.library.build(shading.layout, &HashMap::from([(Role::Base, bound)])).map_err(|e| anyhow!("{at}.shad: {e}"))?;
        let shader = set.add_tag(FourCC(*b"shad"), &at, TagPayload::Built(shader))?;
        tags.extend([(FourCC(*b"bitm"), at.clone(), bitmap), (FourCC(*b"shad"), at, shader)]);
        shaders.push(shader);
    }
    let render = convert_model_skinned(&shapes.render, &model.name, &ModelOptions { shaders, strips: false }, &shapes.extra)
        .map_err(|e| anyhow!("mode: {e}"))?
        .install(set, path)
        .map_err(|e| anyhow!("mode: {e}"))?;
    let collision = set.add_tag(FourCC(*b"coll"), path, TagPayload::Built(coll(model, &shapes, &hits)))?;
    let words = BodyWords { flags: 0, motion: 2, word_1e: size_class(physics::bounding_radius(&shapes.bumps)) };
    let body = Body { node: -1, pieces: shapes.bumps, mass: shapes.mass };
    let physics = rebuild::physics_model(&[body], &[], words, &[]).map_err(|e| anyhow!("phmo: {e}"))?;
    let physics = set.add_tag(FourCC(*b"phmo"), path, TagPayload::Built(physics))?;
    let nodes = &shapes.render.nodes;
    let own = match animation {
        Some(m) if m.fits(nodes.len()) => None,
        Some(m) => Some(graph::graph(nodes, m.graph.map(|g| (m.id, g)))?),
        None => Some(graph::graph(nodes, None)?),
    };
    let animation = match own {
        Some(own) => {
            set.add_group(FourCC(*b"jmad"), None, None);
            let id = set.add_tag(FourCC(*b"jmad"), path, TagPayload::Built(own))?;
            tags.push((FourCC(*b"jmad"), path.to_owned(), id));
            Some(id)
        }
        None => animation.map(|m| m.id),
    };
    let regions = shapes.render.regions.iter().zip(&shapes.of).enumerate().map(|(i, (r, of))| {
        // The game makes the bodies the regions name, and none without one:
        // the first region has the model's one body.
        let body = if i == 0 { 0 } else { -1 };
        // The first of a part's pieces has the whole part's shape to hit.
        let first = shapes.of.iter().position(|o| o == of).is_some_and(|i| shapes.render.regions[i].name == r.name);
        let collision = if first { *of as i8 } else { -1 };
        rebuild::Region {
            name: r.name.clone(),
            collision,
            physics: body,
            permutations: vec![rebuild::Permutation { name: BASE.to_owned(), collision: if first { 0 } else { -1 }, physics: body, not_random: false }],
        }
    });
    let hlmt = rebuild::model(&rebuild::Model {
        render,
        collision: Some(collision),
        animation,
        physics: Some(physics),
        nodes: hlmt_nodes(&shapes.render),
        regions: regions.collect(),
        materials: model
            .paints
            .iter()
            .map(|p| ModelMaterial { name: p.name.clone(), global: shading.material.0.clone(), global_index: shading.material.1 })
            .collect(),
    })
    .map_err(|e| anyhow!("hlmt: {e}"))?;
    let hlmt = set.add_tag(FourCC(*b"hlmt"), path, TagPayload::Built(hlmt))?;
    for (group, id) in [(b"mode", render), (b"coll", collision), (b"phmo", physics), (b"hlmt", hlmt)] {
        tags.push((FourCC(*group), path.to_owned(), id));
    }
    Ok((Added { tags, model: hlmt }, shapes.notes))
}

/// `text` as the name of a bone, part or material: the game's form, no
/// longer than a name may be, and `none` when nothing of it is left.
pub fn name_of(text: &str, none: &str) -> String {
    let plain: String = sid_name(text).chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let short: String = plain.trim_matches('_').chars().take(NAME_LEN).collect();
    if short.is_empty() { none.to_owned() } else { short }
}

#[cfg(test)]
#[path = "brought_tests.rs"]
mod tests;

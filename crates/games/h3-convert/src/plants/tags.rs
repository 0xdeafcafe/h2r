//! A Halo 3 set as Halo 2's (`DECR`), with the shader it draws with
//! (docs/games/h3/plants.md, "The set").
//!
//! The set has one class of models. Its first variants are the set's kinds,
//! in the size range every imported plant is written in, and are never
//! chosen by chance; as many follow for ick's plant brush.

use h1_store::{Built, Refs};
use map::FourCC;
use map::build::{Block, RawId, RawRef};
use tags::decorators::{ClassLook, PlantKind, SetLook, VariantLook};
use tags::geometry::{ResourceKind, SectionLayout};
use tags::geometry_write::{ResourceData, SectionData, encode_section, pack_normpacked3};
use tags::repo::{Body, LooseTag, TagKey, Value};

use super::field::SIZES;
use super::{Set, Shape};
use crate::objects::{Out, SELF_ID};
use crate::structure::key;
use crate::{Result, invalid};

/// The Halo 2 shader a set's is a copy of, with its own picture.
pub const TEMPLATE: &str = "scenarios\\decorators\\combat\\shaders\\models";
/// The sizes the brush lays.
const BRUSH: [f32; 2] = [0.35, 0.65];
/// Where a plant starts to thin and how fast, as the shipped sets have it.
const FADE: [f32; 2] = [0.4, 0.625];
const WHITE: u32 = 0x00ff_ffff;
/// The bits of an instance's word that name its variant hold this many.
const MOST_VARIANTS: usize = 64;

const ROOT: usize = 0x6c;
const VARIANT: usize = 0x28;
const VERTEX: usize = 0x38;
const DRAWN: usize = 0x20;
const SECTION: usize = 0x20;
const LAYOUT: SectionLayout = SectionLayout {
    section_size: SECTION as u32,
    parts: None,
    part_stride: 0x48,
    subparts: None,
    subpart_stride: 8,
    subparts_tile_indices: true,
    indices: None,
    vertex_buffers: 0,
    descriptor_stride: 0x20,
};

/// What a set of `kinds` lays, as [`tags::decorators::read_look`] reads it
/// back from [`set`].
pub fn look(kinds: usize) -> SetLook {
    let variant = |size, weight| VariantLook {
        flags: 1,
        weight,
        size,
        tints: [WHITE; 2],
        takes: [0.0, 1.0],
        sprites: Vec::new(),
    };
    let laid = (0..kinds).map(|_| variant(SIZES, 0));
    let brushed = (0..kinds).map(|_| variant(BRUSH, 1));
    SetLook { classes: vec![ClassLook { kind: PlantKind::Model, variants: laid.chain(brushed).collect() }] }
}

/// The key of the set at `path`.
pub fn set_key(prefix: &str, path: &str) -> TagKey {
    key(prefix, FourCC(*b"DECR"), path)
}

/// The key of the shader the set at `path` draws with.
pub fn shader_key(prefix: &str, path: &str) -> TagKey {
    key(prefix, FourCC(*b"shad"), path)
}

/// The `DECR` of `set`.
pub fn set(prefix: &str, set: &Set, shapes: &[Shape]) -> Result<Out> {
    let kinds = shapes.len();
    if kinds == 0 || kinds * 2 > MOST_VARIANTS {
        return Err(invalid(format!("{}: {kinds} kinds, of the {} a set holds", set.path, MOST_VARIANTS / 2)));
    }
    let mut refs = Refs::new();
    let mut root = Block::zeroed(ROOT);
    let mut shaders = Block::zeroed(8);
    shaders.tag_ref(0, refs.id(&shader_key(prefix, &set.path)));
    root.block(0, 1, shaders);
    root.put_f32(8, FADE[0]).put_f32(0xc, FADE[1]);

    let look = look(kinds);
    let variants = &look.classes[0].variants;
    let mut rows = Block::zeroed(variants.len() * VARIANT);
    for (i, v) in variants.iter().enumerate() {
        let at = i * VARIANT;
        rows.bytes[at + 8] = v.flags;
        rows.bytes[at + 9] = reach(set.fade[1]);
        rows.bytes[at + 0xa] = (i % kinds) as u8;
        rows.bytes[at + 0xb] = v.weight as u8;
        rows.put_f32(at + 0xc, v.size[0]).put_f32(at + 0x10, v.size[1]);
        rows.put_u32(at + 0x14, v.tints[0]).put_u32(at + 0x18, v.tints[1]);
        rows.put_f32(at + 0x1c, v.takes[0]).put_f32(at + 0x20, v.takes[1]);
    }
    let mut class = Block::zeroed(0x14);
    class.put_f32(8, 1.0);
    class.block(0xc, variants.len() as u32, rows);
    root.block(0x10, 1, class);

    let Meshes { models, wide, indices, drawn } = meshes(set, shapes)?;
    root.block(0x18, kinds as u32, models);
    root.block(0x20, (wide.len() / VERTEX) as u32, Block::new(wide));
    root.block(0x28, (indices.len() / 2) as u32, Block::new(indices));

    // One stream: position, frame and texture coordinate.
    let mut section = vec![0; SECTION];
    section[..2].copy_from_slice(&[0x33, DRAWN as u8]);
    let size = drawn.len() as u32;
    let stream = ResourceData {
        kind: ResourceKind::VertexBuffer,
        unknown_1: 2,
        field: 0,
        secondary: 0xffff,
        bytes: Some(drawn),
        declared_size: size,
    };
    let made = encode_section(&LAYOUT, &SectionData::new(section, vec![stream])).map_err(|e| invalid(format!("{}: {e}", set.path)))?;
    root.raw(0x38, RawRef::Local(RawId(0)));
    root.put_u32(0x3c, made.block.len() as u32);
    root.put_u32(0x40, made.section_size).put_u32(0x44, made.resource_size);
    let resources: Vec<u8> = made.resources.iter().flat_map(|r| r.encode()).collect();
    root.block(0x48, made.resources.len() as u32, Block::new(resources));
    root.fixup(0x50, map::build::FixupKind::TagId(SELF_ID));
    root.put_u16(0x54, -8i16 as u16);
    root.bytes[0x57] = 1;
    root.put_u32(0x58, u32::MAX);
    Ok(Out {
        key: set_key(prefix, &set.path),
        root,
        raw: vec![(made.block, tags::decorators::RAW_ALIGN)],
        refs,
    })
}

/// Which of Halo 2's three distances, 8, 16 and 24 units, holds `end`.
fn reach(end: f32) -> u8 {
    match end {
        e if e <= 8.0 => 0,
        e if e <= 16.0 => 1,
        _ => 2,
    }
}

struct Meshes {
    /// Eight bytes a kind: its name, first index and count.
    models: Block,
    wide: Vec<u8>,
    indices: Vec<u8>,
    drawn: Vec<u8>,
}

fn meshes(set: &Set, shapes: &[Shape]) -> Result<Meshes> {
    let mut out = Meshes { models: Block::zeroed(shapes.len() * 8), wide: Vec::new(), indices: Vec::new(), drawn: Vec::new() };
    let full = || invalid(format!("{}: over 32767 indices", set.path));
    for (i, shape) in shapes.iter().enumerate() {
        let base = out.wide.len() / VERTEX;
        for v in &shape.vertices {
            let tangent = orthogonal(v.normal);
            let bitangent = cross(v.normal, tangent);
            let floats = v.position.iter().chain(&v.normal).chain(&tangent).chain(&bitangent).chain(&v.texcoord);
            out.wide.extend(floats.flat_map(|f| f.to_le_bytes()));
            out.drawn.extend(v.position.iter().flat_map(|f| f.to_le_bytes()));
            out.drawn.extend([v.normal, tangent, bitangent].iter().flat_map(|n| pack_normpacked3(*n).to_le_bytes()));
            out.drawn.extend(v.texcoord.iter().flat_map(|f| f.to_le_bytes()));
        }
        let first = out.indices.len() / 2;
        let is_against = faces_away(shape);
        for t in &shape.triangles {
            let [a, b, c] = t.map(|i| base + usize::from(i));
            let front = if is_against { [a, c, b] } else { [a, b, c] };
            let back = [front[0], front[2], front[1]];
            for i in front.into_iter().chain(set.is_two_sided.then_some(back).into_iter().flatten()) {
                out.indices.extend(u16::try_from(i).map_err(|_| full())?.to_le_bytes());
            }
        }
        let count = out.indices.len() / 2 - first;
        let [first, count] = [i16::try_from(first).map_err(|_| full())?, i16::try_from(count).map_err(|_| full())?];
        out.models.put_u16(i * 8 + 4, first as u16).put_u16(i * 8 + 6, count as u16);
    }
    Ok(out)
}

/// Whether most of the triangles wind clockwise about their own normals,
/// which is not Halo 2's way.
fn faces_away(shape: &Shape) -> bool {
    let with: i32 = shape
        .triangles
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| &shape.vertices[usize::from(i)]);
            let edge = |v: &crate::geometry::Vertex| std::array::from_fn(|k| v.position[k] - a.position[k]);
            let face = cross(edge(b), edge(c));
            let d: f32 = (0..3).map(|k| face[k] * a.normal[k]).sum();
            i32::from(d > 0.0) - i32::from(d < 0.0)
        })
        .sum();
    with < 0
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// A unit square to `n`.
fn orthogonal(n: [f32; 3]) -> [f32; 3] {
    let v = if n[2].abs() < 0.9 { [n[1], -n[0], 0.0] } else { [0.0, n[2], -n[1]] };
    let long = v.iter().map(|c| c * c).sum::<f32>().sqrt().max(1e-6);
    v.map(|c| c / long)
}

/// The shader the set at `path` draws with: `template` ([`TEMPLATE`]), its
/// pictures all `picture`, a `width` by `height` bitmap.
pub fn shader(prefix: &str, path: &str, template: &LooseTag, picture: &TagKey, size: [u16; 2]) -> Result<Built> {
    let Body::Tree(tree) = &template.body else {
        return Err(invalid(format!("{TEMPLATE} is an alias, not a tree")));
    };
    let mut tree = tree.clone();
    let mut templates: Vec<TagKey> = Vec::new();
    let mut swapped = 0;
    for value in tree.nodes.iter_mut().flat_map(|n| &mut n.fields).map(|(_, v)| v) {
        let Value::Ref(k) = value else { continue };
        if &k.group.0 == b"bitm" {
            *k = picture.clone();
            swapped += 1;
        } else if !templates.contains(k) {
            templates.push(k.clone());
        }
    }
    if swapped == 0 {
        return Err(invalid(format!("{TEMPLATE} names no picture to change")));
    }
    // The compiled element's bitmaps, 12 bytes each: the tag, its index and
    // its level of detail offset.
    let bias = h1_convert::shad::lod_offset(size[0], size[1]).to_le_bytes();
    let compiled: Vec<u32> = children(&tree, 0, 0x20).into_iter().flat_map(|n| children(&tree, n, 4)).collect();
    for n in compiled {
        for row in tree.nodes[n as usize].bytes.chunks_exact_mut(0xc) {
            row[8..].copy_from_slice(&bias);
        }
    }
    Ok(Built {
        tag: LooseTag { key: shader_key(prefix, path), body: Body::Tree(tree) },
        raws: Vec::new(),
        templates,
    })
}

/// The array at field `at` of the first element of node `node`.
fn children(tree: &tags::repo::Tree, node: u32, at: u32) -> Option<u32> {
    tree.nodes.get(node as usize)?.fields.iter().find_map(|(offset, v)| match v {
        Value::Block(child) if *offset == at => Some(*child),
        _ => None,
    })
}

#[cfg(test)]
#[path = "tags_tests.rs"]
mod tests;

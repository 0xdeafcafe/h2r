//! A loose render model (`mode` of a tag store) read into triangles and
//! markers, with no map open (docs/dev/cross-game-data.md, "Weapon icons").
//!
//! The Map path ([`crate::model::RenderModelGeometry`]) decodes a model of a
//! built cache. A store keeps the same tag as a [`LooseTag`] whose sections
//! point at raw blocks ([`RawRes`]); this reader decodes the tag's record
//! with the definition, rebuilds each section's geometry block info from the
//! record's fields, and decodes the block with the same code the Map path
//! uses ([`crate::geometry::LoadedBlock`], [`crate::geometry::decode_section`]
//! with [`MODEL_SECTION`], [`crate::geometry::Section::vertices`]).
//!
//! What it returns is what a silhouette needs and no more:
//!
//! - the triangles of the model's default look: for each region its first
//!   permutation that is not named `hidden` (else its first), at the
//!   highest-detail section it has, each section once; parts the engine does
//!   not submit ([`crate::geometry::Part::is_drawn`]) are left out. Positions
//!   are model space as the section stores them (the conversions of Halo 1's
//!   and Halo 3's models write model-space positions with node influences);
//! - the markers, each at its node's model-space position.
//!
//! A tag that does not decode, a section with no raw block, or a block the
//! shared decoder refuses is an error naming the section.
use crate::defs::{Defs, RawVal, Record, Str, Val, decode};
use crate::geometry::{
    BlockResource, Compression, GeometryBlockInfo, LoadedBlock, ResourceKind, Section, Vertices, decode_section,
};
use crate::model::MODEL_SECTION;
use crate::repo::{LooseTag, RawRes};
use map::FourCC;

/// A triangle: positions, normals and the part it came from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LooseTri {
    pub p: [[f32; 3]; 3],
    pub n: [[f32; 3]; 3],
    /// A number for each drawn part of the model, for seams between parts.
    pub part: u32,
}

/// A loose model's drawable default look.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LooseModel {
    pub tris: Vec<LooseTri>,
    /// Marker name and model-space position.
    pub markers: Vec<(String, [f32; 3])>,
}

/// The bytes of a raw resource of the tag.
pub type Fetch<'a> = &'a mut dyn FnMut(&RawRes) -> Result<Vec<u8>, String>;

/// Read the loose `mode` tag `tag`, fetching its section blocks with `fetch`.
pub fn read(tag: &LooseTag, fetch: Fetch<'_>) -> Result<LooseModel, String> {
    let def = Defs::builtin()
        .group(FourCC(*b"mode"))
        .ok_or("no definition for mode")?;
    let rec = decode(def, tag).map_err(|e| format!("{}: {e}", tag.key))?;
    build(&rec, fetch).map_err(|e| format!("{}: {e}", tag.key))
}

/// [`read`] over the tag's decoded record.
pub fn build(rec: &Record, fetch: Fetch<'_>) -> Result<LooseModel, String> {
    let nodes = nodes_of(rec);
    let world = world_transforms(&nodes);
    let compression = compression_of(rec);
    let sections = block(rec, "sections");
    let mut model = LooseModel::default();
    let mut part_no = 0u32;
    for index in visible_sections(rec, sections.len()) {
        let (geometry, vertices) = decode_one(&sections[index], compression.as_ref(), &mut *fetch)
            .map_err(|e| format!("section {index}: {e}"))?;
        for part in geometry.parts.iter().filter(|p| p.is_drawn()) {
            part_no += 1;
            for t in geometry.part_triangles(part) {
                let at = |k: u16| usize::from(k);
                if t.iter().any(|&k| at(k) >= vertices.positions.len()) {
                    return Err(format!("section {index}: an index past its {} vertices", vertices.positions.len()));
                }
                let p = t.map(|k| vertices.positions[at(k)]);
                let face = face_normal(p);
                let n = t.map(|k| vertices.normals.get(at(k)).copied().unwrap_or(face));
                model.tris.push(LooseTri { p, n, part: part_no });
            }
        }
    }
    for group in block(rec, "marker_groups") {
        let name = text(group.get("name"));
        for m in block(group, "markers") {
            let node = usize::from(int(m.get("node")) as u8);
            let t = floats::<3>(m.get("translation")).unwrap_or([0.0; 3]);
            let (rot, pos) = world.get(node).copied().unwrap_or((IDENTITY, [0.0; 3]));
            let at = std::array::from_fn(|r| pos[r] + (0..3).map(|k| rot[r][k] * t[k]).sum::<f32>());
            model.markers.push((name.clone(), at));
        }
    }
    Ok(model)
}

/// Section `index` of the decoded record of a `mode` tag, whole: its parts
/// with their materials, and its vertices in model space.
pub fn section(rec: &Record, index: usize, fetch: Fetch<'_>) -> Result<(Section, Vertices), String> {
    let sections = block(rec, "sections");
    let one = sections.get(index).ok_or_else(|| format!("the model has {} sections, not {}", sections.len(), index + 1))?;
    decode_one(one, compression_of(rec).as_ref(), fetch).map_err(|e| format!("section {index}: {e}"))
}

fn decode_one(
    section: &Record,
    compression: Option<&Compression>,
    fetch: Fetch<'_>,
) -> Result<(Section, Vertices), String> {
    let info = block_info(section)?;
    let Some(Val::Raw(RawVal::Res(res))) = section.get("block_raw") else {
        return Err("no raw block of its own".into());
    };
    let loaded = LoadedBlock::parse(&info, fetch(res)?).map_err(|e| e.to_string())?;
    let count = usize::try_from(int(section.get("vertex_count"))).unwrap_or(0);
    let geometry = decode_section(loaded, &MODEL_SECTION, Some(count)).map_err(|e| e.to_string())?;
    let vertices = geometry.vertices(compression).map_err(|e| e.to_string())?;
    Ok((geometry, vertices))
}

const IDENTITY: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

fn block<'a>(rec: &'a Record, name: &str) -> &'a [Record] {
    match rec.get(name) {
        Some(Val::Block(b)) => b,
        _ => &[],
    }
}

fn int(v: Option<&Val>) -> i64 {
    match v {
        Some(Val::Int(n)) => *n,
        Some(Val::Enum(n) | Val::Flags(n) | Val::Word(n)) => i64::from(*n),
        _ => 0,
    }
}

fn text(v: Option<&Val>) -> String {
    match v {
        Some(Val::String(Str::Text(s))) => s.clone(),
        _ => String::new(),
    }
}

fn floats<const N: usize>(v: Option<&Val>) -> Option<[f32; N]> {
    let Some(Val::List(l)) = v else { return None };
    let mut out = [0.0; N];
    if l.len() != N {
        return None;
    }
    for (o, x) in out.iter_mut().zip(l) {
        *o = match x {
            Val::Float(f) => *f,
            Val::Int(n) => *n as f32,
            _ => return None,
        };
    }
    Some(out)
}

fn compression_of(rec: &Record) -> Option<Compression> {
    let c = block(rec, "compression").first()?;
    Some(Compression {
        position: floats::<6>(c.get("position_bounds"))?,
        texcoord: floats::<4>(c.get("texcoord_bounds"))?,
    })
}

/// Per node: parent, rotation quaternion (x, y, z, w) and translation, both
/// relative to the parent.
fn nodes_of(rec: &Record) -> Vec<(i16, [f32; 4], [f32; 3])> {
    block(rec, "nodes")
        .iter()
        .map(|n| {
            (
                int(n.get("parent_index")) as i16,
                floats::<4>(n.get("orientation")).unwrap_or([0.0, 0.0, 0.0, 1.0]),
                floats::<3>(n.get("translation")).unwrap_or([0.0; 3]),
            )
        })
        .collect()
}

/// The sections of the default look, each once, in region order.
pub fn visible_sections(rec: &Record, section_count: usize) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    for region in block(rec, "regions") {
        let perms = block(region, "permutations");
        let Some(perm) = perms
            .iter()
            .find(|p| !text(p.get("name")).contains("hidden"))
            .or(perms.first())
        else {
            continue;
        };
        let best = ["lod5_section", "lod4_section", "lod3_section", "lod2_section", "lod1_section", "lod0_section"]
            .iter()
            .map(|f| int(perm.get(f)))
            .find(|&s| s >= 0 && (s as usize) < section_count);
        if let Some(s) = best
            && !out.contains(&(s as usize))
        {
            out.push(s as usize);
        }
    }
    out
}

/// The section's geometry block info from its record's fields.
fn block_info(section: &Record) -> Result<GeometryBlockInfo, String> {
    let Some(Val::Raw(RawVal::Res(res))) = section.get("block_raw") else {
        return Err("no raw block of its own".into());
    };
    let mut resources = Vec::new();
    for element in block(section, "resources") {
        let Some(Val::Struct(r)) = element.get("resource") else {
            return Err("a block resource has no record".into());
        };
        let kind = match int(r.get("kind")) {
            0 => ResourceKind::Block,
            1 => ResourceKind::Data,
            2 => ResourceKind::VertexBuffer,
            k => return Err(format!("block resource kind {k}")),
        };
        let offset = int(r.get("offset")) as u32;
        resources.push(BlockResource {
            kind,
            unknown_1: int(r.get("resource_kind_code")) as u8,
            unknown_2: int(r.get("source_field_offset")) as u16,
            field_offset: int(r.get("field_offset")) as u16,
            secondary: int(r.get("element_size")) as u16,
            size: int(r.get("size")) as u32,
            offset: (offset != u32::MAX).then_some(offset),
        });
    }
    Ok(GeometryBlockInfo {
        block: None,
        block_size: res.len,
        section_size: int(section.get("section_struct_size")) as u32,
        resource_size: int(section.get("resource_area_size")) as u32,
        resources,
        owner: map::TagId::NULL,
        runtime_block_offset: -8,
        runtime_loaded: 0,
        unknown_1f: 1,
        runtime_cache_handle: u32::MAX,
    })
}

fn face_normal(p: [[f32; 3]; 3]) -> [f32; 3] {
    let a = [p[1][0] - p[0][0], p[1][1] - p[0][1], p[1][2] - p[0][2]];
    let b = [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]];
    let n = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if l > 1e-12 { [n[0] / l, n[1] / l, n[2] / l] } else { [0.0, 0.0, 1.0] }
}

fn quat_matrix(q: [f32; 4]) -> [[f32; 3]; 3] {
    let [x, y, z, w] = q;
    [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - w * z), 2.0 * (x * z + w * y)],
        [2.0 * (x * y + w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - w * x)],
        [2.0 * (x * z - w * y), 2.0 * (y * z + w * x), 1.0 - 2.0 * (x * x + y * y)],
    ]
}

type Pose = ([[f32; 3]; 3], [f32; 3]);

/// Model-space rotation and position of each node from parent-relative
/// rotations and translations; nodes may come in any order. The convention
/// is `h1_assets::models::mode::world_transforms`'s, which the converted
/// models are written with.
pub fn world_transforms(nodes: &[(i16, [f32; 4], [f32; 3])]) -> Vec<Pose> {
    fn solve(i: usize, nodes: &[(i16, [f32; 4], [f32; 3])], out: &mut Vec<Option<Pose>>, depth: usize) -> Pose {
        if let Some(v) = out[i] {
            return v;
        }
        let (parent, q, t) = nodes[i];
        let local = quat_matrix(q);
        let v = if parent >= 0 && (parent as usize) < nodes.len() && depth < nodes.len() {
            let (pm, pp) = solve(parent as usize, nodes, out, depth + 1);
            let m = std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| pm[r][k] * local[k][c]).sum()));
            let p = std::array::from_fn(|r| pp[r] + (0..3).map(|k| pm[r][k] * t[k]).sum::<f32>());
            (m, p)
        } else {
            (local, t)
        };
        out[i] = Some(v);
        v
    }
    let mut out = vec![None; nodes.len()];
    (0..nodes.len()).map(|i| solve(i, nodes, &mut out, 0)).collect()
}

#[cfg(test)]
mod tests;

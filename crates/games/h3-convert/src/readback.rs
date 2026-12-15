//! A written `sbsp`'s cluster sections read back through the game's own
//! section reader (`tags::geometry`), and a collision BSP's surfaces as
//! triangles: what the render geometry checks compare
//! (docs/games/h3/geometry.md, "Checking the render geometry").

use map::build::{FixupKind, RawRef};
use tags::collision::Bsp;
use tags::geometry::{BlockResource, GeometryBlockInfo, LoadedBlock, ResourceKind};

use crate::structure::Written;
use crate::{Result, invalid};

/// A triangle's three corners.
pub type Triangle = [[f32; 3]; 3];

/// One part of a section as the game reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct ReadPart {
    /// The part's flags (bit 3: a triangle list).
    pub flags: u16,
    /// The structure material.
    pub material: u16,
    /// Its triangles, degenerate ones dropped, as positions.
    pub triangles: Vec<Triangle>,
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().expect("4 bytes"))
}
fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}

/// Halo 2 cluster `cluster`'s section of `w`, read from its raw block and
/// block info as the game's loader reads them (`LoadedBlock::parse`,
/// `decode_section`, `Section::part_triangles`). A cluster with an empty
/// section has no parts. On a wide level the cluster's section is the
/// `wgeo` tag's ([`Written::wgeo`]), not the `sbsp`'s part table.
pub fn cluster_section(w: &Written, cluster: usize) -> Result<Vec<ReadPart>> {
    if let Some(id) = w.wgeo {
        return wide_cluster_section(w, id, cluster);
    }
    let clusters = w
        .root
        .fixups
        .iter()
        .find_map(|f| match &f.kind {
            FixupKind::Block { child, .. } if f.offset == 0x9c => Some(child),
            _ => None,
        })
        .ok_or_else(|| invalid("the written sbsp has no cluster block"))?;
    let base = h1_convert::structure::CLUSTER * cluster;
    let e = clusters
        .bytes
        .get(base..base + h1_convert::structure::CLUSTER)
        .ok_or_else(|| invalid(format!("no written cluster {cluster}")))?;
    let raw = clusters
        .fixups
        .iter()
        .find_map(|f| match &f.kind {
            FixupKind::Raw(RawRef::Local(id)) if f.offset as usize == base + 0x28 => Some(id.0),
            _ => None,
        })
        .ok_or_else(|| invalid(format!("cluster {cluster} has no raw block")))?;
    let table: Vec<u8> = clusters
        .fixups
        .iter()
        .find_map(|f| match &f.kind {
            FixupKind::Block { child, .. } if f.offset as usize == base + 0x38 => Some(child.bytes.clone()),
            _ => None,
        })
        .unwrap_or_default();
    let resources = table
        .chunks_exact(BlockResource::SIZE)
        .map(|r| {
            Ok(BlockResource {
                kind: match r[0] {
                    0 => ResourceKind::Block,
                    1 => ResourceKind::Data,
                    2 => ResourceKind::VertexBuffer,
                    k => return Err(invalid(format!("block resource kind {k}"))),
                },
                unknown_1: r[1],
                unknown_2: u16_at(r, 2),
                field_offset: u16_at(r, 4),
                secondary: u16_at(r, 6),
                size: u32_at(r, 8),
                offset: Some(u32_at(r, 12)).filter(|&o| o != u32::MAX),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let bytes = w
        .set
        .raw
        .get(raw)
        .ok_or_else(|| invalid(format!("raw block {raw} is not in the set")))?
        .bytes
        .clone();
    let info = GeometryBlockInfo {
        block: None,
        block_size: u32_at(e, 0x2c),
        section_size: u32_at(e, 0x30),
        resource_size: u32_at(e, 0x34),
        resources,
        owner: map::TagId::NULL,
        runtime_block_offset: 0,
        runtime_loaded: 0,
        unknown_1f: 0,
        runtime_cache_handle: u32::MAX,
    };
    let read = |e: tags::Error| invalid(format!("cluster {cluster}'s section: {e}"));
    let block = LoadedBlock::parse(&info, bytes).map_err(read)?;
    let s = tags::geometry::decode_section(block, &tags::structure::STRUCTURE_SECTION, None).map_err(read)?;
    if s.parts.is_empty() {
        return Ok(Vec::new());
    }
    let v = s.vertices(None).map_err(read)?;
    Ok(s.parts
        .iter()
        .map(|p| ReadPart {
            flags: p.flags,
            material: p.material,
            triangles: s
                .part_triangles(p)
                .iter()
                .map(|t| t.map(|i| v.positions[usize::from(i)]))
                .collect(),
        })
        .collect())
}

/// [`cluster_section`] on a wide level: the cluster's section of the
/// written `wgeo` tag `id`'s render block (`wgeo::decode_render`), as the
/// native world reads it.
fn wide_cluster_section(w: &Written, id: map::TagId, cluster: usize) -> Result<Vec<ReadPart>> {
    use level_geo::wgeo;
    let read = |e: String| invalid(format!("cluster {cluster}'s wide section: {e}"));
    let block = match w.set.tag(id).map(|t| &t.payload) {
        Some(map::build::TagPayload::Built(b)) => b,
        _ => return Err(invalid("the written wgeo tag has no payload")),
    };
    let root = wgeo::Root::decode(&block.bytes).map_err(|e| read(e.to_string()))?;
    let raw = block
        .fixups
        .iter()
        .find_map(|f| match &f.kind {
            FixupKind::Raw(RawRef::Local(r)) if f.offset as usize == wgeo::RAW[0].2 => Some(r.0),
            _ => None,
        })
        .ok_or_else(|| invalid("the written wgeo tag places no render block"))?;
    let bytes = &w
        .set
        .raw
        .get(raw)
        .ok_or_else(|| invalid(format!("raw block {raw} is not in the set")))?
        .bytes;
    let sections = wgeo::decode_render(bytes, &root.limits).map_err(|e| read(e.to_string()))?;
    let s = sections
        .get(cluster)
        .ok_or_else(|| invalid(format!("no written cluster {cluster}")))?;
    if s.parts.is_empty() {
        return Ok(Vec::new());
    }
    let v = s.vertices(None).map_err(|e| read(e.to_string()))?;
    Ok(s.parts
        .iter()
        .map(|p| ReadPart {
            flags: p.flags,
            material: p.material,
            triangles: s
                .part_triangles(p)
                .unwrap_or_default()
                .iter()
                .map(|t| t.map(|i| v.positions[i as usize]))
                .collect(),
        })
        .collect())
}

/// Every surface of `bsp` fanned into triangles from its ring's first vertex.
pub fn collision_triangles(bsp: &Bsp) -> Vec<Triangle> {
    let mut out = Vec::new();
    for s in 0..bsp.surfaces.len() {
        let ring: Vec<[f32; 3]> = bsp.surface_ring(s).into_iter().map(|v| bsp.vertices[v].point).collect();
        for k in 1..ring.len().saturating_sub(1) {
            out.push([ring[0], ring[k], ring[k + 1]]);
        }
    }
    out
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The distance from `p` to triangle `t` (the closest point by Voronoi
/// region, as in Ericson's *Real-Time Collision Detection*, 5.1.5).
pub fn point_triangle(p: [f32; 3], t: &Triangle) -> f32 {
    let [a, b, c] = *t;
    let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
    let at = |u: f32, v: f32| -> [f32; 3] { std::array::from_fn(|i| a[i] + u * ab[i] + v * ac[i]) };
    let dist = |q: [f32; 3]| dot(sub(p, q), sub(p, q)).sqrt();
    let (d1, d2) = (dot(ab, ap), dot(ac, ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return dist(a);
    }
    let bp = sub(p, b);
    let (d3, d4) = (dot(ab, bp), dot(ac, bp));
    if d3 >= 0.0 && d4 <= d3 {
        return dist(b);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return dist(at(d1 / (d1 - d3), 0.0));
    }
    let cp = sub(p, c);
    let (d5, d6) = (dot(ab, cp), dot(ac, cp));
    if d6 >= 0.0 && d5 <= d6 {
        return dist(c);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return dist(at(0.0, d2 / (d2 - d6)));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return dist(std::array::from_fn(|i| b[i] + w * (c[i] - b[i])));
    }
    let denom = 1.0 / (va + vb + vc);
    dist(at(vb * denom, vc * denom))
}

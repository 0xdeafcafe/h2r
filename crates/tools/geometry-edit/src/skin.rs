//! What a model section holds of its vertices' bones
//! (docs/tools/anim-edit/animation-documents.md, "The rig").
//!
//! A section's position stream names up to one, two, three or four bones a
//! vertex, or none and the whole section follows one bone. The bytes in it
//! are places in the section's node map, a list of the model's bones. An
//! edit of the weights is written over the old bytes while the stream has
//! the room and the map the bones ([`rewrite`]). Past that the section is
//! written again with a stream and a map that hold it ([`Reskin`]).

use std::collections::BTreeSet;

use mesh_edit::{Export, Skin, dirty};
use tags::geometry::{ResourceKind, VertexKind};
use tags::geometry_write::{ResourceData, SectionData};

use crate::grow::{templates, write_skin};
use crate::write::{SectionSource, Stream};

/// The node map in a model section's struct (`tags::model`).
const NODE_MAP: u16 = 0x64;
/// Most bones one section draws with: the game's shaders keep the bones in
/// the registers between the model's rows and the position's
/// (`scene_extract::layout::object_nodes::MAX_PALETTE`).
pub const MAX_BONES: usize = 40;
/// A part's centroid bones and weights, and its most bones a vertex.
pub(crate) const CENTROID_NODES: usize = 0x1c;
pub(crate) const CENTROID_WEIGHTS: usize = 0x20;
pub(crate) const PART_BONES: usize = 0xe;

/// A section's new stream and node map.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Reskin {
    pub kind: VertexKind,
    /// The bones the vertices name, as the model's.
    pub map: Vec<u8>,
    /// Every exported vertex's bones, as places in `map`.
    pub skins: Vec<Skin>,
    /// Where each place in the old map went.
    moved: Vec<u8>,
}

/// How many bones a vertex names; `None` for a stream that cannot be given
/// any.
fn slots(kind: VertexKind) -> Option<usize> {
    match kind {
        VertexKind::CompressedPosition => Some(0),
        VertexKind::OneNode => Some(1),
        VertexKind::TwoNodes => Some(2),
        VertexKind::ThreeNodes => Some(3),
        VertexKind::FourNodes => Some(4),
        _ => None,
    }
}

fn position(src: &SectionSource) -> Option<&Stream> {
    src.streams.iter().find(|s| s.kind.is_position())
}

/// A vertex's bones in its position row (the decoder's layout,
/// docs/formats/map/map-format.md, "Render-model geometry").
fn read_skin(kind: VertexKind, row: &[u8]) -> Option<Skin> {
    let (nodes, weights) = match kind {
        VertexKind::OneNode => return Some(Skin::rigid(row[6])),
        VertexKind::TwoNodes => (&row[8..10], &row[10..12]),
        VertexKind::ThreeNodes => (&row[6..9], &row[9..12]),
        VertexKind::FourNodes => (&row[8..12], &row[12..16]),
        _ => return None,
    };
    let shares: Vec<(u8, f32)> = nodes.iter().zip(weights).map(|(&n, &w)| (n, f32::from(w))).collect();
    Skin::of(&shares, shares.len())
}

/// Every exported vertex's bones. One the mesh has none for keeps the
/// stream's, and with none there either follows the section's own bone,
/// the first in its map.
fn skins(src: &SectionSource, stream: &Stream, e: &Export) -> Result<Vec<Skin>, String> {
    let rows = src
        .data
        .resource(ResourceKind::VertexBuffer, src.layout.vertex_buffers, stream.slot)
        .ok_or("a vertex stream lost its resource")?;
    let from = templates(e, src.vertex_count());
    let held = |i: usize| {
        let i = if i < src.vertex_count() { i } else { *from.get(&e.vert_ids.get(i)?.as_ref()?.0)? };
        read_skin(stream.kind, rows.get(i * stream.stride..(i + 1) * stream.stride)?)
    };
    Ok((0..e.positions.len())
        .map(|i| e.skins.get(i).copied().flatten().or_else(|| held(i)).unwrap_or(Skin::rigid(0)))
        .collect())
}

/// The new stream and map `e` needs, or `None` when the section's own hold
/// it. `held` is the section's map as read and `map` as the session has it,
/// never empty; the skins name places in `map`.
pub(crate) fn plan(src: &SectionSource, held: &[u8], map: &[u8], e: &Export) -> Result<Option<Reskin>, String> {
    let stream = position(src).ok_or("the section has no positions")?;
    let room = slots(stream.kind).ok_or("the section's positions are not packed as a skinned model's are")?;
    let skins = skins(src, stream, e)?;
    let most = skins.iter().map(|s| s.shares().count()).max().unwrap_or(1).max(1);
    let named = |node: u8| held.is_empty() || usize::from(node) < held.len();
    let same = match room {
        0 => skins.iter().all(|&s| s == Skin::rigid(0)),
        _ => most <= room && skins.iter().flat_map(Skin::shares).all(|(n, _)| named(n)),
    };
    if same {
        return Ok(None);
    }
    let mut used: BTreeSet<u8> = skins.iter().flat_map(Skin::shares).map(|(n, _)| n).collect();
    for part in parts(src) {
        used.extend(centroid(part).filter(|&n| usize::from(n) < map.len()));
    }
    if used.len() > MAX_BONES {
        return Err(format!(
            "its vertices follow {} bones, and the game draws a section with at most {MAX_BONES}",
            used.len()
        ));
    }
    let mut moved = vec![0; 256];
    let mut written = Vec::with_capacity(used.len());
    for n in used {
        moved[usize::from(n)] = written.len() as u8;
        written.push(*map.get(usize::from(n)).ok_or_else(|| format!("a vertex names bone {n} of {}", map.len()))?);
    }
    let kind = match most.max(room) {
        1 => VertexKind::OneNode,
        2 => VertexKind::TwoNodes,
        3 => VertexKind::ThreeNodes,
        _ => VertexKind::FourNodes,
    };
    let skins = skins
        .into_iter()
        .map(|s| Skin { nodes: std::array::from_fn(|k| if s.weights[k] > 0 { moved[usize::from(s.nodes[k])] } else { 0 }), ..s })
        .collect();
    Ok(Some(Reskin { kind, map: written, skins, moved }))
}

pub(crate) fn parts(src: &SectionSource) -> impl Iterator<Item = &[u8]> {
    let bytes = src.layout.parts.and_then(|field| src.data.resource(ResourceKind::Block, field, 0));
    bytes.unwrap_or(&[]).chunks_exact(usize::from(src.layout.part_stride).max(1))
}

/// The bones a part's centroid follows: the fourth's weight is what the
/// others leave.
fn centroid(part: &[u8]) -> impl Iterator<Item = u8> + '_ {
    let weight = |k: usize| {
        let at = CENTROID_WEIGHTS + 4 * k;
        part.get(at..at + 4).map_or(0.0, |b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let given = weight(0) + weight(1) + weight(2);
    (0..4)
        .filter(move |&k| if k < 3 { weight(k) > 0.0 } else { given > 0.0 && given < 0.999 })
        .filter_map(|k| part.get(CENTROID_NODES + k).copied())
}

impl Reskin {
    pub fn slots(&self) -> u8 {
        slots(self.kind).unwrap_or(0) as u8
    }

    pub fn stride(&self) -> usize {
        self.kind.expected_stride().map_or(0, usize::from)
    }

    /// Vertex `i`'s position row, from the old one.
    pub fn row(&self, old: &[u8], i: usize) -> Vec<u8> {
        let mut row = vec![0; self.stride()];
        row[..6].copy_from_slice(&old[..6]);
        write_skin(self.kind, &mut row, self.skins[i]);
        row
    }

    /// A part's bones follow the map.
    pub fn part(&self, part: &mut [u8]) {
        part[PART_BONES] = self.slots();
        for n in &mut part[CENTROID_NODES..CENTROID_WEIGHTS] {
            *n = self.moved[usize::from(*n)];
        }
    }

    /// The stream's descriptor and the node map in the section's data.
    pub fn declare(&self, src: &SectionSource, data: &mut SectionData) -> Result<(), String> {
        let stream = position(src).ok_or("the section has no positions")?;
        let code = match self.kind {
            VertexKind::OneNode => 0x04,
            VertexKind::TwoNodes => 0x06,
            VertexKind::ThreeNodes => 0x08,
            _ => 0x0a,
        };
        let at = usize::from(stream.slot) * usize::from(src.layout.descriptor_stride);
        let descriptor = data
            .resource_mut(ResourceKind::Block, src.layout.vertex_buffers, 0)
            .and_then(|b| b.get_mut(at..at + 2))
            .ok_or("the section's streams are not described")?;
        descriptor.copy_from_slice(&[code, self.stride() as u8]);
        if let Some(map) = data.resource_mut(ResourceKind::Block, NODE_MAP, 0) {
            map.clone_from(&self.map);
            return Ok(());
        }
        // A section on one bone has no map: a new resource, after the other
        // lists and before the vertices.
        let list = |r: &ResourceData| r.kind == ResourceKind::Block;
        let mut resources = data.resources.clone();
        resources.retain(|r| !(list(r) && r.field == NODE_MAP));
        let at = resources.iter().rposition(list).map_or(0, |i| i + 1);
        resources.insert(
            at,
            ResourceData {
                kind: ResourceKind::Block,
                unknown_1: 2,
                field: NODE_MAP,
                secondary: 1,
                declared_size: self.map.len() as u32,
                bytes: Some(self.map.clone()),
            },
        );
        *data = SectionData::new(data.section.clone(), resources);
        Ok(())
    }

    /// The section's record: what class its vertices are and how many
    /// bones they name (the converter writes the same,
    /// `h1_assets::models::mode`).
    pub fn record(&self, rec: &mut [u8]) {
        let class: u16 = if self.slots() == 1 { 2 } else { 3 };
        let weighted = class.to_le_bytes();
        if rec[0x18..0x1a] != weighted {
            // Triangles that cast a shadow whole on one bone: not counted.
            rec[0x16..0x18].fill(0);
        }
        rec[0..2].copy_from_slice(&weighted);
        rec[0x18..0x1a].copy_from_slice(&weighted);
        rec[0x14..0x16].fill(self.slots());
        rec[0x24..0x26].fill(self.map.len() as u8);
        rec[0x2c..0x2e].copy_from_slice(&(-1i16).to_le_bytes());
    }
}

/// The edited weights over their old bytes, after [`plan`] found room.
pub(crate) fn rewrite(src: &SectionSource, data: &mut SectionData, e: &Export) -> Result<(), String> {
    let Some(stream) = position(src).filter(|s| slots(s.kind).is_some_and(|n| n > 0)) else {
        return Ok(());
    };
    let rows = data
        .resource_mut(ResourceKind::VertexBuffer, src.layout.vertex_buffers, stream.slot)
        .ok_or("a vertex stream lost its resource")?;
    for ((row, corner), skin) in rows.chunks_exact_mut(stream.stride).zip(&e.corners).zip(&e.skins) {
        if let Some(skin) = skin.filter(|_| corner.dirty & dirty::SKIN != 0) {
            write_skin(stream.kind, row, skin);
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "skin_tests.rs"]
mod tests;

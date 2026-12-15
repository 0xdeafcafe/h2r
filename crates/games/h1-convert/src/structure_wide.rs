//! The wide render path (docs/engine/wide-geometry.md, "The neutral
//! entry"; docs/games/h1/multiplayer/multiplayer.md, "The converted
//! structure BSP"): a cluster whose triangles need more than one section's
//! `u16` indices is one run with `u32` indices, drawn from the level's
//! `wgeo` render block. The `sbsp` keeps each cluster's part table, as a
//! wide twin's does: every part with its material, kind, sphere and box,
//! its index and subpart ranges zero, and the visibility code over the
//! parts' boxes; no subparts, indices or vertices.
//!
//! The path is the level's, not a cluster's: when one cluster is past the
//! caps, every cluster goes wide ([`Packing::Wide`]), so the `wgeo` render
//! block holds a section per cluster as the store's part-count check
//! (`level_geo::store::check_guest_parts`) wants.

use level_geo::render::{WidePart, WideStream, WideSubpart};
use level_geo::store::GUEST_PARTS;
use level_geo::{GeoLimits, WideSection};
use tags::geometry::VertexKind;

use super::{
    Mesh, PART, PART_FLAGS, PART_KIND, PART_KIND_DECAL, Part, SECTION_MAX, STREAMS, Section, Vertex, bounds, dot, f32s,
    put16, sub, visibility_boxes,
};
use crate::{Error, Result};

/// A cluster's geometry in one run with `u32` indices.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WideRun {
    /// The lightmap page, as [`Section::page`].
    pub page: Option<u16>,
    pub vertices: Vec<Vertex>,
    /// Triangle-list indices.
    pub indices: Vec<u32>,
    /// Parts, tiling `indices` in order.
    pub parts: Vec<WidePartRun>,
}

/// One drawn run of a [`WideRun`]'s indices with one material.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WidePartRun {
    pub material: u16,
    pub first: u32,
    pub count: u32,
}

/// How a structure's render geometry is laid out, and why.
#[derive(Debug, Clone, PartialEq)]
pub enum Packing {
    /// One retail section per cluster: every cluster fits `u16` indices.
    Retail(Vec<Section>),
    /// One wide run per cluster, in the `wgeo` render block; `why` names
    /// the first cluster past a cap and what it holds.
    Wide { runs: Vec<WideRun>, why: String },
}

impl WideRun {
    /// `[x min, x max, y min, y max, z min, z max]` of the vertices; zero
    /// when there are none.
    pub fn bounds(&self) -> [f32; 6] {
        bounds(self.vertices.iter().map(|v| v.position))
    }

    /// A part's sphere and box, as [`super::part_sphere`] makes them.
    pub fn part_sphere(&self, p: &WidePartRun) -> ([f32; 3], f32, [f32; 6]) {
        let first = p.first as usize;
        let end = first.saturating_add(p.count as usize).min(self.indices.len());
        let points = || {
            self.indices[first.min(end)..end]
                .iter()
                .filter_map(|&i| self.vertices.get(i as usize).map(|v| v.position))
        };
        let b = bounds(points());
        let centre = [(b[0] + b[1]) / 2.0, (b[2] + b[3]) / 2.0, (b[4] + b[5]) / 2.0];
        let radius = points().map(|q| dot(sub(q, centre), sub(q, centre)).sqrt()).fold(0.001f32, f32::max);
        (centre, radius, b)
    }

    /// The guest's stand-in for the cluster's section: its page and part
    /// table, every range zero, no vertices or indices.
    pub fn part_table(&self) -> Section {
        Section {
            page: self.page,
            vertices: Vec::new(),
            indices: Vec::new(),
            parts: self.parts.iter().map(|p| Part { material: p.material, first: 0, count: 0 }).collect(),
        }
    }

    /// The `0x48`-byte part element of part `i` with kind `kind`: its index
    /// ranges zero and `subparts` its subpart count (+c), 0 in the `sbsp`
    /// (as a wide twin's: no subpart block there), 1 in the wide section's
    /// raw element.
    fn element(&self, i: usize, kind: u16, subparts: u16) -> [u8; PART] {
        let p = &self.parts[i];
        let mut e = [0u8; PART];
        put16(&mut e, 0, kind);
        put16(&mut e, 2, PART_FLAGS);
        put16(&mut e, 4, p.material);
        put16(&mut e, 0xc, subparts);
        let (centre, radius, b) = self.part_sphere(p);
        e[0x10..0x1c].copy_from_slice(&f32s(centre));
        e[0x2c..0x30].copy_from_slice(&radius.to_le_bytes());
        e[0x30..0x48].copy_from_slice(&f32s(b));
        e
    }

    /// The cluster's raw block in the `sbsp`: the part table (ranges zero)
    /// and the visibility code and table over the parts' boxes, as
    /// [`super::raw_block`] frames its resources.
    pub fn part_table_block(&self, kind: impl Fn(u16) -> u16) -> (Vec<u8>, Vec<[u8; 16]>) {
        let parts: Vec<u8> = (0..self.parts.len()).flat_map(|i| self.element(i, kind(self.parts[i].material), 0)).collect();
        let boxes: Vec<[f32; 6]> = self.parts.iter().map(|p| self.part_sphere(p).2).collect();
        let (visibility, reorder) = visibility_boxes(&boxes);
        super::encode_block(&[(0, 0x00, PART as u16, parts), (1, 0x28, 0xffff, visibility), (0, 0x30, 2, reorder)])
    }

    /// The run as a `wgeo` render section: the five streams a converted
    /// section has ([`STREAMS`]), `u32` indices, a part and a subpart per
    /// run, each part's element as [`Self::part_table_block`] writes it,
    /// and the opaque-vertex count as `Structure::write` counts it.
    pub fn to_wide(&self, kind: impl Fn(u16) -> u16) -> WideSection {
        let v = &self.vertices;
        let data: [Vec<u8>; 5] = [
            f32s(v.iter().flat_map(|v| v.position)),
            f32s(v.iter().flat_map(|v| v.texcoord)),
            v.iter().flat_map(|v| v.frame).flat_map(u32::to_le_bytes).collect(),
            v.iter()
                .flat_map(|v| v.lightmap)
                .flat_map(|c| ((c.clamp(0.0, 1.0) * 32767.0).round() as i16).to_le_bytes())
                .collect(),
            v.iter().flat_map(|v| v.incident.to_le_bytes()).collect(),
        ];
        let streams = STREAMS
            .iter()
            .zip(data)
            .enumerate()
            .map(|(slot, (&(type_id, stride), data))| WideStream {
                slot,
                kind: VertexKind::from_type(type_id),
                type_id,
                stride,
                data,
            })
            .collect();
        let kinds: Vec<u16> = self.parts.iter().map(|p| kind(p.material)).collect();
        let parts = self
            .parts
            .iter()
            .enumerate()
            .map(|(i, p)| WidePart {
                kind: kinds[i],
                flags: PART_FLAGS,
                material: p.material,
                first_index: p.first,
                index_count: p.count,
                first_subpart: i as u32,
                subpart_count: 1,
                raw: self.element(i, kinds[i], 1).to_vec(),
            })
            .collect();
        let subparts = self
            .parts
            .iter()
            .enumerate()
            .map(|(i, p)| WideSubpart { first_index: p.first, index_count: p.count, unknown_4: 0xffff, part: i as u32 })
            .collect();
        let opaque = |k: &u16| [PART_KIND, PART_KIND_DECAL].contains(k);
        let opaque_vertices = if kinds.iter().all(opaque) {
            v.len() as u32
        } else {
            let mut seen: Vec<u32> = self
                .parts
                .iter()
                .zip(&kinds)
                .filter(|(_, k)| opaque(*k))
                .flat_map(|(p, _)| {
                    let end = (p.first as usize).saturating_add(p.count as usize).min(self.indices.len());
                    self.indices[(p.first as usize).min(end)..end].iter().copied()
                })
                .collect();
            seen.sort_unstable();
            seen.dedup();
            seen.len() as u32
        };
        WideSection {
            vertex_count: v.len() as u32,
            streams,
            indices: self.indices.clone(),
            parts,
            subparts,
            opaque_vertices,
        }
    }
}

/// [`super::pack_order`] with no section limit: the meshes `order` names
/// in one run (page order, unlit last), a part per run of one material.
/// `None` when they span more than one lightmap page, which no section
/// holds.
pub fn pack_run(meshes: &[Mesh], material: &[u16], mut order: Vec<usize>) -> Option<WideRun> {
    order.sort_by_key(|&i| meshes[i].page.map_or(u32::MAX, u32::from));
    let mut run = WideRun::default();
    for (n, &i) in order.iter().enumerate() {
        let (m, mat) = (&meshes[i], material[i]);
        if n == 0 {
            run.page = m.page;
        } else if run.page != m.page && !m.triangles.is_empty() {
            return None;
        }
        let base = run.vertices.len() as u32;
        run.vertices.extend_from_slice(&m.vertices);
        for t in &m.triangles {
            let first = run.indices.len() as u32;
            if run.parts.last().is_none_or(|p| p.material != mat || p.first + p.count != first) {
                run.parts.push(WidePartRun { material: mat, first, count: 0 });
            }
            run.indices.extend(t.iter().map(|&k| base + k));
            run.parts.last_mut().expect("pushed").count += 3;
        }
    }
    Some(run)
}

/// The meshes of each of `clusters` clusters packed: one retail section
/// each when every cluster fits one ([`crate::clusters::pack_clusters`]),
/// else one wide run each ([`Packing::Wide`], module docs), naming the
/// first cluster past a cap. Refused by name: a cluster whose meshes span
/// two lightmap pages, or a wide cluster with more parts than a guest
/// layer item names ([`GUEST_PARTS`]).
pub fn pack(meshes: &[Mesh], material: &[u16], clusters: usize) -> Result<Packing> {
    let mine = |c: usize| (0..meshes.len()).filter(|&i| usize::from(meshes[i].cluster) == c).collect::<Vec<_>>();
    let mut why = None;
    for c in 0..clusters {
        let sections = super::pack_order(meshes, material, mine(c));
        if sections.len() > 1 {
            // A cluster split by its pages, not by a cap, is refused as
            // the retail packing refuses it.
            let Some(run) = pack_run(meshes, material, mine(c)) else {
                return crate::clusters::pack_clusters(meshes, material, clusters).map(Packing::Retail);
            };
            why = Some(format!(
                "cluster {c} holds {} vertices and {} indices, past one section's {SECTION_MAX} (u16)",
                run.vertices.len(),
                run.indices.len()
            ));
            break;
        }
    }
    let Some(why) = why else {
        return crate::clusters::pack_clusters(meshes, material, clusters).map(Packing::Retail);
    };
    let mut runs = Vec::with_capacity(clusters);
    for c in 0..clusters {
        let run = pack_run(meshes, material, mine(c)).ok_or(Error::Invalid("a cluster's meshes span two lightmap pages"))?;
        if run.parts.len() > GUEST_PARTS {
            return Err(Error::TooBig { what: "parts in a wide cluster", value: run.parts.len() as u32, max: GUEST_PARTS as u32 });
        }
        runs.push(run);
    }
    Ok(Packing::Wide { runs, why })
}

/// The line a converter's notes carry for a structure's render path:
/// `wide` is the runs and why ([`pack`]'s [`Packing::Wide`]), `None` on the
/// retail path. On the wide path the `sbsp` has no leaf triangles (each
/// names a `u16` triangle of its cluster's `sbsp` section, which holds
/// none), so object lighting finds no triangle under an object; the note
/// says so.
pub fn note(wide: Option<&(Vec<WideRun>, String)>) -> String {
    match wide {
        None => "render: retail sections in the sbsp (every cluster fits one section's u16 indices)".to_owned(),
        Some((_, why)) => format!(
            "render: wide sections in a wgeo render block, the sbsp keeping each cluster's part table ({why}); \
             no leaf triangles, so object lighting finds no triangle under an object"
        ),
    }
}

/// Each cluster's bounds: its run's on the wide path (`runs`), else its
/// section's.
pub fn cluster_bounds(sections: &[Section], runs: Option<&[WideRun]>) -> Vec<[f32; 6]> {
    match runs {
        Some(runs) => runs.iter().map(WideRun::bounds).collect(),
        None => sections.iter().map(Section::bounds).collect(),
    }
}

/// The `wgeo` tag of the structure in scenario slot `slot` whose `sbsp`
/// is `sbsp`: its clusters `sections` on the wide render path
/// (`Structure::write_wide`; none on the retail one) and its collision BSP
/// `collision` when it is past a `u16` field (none: render only), written
/// through the neutral entry (`level_geo::entry`, the collision by
/// `sim_collision_bridge::wide_twin::Writer`) under [`limits`] widened to
/// hold the BSP, and added at the `sbsp`'s path: no field names a `wgeo`
/// tag, so a build from the store reaches it as the BSP's companion
/// (`tags::repo::companion`). Returns the tag and, with a collision, the
/// MOPP the `sbsp` carries. Refused by name: an `sbsp` with no name, or
/// the entry's refusal.
pub fn write_wgeo(
    set: &mut map::build::TagSet,
    sbsp: map::TagId,
    slot: u32,
    sections: Vec<WideSection>,
    collision: Option<level_geo::wide_bsp::WideBsp>,
) -> std::result::Result<(map::TagId, Option<Vec<u8>>), String> {
    let bsps: Vec<_> = collision.into_iter().collect();
    let limits = level_geo::entry::covering(limits(&sections), &[], &bsps);
    let collision = (!bsps.is_empty()).then(|| level_geo::entry::LevelCollision {
        bsps,
        placements: Vec::new(),
        path_refs: None,
        lit: None,
    });
    let writer = sim_collision_bridge::wide_twin::Writer;
    let writer = collision.as_ref().map(|_| &writer as &dyn level_geo::entry::CollisionWriter);
    let level = level_geo::entry::Level { limits, slot, sections, collision };
    let wgeo = level_geo::entry::write(&level, writer).map_err(|e| format!("the wgeo tag: {e}"))?;
    let mopp = wgeo.collision.as_ref().map(|c| c.mopp.clone());
    let path = set
        .slots
        .get(sbsp.index())
        .and_then(|s| s.name.clone())
        .ok_or("the wgeo tag: the sbsp has no name to share")?;
    set.add_group(map::FourCC(level_geo::wgeo::GROUP), None, None);
    let id = wgeo.add_to(set, &path).map_err(|e| format!("the wgeo tag: {e}"))?;
    Ok((id, mopp))
}

/// The limits a wide structure's `wgeo` tag records: retail's, with a
/// guest layer item's parts a section ([`GUEST_PARTS`], as the twin's),
/// widened to hold `sections` (`level_geo::entry::covering`).
pub fn limits(sections: &[WideSection]) -> GeoLimits {
    let base = GeoLimits { section_parts: GUEST_PARTS as u32, ..GeoLimits::RETAIL };
    level_geo::entry::covering(base, sections, &[])
}

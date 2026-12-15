//! Link source lightmaps to the geometry of one campaign zone before
//! emitting its structure, shader references and water pack.

mod layout;
pub use layout::Packing;

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek};

use content_hash::Hasher;
use h3_map::resource::MapSet;
use level_packs::lightmap_bundle::{self as lm, Basis, Bundle, Owner, StreamData};

use crate::shader::{Chart, chart_key};
use crate::structure::zone::{Geometry, Member};
use crate::structure::{Converted, Source};
use crate::{Result, invalid};

/// Decode each member by its scenario BSP reference (the lighting rows
/// can be in another order). The active zone occupies BSP 0 in the output.
pub fn convert<R: Read + Seek>(
    set: &mut MapSet<R>,
    zone: &mut Geometry,
    stem: &str,
    prefix: &str,
) -> Result<Bundle> {
    convert_zone(set, zone, stem, prefix, None, 0)
}

/// Link a campaign insertion whose source start determines the live sun.
/// The output holds one sky sun. Keep per-BSP baked lighting and report
/// any other sun selections that cannot be represented by the shared sky.
pub fn convert_for_start<R: Read + Seek>(
    set: &mut MapSet<R>,
    zone: &mut Geometry,
    stem: &str,
    prefix: &str,
    start_bsp: usize,
) -> Result<Bundle> {
    convert_zone(set, zone, stem, prefix, Some(start_bsp), 0)
}

impl Packing {
    /// Link one collision slot with the render table order for its zone.
    /// The source member selecting the sun is independent of that order.
    pub fn convert<R: Read + Seek>(
        &self,
        set: &mut MapSet<R>,
        slot: &mut crate::structure::zone::ActiveSlot,
        stem: &str,
        prefix: &str,
        start_bsp: usize,
    ) -> Result<Bundle> {
        let front = self.first(slot.zone).unwrap_or(0);
        convert_zone(
            set,
            &mut slot.geometry,
            stem,
            prefix,
            Some(start_bsp),
            front,
        )
    }
}

fn convert_zone<R: Read + Seek>(
    set: &mut MapSet<R>,
    zone: &mut Geometry,
    stem: &str,
    prefix: &str,
    start_bsp: Option<usize>,
    front: usize,
) -> Result<Bundle> {
    let members = zone.members.as_slice();
    let bundles = members
        .iter()
        .map(|m| super::convert(set, m.source.bsp_index, stem).map(|lighting| lighting.bundle));
    let result = merge(
        &mut zone.structure,
        members,
        bundles,
        prefix,
        start_bsp,
        front,
    )?;
    move_materials(zone, front);
    Ok(result)
}

// Only draw parts index this table. Keep the source order of clusters,
// placements, collision materials, chart pages and all scenario owners.
fn move_materials(zone: &mut Geometry, front: usize) {
    if front == 0 {
        return;
    }
    let s = &mut zone.structure;
    let n = zone.members[front].materials.start;
    let tail = s.materials.len() - n;
    s.materials.rotate_left(n);
    let sections = s.sections.iter_mut().chain(s.overflow.iter_mut().map(|(_, section)| section));
    for part in sections.flat_map(|section| &mut section.parts) {
        // Composition checks the member-local references and 16-bit limit.
        let i = part.material as usize;
        part.material = if i < n { i + tail } else { i - n } as u16;
    }
    for (i, member) in zone.members.iter_mut().enumerate() {
        let span = &mut member.materials;
        *span = if i < front {
            span.start + tail..span.end + tail
        } else {
            span.start - n..span.end - n
        };
    }
}

/// Page indices, stream indices and stream texel addresses are three
/// separate spaces. A stream can end anywhere in an atlas row.
#[derive(Clone, Copy, Default)]
struct Base {
    pages: u32,
    streams: u32,
    texels: u32,
}

fn link(member: &Member, bundle: &mut Bundle, base: Base, hash: &mut Hasher) -> Result<Base> {
    let m = &mut bundle.manifest;
    if usize::from(m.bsp) != member.source.bsp_index
        || m.structure_checksum != member.checksum
        || m.basis != Basis::Halo3
        || !m.is_import()
        || m.scale != 1
        || !m.suns.is_empty()
        || !bundle.pages.is_empty()
        || !m.packed.is_empty()
        || m.transfer.is_some()
    {
        return Err(invalid(format!(
            "expected source lightmap for zone BSP {}",
            member.source.bsp_index
        )));
    }
    let mut end = base;
    hash.update(&m.bsp.to_le_bytes());
    hash.update(&m.state_hash.0);
    for probe in &mut m.reflection_probes {
        if probe.cluster as usize >= member.clusters.len() {
            return Err(invalid(format!("reflection probe names absent cluster {}", probe.cluster)));
        }
        probe.cluster += member.clusters.start as u32;
    }
    for (i, page) in bundle.sh_pages.iter_mut().enumerate() {
        if page.index as usize != i || end.pages > i16::MAX as u32 {
            return Err(invalid(format!(
                "zone BSP {} lighting page {} at {i}",
                m.bsp, page.index
            )));
        }
        hash.update(&page.width.to_le_bytes());
        hash.update(&page.height.to_le_bytes());
        page.index = end.pages;
        end.pages += 1;
    }
    for (i, stream) in bundle.streams.iter_mut().enumerate() {
        let StreamData::Halo3(level) = &stream.data else {
            return Err(invalid("zone lighting stream basis mismatch"));
        };
        let len = level.sh[0].len();
        if stream.index as usize != i || len == 0 || level.sh.iter().any(|l| l.len() != len) {
            return Err(invalid(format!("zone BSP {} invalid stream {i}", m.bsp)));
        }
        let n = u32::try_from(len).map_err(|_| invalid("zone lighting stream too long"))?;
        hash.update(&n.to_le_bytes());
        end.texels = end
            .texels
            .checked_add(n)
            .filter(|&n| lm::atlas_texel(n - 1)[1] <= lm::ATLAS_UNIT as u32)
            .ok_or_else(|| invalid("zone lighting stream atlas exceeds section UV range"))?;
        stream.index = end.streams;
        end.streams += 1;
    }
    let mut next = base.streams;
    let mut previous = None;
    for c in &mut m.charts {
        let owners = match c.owner {
            Owner::Cluster => &member.clusters,
            Owner::Instance => &member.placements,
        };
        if c.index as usize >= owners.len() {
            return Err(invalid(format!(
                "zone BSP {} chart {c:?} outside owner span",
                m.bsp
            )));
        }
        c.index += owners.start as u32;
        match (c.page, c.stream) {
            (Some(p), None) if (p as usize) < bundle.sh_pages.len() => {
                c.page = Some(base.pages + p)
            }
            (None, Some(k))
                if c.owner == Owner::Instance
                    && next < end.streams
                    && k == next - base.streams
                    && previous.is_none_or(|i| i < c.index) =>
            {
                c.stream = Some(next);
                previous = Some(c.index);
                next += 1;
            }
            _ => return Err(invalid(format!("zone BSP {} invalid chart {c:?}", m.bsp))),
        }
        hash.update(&[u8::from(c.owner == Owner::Instance)]);
        for v in [
            c.index,
            c.page.unwrap_or(u32::MAX),
            c.stream.unwrap_or(u32::MAX),
        ] {
            hash.update(&v.to_le_bytes());
        }
    }
    if next != end.streams {
        return Err(invalid(format!(
            "zone BSP {} has unbound lighting streams",
            m.bsp
        )));
    }
    for v in [end.pages, end.streams, end.texels] {
        hash.update(&v.to_le_bytes());
    }
    Ok(end)
}

fn merge(
    s: &mut Converted,
    members: &[Member],
    mut sources: impl Iterator<Item = Result<Bundle>>,
    prefix: &str,
    start_bsp: Option<usize>,
    front: usize,
) -> Result<Bundle> {
    let Some(first) = members.first() else {
        return Err(invalid("empty zone lighting member list"));
    };
    let start = start_bsp
        .map(|bsp| {
            members
                .iter()
                .position(|m| m.source.bsp_index == bsp)
                .ok_or_else(|| invalid(format!("zone lighting start BSP {bsp} is inactive")))
        })
        .transpose()?;
    let mut rows = BTreeSet::new();
    if members
        .windows(2)
        .any(|p| p[0].source.bsp_index >= p[1].source.bsp_index)
        || members.iter().any(|m| {
            m.source.lighting != first.source.lighting || !rows.insert(m.source.lightmap_row)
        })
        || s.sections.len() != s.source_clusters
    {
        return Err(invalid("inconsistent zone lighting members"));
    }
    let mut ends = [0; 3];
    for member in members {
        for (end, span) in
            ends.iter_mut()
                .zip([&member.clusters, &member.placements, &member.materials])
        {
            if span.start != *end || span.end < span.start {
                return Err(invalid("inconsistent zone lighting owner spans"));
            }
            *end = span.end;
        }
    }
    if ends != [s.source_clusters, s.placements.len(), s.materials.len()] {
        return Err(invalid("incomplete zone lighting owner spans"));
    }

    // Decode one member at a time. Keep the hash and append order identical
    // to the original two-member layout, including empty page/stream spans.
    let mut hash = Hasher::default();
    hash.update(b"halo3-zone-lighting-v1");
    let checksum = if front == 0 {
        s.checksum
    } else {
        if s.pathfinding
            .as_ref()
            .is_some_and(|pf| pf.checksum != s.checksum)
        {
            return Err(invalid("zone packing navigation checksum mismatch"));
        }
        // A lighting-only refresh must never bind a packed atlas to a
        // structure that still has the original vertex addresses.
        let mut layout = Hasher::default();
        layout.update(b"h3-convert/zone-render-order/1");
        layout.update(&s.checksum.to_le_bytes());
        layout.update(&(front as u32).to_le_bytes());
        u32::from_le_bytes(layout.finish().0[..4].try_into().unwrap())
    };
    hash.update(&checksum.to_le_bytes());
    let mut spans = Vec::with_capacity(members.len());
    let mut suns = Vec::with_capacity(members.len());
    let mut base = Base::default();
    let mut merged: Option<Bundle> = None;
    for member in members {
        let mut bundle = sources
            .next()
            .ok_or_else(|| invalid("missing zone lightmap"))??;
        let end = link(member, &mut bundle, base, &mut hash)?;
        spans.push((member, base, end));
        suns.push(bundle.manifest.sky_sun);
        base = end;
        if let Some(out) = &mut merged {
            let (l, r) = (&out.manifest, &bundle.manifest);
            if l.map != r.map
                || l.map_checksum != r.map_checksum
                || l.exposure != r.exposure
                || l.exposure_weights != r.exposure_weights
            {
                return Err(invalid("zone lightmaps disagree on scenario or exposure"));
            }
            out.sh_pages.append(&mut bundle.sh_pages);
            out.streams.append(&mut bundle.streams);
            out.manifest.charts.append(&mut bundle.manifest.charts);
            out.manifest.reflection_probes.append(&mut bundle.manifest.reflection_probes);
        } else {
            merged = Some(bundle);
        }
    }
    if sources.next().is_some() {
        return Err(invalid("extra zone lightmap"));
    }
    let mut merged = merged.ok_or_else(|| invalid("missing zone lightmaps"))?;
    let m = &mut merged.manifest;
    let mut sun_losses = Vec::new();
    if suns.iter().any(|sun| *sun != m.sky_sun) {
        let start = start.ok_or_else(|| invalid("zone lightmaps disagree on sky sun"))?;
        // An unlit starting interior must not inherit the sun of a cinematic
        // or a later section. Keep its explicit absence as well.
        m.sky_sun = suns[start];
        let owner = members[start].source.bsp_index;
        hash.update(b"player-bsp-sun");
        hash.update(&(owner as u32).to_le_bytes());
        for (member, sun) in members.iter().zip(suns) {
            if sun != m.sky_sun {
                sun_losses.push(format!(
                    "BSP {} sky sun {:?} replaced by start BSP {owner} sky sun {:?}",
                    member.source.bsp_index,
                    sun.map(|x| x.sky),
                    m.sky_sun.map(|x| x.sky)
                ));
            }
        }
    }
    if front != 0 {
        let &(_, begin, _) = spans
            .get(front)
            .ok_or_else(|| invalid("zone packing member"))?;
        merged.streams.rotate_left(begin.streams as usize);
        for (i, stream) in merged.streams.iter_mut().enumerate() {
            stream.index = i as u32;
        }
        for chart in &mut m.charts {
            if let Some(index) = &mut chart.stream {
                *index = if *index < begin.streams {
                    *index + (base.streams - begin.streams)
                } else {
                    *index - begin.streams
                };
            }
        }
        // Keep owner spans in source order for the cluster lookup. Rotate
        // only the texel addresses, including empty spans on either side.
        for (i, (_, start, end)) in spans.iter_mut().enumerate() {
            if i < front {
                start.texels += base.texels - begin.texels;
                end.texels += base.texels - begin.texels;
            } else {
                start.texels -= begin.texels;
                end.texels -= begin.texels;
            }
        }
    }
    m.structure_checksum = checksum;
    m.bsp = 0;
    m.state_hash = hash.finish();

    // Stage every edit before changing the composed structure. A bad
    // reference must leave its member-local chart addresses intact.
    let mut charts = BTreeMap::new();
    for c in &m.charts {
        if charts
            .insert((c.owner == Owner::Instance, c.index as usize), c.page)
            .is_some()
        {
            return Err(invalid(format!("duplicate zone lighting chart {c:?}")));
        }
    }
    let by_cluster = |cluster: usize| {
        // The ordered spans cover every original cluster exactly once.
        // Empty members have no cluster owner and are skipped.
        let i = spans.partition_point(|(member, _, _)| member.clusters.end <= cluster);
        spans
            .get(i)
            .copied()
            .ok_or_else(|| invalid(format!("zone lighting cluster {cluster} out of bounds")))
    };
    let page = |p: u32, start: Base, stop: Base| {
        if p < stop.pages - start.pages {
            Ok(start.pages + p)
        } else {
            Err(invalid(format!(
                "zone lighting page {p} outside source bundle"
            )))
        }
    };
    let mut slots = Vec::new();
    for &(member, start, stop) in &spans {
        for i in member.materials.clone() {
            let mat = &s.materials[i];
            if let Chart::Page(p) = mat.chart {
                if mat.key != chart_key(prefix, &mat.path, mat.chart) {
                    return Err(invalid(format!(
                        "zone material {i} key disagrees with its chart"
                    )));
                }
                let chart = Chart::Page(page(p, start, stop)?);
                slots.push((i, chart, chart_key(prefix, &mat.path, chart)));
            }
        }
    }
    let mut textures = Vec::new();
    for piece in &s.pieces {
        let (member, start, stop) = by_cluster(piece.cluster as usize)?;
        let owner = match piece.source {
            Source::Cluster(i) if member.clusters.contains(&i) => (false, i),
            Source::Instance(i) if member.placements.contains(&i) => (true, i),
            _ => return Err(invalid("zone lighting piece belongs to another BSP")),
        };
        let p = piece
            .lightmap_texture
            .map(|v| page(v as u32, start, stop))
            .transpose()?;
        if p != charts.get(&owner).copied().flatten() {
            return Err(invalid(format!(
                "zone lighting chart disagrees with {:?}",
                piece.source
            )));
        }
        textures.push(p.map(|v| v as i16));
    }
    let mut water = Vec::new();
    for w in &s.water {
        let (_, start, stop) = by_cluster(w.surface.cluster as usize)?;
        water.push(match w.surface.page {
            -1 => -1,
            p => page(p as u32, start, stop)? as i32,
        });
    }
    let mut edits = Vec::new();
    // Every section, a cluster's overflow included ([`Converted::all_sections`]).
    for (i, (cluster, section)) in s.all_sections().enumerate() {
        let (member, start, stop) = by_cluster(cluster)?;
        let mut seen = vec![false; section.vertices.len()];
        for part in &section.parts {
            let slot = part.material as usize;
            if !member.materials.contains(&slot) {
                return Err(invalid(format!(
                    "zone section {i} material {slot} belongs to another BSP"
                )));
            }
            if s.materials[slot].chart != Chart::Vertex {
                continue;
            }
            let first = part.first as usize;
            let indices = section
                .indices
                .get(first..first + part.count as usize)
                .ok_or_else(|| invalid("invalid zone lighting part range"))?;
            for &index in indices {
                let j = index as usize;
                let used = seen
                    .get_mut(j)
                    .ok_or_else(|| invalid("invalid zone lighting vertex"))?;
                if std::mem::replace(used, true) {
                    continue;
                }
                let uv = section.vertices[j].lightmap;
                let [x, y] = lm::atlas_texel_of(uv);
                if x >= lm::STREAM_ATLAS_WIDTH || y > lm::ATLAS_UNIT as u32 {
                    return Err(invalid("invalid zone lighting atlas coordinates"));
                }
                let t = y * lm::STREAM_ATLAS_WIDTH + x;
                if t >= stop.texels - start.texels || uv != lm::atlas_coordinates(t) {
                    return Err(invalid(format!(
                        "zone section {i} vertex {j} outside its lighting atlas"
                    )));
                }
                if start.texels != 0 {
                    edits.push((i, j, lm::atlas_coordinates(start.texels + t)));
                }
            }
        }
    }
    if front != 0 {
        s.checksum = checksum;
        if let Some(pf) = &mut s.pathfinding {
            pf.checksum = checksum;
        }
    }
    for reason in sun_losses {
        *s.left_out.entry(reason).or_default() += 1;
    }
    for (i, chart, key) in slots {
        s.materials[i].chart = chart;
        s.materials[i].key = key;
    }
    for (piece, p) in s.pieces.iter_mut().zip(textures) {
        piece.lightmap_texture = p;
    }
    for (w, p) in s.water.iter_mut().zip(water) {
        w.surface.page = p;
    }
    for (i, j, uv) in edits {
        let section = s
            .section_mut(i)
            .ok_or_else(|| invalid(format!("zone section {i} is gone")))?;
        section.vertices[j].lightmap = uv;
    }
    Ok(merged)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::structure::Piece;
    use crate::tests::{above_origin, invented, iso_path};
    use content_hash::Sha256;
    use h3_map::{TagId, campaign};
    use lm::{Manifest, ShLevel, ShPage, Stream};

    const PREFIX: &str = "halo3\\";

    fn merge_pair(zone: &mut Geometry, sources: [Bundle; 2], prefix: &str) -> Result<Bundle> {
        merge(
            &mut zone.structure,
            zone.members.as_slice(),
            sources.into_iter().map(Ok),
            prefix,
            None,
            0,
        )
    }

    fn fixture() -> (Geometry, [Bundle; 2]) {
        let mut s = invented(above_origin());
        s.source_clusters = 2;
        s.placements.resize(3, above_origin());
        let mut material = s.materials[0].clone();
        material.native = Ok(h3_tags::shader::Family::Standard);
        s.materials = [Chart::Page(0), Chart::Page(0), Chart::Vertex]
            .map(|chart| crate::structure::Material {
                key: chart_key(PREFIX, &material.path, chart),
                chart,
                ..material.clone()
            })
            .to_vec();
        s.sections.resize(2, s.sections[0].clone());
        // Cluster 1's second section, lit per vertex.
        let mut extra = s.sections[0].clone();
        for (i, section) in s.sections.iter_mut().enumerate() {
            section.parts[0].material = i as u16;
        }
        extra.parts[0].material = 2;
        for (j, v) in extra.vertices.iter_mut().enumerate() {
            v.lightmap = lm::atlas_coordinates(j as u32);
        }
        s.overflow = vec![(1, extra)];
        s.pieces.push(Piece {
            source: Source::Cluster(1),
            cluster: 1,
            vertices: 4,
            triangles: 2,
            lightmap_texture: Some(0),
        });
        s.water.push(crate::water::WaterSurface {
            method: "water".into(),
            surface: level_packs::water_pack::Surface {
                cluster: 1,
                page: 0,
                look: 0,
                vertices: vec![],
                triangles: vec![],
            },
        });
        let members: [Member; 2] = std::array::from_fn(|i| Member {
            sectors: None,
            source: campaign::ZoneMember {
                bsp_index: i + 3,
                bsp: TagId(10 + i as u32),
                lighting: TagId(20),
                lightmap_row: 1 - i,
            },
            checksum: 91 + i as u32,
            clusters: i..i + 1,
            placements: if i == 0 { 0..2 } else { 2..3 },
            materials: if i == 0 { 0..1 } else { 1..3 },
            surfaces: Vec::new(),
        });
        let bundles = std::array::from_fn(|i| {
            let mut manifest = Manifest::new(
                "test",
                12,
                members[i].checksum,
                members[i].source.bsp_index as u16,
                Sha256([i as u8; 32]),
                lm::IMPORT_TIER,
                1,
                Vec::new(),
            );
            manifest.basis = Basis::Halo3;
            manifest.charts = vec![
                lm::Chart {
                    owner: Owner::Cluster,
                    index: 0,
                    page: Some(0),
                    stream: None,
                },
                lm::Chart {
                    owner: Owner::Instance,
                    index: 0,
                    page: None,
                    stream: Some(0),
                },
            ];
            let level = |n| ShLevel {
                sh: std::array::from_fn(|_| vec![[i as u16; 4]; n]),
            };
            Bundle {
                manifest,
                pages: vec![],
                sh_pages: vec![ShPage {
                    index: 0,
                    width: 1,
                    height: 1,
                    mips: vec![level(1)],
                }],
                streams: vec![Stream {
                    index: 0,
                    data: StreamData::Halo3(level(if i == 0 {
                        lm::STREAM_ATLAS_WIDTH as usize - 1
                    } else {
                        4
                    })),
                }],
            }
        });
        (
            Geometry {
                members: members.into(),
                structure: s,
                seam_faces: 1,
                door_links: Vec::new(),
            },
            bundles,
        )
    }

    #[test]
    fn retained_member_shares_raw_without_changing_atlas_size_or_chart_owners() {
        let (mut zone, sources) = fixture();
        let mut original = zone.structure.overflow[0].1.clone();
        // The second member's local vertex material, after its page material.
        original.parts[0].material = 1;
        let (mut ordinary, plain_sources) = fixture();
        let plain = merge_pair(&mut ordinary, plain_sources, PREFIX).unwrap();
        let linked = merge(
            &mut zone.structure,
            &zone.members,
            sources.into_iter().map(Ok),
            PREFIX,
            None,
            1,
        )
        .unwrap();
        move_materials(&mut zone, 1);
        assert_ne!(plain.manifest.state_hash, linked.manifest.state_hash);
        assert_ne!(ordinary.structure.checksum, zone.structure.checksum);
        assert_eq!(linked.manifest.structure_checksum, zone.structure.checksum);
        assert_eq!(plain.sh_pages, linked.sh_pages);
        assert_eq!(zone.members[0].materials, 2..3);
        assert_eq!(zone.members[1].materials, 0..2);
        let s = &zone.structure;
        assert_eq!(s.sections[0].parts[0].material, 2);
        assert_eq!(s.materials[0].chart, Chart::Page(1));
        assert_eq!(s.materials[1].chart, Chart::Vertex);
        assert_eq!(s.water[0].surface.page, 1);
        let raw = |section| h1_convert::structure::raw_block(section, |_| 2).0;
        assert_eq!(raw(&original), raw(&s.overflow[0].1));
        let back = Bundle::from_bytes(&linked.to_bytes().unwrap()).unwrap();
        for (i, stream) in back.streams.iter().enumerate() {
            assert_eq!(stream.index, i as u32);
            assert_eq!(stream.data, plain.streams[1 - i].data);
        }
        assert_eq!(back.streams.len(), 2);
        for (old, new) in plain.manifest.charts.iter().zip(&back.manifest.charts) {
            assert_eq!(
                (old.index, old.page, old.owner),
                (new.index, new.page, new.owner)
            );
            assert_eq!(new.stream, old.stream.map(|i| 1 - i));
        }
    }

    // A non-adjacent third source BSP with a page, a vertex-lit overflow
    // section, and an atlas starting after the second source's partial row.
    fn triple() -> (Converted, Vec<Member>, Vec<Bundle>) {
        let (zone, [first, second]) = fixture();
        let mut members = zone.members;
        let mut s = zone.structure;
        members.push(Member {
            sectors: None,
            source: campaign::ZoneMember {
                bsp_index: 7,
                bsp: TagId(14),
                lighting: TagId(20),
                lightmap_row: 2,
            },
            checksum: 93,
            clusters: 2..3,
            placements: 3..4,
            materials: 3..5,
            surfaces: vec![],
        });
        s.source_clusters = 3;
        s.placements.push(above_origin());
        s.materials.extend_from_within(1..3);
        s.sections.push(s.sections[1].clone());
        s.sections[2].parts[0].material = 3;
        let mut extra = s.overflow[0].1.clone();
        extra.parts[0].material = 4;
        s.overflow.push((2, extra));
        s.pieces.push(Piece {
            source: Source::Cluster(2),
            cluster: 2,
            ..s.pieces[0].clone()
        });
        let mut water = s.water[0].clone();
        water.surface.cluster = 2;
        s.water.push(water);
        let mut third = second.clone();
        third.manifest.bsp = 7;
        third.manifest.structure_checksum = 93;
        third.manifest.state_hash = Sha256([2; 32]);
        (s, members, vec![first, second, third])
    }

    #[test]
    fn retained_suffix_keeps_both_members_adjacent() {
        let (mut s, members, bundles) = triple();
        let linked = merge(
            &mut s,
            &members,
            bundles.into_iter().map(Ok),
            PREFIX,
            None,
            1,
        )
        .unwrap();
        let mut zone = Geometry {
            structure: s,
            members,
            seam_faces: 0,
            door_links: vec![],
        };
        move_materials(&mut zone, 1);
        assert_eq!(zone.members[0].materials, 4..5);
        assert_eq!(zone.members[1].materials, 0..2);
        assert_eq!(zone.members[2].materials, 2..4);
        for (k, (_, section)) in zone.structure.overflow.iter().enumerate() {
            assert_eq!(section.parts[0].material, 1 + 2 * k as u16);
            for (j, vertex) in section.vertices.iter().enumerate() {
                assert_eq!(vertex.lightmap, lm::atlas_coordinates((k * 4 + j) as u32));
            }
        }
        assert_eq!(linked.manifest.charts[1].stream, Some(2));
        assert_eq!(linked.manifest.charts[3].stream, Some(0));
        assert_eq!(linked.manifest.charts[5].stream, Some(1));
    }

    #[test]
    fn third_member_rebases_across_every_previous_atlas_and_owner_span() {
        let (mut s, members, bundles) = triple();
        let out = merge(
            &mut s,
            &members,
            bundles.into_iter().map(Ok),
            PREFIX,
            None,
            0,
        )
        .unwrap();
        assert_eq!(out.sh_pages[2].index, 2);
        assert_eq!(out.streams[2].index, 2);
        let cluster = out.manifest.charts[4];
        let instance = out.manifest.charts[5];
        assert_eq!((cluster.index, cluster.page), (2, Some(2)));
        assert_eq!((instance.index, instance.stream), (3, Some(2)));
        assert_eq!(s.materials[3].chart, Chart::Page(2));
        assert_eq!(
            s.materials[3].key,
            chart_key(PREFIX, &s.materials[3].path, Chart::Page(2))
        );
        assert_eq!(s.pieces[1].lightmap_texture, Some(2));
        assert_eq!(s.water[1].surface.page, 2);
        for (j, vertex) in s.overflow[1].1.vertices.iter().enumerate() {
            assert_eq!(
                vertex.lightmap,
                lm::atlas_coordinates(lm::STREAM_ATLAS_WIDTH + 3 + j as u32)
            );
        }
        let decoded = Bundle::from_bytes(&out.to_bytes().unwrap()).unwrap();
        assert_eq!(decoded.manifest.charts, out.manifest.charts);
        assert_eq!(decoded.streams, out.streams);
    }

    #[test]
    fn only_a_valid_start_can_select_between_conflicting_suns() {
        let (s, members, mut bundles) = triple();
        let sun = lm::SkySun {
            sky: 1,
            direction: [0.0, 0.0, 1.0],
            colour: [1.0; 3],
        };
        bundles[2].manifest.sky_sun = Some(sun);
        let run = |s: &mut Converted, start| {
            merge(
                s,
                &members,
                bundles.iter().cloned().map(Ok),
                PREFIX,
                start,
                0,
            )
        };
        assert!(run(&mut s.clone(), None).is_err());
        assert!(run(&mut s.clone(), Some(2)).is_err());
        let mut outside = s.clone();
        let sky = run(&mut outside, Some(7)).unwrap();
        assert_eq!(sky.manifest.sky_sun, Some(sun));
        assert_eq!(outside.left_out.len(), s.left_out.len() + 2);
        let mut inside = s.clone();
        let interior = run(&mut inside, Some(3)).unwrap();
        assert_eq!(interior.manifest.sky_sun, None);
        assert_eq!(inside.left_out.len(), s.left_out.len() + 1);
        assert_ne!(sky.manifest.state_hash, interior.manifest.state_hash);
        assert_eq!(sky.sh_pages, interior.sh_pages);
        assert_eq!(sky.streams, interior.streams);
    }

    #[test]
    fn invalid_third_member_leaves_every_local_address_untouched() {
        let (mut s, mut members, bundles) = triple();
        let original = s.clone();
        let mut attempt = |members: &[Member], bundles: &[Bundle]| {
            assert!(
                merge(
                    &mut s,
                    members,
                    bundles.iter().cloned().map(Ok),
                    PREFIX,
                    None,
                    0
                )
                .is_err()
            );
            assert_eq!(s.materials, original.materials);
            assert_eq!(s.water, original.water);
            assert_eq!(s.pieces, original.pieces);
            assert_eq!(s.sections, original.sections);
            assert_eq!(s.overflow, original.overflow);
        };
        attempt(&members, &bundles[..2]);
        members[2].source.lightmap_row = members[0].source.lightmap_row;
        attempt(&members, &bundles);
        members[2].source.lightmap_row = 2;
        members[2].materials.start = 2;
        attempt(&members, &bundles);
        members[2].materials.start = 3;
        let mut bad = bundles;
        bad[2].manifest.charts[0].index = 1;
        attempt(&members, &bad);
    }

    #[test]
    fn reflection_probes_keep_their_bitmap_keys_when_rebasing_clusters() {
        let (mut zone, mut bundles) = fixture();
        for (i, b) in bundles.iter_mut().enumerate() {
            b.manifest.reflection_probes.push(lm::ReflectionProbe {
                cluster: 0,
                position: [i as f32, 1.0, 2.0],
                key: 100 + i as u64,
            });
        }
        let merged = merge_pair(&mut zone, bundles, PREFIX).unwrap();
        let probes = merged.manifest.reflection_probes;
        assert_eq!(probes.len(), 2);
        assert_eq!((probes[0].cluster, probes[0].key), (0, 100));
        assert_eq!((probes[1].cluster, probes[1].key), (1, 101));
    }

    #[test]
    fn page_keys_water_and_overflow_vertex_atlas_follow_their_source() {
        let (mut zone, bundles) = fixture();
        let ordinary_uvs = zone.structure.sections[..2].to_vec();
        let b = merge_pair(&mut zone, bundles, PREFIX).unwrap();
        let s = &zone.structure;
        assert_eq!(b.manifest.structure_checksum, s.checksum);
        assert_eq!(b.manifest.bsp, 0);
        assert_eq!(b.sh_pages[1].index, 1);
        assert_eq!(b.streams[1].index, 1);
        let [_, _, cluster, instance] = b.manifest.charts[..] else {
            panic!()
        };
        assert_eq!((cluster.index, cluster.page), (1, Some(1)));
        assert_eq!((instance.index, instance.stream), (2, Some(1)));
        assert_eq!(&s.sections[..2], ordinary_uvs.as_slice());
        assert_eq!(s.materials[0].chart, Chart::Page(0));
        let mat = &s.materials[1];
        assert_eq!(mat.chart, Chart::Page(1));
        assert_eq!(mat.key, chart_key(PREFIX, &mat.path, Chart::Page(1)));
        assert_eq!(s.water[0].surface.page, 1);
        assert_eq!(s.pieces[0].lightmap_texture, Some(1));
        for (i, v) in s.overflow[0].1.vertices.iter().enumerate() {
            assert_eq!(
                v.lightmap,
                lm::atlas_coordinates(lm::STREAM_ATLAS_WIDTH - 1 + i as u32)
            );
        }
        let read = Bundle::from_bytes(&b.to_bytes().unwrap()).unwrap();
        assert_eq!(read.sh_pages, b.sh_pages);
        assert_eq!(read.streams, b.streams);
        assert_eq!(read.manifest.charts, b.manifest.charts);
    }

    #[test]
    fn changing_either_source_or_a_sparse_chart_changes_the_zone_hash() {
        let (mut zone, sources) = fixture();
        let hash = merge_pair(&mut zone, sources.clone(), PREFIX)
            .unwrap()
            .manifest
            .state_hash;
        for i in 0..2 {
            let mut changed = sources.clone();
            changed[i].manifest.state_hash.0[0] ^= 1;
            let other = merge_pair(&mut fixture().0, changed, PREFIX).unwrap();
            assert_ne!(other.manifest.state_hash, hash);
        }
        let mut changed = sources;
        changed[0].manifest.charts[1].index = 1;
        let other = merge_pair(&mut fixture().0, changed, PREFIX).unwrap();
        assert_ne!(other.manifest.state_hash, hash);
    }

    #[test]
    fn rejects_incompatible_or_misordered_sources_before_changing_geometry() {
        let (mut zone, sources) = fixture();
        let mut bad = sources.clone();
        bad.swap(0, 1);
        assert!(merge_pair(&mut zone, bad, PREFIX).is_err());
        let mut bad = sources.clone();
        bad[1].manifest.map_checksum += 1;
        assert!(merge_pair(&mut zone, bad, PREFIX).is_err());
        let mut bad = sources.clone();
        bad[1].manifest.sky_sun = Some(lm::SkySun {
            sky: 1,
            direction: [0.0, 0.0, 1.0],
            colour: [1.0; 3],
        });
        assert!(merge_pair(&mut zone, bad, PREFIX).is_err());
        let mut bad = sources.clone();
        bad[1].manifest.charts.push(sources[1].manifest.charts[0]);
        assert!(merge_pair(&mut zone, bad, PREFIX).is_err());
        let mut bad = sources.clone();
        bad[1].manifest.charts[1].stream = Some(1);
        assert!(merge_pair(&mut zone, bad, PREFIX).is_err());
        zone.structure.overflow[0].1.vertices[3].lightmap = lm::atlas_coordinates(4);
        assert!(merge_pair(&mut zone, sources, PREFIX).is_err());
        assert_eq!(zone.structure.materials[1].chart, Chart::Page(0));
        assert_eq!(zone.structure.water[0].surface.page, 0);
        assert_eq!(zone.structure.overflow[0].1.vertices[0].lightmap, [0.0; 2]);
    }

    #[test]
    #[ignore = "reads disc/halo3.iso (H3_ISO)"]
    fn disc_sierra_both_bsp_lightmaps() {
        let Some(path) = iso_path() else {
            eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
            return;
        };
        let open = || std::fs::File::open(&path).map(std::io::BufReader::new);
        let entry = campaign::inventory(open().unwrap())
            .unwrap()
            .into_iter()
            .find(|m| m.info.map_id == 3010)
            .unwrap();
        let mut set = h3_map::disc::open_set(open, &entry.info.scenario).unwrap();
        let mission = campaign::read_mission(&mut set.main, &entry).unwrap();
        let opening = campaign::sierra_117_opening(&set.main, &mission).unwrap();
        let source = std::array::from_fn(|i| {
            crate::structure::convert(&mut set, opening.members[i].bsp_index, PREFIX).unwrap()
        });
        let mut zone = crate::structure::zone::compose(
            &mut set.main,
            &mission,
            opening.zone_index,
            PREFIX,
            source,
        )
        .unwrap();
        let bundle = convert(&mut set, &mut zone, "010_jungle", PREFIX).unwrap();
        assert_eq!(bundle.manifest.structure_checksum, zone.structure.checksum);
        assert_eq!(bundle.sh_pages.len(), 2);
        assert_eq!(bundle.streams.len(), 430 + 484);
        assert_eq!(bundle.manifest.charts.len(), 481 + 613);
        for chart in &bundle.manifest.charts {
            let right = match chart.owner {
                Owner::Cluster => chart.index >= 11,
                Owner::Instance => chart.index >= 829,
            };
            if let Some(k) = chart.stream {
                assert_eq!(k >= 430, right);
            } else {
                assert_eq!(chart.page, Some(u32::from(right)));
            }
        }
    }
}

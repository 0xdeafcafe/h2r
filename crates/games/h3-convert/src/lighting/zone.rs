//! Link two source lightmaps to the geometry of one campaign zone before
//! emitting its structure, shader references and water pack.

use std::collections::BTreeMap;
use std::io::{Read, Seek};

use content_hash::Hasher;
use h3_map::resource::MapSet;
use level_packs::lightmap_bundle::{self as lm, Basis, Bundle, Owner, StreamData};

use crate::shader::{Chart, chart_key};
use crate::structure::Source;
use crate::structure::zone::{Geometry, Member};
use crate::{Result, invalid};

/// Decode each member by its scenario BSP reference (the lighting rows
/// can be in another order). The active zone occupies BSP 0 in the output.
pub fn convert<R: Read + Seek>(
    set: &mut MapSet<R>,
    zone: &mut Geometry,
    stem: &str,
    prefix: &str,
) -> Result<Bundle> {
    let [a, b] = &zone.members;
    let left = super::convert(set, a.source.bsp_index, stem)?.bundle;
    let right = super::convert(set, b.source.bsp_index, stem)?.bundle;
    merge(zone, [left, right], prefix)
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

fn merge(zone: &mut Geometry, [mut a, mut b]: [Bundle; 2], prefix: &str) -> Result<Bundle> {
    let [left, right] = &zone.members;
    let s = &mut zone.structure;
    if left.source.bsp_index >= right.source.bsp_index
        || left.source.lighting != right.source.lighting
        || left.source.lightmap_row == right.source.lightmap_row
        || s.sections.len() != s.source_clusters + s.spill_parents.len()
    {
        return Err(invalid("inconsistent zone lighting members"));
    }
    for (first, second, total) in [
        (&left.clusters, &right.clusters, s.source_clusters),
        (&left.placements, &right.placements, s.placements.len()),
        (&left.materials, &right.materials, s.materials.len()),
    ] {
        if first.start != 0
            || first.end != second.start
            || second.end != total
            || second.start > total
        {
            return Err(invalid("inconsistent zone lighting owner spans"));
        }
    }
    let (l, r) = (&a.manifest, &b.manifest);
    if l.map != r.map
        || l.map_checksum != r.map_checksum
        || l.exposure != r.exposure
        || l.exposure_weights != r.exposure_weights
        || l.sky_sun != r.sky_sun
    {
        return Err(invalid(
            "zone lightmaps disagree on scenario, exposure or sky sun",
        ));
    }
    let mut hash = Hasher::default();
    hash.update(b"halo3-zone-lighting-v1");
    hash.update(&s.checksum.to_le_bytes());
    let split = link(left, &mut a, Base::default(), &mut hash)?;
    let end = link(right, &mut b, split, &mut hash)?;
    a.sh_pages.append(&mut b.sh_pages);
    a.streams.append(&mut b.streams);
    let m = &mut a.manifest;
    m.charts.append(&mut b.manifest.charts);
    m.structure_checksum = s.checksum;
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
        if left.clusters.contains(&cluster) {
            Ok((left, Base::default(), split))
        } else if right.clusters.contains(&cluster) {
            Ok((right, split, end))
        } else {
            Err(invalid(format!(
                "zone lighting cluster {cluster} out of bounds"
            )))
        }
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
    for (member, start, stop) in [(left, Base::default(), split), (right, split, end)] {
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
    for (i, section) in s.sections.iter().enumerate() {
        let cluster = if i < s.source_clusters {
            i
        } else {
            s.spill_parents[i - s.source_clusters] as usize
        };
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
        s.sections[i].vertices[j].lightmap = uv;
    }
    Ok(a)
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
        s.sections.resize(3, s.sections[0].clone());
        s.spill_parents = vec![1];
        for (i, section) in s.sections.iter_mut().enumerate() {
            section.parts[0].material = i as u16;
        }
        for (j, v) in s.sections[2].vertices.iter_mut().enumerate() {
            v.lightmap = lm::atlas_coordinates(j as u32);
        }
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
        let members = std::array::from_fn(|i| Member {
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
                members,
                structure: s,
                seam_faces: 1,
            },
            bundles,
        )
    }

    #[test]
    fn page_keys_water_and_spilled_vertex_atlas_follow_their_source() {
        let (mut zone, bundles) = fixture();
        let ordinary_uvs = zone.structure.sections[..2].to_vec();
        let b = merge(&mut zone, bundles, PREFIX).unwrap();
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
        for (i, v) in s.sections[2].vertices.iter().enumerate() {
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
        let hash = merge(&mut zone, sources.clone(), PREFIX)
            .unwrap()
            .manifest
            .state_hash;
        for i in 0..2 {
            let mut changed = sources.clone();
            changed[i].manifest.state_hash.0[0] ^= 1;
            let other = merge(&mut fixture().0, changed, PREFIX).unwrap();
            assert_ne!(other.manifest.state_hash, hash);
        }
        let mut changed = sources;
        changed[0].manifest.charts[1].index = 1;
        let other = merge(&mut fixture().0, changed, PREFIX).unwrap();
        assert_ne!(other.manifest.state_hash, hash);
    }

    #[test]
    fn rejects_incompatible_or_misordered_sources_before_changing_geometry() {
        let (mut zone, sources) = fixture();
        let mut bad = sources.clone();
        bad.swap(0, 1);
        assert!(merge(&mut zone, bad, PREFIX).is_err());
        let mut bad = sources.clone();
        bad[1].manifest.map_checksum += 1;
        assert!(merge(&mut zone, bad, PREFIX).is_err());
        let mut bad = sources.clone();
        bad[1].manifest.sky_sun = Some(lm::SkySun {
            sky: 1,
            direction: [0.0, 0.0, 1.0],
            colour: [1.0; 3],
        });
        assert!(merge(&mut zone, bad, PREFIX).is_err());
        let mut bad = sources.clone();
        bad[1].manifest.charts.push(sources[1].manifest.charts[0]);
        assert!(merge(&mut zone, bad, PREFIX).is_err());
        let mut bad = sources.clone();
        bad[1].manifest.charts[1].stream = Some(1);
        assert!(merge(&mut zone, bad, PREFIX).is_err());
        zone.structure.sections[2].vertices[3].lightmap = lm::atlas_coordinates(4);
        assert!(merge(&mut zone, sources, PREFIX).is_err());
        assert_eq!(zone.structure.materials[1].chart, Chart::Page(0));
        assert_eq!(zone.structure.water[0].surface.page, 0);
        assert_eq!(zone.structure.sections[2].vertices[0].lightmap, [0.0; 2]);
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

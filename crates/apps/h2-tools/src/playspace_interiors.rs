//! `h2 playspace interiors MAP... --out DIR`: a retail level's roofed rooms
//! cut at their doorways into chunks with door sockets, and the joins
//! between chunks of different places whose sockets match
//! (`pathfind::interior`, docs/apps/studio-director/retail-interiors.md).
//! The chunks carry retail geometry: they are written where the caller says
//! (keep them out of the repo).
use std::path::PathBuf;

use anyhow::{Context, Result};
use pathfind::interior::{self, Chunk, Portal, Surface};
use scenario_edit::collision_view::{instance_surfaces, structure_collision, surfaces_of};
use serde_json::json;
use tags::geometry::TagView;

/// `sbsp +0x0c`: collision material rows, `0x14` bytes, the shader at `+0x10`.
const COLLISION_MATERIALS: usize = 0x0c;
const COLLISION_MATERIAL_SIZE: usize = 0x14;
/// `sbsp +0x5c`: portals, `0x24` bytes: back and front cluster (`i16`) at
/// `+0` and `+2`, the polygon at `+0x1c` (12 bytes a corner).
const PORTALS: usize = 0x5c;
const PORTAL_SIZE: usize = 0x24;
const PORTAL_VERTICES: usize = 0x1c;
/// A surface's slab depth for its hull, wu.
const SLAB: f32 = 0.25;

pub(super) fn run(args: Vec<String>) -> Result<()> {
    let (mut maps, mut out, mut disc) = (Vec::new(), None, None);
    let mut args = args.into_iter();
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => super::playspace_cmd::HELP.exit(),
            "--out" => out = Some(PathBuf::from(args.next().context("--out needs DIR")?)),
            "--disc" => disc = Some(PathBuf::from(args.next().context("--disc needs ISO")?)),
            s if s.starts_with('-') => return Err(super::playspace_cmd::HELP.unknown(s)),
            _ => maps.push(a),
        }
    }
    if maps.is_empty() {
        return Err(super::playspace_cmd::HELP.error("interiors needs at least one map"));
    }
    let out = out.ok_or_else(|| super::playspace_cmd::HELP.error("interiors needs --out DIR"))?;
    std::fs::create_dir_all(&out).with_context(|| format!("create {}", out.display()))?;
    let mut all: Vec<(String, usize, Chunk)> = Vec::new();
    for name in &maps {
        let mut map =
            cli_common::load_map(name, disc.clone()).with_context(|| format!("open {name}"))?;
        let ids = scenario_edit::geometry::scenario_bsps(&mut map)
            .map_err(|e| anyhow::anyhow!("{name}: {e}"))?;
        for (bsp, &id) in ids.iter().enumerate() {
            let address = map
                .tag(id)
                .ok()
                .and_then(|t| t.location.as_ref().map(|l| l.address))
                .context("structure without a payload")?;
            let bytes = map.read_tag_bytes(id)?;
            let view = TagView::new(&bytes, address);
            let shaders: Vec<Option<String>> = view
                .block(view.bytes(), COLLISION_MATERIALS, COLLISION_MATERIAL_SIZE)?
                .iter()
                .map(|r| {
                    let id = map::TagId(u32::from_le_bytes([r[0x10], r[0x11], r[0x12], r[0x13]]));
                    (id != map::TagId::NULL)
                        .then(|| map.tag(id).ok().and_then(|t| t.name.clone()))
                        .flatten()
                })
                .collect();
            let mut found = match structure_collision(&bytes, address)
                .map_err(|e| anyhow::anyhow!("{name}: {e}"))?
            {
                Some(b) => surfaces_of(bsp, &b),
                None => Vec::new(),
            };
            found.extend(
                instance_surfaces(bsp, &bytes, address)
                    .map_err(|e| anyhow::anyhow!("{name}: {e}"))?,
            );
            let surfaces: Vec<Surface> = found
                .iter()
                .filter(|s| s.flags & 0x02 == 0 && s.ring.len() >= 3)
                .map(|s| {
                    // Wound to face along the surface's plane, the side it collides on.
                    let mut ring = s.ring.clone();
                    let n = pathfind::geom::newell(&ring);
                    if n[0] * s.plane[0] + n[1] * s.plane[1] + n[2] * s.plane[2] < 0. {
                        ring.reverse();
                    }
                    Surface {
                        ring,
                        shader: shaders.get(s.material as usize).cloned().flatten(),
                        flags: s.flags,
                    }
                })
                .collect();
            let i16_at = |b: &[u8], o: usize| i16::from_le_bytes([b[o], b[o + 1]]);
            let f32_at =
                |b: &[u8], o: usize| f32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
            let portals: Vec<Portal> = view
                .block(view.bytes(), PORTALS, PORTAL_SIZE)?
                .iter()
                .map(|e| {
                    let points = view
                        .block(e, PORTAL_VERTICES, 12)
                        .map(|v| {
                            v.iter()
                                .map(|p| [f32_at(p, 0), f32_at(p, 4), f32_at(p, 8)])
                                .collect()
                        })
                        .unwrap_or_default();
                    Portal {
                        clusters: [i16_at(e, 0), i16_at(e, 2)],
                        points,
                    }
                })
                .collect();
            let render = tags::structure::StructureRender::read(&mut map, id)
                .map_err(|e| anyhow::anyhow!("{name}: {e}"))?;
            let bounds: Vec<[f32; 6]> = render.clusters.iter().map(|c| c.bounds).collect();
            let chunks = interior::cut(&bounds, &portals, &surfaces);
            eprintln!(
                "{name} bsp {bsp}: {} clusters, {} portals, {} surfaces, {} chunks ({} sockets)",
                bounds.len(),
                portals.len(),
                surfaces.len(),
                chunks.len(),
                chunks.iter().map(|c| c.sockets.len()).sum::<usize>()
            );
            all.extend(chunks.into_iter().map(|c| (name.clone(), bsp, c)));
        }
    }
    let mut lines = String::new();
    for (k, (name, bsp, c)) in all.iter().enumerate() {
        let hulls: Vec<serde_json::Value> = c
            .surfaces
            .iter()
            .filter_map(|s| {
                let (faces, planes) = interior::slab(&s.ring, SLAB)?;
                Some(json!({"faces": faces, "planes": planes, "shader": s.shader}))
            })
            .collect();
        let sockets: Vec<serde_json::Value> =
            c.sockets.iter().map(|s| json!({"portal": s.portal, "to": s.to, "at": s.at, "normal": s.normal, "width": s.width, "height": s.height})).collect();
        let v = json!({"chunk": k, "map": name, "bsp": bsp, "clusters": c.clusters, "bounds": c.bounds, "roofed": c.roofed, "sockets": sockets, "hulls": hulls});
        lines.push_str(&serde_json::to_string(&v)?);
        lines.push('\n');
    }
    let path = out.join("chunks.jsonl");
    std::fs::write(&path, &lines).with_context(|| format!("write {}", path.display()))?;
    // Joins between chunks of different places (not sharing a cluster, not
    // neighbours through a socket): sockets of a size and no overlap, those
    // across levels first, then the closest fits.
    let mut joins = Vec::new();
    for (i, (ma, ba, a)) in all.iter().enumerate() {
        for (j, (mb, bb, b)) in all.iter().enumerate() {
            let same_place = ma == mb
                && ba == bb
                && (a.clusters.iter().any(|c| b.clusters.contains(c))
                    || a.sockets
                        .iter()
                        .any(|s| s.to >= 0 && b.clusters.contains(&(s.to as usize))));
            if i == j || same_place {
                continue;
            }
            for (si, sa) in a.sockets.iter().enumerate() {
                for (sj, sb) in b.sockets.iter().enumerate() {
                    if !interior::matches(sa, sb) {
                        continue;
                    }
                    let join = interior::join(sa, sb);
                    let overlap = interior::overlap(a, b, &join);
                    let back = interior::overlap(b, a, &interior::join(sb, sa));
                    if overlap == 0. && back == 0. {
                        let fit = (sa.width - sb.width).abs() + (sa.height - sb.height).abs();
                        let cross = ma != mb;
                        joins.push((!cross, fit, json!({"cross": cross, "a": i, "a_socket": si, "b": j, "b_socket": sj, "yaw": join.yaw, "offset": join.offset, "width": [sa.width, sb.width], "height": [sa.height, sb.height]})));
                    }
                }
            }
        }
    }
    joins.sort_by(|x, y| x.0.cmp(&y.0).then(x.1.total_cmp(&y.1)));
    eprintln!(
        "{} chunks, {} joins without overlap",
        all.len(),
        joins.len()
    );
    let path = out.join("joins.json");
    std::fs::write(
        &path,
        serde_json::to_string_pretty(&joins.into_iter().map(|(_, _, v)| v).collect::<Vec<_>>())?,
    )
    .with_context(|| format!("write {}", path.display()))?;
    Ok(())
}

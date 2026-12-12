//! Link the two authored static navigation graphs into one H2 pathfinding
//! element. Collision already decided which surface indices survive.
//! See docs/games/h3/geometry.md, "Active campaign zones".

use std::collections::BTreeMap;

use h3_map::tag::Struct;
use tags::pathfinding::{Bsp2dNode, Link, PathfindingData, Ref, RefTarget, Sector};

use super::super::{block, floats, int};
use super::Member;
use crate::{Result, invalid};

const NONE: u16 = u16::MAX;
const SEAM: u16 = 1 << 12;

fn index(i: u32, n: usize, base: usize) -> Result<u16> {
    if (i as usize) < n && (i as usize + base) < NONE as usize {
        Ok((i as usize + base) as u16)
    } else {
        Err(invalid(format!(
            "navigation index {i} of {n} with base {base}"
        )))
    }
}

fn optional(i: u16, n: usize, base: usize) -> Result<u16> {
    if i == NONE {
        Ok(NONE)
    } else {
        index(i.into(), n, base)
    }
}

fn reference(raw: u32, sectors: usize, nodes: usize, pf: &PathfindingData) -> Result<Ref> {
    Ok(match Ref(raw).target() {
        RefTarget::None => Ref::NONE,
        RefTarget::Sector(i) => Ref::sector(index(i, sectors, pf.sectors.len())?.into()),
        RefTarget::Node(i) if (i as usize) < nodes => Ref::node(i + pf.bsp2d_nodes.len() as u32),
        _ => return Err(invalid("navigation 2D reference out of bounds")),
    })
}

struct Hints {
    // H3 kind 9 is a zone seam, represented as shared links in H2.
    map: Vec<u16>,
    next: Vec<u16>,
}

impl Hints {
    fn read(rows: &[Struct], base: usize) -> Result<Self> {
        let mut count = base;
        let mut map = Vec::new();
        let mut next = Vec::new();
        for row in rows {
            let kind = int(row, "hint_type")?;
            let id = match kind {
                9 => NONE,
                0 | 1 | 5 if count <= i16::MAX as usize => {
                    count += 1;
                    (count - 1) as u16
                }
                _ => {
                    return Err(invalid(format!(
                        "unsupported navigation hint {kind} at {count}"
                    )));
                }
            };
            map.push(id);
            next.push(optional(
                int(row, "next_hint_index")? as u16,
                rows.len(),
                0,
            )?);
        }
        // A cyclic chain would never terminate in the engine.
        let mut state = vec![0; rows.len()];
        let mut path = Vec::new();
        for i in 0..rows.len() {
            let mut at = i as u16;
            while at != NONE && state[at as usize] != 2 {
                if state[at as usize] == 1 {
                    return Err(invalid("cyclic navigation hints"));
                }
                state[at as usize] = 1;
                path.push(at as usize);
                at = next[at as usize];
            }
            // Bypass chains of removed seams in the surviving hint lists.
            while let Some(index) = path.pop() {
                let n = next[index];
                if n != NONE && map[n as usize] == NONE {
                    next[index] = next[n as usize];
                }
                state[index] = 2;
            }
        }
        Ok(Self { map, next })
    }

    fn chain(&self, mut at: u16) -> Result<u16> {
        while at != NONE {
            let &id = self
                .map
                .get(at as usize)
                .ok_or_else(|| invalid("bad navigation hint"))?;
            if id != NONE {
                return Ok(id);
            }
            at = self.next[at as usize];
        }
        Ok(NONE)
    }
}

// The map reader decodes these as four big-endian words. Within each
// word the low half comes first in the H2 record. Kinds 1 and 5 pack
// different operand types. See sim-ai path/head.rs and path/net.rs.
fn hint(
    kind: u16,
    next: u16,
    words: [u32; 4],
    sectors: impl Fn(u16) -> Result<u16>,
    vertices: impl Fn(u16) -> Result<u16>,
    links: impl Fn(u32) -> Result<u16>,
) -> Result<[u8; 20]> {
    let [a, b, c, d] = words;
    let mut out = [0u8; 20];
    out[..2].copy_from_slice(&kind.to_le_bytes());
    out[2..4].copy_from_slice(&next.to_le_bytes());
    let pair = |lo: u16, hi: u16| u32::from(lo) | (u32::from(hi) << 16);
    let points =
        |p: u32| -> Result<u32> { Ok(pair(vertices(p as u16)?, vertices((p >> 16) as u16)?)) };
    let mapped = match kind {
        0 if [b, c, d] == [0; 3] => [links(a)?.into(), 0, 0, 0],
        1 if d == u32::MAX => [
            points(a)?,
            points(b)?,
            pair(c as u16, sectors((c >> 16) as u16)?),
            d,
        ],
        5 if d == 0 => [
            pair(sectors(a as u16)?, vertices((a >> 16) as u16)?),
            points(b)?,
            c,
            d,
        ],
        _ => {
            return Err(invalid(format!(
                "unsupported navigation hint {kind} operands"
            )));
        }
    };
    for (chunk, word) in out[4..].chunks_exact_mut(4).zip(mapped) {
        chunk.copy_from_slice(&word.to_le_bytes());
    }
    Ok(out)
}

fn append(
    pf: &mut PathfindingData,
    nav: &Struct,
    owner: &Member,
    lost: &mut BTreeMap<String, usize>,
) -> Result<()> {
    let sectors = block(nav, "sectors")?;
    let links = block(nav, "links")?;
    let refs = block(nav, "bsp2d_refs")?;
    let nodes = block(nav, "bsp2d_nodes")?;
    let vertices = block(nav, "vertices")?;
    let hints = block(nav, "pathfinding_hints")?;
    let placements = block(nav, "instanced_geometry_refs")?;
    let objects = block(nav, "object_refs")?;
    if int(nav, "structure_checksum")? as u32 != owner.checksum
        || refs.len() != owner.surfaces.len()
        || placements.len() != owner.placements.len()
        || owner.placements.start != pf.instance_refs.len()
    {
        return Err(invalid(
            "navigation does not match structure, surfaces or placements",
        ));
    }
    for (name, count) in [
        ("sectors", sectors.len() + pf.sectors.len()),
        ("links", links.len() + pf.links.len()),
        ("vertices", vertices.len() + pf.vertices.len()),
        ("hints", hints.len()),
    ] {
        if count > NONE as usize {
            return Err(invalid(format!("zone navigation has {count} {name}")));
        }
    }
    for name in [
        "giant_pathfinding_data",
        "unknown_70",
        "jump_seams",
        "doors",
    ] {
        if !block(nav, name)?.is_empty() {
            return Err(invalid(format!("unsupported navigation {name}")));
        }
    }
    // H3 per-object BSP surface projections are not H2's contiguous
    // sector ranges. Preserve the world graph without dangling object IDs.
    for p in placements {
        optional(int(p, "pathfinding_object_index")? as u16, objects.len(), 0)?;
        pf.instance_refs.push(u32::from(NONE));
    }
    if !objects.is_empty() {
        *lost
            .entry("navigation object projections".into())
            .or_default() += objects.len();
    }
    let (ns, nl, nv) = (pf.sectors.len(), pf.links.len(), pf.vertices.len());
    let sector = |s: u16| index(s.into(), sectors.len(), ns);
    let vertex = |v: u16| index(v.into(), vertices.len(), nv);
    let link = |l: u32| index(l, links.len(), nl);
    let ids = Hints::read(hints, pf.hints.len())?;
    for (i, h) in hints.iter().enumerate() {
        if ids.map[i] == NONE {
            continue;
        }
        pf.hints.push(hint(
            int(h, "hint_type")? as u16,
            ids.chain(ids.next[i])?,
            [
                int(h, "hint_data_0")? as u32,
                int(h, "hint_data_1")? as u32,
                int(h, "hint_data_2")? as u32,
                int(h, "hint_data_3")? as u32,
            ],
            sector,
            vertex,
            link,
        )?);
    }
    for (r, target) in refs.iter().zip(&owner.surfaces) {
        let value = reference(
            int(r, "node_ref_or_sector_ref")? as u32,
            sectors.len(),
            nodes.len(),
            pf,
        )?;
        if let Some(i) = target {
            if usize::from(*i) != pf.refs.len() {
                return Err(invalid("navigation surface order mismatch"));
            }
            pf.refs.push(value);
        }
    }
    // References are member-relative until all children have been read.
    let rows = nodes
        .iter()
        .map(|n| {
            Ok(Bsp2dNode {
                plane: floats(n, "plane")?,
                positive: reference(int(n, "left_child")? as u32, sectors.len(), nodes.len(), pf)?,
                negative: reference(
                    int(n, "right_child")? as u32,
                    sectors.len(),
                    nodes.len(),
                    pf,
                )?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    pf.bsp2d_nodes.extend(rows);
    for s in sectors {
        pf.sectors.push(Sector {
            flags: int(s, "path_finding_sector_flags")? as u16,
            first_link: link(int(s, "first_link")? as u32)?.into(),
            hint: ids.chain(int(s, "hint_index")? as u16)?,
        });
    }
    for l in links {
        let hi = optional(int(l, "hint_index")? as u16, hints.len(), 0)?;
        let hint = if hi == NONE {
            NONE
        } else {
            let kind = int(&hints[hi as usize], "hint_type")?;
            if !matches!(kind, 0 | 9) {
                return Err(invalid(
                    "navigation link requires an intersection or seam hint",
                ));
            }
            ids.map[hi as usize]
        };
        pf.links.push(Link {
            vertex1: vertex(int(l, "vertex_1")? as u16)?,
            vertex2: vertex(int(l, "vertex_2")? as u16)?,
            flags: int(l, "link_flags")? as u16 & !SEAM,
            hint,
            forward_link: optional(int(l, "forward_link")? as u16, links.len(), nl)?,
            reverse_link: optional(int(l, "reverse_link")? as u16, links.len(), nl)?,
            left_sector: optional(int(l, "left_sector")? as u16, sectors.len(), ns)?,
            right_sector: optional(int(l, "right_sector")? as u16, sectors.len(), ns)?,
        });
    }
    for v in vertices {
        pf.vertices.push(floats(v, "point")?);
    }
    Ok(())
}

type Edge = (usize, usize);

// Both members must name the same seam slot from the link's own hint
// and from the seam's table. A seam on an inactive member stays closed.
fn edge_map(root: &Struct, nav: &Struct, base: usize) -> Result<BTreeMap<Edge, u16>> {
    let mut edges = BTreeMap::new();
    let links = block(nav, "links")?;
    let hints = block(nav, "pathfinding_hints")?;
    let seams = block(nav, "seams")?;
    let ids = block(root, "seam_identifiers")?;
    for (i, link) in links.iter().enumerate() {
        let hi = int(link, "hint_index")? as u16;
        if hi == NONE {
            continue;
        }
        let h = hints
            .get(hi as usize)
            .ok_or_else(|| invalid("seam hint index"))?;
        if int(h, "hint_type")? != 9 {
            continue;
        }
        let key = (
            int(h, "hint_data_0")? as usize,
            int(h, "hint_data_1")? as usize,
        );
        let seam = seams
            .get(key.0)
            .ok_or_else(|| invalid("navigation seam index"))?;
        let mapping = block(seam, "link_mappings")?
            .get(key.1)
            .ok_or_else(|| invalid("navigation seam slot"))?;
        if ids.get(key.0).is_none()
            || int(mapping, "link_index")? != i as i64
            || int(link, "link_flags")? as u16 & SEAM == 0
            || int(h, "hint_data_2")? as u16 != int(link, "left_sector")? as u16
            || edges.insert(key, (base + i) as u16).is_some()
        {
            return Err(invalid("navigation seam does not agree with link"));
        }
    }
    Ok(edges)
}

// Collapse only a reversed pair with one free side on each ring. Unify
// their vertex IDs too: the corner walk compares indices, not coordinates.
fn weld(pf: &mut PathfindingData, pairs: &[(u16, u16)]) -> Result<usize> {
    let mut vertex: Vec<_> = (0..pf.vertices.len() as u16).collect();
    let mut alias: Vec<_> = (0..pf.links.len() as u16).collect();
    let mut count = 0;
    for &(i, j) in pairs {
        let a = pf.links[i as usize];
        let b = pf.links[j as usize];
        let point = |v: u16| pf.vertices[v as usize];
        if [a.left_sector, b.left_sector].contains(&NONE)
            || a.right_sector != NONE
            || b.right_sector != NONE
            || point(a.vertex1) != point(b.vertex2)
            || point(a.vertex2) != point(b.vertex1)
        {
            continue;
        }
        for (from, to) in [(b.vertex2, a.vertex1), (b.vertex1, a.vertex2)] {
            let v = &mut vertex[from as usize];
            if *v != from && *v != to {
                return Err(invalid("conflicting navigation seam vertex"));
            }
            *v = to;
        }
        let shared = &mut pf.links[i as usize];
        shared.right_sector = b.left_sector;
        shared.reverse_link = b.forward_link;
        shared.flags &= b.flags;
        alias[j as usize] = i;
        count += 1;
    }
    // All left-hand links precede all right-hand links. Compact out the
    // duplicates and patch every reference, including intersection hints.
    let mut kept = Vec::with_capacity(pf.links.len() - count);
    for (i, &l) in pf.links.iter().enumerate() {
        if alias[i] as usize == i {
            alias[i] = kept.len() as u16;
            kept.push(l);
        }
    }
    let link = |i: u16| if i == NONE { NONE } else { alias[i as usize] };
    for s in &mut pf.sectors {
        s.first_link = link(s.first_link as u16).into();
    }
    for l in &mut kept {
        l.forward_link = link(l.forward_link);
        l.reverse_link = link(l.reverse_link);
        l.vertex1 = vertex[l.vertex1 as usize];
        l.vertex2 = vertex[l.vertex2 as usize];
    }
    for h in &mut pf.hints {
        if h[0..2] == [0, 0] {
            let i = u16::from_le_bytes([h[4], h[5]]);
            h[4..6].copy_from_slice(&link(i).to_le_bytes());
        }
    }
    pf.links = kept;
    Ok(count)
}

pub(super) fn convert(
    roots: [&Struct; 2],
    owners: &[Member; 2],
    checksum: u32,
    lost: &mut BTreeMap<String, usize>,
) -> Result<Option<PathfindingData>> {
    let rows = [
        block(roots[0], "pathfinding_data")?,
        block(roots[1], "pathfinding_data")?,
    ];
    let nav = match rows {
        [[], []] => return Ok(None),
        [[a], [b]] => [a, b],
        _ => return Err(invalid("zone requires one navigation graph per member")),
    };
    let mut pf = PathfindingData {
        sectors: vec![],
        links: vec![],
        refs: vec![],
        bsp2d_nodes: vec![],
        vertices: vec![],
        object_refs: vec![],
        hints: vec![],
        instance_refs: vec![],
        checksum,
        user_hints: vec![vec![0; PathfindingData::USER_HINTS_SIZE]],
    };
    let mut edges = [BTreeMap::new(), BTreeMap::new()];
    for i in 0..2 {
        let base = pf.links.len();
        append(&mut pf, nav[i], &owners[i], lost)?;
        edges[i] = edge_map(roots[i], nav[i], base)?;
    }
    let seam_ids = [
        block(roots[0], "seam_identifiers")?,
        block(roots[1], "seam_identifiers")?,
    ];
    let mut pairs = Vec::new();
    for (&key, &a) in &edges[0] {
        if let Some(&b) = edges[1].get(&key) {
            let left = &seam_ids[0][key.0];
            let right = &seam_ids[1][key.0];
            if left.bytes("id").is_none()
                || left.bytes("id") != right.bytes("id")
                || block(left, "cluster_mapping")?.is_empty()
                || block(right, "cluster_mapping")?.is_empty()
            {
                return Err(invalid("navigation seam does not match geometry"));
            }
            pairs.push((a, b));
        }
    }
    let joined = weld(&mut pf, &pairs)?;
    let omitted = edges[0].len() + edges[1].len() - 2 * joined;
    if omitted > 0 {
        lost.insert("navigation seam ends left closed".into(), omitted);
    }
    let expected = owners
        .iter()
        .flat_map(|m| m.surfaces.iter().flatten())
        .count();
    if let Some(e) = pf.validate(Some(expected)).first() {
        return Err(invalid(format!("zone navigation: {e}")));
    }
    Ok(Some(pf))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> PathfindingData {
        let sectors = [0, 3]
            .map(|first_link| Sector {
                flags: 25,
                hint: NONE,
                first_link,
            })
            .to_vec();
        let links = (0..6)
            .map(|i| {
                let next = if i % 3 == 2 { i - 2 } else { i + 1 };
                Link {
                    vertex1: i,
                    vertex2: next,
                    flags: 1,
                    hint: NONE,
                    forward_link: next,
                    reverse_link: NONE,
                    left_sector: i / 3,
                    right_sector: NONE,
                }
            })
            .collect();
        PathfindingData {
            sectors,
            links,
            refs: vec![Ref::sector(0), Ref::sector(1)],
            bsp2d_nodes: vec![],
            vertices: vec![
                [0., 0., 0.],
                [1., 0., 0.],
                [0., 1., 0.],
                [1., 0., 0.],
                [0., 0., 0.],
                [0., -1., 0.],
            ],
            object_refs: vec![],
            hints: vec![],
            instance_refs: vec![],
            checksum: 0,
            user_hints: vec![vec![0; PathfindingData::USER_HINTS_SIZE]],
        }
    }

    #[test]
    fn paired_edges_share_both_rings_and_preserve_corner_identity() {
        let mut pf = pair();
        let mut h = [0; 20];
        h[4..8].copy_from_slice(&5u32.to_le_bytes());
        pf.hints.push(h);
        assert_eq!(weld(&mut pf, &[(0, 3)]).unwrap(), 1);
        assert_eq!(pf.links.len(), 5);
        assert_eq!(pf.sector_ring(0).unwrap(), [0, 1, 2]);
        assert_eq!(pf.sector_ring(1).unwrap(), [0, 3, 4]);
        assert_eq!(pf.sector_polygon(1).unwrap(), [1, 0, 5]);
        assert_eq!(pf.hints[0][4], 4);
        assert!(pf.validate(Some(2)).is_empty());
    }

    #[test]
    fn different_edges_and_occupied_sides_stay_separate() {
        for conflict in [false, true] {
            let mut pf = pair();
            if conflict {
                pf.links[0].right_sector = 1;
            } else {
                pf.vertices[3][1] = 0.001;
            }
            let original = pf.clone();
            assert_eq!(weld(&mut pf, &[(0, 3)]).unwrap(), 0);
            assert_eq!(pf, original);
        }
    }

    #[test]
    fn node_children_and_packed_hint_halves_use_distinct_tables() {
        let mut pf = pair();
        pf.bsp2d_nodes.push(Bsp2dNode {
            plane: [1., 0., 0.],
            positive: Ref::sector(0),
            negative: Ref::NONE,
        });
        assert_eq!(reference(0x80000000, 1, 1, &pf).unwrap(), Ref::node(1));
        assert_eq!(reference(0, 1, 1, &pf).unwrap(), Ref::sector(2));
        assert_eq!(reference(u32::MAX, 1, 1, &pf).unwrap(), Ref::NONE);
        assert!(reference(1, 1, 1, &pf).is_err());
        let remap = |kind, words| {
            hint(
                kind,
                7,
                words,
                |i| index(i.into(), 6, 10),
                |i| index(i.into(), 6, 20),
                |i| index(i, 6, 30),
            )
        };
        let half = |h: &[u8; 20]| {
            h.chunks_exact(2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            half(&remap(0, [2, 0, 0, 0]).unwrap()),
            [0, 7, 32, 0, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            half(&remap(1, [0x10000, 0x30002, 0x47f00, u32::MAX]).unwrap()),
            [1, 7, 20, 21, 22, 23, 0x7f00, 14, NONE, NONE]
        );
        assert_eq!(
            half(&remap(5, [0x10000, 0x30002, 4, 0]).unwrap()),
            [5, 7, 10, 21, 22, 23, 4, 0, 0, 0]
        );
        assert!(remap(0, [6, 0, 0, 0]).is_err());
        assert!(remap(9, [0; 4]).is_err());
    }
}

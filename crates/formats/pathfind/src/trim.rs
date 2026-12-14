//! Keep a subset of generated pathfinding data's sectors: the links that
//! border a kept sector, the vertices those links use (one per position),
//! and every collision surface's ref, `NONE` where its sector went. See
//! docs/formats/tags/pathfinding.md, "Trimming".
use std::collections::HashMap;
use tags::pathfinding::{Link, PathfindingData, Ref, RefTarget, Sector};

/// "None" in a 16-bit sector or link index, and a dropped sector in the
/// map [`keep`] returns.
pub const NONE: u16 = u16::MAX;

/// The data with only the sectors whose flag in `keep` is set, in their
/// old order, and for each old sector its new index ([`NONE`] when
/// dropped). A link survives when a kept sector borders it; a side whose
/// sector went becomes `NONE` and its next-link field points at the link
/// itself, as the generator writes an unused side. Refs keep one entry
/// per collision surface. Vertices are shared by position.
///
/// Generated data only: 2D BSP nodes, object refs and compiled hints
/// name sectors in ways this does not rewrite, so they are refused.
pub fn keep_sectors(
    pf: &PathfindingData,
    keep: &[bool],
) -> Result<(PathfindingData, Vec<u16>), &'static str> {
    if keep.len() != pf.sectors.len() {
        return Err("one keep flag per sector");
    }
    if !pf.bsp2d_nodes.is_empty() || !pf.object_refs.is_empty() || !pf.hints.is_empty() {
        return Err("only generated data (no 2D BSP nodes, object refs or hints) is trimmed");
    }
    let mut sector_of = vec![NONE; pf.sectors.len()];
    for (kept, (slot, _)) in (0u16..).zip(sector_of.iter_mut().zip(keep).filter(|(_, k)| **k)) {
        *slot = kept;
    }
    let side = |s: u16| sector_of.get(usize::from(s)).copied().unwrap_or(NONE);
    let mut link_of = vec![NONE; pf.links.len()];
    let mut count = 0u16;
    for (slot, l) in link_of.iter_mut().zip(&pf.links) {
        if side(l.left_sector) != NONE || side(l.right_sector) != NONE {
            *slot = count;
            count += 1;
        }
    }
    let mut vertex_of: HashMap<[u32; 3], u16> = HashMap::new();
    let mut vertices: Vec<[f32; 3]> = Vec::new();
    let mut vertex = |v: u16| -> Result<u16, &'static str> {
        let p = *pf
            .vertices
            .get(usize::from(v))
            .ok_or("link vertex out of range")?;
        let key = p.map(f32::to_bits);
        if let Some(&i) = vertex_of.get(&key) {
            return Ok(i);
        }
        let i = u16::try_from(vertices.len())
            .ok()
            .filter(|&i| i != NONE)
            .ok_or("too many vertices")?;
        vertices.push(p);
        vertex_of.insert(key, i);
        Ok(i)
    };
    let mut links = Vec::with_capacity(usize::from(count));
    for (l, &new) in pf.links.iter().zip(&link_of) {
        if new == NONE {
            continue;
        }
        let (left, right) = (side(l.left_sector), side(l.right_sector));
        // The next link around a kept side is on that sector's ring, so it
        // is kept too; around a dropped side, the link itself.
        let next = |sector: u16, at: u16| -> Result<u16, &'static str> {
            if sector == NONE {
                return Ok(new);
            }
            link_of
                .get(usize::from(at))
                .copied()
                .filter(|&k| k != NONE)
                .ok_or("a kept sector's ring leaves its links")
        };
        links.push(Link {
            vertex1: vertex(l.vertex1)?,
            vertex2: vertex(l.vertex2)?,
            flags: l.flags,
            hint: l.hint,
            forward_link: next(left, l.forward_link)?,
            reverse_link: next(right, l.reverse_link)?,
            left_sector: left,
            right_sector: right,
        });
    }
    let sectors = pf
        .sectors
        .iter()
        .zip(keep)
        .filter(|(_, k)| **k)
        .map(|(s, _)| {
            let first = usize::try_from(s.first_link)
                .ok()
                .and_then(|l| link_of.get(l).copied())
                .filter(|&l| l != NONE)
                .ok_or("a kept sector's first link")?;
            Ok(Sector {
                first_link: u32::from(first),
                ..*s
            })
        })
        .collect::<Result<Vec<_>, &'static str>>()?;
    let refs = pf
        .refs
        .iter()
        .map(|&r| match r.target() {
            RefTarget::Sector(s) => match sector_of.get(s as usize) {
                Some(&n) if n != NONE => Ref::sector(u32::from(n)),
                _ => Ref::NONE,
            },
            _ => r,
        })
        .collect();
    Ok((
        PathfindingData {
            sectors,
            links,
            refs,
            bsp2d_nodes: Vec::new(),
            vertices,
            object_refs: Vec::new(),
            hints: Vec::new(),
            instance_refs: pf.instance_refs.clone(),
            checksum: pf.checksum,
            user_hints: pf.user_hints.clone(),
        },
        sector_of,
    ))
}

/// The data with every two-sided link whose flag in `cut` (one per link)
/// is set split into two one-sided links: the original keeps its left
/// sector and its vertex order, and a new link at the end of the links
/// keeps the right sector, with the same vertices, flags and hint and
/// [`NONE`] on the other side. Each unused side's next-link field points
/// at the link itself, as the generator writes it. The sectors' rings
/// stay closed: the link after a cut one, round either sector, is the
/// link that holds that sector's side. Sectors, refs and vertices are
/// unchanged, so sector indices stay. One-sided links and links with no
/// flag are copied. A sector whose ring does not close in `pf` is left as
/// it is.
pub fn cut_links(pf: &PathfindingData, cut: &[bool]) -> PathfindingData {
    let none = |l: &Link, left: bool| (if left { l.left_sector } else { l.right_sector }) == NONE;
    let is_cut = |i: usize| {
        let l = &pf.links[i];
        cut.get(i).copied().unwrap_or(false) && !none(l, true) && !none(l, false)
    };
    let mut links = pf.links.clone();
    // The new link of each cut link's right side.
    let mut right_of = vec![NONE; pf.links.len()];
    for i in (0..pf.links.len()).filter(|&i| is_cut(i)) {
        let Ok(j) = u16::try_from(links.len()) else {
            break;
        };
        if j == NONE {
            break;
        }
        let l = pf.links[i];
        right_of[i] = j;
        links[i].right_sector = NONE;
        links[i].reverse_link = i as u16;
        links.push(Link {
            left_sector: NONE,
            forward_link: j,
            reverse_link: l.reverse_link,
            ..l
        });
    }
    // The index a sector's side of link `i` has now.
    let index = |i: u16, left: bool| {
        if !left && right_of[usize::from(i)] != NONE {
            right_of[usize::from(i)]
        } else {
            i
        }
    };
    let mut sectors = pf.sectors.clone();
    for (k, sector) in sectors.iter_mut().enumerate() {
        let side = |i: u16| usize::from(pf.links[usize::from(i)].left_sector) == k;
        let first = sector.first_link;
        let Ok(first) = u16::try_from(first) else {
            continue;
        };
        let mut ring = Vec::new();
        let mut at = first;
        let closed = loop {
            let Some(l) = pf.links.get(usize::from(at)) else {
                break false;
            };
            let left = side(at);
            if !left && usize::from(l.right_sector) != k {
                break false;
            }
            ring.push((at, left));
            at = if left { l.forward_link } else { l.reverse_link };
            if at == first {
                break true;
            }
            if ring.len() > pf.links.len() {
                break false;
            }
        };
        if !closed {
            continue;
        }
        for (n, &(i, left)) in ring.iter().enumerate() {
            let (next, next_left) = ring[(n + 1) % ring.len()];
            let (me, to) = (usize::from(index(i, left)), index(next, next_left));
            if left {
                links[me].forward_link = to;
            } else {
                links[me].reverse_link = to;
            }
        }
        sector.first_link = u32::from(index(first, side(first)));
    }
    PathfindingData {
        sectors,
        links,
        ..pf.clone()
    }
}

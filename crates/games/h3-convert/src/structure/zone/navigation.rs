//! Link the active static navigation graphs into one H2 pathfinding
//! element. Collision already decided which surface indices survive.
//! See docs/games/h3/geometry.md, "Active campaign zones".

mod components;
mod detached;
mod jumps;

use std::collections::BTreeMap;

use h3_map::tag::Struct;
use tags::pathfinding::{Bsp2dNode, Link, PathfindingData, Ref, RefTarget, Sector};

use super::super::{block, floats, int};
use super::Member;
use crate::{Result, invalid};

const NONE: u16 = u16::MAX;
const SEAM: u16 = 1 << 12;

/// A source door link and the corresponding boundary in the joined graph.
/// Indices in the scenario refer to the original placements, before filtering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DoorLink {
    /// Source scenario BSP.
    pub bsp: usize,
    /// Source pathfinding link in that BSP.
    pub source_link: u16,
    /// Index into the source scenario's machines.
    pub machine: usize,
    /// Joined link index. A split retains the original left side here.
    pub link: u16,
    /// The right side when a single crossing became two boundaries.
    pub other: Option<u16>,
}

// Door hints name both the local door slot and its scenario machine. They
// are terminal and owned by one link. H2's corner search interprets *any*
// link hint as an intersection (sim-ai/path/smooth.rs). Never emit a
// machine or door index where that search expects another link.
fn door_hints(doors: &[Struct], hints: &[Struct], machines: usize) -> Result<BTreeMap<u16, usize>> {
    let mut used = vec![false; doors.len()];
    let mut bindings = BTreeMap::new();
    for (i, h) in hints.iter().enumerate() {
        if int(h, "hint_type")? != 10 {
            continue;
        }
        let slot = int(h, "hint_data_0")? as usize;
        let door = doors
            .get(slot)
            .ok_or_else(|| invalid("navigation door slot out of bounds"))?;
        let machine = int(door, "scenario_machine_index")?;
        if machine < 0
            || machine as usize >= machines
            || machine != int(h, "hint_data_1")?
            || int(door, "unknown_2")? != 0
            || int(h, "next_hint_index")? != -1
            || int(h, "hint_data_2")? != 0
            || int(h, "hint_data_3")? != 0
        {
            return Err(invalid(format!(
                "invalid navigation door {slot} at hint {i}"
            )));
        }
        used[slot] = true;
        bindings.insert(i as u16, machine as usize);
    }
    if used.contains(&false) {
        return Err(invalid("navigation door without a link hint"));
    }
    Ok(bindings)
}

// A door can occupy an edge of a BSP seam without being a cross-BSP
// link. Require a single sector and no mapping in either direction. A
// conflicting mapping has no unambiguous door owner after welding.
fn check_seam_door(link: &Struct, index: usize, seams: &[Struct]) -> Result<()> {
    if !seam_sector_matches(-1, int(link, "left_sector")?, int(link, "right_sector")?) {
        return Err(invalid("navigation seam door must bound one sector"));
    }
    for seam in seams {
        for edge in block(seam, "link_mappings")? {
            if int(edge, "link_index")? == index as i64 {
                return Err(invalid("navigation seam door also has a seam mapping"));
            }
        }
    }
    Ok(())
}

// H2 has no dynamic door table. Keep both polygon rings but give each
// side its own boundary. This affects AI adjacency only, never collision.
fn close_doors(pf: &mut PathfindingData, doors: &mut [DoorLink], open: &[usize]) -> Result<usize> {
    if doors.is_empty() {
        return Ok(0);
    }
    let mut split = BTreeMap::new();
    let intersections: std::collections::BTreeSet<_> = pf
        .hints
        .iter()
        .filter(|h| h[..2] == [0, 0])
        .map(|h| u16::from_le_bytes([h[4], h[5]]))
        .collect();
    for door in doors {
        let l = pf.links[door.link as usize];
        if l.hint != NONE || l.left_sector == l.right_sector || intersections.contains(&door.link) {
            return Err(invalid("invalid navigation door boundary"));
        }
        if l.left_sector == NONE || l.right_sector == NONE || open.contains(&door.machine) {
            continue;
        }
        if pf.links.len() >= NONE as usize {
            return Err(invalid("navigation door split exceeds link limit"));
        }
        let other = pf.links.len() as u16;
        door.other = Some(other);
        split.insert(door.link, (l.right_sector, other));
        pf.links[door.link as usize].right_sector = NONE;
        pf.links[door.link as usize].reverse_link = NONE;
        pf.links.push(Link {
            left_sector: NONE,
            forward_link: NONE,
            ..l
        });
    }
    // A sector can start on the split edge. It can also reach that edge
    // via either side of its predecessor, including a second split edge.
    let redirect = |link: u16, sector: u16| match split.get(&link) {
        Some(&(right, other)) if right == sector => other,
        _ => link,
    };
    for (i, s) in pf.sectors.iter_mut().enumerate() {
        s.first_link = redirect(s.first_link as u16, i as u16).into();
    }
    for l in &mut pf.links {
        l.forward_link = redirect(l.forward_link, l.left_sector);
        l.reverse_link = redirect(l.reverse_link, l.right_sector);
    }
    Ok(split.len())
}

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

// Jump records with a non-null fourth word refer to moving endpoints.
// The low half belongs to the source sector, the high half to the target.
// Preserve the remainder of the chain, but don't synthesize a permanent
// crossing where the static graph has no corresponding object projection.
fn mobile_jumps(rows: &[Struct], sectors: &[Struct], vertices: usize, seams: &[bool]) -> Result<Vec<bool>> {
    let mut skipped = vec![false; rows.len()];
    for (i, row) in rows.iter().enumerate() {
        if !seams[i] && matches!(int(row, "hint_type")?, 1 | 6) && int(row, "hint_data_3")? as u32 != u32::MAX {
            skipped[i] = true;
        }
    }
    if !skipped.contains(&true) {
        return Ok(skipped);
    }
    let mobile = |s: &Struct| -> Result<bool> { Ok(int(s, "path_finding_sector_flags")? & 4 != 0) };
    // Record each source class once per hint, even on shared tails.
    let mut origins = vec![0u8; rows.len()];
    for s in sectors {
        let bit = if mobile(s)? { 2 } else { 1 };
        let mut at = int(s, "hint_index")? as u16;
        while at != NONE {
            let i = index(at.into(), rows.len(), 0)? as usize;
            if origins[i] & bit != 0 {
                break;
            }
            origins[i] |= bit;
            at = int(&rows[i], "next_hint_index")? as u16;
        }
    }
    for (i, row) in rows.iter().enumerate().filter(|(i, _)| skipped[*i]) {
        let refs = int(row, "hint_data_3")? as u32;
        let target = (int(row, "hint_data_2")? as u32) >> 16;
        let dest = index(target, sectors.len(), 0)? as usize;
        let origin = if refs as u16 == NONE { 1 } else { 2 };
        if origins[i] != origin || mobile(&sectors[dest])? != ((refs >> 16) as u16 != NONE) {
            return Err(invalid("navigation jump does not match its mobile sectors"));
        }
        for key in ["hint_data_0", "hint_data_1"] {
            let v = int(row, key)? as u32;
            index(v & 0xffff, vertices, 0)?;
            index(v >> 16, vertices, 0)?;
        }
    }
    Ok(skipped)
}

struct Hints {
    // Kind 9 seams become shared links, kind 10 doors become boundaries.
    map: Vec<u16>,
    next: Vec<u16>,
}

impl Hints {
    fn read(rows: &[Struct], base: usize, mobile: &[bool]) -> Result<Self> {
        let mut count = base;
        let mut map = Vec::new();
        let mut next = Vec::new();
        for (row, &omit) in rows.iter().zip(mobile) {
            let kind = int(row, "hint_type")?;
            let id = match kind {
                9 | 10 => NONE,
                _ if omit => NONE,
                0 | 1 | 5 | 6 if count <= i16::MAX as usize => {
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
        for &n in &next {
            if n != NONE && int(&rows[n as usize], "hint_type")? == 10 {
                return Err(invalid("navigation door in hint chain"));
            }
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
            // Bypass removed entries in the surviving hint lists.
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
// word the low half comes first in the H2 record. Kinds 1/6 and 5 pack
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
        1 | 6 if d == u32::MAX => [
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

// The intermediate H2 graph must fit before welding. A two-sided
// door adds another boundary after welding. Count the latter only when
// needed, keeping the common case independent of individual link rows.
pub(super) fn needs_partition(roots: &[&Struct]) -> Result<bool> {
    let mut links = 0;
    let mut possible_splits = 0;
    for root in roots {
        for nav in block(root, "pathfinding_data")? {
            links += block(nav, "links")?.len();
            if !block(nav, "doors")?.is_empty() {
                // Each binding consumes a unique hint, even when several
                // links share the same scenario machine.
                possible_splits += block(nav, "pathfinding_hints")?.len();
            }
        }
    }
    if links > NONE as usize {
        return Ok(true);
    }
    if links + possible_splits <= NONE as usize {
        return Ok(false);
    }
    for root in roots {
        for nav in block(root, "pathfinding_data")? {
            if block(nav, "doors")?.is_empty() {
                continue;
            }
            let hints = block(nav, "pathfinding_hints")?;
            for l in block(nav, "links")? {
                let hi = optional(int(l, "hint_index")? as u16, hints.len(), 0)?;
                if hi != NONE
                    && int(&hints[hi as usize], "hint_type")? == 10
                    && int(l, "left_sector")? as u16 != NONE
                    && int(l, "right_sector")? as u16 != NONE
                {
                    links += 1;
                }
            }
        }
    }
    Ok(links > NONE as usize)
}

fn append(
    pf: &mut PathfindingData,
    nav: &Struct,
    owner: &Member,
    projection: &components::Projection,
    rails: &mut jumps::Rails,
    machine_count: usize,
    doors: &mut Vec<DoorLink>,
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
        ("sectors", projection.sectors.len + pf.sectors.len()),
        ("links", projection.links.len + pf.links.len()),
        ("vertices", vertices.len() + pf.vertices.len()),
        ("hints", hints.len()),
    ] {
        if count > NONE as usize {
            return Err(invalid(format!("zone navigation has {count} {name}")));
        }
    }
    if !block(nav, "giant_pathfinding_data")?.is_empty() {
        return Err(invalid("unsupported navigation giant_pathfinding_data"));
    }
    match detached::read(nav) {
        // The ordinary nodes, sectors and links survive. H2 has no
        // independent start reference for this extra projection.
        Ok(Some(root)) => {
            projection.reference(root.0, pf)?;
            *lost.entry(detached::UNBOUND.into()).or_default() += 1;
        }
        Ok(None) => {}
        // Nothing starts from it either way, so one of another shape is no
        // reason to leave out the level's own ground.
        Err(why) => *lost.entry(format!("{} ({why})", detached::UNBOUND)).or_default() += 1,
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
    let sector = |s: u16| projection.sectors.rebase(s.into(), ns);
    let vertex = |v: u16| index(v.into(), vertices.len(), nv);
    let link = |l: u32| projection.links.rebase(l, nl);
    let mut bindings = door_hints(block(nav, "doors")?, hints, machine_count)?;
    let seams = rails.read(nav, ns, nv)?;
    let mut mobile = mobile_jumps(hints, sectors, vertices.len(), &seams)?;
    let omitted = mobile.iter().filter(|&&v| v).count();
    if omitted > 0 {
        *lost
            .entry("navigation jumps on mobile sectors".into())
            .or_default() += omitted;
    }
    for (skip, seam) in mobile.iter_mut().zip(seams) {
        *skip |= seam;
    }
    for (skip, row) in mobile.iter_mut().zip(hints) {
        // Climbs, vaults, mounts, floors that break and rails.
        if matches!(int(row, "hint_type")?, 2 | 3 | 4 | 7 | 8) && !std::mem::replace(skip, true) {
            *lost.entry("navigation hints of a kind left out".into()).or_default() += 1;
        }
    }
    let ids = Hints::read(hints, pf.hints.len(), &mobile)?;
    for (i, h) in hints.iter().enumerate() {
        if ids.map[i] == NONE {
            continue;
        }
        let kind = int(h, "hint_type")?;
        pf.hints.push(hint(
            kind as u16,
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
        ).map_err(|e| invalid(format!("hint {i} of kind {kind}: {e}")))?);
    }
    for (r, target) in refs.iter().zip(&owner.surfaces) {
        let value = projection.reference(int(r, "node_ref_or_sector_ref")? as u32, pf)?;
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
        .enumerate()
        .filter(|(i, _)| projection.nodes.kept(*i))
        .map(|(_, n)| {
            Ok(Bsp2dNode {
                plane: floats(n, "plane")?,
                positive: projection.reference(int(n, "left_child")? as u32, pf)?,
                negative: projection.reference(int(n, "right_child")? as u32, pf)?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    pf.bsp2d_nodes.extend(rows);
    for (i, s) in sectors.iter().enumerate() {
        if !projection.sectors.kept(i) {
            continue;
        }
        if bindings.contains_key(&(int(s, "hint_index")? as u16)) {
            return Err(invalid("navigation door on a sector"));
        }
        pf.sectors.push(Sector {
            flags: int(s, "path_finding_sector_flags")? as u16,
            first_link: match int(s, "first_link")? {
                -1 => NONE.into(),
                i => link(i as u32)?.into(),
            },
            hint: ids.chain(int(s, "hint_index")? as u16)?,
        });
    }
    for (i, l) in links.iter().enumerate() {
        if !projection.links.kept(i) {
            continue;
        }
        let hi = optional(int(l, "hint_index")? as u16, hints.len(), 0)?;
        let hint = if hi == NONE {
            NONE
        } else {
            let kind = int(&hints[hi as usize], "hint_type")?;
            match kind {
                0 | 9 => {}
                10 => {
                    if int(l, "link_flags")? as u16 & SEAM != 0 {
                        check_seam_door(l, i, block(nav, "seams")?)?;
                    }
                    let machine = bindings
                        .remove(&hi)
                        .ok_or_else(|| invalid("duplicate navigation door hint"))?;
                    doors.push(DoorLink {
                        bsp: owner.source.bsp_index,
                        source_link: i as u16,
                        machine,
                        link: link(i as u32)?,
                        other: None,
                    });
                }
                _ if ids.map[hi as usize] == NONE => {}
                _ => return Err(invalid("unexpected navigation link hint")),
            }
            ids.map[hi as usize]
        };
        pf.links.push(Link {
            vertex1: vertex(int(l, "vertex_1")? as u16)?,
            vertex2: vertex(int(l, "vertex_2")? as u16)?,
            flags: int(l, "link_flags")? as u16 & !SEAM,
            hint,
            forward_link: projection
                .links
                .optional(int(l, "forward_link")? as u16, nl)?,
            reverse_link: projection
                .links
                .optional(int(l, "reverse_link")? as u16, nl)?,
            left_sector: projection
                .sectors
                .optional(int(l, "left_sector")? as u16, ns)?,
            right_sector: projection
                .sectors
                .optional(int(l, "right_sector")? as u16, ns)?,
        });
    }
    if !bindings.is_empty() {
        return Err(invalid("unbound navigation door hint"));
    }
    for v in vertices {
        pf.vertices.push(floats(v, "point")?);
    }
    Ok(())
}

/// Gives each sector with no outline one of no size that nobody stands on.
/// The Storm and The Ark each have such a sector, and a tree that leads to
/// it. Halo 2 walks a sector's links until it is round.
fn close_rings(pf: &mut PathfindingData) -> Result<()> {
    for (i, s) in pf.sectors.iter_mut().enumerate() {
        if s.first_link != u32::from(NONE) {
            continue;
        }
        let first = pf.links.len();
        s.flags = 0;
        s.first_link = index(0, 1, first)?.into();
        for next in [first + 1, first + 2, first] {
            pf.links.push(Link {
                vertex1: 0,
                vertex2: 0,
                flags: 0,
                hint: NONE,
                forward_link: index(0, 1, next)?,
                reverse_link: NONE,
                left_sector: i as u16,
                right_sector: NONE,
            });
        }
    }
    Ok(())
}

type Edge = (usize, usize);

// Sierra 117 BSP 0 link 1357 and Halo BSP 2 link 121 name the empty
// side (-1) of a boundary. Only a single occupied side is unambiguous.
// An absent sector never supplies a new crossing: weld still checks both
// sector rings and the orientation of both endpoints.
fn seam_sector_matches(sector: i64, left: i64, right: i64) -> bool {
    match sector {
        -1 => matches!((left, right), (-1, 0..) | (0.., -1)),
        0.. => sector == left || sector == right,
        _ => false,
    }
}

// Both members must name the same seam slot from the link's own hint
// and from the seam's table. A seam on an inactive member stays closed.
fn edge_map(
    root: &Struct,
    nav: &Struct,
    base: usize,
    retained: &components::Rows,
) -> Result<BTreeMap<Edge, u16>> {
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
        let sector = int(h, "hint_data_2")?;
        if ids.get(key.0).is_none()
            || int(mapping, "link_index")? != i as i64
            || int(link, "link_flags")? as u16 & SEAM == 0
            || !seam_sector_matches(
                sector,
                int(link, "left_sector")?,
                int(link, "right_sector")?,
            )
            || int(h, "hint_data_3")? != 0
            || edges
                .insert(key, retained.rebase(i as u32, base)?)
                .is_some()
        {
            return Err(invalid("navigation seam does not agree with link"));
        }
    }
    Ok(edges)
}

// Orient a boundary so its sector is on the left. The authoring tools
// use either winding, including both right-handed edges on Tsavo Highway.
fn boundary(mut l: Link) -> Option<Link> {
    match (l.left_sector, l.right_sector) {
        (NONE, NONE) => None,
        (_, NONE) => Some(l),
        (NONE, _) => {
            std::mem::swap(&mut l.left_sector, &mut l.right_sector);
            std::mem::swap(&mut l.forward_link, &mut l.reverse_link);
            std::mem::swap(&mut l.vertex1, &mut l.vertex2);
            // Start and end corner flags follow their vertex.
            l.flags = (l.flags & !(3 << 10))
                | ((l.flags & (1 << 10)) << 1)
                | ((l.flags & (1 << 11)) >> 1);
            Some(l)
        }
        _ => None,
    }
}

// An endpoint may be shared by several member pairs. Union only indices
// whose authored coordinates are identical, choosing the earliest index.
fn representative(parent: &[u16], mut v: u16) -> u16 {
    while parent[v as usize] != v {
        v = parent[v as usize];
    }
    v
}

// Collapse only a reversed pair with one free side on each ring. Unify
// their vertex IDs too: the corner walk compares indices, not coordinates.
fn weld(pf: &mut PathfindingData, pairs: &[(u16, u16)], doors: &mut [DoorLink]) -> Result<usize> {
    let mut vertex: Vec<_> = (0..pf.vertices.len() as u16).collect();
    let mut alias: Vec<_> = (0..pf.links.len() as u16).collect();
    let mut count = 0;
    for &(i, j) in pairs {
        let (Some(mut a), Some(b)) = (
            boundary(pf.links[i as usize]),
            boundary(pf.links[j as usize]),
        ) else {
            continue;
        };
        let point = |v: u16| pf.vertices[v as usize];
        if point(a.vertex1) != point(b.vertex2) || point(a.vertex2) != point(b.vertex1) {
            continue;
        }
        for (from, to) in [(b.vertex2, a.vertex1), (b.vertex1, a.vertex2)] {
            let first = representative(&vertex, from);
            let second = representative(&vertex, to);
            vertex[first.max(second) as usize] = first.min(second);
        }
        a.right_sector = b.left_sector;
        a.reverse_link = b.forward_link;
        a.flags &= b.flags;
        pf.links[i as usize] = a;
        alias[j as usize] = i;
        count += 1;
    }
    // Every duplicate points into an earlier member. With three members
    // its retained partner may itself have shifted during compaction.
    let mut kept = Vec::with_capacity(pf.links.len() - count);
    for (i, &l) in pf.links.iter().enumerate() {
        let original = alias[i] as usize;
        if original == i {
            alias[i] = kept.len() as u16;
            kept.push(l);
        } else if original < i {
            alias[i] = alias[original];
        } else {
            return Err(invalid("navigation seam member order"));
        }
    }
    let link = |i: u16| if i == NONE { NONE } else { alias[i as usize] };
    for s in &mut pf.sectors {
        s.first_link = link(s.first_link as u16).into();
    }
    for l in &mut kept {
        l.forward_link = link(l.forward_link);
        l.reverse_link = link(l.reverse_link);
        l.vertex1 = representative(&vertex, l.vertex1);
        l.vertex2 = representative(&vertex, l.vertex2);
    }
    for h in &mut pf.hints {
        if h[0..2] == [0, 0] {
            let i = u16::from_le_bytes([h[4], h[5]]);
            h[4..6].copy_from_slice(&link(i).to_le_bytes());
        }
    }
    for door in doors {
        door.link = link(door.link);
    }
    pf.links = kept;
    Ok(count)
}

pub(super) fn convert(
    roots: &[&Struct],
    owners: &mut [Member],
    full: Option<&[bool]>,
    machine_count: usize,
    checksum: u32,
    lost: &mut BTreeMap<String, usize>,
    open: &[usize],
) -> Result<(Option<PathfindingData>, Vec<DoorLink>)> {
    if roots.is_empty()
        || roots.len() != owners.len()
        || full.is_some_and(|mask| mask.len() != roots.len())
    {
        return Err(invalid("navigation member count mismatch"));
    }
    let rows = roots
        .iter()
        .map(|root| block(root, "pathfinding_data"))
        .collect::<Result<Vec<_>>>()?;
    for owner in owners.iter_mut() {
        owner.sectors = None;
    }
    if rows.iter().all(|r| r.is_empty()) {
        return Ok((None, Vec::new()));
    }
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
    let mut doors = Vec::new();
    let mut slots: BTreeMap<Edge, Vec<(&Struct, u16)>> = BTreeMap::new();
    let mut ends = 0;
    let mut rails = jumps::Rails::default();
    for (i, ((root, row), owner)) in roots.iter().zip(rows).zip(owners.iter_mut()).enumerate() {
        let [nav] = row else {
            return Err(invalid("zone requires one navigation graph per member"));
        };
        let base = pf.links.len();
        let start = pf.sectors.len();
        let whole = full.is_none_or(|mask| mask[i]);
        let projection = components::Projection::read(nav, whole)?;
        append(
            &mut pf,
            nav,
            owner,
            &projection,
            &mut rails,
            machine_count,
            &mut doors,
            lost,
        )?;
        // Welding and door splits renumber links only. Sector indices are final.
        owner.sectors = whole.then_some(start..pf.sectors.len());
        let ids = block(root, "seam_identifiers")?;
        for (key, link) in edge_map(root, nav, base, &projection.links)? {
            slots.entry(key).or_default().push((&ids[key.0], link));
            ends += 1;
        }
    }
    let mut pairs = Vec::new();
    for slot in slots.values() {
        match slot.as_slice() {
            [_] => continue, // The other side is inactive.
            &[(left, a), (right, b)] => {
                if left.bytes("id").is_none()
                    || left.bytes("id") != right.bytes("id")
                    || block(left, "cluster_mapping")?.is_empty()
                    || block(right, "cluster_mapping")?.is_empty()
                {
                    return Err(invalid("navigation seam does not match geometry"));
                }
                pairs.push((a, b));
            }
            _ => return Err(invalid("ambiguous navigation seam slot")),
        }
    }
    let absent = rails.join(&mut pf)?;
    if absent > 0 {
        lost.insert("navigation jump seam ends left closed".into(), absent);
    }
    let joined = weld(&mut pf, &pairs, &mut doors)?;
    let closed = close_doors(&mut pf, &mut doors, open)?;
    if closed > 0 {
        lost.insert("navigation door crossings left closed".into(), closed);
    }
    let omitted = ends - 2 * joined;
    if omitted > 0 {
        lost.insert("navigation seam ends left closed".into(), omitted);
    }
    close_rings(&mut pf)?;
    let expected = owners
        .iter()
        .flat_map(|m| m.surfaces.iter().flatten())
        .count();
    if let Some(e) = pf.validate(Some(expected)).first() {
        return Err(invalid(format!("zone navigation: {e}")));
    }
    Ok((Some(pf), doors))
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn pair() -> PathfindingData {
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
    fn absent_seam_sector_requires_one_occupied_side() {
        assert!(seam_sector_matches(-1, -1, 1903));
        assert!(seam_sector_matches(-1, 19, -1));
        assert!(seam_sector_matches(19, 19, -1));
        assert!(!seam_sector_matches(-1, -1, -1));
        assert!(!seam_sector_matches(-1, 19, 20));
        assert!(!seam_sector_matches(-2, 19, -1));
        assert!(!seam_sector_matches(20, 19, -1));
    }

    #[test]
    fn paired_edges_share_both_rings_and_preserve_corner_identity() {
        let mut pf = pair();
        let mut h = [0; 20];
        h[4..8].copy_from_slice(&5u32.to_le_bytes());
        pf.hints.push(h);
        assert_eq!(weld(&mut pf, &[(0, 3)], &mut []).unwrap(), 1);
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
            assert_eq!(weld(&mut pf, &[(0, 3)], &mut []).unwrap(), 0);
            assert_eq!(pf, original);
        }
    }

    #[test]
    fn three_members_keep_ring_and_hint_indices_after_two_welds() {
        let mut pf = pair();
        // Member two shares link 4 with member three. Link 3 disappears
        // during the first weld, so the second shared index must shift too.
        pf.sectors.push(Sector {
            flags: 25,
            hint: NONE,
            first_link: 6,
        });
        pf.refs.push(Ref::sector(2));
        pf.vertices
            .extend([[0., -1., 0.], [0., 0., 0.], [-1., 0., 0.]]);
        for i in 6..9 {
            let next = if i == 8 { 6 } else { i + 1 };
            pf.links.push(Link {
                vertex1: i,
                vertex2: next,
                flags: 1,
                hint: NONE,
                forward_link: next,
                reverse_link: NONE,
                left_sector: 2,
                right_sector: NONE,
            });
        }
        // Turn both boundaries of the first pair to the right-hand winding.
        for i in [0, 3] {
            let l = &mut pf.links[i];
            std::mem::swap(&mut l.vertex1, &mut l.vertex2);
            std::mem::swap(&mut l.left_sector, &mut l.right_sector);
            std::mem::swap(&mut l.forward_link, &mut l.reverse_link);
        }
        let mut intersection = [0; 20];
        intersection[4..8].copy_from_slice(&6_u32.to_le_bytes());
        pf.hints.push(intersection);
        assert_eq!(weld(&mut pf, &[(0, 3), (4, 6)], &mut []).unwrap(), 2);
        assert_eq!(pf.sector_ring(0).unwrap(), [0, 1, 2]);
        assert_eq!(pf.sector_ring(1).unwrap(), [0, 3, 4]);
        assert_eq!(pf.sector_ring(2).unwrap(), [3, 5, 6]);
        assert_eq!(pf.sector_polygon(2).unwrap(), [5, 0, 8]);
        assert_eq!(pf.hints[0][4], 3);
        assert!(pf.validate(Some(3)).is_empty());
    }

    fn door(link: u16) -> DoorLink {
        DoorLink {
            bsp: 0,
            source_link: link,
            machine: 4,
            link,
            other: None,
        }
    }

    #[test]
    fn closed_door_preserves_both_rings_and_remaps_a_later_boundary() {
        let mut pf = pair();
        let mut doors = [door(4)];
        assert_eq!(weld(&mut pf, &[(0, 3)], &mut doors).unwrap(), 1);
        assert_eq!((doors[0].source_link, doors[0].link), (4, 3));
        let polygons = [0, 1].map(|s| pf.sector_polygon(s).unwrap());
        let mut doors = [door(0), doors[0]];
        assert_eq!(close_doors(&mut pf, &mut doors, &[4]).unwrap(), 0);
        assert_eq!(pf.sector_ring(1).unwrap(), [0, 3, 4]);
        assert!(doors.iter().all(|d| d.other.is_none()));
        assert_eq!(close_doors(&mut pf, &mut doors, &[]).unwrap(), 1);
        assert_eq!(doors[0].other, Some(5));
        assert_eq!(doors[1].other, None);
        assert_eq!(pf.links[0].right_sector, NONE);
        assert_eq!(pf.links[5].left_sector, NONE);
        assert_eq!(pf.sector_ring(0).unwrap(), [0, 1, 2]);
        assert_eq!(pf.sector_ring(1).unwrap(), [5, 3, 4]);
        assert_eq!(polygons, [0, 1].map(|s| pf.sector_polygon(s).unwrap()));
        assert!(pf.validate(Some(2)).is_empty());
    }

    fn row(name: &str, data: &[i64]) -> Struct {
        use h3_map::def::{Kind, StructDef};
        use h3_map::{FourCc, Value};
        fn child(d: &'static StructDef, name: &str) -> &'static StructDef {
            match &d.fields[d.index(name).unwrap()].kind {
                Kind::Block(row) => row,
                _ => panic!("missing block {name}"),
            }
        }
        let def = h3_map::def::group(FourCc::new("sbsp").unwrap()).unwrap();
        let nav = child(&def.root, "pathfinding_data");
        Struct {
            def: child(nav, name),
            values: data.iter().copied().map(Value::Int).collect(),
        }
    }

    #[test]
    fn a_sector_with_no_outline_gets_one_nobody_stands_on() {
        let mut pf = pair();
        let links = pf.links.len();
        pf.sectors.push(Sector { flags: 25, hint: NONE, first_link: NONE.into() });
        assert!(pf.sector_ring(2).is_none());
        close_rings(&mut pf).unwrap();
        assert_eq!(pf.sector_ring(2).unwrap(), [links, links + 1, links + 2]);
        assert_eq!(pf.sectors[2].flags, 0);
        assert_eq!(pf.sectors[0].first_link, 0, "one with an outline keeps it");
    }

    #[test]
    fn mobile_jump_omission_requires_mobile_endpoints_and_keeps_the_chain() {
        let hints = [
            row(
                "pathfinding_hints",
                &[1, 1, 0x10000, 0x30002, 0x10000, 0x2ffff],
            ),
            row("pathfinding_hints", &[6, -1, 0x10000, 0x30002, 0x20000, -1]),
        ];
        let mut sectors = [
            row("sectors", &[1, 0, 0]),
            row("sectors", &[5, -1, 0]),
            row("sectors", &[1, -1, 0]),
        ];
        let mobile = mobile_jumps(&hints, &sectors, 4, &[false; 2]).unwrap();
        assert_eq!(mobile, [true, false]);
        let ids = Hints::read(&hints, 7, &mobile).unwrap();
        assert_eq!(ids.chain(0).unwrap(), 7);
        let floor = [row("pathfinding_hints", &[7, 1, 0, 0, 0, 0]), row("pathfinding_hints", &[6, -1, 0x10000, 0x30002, 0x20000, -1])];
        assert!(Hints::read(&floor, 7, &[false; 2]).is_err());
        assert_eq!(Hints::read(&floor, 7, &[true, false]).unwrap().chain(0).unwrap(), 7);
        assert!(mobile_jumps(&hints, &sectors, 3, &[false; 2]).is_err());
        sectors[1] = row("sectors", &[1, -1, 0]);
        assert!(mobile_jumps(&hints, &sectors, 4, &[false; 2]).is_err());
    }

    #[test]
    fn seam_doors_must_be_unmapped_boundaries() {
        use h3_map::tag::{Block, Value};
        let link = |left, right| row("links", &[0, 1, SEAM as i64, 0, -1, -1, left, right]);
        assert!(check_seam_door(&link(-1, 3), 7, &[]).is_ok());
        assert!(check_seam_door(&link(3, -1), 7, &[]).is_ok());
        assert!(check_seam_door(&link(2, 3), 7, &[]).is_err());
        assert!(check_seam_door(&link(-1, -1), 7, &[]).is_err());

        let mut seam = row("seams", &[]);
        let h3_map::def::Kind::Block(def) = &seam.def.fields[0].kind else {
            panic!()
        };
        let mapping = Struct {
            def,
            values: vec![Value::Int(7)],
        };
        seam.values.push(Value::Block(Block {
            addr: 0,
            extra: 0,
            elements: vec![mapping],
        }));
        assert!(check_seam_door(&link(3, -1), 7, std::slice::from_ref(&seam)).is_err());
        assert!(check_seam_door(&link(3, -1), 8, &[seam]).is_ok());
    }

    #[test]
    fn door_hints_require_the_matching_source_machine_and_terminal_operands() {
        let doors = [row("doors", &[4, 0])];
        let valid = [row("pathfinding_hints", &[10, -1, 0, 4, 0, 0])];
        assert_eq!(door_hints(&doors, &valid, 5).unwrap()[&0], 4);
        assert!(door_hints(&doors, &valid, 4).is_err());
        assert!(door_hints(&[], &valid, 5).is_err());
        assert!(door_hints(&doors, &[], 5).is_err());
        for data in [
            [10, 0, 0, 4, 0, 0],
            [10, -1, 1, 4, 0, 0],
            [10, -1, 0, 3, 0, 0],
            [10, -1, 0, 4, 0, 1],
        ] {
            assert!(door_hints(&doors, &[row("pathfinding_hints", &data)], 5).is_err());
        }
    }

    fn graph_fixture<R: std::io::Read + std::io::Seek>(
        map: &mut h3_map::H3Map<R>,
        mission: &h3_map::campaign::Mission,
        index: usize,
    ) -> (Vec<Struct>, Vec<Member>, usize, usize, usize) {
        let mut owners = Vec::new();
        let mut roots = Vec::new();
        let (mut offset, mut placements, mut links) = (0, 0, 0);
        for source in mission.zone_members(index).unwrap() {
            let bsp = map.read_typed(source.bsp).unwrap().root;
            let nav = &block(&bsp, "pathfinding_data").unwrap()[0];
            let end = offset + block(nav, "bsp2d_refs").unwrap().len();
            let next = placements + mission.bsps[source.bsp_index].instances as usize;
            links += block(nav, "links").unwrap().len();
            owners.push(Member {
                sectors: None,
                source,
                checksum: int(nav, "structure_checksum").unwrap() as u32,
                placements: placements..next,
                clusters: 0..0,
                materials: 0..0,
                surfaces: (offset..end)
                    .map(|i| Some(u16::try_from(i).unwrap()))
                    .collect(),
            });
            offset = end;
            placements = next;
            roots.push(bsp);
        }
        let machines = block(&mission.scenario.root, "machines").unwrap().len();
        (roots, owners, machines, offset, links)
    }

    #[test]
    #[ignore = "reads the first tower navigation from the Halo 3 disc ($H3_ISO)"]
    fn disc_citadel_auxiliary_navigation_survives_the_tower_join() {
        use h3_map::{Value, campaign, disc};
        use std::collections::BTreeSet;
        let Some(path) = crate::tests::iso_path() else {
            return;
        };
        let open = || std::fs::File::open(&path).map(std::io::BufReader::new);
        let inventory = campaign::inventory(open().unwrap()).unwrap();
        let stem = "100_citadel";
        let entry = inventory.iter().find(|m| m.info.scenario == stem).unwrap();
        let mut set = disc::open_set(open, stem).unwrap();
        let mission = campaign::read_mission(&mut set.main, entry).unwrap();
        let (source, mut owners, machines, surfaces, _) = graph_fixture(&mut set.main, &mission, 4);
        assert_eq!(owners[3].source.bsp_index, 9);
        let nav = &block(&source[3], "pathfinding_data").unwrap()[0];
        assert_eq!(detached::read(nav).unwrap(), Some(Ref::node(27)));
        let partial = components::Projection::read(nav, false).unwrap();
        assert!((0..28).all(|i| partial.nodes.kept(i)));
        assert!((4283..4289).all(|i| partial.sectors.kept(i)));

        let roots = source.iter().collect::<Vec<_>>();
        let mut lost = BTreeMap::new();
        let (pf, _) = convert(&roots, &mut owners, None, machines, 0, &mut lost, &[]).unwrap();
        let pf = pf.unwrap();
        assert_eq!(lost[detached::UNBOUND], 1);
        assert_eq!(pf.sectors.len(), 6235);
        assert_eq!(pf.refs.len(), surfaces);
        assert!(pf.validate(Some(surfaces)).is_empty());

        // Every node and leaf survives reindexing. No collision lookup
        // is redirected to this otherwise unbound projection.
        let base = pf.bsp2d_nodes.len() as u32 - 12_441;
        let mut work = vec![Ref::node(base + 27)];
        let mut seen = BTreeSet::new();
        while let Some(r) = work.pop() {
            if r == Ref::NONE || !seen.insert(r.0) {
                continue;
            }
            if let RefTarget::Node(i) = r.target() {
                let n = pf.bsp2d_nodes[i as usize];
                work.extend([n.positive, n.negative]);
            }
        }
        assert_eq!(seen.len(), 34);
        assert!((6229..6235).all(|i| seen.contains(&i)));
        assert!(pf.refs.iter().all(|r| !seen.contains(&r.0)));

        fn rows<'a>(nav: &'a mut Struct, name: &str) -> &'a mut [Struct] {
            let index = nav.def.index(name).unwrap();
            let Value::Block(b) = &mut nav.values[index] else {
                panic!("expected navigation block")
            };
            &mut b.elements
        }
        // Reject a corrupt root, an incoming terrain reference into the
        // tree, a cycle, an external first link and a sector with a hint.
        let first = int(&block(nav, "sectors").unwrap()[0], "first_link").unwrap();
        for (name, i, field, value) in [
            ("auxiliary_bsp2d_refs", 0, "node_ref_or_sector_ref", -1),
            ("bsp2d_refs", 0, "node_ref_or_sector_ref", i32::MIN as i64),
            ("bsp2d_nodes", 27, "left_child", i32::MIN as i64 + 27),
            ("sectors", 4283, "first_link", first),
            ("sectors", 4283, "hint_index", 0),
        ] {
            let mut bad = nav.clone();
            let row = &mut rows(&mut bad, name)[i];
            row.values[row.def.index(field).unwrap()] = Value::Int(value);
            assert!(detached::read(&bad).is_err(), "{name}[{i}].{field}");
        }
    }

    #[test]
    #[ignore = "reads the Workertown/Warehouse graph from the Halo 3 disc ($H3_ISO)"]
    fn disc_workertown_corridor() {
        use h3_map::{campaign, disc};
        let Some(path) = crate::tests::iso_path() else {
            return;
        };
        let open = || std::fs::File::open(&path).map(std::io::BufReader::new);
        let inventory = campaign::inventory(open().unwrap()).unwrap();
        let entry = inventory.iter().find(|m| m.info.map_id == 3050).unwrap();
        let mut set = disc::open_set(open, &entry.info.scenario).unwrap();
        let mission = campaign::read_mission(&mut set.main, entry).unwrap();
        let (source, mut owners, machines, _, _) = graph_fixture(&mut set.main, &mission, 1);
        let roots = source.iter().collect::<Vec<_>>();
        let open = super::super::open_crossings(&set.main, &mission, 1, 1);
        assert_eq!(open, [0, 1, 11]);
        assert!(super::super::open_crossings(&set.main, &mission, 2, 1).is_empty());
        let (graph, doors) = convert(
            &roots, &mut owners, None, machines, 0, &mut BTreeMap::new(), &open,
        ).unwrap();
        assert_eq!(owners[1].sectors, Some(5322..6889));
        let graph = graph.unwrap();
        assert!(doors.iter().any(|d| !open.contains(&d.machine) && d.other.is_some()));
        assert!(doors.iter().all(|d| !open.contains(&d.machine) || d.other.is_none()));

        // The Workertown side of the seam reaches all 13 firing positions
        // in Warehouse area 2 without invoking a jump or climbing hint.
        let mut seen = vec![false; graph.sectors.len()];
        let mut pending = vec![2usize];
        while let Some(sector) = pending.pop() {
            if std::mem::replace(&mut seen[sector], true) {
                continue;
            }
            for i in graph.sector_ring(sector).unwrap() {
                let link = graph.links[i];
                for neighbor in [link.left_sector, link.right_sector] {
                    if neighbor != NONE && !seen[neighbor as usize] {
                        pending.push(neighbor as usize);
                    }
                }
            }
        }
        let zone = &block(&mission.scenario.root, "zones").unwrap()[2];
        let mut count = 0;
        for p in block(zone, "firing_positions").unwrap() {
            if int(p, "area_index").unwrap() == 2 {
                assert!(seen[5322 + int(p, "sector_index").unwrap() as usize]);
                count += 1;
            }
        }
        assert_eq!(count, 13);
    }

    // Keep every source surface in this test, even those omitted by the
    // collision partition. Every projected row must address a retained
    // sector or a complete 2D subtree in both directions.
    #[test]
    #[ignore = "reads Tsavo and Floodgate graphs from the Halo 3 disc ($H3_ISO)"]
    fn disc_partitioned_campaign_graphs() {
        use h3_map::{campaign, disc};
        let Some(path) = crate::tests::iso_path() else {
            return;
        };
        let open = || std::fs::File::open(&path).map(std::io::BufReader::new);
        let inventory = campaign::inventory(open().unwrap()).unwrap();
        for (stem, zone, expected, splits) in [
            (
                "030_outskirts",
                "de",
                [(15_401, 56_625), (17_382, 64_394)],
                0,
            ),
            (
                "050_floodvoi",
                "set_flood_ship",
                [(17_347, 64_360), (14_427, 54_124)],
                40,
            ),
        ] {
            let entry = inventory.iter().find(|m| m.info.scenario == stem).unwrap();
            let mut set = disc::open_set(open, stem).unwrap();
            let mission = campaign::read_mission(&mut set.main, entry).unwrap();
            let index = mission.zones.iter().position(|z| z.name == zone).unwrap();
            let (source, mut owners, machines, surfaces, links) =
                graph_fixture(&mut set.main, &mission, index);
            let roots = source.iter().collect::<Vec<_>>();
            assert!(links > NONE as usize && needs_partition(&roots).unwrap());
            let mut bindings = None;
            for (home, counts) in expected.into_iter().enumerate() {
                // The detached third BSP of Floodgate is always resident.
                let full: Vec<_> = (0..owners.len()).map(|i| i == home || i >= 2).collect();
                let (pf, doors) = convert(
                    &roots,
                    &mut owners,
                    Some(&full),
                    machines,
                    0,
                    &mut BTreeMap::new(),
                    &[],
                )
                .unwrap();
                let pf = pf.unwrap();
                for (i, m) in owners.iter().enumerate() {
                    assert_eq!(m.sectors.is_some(), full[i]);
                    if let Some(span) = &m.sectors {
                        let nav = &block(roots[i], "pathfinding_data").unwrap()[0];
                        assert_eq!(span.len(), block(nav, "sectors").unwrap().len());
                        assert!(span.end <= pf.sectors.len());
                    }
                }
                assert_eq!(
                    (pf.sectors.len(), pf.links.len()),
                    counts,
                    "{stem} slot {home}"
                );
                assert_eq!(pf.refs.len(), surfaces);
                assert_eq!(doors.iter().filter(|d| d.other.is_some()).count(), splits);
                let source_ids: Vec<_> = doors
                    .iter()
                    .map(|d| (d.bsp, d.source_link, d.machine))
                    .collect();
                assert_eq!(
                    bindings.get_or_insert_with(|| source_ids.clone()),
                    &source_ids
                );
                assert!(pf.validate(Some(surfaces)).is_empty());
            }
        }
    }

    // Exercise the retail graph independently of render conversion, seam
    // face removal or script lowering. Preserve the source surface order.
    #[test]
    #[ignore = "reads all post-Sierra opening graphs from the Halo 3 disc ($H3_ISO)"]
    fn disc_campaign_opening_graphs() {
        use h3_map::{campaign, disc};
        let Some(path) = crate::tests::iso_path() else {
            return;
        };
        let open = || std::fs::File::open(&path).map(std::io::BufReader::new);
        let inventory = campaign::inventory(open().unwrap()).unwrap();
        let mut failures = Vec::new();
        for (stem, zone, expected_welds, mobile) in [
            ("020_base", "020_06_00_cinematic", 7, 5),
            ("030_outskirts", "ab", 1, 0),
            ("040_voi", "intro", 0, 0),
            ("040_voi", "intro_faa", 1, 0),
            ("050_floodvoi", "set_workertown", 0, 0),
            ("070_waste", "070_000", 0, 5),
            ("100_citadel", "set_beach_cin", 30, 0),
            ("110_hc", "set_intro_halls", 0, 0),
            ("120_halo", "120_00_01_02", 11, 0),
        ] {
            let entry = inventory.iter().find(|m| m.info.scenario == stem).unwrap();
            let mut set = disc::open_set(open, stem).unwrap();
            let mission = campaign::read_mission(&mut set.main, entry).unwrap();
            let index = mission.zones.iter().position(|z| z.name == zone).unwrap();
            let (roots, mut owners, machines, offset, links) =
                graph_fixture(&mut set.main, &mission, index);
            let mut lost = BTreeMap::new();
            match convert(
                &roots.iter().collect::<Vec<_>>(),
                &mut owners,
                None,
                machines,
                0,
                &mut lost,
                &[],
            ) {
                Ok((Some(pf), doors)) => {
                    let split = doors.iter().filter(|d| d.other.is_some()).count();
                    let omitted = lost
                        .get("navigation jumps on mobile sectors")
                        .copied()
                        .unwrap_or_default();
                    eprintln!(
                        "{stem} sectors={} links={} bindings={} splits={split} mobile={omitted}",
                        pf.sectors.len(),
                        pf.links.len(),
                        doors.len()
                    );
                    assert_eq!(pf.links.len(), links + split - expected_welds, "{stem}");
                    assert_eq!(omitted, mobile, "{stem}");
                    assert_eq!(pf.refs.len(), offset, "{stem}");
                    if zone == "intro_faa" {
                        // The Factory Arm door follows a different, mapped
                        // seam. Joining the latter compacts link indices.
                        let d = doors
                            .iter()
                            .find(|d| d.bsp == 1 && d.source_link == 3740)
                            .unwrap();
                        assert_eq!((d.machine, d.other), (43, None));
                        let boundary = pf.links[d.link as usize];
                        assert_eq!(
                            (boundary.left_sector, boundary.right_sector),
                            (NONE, 1836 + 1024)
                        );
                        assert_eq!((boundary.hint, boundary.flags & SEAM), (NONE, 0));
                        assert!(
                            pf.sector_ring(boundary.right_sector as usize)
                                .unwrap()
                                .contains(&usize::from(d.link))
                        );
                    }
                }
                Ok((None, _)) => failures.push(format!("{stem} has no graph")),
                Err(e) => failures.push(format!("{stem} {e}")),
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    #[ignore = "joins Tsavo Highway's opening on the Halo 3 disc ($H3_ISO)"]
    fn disc_tsavo_highway_door_crossings() {
        use h3_map::{campaign, disc};
        let Some(path) = crate::tests::iso_path() else {
            return;
        };
        let open = || std::fs::File::open(&path).map(std::io::BufReader::new);
        let entry = campaign::inventory(open().unwrap())
            .unwrap()
            .into_iter()
            .find(|m| m.info.scenario == "030_outskirts")
            .unwrap();
        let mut set = disc::open_set(open, &entry.info.scenario).unwrap();
        let mission = campaign::read_mission(&mut set.main, &entry).unwrap();
        let zone = mission.zones.iter().position(|z| z.name == "ab").unwrap();
        let prefix = h1_store::key::Game::Halo3.prefix();
        let members: [_; 2] =
            std::array::from_fn(|i| crate::structure::convert(&mut set, i, prefix).unwrap());
        let joined =
            crate::structure::zone::compose(&mut set.main, &mission, zone, prefix, members)
                .unwrap();
        let globals = crate::materials::globals(
            &crate::tests::halo2_globals(),
            &crate::materials::read_globals(&mut set.main).unwrap(),
        );
        joined.structure.to_store(&globals).unwrap();
        let pf = joined.structure.pathfinding.as_ref().unwrap();
        assert_eq!(joined.door_links.len(), 57);
        assert_eq!(
            joined.structure.left_out["navigation door crossings left closed"],
            28
        );
        assert_eq!(pf.sectors.len(), 851 + 2198);
        assert_eq!(pf.links.len(), 3635 + 7770 - 1 + 28);
        assert_eq!(
            pf.links
                .iter()
                .filter(|l| l.left_sector < 851 && (851..NONE).contains(&l.right_sector))
                .count(),
            1
        );
        assert!(
            pf.validate(Some(joined.structure.collision.surfaces.len()))
                .is_empty()
        );
        for d in joined.door_links {
            assert_eq!(d.bsp, 0);
            assert!((4..=7).contains(&d.machine));
            for i in [Some(d.link), d.other].into_iter().flatten() {
                let l = pf.links[i as usize];
                assert_eq!(l.hint, NONE);
                assert_ne!(l.left_sector == NONE, l.right_sector == NONE);
            }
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
            half(&remap(6, [0x10000, 0x30002, 0x47f00, u32::MAX]).unwrap()),
            [6, 7, 20, 21, 22, 23, 0x7f00, 14, NONE, NONE]
        );
        assert_eq!(
            half(&remap(5, [0x10000, 0x30002, 4, 0]).unwrap()),
            [5, 7, 10, 21, 22, 23, 4, 0, 0, 0]
        );
        assert!(remap(0, [6, 0, 0, 0]).is_err());
        assert!(remap(9, [0; 4]).is_err());
    }
}

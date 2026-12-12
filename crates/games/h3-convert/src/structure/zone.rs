//! Offline composition of an adjacent pair of campaign BSPs into the single
//! active structure used by H2's collision and visibility walks. The member
//! spans keep lighting and pathfinding indices tied to their source BSP.

mod collision;
mod navigation;
mod seam;
#[cfg(test)]
mod tests;

use std::io::{Read, Seek};
use std::ops::Range;

use h1_convert::clusters::MAX_PORTALS;
use h3_map::campaign::{Mission, ZoneMember};
use h3_map::{FourCc, H3Map};
use map::FourCC;
use tags::collision::Bsp;

use super::{Converted, Source, key};
use crate::{Result, invalid};

/// Zone-local indices for one source BSP. Page numbers, instance lighting
/// streams and definition mesh/compression indices stay member-local.
#[derive(Debug)]
pub struct Member {
    /// Source scenario, structure and lighting indices.
    pub source: ZoneMember,
    /// Original structure checksum from the matching lighting row.
    pub checksum: u32,
    /// Original clusters. All spill sections follow the source clusters.
    pub clusters: Range<usize>,
    /// Instanced geometry placements.
    pub placements: Range<usize>,
    /// Render materials including the source BSP's chart variants.
    pub materials: Range<usize>,
    /// Each original collision surface, absent for a joined seam face.
    pub surfaces: Vec<Option<u16>>,
}

/// Composed geometry and static navigation. Lightmap packs use the same
/// member maps before a campaign zone can be installed.
#[derive(Debug)]
pub struct Geometry {
    /// Both original members in scenario order.
    pub members: [Member; 2],
    /// A single structure with the two trees' open space and render sections.
    pub structure: Converted,
    /// Portal polygons created at the shared seam.
    pub seam_faces: usize,
}

/// Compose both members of a two-BSP zone from this scenario. Reject
/// partial selections and swapped inputs before assigning any new IDs.
pub fn compose<R: Read + Seek>(
    map: &mut H3Map<R>,
    mission: &Mission,
    zone: usize,
    prefix: &str,
    structures: [Converted; 2],
) -> Result<Geometry> {
    let members: [ZoneMember; 2] =
        mission
            .zone_members(zone)?
            .try_into()
            .map_err(|v: Vec<_>| {
                invalid(format!("zone {zone} has {} members, expected two", v.len()))
            })?;
    if map.singleton(FourCc::new("scnr").unwrap())? != mission.scenario.id {
        return Err(invalid("zone source scenario mismatch"));
    }
    for (member, c) in members.iter().zip(&structures) {
        let name = map
            .tag_name(member.bsp)
            .ok_or_else(|| invalid("unnamed zone BSP"))?;
        let src = &mission.bsps[member.bsp_index];
        if c.sbsp != key(prefix, FourCC(*b"sbsp"), name)
            || c.ltmp != key(prefix, FourCC(*b"ltmp"), name)
            || c.source_clusters != src.clusters as usize
            || c.placements.len() != src.instances as usize
        {
            return Err(invalid(format!(
                "zone {zone} member {} does not match {name}",
                member.bsp_index
            )));
        }
    }
    let left = map.read_typed(members[0].bsp)?;
    let right = map.read_typed(members[1].bsp)?;
    let seam = seam::read([&left.root, &right.root], [&structures[0], &structures[1]])?;
    let path = map
        .tag_name(mission.scenario.id)
        .ok_or_else(|| invalid("unnamed zone scenario"))?;
    let path = format!("{path}\\zone_{zone}");
    let mut geometry = combine(structures, members, seam)?;
    for (side, root) in [&left.root, &right.root].into_iter().enumerate() {
        // The source cluster lists only cover placements in their own
        // structure. Include instances on the other side within reach.
        let other = geometry.members[1 - side].placements.clone();
        let owner = &geometry.members[side];
        for (i, cluster) in super::block(root, "clusters")?.iter().enumerate() {
            let bounds = [
                super::floats(cluster, "bounds_x")?,
                super::floats(cluster, "bounds_y")?,
                super::floats(cluster, "bounds_z")?,
            ];
            cross_instances(
                &mut geometry.structure,
                owner.clusters.start + i,
                bounds,
                other.clone(),
            );
        }
    }
    geometry.structure.pathfinding = navigation::convert(
        [&left.root, &right.root],
        &geometry.members,
        geometry.structure.checksum,
        &mut geometry.structure.left_out,
    )?;
    geometry.structure.sbsp = key(prefix, FourCC(*b"sbsp"), &path);
    geometry.structure.ltmp = key(prefix, FourCC(*b"ltmp"), &path);
    Ok(geometry)
}

fn cross_instances(c: &mut Converted, cluster: usize, bounds: [[f32; 2]; 3], other: Range<usize>) {
    for i in other {
        let p = &c.placements[i];
        let (centre, r) = p.sphere;
        if p.collidable()
            && !c.definitions[p.definition as usize]
                .collision
                .surfaces
                .is_empty()
            && (0..3).all(|k| centre[k] + r >= bounds[k][0] && centre[k] - r <= bounds[k][1])
        {
            c.cluster_placements[cluster].push(i as u16);
        }
    }
}

// A spill link is the outside of the whole playable world. Retaining a
// member's smaller link box would let the camera get outside those faces.
fn relink_spills(c: &mut Converted, bounds: [f32; 6]) -> Result<()> {
    use crate::visibility::{LINK_FACES, build};
    if c.spill_parents.is_empty() {
        return Ok(());
    }
    let mut old = std::mem::take(&mut c.visibility);
    let first = old
        .portals
        .len()
        .checked_sub(c.spill_parents.len() * LINK_FACES)
        .ok_or_else(|| invalid("zone is missing spill links"))?;
    let base = c
        .collision
        .planes
        .len()
        .checked_sub(LINK_FACES)
        .ok_or_else(|| invalid("zone is missing spill planes"))?;
    for (i, p) in old.portals[first..].iter().enumerate() {
        let spill = i / LINK_FACES;
        if p.clusters != [c.spill_parents[spill], (c.source_clusters + spill) as u16]
            || p.plane as usize != base + i % LINK_FACES
        {
            return Err(invalid("zone has inconsistent spill links"));
        }
    }
    old.portals.truncate(first);
    old.clusters.truncate(c.source_clusters);
    for indices in &mut old.clusters {
        indices.retain(|&i| (i as usize) < first);
    }
    c.collision.planes.truncate(base);
    c.visibility = build(
        old.portals,
        old.clusters,
        &c.spill_parents,
        &mut c.collision,
        bounds,
    )?
    .visibility;
    Ok(())
}

fn check(c: &Converted) -> Result<()> {
    let n = c.sections.len();
    if c.source_clusters + c.spill_parents.len() != n
        || c.cluster_placements.len() != n
        || c.visibility.clusters.len() != n
        || c.acoustics.clusters.len() != n
        || c.leaf_clusters.len() != c.collision.leaves.len()
        || (!c.cluster_slots.is_empty() && c.cluster_slots.len() != n)
        || !c.visibility.skies.is_empty()
        || !c.visibility.pvs.is_empty()
        || !super::bounded_box(&c.bounds)
    {
        return Err(invalid(format!(
            "{}: inconsistent zone cluster tables or bounds",
            c.sbsp
        )));
    }
    if let Some(e) = c.collision.validate(c.collision_materials.len()).first() {
        return Err(invalid(format!("{}: {e}", c.sbsp)));
    }
    Ok(())
}

fn rebase(i: u16, count: usize, base: usize, what: &str) -> Result<u16> {
    if (i as usize) < count
        && let Ok(k) = u16::try_from(i as usize + base)
    {
        return Ok(k);
    }
    Err(invalid(format!(
        "zone {what} {i} of {count} with base {base}"
    )))
}

/// A scaled placement uses a baked copy. If every placement was scaled,
/// its original definition (including collision and MOPP) has no reader.
/// Keep the order of both live definitions and placements. Lighting,
/// cluster lists and navigation all address the latter by index.
fn compact_definitions(c: &mut Converted) -> Result<()> {
    let mut remap = vec![None; c.definitions.len()];
    for p in &c.placements {
        let slot = remap.get_mut(p.definition as usize).ok_or_else(|| {
            invalid(format!(
                "zone instance definition {} of {}",
                p.definition,
                c.definitions.len()
            ))
        })?;
        *slot = Some(0i16);
    }
    let mut next = 0usize;
    for slot in remap.iter_mut().flatten() {
        *slot = i16::try_from(next).map_err(|_| invalid("too many zone instance definitions"))?;
        next += 1;
    }
    let originals = c
        .definitions
        .len()
        .checked_sub(c.scaled_definitions)
        .ok_or_else(|| invalid("invalid scaled definition count"))?;
    c.scaled_definitions = remap[originals..].iter().flatten().count();
    let mut slots = remap.iter();
    c.definitions.retain(|_| slots.next().unwrap().is_some());
    for p in &mut c.placements {
        p.definition = remap[p.definition as usize].unwrap();
    }
    Ok(())
}

fn combine(
    [mut a, mut b]: [Converted; 2],
    [left, right]: [ZoneMember; 2],
    seam: seam::Seam,
) -> Result<Geometry> {
    check(&a)?;
    check(&b)?;
    compact_definitions(&mut a)?;
    compact_definitions(&mut b)?;
    if a.fogged != b.fogged
        || a.camera_slots != b.camera_slots
        || a.cluster_slots.is_empty() != b.cluster_slots.is_empty()
    {
        return Err(invalid("zone members use incompatible atmosphere tables"));
    }
    let na = a.source_clusters;
    let nb = b.source_clusters;
    let n = a.sections.len() + b.sections.len();
    let portals = a.visibility.portals.len() + b.visibility.portals.len() + seam.portals.len();
    for (what, count, max) in [
        ("clusters", n, 512),
        ("portals", portals, MAX_PORTALS),
        ("placements", a.placements.len() + b.placements.len(), 65536),
        (
            "definitions",
            a.definitions.len() + b.definitions.len(),
            32768,
        ),
        ("materials", a.materials.len() + b.materials.len(), 65536),
        (
            "collision materials",
            a.collision_materials.len() + b.collision_materials.len(),
            4096,
        ),
    ] {
        if count > max {
            return Err(invalid(format!("zone has {count} {what}, limit {max}")));
        }
    }
    let bounds = std::array::from_fn(|i| {
        if i % 2 == 0 {
            a.bounds[i].min(b.bounds[i])
        } else {
            a.bounds[i].max(b.bounds[i])
        }
    });
    relink_spills(&mut a, bounds)?;
    relink_spills(&mut b, bounds)?;
    let mut bsp = Bsp {
        nodes: collision::union(&a.collision, &b.collision, bounds)?,
        ..Bsp::default()
    };
    let mut cm = 0;
    let mut mat = 0;
    let mut defs = 0;
    let mut instances = 0;
    let mut planes = 0;
    let mut portal_base = 0;
    let mut audio = [0; 2];
    let mut owners = Vec::new();
    let mut spill = na + nb;
    for ((c, source), removed) in [(&mut a, left), (&mut b, right)]
        .into_iter()
        .zip(seam.removed)
    {
        let count = c.source_clusters;
        let start = if owners.is_empty() { 0 } else { na };
        let cluster = |i| rebase(i, count, start, "cluster");
        let mut cluster_ids: Vec<_> = (start..start + count).collect();
        cluster_ids.extend(spill..spill + c.spill_parents.len());
        spill += c.spill_parents.len();
        for section in &mut c.sections {
            for part in &mut section.parts {
                part.material = rebase(part.material, c.materials.len(), mat, "material")?;
            }
        }
        for piece in &mut c.pieces {
            piece.cluster = cluster(piece.cluster)?;
            match &mut piece.source {
                Source::Cluster(i) => *i += start,
                Source::Instance(i) => *i += instances,
            }
        }
        for water in &mut c.water {
            water.surface.cluster = cluster(
                u16::try_from(water.surface.cluster)
                    .map_err(|_| invalid("invalid water cluster"))?,
            )? as u32;
        }
        for i in c.leaf_clusters.iter_mut().chain(&mut c.spill_parents) {
            *i = cluster(*i)?;
        }
        for i in c.cluster_placements.iter_mut().flatten() {
            *i = rebase(*i, c.placements.len(), instances, "cluster placement")?;
        }
        for p in &mut c.placements {
            p.definition = rebase(
                p.definition as u16,
                c.definitions.len(),
                defs,
                "instance definition",
            )? as i16;
        }
        for d in &mut c.definitions {
            for s in &mut d.collision.surfaces {
                s.material = rebase(
                    s.material,
                    c.collision_materials.len(),
                    cm,
                    "instance material",
                )?;
            }
        }
        for p in &mut c.visibility.portals {
            p.plane += planes as u32;
            for i in &mut p.clusters {
                *i = *cluster_ids
                    .get(*i as usize)
                    .ok_or_else(|| invalid("invalid zone portal cluster"))?
                    as u16;
            }
        }
        for i in c.visibility.clusters.iter_mut().flatten() {
            *i = rebase(*i, c.visibility.portals.len(), portal_base, "portal")?;
        }
        let sizes = [
            c.acoustics.backgrounds.len(),
            c.acoustics.environments.len(),
        ];
        for row in &mut c.acoustics.clusters {
            for k in 0..2 {
                if row[k] != -1 {
                    row[k] =
                        i16::try_from(rebase(row[k] as u16, sizes[k], audio[k], "sound palette")?)
                            .map_err(|_| invalid("sound palette index overflow"))?;
                }
            }
        }
        for k in 0..2 {
            audio[k] += sizes[k];
        }
        planes += c.collision.planes.len();
        let surfaces = collision::append(&mut bsp, std::mem::take(&mut c.collision), &removed, cm)?;
        owners.push(Member {
            source,
            checksum: c.checksum,
            clusters: start..start + count,
            placements: instances..instances + c.placements.len(),
            materials: mat..mat + c.materials.len(),
            surfaces,
        });
        instances += c.placements.len();
        defs += c.definitions.len();
        portal_base += c.visibility.portals.len();
        mat += c.materials.len();
        cm += c.collision_materials.len();
    }
    if let Some(e) = bsp.validate(cm).first() {
        return Err(invalid(format!("zone collision: {e}")));
    }
    h1_convert::collision::check_bounds(&bsp)?;
    // Each cluster-indexed column has the same permutation. Both members'
    // source clusters precede either member's spare render-only sections.
    fn join<T>(a: &mut Vec<T>, mut b: Vec<T>, na: usize, nb: usize) {
        let mut tail = a.split_off(na);
        let mut rest = b.split_off(nb);
        a.append(&mut b);
        a.append(&mut tail);
        a.append(&mut rest);
    }
    join(&mut a.sections, b.sections, na, nb);
    join(&mut a.cluster_placements, b.cluster_placements, na, nb);
    join(&mut a.visibility.clusters, b.visibility.clusters, na, nb);
    join(&mut a.acoustics.clusters, b.acoustics.clusters, na, nb);
    if !a.cluster_slots.is_empty() {
        join(&mut a.cluster_slots, b.cluster_slots, na, nb);
    }
    a.visibility.portals.extend(b.visibility.portals);
    let seam_faces = seam.portals.len();
    for portal in seam.portals {
        let i = a.visibility.portals.len() as u16;
        for c in portal.clusters {
            a.visibility.clusters[c as usize].push(i);
        }
        a.visibility.portals.push(portal);
    }
    let vis = crate::visibility::build(
        a.visibility.portals,
        a.visibility.clusters,
        &[],
        &mut bsp,
        bounds,
    )?;
    a.visibility = vis.visibility;
    a.rewound_portals += b.rewound_portals + vis.rewound;
    a.acoustics.backgrounds.extend(b.acoustics.backgrounds);
    a.acoustics.environments.extend(b.acoustics.environments);
    a.acoustics.lost.extend(b.acoustics.lost);
    a.acoustics.census.extend(b.acoustics.census);
    a.source_clusters += nb;
    a.spill_parents.extend(b.spill_parents);
    a.leaf_clusters.extend(b.leaf_clusters);
    a.collision = bsp;
    a.bounds = bounds;
    a.definitions.extend(b.definitions);
    a.scaled_definitions += b.scaled_definitions;
    a.placements.extend(b.placements);
    a.materials.extend(b.materials);
    a.collision_materials.extend(b.collision_materials);
    a.pieces.extend(b.pieces);
    a.water.extend(b.water);
    a.source.vertices += b.source.vertices;
    a.source.triangles += b.source.triangles;
    a.losses.structure.add(b.losses.structure);
    a.losses.definitions.add(b.losses.definitions);
    a.decals.listed += b.decals.listed;
    a.decals.placed += b.decals.placed;
    a.decals.triangles += b.decals.triangles;
    for (loss, n) in b.decals.losses {
        *a.decals.losses.entry(loss).or_default() += n;
    }
    for (loss, n) in b.left_out {
        *a.left_out.entry(loss).or_default() += n;
    }
    a.camera_lost = a.camera_lost.or(b.camera_lost);
    let members: [Member; 2] = owners
        .try_into()
        .map_err(|_| invalid("zone lost a member"))?;
    let mut hash = content_hash::Hasher::default();
    hash.update(b"h3-convert/zone/2");
    for m in &members {
        hash.update(&(m.source.bsp_index as u32).to_le_bytes());
        hash.update(&m.source.bsp.0.to_le_bytes());
        hash.update(&m.checksum.to_le_bytes());
    }
    a.checksum = u32::from_le_bytes(hash.finish().0[..4].try_into().unwrap());
    Ok(Geometry {
        structure: a,
        members,
        seam_faces,
    })
}

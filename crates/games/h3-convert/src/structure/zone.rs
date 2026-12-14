//! Offline composition of a campaign zone’s active BSPs into the single
//! active structure used by H2's collision and visibility walks. The member
//! spans keep lighting and pathfinding indices tied to their source BSP.

mod collision;
mod navigation;
mod partition;
pub use navigation::DoorLink;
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
    /// Interval in the joined graph when every local sector survives in order.
    /// Partial projections cannot translate an arbitrary firing position by addition.
    pub sectors: Option<Range<usize>>,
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
    /// Original members in scenario order.
    pub members: Vec<Member>,
    /// A single structure with the members' open space and render sections.
    pub structure: Converted,
    /// Portal polygons created at the shared seam.
    pub seam_faces: usize,
    /// Source machine bindings for door crossings in the static graph.
    pub door_links: Vec<DoorLink>,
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
    compose_members(map, mission, zone, prefix, Vec::from(structures))
}

/// Combine every source member in scenario order. Cinematic spaces can be
/// disconnected from the playable area. Only authored seams open portals.
pub fn compose_members<R: Read + Seek>(
    map: &mut H3Map<R>,
    mission: &Mission,
    zone: usize,
    prefix: &str,
    structures: Vec<Converted>,
) -> Result<Geometry> {
    let mut slots = compose_slots(map, mission, zone, prefix, structures)?;
    if slots.len() != 1 {
        return Err(invalid(format!(
            "zone {zone} needs {} collision slots",
            slots.len()
        )));
    }
    Ok(slots.pop().unwrap().geometry)
}

/// One standard H2 structure. All slots render the complete zone. Each
/// source structure has a home slot holding all of its collision cells.
#[derive(Debug)]
pub struct ActiveSlot {
    /// Source zone index. Each zone owns one contiguous set of H2 slots.
    pub zone: usize,
    /// Ready to link with this slot's lighting.
    pub geometry: Geometry,
    /// Full member collision, indexed in source zone order.
    pub full: Vec<bool>,
    /// Source clusters represented by at least one cell in the overlap or a full member.
    pub resident: Vec<Vec<bool>>,
    /// World-space source cluster boxes, indexed before render spills.
    pub cluster_bounds: Vec<[[f32; 2]; 3]>,
    /// Pairs of global clusters at authored crossings.
    pub crossings: Vec<[u16; 2]>,
}

/// Produce the whole set or fail before publishing any structure. Collision
/// references remain local to each slot. Render indices stay zone-wide.
pub fn compose_slots<R: Read + Seek>(
    map: &mut H3Map<R>,
    mission: &Mission,
    zone: usize,
    prefix: &str,
    mut structures: Vec<Converted>,
) -> Result<Vec<ActiveSlot>> {
    let members = mission.zone_members(zone)?;
    if members.is_empty() || members.len() != structures.len() {
        return Err(invalid(format!(
            "zone {zone} has {} members, got {} active structures",
            members.len(),
            structures.len()
        )));
    }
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
    let sources = members
        .iter()
        .map(|m| map.read_typed(m.bsp))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let roots: Vec<_> = sources.iter().map(|t| &t.root).collect();
    if structures.len() == 1 {
        // One original BSP already has the correct keys, checksum and
        // collision numbering. Attach navigation without rebaking it.
        let structure = structures.into_iter().next().unwrap();
        check(&structure)?;
        let member = Member {
            sectors: None,
            source: members.into_iter().next().unwrap(),
            checksum: structure.checksum,
            clusters: 0..structure.source_clusters,
            placements: 0..structure.placements.len(),
            materials: 0..structure.materials.len(),
            surfaces: (0..structure.collision.surfaces.len())
                .map(|i| {
                    u16::try_from(i)
                        .map(Some)
                        .map_err(|_| invalid("surface index overflow"))
                })
                .collect::<Result<_>>()?,
        };
        let resident = vec![vec![true; structure.source_clusters]];
        let geometry = Geometry {
            members: vec![member],
            structure,
            seam_faces: 0,
            door_links: Vec::new(),
        };
        let (geometry, cluster_bounds) = link(geometry, &roots, mission, None, &[])?;
        return Ok(vec![ActiveSlot {
            zone,
            geometry,
            cluster_bounds,
            full: vec![true],
            resident,
            crossings: Vec::new(),
        }]);
    }
    let seam = seam::read_all(&roots, &structures)?;
    let split_navigation = navigation::needs_partition(&roots)?;
    let plans = partition::plan_with_navigation(&structures, &seam, split_navigation)?;
    let count = plans.len();
    let name = map
        .tag_name(mission.scenario.id)
        .ok_or_else(|| invalid("unnamed zone scenario"))?;
    let open = open_crossings(map, mission, zone, count);
    let mut slots = Vec::with_capacity(count);
    let crossings: Vec<_> = seam.portals.iter().map(|p| p.clusters).collect();
    for (index, plan) in plans.into_iter().enumerate() {
        let mut input = if index + 1 == count {
            std::mem::take(&mut structures)
        } else {
            structures.clone()
        };
        let mut local = seam.clone();
        let surfaces = if count > 1 {
            Some(partition::apply(&plan, &mut input, &mut local)?)
        } else {
            None
        };
        let mut geometry = combine(input, members.clone(), local)?;
        let mut path = format!(r"{name}\zone_{zone}");
        if index != 0 {
            path.push_str(&format!("_slot_{index}"));
        }
        if let Some(maps) = surfaces {
            let mut hash = content_hash::Hasher::default();
            hash.update(b"h3-convert/zone-slot/1");
            hash.update(&geometry.structure.checksum.to_le_bytes());
            for (owner, original) in geometry.members.iter_mut().zip(maps) {
                let local = &owner.surfaces;
                owner.surfaces = original
                    .into_iter()
                    .map(|i| {
                        i.map(|n| {
                            local
                                .get(n)
                                .copied()
                                .ok_or_else(|| invalid("partition surface out of range"))
                        })
                        .transpose()
                        .map(Option::flatten)
                    })
                    .collect::<Result<_>>()?;
            }
            if let Some(margin) = plan.corridor {
                // Identical cluster masks can retain different cells.
                if margin == 5 {
                    hash.update(b"seam-corridor/2");
                } else {
                    hash.update(b"seam-corridor/3");
                    hash.update(&[margin]);
                }
            }
            for mask in &plan.clusters {
                hash.update(&(mask.len() as u32).to_le_bytes());
                hash.update(&mask.iter().copied().map(u8::from).collect::<Vec<_>>());
            }
            geometry.structure.checksum =
                u32::from_le_bytes(hash.finish().0[..4].try_into().unwrap());
        }
        geometry.structure.sbsp = key(prefix, FourCC(*b"sbsp"), &path);
        geometry.structure.ltmp = key(prefix, FourCC(*b"ltmp"), &path);
        let full = split_navigation.then_some(plan.full.as_slice());
        let (geometry, cluster_bounds) = link(geometry, &roots, mission, full, &open)?;
        slots.push(ActiveSlot {
            zone,
            geometry,
            cluster_bounds,
            full: plan.full,
            resident: plan.clusters,
            crossings: crossings.clone(),
        });
    }
    Ok(slots)
}

fn open_crossings<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    zone: usize,
    count: usize,
) -> Vec<usize> {
    // H2 has no dynamic door table. Preserve only the crossings proved
    // open for this complete section by the same source as the HS writer.
    let mut open = Vec::new();
    if map.header().name == "050_floodvoi" && zone == 1 && count == 1 {
        use h3_map::campaign::{scripts::Program, transition::workertown_to_warehouse};
        // Other scenario losses must not prevent export of the static geometry.
        // Without a verified route, retain the closed boundaries and their loss count.
        if let Ok(program) = Program::read(&mission.scenario.root)
            && let Ok(plan) = workertown_to_warehouse(map, mission, &program)
            && let Ok([wt, wh]) = plan.corridor(mission, &program)
        {
            open.extend([wt.machine, plan.locks[2].doors[0].machine, wh.machine]);
        }
    }
    open
}

fn link(
    mut geometry: Geometry,
    roots: &[&h3_map::tag::Struct],
    mission: &Mission,
    full: Option<&[bool]>,
    open: &[usize],
) -> Result<(Geometry, Vec<[[f32; 2]; 3]>)> {
    let mut cluster_bounds = Vec::with_capacity(geometry.structure.source_clusters);
    for (side, root) in roots.iter().enumerate() {
        // The source cluster lists only cover placements in their own
        // structure. Include instances on the other side within reach.
        let owner = &geometry.members[side];
        for (i, cluster) in super::block(root, "clusters")?.iter().enumerate() {
            let bounds = [
                super::floats(cluster, "bounds_x")?,
                super::floats(cluster, "bounds_y")?,
                super::floats(cluster, "bounds_z")?,
            ];
            cluster_bounds.push(bounds);
            for (other, member) in geometry.members.iter().enumerate() {
                if side != other {
                    cross_instances(
                        &mut geometry.structure,
                        owner.clusters.start + i,
                        bounds,
                        member.placements.clone(),
                    );
                }
            }
        }
    }
    (geometry.structure.pathfinding, geometry.door_links) = navigation::convert(
        roots,
        &mut geometry.members,
        full,
        super::block(&mission.scenario.root, "machines")?.len(),
        geometry.structure.checksum,
        &mut geometry.structure.left_out,
        open,
    )?;
    Ok((geometry, cluster_bounds))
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
fn relink_spills(c: &mut Converted, faces: &[crate::visibility::LinkFace]) -> Result<()> {
    use crate::visibility::{LINK_FACES, build_with_faces};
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
    // Seam planes already address the concatenated member tables. Keep
    // unused trailing plane slots so later members retain their offsets.
    let spare = c.collision.planes.split_off(base + faces.len());
    c.collision.planes.truncate(base);
    c.visibility = build_with_faces(
        old.portals,
        old.clusters,
        &c.spill_parents,
        &mut c.collision,
        faces,
    )?
    .visibility;
    c.collision.planes.extend(spare);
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
    mut structures: Vec<Converted>,
    members: Vec<ZoneMember>,
    seam: seam::Seam,
) -> Result<Geometry> {
    if structures.len() < 2
        || structures.len() != members.len()
        || seam.removed.len() != members.len()
    {
        return Err(invalid("zone requires every original member"));
    }
    let first = &structures[0];
    for c in &structures {
        check(c)?;
        if first.fogged != c.fogged
            || first.camera_slots != c.camera_slots
            || first.cluster_slots.is_empty() != c.cluster_slots.is_empty()
        {
            return Err(invalid("zone members use incompatible atmosphere tables"));
        }
    }
    let mut bounds = structures[0].bounds;
    for c in &structures[1..] {
        for (i, edge) in bounds.iter_mut().enumerate() {
            *edge = if i % 2 == 0 {
                edge.min(c.bounds[i])
            } else {
                edge.max(c.bounds[i])
            };
        }
    }
    let portal_count = |members: &[Converted]| {
        members
            .iter()
            .map(|c| c.visibility.portals.len())
            .sum::<usize>()
            + seam.portals.len()
    };
    let faces = if portal_count(&structures) > MAX_PORTALS {
        crate::visibility::compact_link_faces(bounds).to_vec()
    } else {
        crate::visibility::link_faces(bounds)
    };
    for c in &mut structures {
        compact_definitions(c)?;
        relink_spills(c, &faces)?;
    }
    let total = |f: fn(&Converted) -> usize| structures.iter().map(f).sum::<usize>();
    for (what, count, max) in [
        ("clusters", total(|c| c.sections.len()), 512),
        ("portals", portal_count(&structures), MAX_PORTALS),
        ("placements", total(|c| c.placements.len()), 65536),
        ("definitions", total(|c| c.definitions.len()), 32768),
        ("materials", total(|c| c.materials.len()), 65536),
        (
            "collision materials",
            total(|c| c.collision_materials.len()),
            4096,
        ),
    ] {
        if count > max {
            return Err(invalid(format!("zone has {count} {what}, limit {max}")));
        }
    }
    let mut spill = total(|c| c.source_clusters);
    let mut bsp = Bsp::default();
    let mut cm = 0;
    let mut mat = 0;
    let mut defs = 0;
    let mut instances = 0;
    let mut planes = 0;
    let mut portal_base = 0;
    let mut audio = [0; 2];
    let mut owners = Vec::new();
    let mut start = 0;
    for ((c, source), removed) in structures.iter_mut().zip(members).zip(seam.removed) {
        // append() rebases the planes and leaves into the same order as
        // union(). Preserve that order when another tree joins the world.
        bsp.nodes = if owners.is_empty() {
            std::mem::take(&mut c.collision.nodes)
        } else {
            collision::union(&bsp, &c.collision, bounds)?
        };
        let count = c.source_clusters;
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
            sectors: None,
            source,
            checksum: c.checksum,
            clusters: start..start + count,
            placements: instances..instances + c.placements.len(),
            materials: mat..mat + c.materials.len(),
            surfaces,
        });
        start += count;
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
    // Each cluster-indexed column has the same permutation. All members'
    // source clusters precede the spare render-only sections.
    fn join<T>(a: &mut Vec<T>, mut b: Vec<T>, na: usize, nb: usize) {
        let mut tail = a.split_off(na);
        let mut rest = b.split_off(nb);
        a.append(&mut b);
        a.append(&mut tail);
        a.append(&mut rest);
    }
    let mut parts = structures.into_iter();
    let mut a = parts.next().unwrap();
    for b in parts {
        let (na, nb) = (a.source_clusters, b.source_clusters);
        a.rewound_portals += b.rewound_portals;
        join(&mut a.sections, b.sections, na, nb);
        join(&mut a.cluster_placements, b.cluster_placements, na, nb);
        join(&mut a.visibility.clusters, b.visibility.clusters, na, nb);
        join(&mut a.acoustics.clusters, b.acoustics.clusters, na, nb);
        if !a.cluster_slots.is_empty() {
            join(&mut a.cluster_slots, b.cluster_slots, na, nb);
        }
        a.visibility.portals.extend(b.visibility.portals);
        a.acoustics.backgrounds.extend(b.acoustics.backgrounds);
        a.acoustics.environments.extend(b.acoustics.environments);
        a.acoustics.lost.extend(b.acoustics.lost);
        a.acoustics.census.extend(b.acoustics.census);
        a.source_clusters += nb;
        a.spill_parents.extend(b.spill_parents);
        a.leaf_clusters.extend(b.leaf_clusters);
        a.definitions.extend(b.definitions);
        a.scaled_definitions += b.scaled_definitions;
        a.instance_clusters.add(b.instance_clusters);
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
    }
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
    a.rewound_portals += vis.rewound;
    a.collision = bsp;
    a.bounds = bounds;
    let members = owners;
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
        door_links: Vec::new(),
    })
}

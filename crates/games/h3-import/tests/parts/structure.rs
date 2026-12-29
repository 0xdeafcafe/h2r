//! Structures: every BSP of the map converted and laid out as store tags,
//! then the slots a mission's zones are joined into, each against what a
//! Halo 2 structure holds. What is written from the converted structures is
//! checked here too, as converting them takes the longest: their water, the
//! joined zones' light and the scenario over them.

use std::collections::{BTreeMap, BTreeSet};

use h3_convert::scenario::{BspRef, Level, Object};
use h3_convert::structure::floors::Ground;
use h3_convert::structure::{Converted, bsp_names};
use h3_import::h3_store_import::{campaign_level, compose_zone, convert_structure, read_campaign, slot_lighting};
use h3_import::h3_store_level::{Campaign, bsp_ref, content_of, convert_scenario, scenario_bsps};
use import_check::Faults;
use level_geo::GeoLimits;
use level_geo::store::GUEST_PARTS;
use map::FourCC;
use tags::collision::Bsp;
use tags::repo::TagKey;

use crate::disc::{PREFIX, Set, Source, content, scenario_source};

crate::every_map!("structure", check);

/// BSPs of one map converted at once, each with a reader of its own.
const WORKERS: usize = 2;
/// Structure BSPs a level has.
const MAX_BSPS: usize = 32;
/// Structure slots a scenario has for a mission's zones.
const MAX_SLOTS: usize = 16;

fn check(source: &Source, stem: &str, f: &mut Faults) {
    let Some(mut set) = f.ok("opening the map", source.set(stem)) else { return };
    let Some(names) = f.ok("the structures' names", bsp_names(&mut set)) else { return };
    let Some(globals) = f.ok("the global materials", source.globals(&mut set)) else { return };
    f.limit("structures", names.len(), MAX_BSPS);
    f.note(format!("{} structure(s)", names.len()));

    let mission = campaign_level(stem);
    let campaign = if mission {
        f.attempt("the mission's opening", || read_campaign(source.disc(), &mut set, stem).map_err(|e| format!("{e:#}")))
            .map(|(campaign, _)| campaign)
    } else {
        None
    };
    // A level with no fog of its own takes Halo 3's.
    let fogged = !mission && content_of(&content(), stem).map_or(true, |c| c.fog.is_some());

    let resources = set.resources.clone();
    let open = || {
        let mut reader = source.maps().open_set(stem).map_err(|e| e.to_string())?;
        reader.resources.clone_from(&resources);
        Ok::<_, String>(reader)
    };
    let mut kept = BTreeMap::new();
    let mut refs: Vec<Option<BspRef>> = Vec::new();
    let done: Result<(), std::convert::Infallible> = h1_import::workers::ordered_init(
        0..names.len(),
        WORKERS,
        open,
        |reader, n| {
            let mut f = Faults::default();
            let at = format!("BSP {n} ({})", leaf(&names[n]));
            let reader = match reader {
                Ok(reader) => reader,
                Err(e) => {
                    f.add(format!("{at}: opening the map: {e}"));
                    return (n, None, None, f);
                }
            };
            let Some(mut c) = f.attempt(&at, || convert_structure(reader, n, fogged, campaign.as_ref(), |_| true)) else {
                return (n, None, None, f);
            };
            holds(&at, &c, &globals, &mut f);
            water(&at, reader, &c, &mut f);
            stands(&at, &c, &mut f);
            // The zone that joins it has a sky of its own.
            c.visibility.skies.clear();
            let named = Some(bsp_ref(&c));
            let kept = campaign.as_ref().is_some_and(|plan| plan.keeps(n)).then_some(c);
            (n, named, kept, f)
        },
        |(n, named, c, found)| {
            f.join(found);
            refs.push(named);
            kept.extend(c.map(|c| (n, c)));
            Ok(())
        },
    );
    let Ok(()) = done;
    let campaign = match campaign {
        // The scenario of a mission names the slots of its zones: with one
        // missing there is none, and what is missing is a fault already.
        Some(campaign) => match zones(&mut set, stem, campaign, &kept, &globals, f) {
            Some(joined) => Some(joined),
            None => return f.note("no scenario: a structure or a zone of it did not convert"),
        },
        None if mission => return,
        None => None,
    };
    drop(kept);
    level(&mut set, stem, campaign.as_ref(), &refs, f);
}

/// Whether the leaning plants of structure `c` lean with the ground: read
/// the other way round their turn would lean them against it.
fn stands(at: &str, c: &Converted, f: &mut Faults) {
    const REACH: f32 = 0.1;
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let (mut read, mut turned, mut count) = (0.0, 0.0, 0usize);
    for p in c.plants.cached.iter().flat_map(|s| &s.plants).filter(|p| (0.5..0.97).contains(&p.up[2])) {
        let above = [p.position[0], p.position[1], p.position[2] + REACH / 2.0];
        let Some(leaf) = c.collision.leaf_at(above).and_then(|l| c.collision.leaves.get(l as usize)) else { continue };
        let first = leaf.first_ref as usize;
        let planes = c.collision.refs.iter().skip(first).take(usize::from(leaf.ref_count));
        let ground = planes
            .filter_map(|r| {
                let [x, y, z, d] = c.collision.planes.get(usize::from(r.plane & 0x7fff))?.0;
                let sign = if r.plane & 0x8000 == 0 { 1.0 } else { -1.0 };
                Some(([x, y, z].map(|v| v * sign), (dot([x, y, z], p.position) - d).abs()))
            })
            .filter(|(n, off)| n[2] > 0.3 && *off < REACH)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let Some((normal, _)) = ground else { continue };
        read += dot(p.up, normal);
        turned += dot([-p.up[0], -p.up[1], p.up[2]], normal);
        count += 1;
    }
    if count == 0 {
        return;
    }
    let [read, turned] = [read, turned].map(|v| v / count as f32);
    f.note(format!("{at}: {count} leaning plant(s) follow the ground by {read:.3}, turned the other way by {turned:.3}"));
    if count >= 50 && turned > read {
        f.add(format!("{at}: the plants lean against the ground: their turn is read the wrong way round"));
    }
}

/// The water of structure `c` as the import packs it.
fn water(at: &str, set: &mut Set, c: &Converted, f: &mut Faults) {
    if c.water.is_empty() {
        return;
    }
    let packed = f.attempt(format!("{at}: water"), || {
        Ok::<_, String>(h3_convert::water::pack(&mut set.main, c.checksum, &c.water))
    });
    for lost in packed.into_iter().flat_map(|(_, lost)| lost) {
        f.add(format!("{at}: water: {lost}"));
    }
}

/// The mission with the slots of its opening and of every zone it goes on
/// to, their light linked. `None` when one is missing.
fn zones(
    set: &mut Set,
    stem: &str,
    mut campaign: Campaign,
    kept: &BTreeMap<usize, Converted>,
    globals: &[String],
    f: &mut Faults,
) -> Option<Campaign> {
    let nowhere = "no structure is whole in the first slot, so nobody can stand anywhere";
    if !campaign.composed() {
        let first = kept.get(&0);
        if let Some(film) = &campaign.film {
            let placed = Ground::of_structure(first?, 0).place(&film.stands).ok_or(nowhere);
            campaign.opening.starts = f.ok("the film's starts", placed)?.starts;
        }
        return Some(campaign);
    }
    let base = usize::from(campaign.direct_opening());
    let opening = (base == 0).then_some((campaign.opening.zone_index, &campaign.opening.members));
    let mut slots = Vec::new();
    let mut whole = true;
    for (zone, members) in opening.into_iter().chain(campaign.onward.iter().map(|s| (s.to, &s.members))) {
        let source: Vec<_> = members.iter().filter_map(|m| kept.get(&m.bsp_index).cloned()).collect();
        if source.len() != members.len() {
            f.note(format!("zone {zone} not joined: a structure of it did not convert"));
            whole = false;
            continue;
        }
        match f.attempt(format!("zone {zone}"), || compose_zone(set, &campaign, zone, source).map_err(|e| format!("{e:#}"))) {
            Some(joined) => slots.extend(joined),
            None => whole = false,
        }
    }
    f.limit("structure slots of the zones", base + slots.len(), MAX_SLOTS);
    f.note(format!("{} structure slot(s) of joined zones", slots.len()));

    if let (true, Some(film), Some(first)) = (whole, &campaign.film, slots.first()) {
        match f.ok("the film's starts", Ground::of_slot(first).place(&film.stands).ok_or(nowhere)) {
            Some(placed) => campaign.opening.starts = placed.starts,
            None => whole = false,
        }
    }
    let insertion = campaign.opening.starts[0].bsp_index;
    let packing = whole.then(|| h3_convert::lighting::zone::Packing::for_route(&slots, base == 1));
    for (i, slot) in slots.iter_mut().enumerate() {
        let at = format!("zone {}, slot {}", slot.zone, base + i);
        if let Some(packing) = &packing {
            f.attempt(format!("{at}: light"), || {
                slot_lighting(set, stem, &campaign, packing, slot, base + i, insertion).map(|_| ()).map_err(|e| format!("{e:#}"))
            });
        }
        slot.geometry.structure.structure_slot = (base + i) as u32;
        holds(&at, &slot.geometry.structure, globals, f);
    }
    campaign.slots = slots;
    whole.then_some(campaign)
}

/// The scenario over the converted structures, everything it places taken as
/// converted: the most its blocks have to hold. The objects have a part of
/// their own.
fn level(set: &mut Set, stem: &str, campaign: Option<&Campaign>, refs: &[Option<BspRef>], f: &mut Faults) {
    let Some((src, lost)) = f.attempt("the scenario", || scenario_source(set)) else { return };
    for (key, why) in lost {
        f.add(format!("{key}: {why}"));
    }
    let active: Vec<usize> = match campaign {
        Some(c) => c.opening.members.iter().map(|m| m.bsp_index).collect(),
        None => (0..refs.len()).collect(),
    };
    // A structure that did not convert is a fault already.
    let Ok(bsps) = scenario_bsps(refs, active) else { return };
    let mission = campaign.is_some();
    let of = |group: &[u8; 4], o: &Object| TagKey::new(FourCC(*group), o.key(PREFIX).path);
    let own = |o: &Object| Ok(o.key(PREFIX));
    // A multiplayer level spawns an item from a collection, a mission
    // places the item.
    let items = |o: &Object| Ok(if mission { o.key(PREFIX) } else { of(b"itmc", o) });
    let skies = |o: &Object| Ok(of(b"sky ", o));
    let sounds = |o: &Object| Ok((of(b"ssce", o), [[0.0, 1.0], [0.0, 0.0]]));
    let level = Level {
        key: TagKey::new(FourCC(*b"scnr"), format!("{PREFIX}{}", src.path.to_ascii_lowercase())),
        bsps: &bsps,
        fog: if mission { None } else { content_of(&content(), stem).ok().and_then(|c| c.fog) },
        items: &items,
        objects: &own,
        skies: &skies,
        sound_scenery: &sounds,
    };
    let Some(c) = f.attempt("the scenario", || convert_scenario(&set.main, campaign, &src, &level)) else { return };
    f.attempt("the scenario: laying out the tag", || c.to_store().map(|_| ()));
    f.note(format!("{} placement(s) in the source, {} dropped", src.placements.len(), c.report.dropped()));
}

/// Whether Halo 2's structure holds `c`: every count against its field, then
/// the tags laid out as the import writes them.
fn holds(at: &str, c: &Converted, globals: &[String], f: &mut Faults) {
    let retail = GeoLimits::RETAIL;
    f.limit(format!("{at}: clusters"), c.sections.len(), retail.clusters as usize);
    f.limit(format!("{at}: portals"), c.visibility.portals.len(), retail.portals as usize);
    f.limit(format!("{at}: instanced definitions"), c.definitions.len(), i16::MAX as usize);
    f.limit(format!("{at}: placed instances"), c.placements.len(), u16::MAX as usize);
    f.limit(format!("{at}: materials"), c.materials.len(), i16::MAX as usize);
    collision(at, &c.collision, c.collision_materials.len(), f);
    for (d, definition) in c.definitions.iter().enumerate() {
        collision(&format!("{at}: instanced definition {d}"), &definition.collision, c.collision_materials.len(), f);
    }
    for (cluster, s) in c.all_sections() {
        let at = format!("{at}: cluster {cluster}");
        f.limit(format!("{at}: vertices of one section"), s.vertices.len(), retail.section_vertices as usize);
        f.limit(format!("{at}: indices of one section"), s.indices.len(), retail.section_indices as usize);
    }
    for cluster in 0..c.sections.len() {
        // The parts of one material can be joined, so the materials are what
        // a cluster can have too many of. A level all of whose clusters fit
        // one section is written with its parts as they are.
        let parts = c.cluster_sections(cluster).into_iter().flat_map(|s| &s.parts);
        let count = if c.is_wide() { parts.map(|p| p.material).collect::<BTreeSet<_>>().len() } else { parts.count() };
        let what = if c.is_wide() { "materials" } else { "parts" };
        f.limit(format!("{at}: cluster {cluster}: {what}"), count, GUEST_PARTS);
    }
    if let Some(pf) = &c.pathfinding {
        first(format!("{at}: navigation"), &pf.validate(Some(c.collision.surfaces.len())), f);
        if pf.instance_refs.len() != c.placements.len() {
            f.add(format!("{at}: navigation names {} instances of {}", pf.instance_refs.len(), c.placements.len()));
        }
    }
    f.attempt(format!("{at}: laying out the tags"), || c.to_store(globals).map(|_| ()));
}

fn collision(at: &str, bsp: &Bsp, materials: usize, f: &mut Faults) {
    let retail = GeoLimits::RETAIL;
    f.limit(format!("{at}: collision surfaces"), bsp.surfaces.len(), retail.surfaces as usize);
    f.limit(format!("{at}: collision planes"), bsp.planes.len(), retail.planes as usize);
    f.limit(format!("{at}: collision edges"), bsp.edges.len(), retail.edges as usize);
    f.limit(format!("{at}: collision vertices"), bsp.vertices.len(), retail.vertices as usize);
    first(format!("{at}: collision"), &bsp.validate(materials), f);
}

/// One fault for a list of thousands of the same: the first, and how many.
fn first(what: String, list: &[String], f: &mut Faults) {
    match list {
        [] => {}
        [one] => f.add(format!("{what}: {one}")),
        [one, rest @ ..] => f.add(format!("{what}: {one}, and {} more", rest.len())),
    }
}

fn leaf(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

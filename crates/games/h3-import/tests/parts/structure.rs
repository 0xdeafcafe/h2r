//! Structures: every BSP of the map converted and laid out as store tags,
//! then the slots a mission's zones are joined into, each against what a
//! Halo 2 structure holds.

use std::collections::{BTreeMap, BTreeSet};

use h3_convert::structure::floors::Ground;
use h3_convert::structure::{Converted, bsp_names};
use h3_import::h3_store_import::{campaign_level, compose_zone, convert_structure, read_campaign};
use h3_import::h3_store_level::{Campaign, content_of};
use import_check::Faults;
use level_geo::GeoLimits;
use level_geo::store::GUEST_PARTS;
use tags::collision::Bsp;

use crate::disc::Source;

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
                    return (n, None, f);
                }
            };
            let converted = f.attempt(&at, || convert_structure(reader, n, fogged, campaign.as_ref(), |_| true));
            let kept = converted.and_then(|mut c| {
                holds(&at, &c, &globals, &mut f);
                // The zone that joins it has a sky of its own.
                c.visibility.skies.clear();
                campaign.as_ref().is_some_and(|plan| plan.keeps(n)).then_some(c)
            });
            (n, kept, f)
        },
        |(n, c, found)| {
            f.join(found);
            kept.extend(c.map(|c| (n, c)));
            Ok(())
        },
    );
    let Ok(()) = done;
    if let Some(campaign) = &campaign {
        zones(&mut set, campaign, &kept, &globals, f);
    }
}

/// The slots of the opening and of every zone the mission goes on to.
fn zones(
    set: &mut h3_map::resource::MapSet<h3_import::h3_store_import::SourceReader>,
    campaign: &Campaign,
    kept: &BTreeMap<usize, Converted>,
    globals: &[String],
    f: &mut Faults,
) {
    let stands = campaign.film.as_ref().map(|film| &film.stands);
    let nowhere = "no structure is whole in the first slot, so nobody can stand anywhere";
    if !campaign.composed() {
        if let (Some(stands), Some(c)) = (stands, kept.get(&0)) {
            f.ok("the film's starts", Ground::of_structure(c, 0).place(stands).ok_or(nowhere));
        }
        return;
    }
    let base = usize::from(campaign.direct_opening());
    let opening = (base == 0).then_some((campaign.opening.zone_index, &campaign.opening.members));
    let mut slots = base;
    for (zone, members) in opening.into_iter().chain(campaign.onward.iter().map(|s| (s.to, &s.members))) {
        let source: Vec<_> = members.iter().filter_map(|m| kept.get(&m.bsp_index).cloned()).collect();
        if source.len() != members.len() {
            f.note(format!("zone {zone} not joined: a structure of it did not convert"));
            continue;
        }
        let Some(joined) = f.attempt(format!("zone {zone}"), || compose_zone(set, campaign, zone, source).map_err(|e| format!("{e:#}")))
        else {
            continue;
        };
        if slots == 0
            && let (Some(stands), Some(first)) = (stands, joined.first())
        {
            f.ok("the film's starts", Ground::of_slot(first).place(stands).ok_or(nowhere));
        }
        for mut slot in joined {
            slot.geometry.structure.structure_slot = slots as u32;
            holds(&format!("zone {zone}, slot {slots}"), &slot.geometry.structure, globals, f);
            slots += 1;
        }
    }
    f.limit("structure slots of the zones", slots, MAX_SLOTS);
    f.note(format!("{slots} structure slot(s) of joined zones"));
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

fn content() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(3).expect("the repository").join("content")
}

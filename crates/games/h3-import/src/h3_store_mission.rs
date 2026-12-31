//! A mission translated whole (docs/games/h3/missions.md): what the level
//! step hands `h3_mission`, and what it does with the answer.
//!
//! The scripts are compiled against Halo 2's own builtins, which are in its
//! `default.xbe`. Without that file a mission is written as before, each
//! encounter linked by hand.

use super::*;
use h3_mission::ground::{Member, Slot};
use h3_mission::halo2::Halo2;

/// Where the player's Halo 2 program is in the data folder.
const PROGRAM: [&str; 2] = ["disc", "default.xbe"];

/// Halo 2's builtins, when a mission of `source` can be translated; why not
/// when it can not.
pub(super) fn halo2(store: &mut Store, data: &Path, source: &Source) -> Option<Result<Halo2, String>> {
    if source.level != LevelKind::Campaign || !h3_mission::translates(&source.stem) {
        return None;
    }
    let path = data.join(PROGRAM[0]).join(PROGRAM[1]);
    let Ok(program) = hostfs::read(&path) else {
        return Some(Err(format!("Halo 2's program is not at {}", path.display())));
    };
    let scripts = h1_campaign::exported_scripts(store.repo()).map_err(|e| e.to_string());
    Some(scripts.and_then(|scripts| Halo2::read(&program, &scripts).map_err(|e| e.to_string())))
}

/// Converts the units of every character the mission's squads can place, on
/// top of the ones its own list names. One that does not convert costs its
/// characters alone.
#[allow(clippy::too_many_arguments)]
pub(super) fn units<R: Read + Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut MapSet<R>,
    inputs: &LevelInputs<'_>,
    out: &mut Objects,
    variants: &mut BTreeMap<TagKey, String>,
    step: &mut LevelStep,
) -> Result<(), String> {
    use h3_convert::characters::{ai, cast_actors};
    let bodies = ai::palette_units(&mut set.main).map_err(|e| e.to_string())?;
    let known = cast_actors(bodies.iter().map(String::as_str));
    for body in &bodies {
        if !known.iter().any(|a| a.biped().eq_ignore_ascii_case(body)) {
            let key = TagKey::new(FourCC(*b"bipd"), format!("{}{}", Game::Halo3.prefix(), body.to_ascii_lowercase()));
            out.losses.push((key, "no Halo 2 unit stands in for it: its characters are left out".into()));
        }
    }
    for actor in known {
        let key = TagKey::new(FourCC(*b"bipd"), format!("{}{}", Game::Halo3.prefix(), actor.biped()));
        if out.written.contains_key(&key) || out.losses.iter().any(|(k, _)| *k == key) {
            continue;
        }
        let _ = unit_step(
            store, source, set, inputs.globals, out, variants, step, actor.biped(), actor, inputs.sounds,
            inputs.particles,
        );
    }
    Ok(())
}

/// Writes the mission into `scenario`: its characters, then the whole of
/// its scripts, squads and places.
#[allow(clippy::too_many_arguments)]
pub(super) fn write<R: Read + Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut MapSet<R>,
    inputs: &LevelInputs<'_>,
    campaign: &Campaign,
    halo2: &Halo2,
    scenario: &mut scenario::Converted,
    out: &mut Objects,
    variants: &mut BTreeMap<TagKey, String>,
    step: &mut LevelStep,
) -> Result<h3_mission::Report, String> {
    encounter_characters(store, source, set, out, variants, step, Encounter::Palette)?;
    let mut written: BTreeSet<TagKey> = out.written.keys().chain(inputs.sounds).cloned().collect();
    written.extend(text(store, set, campaign));
    h3_mission::write(scenario, &set.main, &campaign.mission, &slots(campaign), &written, halo2)
        .map_err(|e| e.to_string())
}

/// The mission's chapter titles, which the strings step wrote.
fn text<R: Read + Seek>(store: &mut Store, set: &MapSet<R>, campaign: &Campaign) -> Option<TagKey> {
    let titles = campaign.mission.scenario.root.tag_ref("chapter_title_strings")?;
    let path = set.main.tag_name(titles.datum)?;
    let key = h3_convert::structure::key(Game::Halo3.prefix(), FourCC(*b"unic"), path);
    TagSource::read(store.repo(), &key).ok().flatten()?;
    Some(key)
}

/// The scenario's structures in order. An opening of one structure is the
/// source's own, with nothing joined to it.
fn slots(campaign: &Campaign) -> Vec<Slot> {
    let mut slots = Vec::new();
    if campaign.slots.is_empty() || campaign.direct_opening() {
        let opening = &campaign.opening;
        let members = opening.members.iter().map(|m| {
            let source = &campaign.mission.bsps[m.bsp_index];
            Member { bsp: m.bsp_index, clusters: 0..source.clusters as usize, sectors: Some(0..usize::from(u16::MAX)) }
        });
        slots.push(Slot { zone: opening.zone_index, members: members.collect() });
    }
    slots.extend(campaign.slots.iter().map(|slot| Slot {
        zone: slot.zone,
        members: slot
            .geometry
            .members
            .iter()
            .map(|m| Member { bsp: m.source.bsp_index, clusters: m.clusters.clone(), sectors: m.sectors.clone() })
            .collect(),
    }));
    slots
}

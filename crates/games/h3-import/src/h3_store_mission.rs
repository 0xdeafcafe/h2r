//! A mission translated whole (docs/games/h3/missions.md): what the level
//! step hands `h3_mission`, and what it does with the answer.
//!
//! The scripts are compiled against Halo 2's own builtins, which are in its
//! `default.xbe`. Without that file a mission is written as before, each
//! encounter linked by hand.

use super::*;
use h3_mission::films::{Cast, Films};
use h3_mission::ground::{Member, Slot};
use h3_mission::halo2::Halo2;
use h3_mission::lines::Lines;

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
/// its scripts, squads, places and lines.
#[allow(clippy::too_many_arguments)]
pub(super) fn write<R: Read + Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut MapSet<R>,
    inputs: &LevelInputs<'_>,
    campaign: &Campaign,
    halo2: &Halo2,
    films: Films,
    scenario: &mut scenario::Converted,
    out: &mut Objects,
    variants: &mut BTreeMap<TagKey, String>,
    step: &mut LevelStep,
) -> Result<h3_mission::Report, String> {
    encounter_characters(store, source, set, out, variants, step, Encounter::Palette)?;
    graphs(store, source, set, inputs, campaign, out, variants, step);
    let mut written: BTreeSet<TagKey> = out.written.keys().chain(inputs.sounds).cloned().collect();
    written.extend(text(store, set, campaign));
    let lines = Lines::read(&mut set.main, &campaign.mission, &written).unwrap_or_else(|why| {
        out.losses.push((scenario.key.clone(), format!("no line is said: the mission's dialogue did not read: {why}")));
        Lines::default()
    });
    let before = scenario.clone();
    let report = h3_mission::write(scenario, &set.main, &campaign.mission, &slots(campaign), &written, halo2, lines, films)
        .map_err(|e| e.to_string())?;
    let Some(dialogue) = &report.dialogue else { return Ok(report) };
    let key = &dialogue.tag.key;
    match store.put_built(source, CONVERTER, dialogue) {
        Ok(put) => {
            step.objects.add(&put);
            note_variant(variants, key, &put);
            out.written.insert(key.clone(), tags::repo::format::encode(&dialogue.tag));
            Ok(report)
        }
        // The scenario would name a tag that is not there.
        Err(why) => {
            *scenario = before;
            Err(format!("{key} is not stored: {why}"))
        }
    }
}

/// Converts the animation graphs the mission's scripts play that no object of
/// the level brought: a vignette has its own. One that does not convert costs
/// the animations in it.
#[allow(clippy::too_many_arguments)]
fn graphs<R: Read + Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut MapSet<R>,
    inputs: &LevelInputs<'_>,
    campaign: &Campaign,
    out: &mut Objects,
    variants: &mut BTreeMap<TagKey, String>,
    step: &mut LevelStep,
) {
    // Scripts that can not be read fail the mission, which says why.
    let Ok(named) = h3_mission::graphs(&campaign.mission) else { return };
    for path in named {
        let key = h3_convert::structure::key(Game::Halo3.prefix(), FourCC(*b"jmad"), &path);
        if out.written.contains_key(&key) {
            continue;
        }
        match graph(set, inputs.sounds, &path) {
            Ok((built, lost)) => match store.put_built(source, CONVERTER, &built) {
                Ok(put) => {
                    step.objects.add(&put);
                    note_variant(variants, &key, &put);
                    out.written.insert(key.clone(), tags::repo::format::encode(&built.tag));
                    out.losses.extend(lost.into_iter().map(|why| (key.clone(), why)));
                }
                Err(why) => out.losses.push((key, format!("not stored: {why}"))),
            },
            Err(why) => out.losses.push((key, format!("not converted, and what plays it does not: {why}"))),
        }
    }
}

/// Converts the effects the mission's scripts set off, which nothing else in
/// the level names: its explosions and falling rocks.
#[allow(clippy::too_many_arguments)]
pub(super) fn effects<R: Read + Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut MapSet<R>,
    inputs: &LevelInputs<'_>,
    campaign: &Campaign,
    out: &mut Objects,
    variants: &mut BTreeMap<TagKey, String>,
    step: &mut LevelStep,
) {
    let Ok(named) = h3_mission::effects(&campaign.mission) else { return };
    let (prefix, effe) = (Game::Halo3.prefix(), h3_map::FourCc::new("effe").expect("a group"));
    for path in named {
        let key = h3_convert::structure::key(prefix, FourCC(*b"effe"), &path);
        if out.written.contains_key(&key) {
            continue;
        }
        let Some(id) = set.main.find_tag(&path, effe) else {
            out.losses.push((key, "a script sets it off and the map does not have it".into()));
            continue;
        };
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut sound = |set: &mut MapSet<R>, id| exported_sound(inputs.sounds, set, id);
            arsenal::convert_refs(set, prefix, inputs.globals, Some(&mut sound), &key, &[(effe, id)], inputs.particles)
        }));
        let Ok(converted) = done else {
            out.losses.push((key, "a script sets it off and its conversion panicked".into()));
            continue;
        };
        out.materials.extend(converted.materials);
        out.losses.extend(converted.losses);
        for t in &converted.tags {
            if out.written.contains_key(&t.key) {
                continue;
            }
            let put = t.to_store().map_err(|e| e.to_string());
            let put = put.and_then(|built| Ok((store.put_built(source, CONVERTER, &built).map_err(|e| e.to_string())?, built)));
            match put {
                Ok((put, built)) => {
                    step.objects.add(&put);
                    note_variant(variants, &t.key, &put);
                    out.written.insert(t.key.clone(), tags::repo::format::encode(&built.tag));
                }
                Err(why) => out.losses.push((t.key.clone(), format!("not stored: {why}"))),
            }
        }
    }
}

/// One graph by its path, and what it loses.
fn graph<R: Read + Seek>(set: &mut MapSet<R>, sounds: &BTreeSet<TagKey>, path: &str) -> Result<(Built, Vec<String>), String> {
    let jmad = h3_map::FourCc::new("jmad").expect("a group");
    let id = set.main.find_tag(path, jmad).ok_or("the map does not have it")?;
    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut sound = |set: &mut MapSet<R>, id| exported_sound(sounds, set, id);
        h3_convert::characters::graph_out(set, id, Game::Halo3.prefix(), Some(&mut sound))
    }));
    let (graph, lost) = done.map_err(|_| "the conversion panicked")?.map_err(|e| e.to_string())?;
    Ok((graph.to_store().map_err(|e| e.to_string())?, lost))
}

/// The mission's chapter titles and the words of its lines, which the strings
/// step wrote.
fn text<R: Read + Seek>(store: &mut Store, set: &MapSet<R>, campaign: &Campaign) -> Vec<TagKey> {
    let lists = ["chapter_title_strings", "subtitle_strings"].into_iter().filter_map(|field| {
        let list = campaign.mission.scenario.root.tag_ref(field)?;
        let path = set.main.tag_name(list.datum)?;
        let key = h3_convert::structure::key(Game::Halo3.prefix(), FourCC(*b"unic"), path);
        TagSource::read(store.repo(), &key).ok().flatten()?;
        Some(key)
    });
    lists.collect()
}

/// The scenario's structures in order. An opening of one structure is the
/// source's own, with nothing joined to it.
fn slots(campaign: &Campaign) -> Vec<Slot> {
    let mut slots = Vec::new();
    let shared = |zone| campaign.reached.sharers(zone);
    if campaign.slots.is_empty() || campaign.direct_opening() {
        let opening = &campaign.opening;
        let members = opening.members.iter().map(|m| {
            let source = &campaign.mission.bsps[m.bsp_index];
            Member { bsp: m.bsp_index, clusters: 0..source.clusters as usize, sectors: Some(0..usize::from(u16::MAX)), whole: true }
        });
        slots.push(Slot { zone: opening.zone_index, shared: shared(opening.zone_index), members: members.collect() });
    }
    slots.extend(campaign.slots.iter().map(|slot| Slot {
        zone: slot.zone,
        shared: shared(slot.zone),
        members: slot
            .geometry
            .members
            .iter()
            .zip(&slot.full)
            .map(|(m, &whole)| Member { bsp: m.source.bsp_index, clusters: m.clusters.clone(), sectors: m.sectors.clone(), whole })
            .collect(),
    }));
    slots
}

/// Converts what the mission's films are made of: each one's cameras, and
/// everybody in them as scenery with the clips of their scenes. One that
/// does not convert is missing from the film, and named. Before the
/// materials, since the actors' models name some.
#[allow(clippy::too_many_arguments)]
pub(super) fn films<R: Read + Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut MapSet<R>,
    campaign: &Campaign,
    scenario: &TagKey,
    out: &mut Objects,
    variants: &mut BTreeMap<TagKey, String>,
    step: &mut LevelStep,
) -> Films {
    let prefix = Game::Halo3.prefix();
    let (mut films, lost) = Films::read(&mut set.main, &campaign.mission.scenario.root);
    out.losses.extend(lost.into_iter().map(|why| (scenario.clone(), why)));
    for film in films.all.iter().flatten() {
        let made = h3_convert::films::cameras(film, prefix).map_err(|e| e.to_string());
        let stored = made.and_then(|(cameras, lost)| {
            out.losses.extend(lost.into_iter().map(|why| (cameras.key.clone(), why)));
            put_chain(store, source, std::slice::from_ref(&cameras), out, variants, step)
        });
        if let Err(why) = stored {
            out.losses.push((scenario.clone(), format!("the film {} is skipped: {why}", film.path)));
        }
    }
    let (said, lost) = match h3_map::campaign::scripts::Program::read(&campaign.mission.scenario.root) {
        Ok(program) => h3_mission::films::said(&mut set.main, &films, &program),
        Err(why) => (Default::default(), vec![format!("nobody's mouth moves in the films: {why}")]),
    };
    out.losses.extend(lost.into_iter().map(|why| (scenario.clone(), why)));
    for ((object, look), roles) in h3_mission::films::wanted(&films.all) {
        let mut graphs: Vec<_> = roles.iter().filter_map(|r| r.1).collect();
        graphs.sort_unstable();
        graphs.dedup();
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            h3_convert::films::actor(set, object, &look, &graphs, &said, prefix)
        }));
        let played = match done {
            Ok(Ok(played)) => played,
            failed => {
                let why = failed.map_or_else(|_| "the conversion panicked".to_owned(), |f| f.err().map(|e| e.to_string()).unwrap_or_default());
                let who = set.main.tag_name(object).unwrap_or_default();
                out.losses.push((scenario.clone(), format!("{who} is missing from {} scenes of films: {why}", roles.len())));
                continue;
            }
        };
        if let Err(why) = put_chain(store, source, &played.object.tags, out, variants, step) {
            out.losses.push((played.object.key.clone(), format!("not stored, and missing from the films: {why}")));
            continue;
        }
        out.materials.extend(played.object.materials);
        out.losses.extend(played.object.losses);
        for (role, graph) in roles {
            let graph = graph.and_then(|g| graphs.binary_search(&g).ok()).and_then(|i| played.graphs[i].clone());
            films.cast.insert(role, Cast { object: played.object.key.clone(), graph });
        }
    }
    film_screens(store, source, set, scenario, &mut films, out, variants, step);
    films
}

/// Converts the camera whose picture the screens in the films show: one
/// object, and a graph that moves it for each film.
#[allow(clippy::too_many_arguments)]
fn film_screens<R: Read + Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut MapSet<R>,
    scenario: &TagKey,
    films: &mut Films,
    out: &mut Objects,
    variants: &mut BTreeMap<TagKey, String>,
    step: &mut LevelStep,
) {
    use h3_convert::films::{screen_camera, screens};
    let prefix = Game::Halo3.prefix();
    let mut graphs = Vec::new();
    for (i, film) in films.all.iter().enumerate() {
        let Some(film) = film else { continue };
        match screens(film, prefix) {
            Ok(graph) => graphs.extend(graph.map(|g| (i, g))),
            Err(why) => out.losses.push((scenario.clone(), format!("the screens in the film {} are not filmed: {why}", film.path))),
        }
    }
    if graphs.is_empty() {
        return;
    }
    let lost = |why: String| (scenario.clone(), format!("the screens in {} films are not filmed: {why}", graphs.len()));
    let camera = match screen_camera(set, prefix) {
        Some(Ok(camera)) => camera.object,
        Some(Err(why)) => return out.losses.push(lost(why.to_string())),
        None => return out.losses.push(lost("the mission has no camera for them".to_owned())),
    };
    if let Err(why) = put_chain(store, source, &camera.tags, out, variants, step) {
        return out.losses.push(lost(why));
    }
    out.materials.extend(camera.materials);
    out.losses.extend(camera.losses);
    for (i, graph) in &graphs {
        match put_chain(store, source, std::slice::from_ref(graph), out, variants, step) {
            Ok(()) => {
                films.screens.insert(*i, Cast { object: camera.key.clone(), graph: Some(graph.key.clone()) });
            }
            Err(why) => out.losses.push((graph.key.clone(), format!("not stored, and the film's screens are not filmed: {why}"))),
        }
    }
}

/// Stores tags that are not stored yet: of two of one key the first is kept.
fn put_chain(
    store: &mut Store,
    source: &Source,
    tags: &[h3_convert::objects::Out],
    out: &mut Objects,
    variants: &mut BTreeMap<TagKey, String>,
    step: &mut LevelStep,
) -> Result<(), String> {
    for t in tags {
        if out.written.contains_key(&t.key) {
            continue;
        }
        let built = t.to_store().map_err(|e| format!("{}: {e}", t.key))?;
        let put = store.put_built(source, CONVERTER, &built).map_err(|e| format!("{}: {e}", t.key))?;
        step.objects.add(&put);
        note_variant(variants, &t.key, &put);
        out.written.insert(t.key.clone(), tags::repo::format::encode(&built.tag));
    }
    Ok(())
}

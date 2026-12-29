//! Objects: every scenery, machine, control, crate and creature of the map
//! with the model, collision, physics and animation under it, the skies with
//! what is attached to them, the sound and effect scenery, and the effects.

use std::collections::BTreeMap;

use h3_convert::objects::{ModelLayouts, Out, convert_level_object, convert_sky_with_children};
use h3_convert::scenario::{Object, SkyAttachment};
use h3_convert::{arsenal, effect_scenery, sound_scenery};
use h3_import::h3_store_level::content_of;
use h3_map::{FourCc, TagId};
use import_check::Faults;
use map::FourCC;
use tags::repo::TagKey;

use crate::disc::{PREFIX, Set, Source, content, scenario_source};

crate::every_map!("objects", check);

fn check(source: &Source, stem: &str, f: &mut Faults) {
    let Some(mut set) = f.ok("opening the map", source.set(stem)) else { return };
    let Some(globals) = f.ok("the global materials", source.globals(&mut set)) else { return };
    let Some(particles) = f.ok("Halo 2's particle shaders", source.particles()) else { return };

    skies(&mut set, stem, f);
    let mut converted = 0usize;
    for group in ["scen", "mach", "ctrl", "bloc", "crea"] {
        for (id, name) in tags_of(&set, group) {
            let at = format!("{name}.{group}");
            let done = f.attempt(&at, || {
                // Each with a table of its own: the import converts one
                // again when two want a shared model laid out two ways.
                let mut layouts = ModelLayouts::default();
                convert_level_object(&mut set, id, PREFIX, &globals, Some(&mut sound), Some(particles), &mut layouts)
            });
            let Some(object) = done else { continue };
            converted += 1;
            lay_out(&at, &object.tags, f);
        }
    }
    for (id, name) in tags_of(&set, "ssce") {
        let at = format!("{name}.ssce");
        let done = f.attempt(&at, || {
            let read = sound_scenery::read(&mut set.main, id, PREFIX)?;
            sound_scenery::convert(&read, PREFIX, &|_| true)
        });
        if let Some(c) = done {
            converted += 1;
            lay_out(&at, &[c.out], f);
        }
    }
    for (id, name) in tags_of(&set, "efsc") {
        let at = format!("{name}.efsc");
        let Some(read) = f.attempt(&at, || effect_scenery::read(&mut set.main, id, PREFIX)) else { continue };
        let effe = FourCc::new("effe").expect("fourcc");
        let refs: Vec<(FourCc, TagId)> = read.effects.iter().map(|(_, id)| (effe, *id)).collect();
        let effects = f.attempt(&at, || {
            Ok::<_, String>(arsenal::convert_refs(&mut set, PREFIX, &globals, Some(&mut sound), &read.key, &refs, Some(particles)))
        });
        let Some(effects) = effects else { continue };
        lay_out(&at, &effects.tags, f);
        if let Some(c) = f.attempt(&at, || effect_scenery::convert(&read, &effects.keys)) {
            converted += 1;
            lay_out(&at, &[c.out], f);
        }
    }
    let library = f.attempt("the effects", || {
        Ok::<_, String>(arsenal::effect_library(&mut set, PREFIX, &globals, Some(&mut sound), Some(particles), |_| false))
    });
    if let Some(library) = library {
        for (key, why) in library.errors {
            f.add(format!("{key}: {why}"));
        }
        f.note(format!("{converted} object(s), {} tag(s) of effects", library.tags.len()));
        lay_out("the effects", &library.tags, f);
    }
}

/// Each sky the scenario names, with the scenery it carries.
fn skies(set: &mut Set, stem: &str, f: &mut Faults) {
    let Some((src, _)) = f.attempt("the scenario", || scenario_source(set)) else { return };
    let fallback = content_of(&content(), stem).unwrap_or_default().sky_fallback;
    let mut children = BTreeMap::<usize, Vec<SkyAttachment>>::new();
    for row in src.sky_attachments.iter().filter(|row| row.unsupported.is_none()) {
        children.entry(row.sky_index).or_default().push(row.clone());
    }
    for (n, sky) in src.skies.iter().enumerate() {
        let Some(sky) = sky else { continue };
        let at = format!("sky {n} ({})", sky.path);
        let Some(id) = find(set, sky) else {
            f.add(format!("{at}: not in the map"));
            continue;
        };
        let rows = children.get(&n).map_or(&[][..], Vec::as_slice);
        if let Some((object, _)) = f.attempt(&at, || convert_sky_with_children(set, id, PREFIX, fallback, rows)) {
            lay_out(&at, &object.tags, f);
        }
    }
}

fn find(set: &Set, o: &Object) -> Option<TagId> {
    set.main.find_tag(&o.path, FourCc::new(&o.group)?)
}

fn tags_of(set: &Set, group: &str) -> Vec<(TagId, String)> {
    let ids = set.main.tags_of_group(FourCc::new(group).expect("fourcc"));
    ids.into_iter().filter_map(|id| Some((id, set.main.tag_name(id)?.to_owned()))).collect()
}

/// Every sound taken as stored: the sounds have a part of their own.
fn sound(set: &mut Set, id: TagId) -> Result<TagKey, String> {
    let group = set.main.tag_group(id).map_err(|e| e.to_string())?.to_string();
    let name = set.main.tag_name(id).ok_or("a sound with no name")?;
    let code = match group.as_str() {
        "lsnd" => FourCC(*b"lsnd"),
        "snd!" => FourCC(*b"snd!"),
        _ => return Err(format!("{name}: unexpected sound group {group}")),
    };
    Ok(h3_assets::sounds::key_or_prefixed(code, name))
}

fn lay_out(at: &str, tags: &[Out], f: &mut Faults) {
    for tag in tags {
        f.attempt(format!("{at}: {}", tag.key), || tag.to_store().map(|_| ()));
    }
}

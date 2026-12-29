//! The structures, lightmaps, scenario and scripts of a level, and the tags
//! only the level has.

use std::collections::BTreeSet;

use h1_import::import::unstored::Sources;
use import_check::Faults;
use map::FourCC;
use tags::repo::TagKey;

crate::every_map! { "level", crate::level::check }

fn check(source: &Sources, stem: &str, faults: &mut Faults) {
    let converted = faults.attempt("the level", || source.level(stem).map_err(|e| format!("{e:#}")));
    let Some(level) = converted else { return };
    let made: BTreeSet<&TagKey> = level.tags.iter().map(|t| &t.tag.key).collect();
    let structures = made.iter().filter(|k| k.group == FourCC(*b"sbsp")).count();
    faults.note(format!("{structures} structure(s), {} tags of its own, {} named", made.len(), level.reaches.len()));
    if !made.contains(&level.scenario) {
        faults.add(format!("{} was not made", level.scenario));
    }
    if structures == 0 {
        faults.add("the level has no structure");
    }
    // The level's structures and lightmaps are made here or nowhere.
    for key in level.reaches.iter().filter(|k| [*b"sbsp", *b"ltmp"].contains(&k.group.0) && !made.contains(k)) {
        faults.add(format!("the level names {key}, which was not made"));
    }
}

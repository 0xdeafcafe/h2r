//! The Halo 3 import as a whole, one level a test, into a store of its own
//! that is read back: the second layer of `cargo xtask import-check`
//! (docs/tools/import-check/import-check.md).
//!
//! The store is a temporary one that links to the extracted Halo 2 in
//! `$H2_TAGS` (else the game's own data), which is only read. The disc is
//! `$H3_ISO` (else `disc/halo3.iso`), the map packs `$H3X` (else
//! `disc/h3x`).

#[path = "../common/maps.rs"]
mod maps;

mod disc;
mod kept;
mod read_back;

pub(crate) use maps::every_map;

use std::path::Path;

use h3_import::h3_store_import::{MapReport, Request, Summary, import};
use import_check::Faults;
use import_check::store::Data;

use disc::Source;

fn install(files: tags::defs::Files) {
    tags::defs::install(files);
    h2_game::register();
    h1_game::register();
    h3_game::register();
}
tag_defs_data::install_for_tests!(crate::install);

every_map! { "whole", crate::check }

/// The mission whose Chief and player globals serve a film level that has
/// none of its own.
const LEADS_THE_FILMS: &str = "010_jungle";

/// Imports `stem`, reads back what the store holds of it, builds it under
/// each sandbox and imports it again, which must change nothing.
fn check(source: &Source, stem: &str, faults: &mut Faults) {
    let Some(data) = faults.ok("the temporary data directory", source.store(stem)) else { return };
    let mut maps = vec![stem.to_owned()];
    if h3_map::campaign::cutscene_level(stem) {
        maps.insert(0, LEADS_THE_FILMS.to_owned());
    }
    let Some(sum) = faults.ok("the import did not start", imported(source, &data, &maps, false)) else { return };
    let Some(map) = report(&sum, stem, faults) else { return };
    if let Some(why) = &map.failed {
        faults.add(format!("not imported: {why}"));
        return;
    }
    for why in &map.level.refused {
        faults.add(format!("not entered: {why}"));
    }
    faults.note(format!("{} loss(es)", map.losses.len()));
    read_back::errors(&data, stem, faults);
    let Some(before) = read_back::level(&data, stem, faults) else { return };
    read_back::sandboxes(&data, stem, faults);

    let Some(again) = faults.ok("the second import did not start", imported(source, &data, &maps, false)) else { return };
    for m in again.maps.iter().filter(|m| !m.skipped || !m.refreshed.is_empty() || m.failed.is_some()) {
        faults.add(format!("a second import converted again: {}", m.line()));
    }
    before.unchanged("a second import", &data, faults);
}

/// The import of `maps` into `data`, what it said in the log.
fn imported(source: &Source, data: &Data, maps: &[String], force: bool) -> Result<Summary, String> {
    imported_with(source, data, maps, force, source.loose())
}

/// [`imported`] with `loose` the map packs' files.
fn imported_with(source: &Source, data: &Data, maps: &[String], force: bool, loose: &[std::path::PathBuf]) -> Result<Summary, String> {
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(3).expect("the repository").join("content");
    let request = Request { iso: source.disc(), data: data.path(), maps, content: &content, force, dry_run: false, verbose: false, loose };
    import(&request, &mut |line| println!("{line}")).map_err(|e| format!("{e:#}"))
}

/// The report of `stem`, or its absence as a fault.
fn report<'a>(sum: &'a Summary, stem: &str, faults: &mut Faults) -> Option<&'a MapReport> {
    let map = sum.maps.iter().find(|m| m.stem == stem);
    if map.is_none() {
        faults.add("the import reports nothing of the level");
    }
    map
}

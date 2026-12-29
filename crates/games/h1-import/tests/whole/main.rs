//! The Halo 1 import as a whole, one level a test, into a store of its own
//! that is read back: the second layer of `cargo xtask import-check`
//! (docs/tools/import-check/import-check.md).
//!
//! The store is a temporary one that links to the extracted Halo 2 in
//! `$H2_TAGS` (else the game's own data), which is only read.

mod disc;
mod kept;
#[path = "../common/maps.rs"]
mod maps;
mod read_back;

pub(crate) use maps::every_map;

use std::path::PathBuf;

use h1_import::import::{LevelResult, Request, SourceReport, import};
use import_check::Faults;
use import_check::store::Data;

use disc::Paths;

fn install(files: tags::defs::Files) {
    tags::defs::install(files);
    h2_game::register();
    h1_game::register();
    h3_game::register();
}
tag_defs_data::install_for_tests!(crate::install);

every_map! { "whole", crate::check }

/// Imports `stem`, reads back what the store holds of it, builds it under
/// each sandbox and imports it again, which must change nothing.
fn check(source: &Paths, stem: &str, faults: &mut Faults) {
    let Some(data) = faults.ok("the temporary data directory", disc::store(source, stem)) else { return };
    let Some(report) = imported(source, &data, stem, &source.ce, faults) else { return };
    match &report.result {
        LevelResult::Entered => {}
        LevelResult::Refused(why) => why.iter().for_each(|why| faults.add(format!("not entered: {why}"))),
        LevelResult::Skipped(why) => faults.add(format!("not converted into an empty store: {why}")),
    }
    let listed = read_back::errors(&data, faults);
    if report.errors > listed {
        faults.add(format!("{} conversion error(s), and the store lists {listed}", report.errors));
    }
    let Some(before) = read_back::level(&data, stem, faults) else { return };
    read_back::sandboxes(&data, stem, faults);

    let Some(again) = imported(source, &data, stem, &source.ce, faults) else { return };
    if !matches!(again.result, LevelResult::Skipped(_)) {
        faults.add(format!("a second import converted again: {}", again.line()));
    }
    before.unchanged("a second import", &data, faults);
}

/// The report of an import of `stem` alone, with `ce` the folders of Halo
/// PC maps. What it says goes in the log.
fn imported(source: &Paths, data: &Data, stem: &str, ce: &[PathBuf], faults: &mut Faults) -> Option<SourceReport> {
    let only = [stem.to_owned()];
    let request = Request {
        iso: Some(&source.iso),
        ce,
        data: data.path(),
        h2_disc: &source.halo2_disc,
        force: false,
        only: &only,
        need_halo2: true,
        dry_run: false,
        verify_memo: false,
    };
    let done = import(&request, &mut |line| println!("{line}")).map_err(|e| format!("{e:#}"));
    let report = faults.ok("the import did not start", done)?.sources.into_iter().find(|s| s.stem == stem);
    if report.is_none() {
        faults.add("the import reports nothing of the level");
    }
    report
}

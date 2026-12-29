//! A level that fails keeps the import it had.
//!
//! One map of the map packs stands for all: its file can be broken, a
//! map's inside the disc cannot. That a conversion failing halfway gives
//! back what it replaced is a test of its own, with no disc
//! (`a_failed_conversion_leaves_the_level_as_it_was_imported_before`).

use std::path::PathBuf;

use import_check::Faults;

use crate::disc::Source;
use crate::{imported_with, read_back, report};

#[test]
#[ignore = "reads the Halo 3 map packs: cargo xtask import-check"]
fn map_chillout() {
    crate::disc::run("kept", "chillout", check);
}

fn check(source: &Source, stem: &str, faults: &mut Faults) {
    let Some(data) = faults.ok("the temporary data directory", source.store(&format!("kept-{stem}"))) else { return };
    let file = data.path().join(format!("{stem}.map"));
    let Some(whole) = source.loose().iter().find(|p| p.file_stem().is_some_and(|s| s.eq_ignore_ascii_case(stem))) else {
        faults.add(format!("{stem} is in no map pack"));
        return;
    };
    let Some(length) = faults.ok("a copy of the map", std::fs::copy(whole, &file)) else { return };
    // The copy in the map's place, so the import reads the one it can break.
    let loose: Vec<PathBuf> = source.loose().iter().map(|p| if p == whole { file.clone() } else { p.clone() }).collect();
    let maps = [stem.to_owned()];
    let Some(sum) = faults.ok("the import did not start", imported_with(source, &data, &maps, false, &loose)) else { return };
    if let Some(why) = report(&sum, stem, faults).and_then(|m| m.failed.as_ref()) {
        faults.add(format!("not imported: {why}"));
        return;
    }
    let Some(before) = read_back::level(&data, stem, faults) else { return };

    for (what, bytes) in [("a map cut in half", length / 2), ("a map of nothing but its header", 0x3000)] {
        let cut = std::fs::File::options().write(true).open(&file).and_then(|f| f.set_len(bytes));
        if faults.ok("cutting the copy", cut).is_none() {
            return;
        }
        let Some(sum) = faults.ok(format!("{what} stopped the import"), imported_with(source, &data, &maps, false, &loose)) else {
            before.still_there(what, &data, faults);
            continue;
        };
        let Some(map) = report(&sum, stem, faults) else { continue };
        if map.failed.is_none() {
            faults.add(format!("{what} was imported: {}", map.line()));
        }
        if !map.kept {
            faults.add(format!("{what}: the report does not say the earlier import is kept"));
        }
        before.still_there(what, &data, faults);
    }
}

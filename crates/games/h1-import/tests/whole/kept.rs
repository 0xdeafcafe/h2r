//! A level that fails keeps the import it had.
//!
//! One Halo PC map stands for all: its file can be broken, a map's inside
//! the disc cannot.

use std::path::Path;

use h1_import::import::LevelResult;
use import_check::Faults;

use crate::disc::Paths;
use crate::{imported, read_back};

/// The bytes of a map's header, all that lists it as a level.
const HEADER: u64 = 0x800;

#[test]
#[ignore = "reads the Halo PC maps: cargo xtask import-check"]
fn map_timberland() {
    crate::disc::run("kept", "timberland", check);
}

fn check(source: &Paths, stem: &str, faults: &mut Faults) {
    let Some(data) = faults.ok("the temporary data directory", crate::disc::store(source, &format!("kept-{stem}"))) else { return };
    // The map's folder, copied: the import reads the resource maps beside it.
    let folder = data.path().join("pc-maps");
    if faults.ok("a copy of the maps", copy(&source.ce[0], &folder)).is_none() {
        return;
    }
    let ce = [folder.clone()];
    let Some(first) = imported(source, &data, stem, &ce, faults) else { return };
    if first.result != LevelResult::Entered {
        faults.add(format!("not imported: {}", first.line()));
        return;
    }
    let Some(before) = read_back::level(&data, stem, faults) else { return };

    let file = folder.join(format!("{stem}.map"));
    let Some(length) = faults.ok("the copy", std::fs::metadata(&file)).map(|m| m.len()) else { return };
    for (what, bytes) in [("a map cut in half", length / 2), ("a map of nothing but its header", HEADER)] {
        let cut = std::fs::File::options().write(true).open(&file).and_then(|f| f.set_len(bytes));
        if faults.ok("cutting the copy", cut).is_none() {
            return;
        }
        let Some(broken) = imported(source, &data, stem, &ce, faults) else { return };
        if !matches!(broken.result, LevelResult::Refused(_)) {
            faults.add(format!("{what} was imported: {}", broken.line()));
        }
        before.still_there(what, &data, faults);
    }
}

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            std::fs::copy(entry.path(), to.join(entry.file_name()))?;
        }
    }
    Ok(())
}

//! The plants its author laid on a map made here, in its builds
//! (docs/tools/scenario-edit/plants-document.md, "On a map made here").
//!
//! ```text
//! Save  ─► the map with them in its structure's cache, and sources/<map>/plants.toml
//! build ─► a new structure, which has none ─► laid again from plants.toml
//! ```
//!
//! They are all the plants such a map has, so the document says so
//! (`PlantsDoc::whole`). Their sets came into the map with the first Save.

use std::io::ErrorKind;
use std::path::Path;

use content::plants_doc::PlantsDoc;

use crate::{Error, Result};

/// Where a package keeps them: `sources/<map>/plants.toml`.
pub const FILE: &str = "plants.toml";

fn fail(e: impl std::fmt::Display) -> Error {
    Error::Plants(e.to_string())
}

/// The plants of the map that keeps `sources` (`sources/<map>` of a package);
/// `None` when nobody laid any.
pub fn read(sources: &Path) -> Result<Option<PlantsDoc>> {
    let at = sources.join(FILE);
    match hostfs::read_to_string(&at) {
        Ok(text) => PlantsDoc::parse(&text).map(Some).map_err(|e| fail(format!("{}: {e}", at.display()))),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(fail(format!("{}: {e}", at.display()))),
    }
}

/// Writes `doc` in `sources` as the plants of the map that keeps them, or
/// that it has none.
pub fn write(sources: &Path, doc: Option<&PlantsDoc>) -> Result<()> {
    let at = sources.join(FILE);
    let io = |e: std::io::Error| fail(format!("{}: {e}", at.display()));
    match doc.filter(|d| !d.plants.is_empty()) {
        Some(doc) => {
            let text = PlantsDoc { whole: true, ..doc.clone() }.to_toml().map_err(fail)?;
            content::store::write_atomic(&at, text.as_bytes()).map_err(io)
        }
        None => crate::build::remove_if_there(&at).map_err(io),
    }
}

/// `bytes`, a map as it is built, with the plants of `doc` in it, and what is
/// said of those that stand nowhere in it any more.
pub(crate) fn lay(bytes: Vec<u8>, doc: Option<&PlantsDoc>) -> Result<(Vec<u8>, Vec<String>)> {
    let Some(doc) = doc else { return Ok((bytes, Vec::new())) };
    let built = workspace::lay_plants(&bytes, doc).map_err(fail)?;
    let notes = built.report.skipped.into_iter().map(|n| format!("{SAID}{n}"));
    Ok((built.bytes, notes.collect()))
}

/// How a line of the plants' starts in a map's report.
pub(crate) const SAID: &str = "plants: ";

#[cfg(test)]
mod tests {
    use content::plants_doc::{PlantRow, Plants};

    use super::*;

    #[test]
    fn a_map_keeps_its_plants_beside_its_ground() {
        let dir = std::env::temp_dir().join(format!("starter-map-plants-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(read(&dir).unwrap(), None);
        let row = PlantRow { at: [1.0, 2.0, 0.5], up: [0.0, 0.0, 1.0], turn: 0.0, size: 0.5, tint: 0.0 };
        let doc = PlantsDoc {
            map: "field".into(),
            scenario: r"scnr:scenarios\custom\field".into(),
            plants: Plants::default().with("DECR:reeds", &[row]),
            whole: false,
        };
        write(&dir, Some(&doc)).unwrap();
        assert_eq!(read(&dir).unwrap(), Some(PlantsDoc { whole: true, ..doc.clone() }));
        std::fs::write(dir.join(FILE), "version = 99\n").unwrap();
        assert!(read(&dir).unwrap_err().to_string().contains("version 99"));
        write(&dir, Some(&PlantsDoc { plants: Plants::default(), ..doc })).unwrap();
        assert!(!dir.join(FILE).exists(), "with the last one gone, so is the document");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

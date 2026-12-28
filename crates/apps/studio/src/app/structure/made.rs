//! The packages of the maps made here, as what is built into one needs them,
//! in both builds of Studio.

use std::path::{Path, PathBuf};

use hostfs::PathExt as _;
use starter_map::placed::Placements;

use super::StructureError::{self, Failed, Invalid, Refused};
use crate::app::App;

/// The package's `report.json`, null when it has none.
pub fn read_report(dir: &Path) -> serde_json::Value {
    hostfs::read(dir.join("report.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(serde_json::Value::Null)
}

impl App {
    /// The directory of package `name`; a name that is a path is refused.
    pub fn structure_package_dir(&self, name: &str) -> Result<PathBuf, StructureError> {
        if name.is_empty() || name.contains(['/', '\\']) || name.contains("..") {
            return Err(Invalid(format!("map: {name:?} is not a package name")));
        }
        Ok(content::store::maps_dir(&self.data_root()).join(name))
    }

    /// The open package when New map made it (its directory has a
    /// `report.json`).
    pub fn structure_package(&self) -> Option<String> {
        let name = self.opened_package()?;
        let dir = self.structure_package_dir(name).ok()?;
        dir.join("report.json").fs_is_file().then(|| name.to_owned())
    }

    /// The report and the kind of package `name`, which New map made.
    /// `does` is what can only be done to such a map.
    pub(in crate::app) fn made_by_new_map(
        &self,
        name: &str,
        does: &str,
    ) -> Result<(serde_json::Value, starter_map::Kind), StructureError> {
        let dir = self.structure_package_dir(name)?;
        let report = read_report(&dir);
        if report.is_null() {
            return Err(Refused(format!(
                "{}: no report.json; {does} a map made by map.new",
                dir.display()
            )));
        }
        let kind = starter_map::Kind::parse(report["kind"].as_str().unwrap_or("multiplayer"))
            .map_err(|e| Refused(e.to_string()))?;
        Ok((report, kind))
    }

    /// Refuses while package `name` is open with edits that are not saved:
    /// `what` happens to the saved one.
    pub(in crate::app) fn saved_before(&self, name: &str, what: &str) -> Result<(), StructureError> {
        if self.opened_package() == Some(name) && self.structures_unsaved() {
            return Err(Refused(format!(
                "{name} has unsaved edits; save it first: {what} in the saved package"
            )));
        }
        Ok(())
    }

    /// The structures of the pack that stand in package `name`.
    pub fn structures_placed(&self, name: &str) -> Result<Placements, StructureError> {
        let dir = self.structure_package_dir(name)?;
        starter_map::load_placed(&dir, name).map_err(|e| Failed(e.to_string()))
    }
}

//! The `content/vr` package's `vr-tuning` item as the VR tuning of a map load
//! (docs/extensions/game/vr-head-look.md, "Tuning is content").
//!
//! Read with the grips ([`crate::vr_grip_package`]): the map loader reads the
//! package's `vr-tuning` item from the same folder and makes it the tuning in
//! force ([`frame_types::vr_tuning::set`]). A package with no such item, or one
//! that does not read, leaves the shipped defaults in force and the load logs
//! why once. Nothing in it is read by the simulation (it shapes one player's
//! input and view), so the item has client scope and peers need not agree.
use std::path::Path;

use content::package::{Kind, MANIFEST_FILE, Manifest};
use frame_types::vr_tuning::{self, VrTuning};

/// What one read of the package gave.
#[derive(Debug, Default, PartialEq)]
pub struct Loaded {
    /// The item's tuning, when one read.
    pub tuning: Option<VrTuning>,
    /// Why the package or the item did not read.
    pub problems: Vec<String>,
}

/// Reads the package in `dir`: its manifest, then the `vr-tuning` item's file
/// (the last one, when a package lists several).
pub fn load_dir(dir: &Path) -> Loaded {
    let mut out = Loaded::default();
    let manifest = std::fs::read_to_string(dir.join(MANIFEST_FILE))
        .map_err(|e| e.to_string())
        .and_then(|text| Manifest::from_toml(&text).map_err(|e| e.to_string()));
    let manifest = match manifest {
        Ok(m) => m,
        Err(e) => {
            out.problems.push(format!("{}: {e}", dir.display()));
            return out;
        }
    };
    for item in manifest.items.iter().filter(|i| i.kind == Kind::VrTuning) {
        let Some(source) = item.source.as_deref() else {
            out.problems.push("a vr-tuning item has no source".into());
            continue;
        };
        let path = dir.join(source);
        let read = std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|text| VrTuning::parse(&text));
        match read {
            Ok(tuning) => out.tuning = Some(tuning),
            Err(e) => out.problems.push(format!("{}: {e}", path.display())),
        }
    }
    out
}

/// Makes the package in `dir` the tuning in force, or the defaults when it
/// names none, and logs once what did not read.
pub fn install(dir: &Path) -> Loaded {
    let loaded = load_dir(dir);
    for problem in &loaded.problems {
        logging::gap!((), "vr tuning package: {problem}; the shipped defaults stay");
    }
    match loaded.tuning {
        Some(tuning) => vr_tuning::set(tuning),
        None => vr_tuning::reset(),
    }
    loaded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_repo_package_reads_and_equals_the_shipped_defaults() {
        let loaded = load_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/vr"));
        assert_eq!(loaded.problems, Vec::<String>::new());
        assert_eq!(loaded.tuning, Some(VrTuning::default()));
    }

    #[test]
    fn no_package_reads_nothing_and_names_why() {
        let loaded = load_dir(&std::env::temp_dir().join("h2-no-such-vr-package"));
        assert_eq!(loaded.tuning, None);
        assert_eq!(loaded.problems.len(), 1);
    }

    /// A changed tag reaches the readers: a package whose item sets a value
    /// puts it in force at the load, and a package without the item puts the
    /// defaults back.
    #[test]
    fn an_installed_item_reaches_the_reader_and_a_package_without_one_resets_it() {
        let dir = std::env::temp_dir().join(format!("h2-vr-tuning-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(MANIFEST_FILE),
            "[package]\nformat = 1\nid = \"t\"\nname = \"T\"\n\n[credit]\nauthors = [\"t\"]\n\n[[item]]\nkind = \"vr-tuning\"\nsource = \"t.yaml\"\nmaps = \"all\"\n",
        )
        .unwrap();
        std::fs::write(dir.join("t.yaml"), "format: 1\nhud:\n  distance_m: 3.0\n").unwrap();
        let loaded = install(&dir);
        assert_eq!(loaded.problems, Vec::<String>::new());
        assert_eq!(vr_tuning::get().hud.distance_m, 3.0);
        assert_eq!(vr_tuning::get().hud.width_deg, 70.0, "what the item leaves out stays default");
        std::fs::write(
            dir.join(MANIFEST_FILE),
            "[package]\nformat = 1\nid = \"t\"\nname = \"T\"\n\n[credit]\nauthors = [\"t\"]\n",
        )
        .unwrap();
        install(&dir);
        assert_eq!(vr_tuning::get(), VrTuning::default());
        std::fs::remove_dir_all(&dir).ok();
    }
}

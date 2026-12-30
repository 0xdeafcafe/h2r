//! The `content/vr` package as the stock grips of a map load
//! (docs/extensions/game/vr-head-look.md, "Editing the grip live").
//!
//! The map loader reads the package's `vr-grip` items from `content/vr` under
//! the working directory ([`DIR`]) and makes each the stock grip of its weapon
//! ([`native_render::hand_pose::set_packaged_grips`]); Studio's Save writes that
//! file, so a saved edit is the stock on the next load. A weapon the package
//! does not name keeps the measured grip of `hand_pose::measured_grip`, and
//! the load logs those weapons once as a named gap. The items were generated
//! from the measured table (`hand_pose::package` tests).
use std::path::Path;

use content::package::{Kind, MANIFEST_FILE, Manifest};
use native_render::hand_pose::Grip;
use native_render::hand_pose::package::parse_item;

/// The package's folder, under the working directory (the checkout's top).
pub const DIR: &str = "content/vr";

/// What one read of the package gave.
#[derive(Debug, Default, PartialEq)]
pub struct Loaded {
    /// Weapon path and grip of each item that read.
    pub grips: Vec<(String, Grip)>,
    /// Why the package or an item did not read.
    pub problems: Vec<String>,
}

/// Reads the package in `dir`: its manifest, then each `vr-grip` item's file.
/// A later item of the same weapon replaces an earlier one.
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
    for item in manifest.items.iter().filter(|i| i.kind == Kind::VrGrip) {
        let Some(source) = item.source.as_deref() else {
            out.problems.push("a vr-grip item has no source".into());
            continue;
        };
        let path = dir.join(source);
        let read = std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|text| parse_item(&text));
        match read {
            Ok((weapon, grip)) => out.put(weapon, grip),
            Err(e) => out.problems.push(format!("{}: {e}", path.display())),
        }
    }
    out
}

impl Loaded {
    fn put(&mut self, weapon: String, grip: Grip) {
        self.grips.retain(|(w, _)| !w.eq_ignore_ascii_case(&weapon));
        self.grips.push((weapon, grip));
    }

    /// The grips a person changed in `own` ([`content::own_vr`]), over these.
    fn put_own(&mut self, own: &Path) {
        for (path, text) in content::own_vr::changed_in(own, content::own_vr::GRIPS) {
            match parse_item(&text) {
                Ok((weapon, grip)) => self.put(weapon, grip),
                Err(e) => self.problems.push(format!("{}: {e}", own.join(path).display())),
            }
        }
    }
}

/// Makes the package in `dir`, with what a person changed in `own` over it,
/// the stock of the load, and logs once what it does not cover: each problem, then the measured weapons it has no item
/// for (their measured grip stays).
pub fn install(dir: &Path, own: Option<&Path>) -> Loaded {
    let mut loaded = load_dir(dir);
    if let Some(own) = own {
        loaded.put_own(own);
    }
    native_render::hand_pose::set_packaged_grips(loaded.grips.iter().cloned());
    for problem in &loaded.problems {
        logging::gap!((), "vr grip package: {problem}; the measured grips stay");
    }
    let missing: Vec<&str> = native_render::hand_pose::MEASURED_WEAPONS
        .iter()
        .copied()
        .filter(|w| !loaded.grips.iter().any(|(g, _)| g.eq_ignore_ascii_case(w)))
        .collect();
    if !missing.is_empty() {
        logging::gap!(
            (),
            "vr grip package: no item for {} ({}); the measured grip is the stock",
            missing.len(),
            missing.join(", ")
        );
    }
    loaded
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_render::hand_pose::measured_grip;

    #[test]
    fn the_repo_package_reads_to_every_measured_weapon() {
        let loaded = load_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/vr"));
        assert_eq!(loaded.problems, Vec::<String>::new());
        assert_eq!(
            loaded.grips.len(),
            native_render::hand_pose::MEASURED_WEAPONS.len()
        );
        for (w, g) in &loaded.grips {
            assert_eq!(Some(*g), measured_grip(w), "{w}");
        }
    }

    /// Every weapon a host can put in a hand has a grip entry: measured, a
    /// variant of a measured model, or named as unmeasured (and so on the
    /// typical grip). A new weapon in either list fails here until it is one.
    #[test]
    fn every_carried_weapon_has_a_grip_entry() {
        use native_render::hand_pose::{ALIASED_WEAPONS, UNMEASURED_WEAPONS};
        let mut paths: Vec<String> = variants::ext_weapons::TABLE
            .iter()
            .map(|w| w.path.to_owned())
            .collect();
        #[cfg(feature = "rules")]
        paths.extend(rules::weapons::LIST.iter().map(|w| w.path.to_owned()));
        assert!(paths.len() >= 3);
        for path in paths {
            let key = path.replace('/', "\\");
            let measured = measured_grip(&path).is_some();
            let unmeasured = UNMEASURED_WEAPONS.contains(&key.as_str());
            assert!(measured != unmeasured, "{path}: measured or named unmeasured, not both or neither");
            if measured {
                assert_eq!(measured_grip(&path), measured_grip(&key), "{path}");
            }
        }
        for (alias, of) in ALIASED_WEAPONS {
            assert_eq!(measured_grip(alias), measured_grip(of));
        }
    }

    #[test]
    fn no_package_reads_nothing_and_names_why() {
        let loaded = load_dir(&std::env::temp_dir().join("h2-no-such-vr-package"));
        assert!(loaded.grips.is_empty());
        assert_eq!(loaded.problems.len(), 1);
    }
}

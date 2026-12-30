//! The `content/vr` package's `vr-tuning` item as the VR tuning of a map load
//! (docs/extensions/game/vr-head-look.md, "Tuning is content").
//!
//! Read with the grips ([`crate::vr_grip_package`]): the map loader reads the
//! package's `vr-tuning` item from the same folder and makes it the tuning in
//! force ([`vr_tuning::set`]). A package with no such item, or one
//! that does not read, leaves the shipped defaults in force and the load logs
//! why once. Nothing in it is read by the simulation (it shapes one player's
//! input and view), so the item has client scope and peers need not agree.
use std::path::Path;

use content::controls::Headset;
use content::package::{Kind, MANIFEST_FILE, Manifest};
use vr_tuning::{self, VrTuning};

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

/// Only the five pointer controls override a map's VR tuning.
fn with_pointer(mut tuning: VrTuning, settings: Headset) -> VrTuning {
    tuning.menu.cursor_deg = settings.cursor_deg;
    tuning.menu.dominant_left = settings.dominant_left;
    tuning.menu.ray_width_m = settings.ray_width_m;
    tuning.menu.distance_m = settings.distance_m;
    tuning.menu.width_m = settings.width_m;
    tuning
}

/// Makes the tuning a person changed in `own` ([`content::own_vr`]) the one in
/// force, else that of the package in `dir`, or the defaults when it names
/// none, and logs once what did not read.
pub fn install(dir: &Path, own: Option<&Path>) -> Loaded {
    let mut loaded = load_dir(dir);
    if let Some((own, text)) = own.and_then(|own| Some((own, content::own_vr::changed(own, content::own_vr::TUNING)?))) {
        match VrTuning::parse(&text) {
            Ok(tuning) => loaded.tuning = Some(tuning),
            Err(e) => loaded.problems.push(format!("{}: {e}", own.join(content::own_vr::TUNING).display())),
        }
    }
    for problem in &loaded.problems {
        logging::gap!((), "vr tuning package: {problem}; the shipped defaults stay");
    }
    // Reading a map reloads the tuning file after the hosts install the
    // active controls. Keep the winning pointer settings across map loads.
    match (loaded.tuning, game_core::pointer_cursor::headset_settings()) {
        (base, Some(settings)) => vr_tuning::set(with_pointer(base.unwrap_or_default(), settings)),
        (Some(tuning), None) => vr_tuning::set(tuning),
        (None, None) => vr_tuning::reset(),
    }
    loaded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_map_keeps_its_motion_tuning_and_the_active_pointer() {
        let mut base = VrTuning::default();
        base.menu.smooth_ms = 24.0;
        base.menu.press_hold_ms = 78.0;
        base.menu.stick_threshold = 0.4;
        let settings = Headset {
            cursor_deg: 1.4, dominant_left: true, ray_width_m: 0.007,
            distance_m: 1.8, width_m: 1.3, ..Headset::default()
        };
        let tuned = with_pointer(base, settings);
        base.menu = vr_tuning::Menu {
            cursor_deg: 1.4, dominant_left: true, ray_width_m: 0.007,
            distance_m: 1.8, width_m: 1.3, ..base.menu
        };
        assert_eq!(tuned, base);
    }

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
        let loaded = install(&dir, None);
        assert_eq!(loaded.problems, Vec::<String>::new());
        assert_eq!(vr_tuning::get().hud.distance_m, 3.0);
        assert_eq!(vr_tuning::get().hud.width_deg, 70.0, "what the item leaves out stays default");
        std::fs::write(
            dir.join(MANIFEST_FILE),
            "[package]\nformat = 1\nid = \"t\"\nname = \"T\"\n\n[credit]\nauthors = [\"t\"]\n",
        )
        .unwrap();
        install(&dir, None);
        assert_eq!(vr_tuning::get(), VrTuning::default());
        std::fs::remove_dir_all(&dir).ok();
    }
}

//! The `content/sky` package's `sky-preset` items: the 3D sky's presets
//! (docs/engine/native-render/notes/2026-12-07-3d-sky.md, "Presets").
//!
//! Each item is a `tags/<name>.skyp.yaml` ([`sky_light::preset::SkyPreset`])
//! whose `maps` are the maps its sky is: the map's own preset
//! ([`default_for`], the last item that takes it). A map's environment file
//! picks one by name (`"sky": {"preset": "delta_halo"}`, [`named`]). A map
//! load resolves the pick, else the map's own, into the 3D sky's bodies
//! ([`pick_for`]); nothing here is read by the simulation.
use std::path::{Path, PathBuf};

use content::package::{Kind, MANIFEST_FILE, Manifest, Maps};
use sky_light::preset::{self, SkyPreset};

use crate::sky_light_package::{bare, takes};

/// One preset of the package.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    /// The source's name: `delta_halo` for `tags/delta_halo.skyp.yaml`.
    pub name: String,
    pub source: PathBuf,
    /// The maps whose own sky it is.
    pub maps: Maps,
    pub preset: SkyPreset,
}

/// What one read of the package gave.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Presets {
    /// The items in manifest order.
    pub items: Vec<Listed>,
    /// Why the package or an item did not read.
    pub problems: Vec<String>,
}

/// Reads every `sky-preset` item of the package in `dir`.
pub fn load_dir(dir: &Path) -> Presets {
    let mut out = Presets::default();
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
    for item in manifest.items.iter().filter(|i| i.kind == Kind::SkyPreset) {
        let Some(source) = item.source.as_deref() else {
            out.problems.push("a sky-preset item has no source".into());
            continue;
        };
        let Some(name) = preset::name_of(source) else {
            out.problems.push(format!("{source}: a sky-preset's source is a `*{}` document", preset::SUFFIX));
            continue;
        };
        let path = dir.join(source);
        match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| SkyPreset::parse(&t)) {
            Ok(preset) => out.items.push(Listed { name, source: path, maps: item.maps.clone(), preset }),
            Err(e) => out.problems.push(format!("{}: {e}", path.display())),
        }
    }
    out
}

impl Presets {
    /// The preset named `name`.
    pub fn named(&self, name: &str) -> Option<&Listed> {
        self.items.iter().find(|l| l.name == name)
    }

    /// The preset that is `map`'s own sky's (a bare or a path name): the
    /// last item whose `maps` take it.
    pub fn default_for(&self, map: &str) -> Option<&Listed> {
        let map = bare(map);
        self.items.iter().rev().find(|l| takes(&l.maps, &map))
    }
}

/// The preset a map load draws the 3D sky from, and whether the map's sky
/// is that preset's own (`SkyPreset::resolve`'s `own`): the picked one, else
/// the map's own. `Err` names a pick the package does not have.
pub fn pick_for<'a>(presets: &'a Presets, map: &str, pick: Option<&str>) -> Result<Option<(&'a Listed, bool)>, String> {
    let map = bare(map);
    match pick {
        Some(name) => {
            let l = presets.named(name).ok_or_else(|| {
                let names: Vec<&str> = presets.items.iter().map(|l| l.name.as_str()).collect();
                format!("no sky preset {name:?} in the package ({})", names.join(", "))
            })?;
            Ok(Some((l, takes(&l.maps, &map))))
        }
        None => Ok(presets.default_for(&map).map(|l| (l, true))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = "[package]\nformat = 1\nid = \"sky\"\nname = \"Sky\"\n\n\
        [[item]]\nkind = \"sky-preset\"\nsource = \"tags/delta_halo.skyp.yaml\"\nmaps = [\"coagulation\", \"05a_deltaapproach\"]\n\n\
        [[item]]\nkind = \"sky-preset\"\nsource = \"tags/earth_coast.skyp.yaml\"\nmaps = [\"zanzibar\"]\n";

    fn package(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("h2-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("tags")).unwrap();
        std::fs::write(d.join(MANIFEST_FILE), MANIFEST).unwrap();
        std::fs::write(d.join("tags/delta_halo.skyp.yaml"), "format: 1\nlabel: Delta Halo\nbodies: [{kind: ring}]\n").unwrap();
        std::fs::write(d.join("tags/earth_coast.skyp.yaml"), "format: 1\nlabel: Earth coast\nbodies: [{kind: moon}]\n").unwrap();
        d
    }

    #[test]
    fn a_map_takes_its_own_preset_and_a_pick_names_another() {
        let d = package("sky-preset-package");
        let p = load_dir(&d);
        assert_eq!(p.problems, Vec::<String>::new());
        assert_eq!(p.items.len(), 2);
        assert_eq!(p.default_for("maps/Coagulation.map").map(|l| l.name.as_str()), Some("delta_halo"));
        assert_eq!(p.default_for("zanzibar").map(|l| l.name.as_str()), Some("earth_coast"));
        assert_eq!(p.default_for("ascension"), None);
        let own = pick_for(&p, "coagulation", None).unwrap().unwrap();
        assert_eq!((own.0.name.as_str(), own.1), ("delta_halo", true));
        let other = pick_for(&p, "zanzibar", Some("delta_halo")).unwrap().unwrap();
        assert_eq!((other.0.name.as_str(), other.1), ("delta_halo", false), "a preset put on another map");
        assert!(pick_for(&p, "zanzibar", Some("nope")).unwrap_err().contains("delta_halo"));
        assert_eq!(pick_for(&p, "ascension", None), Ok(None));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_bad_item_is_named_and_the_others_still_read() {
        let d = package("sky-preset-bad");
        std::fs::write(d.join("tags/earth_coast.skyp.yaml"), "format: 1\n").unwrap();
        let p = load_dir(&d);
        assert_eq!(p.items.len(), 1);
        assert_eq!(p.problems.len(), 1, "{:?}", p.problems);
        let _ = std::fs::remove_dir_all(&d);
    }
}

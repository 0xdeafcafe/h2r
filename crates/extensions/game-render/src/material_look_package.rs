//! The `content/sky` package's `material-look` items as the per-material
//! look dials of a map load (docs/engine/native-render/material-look.md).
//!
//! The map loader reads the package ([`DIR`](crate::sky_clouds_package::DIR))
//! beside its other items and keeps every `material-look` item whose `maps`
//! take the map ([`ensure`], once per map load, from the same call as the
//! clouds'). A model's loader then asks [`shine_for`] with each material's
//! shader tag path: the last look whose glob takes it gives the dials, which
//! become the renderer's gains for that shader
//! (`native_render::material_look::add_look`) and, for `glow`, the scale of
//! its glow light ([`glow_scale`]). A package that does not read leaves the
//! map's materials as authored and the load logs why once. Nothing in it is
//! read by the simulation, so the item has client scope and peers need not
//! agree.
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use content::package::{Kind, MANIFEST_FILE, Manifest};
use material_look::{Dials, MaterialLooks};
use serde_json::{Value, json};

use crate::sky_clouds_package::{DIR, bare, takes};

/// What one read of the package gave for one map.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Loaded {
    /// The map's documents in item order, with their files.
    pub docs: Vec<(PathBuf, MaterialLooks)>,
    /// Why the package or an item did not read.
    pub problems: Vec<String>,
}

impl Loaded {
    /// The dials for the shader tag at `path`: the last document's last
    /// look that takes it.
    pub fn dials_for(&self, path: &str) -> Option<Dials> {
        self.docs.iter().rev().find_map(|(_, doc)| doc.dials_for(path))
    }
}

/// Reads the package in `dir` for `map`: its manifest, then the file of each
/// `material-look` item that takes the map.
pub fn load_dir(dir: &Path, map: &str) -> Loaded {
    let map = bare(map);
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
    for item in manifest.items.iter().filter(|i| i.kind == Kind::MaterialLook && takes(&i.maps, &map)) {
        let Some(source) = item.source.as_deref() else {
            out.problems.push("a material-look item has no source".into());
            continue;
        };
        let path = dir.join(source);
        match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|text| MaterialLooks::parse(&text)) {
            Ok(doc) => out.docs.push((path, doc)),
            Err(e) => out.problems.push(format!("{}: {e}", path.display())),
        }
    }
    out
}

/// One map load's install.
#[derive(Clone, Debug, PartialEq)]
pub struct Installed {
    pub map: String,
    /// The map load (`render_bridge::native_map_work::generation`).
    pub generation: u64,
    /// The package's folder read.
    pub package: PathBuf,
    pub loaded: Loaded,
    /// The shader tag paths a look took, with the dials, as the model
    /// loaders met them (`state`'s `taken`).
    pub taken: Vec<(String, Dials)>,
}

static INSTALLED: Mutex<Option<Installed>> = Mutex::new(None);

/// Reads the package for `map` and keeps it, once per map load; the last
/// map's gains in the renderer are dropped. A later call for the same load
/// does nothing.
pub fn ensure(map: &str, generation: u64) {
    {
        let installed = INSTALLED.lock().unwrap_or_else(|e| e.into_inner());
        if installed.as_ref().is_some_and(|i| i.map == map && i.generation == generation) {
            return;
        }
    }
    #[cfg(feature = "gpu")]
    let package = game_core::native_map::checkout_path(DIR);
    #[cfg(not(feature = "gpu"))]
    let package = PathBuf::from(DIR);
    let loaded = load_dir(&package, map);
    for problem in &loaded.problems {
        logging::gap!((), "material look package: {problem}; {map} keeps its materials as authored");
    }
    #[cfg(feature = "gpu")]
    native_render::material_look::clear();
    *INSTALLED.lock().unwrap_or_else(|e| e.into_inner()) =
        Some(Installed { map: map.to_owned(), generation, package, loaded, taken: Vec::new() });
}

/// The dials the installed package gives the shader tag at `path`.
pub fn dials_for(path: &str) -> Option<Dials> {
    INSTALLED.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.loaded.dials_for(path).filter(|d| !d.is_neutral())
}

/// The renderer's gains for dials (thousandths; the specular, gloss and
/// reflection dials: `glow` is the light's, [`glow_scale`]).
#[cfg(feature = "gpu")]
pub fn shine_of(d: &Dials) -> shaders::psh::Shine {
    let milli = |x: f32| (x * 1000.0).round().clamp(1.0, f32::from(u16::MAX)) as u16;
    shaders::psh::Shine { specular: milli(d.specular), gloss: milli(d.gloss), reflection: milli(d.reflection) }
}

/// Gives shader tag `shader`, named `path` in the loaded map, its look's
/// gains in the renderer, when a look takes the path; records it for
/// [`state`]. Called by the model loaders for each material they meet.
#[cfg(feature = "gpu")]
pub fn register(shader: map::TagId, path: &str) {
    let Some(dials) = dials_for(path) else { return };
    let shine = shine_of(&dials);
    if !shine.is_neutral() {
        native_render::material_look::add_look(shader, shine);
    }
    let mut guard = INSTALLED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(i) = guard.as_mut().filter(|i| !i.taken.iter().any(|(p, _)| p == path)) {
        i.taken.push((path.to_owned(), dials));
    }
}

/// The glow dial of the shader tag at `path` (1: as authored).
pub fn glow_scale(path: &str) -> f32 {
    dials_for(path).map_or(1.0, |d| d.glow)
}

/// The glow dial of the shader tag with datum `shader` in the running map.
pub fn glow_scale_of_datum(shader: u32) -> f32 {
    match sim_bridge::tag_names::path_of(shader) {
        Some(path) => glow_scale(&path),
        None => 1.0,
    }
}

/// The agent's report: the files read, the shaders a look took with their
/// dials and what did not read.
pub fn state() -> Value {
    let installed = INSTALLED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let Some(i) = installed else { return json!({ "installed": false }) };
    json!({
        "installed": true,
        "map": i.map,
        "files": i.loaded.docs.iter().map(|(p, _)| p.display().to_string()).collect::<Vec<_>>(),
        "taken": i.taken.iter().map(|(p, d)| json!({
            "shader": p, "specular": d.specular, "gloss": d.gloss, "reflection": d.reflection, "glow": d.glow,
        })).collect::<Vec<_>>(),
        "problems": i.loaded.problems,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str, manifest: &str, looks: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("h2-material-look-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join(MANIFEST_FILE), manifest).unwrap();
        std::fs::write(d.join("a.looks.yaml"), looks).unwrap();
        d
    }

    const MANIFEST: &str = "[package]\nformat = 1\nid = \"sky\"\nname = \"Sky\"\n\n[[item]]\nkind = \"material-look\"\nsource = \"a.looks.yaml\"\nmaps = [\"coagulation\"]\n";
    const LOOKS: &str = "looks:\n  - shaders: ['*teleporter*']\n    specular: 1.5\n    glow: 1.2\n";

    #[test]
    fn a_map_takes_its_items_and_a_shader_its_looks_dials() {
        let d = dir("takes", MANIFEST, LOOKS);
        let got = load_dir(&d, "maps\\Coagulation.map");
        assert!(got.problems.is_empty(), "{:?}", got.problems);
        let dials = got.dials_for("objects\\multi\\teleporter\\shaders\\ring").unwrap();
        assert_eq!((dials.specular, dials.glow), (1.5, 1.2));
        assert_eq!(got.dials_for("scenarios\\shaders\\ground"), None);
        assert!(load_dir(&d, "ascension").docs.is_empty(), "another map takes none");
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn a_look_that_does_not_read_is_named_and_the_map_keeps_its_materials() {
        let d = dir("bad", MANIFEST, "looks:\n  - shaders: ['a']\n    specular: 99\n");
        let got = load_dir(&d, "coagulation");
        assert!(got.docs.is_empty());
        assert!(got.problems.iter().any(|p| p.contains("specular")), "{:?}", got.problems);
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn the_shipped_package_gives_coagulations_teleporters_a_modest_look() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/sky");
        let got = load_dir(&dir, "coagulation");
        assert!(got.problems.is_empty(), "{:?}", got.problems);
        let d = got.dials_for("objects\\multi\\teleporter\\shaders\\teleporter_ring").expect("a teleporter shader");
        assert_eq!((d.specular, d.reflection, d.gloss, d.glow), (1.5, 1.3, 1.0, 1.0));
        assert_eq!(got.dials_for("scenarios\\shaders\\multi\\halo\\coagulation\\ground"), None);
        assert!(load_dir(&dir, "ascension").docs.is_empty(), "the look is Coagulation's");
    }

    #[cfg(feature = "gpu")]
    #[test]
    fn dials_become_thousandths_and_a_neutral_look_is_neutral() {
        let s = shine_of(&Dials { specular: 1.5, gloss: 1.0, reflection: 1.3, glow: 2.0 });
        assert_eq!((s.specular, s.gloss, s.reflection), (1500, 1000, 1300));
        assert!(shine_of(&Dials::default()).is_neutral());
    }
}

//! The `content/sky` package's `sky-clouds` items as the cloud layer of a map
//! load (docs/engine/native-render/post/clouds.md, "The content item").
//!
//! The map loader reads the package ([`DIR`]) from the checkout `h2 play` was
//! built from (`game_core::native_map::checkout_path`) and
//! puts in force the last `sky-clouds` item whose `maps` take the map loaded
//! ([`sky_clouds::set`]); a map no item takes has the layer its
//! store level was converted with, or no clouds. A package that does not
//! read leaves the map without clouds and the load logs why once. Nothing in
//! it is read by the simulation, so the item has client scope and peers need
//! not agree.
//!
//! [`ensure`] installs the layer once per map load. The native world's BSP
//! load calls it (`native_world_glue`'s `load_bsp`), so every map with a
//! structure takes its layer at its first frame, whether or not a first
//! person or anything else draws. `render.clouds` on the agent reads
//! [`state`]: the layer in force, where it came from and what did not read,
//! and the renderer's side ([`sky_json`]): the sky cube's numbers and the
//! sun in force.
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use content::package::{Kind, MANIFEST_FILE, Manifest, MapScope, Maps};
use sky_clouds::{self, SkyClouds};
use serde_json::{Value, json};

/// The package's folder, under the working directory (the checkout's top).
pub const DIR: &str = "content/sky";

/// Where a map's layer came from.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Source {
    /// No item takes the map and its level has no layer that reads: no
    /// clouds.
    #[default]
    None,
    /// The package's `sky-clouds` item, by its file.
    Package(PathBuf),
    /// The level's own layer, converted at import (its `clouds.yaml`).
    Level(PathBuf),
}

impl Source {
    /// `package`, `level` or `none`.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Package(_) => "package",
            Self::Level(_) => "level",
        }
    }

    fn path(&self) -> Option<&Path> {
        match self {
            Self::None => None,
            Self::Package(p) | Self::Level(p) => Some(p),
        }
    }
}

/// What one read of the package gave for one map.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Loaded {
    /// The map's layer, when an item takes the map and reads.
    pub clouds: Option<SkyClouds>,
    /// The file [`Self::clouds`] was read from.
    pub source: Source,
    /// The sky model's painted cloud layers the layer replaces: the `shad`
    /// tag names the item lists (`sky_clouds::painted_clouds`).
    pub painted: Vec<String>,
    /// Why the package or an item did not read.
    pub problems: Vec<String>,
}

/// The map's bare name: `ascension` for `maps/Ascension.map`, or for
/// `maps\ascension` (the cache header's name is already bare).
pub(crate) fn bare(map: &str) -> String {
    let file = map.rsplit(['/', '\\']).next().unwrap_or(map);
    file.strip_suffix(".map").unwrap_or(file).to_ascii_lowercase()
}

/// The scope word a map name falls under: campaign levels start with their
/// number (`03a_oldmombasa`).
fn scope_of(map: &str) -> MapScope {
    match map {
        "mainmenu" => MapScope::Mainmenu,
        "shared" | "single_player_shared" => MapScope::Shared,
        m if m.starts_with(|c: char| c.is_ascii_digit()) => MapScope::Campaign,
        _ => MapScope::Multiplayer,
    }
}

/// Whether an item's `maps` take `map` (a bare name).
pub fn takes(maps: &Maps, map: &str) -> bool {
    match maps {
        Maps::Scope(MapScope::All) => true,
        Maps::Scope(s) => *s == scope_of(map),
        Maps::Names(names) => names.iter().any(|n| bare(n) == map),
    }
}

/// Reads the package in `dir` for `map`: its manifest, then the file of each
/// `sky-clouds` item that takes the map (the last one wins).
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
    for item in manifest.items.iter().filter(|i| i.kind == Kind::SkyClouds && takes(&i.maps, &map)) {
        let Some(source) = item.source.as_deref() else {
            out.problems.push("a sky-clouds item has no source".into());
            continue;
        };
        let path = dir.join(source);
        let read = std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|text| Ok((SkyClouds::parse(&text)?, sky_clouds::painted_clouds(&text)?)));
        match read {
            Ok((clouds, painted)) => {
                out.clouds = Some(clouds);
                out.painted = painted;
                out.source = Source::Package(path);
            }
            Err(e) => out.problems.push(format!("{}: {e}", path.display())),
        }
    }
    out
}

/// [`load_dir`], then, when no item takes the map, the cloud layer an
/// import converted from a store level's sky (`level`: the level's
/// `clouds.yaml`, docs/games/h1/assets/sky.md, "Clouds"). A package item
/// that names the map wins over the converted layer; a level whose sky has
/// no cloud layer has no file, and no clouds.
pub fn load(dir: &Path, map: &str, level: Option<&Path>) -> Loaded {
    let mut loaded = load_dir(dir, map);
    if loaded.clouds.is_some() {
        return loaded;
    }
    let Some(path) = level else {
        return loaded;
    };
    match std::fs::read_to_string(path) {
        Ok(text) => match SkyClouds::parse(&text).and_then(|c| Ok((c, sky_clouds::painted_clouds(&text)?))) {
            Ok((c, painted)) => {
                loaded.clouds = Some(c);
                loaded.painted = painted;
                loaded.source = Source::Level(path.to_path_buf());
            }
            Err(e) => loaded.problems.push(format!("{}: {e}", path.display())),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => loaded.problems.push(format!("{}: {e}", path.display())),
    }
    loaded
}

/// Makes the layer [`load`] gives for `map` the one in force (none: no
/// clouds), and logs once what did not read.
pub fn install(dir: &Path, map: &str, level: Option<&Path>) -> Loaded {
    let loaded = load(dir, map, level);
    for problem in &loaded.problems {
        logging::gap!((), "sky clouds package: {problem}; {map} draws no clouds");
    }
    sky_clouds::set(loaded.clouds);
    sky_clouds::set_painted(loaded.painted.clone());
    loaded
}

/// Each link from a loaded map to its store level's own layer
/// (`game_core::sandbox::level_clouds`), as the map load found it: the
/// boot's data root, the sandbox the map's image was built for (`None`: the
/// map is served from its own file, a disc map), and the level's file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LevelLink {
    pub data_root: Option<PathBuf>,
    pub built_for: Option<String>,
    /// `<data>/tags/<game>/levels/<stem>/clouds.yaml`; it may be absent.
    pub file: Option<PathBuf>,
}

impl LevelLink {
    /// The links for the loaded map `map` (the cache header's name).
    pub fn of(map: &str) -> Self {
        // The boot's data root comes with `gpu` (`game_core::native_map`);
        // without it there is no level store to link to.
        #[cfg(feature = "gpu")]
        let data_root = game_core::native_map::data_root();
        #[cfg(not(feature = "gpu"))]
        let data_root: Option<std::path::PathBuf> = None;
        let built_for = game_core::sandbox::loaded(map).map(|b| b.sandbox);
        let file = data_root
            .as_deref()
            .and_then(|root| game_core::sandbox::level_clouds(root, map));
        Self { data_root, built_for, file }
    }

    /// Why the map has no level file to read, the first link that is
    /// missing; `None` when it has one.
    pub fn missing(&self) -> Option<&'static str> {
        if self.file.is_some() {
            None
        } else if self.data_root.is_none() {
            Some("no data root: the boot mounted no VFS")
        } else if self.built_for.is_none() {
            Some("not served from a store level's image (a disc map)")
        } else {
            Some("the store has no level of this name")
        }
    }

    fn json(&self) -> Value {
        json!({
            "data_root": self.data_root,
            "built_for": self.built_for,
            "file": self.file,
            "file_exists": self.file.as_deref().is_some_and(Path::is_file),
            "missing": self.missing(),
        })
    }
}

/// One map load's install.
#[derive(Clone, Debug, PartialEq)]
pub struct Installed {
    pub map: String,
    /// The map load (`render_bridge::native_map_work::generation`).
    pub generation: u64,
    /// The package's folder read.
    pub package: PathBuf,
    pub level: LevelLink,
    pub loaded: Loaded,
}

static INSTALLED: Mutex<Option<Installed>> = Mutex::new(None);

/// Puts the layer of map `map` at map load `generation` in force, once per
/// load: the package's item for it, else its level's own layer, else none.
/// A later call for the same load does nothing.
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
    let package = std::path::PathBuf::from(DIR);
    let level = LevelLink::of(map);
    let loaded = install(&package, map, level.file.as_deref());
    *INSTALLED.lock().unwrap_or_else(|e| e.into_inner()) = Some(Installed {
        map: map.to_owned(),
        generation,
        package,
        level,
        loaded,
    });
}

/// `render.clouds`: the layer in force now ([`sky_clouds::get`]), the
/// last map load's install and the renderer's side (`sky`, [`sky_json`];
/// null without the GPU renderer).
pub fn state() -> Value {
    let installed = INSTALLED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut r = report(installed.as_ref(), sky_clouds::get());
    #[cfg(feature = "gpu")]
    let sky = sky_json(&native_render::clouds::sky_report());
    #[cfg(not(feature = "gpu"))]
    let sky = Value::Null;
    if let Some(o) = r.as_object_mut() {
        o.insert("sky".into(), sky);
    }
    r
}

/// The renderer's side of `render.clouds`: `cube`, the sky cube's numbers
/// (null until a cube is drawn and read back): `held` (it holds a sky),
/// `peak` and `mean` lumas (display values), `ambient` (the upper
/// hemisphere's light) and `bounce` (the horizon ring's), linear, and the
/// brightest `lobe`: its direction, heading and elevation in degrees, luma
/// and `hue` (its light at luma 1), which the clouds do not use but an
/// item's `sun_azimuth_deg` can be tuned by; `sun`, the sun the last cloud
/// frame was lit by (`source` `dynamic` or `item`, its direction, heading
/// and elevation); `noted`, the frame's noted sun (the sky tag's), which
/// lights the clouds under Dynamic only.
#[cfg(feature = "gpu")]
pub fn sky_json(r: &native_render::clouds::SkyReport) -> Value {
    use native_render::clouds::degrees_of;
    let dir = |d: [f32; 3]| {
        let (az, el) = degrees_of(d);
        json!({ "to_sun": d, "azimuth_deg": az, "elevation_deg": el })
    };
    let cube = r.stats.map(|s| {
        let mut lobe = dir(s.sun);
        if let Some(o) = lobe.as_object_mut() {
            o.insert("luma".into(), json!(s.peak));
            o.insert("hue".into(), json!(s.sun_hue));
        }
        json!({
            "held": s.valid,
            "peak": s.peak,
            "mean": s.mean,
            "ambient": s.ambient,
            "bounce": s.bounce,
            "lobe": lobe,
        })
    });
    let sun = r.sun.map(|(source, d)| {
        let mut v = dir(d);
        if let Some(o) = v.as_object_mut() {
            o.insert("source".into(), json!(source.name()));
        }
        v
    });
    json!({ "cube": cube, "sun": sun, "noted": r.noted.map(dir) })
}

/// [`state`]'s reply for `installed` with `in_force` the layer in force:
/// also the session's `clouds.*` overrides over the loaded item
/// (`sky_clouds::overrides`) and the layer in force as an item's YAML, to
/// paste into the package once tuned.
pub fn report(installed: Option<&Installed>, in_force: Option<SkyClouds>) -> Value {
    let layer = in_force.map(|c| serde_json::to_value(c).unwrap_or(Value::Null));
    let yaml = in_force.map(|c| c.to_yaml());
    let overrides: serde_json::Map<String, Value> =
        sky_clouds::overrides().into_iter().map(|(name, v)| (name.to_owned(), json!(v))).collect();
    // The painted cloud layers: whether one crossfades with the volumetric
    // layer this frame (the last frame drew it, `clouds.crossfade` is on
    // and a part of the sky is one the item lists), over which band, and
    // the toggle.
    let crossfading = sky_clouds::fading();
    let painted = json!({
        "crossfading": crossfading,
        "band_deg": in_force.filter(|_| crossfading).map(|c| [c.blend_low_deg, c.blend_high_deg]),
        "drawn_volumetric": sky_clouds::drawn(),
        "crossfade": sky_clouds::crossfade(),
    });
    let Some(i) = installed else {
        return json!({
            "map": null,
            "in_force": layer,
            "painted": painted,
            "yaml": yaml,
            "overrides": overrides,
            "source": "none",
            "path": null,
            "problems": [],
            "level": null,
            "package": null,
        });
    };
    json!({
        "map": i.map,
        "generation": i.generation,
        "in_force": layer,
        "painted": painted,
        "painted_listed": i.loaded.painted,
        "yaml": yaml,
        "overrides": overrides,
        "source": i.loaded.source.kind(),
        "path": i.loaded.source.path(),
        "problems": i.loaded.problems,
        "level": i.level.json(),
        "package": i.package,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/sky")
    }

    #[test]
    fn the_repo_package_gives_open_skies_clouds_and_closed_maps_none() {
        for map in ["ascension", "maps/Coagulation.map", "03a_oldmombasa", "05a_deltaapproach"] {
            let loaded = load_dir(&repo(), map);
            assert_eq!(loaded.problems, Vec::<String>::new(), "{map}");
            assert!(loaded.clouds.is_some(), "{map} has clouds");
        }
        for map in ["lockout", "midship", "01b_spacestation", "mainmenu"] {
            let loaded = load_dir(&repo(), map);
            assert_eq!((loaded.clouds, loaded.problems), (None, Vec::new()), "{map}");
        }
    }

    /// Each multiplayer map whose sky model draws its painted clouds as
    /// their own shader lists them (read from the disc's tags: the
    /// `two_alpha_clouds` and `sky_two_alpha_clouds` layers over each dome,
    /// clouds.md "The painted clouds"); Ascension keeps its painted cover,
    /// which is its sky's colour; Delta Tap, whose clouds are in the dome
    /// picture, draws no volumetric layer.
    #[test]
    fn each_open_map_lists_the_painted_clouds_it_replaces() {
        let sky = r"scenarios\skies\";
        let cases: [(&str, &[&str]); 8] = [
            ("coagulation", &[r"multi\halo\coagulation\shaders\coag_cloudcover"]),
            ("beavercreek", &[r"multi\halo\coagulation\shaders\coag_cloudcover"]),
            ("zanzibar", &[r"multi\zanzibar\shaders\clouds_low"]),
            ("dune", &[r"multi\zanzibar\shaders\clouds_low"]),
            ("headlong", &[r"solo\earthcity\shaders\nm_clouds_low", r"solo\earthcity\shaders\ec_misty"]),
            ("burial_mounds", &[r"multi\burial_mounds\shaders\moon_clouds"]),
            ("containment", &[r"multi\containment\shaders\sky_shq_stormcloud_noon"]),
            ("ascension", &[]),
        ];
        for (map, painted) in cases {
            let loaded = load_dir(&repo(), map);
            assert_eq!(loaded.problems, Vec::<String>::new(), "{map}");
            assert!(loaded.clouds.is_some(), "{map} has clouds");
            let want: Vec<String> = painted.iter().map(|p| format!("{sky}{p}")).collect();
            assert_eq!(loaded.painted, want, "{map}");
        }
        let tap = load_dir(&repo(), "deltatap");
        assert_eq!((tap.clouds, tap.painted), (None, Vec::new()), "delta tap keeps its painted sky alone");
    }

    /// The open maps' layers are Halo 2's painted veils made volumetric
    /// (docs/engine/native-render/notes/2026-12-07-halo-style-volumetric-clouds.md):
    /// a base well above the play space, mostly deck, low cloud types,
    /// soft-edged, see-through and graded to the painting, crossfading with
    /// it; shaped by the painted layer itself, stood up as tall banks
    /// (clouds.md, "The painted shape").
    #[test]
    fn the_open_maps_layers_are_soft_painted_veils() {
        for map in ["coagulation", "beavercreek", "zanzibar", "dune", "headlong", "burial_mounds", "containment"] {
            let c = load_dir(&repo(), map).clouds.unwrap();
            assert!(c.altitude >= 1500.0 && c.thickness >= 1000.0 && c.deck >= 0.6, "{map}: {c:?}");
            assert!(c.paint_shape == 1.0 && (0.2..=0.4).contains(&c.paint_mean), "{map}: the painted shape, mostly 70% see-through");
            assert!(c.cloud_type <= 0.6, "{map}: stratus to low cumulus, not towers");
            assert!(c.softness >= 0.8 && c.opacity > 0.0 && c.opacity <= 0.6, "{map}: a soft veil");
            assert!(c.paint > 0.0 && !c.full_res, "{map}: graded, marched at half size");
            assert!(c.blend_low_deg < c.blend_high_deg, "{map}");
        }
    }

    #[test]
    fn scope_words_take_their_maps() {
        assert!(takes(&Maps::Scope(MapScope::Campaign), "03a_oldmombasa"));
        assert!(!takes(&Maps::Scope(MapScope::Campaign), "zanzibar"));
        assert!(takes(&Maps::Scope(MapScope::Multiplayer), "zanzibar"));
        assert!(takes(&Maps::Names(vec!["Ascension".into()]), "ascension"));
        assert!(takes(&Maps::Scope(MapScope::All), "anything"));
    }

    /// A converted level's layer draws when no item names the map; an item
    /// that names it wins; a level with no file has no clouds and no
    /// problem; a file that does not read is named.
    #[test]
    fn a_converted_levels_clouds_draw_unless_an_item_names_the_map() {
        let dir = std::env::temp_dir().join(format!("h2-sky-level-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("clouds.yaml");
        std::fs::write(&file, "format: 1\ncoverage: 0.27\naltitude: 276.0\n").unwrap();
        let got = load(&repo(), "bloodgulch", Some(&file));
        assert_eq!(got.problems, Vec::<String>::new());
        assert_eq!(got.source, Source::Level(file.clone()));
        let c = got.clouds.expect("the level's layer");
        assert_eq!((c.coverage, c.altitude), (0.27, 276.0));
        let named = load(&repo(), "coagulation", Some(&file));
        assert_eq!(named.source, Source::Package(repo().join("multiplayer.clouds.yaml")));
        let named = named.clouds.unwrap();
        assert_eq!(named.coverage, load_dir(&repo(), "coagulation").clouds.unwrap().coverage);
        assert_ne!(named.altitude, 276.0, "the package's item wins");
        let none = load(&repo(), "bloodgulch", Some(&dir.join("absent.yaml")));
        assert_eq!((none.clouds, none.source, none.problems), (None, Source::None, Vec::new()));
        assert_eq!(load(&repo(), "bloodgulch", None).clouds, None);
        std::fs::write(&file, "format: 1\ncoverage: 7\n").unwrap();
        let bad = load(&repo(), "bloodgulch", Some(&file));
        assert_eq!((bad.clouds, bad.source), (None, Source::None));
        assert_eq!(bad.problems.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_package_reads_nothing_and_names_why() {
        let loaded = load_dir(&std::env::temp_dir().join("h2-no-such-sky-package"), "ascension");
        assert_eq!(loaded.clouds, None);
        assert_eq!(loaded.problems.len(), 1);
    }

    /// The first missing link names why a map has no level layer to read.
    #[test]
    fn a_level_link_names_its_first_missing_link() {
        let mut link = LevelLink::default();
        assert_eq!(link.missing(), Some("no data root: the boot mounted no VFS"));
        link.data_root = Some("/data".into());
        assert_eq!(link.missing(), Some("not served from a store level's image (a disc map)"));
        link.built_for = Some("halo1".into());
        assert_eq!(link.missing(), Some("the store has no level of this name"));
        link.file = Some("/data/tags/halo1/levels/bloodgulch/clouds.yaml".into());
        assert_eq!(link.missing(), None);
    }

    /// `render.clouds` before any map load, and after a level's layer was
    /// put in force: the layer, its source and file, and every link.
    #[test]
    fn the_report_names_the_layer_its_source_and_the_links() {
        let none = report(None, None);
        assert_eq!((none["map"].clone(), none["source"].clone(), none["in_force"].clone()), (Value::Null, json!("none"), Value::Null));
        let file = PathBuf::from("/data/tags/halo1/levels/bloodgulch/clouds.yaml");
        let layer = SkyClouds { coverage: 0.05, ..SkyClouds::default() };
        let installed = Installed {
            map: "bloodgulch".into(),
            generation: 3,
            package: "content/sky".into(),
            level: LevelLink {
                data_root: Some("/data".into()),
                built_for: Some("halo1".into()),
                file: Some(file.clone()),
            },
            loaded: Loaded {
                clouds: Some(layer),
                source: Source::Level(file.clone()),
                painted: vec![r"a\shaders\a_cloudcover".into()],
                problems: Vec::new(),
            },
        };
        let r = report(Some(&installed), Some(layer));
        assert_eq!(r["map"], "bloodgulch");
        assert_eq!(r["generation"], 3);
        assert_eq!(r["source"], "level");
        assert_eq!(r["path"], json!(file));
        assert_eq!(r["in_force"]["coverage"].as_f64().map(|c| c as f32), Some(0.05));
        let yaml = r["yaml"].as_str().expect("the layer as YAML");
        assert_eq!(SkyClouds::parse(yaml), Ok(layer), "{yaml}");
        assert!(r["overrides"].is_object());
        assert_eq!(r["level"]["built_for"], "halo1");
        assert_eq!(r["level"]["missing"], Value::Null);
        assert_eq!(r["level"]["file_exists"], false);
        assert_eq!(r["painted_listed"], json!([r"a\shaders\a_cloudcover"]));
        assert!(r["painted"]["crossfade"].is_boolean() && r["painted"]["crossfading"].is_boolean());
        // A map whose layer did not install reads none in force.
        let r = report(Some(&installed), None);
        assert_eq!(r["in_force"], Value::Null);
    }

    /// The renderer's side: nothing before a cloud frame; then the cube's
    /// numbers with the lobe's heading, and the sun in force with its own.
    #[cfg(feature = "gpu")]
    #[test]
    fn the_sky_report_names_the_cubes_numbers_and_the_sun_in_force() {
        use native_render::clouds::{SkyReport, SunSource, light::SkyStats};
        let empty = sky_json(&SkyReport::default());
        assert_eq!((empty["cube"].clone(), empty["sun"].clone(), empty["noted"].clone()), (Value::Null, Value::Null, Value::Null));
        let stats = SkyStats {
            ambient: [0.04, 0.04, 0.09],
            peak: 0.4,
            bounce: [0.05, 0.05, 0.08],
            valid: true,
            sun: [0.0, -1.0, 0.0],
            sun_hue: [1.1, 0.95, 1.2],
            mean: 0.2,
        };
        let r = sky_json(&SkyReport { stats: Some(stats), sun: Some((SunSource::Item, [1.0, 0.0, 0.0])), noted: Some([0.0, 1.0, 0.0]) });
        assert_eq!(r["cube"]["held"], true);
        assert_eq!(r["cube"]["peak"].as_f64().map(|v| v as f32), Some(0.4));
        assert_eq!(r["cube"]["lobe"]["azimuth_deg"].as_f64().map(|v| v.round()), Some(270.0));
        assert_eq!(r["cube"]["lobe"]["hue"].as_array().map(Vec::len), Some(3));
        assert_eq!(r["sun"]["source"], "item");
        assert_eq!(r["sun"]["azimuth_deg"].as_f64(), Some(0.0));
        assert_eq!(r["noted"]["azimuth_deg"].as_f64().map(|v| v.round()), Some(90.0));
    }
}

//! The map's `clds` and `wrld` tags put in force at a map load
//! (docs/engine/native-render/post/clouds.md, "The cloud tag"), and
//! `render.clouds`.
//!
//! [`ensure`] reads both tags from the guest's tag index once per map load
//! (`game_core::sky_tag_store::find`) and puts them in force
//! (`game_core::sky_tag_store::install`): the cloud layer and its painted
//! layers, and the world the day cycle moves the sun by. A map with no
//! `clds` tag takes the layer its store level was converted with (its
//! `clouds.yaml`, [`LevelLink`]), else draws no clouds. The native world's
//! BSP load calls it (`native_world_glue`'s `load_bsp`), so every map with
//! a structure takes its tags at its first frame, whether or not anything
//! else draws. A live edit of either tag is put in force by the hot-edit
//! glue (`game_core::sky_tag_store::written`), not here.
//!
//! `render.clouds` on the agent reads [`state`]: the layer in force, where
//! it came from and what did not read, the world in force, and the
//! renderer's side ([`sky_json`]): the sky cube's numbers and the sun in
//! force.
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use guest_layout::memory::GuestMemory;
use serde_json::{Value, json};
use sky_clouds::{self, SkyClouds};
use sky_light::world::SkyWorld;

/// Where a map's layer came from.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Source {
    /// No `clds` tag and no level layer that reads: no clouds.
    #[default]
    None,
    /// The map's `clds` tag, by its datum.
    Tag(u32),
    /// The level's own layer, converted at import (its `clouds.yaml`).
    Level(PathBuf),
}

impl Source {
    /// `tag`, `level` or `none`.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Tag(_) => "tag",
            Self::Level(_) => "level",
        }
    }
}

/// The level file's layer for a map with no `clds` tag: the layer when the
/// file reads, nothing when it is absent, a problem when it does not read.
pub fn level_layer(path: Option<&Path>) -> (Option<SkyClouds>, Option<String>) {
    let Some(path) = path else { return (None, None) };
    match std::fs::read_to_string(path) {
        Ok(text) => match SkyClouds::parse(&text) {
            Ok(c) => (Some(c), None),
            Err(e) => (None, Some(format!("{}: {e}", path.display()))),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (None, None),
        Err(e) => (None, Some(format!("{}: {e}", path.display()))),
    }
}

/// The level file's world for a map with no `wrld` tag, as [`level_layer`]:
/// the world when the file reads, nothing when it is absent (the default
/// planet), a problem when it does not read.
pub fn level_world(path: Option<&Path>) -> (Option<SkyWorld>, Option<String>) {
    let Some(path) = path else { return (None, None) };
    match std::fs::read_to_string(path) {
        Ok(text) => match SkyWorld::parse(&text) {
            Ok(w) => (Some(w), None),
            Err(e) => (None, Some(format!("{}: {e}", path.display()))),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (None, None),
        Err(e) => (None, Some(format!("{}: {e}", path.display()))),
    }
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
    /// `<data>/tags/<game>/levels/<stem>/world.yaml`, the level's world
    /// (`game_core::sandbox::level_world`); it may be absent.
    pub world_file: Option<PathBuf>,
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
        let world_file = data_root
            .as_deref()
            .and_then(|root| game_core::sandbox::level_world(root, map));
        Self { data_root, built_for, file, world_file }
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
            "world_file": self.world_file,
            "world_file_exists": self.world_file.as_deref().is_some_and(Path::is_file),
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
    pub source: Source,
    pub level: LevelLink,
}

static INSTALLED: Mutex<Option<Installed>> = Mutex::new(None);

/// Puts the tags of map `map` at map load `generation` in force, once per
/// load: its `clds` tag, else its level's own layer, else no clouds; its
/// `wrld` tag, else its level's own world, else the default planet. A later
/// call for the same load does nothing.
pub fn ensure(mem: &dyn GuestMemory, map: &str, generation: u64) {
    {
        let installed = INSTALLED.lock().unwrap_or_else(|e| e.into_inner());
        if installed.as_ref().is_some_and(|i| i.map == map && i.generation == generation) {
            return;
        }
    }
    let read = |at: u32, out: &mut [u8]| mem.read(at, out).is_ok();
    let mut found = game_core::sky_tag_store::find(&read).unwrap_or_else(|why| game_core::sky_tag_store::Found {
        problems: vec![why],
        ..Default::default()
    });
    let level = LevelLink::of(map);
    let (source, fallback) = match &found.clouds {
        Some(c) => (Source::Tag(c.tag.datum), None),
        None => {
            let (layer, problem) = level_layer(level.file.as_deref());
            found.problems.extend(problem);
            match (layer, &level.file) {
                (Some(layer), Some(file)) => (Source::Level(file.clone()), Some((layer, Vec::new()))),
                _ => (Source::None, None),
            }
        }
    };
    let level_world = match &found.world {
        Some(_) => None,
        None => {
            let (world, problem) = level_world(level.world_file.as_deref());
            found.problems.extend(problem);
            world
        }
    };
    game_core::sky_tag_store::install(map, &found, fallback, level_world);
    *INSTALLED.lock().unwrap_or_else(|e| e.into_inner()) =
        Some(Installed { map: map.to_owned(), generation, source, level });
}

/// `render.clouds`: the layer in force now ([`sky_clouds::get`]), the
/// last map load's install, the tags in force and the renderer's side
/// (`sky`, [`sky_json`]; null without the GPU renderer).
pub fn state() -> Value {
    let installed = INSTALLED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut r = report(installed.as_ref(), sky_clouds::get(), &game_core::sky_tag_store::in_force());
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
/// and `hue` (its light at luma 1), which the clouds do not use but a
/// tag's `sun_azimuth_deg` can be tuned by; `sun`, the sun the last cloud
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

fn hex(datum: u32) -> String {
    format!("{datum:#010x}")
}

/// [`state`]'s reply for `installed` with `in_force` the layer in force and
/// `tags` what the map's tags put in force: also the session's `clouds.*`
/// overrides over the tag's values (`sky_clouds::overrides`), the layer in
/// force as YAML, the painted layers (shader datums) and the world.
pub fn report(installed: Option<&Installed>, in_force: Option<SkyClouds>, tags: &game_core::sky_tag_store::InForce) -> Value {
    let layer = in_force.map(|c| serde_json::to_value(c).unwrap_or(Value::Null));
    let yaml = in_force.map(|c| c.to_yaml());
    let overrides: serde_json::Map<String, Value> =
        sky_clouds::overrides().into_iter().map(|(name, v)| (name.to_owned(), json!(v))).collect();
    // The painted cloud layers: whether one crossfades with the volumetric
    // layer this frame (the last frame drew it, `clouds.crossfade` is on
    // and a part of the sky is one the tag lists), over which band, and
    // the toggle.
    let crossfading = sky_clouds::fading();
    let painted = json!({
        "crossfading": crossfading,
        "band_deg": in_force.filter(|_| crossfading).map(|c| [c.blend_low_deg, c.blend_high_deg]),
        "drawn_volumetric": sky_clouds::drawn(),
        "crossfade": sky_clouds::crossfade(),
    });
    // The world: the map's `wrld` tag, else its store level's own
    // (`world.yaml`), else the default planet.
    let world_in_force = tags.world.map(|(_, w)| w).or(tags.level_world);
    let world = json!({
        "source": if tags.world.is_some() { "tag" } else if tags.level_world.is_some() { "level" } else { "none" },
        "tag": tags.world.map(|(d, _)| hex(d)),
        "in_force": world_in_force.map(|w| serde_json::to_value(w).unwrap_or(Value::Null)),
    });
    let Some(i) = installed else {
        return json!({
            "map": null,
            "in_force": layer,
            "painted": painted,
            "yaml": yaml,
            "overrides": overrides,
            "source": "none",
            "tag": null,
            "path": null,
            "problems": tags.problems,
            "live_edits": tags.live_edits,
            "world": world,
            "level": null,
        });
    };
    let path = match &i.source {
        Source::Level(p) => Some(p.clone()),
        _ => None,
    };
    json!({
        "map": i.map,
        "generation": i.generation,
        "in_force": layer,
        "painted": painted,
        "painted_listed": tags.painted.iter().map(|d| hex(*d)).collect::<Vec<_>>(),
        "yaml": yaml,
        "overrides": overrides,
        "source": i.source.kind(),
        "tag": tags.clouds.map(hex),
        "path": path,
        "problems": tags.problems,
        "live_edits": tags.live_edits,
        "world": world,
        "level": i.level.json(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use content::package::{Kind, Manifest};

    fn repo() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/sky")
    }

    /// The `content/sky` package's tag items: each map's `clds` and `wrld`
    /// sources (at most one each), and the painted layers its edits add.
    struct Package {
        clouds: Vec<(Vec<String>, SkyClouds, Vec<String>)>,
        worlds: Vec<(Vec<String>, SkyWorld)>,
        edits: Vec<(Vec<String>, Vec<String>)>,
    }

    fn names(maps: &content::package::Maps) -> Vec<String> {
        match maps {
            content::package::Maps::Names(n) => n.clone(),
            other => panic!("a sky tag item names its maps, not {other:?}"),
        }
    }

    fn package() -> Package {
        let text = std::fs::read_to_string(repo().join("package.toml")).unwrap();
        let manifest = Manifest::from_toml(&text).unwrap();
        let mut p = Package { clouds: Vec::new(), worlds: Vec::new(), edits: Vec::new() };
        for item in &manifest.items {
            let Some(source) = item.source.as_deref() else { continue };
            let text = || std::fs::read_to_string(repo().join(source)).unwrap();
            match item.kind {
                Kind::Tag if source.ends_with(".clds.yaml") => {
                    assert_eq!(item.tag.as_deref(), Some(r"sky\clouds"), "{source}");
                    let (layer, painted) = sky_clouds::tag::read_source(&text()).unwrap_or_else(|e| panic!("{source}: {e}"));
                    p.clouds.push((names(&item.maps), layer, painted));
                }
                Kind::Tag if source.ends_with(".wrld.yaml") => {
                    assert_eq!(item.tag.as_deref(), Some(r"sky\world"), "{source}");
                    let world = sky_light::world::tag::read_source(&text()).unwrap_or_else(|e| panic!("{source}: {e}"));
                    p.worlds.push((names(&item.maps), world));
                }
                Kind::Edits => {
                    let entries: Vec<serde_yaml_ng::Value> = serde_yaml_ng::from_str(&text()).unwrap();
                    let painted = entries
                        .iter()
                        .flat_map(|e| e["set"].as_sequence().cloned().unwrap_or_default())
                        .filter_map(|l| l["value"].as_str().and_then(|v| v.strip_prefix("shad:")).map(str::to_owned))
                        .collect();
                    p.edits.push((names(&item.maps), painted));
                }
                _ => {}
            }
        }
        p
    }

    impl Package {
        fn clouds_of(&self, map: &str) -> Option<(SkyClouds, Vec<String>)> {
            let (_, layer, painted) = self.clouds.iter().find(|(m, ..)| m.iter().any(|n| n == map))?;
            let mut painted = painted.clone();
            for (maps, more) in &self.edits {
                if maps.iter().any(|n| n == map) {
                    painted.extend(more.iter().cloned());
                }
            }
            Some((*layer, painted))
        }
    }

    /// A map is in at most one item of each group's: a second tag at the
    /// same path would stop the map's build.
    #[test]
    fn each_map_takes_one_clds_and_one_wrld_tag_at_most() {
        let p = package();
        for (what, lists) in [
            ("clds", p.clouds.iter().map(|c| &c.0).collect::<Vec<_>>()),
            ("wrld", p.worlds.iter().map(|w| &w.0).collect()),
        ] {
            let mut seen = std::collections::BTreeSet::new();
            for map in lists.into_iter().flatten() {
                assert!(seen.insert(map.clone()), "{map} takes two {what} tags");
            }
        }
    }

    /// Every Halo 2 level by its map file's stem: the retail disc's
    /// campaign and multiplayer maps, the Map Pack's
    /// (`content::map_pack::MAPS`) and the later downloads (Desolation,
    /// Tombstone). Each has clouds from one `clds` item or is in
    /// [`NO_CLOUDS`], with the reason clouds.md's "Levels" table gives.
    const LEVELS: [&str; 26] = [
        "00a_introduction", "01a_tutorial", "01b_spacestation", "03a_oldmombasa", "03b_newmombasa", "04a_gasgiant",
        "04b_floodlab", "05a_deltaapproach", "05b_deltatowers", "06a_sentinelwalls", "06b_floodzone",
        "07a_highcharity", "07b_forerunnership", "08a_deltacliffs", "08b_deltacontrol", "ascension", "beavercreek",
        "burial_mounds", "coagulation", "colossus", "cyclotron", "foundation", "headlong", "lockout", "midship",
        "waterworks",
    ];
    const MORE_LEVELS: [&str; 3] = ["zanzibar", "derelict", "highplains"];

    /// The levels with no volumetric clouds, and why.
    const NO_CLOUDS: [(&str, &str); 8] = [
        ("00a_introduction", "cutscenes in High Charity and space"),
        ("01a_tutorial", "Cairo Station's interior"),
        ("01b_spacestation", "space"),
        ("midship", "a ship's interior"),
        ("elongation", "space"),
        ("foundation", "an underground facility"),
        ("backwash", "a black dome under fog that closes at 20 units"),
        ("deltatap", "its clouds are painted into the dome picture"),
    ];

    fn every_level() -> Vec<&'static str> {
        let mut all: Vec<&str> = LEVELS.iter().chain(&MORE_LEVELS).copied().collect();
        all.extend(content::map_pack::MAPS.iter().map(|(stem, _)| *stem));
        all
    }

    /// Every known level has one `clds` item or an explicit no-sky entry,
    /// never both, and a `wrld` item; the main menu has neither.
    #[test]
    fn every_level_has_clouds_or_says_why_not_and_a_world() {
        let p = package();
        for map in every_level() {
            let none = NO_CLOUDS.iter().find(|(m, _)| *m == map);
            match (p.clouds_of(map), none) {
                (Some(_), Some((_, why))) => panic!("{map} has clouds and is listed with none ({why})"),
                (None, None) => panic!("{map} has no clouds item and no reason for none"),
                _ => {}
            }
            assert!(p.worlds.iter().any(|(maps, _)| maps.iter().any(|m| m == map)), "{map} has no world");
        }
        for (map, _) in NO_CLOUDS {
            assert!(every_level().contains(&map), "{map} is a known level");
        }
        assert_eq!(p.clouds_of("mainmenu"), None);
        // Store levels take no tag item: their image is built without the
        // packages (their clouds and world are the import's files).
        for map in ["bloodgulch", "h1_bloodgulch", "riverworld", "guardian", "a30", "terminal"] {
            assert_eq!(p.clouds_of(map), None, "{map}");
            assert!(!p.worlds.iter().any(|(maps, _)| maps.iter().any(|m| m == map)), "{map}");
        }
    }

    /// Each map whose sky model draws its painted clouds as their own
    /// shader lists them (read from the disc's tags: the
    /// `two_alpha_clouds` and `sky_two_alpha_clouds` layers over each dome,
    /// clouds.md "The painted clouds"); Ascension and Warlock keep their
    /// painted cover, which is the sky's colour; the skies whose clouds
    /// are dome pictures list none.
    #[test]
    fn each_open_map_lists_the_painted_clouds_it_replaces() {
        let sky = r"scenarios\skies\";
        let shq = r"solo\sentinelhq\shaders\";
        let cases: [(&str, &[&str]); 24] = [
            ("coagulation", &[r"multi\halo\coagulation\shaders\coag_cloudcover"]),
            ("beavercreek", &[r"multi\halo\coagulation\shaders\coag_cloudcover"]),
            ("zanzibar", &[r"multi\zanzibar\shaders\clouds_low"]),
            ("dune", &[r"multi\zanzibar\shaders\clouds_low"]),
            ("waterworks", &[r"multi\zanzibar\shaders\clouds_low"]),
            ("headlong", &[r"solo\earthcity\shaders\nm_clouds_low", r"solo\earthcity\shaders\ec_misty"]),
            ("burial_mounds", &[r"multi\burial_mounds\shaders\moon_clouds"]),
            ("containment", &[r"multi\containment\shaders\sky_shq_stormcloud_noon"]),
            ("triplicate", &[r"multi\triplicate\triplicate\shaders\triplicate_clouds"]),
            ("turf", &[r"multi\turf\shaders\clouds_low"]),
            ("cyclotron", &[r"multi\cyclotron\shaders\clouds_low"]),
            ("derelict", &[r"multi\halo\derelict\shaders\clouds_low"]),
            ("highplains", &[r"multi\halo\highplains\shaders\highplains_clouds_low"]),
            ("gemini", &[r"solo\highcharity\shaders\sky_high_clouds"]),
            ("07a_highcharity", &[r"solo\highcharity\shaders\sky_high_clouds"]),
            ("06b_floodzone", &[]),
            ("08a_deltacliffs", &[r"solo\deltacontrolroom\shaders\dcr_cloudcover"]),
            ("08b_deltacontrol", &[r"solo\deltacontrolroom\shaders\dcr_cloudcover_b"]),
            ("ascension", &[]),
            ("warlock", &[]),
            ("lockout", &[]),
            ("04a_gasgiant", &[]),
            ("colossus", &[]),
            ("05a_deltaapproach", &[]),
        ];
        let p = package();
        for (map, painted) in cases {
            let (_, got) = p.clouds_of(map).unwrap_or_else(|| panic!("{map} has clouds"));
            let mut want: Vec<String> = painted.iter().map(|s| format!("{sky}{s}")).collect();
            if map == "06b_floodzone" {
                want = ["sky_shq_cloudcover", "sky_shq_stormcloud", "sky_shq_stormcloud3"]
                    .iter()
                    .map(|s| format!("{sky}{shq}{s}"))
                    .collect();
            }
            assert_eq!(got, want, "{map}");
        }
    }

    /// The layers over painted cloud layers are Halo 2's painted veils made
    /// volumetric
    /// (docs/engine/native-render/notes/2026-12-07-halo-style-volumetric-clouds.md):
    /// a base well above the play space, mostly deck, low cloud types,
    /// soft-edged, see-through and graded to the painting, crossfading with
    /// it; shaped by the painted layer itself, stood up as tall banks
    /// (clouds.md, "The painted shape"). The hazes over dome pictures are
    /// thin wisps, never heaped.
    #[test]
    fn the_open_maps_layers_are_soft_painted_veils_or_thin_wisps() {
        let p = package();
        for map in [
            "coagulation", "beavercreek", "zanzibar", "dune", "waterworks", "headlong", "burial_mounds", "containment",
            "triplicate", "turf", "cyclotron", "derelict", "highplains", "gemini", "07a_highcharity",
            "06a_sentinelwalls", "08a_deltacliffs", "08b_deltacontrol",
        ] {
            let (c, _) = p.clouds_of(map).unwrap();
            assert!(c.altitude >= 1500.0 && c.thickness >= 1000.0 && c.deck >= 0.6, "{map}: {c:?}");
            assert!(c.paint_shape == 1.0 && (0.2..=0.4).contains(&c.paint_mean), "{map}: the painted shape, mostly 70% see-through");
            assert!(c.cloud_type <= 0.6, "{map}: stratus to low cumulus, not towers");
            assert!(c.softness >= 0.8 && c.opacity > 0.0 && c.opacity <= 0.6, "{map}: a soft veil");
            assert!(c.paint > 0.0 && !c.full_res, "{map}: graded, marched at half size");
            assert!(c.blend_low_deg < c.blend_high_deg, "{map}");
        }
        for map in ["lockout", "warlock", "04a_gasgiant", "colossus"] {
            let (c, _) = p.clouds_of(map).unwrap();
            assert!(c.style >= 0.9 && c.cloud_type <= 0.3 && c.stretch >= 3.0, "{map}: wisps, not heaps: {c:?}");
            assert!(c.coverage <= 0.5 && c.density <= 0.015, "{map}: thin");
        }
    }

    /// A level file stands in for a map with no `clds` tag: it reads, it
    /// is absent (no clouds, no problem), or it does not read (named).
    #[test]
    fn a_converted_levels_file_reads_or_is_named() {
        let dir = std::env::temp_dir().join(format!("h2-sky-level-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("clouds.yaml");
        std::fs::write(&file, "format: 1\ncoverage: 0.27\naltitude: 276.0\n").unwrap();
        let (c, problem) = level_layer(Some(&file));
        assert_eq!((c.map(|c| (c.coverage, c.altitude)), problem), (Some((0.27, 276.0)), None));
        assert_eq!(level_layer(Some(&dir.join("absent.yaml"))), (None, None));
        assert_eq!(level_layer(None), (None, None));
        std::fs::write(&file, "format: 1\ncoverage: 7\n").unwrap();
        let (c, problem) = level_layer(Some(&file));
        assert_eq!(c, None);
        assert!(problem.is_some_and(|p| p.contains("coverage")));
        // The level's world, beside it, reads the same way.
        let world = dir.join("world.yaml");
        std::fs::write(&world, "format: 1\nkind: ring\n").unwrap();
        assert_eq!(level_world(Some(&world)), (Some(SkyWorld::of(sky_light::world::WorldKind::Ring)), None));
        assert_eq!(level_world(Some(&dir.join("absent.yaml"))), (None, None));
        assert_eq!(level_world(None), (None, None));
        std::fs::write(&world, "kind: fixed\nlatitude: 3\n").unwrap();
        let (w, problem) = level_world(Some(&world));
        assert_eq!(w, None);
        assert!(problem.is_some_and(|p| p.contains("latitude")));
        let _ = std::fs::remove_dir_all(&dir);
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

    /// `render.clouds` before any map load, and after a map's tags were
    /// put in force: the layer, its source and tag, the painted layers,
    /// the world, and every link.
    #[test]
    fn the_report_names_the_layer_its_source_and_the_links() {
        let none = report(None, None, &game_core::sky_tag_store::InForce::default());
        assert_eq!((none["map"].clone(), none["source"].clone(), none["in_force"].clone()), (Value::Null, json!("none"), Value::Null));
        let layer = SkyClouds { coverage: 0.05, ..SkyClouds::default() };
        let world = SkyWorld::of(sky_light::world::WorldKind::Ring);
        let installed = Installed {
            map: "coagulation".into(),
            generation: 3,
            source: Source::Tag(0xe100_0002),
            level: LevelLink { data_root: Some("/data".into()), ..Default::default() },
        };
        let tags = game_core::sky_tag_store::InForce {
            clouds: Some(0xe100_0002),
            painted: vec![0xe1a4_0010],
            world: Some((0xe100_0003, world)),
            level_world: None,
            problems: Vec::new(),
            live_edits: 2,
        };
        let r = report(Some(&installed), Some(layer), &tags);
        assert_eq!(r["map"], "coagulation");
        assert_eq!(r["generation"], 3);
        assert_eq!(r["source"], "tag");
        assert_eq!(r["tag"], "0xe1000002");
        assert_eq!(r["path"], Value::Null);
        assert_eq!(r["live_edits"], 2);
        assert_eq!(r["in_force"]["coverage"].as_f64().map(|c| c as f32), Some(0.05));
        let yaml = r["yaml"].as_str().expect("the layer as YAML");
        assert_eq!(SkyClouds::parse(yaml), Ok(layer), "{yaml}");
        assert!(r["overrides"].is_object());
        assert_eq!(r["level"]["missing"], "not served from a store level's image (a disc map)");
        assert_eq!(r["painted_listed"], json!(["0xe1a40010"]));
        assert_eq!(r["world"]["tag"], "0xe1000003");
        assert_eq!(r["world"]["in_force"]["kind"], "ring");
        assert!(r["painted"]["crossfade"].is_boolean() && r["painted"]["crossfading"].is_boolean());
        assert_eq!(r["world"]["source"], "tag");
        let r = report(Some(&installed), None, &tags);
        assert_eq!(r["in_force"], Value::Null, "a map whose layer did not install reads none in force");
        // A store level with no `wrld` tag: its own world, named as the level's.
        let fixed = SkyWorld::of(sky_light::world::WorldKind::Fixed);
        let tags = game_core::sky_tag_store::InForce { level_world: Some(fixed), ..Default::default() };
        let r = report(Some(&installed), None, &tags);
        assert_eq!((r["world"]["source"].clone(), r["world"]["tag"].clone()), (json!("level"), Value::Null));
        assert_eq!(r["world"]["in_force"]["kind"], "fixed");
        assert_eq!(none["world"]["source"], "none");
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

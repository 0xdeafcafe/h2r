//! The `content/sky` package's `sky-light` items as the sky light and
//! atmosphere of a map load, and its `sky-world` items as the map's world
//! the day cycle moves the sun by (docs/engine/native-render/lighting/dynamic-live-gi.md,
//! "Sky light", "Dials" and "Day and night").
//!
//! The map loader reads the package ([`DIR`](crate::sky_clouds_package::DIR))
//! beside its `sky-clouds` items and hands the renderer the last `sky-light`
//! item whose `maps` take the map loaded (`native_render::atmosphere::set_look`);
//! a map no item takes has the renderer's defaults (`set_look(None)`). A
//! package that does not read leaves the map on the defaults and the load logs
//! why once. Nothing in it is read by the simulation, so the item has client
//! scope and peers need not agree.
//!
//! [`ensure`] installs the item once per map load, from the same call as the
//! clouds' (`native_world_glue`'s `load_bsp`). `render.clouds` on the agent
//! carries [`state`] as its `sky_light` key: the item in force with the
//! session's dial overrides, its file and what did not read, which Studio's
//! Save to map reads.
//!
//! The same load puts the map's saved time of day and cloud cover in force
//! ([`start_environment`], `<data root>/environment/<map>.json`,
//! `sky_light::environment`; docs/apps/studio/light-lens.md, "Time of day"):
//! `sun.time` and `sun.time.speed`, a dragged sun's angles, the sun's
//! strength and `clouds.coverage`, so a map loads at its own time of day
//! with Studio paired or not.
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use content::package::{Kind, MANIFEST_FILE, Manifest};
use serde_json::{Value, json};
use sky_light::SkyLight;
use sky_light::environment::{EnvDoc, Start};
use sky_light::world::SkyWorld;

use crate::sky_clouds_package::{DIR, bare, takes};

/// What one read of the package gave for one map.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Loaded {
    /// The map's item, when one takes the map and reads.
    pub item: Option<SkyLight>,
    /// The file [`Self::item`] was read from.
    pub source: Option<PathBuf>,
    /// The map's world, when a `sky-world` item takes the map and reads
    /// (none: a planet whose noon sun is the tag's).
    pub world: Option<SkyWorld>,
    /// Why the package or an item did not read.
    pub problems: Vec<String>,
}

/// Reads the package in `dir` for `map`: its manifest, then the file of each
/// `sky-light` item that takes the map (the last one wins).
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
    for item in manifest.items.iter().filter(|i| i.kind == Kind::SkyLight && takes(&i.maps, &map)) {
        let Some(source) = item.source.as_deref() else {
            out.problems.push("a sky-light item has no source".into());
            continue;
        };
        let path = dir.join(source);
        let read = std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|text| SkyLight::parse(&text));
        match read {
            Ok(light) => {
                out.item = Some(light);
                out.source = Some(path);
            }
            Err(e) => out.problems.push(format!("{}: {e}", path.display())),
        }
    }
    for item in manifest.items.iter().filter(|i| i.kind == Kind::SkyWorld && takes(&i.maps, &map)) {
        let Some(source) = item.source.as_deref() else {
            out.problems.push("a sky-world item has no source".into());
            continue;
        };
        let path = dir.join(source);
        match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|text| SkyWorld::parse(&text)) {
            Ok(world) => out.world = Some(world),
            Err(e) => out.problems.push(format!("{}: {e}", path.display())),
        }
    }
    out
}

/// The renderer's world for an item (`native_render::day_cycle::World`):
/// a field left out is the kind's default or the tag's sun's.
#[cfg(feature = "gpu")]
pub fn world_of(s: &SkyWorld) -> native_render::day_cycle::World {
    use native_render::day_cycle::{Kind as K, World};
    let kind = match s.kind {
        sky_light::world::WorldKind::Planet => K::Planet,
        sky_light::world::WorldKind::Ring => K::Ring,
        sky_light::world::WorldKind::Fixed => K::Fixed,
    };
    let d = World::of_kind(kind);
    World {
        kind,
        latitude: s.latitude,
        tilt: s.tilt.or(d.tilt),
        day: s.day.unwrap_or(d.day),
        day_length_hours: s.day_length_hours.unwrap_or(d.day_length_hours),
        axis: s.axis,
        ring_shadow: s.ring_shadow,
        ring_width: s.ring_width.unwrap_or(d.ring_width),
    }
}

/// The renderer's look for an item (`native_render::atmosphere::Look`).
#[cfg(feature = "gpu")]
pub fn look_of(s: &SkyLight) -> native_render::atmosphere::Look {
    native_render::atmosphere::Look {
        authored: s.authored,
        cloud: s.cloud,
        repaint: s.repaint,
        rayleigh: s.rayleigh,
        mie: s.mie,
        albedo: s.albedo,
        scale: s.scale,
        aerial: s.aerial,
    }
}

/// The item for a renderer look.
#[cfg(feature = "gpu")]
fn item_of(l: native_render::atmosphere::Look) -> SkyLight {
    SkyLight {
        format: sky_light::FORMAT,
        authored: l.authored,
        cloud: l.cloud,
        repaint: l.repaint,
        rayleigh: l.rayleigh,
        mie: l.mie,
        albedo: l.albedo,
        scale: l.scale,
        aerial: l.aerial,
    }
}

/// Puts the item [`load_dir`] gives for `map` in force (none: the
/// defaults), and logs once what did not read.
pub fn install(dir: &Path, map: &str) -> Loaded {
    let loaded = load_dir(dir, map);
    for problem in &loaded.problems {
        logging::gap!((), "sky light package: {problem}; {map} keeps the default sky light");
    }
    #[cfg(feature = "gpu")]
    native_render::atmosphere::set_look(loaded.item.as_ref().map(look_of));
    #[cfg(feature = "gpu")]
    native_render::day_cycle::set_world(loaded.world.as_ref().map(world_of));
    loaded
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
    /// The map's saved environment put in force, or why it did not read.
    pub environment: Result<Option<EnvDoc>, String>,
}

static INSTALLED: Mutex<Option<Installed>> = Mutex::new(None);

/// Puts the item of map `map` at map load `generation` in force, once per
/// load. A later call for the same load does nothing.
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
    let loaded = install(&package, map);
    let environment = start_environment(&content::store::default_data_root(), map);
    *INSTALLED.lock().unwrap_or_else(|e| e.into_inner()) =
        Some(Installed { map: map.to_owned(), generation, package, loaded, environment });
}

/// The cloud fields the last map load set from its saved environment, so
/// the next map without them gives the layer's own back.
static CLOUDS_SET: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Reads `map`'s saved environment under `data_root` and puts its
/// [`Start`] on the live sun and the clouds: the time of day and the
/// clock's speed, or a dragged sun's angles, the sun's strength and the
/// cloud fields set over the layer's (`sky_clouds::set_override`). Nothing saved: the map's own sky. A file that does not
/// read is logged once and changes nothing.
pub fn start_environment(data_root: &Path, map: &str) -> Result<Option<EnvDoc>, String> {
    let map = bare(map);
    let doc = sky_light::environment::load(data_root, &map);
    let start = match &doc {
        Ok(Some(d)) => d.start(),
        Ok(None) => Start::default(),
        Err(why) => {
            logging::gap!((), "map environment: {why}; {map} keeps its own sky");
            Start::default()
        }
    };
    put_start(&start);
    doc
}

/// Puts one [`Start`] in force.
fn put_start(start: &Start) {
    #[cfg(feature = "gpu")]
    {
        use native_render::sun_live;
        if let Some([yaw, pitch]) = start.angles {
            sun_live::set(yaw.to_radians(), pitch.to_radians());
        }
        if let Some(t) = start.time {
            sun_live::set_time(t);
        }
        if let Some(v) = start.speed {
            sun_live::set_speed(v);
        }
        if let Some(s) = start.scale {
            sun_live::set_scale(s);
        }
    }
    let had = std::mem::replace(
        &mut *CLOUDS_SET.lock().unwrap_or_else(|e| e.into_inner()),
        start.clouds.keys().cloned().collect(),
    );
    for field in had.iter().filter(|f| !start.clouds.contains_key(*f)) {
        let _ = sky_clouds::set_override(field, None);
    }
    for (field, v) in &start.clouds {
        if let Err(why) = sky_clouds::set_override(field, Some(*v)) {
            logging::warn!(target: "clouds", "the map's saved clouds.{field} not set: {why}");
        }
    }
}

/// `render.clouds`' `sky_light` key: the item in force (the renderer's
/// `atmosphere::in_force`, the loaded item with the session's dial
/// overrides), the overrides by `render.param` name, the item's file and
/// what did not read.
pub fn state() -> Value {
    let installed = INSTALLED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    #[cfg(feature = "gpu")]
    let (in_force, overrides) = (
        item_of(native_render::atmosphere::in_force()),
        native_render::atmosphere::overrides().into_iter().collect::<Vec<(&str, f32)>>(),
    );
    #[cfg(not(feature = "gpu"))]
    let (in_force, overrides) = (
        installed.as_ref().and_then(|i| i.loaded.item).unwrap_or_default(),
        Vec::<(&str, f32)>::new(),
    );
    report(installed.as_ref(), in_force, &overrides)
}

/// [`state`]'s reply for `installed`, `in_force` the item in force and
/// `overrides` the session's dials by `render.param` name.
pub fn report(installed: Option<&Installed>, in_force: SkyLight, overrides: &[(&str, f32)]) -> Value {
    let overrides: serde_json::Map<String, Value> =
        overrides.iter().map(|(name, v)| ((*name).to_owned(), json!(v))).collect();
    let layer = serde_json::to_value(in_force).unwrap_or(Value::Null);
    let yaml = in_force.to_yaml();
    let Some(i) = installed else {
        return json!({
            "map": null,
            "in_force": layer,
            "yaml": yaml,
            "overrides": overrides,
            "source": "none",
            "path": null,
            "problems": [],
            "package": null,
        });
    };
    json!({
        "map": i.map,
        "generation": i.generation,
        "in_force": layer,
        "yaml": yaml,
        "overrides": overrides,
        "source": if i.loaded.source.is_some() { "package" } else { "none" },
        "world": i.loaded.world.map(|w| serde_json::to_value(w).unwrap_or(Value::Null)),
        "path": i.loaded.source,
        "problems": i.loaded.problems,
        "package": i.package,
        "environment": match &i.environment {
            Ok(doc) => doc.as_ref().map_or(Value::Null, EnvDoc::json),
            Err(why) => json!({"error": why}),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("h2-sky-light-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    const MANIFEST: &str = "[package]\nformat = 1\nid = \"sky\"\nname = \"Sky\"\n\n\
        [[item]]\nkind = \"sky-light\"\nsource = \"all.light.yaml\"\nmaps = \"multiplayer\"\n\n\
        [[item]]\nkind = \"sky-light\"\nsource = \"ascension.light.yaml\"\nmaps = [\"ascension\"]\n";

    #[test]
    fn a_map_takes_the_last_item_that_names_it_and_others_the_scope_item() {
        let d = temp("last");
        std::fs::write(d.join(MANIFEST_FILE), MANIFEST).unwrap();
        std::fs::write(d.join("all.light.yaml"), "format: 1\nrayleigh: 2.0\n").unwrap();
        std::fs::write(d.join("ascension.light.yaml"), "format: 1\nrayleigh: 3.0\nmie: 0.5\n").unwrap();
        let a = load_dir(&d, "maps/Ascension.map");
        assert_eq!(a.problems, Vec::<String>::new());
        let item = a.item.unwrap();
        assert_eq!((item.rayleigh, item.mie), (3.0, 0.5));
        assert_eq!(a.source, Some(d.join("ascension.light.yaml")));
        let z = load_dir(&d, "zanzibar").item.unwrap();
        assert_eq!((z.rayleigh, z.mie), (2.0, 1.0));
        assert_eq!(load_dir(&d, "03a_oldmombasa").item, None, "multiplayer scope is not a campaign map");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_bad_item_is_named_and_leaves_the_map_on_the_defaults() {
        let d = temp("bad");
        std::fs::write(d.join(MANIFEST_FILE), MANIFEST).unwrap();
        std::fs::write(d.join("all.light.yaml"), "format: 1\nrayleigh: 9.0\n").unwrap();
        std::fs::write(d.join("ascension.light.yaml"), "format: 1\n").unwrap();
        let z = load_dir(&d, "zanzibar");
        assert_eq!((z.item, z.source), (None, None));
        assert_eq!(z.problems.len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_map_load_reads_its_saved_environment() {
        let d = temp("environment");
        assert_eq!(start_environment(&d, "maps/Ascension.map"), Ok(None), "nothing saved: the map's own sky");
        let doc = EnvDoc {
            kind: sky_light::environment::CycleKind::Cycle,
            start_hour: 18.0,
            clouds: std::collections::BTreeMap::from([("coverage".to_owned(), 0.6)]),
            ..EnvDoc::default()
        };
        sky_light::environment::save(&d, "ascension", &doc).unwrap();
        assert_eq!(start_environment(&d, "maps/Ascension.map"), Ok(Some(doc)), "read by the map's bare name");
        std::fs::write(sky_light::environment::path(&d, "zanzibar"), "{\"cycle\": \"spin\"}").unwrap();
        assert!(start_environment(&d, "zanzibar").is_err(), "a bad file is named and changes nothing");
        let _ = sky_clouds::set_override("coverage", None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_map_takes_its_world_and_a_bad_one_is_named() {
        let d = temp("world");
        let manifest = format!(
            "{MANIFEST}\n[[item]]\nkind = \"sky-world\"\nsource = \"delta.world.yaml\"\nmaps = [\"coagulation\"]\n\n\
             [[item]]\nkind = \"sky-world\"\nsource = \"bad.world.yaml\"\nmaps = [\"lockout\"]\n"
        );
        std::fs::write(d.join(MANIFEST_FILE), manifest).unwrap();
        std::fs::write(d.join("all.light.yaml"), "format: 1\n").unwrap();
        std::fs::write(d.join("delta.world.yaml"), "kind: ring\nring_shadow: true\n").unwrap();
        std::fs::write(d.join("bad.world.yaml"), "kind: planet\nlatitude: 120\n").unwrap();
        let c = load_dir(&d, "coagulation");
        assert_eq!(c.world.map(|w| (w.kind, w.ring_shadow)), Some((sky_light::world::WorldKind::Ring, true)));
        let l = load_dir(&d, "lockout");
        assert_eq!((l.world, l.problems.len()), (None, 1));
        assert_eq!(load_dir(&d, "zanzibar").world, None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(feature = "gpu")]
    #[test]
    fn a_world_item_left_bare_is_its_kinds_defaults() {
        use native_render::day_cycle::{Kind as K, World};
        for (kind, k) in [(sky_light::world::WorldKind::Planet, K::Planet), (sky_light::world::WorldKind::Ring, K::Ring), (sky_light::world::WorldKind::Fixed, K::Fixed)] {
            assert_eq!(world_of(&SkyWorld::of(kind)), World::of_kind(k));
        }
    }

    #[test]
    fn no_package_reads_nothing_and_names_why() {
        let loaded = load_dir(&std::env::temp_dir().join("h2-no-such-sky-light-package"), "ascension");
        assert_eq!(loaded.item, None);
        assert_eq!(loaded.problems.len(), 1);
    }

    #[test]
    fn the_report_names_the_item_its_file_and_the_overrides() {
        let none = report(None, SkyLight::default(), &[]);
        assert_eq!((none["map"].clone(), none["source"].clone()), (Value::Null, json!("none")));
        assert_eq!(none["in_force"]["rayleigh"], json!(1.0));
        let installed = Installed {
            map: "ascension".into(),
            generation: 2,
            package: "content/sky".into(),
            loaded: Loaded {
                item: Some(SkyLight { mie: 0.5, ..SkyLight::default() }),
                source: Some("content/sky/ascension.light.yaml".into()),
                world: None,
                problems: Vec::new(),
            },
            environment: Ok(None),
        };
        let in_force = SkyLight { mie: 2.0, ..SkyLight::default() };
        let r = report(Some(&installed), in_force, &[("atmo.mie", 2.0)]);
        assert_eq!(r["source"], json!("package"));
        assert_eq!(r["path"], json!("content/sky/ascension.light.yaml"));
        assert_eq!(r["in_force"]["mie"], json!(2.0));
        assert_eq!(r["overrides"]["atmo.mie"], json!(2.0));
        assert!(r["yaml"].as_str().unwrap().contains("mie: 2.0"));
    }

    /// Studio's Save to map names the keys it writes
    /// (`studio::play::look`); the table matches the renderer's.
    #[cfg(feature = "gpu")]
    #[test]
    fn the_fields_match_the_renderers_dials() {
        let ours: Vec<(&str, &str)> = sky_light::FIELDS.iter().map(|f| (f.param, f.key)).collect();
        let theirs: Vec<(&str, &str)> = native_render::atmosphere::FIELDS.iter().map(|f| (f.0, f.1)).collect();
        assert_eq!(ours, theirs);
    }

    #[cfg(feature = "gpu")]
    #[test]
    fn the_defaults_are_the_renderers() {
        assert_eq!(look_of(&SkyLight::default()), native_render::atmosphere::Look::default());
    }
}

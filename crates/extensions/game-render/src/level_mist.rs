//! The loaded map's mist put in force (docs/engine/native-render/post/mist.md,
//! "From the fog document"): a map made here has its fog document in its
//! package, and the renderer draws it by the hour (`native_render::mist`)
//! under every lighting but Retail.
//!
//! [`ensure`] reads the document once per map load, where the map's cloud
//! layer is read (`native_world_glue`'s `load_bsp`). [`frame`] puts its mists
//! at the clock's hour in force, lit by the level's own lights, and lets go of
//! the last map's when another loads. While they draw, the plane of fog the
//! build wrote for the same mist does not ([`stands_in`], `native_fog_glue`).
//!
//! A map with none there, a disc map, has the one [`install_packaged`] was given
//! for it: `levels/<map>.fog.toml`, a `fog` item of a package that is on.
mod drawn;

use std::collections::BTreeMap;
use std::sync::Mutex;

use content::fog_doc::{FogDoc, LevelFog};
use native_render::lighting::Lighting;
use native_render::mist;
use render_bridge::native_map_work;

use drawn::{LevelMists, lamp_of};

/// The hour with no clock set, as a map with no sky of its own is built at
/// (`starter_map::fog::NOON`).
const NOON: f32 = 12.0;

struct Loaded {
    map: String,
    generation: u64,
    /// `None` for a map with no mist of its own.
    mists: Option<LevelMists>,
    /// The hour and the cluster set's publication the mists in force are of.
    drawn: Option<(f32, Option<u64>)>,
}

impl Loaded {
    /// Whether the mists have to be put in force again; they are then of
    /// `now`.
    fn turns(&mut self, now: (f32, Option<u64>)) -> bool {
        self.mists.is_some() && self.drawn.replace(now) != Some(now)
    }
}

static LOADED: Mutex<Option<Loaded>> = Mutex::new(None);

fn loaded() -> std::sync::MutexGuard<'static, Option<Loaded>> {
    LOADED.lock().unwrap_or_else(|e| e.into_inner())
}

/// The fog documents of the packages that are on, by map.
static PACKAGED: Mutex<BTreeMap<String, LevelFog>> = Mutex::new(BTreeMap::new());

/// Those of `documents` that read, by map. A map takes one: the first keeps
/// it, as in the packages' build.
fn by_map<D: AsRef<[u8]>>(documents: impl IntoIterator<Item = D>) -> BTreeMap<String, LevelFog> {
    let mut out = BTreeMap::new();
    for bytes in documents {
        let read = std::str::from_utf8(bytes.as_ref()).map_err(|e| e.to_string()).and_then(FogDoc::parse);
        match read {
            Ok(doc) => {
                out.entry(doc.map.to_ascii_lowercase()).or_insert(doc.fog);
            }
            Err(why) => logging::warn!(target: "mist", "a package's fog document does not read: {why}"),
        }
    }
    out
}

/// Takes the sources of the `fog` items of the packages that are on, in the
/// set's order, in place of what it had. A map loaded after it has its mist.
pub fn install_packaged<D: AsRef<[u8]>>(documents: impl IntoIterator<Item = D>) {
    *PACKAGED.lock().unwrap_or_else(|e| e.into_inner()) = by_map(documents);
}

/// The mist of the map `map`: its own package's document, else the one a
/// package that is on has for it.
fn read(map: &str) -> Option<LevelFog> {
    let fog = match game_core::new_maps::mounted_packages().by_name(map) {
        Some(served) => match served.package.fog() {
            Ok(doc) => doc.map(|d| d.fog),
            Err(why) => {
                logging::warn!(target: "mist", "{map}: its fog document does not read: {why}");
                None
            }
        },
        None => PACKAGED.lock().unwrap_or_else(|e| e.into_inner()).get(&map.to_ascii_lowercase()).cloned(),
    };
    fog.filter(|f| !f.is_empty())
}

/// Reads the fog document of map `map` at map load `generation`, once per
/// load.
pub fn ensure(map: &str, generation: u64) {
    let mut loaded = loaded();
    if loaded.as_ref().is_some_and(|l| l.map == map && l.generation == generation) {
        return;
    }
    mist::set(None);
    let mists = read(map).map(|fog| LevelMists::of(&fog));
    *loaded = Some(Loaded { map: map.to_owned(), generation, mists, drawn: None });
}

/// Puts the map's mists in force as they are now; called once a frame.
pub fn frame() {
    let mut loaded = loaded();
    if loaded.as_ref().is_some_and(|l| l.generation != native_map_work::generation()) {
        *loaded = None;
        mist::set(None);
    }
    let Some(l) = loaded.as_mut().filter(|l| l.mists.is_some()) else { return };
    let hour = native_render::sun_live::time_now().unwrap_or(NOON);
    let clusters = crate::render_cluster_glue::active();
    if !l.turns((hour, clusters.as_ref().map(|(_, publication, _)| *publication))) {
        return;
    }
    let lights = clusters.map(|(_, _, set)| {
        let set = set.lock().unwrap_or_else(|e| e.into_inner());
        set.lights()
    });
    let lamps = lights.iter().flatten().map(lamp_of);
    mist::set(l.mists.as_mut().map(|m| m.at(hour, lamps)));
}

/// Whether the volume draws the mist that lies over the whole level, for a
/// frame under `lighting`: the planes of fog are then left out. A map made here
/// has no other plane. A disc map can have one of its own, which goes too.
pub fn stands_in(lighting: Lighting) -> bool {
    let own = |l: &Loaded| l.mists.as_ref().is_some_and(LevelMists::has_level_mist);
    lighting != Lighting::Retail && loaded().as_ref().is_some_and(own)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mists_are_put_again_only_at_another_hour_or_with_other_lights() {
        let mut l = Loaded { map: "a".into(), generation: 1, mists: Some(LevelMists::default()), drawn: None };
        assert!(l.turns((6.0, None)) && !l.turns((6.0, None)));
        assert!(l.turns((6.5, None)) && l.turns((6.5, Some(1))) && !l.turns((6.5, Some(1))));
        l.mists = None;
        assert!(!l.turns((7.0, None)), "a map with none has nothing to put");
    }

    #[test]
    fn a_package_s_document_is_for_its_map_and_the_first_keeps_it() {
        let of = |map: &str, height: f32| {
            format!("version = 1\nmap = '{map}'\nscenario = 'scnr:invented'\n[mist]\nheight = {height}\ncolour = [0.4, 0.5, 0.3]\nthickest = 0.9\nsight = 9.0\ndeep = 2.0\n")
        };
        let read = by_map([of("Invented", 1.5), of("invented", 2.5), "not a document".to_owned()]);
        assert_eq!(read.len(), 1);
        let first = FogDoc::parse(&of("Invented", 1.5)).unwrap().fog;
        assert_eq!(read["invented"], first);
    }
}

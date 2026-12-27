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
//! A disc map's own fog document (`levels/<map>.fog.toml` in a package of the
//! content set) is not read here: the running game does not know the set's
//! folders.
use std::sync::Mutex;

use content::fog_doc::LevelFog;
use level_light::level_mist::{LevelMists, lamp_of};
use native_render::lighting::Lighting;
use native_render::mist;
use render_bridge::native_map_work;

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

/// The mist of the map `map`, when its package has one that reads.
fn read(map: &str) -> Option<LevelFog> {
    let served = game_core::new_maps::mounted_packages().by_name(map)?;
    match served.package.fog() {
        Ok(doc) => doc.map(|d| d.fog).filter(|f| !f.is_empty()),
        Err(why) => {
            logging::warn!(target: "mist", "{map}: its fog document does not read: {why}");
            None
        }
    }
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
/// frame under `lighting`: its plane of fog is then left out. A map made here
/// has no other plane.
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
}

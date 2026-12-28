//! The loaded map's mist put in force (docs/engine/native-render/post/mist.md,
//! "From the fog document"): a map made here has its fog document in its
//! package, and the renderer draws it by the hour (`native_render::mist`)
//! under every lighting but Retail.
//!
//! [`ensure`] reads the document once per map load, where the map's cloud
//! layer is read (`native_world_glue`'s `load_bsp`). [`frame`] puts its mists
//! at the clock's hour in force, lit by the level's own lights, and lets go of
//! the last map's when another loads. While they draw, the plane of fog the
//! build wrote for the same mist does not ([`stands_in`], `native_fog_glue`,
//! `native_fog_quad_glue`).
//!
//! The lights that move and switch with the game shine in it too: [`shine`]
//! gives them for each view of each frame, where the frame's glow lights are
//! made (`native_glow_lights`).
//!
//! A map with none there, a disc map, has the one [`install_packaged`] was given
//! for it: `levels/<map>.fog.toml`, a `fog` item of a package that is on.
use std::collections::BTreeMap;
use std::sync::Mutex;

use ::level_mist::{LevelMists, lamp_of};
use content::fog_doc::{FogDoc, LevelFog};
use frame_scene::{FrameScene, Light, View};
use guest_layout::memory::GuestMemory;
use native_render::lighting::Lighting;
use native_render::mist::{self, Lamp};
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
    if !l.turns((hour, lights_published())) {
        return;
    }
    let lamps = standing_lamps();
    mist::set(l.mists.as_mut().map(|m| m.at(hour, lamps)));
}

/// Which publication of the level's own lights [`standing_lamps`] are of.
pub(crate) fn lights_published() -> Option<u64> {
    crate::render_cluster_glue::active().map(|(_, publication, _)| publication)
}

/// The level's own lights as lamps in its air. One that is not baked is the
/// game's to draw, and comes with the frame.
pub(crate) fn standing_lamps() -> Vec<Lamp> {
    let Some((_, _, set)) = crate::render_cluster_glue::active() else { return Vec::new() };
    let lights = set.lock().unwrap_or_else(|e| e.into_inner()).lights();
    lights.iter().filter(|l| l.bake_only).map(lamp_of).collect()
}

/// The share of a cone, from its edge in, over which it comes up to full.
const CONE_SOFT: f32 = 0.6;

/// `light` as a lamp in the mist, drawn so many times further and brighter
/// than its tag says (`native_lights_glue::drawn_over_tag`). The mist takes the
/// root of how much brighter: a headlight is raised for a road that it meets at
/// a graze, and mist is lit the same from any side. `None` for one that lights
/// nothing.
fn lamp(light: &Light, (further, brighter): (f32, f32)) -> Option<Lamp> {
    let l = h3_render::lights::of_scene(light).ok()?;
    let fall = l.falloff;
    let cone = (fall.cone_scale > 0.0).then(|| {
        let gone = -fall.cone_bias / fall.cone_scale;
        (l.forward, [gone + (1.0 - gone) * CONE_SOFT, gone])
    });
    Some(Lamp { at: l.position, reach: fall.reach_squared()?.sqrt() * further, colour: l.colour.map(|c| c * brighter.max(0.0).sqrt()), cone })
}

/// Lights the mist and the weather of game view `view` with the game's own
/// lights that are drawn in it and with those `made` for it (glow, bolts,
/// shields).
pub fn shine(mem: &dyn GuestMemory, scene: &FrameScene, view: &View, made: &[Light]) {
    if !(loaded().as_ref().is_some_and(|l| l.mists.is_some()) || crate::level_air::is_lit()) {
        return;
    }
    let drawn = scene.lights_of(view).iter().filter(|l| l.guest_selected || l.host.is_some());
    let lamps = drawn.chain(made).filter_map(|l| lamp(l, crate::native_lights_glue::drawn_over_tag(mem, l)));
    mist::shine(scene.id, view.key.view, lamps);
}

/// Whether the loaded map has a mist over the whole level, which its build
/// wrote as a plane of fog too.
pub fn has_level_mist() -> bool {
    let own = |l: &Loaded| l.mists.as_ref().is_some_and(LevelMists::has_level_mist);
    loaded().as_ref().is_some_and(own)
}

/// Whether the volume draws the mist that lies over the whole level, for a
/// frame under `lighting`: the planes of fog are then left out. A map made here
/// has no other plane. A disc map can have one of its own, which goes too.
pub fn stands_in(lighting: Lighting) -> bool {
    lighting != Lighting::Retail && has_level_mist()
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
    fn a_light_of_the_game_s_is_a_lamp_in_the_mist() {
        let flash = Light::host_light(0, [1.0, 2.0, 3.0], [0.5, 0.4, 0.3], 4.0);
        let all_round = lamp(&flash, (1.0, 1.0)).expect("a lamp");
        assert_eq!((all_round.at, all_round.colour, all_round.cone), ([1.0, 2.0, 3.0], [0.5, 0.4, 0.3], None));
        assert!((all_round.reach - 4.0).abs() < 1e-3);
        let mut torch = flash.clone();
        let c = torch.candidate.as_mut().expect("made with one");
        c.volume = Some(frame_scene::LightVolume::Projected {
            kind: 2,
            origin: [1.0, 2.0, 3.0],
            axis: [1.0, 0.0, 0.0],
            near: 0.0,
            far: 10.0,
            far_extent: [5.0, 5.0],
        });
        let beam = lamp(&torch, (2.0, 4.0)).expect("a lamp");
        let (way, [whole, gone]) = beam.cone.expect("a cone");
        assert!(way[0] > 0.999 && (gone - 0.894).abs() < 1e-3 && whole > gone && whole < 1.0, "{way:?} {whole} {gone}");
        assert!(beam.reach > 20.0 && (beam.colour[0] - 1.0).abs() < 1e-6, "a headlight goes further than its tag says, and is brighter by the root");
        assert!(lamp(&Light::host_light(0, [0.0; 3], [0.0; 3], 4.0), (1.0, 1.0)).is_none(), "a dark one");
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

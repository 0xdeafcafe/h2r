//! The loaded map's `clds` and `wrld` tags put in force: what a map load
//! (`game-core`'s `sky_tag_store::find` reads the guest's index) or a live
//! edit hands over as typed values (docs/engine/native-render/post/clouds.md,
//! "The cloud tag"). [`install`] sets the cloud layer with `sky_clouds::set`
//! and its painted layers with `sky_clouds::set_painted`, the world with
//! `native_render::day_cycle::set_world`; Studio puts a map's tags in force
//! the same way from the tag store.
use std::sync::Mutex;

use sky_clouds::SkyClouds;
use sky_light::world::SkyWorld;

/// One tag of the index: its datum, its metadata's address and size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub datum: u32,
    pub address: u32,
    pub size: u32,
}

/// The map's cloud tag as read.
#[derive(Clone, Debug, PartialEq)]
pub struct Clouds {
    pub tag: Entry,
    pub layer: SkyClouds,
    /// The `shad` datums its painted block names (null ones left out).
    pub painted: Vec<u32>,
}

/// First datums in the current index, including tags that failed to decode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selected {
    pub clouds: Option<u32>,
    pub world: Option<u32>,
}

/// What one read of the index found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub selected: Selected,
    pub clouds: Option<Clouds>,
    pub world: Option<(Entry, SkyWorld)>,
    /// What did not read: a tag whose values the layer cannot run on, a
    /// second tag of a group.
    pub problems: Vec<String>,
}

/// What is in force from the map's tags, for `render.clouds`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InForce {
    pub selected: Selected,
    /// The `clds` tag in force (its datum), when the map has one that read.
    pub clouds: Option<u32>,
    pub painted: Vec<u32>,
    /// The `wrld` tag in force and its world.
    pub world: Option<(u32, SkyWorld)>,
    /// The world of the map's store level (its `world.yaml`), in force when
    /// the map has no `wrld` tag that read.
    pub level_world: Option<SkyWorld>,
    /// What did not read, at the load or at a live edit since.
    pub problems: Vec<String>,
    /// Live edits of either tag put in force since the load.
    pub live_edits: u32,
}

static IN_FORCE: Mutex<Option<InForce>> = Mutex::new(None);

/// What [`install`] and [`written`] put in force.
pub fn in_force() -> InForce {
    IN_FORCE.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

pub fn put_world(world: Option<SkyWorld>) {
    #[cfg(feature = "gpu")]
    native_render::day_cycle::set_world(world.as_ref().map(world_of));
    #[cfg(not(feature = "gpu"))]
    let _ = world;
}

/// Puts `found` in force: its layer and painted layers (none: no clouds
/// from a tag, `fallback` in their place when given) and its world (none:
/// `level_world`, the store level's own, when given, else the default
/// planet). Logs once what did not read.
pub fn install(map: &str, found: &Found, fallback: Option<(SkyClouds, Vec<u32>)>, level_world: Option<SkyWorld>) {
    for problem in &found.problems {
        logging::warn!(target: "clouds", "sky tags: {map}: {problem}");
    }
    match (&found.clouds, fallback) {
        (Some(c), _) => {
            sky_clouds::set(Some(c.layer));
            sky_clouds::set_painted(c.painted.clone());
        }
        (None, Some((layer, painted))) => {
            sky_clouds::set(Some(layer));
            sky_clouds::set_painted(painted);
        }
        (None, None) => {
            sky_clouds::set(None);
            sky_clouds::set_painted(Vec::new());
        }
    }
    let level_world = level_world.filter(|_| found.world.is_none());
    put_world(found.world.map(|(_, w)| w).or(level_world));
    *IN_FORCE.lock().unwrap_or_else(|e| e.into_inner()) = Some(InForce {
        selected: found.selected,
        clouds: found.clouds.as_ref().map(|c| c.tag.datum),
        painted: found.clouds.as_ref().map(|c| c.painted.clone()).unwrap_or_default(),
        world: found.world.map(|(t, w)| (t.datum, w)),
        level_world,
        problems: found.problems.clone(),
        live_edits: 0,
    });
}

/// Runs `f` over what is in force, which a live edit of a tag changes
/// (`game-core`'s `sky_tag_store::written`).
pub fn with_in_force<T>(f: impl FnOnce(&mut InForce) -> T) -> T {
    let mut state = IN_FORCE.lock().unwrap_or_else(|e| e.into_inner());
    f(state.get_or_insert_with(InForce::default))
}

/// The renderer's world for a `wrld` tag (`native_render::day_cycle::World`):
/// a value left out is the kind's default or the sky tag's sun's.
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

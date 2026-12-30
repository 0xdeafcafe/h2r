//! The loaded map's weather put in force (docs/engine/native-render/post/weather.md,
//! "In the game"): a map made here has it in the sky document in its package,
//! a disc map in the `skybox` item a package that is on has for it, else in
//! the copy the map carries, and a disc map with none of them in its own
//! `weat` tag. The renderer draws it
//! (`native_render::falling`) under every lighting but Retail, in place of the
//! original's sheets.
//!
//! [`ensure`] reads the document once per map load, beside the map's mist.
//! [`built`] works out the level's roofs and reads its own weather as its BSP
//! loads. [`frame`] puts the weather at the clock's hour in force, lit by the
//! level's own lights, and says what is heard of it (`sound_feed::weather`).
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use timeline::host_clock::Instant;

use ::level_air::{LevelAir, drift_roofs_of, of_tag, roofs_of};
use content::air_doc::AirDoc;
use guest_layout::memory::GuestMemory;
use native_render::falling::{self, Roofs, Weather};
use native_render::sun_live::{TICKS_PER_SECOND, noted_tick, time_now};
use render_bridge::native_map_work;
use tags::geometry::TagView;

use crate::sound_feed::weather as sound;

/// The hour with no clock set, as the mist has it.
const NOON: f32 = 12.0;
/// The game stands still when its tick has not moved for so long.
const STILL: Duration = Duration::from_millis(300);

/// What the weather in force is of: the hour, the level's lights as published
/// and the BSP's roofs.
type Turn = (f32, Option<u64>, u64);

struct Loaded {
    map: String,
    generation: u64,
    /// `None` for a map whose documents say nothing of weather.
    air: Option<LevelAir>,
    drawn: Option<Turn>,
    /// The tick last seen and since when it stands.
    tick: (u32, Instant),
}

/// What a BSP gave as it loaded.
struct Built {
    map: String,
    generation: u64,
    /// Another for each.
    number: u64,
    roofs: Option<Arc<Roofs>>,
    /// The level's own weather, when it is a kind that is drawn.
    own: Option<Weather>,
}

static LOADED: Mutex<Option<Loaded>> = Mutex::new(None);
static BUILT: Mutex<Option<Built>> = Mutex::new(None);
/// The sky documents of the packages that are on, by map.
static PACKAGED: Mutex<BTreeMap<String, AirDoc>> = Mutex::new(BTreeMap::new());

fn lock<T>(of: &'static Mutex<T>) -> std::sync::MutexGuard<'static, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

/// Takes the sources of the `skybox` items of the packages that are on, each
/// with its map, in the set's order, in place of what it had. The first for a
/// map keeps it. A map loaded after it has its weather.
pub fn install_packaged<D: AsRef<[u8]>>(documents: impl IntoIterator<Item = (String, D)>) {
    let mut out = BTreeMap::new();
    for (map, bytes) in documents {
        match AirDoc::parse(bytes.as_ref()) {
            Ok(doc) => {
                out.entry(map.to_ascii_lowercase()).or_insert(doc);
            }
            Err(why) => logging::warn!(target: "weather", "{map}: a package's sky document does not read: {why}"),
        }
    }
    *lock(&PACKAGED) = out;
}

/// The air of the map `map`: its own package's document, else the one a
/// package that is on has for it. `None` for one that says nothing of weather.
fn read(map: &str) -> Option<AirDoc> {
    let doc = match game_core::new_maps::mounted_packages().by_name(map) {
        Some(served) => served.package.air().unwrap_or_else(|why| {
            logging::warn!(target: "weather", "{map}: its sky document does not read: {why}");
            None
        }),
        None => lock(&PACKAGED).get(&map.to_ascii_lowercase()).cloned(),
    };
    doc.filter(|d| !d.says_nothing())
}

/// Reads the sky document of map `map` at map load `generation`, once per
/// load.
pub fn ensure(map: &str, generation: u64) {
    let mut loaded = lock(&LOADED);
    if loaded.as_ref().is_some_and(|l| l.map == map && l.generation == generation) {
        return;
    }
    falling::set(None);
    *loaded = Some(Loaded { map: map.to_owned(), generation, air: read(map).map(LevelAir::of), drawn: None, tick: (0, Instant::now()) });
}

/// Fields of a structure BSP: the weather palette, whose entries name a `weat`
/// tag, and the clusters, which name an entry.
mod sbsp {
    pub const PALETTE: usize = 0x84;
    pub const ENTRY: usize = 0x88;
    pub const TAG: usize = 0x24;
    pub const CLUSTERS: usize = 0x9c;
    pub const CLUSTER: usize = 0xb0;
    pub const WEATHER: usize = 0x76;
    pub const HEADER: usize = 0xa4;
}

/// The weather most of a BSP's clusters have, from its tag, and which clusters
/// have any. `None` with none, and for a kind that is not drawn.
fn own_weather(map: &mut crate::native_map::NativeMap, bsp: map::TagId) -> Result<Option<(Weather, Vec<bool>)>, String> {
    let fail = |e: &dyn std::fmt::Display| e.to_string();
    let Some(location) = map.tag(bsp).map_err(|e| fail(&e))?.location.clone() else { return Ok(None) };
    let bytes = map.read_tag_bytes(bsp).map_err(|e| fail(&e))?;
    let view = TagView::new(&bytes, location.address);
    let header = view.at(0, sbsp::HEADER).map_err(|e| fail(&e))?;
    let palette = view.block(header, sbsp::PALETTE, sbsp::ENTRY).map_err(|e| fail(&e))?;
    if palette.is_empty() {
        return Ok(None);
    }
    let mut had = vec![0usize; palette.len()];
    let mut falls_in = Vec::new();
    for cluster in view.block(header, sbsp::CLUSTERS, sbsp::CLUSTER).map_err(|e| fail(&e))? {
        let entry = i16::from_le_bytes([cluster[sbsp::WEATHER], cluster[sbsp::WEATHER + 1]]);
        let n = usize::try_from(entry).ok().and_then(|i| had.get_mut(i));
        falls_in.push(n.is_some());
        if let Some(n) = n {
            *n += 1;
        }
    }
    let Some((most, _)) = had.iter().enumerate().filter(|(_, n)| **n > 0).max_by_key(|(_, n)| **n) else { return Ok(None) };
    let word = |b: &[u8], at: usize| b.get(at..at + 4).map(|v| u32::from_le_bytes([v[0], v[1], v[2], v[3]]));
    let id = word(palette[most], sbsp::TAG).map(map::TagId).ok_or("its weather palette is cut short")?;
    if id == map::TagId::NULL {
        return Ok(None);
    }
    let tag = map.tag(id).map_err(|e| fail(&e))?.clone();
    let Some(location) = &tag.location else { return Ok(None) };
    let bytes = map.read_tag_bytes(id).map_err(|e| fail(&e))?;
    let view = TagView::new(&bytes, location.address);
    let root = view.at(0, ::level_air::ROOT).map_err(|e| fail(&e))?;
    let sheets = view.block(root, 0x8, ::level_air::ELEMENT).map_err(|e| fail(&e))?.concat();
    let particles = view.block(root, 0x0, ::level_air::PARTICLES).map_err(|e| fail(&e))?.concat();
    let name = tag.name.as_deref().ok_or("its weather tag has no name")?;
    Ok(of_tag(name, root, &sheets, &particles).map(|weather| (weather, falls_in)))
}

/// The document as the map carries it, in a tag of our own
/// (docs/apps/studio/weather.md): for a level of the disc whose package's
/// document nobody gave to [`install_packaged`]. `None` with no such tag.
fn carried(map: &mut crate::native_map::NativeMap) -> Result<Option<AirDoc>, String> {
    let group = map::FourCC(AirDoc::GROUP);
    let found = map.tags().iter().find(|t| t.group == group && t.name.as_deref() == Some(AirDoc::PATH));
    let Some((id, at)) = found.and_then(|t| Some((t.id, t.location.as_ref()?.address))) else { return Ok(None) };
    let bytes = map.read_tag_bytes(id).map_err(|e| e.to_string())?;
    let view = TagView::new(&bytes, at);
    let root = view.at(0, AirDoc::ROOT).map_err(|e| e.to_string())?;
    let word = |at: usize| u32::from_le_bytes([root[at], root[at + 1], root[at + 2], root[at + 3]]);
    let text = view.range(word(4), u64::from(word(0))).map_err(|e| e.to_string())?;
    AirDoc::parse(text).map(|doc| Some(doc).filter(|d| !d.says_nothing()))
}

/// Has the loaded map drawn by the document it carries, when it has no other.
/// Whether it has one now.
fn written(name: &str, generation: u64, map: &mut crate::native_map::NativeMap) -> bool {
    let mut loaded = lock(&LOADED);
    let Some(l) = loaded.as_mut().filter(|l| l.map == name && l.generation == generation) else { return false };
    if l.air.is_none() {
        l.air = carried(map).unwrap_or_else(|why| {
            logging::warn!(target: "weather", "{name}: the weather it carries does not read: {why}");
            None
        }).map(LevelAir::of);
    }
    l.air.is_some()
}

/// Takes what the weather needs of a BSP that is loading: its roofs, from the
/// `world` built of it, and its own weather when no document has one. On the
/// loader's thread. A level with neither keeps no roofs.
pub fn built(name: &str, generation: u64, map: &mut crate::native_map::NativeMap, bsp: map::TagId, world: &native_render::world::World) {
    static NUMBER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let written = written(name, generation, map);
    let own = if written {
        None
    } else {
        own_weather(map, bsp).unwrap_or_else(|why| {
            logging::warn!(target: "weather", "{name}: its own weather does not read: {why}; the original's sheets draw");
            None
        })
    };
    let roofs = match &own {
        // Rain comes straight down; snow and ash get in under a cliff.
        Some((weather, falls_in)) if weather.rain.amount <= 0.0 => drift_roofs_of(world, falls_in),
        Some(_) => roofs_of(world),
        None => written.then(|| roofs_of(world)).flatten(),
    }
    .map(Arc::new);
    let own = own.map(|(weather, _)| weather);
    let number = NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    *lock(&BUILT) = Some(Built { map: name.to_owned(), generation, number, roofs, own });
}

/// Puts the map's weather in force as it is now, and has it heard; called once
/// a frame.
pub fn frame(mem: &dyn GuestMemory) {
    let mut loaded = lock(&LOADED);
    if loaded.as_ref().is_some_and(|l| l.generation != native_map_work::generation()) {
        *loaded = None;
        falling::set(None);
    }
    let Some(l) = loaded.as_mut() else {
        sound::hear(mem, None);
        return;
    };
    let hour = time_now().or_else(|| l.air.as_ref()?.doc().hour).unwrap_or(NOON);
    put(l, hour);
    heard(l, mem, hour);
}

fn put(l: &mut Loaded, hour: f32) {
    let built = lock(&BUILT);
    let built = built.as_ref().filter(|b| b.map == l.map && b.generation == l.generation);
    let own = built.and_then(|b| b.own.as_ref());
    if l.air.is_none() && own.is_none() {
        // Another BSP of the map had one.
        if l.drawn.take().is_some() {
            falling::set(None);
        }
        return;
    }
    let turn = (hour, crate::level_mist::lights_published(), built.map_or(0, |b| b.number));
    if l.drawn == Some(turn) {
        return;
    }
    l.drawn = Some(turn);
    let roofs = built.and_then(|b| b.roofs.clone());
    let lamps = crate::level_mist::standing_lamps();
    falling::set(match (&mut l.air, own) {
        (Some(air), _) => {
            air.over(roofs);
            Some(air.at(hour, lamps))
        }
        (None, Some(own)) => Some(falling::Level::new(own.clone(), roofs, lamps).by_place()),
        (None, None) => None,
    });
}

/// Has the weather of a document heard while it is drawn and the game goes on.
/// A level's own has its sounds in the level.
fn heard(l: &mut Loaded, mem: &dyn GuestMemory, hour: f32) {
    let (before, since) = l.tick;
    let tick = noted_tick();
    if tick != before {
        l.tick = (tick, Instant::now());
    }
    let goes = tick != before || since.elapsed() < STILL;
    let Some(air) = l.air.as_ref().filter(|_| goes && falling::stands_in()) else {
        sound::hear(mem, None);
        return;
    };
    let now = air.heard(hour);
    sound::hear(mem, Some(sound::Air { named: now.named, rain: now.rain, wind: now.wind }));
    let Some(storm) = now.thunder else { return };
    // A tick that jumped (a load, a revert) has no thunder of what it passed.
    if tick <= before || tick - before > 2 * TICKS_PER_SECOND as u32 {
        return;
    }
    let seconds = |tick: u32| f64::from(tick) / f64::from(TICKS_PER_SECOND);
    for strike in storm.between(seconds(before), seconds(tick)) {
        sound::thunder(strike.heard_after(), strike.loud());
    }
}

/// Whether the loaded map has weather the game's own lights shine on.
pub(crate) fn is_lit() -> bool {
    lock(&LOADED).as_ref().is_some_and(|l| l.drawn.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package_s_sky_is_for_its_map_and_the_first_keeps_it() {
        let of = |often: f32| format!(r#"{{ "weather": {{ "lightning": {{ "often": {often:?} }} }} }}"#);
        install_packaged([("Invented".to_owned(), of(3.0)), ("invented".to_owned(), of(9.0)), ("other".to_owned(), "no document".to_owned())]);
        let held = lock(&PACKAGED).clone();
        assert_eq!(held.len(), 1);
        assert_eq!(held["invented"], AirDoc::parse(of(3.0).as_bytes()).unwrap());
        install_packaged(Vec::<(String, String)>::new());
        assert!(lock(&PACKAGED).is_empty());
    }
}

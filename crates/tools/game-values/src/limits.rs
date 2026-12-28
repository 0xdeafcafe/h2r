//! What a level can hold (docs/apps/studio/globals-editor.md, "Limits"):
//! one list, with what the original Xbox keeps and what this game keeps, how
//! each is counted and where the number is from. The level's Properties,
//! Place, Problems, the export and the Limits pane all read it.
//!
//! A number of this game's is read from the constant the engine is made
//! with, and what a running game fills ([`PLAYING`]) from the table its pools
//! are made from (`pool_sizes::TABLE`), so the list and the game agree.

use level_geo::limits::GeoLimits;
use map::limits::{Limits, OBJECT_TYPES};
use map::{CacheTarget, CacheType};
use pool_sizes::Pool;
use serde_json::Value;

/// What is counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum What {
    File,
    TagMemory,
    /// The weapons, vehicles and items that come back.
    ComeBack,
    /// The placements of an object type (`map::limits::OBJECT_TYPE_NAMES`).
    Placed(usize),
    Faces,
    Edges,
    Corners,
    Planes,
    Nodes,
    Lookups,
    Rooms,
    Openings,
}

/// How its numbers are told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Bytes,
    Count,
}

/// One thing there is only so much room for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limit {
    pub what: What,
    /// Its key in the window and the agent API.
    pub id: &'static str,
    pub name: &'static str,
    pub unit: Unit,
    /// The most on the original Xbox and in this game.
    pub xbox: u64,
    pub here: u64,
    /// How it is counted.
    pub counted: &'static str,
    /// What comes of one too many on the original.
    pub over: &'static str,
    /// What to do about it.
    pub change: &'static str,
    /// The line its number is from.
    pub source: &'static str,
}

const NO_PLACE: &str = "An original Xbox keeps no place for more and writes over what is beside it";
const TOO_WIDE: &str = "A number in the original's file has no room for more, so the level is not built";
const NOT_LOADED: &str = "An original Xbox does not load it";
const TAKE_OUT: &str =
    "take some of them out: the original keeps no state for more, and writes over what is beside it";
const LESS_GROUND: &str = "make the ground and the walls of fewer pieces";
const LEVEL_LIMITS: &str = "crates/formats/map/src/limits.rs";
const GROUND_LIMITS: &str = "crates/tools/collision-build/src/lib.rs";
const ROOM_LIMITS: &str = "crates/engine/level-geo/src/limits.rs";

/// What the placements of an object type are called: in the list, in an
/// export, in the Limits pane. `None` for a type a level places none of.
const PLACED: [Option<(&str, &str)>; OBJECT_TYPES] = [
    Some(("characters", "Characters")),
    Some(("vehicles", "Vehicles")),
    Some(("weapons", "Weapons")),
    Some(("equipment", "Equipment")),
    None,
    None,
    Some(("scenery", "Scenery")),
    Some(("machines", "Machines")),
    Some(("controls", "Controls")),
    // Halo 2 has no `lifi` tag, so the block of these is empty in every level.
    None,
    Some(("sounds", "Placed sounds")),
    Some(("crates", "Crates")),
    Some(("creatures", "Creatures")),
];

fn count(what: What, id: &'static str, name: &'static str, [xbox, here]: [usize; 2]) -> Limit {
    Limit {
        what,
        id,
        name,
        unit: Unit::Count,
        xbox: xbox as u64,
        here: here as u64,
        counted: "Every one placed in the level",
        over: NO_PLACE,
        change: TAKE_OUT,
        source: LEVEL_LIMITS,
    }
}

/// The weapons, vehicles and items that come back.
pub fn come_back() -> Limit {
    let most = [Limits::RETAIL.netgame_equipment, Limits::ENGINE.netgame_equipment];
    Limit {
        counted: "Every weapon, vehicle and powerup that comes back once it is taken",
        ..count(What::ComeBack, "come-back", "Weapons and vehicles that come back", most)
    }
}

/// The placements of `object_type`; `None` for a type a level places none
/// of.
pub fn placed(object_type: usize) -> Option<Limit> {
    let (id, name) = (*PLACED.get(object_type)?)?;
    let most = [Limits::RETAIL.placements_of(object_type), Limits::ENGINE.placements_of(object_type)];
    Some(count(What::Placed(object_type), id, name, most))
}

/// What one structure of a level holds: each has limits of its own.
pub fn structure() -> [Limit; 8] {
    use collision_build::Limits as Ground;
    let (xbox, here) = (Ground::HALO2, Ground::STRUCTURE);
    let (rooms, now) = (GeoLimits::RETAIL, GeoLimits::default());
    let ground = |what, id, name, counted, most| Limit {
        counted,
        over: TOO_WIDE,
        change: LESS_GROUND,
        source: GROUND_LIMITS,
        ..count(what, id, name, most)
    };
    let room = |what, id, name, counted, most: [u32; 2]| Limit {
        counted,
        over: NO_PLACE,
        change: "join some of its rooms",
        source: ROOM_LIMITS,
        ..count(what, id, name, most.map(|n| n as usize))
    };
    [
        ground(What::Faces, "faces", "Solid ground, faces", "The faces players and shots hit", [xbox.surfaces, here.surfaces]),
        ground(What::Edges, "edges", "Solid ground, edges", "The lines between those faces", [xbox.edges, here.edges]),
        ground(What::Corners, "corners", "Solid ground, corners", "The points those lines meet in", [xbox.vertices, here.vertices]),
        ground(What::Planes, "planes", "Solid ground, planes", "The flat planes the faces lie in", [xbox.planes, here.planes]),
        ground(What::Nodes, "nodes", "Solid ground, splits", "The cuts that find a face on its plane", [xbox.nodes_2d, here.nodes_2d]),
        ground(What::Lookups, "lookups", "Solid ground, lookups", "The entries the game finds a face by", [xbox.refs, here.refs]),
        room(What::Rooms, "rooms", "Rooms", "What the level is cut into, so that only what can be seen is drawn", [rooms.clusters, now.clusters]),
        room(What::Openings, "openings", "Openings between rooms", "The openings one room is seen through from another", [rooms.portals, now.portals]),
    ]
}

/// The file and the tag memory of a level of `kind`; none for a file that is
/// no level.
pub fn file(kind: CacheType) -> Vec<Limit> {
    let bytes = |what, id, name, most: [Option<u64>; 2], counted, over, change, source| {
        let [Some(xbox), Some(here)] = most else { return None };
        Some(Limit { what, id, name, unit: Unit::Bytes, xbox, here, counted, over, change, source })
    };
    let both = [CacheTarget::Xbox, CacheTarget::Port];
    [
        bytes(
            What::File,
            "file",
            "File",
            both.map(|t| t.file_size_limit(kind).ok()),
            "The whole map file, as it is written",
            NOT_LOADED,
            "use smaller pictures, or fewer sounds and models of its own",
            "crates/formats/map/src/writer.rs",
        ),
        bytes(
            What::TagMemory,
            "tag-memory",
            "Tag memory",
            both.map(|t| t.metadata_limit(kind).ok().map(u64::from)),
            "What its tags take once the level is loaded. The original's is the largest level known to load",
            NOT_LOADED,
            "use fewer kinds of thing in the map, or a level with less geometry",
            "crates/formats/map/src/target.rs",
        ),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// All of a level of `kind`: its file, what comes back, what is placed, and
/// one structure.
pub fn level(kind: CacheType) -> Vec<Limit> {
    let mut all = file(kind);
    if kind == CacheType::Multiplayer {
        all.push(come_back());
    }
    all.extend((0..OBJECT_TYPES).filter_map(placed));
    all.extend(structure());
    all
}

/// Where the most a running game has room for is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Room {
    /// In its answer, as it may be started at the original's sizes.
    Said(&'static str),
    /// Every game of this build has the same, and does not say it.
    Fixed,
}

/// Something a running game fills. What this build keeps is known without
/// one; the most here is what the game that runs says, where it says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Playing {
    pub id: &'static str,
    pub name: &'static str,
    pub unit: Unit,
    /// The most on the original Xbox and in this build.
    pub xbox: u64,
    pub here: u64,
    pub counted: &'static str,
    /// Its method in the game's agent API, and where in the answer the count
    /// now, the most seen (nowhere for one the game keeps no mark of) and the
    /// room are. A name in a list of rows is the row of that name.
    pub method: &'static str,
    pub now: &'static str,
    pub peak: Option<&'static str>,
    pub room: Room,
    pub source: &'static str,
}

const POOLS: &str = "crates/engine/pool-sizes/src/lib.rs";

/// What the running game says of a pool.
struct Paths {
    method: &'static str,
    now: &'static str,
    peak: Option<&'static str>,
    room: &'static str,
}

/// A row of `pool_sizes::TABLE`, in the pane's words.
const fn pool(pool: Pool, id: &'static str, name: &'static str, counted: &'static str, at: Paths) -> Playing {
    let row = pool.row();
    let unit = match row.unit {
        pool_sizes::Unit::Bytes => Unit::Bytes,
        pool_sizes::Unit::Things | pool_sizes::Unit::Pages => Unit::Count,
    };
    Playing {
        id,
        name,
        unit,
        xbox: row.original as u64,
        here: row.here as u64,
        counted,
        method: at.method,
        now: at.now,
        peak: at.peak,
        room: Room::Said(at.room),
        source: POOLS,
    }
}

const fn sim(now: &'static str, peak: &'static str, room: &'static str) -> Paths {
    Paths { method: "sim.pools", now, peak: Some(peak), room }
}

/// What a running game fills, in the order it is listed.
pub const PLAYING: &[Playing] = &[
    pool(
        Pool::Objects,
        "objects",
        "Objects at once",
        "Everything that is there: scenery, characters, weapons, vehicles, shots",
        sim("/objects/live", "/objects/peak_live", "/objects/capacity"),
    ),
    pool(
        Pool::ObjectMemory,
        "object-memory",
        "Object memory",
        "What those objects take",
        sim("/objects/heap/used", "/objects/heap/peak_used", "/objects/heap/size"),
    ),
    pool(
        Pool::PhysicsParts,
        "physics",
        "Things that move and fall",
        "The objects the physics has hold of",
        sim("/components/live", "/components/peak_live", "/components/capacity"),
    ),
    pool(
        Pool::Effects,
        "effects",
        "Effects",
        "Explosions, sparks, dust and smoke at once",
        sim("/effects/effect/live", "/effects/effect/peak_live", "/effects/effect/capacity"),
    ),
    pool(
        Pool::Particles,
        "particles",
        "Particles",
        "The single specks those effects are made of",
        sim("/effects/particle/live", "/effects/particle/peak_live", "/effects/particle/capacity"),
    ),
    pool(
        Pool::Lights,
        "lights",
        "Lights",
        "Lights that come and go: shots, engines, torches",
        sim("/effects/light/live", "/effects/light/peak_live", "/effects/light/capacity"),
    ),
    pool(
        Pool::Decals,
        "decals",
        "Marks on walls",
        "Bullet holes, burns and blood",
        Paths { method: "world.pools", now: "/decals", peak: None, room: "/capacity/decals" },
    ),
    pool(
        Pool::Actors,
        "ai",
        "Characters that think",
        "Enemies and allies the game runs",
        sim("/ai/actors/live", "/ai/actors/peak_live", "/ai/actors/capacity"),
    ),
    pool(
        Pool::Squads,
        "squads",
        "Squads",
        "The groups those characters are in",
        sim("/ai/squads/live", "/ai/squads/peak_live", "/ai/squads/capacity"),
    ),
    Playing {
        id: "sounds",
        name: "Sounds",
        unit: Unit::Count,
        xbox: sim_sound::instances::CAPACITY as u64,
        here: sim_sound::instances::CAPACITY as u64,
        counted: "Sounds playing at this moment: shots, steps, speech, engines, music",
        method: "audio.voices",
        now: "/starts/playing",
        peak: None,
        room: Room::Fixed,
        source: "crates/engine/sim-sound/src/instances.rs",
    },
];

/// What a running game says of one of [`PLAYING`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
    pub now: u64,
    /// The most at once since the game started; `now` where it keeps no mark.
    pub most: u64,
    /// The most this game has room for.
    pub here: u64,
}

fn at<'v>(answer: &'v Value, path: &str) -> Option<&'v Value> {
    path.split('/').skip(1).try_fold(answer, |v, key| match v {
        Value::Array(rows) => rows.iter().find(|r| r["name"] == key),
        v => v.get(key),
    })
}

impl Playing {
    /// Its numbers in the game's answer to `method`; `None` when the game
    /// does not say, as before a level has started.
    pub fn read(&self, answer: &Value) -> Option<Seen> {
        let number = |path: &str| at(answer, path)?.as_u64();
        let now = number(self.now)?;
        let most = self.peak.and_then(number).unwrap_or(now).max(now);
        let here = match self.room {
            Room::Said(path) => number(path)?,
            Room::Fixed => self.here,
        };
        Some(Seen { now, most, here })
    }

    /// What this build keeps, said where no game has been read: `4,096`, or
    /// `2,048, as the original` for one that is not raised.
    pub fn kept(&self) -> String {
        let here = self.unit.whole(self.here);
        if self.raised() { here } else { format!("{here}, as the original") }
    }

    /// Whether this build keeps more than the original.
    pub const fn raised(&self) -> bool {
        self.here > self.xbox
    }
}

/// How near a count is to its most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Near {
    Room,
    /// Nine in ten or more.
    Close,
    Over,
}

/// Where a warning starts: at nine in ten.
pub fn near(now: u64, most: u64) -> Near {
    if now > most {
        Near::Over
    } else if now > 0 && now * 10 >= most * 9 {
        Near::Close
    } else {
        Near::Room
    }
}

/// How full it is: `112%`, `under 1%`, `0%`.
pub fn full(now: u64, most: u64) -> String {
    match (now, now * 100 / most.max(1)) {
        (0, _) => "0%".to_owned(),
        (_, 0) => "under 1%".to_owned(),
        // One too many never reads as all there is.
        (_, 100) if now > most => "101%".to_owned(),
        (_, share) => format!("{share}%"),
    }
}

/// `n` with its thousands apart: `32,767`.
pub fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// So many bytes in megabytes, to one place, rounded up: what is over a
/// bound never reads as at it.
pub fn megabytes(bytes: u64) -> String {
    let tenths = (bytes * 10).div_ceil(1 << 20);
    format!("{}.{}", tenths / 10, tenths % 10)
}

impl Unit {
    /// The count alone: `39.5`, `6,666`.
    pub fn number(self, n: u64) -> String {
        match self {
            Unit::Bytes => megabytes(n),
            Unit::Count => thousands(n),
        }
    }

    /// A number on its own, with what it counts in: `80.0 MB`, `100`.
    pub fn whole(self, n: u64) -> String {
        match self {
            Unit::Bytes => format!("{} MB", megabytes(n)),
            Unit::Count => thousands(n),
        }
    }

    /// The most, as it stands after the count: `of 80.0 MB`, `of 100`.
    pub fn most(self, n: u64) -> String {
        format!("of {}", self.whole(n))
    }
}

impl Limit {
    /// What the status bar says of a row: `112 of 100. An original Xbox
    /// keeps no place for more and writes over what is beside it. This game
    /// keeps 255.`
    pub fn told(&self, now: u64) -> String {
        let here = match self.unit {
            Unit::Bytes => format!("{} MB", megabytes(self.here)),
            Unit::Count => thousands(self.here),
        };
        let first = format!("{} {}", self.unit.number(now), self.unit.most(self.xbox));
        if near(now, self.xbox) == Near::Over {
            format!("{first}. {}. This game keeps {here}.", self.over)
        } else {
            format!("{first} on an original Xbox. {}. This game keeps {here}.", self.counted)
        }
    }

    /// The one line of Problems for one that is over.
    pub fn problem(&self, now: u64) -> Option<String> {
        (near(now, self.xbox) == Near::Over)
            .then(|| format!("{}: {} {} on an original Xbox", self.name, self.unit.number(now), self.unit.most(self.xbox)))
    }

    /// What Place and the view say of the kind in hand, from nine in ten:
    /// `4 more fit on an original Xbox`.
    pub fn left(&self, now: u64) -> Option<String> {
        match near(now, self.xbox) {
            Near::Room => None,
            Near::Close if now == self.xbox => Some("No more fit on an original Xbox".to_owned()),
            Near::Close => Some(format!("{} more fit on an original Xbox", thousands(self.xbox - now))),
            Near::Over => Some(format!("{} more than an original Xbox keeps", thousands(now - self.xbox))),
        }
    }
}

/// The rows of a table in their order: fullest on the original first, then
/// as the list has them. What could not be counted is last.
pub fn fullest(counts: &[(Limit, Option<u64>)]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..counts.len()).collect();
    let share = |n: usize| counts[n].1.map_or(-1.0, |now| now as f64 / counts[n].0.xbox.max(1) as f64);
    order.sort_by(|a, b| share(*b).total_cmp(&share(*a)));
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_multiplayer_level_has_both_numbers_of_everything() {
        let all = level(CacheType::Multiplayer);
        let of = |id: &str| all.iter().find(|l| l.id == id).unwrap_or_else(|| panic!("{id}"));
        assert_eq!((of("come-back").xbox, of("come-back").here), (100, 255));
        assert_eq!((of("scenery").xbox, of("scenery").here), (2000, 32_767));
        assert_eq!((of("faces").xbox, of("faces").here), (32_767, 32_767));
        assert_eq!((of("lookups").xbox, of("lookups").here), (65_535, 8_388_607));
        assert_eq!((of("rooms").xbox, of("openings").xbox), (512, 512));
        assert_eq!((of("file").unit.most(of("file").xbox), of("file").unit.most(of("file").here)), ("of 80.0 MB".into(), "of 200.0 MB".into()));
        assert_eq!(of("tag-memory").unit.most(of("tag-memory").xbox), "of 7.0 MB");
        let mut ids: Vec<_> = all.iter().map(|l| l.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), all.len());
        assert!(all.iter().all(|l| l.xbox <= l.here && !l.source.is_empty()));
    }

    #[test]
    fn nothing_comes_back_in_a_campaign_level() {
        assert!(level(CacheType::Campaign).iter().all(|l| l.what != What::ComeBack));
        assert_eq!(placed(4), None);
        assert_eq!(placed(99), None);
    }

    #[test]
    fn a_pool_says_what_this_game_keeps_and_when_that_is_the_originals() {
        for p in PLAYING {
            assert!(p.xbox > 0 && p.here >= p.xbox, "{}", p.id);
            assert_eq!(p.kept().ends_with("as the original"), !p.raised(), "{}", p.id);
        }
        let of = |id: &str| PLAYING.iter().find(|p| p.id == id).unwrap();
        assert_eq!((of("effects").xbox, of("effects").here), (u64::from(Pool::Effects.original()), u64::from(Pool::Effects.here())));
        assert_eq!(of("objects").kept(), "2,048, as the original");
        assert_eq!(of("object-memory").kept(), "1.0 MB, as the original");
        assert_eq!(of("sounds").kept(), "384, as the original");
    }

    #[test]
    fn the_originals_pools_are_the_engines_own_numbers() {
        use sim_effects::particle::table::ParticleLimits;
        use sim_effects::table::EffectLimits;
        use sim_objects::lights::LightLimits;
        use sim_objects::limits::{ObjectLimits, PhysicsLimits};
        let of = |id: &str| PLAYING.iter().find(|p| p.id == id).unwrap().xbox;
        assert_eq!(of("objects"), u64::from(ObjectLimits::RETAIL.slots));
        assert_eq!(of("object-memory"), u64::from(ObjectLimits::RETAIL.heap_bytes));
        assert_eq!(of("physics"), u64::from(PhysicsLimits::RETAIL.components));
        assert_eq!(of("effects"), u64::from(EffectLimits::RETAIL.effects));
        assert_eq!(of("particles"), u64::from(ParticleLimits::RETAIL.particles));
        assert_eq!(of("lights"), u64::from(LightLimits::RETAIL.lights));
    }

    #[test]
    fn a_running_game_is_read_by_name() {
        let answer = serde_json::json!({
            "objects": {"live": 700, "peak_live": 901, "capacity": 2048, "heap": {"used": 5, "peak_used": 9, "size": 1048576}},
            "effects": {"light": {"live": null, "capacity": null}},
            "ai": [{"name": "props", "live": 1}, {"name": "actors", "live": 30, "peak_live": 41, "capacity": 512}],
        });
        let read = |id: &str| PLAYING.iter().find(|p| p.id == id).unwrap().read(&answer);
        assert_eq!(read("objects"), Some(Seen { now: 700, most: 901, here: 2048 }));
        assert_eq!(read("ai"), Some(Seen { now: 30, most: 41, here: 512 }));
        assert_eq!(read("lights"), None);
        assert_eq!(read("squads"), None);
        let heard = serde_json::json!({"starts": {"requested": 90, "playing": 17}});
        let sounds = PLAYING.iter().find(|p| p.method == "audio.voices").unwrap();
        assert_eq!(sounds.read(&heard), Some(Seen { now: 17, most: 17, here: 384 }));
        assert_eq!(sounds.read(&serde_json::json!({"voices": []})), None);
        let world = serde_json::json!({"decals": 12, "capacity": {"decals": 1024}});
        let decals = PLAYING.iter().find(|p| p.method == "world.pools").unwrap();
        assert_eq!(decals.read(&world), Some(Seen { now: 12, most: 12, here: 1024 }));
    }

    #[test]
    fn a_warning_starts_at_nine_in_ten() {
        assert_eq!([0, 89, 90, 100, 101].map(|n| near(n, 100)), [Near::Room, Near::Room, Near::Close, Near::Close, Near::Over]);
        assert_eq!(near(0, 0), Near::Room);
        assert_eq!(near(461, 512), Near::Close);
        assert_eq!(near(460, 512), Near::Room);
    }

    #[test]
    fn a_share_is_said_as_the_table_says_it() {
        let said = [(112, 100), (61, 100), (11, 2000), (0, 128), (2001, 2000)].map(|(n, m)| full(n, m));
        assert_eq!(said, ["112%", "61%", "under 1%", "0%", "101%"]);
        assert_eq!([7, 999, 1000, 8_388_607].map(thousands), ["7", "999", "1,000", "8,388,607"]);
    }

    #[test]
    fn a_row_is_told_in_the_words_of_the_status_bar() {
        let back = come_back();
        assert_eq!(back.told(112), "112 of 100. An original Xbox keeps no place for more and writes over what is beside it. This game keeps 255.");
        assert!(back.told(61).starts_with("61 of 100 on an original Xbox. "));
        assert_eq!(back.problem(112).unwrap(), "Weapons and vehicles that come back: 112 of 100 on an original Xbox");
        assert_eq!(back.problem(100), None);
        assert_eq!(back.left(96).unwrap(), "4 more fit on an original Xbox");
        assert_eq!(back.left(100).unwrap(), "No more fit on an original Xbox");
        assert_eq!(back.left(112).unwrap(), "12 more than an original Xbox keeps");
        assert_eq!(back.left(89), None);
    }

    #[test]
    fn the_fullest_is_first_and_the_uncounted_last() {
        let counts = [
            (placed(6).unwrap(), Some(11)),
            (come_back(), Some(112)),
            (placed(11).unwrap(), None),
            (placed(10).unwrap(), Some(22)),
        ];
        assert_eq!(fullest(&counts), [1, 3, 0, 2]);
    }
}

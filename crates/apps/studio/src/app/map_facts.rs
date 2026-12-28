//! What the Outliner's header says of the open level: the map's own header
//! (its scenario path, size and checksum), the card its name, description and
//! picture come from, and the game types its markers support. Every value is
//! read from the map or its package; none is made up.
use scenario_edit::geometry::Gameplay;
use scenario_edit::marker_view::{self, Placed, game_markers};
use scenario_edit::{Scenario, Session};

use super::App;
#[cfg(feature = "native")]
use super::map_cards::Card;

/// The game types a level's markers make playable, in the order a
/// multiplayer menu lists them, each with the marker kind that gives it and
/// that kind in words. Juggernaut needs no more than Slayer does.
const GAME_TYPES: [(&str, &str, &str); 7] = [
    ("Slayer", "spawn", "player starts"),
    ("Capture the Flag", "flag_stand", "flag stands"),
    ("Assault", "bomb_spawn", "places a bomb starts"),
    ("Oddball", "ball_spawn", "places the ball starts"),
    ("King of the Hill", "hill", "hills"),
    ("Juggernaut", "spawn", "player starts"),
    ("Territories", "territory", "territories"),
];

/// The most rooms one part of a level can have
/// (`scene_extract::visibility::graph::MAX_CLUSTERS`).
#[cfg(feature = "native")]
const ROOMS: usize = 512;

/// The header of a map file, and the game types of its edited scenario.
#[derive(Clone, Debug, PartialEq)]
pub struct MapFacts {
    /// The map's internal name.
    pub name: String,
    pub scenario_path: String,
    /// The declared file size, bytes.
    pub size: u32,
    /// The checksum its header records.
    pub checksum: u32,
    pub kind: map::CacheType,
    pub game_types: Vec<&'static str>,
    /// The solid faces of the BSP that has the most of its own. The pieces
    /// built into it hold theirs apart.
    pub solid: usize,
}

/// How near the open level is to what a game holds: each count and its most.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LevelLimits {
    /// The BSPs the level is cut into. The faces and the rooms are those of
    /// the one that has the most.
    pub parts: usize,
    pub faces: [usize; 2],
    /// `None` where the rooms are not read.
    pub rooms: Option<[usize; 2]>,
    /// The weapons and vehicles that come back: how many, the most here and
    /// the most on an Xbox.
    pub items: [usize; 3],
}

/// Every marker of the open map as the viewport draws it: the document's
/// areas and the scenario's spawn zones included.
pub(crate) fn placed_now(session: &Session, scenario: &Scenario) -> Vec<Placed> {
    let mut placed = marker_view::placed_with(
        session.markers(),
        |m| Gameplay::of(Some(scenario), m),
        |m| {
            scenario
                .object_tag(m.block, m.index)
                .map_or(game_markers::Item::Equipment, |r| {
                    marker_view::item_of_group(r.group.0)
                })
        },
        |m| session.has_placement_model(m),
        session.volumes(),
        |m| session.marker_area(m),
    );
    placed.extend(marker_view::placed_zones(&scenario.spawn_zones().zones));
    placed
}

impl App {
    /// The open level's card: its package's when it has one, a store
    /// level's (a converted Halo 1 or Halo 3 level, `App::store_level_card`),
    /// else the source's.
    #[cfg(feature = "native")]
    pub fn level_card(&self) -> Option<&Card> {
        let name = self.loaded_map()?;
        let store = self.store_card.as_ref().filter(|_| self.store_loaded.as_deref() == Some(name));
        self.session
            .package_dir()
            .and_then(|dir| self.pkg_cards.get(dir))
            .or(store)
            .or_else(|| self.halo2_card(name))
    }

    /// The header facts and game types of the open level; `None` with no
    /// map open or its file unreadable. Reads the map's header and the
    /// scenario's markers: the caller keeps the answer until the level or
    /// its edits change.
    pub fn map_facts(&self) -> Option<MapFacts> {
        let scenario = self.session.scenario()?;
        let map = self.session.source()?.open().ok()?;
        let header = map.header();
        let kinds: std::collections::HashSet<&'static str> =
            placed_now(&self.session, scenario).iter().map(|p| p.marker.kind.name()).collect();
        let game_types = GAME_TYPES
            .iter()
            .filter(|(_, kind, _)| kinds.contains(kind))
            .map(|(name, _, _)| *name)
            .collect();
        let mut solid = std::collections::HashMap::<usize, usize>::new();
        for s in self.session.collision().iter().flat_map(|c| &c.surfaces).filter(|s| s.instance.is_none()) {
            *solid.entry(s.bsp).or_default() += 1;
        }
        Some(MapFacts {
            name: header.name.clone(),
            scenario_path: header.scenario_path.clone(),
            size: header.file_size,
            checksum: header.checksum,
            kind: header.cache_type,
            game_types,
            solid: solid.into_values().max().unwrap_or(0),
        })
    }

    /// What the open level is and where it is kept: `Multiplayer level, on
    /// the disc`.
    pub(crate) fn level_kind(&self, facts: Option<&MapFacts>) -> String {
        let what = match facts.map(|f| f.kind) {
            Some(map::CacheType::Campaign) => "Campaign level",
            Some(map::CacheType::Multiplayer) => "Multiplayer level",
            _ => "Level",
        };
        if let Some(dir) = self.session.package_dir() {
            return format!("{what}, in {}", self.package_name(dir));
        }
        #[cfg(feature = "native")]
        if self.loaded_map().is_some() && self.picture_off().is_some() {
            return format!("{what}, converted and not saved yet");
        }
        format!("{what}, on the disc")
    }

    /// How near the open level is to its limits, from the `facts` held of it.
    pub(crate) fn level_limits(&mut self, facts: &MapFacts) -> LevelLimits {
        use map::limits::Limits;
        #[cfg(feature = "native")]
        let (parts, rooms) = {
            let groups = self.bsp_groups();
            (groups.len(), groups.iter().map(|g| g.clusters.len()).max().map(|n| [n, ROOMS]))
        };
        #[cfg(not(feature = "native"))]
        let (parts, rooms) = (self.session.scenario().and_then(|s| s.structure_bsps().ok()).map_or(0, |b| b.len()), None);
        let items = self.session.scenario().map_or(0, |s| s.block(scenario_edit::BlockKind::NetgameEquipment).len());
        LevelLimits {
            parts,
            faces: [facts.solid, geometry_edit::collision_build::Limits::STRUCTURE.surfaces],
            rooms,
            items: [items, Limits::ENGINE.netgame_equipment, Limits::RETAIL.netgame_equipment],
        }
    }
}

/// What the Outliner's level card counts of the open level. The BSPs and
/// faces come from the area list the toolbar reads each frame
/// ([`App::level_outline`]); the size, scripts and cutscenes read more, so
/// only the open details ask for them ([`App::level_counts`]). `None` is a
/// count not read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LevelCounts {
    pub bsps: usize,
    pub faces: usize,
    /// Width, depth and height of every BSP's bounds, world units.
    pub size: Option<[f32; 3]>,
    pub scripts: Option<usize>,
    pub cinematics: Option<usize>,
}

#[cfg(feature = "native")]
impl App {
    /// The BSP and face counts alone: cheap enough for the card's summary.
    pub fn level_outline(&mut self) -> LevelCounts {
        let groups = self.bsp_groups();
        LevelCounts { bsps: groups.len(), faces: groups.iter().map(|g| g.faces()).sum(), ..LevelCounts::default() }
    }

    /// Every count of the level card's details. Reads every cluster's
    /// triangles, the scripts and the cutscenes, so it is for the open
    /// details, not every frame of the card.
    pub fn level_counts(&mut self) -> LevelCounts {
        self.sync_cinematics();
        let mut counts = self.level_outline();
        let mut bounds = scenario_edit::geometry::Bounds::EMPTY;
        for geom in self.areas.geoms(&self.session).iter().filter(|g| !g.is_empty()) {
            bounds.add(geom.min);
            bounds.add(geom.max);
        }
        counts.size = (!bounds.is_empty()).then(|| std::array::from_fn(|i| bounds.max[i] - bounds.min[i]));
        counts.scripts = self.scripts_counted();
        counts.cinematics = self.cinematics_counted();
        counts
    }
}

/// The browser's: what the level it opened says.
#[cfg(not(feature = "native"))]
impl App {
    pub fn level_counts(&mut self) -> LevelCounts {
        // Without the game's own file they do not read, and the Scripts page
        // says so.
        if self.has_executable() {
            self.sync_cinematics();
        }
        let (world, _) = self.session.world();
        let mut bounds = scenario_edit::geometry::Bounds::EMPTY;
        for corner in world.iter().flat_map(|t| t.p) {
            bounds.add(corner);
        }
        let bsps = self.session.scenario().and_then(|s| s.structure_bsps().ok()).map_or(0, |b| b.len());
        let size = (!bounds.is_empty()).then(|| std::array::from_fn(|i| bounds.max[i] - bounds.min[i]));
        LevelCounts { bsps, faces: world.len(), size, scripts: self.scripts_counted(), cinematics: self.cinematics_counted() }
    }
}

impl App {
    /// How many scripts the level has, once they are read.
    fn scripts_counted(&self) -> Option<usize> {
        self.scripts_loaded().ok().map(|l| l.entries.iter().filter(|e| e.kind != "global").count())
    }

    /// How many scenes it has, once they are read with its scripts.
    fn cinematics_counted(&self) -> Option<usize> {
        let rows = self.cinematics.rows.as_ref()?.as_ref().ok()?;
        (!self.cinematics.reading).then_some(rows.len())
    }
}

impl LevelCounts {
    /// The card's one summary line: `2 BSPs · 12,500 faces`, or that no
    /// BSP is read.
    pub fn summary(&self) -> String {
        match self.bsps {
            0 => "No BSP read yet".to_owned(),
            n => format!("{} \u{b7} {}", count_words(Some(n), "BSP"), count_words(Some(self.faces), "face")),
        }
    }

    /// The level's size (`320 x 210 x 45`, world units), or why there is none.
    pub fn size_words(&self) -> String {
        match self.size {
            Some([x, y, z]) => format!("{x:.0} x {y:.0} x {z:.0}"),
            None => "Not read yet: no BSP geometry loaded".to_owned(),
        }
    }

    pub fn scripts_words(&self) -> String {
        count_words(self.scripts, "script")
    }

    pub fn cinematics_words(&self) -> String {
        count_words(self.cinematics, "cinematic")
    }
}

impl MapFacts {
    pub(crate) fn multiplayer(&self) -> bool {
        self.kind == map::CacheType::Multiplayer
    }

    /// Every game type: its name, whether the level plays it, and what it
    /// needs of a level.
    pub(crate) fn plays(&self) -> impl Iterator<Item = (&'static str, bool, &'static str)> {
        GAME_TYPES.iter().map(|(name, _, needs)| (*name, self.game_types.contains(name), *needs))
    }

    /// The map file's size in megabytes, to one place.
    pub fn megabytes(&self) -> String {
        format!("{:.1}", f64::from(self.size) / (1024.0 * 1024.0))
    }

    /// The checksum as the map's header holds it, eight hex digits.
    pub fn checksum_hex(&self) -> String {
        format!("{:08X}", self.checksum)
    }
}

/// `n` of `noun` (`1 script`, `12 scripts`, `12,500 faces`), or that it is
/// not read yet.
fn count_words(n: Option<usize>, noun: &str) -> String {
    match n {
        Some(1) => format!("1 {noun}"),
        Some(n) => format!("{} {noun}s", crate::ui::kit::words::thousands(n)),
        None => format!("{}s not read yet", capital(noun)),
    }
}

fn capital(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_say_one_many_or_not_read() {
        assert_eq!(count_words(Some(1), "script"), "1 script");
        assert_eq!(count_words(Some(0), "script"), "0 scripts");
        assert_eq!(count_words(Some(12_500), "face"), "12,500 faces");
        assert_eq!(count_words(None, "cinematic"), "Cinematics not read yet");
    }

    #[test]
    fn the_summary_names_bsps_and_faces_or_that_none_is_read() {
        let c = |bsps, faces| LevelCounts { bsps, faces, ..LevelCounts::default() };
        assert_eq!(c(2, 12_500).summary(), "2 BSPs \u{b7} 12,500 faces");
        assert_eq!(c(1, 1).summary(), "1 BSP \u{b7} 1 face");
        assert_eq!(c(0, 0).summary(), "No BSP read yet");
    }

    #[test]
    fn sizes_round_to_whole_units_and_say_why_they_are_missing() {
        let mut c = LevelCounts { size: Some([320.4, 210.0, 44.6]), ..LevelCounts::default() };
        assert_eq!(c.size_words(), "320 x 210 x 45");
        c.size = None;
        assert!(c.size_words().starts_with("Not read yet"));
        assert_eq!(c.scripts_words(), "Scripts not read yet");
        let facts = MapFacts {
            name: "a".into(),
            scenario_path: "s".into(),
            size: 3 * 1024 * 1024 + 104_858,
            checksum: 0xbeef,
            kind: map::CacheType::Multiplayer,
            game_types: vec!["Slayer", "Juggernaut"],
            solid: 0,
        };
        let plays: Vec<&str> = facts.plays().filter(|p| p.1).map(|p| p.0).collect();
        assert_eq!((facts.plays().count(), plays), (GAME_TYPES.len(), vec!["Slayer", "Juggernaut"]));
        assert_eq!((facts.megabytes().as_str(), facts.checksum_hex().as_str()), ("3.1", "0000BEEF"));
    }
}

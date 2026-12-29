//! What the Outliner's header says of the open level: the map's own header
//! (its scenario path, size and checksum), the card its name, description and
//! picture come from, and the game types its markers support. Every value is
//! read from the map or its package; none is made up.
use game_values::limits::{self as list, Limit, What};
use scenario_edit::geometry::Gameplay;
use scenario_edit::marker_view::{self, Placed, game_markers};
use scenario_edit::{BlockKind, Scenario, Session};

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
    /// Solid faces by scenario BSP index. Built-in instances have separate limits.
    solid: std::collections::HashMap<usize, usize>,
    /// English objective strings in mission order. None means the list could not be read.
    pub(crate) objectives: Option<Vec<String>>,
    /// They are still to be read: in the browser they are not with what was
    /// sent of the level ([`App::follow_facts`]).
    pub(crate) objectives_wait: bool,
}

/// How near the open level is to what a game holds: each count and its most.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LevelLimits {
    /// Per-structure limits are absent until that structure has been read.
    pub faces: Option<[usize; 2]>,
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

/// The level's own list, not every string with a similar name in the map.
/// scnr.txt declares the eight-byte objectives reference at 0x3b8.
fn mission_objectives<R: std::io::Read + std::io::Seek>(map: &mut map::Map<R>) -> Option<Vec<String>> {
    use tags::localization::{Language, Localization, Unic};
    const OBJECTIVES: u32 = 0x3b8;
    let location = map.scenario()?.location?;
    if location.size < OBJECTIVES + 8 {
        return None;
    }
    let bytes = map.read_file_range(location.file_offset().ok()? + u64::from(OBJECTIVES + 4), 4).ok()?;
    let id = map::TagId(u32::from_le_bytes(bytes.try_into().ok()?));
    if id == map::TagId::NULL {
        return Some(Vec::new());
    }
    let list = Unic::read(map, id).ok()?;
    let language = Language::English;
    let strings = Localization::read(map).ok()?;
    let entries = strings.entries_for(&list, language).ok()?;
    let first = list.ranges[language as usize].start;
    let mut objectives = Vec::new();
    for i in 0..entries.len() {
        let text = strings.table(language).text_at(usize::try_from(first).ok()? + i)?;
        let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if !line.is_empty() {
            objectives.push(line);
        }
    }
    Some(objectives)
}

fn supported_games(kind: map::CacheType, markers: impl FnOnce() -> std::collections::HashSet<&'static str>) -> Vec<&'static str> {
    if kind != map::CacheType::Multiplayer {
        return Vec::new();
    }
    let kinds = markers();
    GAME_TYPES.iter()
        .filter(|(_, marker, _)| kinds.contains(marker))
        .map(|(name, _, _)| *name)
        .collect()
}

impl App {
    /// The open level's card: its package's when it has one, a store
    /// level's (a converted Halo 1 or Halo 3 level, `App::store_level_card`),
    /// the source's, else the Map Pack's.
    #[cfg(feature = "native")]
    pub fn level_card(&self) -> Option<&Card> {
        let name = self.loaded_map()?;
        let store = self.store_card.as_ref().filter(|_| self.store_loaded.as_deref() == Some(name));
        self.session
            .package_dir()
            .and_then(|dir| self.pkg_cards.get(dir))
            .or(store)
            .or_else(|| self.halo2_card(name))
            .or_else(|| self.pack_card(name))
    }

    /// The header facts and game types of the open level; `None` with no
    /// map open or its file unreadable. Reads the map's header and the
    /// scenario's markers: the caller keeps the answer until the level or
    /// its edits change.
    pub fn map_facts(&self) -> Option<MapFacts> {
        let scenario = self.session.scenario()?;
        let mut map = self.session.source()?.open().ok()?;
        let kind = map.header().cache_type;
        let wanted = kind == map::CacheType::Campaign;
        let objectives = if wanted && cfg!(feature = "native") { mission_objectives(&mut map) } else { None };
        let header = map.header();
        let game_types = supported_games(kind, || {
            placed_now(&self.session, scenario).iter().map(|p| p.marker.kind.name()).collect()
        });
        let mut solid = std::collections::HashMap::<usize, usize>::new();
        for s in self.session.collision().iter().flat_map(|c| &c.surfaces) {
            *solid.entry(s.bsp).or_default() += usize::from(s.instance.is_none());
        }
        Some(MapFacts {
            name: header.name.clone(),
            scenario_path: header.scenario_path.clone(),
            size: header.file_size,
            checksum: header.checksum,
            kind: header.cache_type,
            game_types,
            solid,
            objectives,
            objectives_wait: wanted && !cfg!(feature = "native"),
        })
    }

    /// Reads what [`Self::map_facts`] left out of `facts`, once its bytes are
    /// here. Called while the facts are shown.
    #[cfg(not(feature = "native"))]
    pub(crate) fn follow_facts(&self, facts: &mut MapFacts) {
        if !facts.objectives_wait {
            return;
        }
        let got = self.disc().read(("mission objectives", self.level), || {
            let source = self.session.source().ok_or("no level is open")?;
            let mut map = source.open().map_err(|e| e.to_string())?;
            Ok(mission_objectives(&mut map))
        });
        if got.as_ref().is_err_and(|why| super::art_reads::is_reading(why)) {
            return;
        }
        facts.objectives_wait = false;
        facts.objectives = got.ok().flatten();
    }

    /// What the game's lists say of the open level.
    #[cfg(feature = "native")]
    pub(crate) fn level_says(&self) -> Option<String> {
        self.level_card().map(|c| c.description.clone()).filter(|says| !says.is_empty())
    }

    /// The picture the game lists the open level by.
    #[cfg(feature = "native")]
    pub(crate) fn picture_thumbnail(&mut self) -> Option<std::sync::Arc<super::map_pack::Picture>> {
        self.level_card()?.picture.clone()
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
    /// The numbers are the one list's (`game_values::limits`).
    pub(crate) fn level_limits(&mut self, facts: &MapFacts) -> LevelLimits {
        let of = |what: What| list::structure().into_iter().find(|l| l.what == what).map_or(0, |l| l.here as usize);
        let structure = self.inspected_structure();
        let rooms = structure.and_then(|(_, tag)| self.bsp_groups().iter().find(|g| g.tag == tag).map(|g| [g.clusters.len(), of(What::Rooms)]));
        let items = self.session.scenario().map_or(0, |s| s.block(BlockKind::NetgameEquipment).len());
        let back = list::come_back();
        LevelLimits {
            faces: structure.and_then(|(index, _)| facts.solid_faces(index)).map(|n| [n, of(What::Faces)]),
            rooms,
            items: [items, back.here as usize, back.xbox as usize],
        }
    }
}

/// The limit on the placements of `kind`, of the one list.
pub fn limit_of(kind: BlockKind) -> Option<Limit> {
    if kind == BlockKind::NetgameEquipment {
        return Some(list::come_back());
    }
    list::placed(usize::try_from(scenario_edit::layout::block(kind).object_type?).ok()?)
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
    /// Width, depth and height of the reported geometry, in world units.
    pub size: Option<[f32; 3]>,
    pub scripts: Option<usize>,
    pub cinematics: Option<usize>,
}

impl App {
    /// With several structures, never report the first one's numbers while
    /// the editor is still finding the current one. Groups are keyed by tag.
    pub(crate) fn inspected_structure(&mut self) -> Option<(u16, map::TagId)> {
        let bsps = self.scenario_bsps();
        let bsp = match bsps.as_slice() {
            [only] => only,
            many => {
                let current = self.bsp_now()?;
                many.iter().find(|b| b.index == current)?
            }
        };
        Some((bsp.index, bsp.tag))
    }

    /// The BSP and face counts alone: cheap enough for the card's summary.
    pub fn level_outline(&mut self) -> LevelCounts {
        let groups = self.bsp_groups();
        LevelCounts { bsps: groups.len(), faces: groups.iter().map(|g| g.faces()).sum(), ..LevelCounts::default() }
    }

    /// Every count of the level card's details. Reads every cluster's
    /// triangles, the scripts and the cutscenes, so it is for the open
    /// details, not every frame of the card.
    pub fn level_counts(&mut self) -> LevelCounts {
        #[cfg(feature = "native")]
        self.sync_cinematics();
        #[cfg(not(feature = "native"))]
        if self.has_executable() {
            self.sync_cinematics();
        }
        let tag = self.inspected_structure().map(|(_, tag)| tag);
        let groups = self.bsp_groups();
        let group = groups.iter().find(|g| Some(g.tag) == tag);
        let mut counts = LevelCounts { bsps: usize::from(group.is_some()), faces: group.map_or(0, |g| g.faces()), ..LevelCounts::default() };
        let mut bounds = scenario_edit::geometry::Bounds::EMPTY;
        for geom in self.areas.geoms(&self.session).iter().filter(|g| !g.is_empty() && Some(g.target.tag) == tag) {
            bounds.add(geom.min);
            bounds.add(geom.max);
        }
        counts.size = (!bounds.is_empty()).then(|| std::array::from_fn(|i| bounds.max[i] - bounds.min[i]));
        counts.scripts = self.scripts_counted();
        counts.cinematics = self.cinematics_counted();
        counts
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
    fn solid_faces(&self, index: u16) -> Option<usize> {
        self.solid.get(&usize::from(index)).copied()
    }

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
    fn campaign_starts_are_not_multiplayer_support() {
        let starts = || std::collections::HashSet::from(["spawn"]);
        assert!(supported_games(map::CacheType::Campaign, starts).is_empty());
        assert_eq!(supported_games(map::CacheType::Multiplayer, starts), ["Slayer", "Juggernaut"]);
    }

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
    fn only_the_chosen_structure_contributes_solid_faces() {
        let facts = MapFacts {
            name: String::new(),
            scenario_path: String::new(),
            size: 0,
            checksum: 0,
            kind: map::CacheType::Campaign,
            game_types: Vec::new(),
            solid: [(0, 174), (1, 21)].into(),
            objectives: None,
            objectives_wait: false,
        };
        assert_eq!(facts.solid_faces(0), Some(174));
        assert_eq!(facts.solid_faces(1), Some(21));
        assert_eq!(facts.solid_faces(2), None);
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
            solid: Default::default(),
            objectives: None,
            objectives_wait: false,
        };
        let plays: Vec<&str> = facts.plays().filter(|p| p.1).map(|p| p.0).collect();
        assert_eq!((facts.plays().count(), plays), (GAME_TYPES.len(), vec!["Slayer", "Juggernaut"]));
        assert_eq!((facts.megabytes().as_str(), facts.checksum_hex().as_str()), ("3.1", "0000BEEF"));
    }
}

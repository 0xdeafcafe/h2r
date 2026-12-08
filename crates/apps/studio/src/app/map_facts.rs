//! What the Outliner's header says of the open level: the map's own header
//! (its scenario path, size and checksum), the card its name, description and
//! picture come from, and the game types its markers support. Every value is
//! read from the map or its package; none is made up.
use super::App;
use super::map_cards::Card;

/// The game types a level's markers make playable, in the order a
/// multiplayer menu lists them, each with the marker kind that gives it.
const GAME_TYPES: [(&str, &str); 6] = [
    ("Slayer", "spawn"),
    ("Capture the Flag", "flag_stand"),
    ("Assault", "bomb_spawn"),
    ("Oddball", "ball_spawn"),
    ("King of the Hill", "hill"),
    ("Territories", "territory"),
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
    pub game_types: Vec<&'static str>,
}

impl App {
    /// The open level's card: its package's when it has one, else the
    /// source's.
    pub fn level_card(&self) -> Option<&Card> {
        let name = self.loaded_map()?;
        self.session
            .package_dir()
            .and_then(|dir| self.pkg_cards.get(dir))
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
            crate::api::markers::placed_now(self, scenario).iter().map(|p| p.marker.kind.name()).collect();
        let game_types = GAME_TYPES
            .iter()
            .filter(|(_, kind)| kinds.contains(kind))
            .map(|(name, _)| *name)
            .collect();
        Some(MapFacts {
            name: header.name.clone(),
            scenario_path: header.scenario_path.clone(),
            size: header.file_size,
            checksum: header.checksum,
            game_types,
        })
    }
}

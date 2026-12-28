//! The `sandbox` builder and the sandbox table
//! (docs/games/h1/asset-store.md, "The sandbox table").
//!
//! A sandbox is one YAML file per game (`<id>.sandbox.yaml`). It is data:
//! its rows name full tag paths of the store, so no Rust names an item.
//! A `sandbox` item adds no tag and changes no map; the build of a level
//! reads the set's sandboxes ([`resolve`]) and swaps placed objects and
//! characters by role ([`Resolved::object`], [`Resolved::character`]).
//!
//! | Part | What it holds |
//! |---|---|
//! | `roles` | role name to the one tag that fills it (`group`, `path`; optionally `precision`, `hud_role`, `no_zoom_hud`, `hud_icon`, `variant`, `also`), or `none` |
//! | `characters` | role name to a biped and optional matching `char`, `keep` for the mission’s cast, or `none` |
//! | `aliases` | a role this game has no row for, sent to one of its own |
//! | `weapon_ports` | prefer a generated weapon or another sandbox's installed role over a local alias |
//! | `weapon_list` | player alternatives for AI roles in multiplayer starts and ported weapon panels |
//! | `player`, `starting`, `keep`, `health`, `hud`, `movement` | the globals' player units and (optionally) their first-person arms, the multiplayer Elite and its arms (its HUD is the role ladder's, [`crate::facets`]), and HUD alarms, the multiplayer item list, what the swap leaves alone, and the health model, HUD and (optionally, Halo 2's when absent) movement model of a build for this sandbox |
//! | `globals` | (optionally) the globals sheet whose sounds, grenades and falling damage a build copies over the level's globals ([`crate::sandbox_globals`]) |
//! | `scoreboard` | (optionally) the scoreboard HUD (`nhdt`) a build names in the multiplayer globals ([`crate::sandbox_source`]) |
//! | `materials` | (optionally) the global materials sheet (`matg`) whose elements a build appends to its globals' materials, ported ([`crate::sandbox_globals::append_materials`]) |
//! | `damage` | (optionally) the globals sheet (`matg`) whose damage table a build merges into its globals' damage table ([`crate::sandbox_globals::merge_damage_table`]) |
//! | `player_globals` | (optionally) the globals sheet (`matg`) whose engine extension a build copies into its globals and marks as that game's ([`crate::sandbox_globals::copy_extension`]); the sandbox is not offered while the store lacks it |
//! | `homes` | (optionally) per facet of the catalogue, the models this sandbox's objects carry that facet for, when more than the sandbox's own ([`crate::facets`]) |
//! | `zoom_donors` | (optionally) weapon roles, most preferred first, whose HUD gives the zoom pieces a zooming weapon of another game lacks, among those that fit its zoom equally ([`crate::sandbox_zoom_hud`]); a role's row may say `no_zoom_hud: true` |
//! | `weapon_icon` | (optionally) `widgets`: the text in the names of the HUD's bitmap widgets that draw the weapon's picture; a weapon of another game gets a picture drawn from its model in their bitmaps ([`crate::sandbox_weapon_icon`]); a row may say `hud_icon: donor` |
//! | `zoom_labels` | (optionally) per weapon HUD tag path, the magnifications its baked zoom label widgets (`2x`, `5x`, `10x`) show, in zoom order; a foreign weapon whose own magnifications differ gets a copy of the HUD whose labels are a text widget drawing the held weapon's magnification ([`crate::sandbox_zoom_hud`]) |
//! | `donors` | (optionally) per kind (`unit`, `weapon`), the role whose object fills a facet the ladder finds no role or alias for ([`crate::facets`], rung 4); per vehicle type (`vehicle.type1`, wheeled), the role whose drive a vehicle of that type with no role or alias takes (`vehicle.drive`, `sandbox_source::vehicle_drive`), or `none`: the sandbox has no vehicle to tune that type from, and such a vehicle is left with that named gap |
//!
//! [`Resolved::compose`] builds a sandbox from the parts of several by axis
//! (docs/games/h1/asset-store.md, "Mixed sandboxes").
//!
//! Rows are in file order. When two rows of one table name one tag, the
//! first is that tag's role.
use std::collections::{BTreeMap, BTreeSet};

use indexmap::IndexMap;
use map::FourCC;
use vfs::level_map::Mix;
use serde::Deserialize;
use tags::repo::TagKey;

use crate::build::{Cx, Failure};
use crate::builders::Job;

/// The suffix of a sandbox file's name.
pub const SUFFIX: &str = ".sandbox.yaml";

/// What a `keep` entry may be: placement kinds the swap leaves alone.
pub const KEEP: &[&str] = &["scripted"];

/// A `donors.vehicle.type<N>` row's word for a type the sandbox has no
/// vehicle to tune from: a vehicle of that type is left with that named
/// gap rather than failing the build.
pub const NO_DONOR: &str = "none";

/// A registered game a sandbox file names by its key (`halo1`,
/// `game_registry::Game::key`), for the health model, the HUD, the movement
/// and a facet's homes of a build. What the word means is the registered
/// game's: no code here names one. A word no registered game holds does
/// not parse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Game(&'static str);

impl Game {
    /// The registered game whose key is `word`.
    pub fn named(word: &str) -> Option<Game> {
        // This crate's tests register the games as the composition roots do.
        #[cfg(test)]
        crate::register_games();
        game_registry::find(word.trim()).map(|g| Game(g.key()))
    }

    /// The host (`game_registry::host`): the movement of a sandbox that
    /// names none.
    pub fn host() -> Option<Game> {
        #[cfg(test)]
        crate::register_games();
        game_registry::host().map(|g| Game(g.key()))
    }

    /// The model word a sandbox file writes for it.
    pub fn word(self) -> &'static str {
        self.0
    }

    /// The registered game. A `Game` is only made from a registered key,
    /// and the registry never forgets one.
    pub fn registered(self) -> &'static dyn game_registry::Game {
        game_registry::find(self.0).expect("a sandbox Game is a registered key")
    }

    /// Whether it is the host: its HUD and its rules are the engine's own.
    pub fn is_host(self) -> bool {
        self.registered().hosts()
    }

    /// Whether a build under this health model fits a health meter to the
    /// player's HUD: its body does not heal (`game_registry::Health`,
    /// `hud.health`). A game with no health model of its own runs the
    /// host's, which needs none.
    pub fn needs_health_meter(self) -> bool {
        self.registered().health().is_some_and(|h| !h.body_heals)
    }
}

impl<'de> Deserialize<'de> for Game {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let word = String::deserialize(d)?;
        Game::named(&word).ok_or_else(|| {
            let known: Vec<&str> = game_registry::games().iter().map(|g| g.key()).collect();
            serde::de::Error::custom(format!(
                "{word:?} names no registered game (registered: {}; the composition root registers them, boot::register_level_build)",
                if known.is_empty() { "none".to_owned() } else { known.join(", ") }
            ))
        })
    }
}

/// A refusal, naming the file and the row.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("{file}: {why}")]
    Parse { file: String, why: String },
    #[error("{file}: {row}: {why}")]
    Row {
        file: String,
        row: String,
        why: String,
    },
    /// A row's tag is not in the store.
    #[error("{file}: {row}: {key} is not in the store")]
    Missing {
        file: String,
        row: String,
        key: TagKey,
    },
    /// A role of another sandbox has no row, alias or `none` here.
    #[error("role {role}: {file} has no row, alias or none for it")]
    NoRow { role: String, file: String },
    /// A part of a mixed sandbox names a sandbox the set does not offer.
    #[error("mixed sandbox: axis {axis} names {id:?}, which is not offered (offered: {offered})")]
    Axis {
        axis: &'static str,
        id: String,
        offered: String,
    },
    #[error("sandbox {id:?} is in both {a} and {b}")]
    Duplicate { id: String, a: String, b: String },
}

// ---- the file ----

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Doc {
    sandbox: String,
    name: String,
    prefix: String,
    health: Game,
    hud: Game,
    /// Which game's movement the match runs; Halo 2's when absent.
    #[serde(default)]
    movement: Option<Game>,
    player: PlayerDoc,
    #[serde(default)]
    globals: Option<PickDoc>,
    #[serde(default)]
    scoreboard: Option<PickDoc>,
    #[serde(default)]
    materials: Option<PickDoc>,
    #[serde(default)]
    damage: Option<PickDoc>,
    #[serde(default)]
    player_globals: Option<PickDoc>,
    #[serde(default)]
    homes: BTreeMap<String, Vec<Game>>,
    #[serde(default)]
    donors: BTreeMap<String, String>,
    #[serde(default)]
    zoom_donors: Vec<String>,
    #[serde(default)]
    weapon_icon: Option<WeaponIconDoc>,
    #[serde(default)]
    zoom_labels: BTreeMap<String, Vec<u32>>,
    #[serde(default)]
    roles: IndexMap<String, RowDoc>,
    #[serde(default)]
    weapon_ports: BTreeMap<String, WeaponPort>,
    #[serde(default)]
    characters: IndexMap<String, CharDoc>,
    #[serde(default)]
    character_units: BTreeMap<String, String>,
    #[serde(default)]
    aliases: BTreeMap<String, String>,
    #[serde(default)]
    weapon_list: BTreeMap<String, String>,
    #[serde(default)]
    starting: Vec<String>,
    #[serde(default)]
    keep: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlayerDoc {
    multiplayer: PickDoc,
    campaign: PickDoc,
    #[serde(default)]
    campaign_seats: BTreeMap<String, String>,
    #[serde(default)]
    arms: Option<PickDoc>,
    #[serde(default)]
    campaign_arms: Option<PickDoc>,
    #[serde(default)]
    elite: Option<EliteDoc>,
    #[serde(default)]
    alarms: Option<AlarmsDoc>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EliteDoc {
    camera: Option<CameraHeights>,
    vitality: Option<Vitality>,
    /// `donor`: the unit has no HUD of its own and takes the kind donor's
    /// (`donors.unit`) instead of being its own.
    #[serde(default)]
    hud: Option<EliteHudDoc>,
    unit: PickDoc,
    arms: PickDoc,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum EliteHudDoc {
    Own,
    Donor,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WeaponIconDoc {
    widgets: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AlarmsDoc {
    multiplayer: PickDoc,
    campaign: PickDoc,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PickDoc {
    group: String,
    path: String,
    #[serde(default)]
    precision: Option<String>,
    #[serde(default)]
    hud_role: Option<String>,
    /// A zooming weapon that opts out of the zoom HUD it would otherwise
    /// be given ([`Pick::no_zoom_hud`]).
    #[serde(default)]
    no_zoom_hud: bool,
    /// `donor`: the weapon draws the HUD donor's own weapon picture, not
    /// one drawn from its model ([`Pick::donor_icon`]).
    #[serde(default)]
    hud_icon: Option<String>,
    #[serde(default)]
    variant: Option<String>,
    #[serde(default)]
    also: Vec<String>,
}

/// A preference over a local weapon alias. A port names either an
/// installed sandbox's native role or a generated weapon in this package.
#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum WeaponPort {
    Source { from: String },
    Local { path: String },
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RowDoc {
    Word(String),
    Pick(PickDoc),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum CharDoc {
    Word(String),
    Pair(PairDoc),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PairDoc {
    biped: String,
    #[serde(default)]
    char: Option<String>,
    #[serde(default)]
    keep_if_missing: bool,
}

// ---- the parsed sandbox ----

/// The tag that fills a role.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pick {
    pub key: TagKey,
    /// The tag a precision variant uses instead (same group).
    pub precision: Option<TagKey>,
    /// A more specific alias for this tag's panel if the HUD has a direct row.
    pub hud_role: Option<String>,
    /// The weapon zooms and its sandbox accepts a HUD with no zoom pieces:
    /// the build does not fail for it ([`crate::sandbox_zoom_hud`]).
    pub no_zoom_hud: bool,
    /// The weapon keeps the HUD donor's own weapon picture (`hud_icon:
    /// donor`) instead of one drawn from its model
    /// ([`crate::sandbox_weapon_icon`]). For a weapon of the same kind as
    /// the donor's (a Halo 1 pistol under the magnum's panel).
    pub donor_icon: bool,
    /// The variant name the placed object takes.
    pub variant: Option<String>,
    /// Other tags of this game that are this role when met as a source.
    pub also: Vec<TagKey>,
}

/// A role's row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    Tag(Pick),
    /// This game has no such item; its spawns are dropped.
    None,
}

/// A character role's row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CharRow {
    Pair {
        biped: TagKey,
        /// The matching `char`, where the game has one.
        char: Option<TagKey>,
        /// Prefer the mission's own pair if this optional body is unavailable.
        keep_if_missing: bool,
    },
    /// Preserve the mission’s unit, rank variants and behaviour.
    Keep,
    None,
}

pub use h1_convert::camera::CameraHeights;
pub use h1_convert::vitality::Vitality;

/// The globals sheet each part of the globals is copied from. A sandbox file
/// names one sheet for all four parts; a mixed sandbox takes each part from
/// its axis's sandbox.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GlobalSheets {
    /// The global sounds for entering and leaving water.
    pub water: Option<TagKey>,
    /// The grenade rows.
    pub grenades: Option<TagKey>,
    /// The falling damage.
    pub falling: Option<TagKey>,
    /// The multiplayer announcer's lines.
    pub announcer: Option<TagKey>,
}

impl GlobalSheets {
    /// Every part from `sheet`.
    pub fn all(sheet: TagKey) -> Self {
        Self {
            water: Some(sheet.clone()),
            grenades: Some(sheet.clone()),
            falling: Some(sheet.clone()),
            announcer: Some(sheet),
        }
    }

    /// The distinct sheets named, in part order.
    pub fn distinct(&self) -> Vec<&TagKey> {
        let mut out: Vec<&TagKey> = Vec::new();
        for k in [&self.water, &self.grenades, &self.falling, &self.announcer]
            .into_iter()
            .flatten()
        {
            if !out.contains(&k) {
                out.push(k);
            }
        }
        out
    }
}

/// The multiplayer Elite's unit (`bipd`) and first-person arms (`mode`).
/// A game with no Elite player of its own (Halo 1) names its campaign
/// Elite biped, a body made for AI: its HUD is the kind donor's
/// ([`Elite::hud_donor`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Elite {
    pub camera: Option<CameraHeights>,
    pub vitality: Option<Vitality>,
    /// Whether the unit's HUD is the kind donor's (`donors.unit`), not its
    /// own: a body made for AI (Halo 1's campaign Elite) carries no HUD,
    /// though its sandbox is at home on the HUD axis.
    pub hud_donor: bool,
    pub unit: TagKey,
    pub arms: TagKey,
}

/// One sandbox file, parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sandbox {
    /// The file it came from, for messages.
    pub file: String,
    pub id: String,
    pub name: String,
    /// Where this sandbox's tags are in the store; empty for Halo 2.
    pub prefix: String,
    pub health: Game,
    pub hud: Game,
    /// The game whose physics moves everything in a match of this sandbox:
    /// players, AI, vehicles, grenades and loose objects alike
    /// (`sim_objects::movement::physics`). Halo 2's when the file names
    /// none.
    pub movement: Game,
    /// The game whose rules the match runs (`sim_objects::movement::model`):
    /// shields, damage, melee and weapons. The file's `movement` word in a
    /// plain sandbox; the gameplay axis's in a mix.
    pub rules: Game,
    pub player_multiplayer: TagKey,
    pub player_campaign: TagKey,
    /// Missing mission seat mode to an existing mode on this player's graph.
    pub campaign_seats: BTreeMap<String, String>,
    /// The first-person arms (`mode`) the player units are drawn with: the
    /// globals' `first_person_hands` of the mode's player representations.
    /// `None` leaves the level's globals' own (Halo 2's arms, whose nodes
    /// Halo 2's first-person graphs bind by name).
    pub player_arms: Option<TagKey>,
    /// When present, the campaign uses its own hands instead of the
    /// shared first-person model.
    pub player_campaign_arms: Option<TagKey>,
    /// The multiplayer player whose profile picks the Elite: the unit and
    /// first-person arms of representation element 3 (the profile's
    /// species byte 1). `None` gives element 3 the multiplayer unit and
    /// arms, as element 2.
    pub player_elite: Option<Elite>,
    /// The HUD alarms of the player units (shield and health warning
    /// sounds), multiplayer then campaign: unit HUD sheets (`hudg`,
    /// `h1_objects::globals_sheet`) whose sound cues a build of that mode
    /// puts in the level's HUD globals. `None` leaves the level's own.
    pub player_alarms: [Option<TagKey>; 2],
    /// The globals sheets (`matg`, `h1_objects::globals_sheet`) whose global
    /// sounds, grenades, multiplayer announcer and falling damage a build
    /// copies over the level's globals, one per part. A part with `None`
    /// leaves the level's own.
    pub globals: GlobalSheets,
    /// The scoreboard (`nhdt`) a build names in the multiplayer globals
    /// (universal `+0x540`): the HUD Halo 2 draws each multiplayer game's
    /// score rows, variant name and time left with. `None` leaves the
    /// level's own.
    pub scoreboard: Option<TagKey>,
    /// The global materials sheet (`matg`, `h1_convert::materials::sheet`)
    /// whose elements a build appends to its globals' materials with their
    /// own values (Halo 3's, ported). `None`: a build of a level whose tags
    /// index past Halo 2's materials appends each element's Halo 2 alias.
    pub materials: Option<TagKey>,
    /// The globals sheet (`matg`, `h3_convert::player_globals`) whose
    /// damage table a build merges into its globals' damage table, so
    /// Halo 2's own damage reads this game's armour modifiers. `None`
    /// leaves the level's own table.
    pub damage: Option<TagKey>,
    /// The globals sheet (`matg`, `h3_convert::player_globals`) whose engine
    /// extension (the player information, the falling damage effects, the
    /// grenade slots past Halo 2's and the biped movement table) a build
    /// copies into its globals, which then carry that game's format: the
    /// numbers a registered movement step reads from the match's globals
    /// (docs/games/h3/bipeds.md, "The engine host"). A sandbox that names
    /// it is not offered while the store lacks the sheet.
    pub player_globals: Option<TagKey>,
    pub roles: IndexMap<String, Row>,
    pub characters: IndexMap<String, CharRow>,
    /// Additional unit keys used to recognise variants in the source game.
    pub character_units: BTreeMap<TagKey, String>,
    pub aliases: BTreeMap<String, String>,
    /// Native weapon rows to borrow, by role and source sandbox.
    pub weapon_sources: BTreeMap<String, String>,
    /// Role substitutions for variant starts and HUDs of ports with AI-only
    /// aliases. Scenarios and collections keep the original role mappings.
    pub weapon_list: BTreeMap<String, String>,
    pub starting: Vec<String>,
    pub keep: Vec<String>,
    /// Per facet of the catalogue (`unit.hud`), the models (`hud` words)
    /// this sandbox's objects carry it for. A facet not here is carried for
    /// the sandbox's own model only. Halo 1's units carry Halo 1's and
    /// Halo 2's HUD (the pair `game_core::hud_swap` picks from at game
    /// start), so they keep their own under either.
    pub homes: BTreeMap<String, Vec<Game>>,
    /// Per kind (`unit`, `weapon`), the role whose object fills a portable
    /// facet the ladder finds no row or alias for (rung 4,
    /// [`crate::facets`]): `player.multiplayer` gives a borrowed Elite this
    /// sandbox's player's HUD.
    pub donors: BTreeMap<String, String>,
    /// Weapon roles, most preferred first, whose HUD gives zoom pieces to a
    /// zooming weapon whose own HUD has none, when several fit its zoom
    /// equally ([`crate::sandbox_zoom_hud`]).
    pub zoom_donors: Vec<String>,
    /// How this HUD draws a weapon's picture: the text in the names of the
    /// bitmap widgets whose bitmap carries it ([`crate::sandbox_weapon_icon`]).
    /// A weapon of another game under this HUD gets a picture drawn from its
    /// model in those bitmaps; a HUD with none leaves the donor's.
    pub weapon_icon: Option<String>,
    /// Per weapon HUD tag path (`ui\hud\sniper_rifle`), the magnifications
    /// its baked zoom label widgets show, in zoom order
    /// ([`crate::sandbox_zoom_hud::labels`]).
    pub zoom_labels: BTreeMap<String, Vec<u32>>,
    /// A mixed sandbox's axes, each the id of a sandbox of the set
    /// ([`Resolved::compose`]); `None` for a sandbox file.
    pub axes: Option<Mix>,
}

/// `weap +0x2b0`: the weapon's HUD reference (`tag-defs-data/defs/item.txt`,
/// `hud`).
pub const WEAPON_HUD: usize = 0x2b0;

fn path_of(raw: &str) -> String {
    raw.to_ascii_lowercase()
}

fn key(file: &str, row: &str, group: &str, path: &str) -> Result<TagKey, Error> {
    let bad = |why: String| Error::Row {
        file: file.into(),
        row: row.into(),
        why,
    };
    let group: FourCC = group
        .parse()
        .map_err(|_| bad(format!("group {group:?} is not four characters")))?;
    if path.is_empty() || path.contains('/') || path.ends_with(&format!(".{group}")) {
        return Err(bad(format!(
            "path {path:?}: a full tag path with backslashes and no extension"
        )));
    }
    Ok(TagKey::new(group, path_of(path)))
}

impl Sandbox {
    /// Reads one file's text. Every field is known by name, every row names
    /// a full path under `prefix`, an alias goes to a row, and `starting`
    /// and `keep` name what exists.
    pub fn parse(file: &str, text: &str) -> Result<Self, Error> {
        let parse = |why: String| Error::Parse {
            file: file.into(),
            why,
        };
        let doc: Doc = serde_yaml_ng::from_str(text).map_err(|e| parse(e.to_string()))?;
        let movement = match doc.movement {
            Some(m) => m,
            None => Game::host()
                .ok_or_else(|| parse("no movement, and no host game is registered to take it from (game_registry)".into()))?,
        };
        let prefix = path_of(&doc.prefix);
        let row_err = |row: &str, why: String| Error::Row {
            file: file.into(),
            row: row.into(),
            why,
        };
        let under = |row: &str, k: &TagKey| -> Result<(), Error> {
            if k.path.starts_with(&prefix) {
                Ok(())
            } else {
                Err(row_err(row, format!("path {:?} is not under prefix {:?}", k.path, doc.prefix)))
            }
        };
        let plain = |row: &str, p: &PickDoc| -> Result<Pick, Error> {
            let k = key(file, row, &p.group, &p.path)?;
            under(row, &k)?;
            let precision = match &p.precision {
                Some(path) => {
                    let pk = key(file, &format!("{row}.precision"), &p.group, path)?;
                    under(&format!("{row}.precision"), &pk)?;
                    Some(pk)
                }
                None => None,
            };
            let mut also = Vec::new();
            for path in &p.also {
                let ak = key(file, &format!("{row}.also"), &p.group, path)?;
                under(&format!("{row}.also"), &ak)?;
                also.push(ak);
            }
            if let Some(alias) = &p.hud_role
                && (p.group != "weap"
                    || !alias.starts_with("weapon.")
                    || !row.starts_with("roles.weapon.")
                    || doc.aliases.get(alias).map(String::as_str) != row.strip_prefix("roles."))
            {
                return Err(row_err(row, format!("hud_role {alias:?} must alias this weapon role")));
            }
            Ok(Pick {
                key: k,
                precision,
                hud_role: p.hud_role.clone(),
                no_zoom_hud: p.no_zoom_hud,
                donor_icon: match p.hud_icon.as_deref() {
                    None => false,
                    Some("donor") => true,
                    Some(other) => return Err(row_err(row, format!("hud_icon {other:?}: expected `donor`"))),
                },
                variant: p.variant.clone(),
                also,
            })
        };
        let player_mp = plain("player.multiplayer", &doc.player.multiplayer)?;
        let player_camp = plain("player.campaign", &doc.player.campaign)?;
        for (seat, mode) in &doc.player.campaign_seats {
            if seat.trim().is_empty() || mode.trim().is_empty() || seat == mode {
                return Err(row_err("player.campaign_seats", format!("expected distinct seat and mode names, got {seat:?} and {mode:?}")));
            }
        }
        let hands = |row: &str, pick: &Option<PickDoc>| match pick {
            Some(p) if p.group != "mode" => Err(row_err(row, format!("group {:?}: the arms are a render model, `mode`", p.group))),
            Some(p) => Ok(Some(plain(row, p)?.key)),
            None => Ok(None),
        };
        let player_arms = hands("player.arms", &doc.player.arms)?;
        let player_campaign_arms = hands("player.campaign_arms", &doc.player.campaign_arms)?;
        let player_elite = match &doc.player.elite {
            Some(e) => {
                if e.unit.group != "bipd" {
                    return Err(row_err("player.elite.unit", format!("group {:?}: the unit is a biped, `bipd`", e.unit.group)));
                }
                if e.arms.group != "mode" {
                    return Err(row_err("player.elite.arms", format!("group {:?}: the arms are a render model, `mode`", e.arms.group)));
                }
                if e.vitality.is_some_and(|v| v.body == 0) {
                    return Err(row_err("player.elite.vitality", "body must be positive".into()));
                }
                Some(Elite {
                    camera: e.camera,
                    vitality: e.vitality,
                    hud_donor: e.hud == Some(EliteHudDoc::Donor),
                    unit: key(file, "player.elite.unit", &e.unit.group, &e.unit.path)?,
                    arms: plain("player.elite.arms", &e.arms)?.key,
                })
            }
            None => None,
        };
        let sheet = |row: &str, p: &PickDoc, group: &str, what: &str| -> Result<TagKey, Error> {
            if p.group != group {
                return Err(row_err(row, format!("group {:?}: {what}, `{group}`", p.group)));
            }
            Ok(plain(row, p)?.key)
        };
        let player_alarms = match &doc.player.alarms {
            Some(a) => [
                Some(sheet("player.alarms.multiplayer", &a.multiplayer, "hudg", "the alarms are a unit HUD sheet")?),
                Some(sheet("player.alarms.campaign", &a.campaign, "hudg", "the alarms are a unit HUD sheet")?),
            ],
            None => [None, None],
        };
        let globals = match &doc.globals {
            Some(p) => GlobalSheets::all(sheet("globals", p, "matg", "the globals sheet is a globals tag")?),
            None => GlobalSheets::default(),
        };
        let scoreboard = match &doc.scoreboard {
            Some(p) => Some(sheet("scoreboard", p, "nhdt", "the scoreboard is a HUD")?),
            None => None,
        };
        let materials = match &doc.materials {
            Some(p) => Some(sheet("materials", p, "matg", "the materials sheet is a globals tag")?),
            None => None,
        };
        let damage = match &doc.damage {
            Some(p) => Some(sheet("damage", p, "matg", "the damage table sheet is a globals tag")?),
            None => None,
        };
        let player_globals = match &doc.player_globals {
            Some(p) => Some(sheet("player_globals", p, "matg", "the player globals sheet is a globals tag")?),
            None => None,
        };
        let mut roles = IndexMap::new();
        for (name, r) in &doc.roles {
            let row = format!("roles.{name}");
            let value = match r {
                RowDoc::Word(w) if w == "none" => Row::None,
                RowDoc::Word(w) => {
                    return Err(row_err(&row, format!("{w:?}: a row is a tag or `none`")));
                }
                RowDoc::Pick(p) => Row::Tag(plain(&row, p)?),
            };
            roles.insert(name.clone(), value);
        }
        let mut characters = IndexMap::new();
        for (name, c) in &doc.characters {
            let row = format!("characters.{name}");
            let value = match c {
                CharDoc::Word(w) if w == "keep" => CharRow::Keep,
                CharDoc::Word(w) if w == "none" => CharRow::None,
                CharDoc::Word(w) => {
                    return Err(row_err(&row, format!("{w:?}: expected a biped with optional char, `keep` or `none`")));
                }
                CharDoc::Pair(p) => {
                    let biped = key(file, &format!("{row}.biped"), "bipd", &p.biped)?;
                    under(&format!("{row}.biped"), &biped)?;
                    let char = match &p.char {
                        Some(path) => {
                            let k = key(file, &format!("{row}.char"), "char", path)?;
                            under(&format!("{row}.char"), &k)?;
                            Some(k)
                        }
                        None => None,
                    };
                    CharRow::Pair { biped, char, keep_if_missing: p.keep_if_missing }
                }
            };
            characters.insert(name.clone(), value);
        }
        let mut character_units = BTreeMap::new();
        for (path, role) in &doc.character_units {
            let row = format!("character_units.{path}");
            let unit = key(file, &row, "bipd", path)?;
            under(&row, &unit)?;
            if !characters.contains_key(role) {
                return Err(row_err(&row, format!("unknown character role {role:?}")));
            }
            if character_units.insert(unit, role.clone()).is_some() {
                return Err(row_err(&row, "duplicate unit".into()));
            }
        }
        for (from, to) in &doc.aliases {
            let row = format!("aliases.{from}");
            if roles.contains_key(from) || characters.contains_key(from) {
                return Err(row_err(&row, "this game has a row for it: drop the alias".into()));
            }
            if !roles.contains_key(to) && !characters.contains_key(to) {
                return Err(row_err(&row, format!("{to:?} is not a role of this file")));
            }
        }
        let mut weapon_sources = BTreeMap::new();
        for (role, port) in &doc.weapon_ports {
            let row = format!("weapon_ports.{role}");
            let local = doc.aliases.get(role).and_then(|a| roles.get(a));
            if !role.starts_with("weapon.")
                || !matches!(local, Some(Row::Tag(p)) if p.key.group == FourCC(*b"weap"))
            {
                return Err(row_err(&row, "a port requires a local weapon alias".into()));
            }
            match port {
                WeaponPort::Source { from } => {
                    if from.trim().is_empty() || from == &doc.sandbox {
                        return Err(row_err(&row, "expected another sandbox".into()));
                    }
                    weapon_sources.insert(role.clone(), from.clone());
                }
                WeaponPort::Local { path } => {
                    let key = key(file, &row, "weap", path)?;
                    under(&row, &key)?;
                    roles.insert(role.clone(), Row::Tag(Pick {
                        key, precision: None,
                        // A local port keeps the alias as its HUD role, so the HUD
                        // looks up the source item's panel, e.g. a plasma pistol
                        // panel even under a Halo 2 HUD.
                        hud_role: doc.aliases.get(role).cloned(),
                        no_zoom_hud: false, donor_icon: false, variant: None, also: Vec::new(),
                    }));
                }
            }
        }
        for (from, to) in &doc.weapon_list {
            let row = format!("weapon_list.{from}");
            for role in [from, to] {
                if !matches!(roles.get(role), Some(Row::Tag(p)) if p.key.group == FourCC(*b"weap")) {
                    return Err(row_err(&row, format!("{role:?} is not a weapon role with a tag")));
                }
            }
            if doc.weapon_list.contains_key(to) {
                return Err(row_err(&row, format!("{to:?} must point directly to a player weapon")));
            }
        }
        for s in &doc.starting {
            if !matches!(roles.get(s), Some(Row::Tag(_))) {
                return Err(row_err("starting", format!("{s:?} is not a role with a tag")));
            }
        }
        for k in &doc.keep {
            if !KEEP.contains(&k.as_str()) {
                return Err(row_err("keep", format!("{k:?} is not one of {}", KEEP.join(", "))));
            }
        }
        for facet in doc.homes.keys() {
            if crate::facets::facet(facet).is_none() {
                return Err(row_err(&format!("homes.{facet}"), "not a facet of the catalogue".into()));
            }
        }
        for (kind, role) in &doc.donors {
            let row = format!("donors.{kind}");
            // A kind (`unit`), or a kind and a type of it (`vehicle.type1`:
            // the donor of a wheeled vehicle's drive, `vehicle_drive`).
            let base = kind.split_once('.').map_or(kind.as_str(), |(k, _)| k);
            if !crate::facets::catalogue().kinds.iter().any(|k| k == base) {
                return Err(row_err(&row, "not a kind of the catalogue".into()));
            }
            let named = match role.as_str() {
                "player.multiplayer" | "player.campaign" => true,
                // A vehicle type the sandbox has no donor for, said so
                // (`vehicle_drive::NO_TYPE_DONOR`).
                NO_DONOR => kind.starts_with("vehicle.type"),
                "player.elite" => doc.player.elite.is_some(),
                r => matches!(roles.get(r), Some(Row::Tag(_))),
            };
            if !named {
                return Err(row_err(&row, format!("{role:?} is not a role with a tag in this file")));
            }
        }
        for role in &doc.zoom_donors {
            let row = "zoom_donors".to_string();
            if !role.starts_with("weapon.")
                || !matches!(roles.get(role), Some(Row::Tag(p)) if p.key.group == FourCC(*b"weap"))
            {
                return Err(row_err(&row, format!("{role:?} is not a weapon role with a tag in this file")));
            }
        }
        for (hud, numbers) in &doc.zoom_labels {
            if numbers.is_empty() || numbers.windows(2).any(|w| w[0] >= w[1]) || numbers.contains(&0) {
                return Err(row_err(
                    &format!("zoom_labels.{hud}"),
                    "the numbers are positive and rise with the zoom level".into(),
                ));
            }
        }
        Ok(Sandbox {
            file: file.into(),
            id: doc.sandbox,
            name: doc.name,
            prefix,
            health: doc.health,
            hud: doc.hud,
            movement,
            rules: movement,
            player_multiplayer: player_mp.key,
            player_campaign: player_camp.key,
            campaign_seats: doc.player.campaign_seats,
            player_arms,
            player_campaign_arms,
            player_elite,
            player_alarms,
            globals,
            scoreboard,
            materials,
            damage,
            player_globals,
            roles,
            characters,
            character_units,
            aliases: doc.aliases,
            weapon_sources,
            weapon_list: doc.weapon_list,
            starting: doc.starting,
            keep: doc.keep,
            homes: doc.homes,
            donors: doc.donors,
            zoom_donors: doc.zoom_donors,
            weapon_icon: match doc.weapon_icon {
                Some(w) if w.widgets.trim().is_empty() => {
                    return Err(row_err("weapon_icon", "widgets: expected the text of the widget names".into()));
                }
                Some(w) => Some(w.widgets),
                None => None,
            },
            zoom_labels: doc.zoom_labels,
            axes: None,
        })
    }

    /// Every tag the file names, with the row that names it.
    pub fn named(&self) -> Vec<(String, TagKey)> {
        let mut out = vec![
            ("player.multiplayer".into(), self.player_multiplayer.clone()),
            ("player.campaign".into(), self.player_campaign.clone()),
        ];
        if let Some(k) = &self.player_arms {
            out.push(("player.arms".into(), k.clone()));
        }
        if let Some(k) = &self.player_campaign_arms {
            out.push(("player.campaign_arms".into(), k.clone()));
        }
        if let Some(k) = &self.player_globals {
            out.push(("player_globals".into(), k.clone()));
        }
        if let Some(e) = &self.player_elite {
            out.push(("player.elite.unit".into(), e.unit.clone()));
            out.push(("player.elite.arms".into(), e.arms.clone()));
        }
        for (row, k) in self.sheets() {
            out.push((row.into(), k.clone()));
        }
        for (name, row) in &self.roles {
            if let Row::Tag(p) = row {
                out.push((format!("roles.{name}"), p.key.clone()));
                if let Some(k) = &p.precision {
                    out.push((format!("roles.{name}.precision"), k.clone()));
                }
            }
        }
        for (name, row) in &self.characters {
            if let CharRow::Pair { biped, char, .. } = row {
                out.push((format!("characters.{name}.biped"), biped.clone()));
                if let Some(k) = char {
                    out.push((format!("characters.{name}.char"), k.clone()));
                }
            }
        }
        out
    }

    /// The sheets the file names (the globals sheet, the scoreboard, the
    /// materials sheet and the player units' alarms), with their rows.
    pub fn sheets(&self) -> Vec<(&'static str, &TagKey)> {
        let mut out: Vec<(&'static str, &TagKey)> = self.globals.distinct().into_iter().map(|k| ("globals", k)).collect();
        out.extend(
            [
                ("scoreboard", self.scoreboard.as_ref()),
                ("materials", self.materials.as_ref()),
                ("damage", self.damage.as_ref()),
                ("player.alarms.multiplayer", self.player_alarms[0].as_ref()),
                ("player.alarms.campaign", self.player_alarms[1].as_ref()),
            ]
            .into_iter()
            .filter_map(|(row, k)| Some((row, k?))),
        );
        out
    }

    /// The store game whose key prefix this sandbox's prefix is
    /// (`level_store::key::Game::prefix`, as each game's manifest names it,
    /// `game_registry::Store`): `None` for the host's own (no prefix) and for
    /// a prefix no store game holds.
    pub fn store_game(&self) -> Option<level_store::key::Game> {
        level_store::key::Game::all().into_iter().find(|g| !self.prefix.is_empty() && g.prefix().eq_ignore_ascii_case(&self.prefix))
    }

    /// The row a role has here: its own, else its alias's; `None` when the
    /// file has neither (an import names such a role as unmapped,
    /// docs/games/h3/scenario.md).
    pub fn role_row(&self, role: &str) -> Option<&Row> {
        self.roles
            .get(role)
            .or_else(|| self.aliases.get(role).and_then(|a| self.roles.get(a)))
    }

    pub(crate) fn char_row(&self, role: &str) -> Option<&CharRow> {
        self.characters
            .get(role)
            .or_else(|| self.aliases.get(role).and_then(|a| self.characters.get(a)))
    }
}

// ---- the store ----

/// What resolution asks of the store.
pub trait Store {
    fn has(&self, key: &TagKey) -> bool;
    /// Whether any tag's path starts with `prefix` (lower case).
    fn any_under(&self, prefix: &str) -> bool;
}

impl Store for BTreeSet<TagKey> {
    fn has(&self, key: &TagKey) -> bool {
        self.contains(key)
    }
    fn any_under(&self, prefix: &str) -> bool {
        self.iter().any(|k| k.path.starts_with(prefix))
    }
}

// ---- resolution and the swap ----

/// What a placed object becomes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Swap {
    Itself,
    Replace {
        key: TagKey,
        variant: Option<String>,
    },
    Drop,
}

/// What a placed character, or the biped or `char` of one, becomes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CharSwap {
    Itself,
    /// The target's biped, and its `char` where it has one (else the
    /// `char` is the level's own).
    Replace {
        biped: TagKey,
        char: Option<TagKey>,
    },
    Drop,
}

/// Which role a tag fills, in which sandbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleOf<'a> {
    pub sandbox: &'a str,
    pub role: &'a str,
}

/// The sandboxes of a set, each checked against the store.
#[derive(Debug, Clone)]
pub struct Resolved {
    /// The campaign view resolves its own player dependencies against
    /// the same inventory. Only the multiplayer view owns a second view.
    campaign: Option<std::sync::Arc<Resolved>>,
    /// Complete player presets, in the set's order.
    pub sandboxes: Vec<Sandbox>,
    /// The other mode's complete installations. These supply individual
    /// axes but never answer a player or whole-preset lookup.
    parts: Vec<Sandbox>,
    /// Mixed sandboxes added by [`Resolved::add_mix`]: found by
    /// [`Resolved::get`], never a source's owner of a tag.
    mixed: Vec<Sandbox>,
    /// Ids of sandboxes the store has no tags for, or lacks a player unit
    /// (or the arms) of.
    pub unoffered: Vec<String>,
    /// Rows dropped because the store lacks their tag (an item only some
    /// sources give, such as a Custom Edition map's): `(file, row, key)`.
    /// A placed object of such a role takes its alias, `none`, or the build
    /// error for a role with no row.
    pub unavailable: Vec<(String, String, TagKey)>,
    items: BTreeMap<TagKey, (usize, String)>,
    chars: BTreeMap<TagKey, (usize, String)>,
}

/// Resolves every sandbox of the set against the store. A sandbox whose
/// prefix has no tag in the store is not offered. A role or character row
/// whose tag the store lacks is dropped and listed in
/// [`Resolved::unavailable`] (a precision tag the store lacks drops only
/// the precision). An optional character row with `keep_if_missing`
/// becomes `keep` and still reports the missing key.
/// Missing player dependencies disable the preset and bipeds for that
/// mode. A complete installation for the other mode can still supply
/// non-player axes. Missing keys remain in [`Resolved::unavailable`]. An Elite (unit and
/// arms, `player.elite`) the store lacks either half of is dropped whole,
/// each missing row listed: element 3 then takes the multiplayer unit and
/// arms, and the sandbox is still offered.
pub fn resolve(set: Vec<Sandbox>, store: &dyn Store) -> Result<Resolved, Error> {
    let campaign = resolve_mode(set.clone(), store, true)?;
    let mut mp = resolve_mode(set, store, false)?;
    mp.campaign = Some(std::sync::Arc::new(campaign));
    Ok(mp)
}

fn resolve_mode(set: Vec<Sandbox>, store: &dyn Store, campaign: bool) -> Result<Resolved, Error> {
    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    for s in &set {
        if let Some(a) = seen.insert(s.id.clone(), s.file.clone()) {
            return Err(Error::Duplicate {
                id: s.id.clone(),
                a,
                b: s.file.clone(),
            });
        }
    }
    let mut out = Resolved {
        campaign: None,
        sandboxes: Vec::new(),
        parts: Vec::new(),
        mixed: Vec::new(),
        unoffered: Vec::new(),
        unavailable: Vec::new(),
        items: BTreeMap::new(),
        chars: BTreeMap::new(),
    };
    for mut s in set {
        if !s.prefix.is_empty() && !store.any_under(&s.prefix) {
            out.unoffered.push(s.id);
            continue;
        }
        let missing_player = |campaign: bool| {
            [
                if campaign {
                    ("player.campaign", Some(&s.player_campaign))
                } else {
                    ("player.multiplayer", Some(&s.player_multiplayer))
                },
                match &s.player_campaign_arms {
                    Some(k) if campaign => ("player.campaign_arms", Some(k)),
                    _ => ("player.arms", s.player_arms.as_ref()),
                },
                ("player_globals", s.player_globals.as_ref()),
            ]
            .into_iter()
            .filter_map(|(row, key)| Some((row, key?)))
            .filter(|(_, key)| !store.has(key))
            .map(|(row, key)| (row, key.clone()))
            .collect::<Vec<_>>()
        };
        let missing = missing_player(campaign);
        let parts_only = !missing.is_empty();
        if parts_only {
            for (row, k) in missing {
                out.unavailable.push((s.file.clone(), row.into(), k));
            }
            out.unoffered.push(s.id.clone());
            if !missing_player(!campaign).is_empty() {
                continue;
            }
            // The HUD ladder reads the unit of the requested role. For
            // parts only, both roles refer to the installed HUD donor.
            // Weapons likewise bring that installation's complete hands.
            // These rows never supply the mix's actual player biped.
            if campaign {
                s.player_campaign = s.player_multiplayer.clone();
            } else {
                s.player_multiplayer = s.player_campaign.clone();
                if let Some(hands) = s.player_campaign_arms.take() {
                    s.player_arms = Some(hands);
                }
            }
            s.player_campaign_arms = None;
        }
        let file = s.file.clone();
        let mut gone = |row: String, k: &TagKey| out.unavailable.push((file.clone(), row, k.clone()));
        // The Elite is a pair: an Elite body drawn in first person with
        // arms its weapons' graphs bind no node of is no Elite. The arms
        // land in the store on their own, so a store without them keeps
        // the sandbox, the Elite dropped and named.
        if let Some(e) = &s.player_elite {
            let missing: Vec<(&str, TagKey)> = [("player.elite.unit", &e.unit), ("player.elite.arms", &e.arms)]
                .into_iter()
                .filter(|(_, k)| !store.has(k))
                .map(|(row, k)| (row, k.clone()))
                .collect();
            if !missing.is_empty() {
                for (row, k) in missing {
                    gone(row.into(), &k);
                }
                s.player_elite = None;
            }
        }
        // A sheet the store lacks (a store imported before the sheets
        // were) leaves the level's own globals: dropped and named, and
        // the build logs it once.
        let missing: Vec<(String, TagKey)> = s
            .sheets()
            .into_iter()
            .filter(|(_, k)| !store.has(k))
            .map(|(row, k)| (row.to_owned(), k.clone()))
            .collect();
        for (row, k) in missing {
            gone(row.clone(), &k);
            match row.as_str() {
                "globals" => s.globals = GlobalSheets::default(),
                "scoreboard" => s.scoreboard = None,
                "materials" => s.materials = None,
                "damage" => s.damage = None,
                "player.alarms.multiplayer" => s.player_alarms[0] = None,
                _ => s.player_alarms[1] = None,
            }
        }
        let mut drop_roles = Vec::new();
        for (name, row) in s.roles.iter_mut() {
            let Row::Tag(p) = row else { continue };
            if !store.has(&p.key) {
                gone(format!("roles.{name}"), &p.key);
                drop_roles.push(name.clone());
            } else if let Some(k) = p.precision.take_if(|k| !store.has(k)) {
                gone(format!("roles.{name}.precision"), &k);
            }
        }
        s.characters.retain(|name, row| {
            let CharRow::Pair { biped, char, keep_if_missing } = row else { return true };
            let missing = std::iter::once(&*biped).chain(char.iter()).find(|k| !store.has(k));
            if let Some(k) = missing {
                let part = if k == biped { "biped" } else { "char" };
                gone(format!("characters.{name}.{part}"), k);
                if !*keep_if_missing {
                    return false;
                }
                *row = CharRow::Keep;
            }
            true
        });
        for name in drop_roles {
            s.roles.shift_remove(&name);
        }
        let roles = &s.roles;
        s.starting.retain(|r| roles.contains_key(r));
        if parts_only {
            out.parts.push(s);
        } else {
            out.sandboxes.push(s);
        }
    }
    // Full presets take precedence when two definitions own the same key.
    for (n, s) in out.sandboxes.iter().chain(&out.parts).enumerate() {
        for (name, row) in &s.roles {
            // A tuning source supplies a drive, never an object swap.
            if name.starts_with("tuning.") { continue; }
            if let Row::Tag(p) = row {
                for k in std::iter::once(&p.key).chain(&p.also) {
                    out.items.entry(k.clone()).or_insert((n, name.clone()));
                }
            }
        }
        for (name, row) in &s.characters {
            if let CharRow::Pair { biped, char, .. } = row {
                for k in std::iter::once(biped).chain(char) {
                    out.chars.entry(k.clone()).or_insert((n, name.clone()));
                }
            }
        }
        for (key, role) in &s.character_units {
            out.chars.entry(key.clone()).or_insert((n, role.clone()));
        }
    }
    // Install preferences only after indexing native keys. A port never
    // steals a source key or imports a second sandbox's fallback alias.
    let mut ports = Vec::new();
    for (i, s) in out.sources().enumerate() {
        for (role, from) in &s.weapon_sources {
            let Some(source) = out.provider(from) else { continue };
            if let Some(Row::Tag(p)) = source.roles.get(role)
                && p.key.group == FourCC(*b"weap")
            {
                ports.push((i, role.clone(), p.clone()));
            }
        }
    }
    for (i, role, pick) in ports {
        let s = out.sandboxes.iter_mut().chain(&mut out.parts).nth(i).expect("indexed source");
        s.roles.insert(role, Row::Tag(pick));
    }
    Ok(out)
}

/// The axis a role or character name belongs to: `weapon.*` and
/// `equipment.*` are the weapons', `vehicle.*` the vehicles', the rest (the
/// characters) the bipeds'.
fn axis_of(name: &str) -> &'static str {
    if name.starts_with("weapon.") || name.starts_with("equipment.") {
        "weapons"
    } else if name.starts_with("vehicle.") {
        "vehicles"
    } else {
        "bipeds"
    }
}

impl Resolved {
    /// Choose player requirements before composing a mix or hashing its rows.
    pub fn for_cache(&self, mode: map::CacheType) -> &Self {
        if mode == map::CacheType::Campaign {
            self.campaign.as_deref().unwrap_or(self)
        } else {
            self
        }
    }

    pub(crate) fn uses_row(&self, sandbox: &Sandbox, row: &str) -> bool {
        match row {
            "player.campaign" | "player.campaign_arms" => self.campaign.is_none(),
            "player.multiplayer" => self.campaign.is_some(),
            "player.arms" if sandbox.player_campaign_arms.is_some() => self.campaign.is_some(),
            _ => true,
        }
    }

    /// The sandbox `id` names: one of the set, or a mix added by
    /// [`Self::add_mix`].
    pub fn get(&self, id: &str) -> Option<&Sandbox> {
        self.sandboxes.iter().chain(&self.mixed).find(|s| s.id == id)
    }

    /// Native sources of roles and facets. A mix is never a source.
    pub(crate) fn sources(&self) -> impl Iterator<Item = &Sandbox> {
        self.sandboxes.iter().chain(&self.parts)
    }

    fn source(&self, index: usize) -> &Sandbox {
        self.sources().nth(index).expect("indexed source")
    }

    pub(crate) fn provider(&self, id: &str) -> Option<&Sandbox> {
        self.sources().find(|s| s.id == id)
    }

    /// The sandbox `mix` is, its axes' rows taken from each axis's sandbox
    /// (docs/games/h1/asset-store.md, "Mixed sandboxes"). Its id is the
    /// mix's id; a mix whose axes agree is that sandbox itself. The mix is
    /// the level's own (`campaign` already folded in by
    /// [`Mix::for_campaign`] for a campaign level); every axis must name a
    /// sandbox of the set.
    pub fn compose(&self, mix: &Mix) -> Result<Sandbox, Error> {
        let part = |axis: &'static str, id: &str| {
            // Only the bipeds axis writes the player unit. The campaign
            // field is a preset name after mode projection, not a second
            // player selection (multiplayer sets it to the HUD id).
            let parts = if axis == "bipeds" { &[][..] } else { self.parts.as_slice() };
            let allowed = || self.sandboxes.iter().chain(parts);
            allowed().find(|s| s.id == id).ok_or_else(|| Error::Axis {
                axis,
                id: id.to_owned(),
                offered: allowed().map(|s| s.id.as_str()).collect::<Vec<_>>().join(", "),
            })
        };
        let hud = part("hud", &mix.hud)?;
        let weapons = part("weapons", &mix.weapons)?;
        let vehicles = part("vehicles", &mix.vehicles)?;
        let bipeds = part("bipeds", &mix.bipeds)?;
        let gameplay = part("gameplay", &mix.gameplay)?;
        let physics = part("physics", &mix.physics)?;
        part("campaign", &mix.campaign)?;
        let cast = part("characters", &mix.characters)?;
        if mix.single().is_some() {
            return Ok(hud.clone());
        }
        let by_axis = |axis: &str| match axis {
            "weapons" => weapons,
            "vehicles" => vehicles,
            _ => bipeds,
        };
        let mut roles = IndexMap::new();
        for axis in ["weapons", "vehicles", "bipeds"] {
            for (name, row) in &by_axis(axis).roles {
                if axis_of(name) == axis {
                    roles.insert(name.clone(), row.clone());
                }
            }
        }
        let characters = cast.characters.clone();
        let mut aliases = BTreeMap::new();
        for s in [weapons, vehicles, bipeds, cast] {
            for (from, to) in &s.aliases {
                let source = if s.characters.contains_key(to) { cast } else { by_axis(axis_of(from)) };
                if std::ptr::eq(source, s) {
                    aliases.insert(from.clone(), to.clone());
                }
            }
        }
        let starting = weapons.starting.iter().filter(|r| roles.contains_key(*r)).cloned().collect();
        let mut keep = Vec::new();
        for s in [hud, weapons, vehicles, bipeds] {
            for k in &s.keep {
                if !keep.contains(k) {
                    keep.push(k.clone());
                }
            }
        }
        let id = mix.id();
        Ok(Sandbox {
            file: id.clone(),
            name: format!("Mixed: {id}"),
            id,
            prefix: String::new(),
            health: gameplay.health,
            hud: hud.hud,
            // One game moves everything in the match (docs/games/h1/physics.md,
            // "One physics for the match").
            movement: physics.movement,
            rules: gameplay.movement,
            scoreboard: hud.scoreboard.clone(),
            // Halo 3's ported global materials: surface physics, as the
            // health model, follow the gameplay axis.
            materials: gameplay.materials.clone(),
            // Halo 3's damage table: how damage reads armour, as the
            // health model, follows the gameplay axis.
            damage: gameplay.damage.clone(),
            // The numbers a movement step reads, so the physics axis's; the
            // sheet holds the grenade slots too, which the gameplay axis
            // asks for when the physics names no sheet.
            player_globals: physics.player_globals.clone().or_else(|| gameplay.player_globals.clone()),
            player_multiplayer: bipeds.player_multiplayer.clone(),
            player_campaign: bipeds.player_campaign.clone(),
            campaign_seats: bipeds.campaign_seats.clone(),
            player_arms: weapons.player_arms.clone(),
            player_campaign_arms: weapons.player_campaign_arms.clone(),
            // Representation 3 obeys the same two axes as the Chief. Keep
            // eye heights, collision and vitality with the third-person body.
            player_elite: bipeds.player_elite.clone().map(|mut body| {
                if let Some(hands) = &weapons.player_elite {
                    body.arms = hands.arms.clone();
                } else if let Some(hands) = &weapons.player_arms {
                    body.arms = hands.clone();
                }
                body
            }),
            player_alarms: hud.player_alarms.clone(),
            globals: GlobalSheets {
                water: bipeds.globals.water.clone(),
                grenades: weapons.globals.grenades.clone(),
                falling: physics.globals.falling.clone(),
                announcer: hud.globals.announcer.clone(),
            },
            roles,
            characters,
            character_units: cast.character_units.clone(),
            aliases,
            weapon_sources: weapons.weapon_sources.clone(),
            weapon_list: weapons.weapon_list.clone(),
            starting,
            keep,
            // The ladder reads each axis's own sandbox (`crate::facets`).
            homes: BTreeMap::new(),
            donors: BTreeMap::new(),
            zoom_donors: Vec::new(),
            weapon_icon: None,
            zoom_labels: BTreeMap::new(),
            axes: Some(mix.clone()),
        })
    }

    /// Puts `mix` in the set under its id, for [`Self::get`] and the swaps
    /// that name it. A mix of one sandbox is that sandbox: nothing is added.
    pub fn add_mix(&mut self, mix: &Mix) -> Result<(), Error> {
        let s = self.compose(mix)?;
        if mix.single().is_none() && self.get(&s.id).is_none() {
            self.mixed.push(s);
        }
        Ok(())
    }

    /// The store games the sandboxes of `mix` read tags of.
    pub fn games_of(&self, mix: &Mix) -> Vec<level_store::key::Game> {
        let mut out = Vec::new();
        for (_, id) in mix.axes() {
            if let Some(g) = self.provider(id).and_then(Sandbox::store_game)
                && !out.contains(&g)
            {
                out.push(g);
            }
        }
        // Only the selected weapons bring their source store variants.
        if let Some(weapons) = self.provider(&mix.weapons) {
            for (role, source) in &weapons.weapon_sources {
                if weapons.roles.contains_key(role)
                    && let Some(game) = self.provider(source).and_then(Sandbox::store_game)
                    && !out.contains(&game)
                {
                    out.push(game);
                }
            }
        }
        out
    }

    /// Whether a build for `target` reads Halo 3 tags: its own prefix is
    /// `halo3\`, or one of a mix's axes (or a selected weapon's source) is
    /// Halo 3's. Such tags index the global materials past Halo 2's
    /// (docs/games/h3/geometry.md, "Global materials"), whatever the level.
    pub fn takes_halo3_tags(&self, target: &Sandbox) -> bool {
        match &target.axes {
            Some(mix) => self.games_of(mix).contains(&level_store::key::Game::Halo3),
            None => target.store_game() == Some(level_store::key::Game::Halo3),
        }
    }

    /// The role of a placed object's tag, in whichever file holds it.
    pub fn role_of(&self, key: &TagKey) -> Option<RoleOf<'_>> {
        self.items.get(key).map(|(n, role)| RoleOf {
            sandbox: &self.source(*n).id,
            role,
        })
    }

    /// The character role of a biped's or `char`'s tag.
    pub fn character_role_of(&self, key: &TagKey) -> Option<RoleOf<'_>> {
        self.chars.get(key).map(|(n, role)| RoleOf {
            sandbox: &self.source(*n).id,
            role,
        })
    }

    fn target(&self, id: &str) -> Result<&Sandbox, Error> {
        self.get(id).ok_or_else(|| Error::Parse {
            file: id.into(),
            why: "not a sandbox of the set".into(),
        })
    }

    /// What a placed object becomes in the build for sandbox `target`.
    /// `precision` is whether the game variant starts players with a
    /// precision weapon.
    pub fn object(&self, target: &str, key: &TagKey, precision: bool) -> Result<Swap, Error> {
        self.object_variant(target, key, precision, None)
    }

    /// As [`Self::object`] for an object placed with variant `variant`
    /// (a collection entry's): when several roles of the source file name
    /// `key`, the one whose row carries that variant is the role (Halo 2's
    /// `warthog` with `gauss` is `vehicle.warthog.rocket`), else the first
    /// row naming the tag.
    pub fn object_variant(
        &self,
        target: &str,
        key: &TagKey,
        precision: bool,
        variant: Option<&str>,
    ) -> Result<Swap, Error> {
        let target = self.target(target)?;
        let Some((n, role)) = self.items.get(key) else {
            return Ok(Swap::Itself);
        };
        let by_variant = variant.filter(|v| !v.is_empty()).and_then(|v| {
            self.source(*n).roles.iter().find_map(|(name, row)| match row {
                Row::Tag(p)
                    if (p.key == *key || p.also.contains(key))
                        && p.variant.as_deref().is_some_and(|pv| pv.eq_ignore_ascii_case(v)) =>
                {
                    Some(name)
                }
                _ => None,
            })
        });
        let role = by_variant.unwrap_or(role);
        if self.source(*n).id == target.id {
            return Ok(Swap::Itself);
        }
        // A mix that takes the role's own row from the sandbox that has it.
        if target.role_row(role) == self.source(*n).roles.get(role) {
            return Ok(Swap::Itself);
        }
        match target.role_row(role) {
            Some(Row::Tag(p)) => Ok(Swap::Replace {
                key: match (&p.precision, precision) {
                    (Some(k), true) => k.clone(),
                    _ => p.key.clone(),
                },
                variant: p.variant.clone(),
            }),
            Some(Row::None) => Ok(Swap::Drop),
            None => Err(Error::NoRow {
                role: role.clone(),
                file: target.file.clone(),
            }),
        }
    }

    /// What an entry of the globals' universal weapon or vehicle lists
    /// becomes in sandbox `target`: as [`Self::object`], except that a role
    /// whose row the target dropped for want of its tag (in
    /// [`Self::unavailable`], already reported) leaves the list. A list
    /// names what the game may spawn, not what the level places, so a
    /// vehicle the store lacks is one the level cannot offer.
    pub fn list_entry(&self, target: &str, key: &TagKey) -> Result<Swap, Error> {
        // Resolve before the same-sandbox shortcut and even if the store
        // lacks the AI tag. Only the player choice needs to be installed.
        let sandbox = self.target(target)?;
        if let Some((_, role)) = self.items.get(key)
            // A port's local alias may be AI-only even when the port is playable.
            && let Some(player) = sandbox.weapon_list.get(if sandbox.roles.contains_key(role) {
                role
            } else {
                sandbox.aliases.get(role).unwrap_or(role)
            })
        {
            return Ok(match sandbox.roles.get(player) {
                Some(Row::Tag(p)) => Swap::Replace { key: p.key.clone(), variant: p.variant.clone() },
                // Parsing checked the role. Resolution drops missing tags.
                _ => Swap::Drop,
            });
        }
        match self.object(target, key, false) {
            Err(Error::NoRow { role, file }) => {
                let row = format!("roles.{role}");
                if self.unavailable.iter().any(|(f, r, _)| *f == file && *r == row) {
                    Ok(Swap::Drop)
                } else {
                    Err(Error::NoRow { role, file })
                }
            }
            other => other,
        }
    }

    /// What a placed biped or character `key` becomes in sandbox `target`.
    pub fn character(&self, target: &str, key: &TagKey) -> Result<CharSwap, Error> {
        let target = self.target(target)?;
        let Some((n, role)) = self.chars.get(key) else {
            return Ok(CharSwap::Itself);
        };
        let source = self.source(*n);
        let cast = target.axes.as_ref().map_or(target.id.as_str(), |m| m.characters.as_str());
        if source.id == cast {
            return Ok(CharSwap::Itself);
        }
        if target.char_row(role) == self.source(*n).characters.get(role) {
            return Ok(CharSwap::Itself);
        }
        match target.char_row(role) {
            Some(CharRow::Pair { biped, char, .. }) => Ok(CharSwap::Replace {
                biped: biped.clone(),
                char: char.clone(),
            }),
            Some(CharRow::Keep) => Ok(CharSwap::Itself),
            Some(CharRow::None) => Ok(CharSwap::Drop),
            None => Err(Error::NoRow {
                role: role.clone(),
                file: target.file.clone(),
            }),
        }
    }

    /// The build error of the set: a role of any sandbox that another has
    /// no row, alias or `none` for, naming the role and the file.
    pub fn complete(&self) -> Result<(), Error> {
        for s in &self.sandboxes {
            for other in &self.sandboxes {
                if other.id == s.id {
                    continue;
                }
                for (role, row) in &s.roles {
                    if matches!(row, Row::Tag(_)) && other.role_row(role).is_none() {
                        return Err(Error::NoRow {
                            role: role.clone(),
                            file: other.file.clone(),
                        });
                    }
                }
                for (role, row) in &s.characters {
                    if matches!(row, CharRow::Pair { .. }) && other.char_row(role).is_none() {
                        return Err(Error::NoRow {
                            role: role.clone(),
                            file: other.file.clone(),
                        });
                    }
                }
            }
        }
        Ok(())
    }
}

// ---- the item ----

fn read(job: &Job<'_>) -> Result<Sandbox, Failure> {
    if job.item.kind != content::package::Kind::Sandbox {
        return Err("not a sandbox item".into());
    }
    if job.item.tag.is_some() {
        return Err("a sandbox item adds no tag: drop `tag`".into());
    }
    let source = job.item.source.as_deref().unwrap_or("");
    let file = source.rsplit('/').next().unwrap_or(source);
    let id = file
        .strip_suffix(SUFFIX)
        .ok_or_else(|| format!("{source}: a sandbox file ends in {SUFFIX}"))?;
    let text = std::str::from_utf8(job.source).map_err(|e| format!("not text: {e}"))?;
    let s = Sandbox::parse(source, text).map_err(|e| {
        let why = e.to_string();
        let line = None;
        Failure { why, line }
    })?;
    if s.id != id {
        return Err(format!("{source}: `sandbox: {}` must be {id:?}, the file's name", s.id).into());
    }
    Ok(s)
}

/// The checkout's sandbox folders (`content/core/sandboxes`, then
/// `content/halo1/sandboxes` and `content/halo3/sandboxes`), from the first
/// ancestor of `from` that has them.
pub fn checkout_dirs(from: &std::path::Path) -> Option<Vec<std::path::PathBuf>> {
    use hostfs::PathExt;
    let root = from
        .ancestors()
        .find(|d| d.join("content/core/sandboxes").fs_is_dir())?;
    Some(vec![
        root.join("content/core/sandboxes"),
        root.join("content/halo1/sandboxes"),
        root.join("content/halo3/sandboxes"),
    ])
}

/// Every `*.sandbox.yaml` of `dirs`, by file name.
pub fn read_dirs(dirs: &[std::path::PathBuf]) -> Result<Vec<Sandbox>, String> {
    let mut files = Vec::new();
    for d in dirs {
        for e in hostfs::read_dir(d).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.ends_with(SUFFIX) {
                files.push((name, e.path()));
            }
        }
    }
    files.sort();
    files
        .iter()
        .map(|(name, path)| {
            let text = hostfs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
            Sandbox::parse(name, &text).map_err(|e| e.to_string())
        })
        .collect()
}

/// Resolve unindexed exports by checking only the keys named by sandbox
/// rows. This path also serves a store before its first full index pass.
pub fn resolve_in(set: Vec<Sandbox>, store: &std::path::Path) -> Result<Resolved, String> {
    let repo = tags::repo::TagRepo::open(store).map_err(|e| format!("{}: {e}", store.display()))?;
    let mut keys = BTreeSet::new();
    for (_, key) in set.iter().flat_map(Sandbox::named) {
        let path = repo.path_of(&key, None);
        if hostfs::exists(&path).map_err(|e| format!("{}: {e}", path.display()))? {
            keys.insert(key);
        }
    }
    resolve(set, &keys).map_err(|e| e.to_string())
}

/// The tag keys of the store at `store`, one `<group>\t<path>` line each:
/// the index `h2 import` writes (docs/apps/cli/import.md, "Finishing") so the
/// game's launch does not scan the store.
pub fn key_lines(store: &std::path::Path) -> Result<Vec<String>, String> {
    let keys = tags::repo::TagRepo::open(store)
        .and_then(|r| r.scan())
        .map_err(|e| format!("{}: {e}", store.display()))?;
    Ok(keys.into_iter().map(|k| format!("{}\t{}", k.group, k.path)).collect())
}

/// The keys [`key_lines`] wrote; a line that is not a key is dropped.
pub fn keys_from_lines(text: &str) -> BTreeSet<TagKey> {
    text.lines()
        .filter_map(|l| {
            let (group, path) = l.split_once('\t')?;
            Some(TagKey::new(group.parse().ok()?, path))
        })
        .collect()
}

/// [`resolve_in`] over an index read instead of a scan.
pub fn resolve_keys(set: Vec<Sandbox>, keys: &BTreeSet<TagKey>) -> Result<Resolved, String> {
    resolve(set, keys).map_err(|e| e.to_string())
}

/// The sandboxes of the set `packages`: every `sandbox` item that reads, in
/// package order, with a line for each that does not.
pub fn of_set(packages: &[crate::Loaded]) -> (Vec<Sandbox>, Vec<String>) {
    let (mut out, mut lines) = (Vec::new(), Vec::new());
    for p in packages {
        for item in &p.package.manifest.items {
            if item.kind != content::package::Kind::Sandbox {
                continue;
            }
            let source = item.source.as_deref().unwrap_or("");
            let Some(bytes) = p.files.get(source) else {
                lines.push(format!("{source}: the sandbox file is not in its package"));
                continue;
            };
            let files = Default::default();
            match read(&Job { item, source: bytes, files: &files }) {
                Ok(s) => out.push(s),
                Err(f) => lines.push(format!("{source}: {}", f.why)),
            }
        }
    }
    (out, lines)
}

pub fn check(job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}

/// Changes nothing in the map: the level build reads the set's sandboxes.
/// The item is read again so a build stops on a bad one.
pub fn apply(_cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}

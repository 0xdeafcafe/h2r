//! More than one campaign (docs/games/h1-runtime/campaign-picker.md): a campaign's
//! manifest, and the level-list records 1.0 reads, built from it.
//!
//! 1.0 keeps its campaign levels in two lists in the globals tag (`matg`) of
//! `mainmenu.map`, each with free slots:
//!
//! | list | where | element | retail on the user's disc |
//! |---|---|---|---|
//! | the levels the game starts | `+0x170`, element 0, block `+0` | [`START_LEN`]: campaign id, map id, scenario path | 20 slots, 15 used (campaign 1) |
//! | the level select's campaigns | `+0x178`, element 0, block `+0` | [`UI_CAMPAIGN_LEN`]: campaign id, names, descriptions | 4 slots, 1 used |
//! | the level select's levels | `+0x178`, element 0, block `+8` | [`UI_LEVEL_LEN`]: campaign id, map id, picture, names, descriptions | 20 slots, 15 used |
//!
//! A free slot holds campaign id and map id `-1`. Nothing checks these
//! records the way `patch.lvl` is checked (no version, no CRC): the code
//! only compares ids. What the records must satisfy is what the code that
//! reads them assumes, and [`check`] asserts exactly that:
//!
//! - every map id is unique across all campaigns: the level select's
//!   record lookup (`0x19c1f0`) matches the map id alone;
//! - at most [`MAX_LEVELS`] levels a campaign: `0x19c6d0` gathers one
//!   campaign's map ids into a 20-entry stack buffer without a bound;
//! - ids rise in play order: `0x19c6d0` sorts by map id, the next level
//!   (`0x19c440`) is the smallest id above the current one in the same
//!   campaign, and the level select shows the levels up to the first one
//!   above the profile's progress;
//! - ids are at least [`FIRST_SHOWN_ID`]: the lobby's level select hides
//!   lower ones (`0x2c4f5d`).
//!
//! Nothing here holds game data: a manifest names levels by their map
//! file's name, and the Halo 1 manifest ([`HALO1`]) holds only level names.
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::bytes::u32_at;
use crate::manifest::LANGUAGES;

/// A campaign's manifest file, in its directory under `<data>/campaigns/`.
pub const MANIFEST_FILE: &str = "campaign.toml";
/// The manifest format this build reads.
pub const FORMAT: u32 = 1;

/// One start-level record (`matg +0x170`): campaign id, map id, scenario
/// path.
pub const START_LEN: usize = 0x108;
pub const START_CAMPAIGN: usize = 0;
pub const START_MAP: usize = 4;
pub const START_PATH: usize = 8;
pub const PATH_LEN: usize = 0x100;

/// One level-select campaign (`matg +0x178`, element 0, block `+0`).
pub const UI_CAMPAIGN_LEN: usize = 0xb44;
pub const UI_CAMPAIGN_NAMES: usize = 4;
pub const UI_CAMPAIGN_DESCRIPTIONS: usize = 0x244;

/// One level-select level (`matg +0x178`, element 0, block `+8`).
pub const UI_LEVEL_LEN: usize = 0xb50;
pub const UI_LEVEL_CAMPAIGN: usize = 0;
pub const UI_LEVEL_MAP: usize = 4;
/// The picture: a tag reference, group then datum.
pub const UI_LEVEL_PICTURE: usize = 8;
pub const UI_LEVEL_NAMES: usize = 0x10;
pub const UI_LEVEL_DESCRIPTIONS: usize = 0x250;

const NAME_UNITS: usize = 32;
const DESCRIPTION_UNITS: usize = 128;

/// Levels a campaign may have: `0x19c6d0`'s buffer.
pub const MAX_LEVELS: usize = 20;
/// The smallest map id the lobby's level select shows (`0x2c4f5d` skips
/// ids below `0x69`).
pub const FIRST_SHOWN_ID: u32 = 0x69;
/// Map ids of the `n`th added campaign (from 0) start at
/// `ID_STRIDE * (n + 1)`. Retail ids on the user's disc are `0x1` to
/// `0x325`.
pub const ID_STRIDE: u32 = 0x1000;
/// Halo 2's place among the campaigns' `order`s in the picker: a campaign
/// whose `order` is below it is listed above Halo 2 (Halo 1's is 10), one
/// with none or a larger one below.
pub const HALO2_ORDER: i32 = 20;
/// A free slot's campaign id and map id.
pub const FREE: u32 = u32::MAX;

/// The longest map name: a cache header holds it in 32 bytes with its NUL.
pub const MAX_MAP_NAME: usize = 31;

/// `campaign.toml`.
///
/// ```toml
/// format = 1
///
/// [campaign]
/// key = "halo1"              # its directory under <data>/campaigns
/// name = "Halo: Combat Evolved"
/// description = "..."        # optional
/// order = 10                 # optional: the picker's order (then key); below 20, above Halo 2
///
/// [[level]]
/// map = "a10"                # maps\a10.map
/// name = "The Pillar of Autumn"
/// description = "..."        # optional
/// scenario = "..."           # optional; scenarios\solo\<map>\<map>
/// picture = "01b_spacestation" # optional: a retail level whose picture it shows
///
/// # What the level sets for itself, each optional ([`LevelInfo`]):
/// game = "halo1"
/// difficulty = "heroic"
/// skulls = ["iron"]
/// coop = 2
/// start = 3
/// end = "tv_escape"
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CampaignManifest {
    pub format: u32,
    pub campaign: CampaignInfo,
    #[serde(rename = "level")]
    pub levels: Vec<LevelInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CampaignInfo {
    pub key: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LevelInfo {
    pub map: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scenario: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    /// The game the level's map is from ([`GAMES`]): which store its map
    /// is read from. Defaults to the store matching the campaign key,
    /// or the disc for other keys. A campaign may mix games (docs/apps/studio/game-campaigns.md).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
    /// The difficulty the level starts on ([`DIFFICULTIES`]). Omitted, the
    /// player's choice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub difficulty: Option<String>,
    /// Skulls on for the level, by key (`skull_set::KEYS`), each once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skulls: Vec<String>,
    /// The most players the level seats in co-op, 1 to [`MAX_COOP`].
    /// Omitted, the game's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coop: Option<u8>,
    /// The starting location (its index) the level begins at. Omitted,
    /// the scenario's own start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<u32>,
    /// The trigger volume (its name) whose entry ends the level. Omitted,
    /// the level's own ending.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<String>,
    /// The level holds only a film, which does not play here: it is listed
    /// in its place and can be walked, and it has no ending. A new game,
    /// the next mission and the campaign's progress pass it over.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub film: bool,
}

/// The games a level may be from.
pub const GAMES: [&str; 3] = ["halo1", "halo2", "halo3"];
/// The difficulties a level may start on, easiest first.
pub const DIFFICULTIES: [&str; 4] = ["easy", "normal", "heroic", "legendary"];
/// The most co-op seats.
pub const MAX_COOP: u8 = 4;
/// The longest trigger volume name: the scenario's 32-byte string.
pub const MAX_VOLUME_NAME: usize = 31;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("campaign manifest: {0}")]
pub struct CampaignError(pub String);

fn err<T>(msg: impl Into<String>) -> Result<T, CampaignError> {
    Err(CampaignError(msg.into()))
}

/// Whether `name` can be a map file's name: lower-case ASCII letters,
/// digits and `_`, 1 to [`MAX_MAP_NAME`] bytes.
pub fn valid_map_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_MAP_NAME
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

impl CampaignManifest {
    pub fn parse(text: &str) -> Result<Self, CampaignError> {
        let m: Self = toml::from_str(text).map_err(|e| CampaignError(e.to_string()))?;
        m.validate()?;
        Ok(m)
    }

    /// The file's text, once it validates.
    pub fn to_text(&self) -> Result<String, CampaignError> {
        self.validate()?;
        toml::to_string(self).map_err(|e| CampaignError(e.to_string()))
    }

    pub fn validate(&self) -> Result<(), CampaignError> {
        if self.format != FORMAT {
            return err(format!(
                "format {} (this build reads {FORMAT})",
                self.format
            ));
        }
        let key = &self.campaign.key;
        if !valid_map_name(key) {
            return err(format!("key {key:?}: lower-case letters, digits and _"));
        }
        if self.campaign.name.trim().is_empty() {
            return err(format!("{key}: no name"));
        }
        if self.levels.is_empty() || self.levels.len() > MAX_LEVELS {
            return err(format!(
                "{key}: {} levels (1 to {MAX_LEVELS})",
                self.levels.len()
            ));
        }
        let mut seen = BTreeSet::new();
        for l in &self.levels {
            if !valid_map_name(&l.map) {
                return err(format!(
                    "{key}: map {:?}: lower-case letters, digits and _, at most {MAX_MAP_NAME}",
                    l.map
                ));
            }
            if !seen.insert(l.map.as_str()) {
                return err(format!("{key}: map {} twice", l.map));
            }
            if l.name.trim().is_empty() {
                return err(format!("{key}: {} has no name", l.map));
            }
            let path = l.scenario_path();
            if !path.is_ascii() || path.len() >= PATH_LEN || path.contains('\0') {
                return err(format!(
                    "{key}: {}: scenario path {path:?} does not fit",
                    l.map
                ));
            }
            if path.rsplit('\\').next() != Some(l.map.as_str()) {
                // 1.0 opens d:\maps\<basename of the path>.map (0x214db0).
                return err(format!(
                    "{key}: {}: the scenario path {path:?} must end in \\{}",
                    l.map, l.map
                ));
            }
            if let Some(p) = &l.picture
                && !valid_map_name(p)
            {
                return err(format!("{key}: {}: picture {p:?} is not a map name", l.map));
            }
            l.check_setup().map_err(|why| CampaignError(format!("{key}: {}: {why}", l.map)))?;
        }
        Ok(())
    }
}

impl CampaignManifest {
    /// The built-in manifest of the same campaign ([`HALO1`] for `halo1`),
    /// when there is one.
    pub fn builtin(key: &str) -> Option<CampaignManifest> {
        let text = match key {
            "halo1" => HALO1,
            "halo3" => HALO3,
            _ => return None,
        };
        Self::parse(text).ok()
    }

    /// Descriptions this manifest lacks, from `from` (the campaign's, and
    /// each level's by map name). A manifest written before the
    /// descriptions existed (the import keeps the one it finds) shows them
    /// without being rewritten. A description of its own is kept. Returns
    /// how many were filled.
    pub fn fill_from(&mut self, from: &CampaignManifest) -> usize {
        let mut n = 0;
        if self.campaign.description.is_none() && from.campaign.description.is_some() {
            self.campaign.description = from.campaign.description.clone();
            n += 1;
        }
        for l in &mut self.levels {
            if l.description.is_some() {
                continue;
            }
            if let Some(d) = from
                .levels
                .iter()
                .find(|f| f.map == l.map)
                .and_then(|f| f.description.clone())
            {
                l.description = Some(d);
                n += 1;
            }
        }
        n
    }
}

impl LevelInfo {
    /// A level of `map` named `name`, with nothing else set.
    pub fn new(map: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            map: map.into(),
            name: name.into(),
            description: None,
            scenario: None,
            picture: None,
            game: None,
            difficulty: None,
            skulls: Vec::new(),
            coop: None,
            start: None,
            end: None,
            film: false,
        }
    }

    /// The level's own settings: a known game and difficulty, known skulls
    /// each once, 1 to [`MAX_COOP`] seats and a volume name that fits.
    pub fn check_setup(&self) -> Result<(), String> {
        if let Some(g) = &self.game
            && !GAMES.contains(&g.as_str())
        {
            return Err(format!("game {g:?}: {}", GAMES.join(", ")));
        }
        if let Some(d) = &self.difficulty
            && !DIFFICULTIES.contains(&d.as_str())
        {
            return Err(format!("difficulty {d:?}: {}", DIFFICULTIES.join(", ")));
        }
        let mut seen = BTreeSet::new();
        for s in &self.skulls {
            if !crate::skull_set::KEYS.contains(&s.as_str()) {
                return Err(format!("no skull {s:?}"));
            }
            if !seen.insert(s.as_str()) {
                return Err(format!("skull {s} twice"));
            }
        }
        if let Some(n) = self.coop
            && !(1..=MAX_COOP).contains(&n)
        {
            return Err(format!("co-op seats are 1 to {MAX_COOP}, not {n}"));
        }
        if let Some(e) = &self.end
            && (e.is_empty() || e.len() > MAX_VOLUME_NAME || !e.is_ascii())
        {
            return Err(format!("end volume {e:?}: 1 to {MAX_VOLUME_NAME} ASCII characters"));
        }
        Ok(())
    }

    /// One level on its own, as a tool gives it to the game it starts
    /// (`h2 play --mission`), once its settings pass
    /// [`check_setup`](Self::check_setup).
    pub fn parse(text: &str) -> Result<Self, CampaignError> {
        let level: Self = toml::from_str(text).map_err(|e| CampaignError(e.to_string()))?;
        level.check_setup().map_err(CampaignError)?;
        Ok(level)
    }

    /// The text [`parse`](Self::parse) reads.
    pub fn to_text(&self) -> Result<String, CampaignError> {
        self.check_setup().map_err(CampaignError)?;
        toml::to_string(self).map_err(|e| CampaignError(e.to_string()))
    }

    /// The settings the game applies, from a level that passed
    /// [`check_setup`](Self::check_setup).
    pub fn setup(&self) -> Setup {
        let mut skulls: Vec<usize> = self
            .skulls
            .iter()
            .filter_map(|s| crate::skull_set::KEYS.iter().position(|k| k == s))
            .collect();
        skulls.sort_unstable();
        Setup {
            difficulty: self
                .difficulty
                .as_ref()
                .and_then(|d| DIFFICULTIES.iter().position(|x| x == d))
                .map(|d| d as u16),
            skulls,
            coop: self.coop,
            start: self.start,
            end: self.end.clone(),
        }
    }

    /// The scenario path its records hold: its own, else
    /// `scenarios\solo\<map>\<map>`. 1.0 loads the map from the basename.
    pub fn scenario_path(&self) -> String {
        self.scenario
            .clone()
            .unwrap_or_else(|| format!("scenarios\\solo\\{0}\\{0}", self.map))
    }
}

/// Halo 3's levels in disc order: Arrival, nine missions and Epilogue. The
/// store determines which entries are playable. An authored campaign.toml takes precedence.
pub const HALO3: &str = r#"format = 1

[campaign]
key = "halo3"
name = "Halo 3"
description = "Back on Earth, the Chief rejoins the fight."
order = 30

[[level]]
map = "005_intro"
name = "Arrival"
game = "halo3"
film = true
description = "The opening film's place. Walk around it. The film does not play."

[[level]]
map = "010_jungle"
name = "Sierra 117"
game = "halo3"
description = "Follow the river through the jungle. Experimental opening."

[[level]]
map = "020_base"
name = "Crow’s Nest"
game = "halo3"
description = "Regroup in the command center. Experimental opening."

[[level]]
map = "030_outskirts"
name = "Tsavo Highway"
game = "halo3"
description = "Head for the highway. Experimental opening."

[[level]]
map = "040_voi"
name = "The Storm"
game = "halo3"
description = "Reach the industrial district. Experimental opening."

[[level]]
map = "050_floodvoi"
name = "Floodgate"
game = "halo3"
description = "Return to the factory district. Experimental opening."

[[level]]
map = "070_waste"
name = "The Ark"
game = "halo3"
description = "Explore the landing zone. Experimental opening."

[[level]]
map = "100_citadel"
name = "The Covenant"
game = "halo3"
description = "Approach the beach. Experimental opening."

[[level]]
map = "110_hc"
name = "Cortana"
game = "halo3"
description = "Enter High Charity. Experimental opening."

[[level]]
map = "120_halo"
name = "Halo"
game = "halo3"
description = "Leave the crash site. Experimental opening."

[[level]]
map = "130_epilogue"
name = "Epilogue"
game = "halo3"
film = true
description = "The closing film's place. Walk around it. The film does not play."
"#;

/// The Halo 1 campaign (`h2 import halo1` writes the levels' maps beside
/// it): the ten levels in play order, with their names and a line each for
/// the level select's description, as Halo 2's levels have. The lines are
/// our own, written for this project, not the game's text. No picture:
/// until the import makes them, each shows its free slot's own.
///
/// A manifest the import wrote before the descriptions existed lacks them;
/// [`CampaignManifest::fill_from`] gives it these at boot.
pub const HALO1: &str = r#"format = 1

[campaign]
key = "halo1"
name = "Halo: Combat Evolved"
description = "An ancient ring, and the secret it was built to keep."
order = 10

[[level]]
map = "a10"
name = "The Pillar of Autumn"
description = "The ship is lost. Reach the lifeboats before the boarders reach you."

[[level]]
map = "a30"
name = "Halo"
description = "A world that curves up into the sky, and survivors scattered across it."

[[level]]
map = "a50"
name = "The Truth and Reconciliation"
description = "The captain is a prisoner on their flagship. Nobody is left behind."

[[level]]
map = "b30"
name = "The Silent Cartographer"
description = "Somewhere under this island lies a map to the ring's heart."

[[level]]
map = "b40"
name = "Assault on the Control Room"
description = "Bridges, canyons and an army between you and the center of it all."

[[level]]
map = "c10"
name = "343 Guilty Spark"
description = "A wrecked dropship in the swamp, and no word from its crew."

[[level]]
map = "c20"
name = "The Library"
description = "The key waits at the end of endless halls. Something hungry fills them."

[[level]]
map = "c40"
name = "Two Betrayals"
description = "Everyone wants the ring now. Make sure nobody gets it."

[[level]]
map = "d20"
name = "Keyes"
description = "One last rescue, deep in a ship gone rotten."

[[level]]
map = "d40"
name = "The Maw"
description = "Light the engines, then outrun the fire you started."
"#;

/// A campaign made of retail Halo 2 levels, so the picker and the second
/// list can be seen before any converted map exists. Install it by
/// writing it as `<data>/campaigns/test/campaign.toml`.
pub const FIXTURE: &str = r#"format = 1

[campaign]
key = "test"
name = "Second Campaign (test)"
description = "Retail Halo 2 levels, listed as a second campaign."
order = 90

[[level]]
map = "03a_oldmombasa"
name = "Outskirts (2)"
picture = "03a_oldmombasa"

[[level]]
map = "05a_deltaapproach"
name = "Delta Halo (2)"
picture = "05a_deltaapproach"

[[level]]
map = "07a_highcharity"
name = "Gravemind (2)"
picture = "07a_highcharity"
"#;

/// A campaign as the game will see it: its ids, and its levels' records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Built {
    pub key: String,
    pub campaign_id: u32,
    /// The manifest's `order`: below [`HALO2_ORDER`] the picker lists the
    /// campaign above Halo 2.
    pub order: Option<i32>,
    pub names: [String; 9],
    pub descriptions: [String; 9],
    pub levels: Vec<BuiltLevel>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltLevel {
    pub map: String,
    pub map_id: u32,
    pub scenario: String,
    pub names: [String; 9],
    pub descriptions: [String; 9],
    /// The retail level whose picture it borrows, by map name.
    pub picture: Option<String>,
    /// What the campaign sets for the level.
    pub setup: Setup,
    /// It holds only a film ([`LevelInfo::film`]).
    pub film: bool,
}

impl Built {
    /// The levels to play through, in order: every one but the films. With
    /// nothing but films installed, those.
    pub fn missions(&self) -> Vec<&BuiltLevel> {
        let played: Vec<_> = self.levels.iter().filter(|l| !l.film).collect();
        if played.is_empty() {
            return self.levels.iter().collect();
        }
        played
    }

    /// The mission that follows the level `map_id`.
    pub fn mission_after(&self, map_id: u32) -> Option<&BuiltLevel> {
        self.levels.iter().find(|l| l.map_id > map_id && !l.film)
    }

    /// The last of the films that come straight after `map_id`: the id to
    /// ask the engine's next level of, so that its answer is a mission.
    pub fn past_films(&self, map_id: u32) -> Option<u32> {
        let after = self.levels.iter().filter(|l| l.map_id > map_id);
        after.take_while(|l| l.film).last().map(|l| l.map_id)
    }
}

/// The settings a campaign gives one of its levels ([`LevelInfo`]), as the
/// game applies them. Empty, the level plays as it would on its own.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Setup {
    /// The difficulty it starts on: an index of [`DIFFICULTIES`], which is
    /// the engine's own number.
    pub difficulty: Option<u16>,
    /// The skulls on for it: indices of `skull_set::KEYS`, rising.
    pub skulls: Vec<usize>,
    /// The most players it seats.
    pub coop: Option<u8>,
    /// The starting location it begins at.
    pub start: Option<u32>,
    /// The trigger volume whose entry ends it.
    pub end: Option<String>,
}

impl Setup {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The settings as one line, the same on every machine with the same
    /// campaign: what two consoles compare before a co-op game.
    pub fn identity(&self) -> String {
        let n = |v: Option<u32>| v.map_or_else(|| "-".to_owned(), |v| v.to_string());
        let skulls: Vec<&str> = self.skulls.iter().filter_map(|&i| crate::skull_set::KEYS.get(i).copied()).collect();
        format!(
            "difficulty={} skulls={} coop={} start={} end={}",
            n(self.difficulty.map(u32::from)),
            skulls.join(","),
            n(self.coop.map(u32::from)),
            n(self.start),
            self.end.as_deref().unwrap_or("-")
        )
    }
}

fn all_languages(s: &str) -> [String; 9] {
    LANGUAGES.map(|_| s.to_owned())
}

impl BuiltLevel {
    /// The map file stem the game opens (the scenario path's last part,
    /// lower case). With the campaign's key it is the level's stable
    /// identity: the same on every machine that has the level, unlike
    /// [`BuiltLevel::map_id`].
    pub fn stem(&self) -> Option<String> {
        let stem = self.scenario.rsplit(['\\', '/']).next()?.to_ascii_lowercase();
        (!stem.is_empty()).then_some(stem)
    }
}

/// The local `(campaign id, map id)` of the level named by its identity
/// (campaign `key`, file `stem`), or `None` when this machine has no such
/// level. The ids depend on which campaigns and levels are installed here
/// ([`build`]), so they are only ever local: a peer sends the identity and
/// each side translates it with this before retail setup.
pub fn local_ids(built: &[Built], key: &str, stem: &str) -> Option<(u32, u32)> {
    built.iter().filter(|b| b.key == key).find_map(|b| {
        b.levels
            .iter()
            .find(|l| l.stem().as_deref() == Some(stem))
            .map(|l| (b.campaign_id, l.map_id))
    })
}

/// Builds `manifests` against the retail lists: campaign ids from one past
/// the largest retail id, in picker order ([`CampaignInfo::order`], then
/// key); map ids `ID_STRIDE * (n + 1) + 1 + level`. A campaign whose key
/// repeats an earlier one's is refused, as is any id a retail record already
/// holds. Two campaigns may list the same map: each gets an id of its own.
/// The ids are local to the machine's installed set: they never go on the
/// wire (see [`local_ids`]).
pub fn build(
    manifests: &[CampaignManifest],
    retail_campaigns: &[u32],
    retail_maps: &[u32],
) -> Result<Vec<Built>, CampaignError> {
    let mut order: Vec<&CampaignManifest> = manifests.iter().collect();
    order.sort_by(|a, b| {
        (a.campaign.order.unwrap_or(0), &a.campaign.key)
            .cmp(&(b.campaign.order.unwrap_or(0), &b.campaign.key))
    });
    let first = retail_campaigns
        .iter()
        .filter(|&&c| c != FREE)
        .max()
        .map_or(1, |m| m + 1);
    let mut keys = BTreeSet::new();
    let mut out = Vec::new();
    for (n, m) in order.into_iter().enumerate() {
        m.validate()?;
        if !keys.insert(m.campaign.key.clone()) {
            return err(format!("campaign {} twice", m.campaign.key));
        }
        let campaign_id = first + n as u32;
        if retail_campaigns.contains(&campaign_id) {
            return err(format!("campaign id {campaign_id} is taken"));
        }
        let base = ID_STRIDE
            .checked_mul(n as u32 + 1)
            .ok_or_else(|| CampaignError("too many campaigns".into()))?;
        let mut levels = Vec::new();
        for (i, l) in m.levels.iter().enumerate() {
            let map_id = base + 1 + i as u32;
            if retail_maps.contains(&map_id) {
                return err(format!("map id {map_id:#x} is taken"));
            }
            levels.push(BuiltLevel {
                map: l.map.clone(),
                map_id,
                scenario: l.scenario_path(),
                names: all_languages(&l.name),
                descriptions: all_languages(l.description.as_deref().unwrap_or("")),
                picture: l.picture.clone(),
                setup: l.setup(),
                film: l.film,
            });
        }
        out.push(Built {
            key: m.campaign.key.clone(),
            campaign_id,
            order: m.campaign.order,
            names: all_languages(&m.campaign.name),
            descriptions: all_languages(m.campaign.description.as_deref().unwrap_or("")),
            levels,
        });
    }
    Ok(out)
}

/// Checks the rules the module docs list over a whole list (retail
/// records and built ones): `(campaign id, map id)` of every used start
/// record.
pub fn check(levels: &[(u32, u32)]) -> Result<(), CampaignError> {
    let mut ids = BTreeSet::new();
    let mut per: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for &(c, m) in levels.iter().filter(|(c, _)| *c != FREE) {
        if !ids.insert(m) {
            return err(format!("map id {m:#x} is used twice"));
        }
        per.entry(c).or_default().push(m);
    }
    for (c, ms) in per {
        if ms.len() > MAX_LEVELS {
            return err(format!("campaign {c} has {} levels", ms.len()));
        }
    }
    Ok(())
}

/// The order and range rules for one built campaign.
pub fn check_built(b: &Built) -> Result<(), CampaignError> {
    if b.levels.len() > MAX_LEVELS {
        return err(format!("{}: {} levels", b.key, b.levels.len()));
    }
    for w in b.levels.windows(2) {
        if w[0].map_id >= w[1].map_id {
            return err(format!("{}: ids do not rise at {}", b.key, w[1].map));
        }
    }
    if let Some(l) = b.levels.iter().find(|l| l.map_id < FIRST_SHOWN_ID) {
        return err(format!("{}: {} has id {:#x}", b.key, l.map, l.map_id));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Records.

/// A start-level record.
pub fn start_record(campaign_id: u32, l: &BuiltLevel) -> [u8; START_LEN] {
    let mut r = [0u8; START_LEN];
    put(&mut r, START_CAMPAIGN, campaign_id);
    put(&mut r, START_MAP, l.map_id);
    r[START_PATH..START_PATH + l.scenario.len()].copy_from_slice(l.scenario.as_bytes());
    r
}

/// A free start-level slot, as the disc's are.
pub fn free_start() -> [u8; START_LEN] {
    let mut r = [0u8; START_LEN];
    put(&mut r, START_CAMPAIGN, FREE);
    put(&mut r, START_MAP, FREE);
    r
}

/// `(campaign id, map id, scenario path)` of a start record.
pub fn read_start(r: &[u8]) -> Option<(u32, u32, String)> {
    let r = r.get(..START_LEN)?;
    let p = &r[START_PATH..START_PATH + PATH_LEN];
    let p = &p[..p.iter().position(|&b| b == 0).unwrap_or(p.len())];
    Some((
        u32_at(r, START_CAMPAIGN),
        u32_at(r, START_MAP),
        String::from_utf8_lossy(p).into_owned(),
    ))
}

/// A level-select campaign record.
pub fn ui_campaign_record(b: &Built) -> Vec<u8> {
    let mut r = vec![0u8; UI_CAMPAIGN_LEN];
    put(&mut r, 0, b.campaign_id);
    texts_into(&mut r, UI_CAMPAIGN_NAMES, NAME_UNITS, &b.names);
    texts_into(
        &mut r,
        UI_CAMPAIGN_DESCRIPTIONS,
        DESCRIPTION_UNITS,
        &b.descriptions,
    );
    r
}

/// A level-select level record, with the picture reference `(group,
/// datum)`.
pub fn ui_level_record(campaign_id: u32, l: &BuiltLevel, picture: [u32; 2]) -> Vec<u8> {
    let mut r = vec![0u8; UI_LEVEL_LEN];
    put(&mut r, UI_LEVEL_CAMPAIGN, campaign_id);
    put(&mut r, UI_LEVEL_MAP, l.map_id);
    put(&mut r, UI_LEVEL_PICTURE, picture[0]);
    put(&mut r, UI_LEVEL_PICTURE + 4, picture[1]);
    texts_into(&mut r, UI_LEVEL_NAMES, NAME_UNITS, &l.names);
    texts_into(
        &mut r,
        UI_LEVEL_DESCRIPTIONS,
        DESCRIPTION_UNITS,
        &l.descriptions,
    );
    r
}

/// `(campaign id, map id, picture, English name)` of a level-select level.
pub fn read_ui_level(r: &[u8]) -> Option<(u32, u32, [u32; 2], String)> {
    let r = r.get(..UI_LEVEL_LEN)?;
    Some((
        u32_at(r, UI_LEVEL_CAMPAIGN),
        u32_at(r, UI_LEVEL_MAP),
        [u32_at(r, UI_LEVEL_PICTURE), u32_at(r, UI_LEVEL_PICTURE + 4)],
        utf16_from(&r[UI_LEVEL_NAMES..UI_LEVEL_NAMES + NAME_UNITS * 2]),
    ))
}

/// `(campaign id, English name)` of a level-select campaign.
pub fn read_ui_campaign(r: &[u8]) -> Option<(u32, String)> {
    let r = r.get(..UI_CAMPAIGN_LEN)?;
    Some((
        u32_at(r, 0),
        utf16_from(&r[UI_CAMPAIGN_NAMES..UI_CAMPAIGN_NAMES + NAME_UNITS * 2]),
    ))
}

fn texts_into(r: &mut [u8], at: usize, units: usize, texts: &[String; 9]) {
    for (i, t) in texts.iter().enumerate() {
        utf16_into(&mut r[at + i * units * 2..][..units * 2], t);
    }
}

fn put(r: &mut [u8], at: usize, v: u32) {
    r[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

/// `text` as UTF-16LE into `field`, cut at a character boundary so a
/// terminating zero always fits.
pub fn utf16_into(field: &mut [u8], text: &str) {
    let room = field.len() / 2 - 1;
    let mut units = Vec::new();
    for c in text.chars() {
        let mut buf = [0u16; 2];
        let enc = c.encode_utf16(&mut buf);
        if units.len() + enc.len() > room {
            break;
        }
        units.extend_from_slice(enc);
    }
    field.fill(0);
    for (i, u) in units.iter().enumerate() {
        field[i * 2..i * 2 + 2].copy_from_slice(&u.to_le_bytes());
    }
}

fn utf16_from(field: &[u8]) -> String {
    let units: Vec<u16> = field
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .take_while(|&u| u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

#[cfg(test)]
mod tests;

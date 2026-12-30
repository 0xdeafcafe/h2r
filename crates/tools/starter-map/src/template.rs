//! The template (`content/new-map/*.yaml`): the ground as a one-bay stage
//! layout, the block-out pieces, and per kind the base, the spawns and
//! what each mode needs. [`Template::parse`] checks everything that needs
//! no map.

use std::collections::{BTreeMap, BTreeSet};

use forge_shapes::{PieceDef, Shape};
use map::scenario_layout::ITEM_GROUPS;
use serde::{Deserialize, Serialize};
use content_kit::stage::{Layout, Player, timing};
use tags::repo::TagKey;

use crate::coverage::Census;
use crate::disc::{Disc, Whole};
use crate::progress;
use crate::{Error, Result};

/// What kind of map New map makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Campaign,
    Multiplayer,
}

impl Kind {
    pub const ALL: [Kind; 2] = [Kind::Campaign, Kind::Multiplayer];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Campaign => "campaign",
            Kind::Multiplayer => "multiplayer",
        }
    }

    /// `campaign` or `multiplayer`, any case.
    pub fn parse(s: &str) -> Result<Kind> {
        Kind::ALL
            .into_iter()
            .find(|k| k.name().eq_ignore_ascii_case(s.trim()))
            .ok_or_else(|| Error::Template(format!("kind {s:?}: campaign or multiplayer")))
    }
}

/// A retail game type a multiplayer map claims to start, by the names
/// `game.load`'s `variant` takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Slayer,
    Ctf,
    Assault,
    Oddball,
    King,
    Juggernaut,
    Territories,
}

impl Mode {
    pub const ALL: [Mode; 7] = [
        Mode::Slayer,
        Mode::Ctf,
        Mode::Assault,
        Mode::Oddball,
        Mode::King,
        Mode::Juggernaut,
        Mode::Territories,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Mode::Slayer => "slayer",
            Mode::Ctf => "ctf",
            Mode::Assault => "assault",
            Mode::Oddball => "oddball",
            Mode::King => "king",
            Mode::Juggernaut => "juggernaut",
            Mode::Territories => "territories",
        }
    }
}

/// A netgame flag, by the built-in label of its type
/// (`forge_doc::labels::builtin_label`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlagKind {
    CtfFlagSpawn,
    CtfFlagReturn,
    AssaultBombSpawn,
    AssaultBombReturn,
    OddballSpawn,
    Territory,
    /// A corner of hill `hill` (0 to 7): three or more make the hill.
    HillCorner,
}

impl FlagKind {
    pub const ALL: [FlagKind; 7] = [
        FlagKind::CtfFlagSpawn,
        FlagKind::CtfFlagReturn,
        FlagKind::AssaultBombSpawn,
        FlagKind::AssaultBombReturn,
        FlagKind::OddballSpawn,
        FlagKind::Territory,
        FlagKind::HillCorner,
    ];

    /// The netgame flag's `type` (`scnr +0x118`, `+0x10`); a hill corner's
    /// is 11 plus its hill.
    pub fn flag_type(self, hill: u8) -> u16 {
        match self {
            FlagKind::CtfFlagSpawn => 0,
            FlagKind::CtfFlagReturn => 1,
            FlagKind::AssaultBombSpawn => 2,
            FlagKind::AssaultBombReturn => 3,
            FlagKind::OddballSpawn => 4,
            FlagKind::Territory => 10,
            FlagKind::HillCorner => 11 + u16::from(hill),
        }
    }

    /// The label text the type reads as.
    pub fn label(self) -> &'static str {
        match self {
            FlagKind::CtfFlagSpawn => "ctf_flag_spawn",
            FlagKind::CtfFlagReturn => "ctf_flag_return",
            FlagKind::AssaultBombSpawn => "assault_bomb_spawn",
            FlagKind::AssaultBombReturn => "assault_bomb_return",
            FlagKind::OddballSpawn => "oddball_spawn",
            FlagKind::Territory => "territory",
            FlagKind::HillCorner => "hill_corner",
        }
    }
}

/// A block-out piece, placed as a crate with its lowest corner at `at`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Piece {
    pub name: String,
    pub shape: Shape,
    /// Block-out units.
    pub size: [u16; 3],
    #[serde(default)]
    pub param: u16,
    /// World units.
    pub at: [f32; 3],
    /// Degrees.
    #[serde(default)]
    pub facing: f32,
}

impl Piece {
    /// The definition: every face drawn with the dev textures.
    pub fn def(&self) -> PieceDef {
        PieceDef::dev(self.shape, self.size, self.param)
    }
}

/// A player starting location.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spawn {
    pub at: [f32; 3],
    #[serde(default)]
    pub facing: f32,
    #[serde(default)]
    pub team: Option<i64>,
}

/// A netgame flag.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Flag {
    pub kind: FlagKind,
    pub at: [f32; 3],
    #[serde(default)]
    pub facing: f32,
    #[serde(default)]
    pub team: Option<i64>,
    /// A hill corner's hill, 0 to 7.
    #[serde(default)]
    pub hill: Option<u8>,
    /// Which game types leave it out, as the scenario says it
    /// (`map::scenario_layout::flag_rules`); none do when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<i64>,
}

impl Flag {
    pub fn flag_type(&self) -> u16 {
        self.kind.flag_type(self.hill.unwrap_or(0))
    }
}

/// A netgame equipment spawner: `tag` is `<group>:<path>`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub tag: String,
    pub at: [f32; 3],
    #[serde(default)]
    pub facing: f32,
    /// Seconds until the spawner puts the object back once it is gone;
    /// the collection's own when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub respawn: Option<i16>,
    /// The game types it is there in, by the scenario's four slots
    /// (`map::scenario_layout::game_types`); all of them when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub games: Option<[i64; 4]>,
}

impl Item {
    /// The group and path `tag` names.
    pub fn key(&self) -> Result<([u8; 4], &str)> {
        let bad = || Error::Template(format!("item {:?}: <group>:<path>", self.tag));
        let (group, path) = self.tag.split_once(':').ok_or_else(bad)?;
        let group: [u8; 4] = group.as_bytes().try_into().map_err(|_| bad())?;
        if path.is_empty() || path.contains('/') {
            return Err(bad());
        }
        if !ITEM_GROUPS.contains(&group) {
            return Err(Error::Template(format!(
                "item {:?}: netgame equipment does not place a {}",
                self.tag,
                String::from_utf8_lossy(&group)
            )));
        }
        Ok((group, path))
    }
}

/// The play volume (`volume` in the YAML): a box in world units the
/// structure's world box reaches (`content_kit::stage::kit::world_box`),
/// for a map whose ground is laid far from its built faces (live terrain
/// patches). Without one the world box is the faces'.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Volume {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

impl Volume {
    /// `[x min, x max, y min, y max, z min, z max]`, as the structure's
    /// world box is written.
    pub fn bounds(&self) -> [f32; 6] {
        [self.min[0], self.max[0], self.min[1], self.max[1], self.min[2], self.max[2]]
    }

    /// Whether `p` is inside the box, its faces included.
    pub fn holds(&self, p: [f32; 3]) -> bool {
        (0..3).all(|a| p[a] >= self.min[a] && p[a] <= self.max[a])
    }

    fn check(&self) -> Result<()> {
        finite("volume: min", &self.min)?;
        finite("volume: max", &self.max)?;
        if let Some(a) = (0..3).find(|&a| self.min[a] >= self.max[a]) {
            return Err(Error::Template(format!(
                "volume: min {} is not under max {} on {}",
                self.min[a],
                self.max[a],
                ['x', 'y', 'z'][a]
            )));
        }
        Ok(())
    }
}

/// A multiplayer map: 16 spawns over two teams, the flags of every mode
/// it claims, a weapon and a vehicle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Multiplayer {
    pub base: String,
    /// Sky path on this base when the structure has no sky of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sky: Option<String>,
    pub biped: String,
    pub scenario: String,
    pub modes: Vec<Mode>,
    pub spawns: Vec<Spawn>,
    pub flags: Vec<Flag>,
    /// Add a starting-equipment entry that leaves the loadout to the variant.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub variant_loadout: bool,
    /// The item collections (`itmc`) of the base a player spawns with in
    /// every game type, by tag path: one roll of each. The game arms no one
    /// on a map with no starting-equipment entry, whatever the game type.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub starts_with: Vec<String>,
    pub items: Vec<Item>,
    /// Tags of the base kept in the map though nothing is placed from
    /// them, each `<group>:<path>` with what it reaches: a vehicle a game
    /// type spawns, a sky. A tag the base lacks stops the build by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keep: Vec<String>,
    /// Ground material roles (`ground.grass`, `cliff.rock`) to the `shad`
    /// of the base each one draws with, by tag path; every one is kept in
    /// the map like `keep`. A role with no entry is one the base has no
    /// shader for.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub roles: BTreeMap<String, String>,
    /// Tags taken from other disc maps after the build, each with what it
    /// reaches that the map lacks, from the tag tree (`<data>/tags`, the
    /// tree `h2 tags extract` makes). A role may draw with an imported
    /// shader; it is then not kept from the base.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub import: Vec<Import>,
}

/// Tags of one donor map, each `<group>:<path>`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Import {
    /// The donor's map name on the disc (`05a_deltaapproach`).
    pub from: String,
    pub tags: Vec<String>,
}

/// The tag `<group>:<path>` names: a group of one to four characters,
/// padded with spaces (`sky:` is `sky `).
pub fn tag_key(what: &str, s: &str) -> Result<TagKey> {
    let bad = || Error::Template(format!("{what} {s:?}: <group>:<path>"));
    let (group, path) = s.split_once(':').ok_or_else(bad)?;
    if group.is_empty() || group.len() > 4 || !group.is_ascii() {
        return Err(bad());
    }
    let mut code = [b' '; 4];
    code[..group.len()].copy_from_slice(group.as_bytes());
    tag_path(what, path)?;
    Ok(TagKey::new(map::FourCC(code), path.to_owned()))
}

/// The item collections one starting-equipment entry holds (`scnr +0x128`,
/// references at `+0x3c + 8k`).
pub const STARTS: usize = 5;

/// A role's name: lower-case words joined by dots (`ground.grass`).
fn role_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 31
        && s.split('.').all(|w| {
            !w.is_empty() && w.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        })
}

impl Multiplayer {
    /// [`Multiplayer::import`] by donor: each donor's map name and the tag
    /// keys it gives, each key once across all donors.
    pub fn imported(&self) -> Result<Vec<(String, Vec<TagKey>)>> {
        let mut seen: Vec<TagKey> = Vec::new();
        let mut out = Vec::new();
        for donor in &self.import {
            if donor.from.trim().is_empty() || donor.tags.is_empty() {
                return Err(Error::Template("multiplayer: import needs a donor map and its tags".into()));
            }
            let mut keys = Vec::new();
            for s in &donor.tags {
                let key = tag_key(&format!("multiplayer: import from {}", donor.from), s)?;
                if seen.contains(&key) {
                    return Err(Error::Template(format!("multiplayer: import names {s:?} twice")));
                }
                seen.push(key.clone());
                keys.push(key);
            }
            out.push((donor.from.clone(), keys));
        }
        Ok(out)
    }

    /// The tags [`Multiplayer::keep`] and [`Multiplayer::roles`] name, the
    /// kept ones first, each once. Not a role's shader that
    /// [`Multiplayer::import`] brings.
    pub fn kept(&self) -> Result<Vec<TagKey>> {
        let mut out: Vec<TagKey> = Vec::new();
        let imported = self.imported()?.into_iter().flat_map(|(_, keys)| keys).collect::<Vec<_>>();
        for s in &self.keep {
            let key = tag_key("multiplayer: keep", s)?;
            if out.contains(&key) {
                return Err(Error::Template(format!("multiplayer: keep names {s:?} twice")));
            }
            out.push(key);
        }
        for (role, path) in &self.roles {
            if !role_name(role) {
                return Err(Error::Template(format!(
                    "multiplayer: role {role:?}: lower-case words joined by dots, at most 31 characters"
                )));
            }
            tag_path(&format!("multiplayer: role {role}"), path)?;
            let key = TagKey::new(map::FourCC(*b"shad"), path.clone());
            if !out.contains(&key) && !imported.contains(&key) {
                out.push(key);
            }
        }
        Ok(out)
    }

    /// The collections of [`Multiplayer::starts_with`].
    pub fn starts(&self) -> Result<Vec<TagKey>> {
        if self.starts_with.len() > STARTS {
            return Err(Error::Template(format!(
                "multiplayer: starts_with names {} collections; a starting-equipment entry holds {STARTS}",
                self.starts_with.len()
            )));
        }
        if self.variant_loadout && !self.starts_with.is_empty() {
            return Err(Error::Template(
                "multiplayer: variant_loadout leaves the start to the game type, so starts_with is not used".into(),
            ));
        }
        let mut out: Vec<TagKey> = Vec::new();
        for path in &self.starts_with {
            tag_path("multiplayer: starts_with", path)?;
            let key = TagKey::new(map::FourCC(*b"itmc"), path.clone());
            if out.contains(&key) {
                return Err(Error::Template(format!("multiplayer: starts_with names {path:?} twice")));
            }
            out.push(key);
        }
        Ok(out)
    }

    /// The `shad` a role draws with, by tag path.
    pub fn role(&self, role: &str) -> Option<&str> {
        self.roles.get(role).map(String::as_str)
    }
}

/// A root block of the base's scenario to empty.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clear {
    /// The `scnr` root offset, as hex (`0x160`).
    pub at: String,
    pub name: String,
}

impl Clear {
    pub fn offset(&self) -> Result<u32> {
        let bad = || Error::Template(format!("clear {}: at {:?} is not a hex offset", self.name, self.at));
        let hex = self.at.strip_prefix("0x").ok_or_else(bad)?;
        let at = u32::from_str_radix(hex, 16).map_err(|_| bad())?;
        // The scenario root is 0x3e0 bytes; a block field is 8 of them.
        if at % 4 != 0 || at + 8 > 0x3e0 {
            return Err(bad());
        }
        Ok(at)
    }
}

/// The campaign map's one squad.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Squad {
    pub name: String,
    /// Actors on every difficulty.
    pub count: i16,
    pub at: [f32; 3],
    #[serde(default)]
    pub facing: f32,
}

/// The campaign map's one zone: its firing positions, one area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Zone {
    pub name: String,
    pub firing_positions: Vec<[f32; 3]>,
}

/// The campaign map's AI.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ai {
    /// The squad's `char` tag, held by the base.
    pub character: String,
    /// Halo 2's AI team.
    pub team: u16,
    pub squad: Squad,
    pub zone: Zone,
}

/// A campaign map: the player's start and a squad that can be placed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Campaign {
    pub base: String,
    pub biped: String,
    pub scenario: String,
    #[serde(default)]
    pub clear: Vec<Clear>,
    pub start: Spawn,
    pub ai: Ai,
}

/// A template as its YAML reads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Template {
    pub name: String,
    pub title: String,
    pub description: String,
    /// A stage layout of one bay (`content_kit::stage::layout`).
    pub ground: serde_yaml_ng::Value,
    /// The level's brushes (`blockout-build`): structure, clip and cut
    /// brushes are the level's structure BSP in place of the ground's floor
    /// (the ground still gives the sun, the sky and the lightmap's lights);
    /// a `piece` brush is a crate like those of `pieces`.
    #[serde(default)]
    pub structure: Option<blockout_build::Document>,
    /// Keep the base's sky and scenery palette, without its placements.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub base_environment: bool,
    /// Crates beside the structure: pieces a Forge session can move.
    #[serde(default)]
    pub pieces: Vec<Piece>,
    /// The play volume, for a map whose ground is laid outside its built
    /// faces; every point the template places is inside it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<Volume>,
    pub multiplayer: Multiplayer,
    pub campaign: Campaign,
    /// The ground a new map has, as a sheet to shape ([`crate::ground`]). A
    /// map with one needs no floor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub land: Option<crate::ground::Land>,
    /// The sky a new map starts under: one of `sky_edit::presets`, which its
    /// package then keeps as its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sky_preset: Option<String>,
    /// The map's own sky ([`crate::sky`]), from its package and not from a
    /// template's file.
    #[serde(skip)]
    pub worn: Option<crate::sky::Dressed>,
    /// The map's own mist ([`crate::fog`]), from its package.
    #[serde(skip)]
    pub fog: Option<content::fog_doc::LevelFog>,
    /// `land` with its materials read ([`Template::prepared`]).
    #[serde(skip)]
    pub laid: Option<crate::ground::Ready>,
    /// The folder of the map's own tags ([`crate::build::Request::space`]).
    #[serde(skip)]
    pub space: Option<String>,
}

/// What both kinds share: the base, the biped and the scenario path.
#[derive(Clone, Copy, Debug)]
pub struct Common<'a> {
    pub base: &'a str,
    pub biped: &'a str,
    pub scenario: &'a str,
    /// The folder the level's own tag goes in, over the path of `scenario`.
    pub space: Option<&'a str>,
}

impl Common<'_> {
    /// The scenario path of a map called `name`. A map with a folder of its
    /// own is in that folder, `halo2\user\<slug>-<id>\<name>`.
    pub fn scenario_path(&self, name: &str) -> String {
        if let Some(space) = self.space {
            return content::package::space::place(space, name);
        }
        self.scenario.replace("{name}", name)
    }
}

/// A stand-in player: the layout's checks do not depend on the size.
const STAND_IN: Player = Player {
    height: 0.7,
    radius: 0.2,
};

fn plain(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 31
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

fn finite(what: &str, v: &[f32]) -> Result<()> {
    if v.iter().all(|x| x.is_finite() && x.abs() < 1.0e4) {
        Ok(())
    } else {
        Err(Error::Template(format!("{what}: not a finite point")))
    }
}

fn tag_path(what: &str, s: &str) -> Result<()> {
    if s.is_empty() || s.contains('/') || s.len() >= 256 {
        return Err(Error::Template(format!("{what} {s:?} is not a tag path")));
    }
    Ok(())
}

/// A 31-character inline name.
fn name31(what: &str, s: &str) -> Result<()> {
    if s.is_empty() || s.len() > 31 || !s.is_ascii() {
        return Err(Error::Template(format!("{what} {s:?}: 1 to 31 ASCII characters")));
    }
    Ok(())
}

/// The sky a template names.
fn preset(name: &str) -> Result<sky_edit::Sky> {
    sky_edit::presets::named(name).ok_or_else(|| {
        let known: Vec<&str> = sky_edit::presets::all().into_iter().map(|(name, _)| name).collect();
        Error::Template(format!("sky_preset {name:?}: one of {}", known.join(", ")))
    })
}

/// The map name a title gives: lower case, a space or a dot an
/// underscore, letters, digits, `_` and `-` only, 1 to 31 of them.
pub fn map_name(title: &str) -> Result<String> {
    let name: String = title
        .trim()
        .chars()
        .map(|c| match c {
            ' ' | '.' => '_',
            c => c.to_ascii_lowercase(),
        })
        .collect();
    if !plain(&name) || !name.as_bytes()[0].is_ascii_alphabetic() {
        return Err(Error::Name(format!(
            "{title:?}: start with a letter; letters, digits, spaces, '_' and '-', at most 31"
        )));
    }
    Ok(name)
}

impl Template {
    /// Parses and checks a template (module docs).
    pub fn parse(yaml: &str) -> Result<Template> {
        let t: Template =
            serde_yaml_ng::from_str(yaml).map_err(|e| Error::Template(e.to_string()))?;
        t.check()?;
        Ok(t)
    }

    /// The template shipped with the repository ([`crate::SOURCE`]).
    pub fn builtin() -> Result<Template> {
        Self::parse(crate::SOURCE)
    }

    /// The ground as the YAML `content_kit::stage::Layout::parse` takes.
    pub fn ground_yaml(&self) -> Result<String> {
        serde_yaml_ng::to_string(&self.ground).map_err(|e| Error::Template(format!("ground: {e}")))
    }

    /// The ground resolved against `player`.
    pub fn layout(&self, player: Player) -> Result<Layout> {
        let layout = Layout::parse(&self.ground_yaml()?, player)?;
        if layout.bays.len() != 1 {
            return Err(Error::Template(format!(
                "ground: {} bays; a new map's floor is one",
                layout.bays.len()
            )));
        }
        Ok(layout)
    }

    /// [`Template::layout`] lit by the structure's `mood`
    /// (`blockout_build::mood`): its sun and fill over the ground's
    /// `lights`. With no mood it is [`Template::layout`] exactly. The map's
    /// own sky ([`Template::worn`]) leads over both, and is on the dome.
    pub fn lit_layout(&self, player: Player) -> Result<Layout> {
        let mut layout = self.layout(player)?;
        if let Some(mood) = self.mood() {
            mood.apply(&mut layout.lights);
        }
        if let Some(worn) = &self.worn {
            worn.light(&mut layout.lights);
            layout.dome = Some(worn.dome.clone());
        }
        Ok(layout)
    }

    /// The structure's mood, when it has one.
    pub fn mood(&self) -> Option<&blockout_build::Mood> {
        self.structure.as_ref().and_then(|d| d.mood.as_ref())
    }

    /// The base's `sky ` the structure's mood names in place of the
    /// stage's dome.
    pub fn sky(&self) -> Option<tags::repo::TagKey> {
        let path = self.mood()?.sky_path()?;
        Some(tags::repo::TagKey::new(map::FourCC(*b"sky "), path.to_owned()))
    }

    /// An authored mood takes priority over the multiplayer base's sky, and
    /// the map's own sky over both.
    pub fn sky_for(&self, kind: Kind) -> Option<TagKey> {
        if self.worn.is_some() {
            return None;
        }
        self.sky().or_else(|| match kind {
            Kind::Multiplayer => self.multiplayer.sky.as_ref().map(|path| {
                TagKey::new(map::FourCC(*b"sky "), path.clone())
            }),
            Kind::Campaign => None,
        })
    }

    pub fn common(&self, kind: Kind) -> Common<'_> {
        match kind {
            Kind::Multiplayer => Common {
                base: &self.multiplayer.base,
                biped: &self.multiplayer.biped,
                scenario: &self.multiplayer.scenario,
                space: self.space.as_deref(),
            },
            Kind::Campaign => Common {
                base: &self.campaign.base,
                biped: &self.campaign.biped,
                scenario: &self.campaign.scenario,
                space: self.space.as_deref(),
            },
        }
    }

    /// Every crate the map places: `pieces`, then the structure's `piece`
    /// brushes (named by their ids, facing by their yaw).
    pub fn crates(&self) -> Vec<Piece> {
        let mut out = self.pieces.clone();
        if let Some(doc) = &self.structure {
            out.extend(blockout_build::build::pieces(doc).into_iter().map(|b| Piece {
                name: b.id.clone(),
                shape: b.shape,
                size: b.size,
                param: b.param,
                at: b.at,
                facing: b.yaw,
            }));
        }
        out
    }

    /// The same template with `doc` as its structure.
    pub fn with_structure(mut self, doc: blockout_build::Document) -> Template {
        self.structure = Some(doc);
        self
    }

    /// The same template under the map's own sky.
    pub fn with_sky(mut self, worn: Option<crate::sky::Dressed>) -> Template {
        self.worn = worn;
        self
    }

    /// The same template with the ground of a package, or with none.
    pub fn with_land(mut self, recipe: Option<crate::ground::Recipe>) -> Template {
        self.land = recipe.map(crate::ground::Land::of);
        self.laid = None;
        self
    }

    /// The template as the package that keeps `sources` (`sources/<map>`)
    /// has changed it: its ground, its sky and its mist are the package's, as
    /// they are now, and not what a new map starts with.
    pub fn of_package(self, sources: &std::path::Path, kind: Kind) -> Result<Template> {
        let mut own = self.with_land(crate::ground::read(sources)?);
        own.sky_preset = None;
        own.fog = crate::fog::read(sources)?;
        let worn = crate::sky::from_package(sources, own.eye(kind))?;
        Ok(own.with_sky(worn))
    }

    /// The template ready to build: the sky it starts under drawn, and the
    /// materials of its ground read from the levels `disc` gives by file
    /// stem. The sky comes back too when it is the template's own.
    pub fn prepared(
        &self,
        kind: Kind,
        disc: &dyn Fn(&str) -> std::result::Result<Vec<u8>, String>,
    ) -> Result<(Template, Option<sky_edit::Sky>)> {
        self.prepared_from(kind, &Whole::new(disc))
    }

    /// [`Self::prepared`] over any disc.
    pub fn prepared_from<D: Disc>(&self, kind: Kind, disc: &D) -> Result<(Template, Option<sky_edit::Sky>)> {
        let mut out = self.clone();
        let sky = self.sky_preset.as_deref().filter(|_| self.worn.is_none()).map(preset).transpose()?;
        if let Some(sky) = &sky {
            timing::starts(progress::SKY);
            let none = crate::sky::Loaded::default();
            let worn = crate::sky::dress(sky, &none, self.eye(kind), crate::sky::ROWS)?;
            out.worn = Some(worn.with_parts(sky, none.files));
        }
        if let (Some(land), None) = (&self.land, &self.laid) {
            out.laid = Some(crate::ground::ready_from(&land.recipe()?, self.common(kind).base, disc)?);
        }
        Ok((out, sky))
    }

    /// The pieces of the map's own sky cut from `disc`, and its clouds, for
    /// the map `name`.
    pub(crate) fn cut_sky(
        &mut self,
        kind: Kind,
        name: &str,
        disc: &impl Disc,
    ) -> Result<()> {
        let scenario = self.common(kind).scenario_path(name);
        let folder = content_kit::stage::kit::Keys::new(&scenario).sky_pieces();
        self.worn.as_mut().map_or(Ok(()), |worn| worn.cut(&folder, disc))
    }

    /// The ground to build, when there is one. One whose materials are not
    /// read is refused.
    pub(crate) fn ground_ready(&self) -> Result<Option<&crate::ground::Ready>> {
        match (&self.land, &self.laid) {
            (Some(_), None) => Err(Error::Ground("its materials are not read yet (Template::prepared)".into())),
            (_, laid) => Ok(laid.as_ref()),
        }
    }

    /// A template's place in the map: its height is over the ground when
    /// there is any, and over the origin plane when there is none.
    pub(crate) fn stood(&self, at: [f32; 3]) -> [f32; 3] {
        self.laid.as_ref().map_or(at, |ground| ground.over(at))
    }

    /// The campaign's AI with every place [`Template::stood`].
    pub(crate) fn stood_ai(&self) -> Ai {
        let mut ai = self.campaign.ai.clone();
        ai.squad.at = self.stood(ai.squad.at);
        for at in &mut ai.zone.firing_positions {
            *at = self.stood(*at);
        }
        ai
    }

    /// The unit way to the sun the map is lit by.
    pub(crate) fn to_sun(&self) -> Result<[f32; 3]> {
        Ok(self.lit_layout(STAND_IN)?.lights.sun.direction())
    }

    /// A player's eye where the first one starts, where a sky's fog is taken.
    pub fn eye(&self, kind: Kind) -> [f32; 3] {
        /// A player's eye over the ground, world units.
        const EYE: f32 = 0.62;
        let first = match kind {
            Kind::Multiplayer => self.multiplayer.spawns.first().map(|s| s.at),
            Kind::Campaign => Some(self.campaign.start.at),
        };
        let [x, y, z] = first.unwrap_or_default();
        [x, y, z + EYE]
    }

    /// The template `name` of [`crate::TEMPLATES`].
    pub fn named(name: &str) -> Result<Template> {
        let (_, yaml) = crate::TEMPLATES
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name.trim()))
            .ok_or_else(|| {
                let names: Vec<&str> = crate::TEMPLATES.iter().map(|(n, _)| *n).collect();
                Error::Template(format!("template {name:?}: one of {}", names.join(", ")))
            })?;
        Self::parse(yaml)
    }

    /// The crates' definitions, once each, in name order.
    pub fn defs(&self) -> Vec<PieceDef> {
        let mut by_name = std::collections::BTreeMap::new();
        for p in &self.crates() {
            let d = p.def();
            by_name.entry(d.name()).or_insert(d);
        }
        by_name.into_values().collect()
    }

    pub(crate) fn check(&self) -> Result<()> {
        if !plain(&self.name) {
            return Err(Error::Template(format!("name {:?} is not a plain name", self.name)));
        }
        if self.title.trim().is_empty() {
            return Err(Error::Template("title is empty".into()));
        }
        self.layout(STAND_IN)?;
        match &self.structure {
            Some(doc) => {
                doc.check().map_err(|e| Error::Template(e.to_string()))?;
                if !doc.has_structure() && self.land.is_none() {
                    return Err(Error::Template(
                        "structure: no structure or clip brush".into(),
                    ));
                }
            }
            None if self.pieces.is_empty() && self.land.is_none() => {
                return Err(Error::Template("no pieces".into()));
            }
            None => {}
        }
        self.sky_preset.as_deref().map(preset).transpose()?;
        let mut names = BTreeSet::new();
        for p in &self.crates() {
            if !names.insert(p.name.as_str()) {
                return Err(Error::Template(format!("two pieces are named {:?}", p.name)));
            }
            p.def()
                .validate()
                .map_err(|e| Error::Template(format!("piece {}: {e}", p.name)))?;
            finite(&format!("piece {}", p.name), &p.at)?;
            finite(&format!("piece {}: facing", p.name), &[p.facing])?;
        }
        for kind in Kind::ALL {
            let c = self.common(kind);
            if !plain(c.base) {
                return Err(Error::Template(format!(
                    "{}: base {:?} is not a map name",
                    kind.name(),
                    c.base
                )));
            }
            tag_path(&format!("{}: biped", kind.name()), c.biped)?;
            if !c.scenario.contains("{name}") {
                return Err(Error::Template(format!(
                    "{}: scenario {:?} does not hold {{name}}",
                    kind.name(),
                    c.scenario
                )));
            }
            tag_path(&format!("{}: scenario", kind.name()), &c.scenario_path("x"))?;
        }
        self.check_multiplayer()?;
        self.check_campaign()?;
        self.check_volume()
    }

    /// The volume is a box, and holds every point the template places.
    fn check_volume(&self) -> Result<()> {
        let Some(v) = &self.volume else {
            return Ok(());
        };
        v.check()?;
        let mp = &self.multiplayer;
        let mut points: Vec<(String, [f32; 3])> = Vec::new();
        points.extend(mp.spawns.iter().enumerate().map(|(i, s)| (format!("multiplayer spawn {i}"), s.at)));
        points.extend(mp.flags.iter().enumerate().map(|(i, f)| (format!("multiplayer flag {i}"), f.at)));
        points.extend(mp.items.iter().enumerate().map(|(i, it)| (format!("multiplayer item {i}"), it.at)));
        points.push(("campaign start".to_owned(), self.campaign.start.at));
        points.push(("campaign squad".to_owned(), self.campaign.ai.squad.at));
        points.extend(self.crates().iter().map(|p| (format!("piece {}", p.name), p.at)));
        match points.iter().find(|(_, p)| !v.holds(*p)) {
            Some((what, p)) => Err(Error::Template(format!("volume: {what} at {p:?} is outside it"))),
            None => Ok(()),
        }
    }

    /// The base's tags kept in a map of `kind` beside what it places
    /// ([`Multiplayer::kept`], [`Multiplayer::starts`]); a campaign map keeps
    /// none.
    pub fn kept(&self, kind: Kind) -> Result<Vec<TagKey>> {
        match kind {
            Kind::Multiplayer => {
                let mut out = self.multiplayer.kept()?;
                for key in self.multiplayer.starts()? {
                    if !out.contains(&key) {
                        out.push(key);
                    }
                }
                Ok(out)
            }
            Kind::Campaign => Ok(Vec::new()),
        }
    }

    fn check_multiplayer(&self) -> Result<()> {
        let mp = &self.multiplayer;
        if let Some(path) = &mp.sky {
            tag_path("multiplayer: sky", path)?;
        }
        if mp.spawns.is_empty() {
            return Err(Error::Template("multiplayer: no spawns".into()));
        }
        for (i, s) in mp.spawns.iter().enumerate() {
            finite(&format!("multiplayer spawn {i}"), &s.at)?;
        }
        for (i, f) in mp.flags.iter().enumerate() {
            finite(&format!("multiplayer flag {i}"), &f.at)?;
            match (f.kind, f.hill) {
                (FlagKind::HillCorner, Some(h)) if h <= 7 => {}
                (FlagKind::HillCorner, _) => {
                    return Err(Error::Template(format!(
                        "multiplayer flag {i}: a hill corner names its hill, 0 to 7"
                    )));
                }
                (_, Some(_)) => {
                    return Err(Error::Template(format!(
                        "multiplayer flag {i}: only a hill corner has a hill"
                    )));
                }
                _ => {}
            }
        }
        for (i, it) in mp.items.iter().enumerate() {
            finite(&format!("multiplayer item {i}"), &it.at)?;
            it.key()?;
        }
        if mp.modes.is_empty() {
            return Err(Error::Template("multiplayer: no modes".into()));
        }
        let modes: BTreeSet<Mode> = mp.modes.iter().copied().collect();
        if modes.len() != mp.modes.len() {
            return Err(Error::Template("multiplayer: a mode is named twice".into()));
        }
        mp.kept()?;
        mp.starts()?;
        Census::of_template(mp)?.covers(&mp.modes).map_err(Error::Template)
    }

    fn check_campaign(&self) -> Result<()> {
        let c = &self.campaign;
        let mut seen = BTreeSet::new();
        for clear in &c.clear {
            let at = clear.offset()?;
            if !seen.insert(at) {
                return Err(Error::Template(format!("campaign: {} is cleared twice", clear.at)));
            }
        }
        finite("campaign start", &c.start.at)?;
        tag_path("campaign: ai.character", &c.ai.character)?;
        name31("campaign: the squad's name", &c.ai.squad.name)?;
        name31("campaign: the zone's name", &c.ai.zone.name)?;
        if !(1..=16).contains(&c.ai.squad.count) {
            return Err(Error::Template(format!(
                "campaign: a squad of {}; 1 to 16",
                c.ai.squad.count
            )));
        }
        finite("campaign squad", &c.ai.squad.at)?;
        let n = c.ai.zone.firing_positions.len();
        if !(1..=32).contains(&n) {
            return Err(Error::Template(format!(
                "campaign: {n} firing positions; 1 to 32"
            )));
        }
        for (i, p) in c.ai.zone.firing_positions.iter().enumerate() {
            finite(&format!("campaign firing position {i}"), p)?;
        }
        Ok(())
    }
}

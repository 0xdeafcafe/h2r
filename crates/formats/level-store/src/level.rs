//! A level's entry, `<store>/<game>/levels/<stem>.toml`: `halo1` for a
//! Halo 1 level (`h2 import halo1`), `halo3` for a Halo 3 one
//! (`h2 import halo3`).

use std::collections::BTreeMap;

use hostfs::PathExt as _;
use map::FourCC;
use serde::{Deserialize, Serialize};
use tags::repo::{Node, TagKey, TagRepo, TagSource as _, Value};

use crate::key::Game;
use crate::Error;

/// Where a map came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SourceKind {
    /// The Xbox disc (cache version 5).
    Disc,
    /// One of Halo PC's own multiplayer levels (`h1_store::sources::PC_LEVELS`), in Custom
    /// Edition's format (`0x261`): official, like the disc's.
    Pc,
    /// A community Custom Edition map (`0x261`).
    CustomEdition,
}

impl SourceKind {
    /// The name written in store files.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Disc => "disc",
            Self::Pc => "pc",
            Self::CustomEdition => "ce",
        }
    }

    /// From [`SourceKind::as_str`].
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "disc" => Some(Self::Disc),
            "pc" => Some(Self::Pc),
            "ce" => Some(Self::CustomEdition),
            _ => None,
        }
    }

    /// A map file in Custom Edition's format (`0x261`): a Halo PC level or
    /// a community map. The disc's keys win over its keys.
    pub fn is_pc_file(self) -> bool {
        matches!(self, Self::Pc | Self::CustomEdition)
    }

    /// An official level (the Xbox disc's or Halo PC's), not the
    /// community's: the map select lists it under Halo: CE, a community
    /// level under Custom Maps.
    pub fn official(self) -> bool {
        matches!(self, Self::Disc | Self::Pc)
    }
}

/// Campaign or multiplayer level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LevelKind {
    /// A campaign level.
    Campaign,
    /// A multiplayer level.
    Multiplayer,
}

/// The file in a level's folder ([`level_dir`]) holding the volumetric
/// cloud layer the import converted from the level's sky: a `sky-clouds`
/// document (`sky_clouds::SkyClouds`), absent when the sky has
/// no cloud layer (docs/games/h1/assets/sky.md, "Clouds").
pub const CLOUDS_FILE: &str = "clouds.yaml";

/// The file in a level's folder ([`level_dir`]) holding the level's world,
/// what the day cycle moves its sun by: a `sky_light::world::SkyWorld` as
/// YAML, written by the import from the level's lore (Halo 1's
/// `h1_convert::sky_world`, Halo 3's `[world]`), absent when the import
/// gives none (the default planet). A store level's image takes no
/// package's `wrld` tag, so this is its world
/// (docs/engine/native-render/lighting/day-night.md, "Other games").
pub const WORLD_FILE: &str = "world.yaml";

/// The folder of level `stem`'s own files (its card, its clouds) under a
/// game's store folder (`<store>/halo1`).
pub fn level_dir(game_dir: &std::path::Path, stem: &str) -> std::path::PathBuf {
    game_dir.join("levels").join(stem)
}

/// The cloud layer file of level `stem` (a stem or a map name) in the store
/// at `root`, in whichever game's folder holds its entry; `None` when the
/// store has no such level. The file itself may be absent.
pub fn clouds_path(root: &std::path::Path, stem: &str) -> Option<std::path::PathBuf> {
    level_file(root, stem, CLOUDS_FILE)
}

/// The world file ([`WORLD_FILE`]) of level `stem`, as [`clouds_path`].
pub fn world_path(root: &std::path::Path, stem: &str) -> Option<std::path::PathBuf> {
    level_file(root, stem, WORLD_FILE)
}

/// The file `file` in the folder of level `stem` (a stem or a map name).
fn level_file(root: &std::path::Path, stem: &str, file: &str) -> Option<std::path::PathBuf> {
    let (game, entry) = LevelEntry::find(root, stem).ok().flatten().or_else(|| {
        // A map name that is the scenario's basename and not the stem.
        Game::all().into_iter().find_map(|g| {
            LevelEntry::list_in(g, root)
                .into_iter()
                .find(|e| e.scenario.path.rsplit('\\').next().is_some_and(|b| b.eq_ignore_ascii_case(stem)))
                .map(|e| (g, e))
        })
    })?;
    Some(level_dir(&root.join(game.dir()), &entry.stem).join(file))
}

/// The level's picture its own game's menu shows, as the import took it from
/// the game's files (Halo 1's `ui.map` menu bitmaps, `h1_convert::ui::menu_preview`):
/// the picture every list shows first (docs/games/h1/level-cards.md).
pub const MENU_PICTURE: &str = "menu.png";

/// The level's picture in its folder ([`level_dir`]), best first: the game's
/// own menu picture ([`MENU_PICTURE`]), a rendered card or a user's picture
/// (`preview.png`, Halo 1's rendered cards, `workspace::card::destinations`),
/// or the JPEG a Halo 3 disc keeps. The map list reads the first that exists.
pub const PREVIEW_FILES: [&str; 3] = [MENU_PICTURE, "preview.png", "preview.jpg"];

/// A campaign insertion described by the level. Neither the slot nor
/// the preload zone specifies a spawn or a script progression index.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RallyPoint {
    /// Source selection slot, including gaps for disabled entries.
    pub ordinal: u8,
    /// Initial zone selected before the insertion script runs.
    pub initial_zone: u16,
    /// Localized label by menu language.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub names: BTreeMap<String, String>,
    /// Localized description by menu language.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub descriptions: BTreeMap<String, String>,
}

/// What a game's own data says of a level for its menus
/// (docs/games/h1/asset-store.md, "Map names"): the import fills what
/// the game has, and the map list uses it in place of the stem.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LevelInfo {
    /// The display name by language code (`en`, `ja`, `de`, `fr`, `es`,
    /// `it`, `ko`, `zh`, `pt`: `content::manifest::LANGUAGES`).
    pub names: BTreeMap<String, String>,
    /// The description by language code.
    pub descriptions: BTreeMap<String, String>,
    /// The most teams each game type takes, indexed by Halo 2's game
    /// engine number (the map list's 16 bytes); empty when the import has
    /// no scenario to read them from.
    pub teams: Vec<u8>,
    /// Optional starts after mission start, in source order.
    pub rally_points: Vec<RallyPoint>,
}

impl LevelInfo {
    /// Whether the entry says nothing: the list shows the stem.
    pub fn is_empty(&self) -> bool {
        self.names.is_empty() && self.descriptions.is_empty() && self.teams.is_empty() && self.rally_points.is_empty()
    }
}

/// The picture of level `stem` in the game's store folder `game_dir`: the
/// first of [`PREVIEW_FILES`] that is a file, `None` when the level has none.
pub fn preview_path(game_dir: &std::path::Path, stem: &str) -> Option<std::path::PathBuf> {
    let dir = level_dir(game_dir, stem);
    PREVIEW_FILES.iter().map(|f| dir.join(f)).find(|p| p.fs_is_file())
}

/// One level the store holds: what the build on load starts from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LevelEntry {
    /// The map's stem, lower case.
    pub stem: String,
    /// Campaign or multiplayer.
    pub kind: LevelKind,
    /// The source the level was imported from.
    pub source: SourceKind,
    /// The level's native sandbox (the sandbox table's id).
    pub sandbox: String,
    /// The scenario's key.
    pub scenario: TagKey,
    /// Keys this level reads from a variant file instead of the main file,
    /// with the variant's name.
    pub variants: BTreeMap<TagKey, String>,
    /// The level's own name, description and team counts, for the map list.
    pub info: LevelInfo,
}

#[derive(Serialize, Deserialize)]
struct InfoFile {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    names: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    descriptions: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    teams: Vec<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    rally_points: Vec<RallyPoint>,
}

#[derive(Serialize, Deserialize)]
struct File {
    stem: String,
    kind: LevelKind,
    source: String,
    sandbox: String,
    scenario: String,
    #[serde(default)]
    variants: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    info: Option<InfoFile>,
}

pub use tags::repo::store::group_ext as group_text;

/// Read a group as written by [`group_text`].
pub fn parse_group(s: &str) -> Option<FourCC> {
    match s.len() {
        4 if s.is_ascii() => Some(FourCC(s.as_bytes().try_into().ok()?)),
        8 => u32::from_str_radix(s, 16).ok().map(FourCC::from_u32),
        _ => None,
    }
}

fn key_text(k: &TagKey) -> String {
    format!("{}:{}", group_text(k.group), k.path)
}

fn parse_key(s: &str) -> Option<TagKey> {
    let (g, p) = s.split_once(':')?;
    Some(TagKey::new(parse_group(g)?, p))
}

/// The scenario's structure BSP block, its elements and where one names its
/// `sbsp` (the datum of the reference).
const STRUCTURES: (u32, u32, u32) = (0x210, 0x44, 0x14);

impl LevelEntry {
    /// The level's structure BSPs in the scenario's order, read out of the
    /// scenario's tag alone: the level is not built. One the scenario names no
    /// tag for is `None`.
    pub fn structures(&self, root: &std::path::Path) -> Result<Vec<Option<TagKey>>, Error> {
        let corrupt = |why: String| Error::Corrupt {
            file: key_text(&self.scenario),
            why,
        };
        let mut repo = TagRepo::open(root).map_err(|e| corrupt(e.to_string()))?;
        let read = crate::View::new(&mut repo, &self.variants).read(&self.scenario);
        let tag = read.map_err(|e| corrupt(e.to_string()))?;
        let tag = tag.ok_or_else(|| corrupt("the store does not hold it".into()))?;
        let tree = tag.tree().ok_or_else(|| corrupt("it is another tag's".into()))?;
        let (block, size, named) = STRUCTURES;
        let field = |node: &Node, at: u32| node.fields.iter().find(|(o, _)| *o == at).map(|(_, v)| v.clone());
        let Some(Value::Block(child)) = tree.nodes.first().and_then(|root| field(root, block)) else {
            return Ok(Vec::new());
        };
        let child = tree.nodes.get(child as usize).filter(|n| n.size == size);
        let child = child.ok_or_else(|| corrupt("its structure BSPs do not read".into()))?;
        let bsp = |i: u32| match field(child, i * size + named) {
            Some(Value::Ref(key)) => Some(key),
            _ => None,
        };
        Ok((0..child.count).map(bsp).collect())
    }

    /// The entry of level `stem` in the store at `root`, in any game's
    /// folder ([`Game::all()`] order), read with nothing opened or created;
    /// `None` when the store has no such level.
    pub fn read(root: &std::path::Path, stem: &str) -> Result<Option<Self>, Error> {
        Ok(Self::find(root, stem)?.map(|(_, e)| e))
    }

    /// [`LevelEntry::read`] with the game whose folder holds the entry.
    pub fn find(root: &std::path::Path, stem: &str) -> Result<Option<(Game, Self)>, Error> {
        // `halo1/beavercreek` names the folder: a stem two games hold is
        // then that game's, not the first's.
        if let Some((game, bare)) = crate::key::split_qualified(stem) {
            return Ok(Self::read_in(game, root, bare)?.map(|e| (game, e)));
        }
        for game in Game::all() {
            if let Some(e) = Self::read_in(game, root, stem)? {
                return Ok(Some((game, e)));
            }
        }
        // A level's map name carries its game (`halo3_zanzibar`,
        // `halo1_a30`, `Game::map_name`).
        if let Some((game, bare)) = crate::key::split_map_name(stem)
            && let Some(e) = Self::read_in(game, root, bare)?
        {
            return Ok(Some((game, e)));
        }
        Ok(None)
    }

    /// [`LevelEntry::read`] of `game`'s store folder.
    pub fn read_in(game: Game, root: &std::path::Path, stem: &str) -> Result<Option<Self>, Error> {
        let file = root.join(game.dir()).join("levels").join(format!("{stem}.toml"));
        match hostfs::read_to_string(&file) {
            Ok(text) => Self::from_toml(&file.display().to_string(), &text).map(Some),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(Error::Corrupt {
                file: file.display().to_string(),
                why: e.to_string(),
            }),
        }
    }

    /// Every level entry of the store at `root` that reads, in every game's
    /// folder, by stem, with nothing opened or created: what the game lists
    /// as levels. An entry that does not read is left out, and a stem two
    /// games hold is the first's ([`Game::all()`]).
    pub fn list(root: &std::path::Path) -> Vec<Self> {
        let mut out: Vec<_> = Game::all().into_iter().flat_map(|g| Self::list_in(g, root)).collect();
        // Stable sort keeps the first game's entry when two stems match.
        out.sort_by(|a, b| a.stem.cmp(&b.stem));
        out.dedup_by(|a, b| a.stem == b.stem);
        out
    }

    /// [`LevelEntry::list`] of `game`'s store folder.
    pub fn list_in(game: Game, root: &std::path::Path) -> Vec<Self> {
        Self::list_folder(&root.join(game.dir()).join("levels"))
    }

    /// Every entry of `folder` that reads, by stem.
    pub(crate) fn list_folder(folder: &std::path::Path) -> Vec<Self> {
        let Ok(dir) = hostfs::read_dir(folder) else {
            return Vec::new();
        };
        let mut out: Vec<Self> = dir
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                name.strip_suffix(".toml")?;
                let file = folder.join(&name);
                let text = hostfs::read_to_string(&file).ok()?;
                Self::from_toml(&file.display().to_string(), &text).ok()
            })
            .collect();
        out.sort_by(|a, b| a.stem.cmp(&b.stem));
        out
    }

    /// The canonical entry used on disk and in the store revision.
    pub fn to_toml(&self) -> String {
        let f = File {
            stem: self.stem.clone(),
            kind: self.kind,
            source: self.source.as_str().into(),
            sandbox: self.sandbox.clone(),
            scenario: key_text(&self.scenario),
            variants: self
                .variants
                .iter()
                .map(|(k, v)| (key_text(k), v.clone()))
                .collect(),
            info: (!self.info.is_empty()).then(|| InfoFile {
                names: self.info.names.clone(),
                descriptions: self.info.descriptions.clone(),
                teams: self.info.teams.clone(),
                rally_points: self.info.rally_points.clone(),
            }),
        };
        toml::to_string(&f).expect("a level entry serializes")
    }

    /// Read one level entry, naming its file in any error.
    pub fn from_toml(file: &str, text: &str) -> Result<Self, Error> {
        let corrupt = |why: String| Error::Corrupt {
            file: file.into(),
            why,
        };
        let f: File = toml::from_str(text).map_err(|e| corrupt(e.to_string()))?;
        let scenario = parse_key(&f.scenario)
            .ok_or_else(|| corrupt(format!("bad scenario key {:?}", f.scenario)))?;
        let source = SourceKind::parse(&f.source)
            .ok_or_else(|| corrupt(format!("bad source {:?}", f.source)))?;
        let mut variants = BTreeMap::new();
        for (k, v) in f.variants {
            let key = parse_key(&k).ok_or_else(|| corrupt(format!("bad variant key {k:?}")))?;
            variants.insert(key, v);
        }
        Ok(LevelEntry {
            stem: f.stem,
            kind: f.kind,
            source,
            sandbox: f.sandbox,
            scenario,
            variants,
            info: f
                .info
                .map(|i| LevelInfo {
                    names: i.names,
                    descriptions: i.descriptions,
                    teams: i.teams,
                    rally_points: i.rally_points,
                })
                .unwrap_or_default(),
        })
    }
}

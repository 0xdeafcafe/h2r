//! `package.toml`: the manifest of a package.
use std::path::Path;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::space::{place, split_made, valid_space};

/// The manifest format this build reads.
pub const PACKAGE_FORMAT: u32 = 1;
/// The manifest's file name inside a package directory.
pub const MANIFEST_FILE: &str = "package.toml";
/// The longest package id.
pub const MAX_ID: usize = 64;

/// A package manifest. Unknown keys are refused at every level.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub package: Package,
    /// Who made it: display data, outside the [`PackageId`](super::PackageId).
    #[serde(default)]
    pub credit: Credit,
    /// The `[[item]]` tables, in order. Later items win over earlier ones.
    #[serde(default, rename = "item")]
    pub items: Vec<Item>,
}

/// The `[package]` table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Package {
    pub format: u32,
    /// Lowercase letters, digits and `-`; unique in a set.
    pub id: String,
    /// Display only.
    pub name: String,
    /// Display only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// A preview image in the package. Display only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// Packages that must be in the set and load first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<String>,
    /// Packages that load first when they are present; order only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<String>,
    /// Game features the content needs (`pogo`, ...).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<String>,
    /// It holds what was built from the player's own disc, so it stays on
    /// their devices ([`crate::disc_mark`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub built_from_disc: bool,
    /// The folder its own new tags are in ([`super::space`]). Made with the
    /// package; a new name leaves it as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<String>,
    /// The spaces of the packages it was given made tags of: a tag that moves
    /// here keeps its path, as levels and other tags name it by that.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holds: Vec<String>,
}

/// The `[credit]` table: the original authors, as the release credits them.
/// Display data. (`live_proto::maps::Credit` is the same shape; live-proto
/// depends on this crate, so this one cannot name it.)
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Credit {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub authors: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub released: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

/// One `[[item]]`: a source and the builder that turns it into content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub kind: Kind,
    /// A file in the package. Every kind but `kit` names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Additional files the builder reads alongside its source.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<String>,
    /// The tag path the item adds, for the kinds that add one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// Where it is added. Omitted is `all`.
    #[serde(default)]
    pub maps: Maps,
    /// `replaces = "<hex>"`: the asset hash of the asset this item overrides
    /// whole. `tag` then names an asset the map has, not a free path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaces: Option<String>,
    /// `was = "<hex>"`, on a `tag-delta` item: the asset hash of the base
    /// its patch was made on. On a `bitmap` item with `like`: the asset
    /// hash of the bitmap its picture was painted over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<String>,
    /// `like = 3`, on a `bitmap-images` item: the retail image of its
    /// bitmap that the appended images are shaped like (format and size).
    /// Omitted is image 0. On a `bitmap` item: the image of the map's own
    /// bitmap at `tag` that the picture takes the place of. Omitted, the
    /// item adds the bitmap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub like: Option<u32>,
    /// `preset = "<game type>/<preset name>"`, on a `variant` or `rules`
    /// item in place of a source: a preset of a game type a `rules` item of
    /// the set holds, named by that file's stem and the preset's name
    /// (`slayer/SWAT`; docs/formats/rules/rules-presets.md, "Preset
    /// references"). A `variant` item's is a list entry; a `rules` item's
    /// is one a playlist entry may name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
}

impl Item {
    /// The files of the package it is made from: its source, then its inputs.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.source
            .as_deref()
            .into_iter()
            .chain(self.inputs.iter().map(String::as_str))
    }

    /// Whether it adds the tag it names, by the manifest alone. (A sound may
    /// still say in its settings that it is heard in place of the game's, and
    /// a tag that it is brought from another level.)
    pub fn adds_tag(&self) -> bool {
        matches!(self.kind, Kind::Tag | Kind::Model | Kind::Bitmap | Kind::Sound) && self.replaces.is_none() && self.like.is_none()
    }

    /// Whether a `replaces` on an item of this kind means anything: the
    /// kinds that make an asset of their own from an authored source. (A
    /// builder may still refuse it: `workspace::overrides_whole`.)
    pub(super) fn may_replace(kind: Kind) -> bool {
        matches!(
            kind,
            Kind::Tag | Kind::Model | Kind::Bitmap | Kind::Sound | Kind::Animation
        )
    }
}

/// The builder an item names: the closed list of "Contents".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Tag,
    Edits,
    Model,
    Bitmap,
    /// Images appended to a retail bitmap, one per PNG in `inputs`
    /// (docs/extensions/game/adding-ui.md, "Art for a new screen").
    BitmapImages,
    Animation,
    Sound,
    Screens,
    ScreenEdits,
    /// A list skin of ours: a copy of the map's skin with its scroll
    /// arrows moved (docs/extensions/game/adding-ui.md, "Scroll arrows").
    Skin,
    /// Setting pages: `sily` definitions and `goof` pages
    /// (docs/extensions/game/adding-ui.md, "Add a setting row").
    Settings,
    Hud,
    Strings,
    Rules,
    Variant,
    Playlist,
    /// A Forge map variant: a `.h2mapvariant` document the game lists
    /// with the ones a player saved (docs/extensions/forge/forge-map-variants.md).
    MapVariant,
    Map,
    MapPatch,
    Convert,
    Data,
    Kit,
    TagDelta,
    /// A UI primitive: a widget or screen of base ops and data points,
    /// one YAML file per item (docs/engine/ui-prim/ui-primitives.md, "How to add a
    /// UI primitive").
    Primitives,
    /// How the right hand holds one weapon in VR: a `vr-grip` YAML, one
    /// weapon per item (docs/extensions/game/vr-head-look.md, "Editing the
    /// grip live"). Changes no map; the game reads the doc.
    VrGrip,
    /// The numbers that tune the VR session: a `vr-tuning` YAML, one per
    /// package (docs/extensions/game/vr-head-look.md, "Tuning is content").
    /// Changes no map; the game reads the doc, and nothing the simulation
    /// reads is in it.
    VrTuning,
    /// A map's sky light and atmosphere dials: a `sky-light` YAML, scoped
    /// to the maps it names (docs/engine/native-render/lighting/dynamic-live-gi.md,
    /// "Sky light"). Changes no map; the game reads the doc.
    SkyLight,
    /// Per-material look dials: a `material-look` YAML naming shader tags
    /// by path glob and how much more specular, reflective or glowing they
    /// draw under Lighting Dynamic, scoped to the maps it
    /// names (docs/engine/native-render/material-look.md). Changes no map;
    /// the game reads the doc.
    MaterialLook,
    /// A material of our own: a shader graph
    /// (`materials/<name>.h2shader`, docs/tools/shader-edit/shader-documents.md)
    /// that Studio's Material screen edits. Changes no map.
    Material,
    /// A game's sandbox table: a `sandbox` YAML of roles and the full tag
    /// paths that fill them (docs/games/h1/asset-store.md, "The sandbox
    /// table"). Changes no map; the level build reads the set's tables.
    Sandbox,
    /// A level's menu picture camera: a `card` YAML, one level per item
    /// (docs/games/h1/level-cards.md). Changes no map; `h2 h1 cards`
    /// renders the level from it.
    Card,
    /// A BSP's lightmap recipe: a `lightmap` YAML
    /// (`lightmaps/<name>.lightmap.yaml`, `level_packs::lightmap_recipe`),
    /// scoped to the maps it names (docs/engine/native-render/lighting/gpu-lightmaps.md,
    /// "Install"). Changes no map; the bake and the game's loader read it.
    /// The recipe travels; the bundles it bakes never do.
    Lightmap,
    /// A level's placed water: a `water` YAML of surfaces (a rectangle, a
    /// height and a look), scoped to the maps it names
    /// (`level_packs::water_authored`, docs/engine/native-render/water.md,
    /// "Placed water"). Changes no map; the game's loader adds the
    /// surfaces to the level's water.
    Water,
    /// A 3D sky preset: a `sky-preset` YAML (`tags/<name>.skyp.yaml`, the
    /// `sky\preset` of the `content/sky` package) of bodies, layers,
    /// atmosphere and world, scoped to the maps whose own sky it is
    /// (docs/engine/native-render/notes/2026-12-07-3d-sky.md, "Presets").
    /// Changes no map; the game reads the doc.
    SkyPreset,
    /// A cinematic Studio authors: a `cinematic` YAML
    /// (`cinematics/<map>/<script>.cine.yaml`, `workspace::cinematic`) of
    /// camera points, cutscene flags, titles and shots, scoped to its map
    /// (docs/apps/studio/cinematics.md, "Package cinematics"). The build
    /// puts it in that map's scenario ("In a built map").
    Cinematic,
    /// A level's changed placements: a level document
    /// (`levels/<map>.level.toml`, [`crate::level_doc`]) of rows added,
    /// moved, set and taken off, scoped to its map
    /// (docs/tools/scenario-edit/level-document.md). The build writes them
    /// into the map's scenario.
    Level,
    /// The plants laid in a level: a plants document
    /// (`levels/<map>.plants.toml`, [`crate::plants_doc`]), scoped to its
    /// map (docs/tools/scenario-edit/plants-document.md). The build writes
    /// them into the BSPs' decorator caches.
    Plants,
    /// A level's own air and the mist over it: a fog document
    /// (`levels/<map>.fog.toml`, [`crate::fog_doc`]), scoped to its map
    /// (docs/tools/scenario-edit/fog-document.md). The build writes them in
    /// the map's skies, and in its BSPs as the game's planar fog.
    Fog,
    /// A level's flocks: a creatures document
    /// (`levels/<map>.creatures.toml`, [`crate::creatures_doc`]), scoped to
    /// its map (docs/tools/scenario-edit/creatures-document.md). The build
    /// writes them into the map's scenario.
    Creatures,
    /// How a level's own pictures are recoloured: a colours document
    /// (`levels/<map>.colours.toml`, `workspace::colours`), scoped to its
    /// map (docs/tools/workspace/level-colours.md). The build gives the map
    /// recoloured copies of them.
    Colours,
    /// A level's sky (`sky_edit::Sky`, JSON) in place of the one it has: its
    /// pieces and its paint as the model of its `sky ` tag
    /// (docs/apps/studio/design/skybox.md). `inputs` are the pictures and
    /// the meshes the document names, and `tag` the sky to change where the
    /// level has more than one.
    Skybox,
    /// Where buttons of the game's own menus go: a `links.yaml`
    /// (docs/extensions/game/ui-game-buttons.md). Changes no map; the game
    /// reads it as it boots.
    Links,
}

/// Who needs an item: the builder's choice, not the author's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemScope {
    /// Changes what the simulation reads; every peer needs it.
    Sim,
    /// Changes only what one player sees and hears.
    Client,
    /// Read by the server.
    Live,
    /// Whatever the named feature or kit says.
    PerFeature,
}

impl Kind {
    pub fn scope(self) -> ItemScope {
        use Kind::*;
        match self {
            Tag | Edits | Model | Animation | Rules | Variant | MapVariant | Map | MapPatch
            | Convert | TagDelta | Sandbox | Cinematic | Level | Fog | Creatures => ItemScope::Sim,
            // Nothing in the simulation reads a plant, or a colour.
            Plants | Colours => ItemScope::Client,
            Bitmap | BitmapImages | Sound | Screens | ScreenEdits | Skin | Settings | Hud | Strings | Primitives | VrGrip | VrTuning | SkyLight | MaterialLook | Material | Card | Lightmap | Water | SkyPreset | Skybox | Links => ItemScope::Client,
            Playlist => ItemScope::Live,
            Data | Kit => ItemScope::PerFeature,
        }
    }
}

/// A `maps` value: a scope word or a list of map names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Maps {
    Scope(MapScope),
    Names(Vec<String>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapScope {
    Multiplayer,
    Campaign,
    Mainmenu,
    Shared,
    All,
}

impl MapScope {
    pub fn word(self) -> &'static str {
        match self {
            Self::Multiplayer => "multiplayer",
            Self::Campaign => "campaign",
            Self::Mainmenu => "mainmenu",
            Self::Shared => "shared",
            Self::All => "all",
        }
    }
    fn parse(s: &str) -> Option<Self> {
        [
            Self::Multiplayer,
            Self::Campaign,
            Self::Mainmenu,
            Self::Shared,
            Self::All,
        ]
        .into_iter()
        .find(|m| m.word() == s)
    }
}

/// The key of a level, one for every way its name is written: `ascension`
/// for `maps/Ascension.map` or `halo2/ascension`. A level of another game
/// carries its game, `halo3_zanzibar` for `halo3/zanzibar` or
/// `halo3_zanzibar.map`, so it is never the level of Halo 2 that has the same
/// name (docs/formats/content/package-paths.md, "Levels").
pub fn level_key(map: &str) -> String {
    let map = map.trim().to_ascii_lowercase();
    let mut parts = map.rsplit(['/', '\\']);
    let file = parts.next().unwrap_or_default();
    let name = file.strip_suffix(".map").unwrap_or(file);
    let folder = parts.next().filter(|folder| other_game(folder));
    match folder {
        Some(game) if !name.is_empty() && level_name(name) == name => format!("{game}_{name}"),
        _ => name.to_owned(),
    }
}

/// A level's name in its own game: `zanzibar` of the key `halo3_zanzibar`.
fn level_name(key: &str) -> &str {
    match key.split_once('_') {
        Some((game, name)) if other_game(game) && !name.is_empty() => name,
        _ => key,
    }
}

/// Whether `word` names a game other than Halo 2.
fn other_game(word: &str) -> bool {
    word != super::space::GAME && super::space::GAMES.contains(&word)
}

/// A map's name without its folder, for a sky route, which names the game
/// apart.
fn bare_map(map: &str) -> String {
    let file = map.rsplit(['/', '\\']).next().unwrap_or(map);
    file.strip_suffix(".map").unwrap_or(file).to_ascii_lowercase()
}

/// The games a `sky-preset` route can name: `h1`, `h2`, `h3`.
pub const SKY_GAMES: [&str; 3] = ["h1", "h2", "h3"];

/// One entry of a `sky-preset` item's `maps`: a map by game and sky slot,
/// `[game:]map[#slot[,slot]...]` (`h2:03b_newmombasa#4`, `h1:beavercreek`,
/// `07a_highcharity#10,15`). The game is `h1`, `h2` or `h3`; the slot is the
/// scenario's sky index (an element of its `skies` block, which a cluster's
/// `sky_index` names). A bare map name (`coagulation`) is every game and
/// every slot. The entries of every other item kind are a [`level_key`] each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkyRoute {
    pub game: Option<String>,
    /// The bare map name, lower case.
    pub map: String,
    /// Empty: every sky of the map.
    pub slots: Vec<u32>,
}

impl SkyRoute {
    /// The route `entry` writes, or `None` when it is not one.
    pub fn parse(entry: &str) -> Option<Self> {
        let (game, rest) = match entry.split_once(':') {
            Some((g, rest)) => {
                let g = g.to_ascii_lowercase();
                if !SKY_GAMES.contains(&g.as_str()) {
                    return None;
                }
                (Some(g), rest)
            }
            None => (None, entry),
        };
        let (map, slots) = match rest.split_once('#') {
            Some((m, slots)) => {
                let parsed: Option<Vec<u32>> = slots.split(',').map(|n| n.parse().ok()).collect();
                (m, parsed?)
            }
            None => (rest, Vec::new()),
        };
        map_name_ok(map).then(|| Self { game, map: bare_map(map), slots })
    }

    /// Whether this route takes the map `map` (a bare name) of `game` at sky
    /// `slot`. An unknown game or slot (`None`: the caller does not know it
    /// yet) is not refused; a known one must be named when the route names
    /// one.
    pub fn takes(&self, game: Option<&str>, map: &str, slot: Option<u32>) -> bool {
        self.map == bare_map(map)
            && match (self.game.as_deref(), game) {
                (Some(want), Some(have)) => want.eq_ignore_ascii_case(have),
                _ => true,
            }
            && match (self.slots.is_empty(), slot) {
                (true, _) | (false, None) => true,
                (false, Some(have)) => self.slots.contains(&have),
            }
    }
}

impl Maps {
    /// Whether these `maps` take the level `map`: a scope word by the
    /// level's kind (campaign levels start with their number), a list by its
    /// [`level_key`], so `zanzibar` is Halo 2's alone and `halo3_zanzibar`
    /// Halo 3's.
    pub fn takes(&self, map: &str) -> bool {
        let map = level_key(map);
        match self {
            Self::Scope(MapScope::All) => true,
            Self::Scope(s) => *s == MapScope::of(level_name(&map)),
            Self::Names(names) => names
                .iter()
                .any(|n| level_key(n) == map),
        }
    }
}

impl MapScope {
    /// The scope word a bare map name falls under.
    pub fn of(map: &str) -> Self {
        match map {
            "mainmenu" => Self::Mainmenu,
            "shared" | "single_player_shared" => Self::Shared,
            m if m.starts_with(|c: char| c.is_ascii_digit()) => Self::Campaign,
            _ => Self::Multiplayer,
        }
    }
}

impl Default for Maps {
    fn default() -> Self {
        Self::Scope(MapScope::All)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum MapsRaw {
    One(String),
    Many(Vec<String>),
}

impl Serialize for Maps {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let raw = match self {
            Self::Scope(m) => MapsRaw::One(m.word().to_owned()),
            Self::Names(n) => MapsRaw::Many(n.clone()),
        };
        raw.serialize(s)
    }
}

impl<'de> Deserialize<'de> for Maps {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match MapsRaw::deserialize(d)? {
            MapsRaw::One(w) => MapScope::parse(&w).map(Self::Scope).ok_or_else(|| {
                serde::de::Error::custom(format!(
                    "maps {w:?} is not multiplayer, campaign, mainmenu, shared, all or a list of map names"
                ))
            }),
            MapsRaw::Many(n) => Ok(Self::Names(n)),
        }
    }
}

/// Why a manifest is refused. Each names what is wrong.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ManifestError {
    /// Bad TOML, an unknown key (named in the text) or a wrong type.
    #[error("package.toml: {0}")]
    Toml(String),
    #[error("package format {0} is not supported (this build reads {PACKAGE_FORMAT})")]
    Format(u32),
    #[error("package id {0:?} is not lowercase letters, digits and '-' (1 to {MAX_ID})")]
    Id(String),
    #[error("package name is empty")]
    EmptyName,
    #[error("package {package:?}: {space:?} is not the folder of a package's own tags (a name, '-' and 8 hex digits)")]
    Space { package: String, space: String },
    #[error("package {package:?}: {field} names {name:?}, which is not a package id")]
    BadReference {
        package: String,
        field: &'static str,
        name: String,
    },
    #[error("package {package:?}: {field} names {name:?} twice")]
    DuplicateReference {
        package: String,
        field: &'static str,
        name: String,
    },
    #[error("package {0:?} names itself in requires or after")]
    SelfReference(String),
    #[error("package {package:?}: {name:?} is in both requires and after")]
    BothRequiresAndAfter { package: String, name: String },
    #[error("package {package:?}: feature {name:?} is not a feature name")]
    Feature { package: String, name: String },
    #[error("{0:?} is not a relative path inside the package")]
    Escapes(String),
    #[error("item {index} ({kind:?}) needs a source")]
    NoSource { index: usize, kind: Kind },
    #[error("item {index}: preset {preset:?} is not `<game type>/<preset name>` on a `variant` or `rules` item without a source")]
    BadPreset { index: usize, preset: String },
    #[error("item {index}: tag path {tag:?} is empty or escapes")]
    BadTag { index: usize, tag: String },
    #[error("item {index}: maps lists no map, or {name:?} is not a map name")]
    BadMaps { index: usize, name: String },
    #[error(
        "item {index} ({kind:?}): `replaces` is for an item that makes an asset of its own (tag, model, bitmap, sound, animation)"
    )]
    Replaces { index: usize, kind: Kind },
    #[error("item {index} ({kind:?}): `was` is for a `tag-delta` item, or a `bitmap` with `like`")]
    Was { index: usize, kind: Kind },
    #[error("item {index}: {field} {text:?} is not a SHA-256 hex digest of an asset")]
    Hash {
        index: usize,
        field: &'static str,
        text: String,
    },
    #[error(
        "{path:?}: a package never holds {what} (cache maps, tag bundles and disc bytes stay out)"
    )]
    Forbidden { path: String, what: &'static str },
}

/// An asset hash as a manifest holds it (`replaces`, `was`): 64 hex
/// digits in either case, as its lowercase text.
pub(crate) fn asset_hash(text: &str) -> Option<String> {
    text.parse::<content_hash::Sha256>().ok().map(|h| h.to_string())
}

/// Lowercase letters, digits and `-`; no `-` at either end; 1 to 64 long.
pub fn valid_slug(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_ID
        && !s.starts_with('-')
        && !s.ends_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn feature_ok(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

fn map_name_ok(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// What a file name says it is, when a package may not hold it.
fn forbidden(path: &str) -> Option<&'static str> {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)?;
    match ext.as_str() {
        "map" => Some("a cache map"),
        "h2tag" => Some("a .h2tag bundle"),
        "xbe" | "iso" | "xiso" => Some("disc files"),
        "h2lm" => Some("a lightmap bundle (each machine bakes its own from the recipe)"),
        "h2gi" => Some("a light transport cache (each machine bakes its own)"),
        "h2lb" => Some("a live sun bounce file (each machine bakes its own)"),
        _ => None,
    }
}

impl Manifest {
    /// Parse and [`validate`](Self::validate) a `package.toml`.
    pub fn from_toml(text: &str) -> Result<Self, ManifestError> {
        let m: Self = toml::from_str(text).map_err(|e| ManifestError::Toml(e.to_string()))?;
        m.validate()?;
        Ok(m)
    }

    /// The manifest as TOML.
    pub fn to_toml(&self) -> String {
        toml::to_string(self).expect("a manifest serialises")
    }

    /// Whether any item changes what the simulation reads.
    pub fn has_sim_item(&self) -> bool {
        self.items.iter().any(|i| i.kind.scope() == ItemScope::Sim)
    }

    /// Every file the manifest names: item sources and their inputs, then the image.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.items
            .iter()
            .flat_map(Item::files)
            .chain(self.package.image.as_deref())
    }

    /// The path of a new tag of this package called `path`; `None` for a
    /// package with no folder of its own (ours, which ship with the game). A tag
    /// it was given by another package keeps its path.
    pub fn own_path(&self, path: &str) -> Option<String> {
        if split_made(path).is_some() && self.may_make(path) {
            return Some(path.to_owned());
        }
        self.package.space.as_deref().map(|space| place(space, path))
    }

    /// Whether a tag this package makes may have the path `path`: it is in the
    /// package's own folder, or in one of a package it was given tags of. A
    /// package with no folder may use any path but another's.
    pub fn may_make(&self, path: &str) -> bool {
        match split_made(path) {
            Some((space, _)) => self.package.space.iter().chain(&self.package.holds).any(|s| s == space),
            None => self.package.space.is_none(),
        }
    }

    /// Notes the folders of the made tags that its items add and other
    /// packages made: what a move brings.
    pub fn hold_made(&mut self) {
        let made = self.items.iter().filter(|i| i.adds_tag()).filter_map(|i| i.tag.as_deref());
        let made = made.filter_map(|tag| split_made(tag.split_once(':').map_or(tag, |(_, path)| path)));
        let others: Vec<String> = made.map(|(space, _)| space.to_owned()).collect();
        for space in others {
            if self.package.space.as_ref() != Some(&space) && !self.package.holds.contains(&space) {
                self.package.holds.push(space);
            }
        }
        self.package.holds.sort_unstable();
    }

    pub fn validate(&self) -> Result<(), ManifestError> {
        let p = &self.package;
        if p.format != PACKAGE_FORMAT {
            return Err(ManifestError::Format(p.format));
        }
        if !valid_slug(&p.id) {
            return Err(ManifestError::Id(p.id.clone()));
        }
        if p.name.trim().is_empty() {
            return Err(ManifestError::EmptyName);
        }
        if let Some(space) = p.space.iter().chain(&p.holds).find(|s| !valid_space(s)) {
            return Err(ManifestError::Space { package: p.id.clone(), space: space.clone() });
        }
        for (field, list) in [("requires", &p.requires), ("after", &p.after)] {
            for (i, name) in list.iter().enumerate() {
                let bad = |f| ManifestError::BadReference {
                    package: p.id.clone(),
                    field: f,
                    name: name.clone(),
                };
                if !valid_slug(name) {
                    return Err(bad(field));
                }
                if *name == p.id {
                    return Err(ManifestError::SelfReference(p.id.clone()));
                }
                if list[..i].contains(name) {
                    return Err(ManifestError::DuplicateReference {
                        package: p.id.clone(),
                        field,
                        name: name.clone(),
                    });
                }
            }
        }
        if let Some(name) = p.after.iter().find(|a| p.requires.contains(a)) {
            return Err(ManifestError::BothRequiresAndAfter {
                package: p.id.clone(),
                name: name.clone(),
            });
        }
        if let Some(name) = p.features.iter().find(|f| !feature_ok(f)) {
            return Err(ManifestError::Feature {
                package: p.id.clone(),
                name: name.clone(),
            });
        }
        for file in self.files() {
            crate::manifest::relative(file).map_err(|_| ManifestError::Escapes(file.to_owned()))?;
            if let Some(what) = forbidden(file) {
                return Err(ManifestError::Forbidden {
                    path: file.to_owned(),
                    what,
                });
            }
        }
        for (index, item) in self.items.iter().enumerate() {
            if let Some(preset) = &item.preset {
                let ok = preset.split_once('/').is_some_and(|(ty, name)| {
                    !ty.is_empty() && !name.trim().is_empty() && ty.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                });
                if !matches!(item.kind, Kind::Variant | Kind::Rules) || item.source.is_some() || !ok {
                    return Err(ManifestError::BadPreset { index, preset: preset.clone() });
                }
            } else if item.source.is_none() && !matches!(item.kind, Kind::Kit | Kind::BitmapImages) {
                return Err(ManifestError::NoSource {
                    index,
                    kind: item.kind,
                });
            }
            if let Some(tag) = &item.tag
                && (tag.trim().is_empty()
                    || tag.contains("..")
                    || tag.starts_with(['\\', '/'])
                    || tag.contains('\0'))
            {
                return Err(ManifestError::BadTag {
                    index,
                    tag: tag.clone(),
                });
            }
            if let Maps::Names(names) = &item.maps {
                // A sky preset may name no map: it is a pick (a sky a level
                // cuts to, or a variant), the default of none.
                if names.is_empty() && item.kind != Kind::SkyPreset {
                    return Err(ManifestError::BadMaps {
                        index,
                        name: String::new(),
                    });
                }
                let ok = |n: &String| if item.kind == Kind::SkyPreset { SkyRoute::parse(n).is_some() } else { map_name_ok(n) };
                if let Some(name) = names.iter().find(|n| !ok(n)) {
                    return Err(ManifestError::BadMaps {
                        index,
                        name: name.clone(),
                    });
                }
            }
            if let Some(text) = &item.replaces {
                if !Item::may_replace(item.kind) {
                    return Err(ManifestError::Replaces {
                        index,
                        kind: item.kind,
                    });
                }
                asset_hash(text).ok_or_else(|| ManifestError::Hash {
                    index,
                    field: "replaces",
                    text: text.clone(),
                })?;
            }
            if let Some(text) = &item.was {
                let painted = item.kind == Kind::Bitmap && item.like.is_some();
                if item.kind != Kind::TagDelta && !painted {
                    return Err(ManifestError::Was {
                        index,
                        kind: item.kind,
                    });
                }
                asset_hash(text).ok_or_else(|| ManifestError::Hash {
                    index,
                    field: "was",
                    text: text.clone(),
                })?;
            }
        }
        Ok(())
    }
}

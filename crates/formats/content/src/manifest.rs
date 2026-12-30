//! The map package manifest (docs/formats/content/maps.md §1), read from a package's
//! `manifest.toml`.
//!
//! ```toml
//! [package]
//! format = 1
//! name = "Lockout Snipers"
//! author = "..."             # optional
//! description = "..."        # optional
//! image = "preview.png"      # optional, PNG/JPEG <= 512 KB
//! tool = "studio"            # optional: the tool that made it
//!
//! [base]
//! map = "lockout"
//! sha256 = "..."             # required unless derived = true
//! derived = false            # optional
//!
//! [[patch]]                  # file layers, applied in order
//! file = "snipers.ppf"
//! sha256 = "..."
//!
//! [[pack]]                   # map variants of the base, `.h2mapvariant`
//! file = "spawns.toml"
//! sha256 = "..."
//!
//! [result]                   # optional
//! geometry = "..."
//!
//! [list]                     # optional: 1.0's map list entry of a new map
//! base = "lockout"           # the retail map whose entry gives the rest
//! sort = 300
//! name.ja = "..."            # per-language name; others use [package] name
//! description.ja = "..."     # likewise, from [package] description
//! ```
//!
//! A map converted from Halo 1 (docs/games/h1/multiplayer/multiplayer.md) is a derived
//! package holding one whole map per sandbox instead of `[[patch]]`:
//!
//! ```toml
//! [[variant]]
//! file = "h2/h1_bloodgulch.map"
//! sha256 = "..."
//! origin = { game = "halo1", map = "bloodgulch", sandbox = "h2", source_sha256 = "..." }
//! ```
//!
//! [`Manifest::select_variant`] turns it into the plain derived manifest of
//! one variant, which is what the resolver loads.
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{MapId};
use content_hash::Sha256;

/// The manifest format of retail, patch, pack and converted maps.
pub const FORMAT: u32 = 1;
/// The manifest format of a locally materialised Forge document.
pub const FORGE_FORMAT: u32 = 2;
/// The largest preview image accepted.
pub const MAX_IMAGE_BYTES: u64 = 512 * 1024;
/// The manifest's file name inside a package directory.
pub const MANIFEST_FILE: &str = "manifest.toml";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub package: Package,
    pub base: Base,
    /// File layers, applied to the base in order.
    #[serde(default, rename = "patch", skip_serializing_if = "Vec::is_empty")]
    pub patches: Vec<Layer>,
    /// Content packs: map variants of the base (`.h2mapvariant`), each
    /// listed and built as a saved one is. They change no byte of the map.
    #[serde(default, rename = "pack", skip_serializing_if = "Vec::is_empty")]
    pub packs: Vec<Layer>,
    /// How to have the first [`patches`](Self::patches), a map built from
    /// its maker's disc: this file goes to other players in its place, and
    /// they build it from theirs ([`crate::map_recipe`]). Not part of the
    /// `MapId`, which has the built map's own hash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe: Option<Layer>,
    /// Format 2 has exactly one local Forge layer.
    #[serde(default, rename = "forge", skip_serializing_if = "Vec::is_empty")]
    pub forge: Vec<ForgeLayer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<ResultInfo>,
    /// Display data for 1.0's multiplayer map list, for a map whose name the
    /// disc doesn't have (docs/formats/content/maps.md §4). Not part of the `MapId`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list: Option<ListInfo>,
    /// A converted map's variants, one whole map per sandbox. A package
    /// with variants has no `[[patch]]`; [`Manifest::select_variant`] picks
    /// one. Each selected variant has its own `MapId`, from its file.
    #[serde(default, rename = "variant", skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<Variant>,
}

/// The sandboxes a converted map's variants are for.
pub const SANDBOXES: [&str; 2] = ["h1", "h2"];
/// The variant chosen when nothing says otherwise: Halo 1's own sandbox
/// (the setting's default), else the package's first.
pub const DEFAULT_SANDBOX: &str = "h1";

/// One `[[variant]]`: a whole map file and where it came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Variant {
    /// The map file, relative to the package directory.
    pub file: String,
    pub sha256: Sha256,
    pub origin: Origin,
    /// Item swaps a precision game variant makes in this map at game start
    /// (`boot::precision`; docs/games/h1/multiplayer/multiplayer.md, "Precision
    /// variants"). Not part of the `MapId`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub precision: Vec<Swap>,
    /// HUD references the HUD setting switches in this map at game start
    /// (`boot::hud`; docs/games/h1-runtime/hud.md). Not part of the `MapId`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hud: Vec<HudSwap>,
    /// Where Halo 1's HUD centres the motion sensor's blips: an offset
    /// from the bottom-left corner, as Halo 2's own table at `0x47ff40`
    /// holds it (`boot::hud_swap` writes it there while Halo 1's HUD is
    /// shown; docs/games/h1-runtime/hud.md). Not part of the `MapId`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hud_sensor: Option<[i16; 2]>,
}

/// One `hud` swap: the `bipd` or `weap` datum `owner` names `nhdt` datum
/// `halo1` for Halo 1's HUD, `halo2` for Halo 2's and, on a Halo 3 level
/// that has one, `halo3` for Halo 3's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HudSwap {
    pub owner: u32,
    pub halo1: u32,
    pub halo2: u32,
    /// Halo 3's HUD for this owner (docs/games/h3/hud.md); none on a Halo 1
    /// map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub halo3: Option<u32>,
}

impl HudSwap {
    /// The owner's HUD under the HUD model `word` (the sandbox's `hud`),
    /// if the pair has one for it.
    pub fn hud_for(&self, word: &str) -> Option<u32> {
        match word {
            "halo1" => Some(self.halo1),
            "halo2" => Some(self.halo2),
            "halo3" => self.halo3,
            _ => None,
        }
    }

    /// Every HUD of the pair, whatever the model.
    pub fn huds(&self) -> impl Iterator<Item = u32> {
        [self.halo1, self.halo2].into_iter().chain(self.halo3)
    }
}

/// One `precision` swap: every netgame item naming tag datum `from` names
/// `to` while a precision variant plays, and `from` again otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Swap {
    pub from: u32,
    pub to: u32,
}

/// A converted campaign level's HUD pairs, written beside it as
/// `<level>.hud.toml` (`boot::hud`; docs/games/h1-runtime/hud.md): a campaign
/// folder's `campaign.toml` is a level list others write too, so the pairs
/// live in a file of their own.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LevelHud {
    #[serde(default)]
    pub hud: Vec<HudSwap>,
    /// As [`Variant::hud_sensor`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sensor: Option<[i16; 2]>,
}

impl LevelHud {
    /// The file beside `<level>.map`.
    pub fn file_name(level: &str) -> String {
        format!("{}.hud.toml", level.to_ascii_lowercase())
    }

    pub fn from_toml(text: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(text)
    }

    pub fn to_toml(&self) -> String {
        toml::to_string(self).expect("a HUD file serializes")
    }
}

/// A variant's `origin`: the source of a map converted from another game
/// (docs/games/h1/multiplayer/multiplayer.md, "Importing"). Not part of the `MapId`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Origin {
    /// The source game, `halo1`.
    pub game: String,
    /// The source map's name in that game.
    pub map: String,
    /// Which sandbox this map's items and objects are from: `h1` or `h2`.
    pub sandbox: String,
    /// SHA-256 of the source map file.
    pub source_sha256: Sha256,
}

/// The languages of the game's map list text, in the order its records hold
/// them (docs/formats/content/map-pack.md 8.1: nine languages a record).
pub const LANGUAGES: [&str; 9] = ["en", "ja", "de", "fr", "es", "it", "ko", "zh", "pt"];

/// `[list]`: how a new map appears in 1.0's multiplayer map list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListInfo {
    /// The retail map whose own list entry (in `mainmenu.map`) gives the
    /// team counts, the flags and, without an image, the preview.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// The entry's sort order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort: Option<i32>,
    /// Per-language names by [`LANGUAGES`] code; a language left out uses
    /// `[package] name`.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub name: std::collections::BTreeMap<String, String>,
    /// Per-language descriptions; a language left out uses
    /// `[package] description`.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub description: std::collections::BTreeMap<String, String>,
}

/// `[package]`: the format version and display data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Package {
    pub format: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// A PNG or JPEG in the package directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// The tool that made the package on this machine: [`STUDIO_TOOL`] for
    /// a map Studio made or saved. The game lists a Studio map under
    /// Custom Maps (docs/formats/content/maps.md §1). Not part of the
    /// `MapId`; a downloaded package drops it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    /// The game mode this package is a variant of its base map for
    /// (`firefight`): the package is not a map of its own, it is
    /// `[base] map` played in that mode, and every screen names it as
    /// mode then map ([`variant_name`]). `name` is then the base map's
    /// name. Not part of the `MapId`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// The level this one was started from in Studio, by the name the game
    /// loads it as (`lockout`, `halo3_guardian`): a whole copy, which keeps
    /// the lighting that came with it. Not part of the `MapId`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy_of: Option<String>,
    /// The folder of the tags made for the level, `<slug>-<id>`, chosen when
    /// the level is made and kept when it is renamed
    /// ([`crate::package::space_of`]). Not part of the `MapId`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<String>,
}

/// `[package] mode` of Firefight's map variant (docs/formats/firefight/firefight.md, "The kit").
pub const MODE_FIREFIGHT: &str = "firefight";
/// `[package] mode` of the Firefight probe's map variant.
pub const MODE_FIREFIGHT_PROBE: &str = "firefight-probe";

/// The separator between a mode and its map in a variant's name.
pub const VARIANT_SEPARATOR: &str = " \u{b7} ";

/// A mode's name as the game shows it (`firefight` is `Firefight`).
pub fn mode_label(mode: &str) -> String {
    mode.split('-')
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A map variant's name: the mode, then the map (`Firefight · Lockout`).
/// The one place the shape is made; [`split_variant_name`] reads it back.
pub fn variant_name(mode: &str, map: &str) -> String {
    format!("{}{VARIANT_SEPARATOR}{}", mode_label(mode), map.trim())
}

/// The mode label and map of a [`variant_name`]; `None` for any other name.
pub fn split_variant_name(name: &str) -> Option<(&str, &str)> {
    let (mode, map) = name.split_once(VARIANT_SEPARATOR)?;
    (!mode.is_empty() && !map.trim().is_empty()).then_some((mode, map.trim()))
}

/// `[package] tool` of a package Studio wrote.
pub const STUDIO_TOOL: &str = "studio";

impl Package {
    /// Whether the package is a mode's variant of its base map ([`Package::mode`]).
    pub fn is_mode_variant(&self) -> bool {
        self.mode.is_some()
    }

    /// Whether Studio made the package ([`STUDIO_TOOL`]).
    pub fn studio_made(&self) -> bool {
        self.tool.as_deref() == Some(STUDIO_TOOL)
    }
}

/// `[base]`: the map this package serves as, and the bytes it starts from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Base {
    /// The map name the game loads, `maps\<map>.map`.
    pub map: String,
    /// SHA-256 of the user's disc map. Required unless `derived`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<Sha256>,
    /// A user-made map: the first layer is the whole map file, and the disc's
    /// map is not read.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub derived: bool,
}

/// One `[[patch]]` or `[[pack]]` entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    /// Path relative to the package directory.
    pub file: String,
    pub sha256: Sha256,
}

/// A file of a package that is sent to other players ([`Manifest::travels`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sent<'a> {
    pub file: &'a str,
    pub sha256: Sha256,
    /// `recipe`, `patch` or `pack`.
    pub kind: &'static str,
}

/// One `[[forge]]` layer tying a document to its local materialisation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForgeLayer {
    /// SHA-256 of the canonical document with `expect` omitted.
    pub document: Sha256,
    /// The full canonical document, including its expectation when present.
    pub document_file: String,
    /// The materialised .map within the package directory.
    pub file: String,
    pub sha256: Sha256,
    /// The engine the map is built for, by its variant index, present only
    /// for a document whose objects have game types
    /// (docs/extensions/forge/forge-map-variants.md, "Game types"). Part of the `MapId`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<u8>,
    /// The materialiser's build that made the map ([`crate::FORGE_BUILD`]),
    /// left out for the first. Part of the `MapId`.
    #[serde(default = "first_build", skip_serializing_if = "is_first_build")]
    pub build: u32,
}

const fn first_build() -> u32 {
    1
}
// serde passes the field by reference.
#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_first_build(build: &u32) -> bool {
    *build == 1
}

/// The largest engine index a Forge layer's `game` names.
pub const MAX_FORGE_GAME: u8 = 15;

/// `[result]`: facts about the patched map.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResultInfo {
    /// Hash of the structure BSP sections after patching.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geometry: Option<Sha256>,
}

#[derive(Debug, thiserror::Error)]
pub enum ManifestError {
    #[error("manifest: {0}")]
    Toml(#[from] toml::de::Error),
    #[error("manifest format {0} is not supported (this build reads {FORMAT} and {FORGE_FORMAT})")]
    Format(u32),
    #[error("[[forge]]: {0}")]
    Forge(&'static str),
    #[error("[recipe] {0}")]
    Recipe(&'static str),
    #[error("package name is empty")]
    EmptyName,
    #[error("base map name {0:?} is not a plain map name")]
    MapName(String),
    #[error("[base] needs sha256 unless derived = true")]
    BaseHash,
    #[error("a derived map needs its map file as the first [[patch]]")]
    DerivedWithoutLayer,
    #[error("file {0:?} is not a relative path inside the package")]
    Escapes(String),
    #[error("image {0:?}: {1}")]
    Image(String, String),
    #[error("[list] {0}")]
    List(String),
    #[error("[package] mode {0}")]
    Mode(String),
    #[error("[package] space {0:?} is not a name and an id, as in high-hill-9f3ac21e")]
    Space(String),
    #[error("[[variant]] {0}")]
    Variant(String),
}

impl Manifest {
    /// Whether the package holds map variants of its base and no map of its
    /// own: its bytes are the base's, so it is not listed as a map.
    pub fn only_packs(&self) -> bool {
        !self.packs.is_empty() && !self.changes_map()
    }

    /// Whether the package's map differs from the disc's map of its name.
    pub fn changes_map(&self) -> bool {
        self.base.derived || !self.patches.is_empty() || !self.forge.is_empty() || !self.variants.is_empty()
    }

    /// The name every screen shows: the package's, or for a mode's variant
    /// of its base map, the mode then the map (`Firefight · Lockout`,
    /// [`variant_name`]).
    pub fn display_name(&self) -> String {
        match &self.package.mode {
            Some(mode) => variant_name(mode, &self.package.name),
            None => self.package.name.clone(),
        }
    }

    /// A manifest with only `[base]`: how a retail map is named.
    pub fn retail(map: &str, sha256: Sha256) -> Self {
        Self {
            package: Package {
                format: FORMAT,
                name: map.to_owned(),
                author: None,
                description: None,
                image: None,
                tool: None,
                mode: None,
                copy_of: None,
                space: None,
            },
            base: Base {
                map: map.to_owned(),
                sha256: Some(sha256),
                derived: false,
            },
            patches: Vec::new(),
            packs: Vec::new(),
            recipe: None,
            forge: Vec::new(),
            result: None,
            list: None,
            variants: Vec::new(),
        }
    }

    /// Parse and [`validate`](Self::validate) a manifest.
    pub fn from_toml(text: &str) -> Result<Self, ManifestError> {
        let m: Self = toml::from_str(text)?;
        m.validate()?;
        Ok(m)
    }

    fn validate_variants(&self) -> Result<(), ManifestError> {
        if self.variants.is_empty() {
            return Ok(());
        }
        let bad = |m: String| Err(ManifestError::Variant(m));
        if !self.base.derived || !self.patches.is_empty() {
            return bad("variants are whole maps: derived = true and no [[patch]]".into());
        }
        let mut seen = Vec::new();
        for v in &self.variants {
            let o = &v.origin;
            if o.game.trim().is_empty() || o.map.trim().is_empty() {
                return bad("origin needs a game and a map".into());
            }
            if !SANDBOXES.contains(&o.sandbox.as_str()) {
                return bad(format!("sandbox {:?} is not h1 or h2", o.sandbox));
            }
            if seen.contains(&o.sandbox) {
                return bad(format!("two variants for sandbox {}", o.sandbox));
            }
            seen.push(o.sandbox.clone());
        }
        Ok(())
    }

    /// The identity a package with variants keeps whichever variant is
    /// loaded: from its first variant's origin (game and map), so the map
    /// list gives a converted map one ID in both sandboxes
    /// (docs/games/h1/multiplayer/multiplayer.md). `None` without variants.
    pub fn variants_key(&self) -> Option<MapId> {
        let o = &self.variants.first()?.origin;
        let key = format!("variants:{}:{}", o.game, o.map).to_ascii_lowercase();
        Some(MapId(Sha256::of(key.as_bytes()).0))
    }

    /// The variant for `sandbox`, if the package has one.
    pub fn variant(&self, sandbox: &str) -> Option<&Variant> {
        self.variants.iter().find(|v| v.origin.sandbox == sandbox)
    }

    /// The plain derived manifest of one variant: `sandbox`'s if there is
    /// one, else [`DEFAULT_SANDBOX`]'s, else the first. Its one layer is
    /// the variant's map, so each variant has its own `MapId`. A package
    /// without variants is returned as it is.
    pub fn select_variant(&self, sandbox: Option<&str>) -> Manifest {
        let chosen = sandbox
            .and_then(|s| self.variant(s))
            .or_else(|| self.variant(DEFAULT_SANDBOX))
            .or_else(|| self.variants.first());
        let Some(v) = chosen else {
            return self.clone();
        };
        let mut m = self.clone();
        m.variants.clear();
        m.patches = vec![Layer {
            file: v.file.clone(),
            sha256: v.sha256,
        }];
        m
    }

    pub fn to_toml(&self) -> String {
        toml::to_string(self).expect("a manifest always serialises")
    }

    /// Checks that need no files: the format version, the names, the paths.
    /// Hex is checked when parsing.
    pub fn validate(&self) -> Result<(), ManifestError> {
        match self.package.format {
            FORMAT if self.forge.is_empty() => {}
            FORMAT => return Err(ManifestError::Forge("requires format 2")),
            FORGE_FORMAT => self.validate_forge()?,
            format => return Err(ManifestError::Format(format)),
        }
        if self.package.name.trim().is_empty() {
            return Err(ManifestError::EmptyName);
        }
        if !is_map_name(&self.base.map) {
            return Err(ManifestError::MapName(self.base.map.clone()));
        }
        if let Some(mode) = &self.package.mode {
            let word = !mode.is_empty()
                && mode.split('-').all(|w| !w.is_empty() && w.bytes().all(|b| b.is_ascii_lowercase()));
            if !word {
                return Err(ManifestError::Mode(format!("{mode:?} is not a lower-case mode name")));
            }
            if self.base.derived {
                return Err(ManifestError::Mode("needs a retail base map to be a variant of".into()));
            }
        }
        if let Some(space) = self.package.space.as_ref().filter(|s| !crate::package::valid_space(s)) {
            return Err(ManifestError::Space(space.clone()));
        }
        if self.base.sha256.is_none() && !self.base.derived {
            return Err(ManifestError::BaseHash);
        }
        if self.base.derived && self.patches.is_empty() && self.variants.is_empty() {
            return Err(ManifestError::DerivedWithoutLayer);
        }
        self.validate_variants()?;
        self.validate_recipe()?;
        let files = self.patches.iter().chain(&self.packs).chain(&self.recipe).map(|l| &l.file);
        let files = files.chain(self.variants.iter().map(|v| &v.file));
        for f in files.chain(&self.package.image) {
            relative(f)?;
        }
        if let Some(list) = &self.list {
            if let Some(base) = list.base.as_deref().filter(|b| !is_map_name(b)) {
                return Err(ManifestError::List(format!(
                    "base {base:?} is not a plain map name"
                )));
            }
            for lang in list.name.keys().chain(list.description.keys()) {
                if !LANGUAGES.contains(&lang.as_str()) {
                    return Err(ManifestError::List(format!(
                        "language {lang:?} is not one of {}",
                        LANGUAGES.join(", ")
                    )));
                }
            }
        }
        if let Some(image) = &self.package.image {
            let lower = image.to_ascii_lowercase();
            if ![".png", ".jpg", ".jpeg"].iter().any(|e| lower.ends_with(e)) {
                return Err(ManifestError::Image(
                    image.clone(),
                    "not .png, .jpg or .jpeg".into(),
                ));
            }
        }
        Ok(())
    }

    fn validate_recipe(&self) -> Result<(), ManifestError> {
        let Some(recipe) = &self.recipe else { return Ok(()) };
        if !self.base.derived || self.patches.is_empty() || !self.forge.is_empty() {
            return Err(ManifestError::Recipe("needs derived = true and the map it builds as the first [[patch]]"));
        }
        if relative(&recipe.file)?.extension().and_then(|e| e.to_str()) != Some(crate::map_recipe::EXTENSION) {
            return Err(ManifestError::Recipe("names no .h2recipe file"));
        }
        Ok(())
    }

    /// What of the package goes to other players, in order: its layers, with
    /// the recipe in place of the map it builds.
    pub fn travels(&self) -> Vec<Sent<'_>> {
        fn sent<'a>(l: &'a Layer, kind: &'static str) -> Sent<'a> {
            Sent { file: &l.file, sha256: l.sha256, kind }
        }
        let built = usize::from(self.recipe.is_some());
        let recipe = self.recipe.iter().map(|l| sent(l, "recipe"));
        let patches = self.patches.iter().skip(built).map(|l| sent(l, "patch"));
        let packs = self.packs.iter().map(|l| sent(l, "pack"));
        recipe.chain(patches).chain(packs).collect()
    }

    fn validate_forge(&self) -> Result<(), ManifestError> {
        let [layer] = self.forge.as_slice() else {
            return Err(ManifestError::Forge("format 2 needs exactly one Forge layer"));
        };
        if self.base.derived || self.base.sha256.is_none() {
            return Err(ManifestError::Forge("requires a hashed disc base"));
        }
        if !self.patches.is_empty() || !self.packs.is_empty() || !self.variants.is_empty() {
            return Err(ManifestError::Forge(
                "cannot mix Forge and patch, pack or variant layers",
            ));
        }
        let doc = relative(&layer.document_file)?;
        let map = relative(&layer.file)?;
        if doc.extension().and_then(|s| s.to_str()) != Some("h2forge")
            || map.extension().and_then(|s| s.to_str()) != Some("map")
        {
            return Err(ManifestError::Forge("requires an .h2forge document and a .map file"));
        }
        if layer.game.is_some_and(|game| game > MAX_FORGE_GAME) {
            return Err(ManifestError::Forge("game names no engine"));
        }
        if layer.build == 0 {
            return Err(ManifestError::Forge("builds are numbered from 1"));
        }
        Ok(())
    }

    pub fn layer_files(&self) -> impl Iterator<Item = &String> {
        self.patches
            .iter()
            .chain(&self.packs)
            .chain(&self.recipe)
            .map(|l| &l.file)
            .chain(self.forge.iter().flat_map(|l| [&l.document_file, &l.file]))
    }

    /// Every file the package directory must hold for this manifest, in
    /// manifest order, each with the SHA-256 the manifest records for it
    /// (none for the image and a Forge document): its layers, variants,
    /// Forge files and image. A device carries exactly these and the
    /// manifest (docs/apps/studio/home.md, "Device builds").
    pub fn files(&self) -> Vec<(&str, Option<Sha256>)> {
        let mut out: Vec<(&str, Option<Sha256>)> = Vec::new();
        for l in self.patches.iter().chain(&self.packs).chain(&self.recipe) {
            out.push((l.file.as_str(), Some(l.sha256)));
        }
        for v in &self.variants {
            out.push((v.file.as_str(), Some(v.sha256)));
        }
        for f in &self.forge {
            out.push((f.document_file.as_str(), None));
            out.push((f.file.as_str(), Some(f.sha256)));
        }
        if let Some(image) = &self.package.image {
            out.push((image.as_str(), None));
        }
        out
    }

    /// [`validate`](Self::validate), then the checks that read the package
    /// directory: the image's size and signature.
    pub fn validate_in(&self, dir: &Path) -> Result<(), ManifestError> {
        self.validate()?;
        if let Some(image) = &self.package.image {
            let bad = |why: String| ManifestError::Image(image.clone(), why);
            let path = dir.join(relative(image)?);
            let len = hostfs::metadata(&path)
                .map_err(|e| bad(e.to_string()))?
                .len();
            if len > MAX_IMAGE_BYTES {
                return Err(bad(format!("{len} bytes, over {MAX_IMAGE_BYTES}")));
            }
            let bytes = hostfs::read(&path).map_err(|e| bad(e.to_string()))?;
            if image_signature(&bytes).is_none() {
                return Err(bad("not a PNG or JPEG file".into()));
            }
        }
        Ok(())
    }

    /// This manifest's identity.
    pub fn map_id(&self) -> MapId {
        MapId::of(self)
    }
}

/// `"png"` or `"jpg"` when `bytes` start with that format's signature.
pub fn image_signature(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("jpg")
    } else {
        None
    }
}

/// A plain map name: ASCII letters, digits, `_` and `-` (no dots, no
/// separators), 1 to 64 bytes.
pub fn is_map_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// `file` as a path that stays inside its package directory: relative, with
/// no `..`, root, drive prefix or backslash. Symlinks are checked when the
/// file is opened.
pub fn relative(file: &str) -> Result<PathBuf, ManifestError> {
    let escapes = || ManifestError::Escapes(file.to_owned());
    if file.is_empty() || file.contains('\\') || file.contains('\0') {
        return Err(escapes());
    }
    let path = Path::new(file);
    let mut normal = 0;
    for c in path.components() {
        match c {
            Component::Normal(_) => normal += 1,
            Component::CurDir => {}
            _ => return Err(escapes()),
        }
    }
    if normal == 0 {
        return Err(escapes());
    }
    Ok(path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    const H1: &str = "1111111111111111111111111111111111111111111111111111111111111111";
    const H2: &str = "2222222222222222222222222222222222222222222222222222222222222222";

    /// A package that is Firefight's variant of its base map: its name is
    /// the map's, its mode says what it is, and the mode is display data,
    /// so the id is that of base plus layers.
    #[test]
    fn a_mode_package_names_its_base_and_keeps_the_id_of_its_layers() {
        let plain = Manifest::from_toml(&sample()).unwrap();
        let mut variant = plain.clone();
        variant.package.mode = Some(MODE_FIREFIGHT.into());
        variant.validate().unwrap();
        assert!(variant.package.is_mode_variant() && !plain.package.is_mode_variant());
        assert_eq!(variant.map_id(), plain.map_id(), "the mode is not part of the MapId");
        let round = Manifest::from_toml(&variant.to_toml()).unwrap();
        assert_eq!(round.package.mode.as_deref(), Some("firefight"));
        assert!(!plain.to_toml().contains("mode"), "no mode, no member");
        for bad in ["", "Firefight", "fire fight", "a--b"] {
            variant.package.mode = Some(bad.into());
            assert!(matches!(variant.validate(), Err(ManifestError::Mode(_))), "{bad:?}");
        }
        variant.package.mode = Some("firefight".into());
        variant.base.derived = true;
        assert!(variant.validate().is_err(), "a mode variant has a retail base");
    }

    #[test]
    fn a_recipe_travels_in_place_of_the_map_it_builds() {
        let hash = |s: &str| s.parse::<Sha256>().unwrap();
        let mut m = Manifest::retail("field", hash(H1));
        (m.base.derived, m.base.sha256) = (true, None);
        m.patches = vec![
            Layer { file: "field.map".into(), sha256: hash(H1) },
            Layer { file: "edits.bps".into(), sha256: hash(H2) },
        ];
        let without = m.map_id();
        assert_eq!(m.travels().iter().map(|s| s.file).collect::<Vec<_>>(), ["field.map", "edits.bps"]);
        m.recipe = Some(Layer { file: "field.h2recipe".into(), sha256: hash(H2) });
        m.validate().unwrap();
        assert_eq!(Manifest::from_toml(&m.to_toml()).unwrap(), m);
        assert_eq!(m.map_id(), without, "the MapId is over the built map");
        let sent = m.travels();
        assert_eq!(sent.iter().map(|s| (s.file, s.kind)).collect::<Vec<_>>(), [
            ("field.h2recipe", "recipe"),
            ("edits.bps", "patch"),
        ]);
        assert!(m.files().iter().any(|(f, _)| *f == "field.h2recipe"), "a device has it too");

        let mut wrong = m.clone();
        wrong.recipe = Some(Layer { file: "field.map".into(), sha256: hash(H2) });
        assert!(matches!(wrong.validate(), Err(ManifestError::Recipe(_))));
        wrong = m.clone();
        wrong.recipe = Some(Layer { file: "../field.h2recipe".into(), sha256: hash(H2) });
        assert!(matches!(wrong.validate(), Err(ManifestError::Escapes(_))));
        wrong = m;
        (wrong.base.derived, wrong.base.sha256) = (false, Some(hash(H1)));
        assert!(matches!(wrong.validate(), Err(ManifestError::Recipe(_))));
    }

    fn sample() -> String {
        format!(
            r#"
[package]
format = 1
name = "Lockout Snipers"
author = "someone"
description = "snipers only"
image = "preview.png"

[base]
map = "lockout"
sha256 = "{H1}"

[[patch]]
file = "snipers.ppf"
sha256 = "{H2}"

[[patch]]
file = "more/fix.ips"
sha256 = "{}"

[[pack]]
file = "spawns.toml"
sha256 = "{H1}"

[result]
geometry = "{H2}"
"#,
            H1.to_uppercase()
        )
    }

    #[test]
    fn round_trips_through_toml() {
        let m = Manifest::from_toml(&sample()).unwrap();
        assert_eq!(m.patches.len(), 2);
        assert_eq!(m.patches[1].file, "more/fix.ips");
        assert_eq!(m.patches[1].sha256.to_string(), H1, "hex is normalised");
        assert_eq!(m.packs[0].file, "spawns.toml");
        assert!(!m.base.derived);
        let text = m.to_toml();
        assert_eq!(Manifest::from_toml(&text).unwrap(), m);
        assert!(!text.contains("derived"), "{text}");
        let bare = Manifest::retail("lockout", H1.parse().unwrap());
        assert_eq!(Manifest::from_toml(&bare.to_toml()).unwrap(), bare);
    }

    /// `files` lists what a device carries. ship/platform/pack-content.sh
    /// reads the written manifest line by line: each hashed file's
    /// `file = "…"` line is followed at once by its `sha256 = "…"` line.
    #[test]
    fn files_name_every_layer_and_the_writer_puts_each_hash_after_its_file() {
        let m = Manifest::from_toml(&sample()).unwrap();
        let files: Vec<_> = m.files().iter().map(|(f, h)| (f.to_string(), h.map(|h| h.to_string()))).collect();
        assert_eq!(
            files,
            [
                ("snipers.ppf".to_string(), Some(H2.to_string())),
                ("more/fix.ips".into(), Some(H1.into())),
                ("spawns.toml".into(), Some(H1.into())),
                ("preview.png".into(), None),
            ]
        );
        let text = m.to_toml();
        let lines: Vec<&str> = text.lines().collect();
        for (file, hash) in m.files() {
            let at = lines.iter().position(|l| *l == format!("file = \"{file}\""));
            if let Some(hash) = hash {
                let at = at.unwrap_or_else(|| panic!("{file} in {text}"));
                assert_eq!(lines[at + 1], format!("sha256 = \"{hash}\""), "{text}");
            }
        }
        let v = Manifest::from_toml(&converted()).unwrap();
        assert_eq!(v.files().len(), v.variants.len());
        let text = v.to_toml();
        let lines: Vec<&str> = text.lines().collect();
        for (file, hash) in v.files() {
            let at = lines.iter().position(|l| *l == format!("file = \"{file}\"")).unwrap();
            assert_eq!(lines[at + 1], format!("sha256 = \"{}\"", hash.unwrap()), "{text}");
        }
    }

    #[test]
    fn the_studio_tool_round_trips_and_leaves_the_identity_alone() {
        let plain = Manifest::from_toml(&sample()).unwrap();
        assert!(!plain.package.studio_made());
        assert!(!plain.to_toml().contains("tool"));
        let text = sample().replace("image = \"preview.png\"", "image = \"preview.png\"\ntool = \"studio\"");
        let made = Manifest::from_toml(&text).unwrap();
        assert!(made.package.studio_made());
        assert_eq!(Manifest::from_toml(&made.to_toml()).unwrap(), made);
        assert_eq!(made.map_id(), plain.map_id(), "display data, not identity");
        let other = text.replace("\"studio\"", "\"forge\"");
        assert!(!Manifest::from_toml(&other).unwrap().package.studio_made());
    }

    fn converted() -> String {
        format!(
            r#"
[package]
format = 1
name = "Blood Gulch"

[base]
map = "h1_bloodgulch"
derived = true

[[variant]]
file = "h1/h1_bloodgulch.map"
sha256 = "{H1}"
origin = {{ game = "halo1", map = "bloodgulch", sandbox = "h1", source_sha256 = "{H2}" }}

[[variant]]
file = "h2/h1_bloodgulch.map"
sha256 = "{H2}"
origin = {{ game = "halo1", map = "bloodgulch", sandbox = "h2", source_sha256 = "{H2}" }}
"#
        )
    }

    #[test]
    fn variants_round_trip_select_and_each_has_its_own_identity() {
        let m = Manifest::from_toml(&converted()).unwrap();
        assert_eq!(m.variants.len(), 2);
        assert_eq!(m.variants[0].origin.sandbox, "h1");
        assert_eq!(m.variants[1].origin.source_sha256.to_string(), H2);
        assert_eq!(Manifest::from_toml(&m.to_toml()).unwrap(), m);

        let h2 = m.select_variant(Some("h2"));
        assert!(h2.variants.is_empty());
        assert_eq!(h2.patches.len(), 1);
        assert_eq!(h2.patches[0].file, "h2/h1_bloodgulch.map");
        h2.validate().unwrap();
        // Default: Halo 1's sandbox; a missing one falls back likewise.
        assert_eq!(m.select_variant(None), m.select_variant(Some("h1")));
        assert_eq!(
            m.select_variant(Some("h3")).patches[0].file,
            "h1/h1_bloodgulch.map"
        );
        let h1 = m.select_variant(None);
        assert_ne!(crate::MapId::of(&h1), crate::MapId::of(&h2));
        // One key for the package whichever variant: its origin's.
        let key = m.variants_key().unwrap();
        let mut other = m.clone();
        other.variants.reverse();
        other.variants[0].sha256 = Sha256([9; 32]);
        assert_eq!(other.variants_key(), Some(key));
        assert_eq!(h1.variants_key(), None, "a selected variant has none");
        // Origin isn't identity: the same file without it is the same map.
        let plain = Manifest::from_toml(&h2.to_toml()).unwrap();
        assert_eq!(crate::MapId::of(&plain), crate::MapId::of(&h2));
        // Only one variant: it is chosen whatever is asked.
        let mut only = m.clone();
        only.variants.remove(0);
        assert_eq!(
            only.select_variant(None).patches[0].file,
            "h2/h1_bloodgulch.map"
        );
        // A package without variants is unchanged.
        let retail = Manifest::from_toml(&sample()).unwrap();
        assert_eq!(retail.select_variant(Some("h2")), retail);
    }

    #[test]
    fn variants_are_checked() {
        let c = converted();
        assert!(refused(&c.replacen("sandbox = \"h1\"", "sandbox = \"h3\"", 1)).contains("sandbox"));
        assert!(refused(&c.replacen("sandbox = \"h1\"", "sandbox = \"h2\"", 1)).contains("two"));
        assert!(
            refused(
                &c.replace(
                    "derived = true",
                    "derived = false\nsha256 = \"{H1}\""
                        .replace("{H1}", H1)
                        .as_str()
                )
            )
            .contains("derived")
        );
        assert!(refused(&c.replacen("h1/h1_bloodgulch.map", "../x.map", 1)).contains("inside"));
        assert!(refused(&c.replacen("game = \"halo1\"", "game = \" \"", 1)).contains("game"));
        assert!(
            refused(&c.replacen("origin = {", "origin = { kind = 1,", 1)).contains("unknown field")
        );
        let with_patch = format!("{c}\n[[patch]]\nfile = \"x.ppf\"\nsha256 = \"{H1}\"\n");
        assert!(refused(&with_patch).contains("no [[patch]]"));
    }

    fn refused(text: &str) -> String {
        Manifest::from_toml(text).unwrap_err().to_string()
    }

    #[test]
    fn a_level_s_folder_is_a_name_and_an_id_and_no_part_of_which_map_it_is() {
        let s = sample();
        let with = |space: &str| s.replacen("format = 1", &format!("format = 1\nspace = \"{space}\""), 1);
        let m = Manifest::from_toml(&with("lockout-snipers-9f3ac21e")).unwrap();
        assert_eq!(m.package.space.as_deref(), Some("lockout-snipers-9f3ac21e"));
        assert_eq!(m.map_id(), Manifest::from_toml(&s).unwrap().map_id());
        assert!(refused(&with("lockout")).contains("high-hill-9f3ac21e"));
    }

    #[test]
    fn validation() {
        let s = sample();
        assert!(refused(&s.replace("format = 1", "format = 2")).contains("format 2"));
        assert!(refused(&s.replace("Lockout Snipers", " ")).contains("empty"));
        assert!(refused(&s.replace("\"lockout\"", "\"../lockout\"")).contains("map name"));
        assert!(refused(&s.replace("\"lockout\"", "\"lock.out\"")).contains("map name"));
        assert!(refused(&s.replace(H2, "abc")).contains("SHA-256"));
        assert!(refused(&s.replace(H2, &H2.replace('2', "z"))).contains("SHA-256"));
        assert!(refused(&s.replace("snipers.ppf", "../x.ppf")).contains("inside"));
        assert!(refused(&s.replace("snipers.ppf", "/abs.ppf")).contains("inside"));
        assert!(refused(&s.replace("snipers.ppf", "a\\\\b.ppf")).contains("inside"));
        assert!(refused(&s.replace("snipers.ppf", "a/../../b")).contains("inside"));
        assert!(refused(&s.replace("preview.png", "../p.png")).contains("inside"));
        assert!(refused(&s.replace("preview.png", "p.gif")).contains("image"));
        assert!(refused(&s.replace("author", "writer")).contains("unknown field"));
        // No base hash: only for derived maps, which need a layer.
        let nohash = s.replace(
            &format!("map = \"lockout\"\nsha256 = \"{}\"", H1.to_uppercase()),
            "map = \"lockout\"",
        );
        assert!(refused(&nohash).contains("sha256"), "{nohash}");
        let derived = nohash.replace("map = \"lockout\"", "map = \"lockout\"\nderived = true");
        assert!(Manifest::from_toml(&derived).unwrap().base.derived);
        let mut m = Manifest::from_toml(&derived).unwrap();
        m.patches.clear();
        assert!(matches!(
            m.validate(),
            Err(ManifestError::DerivedWithoutLayer)
        ));
        assert!(relative("./a/b").is_ok());
        assert!(relative(".").is_err());
    }

    #[test]
    fn image_size_and_signature() {
        let dir = std::env::temp_dir().join(format!("h2-content-img-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let m = Manifest::from_toml(&sample()).unwrap();
        let img = dir.join("preview.png");
        assert!(m.validate_in(&dir).is_err(), "missing image");
        std::fs::write(&img, b"\x89PNG\r\n\x1a\nrest").unwrap();
        m.validate_in(&dir).unwrap();
        std::fs::write(&img, [0xff, 0xd8, 0xff, 0xe0]).unwrap();
        m.validate_in(&dir).unwrap();
        std::fs::write(&img, b"GIF89a").unwrap();
        assert!(
            m.validate_in(&dir)
                .unwrap_err()
                .to_string()
                .contains("PNG or JPEG")
        );
        let mut big = b"\x89PNG\r\n\x1a\n".to_vec();
        big.resize(MAX_IMAGE_BYTES as usize + 1, 0);
        std::fs::write(&img, big).unwrap();
        assert!(
            m.validate_in(&dir)
                .unwrap_err()
                .to_string()
                .contains("over")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

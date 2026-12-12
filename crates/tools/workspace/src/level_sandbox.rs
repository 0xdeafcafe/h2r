//! Levels built from the tag store for one sandbox
//! (docs/games/h1/asset-store.md, "Build on load").
//!
//! [`assemble_sandbox`] is [`crate::level::assemble`] for a (level, sandbox)
//! pair. A level of the store is either a retail Halo 2 map (its manifest and
//! skeleton: `h2 tags extract`) or an imported level: a Halo 1 one (its
//! entry under `<store>/halo1/levels/`, `h2 import halo1`) or a Halo 3 one
//! (`<store>/halo3/levels/`, `h2 import halo3`; docs/games/h3/scenario.md).
//! A retail Halo 2 level is laid onto its own map; an imported level is built
//! from the store's loose tags with no retail map under it:
//!
//! ```text
//! TagRepo (or the level's view: Halo 2's shared map's variants, then its own)
//!   -> SandboxSource (the swaps) -> closure
//!   -> imported: to_tag_set; retail: onto_edited on the disc's map
//!   -> per-build parts (sound gestalt, locale table, sky scale)
//!   -> TagSet::build -> split -> <images>/<LevelId>.{img,extents,entry}
//! ```
//!
//! | Pair | Result |
//! |---|---|
//! | a Halo 2 level, native sandbox | [`crate::level::assemble`]: the disc's bytes, or the packages' image |
//! | any other pair | the built image, kept by its [`LevelId`] |
//!
//! The [`LevelId`] names its inputs ([`content::BuiltInputs`]): the scenario's
//! key, the sandbox's id and the hash of its resolved rows (each row's key and
//! the content hash of its tag), the store's revision of each imported game
//! the build reads ([`revision_of`]), the identity of
//! `extract.toml`, the builder version and the package set. A changed input
//! is a new id, so a stale image is never served; nothing is compared at
//! open beyond the id. [`sweep`] drops images whose recorded revision is not
//! the store's.
//!
//! The per-build parts are made from the resources the stored tags carry
//! (`tag_writers::{sounds::payload,locales,sky}::place`): each reached `snd!` joins
//! the map's `ugh!` gestalt, each `unic` mints its rows into the locale table,
//! and each sky takes the model scale for the level's size from its BSPs'
//! world bounds. A key the closure needs that the store lacks fails the build
//! naming it; no Halo 2 tag takes its place.
//!
//! The image's entry (`<images>/<id>.entry`) names the sandbox the image was
//! built for, with its `health` and `hud`: what `health::set_mode` and the HUD
//! read. Its `formats` is the image's format table: each tag in Halo 1's or
//! Halo 3's format by datum (`tag_repo_build::build::format_table`), which the
//! game installs at each start for the native simulation
//! (`sim_tags::formats`). Its `homes` is the home table beside it: each
//! object the role ladder resolved, by datum, with the model each of its
//! ladder facets is at home in after the build (`crate::facets`,
//! docs/dev/cross-game-data.md).
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use content::package::PackageId;
use content::{BuiltInputs, LevelId, LevelInputs, MapId};
use content_hash::{Hasher, Sha256};
use tag_writers::sounds::SoundGestalt;
use tag_writers::locales::Locales;
use map::build::{Block, TagPayload, TagSet};
use map::{CacheType, FourCC};
use serde::{Deserialize, Serialize};
use tag_repo_build::build::from_source;
use tags::repo::skeleton::Extents;
use tags::repo::{LooseTag, RawRes, TagKey, TagRepo, TagSource};
use tag_repo_build::BuildOptions;

use crate::build::Loaded;
use crate::builders::BUILDERS_VERSION;
use crate::level::{Image, image_paths, open_image, put_raw, split, touch, write_image};
use crate::sandbox::{Game, Resolved};
use crate::sandbox_source::{Applied, SandboxSource};
use vfs::level_map::Mix;

pub use vfs::level_map::NATIVE;

/// The version of this build's own steps (the swaps, the per-build parts):
/// part of every built image's id.
pub const SANDBOX_BUILD_VERSION: u32 = 12;
/// Extension of an image's entry.
pub const ENTRY_EXT: &str = "entry";

/// What an image was built for: read by the game when it loads the image.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageEntry {
    /// The level (the store's stem).
    pub level: String,
    /// The sandbox the image was built for.
    pub sandbox: String,
    /// That sandbox's health model.
    pub health: String,
    /// That sandbox's HUD.
    pub hud: String,
    /// That sandbox's movement model (`halo1`, `halo2`, `halo3`): what the
    /// match starts with (`sim_objects::movement`); empty is Halo 2's.
    #[serde(default)]
    pub movement: String,
    /// The store revisions the image was built from ([`revision_of`]):
    /// `<store>/halo1/revision`, and for a Halo 3 level
    /// `<store>/halo3/revision` too; empty when it read no imported tag.
    pub revision: String,
    /// The keys of the sandbox's `starting` roles, in its order.
    pub starting: Vec<String>,
    /// Each tag of the image in another game's format: datum to format
    /// word (`halo1`, `halo3`; `tags::repo::FormatTable::words`). Every
    /// tag not here is Halo 2's.
    #[serde(default)]
    pub formats: BTreeMap<u32, String>,
    /// The home table: each object the role ladder resolved, by datum, to
    /// its ladder facets and the model word each is at home in after the
    /// build (`unit.hud` to `halo2`; [`crate::facets::Step::home`]). An
    /// object not in the image is left out.
    #[serde(default)]
    pub homes: BTreeMap<u32, BTreeMap<String, String>>,
}

impl ImageEntry {
    /// The image's format table ([`ImageEntry::formats`]); a word no
    /// format has is an error naming the tag.
    pub fn format_table(&self) -> Result<tags::repo::FormatTable, String> {
        tags::repo::FormatTable::from_words(self.formats.iter().map(|(d, w)| (*d, w.as_str())))
    }
}

fn game_word(g: Game) -> &'static str {
    g.word()
}

/// `<images>/<id>.entry`.
pub fn entry_path(images: &Path, id: &LevelId) -> PathBuf {
    images.join(format!("{id}.{ENTRY_EXT}"))
}

/// The entry of the image `id`, if it has one that reads.
pub fn read_entry(images: &Path, id: &LevelId) -> Option<ImageEntry> {
    serde_json::from_slice(&std::fs::read(entry_path(images, id)).ok()?).ok()
}

/// A level of the store: where its scenario and the build's options come
/// from.
#[derive(Clone, Debug)]
pub struct LevelRef {
    /// The store's stem (lower case).
    pub stem: String,
    pub scenario: TagKey,
    pub globals: TagKey,
    pub cache_type: CacheType,
    /// The map's internal name.
    pub name: String,
    /// An imported level's native sandbox (a Halo 1 or Halo 3 import);
    /// `None` for a retail Halo 2 map.
    pub halo1: Option<String>,
    /// The game whose store folder holds an imported level's entry; `None`
    /// for a retail Halo 2 map.
    pub game: Option<level_store::key::Game>,
    /// Keys read from a variant file instead of the main one.
    pub variants: BTreeMap<TagKey, String>,
    header: Option<Vec<u8>>,
    low_detail: Option<Vec<u8>>,
    index_word_14: u32,
}

/// A level with no scenario or header of its own, for tests.
#[cfg(test)]
pub(crate) fn level_of_stem(stem: &str, cache_type: CacheType) -> LevelRef {
    LevelRef {
        stem: stem.into(),
        scenario: TagKey::new(map::FourCC(*b"scnr"), stem),
        globals: TagKey::new(map::FourCC(*b"matg"), DEFAULT_GLOBALS),
        cache_type,
        name: stem.into(),
        halo1: None,
        game: None,
        variants: BTreeMap::new(),
        header: None,
        low_detail: None,
        index_word_14: 0,
    }
}

/// The globals every build starts from when the level names none.
pub const DEFAULT_GLOBALS: &str = "globals\\globals";

/// The Halo 2 map whose readings of Halo 2's tags a Halo 1 level of `kind`
/// is built with: Halo 2's own levels of that kind share it. The main file
/// of a key with variants is the first map's to hold it (`mainmenu`), whose
/// globals have no player units and whose multiplayer globals have no
/// weapon or vehicle lists.
pub fn halo2_base(kind: level_store::LevelKind) -> &'static str {
    match kind {
        level_store::LevelKind::Campaign => "single_player_shared",
        level_store::LevelKind::Multiplayer => "shared",
    }
}

/// The level `stem` of the store at `store`: a retail Halo 2 map (its
/// manifest) or an imported level (its Halo 1 or Halo 3 entry); none is an
/// error.
pub fn level_ref(store: &Path, stem: &str) -> Result<LevelRef, String> {
    let stem = stem.to_ascii_lowercase();
    let repo = TagRepo::open(store).map_err(|e| format!("level {stem}: {e}"))?;
    let globals = TagKey::new(FourCC(*b"matg"), DEFAULT_GLOBALS);
    // `halo1/beavercreek` is the game's entry, never a retail map of the
    // same stem; the qualified stem stays the level's identity.
    let qualified = level_store::key::split_qualified(&stem).map(|(_, bare)| bare.to_owned());
    if qualified.is_none() && repo.has_manifest(&stem) {
        let m = repo.manifest(&stem).map_err(|e| format!("level {stem}: {e}"))?;
        let scenario = m
            .scenario
            .clone()
            .ok_or_else(|| format!("level {stem}: its manifest names no scenario"))?;
        let low_detail = match &m.low_detail {
            Some(h) => Some(repo.raw_by_hash(h).map_err(|e| format!("level {stem}: {e}"))?),
            None => None,
        };
        let variants = m
            .tags
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), v.clone()?)))
            .collect();
        return Ok(LevelRef {
            globals: m.globals.clone().unwrap_or(globals),
            cache_type: m.cache_type(),
            name: m.name.clone(),
            halo1: None,
            game: None,
            variants,
            header: repo.header(&stem).ok(),
            low_detail,
            index_word_14: m.index_word_14,
            scenario,
            stem,
        });
    }
    let (game, entry) = level_store::LevelEntry::find(store, &stem)
        .map_err(|e| format!("level {stem}: {e}"))?
        .ok_or_else(|| {
            format!(
                "the store at {} has no level {stem} (no manifest, no Halo 1 or Halo 3 entry)",
                store.display()
            )
        })?;
    // The Halo 2 tags a Halo 1 level reaches (the globals, the multiplayer
    // globals, what they name) are read as Halo 2's shared map of its kind
    // has them; the level's own variants on top.
    let base = halo2_base(entry.kind);
    if !repo.has_manifest(base) {
        return Err(format!(
            "level {stem}: the store has no manifest for Halo 2's {base} map, whose globals a \
             Halo 1 {} level is built with; extract Halo 2 into the store (h2 tags extract)",
            match entry.kind {
                level_store::LevelKind::Campaign => "campaign",
                level_store::LevelKind::Multiplayer => "multiplayer",
            }
        ));
    }
    let m = repo.manifest(base).map_err(|e| format!("level {stem}: {base}: {e}"))?;
    let mut variants: BTreeMap<TagKey, String> = m
        .tags
        .into_iter()
        .filter_map(|(k, v)| Some((k, v?)))
        .collect();
    variants.extend(entry.variants.clone());
    Ok(LevelRef {
        scenario: entry.scenario.clone(),
        globals: m.globals.unwrap_or(globals),
        cache_type: match entry.kind {
            level_store::LevelKind::Campaign => CacheType::Campaign,
            level_store::LevelKind::Multiplayer => CacheType::Multiplayer,
        },
        name: qualified.unwrap_or_else(|| stem.clone()),
        halo1: Some(entry.sandbox.clone()),
        game: Some(game),
        variants,
        header: None,
        low_detail: None,
        index_word_14: 0,
        stem,
    })
}

/// The level whose scenario is `scenario` (with or without its group), or
/// whose stem it is.
pub fn level_ref_of(store: &Path, scenario: &str) -> Result<LevelRef, String> {
    let repo = TagRepo::open(store).map_err(|e| format!("{e}"))?;
    if let Ok(Some(stem)) = repo.map_of_scenario(scenario) {
        return level_ref(store, &stem);
    }
    if let Some(entry) = level_store::LevelEntry::list(store)
        .into_iter()
        .find(|e| e.scenario.path.eq_ignore_ascii_case(scenario))
    {
        return level_ref(store, &entry.stem);
    }
    level_ref(store, scenario)
}

/// What to assemble.
pub struct Request<'a> {
    /// The tag store's root (`<data>/tags`).
    pub store: &'a Path,
    /// The images' folder.
    pub images: &'a Path,
    /// The level's stem.
    pub level: &'a str,
    /// A sandbox id of `sandboxes`, or [`NATIVE`].
    pub sandbox: &'a str,
    /// The set's sandboxes, resolved against the store.
    pub sandboxes: &'a Resolved,
    /// The game's set, in load order.
    pub packages: &'a [Loaded],
}

/// A level under a sandbox, assembled.
#[derive(Debug, Clone)]
pub struct Assembled {
    pub level: String,
    /// The sandbox the level is for (never [`NATIVE`]).
    pub sandbox: String,
    pub id: LevelId,
    /// The image; `None` when the level is the disc's bytes.
    pub image: Option<Image>,
    /// The retail identity, when nothing is laid over a retail level.
    pub map_id: Option<MapId>,
    /// Whether this call built the image.
    pub built: bool,
    pub applied: Applied,
    /// What the image was built for.
    pub entry: Option<ImageEntry>,
}

/// The sandbox of `set` with no prefix: Halo 2's own.
fn halo2_id(set: &Resolved) -> Option<String> {
    set.sandboxes
        .iter()
        .find(|s| s.prefix.is_empty())
        .map(|s| s.id.clone())
}

/// The sandbox id `sandbox` names for `level`: its own game's for
/// [`NATIVE`]. A mixed id (`vfs::level_map::Mix`) has each axis's [`NATIVE`]
/// resolved the same way; the id returned is the mix's, or the one sandbox
/// every axis names. A campaign level takes [`Mix::for_campaign`].
pub fn target_of(req_sandbox: &str, level: &LevelRef, set: &Resolved) -> Result<String, String> {
    let native = || match &level.halo1 {
        Some(id) => Ok(id.clone()),
        None => halo2_id(set)
            .ok_or_else(|| format!("level {}: no sandbox has no prefix (Halo 2's)", level.stem)),
    };
    if Mix::is_mix(req_sandbox) {
        let mix = Mix::parse(req_sandbox).map_err(|e| format!("level {}: {e}", level.stem))?;
        let part = |id: &str| if id == NATIVE { native() } else { Ok(id.to_owned()) };
        let mix = Mix {
            hud: part(&mix.hud)?,
            weapons: part(&mix.weapons)?,
            vehicles: part(&mix.vehicles)?,
            bipeds: part(&mix.bipeds)?,
            gameplay: part(&mix.gameplay)?,
            campaign: part(&mix.campaign)?,
        };
        // A campaign level takes the campaign's sandbox on every axis but
        // gameplay; a multiplayer level ignores `campaign` (its id carries
        // the hud's, so the mixes that differ only there are one image).
        let mix = if level.cache_type == CacheType::Campaign {
            mix.for_campaign()
        } else {
            Mix {
                campaign: mix.hud.clone(),
                ..mix
            }
        };
        return set
            .compose(&mix)
            .map(|s| s.id)
            .map_err(|e| format!("level {}: {e}", level.stem));
    }
    if req_sandbox != NATIVE {
        return match set.get(req_sandbox) {
            Some(s) => Ok(s.id.clone()),
            None => Err(format!(
                "level {}: sandbox {req_sandbox:?} is not offered (offered: {})",
                level.stem,
                set.sandboxes
                    .iter()
                    .map(|s| s.id.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        };
    }
    native()
}

/// `set`, with the mix `target` names (when it names one) in it, for
/// [`Resolved::get`].
fn with_target<'a>(set: &'a Resolved, target: &str) -> Result<std::borrow::Cow<'a, Resolved>, String> {
    if !Mix::is_mix(target) {
        return Ok(std::borrow::Cow::Borrowed(set));
    }
    let mix = Mix::parse(target)?;
    let mut out = set.clone();
    out.add_mix(&mix).map_err(|e| e.to_string())?;
    Ok(std::borrow::Cow::Owned(out))
}

fn canon_hash(tag: &LooseTag) -> Sha256 {
    Sha256::of(tags::repo::canonical(tag).join("\n").as_bytes())
}

/// The hash of the resolved rows of every sandbox: each sandbox's rows and
/// each row's tag by its content hash.
pub fn rows_hash(set: &Resolved, repo: &mut TagRepo) -> Result<Sha256, String> {
    let mut h = Hasher::default();
    for s in &set.sandboxes {
        h.update(format!("{s:?}").as_bytes());
        for (row, key) in s.named() {
            let tag = repo
                .read(&key)
                .map_err(|e| format!("{}: {row}: {key}: {e}", s.file))?
                .ok_or_else(|| format!("{}: {row}: {key} is not in the store", s.file))?;
            h.update(row.as_bytes());
            h.update(key.to_string().as_bytes());
            h.update(&canon_hash(&tag).0);
        }
    }
    Ok(h.finish())
}

fn extract_identity(repo: &TagRepo) -> String {
    match repo.extract_record() {
        Ok(Some(r)) => Sha256::of(r.to_text().as_bytes()).to_string(),
        _ => "none".to_owned(),
    }
}

/// The inputs of the built image of `level` under sandbox `target`.
pub fn built_inputs(
    store: &Path,
    set: &Resolved,
    level: &LevelRef,
    target: &str,
) -> Result<BuiltInputs, String> {
    let mut repo = TagRepo::open(store).map_err(|e| format!("level {}: {e}", level.stem))?;
    let mix = Mix::parse(target).map_err(|e| format!("level {}: {e}", level.stem))?;
    let revision = revision_of(store, level, &set.games_of(&mix));
    Ok(BuiltInputs {
        scenario: format!("{}:{}", level.scenario.group, level.scenario.path),
        sandbox: target.to_owned(),
        rows: rows_hash(set, &mut repo)?,
        revision,
        extract: format!(
            "{}; build {SANDBOX_BUILD_VERSION}",
            extract_identity(&repo)
        ),
    })
}

/// The store revisions a build of `level` reads (`games`: the games whose
/// tags the build's sandboxes have, [`Resolved::games_of`]): Halo 1's when
/// the level is a Halo 1 import or `games` has Halo 1, Halo 3's when the
/// level is a Halo 3 import or `games` has Halo 3, joined by `+` in that
/// order; empty for a retail level in Halo 2's own sandbox.
pub fn revision_of(store: &Path, level: &LevelRef, games: &[level_store::key::Game]) -> String {
    use level_store::key::Game as G;
    G::ALL
        .into_iter()
        .filter(|game| level.game == Some(*game) || games.contains(game))
        .map(|game| level_store::read_revision(game, store).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("+")
}

/// The id of the built image of `level` under `target`.
pub fn built_id(level: &LevelRef, built: BuiltInputs, packages: &[Loaded]) -> LevelId {
    LevelId::of(&LevelInputs {
        builders: BUILDERS_VERSION,
        level: level.stem.clone(),
        skeleton: None,
        assets: Vec::new(),
        packages: packages.iter().map(|p| p.package.id).collect::<Vec<PackageId>>(),
        built: Some(built),
    })
}

// ---- the build ----

/// Forwards a borrowed source, so one swap type serves any source.
struct Dyn<'a>(&'a mut dyn TagSource);

impl TagSource for Dyn<'_> {
    fn keys(&self) -> Vec<TagKey> {
        self.0.keys()
    }
    fn read(&mut self, key: &TagKey) -> tags::repo::Result<Option<LooseTag>> {
        self.0.read(key)
    }
    fn raw(&mut self, raw: &RawRes) -> tags::repo::Result<Vec<u8>> {
        self.0.raw(raw)
    }
    fn groups(&self) -> Vec<map::TagGroup> {
        self.0.groups()
    }
    fn low_detail_region(
        &mut self,
        key: &TagKey,
    ) -> tags::repo::Result<Option<tags::repo::LowDetail>> {
        self.0.low_detail_region(key)
    }
}

/// A map built from the store.
#[derive(Debug)]
pub struct BuiltFile {
    pub bytes: Vec<u8>,
    /// Each raw resource the build placed: (file offset, length).
    pub raw: Vec<(u64, u64)>,
    pub memory: u32,
    pub tags: usize,
    pub applied: Applied,
    pub sounds: usize,
    pub strings: usize,
    pub skies: usize,
    /// Each tag in another game's format, by the datum the build gave it.
    pub formats: tags::repo::FormatTable,
    /// The home table ([`ImageEntry::homes`]).
    pub homes: BTreeMap<u32, BTreeMap<String, String>>,
}

/// [`ImageEntry::homes`] of a set built with the ladder's `steps`.
fn home_table(set: &TagSet, steps: &[crate::facets::Step]) -> BTreeMap<u32, BTreeMap<String, String>> {
    let by_key: std::collections::HashMap<(FourCC, &str), u32> = set
        .slots
        .iter()
        .filter_map(|s| {
            let t = s.tag.as_ref()?;
            Some(((t.group, s.name.as_deref()?), t.id.0))
        })
        .collect();
    let mut out: BTreeMap<u32, BTreeMap<String, String>> = BTreeMap::new();
    for step in steps {
        if let Some(datum) = by_key.get(&(step.object.group, step.object.path.as_str())) {
            out.entry(*datum).or_default().insert(step.facet.clone(), step.home.clone());
        }
    }
    out
}

/// The file size a built image of `level` may reach, where it is not the
/// cache type's (`map::writer::cache_size_limit`): a Halo 1 campaign level is
/// served from the native campaign slots (slots 4 and 5, grown to
/// `NATIVE_CAMPAIGN_FILE_LIMIT` by `game_core::campaign_cache`, which the
/// header validator reads for it), so that is its limit. Retail's campaign
/// limit (`0x1180_0000`) holds for every other level. A store multiplayer
/// level of any game is served from slot 3, which the boot grows to
/// `NATIVE_STORE_MULTIPLAYER_FILE_LIMIT` when the store holds one. So is a
/// retail Halo 2 multiplayer level built here (`game` is `None`): it is built
/// only under another game's sandbox, which needs that game's levels in the
/// store, so slot 3 is grown for it (Zanzibar under the Halo 3 sandbox holds
/// Halo 3's weapons, effects and sounds past the 200 MiB of
/// `NATIVE_MULTIPLAYER_FILE_LIMIT`).
pub fn file_size_limit(level: &LevelRef) -> Option<u64> {
    match (level.cache_type, level.game) {
        (CacheType::Campaign, Some(level_store::key::Game::Halo1)) => {
            Some(u64::from(map::writer::NATIVE_CAMPAIGN_FILE_LIMIT))
        }
        (CacheType::Multiplayer, _) => {
            Some(u64::from(map::writer::NATIVE_STORE_MULTIPLAYER_FILE_LIMIT))
        }
        _ => None,
    }
}

/// The variants a level of another game reads of `game`'s own tags (the
/// keys under its prefix), where its entry names none
/// (docs/games/h1/asset-store.md, "Build on load").
///
/// A key's main file is the first import's copy, and a level that converts
/// it differently (each Halo 3 level's animation graphs, HUDs and
/// materials) names its own variant in its entry. A level of another game
/// (a Halo 1 level under the Halo 3 sandbox, a retail Halo 2 level) names
/// none of them, and its build would read the first import's copy of every
/// tag the sandbox places: a copy the importer has long since replaced in
/// every level of the game (the Spartan's one-resource graph the animation
/// cache cannot hold, a HUD laid out before the frame's scale).
///
/// The variants are one level's, whole: a variant's tags (a model's
/// shaders) resolve in the level that converted it, at its variants or the
/// main files, and not necessarily in another's. The level is the one that
/// names the most keys under the prefix (the most complete conversion),
/// then the first stem. A key it does not name is read at its main file, as
/// that level reads it. `own` (the level's variants) wins.
pub fn foreign_variants(
    store: &Path,
    game: level_store::key::Game,
    own: &BTreeMap<TagKey, String>,
) -> BTreeMap<TagKey, String> {
    let prefix = game.prefix();
    let named = |e: &level_store::LevelEntry| e.variants.keys().filter(|k| k.path.starts_with(prefix)).count();
    let best = level_store::LevelEntry::list_in(game, store)
        .into_iter()
        .max_by(|a, b| named(a).cmp(&named(b)).then_with(|| b.stem.cmp(&a.stem)));
    best.into_iter()
        .flat_map(|e| e.variants)
        .filter(|(k, _)| k.path.starts_with(prefix) && !own.contains_key(k))
        .collect()
}

/// Build `level` under sandbox `target` of `set` from the store's tags.
/// The map is not kept: [`assemble_sandbox`] keeps it as an image.
pub fn build_file(
    store: &Path,
    set: &Resolved,
    level: &LevelRef,
    target: &str,
) -> Result<BuiltFile, String> {
    let fail = |e: &dyn std::fmt::Display| format!("level {} under sandbox {target}: {e}", level.stem);
    let open = || {
        if level.halo1.is_some() {
            TagRepo::open(store)
        } else {
            TagRepo::for_map(store, &level.stem)
        }
    };
    let mut repo = open().map_err(|e| fail(&e))?;
    // A retail Halo 2 level is laid onto its own map when the store holds
    // it (module docs): its lossy tags stay the disc's bytes.
    let skeleton = level.halo1.is_none() && repo.has_skeleton(&level.stem);
    let mut retail = Vec::new();
    if skeleton {
        repo.reassemble(&level.stem, &mut retail).map_err(|e| fail(&e))?;
    }
    let strings = repo.strings().map_err(|e| fail(&e))?;
    let opts = BuildOptions {
        cache_type: level.cache_type,
        name: level.name.clone(),
        scenario: level.scenario.clone(),
        globals: level.globals.clone(),
        strings,
        header_template: level.header.clone(),
        low_detail: level.low_detail.clone(),
        index_word_14: level.index_word_14,
    };
    let mut roots = vec![level.globals.clone(), level.scenario.clone()];
    // The level's own picture (`level_store::picture`): no tag names it, so it
    // is a root, and the map carries it.
    if let Some(game) = level.game {
        let picture = level_store::picture::key(game, &level.name);
        if repo.file(&picture).ok().flatten().is_some() {
            roots.push(picture);
        }
    }
    let mut variants = level.variants.clone();
    let games = set.games_of(&Mix::parse(target).map_err(|e| fail(&e))?);
    let mut foreign = 0;
    for game in games.into_iter().filter(|g| level.game != Some(*g)) {
        for (k, v) in foreign_variants(store, game, &variants) {
            variants.insert(k, v);
            foreign += 1;
        }
    }
    let mut view;
    let inner: &mut dyn TagSource = if level.halo1.is_some() || foreign > 0 {
        view = level_store::View::new(&mut repo, &variants);
        &mut view
    } else {
        &mut repo
    };
    let mut src = SandboxSource::new(
        Dyn(inner),
        with_target(set, target).map_err(|e| fail(&e))?.into_owned(),
        target,
        level.scenario.clone(),
        level.globals.clone(),
    )
    .map_err(|e| fail(&e))?;
    if level.game.is_some() && level.cache_type == CacheType::Campaign {
        src.campaign_seats().map_err(|e| fail(&e))?;
    }
    let (mut tagset, tags_built, closure_tags) = if skeleton {
        // A retail level's globals keep their place and size: the player
        // numbers go in a tag of their own.
        roots.extend(src.player_numbers_apart());
        // The plain tags, to tell which the swaps changed.
        let mut plain = open().map_err(|e| fail(&e))?;
        let map = map::Map::from_reader(std::io::Cursor::new(retail)).map_err(|e| fail(&e))?;
        let (set, done) = tag_repo_build::build::onto_edited(
            tags::schema::Schema::builtin(),
            map,
            &mut plain,
            &mut src,
            &roots,
        )
        .map_err(|e| fail(&e))?;
        let tags = done.closure.tags.len();
        (set, tags, done.closure.tags)
    } else {
        let (set, report, closure) = from_source(&mut src, &roots, &opts).map_err(|e| fail(&e))?;
        if level.halo1.is_none() {
            refuse_lossy(&closure.tags).map_err(|e| fail(&e))?;
        }
        (set, report.tags, closure.tags)
    };
    tagset.file_size_limit = file_size_limit(level);
    let parts = settle(&mut tagset, &closure_tags, &mut src).map_err(|e| fail(&e))?;
    let (mut bytes, mut layout) = tagset.build().map_err(|e| fail(&e))?;
    if let Some((locales, index, blob)) = &parts.locales {
        let globals = tagset.globals;
        match tagset.tag_mut(globals).map(|t| &mut t.payload) {
            Some(TagPayload::Built(block)) => {
                locales.patch_matg(block, layout.raw[index.0], layout.raw[blob.0]);
            }
            // A retail level's globals stay where the disc has them: the
            // descriptor is written into their bytes.
            Some(TagPayload::Pinned { bytes, .. }) => {
                let mut block = Block::new(std::mem::take(bytes));
                locales.patch_matg(&mut block, layout.raw[index.0], layout.raw[blob.0]);
                *bytes = block.bytes;
            }
            _ => return Err(fail(&"the globals are neither built nor pinned")),
        }
        let first = layout.raw.clone();
        (bytes, layout) = tagset.build().map_err(|e| fail(&e))?;
        if first != layout.raw {
            return Err(fail(&"patching the locale descriptor moved the raw resources"));
        }
    }
    let bound = map::writer::max_metadata_size(level.cache_type).map_err(|e| fail(&e))?;
    if layout.memory_size > bound {
        return Err(fail(&format!(
            "tag memory {:#x} is over the bound {bound:#x} for the cache type",
            layout.memory_size
        )));
    }
    let raw = layout
        .raw
        .iter()
        .zip(&tagset.raw)
        .map(|(&at, r)| (u64::from(at), r.bytes.len() as u64))
        .collect();
    let applied = src.applied().clone();
    let formats = tag_repo_build::build::format_table(&tagset, &closure_tags);
    let homes = home_table(&tagset, src.steps());
    Ok(BuiltFile {
        bytes,
        raw,
        memory: layout.memory_size,
        tags: tags_built,
        applied,
        sounds: parts.sounds,
        strings: parts.strings,
        skies: parts.skies,
        formats,
        homes,
    })
}

/// A level built from the store's tags with no retail map under it (a Halo 1
/// or Halo 3 level, or a retail Halo 2 level whose store holds no skeleton)
/// must hold every tag it reaches exactly. The store holds every `scnr`,
/// most `sbsp` and `ltmp` and a few more with losses (blocks left empty,
/// bytes no array reaches; docs/formats/tags/tag-repo.md, "Open"), and a BSP
/// built without its collision block gives the game a null structure BSP
/// pointer at the first location. Such a level is refused by name instead.
/// A retail Halo 2 level with a skeleton is laid onto its own map
/// (`tag_repo_build::build::onto_edited`) and never comes here: its lossy
/// tags stay the disc's bytes.
pub(crate) fn refuse_lossy(tags: &[LooseTag]) -> Result<(), String> {
    let lossy: Vec<String> = tags
        .iter()
        .filter_map(|t| {
            let tr = t.tree().filter(|tr| !tr.losses.is_empty())?;
            Some(format!("{} ({})", t.key, tr.losses.join("; ")))
        })
        .collect();
    if lossy.is_empty() {
        return Ok(());
    }
    let shown: Vec<&str> = lossy.iter().take(4).map(String::as_str).collect();
    Err(format!(
        "{} of its tags are not held exactly in the store, so the map cannot be rebuilt from \
         them without a retail map under it: {}{}",
        lossy.len(),
        shown.join(", "),
        if lossy.len() > shown.len() { ", ..." } else { "" }
    ))
}

/// What [`settle`] made.
struct Parts {
    sounds: usize,
    strings: usize,
    skies: usize,
    /// The locale table and the two raw resources holding it, to patch into
    /// the globals once the layout is known.
    locales: Option<(Locales, map::build::RawId, map::build::RawId)>,
}

// `h1_store::PAYLOAD_GROUPS`: the level import refuses a level tag of one
// without its payload.
const SND: FourCC = FourCC(*b"snd!");
const UNIC: FourCC = FourCC(*b"unic");
const SKY: FourCC = FourCC(*b"sky ");

/// The farthest one point of the level can be from another: the diagonal of
/// the box round the BSPs' world bounds. 0 with no BSP. The bounds are read
/// from the root's bytes (`x_bounds` `+0x34`, `y_bounds` `+0x3c`, `z_bounds`
/// `+0x44`, `tag-defs-data/defs/sbsp.txt`), not by decoding the whole tag: the
/// definition's inferred element sizes are not all the engine's.
fn level_reach(tags: &[LooseTag]) -> Result<f32, String> {
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for t in tags.iter().filter(|t| t.key.group == FourCC(*b"sbsp")) {
        let tags::repo::Body::Tree(tree) = &t.body else {
            return Err(format!("{}: not a tree", t.key));
        };
        let root = tree
            .nodes
            .first()
            .map(|n| n.bytes.as_slice())
            .filter(|b| b.len() >= 0x4c)
            .ok_or_else(|| format!("{}: root shorter than its bounds", t.key))?;
        let f = |at: usize| f32::from_le_bytes(root[at..at + 4].try_into().expect("4"));
        for (a, at) in [0x34, 0x3c, 0x44].into_iter().enumerate() {
            let (l, h) = (f(at), f(at + 4));
            if l.is_finite() && h.is_finite() && l <= h {
                lo[a] = lo[a].min(l);
                hi[a] = hi[a].max(h);
            }
        }
    }
    if (0..3).any(|a| lo[a] > hi[a]) {
        return Ok(0.0);
    }
    Ok((0..3).map(|a| (hi[a] - lo[a]).powi(2)).sum::<f32>().sqrt())
}

/// The built block of tag `key` in `set`, taken out to be changed with the
/// set (put it back with [`put_block`]).
fn take_block(set: &mut TagSet, key: &TagKey) -> Result<(map::TagId, Block), String> {
    let id = set
        .find(key.group, &key.path)
        .ok_or_else(|| format!("{key} is not in the built set"))?;
    let entry = set.tag_mut(id).expect("found");
    match std::mem::replace(&mut entry.payload, TagPayload::Empty) {
        TagPayload::Built(b) => Ok((id, b)),
        other => {
            entry.payload = other;
            Err(format!("{key} is not a built tag"))
        }
    }
}

fn put_block(set: &mut TagSet, id: map::TagId, block: Block) {
    set.tag_mut(id).expect("taken from it").payload = TagPayload::Built(block);
}

/// The per-build parts: from the resources each stored `snd!`, `unic` and
/// `sky ` carries, the sound gestalt, the locale table and the skies' model
/// scale. A Halo 1 tag whose payload is not there or does not read is an
/// error naming it.
fn settle<S: TagSource>(
    set: &mut TagSet,
    tags: &[LooseTag],
    src: &mut SandboxSource<S>,
) -> Result<Parts, String> {
    let reach = level_reach(tags)?;
    let mut gestalt = SoundGestalt::from_set(set).map_err(|e| format!("the sound gestalt: {e}"))?;
    let mut locales = Locales::new();
    let (mut sounds, mut strings, mut skies) = (0, 0, 0);
    for t in tags {
        let g = t.key.group;
        if ![SND, UNIC, SKY].contains(&g) {
            continue;
        }
        let ours = level_store::key::Game::Halo1.owns(&t.key);
        let Some(res) = level_store::payload_of(t) else {
            if ours {
                return Err(format!("{}: the stored tag has no payload to build from", t.key));
            }
            continue;
        };
        let bytes = src
            .raw(res)
            .map_err(|e| format!("{}: its payload: {e}", t.key))?;
        let (id, mut block) = take_block(set, &t.key)?;
        let why = |what: &str| format!("{}: {what}", t.key);
        match g {
            SND => {
                tag_writers::sounds::payload::place(&bytes, &mut gestalt, set, &mut block)
                    .map_err(|e| why(&e.to_string()))?;
                sounds += 1;
            }
            UNIC => {
                let rows = tag_writers::locales::rows_of(&bytes)
                    .ok_or_else(|| why("the payload is not a string list's rows"))?;
                tag_writers::locales::place(&rows, &mut locales, set, &mut block)
                    .map_err(|e| why(&e.to_string()))?;
                strings += rows.len();
            }
            _ => {
                tag_writers::sky::place(&bytes, reach, &mut block)
                    .ok_or_else(|| why("a sky shorter than its model scale"))?;
                skies += 1;
            }
        }
        put_block(set, id, block);
    }
    if sounds > 0 {
        gestalt
            .install(set, tag_writers::sounds::gestalt::DEFAULT_NAME)
            .map_err(|e| format!("the sound gestalt: {e}"))?;
    }
    let locales = (!locales.is_empty()).then(|| {
        let index = set.add_raw(locales.index(), 4);
        let blob = set.add_raw(locales.blob().to_vec(), 4);
        (locales, index, blob)
    });
    Ok(Parts {
        sounds,
        strings,
        skies,
        locales,
    })
}

// ---- assembling ----

/// Whether `level` is a retail Halo 2 map of the store (a skeleton; a
/// Halo 1 level of the same stem does not change it) asked for in its own game: [`NATIVE`], or the sandbox with
/// no prefix.
fn retail_native(store: &Path, set: &Resolved, level: &str, sandbox: &str) -> Result<bool, String> {
    // A retail level of the name wins over a Halo 1 level of the same stem
    // (Halo 2's `beavercreek`): the map the game names is the retail one.
    let stem = level.to_ascii_lowercase();
    if crate::level::find_stem(store, &stem).is_none() {
        return Ok(false);
    }
    // A mix is Halo 2's own only when every axis is.
    let id = if Mix::is_mix(sandbox) {
        let mix = Mix::parse(sandbox).map_err(|e| err(&stem, e))?;
        let native = halo2_id(set).unwrap_or_default();
        let one = |id: &str| if id == NATIVE { native.clone() } else { id.to_owned() };
        let mix = Mix {
            hud: one(&mix.hud),
            weapons: one(&mix.weapons),
            vehicles: one(&mix.vehicles),
            bipeds: one(&mix.bipeds),
            gameplay: one(&mix.gameplay),
            campaign: one(&mix.campaign),
        };
        match mix.single() {
            Some(id) => id.to_owned(),
            None => return Ok(false),
        }
    } else {
        sandbox.to_owned()
    };
    Ok(id == NATIVE || set.get(&id).is_some_and(|s| s.prefix.is_empty()))
}

fn err(level: &str, e: impl std::fmt::Display) -> String {
    format!("level {level}: {e}")
}

/// The image of `req.level` under `req.sandbox`: a hit, or built and kept.
/// See the module docs.
pub fn assemble_sandbox(req: &Request<'_>) -> Result<Assembled, String> {
    // A retail Halo 2 level in its own game is the disc's bytes (or the
    // packages' image), as before.
    if retail_native(req.store, req.sandboxes, req.level, req.sandbox)? {
        let l = crate::level::assemble(req.store, req.images, req.packages, req.level)?;
        let id = l.id;
        let sandbox = req
            .sandboxes
            .sandboxes
            .iter()
            .find(|s| s.prefix.is_empty())
            .map(|s| s.id.clone())
            .unwrap_or_default();
        return Ok(Assembled {
            level: l.name,
            sandbox,
            id,
            image: l.image,
            map_id: l.map_id,
            built: l.report.is_some(),
            applied: Applied::default(),
            entry: None,
        });
    }
    let level = level_ref(req.store, req.level)?;
    let target = target_of(req.sandbox, &level, req.sandboxes)?;
    let sandboxes = with_target(req.sandboxes, &target)?;
    let inputs = built_inputs(req.store, req.sandboxes, &level, &target)?;
    let revision = inputs.revision.clone();
    let id = built_id(&level, inputs, req.packages);
    let raw_root = req.store.join("raw");
    let entry_of = |s: &crate::sandbox::Sandbox| -> Result<ImageEntry, String> {
        let starting = s
            .starting
            .iter()
            .filter_map(|role| match s.roles.get(role) {
                Some(crate::sandbox::Row::Tag(p)) => Some(p.key.to_string()),
                _ => None,
            })
            .collect();
        Ok(ImageEntry {
            level: level.stem.clone(),
            sandbox: s.id.clone(),
            health: game_word(s.health).into(),
            hud: game_word(s.hud).into(),
            movement: game_word(s.movement).into(),
            revision: revision.clone(),
            starting,
            formats: BTreeMap::new(),
            homes: BTreeMap::new(),
        })
    };
    let sandbox = sandboxes
        .get(&target)
        .ok_or_else(|| err(&level.stem, format!("sandbox {target} is not in the set")))?;
    if let (Some((image, _)), Some(entry)) = (
        open_image(req.images, &raw_root, &id),
        read_entry(req.images, &id),
    ) {
        touch(&image.extents);
        return Ok(Assembled {
            level: level.stem,
            sandbox: target,
            id,
            image: Some(image),
            map_id: None,
            built: false,
            applied: Applied::default(),
            entry: Some(entry),
        });
    }
    let built = build_file(req.store, req.sandboxes, &level, &target)?;
    let (skel, ext) = split(&built.bytes, &Extents::default(), &built.raw, &mut |b| {
        put_raw(&raw_root, b)
    })
    .map_err(|e| err(&level.stem, e))?;
    let mut entry = entry_of(sandbox)?;
    entry.formats = built.formats.words();
    entry.homes = built.homes.clone();
    std::fs::create_dir_all(req.images).map_err(|e| err(&level.stem, e))?;
    content::store::write_atomic(
        &entry_path(req.images, &id),
        &serde_json::to_vec(&entry).map_err(|e| err(&level.stem, e))?,
    )
    .map_err(|e| err(&level.stem, e))?;
    let image = write_image(req.images, &id, &skel, &ext).map_err(|e| err(&level.stem, e))?;
    Ok(Assembled {
        level: level.stem,
        sandbox: target,
        id,
        image: Some(image),
        map_id: None,
        built: true,
        applied: built.applied,
        entry: Some(entry),
    })
}

/// Start the build for (level, sandbox) now, so the open that follows is a
/// hit: what the lobby calls when the map or the sandbox is chosen. Returns
/// the assembly, or why it failed.
pub fn warm(req: &Request<'_>) -> Result<Assembled, String> {
    assemble_sandbox(req)
}

/// Delete the images whose recorded store revision is not `revision`
/// (`<store>/halo1/revision`, `None` when the store has none): what
/// `h2 import halo1` and `h2 tags extract` do after they change the store.
/// An image that read no Halo 1 tag records an empty revision and stays.
/// Returns the ids deleted.
pub fn sweep(images: &Path, revision: Option<&str>) -> Vec<LevelId> {
    let mut gone = Vec::new();
    let Ok(dir) = std::fs::read_dir(images) else {
        return gone;
    };
    let ids: BTreeSet<LevelId> = dir
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            name.strip_suffix(&format!(".{ENTRY_EXT}"))?.parse().ok()
        })
        .collect();
    for id in ids {
        let Some(entry) = read_entry(images, &id) else {
            continue;
        };
        if entry.revision.is_empty() || Some(entry.revision.as_str()) == revision {
            continue;
        }
        let (sp, xp) = image_paths(images, &id);
        // The table first: without it the image is not used.
        if std::fs::remove_file(&xp).is_ok() {
            let _ = std::fs::remove_file(&sp);
            let _ = std::fs::remove_file(entry_path(images, &id));
            gone.push(id);
        }
    }
    gone
}

// ---- the vfs level backend's builds ----

/// Told each level the backend loads: its file name, and the entry of the
/// image it serves (`None` when it serves the inner backend's file).
pub type OnServed = Arc<dyn Fn(&str, Option<&ImageEntry>) + Send + Sync>;

/// The levels of the store under every sandbox, for
/// [`vfs::level_map::LevelMapBackend`].
///
/// The backend names a level by its map file's name: the game opens
/// `maps\<basename of the scenario path>.map`. That is the level's map name
/// (its game and stem, `halo1_a30`, `level_store::key::Game::map_name`), its
/// bare stem, or, for a Halo 1 level whose stem is another (a Custom Edition
/// map's file name), the stem whose scenario has that basename.
///
/// | The name | Served |
/// |---|---|
/// | no level of the store | the inner backend's file (`Ok(None)`) |
/// | a retail Halo 2 level in its own game, or one that is not a campaign or multiplayer map (`mainmenu`, `shared`) | the inner backend's file |
/// | any other pair | [`assemble_sandbox`]'s image |
pub struct SandboxLevels {
    store: PathBuf,
    images: PathBuf,
    sandboxes: Resolved,
    packages: Arc<[Loaded]>,
    on_served: Option<OnServed>,
}

impl SandboxLevels {
    /// The levels of the store at `store`, images under `images`.
    pub fn new(
        store: PathBuf,
        images: PathBuf,
        sandboxes: Resolved,
        packages: impl Into<Arc<[Loaded]>>,
    ) -> Self {
        Self {
            store,
            images,
            sandboxes,
            packages: packages.into(),
            on_served: None,
        }
    }

    /// The levels of the store at `store` under the sandboxes of the set
    /// `packages` (its `sandbox` items), resolved against the store, as the
    /// game boots them. Lines say what was dropped: a sandbox item that does
    /// not read, a row whose tag the store lacks.
    pub fn for_set(
        store: PathBuf,
        images: PathBuf,
        packages: impl Into<Arc<[Loaded]>>,
    ) -> Result<(Self, Vec<String>), String> {
        let packages = packages.into();
        let (set, mut lines) = crate::sandbox::of_set(&packages);
        let sandboxes = crate::sandbox::resolve_in(set, &store)?;
        lines.extend(
            sandboxes
                .unavailable
                .iter()
                .map(|(file, row, key)| format!("{file}: {row}: {key} is not in the store; the row is dropped")),
        );
        Ok((Self::new(store, images, sandboxes, packages), lines))
    }

    /// [`SandboxLevels::for_set`] over the store's tag keys as given (the
    /// index `h2 import` wrote), without scanning the store.
    pub fn for_set_keys(
        store: PathBuf,
        images: PathBuf,
        packages: impl Into<Arc<[Loaded]>>,
        keys: &std::collections::BTreeSet<tags::repo::TagKey>,
    ) -> Result<(Self, Vec<String>), String> {
        let packages = packages.into();
        let (set, mut lines) = crate::sandbox::of_set(&packages);
        let sandboxes = crate::sandbox::resolve_keys(set, keys)?;
        lines.extend(
            sandboxes
                .unavailable
                .iter()
                .map(|(file, row, key)| format!("{file}: {row}: {key} is not in the store; the row is dropped")),
        );
        Ok((Self::new(store, images, sandboxes, packages), lines))
    }

    /// Tell `f` each level loaded and the entry of the image it is served
    /// from: what the game's health model and HUD follow.
    pub fn on_served(mut self, f: OnServed) -> Self {
        self.on_served = Some(f);
        self
    }

    /// The stem of the level the map file `name` is, when the backend
    /// builds it: `None` when the inner backend's file is served (see the
    /// type's table).
    pub fn built_stem(&self, name: &str, sandbox: &str) -> Result<Option<String>, String> {
        let Some(stem) = self.stem_of(name)? else {
            return Ok(None);
        };
        // A retail level of the same name (Halo 2's `beavercreek`) is the
        // map the game names: the imported level of that stem is not
        // reached by it.
        let retail = crate::level::find_stem(&self.store, &stem).is_some();
        if !retail
            && level_store::LevelEntry::read(&self.store, &stem)
            .map_err(|e| err(&stem, e))?
            .is_some()
        {
            return Ok(Some(stem));
        }
        // A retail level: built only in another game's sandbox, and only
        // when it is a level the game starts.
        if retail_native(&self.store, &self.sandboxes, &stem, sandbox)? {
            return Ok(None);
        }
        let l = level_ref(&self.store, &stem)?;
        Ok(matches!(l.cache_type, CacheType::Campaign | CacheType::Multiplayer).then_some(stem))
    }

    /// The store's stem for the map file `name`; `None` when the store has
    /// no such level.
    fn stem_of(&self, name: &str) -> Result<Option<String>, String> {
        let name = name.to_ascii_lowercase();
        // A level's map name has its game in it (`halo3_zanzibar`,
        // `halo1_a30`): the level of that game, whatever retail map or
        // other game's level holds the bare stem.
        if let Some((game, bare)) = level_store::key::split_map_name(&name) {
            if level_store::LevelEntry::read_in(game, &self.store, bare)
                .map_err(|e| err(&name, e))?
                .is_some()
            {
                return Ok(Some(format!("{}/{bare}", game.dir())));
            }
        }
        if level_store::LevelEntry::read(&self.store, &name)
            .map_err(|e| err(&name, e))?
            .is_some()
            || crate::level::find_stem(&self.store, &name).is_some()
        {
            return Ok(Some(name));
        }
        Ok(level_store::LevelEntry::list(&self.store)
            .into_iter()
            .find(|e| {
                e.scenario
                    .path
                    .rsplit('\\')
                    .next()
                    .is_some_and(|b| b.eq_ignore_ascii_case(&name))
            })
            .map(|e| e.stem))
    }

    fn told(&self, name: &str, entry: Option<&ImageEntry>) {
        if let Some(f) = &self.on_served {
            f(name, entry);
        }
    }

    /// The ids of the sandboxes the set offers, in the set's order: every
    /// axis of a mix must name one ([`Resolved::compose`]), so the game's
    /// Sandbox rows list no other.
    pub fn offered(&self) -> Vec<String> {
        self.sandboxes.sandboxes.iter().map(|s| s.id.clone()).collect()
    }

    /// Shared, as the backend takes it.
    pub fn shared(self) -> vfs::level_map::SharedBuilds {
        vfs::level_map::SharedBuilds(Arc::new(std::sync::Mutex::new(self)))
    }

    fn request<'a>(&'a self, level: &'a str, sandbox: &'a str) -> Request<'a> {
        Request {
            store: &self.store,
            images: &self.images,
            level,
            sandbox,
            sandboxes: &self.sandboxes,
            packages: &self.packages,
        }
    }

    fn image_of(a: Assembled) -> Option<vfs::store_map::LevelImage> {
        a.image.map(|i| vfs::store_map::LevelImage {
            id: a.id.to_string(),
            skeleton: i.skeleton,
            extents: i.extents,
        })
    }
}

impl vfs::level_map::LevelBuilds for SandboxLevels {
    fn id(&mut self, level: &str, sandbox: &str) -> Result<Option<String>, String> {
        let Some(stem) = self.built_stem(level, sandbox)? else {
            return Ok(None);
        };
        let l = level_ref(&self.store, &stem)?;
        let target = target_of(sandbox, &l, &self.sandboxes)?;
        let inputs = built_inputs(&self.store, &self.sandboxes, &l, &target)?;
        Ok(Some(built_id(&l, inputs, &self.packages).to_string()))
    }

    fn image(
        &mut self,
        level: &str,
        sandbox: &str,
    ) -> Result<Option<vfs::store_map::LevelImage>, String> {
        let Some(stem) = self.built_stem(level, sandbox)? else {
            self.told(level, None);
            return Ok(None);
        };
        let a = assemble_sandbox(&self.request(&stem, sandbox))?;
        self.told(level, a.entry.as_ref());
        Ok(Self::image_of(a))
    }

    /// [`assemble_sandbox`] for the pair over owned copies of the set, so
    /// it runs without the backend's lock. It tells no one what was served:
    /// the level is not loaded until the game opens it, which then hits
    /// the image built here.
    fn build_job(
        &mut self,
        level: &str,
        sandbox: &str,
    ) -> Result<Option<vfs::level_map::BuildJob>, String> {
        let Some(stem) = self.built_stem(level, sandbox)? else {
            return Ok(None);
        };
        let (store, images) = (self.store.clone(), self.images.clone());
        let (sandboxes, packages) = (self.sandboxes.clone(), Arc::clone(&self.packages));
        let sandbox = sandbox.to_owned();
        Ok(Some(Box::new(move || {
            assemble_sandbox(&Request {
                store: &store,
                images: &images,
                level: &stem,
                sandbox: &sandbox,
                sandboxes: &sandboxes,
                packages: &packages,
            })
            .map(|_| ())
        })))
    }
}

//! Levels built from the tag store for one sandbox
//! (docs/games/h1/asset-store.md, "Build on load").
//!
//! [`assemble_sandbox`] is [`crate::level::assemble`] for a (level, sandbox)
//! pair. A level of the store is either a retail Halo 2 map (its manifest and
//! exported tags) or a level entry under `<store>/<game>/levels/`.
//! Every campaign and multiplayer image starts with a fresh tag set, including Halo 2
//! levels under their native sandbox.
//!
//! ```text
//! scenario + globals + implicit resources -> SandboxSource -> tag closure
//!   -> from_source -> sound gestalt, locale tables and sky scale
//!   -> TagSet::build_resources -> package overlay
//!   -> <images>/<LevelId>.{img,extents,entry}
//! ```
//!
//! The [`LevelId`] names its inputs ([`content::BuiltInputs`]): the scenario's
//! key, the sandbox's id and the hash of its resolved rows (each row's key and
//! the content hash of its tag), the store's revision of each imported game
//! the build reads ([`revision_of`]), the identity of
//! `extract.toml`, the builder version and the package set. A changed input
//! is a new id, so a stale image is never served; nothing is compared at
//! open beyond the id. [`sweep`] drops images whose recorded revisions are not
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
use hostfs::PathExt;
use tag_writers::sounds::SoundGestalt;
use tag_writers::locales::Locales;
use map::build::{Block, TagPayload, TagSet};
use map::{CacheType, FourCC};
use serde::{Deserialize, Serialize};
use tag_repo_build::build::from_source;
use tags::repo::{LooseTag, RawRes, StoreFile, TagKey, TagRepo, TagSource};
use tags::repo::skeleton::ImageFiles;
use tag_repo_build::BuildOptions;

use crate::base::Base;
use crate::build::Loaded;
use crate::builders::BUILDERS_VERSION;
use crate::level::{Image, image_paths, open_image, touch, write_image};
use crate::sandbox::Resolved;
use crate::sandbox_source::{Applied, SandboxSource};
use vfs::level_map::{Mix, SandboxOffer};

pub use vfs::level_map::NATIVE;

pub mod preview;
mod resources;
mod shared_geo;
pub mod size;
mod variant;
pub use preview::Serves;

/// The version of this build's own steps (the swaps, the per-build parts):
/// part of every built image's id.
pub const SANDBOX_BUILD_VERSION: u32 = 45;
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
    /// That sandbox's physics (`halo1`, `halo2`, `halo3`): what moves
    /// everything in the match (`sim_objects::movement::physics`); empty is
    /// Halo 2's.
    #[serde(default)]
    pub movement: String,
    /// That sandbox's rules, by the same words
    /// (`sim_objects::movement::model`); empty is Halo 2's.
    #[serde(default)]
    pub rules: String,
    /// The store revisions the image was built from ([`revision_of`]):
    /// `<store>/halo1/revision`, and for a Halo 3 level
    /// `<store>/halo3/revision` too; empty when it read no imported tag.
    pub revision: String,
    /// The same revisions by game folder (`halo1`, `halo3`): what each
    /// game's store held when the image was built. [`sweep`] compares each
    /// against the store separately. Empty for an image that read no
    /// imported tag.
    #[serde(default)]
    pub revisions: BTreeMap<String, String>,
    /// [`BUILDERS_VERSION`] when the image was built.
    #[serde(default)]
    pub builders: u32,
    /// [`SANDBOX_BUILD_VERSION`] when the image was built.
    #[serde(default)]
    pub build: u32,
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
    /// The package choices already in this multiplayer image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_items: Option<crate::ServedMap>,
}

impl ImageEntry {
    /// The image's format table ([`ImageEntry::formats`]); a word no
    /// format has is an error naming the tag.
    pub fn format_table(&self) -> Result<tags::repo::FormatTable, String> {
        tags::repo::FormatTable::from_words(self.formats.iter().map(|(d, w)| (*d, w.as_str())))
    }
}

/// `<images>/<id>.entry`.
pub fn entry_path(images: &Path, id: &LevelId) -> PathBuf {
    images.join(format!("{id}.{ENTRY_EXT}"))
}

/// The entry of the image `id`, if it has one that reads.
pub fn read_entry(images: &Path, id: &LevelId) -> Option<ImageEntry> {
    serde_json::from_slice(&hostfs::read(entry_path(images, id)).ok()?).ok()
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
    /// An imported level's native sandbox;
    /// `None` for a retail Halo 2 map.
    pub halo1: Option<String>,
    /// The game whose store folder holds an imported level's entry; `None`
    /// for a retail Halo 2 map.
    pub game: Option<level_store::key::Game>,
    /// Keys read from a variant file instead of the main one.
    pub variants: BTreeMap<TagKey, String>,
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
        low_detail: None,
        index_word_14: 0,
    }
}

/// The globals every build starts from when the level names none.
pub const DEFAULT_GLOBALS: &str = "globals\\globals";

/// The level `stem` of the store at `store`: a retail Halo 2 map (its
/// manifest) or an imported level (its store entry); neither is an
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
                "the store at {} has no manifest or imported entry for level {stem}",
                store.display()
            )
        })?;
    let cache_type = match entry.kind {
        level_store::LevelKind::Campaign => CacheType::Campaign,
        level_store::LevelKind::Multiplayer => CacheType::Multiplayer,
    };
    let m = repo.gameplay_manifest(cache_type).map_err(|e| format!("level {stem}: {e}"))?;
    let mut variants: BTreeMap<TagKey, String> = m
        .tags
        .into_iter()
        .filter_map(|(k, v)| Some((k, v?)))
        .collect();
    variants.extend(entry.variants.clone());
    Ok(LevelRef {
        scenario: entry.scenario.clone(),
        globals: m.globals.unwrap_or(globals),
        cache_type,
        name: qualified.unwrap_or_else(|| stem.clone()),
        halo1: Some(entry.sandbox.clone()),
        game: Some(game),
        variants,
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
    /// The image opened, when this call had its parts in hand: a campaign
    /// level's are 200 MB to inflate again.
    pub file: Option<Arc<StoreFile>>,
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
    let set = set.for_cache(level.cache_type);
    let native = || match &level.halo1 {
        Some(id) => Ok(id.clone()),
        None => halo2_id(set)
            .ok_or_else(|| format!("level {}: no sandbox has no prefix (Halo 2's)", level.stem)),
    };
    if Mix::is_mix(req_sandbox) {
        let mix = Mix::parse(req_sandbox).map_err(|e| format!("level {}: {e}", level.stem))?;
        // Discard the other mode's choices before resolving the image key.
        let mix = if level.cache_type == CacheType::Campaign {
            mix.for_campaign()
        } else {
            mix.for_multiplayer()
        };
        let mix = if mix.axes().iter().any(|(_, id)| *id == NATIVE) {
            mix.resolve_native(&native()?)
        } else {
            mix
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

/// Slot checks run on the game thread. Keep one successful conversion per
/// resolved key, shared by all levels. Fingerprint the bytes every time so
/// same-size edits, atomic replacements and read failures stay visible.
/// The file digest is private to the cache. LevelId uses the canonical hash.
#[derive(Clone, Default)]
struct InputHashes {
    rows: BTreeMap<TagKey, (Sha256, Sha256)>,
    extract: Option<(Sha256, Sha256)>,
}

impl InputHashes {
    fn row(&mut self, repo: &TagRepo, key: &TagKey) -> tags::repo::Result<Option<Sha256>> {
        let Some(bytes) = repo.file(key)? else {
            return Ok(None);
        };
        let file = Sha256::of(&bytes);
        if let Some(&(previous, hash)) = self.rows.get(key)
            && previous == file
        {
            return Ok(Some(hash));
        }
        let hash = canon_hash(&repo.decode_file(key, &bytes)?);
        self.rows.insert(key.clone(), (file, hash));
        Ok(Some(hash))
    }

    fn extract(&mut self, repo: &TagRepo) -> Option<Sha256> {
        let text = hostfs::read_to_string(repo.root().join(tags::repo::store::EXTRACT_FILE)).ok()?;
        let file = Sha256::of(text.as_bytes());
        if let Some((previous, hash)) = self.extract
            && previous == file
        {
            return Some(hash);
        }
        let record = tags::repo::ExtractRecord::parse(&text).ok()?;
        let hash = Sha256::of(record.to_text().as_bytes());
        self.extract = Some((file, hash));
        Some(hash)
    }
}

/// The hash of the resolved rows of every sandbox: each sandbox's rows and
/// each row's tag by its content hash.
pub fn rows_hash(set: &Resolved, repo: &mut TagRepo) -> Result<Sha256, String> {
    rows_hash_with(set, repo, &mut InputHashes::default())
}

fn rows_hash_with(set: &Resolved, repo: &TagRepo, hashes: &mut InputHashes) -> Result<Sha256, String> {
    let mut h = Hasher::default();
    for s in set.sources() {
        h.update(format!("{s:?}").as_bytes());
        for (row, key) in s.named() {
            if !set.uses_row(s, &row) {
                continue;
            }
            let hash = hashes
                .row(repo, &key)
                .map_err(|e| format!("{}: {row}: {key}: {e}", s.file))?
                .ok_or_else(|| format!("{}: {row}: {key} is not in the store", s.file))?;
            h.update(row.as_bytes());
            h.update(key.to_string().as_bytes());
            h.update(&hash.0);
        }
    }
    Ok(h.finish())
}

/// The inputs of the built image of `level` under sandbox `target`.
pub fn built_inputs(
    store: &Path,
    set: &Resolved,
    level: &LevelRef,
    target: &str,
) -> Result<BuiltInputs, String> {
    built_inputs_with(store, set, level, target, &mut InputHashes::default())
}

fn built_inputs_with(
    store: &Path,
    set: &Resolved,
    level: &LevelRef,
    target: &str,
    hashes: &mut InputHashes,
) -> Result<BuiltInputs, String> {
    let set = set.for_cache(level.cache_type);
    let repo = TagRepo::open(store).map_err(|e| format!("level {}: {e}", level.stem))?;
    let mix = Mix::parse(target).map_err(|e| format!("level {}: {e}", level.stem))?;
    let revision = revision_of(store, level, &set.games_of(&mix));
    Ok(BuiltInputs {
        scenario: format!("{}:{}", level.scenario.group, level.scenario.path),
        sandbox: target.to_owned(),
        rows: rows_hash_with(set, &repo, hashes)?,
        revision,
        extract: format!(
            "{}; build {SANDBOX_BUILD_VERSION}{}",
            hashes.extract(&repo).map_or_else(|| "none".to_owned(), |hash| hash.to_string()),
            crate::hud_design::Designs::fingerprint(store)?
        ),
    })
}

/// The store revisions a build of `level` reads (`games`: the games whose
/// tags the build's sandboxes have, [`Resolved::games_of`]): the level's
/// store game and each game in `games`, joined by `+` in registry order.
/// Empty for a retail level in Halo 2's own sandbox.
pub fn revision_of(store: &Path, level: &LevelRef, games: &[level_store::key::Game]) -> String {
    use level_store::key::Game as G;
    G::all()
        .into_iter()
        .filter(|game| level.game == Some(*game) || games.contains(game))
        .map(|game| level_store::read_revision(game, store).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("+")
}

/// The id of the built image of `level` under `target`.
pub fn built_id(level: &LevelRef, built: BuiltInputs, packages: &[Loaded]) -> LevelId {
    image_id(level, built, packages, None)
}

fn image_id(level: &LevelRef, built: BuiltInputs, packages: &[Loaded], variant: Option<&str>) -> LevelId {
    LevelId::of(&LevelInputs {
        builders: BUILDERS_VERSION,
        level: level.stem.clone(),
        skeleton: None,
        assets: variant
            .map(|key| ("variant:recipe".to_owned(), Sha256::of(key.as_bytes())))
            .into_iter()
            .chain(crate::level::bumps_of(packages))
            .collect(),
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

/// Whether the game binds cache slots as views of their sources
/// (`map-copy.alias`), as the boot read it ([`set_slot_views`]). On until
/// told, as the switch is.
static SLOT_VIEWS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Sets whether the game process binds slot views (`map-copy.alias` with
/// `map-copy.direct`), which raises a store campaign's limit
/// ([`file_size_limit`]). The boot sets it before any level is built.
pub fn set_slot_views(on: bool) {
    SLOT_VIEWS.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// The file size a built image of `level` may reach, where it is not the
/// cache type's (`map::writer::cache_size_limit`): a store campaign level is
/// served from the native campaign slots (slots 4 and 5, grown by
/// `game_core::campaign_cache`, which the header validator reads for it), so
/// their row is its limit: `VIEW_STORE_CAMPAIGN_FILE_LIMIT` (1,000 MiB) when
/// the slots are bound as views of their sources ([`set_slot_views`]), else
/// `NATIVE_STORE_CAMPAIGN_FILE_LIMIT` (`map::writer::store_campaign_file_limit`).
/// A build over it fails naming the level and the limit. This includes
/// Halo 2 scenarios rebuilt from their manifests. A store multiplayer
/// level of any game is served from slot 3, which the boot grows to
/// `NATIVE_STORE_MULTIPLAYER_FILE_LIMIT` when the store holds one. So is a
/// retail Halo 2 multiplayer level built here (`game` is `None`): it is built
/// only under another game's sandbox, which needs that game's levels in the
/// store, so slot 3 is grown for it (Zanzibar under the Halo 3 sandbox holds
/// Halo 3's weapons, effects and sounds past the 200 MiB of
/// `NATIVE_MULTIPLAYER_FILE_LIMIT`).
pub fn file_size_limit(level: &LevelRef) -> Option<u64> {
    match level.cache_type {
        CacheType::Campaign => Some(u64::from(map::writer::store_campaign_file_limit(
            SLOT_VIEWS.load(std::sync::atomic::Ordering::Relaxed),
        ))),
        CacheType::Multiplayer => {
            Some(u64::from(map::writer::NATIVE_STORE_MULTIPLAYER_FILE_LIMIT))
        }
        _ => None,
    }
}

/// Resolve shared tags per mode, including extra assets a sandbox brings
/// into a level of its own game. Explicit level choices always win.
pub(super) fn sandbox_variants(
    store: &Path,
    game: level_store::key::Game,
    level_game: Option<level_store::key::Game>,
    mode: CacheType,
    own: &BTreeMap<TagKey, String>,
) -> Result<BTreeMap<TagKey, String>, String> {
    let kind = match mode {
        CacheType::Campaign => level_store::LevelKind::Campaign,
        _ => level_store::LevelKind::Multiplayer,
    };
    let mut copies = level_store::index::sandbox_copies(game, store, kind, level_game)
        .map_err(|e| format!("{} tag index: {e}", game.dir()))?;
    copies.retain(|k, _| game.owns(k) && !own.contains_key(k));
    Ok(copies)
}

/// Build `level` under sandbox `target` of `set` from the store's tags.
/// The map is not kept: [`assemble_sandbox`] keeps it as an image.
pub fn build_file(
    store: &Path,
    set: &Resolved,
    level: &LevelRef,
    target: &str,
) -> Result<BuiltFile, String> {
    build_file_inner(store, set, level, target, None, false, None)
}

/// Studio previews the same graph as Play, including a held weapon even
/// when no object on the level spawns it.
pub fn build_hud_file(
    store: &Path,
    set: &Resolved,
    level: &LevelRef,
    target: &str,
    weapon: &TagKey,
    editor: bool,
) -> Result<BuiltFile, String> {
    build_file_inner(store, set, level, target, Some(weapon), editor, None)
}

/// Resolve a Studio map's scenario edits before walking the level closure.
/// New palette entries bring their own models, materials and collision.
/// The source level and runtime image cache are left alone.
pub fn build_custom_file(
    store: &Path,
    set: &Resolved,
    level: &LevelRef,
    target: &str,
    name: &str,
    edits: crate::edits::EditFile,
) -> Result<BuiltFile, String> {
    if edits.keys().iter().any(|key| key != &level.scenario) {
        return Err(format!("only {} may be edited", level.scenario));
    }
    build_file_inner(store, set, level, target, None, false, Some((name, edits)))
}

fn build_file_inner(
    store: &Path,
    set: &Resolved,
    level: &LevelRef,
    target: &str,
    weapon: Option<&TagKey>,
    editor: bool,
    custom: Option<(&str, crate::edits::EditFile)>,
) -> Result<BuiltFile, String> {
    let (name, edits) = custom.unzip();
    let Prepared { mut tagset, tags, parts, applied, formats, homes } =
        prepare(store, set, level, target, weapon, editor, edits)?;
    if let Some(name) = name {
        // The game opens maps/<scenario basename>.map even when Studio
        // launched the copy by its new cache name. Keep the source's
        // namespace but give the built scenario its own identity.
        let path = match tagset.scenario_path.rsplit_once('\\') {
            Some((dir, _)) => format!("{dir}\\{name}"),
            None => name.to_owned(),
        };
        let root = tagset.slots.get_mut(tagset.scenario.index()).ok_or("missing scenario slot")?;
        root.name = Some(path.clone());
        tagset.scenario_path = path;
        tagset.name = name.to_owned();
    }
    let (bytes, layout) = tagset.build().map_err(|e| build_error(level, target, e))?;
    check_layout(level, target, &layout)?;
    let raw = layout
        .raw
        .iter()
        .zip(&tagset.raw)
        .map(|(&at, r)| (u64::from(at), r.bytes.len() as u64))
        .collect();
    Ok(BuiltFile {
        bytes,
        raw,
        memory: layout.memory_size,
        tags,
        applied,
        sounds: parts.sounds,
        strings: parts.strings,
        skies: parts.skies,
        formats,
        homes,
    })
}

struct Prepared {
    tagset: TagSet,
    tags: usize,
    parts: Parts,
    applied: Applied,
    formats: tags::repo::FormatTable,
    homes: BTreeMap<u32, BTreeMap<String, String>>,
}

fn build_error(level: &LevelRef, target: &str, e: impl std::fmt::Display) -> String {
    format!("level {} under sandbox {target}: {e}", level.stem)
}

fn check_layout(level: &LevelRef, target: &str, layout: &map::build::BuildLayout) -> Result<(), String> {
    let fail = |e: &dyn std::fmt::Display| build_error(level, target, e);
    let bound = map::writer::max_metadata_size(level.cache_type).map_err(|e| fail(&e))?;
    if layout.memory_size > bound {
        return Err(fail(&format!(
            "tag memory {:#x} is over the bound {bound:#x} for the cache type (the tag arena grows by {:#x}, map::arena::GROWTH)",
            layout.memory_size,
            map::arena::GROWTH
        )));
    }
    Ok(())
}

/// Common closure and per-level fixups for the export and runtime paths.
fn prepare(
    store: &Path,
    set: &Resolved,
    level: &LevelRef,
    target: &str,
    extra_root: Option<&TagKey>,
    editor: bool,
    edits: Option<crate::edits::EditFile>,
) -> Result<Prepared, String> {
    let set = set.for_cache(level.cache_type);
    let fail = |e: &dyn std::fmt::Display| build_error(level, target, e);
    let mut repo = if level.game.is_some() {
        TagRepo::open(store)
    } else {
        TagRepo::for_map(store, &level.stem)
    }.map_err(|e| fail(&e))?;
    let strings = repo.strings().map_err(|e| fail(&e))?;
    let opts = BuildOptions {
        cache_type: level.cache_type,
        name: level.name.clone(),
        scenario: level.scenario.clone(),
        globals: level.globals.clone(),
        strings,
        header_template: None,
        low_detail: level.low_detail.clone(),
        index_word_14: level.index_word_14,
    };
    let mut roots = vec![level.globals.clone(), level.scenario.clone()];
    roots.extend(extra_root.cloned());
    // Sound headers carry indices, not references, into this table.
    let gestalt = TagKey::new(FourCC(*b"ugh!"), tag_writers::sounds::gestalt::DEFAULT_NAME);
    if repo.file(&gestalt).map_err(|e| fail(&e))?.is_some() {
        roots.push(gestalt);
    }
    // The level's own picture (`level_store::picture`): no tag names it, so it
    // is a root, and the map carries it.
    if let Some(game) = level.game {
        let picture = level_store::picture::key(game, &level.name);
        if repo.file(&picture).ok().flatten().is_some() {
            roots.push(picture);
        }
    }
    let mut variants = level.variants.clone();
    let base_count = variants.len();
    let games = set.games_of(&Mix::parse(target).map_err(|e| fail(&e))?);
    for game in games {
        let extra = sandbox_variants(store, game, level.game, level.cache_type, &variants)
            .map_err(|e| fail(&e))?;
        variants.extend(extra);
    }
    if level.game.is_some() {
        // A wide render companion is stored beside its BSP. The guest scenario
        // names the BSP only, so the build adds the companion to its roots.
        let mut view = level_store::View::new(&mut repo, &variants);
        if let Some(scenario) = view.read(&level.scenario).map_err(|e| fail(&e))? {
            for bsp in scenario.references().into_iter().filter(|key| key.group.0 == *b"sbsp") {
                let wide = TagKey::new(FourCC(*b"wgeo"), bsp.path);
                if view.read(&wide).map_err(|e| fail(&e))?.is_some() && !roots.contains(&wide) {
                    roots.push(wide);
                }
            }
        }
    }
    let mut view;
    let inner: &mut dyn TagSource = if level.halo1.is_some() || variants.len() > base_count {
        view = level_store::View::new(&mut repo, &variants);
        &mut view
    } else {
        &mut repo
    };
    if editor {
        // Give Look and Whole piece the same names to bind in each local
        // preview. Pull in the artwork, never another game's player unit.
        // On a normal level build only the saved references enter the graph.
        let mut panels = BTreeSet::new();
        for source in &set.sandboxes {
            let unit = if level.cache_type == CacheType::Campaign {
                &source.player_campaign
            } else {
                &source.player_multiplayer
            };
            if let Some(player) = inner.read(unit).map_err(|e| fail(&e))? {
                panels.extend(player.references().into_iter().filter(|k| k.group.0 == *b"nhdt"));
            }
        }
        let mut art = BTreeSet::new();
        for panel in panels {
            if let Some(hud) = inner.read(&panel).map_err(|e| fail(&e))? {
                art.extend(hud.references().into_iter()
                    .filter(|k| k.group.0 == *b"bitm" || k.group.0 == *b"shad"));
            }
        }
        roots.extend(art);
    }
    let mut edited;
    let inner: &mut dyn TagSource = if let Some(file) = edits {
        edited = crate::edits::Edited::new(Dyn(inner), vec![file])
            .map_err(|problems| crate::edits::problems_text(&problems))?;
        let problems = edited.check();
        if !problems.is_empty() {
            return Err(crate::edits::problems_text(&problems));
        }
        &mut edited
    } else {
        inner
    };
    let mut src = SandboxSource::new(
        Dyn(inner),
        with_target(set, target).map_err(|e| fail(&e))?.into_owned(),
        target,
        level.scenario.clone(),
        level.globals.clone(),
    )
    .map_err(|e| fail(&e))?;
    if level.game.is_none() {
        // A retail Halo 2 level reads each template from its own map's copy
        // (`TagRepo::for_map`); the Halo 1 shaders it holds are built on the
        // store's main files (`sandbox_source::templates`).
        let main = TagRepo::open(store).map_err(|e| fail(&e))?;
        src.pin_templates_to(Box::new(main));
    }
    src.local_design(store, editor).map_err(|e| fail(&e))?;
    src.prepare_materials(store).map_err(|e| fail(&e))?;
    if level.cache_type == CacheType::Multiplayer {
        src.multiplayer_seats(store).map_err(|e| fail(&e))?;
    } else if level.game.is_some() && level.cache_type == CacheType::Campaign {
        src.campaign_seats(store).map_err(|e| fail(&e))?;
    }
    let (mut tagset, report, closure) = from_source(&mut src, &roots, &opts).map_err(|e| fail(&e))?;
    let tags_built = report.tags;
    let closure_tags = closure.tags;
    if level.game.is_none() {
        refuse_lossy(&closure_tags).map_err(|e| fail(&e))?;
    }
    tagset.file_size_limit = file_size_limit(level);
    let parts = settle(store, &mut tagset, &closure_tags, &mut src).map_err(|e| fail(&e))?;
    shared_geo::share(&mut tagset).map_err(|e| fail(&e))?;
    let applied = src.applied().clone();
    let formats = tag_repo_build::build::format_table(&tagset, &closure_tags);
    let homes = home_table(&tagset, src.steps());
    Ok(Prepared { tagset, tags: tags_built, parts, applied, formats, homes })
}

/// Missing blocks in a retail export can leave the first BSP query with
/// no collision tree. Converted tags have separate conversion diagnostics.
pub(crate) fn refuse_lossy(tags: &[LooseTag]) -> Result<(), String> {
    let lossy: Vec<String> = tags
        .iter()
        .filter(|t| level_store::key::Game::of_key(&t.key).is_none())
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
        "{} of its tags are not held exactly in the store, re-extract the store with h2 tags extract --update: {}{}",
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
    /// The raw resources each sound added, by index in the set's.
    samples: Vec<(TagKey, std::ops::Range<usize>)>,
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
    store: &Path,
    set: &mut TagSet,
    tags: &[LooseTag],
    src: &mut SandboxSource<S>,
) -> Result<Parts, String> {
    let reach = level_reach(tags)?;
    let mut samples = tag_writers::sounds::payload::SamplePool::default();
    let mut gestalt = SoundGestalt::from_set(set).map_err(|e| format!("the sound gestalt: {e}"))?;
    // The globals' existing lists keep their ranges. New lists start
    // after the last English row, even under a cross-game HUD.
    let mut locales = match tag_repo_build::locales::place(store, set, tags, src)
        .map_err(|e| format!("the locale table: {e}"))?
    {
        Some((index, blob)) => Locales::extending(&set.raw[index.0].bytes, set.raw[blob.0].bytes.clone())
            .map_err(|e| format!("the English locale: {e}"))?,
        None => Locales::new(),
    };
    let (mut sounds, mut strings, mut skies) = (0, 0, 0);
    let mut sampled = Vec::new();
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
                let first = set.raw.len();
                samples.place(&bytes, &mut gestalt, set, &mut block)
                    .map_err(|e| why(&e.to_string()))?;
                sampled.push((t.key.clone(), first..set.raw.len()));
                sounds += 1;
            }
            UNIC => {
                // A stored list's rows are the list; the HUD's list served
                // with carried vehicle prompts keeps its own rows and gains
                // them (`SandboxSource::prompt_list`).
                if let Some(rows) = tag_writers::locales::rows_of(&bytes) {
                    tag_writers::locales::place(&rows, &mut locales, set, &mut block)
                        .map_err(|e| why(&e.to_string()))?;
                    strings += rows.len();
                } else {
                    let rows = tag_writers::locales::appended_rows_of(&bytes)
                        .ok_or_else(|| why("the payload is not a string list's rows"))?;
                    strings += tag_writers::locales::place_appended(&rows, &mut locales, set, &mut block)
                        .map_err(|e| why(&e.to_string()))?;
                }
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
    if strings > 0 {
        // The English lists grow together. Keep any identical resources
        // shared by other languages intact, and let the builder resolve
        // the two new file offsets in the same pass as all the others.
        let index = set.add_raw(locales.index(), 0x200);
        let blob = set.add_raw(locales.blob().to_vec(), 0x200);
        let Some(TagPayload::Built(block)) = set.tag_mut(set.globals).map(|t| &mut t.payload) else {
            return Err("the English locale requires built globals".into());
        };
        block.fixups.retain(|f| !matches!(f.offset, 0x198 | 0x19c));
        locales.patch_matg(block, 0, 0);
        block.raw(0x198, map::build::RawRef::Local(index));
        block.raw(0x19c, map::build::RawRef::Local(blob));
    }
    Ok(Parts { sounds, strings, skies, samples: sampled })
}

// ---- assembling ----

/// Whether the store can serve a retail Halo 2 cache directly for its own
/// sandbox. Campaign and multiplayer levels always build from their scenarios,
/// including when the requested sandbox is [`NATIVE`].
fn retail_native(store: &Path, set: &Resolved, level: &str, sandbox: &str) -> Result<bool, String> {
    // A retail level of the name wins over a Halo 1 level of the same stem
    // (Halo 2's `beavercreek`): the map the game names is the retail one.
    let stem = level.to_ascii_lowercase();
    if crate::level::find_stem(store, &stem).is_none() {
        return Ok(false);
    }
    let repo = TagRepo::open(store).map_err(|e| err(&stem, e))?;
    if repo.has_manifest(&stem)
        && matches!(
            repo.manifest(&stem).map_err(|e| err(&stem, e))?.cache_type(),
            CacheType::Campaign | CacheType::Multiplayer
        )
    {
        return Ok(false);
    }
    // A mix is Halo 2's own only when every axis is.
    let id = if Mix::is_mix(sandbox) {
        let mix = Mix::parse(sandbox).map_err(|e| err(&stem, e))?;
        let native = halo2_id(set).unwrap_or_default();
        let mix = mix.for_campaign().resolve_native(&native);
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

/// Resolve package items against the image the player will use. Appending
/// tags preserves the original datums in the format and HUD home tables.
fn apply_map_items(
    store: &Path,
    build: &map::build::ResourceBuild,
    level: &LevelRef,
    packages: &[Loaded],
    strict: &BTreeSet<String>,
    sandboxes: &Resolved,
) -> Result<(crate::ServedMap, Option<resources::Patch>), String> {
    let scope = crate::scope_of(level.cache_type);
    let name = level
        .game
        .map_or_else(|| level.stem.clone(), |g| g.map_name(&level.name));
    let target = crate::build::Target { name: &name, scope };
    let mut record = crate::ServedMap {
        scope: scope.word().to_owned(),
        ..Default::default()
    };
    if packages.is_empty() {
        return Ok((record, None));
    }
    let taken = crate::maps::built_names(packages).into_iter().collect();
    let source = resources::Source::new(build);
    let base = Base::Shared(&source);
    let map = map::Map::from_reader(base.reader()).map_err(|e| e.to_string())?;
    let (applied, held) = crate::served::applied_to(packages, &taken, &target, &map);
    drop(map);
    record.held = held;
    if applied.is_empty() {
        return Ok((record, None));
    }
    #[cfg(not(feature = "game"))]
    crate::without_game::stop(&applied, &target)?;
    let (patched, off) = crate::onto::build_with_fewer(&applied, strict, |applied| {
        let patched = crate::onto::build_sandbox_items(
            base,
            applied,
            &target,
            strict,
            file_size_limit(level),
            store,
            sandboxes.for_cache(level.cache_type),
        )?;
        crate::level::check_tag_memory(&patched, level.cache_type, build.layout.memory_size)?;
        Ok(patched)
    })?;
    record.refused = off;
    record.refused.extend(patched.report.refused);
    record.packages = applied
        .iter()
        .map(|p| p.package.name())
        .filter(|name| !record.refused.iter().any(|r| r.package == *name))
        .map(str::to_owned)
        .collect();
    if !record.packages.is_empty() {
        record.added = patched.report.added.len();
        record.changed = patched.report.changed.len();
        return Ok((record, Some(resources::Patch { overlay: patched.bytes, raw: patched.raw })));
    }
    Ok((record, None))
}

/// The image of `req.level` under `req.sandbox`: a hit, or built and kept.
/// See the module docs.
pub fn assemble_sandbox(req: &Request<'_>) -> Result<Assembled, String> {
    assemble_strict(req, &BTreeSet::new(), &mut InputHashes::default())
}

fn assemble_strict(
    req: &Request<'_>,
    strict: &BTreeSet<String>,
    hashes: &mut InputHashes,
) -> Result<Assembled, String> {
    assemble_with(req, strict, hashes, None)
}

fn assemble_with(
    req: &Request<'_>,
    strict: &BTreeSet<String>,
    hashes: &mut InputHashes,
    recipe: Option<variant::Recipe<'_>>,
) -> Result<Assembled, String> {
    // Only resource caches and files without a level manifest use the file backend.
    if recipe.is_none() && retail_native(req.store, req.sandboxes, req.level, req.sandbox)? {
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
            file: None,
            map_id: l.map_id,
            built: l.report.is_some(),
            applied: Applied::default(),
            entry: None,
        });
    }
    let level = level_ref(req.store, req.level)?;
    let target = target_of(req.sandbox, &level, req.sandboxes)?;
    let sandboxes = with_target(req.sandboxes.for_cache(level.cache_type), &target)?;
    let inputs = built_inputs_with(req.store, req.sandboxes, &level, &target, hashes)?;
    let revision = inputs.revision.clone();
    let revisions = Mix::parse(&target)
        .map(|mix| revisions_of(req.store, &level, &req.sandboxes.for_cache(level.cache_type).games_of(&mix)))
        .unwrap_or_default();
    let id = image_id(&level, inputs, req.packages, recipe.as_ref().map(|r| r.key));
    let served_name = recipe.as_ref().map_or(level.stem.as_str(), |r| r.alias);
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
            level: served_name.to_owned(),
            sandbox: s.id.clone(),
            health: s.health.word().into(),
            hud: s.hud.word().into(),
            movement: s.movement.word().into(),
            rules: s.rules.word().into(),
            revision: revision.clone(),
            revisions: revisions.clone(),
            builders: BUILDERS_VERSION,
            build: SANDBOX_BUILD_VERSION,
            starting,
            formats: BTreeMap::new(),
            homes: BTreeMap::new(),
            map_items: None,
        })
    };
    let sandbox = sandboxes
        .get(&target)
        .ok_or_else(|| err(&level.stem, format!("sandbox {target} is not in the set")))?;
    if let (Some((image, file)), Some(entry)) = (
        open_image(req.images, &raw_root, &id),
        read_entry(req.images, &id),
    ) {
        if entry.level != served_name {
            return Err(err(&level.stem, "the cached image belongs to another alias"));
        }
        // The same package can be installed in one set and baked in
        // another. A cached refusal cannot silence a strict build.
        if let Some(r) = entry.map_items.as_ref().and_then(|m| {
            m.refused.iter().find(|r| strict.contains(&r.package))
        }) {
            return Err(err(&level.stem, r));
        }
        touch(&image.extents);
        return Ok(Assembled {
            level: level.stem,
            sandbox: target,
            id,
            image: Some(image),
            file: Some(Arc::new(file)),
            map_id: None,
            built: false,
            applied: Applied::default(),
            entry: Some(entry),
        });
    }
    let variant = recipe
        .map(|r| r.bind(&level, sandbox))
        .transpose()?;
    let root = variant.as_ref().map(|v| &v.unit);
    let built = prepare(req.store, req.sandboxes, &level, &target, root, false, None)?;
    let resources = built.tagset.build_resources().map_err(|e| build_error(&level, &target, e))?;
    check_layout(&level, &target, &resources.layout)?;
    let mut entry = entry_of(sandbox)?;
    let patch = if matches!(level.cache_type, CacheType::Campaign | CacheType::Multiplayer) {
        let (items, patch) = apply_map_items(req.store, &resources, &level, req.packages, strict, req.sandboxes)
            .map_err(|e| err(&level.stem, e))?;
        entry.map_items = Some(items);
        patch
    } else {
        None
    };
    let (skel, ext) = match variant {
        Some(v) => v.image(resources, patch, &raw_root),
        None => resources::image(resources, patch, &raw_root),
    }
    .map_err(|e| err(&level.stem, e))?;
    entry.formats = built.formats.words();
    entry.homes = built.homes;
    hostfs::create_dir_all(req.images).map_err(|e| err(&level.stem, e))?;
    content::store::write_atomic(
        &entry_path(req.images, &id),
        &serde_json::to_vec(&entry).map_err(|e| err(&level.stem, e))?,
    )
    .map_err(|e| err(&level.stem, e))?;
    let image = write_image(req.images, &id, &skel, &ext).map_err(|e| err(&level.stem, e))?;
    let file = StoreFile::from_parts(&level.stem, skel, ext, raw_root).map_err(|e| err(&level.stem, e))?;
    Ok(Assembled {
        level: level.stem,
        sandbox: target,
        id,
        image: Some(image),
        file: Some(Arc::new(file)),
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

/// The store revision of each game a build of `level` reads, by game folder
/// (the parts [`revision_of`] joins).
pub fn revisions_of(
    store: &Path,
    level: &LevelRef,
    games: &[level_store::key::Game],
) -> BTreeMap<String, String> {
    level_store::key::Game::all()
        .into_iter()
        .filter(|game| level.game == Some(*game) || games.contains(game))
        .map(|game| (game.dir().to_owned(), level_store::read_revision(game, store).unwrap_or_default()))
        .collect()
}

/// [`sweep`] for the data root `data`: the images under `<data>/store/images`
/// against the store at `<data>/tags`.
pub fn sweep_data(data: &Path) -> Vec<LevelId> {
    sweep(&data.join(crate::level::IMAGES_DIR), &content::store::tags_root(data), OPENING)
}

/// How long an image nothing builds any more is kept after it was built or
/// last opened: Studio may be reading it while an import runs beside it.
/// The next sweep takes it.
const OPENING: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// Delete the images nothing builds any more, after an import or an
/// extraction changed the store at `store` (`h2 import halo1`, `h2 import
/// halo3`, `h2 tags extract`). An image goes when
///
/// - it was built by another [`BUILDERS_VERSION`] or [`SANDBOX_BUILD_VERSION`]
///   (an entry that records neither is such an image);
/// - a game revision it recorded is not that game's current one
///   (`<store>/<game>/revision`), each game compared by itself, so an image
///   built from `halo1` and `halo3` stays while both are current; or
/// - another image of the same level, sandbox and revisions has a newer
///   entry (the newest stays).
///
/// An image that read no imported tag records no revision and is only
/// subject to the first and last rules. One built or opened less than
/// `grace` ago stays. Returns the ids deleted.
pub fn sweep(images: &Path, store: &Path, grace: std::time::Duration) -> Vec<LevelId> {
    let Ok(dir) = hostfs::read_dir(images) else {
        return Vec::new();
    };
    let ids: BTreeSet<LevelId> = dir
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            name.strip_suffix(&format!(".{ENTRY_EXT}"))?.parse().ok()
        })
        .collect();
    let mut doomed = Vec::new();
    // (level, sandbox, revisions) -> the newest image so far.
    type Key = (String, String, Vec<(String, String)>);
    let mut newest: BTreeMap<Key, (std::time::SystemTime, LevelId)> = BTreeMap::new();
    for id in ids {
        let Some(entry) = read_entry(images, &id) else {
            continue;
        };
        let current = |game: &str| {
            level_store::key::Game::from_dir(game).and_then(|g| level_store::read_revision(g, store))
        };
        let stale = entry.builders != BUILDERS_VERSION
            || entry.build != SANDBOX_BUILD_VERSION
            || entry.revisions.iter().any(|(game, rev)| current(game).unwrap_or_default() != *rev);
        if stale {
            doomed.push(id);
            continue;
        }
        let when = hostfs::metadata(entry_path(images, &id))
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        let key: Key = (
            entry.level.clone(),
            entry.sandbox.clone(),
            entry.revisions.iter().map(|(g, r)| (g.clone(), r.clone())).collect(),
        );
        match newest.get(&key).copied() {
            Some((t, old)) if (t, old) > (when, id) => doomed.push(id),
            Some((_, old)) => {
                doomed.push(old);
                newest.insert(key, (when, id));
            }
            None => {
                newest.insert(key, (when, id));
            }
        }
    }
    let mut gone = Vec::new();
    for id in doomed {
        let (sp, xp) = image_paths(images, &id);
        // An open renews the table's time.
        let opened = hostfs::metadata(&xp).and_then(|m| m.modified()).ok();
        if opened.and_then(|t| t.elapsed().ok()).is_some_and(|since| since < grace) {
            continue;
        }
        // The table first: without it the image is not used.
        if hostfs::remove_file(&xp).is_ok() {
            let _ = hostfs::remove_file(&sp);
            let _ = hostfs::remove_file(entry_path(images, &id));
            gone.push(id);
        }
    }
    gone
}

// ---- the vfs level backend's builds ----

/// What [`SandboxLevels`] reports of a level it served: the map list's
/// package record (`served`) and the `on_served` callback.
fn report_to(served: &crate::Served, on_served: Option<&OnServed>, level: &str, a: &Assembled) {
    if let Some(mut record) = a.entry.as_ref().and_then(|e| e.map_items.clone()) {
        record.prepared = true;
        if !record.packages.is_empty() {
            record.key = a.id.to_string();
            record.builds = u32::from(a.built);
            record.hits = u32::from(!a.built);
        }
        let name = level_store::key::split_qualified(level)
            .map_or_else(|| level.to_ascii_lowercase(), |(game, bare)| game.map_name(bare));
        for refusal in &record.refused {
            eprintln!("packages: level {name}: {refusal}");
        }
        crate::served::merge(served, &name, record);
    }
    if let Some(f) = on_served {
        f(level, &a.id.to_string(), a.entry.as_ref());
    }
}

/// Told each level the backend resolves: its file name, the `LevelId` of
/// the image it serves and that image's entry (empty and `None` when it
/// serves the inner backend's file). A level is also resolved ahead, for a
/// sandbox the game did not open it under.
pub type OnServed = Arc<dyn Fn(&str, &str, Option<&ImageEntry>) + Send + Sync>;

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
/// | a resource cache or legacy file without a manifest | the inner backend's file |
/// | any other pair | [`assemble_sandbox`]'s image |
pub struct SandboxLevels {
    store: PathBuf,
    images: PathBuf,
    sandboxes: Resolved,
    packages: Arc<[Loaded]>,
    hashes: InputHashes,
    strict: BTreeSet<String>,
    served: crate::Served,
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
            hashes: InputHashes::default(),
            strict: BTreeSet::new(),
            served: Default::default(),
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

    /// Apply the boot set's refusal policy and report image hits and
    /// builds to the same map list as the outer package rewrite.
    pub fn package_reports(mut self, strict: BTreeSet<String>, served: crate::Served) -> Self {
        self.strict = strict;
        self.served = served;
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
        let retail = self.store.join("maps").join(format!("{stem}.txt")).fs_is_file()
            || crate::level::find_stem(&self.store, &stem).is_some();
        if !retail
            && level_store::LevelEntry::read(&self.store, &stem)
            .map_err(|e| err(&stem, e))?
            .is_some()
        {
            return Ok(Some(stem));
        }
        // Campaign and multiplayer always take the scenario build path.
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
            || self.store.join("maps").join(format!("{name}.txt")).fs_is_file()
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

    /// `name` is served from the inner backend's file.
    fn told_native(&self, name: &str) {
        if let Some(f) = &self.on_served {
            f(name, "", None);
        }
    }

    /// All installed sources for the game's sandbox rows. A mode's
    /// player and full preset still require its own representation.
    pub fn offered(&self) -> Vec<SandboxOffer> {
        let campaign = self.sandboxes.for_cache(CacheType::Campaign);
        self.sandboxes.sources().map(|s| SandboxOffer {
            id: s.id.clone(),
            campaign_player: campaign.get(&s.id).is_some(),
            multiplayer_player: self.sandboxes.get(&s.id).is_some(),
        }).collect()
    }

    /// Shared, as the backend takes it.
    pub fn shared(self) -> vfs::level_map::SharedBuilds {
        vfs::level_map::SharedBuilds(Arc::new(std::sync::Mutex::new(self)))
    }

    /// `level` under `sandbox`, assembled, for the level's open: `None` when
    /// the inner backend's file is served.
    fn assembled(&mut self, level: &str, sandbox: &str) -> Result<Option<Assembled>, String> {
        let Some(stem) = self.built_stem(level, sandbox)? else {
            self.told_native(level);
            return Ok(None);
        };
        let req = Request {
            store: &self.store,
            images: &self.images,
            level: &stem,
            sandbox,
            sandboxes: &self.sandboxes,
            packages: &self.packages,
        };
        let a = assemble_strict(&req, &self.strict, &mut self.hashes)?;
        self.report(level, &a);
        Ok(Some(a))
    }

    /// The level's image, opened without reading back the files this call
    /// wrote or checked ([`vfs::level_map::LevelBuilds::image`] gives those).
    pub fn store_file(&mut self, level: &str, sandbox: &str) -> Result<Option<StoreFile>, String> {
        let Some(a) = self.assembled(level, sandbox)? else { return Ok(None) };
        let file = a.file.clone();
        let Some(image) = Self::image_of(a) else { return Ok(None) };
        let Some(file) = file else {
            return vfs::store_map::open_image(level, &image, self.store.join("raw")).map(Some);
        };
        Ok(Some(file.of_image(level, ImageFiles { skeleton: image.skeleton, extents: image.extents })))
    }

    fn report(&self, level: &str, a: &Assembled) {
        report_to(&self.served, self.on_served.as_ref(), level, a);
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
        let inputs = built_inputs_with(&self.store, &self.sandboxes, &l, &target, &mut self.hashes)?;
        Ok(Some(built_id(&l, inputs, &self.packages).to_string()))
    }

    fn image(
        &mut self,
        level: &str,
        sandbox: &str,
    ) -> Result<Option<vfs::store_map::LevelImage>, String> {
        Ok(self.assembled(level, sandbox)?.and_then(Self::image_of))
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
        let strict = self.strict.clone();
        Ok(Some(Box::new(move || {
            assemble_strict(&Request {
                store: &store,
                images: &images,
                level: &stem,
                sandbox: &sandbox,
                sandboxes: &sandboxes,
                packages: &packages,
            }, &strict, &mut InputHashes::default())
            .map(|_| ())
        })))
    }

    /// [`Self::image`] over owned copies of the set, the row hashes known
    /// so far included, so the store look-up, the build of a miss and the
    /// report run without the backend's lock (docs/games/h1/asset-store.md,
    /// "Resolved ahead").
    fn image_job(
        &mut self,
        level: &str,
        sandbox: &str,
    ) -> Result<Option<vfs::level_map::ImageJob>, String> {
        let Some(stem) = self.built_stem(level, sandbox)? else {
            self.told_native(level);
            return Ok(Some(Box::new(|| Ok(None))));
        };
        let (store, images) = (self.store.clone(), self.images.clone());
        let (sandboxes, packages) = (self.sandboxes.clone(), Arc::clone(&self.packages));
        let (strict, mut hashes) = (self.strict.clone(), self.hashes.clone());
        let (served, on_served) = (Arc::clone(&self.served), self.on_served.clone());
        let (level, sandbox) = (level.to_owned(), sandbox.to_owned());
        Ok(Some(Box::new(move || {
            let a = assemble_strict(&Request {
                store: &store,
                images: &images,
                level: &stem,
                sandbox: &sandbox,
                sandboxes: &sandboxes,
                packages: &packages,
            }, &strict, &mut hashes)?;
            report_to(&served, on_served.as_ref(), &level, &a);
            Ok(Self::image_of(a))
        })))
    }
}

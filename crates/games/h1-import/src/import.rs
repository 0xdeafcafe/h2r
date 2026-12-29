//! The Halo 1 import into the tag store (`h2 import halo1`, and the browser's
//! Halo 1 disc): Halo 1's assets once, its levels as
//! scenarios and BSPs (docs/games/h1/asset-store.md, "Import CLI",
//! slice 5), and `h2 h1 store status|errors`.
//!
//! Per source, in [`h1_store::sources::plan`] order (the disc's maps, then
//! Custom Edition maps by name), the import runs three steps:
//!
//! | Step | Entry | Puts |
//! |---|---|---|
//! | assets | `h1_convert::store::to_store`, each tag of a handled group | bitmaps, sounds, models, graphs, skies, text, lens flares, shaders |
//! | objects | `h1_objects::to_store::to_store`, each object tag; then `h1_objects::globals_sheet::to_store` | weapons, vehicles, bipeds, equipment, scenery, devices and what they reach; the globals sheet and one HUD alarms sheet per unit HUD (docs/games/h1/assets/global-sounds.md) |
//! | level | `h1_convert::level::to_loose` over the level conversion's set | scenario, BSPs, lightmaps and the tags only the level has, then the level's entry |
//!
//! A level whose closure reaches a key that errored or is missing is not
//! entered: the store lists it and the import names the error. The other
//! sources import. Nothing of Halo 2 stands in for a Halo 1 tag that could
//! not convert.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail};
use hostfs::PathExt as _;
use h1_convert::shad::StoreTemplates;
use h1_convert::store::{Env, h2_group};
use h1_map::disc::Disc;
use h1_map::{Group, H1Map, Tag, TextDonor};
use h1_objects::fingerprint::{SourceIndex, Work};
use h1_store::sources::{ce_sources, disc_sources, plan};
use h1_store::{
    Converter, Error as StoreError, Held, LevelEntry, LevelKind, Outcome, Recipe, Source, SourceKind, Store, key,
};
use map::FourCC;
use sha2::{Digest, Sha256};
use tags::repo::{TagKey, TagRepo};
use timeline::host_clock::Instant;
use xiso::Xiso;

use crate::console::{Ending, Log, MAX_NOTES, Notes, Timings, listed, map_line};
use crate::disc::{DiscError, DiscRef, Stream};

mod brute_pistol;
mod cast;
mod elite_hands;
mod memo;
mod recipe;
pub mod unstored;

use memo::{StepReader, TagReader, asset_step, memoised};

/// The converters' version, recorded in the store: the assets', the
/// objects' and this step's ([`Converter`]). Under another a level is
/// converted again, but for what the converters that did not change made.
pub fn converter_version() -> String {
    format!(
        "{}.{}.{LEVEL_CONVERTER}",
        h1_assets::store::CONVERTER,
        h1_objects::to_store::CONVERTER
    )
}

/// Raised when the level step's output changes for the same source.
pub const LEVEL_CONVERTER: u32 = 53;

/// The sandbox a level is native to.
const NATIVE: &str = "halo1";

/// Why a level is skipped that the store holds as this import would make it.
const UNCHANGED: &str = "unchanged";

/// The name the store records the end of an import under: the Brute, the
/// Drone and the Brute Plasma Pistol, made after the levels. No map's stem.
const AFTER: &str = "*after the levels";

/// What an import is asked to do.
pub struct Request<'a> {
    /// The Halo 1 disc, if any.
    pub iso: Option<&'a Path>,
    /// Folders of Custom Edition maps, each with its resource maps.
    pub ce: &'a [PathBuf],
    /// The data root; the store is `<data>/tags`.
    pub data: &'a Path,
    /// The Halo 2 disc supplies the campaign script tables in its executable.
    pub h2_disc: &'a Path,
    /// Convert every source again.
    pub force: bool,
    /// Only these levels (stems); none is all.
    pub only: &'a [String],
    /// Require Halo 2 extracted into the store ([`halo2_extracted`]). The
    /// level entries name Halo 2 templates by key, so a store without them
    /// enters no level.
    pub need_halo2: bool,
    /// Say what would be imported; write nothing.
    pub dry_run: bool,
    /// Convert each memo hit anyway and compare what it puts with what the
    /// memo holds (`--verify-memo`; "Conversion memo"). A difference is
    /// named in [`Summary::memo_mismatches`].
    pub verify_memo: bool,
}

/// Counts of what the store did with converted keys.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Keys new to the store.
    pub new: usize,
    /// Keys the store held from the same inputs.
    pub reused: usize,
    /// Keys stored as a variant file.
    pub variant: usize,
    /// Keys the disc holds, met in a Custom Edition map.
    pub disc_wins: usize,
}

impl Counts {
    fn plus(&mut self, o: &Counts) {
        self.new += o.new;
        self.reused += o.reused;
        self.variant += o.variant;
        self.disc_wins += o.disc_wins;
    }

    fn add(&mut self, o: &Outcome) {
        match o {
            Outcome::New => self.new += 1,
            Outcome::Reused { .. } => self.reused += 1,
            Outcome::Variant(_) => self.variant += 1,
            Outcome::DiscWins => self.disc_wins += 1,
        }
    }
}

/// What happened to one level.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LevelResult {
    /// Entered in the store.
    Entered,
    /// Not entered, with the named errors.
    Refused(Vec<String>),
    /// Not converted: the store holds it as this import would make it.
    Skipped(String),
}

/// One source's report.
#[derive(Clone, Debug)]
pub struct SourceReport {
    /// The map's stem.
    pub stem: String,
    /// Disc, Halo PC or community Custom Edition.
    pub kind: SourceKind,
    /// Campaign or multiplayer.
    pub level: LevelKind,
    /// Keys put by the assets and objects steps and the level's own tags.
    pub counts: Counts,
    /// Conversion errors of assets and objects (each recorded in the store).
    pub errors: usize,
    /// The level.
    pub result: LevelResult,
    /// The level was refused and still plays as an earlier import left it.
    pub kept: bool,
    /// Each step's time, keys and memo use.
    pub stages: Stages,
}

impl SourceReport {
    /// The report of a level left alone ([`Held::Unchanged`]).
    fn unchanged(s: &Source) -> Self {
        Self {
            stem: s.stem.clone(),
            kind: s.kind,
            level: s.level,
            counts: Counts::default(),
            errors: 0,
            result: LevelResult::Skipped(UNCHANGED.into()),
            kept: false,
            stages: Stages::default(),
        }
    }

    /// What a line says of a level refused for `errors` reasons.
    fn refused_text(&self, errors: usize) -> String {
        if self.kept {
            return format!("the new import failed ({errors} error(s)); the level still plays as it was imported before");
        }
        format!("level NOT listed ({errors} error(s))")
    }

    /// The second line the import prints: each step's time, its keys and
    /// how the memo served it.
    pub fn stages_line(&self) -> String {
        let s = &self.stages;
        format!(
            "  {}: assets {}; objects {}; level {}",
            self.stem,
            s.assets.text(true),
            s.objects.text(true),
            s.level.text(false)
        )
    }

    /// The short line the console prints while the import runs: name, wall
    /// time, keys new and reused, errors, and the level's result. The long
    /// [`SourceReport::line`] and [`SourceReport::stages_line`] are in the
    /// log.
    pub fn console_line(&self) -> String {
        let result = match &self.result {
            LevelResult::Skipped(why) => return format!("{}: {why}", self.stem),
            LevelResult::Entered => "level imported".to_owned(),
            LevelResult::Refused(why) => self.refused_text(why.len()),
        };
        let s = &self.stages;
        let time = s.assets.time + s.objects.time + s.level.time;
        let c = &self.counts;
        map_line(&self.stem, time, c.new, c.reused + c.variant, self.errors, &result)
    }

    /// The full line, for the log.
    pub fn line(&self) -> String {
        let kind = self.kind.as_str();
        let level = match self.level {
            LevelKind::Campaign => "campaign",
            LevelKind::Multiplayer => "multiplayer",
        };
        let c = &self.counts;
        let result = match &self.result {
            LevelResult::Entered => "level imported".to_owned(),
            LevelResult::Refused(why) => self.refused_text(why.len()),
            LevelResult::Skipped(why) => why.clone(),
        };
        format!(
            "{} ({kind} {level}): keys new {} reused {} variant {} skipped for the disc's {}; {} conversion error(s); {result}",
            self.stem, c.new, c.reused, c.variant, c.disc_wins, self.errors
        )
    }
}

/// How the memo served one step ("Conversion memo").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MemoCounts {
    /// Put from the memo, not converted.
    pub hit: usize,
    /// Converted, and recorded in the memo.
    pub miss: usize,
    /// Converted with no fingerprint: a tag it reaches does not read.
    pub off: usize,
    /// With `--verify-memo`: hits converted anyway and compared.
    pub checked: usize,
    /// Of those, the ones whose conversion put something else.
    pub mismatched: usize,
    /// The whole step was put from the memo.
    pub step: bool,
}

/// One step of a source: its time, the keys it put and its memo use.
#[derive(Clone, Debug, Default)]
pub struct Stage {
    /// Wall time.
    pub time: std::time::Duration,
    /// Keys put.
    pub counts: Counts,
    /// Memo use.
    pub memo: MemoCounts,
}

impl Stage {
    fn text(&self, memo: bool) -> String {
        let c = &self.counts;
        let mut s = format!(
            "{:.2} s (new {} reused {} variant {} disc {}",
            self.time.as_secs_f64(),
            c.new,
            c.reused,
            c.variant,
            c.disc_wins
        );
        if memo {
            let m = &self.memo;
            if m.step {
                s.push_str("; as before, nothing converted)");
                return s;
            }
            s.push_str(&format!("; memo hit {} miss {} off {}", m.hit, m.miss, m.off));
            if m.checked > 0 {
                s.push_str(&format!(" checked {} mismatched {}", m.checked, m.mismatched));
            }
        }
        s.push(')');
        s
    }
}

/// A source's three steps.
#[derive(Clone, Debug, Default)]
pub struct Stages {
    /// `h1_convert::store::to_store` over the map's tags.
    pub assets: Stage,
    /// `h1_objects::to_store` over its objects, and the globals sheets.
    pub objects: Stage,
    /// The level's tags and entry.
    pub level: Stage,
}

/// What an import did.
#[derive(Clone, Debug, Default)]
pub struct Summary {
    /// Each source, in import order.
    pub sources: Vec<SourceReport>,
    /// Custom Edition maps skipped for the disc's level.
    pub skipped: Vec<h1_store::Skipped>,
    /// With `--verify-memo`, each memo hit whose conversion put other
    /// keys, inputs or bytes than the memo holds.
    pub memo_mismatches: Vec<String>,
}

impl Summary {
    /// Levels with errors.
    pub fn refused(&self) -> usize {
        self.sources
            .iter()
            .filter(|s| matches!(s.result, LevelResult::Refused(_)))
            .count()
    }

    /// Levels entered.
    pub fn entered(&self) -> usize {
        self.sources
            .iter()
            .filter(|s| s.result == LevelResult::Entered)
            .count()
    }

    /// How the import ended, `wanted` levels having been asked for.
    fn ending(&self, wanted: usize) -> Ending {
        let unchanged = self.sources.iter().filter(|s| matches!(s.result, LevelResult::Skipped(_))).count();
        Ending {
            converted: self.entered(),
            unchanged,
            failed: self.refused(),
            left: wanted.saturating_sub(self.sources.len()),
        }
    }
}

/// Whether Halo 2 is extracted into the store at `root` (`extract.toml`).
pub fn halo2_extracted(root: &Path) -> bool {
    root.join("extract.toml").fs_is_file()
}

/// The loose tags for one gameplay mode, and what the object converter
/// needs from them. The object memo uses the same index as level conversion.
struct Templates {
    repo: TagRepo,
    base: h1_objects::base::Base,
    fingerprint: [u8; 32],
}

struct Bases {
    root: PathBuf,
    modes: HashMap<LevelKind, Templates>,
}

impl Bases {
    fn mode(&mut self, level: LevelKind) -> Result<&mut Templates> {
        let entry = self.modes.entry(level);
        Ok(match entry {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => {
                let kind = match level {
                    LevelKind::Campaign => map::CacheType::Campaign,
                    LevelKind::Multiplayer => map::CacheType::Multiplayer,
                };
                let mut repo = TagRepo::gameplay(&self.root, kind)?;
                let base = h1_objects::base::Base::from_repo(&mut repo)?;
                let fingerprint = base.fingerprint();
                e.insert(Templates { repo, base, fingerprint })
            }
        })
    }
}

/// The Halo 1 map of a source and its file's SHA-256.
struct Opened {
    h1: H1Map,
    sha: [u8; 32],
    name: String,
}

impl Opened {
    fn multiplayer_level(
        &self,
        scenario: &str,
        base: &h1_objects::base::Base,
    ) -> Result<h1_convert::level::LevelSet> {
        let mut objects = h1_objects::sandbox::Objects::for_store(&self.h1, base);
        Ok(h1_convert::convert::multiplayer::level_set(
            &self.h1,
            content_hash::Sha256(self.sha),
            scenario,
            &base.tags,
            &base.materials,
            &base.model_shader,
            &mut objects,
        )?)
    }
}

/// The importer's disc reader, also used for shared asset extraction.
pub(crate) struct DiscSource {
    src: DiscRef,
    iso: Xiso<Stream>,
    disc: Disc,
}

/// Only the directory and palette are shared by source workers. A cloned
/// file handle would share the importer's seek position.
struct DiscIndex {
    src: DiscRef,
    disc: Disc,
}

impl From<&DiscSource> for DiscIndex {
    fn from(d: &DiscSource) -> Self {
        Self { src: d.src.clone(), disc: d.disc.clone() }
    }
}

/// A source as a worker read it.
enum Read {
    /// Its file is the one its level was made from, by SHA-256, so its map
    /// is not opened.
    Same([u8; 32]),
    Opened(Opened),
}

/// The file of `s` as it is stored: a disc's is compressed.
fn source_bytes(disc: Option<&DiscIndex>, s: &Source) -> Result<Vec<u8>> {
    if s.kind == SourceKind::Disc {
        let d = disc.ok_or_else(|| anyhow!("{}: no Halo 1 disc", s.stem))?;
        let e = d.disc.map(&s.stem).with_context(|| format!("no map {} on the disc", s.stem))?;
        return Ok(d.src.open()?.read(e)?);
    }
    let file = s.file.as_ref().context("a Custom Edition map has a file")?;
    hostfs::read(file).with_context(|| file.display().to_string())
}

fn open_source(
    disc: Option<&DiscIndex>,
    s: &Source,
    ce_dirs: &[PathBuf],
    donors: &Arc<Vec<TextDonor>>,
) -> Result<Opened> {
    let bytes = source_bytes(disc, s)?;
    let sha = Sha256::digest(&bytes).into();
    open_bytes(disc, s, ce_dirs, donors, &bytes, sha)
}

fn open_bytes(
    disc: Option<&DiscIndex>,
    s: &Source,
    ce_dirs: &[PathBuf],
    donors: &Arc<Vec<TextDonor>>,
    bytes: &[u8],
    sha: [u8; 32],
) -> Result<Opened> {
    match s.kind {
        SourceKind::Disc => {
            let d = disc.ok_or_else(|| anyhow!("{}: no Halo 1 disc", s.stem))?;
            let e = d
                .disc
                .map(&s.stem)
                .with_context(|| format!("no map {} on the disc", s.stem))?;
            // P8 bump maps convert through the disc's own palette.
            let h1 = H1Map::from_bytes(bytes)
                .with_context(|| e.path.clone())?
                .with_bump_palette(d.disc.bump_palette.clone().ok());
            Ok(Opened {
                sha,
                name: format!("{}.map", s.stem),
                h1,
            })
        }
        SourceKind::Pc | SourceKind::CustomEdition => {
            let file = s.file.as_ref().context("a Custom Edition map has a file")?;
            let bump = match s.kind {
                SourceKind::Pc => pc_bump_palette(disc),
                _ => Err(NO_BUMP_PALETTE_CE.into()),
            };
            let h1 = open_pc_file(file, bytes, ce_dirs, donors, bump)?;
            Ok(Opened {
                sha,
                name: format!("{}.map", s.stem),
                h1,
            })
        }
    }
}

/// Keep the window small because each result owns an inflated map. A map
/// whose file hashes to what `known` has for its level is not opened. Only
/// the caller performs conversion and decides whether a source is current.
fn prefetch<'a>(
    sources: Vec<&'a Source>,
    disc: Option<&DiscIndex>,
    ce_dirs: &[PathBuf],
    donors: &Arc<Vec<TextDonor>>,
    known: &BTreeMap<String, [u8; 32]>,
    emit: impl FnMut((&'a Source, Result<Read>)) -> Result<()>,
) -> Result<()> {
    crate::workers::ordered(
        sources,
        2,
        |s| (s, read_source(disc, s, ce_dirs, donors, known.get(&s.stem))),
        emit,
    )
}

fn read_source(
    disc: Option<&DiscIndex>,
    s: &Source,
    ce_dirs: &[PathBuf],
    donors: &Arc<Vec<TextDonor>>,
    known: Option<&[u8; 32]>,
) -> Result<Read> {
    let bytes = source_bytes(disc, s)?;
    let sha = Sha256::digest(&bytes).into();
    if known == Some(&sha) {
        return Ok(Read::Same(sha));
    }
    open_bytes(disc, s, ce_dirs, donors, &bytes, sha).map(Read::Opened)
}

/// The SHA-256 each level's file had when it was converted, for the levels
/// that are unchanged if the file still has it.
fn known_levels(
    store: &Store,
    wanted: &[&Source],
    ingredients: &mut recipe::Ingredients,
    menu: &BTreeMap<String, h1_convert::ui::Card>,
) -> BTreeMap<String, [u8; 32]> {
    let files = store.sources();
    let mut known = BTreeMap::new();
    for s in wanted {
        let file = files.iter().find(|f| f.kind == s.kind && f.levels.contains(&s.stem));
        let Some(sha) = file.and_then(|f| h1_store::InputsHash::parse(&f.sha256)).map(|h| h.0) else {
            continue;
        };
        let made = ingredients.recipe(s, &sha, menu.get(&s.stem), store);
        if made.is_ok_and(|r| store.level_held(&s.stem, &r) == Held::Unchanged) {
            known.insert(s.stem.clone(), sha);
        }
    }
    known
}

/// A Halo PC or community map file (`bytes`, read from `file`) with its
/// resource maps: its own folder's `bitmaps.map` and `sounds.map` when it
/// has those its tags use, else another of `ce_dirs`' (Halo PC's),
/// borrowed: every tag is found in them by path
/// (`h1_store::sources::resource_dir`, `h1_map::ResourceMaps::borrowed`).
/// Its text tags come from the folder's `loc.map`, else from `donors`'
/// inline copies by path. What resolves nowhere is a named error when read.
/// Its P8 bump images expand through `bump`, or fail naming why there is
/// none ([`pc_bump_palette`]).
pub fn open_pc_file(
    file: &Path,
    bytes: &[u8],
    ce_dirs: &[PathBuf],
    donors: &Arc<Vec<TextDonor>>,
    bump: std::result::Result<h1_map::BumpPalette, String>,
) -> Result<H1Map> {
    let own = file.parent().unwrap_or(Path::new("."));
    let h1 = H1Map::from_bytes(bytes).with_context(|| file.display().to_string())?;
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (dir, borrowed) =
        h1_store::sources::resource_dir(&name, own, ce_dirs, &h1.resource_tags())?;
    let res = if borrowed {
        h1_map::ResourceMaps::borrowed(&dir)
    } else {
        h1_map::ResourceMaps::dir(&dir)
    };
    let h1 = match bump {
        Ok(p) => h1.with_bump_palette(Some(p)),
        Err(why) => h1.without_bump_palette(why),
    };
    Ok(h1.with_resources(res.with_text_donors(donors.clone())))
}

/// Why a community map has no bump palette: only Halo PC's own maps are
/// shown to index the Xbox table.
pub const NO_BUMP_PALETTE_CE: &str = "a community map is given no bump palette: only Halo PC's \
     own maps are shown to index Halo 1's Xbox table (docs/games/h1/assets/bitmaps.md, \"P8 bump on Halo PC\")";

/// The bump palette Halo PC's maps index: Halo 1's, read from the Xbox
/// disc's `default.xbe`. Halo PC's one P8 bump image
/// (`levels\test\infinity\bitmaps\infinity_sign_bump`) was quantised
/// against that table (docs/games/h1/assets/bitmaps.md, "P8 bump on Halo PC"). No
/// disc, or a palette that did not read, is the reason the image fails
/// with.
fn pc_bump_palette(disc: Option<&DiscIndex>) -> std::result::Result<h1_map::BumpPalette, String> {
    let d = disc.ok_or_else(|| {
        "Halo PC's P8 bump images index Halo 1's bump palette, which is read from the Halo 1 \
         Xbox disc's default.xbe: give the disc (halo1.iso)"
            .to_string()
    })?;
    d.disc
        .bump_palette
        .clone()
        .map_err(|e| format!("the Halo 1 disc's bump palette did not read ({}): {e}", d.src.label()))
}

/// The maps whose inline text tags stand in for a missing `loc.map`, in
/// the order they are tried: each folder's `ui.map` in Custom Edition's
/// format (Halo PC's holds its text tags inline), then the Xbox disc's
/// `ui.map`. One that does not read is said and left out.
fn text_donors(
    ce_dirs: &[PathBuf],
    disc: Option<&mut DiscSource>,
    say: &mut dyn FnMut(String),
) -> Arc<Vec<TextDonor>> {
    let mut out = Vec::new();
    for d in ce_dirs {
        let path = d.join("ui.map");
        if !path.fs_is_file() {
            continue;
        }
        let label = match (d.file_name(), d.parent().and_then(Path::file_name)) {
            (Some(n), _) if n != "maps" => format!("{}/ui.map", n.to_string_lossy()),
            (_, Some(p)) => format!("{}/maps/ui.map", p.to_string_lossy()),
            _ => path.display().to_string(),
        };
        match hostfs::read(&path).map_err(anyhow::Error::from).and_then(|b| Ok(H1Map::from_bytes(&b)?)) {
            Ok(map) => out.push(TextDonor { label, map }),
            Err(e) => say(format!("{}: not a text donor: {e:#}", path.display())),
        }
    }
    if let Some(d) = disc {
        let read = d
            .disc
            .map("ui")
            .cloned()
            .context("the disc has no ui.map")
            .and_then(|e| Ok(H1Map::from_bytes(&d.iso.read(&e)?)?));
        match read {
            Ok(map) => out.push(TextDonor {
                label: "Xbox disc ui.map".into(),
                map,
            }),
            Err(e) => say(format!("Xbox disc ui.map: not a text donor: {e:#}")),
        }
    }
    Arc::new(out)
}

/// What Halo 1's own menu says of each level (`ui.map` on the Xbox disc,
/// [`h1_convert::ui`]): the English name and description the map list shows
/// a level by, by stem, and each level's menu picture, kept in the store
/// ([`write_menu_picture`]). A level the disc's lists lack (Halo PC's own)
/// has none and is listed by its stem; no disc, no cards. A `ui.map` that
/// does not read is said.
fn menu_cards(
    game_dir: &Path,
    disc: Option<&mut DiscSource>,
    stems: &[&str],
    say: &mut dyn FnMut(String),
) -> BTreeMap<String, h1_convert::ui::Card> {
    let mut out = BTreeMap::new();
    let Some(d) = disc else { return out };
    let read = d
        .disc
        .map("ui")
        .cloned()
        .context("the disc has no ui.map")
        .and_then(|e| Ok(H1Map::from_bytes(&d.iso.read(&e)?)?));
    let ui = match read {
        Ok(ui) => ui,
        Err(e) => {
            say(format!("Xbox disc ui.map: no menu names or descriptions: {e:#}"));
            return out;
        }
    };
    for stem in stems {
        let lower = stem.to_ascii_lowercase();
        // This runs before source memoization, so a warm tag store gets
        // the picture without rebuilding the level. The menu's own picture
        // is the level's picture; a rendered card (`preview.png`) stands in
        // only where the menu has none (docs/games/h1/level-cards.md).
        if let Err(e) = write_menu_picture(&ui, game_dir, &lower) {
            say(format!("{lower}: no menu picture: {e:#}"));
        }
        let card = match h1_convert::ui::mp_card(&ui, &lower) {
            Ok(Some(c)) => Some(c),
            _ => h1_convert::ui::campaign_card(&ui, &lower).ok().flatten(),
        };
        if let Some(c) = card {
            out.insert(lower, c);
        }
    }
    out
}

/// The script tables a campaign conversion reads from the two discs'
/// `default.xbe`: `None` when the Halo 1 disc does not open as a disc.
pub fn campaign_scripting(
    h1: &DiscRef,
    h2: &DiscRef,
    repo: &tags::repo::TagRepo,
) -> Result<Option<h1_campaign::Scripting>> {
    let mut iso = match h1.open() {
        Ok(iso) => iso,
        Err(DiscError::Xiso(..)) => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let e = iso
        .find("/default.xbe")
        .context("no default.xbe on the Halo 1 disc")?;
    let h1_xbe = iso.read(&e)?;
    let mut iso = h2.open()?;
    let e = iso
        .find("default.xbe")
        .context("no default.xbe on the Halo 2 disc")?;
    let h2_xbe = iso.read(&e)?;
    Ok(Some(h1_campaign::Scripting::from_repo(&h1_xbe, &h2_xbe, repo)?))
}

/// The campaign conversion's layers: everything, scripts when the Halo 1
/// disc's XBE gave them, and all the sounds they reference.
pub fn campaign_options(scripts: Option<&h1_campaign::Scripting>) -> h1_campaign::Options<'_> {
    h1_campaign::Options {
        scripts,
        ..Default::default()
    }
}

/// The picture Halo 1's menu shows for `stem` (`h1_convert::ui::menu_preview`),
/// kept as the level's [`h1_store::MENU_PICTURE`]; nothing for a map the
/// menu lists do not name.
fn write_menu_picture(ui: &H1Map, game_dir: &Path, stem: &str) -> Result<()> {
    let Some(png) = h1_convert::ui::menu_preview_png(ui, stem)? else {
        return Ok(());
    };
    let path = h1_store::level_dir(game_dir, stem).join(h1_store::MENU_PICTURE);
    if hostfs::read(&path).is_ok_and(|old| old == png) {
        return Ok(());
    }
    content::store::write_atomic(&path, &png).with_context(|| path.display().to_string())
}

pub use h1_store::sources::ce_dir;

/// The import of the discs [`Request::iso`] and [`Request::h2_disc`] name.
/// `Err` only when nothing could start (a disc unreadable, Halo 2 not
/// extracted); a level that fails is in the summary and the store.
pub fn import(r: &Request, say_out: &mut dyn FnMut(String)) -> Result<Summary> {
    let halo1 = r.iso.filter(|p| p.fs_is_file()).map(|p| DiscRef::Path(p.to_owned()));
    import_discs(r, halo1, &DiscRef::Path(r.h2_disc.to_owned()), say_out)
}

/// The import of Halo 1 disc `halo1` (none: only the Custom Edition folders
/// of `r`), with Halo 2's disc `halo2` for the campaign's script tables.
/// [`Request::iso`] and [`Request::h2_disc`] are not read: the browser has
/// no path for either. Errors as [`import`].
pub fn import_discs(
    r: &Request,
    halo1: Option<DiscRef>,
    halo2: &DiscRef,
    say_out: &mut dyn FnMut(String),
) -> Result<Summary> {
    import_discs_progress(r, halo1, halo2, say_out, &mut |_, _, _| {})
}

/// [`import_discs`], with `progress(done, total, stem)` told as each wanted
/// source starts converting (the browser's progress line).
pub fn import_discs_progress(
    r: &Request,
    halo1: Option<DiscRef>,
    halo2: &DiscRef,
    say_out: &mut dyn FnMut(String),
    progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<Summary> {
    import_discs_until(r, halo1, halo2, say_out, progress, &|| false)
}

/// Stop before starting a new level, then finish the store for the levels
/// already imported.
pub fn import_discs_until(
    r: &Request,
    halo1: Option<DiscRef>,
    halo2: &DiscRef,
    say_out: &mut dyn FnMut(String),
    progress: &mut dyn FnMut(usize, usize, &str),
    cancelled: &dyn Fn() -> bool,
) -> Result<Summary> {
    if cancelled() {
        return Ok(Summary::default());
    }
    let started_all = Instant::now();
    // The console's shape is the Halo 3 import's (`h1_store_console`): a short
    // line per map, the notes the maps said (a repeat once, with its count)
    // and the timings at the end; every line is in `<store>/halo1/import.log`.
    let log = RefCell::new(Log::default());
    let mut say = |l: String| {
        log.borrow_mut().push(l.clone());
        say_out(l);
    };
    let mut notes = Notes::default();
    let mut timings = Timings::default();
    let root = content::store::tags_root(r.data);
    if r.need_halo2 && !halo2_extracted(&root) {
        bail!(
            "Halo 2 is not extracted into {}: run `h2 tags extract` first (the Halo 1 levels name Halo 2 templates by key)",
            root.display()
        );
    }
    let mut disc = match halo1 {
        Some(src) => {
            let mut iso = src.open()?;
            let d = Disc::open(&mut iso).with_context(|| src.label())?;
            Some(DiscSource { src, iso, disc: d })
        }
        None => None,
    };
    let disc_list = match &disc {
        Some(d) => disc_sources(&d.disc)?,
        None => Vec::new(),
    };
    let ce_dirs: Vec<PathBuf> = r.ce.iter().map(|d| ce_dir(d)).collect();
    let mut ce_list = Vec::new();
    for d in &ce_dirs {
        ce_list.extend(ce_sources(d)?);
    }
    let plan = plan(disc_list, ce_list);
    if plan.sources.is_empty() {
        bail!("no Halo 1 maps: give the disc (halo1.iso) or --ce DIR");
    }
    for s in &plan.skipped {
        say(format!("{}: {}", s.stem, s.why));
    }
    // A level somebody deleted comes back when it is asked for by name.
    let away = h1_store::away::stems(h1_store::key::Game::Halo1, &root);
    let wanted: Vec<&Source> = plan
        .sources
        .iter()
        .filter(|s| if r.only.is_empty() { !away.contains(&s.stem) } else { r.only.iter().any(|o| o.eq_ignore_ascii_case(&s.stem)) })
        .collect();
    if !away.is_empty() && r.only.is_empty() {
        let names: Vec<&str> = away.iter().map(String::as_str).collect();
        say(format!("deleted before, so not converted: {} (`--only <level>` has one back)", names.join(", ")));
    }
    if wanted.is_empty() {
        if r.only.is_empty() {
            return Ok(Summary { skipped: plan.skipped, ..Summary::default() });
        }
        bail!("none of the maps is one of --only {}", r.only.join(", "));
    }
    if r.dry_run {
        for s in &wanted {
            say(format!("would import {} into {}", s.stem, root.display()));
        }
        return Ok(Summary {
            skipped: plan.skipped,
            ..Summary::default()
        });
    }
    if cancelled() {
        return Ok(Summary { skipped: plan.skipped, ..Summary::default() });
    }
    // Halo 1's race variants, played by our Race script, into the game's
    // variant list (docs/games/h1/multiplayer/race.md).
    let variant_dir = r.data.join("game-variants");
    match h1_convert::race_variants::write(&variant_dir) {
        Ok(files) => say(format!("race variants: {}", files.join(", "))),
        Err(e) => say(format!("race variants: not written: {e}")),
    }
    let mut store = Store::open(&root).map_err(|e| anyhow!("{}: {e}", root.display()))?;
    let version = converter_version();
    let stale = store.converter().as_deref() != Some(version.as_str());
    // Errors carry the converters' version; `--force` or a new version
    // drops those of an older one, and what still fails is found again.
    store.start_import(&version, r.force || stale);
    // The store's sources were done under the converter it records; under
    // a new one none is, the maps this run leaves alone included. The new
    // version is recorded now, with the errors of the old one dropped, so
    // each source this run finishes (`add_source` commits) stays done when
    // the run is stopped part way.
    if stale {
        store.forget_sources(&version).map_err(|e| anyhow!("{e}"))?;
    }
    // `--force` converts again: the memo starts empty, and serves a tag
    // only once a source of this run converted it.
    if r.force {
        store.memo_clear();
    }
    for l in store.memo_bad_lines() {
        say(l.clone());
    }
    let first_source = wanted[0];
    let mut bases = Bases {
        root: root.clone(),
        modes: HashMap::new(),
    };
    let mut sum = Summary {
        skipped: plan.skipped.clone(),
        ..Summary::default()
    };
    let mut scripting: Option<Result<Option<h1_campaign::Scripting>, String>> = None;
    let mut glyphs = WeaponGlyphs::start(r.data, r.force);
    let donors = if wanted.iter().any(|s| s.kind.is_pc_file()) {
        text_donors(&ce_dirs, disc.as_mut(), &mut say)
    } else {
        Arc::new(Vec::new())
    };
    let mut shared_elite = None;
    let stems: Vec<&str> = wanted.iter().map(|s| s.stem.as_str()).collect();
    let menu = menu_cards(&root.join(NATIVE), disc.as_mut(), &stems, &mut say);
    let index = disc.as_ref().map(DiscIndex::from);
    let total = wanted.len();
    let mut started = 0;
    let mut stopped = false;
    // `--force` and `--verify-memo` convert every level. A run with no
    // weapon pictures to add to opens every map to draw them.
    let every = r.force || r.verify_memo;
    let mut ingredients = recipe::Ingredients::new(&root, index.as_ref(), halo2, &ce_dirs);
    let known = if every || !glyphs.kept() {
        BTreeMap::new()
    } else {
        known_levels(&store, &wanted, &mut ingredients, &menu)
    };
    let mut converted = false;
    let read = prefetch(wanted, index.as_ref(), &ce_dirs, &donors, &known, |(s, read)| {
        if cancelled() {
            stopped = true;
            bail!("conversion cancelled before {}", s.stem);
        }
        progress(started, total, &s.stem);
        started += 1;
        log.borrow_mut().section(&s.stem);
        let stem = s.stem.clone();
        // What a map says while it converts: kept, and printed after the
        // maps once however many maps said it.
        let mut map_say = |l: String| {
            log.borrow_mut().push(l.clone());
            notes.add(&stem, &l);
        };
        let opened = match read {
            Ok(Read::Opened(o)) => Ok(o),
            Ok(Read::Same(sha)) => {
                // A level this run converted can have moved what this one
                // is made from.
                let same = !converted
                    || ingredients
                        .recipe(s, &sha, menu.get(&s.stem), &store)
                        .is_ok_and(|r| store.level_held(&s.stem, &r) == Held::Unchanged);
                if same {
                    let report = SourceReport::unchanged(s);
                    say(report.console_line());
                    sum.sources.push(report);
                    return Ok(());
                }
                open_source(index.as_ref(), s, &ce_dirs, &donors)
            }
            Err(e) => Err(e),
        };
        let opened = match opened {
            Ok(o) => o,
            Err(e) => {
                let why = format!("{e:#}");
                say(format!("{}: {why}", s.stem));
                // Kept with the store, so that what lists its levels can say
                // why this one is not there. One converted before stays.
                let kept = store.level(&s.stem).is_some();
                if !kept && let Some(k) = unopened_key(&s.stem) {
                    let _ = store.record_error(&s.stem, &k, &why);
                    let _ = store.refuse_conversion(&s.stem, std::slice::from_ref(&k));
                }
                sum.sources.push(SourceReport {
                    stem: s.stem.clone(),
                    kind: s.kind,
                    level: s.level,
                    counts: Counts::default(),
                    errors: 1,
                    result: LevelResult::Refused(vec![why]),
                    kept,
                    stages: Stages::default(),
                });
                return Ok(());
            }
        };
        if let Some(k) = unopened_key(&s.stem) {
            store.clear_errors(&k);
        }
        // Where a PC-format map's resource references resolve, once, each
        // unresolved one by name.
        if s.kind.is_pc_file() {
            let report = opened.h1.resource_report();
            // The counts differ per map: the log's. Each unresolved one is a note.
            log.borrow_mut().push(format!("{}: {}", s.stem, report.line()));
            for u in &report.unresolved {
                map_say(format!("unresolved: {u}"));
            }
            // Halo PC's shell menu text no source has: no Halo 2 screen reads it, so the log only.
            for u in &report.menu_text {
                log.borrow_mut().push(format!("{}: PC menu text, not converted: {u}", s.stem));
            }
        }
        // A protected map's groups and names were put back as it opened;
        // what was, once.
        if let Some(p) = opened.h1.protection() {
            map_say(format!("{}: {}", s.stem, p.line()));
        }
        // Unchanged or not, the map's weapons are drawn if the set lacks them.
        glyphs.draw(&opened.h1, &s.stem, &mut map_say);
        // What the level is made from, before converting it.
        let recipe = ingredients.recipe(s, &opened.sha, menu.get(&s.stem), &store);
        let why = match &recipe {
            Ok(recipe) => {
                let held = store.level_held(&s.stem, recipe);
                if held == Held::Unchanged && !every {
                    let report = SourceReport::unchanged(s);
                    say(report.console_line());
                    sum.sources.push(report);
                    return Ok(());
                }
                held.why().unwrap_or_else(|| "asked for".into())
            }
            Err(e) => format!("what it is made from did not read: {e:#}"),
        };
        log.borrow_mut().push(format!("converted because: {why}"));
        converted = true;
        store.level_unmade(&s.stem);
        store.level_unmade(AFTER);
        let h1_src = disc.as_ref().map(|d| d.src.clone());
        let mut cx = Cx {
            store: &mut store,
            bases: &mut bases,
            source: s,
            recipe: recipe.as_ref().ok(),
            opened: &opened,
            h1_src: h1_src.as_ref(),
            disc: disc.as_mut(),
            shared_elite: &mut shared_elite,
            menu: &menu,
            h2_disc: halo2,
            scripting: &mut scripting,
            say: &mut map_say,
            verify_memo: r.verify_memo,
            mismatches: &mut sum.memo_mismatches,
            asset_keys: BTreeSet::new(),
        };
        let report = cx.source();
        // The full lines are the log's; the console gets the short one.
        let steps = &report.stages;
        log.borrow_mut().push(crate::console::took(steps.assets.time + steps.objects.time + steps.level.time));
        log.borrow_mut().push(report.line());
        log.borrow_mut().push(report.stages_line());
        say(report.console_line());
        for (name, d) in [
            ("assets", report.stages.assets.time),
            ("objects", report.stages.objects.time),
            ("level", report.stages.level.time),
        ] {
            timings.add(name, d);
        }
        for e in match &report.result {
            LevelResult::Refused(w) => w.as_slice(),
            _ => &[],
        } {
            map_say(e.clone());
        }
        ingredients.converted(s.kind);
        if let Ok(recipe) = recipe
            && report.errors == 0
            && report.result == LevelResult::Entered
        {
            store.level_made(&s.stem, recipe);
        }
        sum.sources.push(report);
        store
            .add_source(s, &opened.name, &opened.sha, std::slice::from_ref(&s.stem))
            .map_err(|e| anyhow!("{e}"))
    });
    if !stopped {
        read?;
    }
    glyphs.finish(&mut say)?;
    log.borrow_mut().section("after the levels");
    // A run that converted nothing leaves what was made after the levels as
    // it is, once an earlier run finished it.
    let after = every || converted || !store.step_done(AFTER);
    if after {
        // The armour pass can bind the CE reflection cube once level assets exist.
        // The CE roster also applies to other games' campaigns. Generate it
        // once, including for a multiplayer-only import, from loose tags.
        if halo2_extracted(&root) && !root.join("maps/single_player_shared.txt").fs_is_file() {
            say("Brute and Drone not generated: campaign gameplay tags are not installed".into());
        } else if halo2_extracted(&root) {
            let mut repo = TagRepo::gameplay(&root, map::CacheType::Campaign)?;
            let cast = cast::install(&mut repo, &mut store, first_source, &mut say)?;
            log.borrow_mut().push(format!("Brute and Drone: {} new, {} reused", cast.counts.new, cast.counts.reused));
            for (verb, names) in [("Added", &cast.added), ("Updated", &cast.updated)] {
                if !names.is_empty() {
                    say(format!("{verb} {} for Halo 1's campaign levels", listed(names)));
                }
            }
        }
        // Resolve the imported pistol only after all the selected maps have
        // supplied their first-person and world models.
        let had = brute_pistol::installed(&store);
        let pistol = brute_pistol::install(&mut store, first_source)?;
        log.borrow_mut().push(format!("Brute Plasma Pistol: {} new, {} reused", pistol.new, pistol.reused));
        if pistol.new > 0 {
            say(format!("{} the Brute Plasma Pistol", if had { "Updated" } else { "Added" }));
        }
        store.step_finished(AFTER);
    }
    let ending = sum.ending(total);
    log.borrow_mut().push(ending.words("Halo 1"));
    // The log is what the maps said; the notes and timings below are its summary.
    let full = log.take();
    // What the maps said, a line several said once with its count.
    if !notes.is_empty() {
        say_out_lines(&mut say, "notes (a line said by several maps is printed once; every line is in the log):", notes.lines(MAX_NOTES));
    }
    let committing = Instant::now();
    store.commit().map_err(|e| anyhow!("{e}"))?;
    timings.add("store commit", committing.elapsed());
    // A run that made nothing superseded nothing.
    if after {
        // What this run superseded, now that the index no longer names it
        // (docs/games/h1/asset-store.md, "Sweeping old variants").
        match store.sweep(h1_store::SWEEP_GRACE) {
            Ok(swept) if !swept.is_empty() => say(format!("store: {}", swept.line())),
            Ok(_) => {}
            Err(e) => say(format!("store: superseded versions not removed: {e}")),
        }
        // The raw files the swept tags and any rewritten texture pack were the
        // last to name (docs/formats/tags/tag-repo.md, "Pruning raw resources").
        match store.prune_raws(h1_store::RAW_GRACE) {
            Ok(pruned) if !pruned.removed.is_empty() => say(format!("store: {}", pruned.line())),
            Ok(_) => {}
            Err(e) => say(format!("store: raw files nothing names not removed: {e}")),
        }
    }
    let file = root.join(key::Game::Halo1.dir()).join("import.log");
    match full.write(&file) {
        Ok(()) => say(format!("the full detail of every map is in {}", file.display())),
        Err(e) => say(format!("{}: not written: {e}", file.display())),
    }
    for line in timings.lines(started_all.elapsed()) {
        say(line);
    }
    say(ending.words("Halo 1"));
    Ok(sum)
}

/// Says `head`, then each of `lines`.
fn say_out_lines(say: &mut dyn FnMut(String), head: &str, lines: Vec<String>) {
    say(head.to_owned());
    for l in lines {
        say(l);
    }
}

/// The Halo 1 weapon glyphs, drawn from the weapons' own models as the
/// sources are opened and kept at [`content::store::h1_weapon_glyphs`]
/// (docs/platform/input/button-icons.md, "Halo 1 weapon glyphs"). A weapon a
/// source has that cannot be drawn is said once, by name; the glyphs of the
/// other weapons stay.
struct WeaponGlyphs {
    file: PathBuf,
    before: h1_assets::glyphs::Set,
    set: h1_assets::glyphs::Set,
    said: BTreeSet<usize>,
}

impl WeaponGlyphs {
    /// The set kept from earlier imports, or none with `force`.
    fn start(data: &Path, force: bool) -> Self {
        let file = content::store::h1_weapon_glyphs(data);
        let before = if force {
            Default::default()
        } else {
            h1_assets::glyphs::Set::read(&file).unwrap_or_default()
        };
        Self {
            file,
            set: before.clone(),
            before,
            said: BTreeSet::new(),
        }
    }

    /// Whether an earlier import drew the weapons.
    fn kept(&self) -> bool {
        self.before != Default::default()
    }

    fn draw(&mut self, map: &H1Map, stem: &str, say: &mut dyn FnMut(String)) {
        for d in h1_assets::glyphs::add_to(&mut self.set, map) {
            if let Err(e) = d.result
                && self.said.insert(d.slot)
            {
                say(format!("{stem}: no weapon glyph: {e}"));
            }
        }
    }

    /// The grenades added, the set written if it changed.
    fn finish(self, say: &mut dyn FnMut(String)) -> Result<()> {
        let set = h1_assets::glyphs::with_grenades(self.set);
        if set == self.before {
            return Ok(());
        }
        set.write(&self.file)
            .with_context(|| format!("writing {}", self.file.display()))?;
        say(format!(
            "{} weapon glyphs written to {}",
            set.len(),
            self.file.display()
        ));
        Ok(())
    }
}

/// One source being imported.
struct Cx<'a> {
    store: &'a mut Store,
    bases: &'a mut Bases,
    source: &'a Source,
    /// What the level is made from, when that read.
    recipe: Option<&'a Recipe>,
    opened: &'a Opened,
    h1_src: Option<&'a DiscRef>,
    disc: Option<&'a mut DiscSource>,
    shared_elite: &'a mut Option<elite_hands::SharedElite>,
    /// Halo 1's menu names and descriptions by stem ([`menu_cards`]).
    menu: &'a BTreeMap<String, h1_convert::ui::Card>,
    h2_disc: &'a DiscRef,
    scripting: &'a mut Option<Result<Option<h1_campaign::Scripting>, String>>,
    say: &'a mut dyn FnMut(String),
    /// Convert memo hits anyway and compare ([`Request::verify_memo`]).
    verify_memo: bool,
    /// Each memo hit whose conversion put something else, named.
    mismatches: &'a mut Vec<String>,
    /// The keys this source's asset and object steps gave (put, reused,
    /// or left to the disc's): an asset converter's, never the level's
    /// own ([`level_held`]).
    asset_keys: BTreeSet<TagKey>,
}

/// Whether the disc's main file holds `k`: a Custom Edition map takes it,
/// and an error recorded for the key goes (`Store::clear_errors`).
fn disc_holds(store: &mut Store, k: &TagKey) -> bool {
    let held = store
        .entries(k)
        .iter()
        .any(|e| e.source == SourceKind::Disc && e.variant.is_none());
    if held {
        store.clear_errors(k);
    }
    held
}

impl<'a> Cx<'a> {
    fn source(&mut self) -> SourceReport {
        let mut stages = Stages::default();
        let mut variants: BTreeMap<TagKey, String> = BTreeMap::new();
        let mut errors = 0;
        // This source's errors are found again: one an earlier import
        // recorded, since fixed or no longer reached, refuses nothing.
        self.store.clear_level_errors(&self.source.stem);
        let opened = self.opened;
        let mut index = SourceIndex::new(&opened.h1);
        let started = Instant::now();
        errors += self.assets(&mut index, &mut stages.assets, &mut variants);
        stages.assets.time = started.elapsed();
        let started = Instant::now();
        errors += self.objects(&mut index, &mut stages.objects, &mut variants);
        stages.objects.time = started.elapsed();
        let started = Instant::now();
        let result = self.level(&mut stages.level.counts, &mut variants);
        stages.level.time = started.elapsed();
        let mut counts = Counts::default();
        for s in [&stages.assets, &stages.objects, &stages.level] {
            counts.plus(&s.counts);
        }
        SourceReport {
            stem: self.source.stem.clone(),
            kind: self.source.kind,
            level: self.source.level,
            counts,
            errors,
            kept: matches!(result, LevelResult::Refused(_)) && self.store.level(&self.source.stem).is_some(),
            result,
            stages,
        }
    }

    /// Each tag of a group the asset converters handle, the whole step and
    /// each shader in it through the memo ([`memoised`]): a level whose
    /// assets would come out as they did is given them without converting
    /// one, and when they would not, the other groups convert every time
    /// (docs/games/h1/asset-store.md, "Conversion memo").
    fn assets(
        &mut self,
        index: &mut SourceIndex<'a>,
        stage: &mut Stage,
        variants: &mut BTreeMap<TagKey, String>,
    ) -> usize {
        use h1_assets::store::Ctx;
        let opened: &'a Opened = self.opened;
        let h1 = &opened.h1;
        let mut env = match Env::new(
            &Ctx {
                store: self.store,
                source: self.source,
                map: h1,
            },
            StoreTemplates::default(),
        ) {
            Ok(e) => e,
            Err(e) => {
                (self.say)(format!("{}: {e}", self.source.stem));
                return 1;
            }
        };
        let mut errors = 0;
        // A vehicle's model carries its powered mass points as markers, as
        // the object converter builds it: the stored `mode` is the one the
        // vehicle's `hlmt` names.
        let (markers, marker_errors) = h1_objects::convert::vehicle_model_markers(h1);
        env.model_markers = markers;
        for e in marker_errors {
            errors += 1;
            (self.say)(format!("  {e}"));
        }
        // A weapon's models draw its rounds counter as the weapon's
        // digits, as the object converter builds them.
        let (rounds, rounds_errors) = h1_objects::convert::weapon_model_rounds(h1);
        env.model_rounds = rounds;
        for e in rounds_errors {
            errors += 1;
            (self.say)(format!("  {e}"));
        }
        // The keys left to the disc, which a level whose step is known
        // leaves to it as well.
        let mut disc = BTreeSet::new();
        let mut tags = Vec::new();
        for tag in h1.tags() {
            let Some(g) = h2_group(tag.group) else {
                continue;
            };
            if self.source.kind.is_pc_file()
                && let Ok(k) = key::key(FourCC(g), &tag.name.to_ascii_lowercase())
                && disc_holds(self.store, &k)
            {
                stage.counts.disc_wins += 1;
                self.asset_keys.insert(k.clone());
                disc.insert(k);
                continue;
            }
            tags.push(tag);
        }
        let step = self.recipe.filter(|_| errors == 0).and_then(|r| asset_step(r, &env, &disc));
        let (source, verify) = (self.source, self.verify_memo);
        let mut whole = MemoCounts::default();
        let mut differ = Vec::new();
        let put = memoised(
            &mut *self.store,
            source,
            Converter::Assets,
            &mut StepReader(step),
            verify,
            &mut whole,
            &mut differ,
            "the assets",
            |store, _| {
                convert_assets(store, source, h1, &env, index, &tags, verify, &mut stage.memo, self.mismatches, self.say)
            },
        );
        self.mismatches.extend(differ);
        stage.memo.step = whole.hit > 0;
        stage.memo.checked += whole.checked;
        stage.memo.mismatched += whole.mismatched;
        let (put, failed) = match put {
            Ok(put) => (put, 0),
            Err(Failed { put, errors }) => (put, errors),
        };
        for (k, out) in put {
            stage.counts.add(&out);
            note_variant(variants, &k, &out);
            self.asset_keys.insert(k);
        }
        errors + failed
    }

    /// Each object tag, through the memo and the object converter.
    fn objects(
        &mut self,
        index: &mut SourceIndex<'a>,
        stage: &mut Stage,
        variants: &mut BTreeMap<TagKey, String>,
    ) -> usize {
        let opened: &'a Opened = self.opened;
        let h1 = &opened.h1;
        let objects: Vec<(&Tag, ([u8; 4], String))> = h1
            .tags()
            .iter()
            .filter(|t| {
                h1_objects::h1::OBJECT_TYPES
                    .iter()
                    .any(|g| t.group == Group::new(g))
            })
            .map(|t| (t, (t.group.0.to_be_bytes(), t.name.to_ascii_lowercase())))
            .collect();
        if objects.is_empty() {
            return 0;
        }
        let mode = match self.bases.mode(self.source.level) {
            Ok(mode) => mode,
            Err(e) => {
                (self.say)(format!("{}: objects: {e:#}", self.source.stem));
                return 1;
            }
        };
        let base = &mode.base;
        let base_id = mode.fingerprint;
        let mut templates = h1_objects::to_store::RepoTemplates(&mut mode.repo);
        let mut errors = 0;
        for (tag, o) in &objects {
            if self.source.kind.is_pc_file()
                && let Ok(k) = key::key(FourCC(o.0), &o.1)
                && disc_holds(self.store, &k)
            {
                stage.counts.disc_wins += 1;
                self.asset_keys.insert(k);
                continue;
            }
            let mut reader = TagReader { index: &mut *index, tag: *tag, work: Some(Work::Object(&base_id)) };
            let (source, verify) = (self.source, self.verify_memo);
            let put = memoised(
                &mut *self.store,
                source,
                Converter::Objects,
                &mut reader,
                verify,
                &mut stage.memo,
                self.mismatches,
                &format!("{} {}", tag.group, tag.name),
                |store, reader| {
                    h1_objects::to_store::to_store_in(
                        reader.index,
                        base,
                        &mut templates,
                        store,
                        source,
                        std::slice::from_ref(o),
                    )
                    .map(|r| r.tags)
                },
            );
            match put {
                Ok(tags) => {
                    for (k, out) in &tags {
                        stage.counts.add(out);
                        note_variant(variants, k, out);
                        self.asset_keys.insert(k.clone());
                    }
                }
                Err(e) => {
                    errors += 1;
                    (self.say)(format!("  {e}"));
                }
            }
        }
        // Halo 1's global sounds, grenades and falling damage, and each
        // unit HUD's warning sounds, as sheets a Halo 1 build copies over
        // Halo 2's globals (docs/games/h1/assets/global-sounds.md).
        match h1_objects::globals_sheet::to_store(h1, base, &mut templates, self.store, self.source) {
            Ok(r) => {
                for (k, out) in &r.tags {
                    stage.counts.add(out);
                    note_variant(variants, k, out);
                    self.asset_keys.insert(k.clone());
                }
                variants.extend(r.variants);
            }
            Err(e) => {
                errors += 1;
                (self.say)(format!("  {e}"));
            }
        }
        errors
    }

    /// The level's name and description for the map list: Halo 1's own
    /// menu text, English ([`menu_cards`]); empty when its menu has none.
    fn menu_info(&self, stem: &str) -> h1_store::LevelInfo {
        let Some(card) = self.menu.get(&stem.to_ascii_lowercase()) else {
            return Default::default();
        };
        let one = |text: &str| {
            if text.is_empty() {
                BTreeMap::new()
            } else {
                BTreeMap::from([("en".to_owned(), text.to_owned())])
            }
        };
        h1_store::LevelInfo {
            names: one(&card.name),
            descriptions: one(&card.description),
            ..Default::default()
        }
    }

    /// The level: its scenario, BSPs and lightmaps, then its entry.
    fn level(
        &mut self,
        counts: &mut Counts,
        variants: &mut BTreeMap<TagKey, String>,
    ) -> LevelResult {
        let stem = self.source.stem.clone();
        let h1 = &self.opened.h1;
        let Some(scnr) = h1.tags().iter().find(|t| t.group == Group::new(b"scnr")) else {
            return self.refuse(&stem, None, "the map holds no scenario".into());
        };
        let scenario = scnr.name.to_ascii_lowercase();
        let scenario_key = match key::key(FourCC(*b"scnr"), &scenario) {
            Ok(k) => k,
            Err(e) => return self.refuse(&stem, None, e.to_string()),
        };
        // A closure that reaches a key this source failed to convert is
        // not converted. Another level's error is no reason: the asset and
        // object stages converted each such key again.
        let blocked = errored_in_closure(h1, scnr, self.store, &stem);
        if !blocked.is_empty() {
            let named: Vec<String> = blocked
                .iter()
                .map(|(t, k)| {
                    let why = self
                        .store
                        .errors_in(&stem)
                        .into_iter()
                        .find_map(|(ek, why)| (ek == k).then_some(why))
                        .unwrap_or("conversion error");
                    format!("{stem}: the closure reaches {} {} ({k}): {why}", t.group, t.name)
                })
                .collect();
            let keys: Vec<TagKey> = blocked.into_iter().map(|(_, k)| k).collect();
            let _ = self.store.refuse_conversion(&stem, &keys);
            return LevelResult::Refused(named);
        }
        // A Halo PC level reads the disc's copy of its own level kind of
        // each key the disc holds (`Store::disc_copy`), not the main file.
        if self.source.kind.is_pc_file() {
            for (k, v) in self.store.disc_copies(self.source.level) {
                variants.entry(k).or_insert(v);
            }
        }
        if self.source.level == LevelKind::Multiplayer
            && let Err(e) = self.elite_player(counts, variants)
        {
            return self.refuse(&stem, Some(&scenario_key), format!("Elite player: {e:#}"));
        }
        let set = match catch_unwind(AssertUnwindSafe(|| self.level_set(&scenario))) {
            Ok(Ok(s)) => s,
            Ok(Err(e)) => return self.refuse(&stem, Some(&scenario_key), format!("{e:#}")),
            Err(p) => {
                let why = p
                    .downcast_ref::<&str>()
                    .map(|s| (*s).to_owned())
                    .or_else(|| p.downcast_ref::<String>().cloned())
                    .unwrap_or_else(|| "panic".into());
                return self.refuse(&stem, Some(&scenario_key), format!("panicked: {why}"));
            }
        };
        let store = &*self.store;
        let asset_keys = &self.asset_keys;
        let held = |k: &TagKey| {
            store.is_errored_in(&stem, k) || level_held(asset_keys.contains(k))
        };
        let tags = match h1_convert::level::to_loose(&set, &|k| level_made(k, held(k))) {
            Ok(t) => t,
            Err(e) => return self.refuse(&stem, Some(&scenario_key), e.to_string()),
        };
        let mut put: BTreeSet<TagKey> = BTreeSet::new();
        for built in &tags.tags {
            match self.store.put_built(self.source, LEVEL_CONVERTER, built) {
                Ok(out) => {
                    counts.add(&out);
                    note_variant(variants, &built.tag.key, &out);
                    put.insert(built.tag.key.clone());
                }
                Err(e) => {
                    return self.refuse(&stem, Some(&scenario_key), format!("{}: {e}", built.tag.key));
                }
            }
        }
        // Every Halo 1 key the level names is in the store, or named.
        let mut missing = Vec::new();
        for k in &tags.reaches {
            if !put.contains(k) && self.store.entries(k).is_empty() && !self.store.is_errored_in(&stem, k) {
                let why = "no conversion put this tag (the level names it, no Halo 1 tag gave it)";
                let _ = self.store.record_error(&stem, k, why);
                missing.push(format!("{stem}: {k}: {why}"));
            }
        }
        let entry = LevelEntry {
            stem: stem.clone(),
            kind: self.source.level,
            source: self.source.kind,
            sandbox: NATIVE.into(),
            scenario: tags.scenario.clone(),
            variants: variants.clone(),
            info: self.menu_info(&stem),
        };
        match self.store.add_level(entry) {
            Ok(()) => {
                // The sky's cloud layer as the volumetric clouds'
                // (docs/games/h1/assets/sky.md, "Clouds"). One that does
                // not read is named; the level stands without it.
                let clouds = h1_convert::sky_clouds::document(h1, &stem).map_err(|e| e.to_string());
                let put = clouds
                    .and_then(|doc| self.store.put_level_clouds(&stem, doc.as_deref()).map_err(|e| e.to_string()));
                if let Err(e) = put {
                    eprintln!("{stem}: clouds not converted: {e}");
                }
                // The level's world, what the day cycle moves its sun by
                // (h1_convert::sky_world): the image takes no package's
                // `wrld` tag, so the game reads this file instead.
                if let Err(e) = self.store.put_level_world(&stem, h1_convert::sky_world::document(&stem).as_deref()) {
                    eprintln!("{stem}: world not written: {e}");
                }
                LevelResult::Entered
            }
            Err(StoreError::Errored { keys, .. }) => {
                // A key the store lacks that another level errored on, and
                // this one could not make: this level's failure too, so a
                // rerun under the same converters does not retry it.
                for k in &keys {
                    if !self.store.is_errored_in(&stem, k) {
                        let text = "the store has no such tag; another level's conversion of it failed";
                        let _ = self.store.record_error(&stem, k, text);
                    }
                }
                let mut why = missing;
                why.extend(keys.iter().map(|k| format!("{stem}: the closure reaches {k}, which errored")));
                LevelResult::Refused(why)
            }
            Err(StoreError::Missing { keys, .. }) => {
                let mut why = missing;
                let mut refused = Vec::new();
                for (k, by) in keys {
                    let text = format!("the store has no {k} (named by {by})");
                    let _ = self.store.record_error(&stem, &k, &text);
                    why.push(format!("{stem}: {text}"));
                    refused.push(k);
                }
                let _ = self.store.refuse_conversion(&stem, &refused);
                LevelResult::Refused(why)
            }
            Err(e) => self.refuse(&stem, Some(&scenario_key), e.to_string()),
        }
    }

    /// The level's own tags as the conversion makes them.
    fn level_set(&mut self, scenario: &str) -> Result<h1_convert::level::LevelSet> {
        let h1 = &self.opened.h1;
        match self.source.level {
            LevelKind::Multiplayer => {
                let base = &self.bases.mode(self.source.level)?.base;
                self.opened.multiplayer_level(scenario, base)
            }
            LevelKind::Campaign => {
                if self.source.kind.is_pc_file() {
                    bail!("no campaign conversion reads a Custom Edition map");
                }
                let h1_src = self
                    .h1_src
                    .context("a campaign level needs the Halo 1 disc (its scripts' tables)")?;
                let h2 = self.h2_disc;
                let templates = self.bases.mode(LevelKind::Campaign)?;
                let scripting = self
                    .scripting
                    .get_or_insert_with(|| {
                        campaign_scripting(h1_src, h2, &templates.repo).map_err(|e| format!("{e:#}"))
                    })
                    .as_ref()
                    .map_err(|e| anyhow!("the scripts' tables: {e}"))?;
                let opts = campaign_options(scripting.as_ref());
                Ok(h1_campaign::convert_set(h1, &templates.base, &mut templates.repo, &opts)?)
            }
        }
    }

    /// Records the level's error (on its scenario's key when it has one),
    /// lists the level, and gives the result. An earlier import's entry stays
    /// ([`Store::refuse_conversion`]).
    fn refuse(&mut self, stem: &str, scenario: Option<&TagKey>, why: String) -> LevelResult {
        let text = format!("{stem}: {why}");
        if let Some(k) = scenario {
            let _ = self.store.record_error(stem, k, &why);
            let _ = self.store.refuse_conversion(stem, std::slice::from_ref(k));
        }
        LevelResult::Refused(vec![text])
    }
}

/// The key a level whose file did not open has its error under: its
/// scenario's is in the file.
fn unopened_key(stem: &str) -> Option<TagKey> {
    key::key(FourCC(*b"scnr"), stem).ok()
}

/// Whether a tag the level conversion built is put with the level: the
/// bitmaps and text only this level has (its pickup text, `hmt `
/// included), the characters its actors become and the bipeds their
/// actor variants' colours make (`h1_objects::convert::Converter::
/// actor_biped`, keyed by the `actv` path: no Halo 1 biped gives them),
/// the effects and damage only its scripts name (with the particles,
/// movements and contrails those effects are built with), the item and vehicle collections
/// its netgame equipment and vehicle spawns name (no Halo 1 asset gives
/// them), and the shaders the asset stage leaves to the structure they are
/// drawn on (a layout whose stem the build generates: the glass's clear
/// stem, the terrain's detail program), with the generated stems and passes
/// they name. `held`: an asset converter made the key, or the store has
/// its error ([`level_held`]).
fn level_made(k: &TagKey, held: bool) -> bool {
    !held
        && matches!(
            &k.group.0,
            b"bitm"
                | b"unic"
                | b"shad"
                | b"stem"
                | b"spas"
                | b"vrtx"
                | b"hmt "
                | b"itmc"
                | b"vehc"
                | b"char"
                | b"bipd"
                | b"effe"
                | b"jpt!"
                // What an effect only the level names is built with: its
                // particles and their movement, contrails, point physics
                // and lights (`h1_objects` builds them in the level's
                // tree; d40's `large explosion small flare` light is one).
                | b"prt3"
                | b"pmov"
                | b"cont"
                | b"pphy"
                | b"ligh"
                // A fixture with placement lighting has its own machine.
                | b"mach"
        )
}

/// Whether a key the level conversion built is another step's, so the
/// level names the stored tag and does not put its own: this source's
/// asset or object step gave it this run (`from_assets`), and that step
/// named its copy. Any other key the level makes is put again, so the
/// store's dedup decides by the tag as built, payload included
/// ([`h1_store::Store::put_built`]): the same bytes another map or an
/// earlier import put are reused and their copy named; other bytes become
/// the level's own variant.
///
/// A key another map put is not held: the level would read the main file,
/// whatever it holds. The campaign levels' `halo1\h1\ui\shell\...
/// player_help_text_*` string lists, which every disc map's text gives,
/// kept a30's converter-17 main file with no rows payload while level
/// converter 20's copy with them was a variant only a30 named, and b30
/// failed at load. Gephyrophobia's lightmap, held by its first import, kept
/// the Halo PC page layout asset converter 14 restates.
fn level_held(from_assets: bool) -> bool {
    from_assets
}

/// Groups only the level stage makes (no Halo 1 asset converts to them):
/// an error recorded for one is the level's own to find again, never a
/// reason to refuse the level before it runs.
fn only_level_made(g: FourCC) -> bool {
    matches!(&g.0, b"hmt " | b"itmc" | b"vehc" | b"char")
}

/// The route bytes of an asset tag the memo serves on its own: a shader's
/// (its group stored as it is, or a sky's), `None` for the other groups
/// ("Conversion memo": what they read outside their tags).
fn memo_route(tag: &Tag, env: &Env) -> Option<[u8; 2]> {
    let group = tag.group.to_string();
    if !h1_convert::shad::H1_GROUPS.contains(&group.as_str()) {
        return None;
    }
    let native = h1_convert::h1_shaders::is_native_in(&env.native, &tag.group.0.to_be_bytes());
    Some([u8::from(native), u8::from(env.sky.shaders.contains(&tag.id))])
}

/// What an asset step with errors put, and how many it had.
struct Failed {
    put: Vec<(TagKey, Outcome)>,
    errors: usize,
}

/// Converts `tags`, each of a group the asset converters handle, a shader
/// through the memo.
#[allow(clippy::too_many_arguments)]
fn convert_assets<'a>(
    store: &mut Store,
    source: &Source,
    h1: &'a H1Map,
    env: &Env,
    index: &mut SourceIndex<'a>,
    tags: &[&'a Tag],
    verify: bool,
    memo: &mut MemoCounts,
    mismatches: &mut Vec<String>,
    say: &mut dyn FnMut(String),
) -> std::result::Result<Vec<(TagKey, Outcome)>, Failed> {
    let mut done = Failed { put: Vec::new(), errors: 0 };
    for &tag in tags {
        // A text tag no source has the text of (retail Halo PC's `ui.map`
        // lacks `slayer_edit\\var_kill_penalty`, which only its `loc.map`
        // holds) is said once and not converted. It is no error of the
        // map: no level names it, and one that did would be named for
        // reaching a tag nothing put.
        if let Some(why) = h1.missing_text(tag) {
            // Halo PC's shell menu text is in the log already (`resource_report`).
            if !h1.is_pc_menu_text(tag) {
                say(format!("  {} {}: no text in any source, not converted: {why}", tag.group, tag.name));
            }
            continue;
        }
        let route = memo_route(tag, env);
        let mut reader = TagReader { index: &mut *index, tag, work: route.as_ref().map(|r| Work::Asset(r)) };
        let put = memoised(
            store,
            source,
            Converter::Assets,
            &mut reader,
            verify,
            memo,
            mismatches,
            &format!("{} {}", tag.group, tag.name),
            |store, _| {
                let mut ctx = h1_assets::store::Ctx { store, source, map: h1 };
                h1_convert::store::to_store(&mut ctx, tag, env)
                    .map(|v| v.into_iter().map(|s| (s.key, s.outcome)).collect())
            },
        );
        match put {
            Ok(put) => done.put.extend(put),
            Err(e) => {
                done.errors += 1;
                say(format!("  {e}"));
            }
        }
    }
    if done.errors > 0 { Err(done) } else { Ok(done.put) }
}

fn note_variant(variants: &mut BTreeMap<TagKey, String>, k: &TagKey, out: &Outcome) {
    match out {
        Outcome::Variant(v) | Outcome::Reused { variant: Some(v) } => {
            variants.insert(k.clone(), v.clone());
        }
        _ => {}
    }
}

/// The Halo 1 tags a scenario reaches whose store keys have an error
/// recorded by `level`: `(tag, key)`. Another level's error for a key is
/// not counted: this level converted the key itself. A tag in a Custom
/// Edition resource map has no references to follow.
fn errored_in_closure<'m>(
    h1: &'m H1Map,
    root: &'m Tag,
    store: &Store,
    level: &str,
) -> Vec<(&'m Tag, TagKey)> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    let mut stack = vec![root];
    while let Some(t) = stack.pop() {
        if !seen.insert(t.id.0) {
            continue;
        }
        let g = h2_group(t.group).unwrap_or(t.group.0.to_be_bytes());
        if let Ok(k) = key::key(FourCC(g), &t.name.to_ascii_lowercase())
            && !only_level_made(k.group)
            && store.is_errored_in(level, &k)
        {
            out.push((t, k));
        }
        if t.resource.is_none()
            && let Ok(data) = h1.tag_data(t)
        {
            for f in h1_objects::refs::scan(h1, data) {
                if let Some(id) = f.tag
                    && let Ok(r) = h1.tag(id)
                {
                    stack.push(r);
                }
            }
        }
    }
    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
}

// ---------------------------------------------------------------------------
// What a store holds, as text (`h2 h1 store status|errors`, cmd-h1)

/// `h2 h1 store status`.
pub fn status_text(store: &Store) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "converters {}; revision {}\n",
        store.converter().as_deref().unwrap_or("none"),
        &store.revision()[..store.revision().len().min(12)]
    ));
    out.push_str("sources:\n");
    for s in store.sources() {
        let kind = s.kind.as_str();
        out.push_str(&format!(
            "  {kind:4} {} {} levels {}\n",
            &s.sha256[..s.sha256.len().min(12)],
            s.name,
            s.levels.join(",")
        ));
    }
    let names = store.level_names();
    out.push_str(&format!("levels listed: {}\n", names.len()));
    for n in &names {
        if let Some(l) = store.level(n) {
            out.push_str(&format!(
                "  {n} ({:?}, {}, sandbox {}, {} variant key(s))\n",
                l.kind,
                l.source.as_str(),
                l.sandbox,
                l.variants.len()
            ));
        }
    }
    let mut groups: BTreeMap<String, usize> = BTreeMap::new();
    let mut variants = 0;
    let keys: Vec<&TagKey> = store.keys().collect();
    // Every key the store holds carries its game's format marker
    // (`h1_store::Store::put`): `bipd·h1`, `bipd·h3`.
    let format = store.game().format();
    for k in &keys {
        *groups.entry(format.label(k.group)).or_default() += 1;
        variants += store.entries(k).iter().filter(|e| e.variant.is_some()).count();
    }
    out.push_str(&format!("keys: {}, variant files: {variants}\n", keys.len()));
    for (g, n) in &groups {
        out.push_str(&format!("  {g:8} {n}\n"));
    }
    let lines = store.error_lines();
    let errors = lines.iter().filter(|l| l.2.is_some()).count();
    let refused = store.refused_levels().into_iter().filter(|(l, _)| store.level(l).is_none()).count();
    out.push_str(&format!(
        "errors: {errors}; levels not listed: {refused} (`h2 h1 store errors`)\n"
    ));
    out
}

/// `h2 h1 store errors`.
pub fn errors_text(store: &Store) -> String {
    let mut by_level: BTreeMap<&str, (Vec<String>, Vec<String>)> = BTreeMap::new();
    for (level, key, why) in store.error_lines() {
        let e = by_level.entry(level).or_default();
        match why {
            Some(w) => e.0.push(format!("  error {key}: {w}")),
            None => e.1.push(format!("  reaches {key}")),
        }
    }
    if by_level.is_empty() {
        return "no errors\n".into();
    }
    let mut out = String::new();
    for (level, (errors, refused)) in by_level {
        let listed = match (refused.is_empty(), store.level(level).is_some()) {
            (true, _) => "listed",
            (false, true) => "listed as it was imported before; the new import failed",
            (false, false) => "NOT listed",
        };
        out.push_str(&format!("{level}: {listed}\n"));
        for l in errors.iter().chain(&refused) {
            out.push_str(l);
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
#[path = "import_tests.rs"]
mod tests;

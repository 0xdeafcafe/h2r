//! `h2 import halo3` into the tag store: Halo 3's bitmaps, sounds,
//! structure BSPs and level of a map set, under `halo3\` (docs/games/h3/import.md, "Import CLI";
//! docs/games/h1/asset-store.md, "One store, several games").
//!
//! It sits beside `h2 import halo1` ([`h1_import::import`]) and uses the
//! same [`h1_store::Store`], opened for [`Game::Halo3`]: its files are in
//! `<store>/halo3/`, its keys carry the `halo3\` prefix. Per map of the
//! request (default all playable maps on the disc, [`disc_maps`]), the
//! import opens the map and the shared maps
//! its `play` tag names. One index of the disc's populated bitmap rows
//! ([`h3_map::disc::resource_index`]) serves the whole export.
//!
//! | Step | Entry | Puts |
//! |---|---|---|
//! | bitmaps | `h3_assets::store::read_bitmap` and `ReadBitmap::convert` (one worker per core), each `bitm` of the map | `halo3\<path>.bitm` |
//! | sounds | every sound, loop and environment through `h3_assets::sounds` | `snd!`, `lsnd` and `snde` keys under `halo3` |
//! | structure | `h3_convert::structure::convert` and `to_store`, each structure BSP | `halo3\<bsp path>.sbsp` and `.ltmp` |
//! | lightmaps | [`lightmaps`]: each structure BSP's lighting through `h3_convert::lighting::convert`; run for each map as its tags are done, alongside the next maps' tags, on up to [`JOB_WORKERS`] threads ([`run_job`], [`finish_deferred`]) | `<data>/lightmaps/<stem>-bsp<N>/<state hash>.h2lm` |
//! | level | [`crate::h3_store_level::level`]: the placed objects, the Spartan's models and graphs (`h3_convert::characters::convert_spartan`), the Halo 3 weapons and equipment of the `halo3` sandbox rows (`h3_convert::arsenal`), its vehicles (`h3_convert::vehicles`, each written over Halo 2's of its kind), the native Halo 3 shaders (the structure's and the object models') and the placeholder shaders, `h3_convert::scenario::convert`, the entry | `halo3\<path>.weap`, `.eqip`, `.proj`, `.jpt!`, `.vehi` and their models, `halo3\<rm path>@<chart>.rmsh`, `halo3\<rm path>.shad`, `halo3\<scenario path>.scnr`, `halo3/levels/<stem>.toml` (with the level's names, descriptions and teams per game type, [`crate::h3_store_info`]), `halo3/levels/<stem>/clouds.yaml` (the level content's `[clouds]`), `halo3/levels/<stem>/preview.jpg` (the disc's picture), `halo3\level_pictures\<stem>.bitm` (the same picture, the one the built map carries) |
//! | water packs | [`water_pack`]: each structure BSP's cluster and instance water surfaces and their looks through `h3_convert::water::pack` | `<data>/materials/<stem>-bsp<N>/water.h2wp` |
//! | texture packs | [`texture_packs`], in the same parallel step: each structure BSP's native materials' maps and the level's object materials' through `h3_convert::textures::pack`; each pack an index whose maps' pixels are the store's raw files, stored once however many packs name them ([`crate::h3_store_packs`]) | `<data>/materials/<stem>-bsp<N>/textures.h2tp`, `<data>/tags/raw/<hh>/<sha256>` |
//!
//! A tag that does not convert (a format Halo 2 has no form for, a BSP the
//! writer refuses) is a named error recorded under its key and the map's
//! stem, as for Halo 1 (`h2 h1 store errors` reads them); the other tags
//! import. The log and `--verbose` name bitmaps omitted by design, including
//! arrays and entries with no pixels on the disc (docs/games/h3/bitmaps.md).
//!
//! A background sound or sound environment that does not store is left out of the palettes, its clusters naming none
//! (`h3_convert::acoustics::Acoustics::keeping`), so the level still enters;
//! what a sound loses on the way (a detail flag, a mix-down) is printed, not
//! recorded, since the level reaches those tags. So is each placement or field the scenario
//! conversion leaves out, under its Halo 3 tag's key (docs/games/h3/scenario.md).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use crate::DiscRef;
use hostfs::PathExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use timeline::host_clock::Instant;

use anyhow::{Context, Result, anyhow};
use h1_objects::base::stored_materials as halo2_globals;
use h1_store::key::Game;
use h1_store::{Built, LevelKind, Outcome, Source, SourceKind, Store};
use h3_assets::store::{Ctx, ReadBitmap, Sink};
use h3_convert::scenario::campaign::Reached;
use h3_convert::scenario::{BspRef, apply_zone_skies};
use h3_convert::structure;
use h3_convert::structure::floors::{Ground, Placed};
use h3_map::bitmap::Pages;
use crate::h3_store_level::Campaign;
use h3_map::disc;
use map::FourCC;
use sha2::{Digest, Sha256};
use tags::repo::{TagKey, TagRepo};

use crate::h3_store_console::{Console, Timings};
use crate::h3_store_earlier::Earlier;
use crate::h3_store_glyphs::WeaponGlyphs;
use crate::h3_store_level::{self, LevelInputs, LevelStep};
use crate::h3_store_losses::{self, Loss};
use crate::h3_store_maps::Maps;
use crate::h3_store_packs::PackFiles;
use crate::h3_store_memo::{Memo, Receipt};

/// The `h3` part ([`crate::h3_store_parts`]): the number every inputs hash
/// and index line carries. Raising it converts every map whole and the
/// cast again. An output change raises its own part instead
/// (`h3_store_parts::LEVEL`, `HUD`, `STRUCTURE`, `STRINGS`, `CAST`, or
/// the sounds' and bitmaps' `OUTPUT_VERSION`), so a HUD change does not
/// convert every map's level again.
pub const CONVERTER: u32 = 262;

/// Keep the multiplayer batch first, then convert missions in campaign order.
/// This keeps existing multiplayer imports and fresh installs in the same
/// order for shared tags, and switches gameplay templates just once. The
/// two film levels come last, when the missions have written the player.
pub fn disc_maps(iso: &DiscRef) -> Result<Vec<String>> {
    source_maps(Maps::disc(iso))
}

/// [`disc_maps`] of the disc and the loose maps beside it
/// ([`crate::h3_store_maps`]).
pub fn source_maps(source: Maps) -> Result<Vec<String>> {
    let mut maps = playable(source)?;
    maps.sort_by_key(|stem| (campaign_level(stem), h3_map::campaign::cutscene_level(stem)));
    Ok(maps)
}

/// Whether the map `stem` is a campaign level, a mission or one of the two
/// that hold only a film (not a
/// multiplayer map): what the import before boot leaves for later when it
/// is stale (docs/games/h3/import.md, "Prepare").
pub fn campaign_level(stem: &str) -> bool {
    h3_map::campaign::campaign_map(&stem.to_ascii_lowercase())
}

/// All playable map headers shared by native and browser imports, sorted by stem.
pub fn playable_maps(iso: &DiscRef) -> Result<Vec<String>> {
    playable(Maps::disc(iso))
}

/// [`playable_maps`] of the disc and the loose maps beside it. A loose map
/// is there to be imported: one whose header does not read, or that is
/// not a multiplayer map or a campaign level, is an error naming it.
pub fn playable(source: Maps) -> Result<Vec<String>> {
    let list = source.kinds()?;
    let mut maps = Vec::new();
    for map in &list {
        let file = format!("{}.map", map.stem);
        let playable = match &map.kind {
            Ok(h3_map::MapType::Multiplayer) => true,
            Ok(h3_map::MapType::Campaign) => campaign_level(&map.stem),
            _ => false,
        };
        if !playable {
            if let Some(path) = source.loose_file(&file) {
                return Err(match &map.kind {
                    Err(why) => anyhow!("{}: header: {why}", path.display()),
                    Ok(kind) => anyhow!("{}: a {kind:?} map, not a multiplayer map or a campaign level", path.display()),
                });
            }
            continue;
        }
        select_source(&list, &map.stem)?;
        maps.push(map.stem.to_ascii_lowercase());
    }
    anyhow::ensure!(!maps.is_empty(), "{}: no playable Halo 3 map in maps/", source.disc.label());
    maps.sort();
    Ok(maps)
}

/// What an import is asked to do.
pub struct Request<'a> {
    /// The Halo 3 disc image.
    pub iso: &'a DiscRef,
    /// The data root; the store is `<data>/tags`.
    pub data: &'a Path,
    /// The maps (stems) to import.
    pub maps: &'a [String],
    /// The checkout's `content` folder: the level content and sandbox rows
    /// ([`crate::h3_store_level`]).
    pub content: &'a Path,
    /// Convert every map again.
    pub force: bool,
    /// Say what would be imported; write nothing.
    pub dry_run: bool,
    /// Also print optional conversion notes and losses, tag by tag.
    pub verbose: bool,
    /// Loose Halo 3 maps beside the disc (`h3x/`), read from their files;
    /// the shared maps they name come from the disc ([`crate::h3_store_maps`]).
    pub loose: &'a [PathBuf],
}

impl Request<'_> {
    /// The map files the import reads: the disc's and the loose ones.
    pub fn source(&self) -> Maps<'_> {
        Maps { disc: self.iso, loose: self.loose }
    }
}

/// What the store did with the keys of one step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Keys new to the store.
    pub new: usize,
    /// Keys the store held from the same inputs.
    pub reused: usize,
    /// Keys stored as a variant file.
    pub variant: usize,
}

impl Counts {
    /// Counts one put.
    pub fn add(&mut self, o: &Outcome) {
        match o {
            Outcome::New => self.new += 1,
            Outcome::Reused { .. } => self.reused += 1,
            Outcome::Variant(_) | Outcome::DiscWins => self.variant += 1,
        }
    }
}

/// One map's report.
#[derive(Clone, Debug, Default)]
pub struct MapReport {
    /// The map's stem.
    pub stem: String,
    /// Skipped: imported already under this converter.
    pub skipped: bool,
    /// Of a skipped map, the steps run again on their own because only
    /// their parts changed, or `packs` when only its packs were gone
    /// (`h3_store_parts::Redo::Steps`).
    pub refreshed: Vec<&'static str>,
    /// Not imported: why the map could not start (the disc lacks it, it
    /// does not open, the import panicked). The other maps go on.
    pub failed: Option<String>,
    /// Of a failed map, an earlier import of it is still in the store and
    /// plays as it did (`h3_store_earlier`).
    pub kept: bool,
    /// The bitmaps put.
    pub bitmaps: Counts,
    /// The bitmaps that are no Halo 2 `bitm` by design, each with why: no
    /// pixels in the map, or an array (and what reads it). Kept in import.log.
    pub bitmaps_left: Vec<(TagKey, String)>,
    /// The sound step: the ambient sounds put.
    pub sounds: SoundStep,
    /// The structure BSP tags put (each BSP is an `sbsp` and an `ltmp`).
    pub bsps: Counts,
    /// The streams each structure's render meshes name that the conversion
    /// leaves out (`structure::Converted::left_out`): named losses.
    pub structure_losses: Vec<String>,
    /// Each structure's instances over clusters
    /// (`structure::Converted::instance_clusters`): not losses.
    pub structure_notes: Vec<String>,
    /// Each structure BSP's lightmap bundle and texture pack written
    /// (`lightmaps`).
    pub lightmaps: Vec<String>,
    /// Each tag that did not convert: its key and the named reason. All are
    /// recorded in the store.
    pub errors: Vec<(TagKey, String)>,
    /// Leading errors from the bitmap and sound passes shared with the cast.
    pub cast_error_count: usize,
    /// The HUD step (`h3_store_hud`).
    pub hud: crate::h3_store_hud::HudStep,
    /// The strings step (`h3_store_strings`).
    pub strings: crate::h3_store_strings::StringStep,
    /// The level step: the scenario, its unmapped entries, the entry.
    pub level: LevelStep,
    /// Every named loss of the map (the structures', the HUD's, the
    /// level's): summarised and listed in `losses.txt`, not errors.
    pub losses: Vec<Loss>,
}

impl MapReport {
    fn cached(store: &Store, stem: &str) -> Self {
        let errors = store.errors_in(stem).into_iter().map(|(key, why)| (key.clone(), why.to_owned())).collect();
        Self { stem: stem.to_owned(), skipped: true, errors, ..Self::default() }
    }

    pub fn rejection_count(&self) -> usize {
        self.errors.len() + self.level.unmapped.len()
    }

    /// The short line the console prints as the map's tags convert, in the
    /// Halo 1 import's shape ([`h1_import::console::map_line`]): name,
    /// time, keys new and reused (bitmaps, sounds and structures), errors so
    /// far, and how many of them an earlier map of the run listed already
    /// (`listed`, [`Console::listed`]; the console says each once). The
    /// lightmap bundles and texture packs come after, and so do the errors
    /// they add: those are in the log ([`MapReport::line`]).
    pub fn console_line(&self, time: std::time::Duration, listed: usize) -> String {
        let (b, s) = (&self.bitmaps, &self.bsps);
        let snd = [&self.sounds.looping, &self.sounds.sounds, &self.sounds.environments];
        let new = b.new + s.new + snd.iter().map(|c| c.new).sum::<usize>();
        let reused = b.reused + s.reused + snd.iter().map(|c| c.reused + c.variant).sum::<usize>();
        let line = h1_import::console::map_line(&self.stem, time, new, reused, self.rejection_count(), "tags converted");
        if listed == 0 {
            return line;
        }
        // "docks: 16.6 s, new 3, reused 9, 5 error(s) (4 already listed); tags converted"
        line.replacen("; tags converted", &format!(" ({listed} already listed); tags converted"), 1)
    }

    /// The full line, for the log.
    pub fn line(&self) -> String {
        if self.skipped && !self.refreshed.is_empty() && self.failed.is_none() {
            let errors = match self.errors.len() {
                0 => String::new(),
                n => format!(", {n} unresolved conversion error(s)"),
            };
            return format!("{}: {} converted again, the rest current{errors}", self.stem, self.refreshed.join(" and "));
        }
        if self.skipped && self.failed.is_none() {
            return match self.errors.len() {
                0 => format!("{}: unchanged", self.stem),
                n => format!("{}: cached with {n} unresolved conversion error(s)", self.stem),
            };
        }
        if let Some(why) = &self.failed {
            return format!("{}: not imported: {why}", self.stem);
        }
        let (b, s) = (&self.bitmaps, &self.bsps);
        format!(
            "{}: bitmaps new {} reused {} left out {}; {}; structure tags new {} reused {}; {} conversion error(s); {}",
            self.stem,
            b.new,
            b.reused,
            self.bitmaps_left.len(),
            self.sounds.line(),
            s.new,
            s.reused,
            self.errors.len(),
            if self.stem.starts_with("shared-") {
                format!("shared character export, {} unmapped tag(s)", self.level.unmapped.len())
            } else {
                self.level.line()
            }
        )
    }
}

/// What the sound step put.
#[derive(Clone, Debug, Default)]
pub struct SoundStep {
    /// The looping sounds (`lsnd`).
    pub looping: Counts,
    /// All sounds (`snd!`), including those outside the scenario closure.
    pub sounds: Counts,
    /// The sound environments (`snde`).
    pub environments: Counts,
    /// Xbox ADPCM bytes over every sound converted.
    pub bytes: usize,
    /// The longest permutation, milliseconds.
    pub longest_ms: u64,
    /// What changed or was lost on the way, by tag.
    pub notes: Vec<String>,
    /// The keys put: what the structures' palettes may name.
    pub stored: BTreeSet<TagKey>,
}

impl SoundStep {
    fn record(&mut self, key: TagKey, outcome: &Outcome, receipt: &Receipt) {
        self.sounds.add(outcome);
        self.bytes += receipt.bytes;
        self.longest_ms = self.longest_ms.max(receipt.longest_ms);
        if !receipt.notes.is_empty() {
            self.notes.push(format!("{key}: {}", receipt.notes.join("; ")));
        }
        self.stored.insert(key);
    }

    /// Its part of the import's line.
    pub fn line(&self) -> String {
        let n = |c: &Counts| c.new + c.reused + c.variant;
        format!(
            "sounds {} looping, {} sounds ({} KiB ADPCM, longest {} ms), {} environments",
            n(&self.looping),
            n(&self.sounds),
            self.bytes / 1024,
            self.longest_ms,
            n(&self.environments)
        )
    }
}

/// What an import did.
#[derive(Clone, Debug, Default)]
pub struct Summary {
    /// Each map, in order.
    pub maps: Vec<MapReport>,
    /// Shared character exports, kept out of the requested map count.
    pub shared: Vec<MapReport>,
}

impl Summary {
    /// How the import ended, `wanted` maps having been asked for. A map
    /// with only some of its steps run again counts as converted.
    pub(crate) fn ending(&self, wanted: usize) -> h1_import::console::Ending {
        // Converted and not listed is failed too.
        let failed = |m: &&MapReport| m.failed.is_some() || (!m.skipped && !m.level.entered);
        let unchanged = self.maps.iter().filter(|m| !failed(m) && m.skipped && m.refreshed.is_empty()).count();
        let failed = self.maps.iter().filter(failed).count();
        h1_import::console::Ending {
            converted: self.maps.len() - failed - unchanged,
            unchanged,
            failed,
            left: wanted.saturating_sub(self.maps.len()),
        }
    }
}

/// A [`Sink`] into a Halo 3 store, for one source.
pub struct StoreSink<'a> {
    /// The store, opened for [`Game::Halo3`].
    pub store: &'a mut Store,
    /// The map being imported.
    pub source: &'a Source,
    /// Copies used by this scenario, including reused non-main exports.
    pub variants: &'a mut BTreeMap<TagKey, String>,
}

impl Sink for StoreSink<'_> {
    fn put(&mut self, built: &Built) -> h3_assets::Result<Outcome> {
        let out = self.store.put_built(self.source, CONVERTER, built)?;
        h3_store_level::note_variant(self.variants, &built.tag.key, &out);
        Ok(out)
    }
}

/// Whether `stem`'s texture pack is on disk (its first BSP's,
/// `<data>/materials/<stem>-bsp0/textures.h2tp`). A map without it is
/// imported again though its receipts are current: someone removed
/// `materials/`, and the level would draw with no textures. A multiplayer
/// map with its job inputs recorded rebuilds its packs alone
/// (`h3_store_parts::PACKS`); any other converts whole.
pub fn packs_present(data: &Path, stem: &str) -> bool {
    level_packs::texture_pack::path_for(data, stem, 0).is_file()
}

/// The converters' version text, every part's version
/// ([`crate::h3_store_parts::converter_version`]), recorded in the store.
pub fn converter_version() -> String {
    crate::h3_store_parts::converter_version()
}

/// Select the source by its disc header.
fn select_source(list: &[disc::DiscMap], stem: &str) -> Result<Source> {
    use h3_map::MapType;
    let mut matches = list.iter().filter(|m| m.stem.eq_ignore_ascii_case(stem));
    let map = matches.next().with_context(|| format!("missing maps/{stem}.map"))?;
    anyhow::ensure!(matches.next().is_none(), "duplicate maps/{stem}.map");
    let campaign = campaign_level(&map.stem);
    let level = match map.kind.as_ref().map_err(|why| anyhow!("{stem}.map header: {why}"))? {
        MapType::Campaign if campaign => LevelKind::Campaign,
        MapType::Campaign => return Err(anyhow!("{stem}: a campaign map this import does not know")),
        MapType::Multiplayer if !campaign => LevelKind::Multiplayer,
        kind => return Err(anyhow!("{stem}.map: unexpected map type {kind:?}")),
    };
    Ok(source_of(&map.stem, level))
}

fn source_of(stem: &str, level: LevelKind) -> Source {
    Source {
        kind: SourceKind::Disc,
        stem: stem.to_ascii_lowercase(),
        level,
        file: None,
    }
}

pub fn panic_text(p: &Box<dyn std::any::Any + Send>) -> String {
    p.downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| p.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "(no message)".into())
}

/// Only the requested map owns this stamp. Shared diagnostics are already
/// reported once by the import, and do not belong to each individual map.
/// A level registered with named tag errors is done: it plays, its errors
/// stay in `errors.txt`, and it converts again only when the converter
/// changes. Only a refused map, or one whose level was not registered,
/// fails its unit and is tried on the next start.
pub fn unit_result(sum: &Summary, name: &str) -> Result<(), String> {
    let map = sum.maps.iter().find(|m| m.stem == name)
        .ok_or_else(|| format!("no conversion report for {name}"))?;
    if let Some(why) = &map.failed {
        return Err(why.clone());
    }
    let count = map.rejection_count();
    if count != 0 && !(map.level.entered || map.skipped) {
        return Err(format!("{count} unresolved conversion error(s), see tags/halo3/errors.txt"));
    }
    Ok(())
}

impl Summary {
    pub fn rejection_count(&self) -> usize {
        self.maps.iter().chain(&self.shared).map(MapReport::rejection_count).sum()
    }

    // Registering the scenario and converting all its tags are independent.
    // Check the explicit command after all writes, so other maps still finish.
    pub fn check_complete(&self) -> Result<()> {
        let mut problems = Vec::new();
        for m in self.maps.iter().chain(&self.shared) {
            if let Some(why) = &m.failed {
                let what = if m.kept { "stays as it was imported before, the new import failed" } else { "not imported" };
                problems.push(format!("{}: {what}: {why}", m.stem));
            }
            let n = m.rejection_count();
            if n > 0 {
                problems.push(format!("{}: {n} unresolved conversion error(s)", m.stem));
            }
        }
        if !problems.is_empty() {
            // The levels are all there and play: say so before what is not.
            if self.maps.iter().all(|m| unit_result(self, &m.stem).is_ok()) && self.shared.iter().all(|m| m.failed.is_none()) {
                return Err(anyhow!(
                    "every level asked for is imported, without some of its things (listed in tags/halo3/errors.txt):\n  {}",
                    problems.join("\n  ")
                ));
            }
            return Err(anyhow!("incomplete Halo 3 import (see tags/halo3/errors.txt):\n  {}", problems.join("\n  ")));
        }
        Ok(())
    }
}

/// Shared cast diagnostics have their own scope. A cache hit for the
/// requested maps also reuses the cast, so carry its unresolved keys.
/// Replace those scopes only after a fresh cast export returns.
fn cast_diagnostics(store: &mut Store, cast: &mut Vec<MapReport>, refreshed: bool) -> Result<()> {
    let scopes: BTreeSet<_> = store.error_lines().into_iter()
        .filter(|(stem, _, why)| stem.starts_with("shared-") && why.is_some())
        .map(|(stem, _, _)| stem.to_owned())
        .collect();
    if refreshed {
        for stem in scopes {
            store.clear_level_errors(&stem);
        }
        for m in cast {
            let errors = m.errors.iter().chain(&m.level.unmapped);
            store.record_errors(&m.stem, errors.map(|(k, why)| (k, why.as_str())))?;
        }
    } else {
        cast.extend(scopes.into_iter().map(|stem| MapReport::cached(store, &stem)));
    }
    Ok(())
}

/// Start a converter run and report whether its stored receipts are stale.
fn begin_import(store: &mut Store, version: &str, force: bool) -> Result<bool> {
    // Stale under another converter, and also when the store holds a level
    // but not the global materials sheet: every level reads it, so a store
    // that lacks it (an import whose sheet did not store, still stamped
    // current) converts again on the next `h2 play`, `serve` or Studio import.
    // A store with no level entered (no Halo 2 extracted) has no sheet to hold.
    let sheet = h3_convert::materials::sheet_key();
    let sheet_missing = !store.level_names().is_empty()
        && tags::repo::TagSource::read(store.repo(), &sheet).ok().flatten().is_none();
    // Stale too when a part that converts every map whole changed
    // (`h3_store_parts::whole_change`): a HUD or strings change alone is
    // not, its maps redo that step alone (`import_map`).
    let before = store.converter();
    let stale = before.as_deref().is_none_or(|b| crate::h3_store_parts::whole_change(b, version)) || sheet_missing;
    // A partial export can read campaign tags from maps it never enters.
    // Version their diagnostics too, before committing the reset receipts.
    store.start_source_import(version, force || stale);
    // The sources stay recorded: each map's parts line
    // (`h3_store_parts::MapParts`, read before this) says what it was
    // made under. The errors dropped are committed before the new version
    // is recorded: a stop between the two leaves the old version, and the
    // next import drops them again.
    if stale {
        store.commit().map_err(|e| anyhow!("{e}"))?;
    }
    if before.as_deref() != Some(version) {
        store.set_converter(version).map_err(|e| anyhow!("{e}"))?;
    }
    Ok(stale)
}

/// The import. `Err` only when nothing could start (the disc or a map
/// unreadable); a tag that fails is in the report and the store.
pub fn import(r: &Request, say: &mut dyn FnMut(String)) -> Result<Summary> {
    import_with(r, Console::default(), say)
}

/// [`import`] with the console's memory of a run of several imports: an error
/// an earlier import of the run said is not said again, only counted.
pub fn import_with(r: &Request, console: Console, say: &mut dyn FnMut(String)) -> Result<Summary> {
    import_with_progress(r, console, say, &mut |_, _, _| {})
}

/// [`import_with`], with `progress(done, total, stem)` told as each map of
/// [`Request::maps`] starts (the browser's progress line).
pub fn import_with_progress(
    r: &Request,
    console: Console,
    say: &mut dyn FnMut(String),
    progress: &mut dyn FnMut(usize, usize, &str),
) -> Result<Summary> {
    import_with_until(r, console, say, progress, &|| false)
}

/// Stop before a new map, then publish the already started maps and their
/// deferred lightmap bundles and texture packs.
pub fn import_with_until(
    r: &Request,
    console: Console,
    say: &mut dyn FnMut(String),
    progress: &mut dyn FnMut(usize, usize, &str),
    cancelled: &dyn Fn() -> bool,
) -> Result<Summary> {
    if cancelled() {
        return Ok(Summary::default());
    }
    let started = Instant::now();
    let root = content::store::tags_root(r.data);
    let repo = (!r.dry_run).then(|| TagRepo::open(&root)
        .with_context(|| format!("{}: extract Halo 2 first with h2 tags extract", root.display()))).transpose()?;
    let list = r.source().kinds()?;
    let Some(repo) = repo else {
        for m in r.maps {
            let source = select_source(&list, m)?;
            say(format!("would import {m} ({:?}) into {}", source.level, root.display()));
        }
        return Ok(Summary::default());
    };
    if cancelled() {
        return Ok(Summary::default());
    }
    let mut store = Store::open_repo(Game::Halo3, repo).map_err(|e| anyhow!("{}: {e}", root.display()))?;
    let version = converter_version();
    // What each map was made under, read before the run records its own
    // version (h3_store_parts).
    let before = store.converter();
    let recorded: Vec<String> = store.sources().into_iter().flat_map(|s| s.levels).collect();
    let stale = begin_import(&mut store, &version, r.force)?;
    let mut active: Option<Gameplay> = None;
    let mut glyphs = WeaponGlyphs::start(r.data, r.force);
    let mut run = Run { console, ..Run::default() };
    // What each sound converted to, from earlier imports (h3_store_memo).
    let halo3_dir = root.join(Game::Halo3.dir());
    run.sound_memo = Memo::load(&halo3_dir, r.force);
    run.cast = CastReceipts::load(&halo3_dir, &version, r.force);
    run.bitmap_memo = Memo::load_bitmaps(&halo3_dir, r.force);
    run.disc = disc_identity(r);
    run.parts = crate::h3_store_parts::MapParts::load(&halo3_dir, before.as_deref(), recorded);
    run.job_inputs = crate::h3_store_parts::JobInputs::load(&halo3_dir);
    if let Some(why) = run.parts.unwritten.take() {
        say(why);
    }
    // Each map's lightmap bundles and texture packs (its job) read only
    // the source streams and write their own files: they start on the
    // pool as the map's tags are done and run alongside the next maps'
    // tags, the shared cast and the glyphs. The level steps' slot packs
    // are in the same totals.
    let packs = PackFiles::default();
    let mut first_job: Option<Instant> = None;
    let ((mut maps, mut cast, written, tags_done), outs) = h1_import::workers::pool(
        JOB_WORKERS,
        |job: Arc<Job>| run_job(r, &job, &packs),
        |submit| {
            // Hands the pool each job not handed yet: a map that panicked
            // after pushing its job still has it run, as one that did not.
            let mut sent = 0;
            let mut flush = |jobs: &[Arc<Job>]| {
                for job in &jobs[sent..] {
                    first_job.get_or_insert_with(Instant::now);
                    submit(job.clone());
                }
                sent = jobs.len();
            };
            let mut begun = 0;
            let maps = each_map_until(r.maps, say, cancelled, |stem, say| {
                progress(begun, r.maps.len(), stem);
                begun += 1;
                let source = select_source(&list, stem)?;
                if active.as_ref().is_none_or(|g| g.level != source.level) {
                    let (repo, gameplay) = Gameplay::read(&root, source.level, say)?;
                    *store.repo() = repo;
                    active = Some(gameplay);
                    run.memo.clear();
                }
                let gameplay = active.as_ref().expect("selected gameplay exports");
                let shared = Shared {
                    globals: &gameplay.globals,
                    particle_shaders: gameplay.particle_shaders.as_deref(),
                    version: &version,
                    stale,
                    packs: &packs,
                };
                flush(&run.jobs);
                let report = import_map(r, &shared, &mut store, &mut glyphs, &mut run, source, say);
                flush(&run.jobs);
                report
            });
            flush(&run.jobs);
            if sent != 0 {
                say(format!("finishing the lightmaps and texture packs of {sent} map(s), up to {} at a time", JOB_WORKERS.min(sent)));
            }
            let mut cast = Vec::new();
            let written = (|| -> Result<()> {
                let refresh_cast = maps.iter().any(exported_level);
                if refresh_cast {
                    let t = Instant::now();
                    if active.as_ref().is_none_or(|g| g.level != LevelKind::Campaign) {
                        let (repo, gameplay) = Gameplay::read(&root, LevelKind::Campaign, say)?;
                        *store.repo() = repo;
                        active = Some(gameplay);
                    }
                    let gameplay = active.as_ref().expect("selected campaign exports");
                    cast = shared_cast(r.source(), &list, &mut store, gameplay, &mut run, &maps, say)?;
                    run.timings.add("shared campaign characters", t.elapsed());
                }
                cast_diagnostics(&mut store, &mut cast, refresh_cast)?;
                distinct_cast_errors(&maps, &mut cast);
                glyphs.finish(say)?;
                Ok(())
            })();
            (maps, cast, written, Instant::now())
        },
    );
    written?;
    let jobs = std::mem::take(&mut run.jobs);
    if let Some(first) = first_job {
        run.timings.add("lightmap bundles + texture packs (parallel, wall clock)", first.elapsed());
        run.timings.add("  of it after the tags, the cast and the glyphs", tags_done.elapsed());
        finish_deferred(&mut store, &mut run, &mut maps, &jobs, outs, say)?;
        let wrote = packs.totals();
        if wrote.bytes != 0 {
            let mib = |b: u64| b as f64 / f64::from(1 << 20);
            say(format!("texture packs: {:.1} MiB of maps, {:.1} MiB of it new in the store", mib(wrote.bytes), mib(wrote.new)));
        }
    }
    // Show new errors after the deferred jobs have finished.
    for m in maps.iter_mut().chain(&mut cast).filter(|m| !m.skipped && m.failed.is_none()) {
        m.losses = map_losses(m);
        let digest = run.console.digest(m, r.verbose);
        if !digest.console.is_empty() {
            let heading = if r.verbose { "details" } else { "conversion errors" };
            say(format!("{}: {heading}", m.stem));
            for line in digest.console {
                say(line);
            }
        }
    }
    say_losses(&root, maps.iter().chain(&cast), r.verbose, say);
    for m in &mut maps {
        settle_earlier(&mut store, r.data, run.earlier.remove(&m.stem), m, say);
        if let Some(why) = &m.failed {
            // Listed by `h2 h1 store errors` under the map's scenario key.
            let key = m.level.scenario.clone().unwrap_or_else(|| structure::key(Game::Halo3.prefix(), FourCC(*b"scnr"), &m.stem));
            let what = if m.kept { "stays as it was imported before, the new import failed" } else { "not imported" };
            store.record_error(&m.stem, &key, &format!("{what}: {why}")).map_err(|e| anyhow!("{e}"))?;
        }
    }
    // A map imported whole drops the BSP folders this run did not write
    // (crate::h3_store_bsp_dirs). A second of slack keeps a folder written
    // just before the run began.
    let since = std::time::SystemTime::now() - started.elapsed() - Duration::from_secs(1);
    for job in &jobs {
        if !maps.iter().any(|m| m.stem == job.stem && !m.skipped && m.failed.is_none()) {
            continue;
        }
        let composed = job.campaign.as_ref().is_some_and(|c| c.required.len() > 1);
        let output = source_pack_stem(&job.stem, composed);
        match crate::h3_store_bsp_dirs::sweep(r.data, &job.stem, &output, job.bsps, since) {
            Ok(gone) => {
                for dir in gone {
                    say(format!("{}: removed {}, which this import no longer writes", job.stem, dir.display()));
                }
            }
            Err(e) => say(format!("{}: stale BSP folders not removed: {e}", job.stem)),
        }
    }
    let sum = Summary { maps, shared: cast };
    if sum.rejection_count() != 0 {
        let log = root.join(Game::Halo3.dir()).join("errors.txt");
        say(format!("{} thing(s) of the disc could not be converted and are left out, listed in {}", sum.rejection_count(), log.display()));
    }
    // Packs of the layout before the index, of maps this run did not
    // convert: rewritten as indexes, no map converted again
    // (docs/games/h3/import.md, "Texture packs share their pixels").
    let t = Instant::now();
    let upgrades = PackFiles::default();
    let (upgraded, failed) = crate::h3_store_packs::upgrade_all(r.data, &upgrades);
    if upgraded != 0 {
        let wrote = upgrades.totals();
        let mib = |b: u64| b as f64 / f64::from(1 << 20);
        say(format!("texture packs: {upgraded} rewritten as indexes, {:.1} MiB of maps, {:.1} MiB of it new in the store", mib(wrote.bytes), mib(wrote.new)));
        run.timings.add("texture pack upgrades", t.elapsed());
    }
    for why in failed {
        say(format!("texture pack not upgraded: {why}"));
    }
    let committing = Instant::now();
    store.commit().map_err(|e| anyhow!("{e}"))?;
    // After the commit: a receipt names tags the index holds.
    if let Err(e) = run.cast.save() {
        say(format!("{}: not written: {e}", run.cast.file.display()));
    }
    if let Err(e) = run.sound_memo.save(&halo3_dir) {
        say(format!("{}: not written: {e}", halo3_dir.join(crate::h3_store_memo::FILE).display()));
    }
    if let Err(e) = run.bitmap_memo.save(&halo3_dir) {
        say(format!("{}: not written: {e}", halo3_dir.join(crate::h3_store_memo::BITMAP_FILE).display()));
    }
    run.timings.add("store commit", committing.elapsed());
    // What this run superseded, now that the index no longer names it
    // (docs/games/h1/asset-store.md, "Sweeping old variants").
    match store.sweep(h1_store::SWEEP_GRACE) {
        Ok(swept) if !swept.is_empty() => say(format!("store: {}", swept.line())),
        Ok(_) => {}
        Err(e) => say(format!("store: superseded versions not removed: {e}")),
    }
    // Maps with no level entry keep no pack or bundle folders, and no image
    // is kept that nothing builds any more (docs/games/h3/import.md,
    // "Stale BSP folders"; docs/games/h1/asset-store.md, "Build on load").
    let failed: Vec<String> = sum.maps.iter().filter(|m| m.failed.is_some()).map(|m| m.stem.clone()).collect();
    match crate::h3_store_bsp_dirs::sweep_unlisted(r.data, &failed, std::time::SystemTime::now(), h1_store::SWEEP_GRACE) {
        Ok(gone) => {
            for path in gone {
                say(format!("removed {}: its map has no level entry", path.display()));
            }
        }
        Err(e) => say(format!("folders of unlisted maps not removed: {e}")),
    }
    let images = workspace::level_sandbox::sweep_data(r.data);
    if !images.is_empty() {
        say(format!("removed {} level image(s) nothing builds any more", images.len()));
    }
    // The raw files the swept tags and any rewritten texture pack were the
    // last to name (docs/formats/tags/tag-repo.md, "Pruning raw resources").
    match store.prune_raws(h1_store::RAW_GRACE) {
        Ok(pruned) if !pruned.removed.is_empty() => say(format!("store: {}", pruned.line())),
        Ok(_) => {}
        Err(e) => say(format!("store: raw files nothing names not removed: {e}")),
    }
    let log = root.join(Game::Halo3.dir()).join("import.log");
    let elapsed = started.elapsed();
    let timings = run.timings.lines(elapsed);
    let ending = sum.ending(r.maps.len()).words("Halo 3");
    let tail: Vec<String> = timings.iter().chain([&ending]).cloned().collect();
    if let Err(e) = run.console.write_log(&log, &tail) {
        say(format!("{}: not written: {e}", log.display()));
    }
    if r.verbose {
        for line in timings {
            say(line);
        }
    } else {
        say(format!("total: {}", crate::h3_store_console::seconds(elapsed)));
    }
    say(ending);
    Ok(sum)
}

/// The most threads that convert one map's structure BSPs, or its placed
/// objects, at once: each holds its own reader of the map set.
pub(crate) const MAX_WORKERS: usize = if cfg!(target_arch = "wasm32") { 1 } else { 4 };
/// The most maps whose lightmap bundles and texture packs build at once
/// ([`run_job`], `h1_import::workers::pool`, no more than one per core):
/// each holds its map set, a structure's lighting and one pack's decoded
/// maps (a campaign BSP's pack names up to about 490 MiB of them).
const JOB_WORKERS: usize = 8;
/// The most sounds read ahead of the one the store takes next: each holds
/// its compressed samples and then its converted ones (a few MB at most).
const SOUNDS_AHEAD: usize = 64;
/// The shared default bitmaps' folder: the same tags in every map, read
/// from the shared maps.
const DEFAULT_BITMAPS: &str = "shaders\\default_bitmaps\\";

/// A map file opened from the disc or loose ([`Maps::open_map`]).
pub type SourceReader = xiso::FileSlice<h1_import::disc::Stream>;
type SourceResources = Arc<h3_map::resource_index::ResourceIndex<SourceReader>>;

/// Each worker needs its own seek position. Share the resource catalogue
/// and already inflated pages without holding the writer's map borrowed.
fn worker_reader<'a>(
    maps: Maps<'a>,
    stem: &'a str,
    set: &h3_map::resource::MapSet<SourceReader>,
) -> impl Fn() -> Result<h3_map::resource::MapSet<SourceReader>, String> + Sync + use<'a> {
    let resources = set.resources.clone();
    let cache = set.cache.clone();
    move || {
        let mut reader = maps.open_set(stem)
            .map_err(|e| e.to_string())?;
        reader.resources.clone_from(&resources);
        reader.cache.clone_from(&cache);
        Ok(reader)
    }
}

/// Build the source table on the first actual conversion. A dry run or a
/// run that skips every map has no bitmap tags to read.
fn indexed_set(
    maps: Maps,
    stem: &str,
    bitmaps: &mut Option<SourceResources>,
    say: &mut dyn FnMut(String),
) -> Result<h3_map::resource::MapSet<SourceReader>> {
    let mut set = maps.open_set(stem).with_context(|| match maps.loose_file(&format!("{stem}.map")) {
        Some(path) => format!("opening {stem} from {} and its shared maps from {}", path.display(), maps.disc.label()),
        None => format!("opening {stem} and its shared maps from {}", maps.disc.label()),
    })?;
    if bitmaps.is_none() {
        *bitmaps = Some(Arc::new(maps.resource_index(say)?));
    }
    set.resources.clone_from(bitmaps);
    Ok(set)
}

/// Resolve the shared roster by tag path. Prefer a single complete set of
/// resources, then collect any remaining roles from other available sets.
/// The order of the disc listing breaks ties, independent of selected levels.
fn cast_sources(mut candidates: Vec<(&str, Vec<usize>)>) -> Vec<(&str, Vec<usize>)> {
    let mut groups = Vec::new();
    while let Some((i, _)) = candidates.iter().enumerate()
        .min_by_key(|(_, (_, roles))| std::cmp::Reverse(roles.len()))
    {
        let (stem, roles) = candidates.remove(i);
        if roles.is_empty() {
            break;
        }
        for (_, remaining) in &mut candidates {
            remaining.retain(|role| !roles.contains(role));
        }
        groups.push((stem, roles));
    }
    groups
}

fn exported_level(report: &MapReport) -> bool {
    report.failed.is_none() && report.level.entered && !report.skipped
}

/// Use an exact, completed source from this pass. A skipped level has no
/// sound receipts in memory. A different level may resolve different tag
/// variants even if it contains all the same names.
fn cast_sounds<'a>(maps: &'a [MapReport], stem: &str, cast: &mut MapReport) -> Option<&'a BTreeSet<TagKey>> {
    let source = maps.iter().find(|m| m.stem == stem && exported_level(m))?;
    // A later request may omit this level and reuse only the shared export.
    // Persist its input failures there too, without inheriting HUD or BSP errors.
    cast.errors.extend_from_slice(&source.errors[..source.cast_error_count]);
    Some(&source.sounds.stored)
}

/// Count identical reports once when the requested map also exported the cast.
/// Apply after saving both scopes so any subset of cached maps stays complete.
fn distinct_cast_errors(maps: &[MapReport], cast: &mut [MapReport]) {
    for shared in cast {
        let Some(stem) = shared.stem.strip_prefix("shared-") else { continue };
        let Some(map) = maps.iter().find(|m| m.stem == stem) else { continue };
        let covered: BTreeSet<_> = map.errors.iter().chain(&map.level.unmapped).collect();
        shared.errors.retain(|row| !covered.contains(row));
        shared.level.unmapped.retain(|row| !covered.contains(row));
    }
}

/// Export loose character dependencies once per import. No source level,
/// scenario, BSP or campaign menu record is created here.
fn shared_cast(
    files: Maps,
    list: &[disc::DiscMap],
    store: &mut Store,
    gameplay: &Gameplay,
    run: &mut Run,
    maps: &[MapReport],
    say: &mut dyn FnMut(String),
) -> Result<Vec<MapReport>> {
    use h3_convert::characters::AI_UNITS;
    let mut reports = Vec::new();
    let group = h3_map::FourCc::new("bipd").expect("biped group");
    let mut candidates = Vec::new();
    for file in list.iter().filter(|m| matches!(m.kind, Ok(h3_map::MapType::Campaign))) {
        let path = format!("{}.map", file.stem);
        let map = match files.open_map(&path) {
            Ok(map) => map,
            Err(e) => {
                say(format!("  character index: {path}: {e}"));
                continue;
            }
        };
        let roles: Vec<_> = AI_UNITS.iter().enumerate()
            .filter_map(|(i, unit)| map.find_tag(unit.biped, group).map(|_| i))
            .collect();
        let complete = roles.len() == AI_UNITS.len();
        candidates.push((file.stem.as_str(), roles));
        if complete {
            break;
        }
    }
    let sources = cast_sources(candidates);
    let mut missing = MapReport { stem: "shared-cast".into(), ..MapReport::default() };
    for (i, unit) in AI_UNITS.iter().enumerate() {
        if !sources.iter().any(|(_, roles)| roles.contains(&i)) {
            let key = TagKey::new(FourCC(*b"bipd"), format!("{}{}", Game::Halo3.prefix(), unit.biped));
            missing.errors.push((key, format!("no indexed campaign biped for {}", unit.role)));
        }
    }
    if !missing.errors.is_empty() {
        reports.push(missing);
    }
    for (stem, roles) in sources {
        let units: Vec<_> = roles.iter().map(|&i| AI_UNITS[i]).collect();
        let receipt = cast_receipt(files, stem, &roles);
        if let Some(sha) = &receipt
            && run.cast.current(stem, sha)
        {
            reports.push(MapReport::cached(store, &format!("shared-{stem}")));
            continue;
        }
        say(format!("  shared campaign characters: {stem} ({} roles)", units.len()));
        let mut set = indexed_set(files, stem, &mut run.bitmaps, say)?;
        let source = source_of(stem, LevelKind::Campaign);
        let materials = h3_convert::materials::read_globals(&mut set.main)
            .map_err(|e| anyhow!("{stem}: global materials: {e}"))?;
        let names = h3_convert::materials::globals(&gameplay.globals, &materials);
        // The source owns the diagnostics even when no level from it is
        // requested. Keep its receipts out of every other level's loops.
        let mut report = MapReport { stem: format!("shared-{stem}"), ..MapReport::default() };
        let keys = if let Some(keys) = cast_sounds(maps, stem, &mut report) {
            keys
        } else {
            let mut variants = BTreeMap::new();
            bitmaps(store, &source, &mut set, &mut report, &mut run.memo, &mut run.bitmap_memo, run.disc.as_ref(), &mut variants)?;
            sounds(store, &source, &mut set, &mut report, &mut variants, &mut run.sound_memo);
            &report.sounds.stored
        };
        h3_store_level::ai_characters(
            store, &source, &mut set, &units, &names, gameplay.particle_shaders.as_deref(),
            keys, &mut report.level,
        ).map_err(|e| anyhow!("{stem}: campaign characters: {e}"))?;
        // Only a clean export is not repeated: one with errors tries again.
        if report.rejection_count() == 0
            && let Some(sha) = receipt
        {
            run.cast.exported(stem, sha);
        }
        reports.push(report);
    }
    Ok(reports)
}

/// What a shared cast export of `stem` for `roles` reads, hashed: the
/// map's SHA-256 and the roles ([`CastReceipts`]). `None` when the map
/// does not read.
fn cast_receipt(files: Maps, stem: &str, roles: &[usize]) -> Option<String> {
    let bytes = files.read_map(&format!("{stem}.map")).ok()?;
    let mut h = Sha256::new();
    h.update(b"h3 shared cast\0");
    h.update(Sha256::digest(&bytes));
    for &role in roles {
        h.update((role as u32).to_le_bytes());
    }
    Some(tags::repo::hex(&h.finalize()))
}

/// The shared cast sources exported cleanly under a version whose parts the
/// cast reads are this one's (`h3_store_parts::cast_current`;
/// `<store>/halo3/cast`, a line `version  stem  receipt` each): an import
/// that enters a level again does not export an unchanged source's
/// characters, bitmaps and sounds again. `--force` exports each again.
#[derive(Default)]
struct CastReceipts {
    file: PathBuf,
    version: String,
    /// Each source's receipt ([`cast_receipt`]) under `version`.
    done: BTreeMap<String, String>,
    force: bool,
}

impl CastReceipts {
    fn load(dir: &Path, version: &str, force: bool) -> Self {
        let file = dir.join("cast");
        let done: BTreeMap<String, String> = hostfs::read_to_string(&file)
            .map(|text| {
                text.lines()
                    .filter_map(|line| {
                        let mut f = line.split('\t');
                        let (v, stem, sha) = (f.next()?, f.next()?, f.next()?);
                        crate::h3_store_parts::cast_current(v, version).then(|| (stem.to_owned(), sha.to_owned()))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self { file, version: version.to_owned(), done, force }
    }

    /// Whether `stem`'s characters were exported from these inputs.
    fn current(&self, stem: &str, sha: &str) -> bool {
        !self.force && self.done.get(stem).is_some_and(|s| s == sha)
    }

    fn exported(&mut self, stem: &str, sha: String) {
        self.done.insert(stem.to_owned(), sha);
    }

    /// Writes the receipts, after the store commits the tags they name.
    fn save(&self) -> std::io::Result<()> {
        if self.file.as_os_str().is_empty() {
            return Ok(());
        }
        let text: String = self.done.iter().map(|(stem, sha)| format!("{}\t{stem}\t{sha}\n", self.version)).collect();
        hostfs::write(&self.file, text)
    }
}

/// What one import carries from map to map.
#[derive(Default)]
struct Run {
    digits: Option<std::result::Result<h3_assets::ramp::DigitSheet, String>>,
    bitmaps: Option<SourceResources>,
    /// The console's memory of what it said ([`Console`]).
    console: Console,
    /// Time per phase ([`Timings`]).
    timings: Timings,
    /// The default bitmaps already met: `None` stored, `Some(why)` left out
    /// with no pixels. A map meeting one again counts it and skips the decode.
    memo: BTreeMap<String, Option<String>>,
    sound_memo: Memo,
    /// What each bitmap converted to, from earlier imports of this disc.
    bitmap_memo: Memo,
    /// The disc's identity ([`disc_identity`]): `None` keeps no bitmap receipts.
    disc: Option<[u8; 32]>,
    /// What each map's output was made under (`h3_store_parts`).
    parts: crate::h3_store_parts::MapParts,
    /// The shared cast sources exported already ([`CastReceipts`]).
    cast: CastReceipts,
    /// Each map's lightmaps and texture packs, built on the job pool as
    /// its tags are done.
    jobs: Vec<Arc<Job>>,
    /// What each multiplayer map's job read beyond its map set
    /// (`h3_store_parts::JobInputs`).
    job_inputs: crate::h3_store_parts::JobInputs,
    /// The earlier import of each level converting again, by stem, until
    /// the run knows whether the new one holds ([`settle_earlier`]).
    earlier: BTreeMap<String, Earlier>,
}

/// A map's lightmap bundles and texture packs, built once its level step is
/// done: they read the disc, write files of their own and touch no store.
struct Job {
    /// A campaign receipt must wait until all opening structures have
    /// matching bundles and packs, or a retry would skip the missing data.
    campaign: Option<CampaignReceipt>,
    /// A multiplayer map's source and SHA-256: recorded once its job ran,
    /// so a map stopped before its lightmap bundles and texture packs
    /// converts again rather than counting as done.
    multiplayer: Option<(Source, [u8; 32])>,
    bitmaps: SourceResources,
    /// The map's stem.
    stem: String,
    /// Its structure BSPs.
    bsps: usize,
    /// The render methods of the objects the level placed.
    objects: Vec<String>,
    /// Its water packs too, from its structures converted again: a map
    /// whose packs alone are rebuilt (`h3_store_parts::PACKS`). A map
    /// converted whole wrote them with its structures.
    water: bool,
}

struct CampaignReceipt {
    source: Source,
    sha: [u8; 32],
    required: Vec<(usize, u32)>,
}

impl CampaignReceipt {
    /// Every opening BSP has its lightmap bundle and texture pack, under
    /// the structure's checksum. Each one that has not is named: a write
    /// that failed with its tag, path and OS error ([`JobDone::packed`]),
    /// one that carries another checksum, or one never built.
    fn verify(&self, packed: &BTreeMap<usize, std::result::Result<u32, String>>) -> Result<()> {
        let mut problems = Vec::new();
        for &(n, checksum) in &self.required {
            match packed.get(&n) {
                Some(Ok(c)) if *c == checksum => {}
                Some(Ok(c)) => problems.push(format!(
                    "opening BSP {n}: its lightmap bundle and texture pack carry checksum {c:#x}, the structure {checksum:#x}")),
                Some(Err(why)) => problems.push(format!("opening BSP {n} (checksum {checksum:#x}) not written: {why}")),
                None => problems.push(format!(
                    "opening BSP {n} (checksum {checksum:#x}): no lightmap bundle or texture pack was built")),
            }
        }
        anyhow::ensure!(problems.is_empty(), "{}", problems.join("; "));
        Ok(())
    }
}

/// What a [`Job`] made.
struct JobDone {
    /// Per BSP, the checksum its bundle and pack were written under, or
    /// why one of them was not: the tag, the path and the OS error.
    packed: BTreeMap<usize, std::result::Result<u32, String>>,
    lightmaps: Vec<String>,
    errors: Vec<(TagKey, String)>,
    /// The water packs of a map whose packs alone are rebuilt ([`Job::water`]).
    water: Duration,
    bundles: Duration,
    packs: Duration,
}

/// Builds `job`: the map's set opened again, its water packs when it asks
/// ([`Job::water`]), its bundles, then its packs.
fn deferred(r: &Request, job: &Job, files: &PackFiles) -> std::result::Result<JobDone, String> {
    let mut set = r.source().open_set(&job.stem).map_err(|e| format!("opening {} for its lightmaps: {e}", job.stem))?;
    set.resources = Some(job.bitmaps.clone());
    let mut scratch = MapReport { stem: job.stem.clone(), ..MapReport::default() };
    let composed = job.campaign.as_ref().is_some_and(|r| r.required.len() > 1);
    let output = source_pack_stem(&job.stem, composed);
    let t = Instant::now();
    if job.water {
        water_packs(r.data, &output, &mut set, job.bsps, &mut scratch);
    }
    let water = t.elapsed();
    let t = Instant::now();
    let checksums = lightmaps(r.data, &output, &mut set, job.bsps, &mut scratch);
    let bundles = t.elapsed();
    let t = Instant::now();
    let packed = texture_packs(r.data, &output, &mut set, &checksums, &job.objects, files, &mut scratch);
    Ok(JobDone { packed, lightmaps: scratch.lightmaps, errors: scratch.errors, water, bundles, packs: t.elapsed() })
}

/// Each of a multiplayer map's `bsps` structures converted again for its
/// water alone ([`structure::convert`], the same conversion the structure
/// step makes before its tags), written as its water pack ([`water_pack`]);
/// no tag is put. A structure that does not convert is a named error under
/// its `sbsp` key.
fn water_packs(data: &Path, stem: &str, set: &mut h3_map::resource::MapSet<SourceReader>, bsps: usize, report: &mut MapReport) {
    let prefix = Game::Halo3.prefix();
    let names = structure::bsp_names(set).unwrap_or_default();
    for n in 0..bsps {
        let name = names.get(n).cloned().unwrap_or_else(|| format!("bsp{n}"));
        let key = structure::key(prefix, FourCC(*b"sbsp"), &name);
        let converted = catch_unwind(AssertUnwindSafe(|| structure::convert(set, n, prefix).map_err(|e| e.to_string())))
            .unwrap_or_else(|_| Err("the conversion panicked".into()));
        let written = converted.and_then(|c| water_pack(data, stem, n, &c, set, report).map_err(|e| e.to_string()));
        if let Err(why) = written {
            report.errors.push((key, format!("water pack: {why}")));
        }
    }
}

/// Runs `job` on a pool worker (`h1_import::workers::pool`, up to
/// [`JOB_WORKERS`]). A job that panics is its own error.
fn run_job(r: &Request, job: &Job, files: &PackFiles) -> std::result::Result<JobDone, String> {
    catch_unwind(AssertUnwindSafe(|| deferred(r, job, files)))
        .unwrap_or_else(|p| Err(format!("panicked: {}", panic_text(&p))))
}

/// Records `stem`'s output as made under this run's parts, as its receipt
/// is written (`h3_store_parts::MapParts`).
fn parts_done(run: &mut Run, stem: &str, say: &mut dyn FnMut(String)) {
    if let Err(e) = run.parts.done(stem, &converter_version()) {
        say(format!("{stem}: {}: not written: {e}", crate::h3_store_parts::FILE));
    }
}

/// Publish the completed jobs in source order after both writers finish.
fn finish_deferred(
    store: &mut Store,
    run: &mut Run,
    maps: &mut [MapReport],
    jobs: &[Arc<Job>],
    outs: Vec<std::result::Result<JobDone, String>>,
    say: &mut dyn FnMut(String),
) -> Result<()> {
    for (job, out) in jobs.iter().zip(outs) {
        let Some(report) = maps.iter_mut().find(|m| m.stem == job.stem) else { continue };
        if let Some(receipt) = &job.campaign {
            let status = match &out {
                Ok(done) => receipt.verify(&done.packed),
                Err(why) => Err(anyhow!("campaign bundles: {why}")),
            };
            if let Err(e) = status {
                let scenario = report.level.scenario.clone().context("campaign entry has no scenario")?;
                // Its new entry is in already. The earlier one goes back, or
                // the level goes when it had none.
                let undone = match run.earlier.get(&job.stem) {
                    Some(earlier) => store.put_back_level(earlier.entry.clone()),
                    None => store.withdraw_level(&job.stem),
                };
                let mut cause = error_text(&e);
                if let Err(e) = undone {
                    cause.push_str(&format!("; undoing the level's entry failed too: {e}"));
                }
                let why = refuse(store, &job.stem, &scenario, cause);
                report.level.entered = false;
                report.level.refused.push(why.clone());
                report.failed = Some(why);
                say(report.line());
            } else {
                store.add_source(&receipt.source, &format!("{}.map", job.stem), &receipt.sha, std::slice::from_ref(&job.stem))?;
                parts_done(run, &job.stem, say);
            }
        }
        if let Some((source, sha)) = &job.multiplayer
            && out.is_ok()
        {
            store.add_source(source, &format!("{}.map", job.stem), sha, std::slice::from_ref(&job.stem))?;
            parts_done(run, &job.stem, say);
            // What a later rebuild of its packs alone reads (h3_store_parts::PACKS).
            let inputs = crate::h3_store_parts::MapJob { bsps: job.bsps, objects: job.objects.clone() };
            if let Err(e) = run.job_inputs.done(&job.stem, inputs) {
                say(format!("{}: {}: not written: {e}", job.stem, crate::h3_store_parts::JOBS_FILE));
            }
        }
        let errors = match out {
            Ok(done) => {
                if job.water {
                    run.timings.add("  water packs (summed over threads)", done.water);
                }
                run.timings.add("  lightmap bundles (summed over threads)", done.bundles);
                run.timings.add("  texture packs (summed over threads)", done.packs);
                report.lightmaps.extend(done.lightmaps);
                done.errors
            }
            Err(why) => vec![(structure::key(Game::Halo3.prefix(), FourCC(*b"scnr"), &job.stem), format!("lightmaps and texture packs: {why}"))],
        };
        if let Err(e) = store.record_errors(&job.stem, errors.iter().map(|(k, why)| (k, why.as_str()))) {
            return Err(match &report.failed {
                Some(failed) => anyhow!("{}: {failed}; recording its errors failed too: {e}", job.stem),
                None => anyhow!("{}: recording its errors: {e}", job.stem),
            });
        }
        // A map whose packs alone were rebuilt reports its cached errors
        // already: a pack error met again is not counted twice.
        for e in errors {
            if !(report.skipped && report.errors.contains(&e)) {
                report.errors.push(e);
            }
        }
    }
    Ok(())
}

/// Ends the hold on a level's earlier import. A new import that held
/// drops it. One that failed gives it back, entry and files, and `m` says
/// whether the level still plays as it was imported before.
fn settle_earlier(store: &mut Store, data: &Path, earlier: Option<Earlier>, m: &mut MapReport, say: &mut dyn FnMut(String)) {
    if m.failed.is_none() {
        if let Some(Err(e)) = earlier.map(Earlier::release) {
            say(format!("{}: the files held of its earlier import were not removed: {e}", m.stem));
        }
        return;
    }
    if let Some(earlier) = earlier {
        let entry = earlier.entry.clone();
        let back = store.put_back_level(entry).map_err(|e| e.to_string())
            .and_then(|()| earlier.give_back(data).map_err(|e| e.to_string()));
        if let Err(e) = back {
            say(format!("{}: its earlier import was not put back whole: {e}", m.stem));
        }
    }
    m.kept = store.level(&m.stem).is_some();
    if m.kept {
        say(format!("{}: the new import failed; the level still plays as it was imported before", m.stem));
    }
}

/// The store a failed level is refused in: [`Store`], or a test's.
pub(crate) trait Refusals {
    /// [`Store::refuse_conversion`] for the level's scenario `key`: an
    /// earlier import of the level stays.
    fn refuse(&mut self, level: &str, key: &TagKey) -> h1_store::Result<()>;
    /// [`Store::record_errors`].
    fn record(&mut self, level: &str, errors: &[(TagKey, String)]) -> h1_store::Result<()>;
}

impl Refusals for Store {
    fn refuse(&mut self, level: &str, key: &TagKey) -> h1_store::Result<()> {
        self.refuse_conversion(level, std::slice::from_ref(key))
    }
    fn record(&mut self, level: &str, errors: &[(TagKey, String)]) -> h1_store::Result<()> {
        self.record_errors(level, errors.iter().map(|(k, why)| (k, why.as_str())))
    }
}

/// Refuses `level` for `cause` and returns the text its report fails with:
/// `cause` first, then the refusal's own error when its commit fails too
/// (a full disk fails both), so neither is lost.
pub(crate) fn refuse(store: &mut impl Refusals, level: &str, scenario: &TagKey, cause: String) -> String {
    match store.refuse(level, scenario) {
        Ok(()) => cause,
        Err(e) => format!("{cause}; refusing the level failed too: {e}"),
    }
}

/// A campaign whose opening did not compose: refused for `cause`, its
/// errors recorded. The failure text keeps `cause` and adds each store
/// write that failed after it.
pub(crate) fn refused_opening(
    store: &mut impl Refusals,
    level: &str,
    scenario: &TagKey,
    cause: &anyhow::Error,
    errors: &[(TagKey, String)],
) -> String {
    let mut why = refuse(store, level, scenario, format!("composing the opening: {}", error_text(cause)));
    if let Err(e) = store.record(level, errors) {
        why.push_str(&format!("; recording its errors failed too: {e}"));
    }
    why
}

/// `e` and its causes, each once. A store error already holds its source's
/// text (`store I/O: <file>: <OS error>`), which `{e:#}` would print again.
pub(crate) fn error_text(e: &anyhow::Error) -> String {
    let mut text = String::new();
    for cause in e.chain() {
        let s = cause.to_string();
        if text.contains(&s) {
            continue;
        }
        if !text.is_empty() {
            text.push_str(": ");
        }
        text.push_str(&s);
    }
    text
}

/// `h2 import halo3 --lightmaps-only`: each map's structure BSPs' lighting
/// as lightmap bundles (`<data>/lightmaps/<stem>-bsp<N>/<state hash>.h2lm`,
/// [`lightmaps`]) and nothing else: no tag store, pack or level entry is
/// opened or written, so a bundle format change is redone without the
/// conversion (the launch rebuild's re-import, docs/games/h3/lighting.md,
/// "The bundle"). A bundle that does not write fails its map. `Err` only
/// when the disc is unreadable.
pub fn import_lightmaps(r: &Request, say: &mut dyn FnMut(String)) -> Result<Summary> {
    // A loose map named like another is refused before anything opens.
    r.source().kinds()?;
    let mut bitmaps = None;
    let mut warnings = Vec::new();
    let open = |stem: &str| -> Result<_> {
        let mut set = indexed_set(r.source(), stem, &mut bitmaps, &mut |line| warnings.push(line))?;
        let stem = stem.to_ascii_lowercase();
        let known = campaign_level(&stem);
        let composed = match set.main.header().map_type {
            h3_map::MapType::Campaign if known => {
                let (mut campaign, _) = read_campaign(r.iso, &mut set, &stem)?;
                if !campaign.composed() {
                    return Ok((set, false));
                }
                let mut members = BTreeMap::new();
                for member in campaign.required() {
                    let n = member.bsp_index;
                    let mut c = structure::convert(&mut set, n, Game::Halo3.prefix())?;
                    c.fogged = false;
                    members.insert(n, Ok(c));
                }
                compose_opening(r.data, &stem, &mut set, &mut campaign, members)?;
                true
            }
            h3_map::MapType::Multiplayer if !known => false,
            kind => return Err(anyhow!("{stem}.map: unsupported map type {kind:?}")),
        };
        Ok((set, composed))
    };
    let summary = lightmaps_only(r.maps, r.data, r.dry_run, open, say);
    for warning in warnings {
        say(warning);
    }
    Ok(summary)
}

/// [`import_lightmaps`] over `open`, which gives a map's set by stem.
fn lightmaps_only<R: std::io::Read + std::io::Seek>(
    maps: &[String],
    data: &Path,
    dry_run: bool,
    mut open: impl FnMut(&str) -> Result<(h3_map::resource::MapSet<R>, bool)>,
    say: &mut dyn FnMut(String),
) -> Summary {
    if dry_run {
        for m in maps {
            say(format!("would import {m}'s lightmaps into {}", data.join(level_packs::lightmap_bundle::DIRECTORY).display()));
        }
        return Summary::default();
    }
    let maps = each_map(maps, say, |stem, say| {
        let (mut set, composed) = open(stem)?;
        let bsps = structure::bsp_names(&mut set).map_err(|e| anyhow!("{stem}: the structure BSPs do not list: {e}"))?.len();
        let mut report = MapReport { stem: stem.to_ascii_lowercase(), ..MapReport::default() };
        let output = source_pack_stem(&report.stem, composed);
        if composed {
            report.lightmaps.push(format!("{}: opening lightmap bundle in slot 0", report.stem));
        }
        lightmaps(data, &output, &mut set, bsps, &mut report);
        for l in &report.lightmaps {
            say(format!("  {l}"));
        }
        if !report.errors.is_empty() {
            let why: Vec<String> = report.errors.iter().map(|(_, why)| why.clone()).collect();
            return Err(anyhow!("{} of {bsps} BSP(s) not written: {}", why.len(), why.join("; ")));
        }
        say(format!("{}: {} lightmap bundle(s) written", report.stem, report.lightmaps.len()));
        Ok(report)
    });
    Summary { maps, shared: Vec::new() }
}

/// Runs `one` for each map in order. A map whose `one` fails or panics is a
/// report with [`MapReport::failed`] set, said; the next map runs.
pub fn each_map(
    maps: &[String],
    say: &mut dyn FnMut(String),
    one: impl FnMut(&str, &mut dyn FnMut(String)) -> Result<MapReport>,
) -> Vec<MapReport> {
    each_map_until(maps, say, &|| false, one)
}

fn each_map_until(
    maps: &[String],
    say: &mut dyn FnMut(String),
    cancelled: &dyn Fn() -> bool,
    mut one: impl FnMut(&str, &mut dyn FnMut(String)) -> Result<MapReport>,
) -> Vec<MapReport> {
    let mut out = Vec::with_capacity(maps.len());
    for stem in maps {
        if cancelled() {
            break;
        }
        let done = catch_unwind(AssertUnwindSafe(|| one(stem, &mut *say)))
            .unwrap_or_else(|p| Err(anyhow!("the import panicked: {}", panic_text(&p))));
        let report = done.unwrap_or_else(|e| MapReport {
            stem: stem.to_ascii_lowercase(),
            failed: Some(error_text(&e)),
            ..MapReport::default()
        });
        if report.failed.is_some() {
            say(report.line());
        }
        out.push(report);
    }
    out
}

/// A mixed request switches the loose Halo 2 tag variants and everything
/// derived from them together. No level cache supplies a gameplay template.
struct Gameplay {
    level: LevelKind,
    globals: Vec<String>,
    particle_shaders: Option<Vec<h1_objects::particles::ParticleShader>>,
}

impl Gameplay {
    fn read(root: &Path, level: LevelKind, say: &mut dyn FnMut(String)) -> Result<(TagRepo, Self)> {
        let cache = match level {
            LevelKind::Campaign => map::CacheType::Campaign,
            LevelKind::Multiplayer => map::CacheType::Multiplayer,
        };
        let mut repo = TagRepo::gameplay(root, cache)
            .with_context(|| format!("{}: extract Halo 2 first with h2 tags extract", root.display()))?;
        // All Halo 3 tags share one index space, including cross-game
        // imports. prepare_materials remaps it once into the target globals.
        let globals = match level {
            LevelKind::Multiplayer => halo2_globals(&mut repo)?,
            LevelKind::Campaign => halo2_globals(&mut TagRepo::gameplay(root, map::CacheType::Multiplayer)?)?,
        };
        let particle_shaders = match halo2_particle_shaders(&repo) {
            Ok(s) => Some(s),
            Err(e) => {
                say(format!("effects' particle systems not converted: {e:#}"));
                None
            }
        };
        Ok((repo, Self { level, globals, particle_shaders }))
    }
}

/// What every map of one import shares.
struct Shared<'a> {
    /// Halo 2's global material names ([`halo2_globals`]).
    globals: &'a [String],
    /// Halo 2's particle stems, when read ([`halo2_particle_shaders`]).
    particle_shaders: Option<&'a [h1_objects::particles::ParticleShader]>,
    /// [`converter_version`].
    version: &'a str,
    /// A part that converts every map whole changed, or the store lacks
    /// the global materials sheet ([`begin_import`]): no map is skipped.
    stale: bool,
    /// The texture packs written, totalled ([`PackFiles`]): the level
    /// step's slot packs and the jobs'.
    packs: &'a PackFiles,
}

fn source_pack_stem(stem: &str, composed: bool) -> String {
    if composed { format!("{stem}-source") } else { stem.to_owned() }
}

/// The mission or film of campaign map `stem`: its opening and the zones it
/// goes on to, no structure converted yet.
pub fn read_campaign(
    iso: &DiscRef,
    set: &mut h3_map::resource::MapSet<SourceReader>,
    stem: &str,
) -> Result<(Campaign, crate::h3_store_info::Menu)> {
    use h3_map::campaign::{cutscene, cutscene_level, inventory, mission_opening, read_mission};
    let mut image = iso.stream()?;
    let entry = inventory(&mut image)?.into_iter()
        .find(|entry| entry.info.scenario == stem)
        .with_context(|| format!("{stem} missing from the campaign manifest"))?;
    let points = h3_map::level_info::read_rally_points(&mut image, stem)
        .with_context(|| format!("{stem}: reading campaign rally points"))?;
    let mission = read_mission(&mut set.main, &entry)?;
    let film = cutscene_level(stem).then(|| cutscene(&set.main, &mission)).transpose()?;
    let opening = match &film {
        Some(film) => film.unplaced(),
        None => mission_opening(&set.main, &mission)?,
    };
    if opening.members.len() == 1 {
        anyhow::ensure!(opening.members.first().is_some_and(|m| m.bsp_index == 0),
            "{stem}: a single opening structure must occupy slot zero");
    }
    let onward = h3_map::campaign::transition::opening_switches(&set.main, &mission, &opening)?;
    let reached = if film.is_some() {
        Reached::default()
    } else {
        let linked: Vec<_> = std::iter::once(opening.zone_index).chain(onward.iter().map(|s| s.to)).collect();
        let played = h3_map::campaign::played::played(&mission, opening.zone_index)?;
        Reached::new(&mission, &linked, &played)?
    };
    Ok((Campaign { mission, opening, film, onward, reached, slots: Vec::new() }, crate::h3_store_info::campaign(entry, points)))
}

/// The structures of every zone the import takes, a bit each.
pub fn route_bsp_mask(campaign: &Campaign) -> u32 {
    campaign.required().fold(0, |mask, member| mask | (1 << member.bsp_index))
}

/// Where the players of film level `stem` start, on `ground`.
fn place(stem: &str, ground: &Ground<'_>, film: &h3_map::campaign::Cutscene) -> Result<Placed> {
    ground.place(&film.stands).with_context(|| format!("{stem}: no structure is whole in its first slot"))
}

/// The converted structures a composed opening reads, by BSP index
/// ([`structures`]): `Err` names why one is missing, the tag that did not
/// convert or store and the store's error (its file and the OS error).
type Members = BTreeMap<usize, std::result::Result<structure::Converted, String>>;

/// BSP `n` for zone `zone`, taken from `members` on its last use. One that
/// failed is named with its cause, not only as absent.
fn opening_member(
    members: &mut Members,
    uses: &mut BTreeMap<usize, usize>,
    stem: &str,
    n: usize,
    zone: usize,
) -> Result<structure::Converted> {
    let remaining = uses.get_mut(&n).context("unplanned campaign structure")?;
    *remaining -= 1;
    let c = if *remaining == 0 { members.remove(&n) } else { members.get(&n).cloned() };
    match c {
        Some(Ok(c)) => Ok(c),
        Some(Err(why)) => Err(anyhow!("{stem}: BSP {n} is missing for zone {zone}: {why}")),
        None => Err(anyhow!("{stem}: BSP {n} did not convert for zone {zone}")),
    }
}

/// The structure slots of zone `zone`, joined from `source`, its members'
/// structures in the zone's order, each with the zone's skies.
pub fn compose_zone(
    set: &mut h3_map::resource::MapSet<SourceReader>,
    campaign: &Campaign,
    zone: usize,
    source: Vec<structure::Converted>,
) -> Result<Vec<structure::zone::ActiveSlot>> {
    let mission = &campaign.mission;
    let mut slots = structure::zone::compose_slots(&mut set.main, mission, zone, Game::Halo3.prefix(), source)?;
    for slot in &mut slots {
        apply_zone_skies(mission, zone, route_bsp_mask(campaign), &mut slot.geometry.structure)?;
    }
    Ok(slots)
}

/// The lighting of structure slot `index`, linked to the slot's structure.
/// `insertion` is the BSP the players start in, which chooses the sun of the
/// opening; a later zone takes that of a structure it keeps, and one past the
/// route that of the first an earlier zone has too.
pub fn slot_lighting(
    set: &mut h3_map::resource::MapSet<SourceReader>,
    stem: &str,
    campaign: &Campaign,
    packing: &h3_convert::lighting::zone::Packing,
    slot: &mut structure::zone::ActiveSlot,
    index: usize,
    insertion: usize,
) -> Result<level_packs::lightmap_bundle::Bundle> {
    let entry = campaign.onward.iter().find(|s| s.to == slot.zone);
    let reached = campaign.reached.zones.iter().position(|(zone, _)| *zone == slot.zone);
    // Select a retained member at each continuous crossing. The
    // insertion structure can be absent after the first retirement.
    let start = if let Some(step) = entry {
        step.members.iter().find(|m| step.retained() & (1 << m.bsp_index) != 0)
            .context("zone switch without shared structure")?.bsp_index
    } else if let Some(at) = reached {
        let zones = &campaign.reached.zones;
        let before = campaign.onward.iter().flat_map(|s| &s.members).chain(zones[..at].iter().flat_map(|(_, m)| m));
        let before: BTreeSet<_> = before.chain(&campaign.opening.members).map(|m| m.bsp_index).collect();
        let members = &zones[at].1;
        members.iter().find(|m| before.contains(&m.bsp_index)).or(members.first()).context("empty zone")?.bsp_index
    } else {
        insertion
    };
    let mut bundle = packing.convert(set, slot, stem, Game::Halo3.prefix(), start)?;
    anyhow::ensure!(bundle.manifest.structure_checksum == slot.geometry.structure.checksum,
        "{stem}: composed lighting does not match structure {index}");
    bundle.manifest.bsp = u16::try_from(index)?;
    Ok(bundle)
}

/// The opening's structure slots and those of each later zone, their
/// lighting written. For a film level also where its players start, found on
/// the first slot's floor.
fn compose_opening(
    data: &Path,
    stem: &str,
    set: &mut h3_map::resource::MapSet<SourceReader>,
    campaign: &mut Campaign,
    mut members: Members,
) -> Result<(Vec<structure::zone::ActiveSlot>, Option<Placed>)> {
    let base = usize::from(campaign.direct_opening());
    let mut uses = BTreeMap::<usize, usize>::new();
    let zones = campaign.joined();
    for &(_, active) in &zones {
        for m in active {
            *uses.entry(m.bsp_index).or_default() += 1;
        }
    }
    let mut slots = Vec::new();
    for (zone, active) in zones {
        let source = active.iter()
            .map(|m| opening_member(&mut members, &mut uses, stem, m.bsp_index, zone))
            .collect::<Result<Vec<_>>>()?;
        slots.extend(compose_zone(set, campaign, zone, source).with_context(|| format!("{stem}: zone {zone}"))?);
    }
    campaign.fit(&mut slots).with_context(|| stem.to_owned())?;
    let campaign = &*campaign;
    let opening = &campaign.opening;
    if base == 1 {
        let initial = h3_convert::lighting::convert(set, 0, stem)?;
        write_bundle(data, stem, 0, &initial.bundle).map_err(|why| anyhow!("{stem}: {why}"))?;
    }
    let placed = match (&campaign.film, slots.first()) {
        (Some(film), Some(slot)) => Some(place(stem, &Ground::of_slot(slot), film)?),
        _ => None,
    };
    let insertion = placed.as_ref().map_or(&opening.starts, |p| &p.starts)[0].bsp_index;
    let packing = h3_convert::lighting::zone::Packing::for_route(&slots, base == 1);
    for (i, slot) in slots.iter_mut().enumerate() {
        let bundle = slot_lighting(set, stem, campaign, &packing, slot, base + i, insertion)?;
        write_bundle(data, stem, bundle.manifest.bsp, &bundle).map_err(|why| anyhow!("{stem}: {why}"))?;
    }
    Ok((slots, placed))
}

/// The most structure BSPs a level has, and so the packs one map can have
/// under one stem.
const MAX_BSPS: u16 = 32;

/// Puts the map's volumes of water in the water packs it has on disk, its
/// own and those of its source structures
/// ([`h3_convert::water::renew_volumes`]). Nothing else is converted.
fn water_volumes<R: std::io::Read + std::io::Seek>(
    data: &Path,
    stem: &str,
    set: &mut h3_map::resource::MapSet<R>,
    report: &mut MapReport,
) -> Result<()> {
    for output in [source_pack_stem(stem, false), source_pack_stem(stem, true)] {
        for n in 0..MAX_BSPS {
            let path = level_packs::water_pack::path_for(data, &output, n);
            if !path.fs_is_file() {
                continue;
            }
            let mut pack = level_packs::water_pack::Pack::read(&path).map_err(|e| anyhow!("{}: {e}", path.display()))?;
            h3_convert::water::renew_volumes(&mut set.main, &mut pack).map_err(|e| anyhow!("{e}"))?;
            pack.write(&path).map_err(|e| anyhow!("{}: {e}", path.display()))?;
            report.lightmaps.push(format!(
                "{output}-bsp{n}: {} volumes of water",
                pack.underwater.iter().map(|u| u.volumes.len()).sum::<usize>()
            ));
        }
    }
    Ok(())
}

/// The steps `steps` (`hud`, `strings`, `water`, `packs`) of a map imported already
/// whose other parts are current (`h3_store_parts::Redo::Steps`), run on
/// their own. The HUD and strings steps put their tags, and the map's
/// level entry is written again with the variants they gave in place of
/// those it named for the same keys ([`Store::log_puts`]), its scenario's
/// closure checked by [`Store::add_level`]. The packs step
/// (`h3_store_parts::PACKS`, a map whose texture pack is gone) puts no
/// tag: it hands the map's job to the pool, its water packs, lightmap
/// bundles and texture packs built from the map set and the job inputs
/// its last whole conversion recorded (`h3_store_parts::JobInputs`). The
/// structures and the level step are not touched. A refused entry fails
/// the map and keeps the one in place; its parts line stays, so the next
/// import runs the steps again.
fn refresh(
    r: &Request,
    store: &mut Store,
    glyphs: &mut WeaponGlyphs,
    run: &mut Run,
    source: &Source,
    steps: &[&'static str],
    say: &mut dyn FnMut(String),
) -> Result<MapReport> {
    use crate::h3_store_parts::PACKS;
    let started = Instant::now();
    let stem = &source.stem;
    let mut entry = store.level(stem).cloned().with_context(|| format!("{stem}: no level entry to refresh"))?;
    let mut set = indexed_set(r.source(), stem, &mut run.bitmaps, say)?;
    if source.level == LevelKind::Multiplayer && glyphs.wants_imported_maps() {
        glyphs.draw(&mut set, stem, Game::Halo3.prefix(), say);
    }
    let mut report = MapReport { stem: stem.clone(), skipped: true, refreshed: steps.to_vec(), ..MapReport::default() };
    let tag_steps: Vec<&str> = steps.iter().copied().filter(|s| *s != PACKS).collect();
    if !tag_steps.is_empty() {
        let mut variants = BTreeMap::new();
        store.log_puts();
        if steps.contains(&"hud") {
            let t = Instant::now();
            let open_image = || r.iso.stream();
            let digits = run.digits.get_or_insert_with(|| {
                let package = h3_map::font::Package::read(open_image().map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
                h3_assets::ramp::digits(&package).map_err(|e| e.to_string())
            });
            crate::h3_store_hud::hud(store, source, &mut set, &mut report, &mut variants, digits.as_ref().map_err(String::as_str));
            run.timings.add("hud", t.elapsed());
        }
        if steps.contains(&"strings") {
            let t = Instant::now();
            crate::h3_store_strings::strings(store, source, &mut set, &mut report, &mut variants);
            run.timings.add("strings", t.elapsed());
        }
        if steps.contains(&"water") {
            let t = Instant::now();
            if let Err(e) = water_volumes(r.data, stem, &mut set, &mut report) {
                store.take_put_log();
                report.failed = Some(format!("the volumes of its water: {e}"));
                return Ok(report);
            }
            run.timings.add("water", t.elapsed());
        }
        let put = store.take_put_log();
        store.record_errors(stem, report.errors.iter().map(|(k, why)| (k, why.as_str())))
            .map_err(|e| anyhow!("{e}"))?;
        entry.variants.retain(|k, _| !put.contains(k));
        entry.variants.extend(variants);
        if let Err(e) = store.add_level(entry) {
            report.failed = Some(format!("{} converted again, the entry refused: {e}", tag_steps.join(" and ")));
            return Ok(report);
        }
        parts_done(run, stem, say);
    }
    if steps.contains(&PACKS) {
        let inputs = run.job_inputs.of(stem).cloned().with_context(|| format!("{stem}: no job inputs recorded to rebuild its packs from"))?;
        run.jobs.push(Arc::new(Job {
            campaign: None,
            multiplayer: None,
            bitmaps: set.resources.clone().expect("indexed set"),
            stem: stem.clone(),
            bsps: inputs.bsps,
            objects: inputs.objects,
            water: true,
        }));
    }
    report.errors = MapReport::cached(store, stem).errors;
    let line = report.line();
    say(format!("{line} ({})", crate::h3_store_console::seconds(started.elapsed())));
    Ok(report)
}

/// One map of the import. `Err` when the map cannot start (the disc lacks
/// it, it does not open): the caller names it and goes on to the next.
fn import_map(r: &Request, shared: &Shared, store: &mut Store, glyphs: &mut WeaponGlyphs, run: &mut Run, source: Source, say: &mut dyn FnMut(String)) -> Result<MapReport> {
    let Shared { globals, particle_shaders, version, stale, packs } = *shared;
    let open_image = || r.iso.stream();
    let file = format!("{}.map", source.stem);
    let bytes = r.source().read_map(&file)?;
    let sha: [u8; 32] = Sha256::digest(&bytes).into();
    drop(bytes);
    let redo = if !r.force && !stale && store.level(&source.stem).is_some_and(|entry| entry.kind == source.level) && store.source_done(source.kind, &sha, version)
    {
        // Imported already: what changed since, by part (h3_store_parts).
        let redo = crate::h3_store_parts::redo(run.parts.of(&source.stem), version);
        if packs_present(r.data, &source.stem) {
            redo
        } else {
            // Its texture pack is gone (`<data>/materials` removed): a
            // multiplayer map with its job inputs recorded rebuilds its
            // packs alone (h3_store_parts::PACKS); any other converts whole.
            let recorded = source.level == LevelKind::Multiplayer && run.job_inputs.of(&source.stem).is_some();
            crate::h3_store_parts::without_packs(redo, recorded)
        }
    } else {
        crate::h3_store_parts::Redo::Whole
    };
    if let crate::h3_store_parts::Redo::Steps(steps) = &redo {
        return refresh(r, store, glyphs, run, &source, steps, say);
    }
    if redo == crate::h3_store_parts::Redo::Nothing {
        // Imported already, the map's weapons are still drawn when the
        // glyphs never were (`WeaponGlyphs::wants_imported_maps`).
        if source.level == LevelKind::Multiplayer && glyphs.wants_imported_maps()
            && let Ok(mut set) = indexed_set(r.source(), &source.stem, &mut run.bitmaps, say)
        {
            glyphs.draw(&mut set, &source.stem, Game::Halo3.prefix(), say);
        }
        let line = MapReport::cached(store, &source.stem);
        say(line.line());
        return Ok(line);
    }
    if source.level == LevelKind::Campaign {
        // A campaign level takes minutes and says its line only when done.
        say(format!("{}: converting, a campaign level takes several minutes", source.stem));
    }
    let map_started = Instant::now();
    let mut set = indexed_set(r.source(), &source.stem, &mut run.bitmaps, say)?;
    let (campaign, menu) = if source.level == LevelKind::Campaign {
        let (campaign, menu) = read_campaign(r.iso, &mut set, &source.stem)?;
        (Some(campaign), menu)
    } else {
        glyphs.draw(&mut set, &source.stem, Game::Halo3.prefix(), say);
        (None, crate::h3_store_info::read(open_image, &source.stem))
    };
    if let Some(entry) = store.level(&source.stem)
        && !run.earlier.contains_key(&source.stem)
    {
        let held = Earlier::hold(r.data, entry)
            .with_context(|| format!("{}: its earlier import could not be held, so it was not converted again", source.stem))?;
        run.earlier.insert(source.stem.clone(), held);
    }
    store.clear_level_errors(&source.stem);
    let mut report = MapReport { stem: source.stem.clone(), ..MapReport::default() };
    let t = Instant::now();
    let mut variants = BTreeMap::new();
    bitmaps(store, &source, &mut set, &mut report, &mut run.memo, &mut run.bitmap_memo, run.disc.as_ref(), &mut variants)?;
    run.timings.add("bitmaps", t.elapsed());
    let t = Instant::now();
    sounds(store, &source, &mut set, &mut report, &mut variants, &mut run.sound_memo);
    report.cast_error_count = report.errors.len();
    run.timings.add("sounds", t.elapsed());
    let t = Instant::now();
    let digits = run.digits.get_or_insert_with(|| {
        let package = h3_map::font::Package::read(open_image().map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        h3_assets::ramp::digits(&package).map_err(|e| e.to_string())
    });
    crate::h3_store_hud::hud(store, &source, &mut set, &mut report, &mut variants, digits.as_ref().map_err(String::as_str));
    run.timings.add("hud", t.elapsed());
    let t = Instant::now();
    crate::h3_store_strings::strings(store, &source, &mut set, &mut report, &mut variants);
    run.timings.add("strings", t.elapsed());
    // A level whose content authors no [fog] takes Halo 3's own
    // atmosphere: its clusters name no Halo 2 fog. Content that does not
    // read keeps the fog's element; the level step names the error.
    let fogged = campaign.is_none() && h3_store_level::content_of(r.content, &source.stem).map_or(true, |c| c.fog.is_some());
    // The global materials a conversion indexes: Halo 2's, then this
    // map's Halo 3 ones, ported (h3_convert::materials; the level step
    // stores them as the sheet a build appends).
    let halo3_materials = h3_convert::materials::read_globals(&mut set.main)
        .map_err(|e| anyhow!("{}: the globals' materials: {e}", source.stem))?;
    let map_globals = h3_convert::materials::globals(globals, &halo3_materials);
    let t = Instant::now();
    let mut members = BTreeMap::new();
    let (bsps, mut materials) = structures(
        store, &source, r.source(), &mut set, &map_globals, fogged, &mut report, &mut variants, r.data, campaign.as_ref(), &mut members,
    );
    let campaign = if let Some(mut campaign) = campaign {
        let result = (|| -> Result<_> {
            if !campaign.composed() {
                if bsps.first().is_none_or(Option::is_none) {
                    return Err(match members.get(&0) {
                        Some(Err(why)) => anyhow!("{}: opening BSP 0 did not convert: {why}", source.stem),
                        _ => anyhow!("{}: opening BSP 0 did not convert", source.stem),
                    });
                }
                let placed = match (&campaign.film, members.get(&0)) {
                    (Some(film), Some(Ok(c))) => Some(place(&source.stem, &Ground::of_structure(c, 0), film)?),
                    (Some(_), _) => return Err(anyhow!("{}: opening BSP 0 was not kept", source.stem)),
                    (None, _) => None,
                };
                return Ok((Vec::new(), placed));
            }
            let (mut slots, placed) = compose_opening(r.data, &source.stem, &mut set, &mut campaign, members)?;
            for (i, slot) in slots.iter_mut().enumerate() {
                let index = i + usize::from(campaign.direct_opening());
                // The scenario structure slot a wide slot's `wgeo` tag names.
                slot.geometry.structure.structure_slot = index as u32;
                let geometry = &slot.geometry;
                let c = &geometry.structure;
                // Member losses are already recorded by structures(). These arise
                // when linking navigation graphs and choosing a shared sun.
                for (why, count) in &c.left_out {
                    if why.starts_with("navigation ") || why.contains(" sky sun ") {
                        report.structure_losses.push(format!("{}: {why} ({count} piece(s))", c.sbsp));
                    }
                }
                for built in &c.to_store(&map_globals)? {
                    let outcome = store.put_built(&source, CONVERTER, built)?;
                    report.bsps.add(&outcome);
                    h3_store_level::note_variant(&mut variants, &built.tag.key, &outcome);
                }
                materials.extend(h3_store_level::material_keys(c));
                water_pack(r.data, &source.stem, index, c, &mut set, &mut report)?;
                report.lightmaps.push(format!("{}: composed opening, {} seam faces", c.ltmp, geometry.seam_faces));
            }
            Ok((slots, placed))
        })();
        let (slots, placed) = match result {
            Ok(zone) => zone,
            Err(e) => {
                let path = set.main.tag_name(campaign.mission.scenario.id).context("unnamed campaign scenario")?;
                let key = structure::key(Game::Halo3.prefix(), FourCC(*b"scnr"), path);
                report.failed = Some(refused_opening(store, &source.stem, &key, &e, &report.errors));
                report.level.scenario = Some(key);
                say(report.line());
                return Ok(report);
            }
        };
        campaign.slots = slots;
        if let Some(placed) = placed {
            let line = format!("{}: no player insertion; the players start from {}", source.stem, placed.from);
            if placed.on_floor {
                report.structure_notes.push(line);
            } else {
                report.structure_losses.push(line);
            }
            campaign.opening.starts = placed.starts;
        }
        Some(campaign)
    } else {
        None
    };
    run.timings.add("structure BSPs", t.elapsed());
    store.record_errors(&source.stem, report.errors.iter().map(|(k, why)| (k, why.as_str())))
        .map_err(|e| anyhow!("{e}"))?;
    let sounds = report.sounds.stored.clone();
    // What the disc says of the level for the map list: its names,
    // descriptions and picture (docs/games/h3/level-info.md).
    for note in &menu.notes {
        if let Some(line) = run.console.note(note, &source.stem) {
            say(line);
        }
    }
    let open = worker_reader(r.source(), &source.stem, &set);
    let inputs = LevelInputs {
        open: &open,
        data: r.data,
        packs,
        campaign: campaign.as_ref(),
        content: r.content,
        bsps: &bsps,
        materials: &materials,
        globals: &map_globals,
        halo2_materials: globals.len(),
        particles: particle_shaders,
        halo3_materials: &halo3_materials,
        sounds: &sounds,
        info: &menu.info,
    };
    let t = Instant::now();
    report.level = h3_store_level::level(store, &source, &mut set, &inputs, &mut variants);
    run.timings.add("level (objects, shaders, scenario)", t.elapsed());
    if !report.level.entered {
        report.failed = Some(format!("scenario refused: {}", report.level.refused.join(", ")));
        say(report.line());
        return Ok(report);
    }
    if let Some(jpeg) = &menu.preview
        && let Err(e) = store.put_level_preview(&source.stem, jpeg)
    {
        say(format!("  menu data: the picture not written: {e}"));
    }
    // The same picture as a bitmap tag the level's map carries
    // (`h1_store::picture`, docs/games/h3/level-info.md).
    if let Some(jpeg) = &menu.preview
    {
        let put = content::map_list::picture_rgba(jpeg)
            .map_err(|e| anyhow!("{e}"))
            .and_then(|rgba| {
                let built = h1_store::picture::built(Game::Halo3, &source.stem, &rgba)?;
                Ok(store.put_built(&source, CONVERTER, &built)?)
            });
        if let Err(e) = put {
            say(format!("  menu data: the picture tag not written: {e}"));
        }
    }
    // The source lightmap bundles and texture packs come after the map's
    // tags, on the job pool (`run_job`): the packs read the object models
    // the level step named. Every map's receipt waits for its job
    // (`finish_deferred`), so a map stopped before them converts again.
    let campaign = if let Some(campaign) = campaign {
        let mut required = Vec::new();
        for member in campaign.required() {
            let n = member.bsp_index;
            let bsp = bsps.get(n).and_then(Option::as_ref).with_context(|| format!("missing opening BSP {n}"))?;
            required.push((n, bsp.checksum));
        }
        Some(CampaignReceipt { source: source.clone(), sha, required })
    } else {
        None
    };
    let multiplayer = campaign.is_none().then(|| (source.clone(), sha));
    run.jobs.push(Arc::new(Job {
        campaign,
        multiplayer,
        bitmaps: set.resources.clone().expect("indexed set"),
        stem: source.stem.clone(),
        bsps: bsps.len(),
        objects: report.level.object_methods.iter().cloned().collect(),
        water: false,
    }));
    let took = map_started.elapsed();
    run.console.took(&report.stem, took);
    say(report.console_line(took, run.console.listed(&report)));
    Ok(report)
}

/// The map's losses, one each: its level step's, its structures' and its
/// HUD's (`h3_store_losses`).
fn map_losses(report: &MapReport) -> Vec<Loss> {
    let level = &report.stem;
    let mut v: Vec<Loss> = report
        .level
        .losses
        .iter()
        .map(|(k, why)| Loss { level: level.clone(), tag: k.to_string(), why: why.clone() })
        .collect();
    for line in &report.structure_losses {
        // `<key>: <why>`; a key's text has no `: `.
        let (tag, why) = line.split_once(": ").unwrap_or(("", line));
        v.push(Loss { level: level.clone(), tag: tag.to_owned(), why: why.to_owned() });
    }
    for l in &report.hud.losses {
        v.push(Loss { level: level.clone(), tag: String::new(), why: format!("hud: {l}") });
    }
    v
}

/// Always refresh the loss file. Only verbose imports print its contents.
fn say_losses<'a>(root: &Path, reports: impl Iterator<Item = &'a MapReport>, verbose: bool, say: &mut dyn FnMut(String)) {
    let done: Vec<&MapReport> = reports.filter(|m| !m.skipped && m.failed.is_none()).collect();
    if done.is_empty() {
        return;
    }
    let losses: Vec<Loss> = done.iter().flat_map(|m| m.losses.iter().cloned()).collect();
    let file = root.join(Game::Halo3.dir()).join("losses.txt");
    let levels: Vec<String> = done.iter().map(|m| m.stem.clone()).collect();
    let text = h3_store_losses::merge_file(hostfs::read_to_string(&file).ok().as_deref(), &levels, &losses);
    let written = hostfs::create_dir_all(root.join(Game::Halo3.dir())).and_then(|()| hostfs::write(&file, text));
    if let Err(e) = written {
        say(format!("{}: not written: {e}", file.display()));
    }
    if !verbose || losses.is_empty() {
        return;
    }
    for line in h3_store_losses::summary(&losses) {
        say(line);
    }
    for line in h3_store_losses::full(&losses) {
        say(line);
    }
}

/// Every `bitm` of the map: read from the map on this thread
/// (`h3_assets::store::read_bitmap`), converted on up to one worker per core
/// (`ReadBitmap::convert`), put in tag order. One met
/// in an earlier import of this disc is put from the bitmap memo
/// (`receipts`, keyed by [`bitmap_fingerprint`] under `disc`).
#[allow(clippy::too_many_arguments)]
fn bitmaps<R: std::io::Read + std::io::Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut h3_map::resource::MapSet<R>,
    report: &mut MapReport,
    memo: &mut BTreeMap<String, Option<String>>,
    receipts: &mut Memo,
    disc: Option<&[u8; 32]>,
    variants: &mut BTreeMap<TagKey, String>,
) -> Result<()> {
    let play = set.main.play().context("the map's play tag")?;
    let zone = set.main.zone().context("the map's zone tag")?;
    let ids = set.main.tags_of_group(h3_map::FourCc::new("bitm").expect("fourcc"));
    // What reads each array: a map with no such reader still imports.
    let readers = h3_convert::textures::array_readers(set).unwrap_or_else(|e| {
        report.errors.push((bitmap_key("arrays"), format!("finding the arrays' readers: {e}")));
        Default::default()
    });
    // Each bitmap's fate is settled before any is put: no name repeats in a
    // map, and a receipt serves only its own fingerprint.
    let plan: Vec<Planned> = ids
        .into_iter()
        .map(|id| {
            let name = set.main.tag_name(id).unwrap_or("?").to_owned();
            // A shared default bitmap met again in this import is the same
            // tag in the same shared map: counted as reused, not decoded.
            let shared_default = name.to_ascii_lowercase().starts_with(DEFAULT_BITMAPS);
            let met = if shared_default { memo.get(&name).cloned() } else { None };
            // A bitmap an earlier import of this disc converted is put from
            // its receipt, not decoded (h3_store_memo).
            let fp = disc.map(|d| bitmap_fingerprint(d, &source.stem, &name));
            let served = fp.is_some_and(|fp| receipts.serves(&fp).is_some());
            Planned { id, name, shared_default, met, fp, served }
        })
        .collect();
    // The map is read on this thread, in tag order, so the pages kept
    // between images are those of a serial run; workers untile and convert
    // ([`h3_assets::store::ReadBitmap::convert`]); this thread puts each
    // in tag order, so the store's choices are those of a serial run.
    let set = RefCell::new(set);
    let pages = RefCell::new(Pages::default());
    let read = |id| {
        let (mut set, mut pages) = (set.borrow_mut(), pages.borrow_mut());
        catch_unwind(AssertUnwindSafe(|| h3_assets::store::read_bitmap(&mut **set, &play, &zone, &mut pages, id)))
    };
    let convert = |read: std::thread::Result<h3_assets::Result<ReadBitmap>>| {
        read.and_then(|r| catch_unwind(AssertUnwindSafe(|| r.and_then(ReadBitmap::convert))))
    };
    let reads = plan.into_iter().map(|p| {
        let read = (p.met.is_none() && !p.served).then(|| read(p.id));
        (p, read)
    });
    let mut sink = StoreSink { store, source, variants };
    let Ok(()) = h1_import::workers::ordered(
        reads,
        usize::MAX,
        |(p, read)| (p, read.map(convert)),
        |(p, converted)| {
            if let Some(met) = p.met {
                match met {
                    None => report.bitmaps.reused += 1,
                    Some(why) => report.bitmaps_left.push((bitmap_key(&p.name), why)),
                }
                return Ok::<_, std::convert::Infallible>(());
            }
            if p.served
                && let Some(fp) = p.fp
                && let Some(receipt) = receipts.serves(&fp)
                && let Ok(Some((outcome, again))) = receipt.reuse(&mut sink, &bitmap_key(&p.name))
            {
                if p.shared_default && matches!(outcome, Outcome::New | Outcome::Reused { variant: None }) {
                    memo.insert(p.name.clone(), None);
                }
                report.bitmaps.add(&outcome);
                if let Some(again) = again {
                    receipts.extend(vec![(fp, again)]);
                }
                return Ok(());
            }
            // Not read ahead (its receipt was expected to serve): read and
            // convert it here.
            let converted = converted.unwrap_or_else(|| convert(read(p.id)));
            let mut recorded = Recorded { inner: &mut sink, receipts: Vec::new() };
            let done = converted.and_then(|c| catch_unwind(AssertUnwindSafe(|| {
                let c = c?;
                let outcome = recorded.put(&c.built)?;
                Ok::<_, h3_assets::Error>(h3_assets::store::Stored { key: c.built.tag.key.clone(), outcome, images: c.images })
            })));
            let put = std::mem::take(&mut recorded.receipts);
            let name = p.name;
            match done {
                Ok(Ok(stored)) => {
                    if p.shared_default && matches!(stored.outcome, Outcome::New | Outcome::Reused { variant: None }) {
                        memo.insert(name.clone(), None);
                    }
                    // One tag put, under the bitmap's key: its receipt.
                    if let Some(fp) = p.fp
                        && stored.outcome != Outcome::DiscWins
                        && put.len() == 1
                        && put[0].key == stored.key
                        && receipts.has_room(0)
                    {
                        receipts.extend(put.into_iter().map(|r| (fp, r)).collect());
                    }
                    report.bitmaps.add(&stored.outcome)
                }
                Ok(Err(h3_assets::Error::H3(h3_map::Error::NoData(why)))) => {
                    let why = format!("no pixels in the map ({why})");
                    if p.shared_default {
                        memo.insert(name.clone(), Some(why.clone()));
                    }
                    report.bitmaps_left.push((bitmap_key(&name), why))
                }
                Ok(Err(e @ h3_assets::Error::Array(_))) => {
                    let reader = readers.get(&name.to_ascii_lowercase()).copied().unwrap_or("no reader: no output of the import draws it");
                    report.bitmaps_left.push((bitmap_key(&name), format!("{e}; {reader}")));
                }
                Ok(Err(e)) => report.errors.push((bitmap_key(&name), e.to_string())),
                Err(_) => report.errors.push((bitmap_key(&name), "the conversion panicked".into())),
            }
            Ok(())
        },
    );
    Ok(())
}

/// A bitmap of [`bitmaps`] and what is known of it before it is read.
struct Planned {
    id: h3_map::TagId,
    name: String,
    shared_default: bool,
    /// A shared default bitmap met earlier in the import: `None` put,
    /// `Some` why it was not.
    met: Option<Option<String>>,
    fp: Option<h1_store::InputsHash>,
    /// The bitmap memo has its receipt.
    served: bool,
}

/// A [`Sink`] that keeps a [`Receipt`] of each tag it puts through `inner`.
struct Recorded<'s, 'a> {
    inner: &'s mut StoreSink<'a>,
    receipts: Vec<Receipt>,
}

impl Sink for Recorded<'_, '_> {
    fn put(&mut self, built: &Built) -> h3_assets::Result<Outcome> {
        let encoded = tags::repo::format::encode(&built.tag);
        self.receipts.push(Receipt::converted(built.tag.key.clone(), &encoded, 0, 0, Vec::new()));
        self.inner.put(built)
    }
}

/// A bitmap's fingerprint in the bitmap memo: the disc's identity
/// ([`disc_identity`]), the map and the tag path, under the bitmaps' own
/// output version. Every input of its conversion (its tag, its pixels in
/// the map, the shared maps or another map of the disc) is on that disc.
fn bitmap_fingerprint(disc: &[u8; 32], stem: &str, name: &str) -> h1_store::InputsHash {
    h1_store::Inputs::new(h3_assets::bitmaps::OUTPUT_VERSION)
        .source(disc)
        .source(stem.as_bytes())
        .source(name.as_bytes())
        .finish()
}

/// The disc's identity for the bitmap memo: the image's and each loose
/// map's path, size and modification time. `None` for a disc that is no
/// file (the browser's), or one whose times do not read: no bitmap is then
/// put from a receipt.
fn disc_identity(r: &Request) -> Option<[u8; 32]> {
    let mut h = Sha256::new();
    h.update(b"h3 disc\0");
    for path in std::iter::once(r.iso.path()?).chain(r.loose.iter().map(PathBuf::as_path)) {
        let meta = hostfs::metadata(path).ok()?;
        let modified = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
        h.update(path.to_string_lossy().as_bytes());
        h.update([0u8]);
        h.update(meta.len().to_le_bytes());
        h.update(modified.as_nanos().to_le_bytes());
    }
    Some(h.finalize().into())
}

/// Export the audio library independently of the scenario. Loop tracks
/// populate the same set of sound keys as standalone sounds. Only the
/// references followed at build time allocate rows in a map's gestalt.
fn sounds<R: std::io::Read + std::io::Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut h3_map::resource::MapSet<R>,
    report: &mut MapReport,
    variants: &mut BTreeMap<TagKey, String>,
    memo: &mut Memo,
) {
    use h3_assets::sounds::{LoopSource, SoundSource, environment_to_store, key_or_prefixed};
    use std::collections::HashMap;

    // A malformed tag must not take down a worker or stop the rest of the map.
    fn attempt<T>(work: impl FnOnce() -> h3_assets::Result<T>) -> h3_assets::Result<T> {
        catch_unwind(AssertUnwindSafe(work))
            .map_err(|_| h3_assets::Error::Invalid("the conversion panicked".into()))?
    }

    enum Job<T> {
        Sound(T),
        Loop(h3_assets::Result<LoopSource>),
    }
    impl<T> Job<T> {
        fn map<U>(self, f: impl FnOnce(T) -> U) -> Job<U> {
            match self {
                Self::Sound(s) => Job::Sound(f(s)),
                Self::Loop(l) => Job::Loop(l),
            }
        }
    }

    let lsnd = h3_map::FourCc::new("lsnd").expect("fourcc");
    let snde = h3_map::FourCc::new("snde").expect("fourcc");
    let snd = h3_map::FourCc::new("snd!").expect("fourcc");
    let step = &mut report.sounds;
    let (play, zone) = match (set.main.play(), set.main.zone()) {
        (Ok(p), Ok(z)) => (p, z),
        (Err(e), _) | (_, Err(e)) => {
            report.errors.push((key_or_prefixed(FourCC(*b"zone"), &source.stem), e.to_string()));
            return;
        }
    };
    let mut pages = Pages::default();
    let mut sink = StoreSink { store, source, variants };
    let mut ctx = Ctx { sink: &mut sink, set, play: &play, zone: &zone, pages: &mut pages };
    for id in ctx.set.main.tags_of_group(snde) {
        let name = ctx.set.main.tag_name(id).unwrap_or("?").to_owned();
        match environment_to_store(&mut ctx, id) {
            Ok((k, o)) => {
                step.environments.add(&o);
                step.stored.insert(k);
            }
            Err(e) => report.errors.push((key_or_prefixed(FourCC(*b"snde"), &name), e.to_string())),
        }
    }
    let gestalt = match h3_map::sound::Gestalt::read(&mut ctx.set.main) {
        Ok(g) => g,
        Err(e) => {
            report.errors.push((key_or_prefixed(FourCC(*b"ugh!"), &source.stem), e.to_string()));
            return;
        }
    };
    // Plan only metadata. Every track or detail precedes its first loop,
    // then the remaining sounds follow in tag order. A failed sound is
    // scheduled just once, even if several loops share it.
    let ids = set.main.tags_of_group(snd);
    let mut by_name = HashMap::new();
    for &id in &ids {
        if let Some(name) = set.main.tag_name(id) {
            by_name.entry(name.to_owned()).or_insert(id);
        }
    }
    let mut plan = Vec::new();
    let mut scheduled = BTreeSet::new();
    let sound_key = |name: &str| key_or_prefixed(FourCC(*b"snd!"), name);
    for id in set.main.tags_of_group(lsnd) {
        let key = key_or_prefixed(FourCC(*b"lsnd"), set.main.tag_name(id).unwrap_or("?"));
        let src = attempt(|| {
            let src = LoopSource::read(&mut set.main, id)?;
            for name in src.sound_names() {
                let id = by_name.get(name).copied().ok_or(h3_map::Error::TagNotFound)?;
                let key = sound_key(name);
                if scheduled.insert(key.clone()) {
                    plan.push((key, Job::Sound(id)));
                }
            }
            Ok(src)
        });
        plan.push((key, Job::Loop(src)));
    }
    for id in ids {
        let key = sound_key(set.main.tag_name(id).unwrap_or("?"));
        if scheduled.insert(key.clone()) {
            plan.push((key, Job::Sound(id)));
        }
    }

    // The iterator owns access to the map and its page cache. Only the
    // jobs in flight carry samples: one worker per core, up to
    // [`SOUNDS_AHEAD`] read ahead so a long sound at the head of the queue
    // leaves the other workers busy. No worker ever writes the store.
    let reads = plan.into_iter().map(|(key, job)| {
        let read = job.map(|id| attempt(|| SoundSource::read(set, &zone, &play, &gestalt, id)));
        (key, read)
    });
    enum Conversion {
        Prepared(h3_assets::sounds::PreparedSound),
        Cached(SoundSource),
    }
    let mut additions = Vec::new();
    h1_import::workers::ordered_ahead(
        reads,
        usize::MAX,
        SOUNDS_AHEAD,
        |(key, job)| {
            let converted = job.map(|read| read.and_then(|s| attempt(|| {
                // The sounds' own output version, not CONVERTER: the memo
                // outlives a converter change that leaves sounds alone.
                let hash = s.fingerprint(h3_assets::sounds::OUTPUT_VERSION);
                let result = if memo.serves(&hash).is_some() {
                    Conversion::Cached(s)
                } else {
                    Conversion::Prepared(s.convert()?)
                };
                Ok((hash, result))
            })));
            (key, converted)
        },
        |(key, job)| {
            match job {
                Job::Sound(result) => {
                    let written = result.and_then(|(hash, work)| attempt(|| {
                        let prepared = match work {
                            Conversion::Cached(s) => {
                                if let Some(receipt) = memo.serves(&hash)
                                    && let Some((outcome, again)) = receipt.reuse(&mut sink, &key)?
                                {
                                    step.record(key.clone(), &outcome, receipt);
                                    if let Some(again) = again {
                                        additions.push((hash, again));
                                    }
                                    return Ok(());
                                }
                                // The store no longer holds this output.
                                s.convert()?
                            }
                            Conversion::Prepared(p) => p,
                        };
                        let encoded = prepared.encoded();
                        let sound = prepared.store(&mut sink)?;
                        let receipt = Receipt::converted(
                            sound.key.clone(),
                            &encoded,
                            sound.report.bytes(),
                            sound.report.longest_ms(),
                            sound.report.notes,
                        );
                        step.record(sound.key, &sound.outcome, &receipt);
                        if sound.outcome != Outcome::DiscWins && memo.has_room(additions.len()) {
                            additions.push((hash, receipt));
                        }
                        Ok(())
                    }));
                    match written {
                        Ok(()) => {}
                        Err(h3_assets::Error::EmptySound(why)) => step.notes.push(format!("{key}: {why}")),
                        Err(e) => report.errors.push((key, e.to_string())),
                    }
                }
                Job::Loop(src) => {
                    let kept = |name: &str| step.stored.contains(&sound_key(name));
                    match src.and_then(|l| attempt(|| l.store(&mut sink, &kept))) {
                        Ok(out) => {
                            for why in out.lost {
                                step.notes.push(format!("{key}: {why}"));
                            }
                            if let (Some(k), Some(o)) = (out.key, out.outcome) {
                                step.looping.add(&o);
                                step.stored.insert(k);
                            }
                        }
                        Err(e) => report.errors.push((key, e.to_string())),
                    }
                }
            }
            Ok::<_, std::convert::Infallible>(())
        },
    ).expect("the sound writer records individual errors");
    memo.extend(additions);
}

fn bitmap_key(name: &str) -> TagKey {
    h3_assets::store::key(FourCC(*b"bitm"), name)
        .unwrap_or_else(|_| TagKey::new(FourCC(*b"bitm"), format!("{}{name}", Game::Halo3.prefix())))
}

/// Only the two blend modes `h3_convert::particles::blend_code` emits.
/// The stored stem's block addresses are offsets into its own packed data.
/// We need only the binding ranges. The particle converter supplies the
/// stem datum from its own reference table when it writes a particle.
pub fn halo2_particle_shaders(repo: &TagRepo) -> Result<Vec<h1_objects::particles::ParticleShader>> {
    use h1_objects::particles::{ParticleShader, particle_stem};
    use tags::shader::{Metadata, ShaderTemplate};

    [0, 3].into_iter().map(|blend| {
        let key = TagKey::new(FourCC(*b"stem"), particle_stem(blend).0);
        let bytes = repo.file(&key)?.ok_or_else(|| anyhow!("missing {key}: run h2 tags extract"))?;
        let (tag, data) = tags::repo::format::decode_with_data(&bytes).with_context(|| key.to_string())?;
        if tag.key != key {
            return Err(anyhow!("{key} holds {}", tag.key));
        }
        let data = data.ok_or_else(|| anyhow!("{key} is an alias"))?;
        let meta = Metadata::new(0, data.to_vec());
        let shader = ShaderTemplate::decode(&meta, 0).with_context(|| key.to_string())?;
        let template = shader.compiled().with_context(|| key.to_string())?;
        template.validate().with_context(|| key.to_string())?;
        Ok(ParticleShader::from_template(key.path, map::TagId::NULL, template.clone()))
    }).collect()
}

/// BSP `n` of the map as the import writes it, before its global materials
/// are named ([`structure::Converted::to_store`]): `sounds` says which sound
/// tags are in the store, as a palette element whose tag is not is left out.
pub fn convert_structure(
    set: &mut h3_map::resource::MapSet<SourceReader>,
    n: usize,
    fogged: bool,
    campaign: Option<&Campaign>,
    sounds: impl Fn(&TagKey) -> bool,
) -> h3_convert::Result<structure::Converted> {
    let prefix = Game::Halo3.prefix();
    let mut c = structure::convert(set, n, prefix)?;
    let alone = campaign.filter(|plan| plan.opening.members.len() == 1);
    if let Some(plan) = alone && n == 0 {
        c = structure::zone::compose_members(&mut set.main, &plan.mission, plan.opening.zone_index, prefix, vec![c])?.structure;
    }
    c.fogged = fogged;
    c.acoustics = c.acoustics.keeping(sounds);
    if let Some(plan) = alone && plan.opening.members[0].bsp_index == n {
        apply_zone_skies(&plan.mission, plan.opening.zone_index, route_bsp_mask(plan), &mut c)?;
    }
    Ok(c)
}

/// Every structure BSP of the map: the `sbsp` and its `ltmp`, its clusters
/// naming the authored fog when `fogged` ([`structure::Converted::fogged`]).
/// Returns each BSP as the scenario names it, in the scenario's order
/// (`None` for one that did not convert or put), and the material keys
/// they name.
#[allow(clippy::too_many_arguments)]
fn structures(
    store: &mut Store,
    source: &Source,
    maps: Maps,
    set: &mut h3_map::resource::MapSet<SourceReader>,
    globals: &[String],
    fogged: bool,
    report: &mut MapReport,
    variants: &mut BTreeMap<TagKey, String>,
    data: &std::path::Path,
    campaign: Option<&Campaign>,
    members: &mut Members,
) -> (Vec<Option<BspRef>>, BTreeSet<TagKey>) {
    let prefix = Game::Halo3.prefix();
    let output = source_pack_stem(&source.stem, campaign.is_some_and(Campaign::composed));
    let mut refs = Vec::new();
    let mut materials = BTreeSet::new();
    let names = match structure::bsp_names(set) {
        Ok(n) => n,
        Err(e) => {
            let key = structure::key(prefix, FourCC(*b"sbsp"), &source.stem);
            report.errors.push((key, e.to_string()));
            return (refs, materials);
        }
    };
    type Reader = h3_map::resource::MapSet<SourceReader>;
    type Prepared = std::result::Result<(structure::Converted, Vec<Built>), String>;
    // Freeze the successful sound keys before the writer appends acoustic notes.
    let stored = report.sounds.stored.clone();
    let prepare = |set: &mut Reader, n: usize| -> Prepared {
        catch_unwind(AssertUnwindSafe(|| {
            let mut c = convert_structure(set, n, fogged, campaign, |k| stored.contains(k))?;
            let pair = c.to_store(globals)?;
            // The next zone may reuse this BSP with a different camera PVS.
            c.visibility.skies.clear();
            Ok::<_, h3_convert::Error>((c, pair))
        }))
        .map_err(|_| "the conversion panicked".to_string())?
        .map_err(|e| e.to_string())
    };
    let mut write = |set: &mut Reader, n: usize, built: Prepared| {
        let key = structure::key(prefix, FourCC(*b"sbsp"), &names[n]);
        let (c, pair) = match built {
            Ok(done) => done,
            Err(why) => {
                members.insert(n, Err(format!("{key}: {why}")));
                report.errors.push((key, why));
                refs.push(None);
                return;
            }
        };
        let put = put_structure(&mut |b: &Built| store.put_built(source, CONVERTER, b), &pair, report, variants);
        for why in &c.acoustics.lost {
            report.sounds.notes.push(format!("{key}: {why}"));
        }
        for (why, pieces) in &c.left_out {
            report.structure_losses.push(format!("{key}: {why} ({pieces} piece(s))"));
        }
        let ic = c.instance_clusters;
        report.structure_notes.push(format!(
            "{key}: instances over clusters: {} split over several, {} triangle(s) in more than one ({} extra copies), {} triangle(s) fell back",
            ic.split, ic.shared, ic.copies, ic.fallback
        ));
        // The scenario's decals on this BSP (docs/games/h3/decals.md).
        for (why, n) in &c.decals.losses {
            report.structure_losses.push(format!("{key}: decal {why} ({n} decal(s))"));
        }
        // Its plants (docs/games/h3/plants.md).
        for (why, n) in &c.plants.losses {
            report.structure_losses.push(format!("{key}: plants: {why} ({n} plant(s))"));
        }
        if c.plants.listed > 0 {
            report.structure_notes.push(format!(
                "{key}: plants: {} of {} in the decorator cache, {} in the structure's geometry ({} triangle(s))",
                c.plants.cached(), c.plants.listed, c.plants.baked, c.plants.triangles
            ));
        }
        report.structure_notes.extend(c.plants.notes.iter().map(|why| format!("{key}: plants: {why}")));
        if let Err(e) = water_pack(data, &output, n, &c, set, report) {
            report.errors.push((key, format!("water pack: {e}")));
        }
        materials.extend(h3_store_level::material_keys(&c));
        refs.push(put.is_ok().then(|| h3_store_level::bsp_ref(&c)));
        if campaign.is_some_and(|plan| plan.direct_opening() && n == 0)
            && let Err(e) = water_pack(data, &source.stem, n, &c, set, report)
        {
            report.errors.push((c.sbsp.clone(), format!("opening water pack: {e}")));
        }
        // A BSP whose tags did not store keeps its cause for the opening
        // ([`opening_member`]).
        match put {
            Err(why) => {
                members.insert(n, Err(why));
            }
            Ok(()) if campaign.is_some_and(|plan| plan.keeps(n)) => {
                members.insert(n, Ok(c));
            }
            Ok(()) => {}
        }
    };
    if names.len() == 1 {
        // Most multiplayer maps have just one BSP. Keep their warm reader.
        let built = prepare(set, 0);
        write(set, 0, built);
    } else {
        // Independent cursors, shared resource index. Only this thread owns
        // the store, water files, report and selection of active structures.
        let open = worker_reader(maps, &source.stem, set);
        let Ok(()) = h1_import::workers::ordered_init(
            0..names.len(),
            MAX_WORKERS,
            open,
            |reader, n| {
                let built = match reader {
                    Ok(set) => prepare(set, n),
                    Err(why) => Err(why.clone()),
                };
                (n, built)
            },
            |(n, built)| {
                write(set, n, built);
                Ok::<_, std::convert::Infallible>(())
            },
        );
    }
    (refs, materials)
}

/// Puts a structure's `sbsp` and `ltmp`, and a wide level's `wgeo`,
/// through `put` (the store's
/// `put_built`). Each tag that does not store is a named error; `Err`
/// names them all with the store's error (its file and the OS error), so
/// a later step that needs the BSP says why it is missing.
fn put_structure(
    put: &mut dyn FnMut(&Built) -> h1_store::Result<Outcome>,
    pair: &[Built],
    report: &mut MapReport,
    variants: &mut BTreeMap<TagKey, String>,
) -> std::result::Result<(), String> {
    let mut failed = Vec::new();
    for b in pair {
        match put(b) {
            Ok(o) => {
                report.bsps.add(&o);
                h3_store_level::note_variant(variants, &b.tag.key, &o);
            }
            Err(e) => {
                failed.push(format!("{}: {e}", b.tag.key));
                report.errors.push((b.tag.key.clone(), e.to_string()));
            }
        }
    }
    if failed.is_empty() { Ok(()) } else { Err(failed.join("; ")) }
}

/// BSP `n`'s water (`c.water`) as its water pack, written to
/// `<data>/materials/<stem>-bsp<N>/water.h2wp`, where the game's native
/// world finds it by its structure checksum
/// (docs/engine/native-render/water.md, "The water pack"); a BSP with
/// none removes the one an earlier import wrote. A look that does not
/// read, or a pack that does not write, is a named error under the
/// `sbsp` key; the import goes on.
fn water_pack<R: std::io::Read + std::io::Seek>(
    data: &std::path::Path,
    stem: &str,
    n: usize,
    c: &structure::Converted,
    set: &mut h3_map::resource::MapSet<R>,
    report: &mut MapReport,
) -> Result<()> {
    let path = level_packs::water_pack::path_for(data, stem, n as u16);
    if c.water.is_empty() {
        if path.fs_is_file() {
            hostfs::remove_file(&path)?;
        }
        return Ok(());
    }
    let key = c.sbsp.clone();
    let (pack, losses) = h3_convert::water::pack(&mut set.main, c.checksum, &c.water);
    for why in losses {
        report.errors.push((key.clone(), format!("water: {why}")));
    }
    match pack.write(&path) {
        Ok(()) => report.lightmaps.push(format!(
            "{key}: water pack {} ({} looks, {} surfaces, {} triangles)",
            path.display(),
            pack.looks.len(),
            pack.surfaces.len(),
            pack.surfaces.iter().map(|s| s.triangles.len()).sum::<usize>()
        )),
        Err(e) => return Err(anyhow!("water pack {}: {e}", path.display())),
    }
    Ok(())
}

fn write_bundle(
    data: &Path,
    stem: &str,
    n: u16,
    bundle: &level_packs::lightmap_bundle::Bundle,
) -> std::result::Result<PathBuf, String> {
    let path = level_packs::lightmap_bundle::path_for(data, stem, n, &bundle.manifest.state_hash);
    bundle.write(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    // Remove superseded bundles so a lookup by checksum cannot pick stale lighting.
    for old in level_packs::lightmap_bundle::Bundle::superseded(&path).map_err(|e| format!("{}: {e}", path.display()))? {
        hostfs::remove_file(&old).map_err(|e| format!("{}: superseded, not removed: {e}", old.display()))?;
    }
    Ok(path)
}

/// Every structure BSP's lighting as a Halo 3 lightmap bundle, written to
/// `<data>/lightmaps/<stem>-bsp<N>/<state hash>.h2lm`, where the game's
/// native world finds it by its structure checksum
/// (docs/games/h3/lighting.md, "The bundle"). A BSP whose lighting does
/// not convert is a named error under its `ltmp` key; the import goes on.
/// Returns each BSP's structure checksum, `Err` for one whose bundle did
/// not write: its `ltmp` key, the bundle's path and the error.
fn lightmaps<R: std::io::Read + std::io::Seek>(
    data: &std::path::Path,
    stem: &str,
    set: &mut h3_map::resource::MapSet<R>,
    bsps: usize,
    report: &mut MapReport,
) -> Vec<std::result::Result<u32, String>> {
    let prefix = Game::Halo3.prefix();
    let names = structure::bsp_names(set).unwrap_or_default();
    let mut checksums = Vec::with_capacity(bsps);
    for n in 0..bsps {
        let name = names.get(n).cloned().unwrap_or_else(|| format!("bsp{n}"));
        let key = structure::key(prefix, FourCC(*b"ltmp"), &name);
        let written = catch_unwind(AssertUnwindSafe(|| {
            let l = h3_convert::lighting::convert(set, n, stem).map_err(|e| e.to_string())?;
            let path = write_bundle(data, stem, n as u16, &l.bundle)?;
            // Every instance lit per vertex has its stream (the conversion
            // fails on one it cannot decode); one with none would draw
            // with the bundle's mean light.
            let streams = l.bundle.streams.len();
            let missing = l.per_vertex.len().saturating_sub(streams);
            // The live sun, the Sun Glare and the clouds take the sky's
            // sun; a level whose sky names none has none, said here.
            let sun = match (&l.bundle.manifest.sky_sun, &l.no_sky_sun) {
                (Some(s), _) => format!("the sun of sky {} towards {:?}", s.sky, s.direction),
                (None, why) => format!("no sky sun ({}): no live sun", why.as_deref().unwrap_or("not read")),
            };
            Ok::<_, String>((path, streams, missing, l.unlit_instances.len(), l.bundle.manifest.structure_checksum, sun))
        }))
        .unwrap_or_else(|_| Err("the lighting conversion panicked".into()));
        let checksum = match written {
            Ok((path, streams, missing, unlit, checksum, sun)) => {
                report.lightmaps.push(format!(
                    "{key}: lightmap bundle {} ({streams} instances lit per vertex from their SH streams, {missing} instances lit per vertex are drawn with the bundle's mean light, {unlit} unlit; {sun})",
                    path.display()
                ));
                checksum
            }
            Err(why) => {
                let why = format!("lightmap bundle: {why}");
                checksums.push(Err(format!("{key}: {why}")));
                report.errors.push((key, why));
                continue;
            }
        };
        checksums.push(Ok(checksum));
    }
    checksums
}

/// The maps each structure BSP's native materials read, and those of the
/// level's object materials (`objects`, render method paths), as the BSP's
/// texture pack, `<data>/materials/<stem>-bsp<N>/`: beside the map, not in
/// it (docs/games/h3/materials.md, "The texture pack"), through `files`
/// ([`PackFiles`]: each map's pixels stored once, in the store's raw files).
/// `checksums` are [`lightmaps`]'; a BSP with none has no pack and keeps
/// its bundle's error. A pack that does not write, and each map it leaves
/// out, is a named error under the BSP's `ltmp` key. Returns per BSP the
/// checksum its bundle and pack carry, or why one did not write.
fn texture_packs<R: std::io::Read + std::io::Seek>(
    data: &std::path::Path,
    stem: &str,
    set: &mut h3_map::resource::MapSet<R>,
    checksums: &[std::result::Result<u32, String>],
    objects: &[String],
    files: &PackFiles,
    report: &mut MapReport,
) -> BTreeMap<usize, std::result::Result<u32, String>> {
    let mut packed_checksums = BTreeMap::new();
    let prefix = Game::Halo3.prefix();
    let names = structure::bsp_names(set).unwrap_or_default();
    let mut packs = h3_convert::textures::BspPacks::new(set);
    for (n, checksum) in checksums.iter().enumerate() {
        let checksum = match checksum {
            Ok(c) => *c,
            Err(why) => {
                packed_checksums.insert(n, Err(why.clone()));
                continue;
            }
        };
        let name = names.get(n).cloned().unwrap_or_else(|| format!("bsp{n}"));
        let key = structure::key(prefix, FourCC(*b"ltmp"), &name);
        let packed = catch_unwind(AssertUnwindSafe(|| {
            let p = packs.build(n, checksum, objects).map_err(|e| e.to_string())?;
            let path = level_packs::texture_pack::path_for(data, stem, n as u16);
            let how = files.write(&p.pack, &path)?;
            Ok::<_, String>((path, how, p.maps.len(), p.losses.clone()))
        }))
        .unwrap_or_else(|_| Err("the texture pack panicked".into()));
        match packed {
            Ok((path, how, maps, losses)) => {
                packed_checksums.insert(n, Ok(checksum));
                let mib = |b: u64| b as f64 / f64::from(1 << 20);
                report.lightmaps.push(format!(
                    "{key}: texture pack {} ({} maps, {:.1} MiB, {:.1} MiB of it new in the store)",
                    path.display(),
                    maps,
                    mib(how.bytes),
                    mib(how.new)
                ));
                for why in losses {
                    // A by-design difference (an image no map of the disc
                    // holds pixels for) is a loss in `losses.txt`, not an
                    // error.
                    if h3_store_losses::is_by_design(&why) {
                        report.structure_losses.push(format!("{key}: texture pack: {why}"));
                    } else {
                        report.errors.push((key.clone(), format!("texture pack: {why}")));
                    }
                }
            }
            Err(why) => {
                let why = format!("texture pack: {why}");
                packed_checksums.insert(n, Err(format!("{key}: {why}")));
                report.errors.push((key, why));
            }
        }
    }
    packed_checksums
}

#[cfg(test)]
#[path = "h3_store_import_tests.rs"]
mod tests;

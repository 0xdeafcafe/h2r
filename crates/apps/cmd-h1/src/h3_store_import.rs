//! `h2 import halo3` into the tag store: Halo 3's bitmaps, ambient sounds,
//! structure BSPs and level of a map set, under `halo3\` (docs/games/h3/import.md, "Import CLI";
//! docs/games/h1/asset-store.md, "One store, several games").
//!
//! It sits beside `h2 import halo1` ([`crate::h1_store_import`]) and uses the
//! same [`h1_store::Store`], opened for [`Game::Halo3`]: its files are in
//! `<store>/halo3/`, its keys carry the `halo3\` prefix. Per map of the
//! request (default every multiplayer map of the disc, [`disc_maps`]), the
//! import opens the map and the shared maps
//! its `play` tag names, and the disc's other maps as donors for blank bitmap rows ([`h3_map::disc::open_set_with_donors`]) and runs four steps:
//!
//! | Step | Entry | Puts |
//! |---|---|---|
//! | bitmaps | `h3_assets::store::to_store`, each `bitm` of the map | `halo3\<path>.bitm` |
//! | sounds | `h3_assets::sounds::looping_to_store` and `environment_to_store`, each background sound, inside cluster sound and sound environment the structure BSPs' acoustics palettes name, and each looping sound the scenario's sound scenery attach | `halo3\<path>.lsnd`, the `.snd!` it names, `halo3\<path>.snde` |
//! | structure | `h3_convert::structure::convert` and `to_store`, each structure BSP | `halo3\<bsp path>.sbsp` and `.ltmp` |
//! | lightmaps | [`lightmaps`]: each structure BSP's lighting through `h3_convert::lighting::convert`; run for every map after the tags, on up to [`MAX_WORKERS`] threads ([`finish_deferred`]) | `<data>/lightmaps/<stem>-bsp<N>/<state hash>.h2lm` |
//! | level | [`crate::h3_store_level::level`]: the placed objects, the Spartan's models and graphs (`h3_convert::characters::convert_spartan`), the Halo 3 weapons and equipment of the `halo3` sandbox rows (`h3_convert::arsenal`), its vehicles (`h3_convert::vehicles`, each written over Halo 2's of its kind), the native Halo 3 shaders (the structure's and the object models') and the placeholder shaders, `h3_convert::scenario::convert`, the entry | `halo3\<path>.weap`, `.eqip`, `.proj`, `.jpt!`, `.vehi` and their models, `halo3\<rm path>@<chart>.rmsh`, `halo3\<rm path>.shad`, `halo3\<scenario path>.scnr`, `halo3/levels/<stem>.toml` (with the level's names, descriptions and teams per game type, [`crate::h3_store_info`]), `halo3/levels/<stem>/clouds.yaml` (the level content's `[clouds]`), `halo3/levels/<stem>/preview.jpg` (the disc's picture), `halo3\level_pictures\<stem>.bitm` (the same picture, the one the built map carries) |
//! | water packs | [`water_pack`]: each structure BSP's cluster and instance water surfaces and their looks through `h3_convert::water::pack` | `<data>/materials/<stem>-bsp<N>/water.h2wp` |
//! | texture packs | [`texture_packs`], in the same parallel step: each structure BSP's native materials' maps and the level's object materials' through `h3_convert::textures::pack` | `<data>/materials/<stem>-bsp<N>/textures.h2tp` |
//!
//! A tag that does not convert (a format Halo 2 has no form for, a BSP the
//! writer refuses) is a named error recorded under its key and the map's
//! stem, as for Halo 1 (`h2 h1 store errors` reads them); the other tags
//! import. A bitmap that is no Halo 2 `bitm` by design is left out and named
//! in the printed report, not recorded: one whose zone row is blank and that
//! no map of the disc holds with pixels (every map of the disc is a donor,
//! [`h3_map::disc::open_set_with_donors`]; docs/games/h3/bitmaps.md, "Empty
//! resource rows"), and an array, with the output that reads it or "no
//! reader" (`h3_convert::textures::array_readers`; bitmaps.md, "Arrays"). A
//! debug or default bitmap with no pixels anywhere (`rasterizer\invalid`,
//! `shaders\default_bitmaps`) is in `import.log` and on the console with
//! `--verbose` only ([`crate::h3_store_console::is_unused_debug_bitmap`]).
//!
//! A background sound or sound environment that does not store is left out of the palettes, its clusters naming none
//! (`h3_convert::acoustics::Acoustics::keeping`), so the level still enters;
//! what a sound loses on the way (a detail flag, a mix-down) is printed, not
//! recorded, since the level reaches those tags. So is each placement or field the scenario
//! conversion leaves out, under its Halo 3 tag's key (docs/games/h3/scenario.md).

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::BufReader;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use cli_help::Help;
use h1_store::key::Game;
use h1_store::{Built, LevelKind, Outcome, Source, SourceKind, Store};
use h3_assets::store::{Ctx, Sink};
use h3_convert::scenario::BspRef;
use h3_convert::structure;
use h3_map::bitmap::Pages;
use h3_map::disc;
use map::FourCC;
use sha2::{Digest, Sha256};
use tags::repo::TagKey;

use crate::h3_store_console::{Console, Timings};
use crate::h3_store_glyphs::WeaponGlyphs;
use crate::h3_store_level::{self, LevelInputs, LevelStep};
use crate::h3_store_losses::{self, Loss};

/// Raised when this import's output changes for the same source. Part of
/// every inputs hash and of the converter version the store records.
pub const CONVERTER: u32 = 142;

/// The maps imported when none is asked for: every `maps/*.map` of the disc
/// whose header says multiplayer (`h3_map::disc::multiplayer_maps`; the
/// retail disc has eleven), sorted by stem.
pub fn disc_maps(iso: &Path) -> Result<Vec<String>> {
    let image = File::open(iso).map(BufReader::new).with_context(|| format!("opening {}", iso.display()))?;
    let maps = disc::multiplayer_maps(image).map_err(|e| anyhow!("{}: listing the maps: {e}", iso.display()))?;
    if maps.is_empty() {
        return Err(anyhow!("{}: no multiplayer map in maps/", iso.display()));
    }
    Ok(maps)
}

static HELP: Help = Help {
    name: "h2 import halo3",
    usage: &["h2 import halo3 [HALO3_ISO] [OPTIONS]"],
    summary: "Import Halo 3 multiplayer levels into the tag store, converted to Halo 2 tags.",
    commands: &[],
    options: &[
        ("--map <NAME>", "import only this map; repeatable (default: every multiplayer map)"),
        ("--data <DIR>", "the data root, as for `h2 play`"),
        ("--disc <ISO>", "the Halo 2 disc (default: $H2_DISC, else beside the Halo 3 disc, else disc/halo2.iso)"),
        ("--force", "convert maps again, even one already imported"),
        ("--dry-run", "say what would be imported; write nothing"),
        ("--verbose", "print every conversion loss and every detail line of every map, repeats included (default: one line per map and each loss once; the detail is in <data>/tags/halo3/import.log, the losses in losses.txt)"),
        ("--lightmaps-only", "write only each BSP's lightmap bundles; no tag, store or pack is touched"),
    ],
    sections: &[
        ("ARGUMENTS", &[("HALO3_ISO", "the Halo 3 disc (default: disc/halo3.iso)")]),
        (
            "NOTES",
            &[
                ("Halo 2 first", "extract Halo 2 into the store first (`h2 tags extract`)"),
                ("errors", "a tag that does not convert is named; see `h2 h1 store errors`"),
                ("skipped", "a map whose SHA-256 is recorded under this converter"),
            ],
        ),
        ("EXIT STATUS", &[("0", "every map imported"), ("1", "a map could not be imported")]),
    ],
    examples: &["h2 import halo3", "h2 import halo3 --map guardian --dry-run", "h2 import halo3 --map guardian --lightmaps-only"],
    see: &[],
};

/// What an import is asked to do.
pub struct Request<'a> {
    /// The Halo 3 disc image.
    pub iso: &'a Path,
    /// The data root; the store is `<data>/tags`.
    pub data: &'a Path,
    /// The Halo 2 disc: its globals' material names are the indices the
    /// collision materials are written with (`h3_convert::materials`).
    pub h2_disc: &'a Path,
    /// The maps (stems) to import.
    pub maps: &'a [String],
    /// The checkout's `content` folder: the level content and sandbox rows
    /// ([`crate::h3_store_level`]).
    pub content: &'a Path,
    /// Convert every map again.
    pub force: bool,
    /// Say what would be imported; write nothing.
    pub dry_run: bool,
    /// Print every conversion loss, tag by tag, as the import goes; else
    /// only the summary (`h3_store_losses`).
    pub verbose: bool,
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
    /// Not imported: why the map could not start (the disc lacks it, it
    /// does not open, the import panicked). The other maps go on.
    pub failed: Option<String>,
    /// The bitmaps put.
    pub bitmaps: Counts,
    /// The bitmaps that are no Halo 2 `bitm` by design, each with why: no
    /// pixels in the map, or an array (and what reads it). Printed, not
    /// recorded as errors.
    pub bitmaps_left: Vec<(TagKey, String)>,
    /// The sound step: the ambient sounds put.
    pub sounds: SoundStep,
    /// The structure BSP tags put (each BSP is an `sbsp` and an `ltmp`).
    pub bsps: Counts,
    /// The streams each structure's render meshes name that the conversion
    /// leaves out (`structure::Converted::left_out`): named losses.
    pub structure_losses: Vec<String>,
    /// Each structure BSP's lightmap bundle and texture pack written
    /// (`lightmaps`).
    pub lightmaps: Vec<String>,
    /// Each tag that did not convert: its key and the named reason. All are
    /// recorded in the store.
    pub errors: Vec<(TagKey, String)>,
    /// The HUD step (`h3_store_hud`).
    pub hud: crate::h3_store_hud::HudStep,
    /// The level step: the scenario, its unmapped entries, the entry.
    pub level: LevelStep,
    /// Every named loss of the map (the structures', the HUD's, the
    /// level's): summarised and listed in `losses.txt`, not errors.
    pub losses: Vec<Loss>,
}

impl MapReport {
    /// The short line the console prints as the map's tags convert, in the
    /// Halo 1 import's shape ([`crate::h1_store_console::map_line`]): name,
    /// time, keys new and reused (bitmaps, sounds and structures), errors so
    /// far. The lightmap bundles and texture packs come after, and so do the
    /// errors they add: those are in the log ([`MapReport::line`]).
    pub fn console_line(&self, time: std::time::Duration) -> String {
        let (b, s) = (&self.bitmaps, &self.bsps);
        let snd = [&self.sounds.looping, &self.sounds.sounds, &self.sounds.environments];
        let new = b.new + s.new + snd.iter().map(|c| c.new).sum::<usize>();
        let reused = b.reused + s.reused + snd.iter().map(|c| c.reused + c.variant).sum::<usize>();
        crate::h1_store_console::map_line(&self.stem, time, new, reused, self.errors.len(), "tags converted")
    }

    /// The full line, for the log.
    pub fn line(&self) -> String {
        if self.skipped {
            return format!("{}: imported already", self.stem);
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
            self.level.line()
        )
    }
}

/// What the sound step put.
#[derive(Clone, Debug, Default)]
pub struct SoundStep {
    /// The looping sounds (`lsnd`).
    pub looping: Counts,
    /// The sounds they name (`snd!`).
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
}

/// A [`Sink`] into a Halo 3 store, for one source.
pub struct StoreSink<'a> {
    /// The store, opened for [`Game::Halo3`].
    pub store: &'a mut Store,
    /// The map being imported.
    pub source: &'a Source,
}

impl Sink for StoreSink<'_> {
    fn put(&mut self, built: &Built) -> h3_assets::Result<Outcome> {
        Ok(self.store.put_built(self.source, CONVERTER, built)?)
    }
}

/// The converters' version, recorded in the store.
pub fn converter_version() -> String {
    format!("h3.{CONVERTER}")
}

/// The source of a Halo 3 map: the disc's, a multiplayer level.
pub fn source_of(stem: &str) -> Source {
    Source {
        kind: SourceKind::Disc,
        stem: stem.to_ascii_lowercase(),
        level: LevelKind::Multiplayer,
        file: None,
    }
}

/// The parsed command line.
#[derive(Debug, PartialEq)]
pub struct Args {
    /// The disc (`None`: `disc/halo3.iso`).
    pub iso: Option<PathBuf>,
    /// The data root.
    pub data: Option<PathBuf>,
    /// The Halo 2 disc (`--disc`; `None`: `$H2_DISC`, `halo2.iso` beside
    /// the Halo 3 disc, else `disc/halo2.iso`).
    pub disc: Option<PathBuf>,
    /// The maps (`--map`); none is every multiplayer map ([`disc_maps`]).
    pub maps: Vec<String>,
    /// `--force`.
    pub force: bool,
    /// `--dry-run`.
    pub dry_run: bool,
    /// `--lightmaps-only`: [`import_lightmaps`].
    pub lightmaps_only: bool,
    /// `--verbose`.
    pub verbose: bool,
}

/// Parses the arguments after `h2 import halo3`.
pub fn parse(args: &[String]) -> Result<Args, String> {
    let mut a =
        Args { iso: None, data: None, disc: None, maps: Vec::new(), force: false, dry_run: false, lightmaps_only: false, verbose: false };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--force" => a.force = true,
            "--dry-run" => a.dry_run = true,
            "--lightmaps-only" => a.lightmaps_only = true,
            "--verbose" => a.verbose = true,
            "--map" => a.maps.push(it.next().ok_or("--map needs a map name")?.to_ascii_lowercase()),
            "--data" => a.data = Some(it.next().ok_or("--data needs a folder")?.into()),
            "--disc" => a.disc = Some(it.next().ok_or("--disc needs a Halo 2 disc")?.into()),
            s if s.starts_with("--") => return Err(format!("unknown option {s}")),
            _ if a.iso.is_none() => a.iso = Some(arg.into()),
            _ => return Err(format!("unexpected argument {arg}")),
        }
    }
    Ok(a)
}

/// `h2 import halo3`.
pub fn run(args: &[String]) -> Result<()> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        HELP.exit();
    }
    let a = parse(args).map_err(|e| crate::h1_cmd::parse_failed(&HELP, e))?;
    let iso = a.iso.unwrap_or_else(|| crate::repo_root().join("disc").join("halo3.iso"));
    let data = a.data.unwrap_or_else(content::store::default_data_root);
    let maps: Vec<String> = if a.maps.is_empty() { disc_maps(&iso)? } else { a.maps };
    let content_dir = crate::repo_root().join("content");
    let h2_disc = a
        .disc
        .or_else(|| std::env::var_os("H2_DISC").map(PathBuf::from))
        .unwrap_or_else(|| {
            let beside = iso.with_file_name("halo2.iso");
            if beside.is_file() { beside } else { crate::repo_root().join("disc").join("halo2.iso") }
        });
    let req = Request {
        iso: &iso,
        data: &data,
        h2_disc: &h2_disc,
        maps: &maps,
        content: &content_dir,
        force: a.force,
        dry_run: a.dry_run,
        verbose: a.verbose,
    };
    if a.lightmaps_only {
        let sum = import_lightmaps(&req, &mut |s| println!("{s}"))?;
        let failed: Vec<String> =
            sum.maps.iter().filter_map(|m| m.failed.as_ref().map(|why| format!("{}: {why}", m.stem))).collect();
        println!("{} map(s) had their lightmaps imported", sum.maps.iter().filter(|m| m.failed.is_none()).count());
        if !failed.is_empty() {
            return Err(anyhow!("{} map(s) not imported:\n  {}", failed.len(), failed.join("\n  ")));
        }
        return Ok(());
    }
    let sum = import(&req, &mut |s| println!("{s}"))?;
    let errors: usize = sum.maps.iter().map(|m| m.errors.len() + m.level.unmapped.len()).sum();
    let entered: Vec<&str> =
        sum.maps.iter().filter(|m| m.level.entered).map(|m| m.stem.as_str()).collect();
    println!(
        "{} map(s) imported, {errors} named error(s); levels entered: {}; store {}",
        sum.maps.iter().filter(|m| !m.skipped && m.failed.is_none()).count(),
        if entered.is_empty() { "none".to_owned() } else { entered.join(", ") },
        content::store::tags_root(&data).display()
    );
    let failed: Vec<String> =
        sum.maps.iter().filter_map(|m| m.failed.as_ref().map(|why| format!("{}: {why}", m.stem))).collect();
    if !failed.is_empty() {
        return Err(anyhow!("{} map(s) not imported:\n  {}", failed.len(), failed.join("\n  ")));
    }
    Ok(())
}

/// The import. `Err` only when nothing could start (the disc or a map
/// unreadable); a tag that fails is in the report and the store.
pub fn import(r: &Request, say: &mut dyn FnMut(String)) -> Result<Summary> {
    crate::safe_out::protect(r.iso);
    let started = Instant::now();
    let root = content::store::tags_root(r.data);
    if r.dry_run {
        for m in r.maps {
            say(format!("would import {m} into {}", root.display()));
        }
        return Ok(Summary::default());
    }
    let globals = halo2_globals(r.h2_disc)?;
    // Halo 2's compiled particle stems: the particle systems of the items'
    // effects are built on them (`h3_convert::particles`). Without them the
    // systems are left out, named.
    let particle_shaders = match halo2_particle_shaders(r.h2_disc) {
        Ok(s) => Some(s),
        Err(e) => {
            say(format!("effects' particle systems not converted: {e:#}"));
            None
        }
    };
    let mut store =
        Store::open_game(Game::Halo3, &root).map_err(|e| anyhow!("{}: {e}", root.display()))?;
    let version = converter_version();
    // Stale under another converter, and also when the store holds a level
    // but not the global materials sheet: every level reads it, so a store
    // that lacks it (an import whose sheet did not store, still stamped
    // current) converts again on the next `h2 play`, `serve` or Studio import.
    // A store with no level entered (no Halo 2 extracted) has no sheet to hold.
    let sheet = h3_convert::materials::sheet_key();
    let sheet_missing = !store.level_names().is_empty()
        && tags::repo::TagSource::read(store.repo(), &sheet).ok().flatten().is_none();
    let stale = store.converter().as_deref() != Some(version.as_str()) || sheet_missing;
    // The store's sources were done under the converter it records; under
    // a new one none is, the maps this run leaves alone included.
    if stale {
        store.forget_sources().map_err(|e| anyhow!("{e}"))?;
    }
    let shared = Shared { globals: &globals, particle_shaders: particle_shaders.as_deref(), root: &root, version: &version, stale };
    let mut glyphs = WeaponGlyphs::start(r.data, r.force);
    let mut run = Run::default();
    let mut maps = each_map(r.maps, say, |stem, say| import_map(r, &shared, &mut store, &mut glyphs, &mut run, stem, say));
    glyphs.finish(say)?;
    // The lightmap bundles and texture packs of every map, in parallel.
    finish_deferred(r, &mut store, &mut run, &mut maps, say)?;
    // The map's summary line is the log's (the console printed a short one
    // as the tags converted); here only each map's new losses, under its name.
    for m in maps.iter_mut().filter(|m| !m.skipped && m.failed.is_none()) {
        m.losses = map_losses(m);
        let digest = run.console.digest(m, r.verbose);
        if digest.console.len() > 1 {
            say(format!("{}: left out (repeats of an earlier map are in import.log)", m.stem));
            for line in digest.console.into_iter().skip(1) {
                say(line);
            }
        }
    }
    say_losses(&root, &maps, r.verbose, say);
    for m in &maps {
        if let Some(why) = &m.failed {
            // Listed by `h2 h1 store errors` under the map's scenario key.
            let key = structure::key(Game::Halo3.prefix(), FourCC(*b"scnr"), &m.stem);
            store.record_error(&m.stem, &key, &format!("not imported: {why}")).map_err(|e| anyhow!("{e}"))?;
        }
    }
    let sum = Summary { maps };
    let committing = Instant::now();
    store.set_converter(&version).map_err(|e| anyhow!("{e}"))?;
    store.commit().map_err(|e| anyhow!("{e}"))?;
    run.timings.add("store commit", committing.elapsed());
    let log = root.join(Game::Halo3.dir()).join("import.log");
    match run.console.write_log(&log) {
        Ok(()) => say(format!("the full detail of every map (each item, the sandbox rows, repeats) is in {}", log.display())),
        Err(e) => say(format!("{}: not written: {e}", log.display())),
    }
    for line in run.timings.lines(started.elapsed()) {
        say(line);
    }
    Ok(sum)
}

/// The most threads that build lightmaps and texture packs at once: each
/// holds a map set and a structure's worth of lighting in memory.
const MAX_WORKERS: usize = 4;
/// A worker's stack: the conversions recurse deeper than a default thread's.
const WORKER_STACK: usize = 64 << 20;
/// The shared default bitmaps' folder: the same tags in every map, read
/// from the shared maps.
const DEFAULT_BITMAPS: &str = "shaders\\default_bitmaps\\";

/// What one import carries from map to map.
#[derive(Default)]
struct Run {
    /// The console's memory of what it said ([`Console`]).
    console: Console,
    /// Time per phase ([`Timings`]).
    timings: Timings,
    /// The default bitmaps already met: `None` stored, `Some(why)` left out
    /// with no pixels. A map meeting one again counts it and skips the decode.
    memo: BTreeMap<String, Option<String>>,
    /// Each map's lightmaps and texture packs, built after the tags.
    jobs: Vec<Job>,
}

/// A map's lightmap bundles and texture packs, built once its level step is
/// done: they read the disc, write files of their own and touch no store.
struct Job {
    /// The map's stem.
    stem: String,
    /// Its structure BSPs.
    bsps: usize,
    /// The render methods of the objects the level placed.
    objects: Vec<String>,
}

/// What a [`Job`] made.
struct JobDone {
    lightmaps: Vec<String>,
    errors: Vec<(TagKey, String)>,
    bundles: Duration,
    packs: Duration,
}

/// Builds `job`: the map's set opened again, its bundles, then its packs.
fn deferred(r: &Request, job: &Job) -> std::result::Result<JobDone, String> {
    let open_image = || File::open(r.iso).map(BufReader::new);
    let mut set = disc::open_set_with_donors(open_image, &job.stem).map_err(|e| format!("opening {} for its lightmaps: {e}", job.stem))?;
    let mut scratch = MapReport { stem: job.stem.clone(), ..MapReport::default() };
    let t = Instant::now();
    let checksums = lightmaps(r.data, &job.stem, &mut set, job.bsps, &mut scratch);
    let bundles = t.elapsed();
    let t = Instant::now();
    texture_packs(r.data, &job.stem, &mut set, &checksums, &job.objects, &mut scratch);
    Ok(JobDone { lightmaps: scratch.lightmaps, errors: scratch.errors, bundles, packs: t.elapsed() })
}

/// Runs every job on up to [`MAX_WORKERS`] threads; one result per job, in
/// order. A job that panics is its own error.
fn run_jobs(r: &Request, jobs: &[Job]) -> Vec<std::result::Result<JobDone, String>> {
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get()).min(MAX_WORKERS).min(jobs.len()).max(1);
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<Option<std::result::Result<JobDone, String>>>> = Mutex::new((0..jobs.len()).map(|_| None).collect());
    std::thread::scope(|s| {
        for _ in 0..workers {
            std::thread::Builder::new()
                .stack_size(WORKER_STACK)
                .spawn_scoped(s, || {
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(job) = jobs.get(i) else { break };
                        let out = catch_unwind(AssertUnwindSafe(|| deferred(r, job)))
                            .unwrap_or_else(|p| Err(format!("panicked: {}", package::panic_text(&p))));
                        results.lock().expect("results")[i] = Some(out);
                    }
                })
                .expect("spawning an import worker");
        }
    });
    results.into_inner().expect("results").into_iter().map(|o| o.unwrap_or_else(|| Err("not run".into()))).collect()
}

/// Builds the maps' deferred lightmaps and packs ([`run_jobs`]), puts their
/// lines and errors in each report and records the errors in the store.
fn finish_deferred(r: &Request, store: &mut Store, run: &mut Run, maps: &mut [MapReport], say: &mut dyn FnMut(String)) -> Result<()> {
    let jobs = std::mem::take(&mut run.jobs);
    if jobs.is_empty() {
        return Ok(());
    }
    say(format!("{} map(s) imported; building their lightmaps and texture packs ({} at a time)", jobs.len(), MAX_WORKERS.min(jobs.len())));
    let started = Instant::now();
    let outs = run_jobs(r, &jobs);
    run.timings.add("lightmap bundles + texture packs (parallel, wall clock)", started.elapsed());
    for (job, out) in jobs.iter().zip(outs) {
        let Some(report) = maps.iter_mut().find(|m| m.stem == job.stem) else { continue };
        let errors = match out {
            Ok(done) => {
                run.timings.add("  lightmap bundles (summed over threads)", done.bundles);
                run.timings.add("  texture packs (summed over threads)", done.packs);
                report.lightmaps = done.lightmaps;
                done.errors
            }
            Err(why) => vec![(structure::key(Game::Halo3.prefix(), FourCC(*b"scnr"), &job.stem), format!("lightmaps and texture packs: {why}"))],
        };
        for (key, why) in &errors {
            store.record_error(&job.stem, key, why).map_err(|e| anyhow!("{e}"))?;
        }
        report.errors.extend(errors);
    }
    Ok(())
}

/// `h2 import halo3 --lightmaps-only`: each map's structure BSPs' lighting
/// as lightmap bundles (`<data>/lightmaps/<stem>-bsp<N>/<state hash>.h2lm`,
/// [`lightmaps`]) and nothing else: no tag store, pack or level entry is
/// opened or written, so a bundle format change is redone without the
/// conversion (the launch rebuild's re-import, docs/games/h3/lighting.md,
/// "The bundle"). A bundle that does not write fails its map. `Err` only
/// when the disc is unreadable.
pub fn import_lightmaps(r: &Request, say: &mut dyn FnMut(String)) -> Result<Summary> {
    crate::safe_out::protect(r.iso);
    let open = |stem: &str| {
        let open_image = || File::open(r.iso).map(BufReader::new);
        disc::open_set_with_donors(open_image, stem).with_context(|| format!("opening {stem} and its shared maps from {}", r.iso.display()))
    };
    Ok(lightmaps_only(r.maps, r.data, r.dry_run, open, say))
}

/// [`import_lightmaps`] over `open`, which gives a map's set by stem.
fn lightmaps_only<R: std::io::Read + std::io::Seek>(
    maps: &[String],
    data: &Path,
    dry_run: bool,
    mut open: impl FnMut(&str) -> Result<h3_map::resource::MapSet<R>>,
    say: &mut dyn FnMut(String),
) -> Summary {
    if dry_run {
        for m in maps {
            say(format!("would import {m}'s lightmaps into {}", data.join(level_packs::lightmap_bundle::DIRECTORY).display()));
        }
        return Summary::default();
    }
    let maps = each_map(maps, say, |stem, say| {
        let mut set = open(stem)?;
        let bsps = structure::bsp_names(&mut set).map_err(|e| anyhow!("{stem}: the structure BSPs do not list: {e}"))?.len();
        let mut report = MapReport { stem: stem.to_ascii_lowercase(), ..MapReport::default() };
        lightmaps(data, &report.stem.clone(), &mut set, bsps, &mut report);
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
    Summary { maps }
}

/// Runs `one` for each map in order. A map whose `one` fails or panics is a
/// report with [`MapReport::failed`] set, said; the next map runs.
pub fn each_map(
    maps: &[String],
    say: &mut dyn FnMut(String),
    mut one: impl FnMut(&str, &mut dyn FnMut(String)) -> Result<MapReport>,
) -> Vec<MapReport> {
    let mut out = Vec::with_capacity(maps.len());
    for stem in maps {
        let done = catch_unwind(AssertUnwindSafe(|| one(stem, &mut *say)))
            .unwrap_or_else(|p| Err(anyhow!("the import panicked: {}", package::panic_text(&p))));
        let report = done.unwrap_or_else(|e| MapReport {
            stem: stem.to_ascii_lowercase(),
            failed: Some(format!("{e:#}")),
            ..MapReport::default()
        });
        if report.failed.is_some() {
            say(report.line());
        }
        out.push(report);
    }
    out
}

/// What every map of one import shares.
struct Shared<'a> {
    /// Halo 2's global material names ([`halo2_globals`]).
    globals: &'a [String],
    /// Halo 2's particle stems, when read ([`halo2_particle_shaders`]).
    particle_shaders: Option<&'a [h1_objects::particles::ParticleShader]>,
    /// The store's root.
    root: &'a Path,
    /// [`converter_version`].
    version: &'a str,
    /// The store was under another converter.
    stale: bool,
}

/// One map of the import. `Err` when the map cannot start (the disc lacks
/// it, it does not open): the caller names it and goes on to the next.
fn import_map(r: &Request, shared: &Shared, store: &mut Store, glyphs: &mut WeaponGlyphs, run: &mut Run, stem: &str, say: &mut dyn FnMut(String)) -> Result<MapReport> {
    let Shared { globals, particle_shaders, root, version, stale } = *shared;
    let open_image = || File::open(r.iso).map(BufReader::new);
    let source = source_of(stem);
    let file = format!("{}.map", source.stem);
    let bytes = disc::read_file(open_image()?, &format!("{}{file}", disc::MAPS_DIR))
        .with_context(|| format!("reading {file} from {}", r.iso.display()))?;
    let sha: [u8; 32] = Sha256::digest(&bytes).into();
    drop(bytes);
    if !r.force && !stale && store.source_done(source.kind, &sha, version) {
        // Imported already, the map's weapons are still drawn when the
        // glyphs never were (`WeaponGlyphs::wants_imported_maps`).
        if glyphs.wants_imported_maps()
            && let Ok(mut set) = disc::open_set_with_donors(open_image, &source.stem)
        {
            glyphs.draw(&mut set, &source.stem, Game::Halo3.prefix(), say);
        }
        let line = MapReport { stem: source.stem, skipped: true, ..MapReport::default() };
        say(line.line());
        return Ok(line);
    }
    let map_started = Instant::now();
    let mut set = disc::open_set_with_donors(open_image, &source.stem)
        .with_context(|| format!("opening {} and its shared maps", source.stem))?;
    glyphs.draw(&mut set, &source.stem, Game::Halo3.prefix(), say);
    store.clear_level_errors(&source.stem);
    let mut report = MapReport { stem: source.stem.clone(), ..MapReport::default() };
    let t = Instant::now();
    bitmaps(store, &source, &mut set, &mut report, &mut run.memo)?;
    run.timings.add("bitmaps", t.elapsed());
    let mut variants = BTreeMap::new();
    let t = Instant::now();
    sounds(store, &source, &mut set, &mut report);
    run.timings.add("sounds", t.elapsed());
    let t = Instant::now();
    crate::h3_store_hud::hud(store, &source, &mut set, &mut report);
    run.timings.add("hud", t.elapsed());
    // A level whose content authors no [fog] takes Halo 3's own
    // atmosphere: its clusters name no Halo 2 fog. Content that does not
    // read keeps the fog's element; the level step names the error.
    let fogged = h3_store_level::content_of(r.content, &source.stem).map_or(true, |c| c.fog.is_some());
    // The global materials a conversion indexes: Halo 2's, then this
    // map's Halo 3 ones, ported (h3_convert::materials; the level step
    // stores them as the sheet a build appends).
    let halo3_materials = h3_convert::materials::read_globals(&mut set.main)
        .map_err(|e| anyhow!("{}: the globals' materials: {e}", source.stem))?;
    let map_globals = h3_convert::materials::globals(&globals, &halo3_materials);
    let t = Instant::now();
    let (bsps, materials) = structures(store, &source, &mut set, &map_globals, fogged, &mut report, &mut variants, r.data);
    run.timings.add("structure BSPs", t.elapsed());
    for (key, why) in &report.errors {
        store.record_error(&source.stem, key, why).map_err(|e| anyhow!("{e}"))?;
    }
    let sounds = report.sounds.stored.clone();
    // What the disc says of the level for the map list: its names,
    // descriptions and picture (docs/games/h3/level-info.md).
    let menu = crate::h3_store_info::read(&open_image, &source.stem);
    for note in &menu.notes {
        if let Some(line) = run.console.once(format!("  {note}")) {
            say(line);
        }
    }
    let inputs = LevelInputs {
        content: r.content,
        root,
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
    // Guardian is the single import anchor for the campaign character assets.
    // Resolve all donor bitmap, material and graph indices against the donor.
    if source.stem == "guardian" && report.level.entered {
        use h3_convert::characters::AI_MAP;
        let mut donor = disc::open_set_with_donors(open_image, AI_MAP)
            .with_context(|| format!("opening {AI_MAP} for campaign characters"))?;
        let origin = Source { level: LevelKind::Campaign, ..source_of(AI_MAP) };
        let materials = h3_convert::materials::read_globals(&mut donor.main)
            .map_err(|e| anyhow!("{AI_MAP}: global materials: {e}"))?;
        let names = h3_convert::materials::globals(globals, &materials);
        bitmaps(store, &origin, &mut donor, &mut report, &mut run.memo)?;
        h3_store_level::ai_characters(store, &origin, &mut donor, &names, particle_shaders, &mut report.level)
            .map_err(|e| anyhow!("{AI_MAP}: campaign characters: {e}"))?;
    }
    run.timings.add("level (objects, shaders, scenario)", t.elapsed());
    if report.level.entered
        && let Some(jpeg) = &menu.preview
        && let Err(e) = store.put_level_preview(&source.stem, jpeg)
    {
        say(format!("  menu data: the picture not written: {e}"));
    }
    // The same picture as a bitmap tag the level's map carries
    // (`h1_store::picture`, docs/games/h3/level-info.md).
    if report.level.entered
        && let Some(jpeg) = &menu.preview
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
    // The lightmap bundles and texture packs come after every map's tags,
    // in parallel (`finish_deferred`): the packs read the object models the
    // level step named.
    run.jobs.push(Job { stem: source.stem.clone(), bsps: bsps.len(), objects: report.level.object_methods.iter().cloned().collect() });
    store
        .add_source(&source, &file, &sha, std::slice::from_ref(&source.stem))
        .map_err(|e| anyhow!("{e}"))?;
    say(report.console_line(map_started.elapsed()));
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

/// After the maps: the losses summary on the console and the full list in
/// `<store>/halo3/losses.txt` (a write that fails is said, not an error).
fn say_losses(root: &Path, maps: &[MapReport], verbose: bool, say: &mut dyn FnMut(String)) {
    let done: Vec<&MapReport> = maps.iter().filter(|m| !m.skipped && m.failed.is_none()).collect();
    if done.is_empty() {
        return;
    }
    let losses: Vec<Loss> = done.iter().flat_map(|m| m.losses.iter().cloned()).collect();
    let file = root.join(Game::Halo3.dir()).join("losses.txt");
    let levels: Vec<String> = done.iter().map(|m| m.stem.clone()).collect();
    let text = h3_store_losses::merge_file(std::fs::read_to_string(&file).ok().as_deref(), &levels, &losses);
    let written = std::fs::create_dir_all(root.join(Game::Halo3.dir())).and_then(|()| std::fs::write(&file, text));
    if let Err(e) = written {
        say(format!("{}: not written: {e}", file.display()));
    }
    if losses.is_empty() {
        return;
    }
    // By-design differences (a zone, field or mode Halo 2 has no concept of)
    // are in the file and with `--verbose`, not in the summary.
    let (design, shown): (Vec<Loss>, Vec<Loss>) = losses.iter().cloned().partition(|l| h3_store_losses::is_by_design(&l.why));
    for line in h3_store_losses::summary(if verbose { &losses } else { &shown }) {
        say(line);
    }
    if verbose {
        for line in h3_store_losses::full(&losses) {
            say(line);
        }
    }
    let by_design = if design.is_empty() || verbose {
        String::new()
    } else {
        format!(", {} of them by-design differences listed only there", design.len())
    };
    say(format!("{} conversion loss(es) in all{by_design}; every one, tag by tag, is in {} (--verbose prints them)", losses.len(), file.display()));
}

/// Every `bitm` of the map, through `h3_assets::store::to_store`.
fn bitmaps<R: std::io::Read + std::io::Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut h3_map::resource::MapSet<R>,
    report: &mut MapReport,
    memo: &mut BTreeMap<String, Option<String>>,
) -> Result<()> {
    let play = set.main.play().context("the map's play tag")?;
    let zone = set.main.zone().context("the map's zone tag")?;
    let ids = set.main.tags_of_group(h3_map::FourCc::new("bitm").expect("fourcc"));
    // What reads each array: a map with no such reader still imports.
    let readers = h3_convert::textures::array_readers(set).unwrap_or_else(|e| {
        report.errors.push((bitmap_key("arrays"), format!("finding the arrays' readers: {e}")));
        Default::default()
    });
    let mut pages = Pages::default();
    let mut sink = StoreSink { store, source };
    for id in ids {
        let name = set.main.tag_name(id).unwrap_or("?").to_owned();
        // A shared default bitmap met again in this import is the same
        // tag in the same shared map: counted as reused, not decoded.
        let shared_default = name.to_ascii_lowercase().starts_with(DEFAULT_BITMAPS);
        if shared_default && let Some(met) = memo.get(&name) {
            match met {
                None => report.bitmaps.reused += 1,
                Some(why) => report.bitmaps_left.push((bitmap_key(&name), why.clone())),
            }
            continue;
        }
        let mut ctx = Ctx { sink: &mut sink, set: &mut *set, play: &play, zone: &zone, pages: &mut pages };
        let done = catch_unwind(AssertUnwindSafe(|| h3_assets::store::to_store(&mut ctx, id)));
        match done {
            Ok(Ok(stored)) => {
                if shared_default && matches!(stored.outcome, Outcome::New | Outcome::Reused { variant: None }) {
                    memo.insert(name.clone(), None);
                }
                report.bitmaps.add(&stored.outcome)
            }
            Ok(Err(h3_assets::Error::H3(h3_map::Error::NoData(why)))) => {
                let why = format!("no pixels in the map ({why})");
                if shared_default {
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
    }
    Ok(())
}

/// The background sounds, inside cluster sounds and sound environments of
/// every structure BSP's acoustics palette, and the looping sound each of
/// the scenario's sound scenery attaches, each once: the `lsnd` with every
/// `snd!` it names, and the `snde`.
fn sounds<R: std::io::Read + std::io::Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut h3_map::resource::MapSet<R>,
    report: &mut MapReport,
) {
    use h3_assets::sounds::{environment_to_store, key_or_prefixed, looping_to_store};
    let lsnd = h3_map::FourCc::new("lsnd").expect("fourcc");
    let snde = h3_map::FourCc::new("snde").expect("fourcc");
    let sbsp = h3_map::FourCc::new("sbsp").expect("fourcc");
    let mut backgrounds: Vec<String> = Vec::new();
    let mut environments: Vec<String> = Vec::new();
    let names = match structure::bsp_names(set) {
        Ok(n) => n,
        Err(e) => {
            let key = structure::key(Game::Halo3.prefix(), FourCC(*b"sbsp"), &source.stem);
            report.errors.push((key, format!("its acoustics: {e}")));
            return;
        }
    };
    for name in &names {
        let read = set
            .main
            .find_tag(name, sbsp)
            .ok_or(h3_map::Error::TagNotFound)
            .and_then(|id| set.main.read_typed(id))
            .map_err(h3_convert::Error::from)
            .and_then(|tag| h3_convert::acoustics::read(&set.main, &tag.root));
        match read {
            Ok((entries, _)) => {
                for e in entries {
                    for (p, sound) in [(e.background, true), (e.inside, true), (e.environment, false)] {
                        let list = if sound { &mut backgrounds } else { &mut environments };
                        if let Some(p) = p
                            && !list.contains(&p)
                        {
                            list.push(p);
                        }
                    }
                }
            }
            Err(e) => {
                let key = structure::key(Game::Halo3.prefix(), FourCC(*b"sbsp"), name);
                report.errors.push((key, format!("its acoustics: {e}")));
            }
        }
    }
    match h3_convert::sound_scenery::looping_sounds(&mut set.main) {
        Ok(paths) => {
            for p in paths {
                if !backgrounds.contains(&p) {
                    backgrounds.push(p);
                }
            }
        }
        Err(e) => {
            let key = structure::key(Game::Halo3.prefix(), FourCC(*b"scnr"), &source.stem);
            report.errors.push((key, format!("its sound scenery: {e}")));
        }
    }
    if backgrounds.is_empty() && environments.is_empty() {
        return;
    }
    let step = &mut report.sounds;
    let (play, zone) = match (set.main.play(), set.main.zone()) {
        (Ok(p), Ok(z)) => (p, z),
        (Err(e), _) | (_, Err(e)) => {
            for p in &backgrounds {
                report.errors.push((key_or_prefixed(FourCC(*b"lsnd"), p), format!("the map's resources: {e}")));
            }
            return;
        }
    };
    let gestalt = match h3_map::sound::Gestalt::read(&mut set.main) {
        Ok(g) => Some(g),
        Err(e) => {
            for p in &backgrounds {
                report.errors.push((key_or_prefixed(FourCC(*b"lsnd"), p), format!("the sound gestalt: {e}")));
            }
            None
        }
    };
    let mut pages = Pages::default();
    let mut sink = StoreSink { store, source };
    let mut done = std::collections::HashMap::new();
    for p in gestalt.as_ref().map_or(&[][..], |_| &backgrounds[..]) {
        let gestalt = gestalt.as_ref().expect("read");
        let key = key_or_prefixed(FourCC(*b"lsnd"), p);
        let Some(id) = set.main.find_tag(p, lsnd) else {
            report.errors.push((key, "not in the map".into()));
            continue;
        };
        let mut ctx = Ctx { sink: &mut sink, set: &mut *set, play: &play, zone: &zone, pages: &mut pages };
        match catch_unwind(AssertUnwindSafe(|| looping_to_store(&mut ctx, gestalt, id, &mut done))) {
            Ok(Ok(out)) => {
                for s in &out.sounds {
                    step.sounds.add(&s.outcome);
                    step.bytes += s.report.bytes();
                    step.longest_ms = step.longest_ms.max(s.report.longest_ms());
                    step.stored.insert(s.key.clone());
                    if !s.report.notes.is_empty() {
                        step.notes.push(format!("{}: {}", s.key, s.report.notes.join("; ")));
                    }
                }
                report.errors.extend(out.failed);
                for why in out.lost {
                    step.notes.push(format!("{key}: {why}"));
                }
                if let (Some(k), Some(o)) = (out.key, out.outcome) {
                    step.looping.add(&o);
                    step.stored.insert(k);
                }
            }
            Ok(Err(e)) => report.errors.push((key, e.to_string())),
            Err(_) => report.errors.push((key, "the conversion panicked".into())),
        }
    }
    for p in &environments {
        let key = key_or_prefixed(FourCC(*b"snde"), p);
        let Some(id) = set.main.find_tag(p, snde) else {
            report.errors.push((key, "not in the map".into()));
            continue;
        };
        let mut ctx = Ctx { sink: &mut sink, set: &mut *set, play: &play, zone: &zone, pages: &mut pages };
        match environment_to_store(&mut ctx, id) {
            Ok((k, o)) => {
                step.environments.add(&o);
                step.stored.insert(k);
            }
            Err(e) => report.errors.push((key, e.to_string())),
        }
    }
}

fn bitmap_key(name: &str) -> TagKey {
    h3_assets::store::key(FourCC(*b"bitm"), name)
        .unwrap_or_else(|_| TagKey::new(FourCC(*b"bitm"), format!("{}{name}", Game::Halo3.prefix())))
}

/// Halo 2's compiled particle stems (`particle_additive`,
/// `particle_alpha_blend`), from the Halo 2 disc's `beavercreek.map`, the
/// Halo 1 import's default base: what a converted `prt3` is compiled
/// against (`h1_objects::particles::particle_shaders`).
fn halo2_particle_shaders(disc: &Path) -> Result<Vec<h1_objects::particles::ParticleShader>> {
    let bytes = crate::h1_cmd::read_h2_map(disc, "beavercreek")?;
    let mut map = map::Map::from_reader(std::io::Cursor::new(bytes))
        .map_err(|e| anyhow!("{}: beavercreek.map: {e}", disc.display()))?;
    let base = h1_objects::base::Base::read(&mut map).map_err(|e| anyhow!("{}: beavercreek.map: {e}", disc.display()))?;
    let shaders = h1_objects::particles::particle_shaders(&base).map_err(|e| anyhow!("{}: beavercreek.map: {e}", disc.display()))?;
    if shaders.is_empty() {
        return Err(anyhow!("{}: beavercreek.map has no particle stems", disc.display()));
    }
    Ok(shaders)
}

/// The names of Halo 2's global materials, in order, from the Halo 2 disc's
/// `beavercreek.map` (every base map has the same globals; the Halo 1
/// import's default base is this one).
fn halo2_globals(disc: &Path) -> Result<Vec<String>> {
    let bytes = crate::h1_cmd::read_h2_map(disc, "beavercreek")?;
    let mut map = map::Map::from_reader(std::io::Cursor::new(bytes))
        .map_err(|e| anyhow!("{}: beavercreek.map: {e}", disc.display()))?;
    let meta = tags::object::Metadata::read(&mut map)
        .map_err(|e| anyhow!("{}: beavercreek.map: {e}", disc.display()))?;
    let names = h1_convert::materials::global_materials(&mut map, &meta).map_err(|e| anyhow!("{e}"))?;
    if names.is_empty() {
        return Err(anyhow!("{}: beavercreek.map has no global materials", disc.display()));
    }
    Ok(names)
}

/// Every structure BSP of the map: the `sbsp` and its `ltmp`, its clusters
/// naming the authored fog when `fogged` ([`structure::Converted::fogged`]).
/// Returns each BSP as the scenario names it, in the scenario's order
/// (`None` for one that did not convert or put), and the material keys
/// they name.
#[allow(clippy::too_many_arguments)]
fn structures<R: std::io::Read + std::io::Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut h3_map::resource::MapSet<R>,
    globals: &[String],
    fogged: bool,
    report: &mut MapReport,
    variants: &mut BTreeMap<TagKey, String>,
    data: &std::path::Path,
) -> (Vec<Option<BspRef>>, BTreeSet<TagKey>) {
    let prefix = Game::Halo3.prefix();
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
    for (n, name) in names.iter().enumerate() {
        let key = structure::key(prefix, FourCC(*b"sbsp"), name);
        let stored = &report.sounds.stored;
        let built = catch_unwind(AssertUnwindSafe(|| {
            let mut c = structure::convert(set, n, prefix)?;
            c.fogged = fogged;
            // A palette element whose tag did not store is left out.
            c.acoustics = c.acoustics.keeping(|k| stored.contains(k));
            let pair = c.to_store(globals)?;
            Ok::<_, h3_convert::Error>((c, pair))
        }));
        let (c, pair) = match built {
            Ok(Ok(done)) => done,
            Ok(Err(e)) => {
                report.errors.push((key, e.to_string()));
                refs.push(None);
                continue;
            }
            Err(_) => {
                report.errors.push((key, "the conversion panicked".into()));
                refs.push(None);
                continue;
            }
        };
        let mut put = true;
        for b in &pair {
            match store.put_built(source, CONVERTER, b) {
                Ok(o) => {
                    report.bsps.add(&o);
                    if let Outcome::Variant(v) | Outcome::Reused { variant: Some(v) } = &o {
                        variants.insert(b.tag.key.clone(), v.clone());
                    }
                }
                Err(e) => {
                    report.errors.push((b.tag.key.clone(), e.to_string()));
                    put = false;
                }
            }
        }
        for why in &c.acoustics.lost {
            report.sounds.notes.push(format!("{key}: {why}"));
        }
        for (why, pieces) in &c.left_out {
            report.structure_losses.push(format!("{key}: {why} ({pieces} piece(s))"));
        }
        // The scenario's decals on this BSP (docs/games/h3/decals.md).
        for (why, n) in &c.decals.losses {
            report.structure_losses.push(format!("{key}: decal {why} ({n} decal(s))"));
        }
        water_pack(data, &source.stem, n, &c, set, report);
        materials.extend(h3_store_level::material_keys(&c));
        refs.push(put.then(|| h3_store_level::bsp_ref(&c)));
    }
    (refs, materials)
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
) {
    let path = level_packs::water_pack::path_for(data, stem, n as u16);
    if c.water.is_empty() {
        if path.is_file() {
            let _ = std::fs::remove_file(&path);
        }
        return;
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
        Err(e) => report.errors.push((key, format!("water pack: {}: {e}", path.display()))),
    }
}

/// Every structure BSP's lighting as a Halo 3 lightmap bundle, written to
/// `<data>/lightmaps/<stem>-bsp<N>/<state hash>.h2lm`, where the game's
/// native world finds it by its structure checksum
/// (docs/games/h3/lighting.md, "The bundle"). A BSP whose lighting does
/// not convert is a named error under its `ltmp` key; the import goes on.
/// Returns each BSP's structure checksum, `None` for one whose bundle did
/// not write.
fn lightmaps<R: std::io::Read + std::io::Seek>(
    data: &std::path::Path,
    stem: &str,
    set: &mut h3_map::resource::MapSet<R>,
    bsps: usize,
    report: &mut MapReport,
) -> Vec<Option<u32>> {
    let prefix = Game::Halo3.prefix();
    let names = structure::bsp_names(set).unwrap_or_default();
    let mut checksums = Vec::with_capacity(bsps);
    for n in 0..bsps {
        let name = names.get(n).cloned().unwrap_or_else(|| format!("bsp{n}"));
        let key = structure::key(prefix, FourCC(*b"ltmp"), &name);
        let written = catch_unwind(AssertUnwindSafe(|| {
            let l = h3_convert::lighting::convert(set, n, stem).map_err(|e| e.to_string())?;
            let path = level_packs::lightmap_bundle::path_for(data, stem, n as u16, &l.bundle.manifest.state_hash);
            l.bundle.write(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            // The bundles this one replaces go, or the game may find a
            // stale one of the same structure first.
            let stale = level_packs::lightmap_bundle::Bundle::superseded(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            for old in stale {
                std::fs::remove_file(&old).map_err(|e| format!("{}: superseded, not removed: {e}", old.display()))?;
            }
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
                report.errors.push((key.clone(), format!("lightmap bundle: {why}")));
                checksums.push(None);
                continue;
            }
        };
        checksums.push(Some(checksum));
    }
    checksums
}

/// The maps each structure BSP's native materials read, and those of the
/// level's object materials (`objects`, render method paths), as the BSP's
/// texture pack, `<data>/materials/<stem>-bsp<N>/`: beside the map, not in
/// it (docs/games/h3/materials.md, "The texture pack"). `checksums` are
/// [`lightmaps`]'; a BSP with none has no pack. A pack that does not write,
/// and each map it leaves out, is a named error under the BSP's `ltmp` key.
fn texture_packs<R: std::io::Read + std::io::Seek>(
    data: &std::path::Path,
    stem: &str,
    set: &mut h3_map::resource::MapSet<R>,
    checksums: &[Option<u32>],
    objects: &[String],
    report: &mut MapReport,
) {
    let prefix = Game::Halo3.prefix();
    let names = structure::bsp_names(set).unwrap_or_default();
    for (n, checksum) in checksums.iter().enumerate() {
        let Some(checksum) = *checksum else { continue };
        let name = names.get(n).cloned().unwrap_or_else(|| format!("bsp{n}"));
        let key = structure::key(prefix, FourCC(*b"ltmp"), &name);
        let packed = catch_unwind(AssertUnwindSafe(|| {
            let p = h3_convert::textures::pack(set, n, checksum, objects).map_err(|e| e.to_string())?;
            let path = level_packs::texture_pack::path_for(data, stem, n as u16);
            p.pack.write(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            Ok::<_, String>((path, p))
        }))
        .unwrap_or_else(|_| Err("the texture pack panicked".into()));
        match packed {
            Ok((path, p)) => {
                report.lightmaps.push(format!(
                    "{key}: texture pack {} ({} maps, {:.1} MiB)",
                    path.display(),
                    p.maps.len(),
                    p.pack.bytes() as f64 / f64::from(1 << 20)
                ));
                for why in p.losses {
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
            Err(why) => report.errors.push((key, format!("texture pack: {why}"))),
        }
    }
}

/// Whether Halo 3's `halo3\` keys of a store have an error recorded: what
/// the disc test counts.
pub fn error_count(store: &Store) -> usize {
    store.error_lines().iter().filter(|(_, _, why)| why.is_some()).count()
}

#[cfg(test)]
#[path = "h3_store_import_tests.rs"]
mod tests;

#[path = "h3_import_package.rs"]
pub mod package;

#[cfg(test)]
mod help_tests {
    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!(super::HELP, &[]);
    }
}

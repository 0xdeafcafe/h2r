//! `h2 import halo3` into the tag store: Halo 3's bitmaps and structure BSPs
//! of a map set, under `halo3\` (docs/tools/h3/import.md, "Import CLI";
//! docs/tools/h1/asset-store.md, "One store, several games").
//!
//! It sits beside `h2 import halo1` ([`crate::h1_store_import`]) and uses the
//! same [`h1store::Store`], opened for [`Game::Halo3`]: its files are in
//! `<store>/halo3/`, its keys carry the `halo3\` prefix. Per map of the
//! request (default `guardian`), the import opens the map and the shared maps
//! its `play` tag names ([`h3map::disc::open_set`]) and runs two steps:
//!
//! | Step | Entry | Puts |
//! |---|---|---|
//! | bitmaps | `h3_assets::store::to_store`, each `bitm` of the map | `halo3\<path>.bitm` |
//! | structure | `h3convert::structure::convert` and `to_store`, each structure BSP | `halo3\<bsp path>.sbsp` and `.ltmp` |
//!
//! A tag that does not convert (an interleaved bitmap, an image with no pixels
//! in the file, a BSP the writer refuses) is a named error recorded under its
//! key and the map's stem, as for Halo 1 (`h2 h1 store errors` reads them);
//! the other tags import. No level entry is written: that is slice 6.

use std::fs::File;
use std::io::BufReader;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use h1store::key::Game;
use h1store::{Built, LevelKind, Outcome, Source, SourceKind, Store};
use h3_assets::store::{Ctx, Sink};
use h3convert::structure;
use h3map::bitmap::Pages;
use h3map::disc;
use map::FourCC;
use sha2::{Digest, Sha256};
use tags::repo::TagKey;

/// Raised when this import's output changes for the same source. Part of
/// every inputs hash and of the converter version the store records.
pub const CONVERTER: u32 = 2;

/// The maps imported when none is asked for.
pub const DEFAULT_MAPS: &[&str] = &["guardian"];

const USAGE: &str = "usage: h2 import halo3 [halo3.iso] [--map NAME]... [--data DIR] [--disc halo2.iso]
                        [--force] [--dry-run]

Imports Halo 3's bitmaps and structure BSPs into the tag store (<data>/tags)
under halo3\\, converted to Halo 2 tags. Per map (default guardian; --map may
be given more than once) it opens the map and the shared maps it reads, and
converts every bitmap and every structure BSP. A tag that does not convert
(an interleaved bitmap, an image with no pixels in the file) is a named
error, listed by `h2 h1 store errors`; the others import. A map whose
SHA-256 is recorded under this converter is skipped; --force converts it
again. The disc defaults to disc/halo3.iso. --data is the data root, as for
`h2 play`. --disc is the Halo 2 disc whose global materials the collision
materials index: $H2_DISC, else halo2.iso beside the Halo 3 disc, else
disc/halo2.iso. No level is entered yet.";

/// What an import is asked to do.
pub struct Request<'a> {
    /// The Halo 3 disc image.
    pub iso: &'a Path,
    /// The data root; the store is `<data>/tags`.
    pub data: &'a Path,
    /// The Halo 2 disc: its globals' material names are the indices the
    /// collision materials are written with (`h3convert::materials`).
    pub h2_disc: &'a Path,
    /// The maps (stems) to import.
    pub maps: &'a [String],
    /// Convert every map again.
    pub force: bool,
    /// Say what would be imported; write nothing.
    pub dry_run: bool,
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
    fn add(&mut self, o: &Outcome) {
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
    /// The bitmaps put.
    pub bitmaps: Counts,
    /// The structure BSP tags put (each BSP is an `sbsp` and an `ltmp`).
    pub bsps: Counts,
    /// Each tag that did not convert: its key and the named reason. All are
    /// recorded in the store.
    pub errors: Vec<(TagKey, String)>,
}

impl MapReport {
    /// The line the import prints.
    pub fn line(&self) -> String {
        if self.skipped {
            return format!("{}: imported already", self.stem);
        }
        let (b, s) = (&self.bitmaps, &self.bsps);
        format!(
            "{}: bitmaps new {} reused {}; structure tags new {} reused {}; {} conversion error(s)",
            self.stem,
            b.new,
            b.reused,
            s.new,
            s.reused,
            self.errors.len()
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
    /// The maps (`--map`); none is [`DEFAULT_MAPS`].
    pub maps: Vec<String>,
    /// `--force`.
    pub force: bool,
    /// `--dry-run`.
    pub dry_run: bool,
}

/// Parses the arguments after `h2 import halo3`.
pub fn parse(args: &[String]) -> Result<Args, String> {
    let mut a =
        Args { iso: None, data: None, disc: None, maps: Vec::new(), force: false, dry_run: false };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--force" => a.force = true,
            "--dry-run" => a.dry_run = true,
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
        println!("{USAGE}");
        return Ok(());
    }
    let a = parse(args).map_err(|e| anyhow!("{e}\n\n{USAGE}"))?;
    let iso = a.iso.unwrap_or_else(|| crate::repo_root().join("disc").join("halo3.iso"));
    let data = a.data.unwrap_or_else(content::store::default_data_root);
    let maps: Vec<String> = if a.maps.is_empty() {
        DEFAULT_MAPS.iter().map(|m| (*m).to_owned()).collect()
    } else {
        a.maps
    };
    let h2_disc = a
        .disc
        .or_else(|| std::env::var_os("H2_DISC").map(PathBuf::from))
        .unwrap_or_else(|| {
            let beside = iso.with_file_name("halo2.iso");
            if beside.is_file() { beside } else { crate::repo_root().join("disc").join("halo2.iso") }
        });
    let sum = import(
        &Request {
            iso: &iso,
            data: &data,
            h2_disc: &h2_disc,
            maps: &maps,
            force: a.force,
            dry_run: a.dry_run,
        },
        &mut |s| println!("{s}"),
    )?;
    let errors: usize = sum.maps.iter().map(|m| m.errors.len()).sum();
    println!(
        "{} map(s) imported, {errors} conversion error(s); store {}",
        sum.maps.iter().filter(|m| !m.skipped).count(),
        content::store::tags_root(&data).display()
    );
    Ok(())
}

/// The import. `Err` only when nothing could start (the disc or a map
/// unreadable); a tag that fails is in the report and the store.
pub fn import(r: &Request, say: &mut dyn FnMut(String)) -> Result<Summary> {
    crate::safe_out::protect(r.iso);
    let root = content::store::tags_root(r.data);
    let open_image = || File::open(r.iso).map(BufReader::new);
    if r.dry_run {
        for m in r.maps {
            say(format!("would import {m} into {}", root.display()));
        }
        return Ok(Summary::default());
    }
    let globals = halo2_globals(r.h2_disc)?;
    let mut store =
        Store::open_game(Game::Halo3, &root).map_err(|e| anyhow!("{}: {e}", root.display()))?;
    let version = converter_version();
    let stale = store.converter().as_deref() != Some(version.as_str());
    let mut sum = Summary::default();
    for stem in r.maps {
        let source = source_of(stem);
        let file = format!("{}.map", source.stem);
        let bytes = disc::read_file(open_image()?, &format!("{}{file}", disc::MAPS_DIR))
            .with_context(|| format!("reading {file} from {}", r.iso.display()))?;
        let sha: [u8; 32] = Sha256::digest(&bytes).into();
        drop(bytes);
        if !r.force && !stale && store.source_done(source.kind, &sha, &version) {
            let line = MapReport { stem: source.stem, skipped: true, ..MapReport::default() };
            say(line.line());
            sum.maps.push(line);
            continue;
        }
        let mut set = disc::open_set(open_image, &source.stem)
            .with_context(|| format!("opening {} and its shared maps", source.stem))?;
        store.clear_level_errors(&source.stem);
        let mut report = MapReport { stem: source.stem.clone(), ..MapReport::default() };
        bitmaps(&mut store, &source, &mut set, &mut report)?;
        structures(&mut store, &source, &mut set, &globals, &mut report);
        for (key, why) in &report.errors {
            store.record_error(&source.stem, key, why).map_err(|e| anyhow!("{e}"))?;
        }
        say(report.line());
        for (key, why) in &report.errors {
            say(format!("  {key}: {why}"));
        }
        store
            .add_source(&source, &file, &sha, std::slice::from_ref(&source.stem))
            .map_err(|e| anyhow!("{e}"))?;
        sum.maps.push(report);
    }
    store.set_converter(&version).map_err(|e| anyhow!("{e}"))?;
    store.commit().map_err(|e| anyhow!("{e}"))?;
    Ok(sum)
}

/// Every `bitm` of the map, through `h3_assets::store::to_store`.
fn bitmaps<R: std::io::Read + std::io::Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut h3map::resource::MapSet<R>,
    report: &mut MapReport,
) -> Result<()> {
    let play = set.main.play().context("the map's play tag")?;
    let zone = set.main.zone().context("the map's zone tag")?;
    let ids = set.main.tags_of_group(h3map::FourCc::new("bitm").expect("fourcc"));
    let mut pages = Pages::default();
    let mut sink = StoreSink { store, source };
    for id in ids {
        let name = set.main.tag_name(id).unwrap_or("?").to_owned();
        let mut ctx = Ctx { sink: &mut sink, set: &mut *set, play: &play, zone: &zone, pages: &mut pages };
        let done = catch_unwind(AssertUnwindSafe(|| h3_assets::store::to_store(&mut ctx, id)));
        match done {
            Ok(Ok(stored)) => report.bitmaps.add(&stored.outcome),
            Ok(Err(e)) => report.errors.push((bitmap_key(&name), e.to_string())),
            Err(_) => report.errors.push((bitmap_key(&name), "the conversion panicked".into())),
        }
    }
    Ok(())
}

fn bitmap_key(name: &str) -> TagKey {
    h3_assets::store::key(FourCC(*b"bitm"), name)
        .unwrap_or_else(|_| TagKey::new(FourCC(*b"bitm"), format!("{}{name}", Game::Halo3.prefix())))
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
    let names = h1convert::materials::global_materials(&mut map, &meta).map_err(|e| anyhow!("{e}"))?;
    if names.is_empty() {
        return Err(anyhow!("{}: beavercreek.map has no global materials", disc.display()));
    }
    Ok(names)
}

/// Every structure BSP of the map: the `sbsp` and its `ltmp`.
fn structures<R: std::io::Read + std::io::Seek>(
    store: &mut Store,
    source: &Source,
    set: &mut h3map::resource::MapSet<R>,
    globals: &[String],
    report: &mut MapReport,
) {
    let prefix = Game::Halo3.prefix();
    let names = match structure::bsp_names(set) {
        Ok(n) => n,
        Err(e) => {
            let key = structure::key(prefix, FourCC(*b"sbsp"), &source.stem);
            report.errors.push((key, e.to_string()));
            return;
        }
    };
    for (n, name) in names.iter().enumerate() {
        let key = structure::key(prefix, FourCC(*b"sbsp"), name);
        let built = catch_unwind(AssertUnwindSafe(|| {
            let c = structure::convert(set, n, prefix)?;
            c.to_store(globals)
        }));
        let pair = match built {
            Ok(Ok(pair)) => pair,
            Ok(Err(e)) => {
                report.errors.push((key, e.to_string()));
                continue;
            }
            Err(_) => {
                report.errors.push((key, "the conversion panicked".into()));
                continue;
            }
        };
        for b in &pair {
            match store.put_built(source, CONVERTER, b) {
                Ok(o) => report.bsps.add(&o),
                Err(e) => report.errors.push((b.tag.key.clone(), e.to_string())),
            }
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

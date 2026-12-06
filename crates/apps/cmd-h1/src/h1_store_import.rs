//! `h2 import halo1` into the tag store: Halo 1's assets once, its levels as
//! scenarios and BSPs (docs/tools/h1/asset-store.md, "Import CLI",
//! slice 5), and `h2 h1 store status|errors`.
//!
//! Per source, in [`h1store::sources::plan`] order (the disc's maps, then
//! Custom Edition maps by name), the import runs three steps:
//!
//! | Step | Entry | Puts |
//! |---|---|---|
//! | assets | `h1convert::store::to_store`, each tag of a handled group | bitmaps, sounds, models, graphs, skies, text, lens flares, shaders |
//! | objects | `h1objects::to_store::to_store`, each object tag; then `h1objects::globals_sheet::to_store` | weapons, vehicles, bipeds, equipment, scenery, devices and what they reach; the globals sheet and one HUD alarms sheet per unit HUD (docs/tools/h1/assets/global-sounds.md) |
//! | level | `h1convert::level::to_loose` over the level conversion's set | scenario, BSPs, lightmaps and the tags only the level has, then the level's entry |
//!
//! A level whose closure reaches a key that errored or is missing is not
//! entered: the store lists it and the import names the error. The other
//! sources import. Nothing of Halo 2 stands in for a Halo 1 tag that could
//! not convert.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::File;
use std::io::{BufReader, Cursor};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail};
use h1convert::convert::{known, structure_mopp};
use h1convert::shad::StoreTemplates;
use h1convert::store::{Env, h2_group};
use h1map::disc::Disc;
use h1map::{Group, H1Map, Tag, TextDonor};
use h1store::sources::{ce_sources, disc_sources, plan};
use h1store::{
    Error as StoreError, LevelEntry, LevelKind, Outcome, Source, SourceKind, Store, key,
};
use map::FourCC;
use sha2::{Digest, Sha256};
use tags::repo::TagKey;
use xiso::Xiso;

use crate::h1_cmd;

/// The converters' version, recorded in the store: the assets', the
/// objects' and this step's. A source imported under another version is
/// converted again.
pub fn converter_version() -> String {
    format!(
        "{}.{}.{LEVEL_CONVERTER}",
        h1_assets::store::CONVERTER,
        h1objects::to_store::CONVERTER
    )
}

/// Raised when the level step's output changes for the same source.
pub const LEVEL_CONVERTER: u32 = 6;

/// The sandbox a level is native to.
const NATIVE: &str = "halo1";

/// What an import is asked to do.
pub struct Request<'a> {
    /// The Halo 1 disc, if any.
    pub iso: Option<&'a Path>,
    /// Folders of Custom Edition maps, each with its resource maps.
    pub ce: &'a [PathBuf],
    /// The data root; the store is `<data>/tags`.
    pub data: &'a Path,
    /// The Halo 2 disc: the bases the templates and the levels are built on.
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
    /// Not run (the source was imported already, or not asked for).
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
}

impl SourceReport {
    /// The line the import prints.
    pub fn line(&self) -> String {
        let kind = self.kind.as_str();
        let level = match self.level {
            LevelKind::Campaign => "campaign",
            LevelKind::Multiplayer => "multiplayer",
        };
        let c = &self.counts;
        let result = match &self.result {
            LevelResult::Entered => "level imported".to_owned(),
            LevelResult::Refused(why) => format!("level NOT listed ({} error(s))", why.len()),
            LevelResult::Skipped(why) => why.clone(),
        };
        format!(
            "{} ({kind} {level}): keys new {} reused {} variant {} skipped for the disc's {}; {} conversion error(s); {result}",
            self.stem, c.new, c.reused, c.variant, c.disc_wins, self.errors
        )
    }
}

/// What an import did.
#[derive(Clone, Debug, Default)]
pub struct Summary {
    /// Each source, in import order.
    pub sources: Vec<SourceReport>,
    /// Custom Edition maps skipped for the disc's level.
    pub skipped: Vec<h1store::Skipped>,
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
}

/// Whether Halo 2 is extracted into the store at `root` (`extract.toml`).
pub fn halo2_extracted(root: &Path) -> bool {
    root.join("extract.toml").is_file()
}

/// Bytes several readers share.
struct Shared(Arc<Vec<u8>>);

impl AsRef<[u8]> for Shared {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

/// The Halo 2 maps read from the disc, once each.
struct Bases {
    disc: PathBuf,
    files: HashMap<String, Arc<Vec<u8>>>,
}

impl Bases {
    fn map(&mut self, name: &str) -> Result<map::Map<Cursor<Shared>>> {
        if !self.files.contains_key(name) {
            let bytes = h1_cmd::read_h2_map(&self.disc, name)
                .with_context(|| format!("reading {name}.map"))?;
            self.files.insert(name.to_owned(), Arc::new(bytes));
        }
        let bytes = self.files[name].clone();
        map::Map::from_reader(Cursor::new(Shared(bytes))).with_context(|| format!("{name}.map"))
    }
}

/// The Halo 1 map of a source, its file's bytes and SHA-256.
struct Opened {
    h1: H1Map,
    sha: [u8; 32],
    name: String,
    bytes: Vec<u8>,
}

/// The disc, opened once.
struct DiscSource {
    path: PathBuf,
    iso: Xiso<BufReader<File>>,
    disc: Disc,
}

fn open_source(
    disc: Option<&mut DiscSource>,
    s: &Source,
    ce_dirs: &[PathBuf],
    donors: &Arc<Vec<TextDonor>>,
) -> Result<Opened> {
    match s.kind {
        SourceKind::Disc => {
            let d = disc.ok_or_else(|| anyhow!("{}: no Halo 1 disc", s.stem))?;
            let e = d
                .disc
                .map(&s.stem)
                .with_context(|| format!("no map {} on the disc", s.stem))?
                .clone();
            let bytes = d.iso.read(&e)?;
            // P8 bump maps convert through the disc's own palette.
            let h1 = H1Map::from_bytes(&bytes)
                .with_context(|| e.path.clone())?
                .with_bump_palette(d.disc.bump_palette.clone().ok());
            Ok(Opened {
                sha: Sha256::digest(&bytes).into(),
                name: format!("{}.map", s.stem),
                h1,
                bytes,
            })
        }
        SourceKind::Pc | SourceKind::CustomEdition => {
            let file = s.file.as_ref().context("a Custom Edition map has a file")?;
            let bytes = std::fs::read(file).with_context(|| file.display().to_string())?;
            let h1 = open_pc_file(file, &bytes, ce_dirs, donors)?;
            Ok(Opened {
                sha: Sha256::digest(&bytes).into(),
                name: format!("{}.map", s.stem),
                h1,
                bytes,
            })
        }
    }
}

/// A Halo PC or community map file (`bytes`, read from `file`) with its
/// resource maps: its own folder's `bitmaps.map` and `sounds.map` when it
/// has those its tags use, else another of `ce_dirs`' (Halo PC's),
/// borrowed: every tag is found in them by path
/// (`h1store::sources::resource_dir`, `h1map::ResourceMaps::borrowed`).
/// Its text tags come from the folder's `loc.map`, else from `donors`'
/// inline copies by path. What resolves nowhere is a named error when read.
pub fn open_pc_file(
    file: &Path,
    bytes: &[u8],
    ce_dirs: &[PathBuf],
    donors: &Arc<Vec<TextDonor>>,
) -> Result<H1Map> {
    let own = file.parent().unwrap_or(Path::new("."));
    let h1 = H1Map::from_bytes(bytes).with_context(|| file.display().to_string())?;
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (dir, borrowed) =
        h1store::sources::resource_dir(&name, own, ce_dirs, &h1.resource_tags())?;
    let res = if borrowed {
        h1map::ResourceMaps::borrowed(&dir)
    } else {
        h1map::ResourceMaps::dir(&dir)
    };
    Ok(h1.with_resources(res.with_text_donors(donors.clone())))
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
        if !path.is_file() {
            continue;
        }
        let label = match (d.file_name(), d.parent().and_then(Path::file_name)) {
            (Some(n), _) if n != "maps" => format!("{}/ui.map", n.to_string_lossy()),
            (_, Some(p)) => format!("{}/maps/ui.map", p.to_string_lossy()),
            _ => path.display().to_string(),
        };
        match std::fs::read(&path).map_err(anyhow::Error::from).and_then(|b| Ok(H1Map::from_bytes(&b)?)) {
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

/// The folder a Custom Edition path holds its maps in: the folder, or its
/// `maps` folder.
pub fn ce_dir(dir: &Path) -> PathBuf {
    let maps = dir.join("maps");
    if maps.is_dir() { maps } else { dir.to_owned() }
}

/// The import. `Err` only when nothing could start (a disc unreadable, Halo 2
/// not extracted); a level that fails is in the summary and the store.
pub fn import(r: &Request, say: &mut dyn FnMut(String)) -> Result<Summary> {
    let root = content::store::tags_root(r.data);
    if r.need_halo2 && !halo2_extracted(&root) {
        bail!(
            "Halo 2 is not extracted into {}: run `h2 tags extract` first (the Halo 1 levels name Halo 2 templates by key)",
            root.display()
        );
    }
    let mut disc = match r.iso.filter(|p| p.is_file()) {
        Some(p) => {
            crate::safe_out::protect(p);
            let f = File::open(p).with_context(|| format!("opening {}", p.display()))?;
            let mut iso = Xiso::open(BufReader::new(f)).with_context(|| p.display().to_string())?;
            let d = Disc::open(&mut iso)?;
            Some(DiscSource {
                path: p.to_owned(),
                iso,
                disc: d,
            })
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
    let wanted: Vec<&Source> = plan
        .sources
        .iter()
        .filter(|s| r.only.is_empty() || r.only.iter().any(|o| o.eq_ignore_ascii_case(&s.stem)))
        .collect();
    if wanted.is_empty() {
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
    let mut store = Store::open(&root).map_err(|e| anyhow!("{}: {e}", root.display()))?;
    let version = converter_version();
    let stale = store.converter().as_deref() != Some(version.as_str());
    // Errors carry the converters' version; `--force` or a new version
    // drops those of an older one, and what still fails is found again.
    store.start_import(&version, r.force || stale);
    let mut bases = Bases {
        disc: r.h2_disc.to_owned(),
        files: HashMap::new(),
    };
    let mut sum = Summary {
        skipped: plan.skipped.clone(),
        ..Summary::default()
    };
    let mut scripting: Option<Result<Option<h1campaign::Scripting>, String>> = None;
    let mut glyphs = WeaponGlyphs::start(r.data, r.force);
    let donors = if wanted.iter().any(|s| s.kind.is_pc_file()) {
        text_donors(&ce_dirs, disc.as_mut(), say)
    } else {
        Arc::new(Vec::new())
    };
    for s in wanted {
        let opened = match open_source(disc.as_mut(), s, &ce_dirs, &donors) {
            Ok(o) => o,
            Err(e) => {
                let why = format!("{e:#}");
                say(format!("{}: {why}", s.stem));
                sum.sources.push(SourceReport {
                    stem: s.stem.clone(),
                    kind: s.kind,
                    level: s.level,
                    counts: Counts::default(),
                    errors: 1,
                    result: LevelResult::Refused(vec![why]),
                });
                continue;
            }
        };
        // Where a PC-format map's resource references resolve, once, each
        // unresolved one by name.
        if s.kind.is_pc_file() {
            let report = opened.h1.resource_report();
            say(format!("{}: {}", s.stem, report.line()));
            for u in &report.unresolved {
                say(format!("  unresolved: {u}"));
            }
        }
        // Imported already or not, the map's weapons are drawn if the set lacks them.
        glyphs.draw(&opened.h1, &s.stem, say);
        if !r.force
            && !stale
            && store.source_done(s.kind, &opened.sha, &version)
            && !store.retry_level(&s.stem)
        {
            let line = SourceReport {
                stem: s.stem.clone(),
                kind: s.kind,
                level: s.level,
                counts: Counts::default(),
                errors: 0,
                result: LevelResult::Skipped("imported already".into()),
            };
            say(line.line());
            sum.sources.push(line);
            continue;
        }
        let h1_path = disc.as_ref().map(|d| d.path.clone());
        let mut cx = Cx {
            store: &mut store,
            bases: &mut bases,
            source: s,
            opened: &opened,
            h1_path: h1_path.as_deref(),
            h2_disc: r.h2_disc,
            scripting: &mut scripting,
            say,
        };
        let report = cx.source();
        say(report.line());
        for e in match &report.result {
            LevelResult::Refused(w) => w.as_slice(),
            _ => &[],
        } {
            say(format!("  {e}"));
        }
        sum.sources.push(report);
        store
            .add_source(s, &opened.name, &opened.sha, std::slice::from_ref(&s.stem))
            .map_err(|e| anyhow!("{e}"))?;
    }
    glyphs.finish(say)?;
    if r.only.is_empty() {
        store.set_converter(&version).map_err(|e| anyhow!("{e}"))?;
    }
    store.commit().map_err(|e| anyhow!("{e}"))?;
    Ok(sum)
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
    opened: &'a Opened,
    h1_path: Option<&'a Path>,
    h2_disc: &'a Path,
    scripting: &'a mut Option<Result<Option<h1campaign::Scripting>, String>>,
    say: &'a mut dyn FnMut(String),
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

impl Cx<'_> {
    fn source(&mut self) -> SourceReport {
        let mut counts = Counts::default();
        let mut variants: BTreeMap<TagKey, String> = BTreeMap::new();
        let mut errors = 0;
        // This source's errors are found again: one an earlier import
        // recorded, since fixed or no longer reached, refuses nothing.
        self.store.clear_level_errors(&self.source.stem);
        errors += self.assets(&mut counts, &mut variants);
        errors += self.objects(&mut counts, &mut variants);
        let result = self.level(&mut counts, &mut variants);
        SourceReport {
            stem: self.source.stem.clone(),
            kind: self.source.kind,
            level: self.source.level,
            counts,
            errors,
            result,
        }
    }

    /// Each tag of a group the asset converters handle.
    fn assets(&mut self, counts: &mut Counts, variants: &mut BTreeMap<TagKey, String>) -> usize {
        use h1_assets::store::Ctx;
        let h1 = &self.opened.h1;
        let mut ctx = Ctx {
            store: self.store,
            source: self.source,
            map: h1,
        };
        let mut env = match Env::new(&ctx, StoreTemplates::default()) {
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
        let (markers, marker_errors) = h1objects::convert::vehicle_model_markers(h1);
        env.model_markers = markers;
        for e in marker_errors {
            errors += 1;
            (self.say)(format!("  {e}"));
        }
        // A weapon's models draw its rounds counter as the weapon's
        // digits, as the object converter builds them.
        let (rounds, rounds_errors) = h1objects::convert::weapon_model_rounds(h1);
        env.model_rounds = rounds;
        for e in rounds_errors {
            errors += 1;
            (self.say)(format!("  {e}"));
        }
        for tag in h1.tags() {
            let Some(g) = h2_group(tag.group) else {
                continue;
            };
            if self.source.kind.is_pc_file()
                && let Ok(k) = key::key(FourCC(g), &tag.name.to_ascii_lowercase())
                && disc_holds(&mut *ctx.store, &k)
            {
                counts.disc_wins += 1;
                continue;
            }
            match h1convert::store::to_store(&mut ctx, tag, &env) {
                Ok(v) => {
                    for s in v {
                        counts.add(&s.outcome);
                        note_variant(variants, &s.key, &s.outcome);
                    }
                }
                Err(e) => {
                    errors += 1;
                    (self.say)(format!("  {e}"));
                }
            }
        }
        errors
    }

    /// Each object tag, through the object converter.
    fn objects(&mut self, counts: &mut Counts, variants: &mut BTreeMap<TagKey, String>) -> usize {
        let h1 = &self.opened.h1;
        let objects: Vec<([u8; 4], String)> = h1
            .tags()
            .iter()
            .filter(|t| {
                h1objects::h1::OBJECT_TYPES
                    .iter()
                    .any(|g| t.group == Group::new(g))
            })
            .map(|t| (t.group.0.to_be_bytes(), t.name.to_ascii_lowercase()))
            .collect();
        if objects.is_empty() {
            return 0;
        }
        let base_name = self.base_name();
        let base = match self
            .bases
            .map(&base_name)
            .and_then(|mut m| h1objects::base::Base::read(&mut m).map_err(|e| anyhow!("{e}")))
        {
            Ok(b) => b,
            Err(e) => {
                (self.say)(format!("{}: objects: {e:#}", self.source.stem));
                return 1;
            }
        };
        let mut templates = h1objects::to_store::BaseTemplates(&base);
        let mut errors = 0;
        for o in &objects {
            if self.source.kind.is_pc_file()
                && let Ok(k) = key::key(FourCC(o.0), &o.1)
                && disc_holds(self.store, &k)
            {
                counts.disc_wins += 1;
                continue;
            }
            match h1objects::to_store::to_store(
                h1,
                &base,
                &mut templates,
                self.store,
                self.source,
                std::slice::from_ref(o),
            ) {
                Ok(r) => {
                    for (k, out) in &r.tags {
                        counts.add(out);
                        note_variant(variants, k, out);
                    }
                    variants.extend(r.variants);
                }
                Err(e) => {
                    errors += 1;
                    (self.say)(format!("  {e}"));
                }
            }
        }
        // Halo 1's global sounds, grenades and falling damage, and each
        // unit HUD's warning sounds, as sheets a Halo 1 build copies over
        // Halo 2's globals (docs/tools/h1/assets/global-sounds.md).
        match h1objects::globals_sheet::to_store(h1, &base, &mut templates, self.store, self.source) {
            Ok(r) => {
                for (k, out) in &r.tags {
                    counts.add(out);
                    note_variant(variants, k, out);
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

    /// The Halo 2 map a level is built on.
    fn base_name(&self) -> String {
        match self.source.level {
            LevelKind::Campaign => h1campaign::base_for(&self.source.stem).to_owned(),
            LevelKind::Multiplayer => known(&self.source.stem)
                .map_or("beavercreek", |k| k.1)
                .to_owned(),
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
            let _ = self.store.refuse_level(&stem, &keys);
            return LevelResult::Refused(named);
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
        let held = |k: &TagKey| !store.entries(k).is_empty() || store.is_errored_in(&stem, k);
        let tags = match h1convert::level::to_loose(&set, &|k| level_made(k, held(k))) {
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
        };
        match self.store.add_level(entry) {
            Ok(()) => {
                // The sky's cloud layer as the volumetric clouds'
                // (docs/tools/h1/assets/sky.md, "Clouds"). One that does
                // not read is named; the level stands without it.
                let clouds = h1convert::sky_clouds::document(h1, &stem).map_err(|e| e.to_string());
                let put = clouds
                    .and_then(|doc| self.store.put_level_clouds(&stem, doc.as_deref()).map_err(|e| e.to_string()));
                if let Err(e) = put {
                    eprintln!("{stem}: clouds not converted: {e}");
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
                let _ = self.store.refuse_level(&stem, &refused);
                LevelResult::Refused(why)
            }
            Err(e) => self.refuse(&stem, Some(&scenario_key), e.to_string()),
        }
    }

    /// The level's own tags as the conversion makes them.
    fn level_set(&mut self, scenario: &str) -> Result<h1convert::level::LevelSet> {
        let h1 = &self.opened.h1;
        let base_name = self.base_name();
        match self.source.level {
            LevelKind::Multiplayer => {
                let mut base = self.bases.map(&base_name)?;
                let sha = content::Sha256::of(&self.opened.bytes);
                let p = h1_cmd::prepare_mp(h1, sha, &mut base, &base_name)?;
                let mopp = structure_mopp(&p.collision)?;
                Ok(p.level_set(&mut base, &mopp, scenario)?)
            }
            LevelKind::Campaign => {
                if self.source.kind.is_pc_file() {
                    bail!("no campaign conversion reads a Custom Edition map");
                }
                let h1_path = self
                    .h1_path
                    .context("a campaign level needs the Halo 1 disc (its scripts' tables)")?;
                let h2 = self.h2_disc;
                let scripting = self
                    .scripting
                    .get_or_insert_with(|| {
                        h1_cmd::campaign_scripting(h1_path, h2).map_err(|e| format!("{e:#}"))
                    })
                    .as_ref()
                    .map_err(|e| anyhow!("the scripts' tables: {e}"))?;
                let mut base = self.bases.map(&base_name)?;
                let opts = h1_cmd::campaign_options(scripting.as_ref());
                Ok(h1campaign::convert_set(h1, &mut base, &opts)?)
            }
        }
    }

    /// Records the level's error (on its scenario's key when it has one),
    /// lists the level, and gives the result.
    fn refuse(&mut self, stem: &str, scenario: Option<&TagKey>, why: String) -> LevelResult {
        let text = format!("{stem}: {why}");
        if let Some(k) = scenario {
            let _ = self.store.record_error(stem, k, &why);
            let _ = self.store.refuse_level(stem, std::slice::from_ref(k));
        }
        LevelResult::Refused(vec![text])
    }
}

/// Whether a tag the level conversion built is put with the level: the
/// bitmaps and text only this level has (its pickup text, `hmt `
/// included), the characters its actors become, the effects and damage
/// only its scripts name, the item and vehicle collections
/// its netgame equipment and vehicle spawns name (no Halo 1 asset gives
/// them), and the shaders the asset stage leaves to the structure they are
/// drawn on (a layout whose stem the build generates: the glass's clear
/// stem, the terrain's detail program), with the generated stems and passes
/// they name. `held`: the store has the key (or its error) already, so an
/// asset converter made it.
fn level_made(k: &TagKey, held: bool) -> bool {
    !held
        && matches!(
            &k.group.0,
            b"bitm"
                | b"unic"
                | b"shad"
                | b"stem"
                | b"spas"
                | b"hmt "
                | b"itmc"
                | b"vehc"
                | b"char"
                | b"effe"
                | b"jpt!"
        )
}

/// Groups only the level stage makes (no Halo 1 asset converts to them):
/// an error recorded for one is the level's own to find again, never a
/// reason to refuse the level before it runs.
fn only_level_made(g: FourCC) -> bool {
    matches!(&g.0, b"hmt " | b"itmc" | b"vehc" | b"char")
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
            for f in h1objects::refs::scan(h1, data) {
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
// `h2 h1 store status|errors`

/// The usage of `h2 h1 store`.
pub const STORE_USAGE: &str = "usage: h2 h1 store status [--data DIR]
       h2 h1 store errors [--data DIR]

status: the sources imported (file, SHA-256, levels), the levels the store
lists, the keys per group and how many are variants, and the errors.
errors: errors.txt by level: each conversion error with its key, and each
level not listed with the keys its closure reaches. See
docs/tools/h1/asset-store.md.";

/// `h2 h1 store <sub>`.
pub fn run_store(args: &[String]) -> Result<()> {
    let Some((sub, rest)) = args.split_first() else {
        bail!("{STORE_USAGE}");
    };
    let mut data = None;
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--data" => data = Some(PathBuf::from(it.next().context("--data needs a directory")?)),
            "-h" | "--help" => {
                println!("{STORE_USAGE}");
                return Ok(());
            }
            other => bail!("unexpected argument {other}\n\n{STORE_USAGE}"),
        }
    }
    let data = data.unwrap_or_else(content::store::default_data_root);
    let root = content::store::tags_root(&data);
    let store = Store::open(&root).map_err(|e| anyhow!("{}: {e}", root.display()))?;
    match sub.as_str() {
        "status" => print!("{}", status_text(&store)),
        "errors" => print!("{}", errors_text(&store)),
        "-h" | "--help" => println!("{STORE_USAGE}"),
        other => bail!("unknown store command {other}\n\n{STORE_USAGE}"),
    }
    Ok(())
}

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
    for k in &keys {
        *groups.entry(k.group.to_string()).or_default() += 1;
        variants += store.entries(k).iter().filter(|e| e.variant.is_some()).count();
    }
    out.push_str(&format!("keys: {}, variant files: {variants}\n", keys.len()));
    for (g, n) in &groups {
        out.push_str(&format!("  {g:5} {n}\n"));
    }
    let lines = store.error_lines();
    let errors = lines.iter().filter(|l| l.2.is_some()).count();
    let refused = store.refused_levels().len();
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
        let listed = if refused.is_empty() { "listed" } else { "NOT listed" };
        out.push_str(&format!("{level}: {listed}\n"));
        for l in errors.iter().chain(&refused) {
            out.push_str(l);
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
#[path = "h1_store_import_tests.rs"]
mod tests;

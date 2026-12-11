//! `h2 lighting lightmaps`: the GPU lightmap bake of a BSP into its
//! `.h2lm` bundle (gpu-lightmaps.md, "The bake" and "Install"), or with
//! `--census` the bake's inputs counted and nothing written.
//!
//! A bake reads the map as the game serves it: the `h2` binary boots the
//! game to its files (the package set's rewrites over the disc) and hands
//! [`lightmaps`] a [`Serve`] that writes each map out as
//! `game::native_map::write_served` reads it, so the bundle records the
//! checksums and light state the game's loader matches
//! (`crates/apps/cli/src/lightmap_bake.rs`).
use super::{bake, disc, fit};
use super::receivers_mesh::{self, PageInfo, ReceiversInput};
use anyhow::{Context, Result, ensure};
use cli_help::Help;
use light_bake::cache;
use light_bake::mask::{Coverage, Masks};
use light_bake::page_fill::PageFill;
use light_bake::solve::Solved;
use light_bake::transport::Transport;
use light_bake::{BspInput, GpuShare, LightBake, Memory, PageSpec, SunBake, Tier, World};
use level_packs::lightmap_recipe::{self as recipe, BakeOutput};
use std::io::Write;
use std::path::{Path, PathBuf};
use tags::{lighting::bsp_lightmaps, structure::StructureRender};

static HELP: Help = Help {
    name: "h2 lighting lightmaps",
    usage: &[
        "h2 lighting lightmaps MAP... [--bsp N | --all] [OPTIONS]",
        "h2 lighting lightmaps --all [OPTIONS]",
        "h2 lighting lightmaps MAP [--bsp N | --all] --census [--disc ISO]",
    ],
    summary: "Bake the lightmaps of a map's BSPs into .h2lm bundles under the data root, one BSP at a time.",
    commands: &[],
    options: &[
        ("--bsp <N>", "bake only this BSP of the one map (default 0)"),
        ("--all", "bake every BSP of each map; with no MAP, every map on the disc"),
        ("--tier <draft|preview|standard|final>", "page density and ray counts (default: the recipe's tier)"),
        ("--memory <low|balanced|high>", "how much a bake holds at once (default balanced, or the lighting.bake_memory setting)"),
        ("--gpu-share <full|low|menu>", "how much of the GPU the bake takes (default full)"),
        ("--pages <N,N,...>", "with --bsp, not preview: bake only these pages; the rest carry from the newest bundle of another state when it matches, else the whole BSP bakes"),
        ("--resume", "also keep a bundle of the same tier, so a stopped run carries on"),
        ("--drop-caches", "after a BSP bakes, remove its transport and receivers caches (the game reads only the bundle; the next bake of it traces again)"),
        ("--summary <FILE>", "write a TSV row per BSP: map, bsp, tier, seconds, bytes, status"),
        ("--data <DIR>", "the data root (default: the game's)"),
        ("--out <DIR>", "the game image the bake boots to read the maps (default: $H2_IMAGE, then the temp folder)"),
        ("--disc <ISO>", "the disc to read (default: $H2_DISC, then disc/)"),
        ("--census", "count the bake's inputs from the disc and bake nothing"),
    ],
    sections: &[
        ("TIERS", &[
            ("draft, standard, final", "page density 1x, 1x, 1x; more sun rays and path samples each"),
            ("preview", "writes a fast filtered bundle first, then the standard bake over it"),
        ]),
        ("MEMORY AND GPU", &[
            ("low", "one 384 MiB page group at a time"),
            ("balanced, high", "larger groups, shading beside the next group's paths"),
            ("--gpu-share low", "small pieces with rests, holds about 12% of the GPU"),
            ("--gpu-share menu", "pieces of about 4 ms, holds about 80% of the GPU, waits only while the game's frames pass 50 ms"),
        ]),
        ("STATUS", &[
            ("baked", "a bundle was written"),
            ("kept", "a bundle of the same state and a tier at least as high was already there"),
            ("none", "the BSP has no lightmap"),
            ("failed", "the bake failed"),
        ]),
        ("ENVIRONMENT", &[
            ("H2_DISC", "the disc to read (default: disc/)"),
            ("H2_IMAGE", "the game image directory when --out is not given"),
            ("H2_BAKE_PRESSURE", "a file holding the game's frame time; --gpu-share low and menu wait while it is over budget"),
        ]),
    ],
    examples: &[
        "h2 lighting lightmaps lockout",
        "h2 lighting lightmaps lockout --bsp 1 --tier final",
        "h2 lighting lightmaps --all --resume --summary /tmp/bake.tsv",
        "h2 lighting lightmaps lockout --census",
    ],
    see: &["docs/engine/native-render/lighting/gpu-lightmaps.md"],
};

/// The maps on the disc that hold only shared resources and no scenario.
const SHARED_MAPS: [&str; 2] = ["shared", "single_player_shared"];

/// The share of a paced bake's progress the transport's trace takes
/// (light_bake::pace): it traces every surfel's and receiver's rays.
pub(super) const TRANSPORT_SHARE: f32 = 0.4;

/// The summary's header row (`--summary`).
pub const SUMMARY_HEADER: &str = "map\tbsp\ttier\tseconds\tbytes\tstatus";

/// What `h2 lighting lightmaps` was asked.
#[derive(Debug, Default, PartialEq)]
pub struct LightmapArgs {
    /// The maps by name (`05a_deltaapproach`); empty with `--all` for
    /// every map on the disc.
    pub maps: Vec<String>,
    /// Every BSP of each map.
    pub all: bool,
    pub bsp: Option<usize>,
    /// `None`: the recipe's tier.
    pub tier: Option<Tier>,
    /// `None`: [`Memory::default`], or the `lighting.bake_memory` setting
    /// where `h2` reads it (`apps/cli/src/lightmap_bake.rs`).
    pub memory: Option<Memory>,
    /// `None`: [`GpuShare::Full`].
    pub gpu_share: Option<GpuShare>,
    pub census: bool,
    /// Keep a bundle of the same tier of the state too.
    pub resume: bool,
    /// Remove each baked BSP's transport and receivers caches (`--drop-caches`).
    pub drop_caches: bool,
    /// Bake only these pages of the BSP (`--pages`).
    pub pages: Option<Vec<u32>>,
    /// The TSV written a row a BSP.
    pub summary: Option<PathBuf>,
    pub disc: Option<PathBuf>,
    /// The data root; `None`: `content::store::default_data_root`.
    pub data: Option<PathBuf>,
    /// The game image's directory, as `h2 play --out`.
    pub out: Option<PathBuf>,
}

impl LightmapArgs {
    /// The verb's arguments, or `None` for `--help` (printed).
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Option<Self>> {
        let mut o = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            let mut value = |what: &str| -> Result<String> {
                args.next().with_context(|| format!("{arg} needs {what}"))
            };
            match arg.as_str() {
                "--help" | "-h" => {
                    print!("{}", HELP.render());
                    return Ok(None);
                }
                "--all" if !o.all => o.all = true,
                "--census" if !o.census => o.census = true,
                "--resume" if !o.resume => o.resume = true,
                "--drop-caches" if !o.drop_caches => o.drop_caches = true,
                "--bsp" if o.bsp.is_none() => {
                    o.bsp = Some(value("N")?.parse::<usize>().context("--bsp needs N")?)
                }
                "--tier" if o.tier.is_none() => {
                    let t = value("draft, preview, standard or final")?;
                    o.tier = Some(
                        Tier::parse(&t)
                            .with_context(|| format!("--tier {t}: draft, preview, standard or final"))?,
                    );
                }
                "--memory" if o.memory.is_none() => {
                    let m = value("low, balanced or high")?;
                    o.memory = Some(
                        Memory::parse(&m).with_context(|| format!("--memory {m}: low, balanced or high"))?,
                    );
                }
                "--gpu-share" if o.gpu_share.is_none() => {
                    let g = value("full, low or menu")?;
                    o.gpu_share = Some(GpuShare::parse(&g).with_context(|| format!("--gpu-share {g}: full, low or menu"))?);
                }
                "--pages" if o.pages.is_none() => {
                    let list = value("N,N,...")?;
                    let pages = list
                        .split(',')
                        .map(|n| n.trim().parse::<u32>())
                        .collect::<Result<Vec<_>, _>>()
                        .with_context(|| format!("--pages {list}: page indexes, comma separated"))?;
                    ensure!(!pages.is_empty(), "--pages needs at least one page");
                    o.pages = Some(pages);
                }
                "--summary" if o.summary.is_none() => o.summary = Some(value("FILE")?.into()),
                "--disc" if o.disc.is_none() => o.disc = Some(value("ISO")?.into()),
                "--data" if o.data.is_none() => o.data = Some(value("DIR")?.into()),
                "--out" if o.out.is_none() => o.out = Some(value("DIR")?.into()),
                s if !s.starts_with('-') => o.maps.push(map_stem(s)),
                _ if HELP.flags().contains(arg.as_str()) => return Err(HELP.error(format!("{arg} given twice"))),
                _ => return Err(HELP.unknown(&arg)),
            }
        }
        if !o.all && o.maps.is_empty() {
            return Err(HELP.error("name a MAP or pass --all"));
        }
        if o.all && o.bsp.is_some() {
            return Err(HELP.error("--all and --bsp together"));
        }
        if o.bsp.is_some() && o.maps.len() != 1 {
            return Err(HELP.error("--bsp takes one map"));
        }
        if o.census && (o.resume || o.summary.is_some()) {
            return Err(HELP.error("--census bakes nothing: no --resume or --summary"));
        }
        if o.pages.is_some() && (o.bsp.is_none() || o.census) {
            return Err(HELP.error("--pages takes --bsp N and bakes"));
        }
        if o.pages.is_some() && o.tier == Some(Tier::Preview) {
            return Err(HELP.error("--pages is not progressive: no --tier preview"));
        }
        Ok(Some(o))
    }

    /// Takes the `lighting.bake_memory` setting's profile, by name, where
    /// no `--memory` was given; a name no profile has leaves the default.
    pub fn memory_from_setting(&mut self, name: &str) {
        if self.memory.is_none() {
            self.memory = Memory::parse(name);
        }
    }

    /// The maps to bake: those named, else every map on the disc but the
    /// shared ones, which hold no scenario.
    pub fn names(&self) -> Result<Vec<String>> {
        if !self.maps.is_empty() {
            return Ok(self.maps.clone());
        }
        let all = crate::lighting::disc_maps(self.disc.clone())?;
        Ok(disc_names(all.iter().map(String::as_str)))
    }
}

/// A map's name from a name or a disc path: `maps/05a_deltaapproach.map`
/// is `05a_deltaapproach`.
fn map_stem(s: &str) -> String {
    let file = s.rsplit(['/', '\\']).next().unwrap_or(s);
    match file.len().checked_sub(4) {
        Some(n) if file.is_char_boundary(n) && file[n..].eq_ignore_ascii_case(".map") => {
            file[..n].to_owned()
        }
        _ => file.to_owned(),
    }
}

/// The names of the disc's maps at `paths` a bake takes: every one but
/// [`SHARED_MAPS`].
fn disc_names<'a>(paths: impl Iterator<Item = &'a str>) -> Vec<String> {
    paths
        .map(map_stem)
        .filter(|n| !SHARED_MAPS.iter().any(|s| n.eq_ignore_ascii_case(s)))
        .collect()
}

/// A map written out as the game serves it, for one map's bakes; the file
/// is removed when this drops.
pub struct ServedMap(PathBuf);

impl ServedMap {
    pub fn new(path: PathBuf) -> Self {
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for ServedMap {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Writes map `name` as the game serves it, for [`lightmaps`].
pub type Serve<'a> = &'a mut dyn FnMut(&str) -> Result<ServedMap>;

/// How one BSP ended, as the summary writes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Baked,
    /// A bundle of this state at the tier asked (with `--resume`) or above
    /// was there.
    Kept,
    /// The BSP has no lightmap.
    NoLightmap,
    Failed,
}

impl Status {
    fn name(self) -> &'static str {
        match self {
            Status::Baked => "baked",
            Status::Kept => "kept",
            Status::NoLightmap => "none",
            Status::Failed => "failed",
        }
    }
}

/// One summary row: map, BSP (`-` when the map failed before its BSPs were
/// read), tier, seconds, bytes, status.
fn summary_row(map: &str, bsp: Option<usize>, tier: &str, seconds: f64, bytes: u64, status: Status) -> String {
    let bsp = bsp.map_or("-".to_owned(), |b| b.to_string());
    format!("{map}\t{bsp}\t{tier}\t{seconds:.1}\t{bytes}\t{}", status.name())
}

/// The summary TSV, a row written and flushed as each BSP ends so a stopped
/// run keeps what it did; none when not asked for.
struct Summary(Option<std::fs::File>);

impl Summary {
    fn create(path: Option<&Path>) -> Result<Self> {
        let Some(path) = path else { return Ok(Self(None)) };
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
        }
        let mut f = std::fs::File::create(path).with_context(|| format!("create {}", path.display()))?;
        writeln!(f, "{SUMMARY_HEADER}")?;
        Ok(Self(Some(f)))
    }

    fn row(&mut self, map: &str, bsp: Option<usize>, tier: &str, seconds: f64, bytes: u64, status: Status) -> Result<()> {
        if let Some(f) = &mut self.0 {
            writeln!(f, "{}", summary_row(map, bsp, tier, seconds, bytes, status))?;
            f.flush()?;
        }
        Ok(())
    }
}

/// The verb: each map's BSPs `a` picks, baked one at a time (or counted
/// with `--census`). `serve` writes each map as the game serves it; a bake
/// without one is refused, since a bundle of the disc's bytes is not the
/// one the game looks for when packages lay items over the map.
/// `checkout` holds `content/lighting`.
pub fn lightmaps(a: &LightmapArgs, checkout: &Path, mut serve: Option<Serve<'_>>) -> Result<()> {
    ensure!(
        a.census || serve.is_some(),
        "a bake reads the map as the game serves it: run it as `h2 lighting lightmaps`, which boots the game to its files first"
    );
    let names = a.names()?;
    // The GPU share (light_bake::pace): low paces every submission, with
    // the game's frame times read from $H2_BAKE_PRESSURE.
    light_bake::pace::configure_from_env(a.gpu_share.unwrap_or_default());
    let root = a.data.clone().unwrap_or_else(content::store::default_data_root);
    let mut summary = Summary::create(a.summary.as_deref())?;
    let several = a.all || names.len() > 1;
    let mut gpu = None;
    let mut failures = Vec::new();
    for name in &names {
        let started = std::time::Instant::now();
        let served = match serve.as_deref_mut() {
            Some(f) => match f(name) {
                Ok(s) => Some(s),
                Err(e) => {
                    summary.row(name, None, "-", started.elapsed().as_secs_f64(), 0, Status::Failed)?;
                    let e = e.context(format!("{name}: the map the game serves"));
                    if !several {
                        return Err(e);
                    }
                    eprintln!("lightmaps: {e:#}");
                    failures.push(name.clone());
                    continue;
                }
            },
            None => None,
        };
        if served.is_some() {
            println!("lightmaps: {name}: served map written in {:.1} s", started.elapsed().as_secs_f64());
        }
        let map = MapBake {
            name,
            a,
            root: &root,
            checkout,
            served: served.as_ref(),
        };
        match map.run(several, &mut gpu, &mut summary) {
            Ok(failed) => failures.extend(failed),
            Err(e) => {
                summary.row(name, None, "-", started.elapsed().as_secs_f64(), 0, Status::Failed)?;
                if !several {
                    return Err(e);
                }
                eprintln!("lightmaps: {name}: {e:#}");
                failures.push(name.clone());
            }
        }
    }
    ensure!(
        failures.is_empty(),
        "{} failed: {}",
        failures.len(),
        failures.join(", ")
    );
    Ok(())
}

/// One map's BSPs, read from `served` when given, else from the disc.
struct MapBake<'a> {
    name: &'a str,
    a: &'a LightmapArgs,
    root: &'a Path,
    checkout: &'a Path,
    served: Option<&'a ServedMap>,
}

impl MapBake<'_> {
    /// Bakes or counts each BSP. With `several`, a BSP that fails is a
    /// summary row and a name in the result and the next goes on; an error
    /// is the map's, or with one BSP, the BSP's.
    fn run(&self, several: bool, gpu: &mut Option<gfx::GfxContext>, summary: &mut Summary) -> Result<Vec<String>> {
        let (name, a) = (self.name, self.a);
        let opening = std::time::Instant::now();
        let (mut map, mut files) = match self.served {
            Some(s) => crate::bitmap::open_with_disc_shared(s.path(), a.disc.clone())?,
            None => crate::bitmap::open(name, a.disc.clone())?,
        };
        let pairs = bsp_lightmaps(&mut map)?;
        let indices: Vec<usize> = match (a.bsp, a.all) {
            (Some(b), _) => vec![b],
            (None, true) => (0..pairs.len()).collect(),
            (None, false) => vec![0],
        };
        // The palette the map's palettised cutouts are read through.
        let palette = (!a.census).then(|| crate::lighting::scene_palette(a.disc.clone())).flatten();
        println!("lightmaps: {name}: map opened in {:.1} s (open, BSP list, palette)", opening.elapsed().as_secs_f64());
        let mut failed = Vec::new();
        for bsp_index in indices {
            let &(bsp_tag, ltmp) = pairs
                .get(bsp_index)
                .with_context(|| format!("BSP {bsp_index} outside {} scenario BSPs", pairs.len()))?;
            let Some(ltmp) = ltmp else {
                ensure!(a.all, "BSP {bsp_index} has no lightmap");
                println!("lightmaps: {name} BSP {bsp_index}: no lightmap");
                summary.row(name, Some(bsp_index), "-", 0.0, 0, Status::NoLightmap)?;
                continue;
            };
            if a.census {
                let bsp = StructureRender::read(&mut map, bsp_tag)?;
                let input = receivers_mesh::load(&mut map, &mut files, bsp_index, &bsp, ltmp)?;
                print!("{}", receivers_mesh::census(name, bsp_index, &input));
                continue;
            }
            if gpu.is_none() {
                let device = std::time::Instant::now();
                *gpu = Some(gfx::GfxContext::headless().context("no GPU device for the bake")?);
                println!("lightmaps: {name}: GPU device {:.1} s", device.elapsed().as_secs_f64());
            }
            let ctx = gpu.as_ref().expect("the device just made");
            let started = std::time::Instant::now();
            let asked = a.tier.map_or("the recipe's tier", |t| t.name());
            println!("lightmaps: {name} BSP {bsp_index}: baking at {asked}");
            let bake = Bake {
                name,
                bsp_index,
                bsp_tag,
                ltmp,
                tier: a.tier,
                memory: a.memory.unwrap_or_default(),
                root: self.root,
                checkout: self.checkout,
                resume: a.resume,
                drop_caches: a.drop_caches,
                pages: a.pages.as_deref(),
                palette: palette.as_ref(),
            };
            light_bake::pace::begin();
            let done = bake_one(&mut map, &mut files, &bake, &ctx.device, &ctx.queue);
            let seconds = started.elapsed().as_secs_f64();
            if let Some(paced) = light_bake::pace::summary() {
                println!("lightmaps: {name} BSP {bsp_index}: {paced}");
            }
            match done {
                Ok(done) => {
                    let status = if done.output.kept_higher { Status::Kept } else { Status::Baked };
                    let tier = done.output.tier.name();
                    println!("{}", done.line);
                    println!(
                        "lightmaps: {name} BSP {bsp_index} {tier}: {} in {seconds:.1} s, {} bytes",
                        status.name(),
                        done.output.bytes
                    );
                    summary.row(name, Some(bsp_index), tier, seconds, done.output.bytes, status)?;
                }
                Err(e) => {
                    let tier = a.tier.map_or("-", |t| t.name());
                    summary.row(name, Some(bsp_index), tier, seconds, 0, Status::Failed)?;
                    if !several {
                        return Err(e);
                    }
                    eprintln!("lightmaps: {name} BSP {bsp_index}: failed in {seconds:.1} s: {e:#}");
                    failed.push(format!("{name} BSP {bsp_index}"));
                }
            }
        }
        Ok(failed)
    }
}

/// One BSP's bake: which, at what tier, and where it is written.
pub(super) struct Bake<'a> {
    pub(super) name: &'a str,
    pub(super) bsp_index: usize,
    pub(super) bsp_tag: map::TagId,
    pub(super) ltmp: map::TagId,
    /// `None`: the recipe's tier.
    pub(super) tier: Option<Tier>,
    pub(super) memory: Memory,
    pub(super) root: &'a Path,
    /// Where `content/lighting` is: the checkout's top.
    pub(super) checkout: &'a Path,
    /// Keep a bundle of the same tier of this state too (`--resume`).
    pub(super) resume: bool,
    /// Remove the BSP's transport and receivers caches once it is baked (`--drop-caches`).
    pub(super) drop_caches: bool,
    /// Bake only these pages (`--pages`).
    pub(super) pages: Option<&'a [u32]>,
    /// The disc executable's scene palette, for palettised cutouts.
    palette: Option<&'a [u32; 256]>,
}

/// What [`tidy`] removed.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Freed {
    pub(super) files: u64,
    pub(super) bytes: u64,
}

/// A staged file (`*.tmp`) untouched this long is a stopped bake's: a live
/// write touches its file all the time.
const STALE_TMP: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// After `kept` (a bundle just written) is in place, removes from its
/// directory the bundles it replaces (`Bundle::superseded`: our older
/// states of the BSP), staged `*.tmp` files a stopped bake left (untouched
/// for [`STALE_TMP`]) and, with `drop_caches`, the transport and receivers
/// caches. A BSP's directory otherwise grows by a bundle a state and keeps
/// caches of up to a GB the game never reads. Failures to remove are
/// skipped: the bake has its bundle.
pub(super) fn tidy(kept: &Path, drop_caches: bool) -> Freed {
    let mut freed = Freed::default();
    let Some(dir) = kept.parent() else { return freed };
    let mut gone = |p: &Path| {
        let bytes = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
        if std::fs::remove_file(p).is_ok() {
            freed.files += 1;
            freed.bytes += bytes;
        }
    };
    for p in level_packs::lightmap_bundle::Bundle::superseded(kept).unwrap_or_default() {
        gone(&p);
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return freed };
    let now = std::time::SystemTime::now();
    for p in entries.flatten().map(|e| e.path()) {
        let Some(file) = p.file_name().and_then(|f| f.to_str()) else { continue };
        let stale_tmp = file.ends_with(".tmp")
            && std::fs::metadata(&p).and_then(|m| m.modified()).is_ok_and(|m| now.duration_since(m).is_ok_and(|age| age >= STALE_TMP));
        let cache = drop_caches && (file == light_bake::cache::FILE || (file.starts_with("receivers-") && file.ends_with("x.h2gi")));
        if stale_tmp || cache {
            gone(&p);
        }
    }
    freed
}

/// The seconds each step of a bake's read took, printed as `, name X s`.
struct Phases {
    lap: std::time::Instant,
    steps: Vec<(&'static str, f64)>,
}

impl Phases {
    fn start() -> Self {
        Self { lap: std::time::Instant::now(), steps: Vec::new() }
    }

    /// Ends the step `name` here and starts the next.
    fn lap(&mut self, name: &'static str) {
        let now = std::time::Instant::now();
        self.steps.push((name, now.duration_since(self.lap).as_secs_f64()));
        self.lap = now;
    }
}

impl std::fmt::Display for Phases {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (name, seconds) in &self.steps {
            write!(f, ", {name} {seconds:.1} s")?;
        }
        Ok(())
    }
}

/// The boot's seconds to the VFS, which `h2 lighting lightmaps` records
/// (`set_boot_seconds`); "-" when the map was read without a boot.
static BOOT_SECONDS: std::sync::Mutex<Option<f64>> = std::sync::Mutex::new(None);

/// Records how long the boot took to mount the VFS.
pub fn set_boot_seconds(seconds: f64) {
    *BOOT_SECONDS.lock().unwrap_or_else(|e| e.into_inner()) = Some(seconds);
}

fn boot_phase() -> String {
    match *BOOT_SECONDS.lock().unwrap_or_else(|e| e.into_inner()) {
        Some(s) => format!("{s:.1} s"),
        None => "-".to_owned(),
    }
}

/// What [`bake_one`] wrote, and the line the verb prints for it.
pub(super) struct Done {
    pub(super) output: BakeOutput,
    pub(super) line: String,
}

/// Whether a bundle of tier `held` of the state stands for a bake at
/// `tier`: one of a higher tier always, one of the same tier when resuming.
pub(super) fn keeps(held: &str, tier: recipe::Tier, resume: bool) -> bool {
    let (held, asked) = (recipe::Tier::rank(held), recipe::Tier::rank(tier.name()));
    held > asked || (resume && held == asked)
}

/// Bakes one BSP of `map` into its bundle under the state hash of its
/// recipe and lights. A bundle of a higher tier of the same state is kept
/// (and with `resume` one of the same tier), before the BSP's geometry is
/// read.
fn bake_one(
    map: &mut crate::lighting::Cache,
    files: &mut assets::ResourceFiles,
    b: &Bake,
    device: &light_bake::wgpu::Device,
    queue: &light_bake::wgpu::Queue,
) -> Result<Done> {
    let (name, bsp_index) = (b.name, b.bsp_index);
    let mut phases = Phases::start();
    let bsp = StructureRender::read(map, b.bsp_tag).with_context(|| format!("{name} BSP {bsp_index}: reading the structure BSP (clusters, instance definitions)"))?;
    // A level converted from another game bakes through the source that
    // claims its materials (gpu-lightmaps.md, "Other games").
    let shaders = scenario_edit::geometry::bsp_shaders(map, bsp.tag).with_context(|| format!("{name} BSP {bsp_index}: reading the BSP's shader list"))?;
    let tags = super::level_bake::material_tags(map, &shaders);
    phases.lap("structure");
    if let Some(source) = light_bake::level::claiming(&tags) {
        println!("{name} BSP {bsp_index}: baked as {}", source.name());
        return super::level_bake::bake(map, files, b, &bsp, source.as_ref(), &tags, device, queue);
    }
    let started = std::time::Instant::now();
    let map_name = map.header().name.clone();
    // The native map's checksum names the bundle, not the image's
    // (`tags::bake_lights::native_map_checksum`).
    let map_checksum = tags::bake_lights::native_map_checksum(b.root, &map_name, map.header().checksum);
    let structure_checksum = bsp.checksum;
    // The recipe over the package stack, and the light state after patches.
    let resolved = recipe::resolve(&recipe::stack(b.checkout, b.root), &map_name);
    for problem in &resolved.problems {
        eprintln!("{name} BSP {bsp_index}: recipe: {problem}; skipped");
    }
    let rcp = resolved.recipe;
    // Preview is progressive: its bake is written at once, then the
    // Standard bake of the state replaces it (gpu-lightmaps.md,
    // "Progressive bakes"). What is kept and reported is the Standard.
    let asked = b.tier.unwrap_or_else(|| rcp.tier.into());
    let progressive = asked == Tier::Preview;
    let tier = if progressive { Tier::Standard } else { asked };
    let lights = tags::bake_lights::read(map).context("the scenario's skies and light fixtures")?;
    let state_hash = recipe::state_hash(&recipe::StateInputs {
        recipe: &rcp,
        map_checksum,
        structure_checksum,
        lights: &lights,
        version: light_bake::BAKE_VERSION,
    });
    let bsp_u16 = u16::try_from(bsp_index).context("BSP index past u16")?;
    let path = level_packs::lightmap_bundle::path_for(b.root, &map_name, bsp_u16, &state_hash);
    // A bundle of this state that stands for the bake is kept, and nothing
    // is read or baked.
    phases.lap("state hash");
    let held = level_packs::lightmap_bundle::Bundle::read_manifest(&path)
        .ok()
        .filter(|m| keeps(&m.tier, tier.into(), b.resume))
        // A kept bundle with no live bounce file beside it, or one the game
        // would not take (it does not read in this version, or it is
        // another bundle's), is baked again: the file comes from this bake
        // (`write_live_bounce`), and Dynamic needs it (dynamic-live-gi.md,
        // "Made on its own").
        .filter(|m| {
            let beside = level_packs::live_bounce::LiveBounce::path_beside(&path);
            beside.is_file() && level_packs::live_bounce::LiveBounce::read(&beside).is_ok_and(|lb| lb.state_hash == m.state_hash)
        })
        .map(|m| m.tier);
    if let Some(held) = held {
        let bytes = std::fs::metadata(&path).map_or(0, |m| m.len());
        return Ok(Done {
            line: format!(
                "{name} BSP {bsp_index}: the {held} bundle of this state is kept; {} not baked\n  {}",
                tier.name(),
                path.display()
            ),
            output: BakeOutput {
                path,
                state_hash,
                tier: tier.into(),
                seconds: started.elapsed().as_secs_f64(),
                bytes,
                kept_higher: true,
            },
        });
    }
    phases.lap("bundle check");
    let input = receivers_mesh::load(map, files, bsp_index, &bsp, b.ltmp).with_context(|| format!("{name} BSP {bsp_index}: reading the lightmap receivers"))?;
    phases.lap("receivers");
    let level = disc::load(map, files, bsp_index, &bsp, b.ltmp, b.palette).with_context(|| format!("{name} BSP {bsp_index}: reading the level's geometry, lights and materials"))?;
    let disc::Level {
        tris,
        water,
        materials,
        geometry,
        sources,
        sun_ids,
        receivers,
        targets,
        flagged,
        lookup,
        receiver_level,
        ..
    } = level;
    phases.lap("geometry");
    let mut world = World::new(tris, materials, &geometry);
    world.water = water;
    let coverage: Vec<Coverage> = (0..geometry.shaders.len()).map(|m| geometry.sampled(m)).collect();
    let masks = Masks::new(&coverage);
    phases.lap("world");
    let pages: Vec<PageSpec> = input.pages.iter().map(page_spec).collect();
    let mut suns = suns(&input);
    // The cache sits beside the bundle.
    let dir = path
        .parent()
        .map(Path::to_path_buf)
        .context("the bundle's directory")?;
    let key = cache::Key {
        map: map_name.clone(),
        map_checksum,
        bsp: u32::from(bsp_u16),
        structure_checksum,
    };
    // The transport and the fit of the first open, once, cached. A cache
    // whose trace reads but whose fit does not (`cache::TRACE_SINCE`) is
    // fitted again on its transport: the trace is never redone for it.
    let cached = load_cache(&dir, &key, name, bsp_index)
        .filter(|(t, _)| same_receivers(t, receivers.len(), name, bsp_index));
    phases.lap("cache");
    println!("{name} BSP {bsp_index}: read phases: boot {}{phases}", boot_phase());
    // A paced bake's progress (light_bake::pace): the transport traced
    // takes the first TRANSPORT_SHARE of it, a fit alone a little.
    let (transport, baseline, bake_from) = match cached {
        Some((t, Some(fit))) => (t, fit, 0.0),
        prior => {
            let config = fit::Config {
                flagged,
                ..fit::Config::default()
            };
            let prior = prior.map(|(t, _)| t);
            let bake_from = if prior.is_some() { 0.05 } else { TRANSPORT_SHARE };
            let span = light_bake::pace::span(0.0, bake_from);
            let gpu = Some((device, queue));
            // The page receivers (resolved into their cache) read the
            // geometry and the pages, never the transport or the fit: they
            // run beside both, so the wall time is the longer of the two
            // (live-gi.md, "Transport, offline"). A failure leaves
            // the bake to resolve them itself.
            let prep = light_bake::ReceiversPrep {
                recipe: &rcp,
                world: &world,
                masks: &masks,
                mesh: &input.mesh,
                pages: &pages,
                cache: &dir,
            };
            let t = std::thread::scope(|s| {
                let receivers_done = s.spawn(|| {
                    let at = std::time::Instant::now();
                    match light_bake::prepare_receivers(&prep, tier, device, queue) {
                        Ok(()) => println!("{name} BSP {bsp_index}: receivers resolved beside the transport and fit in {:.1} s", at.elapsed().as_secs_f64()),
                        Err(e) => eprintln!("{name} BSP {bsp_index}: receivers not prepared beside the transport: {e:#}; the bake resolves them"),
                    }
                });
                let t = bake::trace_and_fit(&world, &sources, receivers, &|p| lookup.cluster(p).map(|c| c as u32), &targets, &config, prior, gpu);
                receivers_done.join().unwrap_or_else(|e| std::panic::resume_unwind(e));
                t
            })
            .with_context(|| format!("{name} BSP {bsp_index}: transport and fit"))?;
            drop(span);
            let written = std::time::Instant::now();
            write_cache(&dir, &key, &t.transport, &t.baseline)?;
            println!(
                "{name} BSP {bsp_index}: transport {:.1} s, fit {:.1} s, cache written in {:.1} s to {}",
                t.trace.as_secs_f64(),
                t.fit.as_secs_f64(),
                written.elapsed().as_secs_f64(),
                dir.display()
            );
            println!("{name} BSP {bsp_index}: fit phases: {}", bake::fit_phases(&t.fitted));
            if let Some(phases) = &t.phases {
                println!("{name} BSP {bsp_index}: transport phases: {phases}");
            }
            (t.transport, t.baseline, bake_from)
        }
    };
    // The fit's light in page units (gpu-lightmaps.md, "Units"): the
    // arm draws the bundle where the retail page's 0 to 1 sample was.
    let light = baseline.page_light(rcp.sky_gain);
    // The fill: the light retail holds that the fitted sources leave out,
    // per receiver, on the pages' `ambient` (live-gi.md, "Calibration and
    // the fill"), times the recipe's `fill`.
    let fill = PageFill::new(&transport.receivers, &baseline.page_fill(rcp.fill), receiver_level, &pages);
    for gap in fitted_suns(&mut suns, &sun_ids, &light.suns) {
        eprintln!("{name} BSP {bsp_index}: {gap}");
    }
    // The placed lights at their definition's fitted strength: the paths'
    // hits take them and each texel their direct light (`light_bake::placed`).
    let placed: Vec<LightBake> = sources
        .lights
        .iter()
        .map(|l| LightBake {
            light: l.clone(),
            colour: light.lights.get(l.definition as usize).copied().unwrap_or([0.0; 3]),
        })
        .collect();
    for m in &mut world.materials {
        if let Some(g) = m.glow {
            let k = light.glows.get(g as usize).copied().unwrap_or([0.0; 3]);
            m.emission = std::array::from_fn(|c| m.emission[c] * k[c]);
        }
    }
    let solved = Solved {
        surfel: light.surfels,
        ..Solved::default()
    };
    // The recipe's sky gain on the fitted sky.
    let sky_fit = light.sky;
    // A path's escaping ray takes the fitted radiance of the nearest bin
    // of the sky of the cluster it left from. A ray whose origin is in
    // no cluster, or in one with no sky, is counted and reported.
    let sky_misses = std::sync::atomic::AtomicU64::new(0);
    let sky = |origin: light_bake::V3, dir: light_bake::V3| {
        match lookup
            .cluster(origin)
            .and_then(|c| sources.cluster_sky.get(c).copied().flatten())
        {
            Some(k) => cache::sky_radiance(&transport.sky_dirs, &sky_fit, k, dir),
            None => {
                sky_misses.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                [0.0; 3]
            }
        }
    };
    let sky_fitted = sky_fit.iter().any(|v| v.iter().any(|&c| c > 0.0));
    // The same sky for the GPU's paths: a texel's sky by the cluster of
    // its centre lifted off the surface (`gpu_paths::texel_sky_point`), a
    // hit's by its triangle's cluster (`light_bake::gpu_paths::SkyTable`).
    let texel_sky = |p: light_bake::V3| {
        lookup
            .cluster(p)
            .and_then(|c| sources.cluster_sky.get(c).copied().flatten())
    };
    let bake_input = BspInput {
        map: &map_name,
        map_checksum,
        structure_checksum,
        bsp: bsp_u16,
        recipe: &rcp,
        state_hash,
        world: &world,
        masks: &masks,
        mesh: &input.mesh,
        pages: &pages,
        suns: &suns,
        lights: &placed,
        transfer: light.transfer,
        sky: &sky,
        sky_table: Some(light_bake::gpu_paths::SkyTable {
            dirs: &transport.sky_dirs,
            radiance: &sky_fit,
            cluster_sky: &sources.cluster_sky,
            texel_sky: &texel_sky,
        }),
        fill: Some(&fill),
        receivers_cache: Some(&dir),
    };
    let cache = Some((&transport, &solved));
    let span = light_bake::pace::span(bake_from, 1.0);
    // Some pages only: the bundle before this state's is read now (writing
    // this one removes it) and its other pages carried over.
    let partial = match b.pages.filter(|_| !progressive) {
        Some(list) => partial_plan(&path, bsp_u16, suns.len(), tier.density(&rcp), list, &pages)
            .inspect_err(|why| println!("{name} BSP {bsp_index}: {why}; baking the whole BSP"))
            .ok(),
        None => None,
    };
    // The live sun's bounce beside the bundle (live-bounce.md, "The live
    // sun's bounce") is made from the transport, the fit and the level
    // alone, beside the pages' bake: that waits on the device more than on
    // the cores. The file is written once the bundle is.
    let live = LiveInputs {
        bundle: &path,
        transport: &transport,
        world: &world,
        baseline: &baseline,
        sky_gain: rcp.sky_gain,
        fill: rcp.fill,
        gain: baseline.gain,
        sun: suns.first(),
        sun_ids: &sun_ids,
        sources: &sources,
        pages: &pages,
        mesh: &input.mesh,
        level: receiver_level,
        state_hash,
    };
    let (baked, (live_made, live_seconds)) = std::thread::scope(|s| {
        let making = s.spawn(|| {
            let live_started = std::time::Instant::now();
            (make_live_bounce(&live), live_started.elapsed())
        });
        let baked = if let Some((only, _)) = &partial {
            light_bake::bake_bsp_pages(&bake_input, tier, b.memory, only, device, queue, cache)
        } else if progressive {
            light_bake::bake_bsp_progressive(&bake_input, b.memory, device, queue, cache, |preview| {
                preview.bundle.write(&path).with_context(|| format!("write {}", path.display()))?;
                println!(
                    "{name} BSP {bsp_index}: preview {:.1} s, written; refining to standard
  phases, memory {}: {}",
                    preview.seconds, preview.memory, preview.phases
                );
                Ok(())
            })
        } else {
            light_bake::bake_bsp(&bake_input, tier, b.memory, device, queue, cache)
        }
        .with_context(|| format!("{name} BSP {bsp_index}"))?;
        anyhow::Ok((baked, making.join().unwrap_or_else(|e| std::panic::resume_unwind(e))))
    })?;
    drop(span);
    let mut baked = baked;
    let mut carried_line = String::new();
    if let (Some((_, previous)), Some(only)) = (&partial, &baked.only) {
        let all: Vec<(u32, [u32; 2])> = pages.iter().map(|p| (p.index, p.size.map(|v| v * tier.density(&rcp)))).collect();
        let n = baked
            .bundle
            .carry_pages_from(previous, &all)
            .map_err(|e| anyhow::anyhow!("{name} BSP {bsp_index}: {e}"))?;
        carried_line = format!("\n  baked {} of {} pages ({:?}); {n} carried from the bundle before it", only.len(), all.len(), only);
    } else if partial.is_some() {
        // The receivers' cache was being written: the bake was whole.
        println!("{name} BSP {bsp_index}: the receivers' cache was not there yet; the whole BSP baked");
    }
    // `Bundle::write` stages the file beside its target and renames it.
    baked
        .bundle
        .write(&path)
        .with_context(|| format!("write {}", path.display()))?;
    let live_line = made_line(
        live_made.and_then(|made| write_live_bounce(&live, made, &baked.bundle.manifest.packed, tier.density(&rcp))),
        name,
        bsp_index,
    );
    println!("{name} BSP {bsp_index}: live bounce {:.1} s, made beside the bake", live_seconds.as_secs_f64());
    let freed = tidy(&path, b.drop_caches);
    if freed.files > 0 {
        println!("{name} BSP {bsp_index}: removed {} files, {} bytes (bundles it replaces, stopped bakes' parts{})", freed.files, freed.bytes, if b.drop_caches { ", caches" } else { "" });
    }
    let bytes = std::fs::metadata(&path)?.len();
    let mut line = format!(
        "{name} BSP {bsp_index}: {} {:.1} s ({:.1} s with the read), {} pages, {} texels, {} samples, {bytes} bytes, paths {} ({} of {} pages on the GPU), sky {}, state {state_hash}\n  {}",
        tier.name(),
        baked.seconds,
        started.elapsed().as_secs_f64(),
        baked.pages,
        baked.texels,
        baked.samples,
        baked.tail,
        baked.gpu_pages,
        baked.pages,
        if sky_fitted { "fitted" } else { "dark (no fitted radiance)" },
        path.display()
    );
    line.push_str(&carried_line);
    line.push_str(&format!(
        "\n  charts: {} repacked at {:.2} texels a metre, {} pages on retail's layout",
        baked.packed_charts, baked.texels_per_metre, baked.kept_pages
    ));
    line.push_str(&format!("\n  phases, memory {}: {}", baked.memory, baked.phases));
    if baked.held_footprints > 0 {
        line.push_str(&format!(
            "\n  {} texels' footprints drawn in to their triangle (almost no UV area for their size)",
            baked.held_footprints
        ));
    }
    if baked.edge_texels > 0 {
        line.push_str(&format!(
            "\n  {} chart edge texels sampled at their triangle's nearest point",
            baked.edge_texels
        ));
    }
    if baked.skyless_texels > 0 {
        line.push_str(&format!(
            "\n  {} texels lie in no cluster with a sky; they took the BSP's main sky",
            baked.skyless_texels
        ));
    }
    line.push_str(&live_line);
    let misses = sky_misses.load(std::sync::atomic::Ordering::Relaxed);
    if misses > 0 {
        line.push_str(&format!(
            "\n  {misses} sky rays left from no cluster with a sky and took no sky light"
        ));
    }
    Ok(Done {
        line,
        output: BakeOutput {
            path,
            state_hash,
            tier: tier.into(),
            seconds: baked.seconds,
            bytes,
            kept_higher: false,
        },
    })
}

/// What a bake of some pages needs: the pages to bake and the newest
/// bundle of the BSP of another state to carry the rest from; or why it
/// cannot (the whole BSP is baked then).
fn partial_plan(
    path: &Path,
    bsp: u16,
    suns: usize,
    density: u32,
    list: &[u32],
    specs: &[PageSpec],
) -> Result<(std::collections::BTreeSet<u32>, level_packs::lightmap_bundle::Bundle), String> {
    use level_packs::lightmap_bundle::Bundle;
    let only: std::collections::BTreeSet<u32> = list.iter().copied().filter(|i| specs.iter().any(|s| s.index == *i)).collect();
    if only.is_empty() {
        return Err("no page asked for is a page of this BSP".into());
    }
    let dir = path.parent().ok_or("the bundle has no directory")?;
    let mut found: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p != path && p.extension().is_some_and(|e| e == "h2lm"))
        .filter_map(|p| Some((std::fs::metadata(&p).ok()?.modified().ok()?, p)))
        .collect();
    found.sort();
    let (_, newest) = found.pop().ok_or("there is no bundle of another state to carry pages from")?;
    let manifest = Bundle::read_manifest(&newest).map_err(|e| format!("the bundle before it: {e}"))?;
    if let Some(why) = Bundle::carry_refusal(&manifest, bsp, suns, density as u8) {
        return Err(why);
    }
    let previous = Bundle::read(&newest).map_err(|e| format!("the bundle before it: {e}"))?;
    Ok((only, previous))
}

fn page_spec(p: &PageInfo) -> PageSpec {
    PageSpec {
        index: p.index,
        size: p.size,
    }
}

/// Sets each sun's strength to the fit's scale for it (`fitted`, in the
/// transport's sun order, page units). `ids` holds each of the fit's suns'
/// scenario sky index and index within that sky (`disc::Level::sun_ids`);
/// a bake sun is the fit's with the same pair. The sky's own colour times
/// power is not the strength: its scale is the source game's (03a's about
/// 47, a converted Halo 1 sky's about 1).
///
/// The receivers and the fit both take a cluster's sky from the lighting
/// selector (`solver::bsp_sky_lights`, 0x00130f60), so every sun a receiver
/// can pick is fitted. A sun the fit still has none of (a cache whose
/// suns do not match) is left out of the bake, and its gap is returned to
/// be logged: its own colour is in the source game's units, not the page's.
pub(super) fn fitted_suns(suns: &mut Vec<SunBake>, ids: &[(usize, usize)], fitted: &[light_bake::V3]) -> Vec<String> {
    let mut gaps = Vec::new();
    suns.retain_mut(|s| {
        let id = (s.sky as usize, s.light as usize);
        match ids.iter().position(|&i| i == id).and_then(|k| fitted.get(k)) {
            Some(&k) => {
                s.colour = k;
                true
            }
            None => {
                gaps.push(format!(
                    "sky {} light {} is not among the fit's {} suns; left out of the bake",
                    s.sky,
                    s.light,
                    fitted.len()
                ));
                false
            }
        }
    });
    gaps
}

fn suns(input: &ReceiversInput) -> Vec<SunBake> {
    input
        .suns
        .iter()
        .map(|s| SunBake {
            sky: s.sky_index as u32,
            light: s.within as u32,
            direction: s.direction,
            colour: s.colour,
        })
        .collect()
}

/// [`make_live_bounce`] then [`write_live_bounce`]: the file's line for a
/// bake's output, and its failure on stderr. The converted Halo 3 level's
/// bake takes this (`level_bake`); the Halo 2 bake makes its file beside
/// the bake ([`bake_one`]).
pub(super) fn live_bounce_line(l: &LiveInputs, packed: &[level_packs::lightmap_bundle::ChartRemap], scale: u32, name: &str, bsp_index: usize) -> String {
    made_line(make_live_bounce(l).and_then(|made| write_live_bounce(l, made, packed, scale)), name, bsp_index)
}

/// [`write_live_bounce`]'s line for a bake's output, and its failure on
/// stderr.
fn made_line(written: Result<Option<String>>, name: &str, bsp_index: usize) -> String {
    match written {
        Ok(Some(said)) => format!("\n  live bounce: {said}"),
        Ok(None) => "\n  live bounce: none (no sun)".to_string(),
        Err(e) => {
            eprintln!("{name} BSP {bsp_index}: live bounce not written: {e:#}");
            String::new()
        }
    }
}

/// What the live sun's bounce file is made from ([`make_live_bounce`]).
pub(super) struct LiveInputs<'a> {
    /// The bundle the file goes beside.
    pub(super) bundle: &'a Path,
    pub(super) transport: &'a Transport,
    /// The level, for the lamp taps' and the keys' shadow rays.
    pub(super) world: &'a World<'a>,
    /// The fit, whose sky, glows, placed lights, fill and receivers light
    /// Bright Dynamic (dynamic-live-gi.md, "Bright Dynamic").
    pub(super) baseline: &'a cache::Baseline,
    /// The recipe's `sky_gain` and `fill`, as the bundle takes them.
    pub(super) sky_gain: f32,
    pub(super) fill: f32,
    /// The fit's albedo gain (`cache::Baseline::gain`).
    pub(super) gain: f32,
    /// The bundle's first sun, the one the live sun moves.
    pub(super) sun: Option<&'a SunBake>,
    pub(super) sun_ids: &'a [(usize, usize)],
    pub(super) sources: &'a light_bake::Sources,
    pub(super) pages: &'a [PageSpec],
    /// The receivers' mesh: a page's level 0 when the receivers are coarser
    /// (`light_bake::live::Fine`).
    pub(super) mesh: &'a light_bake::receivers::Mesh,
    /// The texel receivers' page level (`disc::Level::receiver_level`).
    pub(super) level: u32,
    pub(super) state_hash: content_hash::Sha256,
}

/// `<state hash>.h2lb` beside the bundle
/// (docs/engine/native-render/lighting/live-bounce.md, "The live sun's
/// bounce") made, not written: the transport's surfels lit by the bundle's
/// first sun, which is the transport's sun of the same scenario sky and
/// light. `None` for a bundle with no sun. It takes the transport, the fit
/// and the level alone and none of the bake's pages, so the Halo 2 bake
/// makes it beside them ([`bake_one`]).
pub(super) fn make_live_bounce(l: &LiveInputs) -> Result<Option<level_packs::live_bounce::LiveBounce>> {
    let Some(sun) = l.sun else {
        return Ok(None);
    };
    let k = l
        .sun_ids
        .iter()
        .position(|&(sky, light)| sky == sun.sky as usize && light == sun.light as usize)
        .context("the bundle's sun is not among the transport's")?;
    let sky = l.sources.suns[k].sky;
    let lit = |cluster: u32| l.sources.cluster_sky.get(cluster as usize).copied().flatten() == Some(sky);
    let grids: std::collections::HashMap<u32, [u32; 2]> = l
        .pages
        .iter()
        .map(|p| (p.index, [(p.size[0] >> l.level).max(1), (p.size[1] >> l.level).max(1)]))
        .collect();
    let grid = |page: u32| grids.get(&page).copied();
    // Over the receiver cap the receivers are a page's level 1; the file
    // lays each page on its level 0 so a texel reads its own chart's
    // gather (live-bounce.md, "Gathers").
    let sizes: std::collections::HashMap<u32, [u32; 2]> = l.pages.iter().map(|p| (p.index, p.size)).collect();
    let fine = |page: u32| -> Option<light_bake::live::Fine> {
        (l.level > 0).then(|| sizes.get(&page).map(|&size| light_bake::live::Fine::of(l.mesh, page, size))).flatten()
    };
    let rho = light_bake::solve::reflectance(l.transport, l.gain);
    // Bright Dynamic's sources in page units (gpu-lightmaps.md, "Units"):
    // the solve's sky and glow are exitance, over 255 with no pi; the
    // placed lights' and the fill's are irradiance, over 255.
    let b = l.baseline;
    let page = |v: &[light_bake::V3], gain: f32| -> Vec<light_bake::V3> { v.iter().map(|c| c.map(|x| x * gain * cache::PAGE_UNIT)).collect() };
    let sky = page(&b.sky, l.sky_gain);
    let glows = page(&b.glows, 1.0);
    let lamps = page(&b.lights, 1.0);
    let fill = b.page_fill(l.fill);
    let target = page(&b.receivers, 1.0);
    let dynamic = light_bake::live::Dynamic { world: l.world, sources: l.sources, sky: &sky, glows: &glows, lamps: &lamps, fill: &fill, target: &target };
    let made = light_bake::live::make(
        l.transport,
        &light_bake::live::Inputs {
            state_hash: l.state_hash,
            to_sun: sun.direction,
            k: sun.colour,
            rho: &rho,
            lit: &lit,
            grid: &grid,
            fine: Some(&fine),
            dynamic: Some(dynamic),
        },
    )
    .map_err(anyhow::Error::msg)?;
    Ok(Some(made))
}

/// [`make_live_bounce`]'s file written beside the bundle, its pages laid
/// out as the bundle's are: `packed` is the bundle's repacked charts
/// (gpu-lightmaps.md, "Repacked charts") and `scale` its pages' scale over
/// `pages`' sizes (no `packed`: a bundle on retail's layout). `None`, and
/// a file of the same name removed, for a bake with no sun. Gives the log's
/// account of it: the surfels, the texel gathers and the share of the
/// gathers' rays that met a surfel (live-bounce.md, "Gathers").
pub(super) fn write_live_bounce(
    l: &LiveInputs,
    made: Option<level_packs::live_bounce::LiveBounce>,
    packed: &[level_packs::lightmap_bundle::ChartRemap],
    scale: u32,
) -> Result<Option<String>> {
    let path = level_packs::live_bounce::LiveBounce::path_beside(l.bundle);
    let Some(mut made) = made else {
        let _ = std::fs::remove_file(&path);
        return Ok(None);
    };
    let sizes: std::collections::HashMap<u32, [u32; 2]> = l.pages.iter().map(|p| (p.index, p.size)).collect();
    // The receivers lie on retail's layout; the bundle's pages on its own.
    if !packed.is_empty() {
        for p in &mut made.pages {
            let charts: Vec<level_packs::lightmap_bundle::ChartRemap> = packed.iter().filter(|c| c.page == p.page).copied().collect();
            if let Some(&size) = sizes.get(&p.page) {
                *p = p.repacked(&charts, size, size.map(|v| v * scale.max(1)));
            }
        }
    }
    made.write(&path).with_context(|| format!("write {}", path.display()))?;
    let gathers = made.gather_count();
    let on_surfels: f32 = made.gather_words.iter().map(|&w| level_packs::live_bounce::tap_weight(w)).sum();
    let empty = (0..gathers as u32).filter(|&g| made.gather(g).is_empty()).count();
    let open: f32 = made.texel_sky.iter().map(|&w| level_packs::live_bounce::openness(w)).sum();
    let keys = made.clusters.iter().map(|c| c.key).fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), k| (lo.min(k), hi.max(k)));
    Ok(Some(format!(
        "{} surfels, {gathers} texel gathers ({} links, {empty} meet no surfel), {:.0}% of their rays on surfels, {:.0}% on the sky; {} placed lights, {} lamp taps; cluster keys {:.2} to {:.2}, meter {:.2}",
        made.surfels.len(),
        made.gather_words.len(),
        100.0 * on_surfels / gathers.max(1) as f32,
        100.0 * open / gathers.max(1) as f32,
        made.lamps.len(),
        made.tap_words.len(),
        keys.0,
        keys.1,
        made.meter_ref
    )))
}

/// Whether a cached transport was traced for the `receivers` this BSP
/// loads; a fit on another set would misalign (the reason on stderr).
pub(super) fn same_receivers(t: &Transport, receivers: usize, name: &str, bsp: usize) -> bool {
    let same = t.receivers.len() == receivers;
    if !same {
        eprintln!(
            "{name} BSP {bsp}: the transport cache has {} receivers, this BSP loads {receivers}; traced again",
            t.receivers.len()
        );
    }
    same
}

/// The BSP's transport and the surfels' fitted radiance, from the
/// `transport.h2gi` in `dir`: `None` when there is none, or when it is not
/// this BSP's (with the reason on stderr). The fit is `None` for a cache
/// whose trace reads but whose fit does not (`cache::TRACE_SINCE`).
pub(super) fn load_cache(dir: &Path, key: &cache::Key, name: &str, bsp: usize) -> Option<(Transport, Option<cache::Baseline>)> {
    let path = dir.join(cache::FILE);
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            eprintln!("{name} BSP {bsp}: {}: {e}; ignored", path.display());
            return None;
        }
    };
    let (theirs, transport, baseline) = match cache::read(&bytes) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{name} BSP {bsp}: {}: {e:#}; ignored", path.display());
            return None;
        }
    };
    if theirs.map_checksum != key.map_checksum
        || theirs.bsp != key.bsp
        || theirs.structure_checksum != key.structure_checksum
    {
        eprintln!(
            "{name} BSP {bsp}: {} is {theirs:?}, this BSP is {key:?}; ignored",
            path.display()
        );
        return None;
    }
    let Some(baseline) = baseline else {
        eprintln!("{name} BSP {bsp}: {}: an older fit; the trace is kept and fitted again", path.display());
        return Some((transport, None));
    };
    if baseline.surfels.len() != transport.surfels.len() {
        eprintln!(
            "{name} BSP {bsp}: {} has {} fitted surfels for {}; fitted again",
            path.display(),
            baseline.surfels.len(),
            transport.surfels.len()
        );
        return Some((transport, None));
    }
    Some((transport, Some(baseline)))
}

/// Writes the cache beside the bundle, staged and renamed.
pub(super) fn write_cache(dir: &Path, key: &cache::Key, t: &Transport, b: &cache::Baseline) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    let path = dir.join(cache::FILE);
    let tmp = path.with_extension("h2gi.tmp");
    std::fs::write(&tmp, cache::write(key, t, b)).with_context(|| format!("write {}", tmp.display()))?;
    std::fs::rename(&tmp, &path).with_context(|| format!("publish {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::bail;

    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!(super::HELP, &[]);
    }

    #[test]
    fn a_sun_the_fit_has_none_of_is_left_out_with_a_gap() {
        let sun = |sky, light, direction| SunBake {
            sky,
            light,
            direction,
            colour: [47.0; 3],
        };
        let mut suns = vec![sun(0, 0, [0.0, 0.0, 1.0]), sun(6, 0, [1.0, 0.0, 0.0])];
        let gaps = fitted_suns(&mut suns, &[(0, 0)], &[[0.5, 0.25, 0.125]]);
        assert_eq!(suns.len(), 1);
        assert_eq!((suns[0].sky, suns[0].colour), (0, [0.5, 0.25, 0.125]));
        assert_eq!(gaps.len(), 1);
        assert!(gaps[0].starts_with("sky 6 light 0 is not among the fit's"), "{gaps:?}");
    }

    /// 00a_introduction BSP 0: a cluster's first sky field names sky 6 and
    /// its drawn sky is sky 2. The lighting selector picks sky 6 for the
    /// receivers and the fit alike, so both its lights are fitted and none
    /// is dropped, the one below the horizon too (the receivers fold its
    /// direction up; the fit keeps it signed).
    #[test]
    fn a_sky_only_the_lighting_selector_picks_is_fitted() {
        use crate::lighting::solver::{BspSkies, SkyRecord, lighting_sky};
        let mut flags = vec![None; 7];
        flags[2] = Some(0);
        flags[6] = Some(0);
        let picked = lighting_sky(6, 2, None, &flags);
        assert_eq!(picked, Some(6));
        let record = |within, pitch| SkyRecord {
            sky_index: 6,
            within,
            name: "sky".into(),
            yaw: 0.3,
            pitch,
            params: None,
        };
        let skies = BspSkies {
            lights: vec![record(0, 0.8), record(1, -0.2)],
            cluster_skies: vec![picked, None],
        };
        let mut warnings = Vec::new();
        let fit = disc::sky_sources(&skies, &mut warnings);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(fit.cluster_sky, [Some(0), None]);
        assert_eq!(fit.skies, 1);
        assert_eq!(fit.sun_ids, [(6, 0), (6, 1)]);
        assert!(fit.suns.iter().all(|s| s.sky == 0));
        // The receivers' suns, as `receivers_mesh::load` makes them.
        let mut suns: Vec<SunBake> = skies
            .lights
            .iter()
            .map(|l| SunBake {
                sky: l.sky_index as u32,
                light: l.within as u32,
                direction: scenario_edit::scene::sun_direction(l.yaw, l.pitch),
                colour: [47.0; 3],
            })
            .collect();
        let gaps = fitted_suns(&mut suns, &fit.sun_ids, &[[0.5; 3], [0.25; 3]]);
        assert!(gaps.is_empty(), "{gaps:?}");
        assert_eq!(suns.iter().map(|s| s.colour).collect::<Vec<_>>(), [[0.5; 3], [0.25; 3]]);
    }

    fn parse(args: &str) -> Result<Option<LightmapArgs>> {
        LightmapArgs::parse(args.split_whitespace().map(String::from))
    }

    #[test]
    fn pages_name_pages_of_one_bsp_and_are_not_progressive() {
        assert_eq!(parse("a --bsp 2 --pages 4,9,11").unwrap().unwrap().pages, Some(vec![4, 9, 11]));
        assert_eq!(parse("a --bsp 2").unwrap().unwrap().pages, None);
        assert!(parse("a --pages 4").is_err(), "pages are of one BSP");
        assert!(parse("a --all --pages 4").is_err());
        assert!(parse("a --bsp 0 --pages 4,x").is_err());
        assert!(parse("a --bsp 0 --pages 4 --tier preview").is_err());
        assert!(parse("a --bsp 0 --pages 4 --tier standard").is_ok());
    }

    #[test]
    fn args_take_several_maps_by_name_and_refuse_what_conflicts() {
        let a = parse("maps/05a_deltaapproach.map 03a_oldmombasa --all --tier standard --resume --summary s.tsv --out o --data d")
            .unwrap()
            .unwrap();
        assert_eq!(a.maps, ["05a_deltaapproach", "03a_oldmombasa"]);
        assert!(a.all && a.resume && !a.census);
        assert_eq!(a.tier, Some(Tier::Standard));
        assert_eq!(a.memory, None);
        assert_eq!(a.gpu_share, None, "a standalone bake takes the whole GPU");
        assert_eq!(parse("a --gpu-share low").unwrap().unwrap().gpu_share, Some(GpuShare::Low));
        assert_eq!(parse("a --gpu-share menu").unwrap().unwrap().gpu_share, Some(GpuShare::Menu));
        assert!(parse("a --gpu-share half").is_err());
        assert!(parse("a --gpu-share low --gpu-share full").is_err());
        assert_eq!(a.summary.as_deref(), Some(Path::new("s.tsv")));
        assert_eq!(a.out.as_deref(), Some(Path::new("o")));
        assert_eq!(a.data.as_deref(), Some(Path::new("d")));
        assert!(parse("--all").unwrap().unwrap().maps.is_empty());
        for m in Memory::ALL {
            let mut a = parse(&format!("a --memory {}", m.name())).unwrap().unwrap();
            assert_eq!(a.memory, Some(m));
            // The flag stands over the setting.
            a.memory_from_setting("low");
            assert_eq!(a.memory, Some(m));
        }
        let mut a = parse("a").unwrap().unwrap();
        a.memory_from_setting("high");
        assert_eq!(a.memory, Some(Memory::High));
        assert!(parse("--help").unwrap().is_none());
        for bad in [
            "",
            "a --tier",
            "a --tier best",
            "a --memory",
            "a --memory huge",
            "a --memory low --memory high",
            "a --all --bsp 1",
            "a b --bsp 1",
            "a --census --resume",
            "a --census --summary s.tsv",
            "a --resume --resume",
            "a --bsp x",
            "a --what",
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn every_map_on_the_disc_is_every_one_but_the_shared_ones() {
        let paths = [
            "maps/shared.map",
            "maps/single_player_shared.map",
            "maps/mainmenu.map",
            "maps\\05a_deltaapproach.MAP",
            "ascension",
        ];
        assert_eq!(disc_names(paths.into_iter()), ["mainmenu", "05a_deltaapproach", "ascension"]);
    }

    #[test]
    fn a_bundle_of_the_state_stands_for_a_lower_tier_and_with_resume_the_same() {
        use recipe::Tier as T;
        assert!(keeps("final", T::Standard, false));
        assert!(!keeps("final", T::Final, false));
        assert!(keeps("final", T::Final, true));
        assert!(keeps("standard", T::Standard, true));
        assert!(!keeps("standard", T::Final, true));
        assert!(!keeps("import", T::Draft, true));
    }

    #[test]
    fn summary_rows_are_tab_separated_in_header_order() {
        assert_eq!(SUMMARY_HEADER.split('\t').count(), 6);
        assert_eq!(
            summary_row("05a_deltaapproach", Some(0), "standard", 232.04, 118_000_000, Status::Baked),
            "05a_deltaapproach\t0\tstandard\t232.0\t118000000\tbaked"
        );
        assert_eq!(summary_row("m", None, "-", 1.0, 0, Status::Failed), "m\t-\t-\t1.0\t0\tfailed");
    }

    /// After a bake: a stopped bake's staged file goes once it is stale, a
    /// fresh one (a bake writing it now) stays; the caches go only with
    /// `--drop-caches`; the bundle stays.
    #[test]
    fn tidy_removes_stale_parts_and_with_drop_caches_the_caches() {
        let dir = std::env::temp_dir().join(format!("lightmaps-tidy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = |n: &str| {
            std::fs::write(dir.join(n), b"1234").unwrap();
            dir.join(n)
        };
        let kept = file("state.h2lm");
        let old_tmp = file("receivers-2x.h2gi.tmp");
        let old = std::time::SystemTime::now() - STALE_TMP - std::time::Duration::from_secs(1);
        std::fs::File::options().write(true).open(&old_tmp).unwrap().set_modified(old).unwrap();
        let fresh_tmp = file("other.h2lm.tmp");
        let (transport, receivers) = (file(cache::FILE), file("receivers-1x.h2gi"));
        assert_eq!(tidy(&kept, false), Freed { files: 1, bytes: 4 });
        assert!(!old_tmp.exists() && fresh_tmp.exists() && transport.exists() && receivers.exists());
        assert_eq!(tidy(&kept, true), Freed { files: 2, bytes: 8 });
        assert!(!transport.exists() && !receivers.exists() && kept.exists() && fresh_tmp.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_bake_without_the_served_map_is_refused() {
        let a = parse("05a_deltaapproach").unwrap().unwrap();
        let e = lightmaps(&a, Path::new("."), None).unwrap_err();
        assert!(e.to_string().contains("as the game serves it"), "{e:#}");
    }

    /// Each map is read through `serve`, by name, before anything opens
    /// it from the disc; a map it can't serve is a failed row and the next
    /// map goes on.
    #[test]
    fn each_map_is_read_as_the_game_serves_it() {
        let dir = std::env::temp_dir().join(format!("lightmaps-serve-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let tsv = dir.join("bake.tsv");
        let mut a = parse("maps/a.map b --all --resume").unwrap().unwrap();
        a.summary = Some(tsv.clone());
        a.data = Some(dir.join("data"));
        let mut asked = Vec::new();
        let mut serve = |name: &str| -> Result<ServedMap> {
            asked.push(name.to_owned());
            bail!("no game files in a test")
        };
        let e = lightmaps(&a, Path::new("."), Some(&mut serve)).unwrap_err();
        assert_eq!(asked, ["a", "b"]);
        assert!(e.to_string().contains("2 failed: a, b"), "{e:#}");
        let text = std::fs::read_to_string(&tsv).unwrap();
        let rows: Vec<&str> = text.lines().collect();
        assert_eq!(rows[0], SUMMARY_HEADER);
        assert!(rows[1].starts_with("a\t-\t-\t") && rows[1].ends_with("\tfailed"), "{text}");
        assert!(rows[2].starts_with("b\t-\t-\t") && rows[2].ends_with("\tfailed"), "{text}");
        // One map alone stops at its error.
        let one = parse("a").unwrap().unwrap();
        let mut serve = |_: &str| -> Result<ServedMap> { bail!("not served") };
        let e = lightmaps(&one, Path::new("."), Some(&mut serve)).unwrap_err();
        assert!(format!("{e:#}").contains("a: the map the game serves: not served"), "{e:#}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_served_map_file_goes_when_dropped() {
        let path = std::env::temp_dir().join(format!("lightmaps-served-{}.map", std::process::id()));
        std::fs::write(&path, b"map").unwrap();
        drop(ServedMap::new(path.clone()));
        assert!(!path.exists());
    }
}

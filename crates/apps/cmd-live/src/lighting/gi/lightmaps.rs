//! `h2 lighting lightmaps`: the GPU lightmap bake of a BSP into its
//! `.h2lm` bundle (gpu-lightmaps.md, "The bake" and "Install"), or with
//! `--census` the bake's inputs counted and nothing written.
//!
//! A bake reads the map as the game serves it: the `h2` binary boots the
//! game to its files (the package set's rewrites over the disc) and hands
//! [`lightmaps`] a [`Serve`] that writes each map out as
//! `game::native_map::write_custom_map` reads it, so the bundle records the
//! checksums and light state the game's loader matches
//! (`crates/apps/cli/src/lightmap_bake.rs`).
use super::{bake, disc, level_bake};
use super::receivers_mesh::{self, PageInfo, ReceiversInput};
use anyhow::{Context, Result, ensure};
use cli_help::Help;
use light_bake::cache;
use light_bake::mask::{Coverage, Masks};
use light_bake::pace::PageGroup;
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
        "h2 lighting lightmaps MAP [--bsp N | --all] --census [--disc ISO]",
    ],
    summary: "Bake the lightmaps of a custom map's BSPs into .h2lm bundles under the data root, one BSP at a time.",
    commands: &[],
    options: &[
        ("--bsp <N>", "bake only this BSP of the one map (default 0)"),
        ("--all", "bake every BSP of each named custom map"),
        ("--tier <draft|preview|standard|final>", "page density and ray counts (default: the recipe's tier)"),
        ("--memory <low|balanced|high>", "how much a bake holds at once (default balanced, or the lighting.bake_memory setting)"),
        ("--gpu-share <full|low|menu>", "how much of the GPU the bake takes (default full)"),
        ("--page-progress", "print each finished page and a small preview per group"),
        ("--pages <N,N,...>", "with --bsp, not preview: bake only these pages; the rest carry from the newest bundle of another state when it matches, else the whole BSP bakes"),
        ("--resume", "also keep a bundle of the same tier, so a stopped run carries on"),
        ("--drop-caches", "after a BSP bakes, remove its transport and receivers caches (the game reads only the bundle; the next bake of it traces again)"),
        ("--summary <FILE>", "write a TSV row per BSP: map, bsp, tier, seconds, bytes, status"),
        ("--data <DIR>", "the data root (default: the game's)"),
        ("--out <DIR>", "the game image the bake boots to read the maps (default: $H2_IMAGE, then the temp folder)"),
        ("--disc <ISO>", "the disc to read (default: $H2_DISC, then disc/)"),
        ("--census", "count the served map's inputs and bake nothing"),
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
        "h2 lighting lightmaps courtyard",
        "h2 lighting lightmaps courtyard --bsp 1 --tier final",
        "h2 lighting lightmaps courtyard --all --resume --summary /tmp/bake.tsv",
        "h2 lighting lightmaps courtyard --census",
    ],
    see: &["docs/engine/native-render/lighting/gpu-lightmaps.md"],
};

/// The share of a paced bake's progress the transport's trace takes
/// (light_bake::pace): it traces every surfel's and receiver's rays.
pub(super) const TRANSPORT_SHARE: f32 = 0.4;

/// The summary's header row (`--summary`).
pub const SUMMARY_HEADER: &str = "map\tbsp\ttier\tseconds\tbytes\tstatus";

/// What `h2 lighting lightmaps` was asked.
#[derive(Debug, Default, PartialEq)]
pub struct LightmapArgs {
    /// The trace report requested by `h2 lighting bake`.
    pub(super) report: Option<bake::Report>,
    /// One or more explicitly named custom maps.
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
    /// Studio's atlas counts and previews.
    pub page_progress: bool,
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
                "--page-progress" if !o.page_progress => o.page_progress = true,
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
        if o.maps.is_empty() {
            return Err(HELP.error("name a custom MAP (retail maps cannot be baked)"));
        }
        if o.all && o.bsp.is_some() {
            return Err(HELP.error("--all and --bsp together"));
        }
        if o.bsp.is_some() && o.maps.len() != 1 {
            return Err(HELP.error("--bsp takes one map"));
        }
        if o.census && (o.resume || o.summary.is_some() || o.page_progress) {
            return Err(HELP.error("--census bakes nothing: no --resume, --summary or --page-progress"));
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

}

/// A map's name from a name or a disc path: `maps/05a_deltaapproach.map`
/// is `05a_deltaapproach`.
pub(super) fn map_stem(s: &str) -> String {
    // Keep the store qualifier when resolving a name shared by two maps.
    // The mounted file still determines whether the map is shipped.
    if let Some((game, stem)) = s.split_once(['/', '\\'])
        && (game.eq_ignore_ascii_case("halo1") || game.eq_ignore_ascii_case("halo3"))
        && !stem.contains(['/', '\\'])
    {
        return format!("{}_{}", game.to_ascii_lowercase(), map_stem(stem));
    }
    let file = s.rsplit(['/', '\\']).next().unwrap_or(s);
    match file.len().checked_sub(4) {
        Some(n) if file.is_char_boundary(n) && file[n..].eq_ignore_ascii_case(".map") => {
            file[..n].to_owned()
        }
        _ => file.to_owned(),
    }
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

/// A compact preview of the last page in a group. Prefer the largest
/// finished mip that fits. Wide atlases can reach the bake's short-edge
/// mip floor first, so sample those down to the same 16 texel bound.
fn preview_words(page: &level_packs::lightmap_bundle::Page) -> String {
    use std::fmt::Write as _;
    let (mut w, mut h) = (page.width as usize, page.height as usize);
    for (i, mip) in page.mips.iter().enumerate() {
        if w.max(h) <= 16 || i + 1 == page.mips.len() {
            if w.min(h) == 0 || w.checked_mul(h) != Some(mip.ambient.len()) {
                break;
            }
            let step = w.max(h).div_ceil(16);
            let mut words = format!(" {} {} ", w.div_ceil(step), h.div_ceil(step));
            for row in mip.ambient.chunks_exact(w).step_by(step) {
                for word in row.iter().step_by(step) {
                    write!(words, "{word:08x}").unwrap();
                }
            }
            return words;
        }
        w = (w / 2).max(1);
        h = (h / 2).max(1);
    }
    String::new()
}

fn page_lines(group: PageGroup<'_>, mut emit: impl FnMut(String)) {
    for (i, page) in group.pages.iter().enumerate() {
        let mut line = format!(
            "lightmaps: page {} {} {} {} {}",
            group.bsp, group.tier.name(), page.index, group.before + i + 1, group.total,
        );
        if i + 1 == group.pages.len() {
            line.push_str(&preview_words(page));
        }
        emit(line);
    }
}

/// Each named map is served through the native loader's custom-map gate.
pub fn lightmaps(a: &LightmapArgs, checkout: &Path, serve: Serve<'_>) -> Result<()> {
    let names = &a.maps;
    // The GPU share (light_bake::pace): low paces every submission, with
    // the game's frame times read from $H2_BAKE_PRESSURE.
    light_bake::pace::configure_from_env(a.gpu_share.unwrap_or_default());
    if a.page_progress {
        light_bake::pace::on_pages(|group| page_lines(group, |line| println!("{line}")));
    }
    let root = a.data.clone().unwrap_or_else(content::store::default_data_root);
    let mut summary = Summary::create(a.summary.as_deref())?;
    let several = a.all || names.len() > 1;
    let mut gpu = None;
    let mut failures = Vec::new();
    for name in names {
        let started = std::time::Instant::now();
        let served = match serve(name) {
            Ok(s) => s,
            Err(e) => {
                summary.row(name, None, "-", started.elapsed().as_secs_f64(), 0, Status::Failed)?;
                let e = e.context(format!("{name}: the map the game serves"));
                if names.len() == 1 {
                    return Err(e);
                }
                eprintln!("lightmaps: {e:#}");
                failures.push(name.clone());
                continue;
            }
        };
        println!("lightmaps: {name}: served map written in {:.1} s", started.elapsed().as_secs_f64());
        let map = MapBake {
            name,
            a,
            root: &root,
            checkout,
            served: &served,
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

/// One custom map's BSPs.
struct MapBake<'a> {
    name: &'a str,
    a: &'a LightmapArgs,
    root: &'a Path,
    checkout: &'a Path,
    served: &'a ServedMap,
}

impl MapBake<'_> {
    /// Bakes or counts each BSP. With `several`, a BSP that fails is a
    /// summary row and a name in the result and the next goes on; an error
    /// is the map's, or with one BSP, the BSP's.
    fn run(&self, several: bool, gpu: &mut Option<gfx::GfxContext>, summary: &mut Summary) -> Result<Vec<String>> {
        let (name, a) = (self.name, self.a);
        let opening = std::time::Instant::now();
        let (mut map, mut files) = crate::bitmap::open_with_disc_shared(self.served.path(), a.disc.clone())?;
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
            if let Some(report) = &a.report {
                bake::run(report, &mut map, &mut files, bsp_index, bsp_tag, ltmp, palette.as_ref())?;
                continue;
            }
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
    phases.lap("structure");
    let started = std::time::Instant::now();
    let map_name = map.header().name.clone();
    // The native map's checksum names the bundle, not the image's
    // (`tags::bake_lights::own_map_checksum`).
    let map_checksum = tags::bake_lights::own_map_checksum(b.root, &map_name, map.header().checksum);
    // A saved map can be the very bytes of a Play copy: it is lit by this
    // bake from here on, not by the one before its edits.
    tags::bake_lights::stand_alone(b.root, map.header().checksum);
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
    // One with pages of an earlier state is what a whole bake mends.
    let held = level_packs::lightmap_bundle::Bundle::read_manifest(&path)
        .ok()
        .filter(|m| (m.carried.is_empty() || b.pages.is_some()) && keeps(&m.tier, tier.into(), b.resume))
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
    let charts = crate::lighting::solver::gi_inputs::load(map, files, &bsp, b.ltmp)
        .with_context(|| format!("{name} BSP {bsp_index}: reading lightmap charts"))?;
    let input = receivers_mesh::from_charts(map, bsp_index, &bsp, &charts)
        .with_context(|| format!("{name} BSP {bsp_index}: reading the lightmap receivers"))?;
    phases.lap("receivers");
    let level = disc::load(map, files, bsp_index, &bsp, charts, b.palette).with_context(|| format!("{name} BSP {bsp_index}: reading the level's geometry, lights and materials"))?;
    let disc::Level {
        tris,
        water,
        materials,
        geometry,
        sources,
        sun_colours,
        sky_colours,
        receivers,
        lookup,
        warnings,
        ..
    } = level;
    phases.lap("geometry");
    let mut world = World::new(tris, materials, &geometry);
    world.water = water;
    let coverage: Vec<Coverage> = (0..geometry.shaders.len()).map(|m| geometry.sampled(m)).collect();
    let masks = Masks::new(&coverage);
    phases.lap("world");
    let pages: Vec<PageSpec> = input.pages.iter().map(page_spec).collect();
    for warning in warnings.iter().chain(&input.warnings) {
        eprintln!("{name} BSP {bsp_index}: {warning}");
    }
    let suns = suns(&input);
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
    let prior = load_cache(&dir, &key, name, bsp_index)
        .filter(|t| same_receivers(t, receivers.len(), name, bsp_index));
    phases.lap("cache");
    println!("{name} BSP {bsp_index}: read phases: boot {}{phases}", boot_phase());
    let bake_from = if prior.is_some() { 0.05 } else { TRANSPORT_SHARE };
    let span = light_bake::pace::span(0.0, bake_from);
    let tracing = prior.is_none();
    let trace = || bake::trace(&key, &world, &sources, receivers, &|p| lookup.cluster(p).map(|c| c as u32), prior, Some((device, queue)));
    // Page receivers depend only on the mesh, so populate their cache
    // alongside the first transport trace.
    let transport = if tracing {
        let prep = light_bake::ReceiversPrep {
            recipe: &rcp, world: &world, masks: &masks, mesh: &input.mesh, pages: &pages, cache: &dir,
        };
        std::thread::scope(|s| {
            s.spawn(|| {
                if let Err(e) = light_bake::prepare_receivers(&prep, tier, device, queue) {
                    eprintln!("{name} BSP {bsp_index}: receivers not prepared beside the transport: {e:#}; the bake resolves them");
                }
            });
            trace()
        })
    } else {
        trace()
    }.with_context(|| format!("{name} BSP {bsp_index}: transport"))?;
    let baseline = level_bake::solve_level(&world, &transport, &sources, &sun_colours, &sky_colours, rcp.sky_gain)?;
    if tracing && !b.drop_caches {
        write_cache(&dir, &key, &transport, &baseline)?;
    }
    drop(span);
    // Sky gain already applies to both the sky and its bounce in the solve.
    let light = baseline.page_light(1.0);
    // The placed lights at their definition's authored strength: the paths'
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
    let sky_light = light.sky;
    let sky_misses = std::sync::atomic::AtomicU64::new(0);
    let sky = |origin: light_bake::V3, dir: light_bake::V3| {
        match lookup
            .cluster(origin)
            .and_then(|c| sources.cluster_sky.get(c).copied().flatten())
        {
            Some(k) => cache::sky_radiance(&transport.sky_dirs, &sky_light, k, dir),
            None => {
                sky_misses.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                [0.0; 3]
            }
        }
    };
    let sky_lit = sky_light.iter().any(|v| v.iter().any(|&c| c > 0.0));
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
            radiance: &sky_light,
            cluster_sky: &sources.cluster_sky,
            texel_sky: &texel_sky,
        }),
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
    let mut baked = if let Some((only, _)) = &partial {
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
    drop(span);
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
        if sky_lit { "authored" } else { "dark" },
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

/// Whether a cached transport was traced for the `receivers` this BSP
/// loads; a trace on another set would misalign (the reason on stderr).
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

/// Reuse only a trace of the same BSP. Ignore any cached source strengths.
fn load_cache(dir: &Path, key: &cache::Key, name: &str, bsp: usize) -> Option<Transport> {
    let path = dir.join(cache::FILE);
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            eprintln!("{name} BSP {bsp}: {}: {e}; ignored", path.display());
            return None;
        }
    };
    let (theirs, transport, _) = match cache::read(&bytes) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{name} BSP {bsp}: {}: {e:#}; ignored", path.display());
            return None;
        }
    };
    if &theirs != key {
        eprintln!(
            "{name} BSP {bsp}: {} is {theirs:?}, this BSP is {key:?}; ignored",
            path.display()
        );
        return None;
    }
    Some(transport)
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

    fn parse(args: &str) -> Result<Option<LightmapArgs>> {
        LightmapArgs::parse(args.split_whitespace().map(String::from))
    }

    #[test]
    fn page_progress_is_opt_in_for_bakes_only() {
        assert!(!parse("a").unwrap().unwrap().page_progress);
        assert!(parse("a --all --page-progress").unwrap().unwrap().page_progress);
        assert!(parse("a --page-progress --page-progress").is_err());
        assert!(parse("a --page-progress --census").is_err());
    }

    #[test]
    fn page_lines_count_partial_bakes_and_preview_only_the_last_page_in_a_group() {
        use level_packs::lightmap_bundle::{Level, Page};
        let page = Page {
            index: 4,
            width: 18,
            height: 2,
            mips: vec![
                Level { ambient: vec![0; 36], ..Default::default() },
                Level { ambient: vec![0x1234abcd; 9], ..Default::default() },
            ],
            ..Default::default()
        };
        let mut pages = [page.clone(), Page { index: 9, ..page }];
        let mut lines = Vec::new();
        let group = PageGroup { bsp: 2, tier: Tier::Draft, pages: &pages, before: 1, total: 3 };
        page_lines(group, |line| lines.push(line));
        assert_eq!(lines, [
            "lightmaps: page 2 draft 4 2 3".to_owned(),
            format!("lightmaps: page 2 draft 9 3 3 9 1 {}", "1234abcd".repeat(9)),
        ]);
        pages[1].mips.truncate(1);
        assert_eq!(preview_words(&pages[1]), format!(" 9 1 {}", "00000000".repeat(9)));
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
        assert_eq!(map_stem("maps/zanzibar.map"), "zanzibar");
        assert_eq!(map_stem("halo3/zanzibar"), "halo3_zanzibar");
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
        assert!(parse("--all").is_err(), "no disc-wide bake");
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
        let e = lightmaps(&a, Path::new("."), &mut serve).unwrap_err();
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
        let e = lightmaps(&one, Path::new("."), &mut serve).unwrap_err();
        assert!(format!("{e:#}").contains("a: the map the game serves: not served"), "{e:#}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn both_commands_surface_the_loaders_retail_refusal() {
        let pages = parse("shipped --all").unwrap().unwrap();
        let report = bake::parse(["shipped", "--out", "report"].map(str::to_owned)).unwrap().unwrap();
        for args in [pages, report] {
            let mut serve = |name: &str| -> Result<ServedMap> {
                assert_eq!(name, "shipped");
                bail!("cannot bake a retail map")
            };
            let error = lightmaps(&args, Path::new("."), &mut serve).unwrap_err();
            assert!(format!("{error:#}").contains("cannot bake a retail map"));
        }
    }

    #[test]
    fn a_served_map_file_goes_when_dropped() {
        let path = std::env::temp_dir().join(format!("lightmaps-served-{}.map", std::process::id()));
        std::fs::write(&path, b"map").unwrap();
        drop(ServedMap::new(path.clone()));
        assert!(!path.exists());
    }
}

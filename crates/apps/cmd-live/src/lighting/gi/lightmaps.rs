//! `h2 lighting lightmaps`: the GPU lightmap bake of a disc BSP into its
//! `.h2lm` bundle (gpu-lightmaps.md, "The bake" and "Install"), or with
//! `--census` the bake's inputs counted and nothing written.
use super::{bake, disc, fit};
use super::receivers_mesh::{self, PageInfo, ReceiversInput};
use anyhow::{Context, Result, bail, ensure};
use light_bake::cache;
use light_bake::mask::{Coverage, Masks};
use light_bake::solve::Solved;
use light_bake::transport::Transport;
use light_bake::{BspInput, PageSpec, SunBake, Tier, World};
use content::lightmap_recipe::{self as recipe, BakeOutput};
use std::path::{Path, PathBuf};
use tags::{lighting::bsp_lightmaps, structure::StructureRender};

const USAGE: &str = "usage: h2 lighting lightmaps <map> [--bsp N | --all] [--tier draft|standard|final] [--census] [--disc ISO]
       h2 lighting lightmaps --all [<map>] [--tier T] [--census] [--disc ISO]
Bakes one BSP of a map (BSP 0 by default) into its lightmap bundle under
the data root, lightmaps/<map>-bsp<N>/<state hash>.h2lm, and prints per BSP
the time, covered texels, path samples, bytes and path. --all bakes every
BSP of the map, or of every map on the disc when no map is named. The
recipe is every `lightmap` item that takes the map, over content/lighting
and the packages under the data root; the state hash is the recipe, the
scenario's skies and light fixtures, the checksums and the bake's version.
The tier sets the page density (1x, 1x, the recipe's), the sun's rays a
texel and the path samples; the default is the recipe's tier. A bundle of
a higher tier of the same state is kept. The paths end in the solve of the
BSP's transport.h2gi beside the bundle, which the verb traces, fits and
writes there when it has none; an escaping ray takes the fitted radiance
of its sky's nearest bin, times the recipe's sky_gain.
--census reads the BSP into the bake's inputs, prints a census and bakes
nothing.";

struct Options {
    all: bool,
    bsp: Option<usize>,
    tier: Option<Tier>,
    census: bool,
    disc: Option<PathBuf>,
}

pub(in crate::lighting) fn run(mut args: impl Iterator<Item = String>) -> Result<()> {
    let (mut name, mut disc, mut bsp, mut tier) = (None, None, None, None);
    let (mut all, mut census) = (false, false);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            "--all" if !all => all = true,
            "--census" if !census => census = true,
            "--bsp" if bsp.is_none() => {
                bsp = Some(args.next().context("--bsp needs N")?.parse::<usize>()?)
            }
            "--tier" if tier.is_none() => {
                let t = args.next().context("--tier needs draft, standard or final")?;
                tier = Some(
                    Tier::parse(&t)
                        .with_context(|| format!("--tier {t}: draft, standard or final"))?,
                );
            }
            "--disc" if disc.is_none() => {
                disc = Some(PathBuf::from(args.next().context("--disc needs ISO")?))
            }
            s if !s.starts_with('-') && name.is_none() => name = Some(arg),
            _ => bail!("unexpected argument {arg}\n{USAGE}"),
        }
    }
    ensure!(!(all && bsp.is_some()), "--all and --bsp together\n{USAGE}");
    let names = match (all, name) {
        (_, Some(n)) => vec![n],
        (true, None) => crate::lighting::disc_maps(disc.clone())?,
        (false, None) => bail!("{USAGE}"),
    };
    let options = Options {
        all,
        bsp,
        tier,
        census,
        disc,
    };
    let root = content::store::default_data_root();
    let mut gpu = None;
    let mut failures = Vec::new();
    for name in &names {
        if let Err(e) = bake_map(name, &options, &root, &mut gpu) {
            if !all {
                return Err(e);
            }
            eprintln!("{name}: {e:#}");
            failures.push(name.clone());
        }
    }
    ensure!(
        failures.is_empty(),
        "{} of {} maps failed: {}",
        failures.len(),
        names.len(),
        failures.join(", ")
    );
    Ok(())
}

/// The BSPs of one map the options pick, each baked or counted.
fn bake_map(
    name: &str,
    o: &Options,
    root: &Path,
    gpu: &mut Option<gfx::GfxContext>,
) -> Result<()> {
    let (mut map, mut files) = crate::bitmap::open(name, o.disc.clone())?;
    let pairs = bsp_lightmaps(&mut map)?;
    let indices: Vec<usize> = match (o.bsp, o.all) {
        (Some(b), _) => vec![b],
        (None, true) => (0..pairs.len()).collect(),
        (None, false) => vec![0],
    };
    for bsp_index in indices {
        let &(bsp_tag, ltmp) = pairs
            .get(bsp_index)
            .with_context(|| format!("BSP {bsp_index} outside {} scenario BSPs", pairs.len()))?;
        let Some(ltmp) = ltmp else {
            ensure!(o.all, "BSP {bsp_index} has no lightmap");
            println!("{name} BSP {bsp_index}: no lightmap");
            continue;
        };
        if o.census {
            let bsp = StructureRender::read(&mut map, bsp_tag)?;
            let input = receivers_mesh::load(&mut map, &mut files, bsp_index, &bsp, ltmp)?;
            print!("{}", receivers_mesh::census(name, bsp_index, &input));
            continue;
        }
        if gpu.is_none() {
            *gpu = Some(gfx::GfxContext::headless().context("no GPU device for the bake")?);
        }
        let ctx = gpu.as_ref().expect("the device just made");
        let bake = Bake {
            name,
            bsp_index,
            bsp_tag,
            ltmp,
            tier: o.tier,
            root,
            checkout: Path::new("."),
        };
        let done = bake_one(&mut map, &mut files, &bake, &ctx.device, &ctx.queue)?;
        println!("{}", done.line);
    }
    Ok(())
}

/// One BSP's bake: which, at what tier, and where it is written.
struct Bake<'a> {
    name: &'a str,
    bsp_index: usize,
    bsp_tag: map::TagId,
    ltmp: map::TagId,
    /// `None`: the recipe's tier.
    tier: Option<Tier>,
    root: &'a Path,
    /// Where `content/lighting` is: the checkout's top.
    checkout: &'a Path,
}

/// What [`bake_one`] wrote, and the line the verb prints for it.
struct Done {
    output: BakeOutput,
    line: String,
}

/// Bakes one BSP of `map` into its bundle under the state hash of its
/// recipe and lights. A bundle of a higher tier of the same state is kept.
fn bake_one(
    map: &mut crate::lighting::Cache,
    files: &mut assets::ResourceFiles,
    b: &Bake,
    device: &light_bake::wgpu::Device,
    queue: &light_bake::wgpu::Queue,
) -> Result<Done> {
    let (name, bsp_index) = (b.name, b.bsp_index);
    let bsp = StructureRender::read(map, b.bsp_tag)?;
    let started = std::time::Instant::now();
    let input = receivers_mesh::load(map, files, bsp_index, &bsp, b.ltmp)?;
    let level = disc::load(map, files, bsp_index, &bsp, b.ltmp)?;
    let disc::Level {
        tris,
        materials,
        geometry,
        sources,
        receivers,
        targets,
        flagged,
        lookup,
        ..
    } = level;
    let map_name = map.header().name.clone();
    let (map_checksum, structure_checksum) = (map.header().checksum, bsp.checksum);
    // The recipe over the package stack, and the light state after patches.
    let resolved = recipe::resolve(&recipe::stack(b.checkout, b.root), &map_name);
    for problem in &resolved.problems {
        eprintln!("{name} BSP {bsp_index}: recipe: {problem}; skipped");
    }
    let rcp = resolved.recipe;
    let tier = b.tier.unwrap_or_else(|| rcp.tier.into());
    let lights = tags::bake_lights::read(map).context("the scenario's skies and light fixtures")?;
    let state_hash = recipe::state_hash(&recipe::StateInputs {
        recipe: &rcp,
        map_checksum,
        structure_checksum,
        lights: &lights,
        version: light_bake::BAKE_VERSION,
    });
    let mut world = World::new(tris, materials, &geometry);
    let coverage: Vec<Coverage> = (0..geometry.shaders.len())
        .map(|m| Coverage::sample(32, 32, |uv| geometry.covers(m, uv)))
        .collect();
    let masks = Masks::new(&coverage);
    let pages: Vec<PageSpec> = input.pages.iter().map(page_spec).collect();
    let mut suns = suns(&input);
    let bsp_u16 = u16::try_from(bsp_index).context("BSP index past u16")?;
    let path = content::lightmap_bundle::path_for(b.root, &map_name, bsp_u16, &state_hash);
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
    // A higher tier of this state is kept, and nothing is baked.
    let held = content::lightmap_bundle::Bundle::read_manifest(&path)
        .ok()
        .map(|m| m.tier)
        .filter(|t| recipe::Tier::rank(t) > recipe::Tier::rank(tier.name()));
    if let Some(held) = held {
        let bytes = std::fs::metadata(&path).map_or(0, |m| m.len());
        return Ok(Done {
            line: format!(
                "{name} BSP {bsp_index}: the {held} bundle of this state is kept over {}\n  {}",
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
    // The transport and the fit of the first open, once, cached. A cache
    // whose trace reads but whose fit does not (`cache::TRACE_SINCE`) is
    // fitted again on its transport: the trace is never redone for it.
    let cached = load_cache(&dir, &key, name, bsp_index)
        .filter(|(t, _)| same_receivers(t, receivers.len(), name, bsp_index));
    let (transport, baseline) = match cached {
        Some((t, Some(fit))) => (t, fit),
        prior => {
            let config = fit::Config {
                flagged,
                ..fit::Config::default()
            };
            let prior = prior.map(|(t, _)| t);
            let t = bake::trace_and_fit(&world, &sources, receivers, &lookup, &targets, &config, prior)
                .with_context(|| format!("{name} BSP {bsp_index}: transport and fit"))?;
            write_cache(&dir, &key, &t.transport, &t.baseline)?;
            println!(
                "{name} BSP {bsp_index}: transport {:.1} s, fit {:.1} s, cached in {}",
                t.trace.as_secs_f64(),
                t.fit.as_secs_f64(),
                dir.display()
            );
            (t.transport, t.baseline)
        }
    };
    // The fit's light in page units (gpu-lightmaps.md, "Units"): the
    // arm draws the bundle where the retail page's 0 to 1 sample was.
    let light = baseline.page_light(rcp.sky_gain);
    fitted_suns(&mut suns, &sources.suns, &light.suns)
        .with_context(|| format!("{name} BSP {bsp_index}: the suns' fitted strength"))?;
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
    // The same sky for the GPU's paths: a texel's sky by its cluster, a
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
        transfer: light.transfer,
        sky: &sky,
        sky_table: Some(light_bake::gpu_paths::SkyTable {
            dirs: &transport.sky_dirs,
            radiance: &sky_fit,
            cluster_sky: &sources.cluster_sky,
            texel_sky: &texel_sky,
        }),
    };
    let baked = light_bake::bake_bsp(&bake_input, tier, device, queue, Some((&transport, &solved)))
        .with_context(|| format!("{name} BSP {bsp_index}"))?;
    // `Bundle::write` stages the file beside its target and renames it.
    baked
        .bundle
        .write(&path)
        .with_context(|| format!("write {}", path.display()))?;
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

/// The game's bake (gpu-lightmaps.md, "Install"): BSP `bsp` of the map
/// `map` at `tier`, on the game's own device, into the bundle under
/// `root`. The map is read from `file` when given (the map as the game's
/// VFS serves it, written out whole), else from the disc, so its
/// checksums and lights are the file's or the disc's; the game's loader
/// matches the bundle when the loaded map's are the same.
#[allow(clippy::too_many_arguments)]
pub(in crate::lighting) fn bake_for_game(
    map: &str,
    file: Option<&Path>,
    bsp: u16,
    tier: recipe::Tier,
    root: &Path,
    checkout: &Path,
    disc: Option<PathBuf>,
    device: &light_bake::wgpu::Device,
    queue: &light_bake::wgpu::Queue,
) -> Result<BakeOutput> {
    let (mut cache, mut files) = match file {
        Some(file) => crate::bitmap::open_with_disc_shared(file, disc)?,
        None => crate::bitmap::open(map, disc)?,
    };
    let pairs = bsp_lightmaps(&mut cache)?;
    let bsp_index = usize::from(bsp);
    let &(bsp_tag, ltmp) = pairs
        .get(bsp_index)
        .with_context(|| format!("BSP {bsp_index} outside {} scenario BSPs", pairs.len()))?;
    let ltmp = ltmp.with_context(|| format!("{map} BSP {bsp_index} has no lightmap"))?;
    let bake = Bake {
        name: map,
        bsp_index,
        bsp_tag,
        ltmp,
        tier: Some(tier.into()),
        root,
        checkout,
    };
    Ok(bake_one(&mut cache, &mut files, &bake, device, queue)?.output)
}

fn page_spec(p: &PageInfo) -> PageSpec {
    PageSpec {
        index: p.index,
        size: p.size,
    }
}

/// Sets each sun's strength to the fit's scale for it (`fitted`, in
/// `sources`' order, page units). The fit's suns are the transport's and
/// the bake's are the scenario's skies, so each is found by its direction.
/// The sky's own colour times power is not the strength: its scale is the
/// source game's (03a's about 47, a converted Halo 1 sky's about 1).
fn fitted_suns(suns: &mut [SunBake], sources: &[light_bake::SunLight], fitted: &[light_bake::V3]) -> Result<()> {
    for s in suns {
        let best = sources
            .iter()
            .zip(fitted)
            .map(|(f, k)| (light_bake::dot(f.direction, s.direction), *k))
            .max_by(|a, b| a.0.total_cmp(&b.0));
        match best {
            Some((cos, k)) if cos > 0.9999 => s.colour = k,
            _ => bail!("sky {} light {} is not among the fit's suns", s.sky, s.light),
        }
    }
    Ok(())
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
/// loads; a fit on another set would misalign (the reason on stderr).
fn same_receivers(t: &Transport, receivers: usize, name: &str, bsp: usize) -> bool {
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
fn load_cache(dir: &Path, key: &cache::Key, name: &str, bsp: usize) -> Option<(Transport, Option<cache::Baseline>)> {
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
fn write_cache(dir: &Path, key: &cache::Key, t: &Transport, b: &cache::Baseline) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    let path = dir.join(cache::FILE);
    let tmp = path.with_extension("h2gi.tmp");
    std::fs::write(&tmp, cache::write(key, t, b)).with_context(|| format!("write {}", tmp.display()))?;
    std::fs::rename(&tmp, &path).with_context(|| format!("publish {}", path.display()))
}

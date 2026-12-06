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
use std::path::{Path, PathBuf};
use tags::{lighting::bsp_lightmaps, structure::StructureRender};

const USAGE: &str = "usage: h2 lighting lightmaps <map> [--bsp N | --all] [--tier draft|standard|final] [--census] [--disc ISO]
       h2 lighting lightmaps --all [<map>] [--tier T] [--census] [--disc ISO]
Bakes one BSP of a map (BSP 0 by default) into its lightmap bundle under
the data root, lightmaps/<map>-bsp<N>/<state hash>.h2lm, and prints per BSP
the time, covered texels, path samples, bytes and path. --all bakes every
BSP of the map, or of every map on the disc when no map is named. The tier
sets the page density (1x, 1x, 2x), the sun's rays a texel and the path
samples; the default is standard. The paths end in the solve of the BSP's
transport.h2gi beside the bundle, which the verb traces, fits and writes
there when it has none; an escaping ray takes the fitted radiance of its
sky's nearest bin.
--census reads the BSP into the bake's inputs, prints a census and bakes
nothing.";

struct Options {
    all: bool,
    bsp: Option<usize>,
    tier: Tier,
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
        tier: tier.unwrap_or(Tier::Standard),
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
        let bsp = StructureRender::read(&mut map, bsp_tag)?;
        let started = std::time::Instant::now();
        let input = receivers_mesh::load(&mut map, &mut files, bsp_index, &bsp, ltmp)?;
        if o.census {
            print!("{}", receivers_mesh::census(name, bsp_index, &input));
            continue;
        }
        let level = disc::load(&mut map, &mut files, bsp_index, &bsp, ltmp)?;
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
        let world = World::new(tris, materials, &geometry);
        let coverage: Vec<Coverage> = (0..geometry.shaders.len())
            .map(|m| Coverage::sample(32, 32, |uv| geometry.covers(m, uv)))
            .collect();
        let masks = Masks::new(&coverage);
        let pages: Vec<PageSpec> = input.pages.iter().map(page_spec).collect();
        let suns = suns(&input);
        let bsp_u16 = u16::try_from(bsp_index).context("BSP index past u16")?;
        // The cache sits beside the bundle: any state hash gives its directory.
        let dir = content::lightmap_bundle::path_for(
            root,
            &map_name,
            bsp_u16,
            &content::Sha256([0; 32]),
        )
        .parent()
        .map(Path::to_path_buf)
        .context("the bundle's directory")?;
        let key = cache::Key {
            map: map_name.clone(),
            map_checksum,
            bsp: u32::from(bsp_u16),
            structure_checksum,
        };
        // The transport and the fit of the first open, once, cached.
        let (transport, baseline) = match load_cache(&dir, &key, name, bsp_index) {
            Some(hit) => hit,
            None => {
                let config = fit::Config {
                    flagged,
                    ..fit::Config::default()
                };
                let t = bake::trace_and_fit(&world, &sources, receivers, &lookup, &targets, &config, None)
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
        let solved = Solved {
            surfel: baseline.surfels.clone(),
            ..Solved::default()
        };
        // A path's escaping ray takes the fitted radiance of the nearest bin
        // of the sky of the cluster it left from. A ray whose origin is in
        // no cluster, or in one with no sky, is counted and reported.
        let sky_misses = std::sync::atomic::AtomicU64::new(0);
        let sky = |origin: light_bake::V3, dir: light_bake::V3| {
            match lookup
                .cluster(origin)
                .and_then(|c| sources.cluster_sky.get(c).copied().flatten())
            {
                Some(k) => cache::sky_radiance(&transport.sky_dirs, &baseline.sky, k, dir),
                None => {
                    sky_misses.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    [0.0; 3]
                }
            }
        };
        let sky_fitted = baseline.sky.iter().any(|v| v.iter().any(|&c| c > 0.0));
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
            world: &world,
            masks: &masks,
            mesh: &input.mesh,
            pages: &pages,
            suns: &suns,
            sky: &sky,
            sky_table: Some(light_bake::gpu_paths::SkyTable {
                dirs: &transport.sky_dirs,
                radiance: &baseline.sky,
                cluster_sky: &sources.cluster_sky,
                texel_sky: &texel_sky,
            }),
        };
        if gpu.is_none() {
            *gpu = Some(gfx::GfxContext::headless().context("no GPU device for the bake")?);
        }
        let ctx = gpu.as_ref().expect("the device just made");
        let baked = light_bake::bake_bsp(
            &bake_input,
            o.tier,
            &ctx.device,
            &ctx.queue,
            Some((&transport, &solved)),
        )
        .with_context(|| format!("{name} BSP {bsp_index}"))?;
        let path = content::lightmap_bundle::path_for(root, &map_name, bsp_u16, &baked.state_hash);
        // `Bundle::write` stages the file beside its target and renames it.
        baked
            .bundle
            .write(&path)
            .with_context(|| format!("write {}", path.display()))?;
        let bytes = std::fs::metadata(&path)?.len();
        println!(
            "{name} BSP {bsp_index}: {} {:.1} s ({:.1} s with the read), {} pages, {} texels, {} samples, {bytes} bytes, paths {} ({} of {} pages on the GPU), sky {}\n  {}",
            o.tier.name(),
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
            println!("  {misses} sky rays left from no cluster with a sky and took no sky light");
        }
    }
    Ok(())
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

/// The BSP's transport and the surfels' fitted radiance, from the
/// `transport.h2gi` in `dir`: `None` when there is none, or when it is not
/// this BSP's (with the reason on stderr).
fn load_cache(dir: &Path, key: &cache::Key, name: &str, bsp: usize) -> Option<(Transport, cache::Baseline)> {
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
    if baseline.surfels.len() != transport.surfels.len() {
        eprintln!(
            "{name} BSP {bsp}: {} has {} fitted surfels for {}; ignored",
            path.display(),
            baseline.surfels.len(),
            transport.surfels.len()
        );
        return None;
    }
    Some((transport, baseline))
}

/// Writes the cache beside the bundle, staged and renamed.
fn write_cache(dir: &Path, key: &cache::Key, t: &Transport, b: &cache::Baseline) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    let path = dir.join(cache::FILE);
    let tmp = path.with_extension("h2gi.tmp");
    std::fs::write(&tmp, cache::write(key, t, b)).with_context(|| format!("write {}", tmp.display()))?;
    std::fs::rename(&tmp, &path).with_context(|| format!("publish {}", path.display()))
}

//! `h2 lighting lightmaps`: the GPU lightmap bake of a disc BSP into its
//! `.h2lm` bundle (gpu-lightmaps.md, "The bake" and "Install"), or with
//! `--census` the bake's inputs counted and nothing written.
use super::disc;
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
transport.h2gi in the same directory (h2 lighting bake) when it has one and
dark when it has none; the sky is dark either way until its ambient is read.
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
        let sky = |_: light_bake::V3| [0.0f32; 3];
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
        };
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
        let transport = load_cache(&dir, &key, name, bsp_index);
        if gpu.is_none() {
            *gpu = Some(gfx::GfxContext::headless().context("no GPU device for the bake")?);
        }
        let ctx = gpu.as_ref().expect("the device just made");
        let baked = light_bake::bake_bsp(
            &bake_input,
            o.tier,
            &ctx.device,
            &ctx.queue,
            transport.as_ref().map(|(t, s)| (t, s)),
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
            "{name} BSP {bsp_index}: {} {:.1} s ({:.1} s with the read), {} pages, {} texels, {} samples, {bytes} bytes, paths {}, sky dark\n  {}",
            o.tier.name(),
            baked.seconds,
            started.elapsed().as_secs_f64(),
            baked.pages,
            baked.texels,
            baked.samples,
            baked.tail,
            path.display()
        );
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
fn load_cache(dir: &Path, key: &cache::Key, name: &str, bsp: usize) -> Option<(Transport, Solved)> {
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
    Some((
        transport,
        Solved {
            surfel: baseline.surfels,
            ..Solved::default()
        },
    ))
}

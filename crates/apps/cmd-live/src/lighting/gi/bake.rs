//! Offline light transport report for one served custom BSP.
use super::lightmaps::{LightmapArgs, map_stem};
use super::{World, cache, disc, level_bake, transport};
use anyhow::{Context, Result, ensure};
use cli_help::Help;
use std::fmt::Write as _;
use std::path::PathBuf;
use tags::structure::StructureRender;

static HELP: Help = Help {
    name: "h2 lighting bake",
    usage: &["h2 lighting bake MAP --out DIR [--bsp N] [--disc ISO] [--from DIR] [--data DIR]"],
    summary: "Trace and solve one custom map BSP at authored light strengths.",
    commands: &[],
    options: &[
        ("--out <DIR>", "where to write transport.h2gi and report.md; new or empty, outside Git"),
        ("--bsp <N>", "scenario BSP, counted from zero (default 0)"),
        ("--disc <ISO>", "the disc to read (default: the repo disc)"),
        ("--from <DIR>", "reuse the trace of an earlier run's transport.h2gi; only the solve runs"),
        ("--data <DIR>", "the data root holding the custom map package"),
    ],
    sections: &[("NOTES", &[("--from", "refused when the map, BSP, structure or cache version differ")])],
    examples: &["h2 lighting bake courtyard --out /tmp/bake"],
    see: &["docs/engine/native-render/lighting/live-gi.md"],
};

#[derive(Debug, PartialEq)]
pub(super) struct Report {
    pub out: PathBuf,
    pub from: Option<PathBuf>,
}

pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Option<LightmapArgs>> {
    let mut args = args.into_iter();
    let (mut name, mut disc, mut bsp, mut out) = (None, None, None, None);
    let (mut from, mut data) = (None, None);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                HELP.exit();
            }
            "--bsp" if bsp.is_none() => {
                bsp = Some(args.next().context("--bsp needs N")?.parse::<usize>()?)
            }
            "--out" if out.is_none() => {
                out = Some(PathBuf::from(args.next().context("--out needs DIR")?))
            }
            "--from" if from.is_none() => {
                from = Some(PathBuf::from(args.next().context("--from needs DIR")?))
            }
            "--data" if data.is_none() => {
                data = Some(PathBuf::from(args.next().context("--data needs DIR")?))
            }
            "--disc" if disc.is_none() => {
                disc = Some(PathBuf::from(args.next().context("--disc needs ISO")?))
            }
            s if !s.starts_with('-') && name.is_none() => name = Some(arg),
            _ if HELP.flags().contains(arg.as_str()) => return Err(HELP.error(format!("{arg} given twice"))),
            _ => return Err(HELP.unknown(&arg)),
        }
    }
    let name = name.ok_or_else(|| HELP.error("needs a MAP"))?;
    let out = out.ok_or_else(|| HELP.error("needs --out DIR"))?;
    Ok(Some(LightmapArgs {
        maps: vec![map_stem(&name)],
        bsp,
        disc,
        data,
        report: Some(Report { out, from }),
        ..Default::default()
    }))
}

pub(super) fn run(
    report: &Report,
    map: &mut crate::lighting::Cache,
    files: &mut assets::ResourceFiles,
    bsp_index: usize,
    bsp_tag: map::TagId,
    ltmp: map::TagId,
    palette: Option<&[u32; 256]>,
) -> Result<()> {
    let bsp = StructureRender::read(map, bsp_tag)?;
    let charts = crate::lighting::solver::gi_inputs::load(map, files, &bsp, ltmp)?;
    let level = disc::load(map, files, bsp_index, &bsp, charts, palette)?;
    let disc::Level { tris, materials, geometry, sources, sun_colours, sky_colours, receivers, lookup, warnings, pages, water } = level;
    let mut world = World::new(tris, materials, &geometry);
    world.water = water;
    let key = cache::Key {
        map: map.header().name.clone(),
        map_checksum: map.header().checksum,
        bsp: u32::try_from(bsp_index)?,
        structure_checksum: bsp.checksum,
    };
    let prior = report.from.as_deref().map(|d| reuse(d, &key, receivers.len())).transpose()?;
    let gpu = gfx::GfxContext::headless().ok();
    let device = gpu.as_ref().map(|c| (&c.device, &c.queue));
    let t = trace(&key, &world, &sources, receivers, &|p| lookup.cluster(p).map(|c| c as u32), prior, device)?;
    let baseline = level_bake::solve_level(&world, &t, &sources, &sun_colours, &sky_colours, 1.0)?;
    let mut md = format!(
        "# {} BSP {bsp_index}\n\n{pages} pages, {} surfels, {} receivers, {} probes, {} suns, {} placed lights.\n",
        key.map, t.surfels.len(), t.receivers.len(), t.probes.len(), sources.suns.len(), sources.lights.len()
    );
    for w in warnings {
        writeln!(md, "- {w}")?;
    }
    super::super::split::publish(&report.out, |stage| {
        std::fs::write(stage.join(cache::FILE), cache::write(&key, &t, &baseline))?;
        std::fs::write(stage.join("report.md"), &md)?;
        Ok(())
    })?;
    print!("{md}");
    println!("Wrote {}", report.out.display());
    Ok(())
}

/// Reuse only the geometry trace. Authored light strengths are read on each bake.
pub(super) fn trace(
    key: &cache::Key,
    world: &World,
    sources: &super::Sources,
    receivers: Vec<transport::Receiver>,
    cluster_of: &(dyn Fn(super::V3) -> Option<u32> + Sync),
    prior: Option<transport::Transport>,
    gpu: Option<(&light_bake::wgpu::Device, &light_bake::wgpu::Queue)>,
) -> Result<transport::Transport> {
    let (t, phases) = match prior {
        Some(t) => (t, None),
        None => {
            let (t, phases) = transport::build_timed(transport::Inputs {
                world,
                sources,
                receivers,
                cluster_of: Some(cluster_of),
                gpu,
            })?;
            (t, Some(phases))
        }
    };
    ensure!(!t.surfels.is_empty() || !t.receivers.is_empty(), "the BSP gave no surfels or receivers");
    if let Some(phases) = phases {
        println!("{} BSP {}: transport phases: {phases}", key.map, key.bsp);
    }
    Ok(t)
}

/// The trace of an earlier run in `dir` (`--from`), refused unless it is
/// this BSP's, at a version whose trace this build reads
/// (`cache::TRACE_SINCE`), with the same receivers.
fn reuse(dir: &std::path::Path, key: &cache::Key, receivers: usize) -> Result<transport::Transport> {
    let path = dir.join(cache::FILE);
    let bytes = std::fs::read(&path).with_context(|| format!("--from: {}", path.display()))?;
    let (theirs, t, _) = cache::read(&bytes).with_context(|| format!("--from: {}", path.display()))?;
    ensure!(
        &theirs == key,
        "--from: {} is {:?}, this bake is {:?}",
        path.display(),
        theirs,
        key
    );
    ensure!(
        t.receivers.len() == receivers,
        "--from: {} has {} receivers, this BSP loads {receivers}",
        path.display(),
        t.receivers.len()
    );
    Ok(t)
}

#[cfg(test)]
mod tests {
    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!(super::HELP, &[]);
    }
}

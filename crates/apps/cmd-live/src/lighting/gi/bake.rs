//! `h2 lighting bake`: live GI's transport for one BSP, traced on the CPU,
//! solved, fitted to the retail lightmap and filled, with the report the
//! checkpoint reads (live-gi.md, "The checkpoint").
use super::{World, cache, disc, fit, transport};
use anyhow::{Context, Result, ensure};
use cli_help::Help;
use std::fmt::Write as _;
use std::path::PathBuf;
use tags::{lighting::bsp_lightmaps, structure::StructureRender};

static HELP: Help = Help {
    name: "h2 lighting bake",
    usage: &["h2 lighting bake MAP --out DIR [--bsp N] [--disc ISO] [--from DIR] [--gains A,B,..]"],
    summary: "Trace live GI's light transport for one BSP, fit it to the retail lightmap and write the report.",
    commands: &[],
    options: &[
        ("--out <DIR>", "where to write transport.h2gi, fit.json and report.md; new or empty, outside Git"),
        ("--bsp <N>", "scenario BSP, counted from zero (default 0)"),
        ("--disc <ISO>", "the disc to read (default: the repo disc)"),
        ("--from <DIR>", "reuse the trace of an earlier run's transport.h2gi; only the fit runs"),
        ("--gains <A,B,..>", "the gain grid the fit tries"),
    ],
    sections: &[("NOTES", &[("--from", "refused when the map, BSP, structure or cache version differ")])],
    examples: &["h2 lighting bake lockout --out /tmp/bake", "h2 lighting bake lockout --from /tmp/bake --gains 0.5,1,2 --out /tmp/bake2"],
    see: &["docs/engine/native-render/lighting/live-gi.md"],
};

/// The checkpoint's bars (live-gi.md, "The checkpoint"), fill off.
const EXPLAINED_BAR: f32 = 0.6;
const MEDIAN_BAR: f32 = 0.25;

pub(in crate::lighting) fn run(mut args: impl Iterator<Item = String>) -> Result<()> {
    let (mut name, mut disc, mut bsp, mut out) = (None, None, None, None);
    let (mut from, mut gains) = (None::<PathBuf>, None::<Vec<f32>>);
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
            "--gains" if gains.is_none() => {
                let list = args.next().context("--gains needs A,B,..")?;
                gains = Some(
                    list.split(',')
                        .map(|g| g.trim().parse::<f32>().with_context(|| format!("--gains: {g}")))
                        .collect::<Result<_>>()?,
                );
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
    let bsp_index = bsp.unwrap_or(0);
    let (mut map, mut files) = crate::bitmap::open(&name, disc.clone())?;
    let palette = crate::lighting::scene_palette(disc);
    let pairs = bsp_lightmaps(&mut map)?;
    let &(bsp_tag, ltmp) = pairs
        .get(bsp_index)
        .with_context(|| format!("BSP {bsp_index} outside {} scenario BSPs", pairs.len()))?;
    let ltmp = ltmp.with_context(|| format!("BSP {bsp_index} has no lightmap"))?;
    let bsp = StructureRender::read(&mut map, bsp_tag)?;
    let started = std::time::Instant::now();
    let level = disc::load(&mut map, &mut files, bsp_index, &bsp, ltmp, palette.as_ref())?;
    let loaded = started.elapsed();
    let disc::Level {
        tris,
        materials,
        geometry,
        sources,
        sun_ids: _,
        receivers,
        targets,
        flagged,
        lookup,
        warnings,
        glow_names,
        light_names,
        pages,
        receiver_level: _,
        water,
    } = level;
    let mut world = World::new(tris, materials, &geometry);
    world.water = water;
    let key = cache::Key {
        map: map.header().name.clone(),
        map_checksum: map.header().checksum,
        bsp: u32::try_from(bsp_index)?,
        structure_checksum: bsp.checksum,
    };
    let prior = match &from {
        Some(dir) => Some(reuse(dir, &key, receivers.len())?),
        None => None,
    };
    let mut config = fit::Config {
        flagged,
        ..fit::Config::default()
    };
    if let Some(gains) = gains {
        ensure!(!gains.is_empty(), "--gains needs at least one value");
        config.gains = gains;
    }
    // The transport's rays on a device when there is one, else the CPU.
    let gpu = gfx::GfxContext::headless().ok();
    let device = gpu.as_ref().map(|c| (&c.device, &c.queue));
    let Traced {
        transport: t,
        fitted,
        baseline,
        trace,
        fit: fit_time,
        phases,
    } = trace_and_fit(&world, &sources, receivers, &|p| lookup.cluster(p).map(|c| c as u32), &targets, &config, prior, device)?;
    let bytes = cache::write(&key, &t, &baseline);
    let r = &fitted.report;
    let links =
        t.surfel_links.packed.len() + t.receiver_links.packed.len() + t.probe_links.packed.len();
    let mut md = String::new();
    writeln!(md, "# Live GI bake: {name} BSP {bsp_index}\n")?;
    writeln!(md, "| | |\n|---|---|")?;
    for (k, v) in [
        ("triangles", world.tris.len().to_string()),
        ("surfels", t.surfels.len().to_string()),
        (
            "receivers",
            format!("{} on {pages} pages", t.receivers.len()),
        ),
        ("probes", t.probes.len().to_string()),
        ("links", links.to_string()),
        (
            "rays back-facing / lost",
            format!("{} / {}", t.back_rays, t.lost_rays),
        ),
        (
            "rays back-facing, by origin",
            format!(
                "{} surfels, {} receivers, {} probes",
                t.back_by_origin[0], t.back_by_origin[1], t.back_by_origin[2]
            ),
        ),
        (
            "sources",
            format!(
                "{} sun, {} sky, {} glow, {} light definitions",
                sources.suns.len(),
                sources.skies,
                sources.glows,
                sources.definitions
            ),
        ),
        ("cache", format!("{:.1} MB", bytes.len() as f64 / 1e6)),
        (
            "time",
            format!(
                "load {:.1} s, {} {:.1} s, solve and fit {:.1} s",
                loaded.as_secs_f64(),
                if from.is_some() { "trace read from --from" } else { "trace" },
                trace.as_secs_f64(),
                fit_time.as_secs_f64()
            ),
        ),
        ("fit phases", fit_phases(&fitted)),
        (
            "trace phases",
            phases.map_or_else(|| "-".to_string(), |p| p.to_string()),
        ),
        (
            "gain, transfer",
            format!("{} {:?} (of {:?})", r.gain, r.transfer, config.gains),
        ),
        ("over-cost (held-out pick of 1, 2, 4)", r.over_cost.to_string()),
        (
            "left out of fit and error",
            format!(
                "{} of {} receivers: {} noisy halved texels, {} low-link (weights under 0.5)",
                r.left_out,
                t.receivers.len(),
                r.flagged,
                r.low_link
            ),
        ),
        (
            "explained share (fill off)",
            format!("{:.1}%", 100.0 * r.held_out.explained),
        ),
        (
            "held-out luminance error, median / p90",
            format!(
                "{:.1}% / {:.1}%",
                100.0 * r.held_out.median,
                100.0 * r.held_out.p90
            ),
        ),
        ("held-out colour error", format!("{:.4}", r.held_out.colour)),
        (
            "with fill, median / p90",
            format!(
                "{:.1}% / {:.1}%",
                100.0 * r.with_fill.median,
                100.0 * r.with_fill.p90
            ),
        ),
        ("solve passes", r.passes.to_string()),
    ] {
        writeln!(md, "| {k} | {v} |")?;
    }
    let go = r.held_out.explained >= EXPLAINED_BAR && r.held_out.median <= MEDIAN_BAR;
    writeln!(
        md,
        "\nCheckpoint bars (explained >= {:.0}%, median <= {:.0}%): **{}**\n",
        EXPLAINED_BAR * 100.0,
        MEDIAN_BAR * 100.0,
        if go { "met" } else { "not met" }
    )?;
    writeln!(
        md,
        "## Scales\n\n| group | name | r | g | b |\n|---|---|---:|---:|---:|"
    )?;
    for (g, s) in &r.scales {
        let label = match g {
            super::Group::Glow(i) => glow_names.get(*i as usize).cloned().unwrap_or_default(),
            super::Group::Light(i) => light_names.get(*i as usize).cloned().unwrap_or_default(),
            _ => String::new(),
        };
        writeln!(
            md,
            "| {g:?} | {label} | {:.3} | {:.3} | {:.3} |",
            s[0], s[1], s[2]
        )?;
    }
    writeln!(
        md,
        "\n## Clusters\n\n| cluster | explained | receivers |\n|---:|---:|---:|"
    )?;
    for c in &r.clusters {
        writeln!(
            md,
            "| {} | {:.1}% | {} |",
            c.cluster,
            100.0 * c.explained,
            c.receivers
        )?;
    }
    if !warnings.is_empty() {
        writeln!(md, "\n## Warnings\n")?;
        for w in &warnings {
            writeln!(md, "- {w}")?;
        }
    }
    let json = serde_json::to_vec_pretty(&serde_json::json!({
        "map": name, "bsp": bsp_index, "report": r, "glows": glow_names, "lights": light_names,
        "counts": { "surfels": t.surfels.len(), "receivers": t.receivers.len(), "probes": t.probes.len(), "links": links },
    }))?;
    super::super::split::publish(&out, |stage| {
        std::fs::write(stage.join(cache::FILE), &bytes)?;
        std::fs::write(stage.join("fit.json"), &json)?;
        std::fs::write(stage.join("report.md"), &md)?;
        Ok(())
    })?;
    print!("{md}");
    println!("\nWrote {}", out.display());
    ensure!(
        t.surfels.len() + t.receivers.len() > 0,
        "the BSP gave no surfels or receivers"
    );
    Ok(())
}

/// A BSP's transport traced (or taken from `prior`), solved and fitted to
/// the retail lightmap, with the baseline the cache keeps.
pub(super) struct Traced {
    pub transport: transport::Transport,
    pub fitted: fit::Fitted,
    pub baseline: cache::Baseline,
    pub trace: std::time::Duration,
    pub fit: std::time::Duration,
    /// Where the trace's time went; `None` for a transport from `prior`.
    pub phases: Option<transport::Phases>,
}

/// The transport and the fit that `h2 lighting bake` and `h2 lighting
/// lightmaps` share. The transport's rays run on `gpu` when given
/// (`transport::build`), else on the CPU.
#[allow(clippy::too_many_arguments)]
pub(super) fn trace_and_fit(
    world: &World,
    sources: &super::Sources,
    receivers: Vec<transport::Receiver>,
    cluster_of: &(dyn Fn(super::V3) -> Option<u32> + Sync),
    targets: &[Option<super::V3>],
    config: &fit::Config,
    prior: Option<transport::Transport>,
    gpu: Option<(&light_bake::wgpu::Device, &light_bake::wgpu::Queue)>,
) -> Result<Traced> {
    let started = std::time::Instant::now();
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
    let trace = started.elapsed();
    let fitted = fit::fit(world, &t, sources, targets, config);
    let (suns, glows) =
        cache::Baseline::group_scales(&fitted.report.scales, sources.suns.len(), sources.glows as usize);
    let baseline = cache::Baseline {
        transfer_gamma: fitted.report.transfer == fit::Transfer::Gamma22,
        surfels: fitted.baseline_surfels.clone(),
        receivers: fitted.baseline_receivers.clone(),
        probes: fitted.baseline_probes.clone(),
        sky: fitted.baseline_sky.clone(),
        suns,
        glows,
        gain: fitted.report.gain,
        fill: fitted.fill.clone(),
        lights: cache::Baseline::light_scales(&fitted.report.scales, sources.definitions as usize),
    };
    Ok(Traced {
        transport: t,
        fitted,
        baseline,
        trace,
        fit: started.elapsed() - trace,
        phases,
    })
}

/// Where the fit's time went, for the bake's log line.
pub(super) fn fit_phases(f: &fit::Fitted) -> String {
    f.timings
        .iter()
        .map(|(what, d)| format!("{what} {:.2} s", d.as_secs_f64()))
        .collect::<Vec<_>>()
        .join(", ")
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

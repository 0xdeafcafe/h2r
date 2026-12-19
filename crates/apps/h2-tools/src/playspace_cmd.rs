//! `h2 playspace MAP...`: the play-space profile of retail maps, measured
//! from their structure collision with `pathfind::metrics`
//! (docs/formats/pathfind/play-space-metrics.md). The profile is
//! histograms only: no coordinates or geometry leave the disc.
use std::path::PathBuf;

use anyhow::{Context, Result};
use cli_help::Help;
use pathfind::metrics::{self, HISTOGRAMS, Options, Profile};
use scenario_edit::collision_view::LevelCollision;

pub(crate) static HELP: Help = Help {
    name: "h2 playspace",
    usage: &["h2 playspace MAP... [--bsp <N>] [--out <FILE>] [--disc <ISO>]"],
    summary: "Measure the play-space profile of retail maps' collision.",
    commands: &[("MAP...", "print each map's histograms, then their mean")],
    options: &[
        ("--bsp <N>", "measure only this structure BSP (default: all)"),
        ("--out <FILE>", "write the maps' mean profile as JSON"),
        ("--disc <ISO>", "the disc to read (default: $H2_DISC, else disc/*.iso)"),
    ],
    sections: &[],
    examples: &["h2 playspace ascension lockout", "h2 playspace 05a_deltaapproach --out delta.json"],
    see: &["docs/formats/pathfind/play-space-metrics.md"],
};

pub(super) fn run(args: Vec<String>) -> Result<()> {
    let (mut maps, mut bsp, mut out, mut disc) = (Vec::new(), None, None, None);
    let mut args = args.into_iter();
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => HELP.exit(),
            "--bsp" => bsp = Some(args.next().context("--bsp needs N")?.parse::<usize>()?),
            "--out" => out = Some(PathBuf::from(args.next().context("--out needs FILE")?)),
            "--disc" => disc = Some(PathBuf::from(args.next().context("--disc needs ISO")?)),
            s if s.starts_with('-') => return Err(HELP.unknown(s)),
            _ => maps.push(a),
        }
    }
    if maps.is_empty() {
        return Err(HELP.error("name at least one map"));
    }
    let mut profiles = Vec::new();
    for name in &maps {
        let mut map = cli_common::load_map(name, disc.clone()).with_context(|| format!("open {name}"))?;
        let level = LevelCollision::read(&mut map, &[]).with_context(|| format!("read {name}'s collision"))?;
        for (i, why) in &level.errors {
            eprintln!("{name}: BSP {i} skipped: {why}");
        }
        let polys: Vec<Vec<[f32; 3]>> = level
            .surfaces
            .iter()
            .filter(|s| bsp.is_none_or(|b| s.bsp == b))
            .map(|s| s.ring.clone())
            .collect();
        // Campaign BSPs carry AI pathfinding: its sectors are where the
        // fight happens, so they bound the samples. Multiplayer maps have
        // none and are measured on every floor.
        let mut sectors: Vec<Vec<[f32; 3]>> = Vec::new();
        for (i, &id) in level.bsps.iter().enumerate() {
            if bsp.is_some_and(|b| b != i) {
                continue;
            }
            let Ok(Some(pf)) = tags::pathfinding::PathfindingData::read(&mut map, id) else { continue };
            for s in 0..pf.sectors.len() {
                if let Some(ring) = pf.sector_polygon(s) {
                    sectors.push(ring.iter().filter_map(|&v| pf.vertices.get(v).copied()).collect());
                }
            }
        }
        eprintln!("{name}: sampling {}", if sectors.is_empty() { "every floor".to_owned() } else { format!("{} pathfinding sectors", sectors.len()) });
        let measured = if sectors.is_empty() {
            metrics::measure(&polys, &Options::default())
        } else {
            metrics::measure_in(&polys, &sectors, &Options::default())
        };
        let Some(p) = measured else {
            eprintln!("{name}: no standing room found");
            continue;
        };
        print(name, &p);
        profiles.push(p);
    }
    let mean = metrics::mean(&profiles).context("no map measured")?;
    if profiles.len() > 1 {
        print("mean", &mean);
    }
    if let Some(out) = out {
        std::fs::write(&out, serde_json::to_string_pretty(&json(&maps, &mean))?)
            .with_context(|| format!("write {}", out.display()))?;
    }
    Ok(())
}

fn print(name: &str, p: &Profile) {
    println!("{name}: {} samples", p.samples);
    for ((label, _), h) in HISTOGRAMS.iter().zip(&p.histograms) {
        let bins: Vec<String> = h.iter().map(|v| format!("{v:.3}")).collect();
        println!("  {label:<10} {}", bins.join(" "));
    }
}

/// The profile file: the maps it came from, the bin edges and each
/// histogram. `pathfind::metrics` reads none of it back; the generator's
/// tuning reads it (docs/formats/pathfind/play-space-metrics.md).
pub(crate) fn json(maps: &[String], p: &Profile) -> serde_json::Value {
    let histograms: serde_json::Map<String, serde_json::Value> = HISTOGRAMS
        .iter()
        .zip(&p.histograms)
        .map(|((label, edges), h)| {
            let round = |v: &f32| (f64::from(*v) * 1000.).round() / 1000.;
            (label.to_string(), serde_json::json!({ "edges": edges, "share": h.iter().map(round).collect::<Vec<_>>() }))
        })
        .collect();
    serde_json::json!({ "maps": maps, "samples": p.samples, "histograms": histograms })
}

#[cfg(test)]
mod tests {
    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!(super::HELP, &[]);
    }
}

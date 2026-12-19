//! `h2 h1 playspace MAP...`: the play-space profile of Halo 1 levels,
//! measured from their structure collision (`h1_convert::playspace`) with
//! `pathfind::metrics` and written as `h2 playspace` writes Halo 2's
//! (docs/formats/pathfind/play-space-metrics.md). Histograms and features
//! only: no coordinates or geometry leave the disc.
use std::fs::File;
use std::io::{BufReader, Cursor};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use cli_help::Help;
use h1_map::H1Map;
use h1_map::disc::Disc;
use pathfind::metrics::{self, GROUNDS, HISTOGRAMS, Options, Profile};
use pathfind::metrics_json;
use xiso::Xiso;

/// Samples per 32 wu space when cutting a level into spaces (as `h2 playspace`).
const TILE_CAP: usize = 160;

pub(crate) static HELP: Help = Help {
    name: "h2 h1 playspace",
    usage: &["h2 h1 playspace MAP... [--disc <ISO>] [--out <FILE>] [--tiles <FILE>]"],
    summary: "Measure the play-space profile of Halo 1 levels' collision.",
    commands: &[("MAP...", "print each level's histograms, then their mean")],
    options: &[
        ("--disc <ISO>", "the Halo 1 disc (default: halo1.iso beside the Halo 2 disc, else disc/halo1.iso)"),
        ("--out <FILE>", "write the levels' mean profile as JSON"),
        ("--tiles <FILE>", "also cut each level into 32 wu spaces and write one JSON line per space"),
    ],
    sections: &[],
    examples: &["h2 h1 playspace b30 a30", "h2 h1 playspace b30 c10 --tiles h1-tiles.jsonl"],
    see: &["docs/formats/pathfind/play-space-metrics.md"],
};

pub(crate) fn run(args: &[String]) -> Result<()> {
    let (mut maps, mut out, mut disc, mut tiles_out) = (Vec::new(), None, None, None);
    let mut args = args.iter();
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => HELP.exit(),
            "--out" => out = Some(PathBuf::from(args.next().context("--out needs FILE")?)),
            "--disc" => disc = Some(PathBuf::from(args.next().context("--disc needs ISO")?)),
            "--tiles" => tiles_out = Some(PathBuf::from(args.next().context("--tiles needs FILE")?)),
            s if s.starts_with('-') => return Err(HELP.unknown(s)),
            _ => maps.push(a.clone()),
        }
    }
    if maps.is_empty() {
        return Err(HELP.error("name at least one map"));
    }
    let disc = disc.unwrap_or_else(default_disc);
    let f = File::open(&disc).with_context(|| format!("open {}", disc.display()))?;
    let mut iso = Xiso::open(BufReader::new(f)).with_context(|| format!("{} is not a disc image", disc.display()))?;
    let d = Disc::open(&mut iso)?;
    let mut profiles = Vec::new();
    let mut tile_lines = String::new();
    for name in &maps {
        let e = d.map(name).with_context(|| format!("no map {name} on {}", disc.display()))?.clone();
        let map = H1Map::from_reader(Cursor::new(iso.read(&e)?)).with_context(|| e.path.clone())?;
        let bsps = h1_convert::playspace::level(&map).with_context(|| format!("read {name}'s collision"))?;
        let mut polys = Vec::new();
        let mut labels = Vec::new();
        let mut stand = Vec::new();
        for b in &bsps {
            polys.extend(b.polys.iter().cloned());
            labels.extend(&b.grounds);
            stand.extend(b.polys.iter().zip(&b.stand).filter(|(_, s)| **s).map(|(p, _)| p.clone()));
        }
        let mut counts = [0usize; GROUNDS.len()];
        labels.iter().for_each(|&g| counts[usize::from(g)] += 1);
        let pf = bsps.iter().filter(|b| b.pathfinding).count();
        let off: usize = bsps.iter().map(|b| b.off_pathfinding).sum();
        eprintln!(
            "{name}: {} BSPs ({pf} with pathfinding surfaces), {} surfaces, sampling {} standing ({off} floors off pathfinding)",
            bsps.len(),
            polys.len(),
            stand.len()
        );
        eprintln!("{name}: surfaces by ground {:?}", GROUNDS.iter().zip(counts).collect::<Vec<_>>());
        if tiles_out.is_some() {
            let opts = Options { per_tile: Some(TILE_CAP), ..Options::default() };
            let tiles = metrics::tiles(&polys, Some(&labels), Some(&stand), &opts);
            eprintln!("{name}: {} spaces", tiles.len());
            for t in &tiles {
                let mut v = metrics_json::tile(name, t);
                v["game"] = "h1".into();
                tile_lines.push_str(&serde_json::to_string(&v)?);
                tile_lines.push('\n');
            }
        }
        let Some(p) = metrics::measure_in(&polys, &stand, &Options::default()) else {
            eprintln!("{name}: no standing room found");
            continue;
        };
        print(name, &p);
        profiles.push(p);
    }
    let mean = metrics::mean(&profiles).context("no level measured")?;
    if profiles.len() > 1 {
        print("mean", &mean);
    }
    if let Some(path) = tiles_out {
        std::fs::write(&path, &tile_lines).with_context(|| format!("write {}", path.display()))?;
    }
    if let Some(out) = out {
        let mut v = metrics_json::profile(&maps, &mean);
        v["game"] = "h1".into();
        std::fs::write(&out, serde_json::to_string_pretty(&v)?).with_context(|| format!("write {}", out.display()))?;
    }
    Ok(())
}

/// `halo1.iso` beside the Halo 2 disc, else `disc/halo1.iso`.
fn default_disc() -> PathBuf {
    crate::default_disc()
        .ok()
        .and_then(|d| crate::h1_import::discover(&d))
        .unwrap_or_else(|| Path::new("disc").join(crate::h1_import::AUTO_NAME))
}

fn print(name: &str, p: &Profile) {
    println!("{name}: {} samples", p.samples);
    for ((label, _), h) in HISTOGRAMS.iter().zip(&p.histograms) {
        let bins: Vec<String> = h.iter().map(|v| format!("{v:.3}")).collect();
        println!("  {label:<10} {}", bins.join(" "));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn playspace_help_documents_every_flag() {
        cli_help::assert_help_documented!(super::HELP, &[]);
    }
}

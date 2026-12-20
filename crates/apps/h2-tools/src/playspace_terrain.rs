//! `h2 playspace terrain MAP... --out FILE [--stats FILE]`: retail levels'
//! walkable natural ground as 64 wu heightfield windows at 0.5 wu, with the
//! scenery placed on each, and the placement statistics of each style
//! family (`pathfind::terrain`, docs/apps/studio-director/retail-ground.md).
//! The windows carry retail geometry: they are written where the caller
//! says (keep them out of the repo). The statistics are plain numbers.
use std::path::PathBuf;

use anyhow::{Context, Result};
use pathfind::terrain::{self, Placement, Window};
use studio_director::director::live::place::region::retail_disc::{family_of, sample};

pub(super) fn run(args: Vec<String>) -> Result<()> {
    let (mut maps, mut out, mut stats, mut disc) = (Vec::new(), None, None, None);
    let mut args = args.into_iter();
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => super::playspace_cmd::HELP.exit(),
            "--out" => out = Some(PathBuf::from(args.next().context("--out needs FILE")?)),
            "--stats" => stats = Some(PathBuf::from(args.next().context("--stats needs FILE")?)),
            "--disc" => disc = Some(PathBuf::from(args.next().context("--disc needs ISO")?)),
            s if s.starts_with('-') => return Err(super::playspace_cmd::HELP.unknown(s)),
            _ => maps.push(a),
        }
    }
    if maps.is_empty() {
        return Err(super::playspace_cmd::HELP.error("terrain needs at least one map"));
    }
    let out = out.ok_or_else(|| super::playspace_cmd::HELP.error("terrain needs --out FILE"))?;
    let mut lines = String::new();
    let mut by_family: Vec<(String, Vec<(String, Window, Vec<Placement>)>)> = Vec::new();
    for name in &maps {
        let mut map = cli_common::load_map(name, disc.clone()).with_context(|| format!("open {name}"))?;
        let (windows, scenery) = sample(&mut map, name, &mut |line| eprintln!("{line}")).map_err(anyhow::Error::msg)?;
        let family = family_of(name).to_owned();
        eprintln!("{name}: {} windows, {} scenery placements, family {family}", windows.len(), scenery.len());
        let slot = match by_family.iter().position(|(f, _)| *f == family) {
            Some(i) => i,
            None => {
                by_family.push((family.clone(), Vec::new()));
                by_family.len() - 1
            }
        };
        let mut classes = [0usize; terrain::CLASSES.len()];
        for w in windows {
            let placed = terrain::placements(&w, &scenery);
            placed.iter().for_each(|p| classes[p.class] += 1);
            let mut v = terrain::window_json(&w);
            v["map"] = serde_json::json!(name);
            v["family"] = serde_json::json!(family);
            v["scenery"] = serde_json::Value::Array(placed.iter().map(terrain::placement_json).collect());
            lines.push_str(&serde_json::to_string(&v)?);
            lines.push('\n');
            by_family[slot].1.push((name.clone(), w, placed));
        }
        eprintln!("{name}: placements in windows by class {:?}", terrain::CLASSES.iter().zip(classes).collect::<Vec<_>>());
    }
    std::fs::write(&out, &lines).with_context(|| format!("write {}", out.display()))?;
    let families: Vec<serde_json::Value> = by_family
        .iter()
        .filter(|(_, w)| !w.is_empty())
        .map(|(f, w)| {
            let s = terrain::family_stats(f, w);
            eprintln!(
                "{f}: {} windows, {:.0} wu² floor, relief {:?}, classes {:?}",
                s.windows,
                s.floor_area,
                s.relief,
                s.classes.iter().map(|c| (terrain::CLASSES[c.class], c.count, (c.density * 100.).round() / 100.)).collect::<Vec<_>>()
            );
            terrain::family_json(&s)
        })
        .collect();
    if let Some(stats) = stats {
        let v = serde_json::json!({
            "source": "h2 playspace terrain",
            "window": terrain::WINDOW,
            "step": terrain::STEP,
            "classes": terrain::CLASSES,
            "families": families,
        });
        std::fs::write(&stats, serde_json::to_string_pretty(&v)?).with_context(|| format!("write {}", stats.display()))?;
    }
    Ok(())
}


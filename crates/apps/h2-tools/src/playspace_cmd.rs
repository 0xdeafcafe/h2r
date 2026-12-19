//! `h2 playspace MAP...`: the play-space profile of retail maps, measured
//! from their structure collision with `pathfind::metrics`
//! (docs/formats/pathfind/play-space-metrics.md). The profile is
//! histograms only: no coordinates or geometry leave the disc.
use std::path::PathBuf;

use anyhow::{Context, Result};
use cli_help::Help;
use pathfind::metrics::{self, FEATURES, HISTOGRAMS, Options, Profile};
use scenario_edit::collision_view::LevelCollision;

/// Samples per 32 wu space when cutting a map into spaces.
const TILE_CAP: usize = 160;
/// A single floor surface larger than this is a boundary plane under or
/// around the level (the gas mine's, the tutorial's), not ground anyone
/// stands on.
const MAX_FLOOR_AREA: f32 = 4096.;

/// Maps whose outdoor spaces don't belong on the ring: only their inside
/// spaces join the archetypes. The gas mine's exteriors would put a jump
/// from the ring to the mine into a run.
const INSIDE_ONLY: [&str; 2] = ["04a_gasgiant", "04b_floodlab"];

pub(crate) static HELP: Help = Help {
    name: "h2 playspace",
    usage: &[
        "h2 playspace MAP... [--bsp <N>] [--out <FILE>] [--tiles <FILE>] [--disc <ISO>]",
        "h2 playspace archetypes TILES [--groups <N>] [--seed <N>] [--inside-only <MAPS>] [--out <FILE>]",
    ],
    summary: "Measure the play-space profile of retail maps' collision.",
    commands: &[
        ("MAP...", "print each map's histograms, then their mean"),
        ("archetypes TILES", "group the spaces of a --tiles file into archetypes"),
    ],
    options: &[
        ("--bsp <N>", "measure only this structure BSP (default: all)"),
        ("--out <FILE>", "write the maps' mean profile as JSON"),
        ("--disc <ISO>", "the disc to read (default: $H2_DISC, else disc/*.iso)"),
        ("--tiles <FILE>", "also cut each map into 32 wu spaces and write one JSON line per space"),
        ("--groups <N>", "archetypes: how many groups (default 8)"),
        ("--seed <N>", "archetypes: the grouping's seed (default 1)"),
        ("--inside-only <MAPS>", "archetypes: keep only inside spaces of these maps, comma-separated (default: the gas mine, 04a_gasgiant,04b_floodlab)"),
    ],
    sections: &[],
    examples: &["h2 playspace ascension lockout", "h2 playspace 05a_deltaapproach --out delta.json"],
    see: &["docs/formats/pathfind/play-space-metrics.md"],
};

pub(super) fn run(args: Vec<String>) -> Result<()> {
    if args.first().map(String::as_str) == Some("archetypes") {
        return archetypes(args[1..].to_vec());
    }
    let (mut maps, mut bsp, mut out, mut disc, mut tiles_out) = (Vec::new(), None, None, None, None);
    let mut tile_lines = String::new();
    let mut args = args.into_iter();
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => HELP.exit(),
            "--bsp" => bsp = Some(args.next().context("--bsp needs N")?.parse::<usize>()?),
            "--out" => out = Some(PathBuf::from(args.next().context("--out needs FILE")?)),
            "--disc" => disc = Some(PathBuf::from(args.next().context("--disc needs ISO")?)),
            "--tiles" => tiles_out = Some(PathBuf::from(args.next().context("--tiles needs FILE")?)),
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
        // Campaign BSPs carry AI pathfinding: a structure collision surface
        // with a pathfinding reference is ground the fight walks on, so
        // those surfaces bound the samples. Multiplayer maps have none and
        // are measured on every floor.
        let mut refs: Vec<Option<Vec<tags::pathfinding::Ref>>> = Vec::new();
        for &id in &level.bsps {
            refs.push(tags::pathfinding::PathfindingData::read(&mut map, id).ok().flatten().map(|pf| pf.refs));
        }
        let campaign = refs.iter().any(Option::is_some);
        let walkable = |s: &scenario_edit::collision_view::CollisionSurface| {
            refs.get(s.bsp)
                .and_then(|r| r.as_ref())
                .and_then(|r| r.get(s.surface))
                .is_some_and(|r| *r != tags::pathfinding::Ref::NONE)
        };
        // Unseen boundaries (no shader, or flagged invisible, bit 1) still
        // block rays but are never stood on.
        let visible = grounds(&mut map, &level, bsp);
        let chosen: Vec<_> = level.surfaces.iter().filter(|s| bsp.is_none_or(|b| s.bsp == b)).collect();
        let sectors: Vec<Vec<[f32; 3]>> = chosen
            .iter()
            .zip(&visible)
            .filter(|(s, g)| g.is_some() && s.flags & 0x02 == 0 && s.area() <= MAX_FLOOR_AREA)
            .filter(|(s, _)| if campaign { s.instance.is_none() && walkable(s) } else { s.normal()[2] >= metrics::FLOOR_COS })
            .map(|(s, _)| s.ring.clone())
            .collect();
        eprintln!("{name}: sampling {} {} surfaces", sectors.len(), if campaign { "walkable" } else { "visible floor" });
        let measured = metrics::measure_in(&polys, &sectors, &Options::default());
        if tiles_out.is_some() {
            let labels: Vec<u8> = visible.iter().map(|g| g.unwrap_or(0)).collect();
            let mut counts = [0usize; metrics::GROUNDS.len()];
            labels.iter().for_each(|&g| counts[usize::from(g)] += 1);
            eprintln!("{name}: surfaces by ground {:?}", metrics::GROUNDS.iter().zip(counts).collect::<Vec<_>>());
            let regions = Some(sectors.as_slice());
            let opts = Options { per_tile: Some(TILE_CAP), ..Options::default() };
            let tiles = metrics::tiles(&polys, Some(&labels), regions, &opts);
            eprintln!("{name}: {} spaces", tiles.len());
            for t in &tiles {
                let mut v = json(std::slice::from_ref(name), &t.profile);
                v["features"] = serde_json::json!(t.features.iter().map(round).collect::<Vec<_>>());
                tile_lines.push_str(&serde_json::to_string(&v)?);
                tile_lines.push('\n');
            }
        }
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
    if let Some(path) = tiles_out {
        std::fs::write(&path, &tile_lines).with_context(|| format!("write {}", path.display()))?;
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
            (label.to_string(), serde_json::json!({ "edges": edges, "share": h.iter().map(round).collect::<Vec<_>>() }))
        })
        .collect();
    serde_json::json!({ "maps": maps, "samples": p.samples, "histograms": histograms })
}

fn round(v: &f32) -> f64 {
    (f64::from(*v) * 1000.).round() / 1000.
}

/// The ground type of every collision surface, from the shader its
/// structure collision material names (`sbsp` +0x0c, 0x14-byte rows, the
/// shader's tag reference at +0 and again at +0xc). `None` is a surface
/// whose material names no shader: an unseen boundary. Instanced geometry
/// has no row here and
/// stays unknown.
fn grounds<R: std::io::Read + std::io::Seek>(map: &mut map::Map<R>, level: &LevelCollision, bsp: Option<usize>) -> Vec<Option<u8>> {
    let mut per_bsp: Vec<Vec<Option<u8>>> = Vec::new();
    for &id in &level.bsps {
        let mut read = || -> Option<Vec<Option<u8>>> {
            let address = map.tag(id).ok()?.location?.address;
            let bytes = map.read_tag_bytes(id).ok()?;
            let u32_at = |o: usize| bytes.get(o..o + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
            let (count, at) = (u32_at(0x0c)? as usize, u32_at(0x10)?.checked_sub(address)? as usize);
            // Each row names its shader twice; on disc maps the first
            // reference is null and the second (+0xc) carries it.
            let shaders: Vec<u32> = (0..count)
                .map(|i| {
                    let row = at + i * 0x14;
                    u32_at(row + 0x10).filter(|&id| id != u32::MAX).or_else(|| u32_at(row + 4)).unwrap_or(u32::MAX)
                })
                .collect();
            Some(
                shaders
                    .into_iter()
                    .map(|s| {
                        (s != u32::MAX)
                            .then(|| map.tag(map::TagId(s)).ok().and_then(|t| t.name.clone()).map_or(0, |n| metrics::ground_of(&n)))
                    })
                    .collect(),
            )
        };
        per_bsp.push(read().unwrap_or_default());
    }
    level
        .surfaces
        .iter()
        .filter(|s| bsp.is_none_or(|b| s.bsp == b))
        .map(|s| match s.instance {
            Some(_) => Some(0),
            None => per_bsp.get(s.bsp).and_then(|m| m.get(usize::from(s.material))).copied().unwrap_or(Some(0)),
        })
        .collect()
}

/// `h2 playspace archetypes TILES --groups N [--out FILE]`: group the spaces
/// of a `--tiles` file by their features and print each group: its size,
/// its centre and the maps it draws on. `--out` writes each group's mean
/// profile and centre.
fn archetypes(args: Vec<String>) -> Result<()> {
    let (mut input, mut k, mut out, mut seed) = (None, 8usize, None, 1u64);
    let mut inside_only: Vec<String> = INSIDE_ONLY.iter().map(|m| m.to_string()).collect();
    let mut args = args.into_iter();
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => HELP.exit(),
            "--groups" => k = args.next().context("--groups needs N")?.parse()?,
            "--seed" => seed = args.next().context("--seed needs N")?.parse()?,
            "--inside-only" => inside_only = args.next().context("--inside-only needs MAPS")?.split(',').filter(|m| !m.is_empty()).map(str::to_owned).collect(),
            "--out" => out = Some(PathBuf::from(args.next().context("--out needs FILE")?)),
            s if s.starts_with('-') => return Err(HELP.unknown(s)),
            _ => input = Some(PathBuf::from(a)),
        }
    }
    let input = input.ok_or_else(|| HELP.error("archetypes needs a --tiles file"))?;
    let text = std::fs::read_to_string(&input).with_context(|| format!("read {}", input.display()))?;
    let mut maps = Vec::new();
    let mut features = Vec::new();
    let mut profiles = Vec::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let v: serde_json::Value = serde_json::from_str(line)?;
        let map = v["maps"][0].as_str().unwrap_or("?");
        let inside = v["features"][0].as_f64().unwrap_or(0.);
        if inside_only.iter().any(|m| m == map) && inside < 0.5 {
            continue;
        }
        maps.push(v["maps"][0].as_str().unwrap_or("?").to_owned());
        features.push(v["features"].as_array().context("tile without features")?.iter().map(|x| x.as_f64().unwrap_or(0.) as f32).collect::<Vec<f32>>());
        profiles.push(Profile {
            samples: v["samples"].as_u64().unwrap_or(0) as usize,
            histograms: HISTOGRAMS
                .iter()
                .map(|(n, _)| v["histograms"][n]["share"].as_array().map_or(Vec::new(), |a| a.iter().map(|x| x.as_f64().unwrap_or(0.) as f32).collect()))
                .collect(),
        });
    }
    let (centres, group) = metrics::cluster(&features, k, seed);
    let mut written = Vec::new();
    for (c, centre) in centres.iter().enumerate() {
        let members: Vec<usize> = (0..group.len()).filter(|&i| group[i] == c).collect();
        let mut by_map: std::collections::BTreeMap<&str, usize> = Default::default();
        members.iter().for_each(|&i| *by_map.entry(maps[i].as_str()).or_default() += 1);
        let mut top: Vec<(&str, usize)> = by_map.into_iter().collect();
        top.sort_by(|a, b| b.1.cmp(&a.1));
        println!("archetype {c}: {} spaces", members.len());
        let centre_text: Vec<String> = FEATURES.iter().zip(centre).filter(|(_, v)| **v >= 0.05).map(|(n, v)| format!("{n} {v:.2}")).collect();
        println!("  {}", centre_text.join(", "));
        let maps_text: Vec<String> = top.iter().take(6).map(|(m, n)| format!("{m} {n}")).collect();
        println!("  maps: {}", maps_text.join(", "));
        let members_profiles: Vec<Profile> = members.iter().map(|&i| profiles[i].clone()).collect();
        if let Some(mean) = metrics::mean(&members_profiles) {
            let mut v = json(&top.iter().map(|(m, _)| m.to_string()).collect::<Vec<_>>(), &mean);
            v["spaces"] = serde_json::json!(members.len());
            v["centre"] = serde_json::Value::Object(FEATURES.iter().zip(centre).map(|(n, x)| (n.to_string(), serde_json::json!(round(x)))).collect());
            written.push(v);
        }
    }
    if let Some(out) = out {
        std::fs::write(&out, serde_json::to_string_pretty(&written)?).with_context(|| format!("write {}", out.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!(super::HELP, &[]);
    }
}

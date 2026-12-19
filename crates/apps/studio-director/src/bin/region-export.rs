//! Builds Incursion regions and writes them as game uploads, side by side
//! away from the run's route, so a driver can set them in a running game
//! and look at them (docs/apps/studio-director/incursion-regions.md,
//! "Looking at them"; docs/apps/studio-director/retail-ground.md).
//!
//! `REGION_EXPORT=<out.json> [REGION_FIT=content/incursion/regions/archetypes.json]
//! [REGION_AT=-24,-24] [REGION_GAP=2] [REGION_Z=0] [REGION_SEED=11]
//! cargo run --release -p studio-director --bin region-export`
//!
//! Without `REGION_RETAIL` it builds each fitted archetype's procedural
//! region. With `REGION_RETAIL=<windows.jsonl>` (from `h2 playspace terrain
//! --out`) it builds retail-ground regions instead:
//! `[REGION_STATS=content/incursion/terrain/placement-stats.json]
//! [REGION_STYLES=delta:2,beach:2,ascension:2]`, and scores each, and its
//! first source window unvaried, against every archetype of `REGION_FIT`.
//!
//! The output is `{seed, regions: [{name, ground, maps, at, start, end,
//! route, patches, instances, objects}]}`: `patches` are `world.patch.set`
//! patch wires and `instances` `world.instance.set` instances, both in world
//! units, ids prefixed with the region's name; `objects` are
//! `{tag, pos, yaw}` for `sim.spawn` (retail regions only). `start` and
//! `end` are the route's ends in world units.

use pathfind::metrics::{self, FEATURES, GROUNDS, Profile, Tile};
use serde_json::{Value, json};
use studio_director::director::live::place::region::fit::{gap as feature_gap, read_profile};
use studio_director::director::live::place::region::retail_ground::{self, Style};
use studio_director::director::live::place::region::{CONTROLS, Controls, PATCHES, Region, build};
use studio_director::director::terrain::{SIZE, Z_UNITS};

fn pair(s: &str) -> Option<[i32; 2]> {
    let (a, b) = s.split_once(',')?;
    Some([a.trim().parse().ok()?, b.trim().parse().ok()?])
}

fn read(path: &str) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| {
        eprintln!("{path}: {e}");
        std::process::exit(1);
    })
}

/// A region's patches and instances moved to lattice cell `at`, lifted by
/// `dz`, ids prefixed with `name`.
fn uploads(name: &str, region: &Region, at: [i32; 2], dz: f32) -> (Vec<Value>, Vec<Value>, Vec<[f32; 3]>) {
    let d = [at[0] as f32 * SIZE, at[1] as f32 * SIZE, dz];
    let moved = |p: &[f32; 3]| [p[0] + d[0], p[1] + d[1], p[2] + d[2]];
    let patches: Vec<Value> = region
        .patches
        .iter()
        .map(|p| {
            let mut p = p.clone();
            p.id = format!("{name}.{}", p.id);
            p.at = [p.at[0] + at[0], p.at[1] + at[1]];
            p.z0 += (dz * Z_UNITS).round() as i32;
            p.wire()
        })
        .collect();
    let instances: Vec<Value> = region
        .instances
        .iter()
        .map(|i| {
            let hulls: Vec<Value> = i
                .hulls
                .iter()
                .map(|h| {
                    let faces: Vec<Value> =
                        h.faces.iter().map(|f| json!({"ring": f.ring.iter().map(moved).collect::<Vec<_>>(), "material": f.material})).collect();
                    // n . (p + d) = d0 + n . d
                    let planes: Vec<[f32; 4]> = h.planes.iter().map(|q| [q[0], q[1], q[2], q[3] + q[0] * d[0] + q[1] * d[1] + q[2] * d[2]]).collect();
                    json!({"faces": faces, "planes": planes})
                })
                .collect();
            json!({"id": format!("{name}.{}", i.id), "hulls": hulls})
        })
        .collect();
    (patches, instances, region.route.iter().map(moved).collect())
}

/// The archetypes of a fit report: name, retail profile, centre.
fn archetypes(report: &Value) -> Vec<(String, Profile, Vec<f32>)> {
    report["targets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| t["map"].is_null())
        .filter_map(|t| {
            let profile = read_profile(&json!({"histograms": t["histograms"]["retail"]}))?;
            let centre = FEATURES.iter().map(|f| t["centre"][f].as_f64().map(|x| x as f32)).collect::<Option<Vec<_>>>()?;
            Some((t["name"].as_str()?.to_owned(), profile, centre))
        })
        .collect()
}

/// Mean profile distance and feature gap of `tiles` to each archetype,
/// nearest (distance + gap) first.
fn scores(tiles: &[Tile], arch: &[(String, Profile, Vec<f32>)]) -> Vec<(String, f32, f32)> {
    if tiles.is_empty() {
        return Vec::new();
    }
    let mut features = vec![0.; FEATURES.len()];
    for t in tiles {
        features.iter_mut().zip(&t.features).for_each(|(o, v)| *o += v / tiles.len() as f32);
    }
    let mut out: Vec<(String, f32, f32)> = arch
        .iter()
        .map(|(n, p, c)| (n.clone(), tiles.iter().map(|t| metrics::distance(&t.profile, p)).sum::<f32>() / tiles.len() as f32, feature_gap(&features, c)))
        .collect();
    out.sort_by(|a, b| (a.1 + a.2).total_cmp(&(b.1 + b.2)));
    out
}

fn main() {
    let var = |k: &str| std::env::var(k).ok();
    let Some(out) = var("REGION_EXPORT") else {
        eprintln!("set REGION_EXPORT (output JSON)");
        std::process::exit(2);
    };
    let fit = var("REGION_FIT").unwrap_or_else(|| "content/incursion/regions/archetypes.json".into());
    let origin = var("REGION_AT").and_then(|v| pair(&v)).unwrap_or([-24, -24]);
    let gap: i32 = var("REGION_GAP").and_then(|v| v.parse().ok()).unwrap_or(2);
    let dz: f32 = var("REGION_Z").and_then(|v| v.parse().ok()).unwrap_or(0.);
    let seed: u64 = var("REGION_SEED").and_then(|v| v.parse().ok()).unwrap_or(11);
    let report: Value = serde_json::from_str(&read(&fit)).unwrap_or_else(|e| {
        eprintln!("{fit}: {e}");
        std::process::exit(1);
    });
    let mut regions = Vec::new();
    let next_at = |n: usize| [origin[0] + n as i32 * (PATCHES as i32 + gap), origin[1]];
    if let Some(retail) = var("REGION_RETAIL") {
        let stats = var("REGION_STATS").unwrap_or_else(|| "content/incursion/terrain/placement-stats.json".into());
        let sources = retail_ground::read_sources(&read(&retail)).unwrap_or_else(|e| {
            eprintln!("{retail}: {e}");
            std::process::exit(1);
        });
        let models = retail_ground::read_models(&read(&stats)).unwrap_or_else(|e| {
            eprintln!("{stats}: {e}");
            std::process::exit(1);
        });
        let arch = archetypes(&report);
        let styles = var("REGION_STYLES").unwrap_or_else(|| "delta:2,beach:2,ascension:2".into());
        for spec in styles.split(',').filter(|s| !s.is_empty()) {
            let (style, count) = spec.split_once(':').unwrap_or((spec, "1"));
            let Some(style) = Style::ALL.into_iter().find(|s| s.name() == style) else {
                eprintln!("unknown style {style}");
                std::process::exit(2);
            };
            for k in 0..count.parse::<u64>().unwrap_or(1) {
                let s = seed + k * 101;
                let Some(built) = retail_ground::build(style, &sources, &models, s) else {
                    eprintln!("{}: no windows", style.name());
                    continue;
                };
                let name = format!("{}{k}", style.name());
                let at = next_at(regions.len());
                let (patches, instances, route) = uploads(&name, &built.region, at, dz);
                let d = [at[0] as f32 * SIZE, at[1] as f32 * SIZE, dz];
                let objects: Vec<Value> =
                    built.objects.iter().map(|o| json!({"tag": o.tag, "class": pathfind::terrain::CLASSES[o.class], "pos": [o.pos[0] + d[0], o.pos[1] + d[1], o.pos[2] + d[2]], "yaw": o.yaw})).collect();
                let tiles = built.region.tiles();
                let score = scores(&tiles, &arch);
                // The first source as it is, routed the same way.
                let src = sources.iter().find(|w| w.map == built.sources[0].0 && w.window.origin == built.sources[0].1).map(|w| retail_ground::source_region(style, &w.window, s));
                let src_score = src.as_ref().map(|r| scores(&r.tiles(), &arch)).unwrap_or_default();
                let near = score.first().cloned().unwrap_or_default();
                let src_near = src_score.first().cloned().unwrap_or_default();
                // The varied region against the archetype its source is nearest.
                let same = score.iter().find(|x| x.0 == src_near.0).cloned().unwrap_or_default();
                eprintln!(
                    "{name:<11} from {:?}  relief {:.1}  reach {:.2}  route_ok {}  objects {}  spaces {}  nearest {} d {:.3} gap {:.3}  source nearest {} d {:.3} gap {:.3}  vs it d {:.3} gap {:.3}",
                    built.sources.iter().map(|s| format!("{}@{:.0},{:.0}/t{}", s.0, s.1[0], s.1[1], s.2)).collect::<Vec<_>>(),
                    built.relief,
                    built.region.reach,
                    built.region.route_ok,
                    objects.len(),
                    tiles.len(),
                    near.0,
                    near.1,
                    near.2,
                    src_near.0,
                    src_near.1,
                    src_near.2,
                    same.1,
                    same.2
                );
                regions.push(json!({
                    "name": name,
                    "style": style.name(),
                    "ground": GROUNDS[usize::from(built.region.ground).min(GROUNDS.len() - 1)],
                    "maps": built.sources.iter().map(|s| s.0.clone()).collect::<Vec<_>>(),
                    "at": at,
                    "start": route.first(),
                    "end": route.last(),
                    "route": route,
                    "reach": built.region.reach,
                    "route_ok": built.region.route_ok,
                    "relief": built.relief,
                    "score": score.iter().take(3).map(|(n, d, g)| json!({"archetype": n, "distance": d, "gap": g})).collect::<Vec<_>>(),
                    "source_score": src_score.iter().take(3).map(|(n, d, g)| json!({"archetype": n, "distance": d, "gap": g})).collect::<Vec<_>>(),
                    "patches": patches,
                    "instances": instances,
                    "objects": objects,
                }));
            }
        }
    } else {
        // The archetypes, not their per-map targets.
        for t in report["targets"].as_array().into_iter().flatten().filter(|t| t["map"].is_null()) {
            let name = t["name"].as_str().unwrap_or("?").to_owned();
            let controls = Controls(std::array::from_fn(|k| t["controls"][CONTROLS[k]].as_f64().unwrap_or(0.5) as f32));
            let ground = GROUNDS.iter().position(|g| Some(*g) == t["ground"].as_str()).unwrap_or(0) as u8;
            let region = build(&controls, ground, seed);
            let at = next_at(regions.len());
            let (patches, instances, route) = uploads(&name, &region, at, dz);
            eprintln!(
                "{name:<4} {:<7} at {:?}  patches {}  instances {}  reach {:.2}  route_ok {}",
                GROUNDS[ground as usize],
                at,
                patches.len(),
                instances.len(),
                region.reach,
                region.route_ok
            );
            regions.push(json!({
                "name": name,
                "ground": GROUNDS[ground as usize],
                "maps": t["maps"],
                "controls": t["controls"],
                "at": at,
                "start": route.first(),
                "end": route.last(),
                "route": route,
                "reach": region.reach,
                "route_ok": region.route_ok,
                "patches": patches,
                "instances": instances,
            }));
        }
    }
    let text = json!({"seed": seed, "regions": regions}).to_string();
    if let Err(e) = std::fs::write(&out, text) {
        eprintln!("{out}: {e}");
        std::process::exit(1);
    }
}

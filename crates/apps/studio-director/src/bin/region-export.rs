//! Builds each fitted Incursion archetype's region and writes it as game
//! uploads, the regions side by side away from the run's route, so a driver
//! can set them in a running game and look at them
//! (docs/apps/studio-director/incursion-regions.md, "Looking at them").
//!
//! `REGION_EXPORT=<out.json> [REGION_FIT=content/incursion/regions/archetypes.json]
//! [REGION_AT=-24,-24] [REGION_GAP=2] [REGION_Z=0] [REGION_SEED=11]
//! cargo run --release -p studio-director --bin region-export`
//!
//! The output is `{seed, regions: [{name, ground, maps, at, start, end,
//! route, patches, instances}]}`: `patches` are `world.patch.set` patch
//! wires and `instances` `world.instance.set` instances, both in world
//! units, ids prefixed with the archetype's name. `start` and `end` are the
//! route's ends in world units.

use pathfind::metrics::GROUNDS;
use serde_json::{Value, json};
use studio_director::director::live::place::region::{CONTROLS, Controls, PATCHES, build};
use studio_director::director::terrain::{SIZE, Z_UNITS};

fn pair(s: &str) -> Option<[i32; 2]> {
    let (a, b) = s.split_once(',')?;
    Some([a.trim().parse().ok()?, b.trim().parse().ok()?])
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
    let report: Value = match std::fs::read_to_string(&fit).map_err(|e| e.to_string()).and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string())) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{fit}: {e}");
            std::process::exit(1);
        }
    };
    let mut regions = Vec::new();
    // The archetypes, not their per-map targets.
    for t in report["targets"].as_array().into_iter().flatten().filter(|t| t["map"].is_null()) {
        let name = t["name"].as_str().unwrap_or("?").to_owned();
        let controls = Controls(std::array::from_fn(|k| t["controls"][CONTROLS[k]].as_f64().unwrap_or(0.5) as f32));
        let ground = GROUNDS.iter().position(|g| Some(*g) == t["ground"].as_str()).unwrap_or(0) as u8;
        let region = build(&controls, ground, seed);
        let at = [origin[0] + regions.len() as i32 * (PATCHES as i32 + gap), origin[1]];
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
                        let faces: Vec<Value> = h
                            .faces
                            .iter()
                            .map(|f| json!({"ring": f.ring.iter().map(moved).collect::<Vec<_>>(), "material": f.material}))
                            .collect();
                        // n . (p + d) = d0 + n . d
                        let planes: Vec<[f32; 4]> =
                            h.planes.iter().map(|q| [q[0], q[1], q[2], q[3] + q[0] * d[0] + q[1] * d[1] + q[2] * d[2]]).collect();
                        json!({"faces": faces, "planes": planes})
                    })
                    .collect();
                json!({"id": format!("{name}.{}", i.id), "hulls": hulls})
            })
            .collect();
        let route: Vec<[f32; 3]> = region.route.iter().map(moved).collect();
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
    let text = json!({"seed": seed, "regions": regions}).to_string();
    if let Err(e) = std::fs::write(&out, text) {
        eprintln!("{out}: {e}");
        std::process::exit(1);
    }
}

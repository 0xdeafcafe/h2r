//! Import one diagnostic E10 variant into a reusable scratch store.
use std::path::Path;

use campaign_evolved_import::{
    BspGeometry, LevelGeometry, MaterialGeometry, import_e10_with_scenario,
    source::{SourceScenario, read_e10_scenario},
};
use campaign_evolved_map::Container;
use campaign_evolved_tags::Definitions;

fn contains(bounds: [[f32; 2]; 3], point: [f32; 3]) -> bool {
    point.into_iter().zip(bounds).all(|(value, [lo, hi])| {
        (lo - 0.001..=hi + 0.001).contains(&value)
    })
}

fn floor_geometry(source: &mut SourceScenario) -> LevelGeometry {
    let bsps = source
        .bsps
        .iter_mut()
        .map(|bsp| {
            let [[left, right], [near, far], [bottom, _]] = bsp.bounds;
            let z = source.starts.iter()
                .filter(|start| contains(bsp.bounds, start.position))
                .min_by_key(|start| (start.insertion != 0, start.insertion, start.slot))
                .map_or(bottom, |start| start.position[2] - 0.125);
            bsp.structure.push_str("_scenario_floor");
            let name = bsp.structure.rsplit('\\').next().unwrap().to_owned();
            let [a, b, c, d] = [[left, near, z], [right, near, z], [right, far, z], [left, far, z]];
            BspGeometry {
                name,
                materials: vec![MaterialGeometry {
                    name: "diagnostic floor".into(),
                    triangles: vec![[a, b, c], [a, c, d]],
                }],
            }
        }).collect();
    LevelGeometry::Authored(bsps)
}

fn opening_geometry(
    source: &mut SourceScenario,
    utoc: &Path,
    definitions: &Path,
) -> Result<LevelGeometry, String> {
    let start = source.starts.iter()
        .min_by_key(|start| (start.insertion != 0, start.insertion, start.slot))
        .ok_or("E10 has no player starts")?;
    let opening = source.bsps.iter()
        .position(|bsp| contains(bsp.bounds, start.position))
        .ok_or("E10's opening start is outside the source BSP bounds")?;
    let reference = source.bsps.remove(opening);
    let bounds = reference.bounds;
    let leaf = reference.structure.rsplit('\\').next().unwrap();
    let suffix = format!("/e10/_generated_/{leaf}-scenario_structure_bsp.uasset").to_ascii_lowercase();
    let mut container = Container::open(utoc).map_err(|error| error.to_string())?;
    let package = container.packages().iter()
        .find(|package| package.name.to_ascii_lowercase().ends_with(&suffix))
        .ok_or_else(|| format!("no structure package for {leaf}"))?
        .name.clone();
    let defs = Definitions::load_dir(definitions).map_err(|error| error.to_string())?;
    let mut bsp = campaign_evolved_convert::source::read_gray_box(&mut container, &package, &defs)?;
    bsp.name = leaf.to_owned();
    source.bsps = vec![reference];
    source.starts.retain(|start| contains(bounds, start.position));
    source.placements.retain(|placement| contains(bounds, placement.position));
    Ok(LevelGeometry::CollisionDerived(vec![bsp]))
}

fn main() -> Result<(), String> {
    tags::defs::install(tag_defs_data::FILES);
    campaign_evolved_import::register();
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [mode, utoc, defs, store] = args.as_slice() else {
        return Err("usage: scenario_bisect MODE UTOC DEFINITIONS SCRATCH_TAG_STORE".into());
    };
    let mode = mode.to_str().ok_or("mode must be UTF-8")?;
    let (utoc, defs, store) = (Path::new(utoc), Path::new(defs), Path::new(store));
    let mut source = read_e10_scenario(utoc, defs)?;
    let geometry = match mode {
        "scenario-floor" => floor_geometry(&mut source),
        "no-placements" | "no-volumes" | "one-placement" => {
            let geometry = opening_geometry(&mut source, utoc, defs)?;
            match mode {
                "no-placements" => source.placements.clear(),
                "no-volumes" => {
                    source.volumes.clear();
                    source.kill_triggers.clear();
                }
                "one-placement" => {
                    let index = source.placements.iter().position(|row| {
                        row.block == "crates" && row.placement_flags & 9 == 0
                            && row.asset.as_ref().is_some_and(|asset| {
                                asset.path.contains("crate_space_a")
                            })
                    }).ok_or("no active crate_space_a placement in the opening BSP")?;
                    let placement = source.placements.swap_remove(index);
                    eprintln!("single placement: {:?}", placement.asset);
                    source.placements = vec![placement];
                }
                _ => unreachable!(),
            }
            geometry
        }
        _ => return Err(format!("unknown mode {mode}")),
    };
    eprintln!(
        "{mode}: {} source BSPs, {} starts, {} placements, {} volumes",
        source.bsps.len(), source.starts.len(), source.placements.len(), source.volumes.len()
    );
    let report = import_e10_with_scenario(store, &geometry, &source)?;
    let placed: usize = report.placements.values().map(|count| count.placed).sum();
    if mode == "one-placement" && placed != 1 {
        return Err(format!("single placement failed to resolve; placed {placed}"));
    }
    eprintln!("{mode}: placed {placed}, {report:?}");
    Ok(())
}

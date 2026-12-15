//! E10 checks against the owner's install and external tag definitions.

use std::{collections::BTreeMap, path::PathBuf};

use campaign_evolved_map::Container;
use campaign_evolved_tags::{Definitions, Struct, Value, decode, read_tag};

const GENERATED: &str = "Tags/Levels/Halo1/Solo/Extra/E10/_Generated_/";
const SCENARIO: &str = "Tags/Levels/Halo1/Solo/Extra/E10/_Generated_/E10-scenario.uasset";
const SCENARIO_PAYLOAD: &str = "Tags/Levels/Halo1/Solo/Extra/E10/_Generated_/E10-scenario.ubulk";

fn bounds(root: &Struct, axes: [&str; 3]) -> [[f32; 2]; 3] {
    axes.map(|axis| {
        let Some(Value::Bounds(bounds)) = root.get(axis) else {
            panic!("missing real bounds at {axis}");
        };
        assert!(bounds[0].is_finite() && bounds[1].is_finite() && bounds[0] < bounds[1]);
        *bounds
    })
}

const WORLD_AXES: [&str; 3] = ["world bounds x", "world bounds y", "world bounds z"];

fn contains(bounds: [[f32; 2]; 3], point: [f32; 3]) -> bool {
    bounds
        .into_iter()
        .zip(point)
        .all(|([min, max], coordinate)| (min - 0.001..=max + 0.001).contains(&coordinate))
}

#[test]
fn e10_scenario_and_structure_bsps() {
    let (Some(paks), Some(definitions)) = (
        std::env::var_os("CAMPAIGN_EVOLVED_PAKS"),
        std::env::var_os("CAMPAIGN_EVOLVED_DEFINITIONS"),
    ) else {
        return;
    };

    let defs = Definitions::load_dir(&PathBuf::from(definitions)).unwrap();
    let mut container =
        Container::open(&PathBuf::from(paks).join("pakchunk510-Windows.utoc")).unwrap();
    let bsp_packages: BTreeMap<_, _> = container
        .packages()
        .iter()
        .filter_map(|package| {
            let stem = package
                .name
                .strip_prefix(GENERATED)?
                .strip_suffix("-scenario_structure_bsp.uasset")?;
            Some((stem.to_ascii_lowercase(), package.name.clone()))
        })
        .collect();
    assert_eq!(bsp_packages.len(), 11);

    let scenario = read_tag(&mut container, SCENARIO, &defs).unwrap();
    assert_eq!((scenario.group.as_str(), scenario.version), ("scnr", 2));
    // The scenario_type_enum's solo option is its first entry, with index zero.
    assert_eq!(scenario.root.integer("type"), Some(0));
    for (field, count) in [
        ("zone sets", 5),
        ("player starting locations", 32),
        ("trigger volumes", 162),
        ("object names", 878),
    ] {
        assert_eq!(scenario.root.block(field).unwrap().len(), count, "{field}");
    }
    let references = scenario.root.block("structure bsps").unwrap();
    assert_eq!(references.len(), bsp_packages.len());
    let scenario_boxes: Vec<_> = references
        .iter()
        .map(|entry| bounds(entry, WORLD_AXES))
        .collect();
    for start in scenario.root.block("player starting locations").unwrap() {
        let position = start.point3("position").unwrap();
        assert!(
            scenario_boxes
                .iter()
                .any(|&bounds| contains(bounds, position)),
            "{position:?}"
        );
    }

    // A successful decode checks all chunk boundaries. Confirm that surplus
    // bytes outside the root chunk also cause the real payload to be rejected.
    let mut payload = container.read_package(SCENARIO_PAYLOAD).unwrap();
    assert_eq!(payload.len(), 3_933_076);
    payload.push(0);
    assert!(decode(&payload, defs.get("scnr").unwrap()).is_err());
    drop(payload);

    let mut remaining = bsp_packages;
    let order = [4, 8, 6, 11, 1, 7, 2, 9, 3, 5, 10];
    let instance_counts = [1852, 83, 1768, 92, 468, 106, 332, 938, 378, 128, 84];
    for (entry, bsp_number) in references.iter().zip(order) {
        let reference = entry.reference("structure bsp").unwrap();
        assert_eq!(reference.group, "sbsp");
        let stem = reference
            .path
            .strip_prefix(r"levels\halo1\solo\extra\e10\")
            .unwrap_or_else(|| panic!("unexpected BSP reference {:?}", reference.path));
        assert!(stem.starts_with(&format!("bsp_{bsp_number}_")), "{stem}");
        let asset = remaining
            .remove(stem)
            .unwrap_or_else(|| panic!("unresolved or repeated BSP reference {:?}", reference.path));

        let lighting = entry.reference("structure lighting_info").unwrap();
        assert_eq!(lighting.group, "stli");
        assert_eq!(lighting.path, reference.path);
        let lighting_asset = asset.replace(
            "-scenario_structure_bsp.",
            "-scenario_structure_lighting_info.",
        );
        assert!(
            container.package(&lighting_asset).is_some(),
            "{lighting_asset}"
        );

        let bulk = asset.replace(".uasset", ".ubulk");
        let bulk_info = container.package(&bulk).unwrap();
        if stem == "bsp_9_liftroom" {
            assert_eq!(bulk_info.size, 10_950_353);
        }
        let bsp =
            read_tag(&mut container, &asset, &defs).unwrap_or_else(|err| panic!("{asset}: {err}"));
        assert_eq!((bsp.group.as_str(), bsp.version), ("sbsp", 5), "{asset}");
        let clusters = bsp.root.block("clusters").unwrap();
        assert_eq!(clusters.len(), 1, "{asset}");
        assert_eq!(
            bsp.root.block("seam identifiers").unwrap().len(),
            13,
            "{asset}"
        );
        let instances = bsp.root.block("instanced geometry instances").unwrap();
        assert_eq!(instances.len(), instance_counts[bsp_number - 1], "{asset}");
        let bsp_bounds = bounds(&bsp.root, WORLD_AXES);
        let scenario_bounds = bounds(entry, WORLD_AXES);
        for ([bsp_min, bsp_max], [scenario_min, scenario_max]) in
            bsp_bounds.into_iter().zip(scenario_bounds)
        {
            assert!(
                scenario_min <= bsp_max && bsp_min <= scenario_max,
                "{asset}"
            );
        }

        if stem == "bsp_9_liftroom" {
            assert!(bsp.root.block("cluster portals").unwrap().is_empty());
            assert_eq!(bsp.root.block("materials").unwrap().len(), 7);
            let center = bounds(&clusters[0], ["bounds x", "bounds y", "bounds z"])
                .map(|[min, max]| min.midpoint(max));
            let origin = instances[0].point3("position").unwrap();
            assert!(
                contains(bsp_bounds, origin),
                "{asset}: instance origin {origin:?} outside {bsp_bounds:?}"
            );
            assert!(
                contains(bsp_bounds, center),
                "{asset}: {center:?} outside {bsp_bounds:?}"
            );
        }
    }
    assert!(remaining.is_empty());
}

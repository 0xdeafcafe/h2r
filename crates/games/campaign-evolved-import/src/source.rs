//! E10's decoded scenario inputs, independent of the structure writer.

use std::{collections::BTreeMap, path::Path};

use campaign_evolved_map::Container;
use campaign_evolved_tags::{Definitions, Struct, TagRef, Value};
use serde::Serialize;

const SCENARIO: &str = "Tags/Levels/Halo1/Solo/Extra/E10/_Generated_/E10-scenario.uasset";

#[derive(Debug, Serialize)]
pub struct SourceScenario {
    pub bsps: Vec<SourceBsp>,
    pub zones: Vec<SourceZone>,
    pub starts: Vec<SourceStart>,
    pub volumes: Vec<SourceVolume>,
    pub kill_triggers: Vec<SourceKillTrigger>,
    pub object_names: Vec<Option<u32>>,
    pub placements: Vec<SourcePlacement>,
    /// Source blocks and script string bytes that still need a campaign port.
    pub campaign: BTreeMap<String, usize>,
}

#[derive(Debug, Serialize)]
pub struct SourceBsp {
    pub structure: String,
    pub lighting: String,
    pub bounds: [[f32; 2]; 3],
}

#[derive(Debug, Serialize)]
pub struct SourceZone {
    pub name: String,
    pub bsp_flags: u64,
}

#[derive(Debug, Serialize)]
pub struct SourceStart {
    pub position: [f32; 3],
    pub facing: f32,
    pub pitch: f32,
    pub insertion: i64,
    pub slot: i64,
}

#[derive(Debug, Serialize)]
pub struct SourceVolume {
    pub name_id: Option<u32>,
    pub object_name: i64,
    pub kind: i64,
    pub position: [f32; 3],
    pub forward: [f32; 3],
    pub up: [f32; 3],
    pub extents: [f32; 3],
    pub sector: Vec<[f32; 3]>,
}

#[derive(Debug, Serialize)]
pub struct SourceKillTrigger {
    pub volume: i64,
    pub flags: u64,
}

#[derive(Debug, Serialize)]
pub struct SourcePlacement {
    pub block: &'static str,
    pub index: usize,
    pub name_index: i64,
    pub asset: Option<SourceAsset>,
    pub position: [f32; 3],
    pub rotation: [f32; 3],
    pub scale: f32,
    pub placement_flags: u64,
}

#[derive(Debug, Serialize)]
pub struct SourceAsset {
    pub group: String,
    pub path: String,
}

const PALETTES: &[(&str, &str)] = &[
    ("scenery", "scenery palette"),
    ("bipeds", "biped palette"),
    ("vehicles", "vehicle palette"),
    ("equipment", "equipment palette"),
    ("weapons", "weapon palette"),
    ("machines", "machine palette"),
    ("terminals", "terminal palette"),
    ("controls", "control palette"),
    ("sound scenery", "sound scenery palette"),
    ("giants", "giant palette"),
    ("effect scenery", "effect scenery palette"),
    ("crates", "crate palette"),
    ("creatures", "creature palette"),
];

/// Decode the E10 campaign scenario from its mount-relative package.
pub fn read_e10_scenario(container: &Path, definitions: &Path) -> Result<SourceScenario, String> {
    let (mut container, defs) = open_e10(container, definitions)?;
    scenario(&mut container, &defs)
}

/// Decode the scenario and its BSPs in source reference order.
pub fn read_e10(
    container: &Path,
    definitions: &Path,
) -> Result<(SourceScenario, crate::LevelGeometry), String> {
    let (mut container, defs) = open_e10(container, definitions)?;
    let source = scenario(&mut container, &defs)?;
    let mut bsps = Vec::with_capacity(source.bsps.len());
    for reference in &source.bsps {
        let leaf = crate::scenario::bsp_name(&reference.structure);
        let suffix =
            format!("/e10/_generated_/{leaf}-scenario_structure_bsp.uasset").to_ascii_lowercase();
        let package = container
            .packages()
            .iter()
            .find(|package| package.name.to_ascii_lowercase().ends_with(&suffix))
            .ok_or_else(|| format!("E10 BSP package not found for {}", reference.structure))?
            .name
            .clone();
        let mut bsp = campaign_evolved_convert::source::read_gray_box(&mut container, &package, &defs)?;
        bsp.name = leaf.to_owned();
        bsps.push(bsp);
    }
    Ok((source, crate::LevelGeometry::CollisionDerived(bsps)))
}

fn open_e10(container: &Path, definitions: &Path) -> Result<(Container, Definitions), String> {
    let defs = Definitions::load_dir(definitions)
        .map_err(|e| format!("{}: {e}", definitions.display()))?;
    let container = Container::open(container).map_err(|e| e.to_string())?;
    Ok((container, defs))
}

fn scenario(container: &mut Container, defs: &Definitions) -> Result<SourceScenario, String> {
    let tag = campaign_evolved_tags::read_tag(container, SCENARIO, defs)
        .map_err(|e| format!("{SCENARIO}: {e}"))?;
    if tag.group != "scnr" || tag.root.integer("type") != Some(0) {
        return Err(format!("{SCENARIO}: expected a campaign scenario"));
    }
    let root = &tag.root;
    Ok(SourceScenario {
        bsps: rows(root, "structure bsps", |row| {
            let bounds = |axis| match row.get(axis) {
                Some(Value::Bounds(value))
                    if value.iter().all(|v| v.is_finite()) && value[0] <= value[1] =>
                {
                    Ok(*value)
                }
                _ => Err(missing(axis)),
            };
            Ok(SourceBsp {
                structure: asset(row, "structure bsp", "sbsp")?.path.clone(),
                lighting: asset(row, "structure lighting_info", "stli")?.path.clone(),
                bounds: [
                    bounds("world bounds x")?,
                    bounds("world bounds y")?,
                    bounds("world bounds z")?,
                ],
            })
        })?,
        zones: rows(root, "zone sets", |row| {
            Ok(SourceZone {
                name: row
                    .string("name string")
                    .ok_or_else(|| missing("name string"))?
                    .to_owned(),
                bsp_flags: row
                    .flags("bsp zone flags")
                    .ok_or_else(|| missing("bsp zone flags"))?,
            })
        })?,
        starts: rows(root, "player starting locations", |row| {
            Ok(SourceStart {
                position: point(row, "position")?,
                facing: real(row, "facing")?,
                pitch: real(row, "pitch")?,
                insertion: integer(row, "insertion point index")?,
                slot: integer(row, "campaign player slot")?,
            })
        })?,
        volumes: rows(root, "trigger volumes", |row| {
            Ok(SourceVolume {
                name_id: name_id(row),
                object_name: integer(row, "object name")?,
                kind: integer(row, "type")?,
                position: point(row, "position")?,
                forward: point(row, "forward")?,
                up: point(row, "up")?,
                extents: point(row, "extents")?,
                sector: rows(row, "sector points", |point_row| {
                    point(point_row, "position")
                })?,
            })
        })?,
        kill_triggers: rows(root, "scenario kill triggers", |row| {
            Ok(SourceKillTrigger {
                volume: integer(row, "trigger volume")?,
                flags: row.flags("flags").ok_or_else(|| missing("flags"))?,
            })
        })?,
        object_names: rows(root, "object names", |row| Ok(name_id(row)))?,
        placements: placements(root)?,
        campaign: [
            "insertion points",
            "scripts",
            "script string data",
            "scripting data",
            "mission dialogue",
            "cinematics",
            "zone set switch trigger volumes",
            "scenario safe zone triggers",
            "squads",
        ]
        .into_iter()
        .filter_map(|name| {
            let count = root
                .block(name)
                .map(<[Struct]>::len)
                .or_else(|| root.data(name).map(<[u8]>::len))?;
            Some((name.to_owned(), count))
        })
        .collect(),
    })
}

/// File the decoded source alongside the installed level. The playable
/// stand-in scenario keeps its own start and structure until the matching
/// source BSPs can be installed with the decoded scenario.
pub fn store_e10_scenario(store: &Path, scenario: &SourceScenario) -> Result<(), String> {
    let path = level_store::level_dir(&store.join(crate::game().dir()), "e10")
        .join("source-scenario.json");
    let json = serde_json::to_vec_pretty(scenario).map_err(|e| e.to_string())?;
    tags::repo::store::write_atomic(&path, &json).map_err(|e| format!("{}: {e}", path.display()))
}

fn placements(root: &Struct) -> Result<Vec<SourcePlacement>, String> {
    let mut placements = Vec::new();
    for &(block, palette) in PALETTES {
        let entries = root.block(block).ok_or_else(|| missing(block))?;
        let palette = root.block(palette).ok_or_else(|| missing(palette))?;
        for (index, row) in entries.iter().enumerate() {
            let placement = || {
                let asset = placement_asset(integer(row, "type")?, palette)?;
                let data = row
                    .structure("object data")
                    .ok_or_else(|| missing("object data"))?;
                let Some(Value::Euler3(rotation)) = data.get("rotation") else {
                    return Err(missing("rotation"));
                };
                if !rotation.iter().all(|v| v.is_finite()) {
                    return Err(missing("rotation"));
                }
                Ok(SourcePlacement {
                    block,
                    index,
                    name_index: integer(row, "name")?,
                    asset,
                    position: point(data, "position")?,
                    rotation: *rotation,
                    scale: real(data, "scale")?,
                    placement_flags: data
                        .flags("placement flags")
                        .ok_or_else(|| missing("placement flags"))?,
                })
            };
            placements.push(placement().map_err(|e| format!("{block}[{index}]: {e}"))?);
        }
    }
    Ok(placements)
}

fn placement_asset(index: i64, palette: &[Struct]) -> Result<Option<SourceAsset>, String> {
    if index == -1 {
        return Ok(None);
    }
    let row = usize::try_from(index)
        .ok()
        .and_then(|i| palette.get(i))
        .ok_or_else(|| format!("palette index {index} outside {} entries", palette.len()))?;
    let reference = row.reference("name").ok_or_else(|| missing("name"))?;
    Ok((!reference.path.is_empty()).then(|| SourceAsset {
        group: reference.group.clone(),
        path: reference.path.clone(),
    }))
}

fn rows<T>(
    root: &Struct,
    name: &str,
    read: impl Fn(&Struct) -> Result<T, String>,
) -> Result<Vec<T>, String> {
    root.block(name)
        .ok_or_else(|| missing(name))?
        .iter()
        .enumerate()
        .map(|(i, row)| read(row).map_err(|e| format!("{name}[{i}]: {e}")))
        .collect()
}

fn missing(name: &str) -> String {
    format!("missing or invalid {name:?}")
}

fn point(row: &Struct, name: &str) -> Result<[f32; 3], String> {
    row.point3(name)
        .filter(|v| v.iter().all(|x| x.is_finite()))
        .ok_or_else(|| missing(name))
}

fn real(row: &Struct, name: &str) -> Result<f32, String> {
    row.real(name)
        .filter(|v| v.is_finite())
        .ok_or_else(|| missing(name))
}

fn integer(row: &Struct, name: &str) -> Result<i64, String> {
    row.integer(name).ok_or_else(|| missing(name))
}

fn name_id(row: &Struct) -> Option<u32> {
    match row.get("name") {
        Some(Value::StringId(id)) => Some(*id),
        _ => None,
    }
}

fn asset<'a>(row: &'a Struct, name: &str, group: &str) -> Result<&'a TagRef, String> {
    row.reference(name)
        .filter(|reference| !reference.path.is_empty() && group == reference.group)
        .ok_or_else(|| missing(name))
}

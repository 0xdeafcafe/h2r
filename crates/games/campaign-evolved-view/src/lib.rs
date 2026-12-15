//! Campaign Evolved levels as a read-only inventory of their container
//! sources (docs/games/campaign-evolved/view.md). No game data is modified.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::path::Path;
use serde::Serialize;

/// The stable key used by Studio's game registry.
pub const GAME: &str = "campaign-evolved";
const FRAMING_PREFIX_BYTES: usize = 0x1_0000;

/// A source tag family used to describe the parts of a level.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TagSource {
    /// Tag name without its package extension.
    pub name: String,
    /// Tag class inferred from the game's package suffix.
    pub class: String,
    /// The `.uasset` header size in bytes, when present.
    pub asset_bytes: Option<u64>,
    /// The `.ubulk` payload size in bytes, when present.
    pub bulk_bytes: Option<u64>,
    /// Framing group, if a bulk payload could be read.
    pub group: Option<String>,
    /// Definition version, if a bulk payload could be read.
    pub version: Option<u32>,
    /// Framing string count, if a bulk payload could be read.
    pub strings: Option<usize>,
    /// Why framing could not be read, if applicable.
    pub framing_error: Option<String>,
}

/// Counts of Unreal assets under the level's `Levels/` tree.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct UnrealFiles {
    /// Number of `.umap` files.
    pub umap: usize,
    /// Number of `.uasset` files.
    pub uasset: usize,
    /// Number of `.ubulk` files.
    pub ubulk: usize,
}

/// Read-only inventory of one Campaign Evolved level container.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct EvolvedView {
    /// Container stem, such as `pakchunk510-Windows`.
    pub name: String,
    /// The container's UE mount point.
    pub mount_point: String,
    /// UE files under `Levels/`.
    pub unreal: UnrealFiles,
    /// Tags used by the level, in package-name order.
    pub tags: Vec<TagSource>,
    /// Container directory index, grouped by each package's parent folder.
    pub directories: std::collections::BTreeMap<String, Vec<PackageFile>>,
    /// Decoded campaign scenario facts, when external definitions are supplied.
    pub scenario: Option<ScenarioFacts>,
}

/// A file named by the container's directory index.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct PackageFile {
    /// Full path relative to the container mount point.
    pub path: String,
    /// Uncompressed package size in bytes.
    pub size: u64,
}

/// Facts decoded from a level's scenario tag.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ScenarioFacts {
    /// Structure BSP references in scenario order.
    pub bsps: Vec<BspFacts>,
    /// Player start positions.
    pub player_starts: Vec<[f32; 3]>,
    /// Number of trigger volumes.
    pub trigger_volumes: usize,
}

/// Facts decoded from a scenario's referenced structure BSP.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct BspFacts {
    /// Referenced BSP tag path.
    pub path: String,
    /// Referenced lighting tag path.
    pub lighting: String,
    /// BSP `.uasset` size.
    pub asset_bytes: Option<u64>,
    /// BSP `.ubulk` size.
    pub bulk_bytes: Option<u64>,
    /// Cluster count.
    pub clusters: Option<usize>,
    /// Material count.
    pub materials: Option<usize>,
    /// Instanced geometry count.
    pub instances: Option<usize>,
}

/// Reads the level inventory directly from the `.utoc` and sibling `.ucas`.
pub fn view(utoc: &Path) -> Result<EvolvedView, campaign_evolved_map::Error> {
    if utoc.extension().is_some_and(|e| e.eq_ignore_ascii_case("pak")) {
        let pak = campaign_evolved_map::Pak::open(utoc)?;
        let mut result = EvolvedView {
            name: utoc.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_owned(),
            mount_point: pak.mount_point().to_owned(),
            ..EvolvedView::default()
        };
        for entry in pak.entries() {
            let parent = Path::new(&entry.name).parent().and_then(|p| p.to_str()).unwrap_or("").to_owned();
            result.directories.entry(parent).or_default().push(PackageFile { path: entry.name.clone(), size: entry.uncompressed });
            if entry.name.starts_with("Levels/") {
                match Path::new(&entry.name).extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase().as_str() {
                    "umap" => result.unreal.umap += 1, "uasset" => result.unreal.uasset += 1, "ubulk" => result.unreal.ubulk += 1, _ => {}
                }
            }
        }
        return Ok(result);
    }
    let mut container = campaign_evolved_map::Container::open(utoc)?;
    let mut result = EvolvedView {
        name: utoc
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_owned(),
        mount_point: container.mount_point().to_owned(),
        ..EvolvedView::default()
    };

    let names: Vec<String> = container
        .packages()
        .iter()
        .map(|p| p.name.clone())
        .collect();
    for package in container.packages() {
        let parent = Path::new(&package.name).parent().and_then(|p| p.to_str()).unwrap_or("").to_owned();
        result.directories.entry(parent).or_default().push(PackageFile { path: package.name.clone(), size: package.size });
    }
    let mut tags = std::collections::BTreeMap::<String, TagSource>::new();
    for name in &names {
        if name.starts_with("Levels/") {
            match Path::new(name)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase()
                .as_str()
            {
                "umap" => result.unreal.umap += 1,
                "uasset" => result.unreal.uasset += 1,
                "ubulk" => result.unreal.ubulk += 1,
                _ => {}
            }
        }
        if !name.starts_with("Tags/Levels/") {
            continue;
        }
        let Some((package_name, class)) = tag_name_and_class(name) else {
            continue;
        };
        let row = tags
            .entry(package_name.to_owned())
            .or_insert_with(|| TagSource {
                name: package_name.to_owned(),
                class: class.to_owned(),
                asset_bytes: None,
                bulk_bytes: None,
                group: None,
                version: None,
                strings: None,
                framing_error: None,
            });
        let size = container.package(name).map(|p| p.size);
        if name.ends_with(".uasset") {
            row.asset_bytes = size;
        }
        if name.ends_with(".ubulk") {
            row.bulk_bytes = size;
            match container
                .read_package_prefix(name, FRAMING_PREFIX_BYTES)
                .and_then(|bytes| campaign_evolved_map::TagFraming::read(&bytes))
            {
                Ok(frame) => {
                    row.group = Some(frame.group_name());
                    row.version = Some(frame.version);
                    row.strings = Some(frame.strings.len());
                }
                Err(e) => row.framing_error = Some(e.to_string()),
            }
        }
    }
    result.tags = tags.into_values().collect();
    Ok(result)
}

/// Reads scenario and BSP facts using definitions supplied by the caller.
pub fn view_with_definitions(utoc: &Path, defs: &campaign_evolved_tags::Definitions) -> Result<EvolvedView, campaign_evolved_map::Error> {
    if utoc.extension().is_some_and(|e| e.eq_ignore_ascii_case("pak")) { return view(utoc); }
    let mut result = view(utoc)?;
    let mut container = campaign_evolved_map::Container::open(utoc)?;
    let names: Vec<String> = container.packages().iter().map(|p| p.name.clone()).collect();
    let Some(scenario_name) = names.iter().find(|n| n.starts_with("Tags/Levels/") && n.ends_with("-scenario.uasset")) else { return Ok(result) };
    let scenario = campaign_evolved_tags::read_tag(&mut container, scenario_name, defs).map_err(|e| campaign_evolved_map::Error::Decode(e.to_string()))?;
    let mut facts = ScenarioFacts::default();
    facts.player_starts = scenario.root.block("player starting locations").unwrap_or(&[]).iter().filter_map(|s| s.point3("position")).collect();
    facts.trigger_volumes = scenario.root.block("trigger volumes").map_or(0, |b| b.len());
    for entry in scenario.root.block("structure bsps").unwrap_or(&[]) {
        let Some(reference) = entry.reference("structure bsp") else { continue };
        let lighting = entry.reference("structure lighting_info").map(|r| r.path.clone()).unwrap_or_default();
        let key = reference.path.replace('\\', "/").to_ascii_lowercase();
        let leaf = key.rsplit('/').next().unwrap_or(&key);
        let suffix = format!("{leaf}-scenario_structure_bsp");
        let asset = names.iter().find(|n| n.to_ascii_lowercase().strip_suffix(".uasset").is_some_and(|stem| stem.ends_with(&suffix)));
        let mut bsp_facts = BspFacts { path: reference.path.clone(), lighting, ..BspFacts::default() };
        if let Some(asset) = asset {
            bsp_facts.asset_bytes = container.package(asset).map(|p| p.size);
            let bulk = asset.replace(".uasset", ".ubulk");
            bsp_facts.bulk_bytes = container.package(&bulk).map(|p| p.size);
            if let Ok(bsp) = campaign_evolved_tags::read_tag(&mut container, asset, defs) {
                bsp_facts.clusters = bsp.root.block("clusters").map(|b| b.len());
                bsp_facts.materials = bsp.root.block("materials").map(|b| b.len());
                bsp_facts.instances = bsp.root.block("instanced geometry instances").map(|b| b.len());
            }
        }
        facts.bsps.push(bsp_facts);
    }
    result.scenario = Some(facts);
    Ok(result)
}

/// Reads scenario facts when Studio's owner-configured definitions directory is available.
pub fn view_configured(utoc: &Path) -> Result<EvolvedView, campaign_evolved_map::Error> {
    if utoc.extension().is_some_and(|e| e.eq_ignore_ascii_case("pak")) {
        return view(utoc);
    }
    let Some(dir) = std::env::var_os("CAMPAIGN_EVOLVED_DEFINITIONS").map(std::path::PathBuf::from) else { return view(utoc) };
    let defs = campaign_evolved_tags::Definitions::load_dir(&dir).map_err(|e| campaign_evolved_map::Error::Decode(e.to_string()))?;
    view_with_definitions(utoc, &defs)
}

#[cfg(test)]
mod real_tests {
    use super::*;

    #[test]
    fn e10_sources_and_unreal_inventory_read_from_install() {
        let Some(paks) = std::env::var_os("CAMPAIGN_EVOLVED_PAKS").map(std::path::PathBuf::from) else {
            return;
        };
        let v = view(&paks.join("pakchunk510-Windows.utoc")).unwrap();
        assert_eq!(v.name, "pakchunk510-Windows");
        assert_eq!(v.mount_point, "../../../Meteorite/Content/");
        assert!(
            v.tags
                .iter()
                .any(|t| t.name.ends_with("E10-scenario") && t.class == "scenario")
        );
        assert!(v.tags.iter().any(|t| t.class == "scenario_structure_bsp"));
        assert!(
            v.tags
                .iter()
                .any(|t| t.class == "scenario_structure_lighting_info")
        );
        assert!(v.tags.iter().any(|t| t.class == "structure_seams"));
        assert!(v.tags.iter().any(|t| t.class == "structure_design"));
        assert!(v.unreal.umap > 0 && v.unreal.uasset > 0 && v.unreal.ubulk > 0);
    }

    #[test]
    fn e10_decoded_scenario_and_bsp_facts_read_from_install() {
        let (Some(paks), Some(definitions)) = (std::env::var_os("CAMPAIGN_EVOLVED_PAKS"), std::env::var_os("CAMPAIGN_EVOLVED_DEFINITIONS")) else { return };
        let defs = campaign_evolved_tags::Definitions::load_dir(&Path::new(&definitions)).unwrap();
        let v = view_with_definitions(&Path::new(&paks).join("pakchunk510-Windows.utoc"), &defs).unwrap();
        let scenario = v.scenario.unwrap();
        assert_eq!(scenario.bsps.len(), 11);
        assert_eq!(scenario.player_starts.len(), 32);
        assert_eq!(scenario.trigger_volumes, 162);
        assert!(scenario.bsps.iter().all(|b| b.clusters.is_some() && b.materials.is_some() && b.instances.is_some()));
    }
}

fn tag_name_and_class(path: &str) -> Option<(&str, &str)> {
    let stem = path
        .strip_suffix(".uasset")
        .or_else(|| path.strip_suffix(".ubulk"))?;
    let (_, class) = stem.rsplit_once('-')?;
    Some((stem, class))
}

//! Campaign Evolved levels as a read-only inventory of their container
//! sources (docs/games/campaign-evolved/view.md). No game data is modified.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::path::Path;

/// The stable key used by Studio's game registry.
pub const GAME: &str = "campaign-evolved";

/// A source tag family used to describe the parts of a level.
#[derive(Clone, Debug, PartialEq, Eq)]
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
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UnrealFiles {
    /// Number of `.umap` files.
    pub umap: usize,
    /// Number of `.uasset` files.
    pub uasset: usize,
    /// Number of `.ubulk` files.
    pub ubulk: usize,
}

/// Read-only inventory of one Campaign Evolved level container.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EvolvedView {
    /// Container stem, such as `pakchunk510-Windows`.
    pub name: String,
    /// The container's UE mount point.
    pub mount_point: String,
    /// UE files under `Levels/`.
    pub unreal: UnrealFiles,
    /// Tags used by the level, in package-name order.
    pub tags: Vec<TagSource>,
}

/// Reads the level inventory directly from the `.utoc` and sibling `.ucas`.
pub fn view(utoc: &Path) -> Result<EvolvedView, campaign_evolved_map::Error> {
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
                .read_package(name)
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
}

fn tag_name_and_class(path: &str) -> Option<(&str, &str)> {
    let stem = path
        .strip_suffix(".uasset")
        .or_else(|| path.strip_suffix(".ubulk"))?;
    let (_, class) = stem.rsplit_once('-')?;
    Some((stem, class))
}

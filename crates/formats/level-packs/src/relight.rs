//! Private display pages from one owner-disc lighting split. Filenames are
//! derived from numeric bindings. The manifest supplies no filesystem paths.
use serde::{Deserialize, Serialize};

use content_hash::Sha256;

pub const DIRECTORY: &str = "relighting";
pub const MANIFEST: &str = "lightmaps.json";
/// Under the data root, one directory per map and BSP holds a sky light's
/// split for the live sun ([`sun_directory`]).
pub const SUN_DIRECTORY: &str = "sunlight";

/// The directory of `map`'s BSP `bsp` under [`SUN_DIRECTORY`]: the map's
/// internal name with anything but letters, digits, `_` and `-` replaced,
/// so no name leaves the directory.
pub fn sun_directory(map: &str, bsp: u16) -> String {
    let name: String = map
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    format!("{name}-bsp{bsp}")
}
pub const FORMAT: &str = "h2-display-lightmaps-v1";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub format: String,
    pub map: String,
    pub map_checksum: u32,
    pub bsp: u16,
    pub structure_checksum: u32,
    pub placed_lamp: u32,
    /// Present for a sky light's split (`h2 lighting split --light N
    /// --install`): `off` is the indirect page `I`, `direct` the unshadowed
    /// direct page `D`, and the live sun reads both
    /// (docs/engine/native-render/lighting/dynamic-lighting.md, "The frame"). `placed_lamp` is 0
    /// and unused then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sun: Option<Sun>,
    pub levels: Vec<Level>,
}

/// The sky light a sun split removed from the pages.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sun {
    /// World-space unit vector from a receiver towards the light.
    pub direction: [f32; 3],
}

/// Digests cover decoded, unpadded RGBA8 rows, including the original alpha.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Level {
    pub page: u16,
    pub palette: u8,
    pub mip: u32,
    pub width: u32,
    pub height: u32,
    pub retail: Sha256,
    pub on: Sha256,
    pub off: Sha256,
    /// The unshadowed direct page of a sun split ([`Manifest::sun`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direct: Option<Sha256>,
}

pub fn page_stem(page: u16, palette: u8, mip: u32) -> String {
    format!("g0-page{page}-pal{palette}-mip{mip}")
}

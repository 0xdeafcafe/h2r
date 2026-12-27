//! One disc image at a time. Only the completed index becomes visible.
//! See docs/apps/studio/design/upscale.md.
pub mod disc;
mod filter;
mod model;
mod work;
pub use disc::Normal;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
pub use texture_pack::{DIR, Pack, Selection, pixel_hash, tag_key};
pub use work::{Cost, Progress, Report, run};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Colour,
    Cutout,
    Normal,
    Mask,
    Hud,
    Font,
    Menu,
    Skip,
}

#[derive(Clone, Debug)]
pub struct Source {
    pub map: String,
    pub tag: String,
    pub image: u32,
    pub width: u32,
    pub height: u32,
    pub kind: Kind,
    pub normal: Normal,
    pub wrap: bool,
    pub sprites: Vec<[u32; 4]>,
    pub cube: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub scale: u32,
    pub network: bool,
    pub kinds: BTreeSet<Kind>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            scale: 2,
            network: false,
            kinds: [Kind::Colour, Kind::Cutout].into(),
        }
    }
}
impl Settings {
    pub fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(matches!(self.scale, 2 | 4), "Choose 2x or 4x");
        anyhow::ensure!(
            !self.kinds.is_empty() && !self.kinds.contains(&Kind::Skip),
            "Choose a kind of picture"
        );
        Ok(())
    }
}

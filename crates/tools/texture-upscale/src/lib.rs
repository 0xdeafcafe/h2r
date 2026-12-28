//! One disc image at a time. Only the completed index becomes visible.
//! See docs/apps/studio/design/upscale.md.
pub mod disc;
mod filter;
mod inference;
mod model;
mod work;
pub use disc::Normal;
pub use inference::{Inference, ModelControl};
pub use texture_upscale_wire::BIN as RUNNER_BIN;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
pub use texture_pack::{DIR, Pack, Selection, pixel_hash, tag_key};
pub use work::{Cost, Frame, Progress, Report, run, run_watching};
pub use texture_pack::Texture;

/// Preview Sharpen on a small, uncompressed colour crop. No pack writes,
/// model fetch or interaction with the running build.
pub fn sharpen_sample(width: u32, height: u32, rgba: &[u8], scale: u32) -> anyhow::Result<Vec<u8>> {
    anyhow::ensure!((1..=256).contains(&width) && (1..=256).contains(&height)
        && rgba.len() == (width * height * 4) as usize && matches!(scale, 2 | 4),
        "Choose a colour crop up to 256 pixels per side at 2× or 4×");
    let source = Source {
        width,
        height,
        kind: Kind::Colour,
        map: String::new(),
        tag: String::new(),
        image: 0,
        normal: Normal::default(),
        wrap: false,
        sprites: Vec::new(),
        cube: false,
    };
    let mut chains = filter::process(&source, &[rgba.to_vec()], scale, None)?;
    Ok(std::mem::take(&mut chains[0][0]))
}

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

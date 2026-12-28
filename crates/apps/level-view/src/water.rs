//! The level's own water: its pools and lakes, read from the disc's tags and
//! drawn as the game draws them, by the same lift (`level_water`), with the
//! styles of the package's water document
//! (docs/apps/studio/level-view.md, "The level's own water"). It is a layer
//! of the frame's scene, over the sky and under the screen fog.
//!
//! ```text
//!  a BSP's see-through parts ─> the water shaders among them ─> Built ─┐
//!  level.water's styles ───────────────────────────────────────────────┴─> Water ─> SceneLayer
//! ```

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};

use frame_types::{RenderCamera, Slot};
use gfx::external::{ExternalAttachments, ExternalEncoded};
use level_frame::SceneLayer;
use level_packs::water_authored::Doc;
use level_water::h2;
use level_water::surfaces::{self, Unchosen};
use map::TagId;
use native_render::Stage;
use native_render::gpu::Image;
use native_render::program::ViewInputs;
use native_render::stage::StageWork;
use native_render::water::Mode;
use native_render::world::{LightmapKey, Owner};
use scenario_edit::MapSource;
use scenario_edit::native_view::sketch::SeeThrough;
use scenario_edit::native_view::{NativeWorld, ScenePalette};
use scenario_edit::render::lock;
use timeline::host_clock::Instant;

use crate::scene::files;

/// How the tags of a Halo 3 level's converted materials begin.
const HALO3: &str = "halo3\\";
/// What of a Halo 3 level's water is not drawn, and why.
const HALO3_GAP: &str =
    "water: a Halo 3 level's own is in its imported pack, which the game's data folder has";

/// A BSP's water as the tags have it, and as it is drawn.
struct Bsp {
    tag: TagId,
    index: usize,
    built: h2::Built,
    /// The lightmap pages it is lit by.
    pages: HashMap<LightmapKey, Image>,
    /// None until its styles are laid, or when none of it draws.
    drawn: Option<native_render::water::gpu::Water>,
}

/// The water of the open level.
pub struct Water {
    device: wgpu::Device,
    queue: wgpu::Queue,
    bsps: Arc<Mutex<Vec<Bsp>>>,
    /// The styles the water was last laid with, and for which lighting, once
    /// it was.
    laid: Option<(BTreeMap<String, String>, Unchosen)>,
    /// The scenario BSPs the next draws show; all of them when empty.
    shown: Vec<usize>,
    gaps: Vec<String>,
    /// Why the last styles were not all laid.
    skipped: Vec<String>,
    started: Instant,
    /// The clock of its waves, in place of the time since then.
    clock: Option<f64>,
}

impl Water {
    /// The water among `parts`, by the shaders of the level at `source`.
    pub fn load(
        ctx: &gfx::GfxContext,
        source: &MapSource,
        palette: Option<&ScenePalette>,
        parts: Vec<SeeThrough>,
    ) -> Result<Self, String> {
        let (mut map, mut raw) = files(source)?;
        let mut decoder = ScenePalette::decoder(palette);
        let mut imported = false;
        let mut bsps = Vec::new();
        for part in parts {
            let halo3 = |shader: &TagId| {
                let tag = map.tag(*shader).ok();
                let name = tag.and_then(|t| t.name.as_deref()).unwrap_or_default();
                name.get(..HALO3.len()).is_some_and(|start| start.eq_ignore_ascii_case(HALO3))
            };
            let foreign: HashSet<u16> = (0u16..)
                .zip(&part.shaders)
                .filter(|(_, shader)| halo3(shader))
                .map(|(material, _)| material)
                .collect();
            imported |= !foreign.is_empty();
            let shaders = h2::discover(&mut map, &mut raw, &mut decoder, &part.shaders, &part.world, &foreign);
            let built = h2::build(&part.world, &shaders, part.checksum);
            if !built.pack.surfaces.is_empty() {
                bsps.push(Bsp {
                    tag: part.bsp,
                    index: part.index,
                    built,
                    pages: part.pages,
                    drawn: None,
                });
            }
        }
        let mut water = Self {
            device: ctx.device.clone(),
            queue: ctx.queue.clone(),
            bsps: Arc::new(Mutex::new(bsps)),
            laid: None,
            shown: Vec::new(),
            gaps: imported.then(|| HALO3_GAP.to_owned()).into_iter().collect(),
            skipped: Vec::new(),
            started: Instant::now(),
            clock: None,
        };
        // For the lighting a look begins with; another lays it again.
        water.lay(&BTreeMap::new(), Unchosen::Usual);
        Ok(water)
    }

    /// Draws each water in the style `styles` has for its ID, and as
    /// `unchosen` has it where they have none.
    pub fn lay(&mut self, styles: &BTreeMap<String, String>, unchosen: Unchosen) {
        if self.laid.as_ref().is_some_and(|(was, by)| was == styles && *by == unchosen) {
            return;
        }
        let doc = Doc { styles: styles.clone(), ..Doc::default() };
        self.skipped.clear();
        for bsp in lock(&self.bsps).iter_mut() {
            let mut pack = bsp.built.pack.clone();
            let (done, _, extra) = surfaces::apply(&mut pack, &doc, &h2::plain_look, unchosen);
            self.skipped.extend(done.skipped);
            let mut textures = bsp.built.textures.clone();
            textures.textures.extend(extra);
            let styled = h2::Built { pack, textures, parts: HashSet::new(), dropped: 0 };
            let pages = &bsp.pages;
            bsp.drawn = h2::new(&self.device, &self.queue, &styled, &|key| pages.get(&key).cloned());
        }
        self.laid = Some((styles.clone(), unchosen));
    }

    /// Limit the next draws to these scenario BSPs, or show all for an empty slice.
    pub fn show_bsps(&mut self, bsps: &[usize]) {
        self.shown = bsps.to_vec();
    }

    /// Has the worlds leave to this layer what it draws.
    pub fn take_from(&self, worlds: &mut [NativeWorld]) {
        let bsps = lock(&self.bsps);
        for world in worlds {
            let own = bsps.iter().filter(|b| b.tag == world.bsp() && b.drawn.is_some());
            let parts: HashSet<(Owner, u32)> = own.flat_map(|b| b.built.parts.iter().copied()).collect();
            if !parts.is_empty() {
                world.leave_see_through(&parts);
            }
        }
    }

    /// Draws the waves as they are at `seconds`, for a picture of a moment
    /// and not of now. None goes by the time since it was loaded.
    pub fn at(&mut self, seconds: Option<f64>) {
        self.clock = seconds;
    }

    /// What of it is not drawn, each named.
    pub fn gaps(&self) -> Vec<String> {
        let skipped = self.skipped.iter().map(|why| format!("water: {why}"));
        self.gaps.iter().cloned().chain(skipped).collect()
    }
}

impl SceneLayer for Water {
    fn name(&self) -> &'static str {
        "water"
    }

    fn build(
        &mut self,
        _: &mut frame_scene::SceneBuilder,
        _: &RenderCamera,
    ) -> Vec<(Slot, Box<dyn Stage>)> {
        let is_shown = |b: &Bsp| shows(&self.shown, b.index);
        let bsps: Vec<usize> = lock(&self.bsps)
            .iter()
            .enumerate()
            .filter(|(_, b)| b.drawn.is_some() && is_shown(b))
            .map(|(at, _)| at)
            .collect();
        let time = self.clock.unwrap_or_else(|| self.started.elapsed().as_secs_f64()) as f32;
        // One stage a BSP: each copies what is behind it, the water of the
        // one before it too.
        bsps.into_iter()
            .map(|at| {
                let pass = Pass { bsps: Arc::clone(&self.bsps), at, time };
                (Slot::AfterLights, Box::new(pass) as Box<dyn Stage>)
            })
            .collect()
    }
}

/// Whether scenario BSP `index` is among `shown`, all of them when empty.
fn shows(shown: &[usize], index: usize) -> bool {
    shown.is_empty() || shown.contains(&index)
}

/// One frame's water of one BSP.
struct Pass {
    bsps: Arc<Mutex<Vec<Bsp>>>,
    at: usize,
    time: f32,
}

impl Stage for Pass {
    fn name(&self) -> &'static str {
        "water"
    }

    fn pass(&self) -> Option<native_render::passes::Pass> {
        Some(native_render::passes::Pass::Water)
    }

    fn record(&mut self, t: &ExternalAttachments, view: &ViewInputs) -> StageWork {
        let bsps = lock(&self.bsps);
        // No stage of this frame draws a lake's mirror, so a style that
        // reflects one takes its own cube.
        let drawn = bsps
            .get(self.at)
            .and_then(|b| b.drawn.as_ref())
            .and_then(|water| h2::encode(water, t, view, self.time, Mode::Retail, &|_| true));
        StageWork::Encoded(match drawn {
            Some((draws, commands)) => ExternalEncoded { ranges: 0, draws, passes: 1, commands },
            None => native_render::frame_graph::nothing(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_of_some_structures_has_their_water_alone() {
        assert!(shows(&[], 3), "every structure is shown");
        assert!(shows(&[1, 3], 3));
        assert!(!shows(&[1], 3));
    }
}

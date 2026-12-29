//! The structure and the water of a level imported from Halo 3, whose
//! materials are not Halo 2's: the world pass leaves them out, and this layer
//! draws them by the crate the game draws them with (`level_imported`,
//! docs/apps/studio/level-view.md, "An imported level").
//!
//! ```text
//!  Imported ─> Opaque        its solid parts, before all that stands on them
//!  Over ─────> AfterLights   its own water, over the sky and under the packages'
//!          └─> Transparents  its glass
//! ```

use std::path::Path;
use std::sync::{Arc, Mutex};

use frame_types::{RenderCamera, Slot};
use level_frame::SceneLayer;
use level_imported::alone::{self, Drawn, Read, SeenThrough, Shared};
use level_imported::Pictures;
use level_packs::water_authored::{Doc, ORIGINAL};
use map::TagId;
use native_render::Stage;
use native_render::frame_graph::targets::{COLOUR_FORMAT, DEPTH_FORMAT};
use native_render::load;
use scenario_edit::native_view;
use scenario_edit::render::lock;
use timeline::host_clock::Instant;

use crate::scene::Files;

/// The imported structures of the open level, each a BSP.
pub struct Imported {
    bsps: Shared,
    pool: gfx::ring::UploadPool,
    /// The scenario BSPs the next draws show; all of them when empty.
    shown: Vec<usize>,
    /// The BSPs that did not read.
    unread: Vec<String>,
    /// Its waters somebody chose a style for, by ID.
    styled: Vec<String>,
    started: Instant,
    /// The clock of its materials and waves, in place of the time since then.
    clock: Option<f64>,
}

impl Imported {
    /// The imported structures of the open map `map`, whose raw pointers select
    /// `files`. `data` is the game's data folder, where an import writes a
    /// level's light, pictures and water. A level of Halo 2 has none. `goes_on`
    /// fails when nobody waits for it any more, and it with it.
    pub fn of(ctx: &gfx::GfxContext, (mut map, mut files): Files, data: Option<&Path>, goes_on: &dyn Fn() -> Result<(), String>) -> Result<Self, String> {
        let count = load::scenario_bsps(&mut map).map_err(|e| e.to_string())?.len();
        let pictures = Pictures::of(&mut map, data)?;
        let mut unread = Vec::new();
        let mut bsps = Vec::new();
        // Each is on the device before the next is read: a mission has a dozen,
        // and together they take more memory than there is.
        for index in 0..count {
            goes_on()?;
            match Read::of(&mut map, &mut native_view::Files(&mut files), index, data, &pictures) {
                Ok(Some(read)) => {
                    let mut drawn = Drawn::new(read, &ctx.device, &ctx.queue);
                    drawn.compile(&ctx.device, COLOUR_FORMAT, DEPTH_FORMAT);
                    // The queue keeps a copy of what is written until it is submitted.
                    ctx.queue.submit([]);
                    bsps.push(drawn);
                }
                Ok(None) => {}
                Err(why) => unread.push(format!("imported world: BSP {index}: {why}")),
            }
        }
        Ok(Self {
            bsps: Arc::new(Mutex::new(bsps)),
            pool: gfx::ring::UploadPool::default(),
            shown: Vec::new(),
            unread,
            styled: Vec::new(),
            started: Instant::now(),
            clock: None,
        })
    }

    /// Whether the level has a structure of another game's materials.
    pub fn is_empty(&self) -> bool {
        alone::lock(&self.bsps).is_empty()
    }

    /// The BSP tags it draws in the world's place.
    pub fn draws(&self) -> Vec<TagId> {
        alone::lock(&self.bsps).iter().filter(|b| b.draws()).map(|b| b.bsp).collect()
    }

    /// Limit the next draws to these scenario BSPs, or show all for an empty slice.
    pub fn show_bsps(&mut self, bsps: &[usize]) {
        self.shown = bsps.to_vec();
    }

    /// Draws what moves in it as it is at `seconds`, for a picture of a moment
    /// and not of now. None goes by the time since it was loaded.
    pub fn at(&mut self, seconds: Option<f64>) {
        self.clock = seconds;
    }

    /// Its water is drawn as it was made whatever style `doc` chooses for it:
    /// notes which that is of. Answers whether that is another answer than last.
    pub fn choose(&mut self, doc: &Doc) -> bool {
        let checksums: Vec<u32> = alone::lock(&self.bsps).iter().filter(|b| b.has_water()).map(|b| b.checksum).collect();
        let styled = restyled(doc, &checksums);
        let is_new = styled != self.styled;
        self.styled = styled;
        is_new
    }

    /// What of it is not drawn, or drawn by something standing in, each named.
    pub fn gaps(&self) -> Vec<String> {
        let bsps = alone::lock(&self.bsps);
        let told = bsps.iter().flat_map(Drawn::gaps).map(|gap| format!("imported world: {gap}"));
        let styled = self.styled.iter().map(|id| format!("imported water: {id} is drawn as it was made: the style chosen for it is drawn in the game only"));
        self.unread.iter().cloned().chain(told).chain(styled).collect()
    }
}

/// The waters of the BSPs `checksums` that `doc` has another style for than
/// they were made in, by ID.
fn restyled(doc: &Doc, checksums: &[u32]) -> Vec<String> {
    let is_theirs = |id: &str| checksums.iter().any(|checksum| id.starts_with(&format!("bsp:{checksum:08x}:")));
    let chosen = doc.styles.iter().filter(|(id, style)| *style != ORIGINAL && is_theirs(id));
    chosen.map(|(id, _)| id.clone()).collect()
}

/// The order the BSPs of `shown` are drawn in, of `all` (each its scenario
/// index and whether the eye is in it): the eye's comes last, as what is drawn
/// after them is lit by the last.
fn order(all: &[(usize, bool)], shown: &[usize]) -> Vec<usize> {
    let is_shown = |index: usize| shown.is_empty() || shown.contains(&index);
    let mut order: Vec<usize> = (0..all.len()).filter(|&at| is_shown(all[at].0)).collect();
    // With the eye in none of them the first is as good as any.
    let last = order.iter().position(|&at| all[at].1).unwrap_or(0);
    if !order.is_empty() {
        let holds = order.remove(last);
        order.push(holds);
    }
    order
}

impl Imported {
    /// The BSPs the next draw shows for an eye at `eye`, in order, and the time
    /// of what moves in them.
    fn frame(&self, eye: [f32; 3]) -> (Vec<usize>, f64) {
        let time = self.clock.unwrap_or_else(|| self.started.elapsed().as_secs_f64());
        let all: Vec<_> = alone::lock(&self.bsps).iter().map(|b| (b.index, b.holds(eye))).collect();
        (order(&all, &self.shown), time)
    }
}

/// What of an imported world is seen through: a layer of its own, since it is
/// drawn over the sky.
pub struct Over(pub Arc<Mutex<Imported>>);

impl SceneLayer for Over {
    fn name(&self) -> &'static str {
        "imported water"
    }

    fn build(&mut self, _: &mut frame_scene::SceneBuilder, camera: &RenderCamera) -> Vec<(Slot, Box<dyn Stage>)> {
        let imported = lock(&self.0);
        let (order, time) = imported.frame(camera.position);
        let stages = |at: usize| {
            let seen = || Arc::clone(&imported.bsps);
            let water = alone::Water { seen: seen(), at, time: time as f32 };
            let glass = SeenThrough { seen: seen(), at, camera: *camera };
            [
                (Slot::AfterLights, Box::new(water) as Box<dyn Stage>),
                (Slot::Transparents, Box::new(glass) as Box<dyn Stage>),
            ]
        };
        order.into_iter().flat_map(stages).collect()
    }
}

impl SceneLayer for Imported {
    fn name(&self) -> &'static str {
        "imported world"
    }

    fn build(&mut self, _: &mut frame_scene::SceneBuilder, camera: &RenderCamera) -> Vec<(Slot, Box<dyn Stage>)> {
        let (order, time) = self.frame(camera.position);
        // The objects are made ready for the frame before any of it is drawn.
        if let Some(&holds) = order.last() {
            alone::lock(&self.bsps)[holds].show(camera.position);
        }
        let world = |at: usize| {
            let seen = Arc::clone(&self.bsps);
            let world = alone::World { seen, at, camera: *camera, time, casters: (0, Vec::new()), pool: self.pool.clone() };
            (Slot::Opaque, Box::new(world) as Box<dyn Stage>)
        };
        order.into_iter().map(world).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two hangars and the yard between them: the one the eye is in is drawn
    /// last, and one that is not shown is not drawn at all.
    #[test]
    fn the_structure_the_eye_is_in_is_drawn_last() {
        let all = [(0, false), (1, true), (4, false)];
        assert_eq!(order(&all, &[]), [0, 2, 1]);
        assert_eq!(order(&all, &[4, 1]), [2, 1]);
        assert_eq!(order(&all, &[0]), [0]);
        assert_eq!(order(&[(0, false), (1, false)], &[]), [1, 0], "outside every one of them");
        assert!(order(&[], &[]).is_empty() && order(&all, &[7]).is_empty());
    }

    /// A style is told of where it is not drawn, and not for another water or
    /// for the one it was made in.
    #[test]
    fn a_style_chosen_for_imported_water_is_named() {
        let styles = [("bsp:000000af:0", "halo2"), ("bsp:000000af:1", ORIGINAL), ("bsp:000000b0:0", "halo2"), ("placed:1", "halo2")];
        let doc = Doc { styles: styles.map(|(id, style)| (id.to_owned(), style.to_owned())).into(), ..Doc::default() };
        assert_eq!(restyled(&doc, &[0xaf]), ["bsp:000000af:0"]);
        assert!(restyled(&doc, &[]).is_empty());
    }

    /// A Halo 2 level has none of it, and nothing is missing from it.
    #[test]
    fn a_level_of_halo_2_has_no_imported_world() {
        let ctx = match gfx::GfxContext::headless() {
            Ok(ctx) => ctx,
            Err(why) => return eprintln!("SKIPPED (no GPU adapter, not a pass): {why:?}"),
        };
        let path = std::env::temp_dir().join(format!("level-view-imported-{}", std::process::id()));
        std::fs::write(&path, scenario_edit::fixture::fixture_with_textured_bsp()).unwrap();
        let files = crate::scene::files(&scenario_edit::MapSource::file(&path)).unwrap();
        let imported = Imported::of(&ctx, files, None, &|| Ok(())).unwrap();
        assert!(imported.is_empty() && imported.draws().is_empty() && imported.gaps().is_empty());
        std::fs::remove_file(&path).unwrap();
    }
}

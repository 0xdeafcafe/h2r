//! The menu pointer's cursor (docs/extensions/game/ui-screens.md, "Pointer"):
//! one overlay quad over the frame's last view, drawn through the same
//! `OverlayGpu` the menus use, as a movie frame whose texels are the
//! cursor's picture. The renderer holds a [`CursorSource`] only on the
//! display's draw, so a private capture carries no cursor.
//!
//! The source says where the pointer is and which art to use at draw time;
//! the art is loaded once per variant. A variant the source cannot load
//! draws nothing and is not asked for again.

use std::sync::{Arc, Mutex};

use frame_scene::{
    ClipRect, Combiner, Overlay, OverlayBlend, OverlayMaterial, OverlayMovie, OverlayTexture, OverlayVertex,
    Program, Sampler,
};
use frame_types::{Slot, SlotAt};
use gfx::external::{ExternalAttachments, ExternalEncoded};

use crate::overlay::{MovieImage, NoGlyphs, OverlayPlan};
use crate::program::ViewInputs;
use crate::stage::{FrameOp, Stage, StageWork};
use crate::ui_gpu::OverlayGpu;
use crate::ui_gpu::OverlayResidency;

/// The cursor's size on the 640x480 canvas, in pixels.
pub const SIZE: f32 = 32.0;
/// The art's size and its hot spot, in source pixels.
pub const SOURCE: f32 = 128.0;
pub const HOT_SPOT: [f32; 2] = [8.0, 8.0];
/// The first movie id the cursor's pictures use; four follow.
const MOVIE_BASE: u32 = 0xc0de_0000;

/// Where the pointer is now and which art it takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CursorNow {
    /// Normalised to the presented frame, top-left origin.
    pub pos: [f32; 2],
    /// The primary button is held.
    pub pressed: bool,
    /// Covenant art rather than human.
    pub covenant: bool,
}

/// What the display's draw asks for a cursor.
pub trait CursorSource: Send {
    /// An interactive menu owns the pointer, even if it has no position yet.
    fn menu_up(&self) -> bool {
        false
    }

    /// The cursor to draw this frame; `None` draws none.
    fn now(&mut self) -> Option<CursorNow>;
    /// The art for a variant, `None` when it cannot be had (the source says
    /// why, once). Asked for once per variant.
    fn image(&mut self, covenant: bool, pressed: bool) -> Option<MovieImage>;
}

fn variant(covenant: bool, pressed: bool) -> usize {
    usize::from(covenant) * 2 + usize::from(pressed)
}

/// The cursor's state for one renderer: the source, the art held, and the
/// overlay programs.
pub struct Cursor {
    source: Box<dyn CursorSource>,
    art: [Option<Option<MovieImage>>; 4],
    gpu: Arc<Mutex<Option<(wgpu::Device, OverlayGpu, OverlayResidency)>>>,
}

impl Cursor {
    pub fn new(source: Box<dyn CursorSource>) -> Self {
        Self { source, art: Default::default(), gpu: Arc::default() }
    }

    pub(crate) fn menu_up(&self) -> bool {
        self.source.menu_up()
    }

    /// The op that draws the cursor over the frame's colour target, or
    /// `None` when no cursor is up or its art is missing. Placed after the
    /// frame's last op.
    pub fn ops(&mut self) -> Option<[FrameOp; 2]> {
        let now = self.source.now()?;
        let v = variant(now.covenant, now.pressed);
        if self.art[v].is_none() {
            self.art[v] = Some(self.source.image(now.covenant, now.pressed).map(|m| MovieImage { movie: MOVIE_BASE + v as u32, ..m }));
        }
        let image = self.art[v].clone().flatten()?;
        let (colour, depth) = crate::frame_graph::FRAME_TARGETS;
        Some([
            FrameOp::Bind { colour, depth },
            FrameOp::Stage {
                slot: SlotAt { slot: Slot::Overlay, view: 0 },
                stage: Box::new(CursorStage { now, image, gpu: self.gpu.clone() }),
            },
        ])
    }
}

/// The quad's corners over a target of `size` pixels: the cursor at
/// `SIZE` pixels on a 640x480 canvas scaled to fit, its hot spot on `pos`.
pub fn corners(now: &CursorNow, size: [u32; 2]) -> [OverlayVertex; 4] {
    let (w, h) = (size[0] as f32, size[1] as f32);
    let scale = (w / 640.0).min(h / 480.0);
    let side = SIZE * scale;
    let hot = [HOT_SPOT[0] / SOURCE * side, HOT_SPOT[1] / SOURCE * side];
    let x0 = now.pos[0] * w - hot[0];
    let y0 = now.pos[1] * h - hot[1];
    let c = |dx: f32, dy: f32, u: f32, v: f32| OverlayVertex {
        position: [x0 + dx * side, y0 + dy * side],
        uv: [u, v],
        color: [1.0; 4],
    };
    [c(0.0, 0.0, 0.0, 0.0), c(1.0, 0.0, 1.0, 0.0), c(1.0, 1.0, 1.0, 1.0), c(0.0, 1.0, 0.0, 1.0)]
}

struct CursorStage {
    now: CursorNow,
    image: MovieImage,
    gpu: Arc<Mutex<Option<(wgpu::Device, OverlayGpu, OverlayResidency)>>>,
}

impl Stage for CursorStage {
    fn name(&self) -> &'static str {
        "menu cursor"
    }

    fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
        let nothing = || StageWork::Encoded(ExternalEncoded { ranges: 0, draws: 0, passes: 0, commands: Box::new(|_| {}) });
        let size = t.color.texture().size();
        let size = [size.width, size.height];
        let mut overlay = Overlay::new(size);
        let material = OverlayMaterial {
            program: Program::Fixed(Combiner::Texture),
            texture: OverlayTexture::None,
            sampler: Sampler { wrap: false, point: false },
            blend: OverlayBlend::ALPHA,
        };
        let movie = OverlayMovie { movie: self.image.movie, frame: 0 };
        if overlay.push_movie_frame(material, ClipRect::full(size), corners(&self.now, size), movie).is_err() {
            return nothing();
        }
        let mut lock = self.gpu.lock().unwrap_or_else(|e| e.into_inner());
        if lock.as_ref().is_none_or(|(d, _, _)| *d != t.device) {
            *lock = Some((t.device.clone(), OverlayGpu::new(&t.device, &t.queue), OverlayResidency::default()));
        }
        let Some((_, gpu, residency)) = lock.as_mut() else { return nothing() };
        if !residency.sync_movie(&t.device, &t.queue, &self.image) {
            return nothing();
        }
        let plan = OverlayPlan::new(&overlay, size, &NoGlyphs);
        match gpu.prepare(&t.device, &t.color, &plan, &*residency) {
            Ok((encoded, _)) => StageWork::Encoded(encoded),
            Err(_) => nothing(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now(pos: [f32; 2]) -> CursorNow {
        CursorNow { pos, pressed: false, covenant: false }
    }

    #[test]
    fn the_hot_spot_lands_on_the_position() {
        let q = corners(&now([0.5, 0.5]), [1280, 960]);
        // 2x the canvas: 64 px, hot spot 4 px in.
        assert_eq!(q[0].position, [640.0 - 4.0, 480.0 - 4.0]);
        assert_eq!(q[2].position, [640.0 - 4.0 + 64.0, 480.0 - 4.0 + 64.0]);
        assert_eq!(q[0].uv, [0.0, 0.0]);
        assert_eq!(q[2].uv, [1.0, 1.0]);
    }

    #[test]
    fn a_wide_frame_sizes_by_its_height() {
        let q = corners(&now([0.0, 0.0]), [1920, 1080]);
        let side = q[1].position[0] - q[0].position[0];
        assert!((side - 32.0 * 1080.0 / 480.0).abs() < 1e-3, "{side}");
    }

    struct Src {
        now: Option<CursorNow>,
        asked: Arc<Mutex<Vec<(bool, bool)>>>,
        have: bool,
    }

    impl CursorSource for Src {
        fn now(&mut self) -> Option<CursorNow> {
            self.now
        }
        fn image(&mut self, covenant: bool, pressed: bool) -> Option<MovieImage> {
            self.asked.lock().unwrap().push((covenant, pressed));
            self.have.then(|| MovieImage { movie: 0, frame: 0, width: 1, height: 1, bgra: vec![255; 4].into() })
        }
    }

    #[test]
    fn art_is_asked_for_once_per_variant_and_a_miss_draws_nothing() {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let src = |now, have| Src { now, asked: asked.clone(), have };
        let mut c = Cursor::new(Box::new(src(Some(now([0.5, 0.5])), false)));
        assert!(c.ops().is_none());
        assert!(c.ops().is_none());
        assert_eq!(asked.lock().unwrap().len(), 1, "a miss is not asked again");
        let mut c = Cursor::new(Box::new(src(Some(now([0.5, 0.5])), true)));
        assert!(c.ops().is_some());
        assert!(c.ops().is_some());
        assert_eq!(asked.lock().unwrap().len(), 2);
        let mut none = Cursor::new(Box::new(src(None, true)));
        assert!(none.ops().is_none());
        assert_eq!(asked.lock().unwrap().len(), 2, "no cursor up asks for no art");
    }

    #[test]
    fn the_variants_are_distinct() {
        let all = [(false, false), (false, true), (true, false), (true, true)].map(|(c, p)| variant(c, p));
        assert_eq!(all, [0, 1, 2, 3]);
    }
}

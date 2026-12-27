//! What the frame step hands the renderer (docs/engine/native-render/native-renderer.md,
//! "How a frame flows"): a sealed [`Frame`] of the scene and its ordered
//! [`FrameOp`]s. Each slot's glue pushes its typed [`Stage`] with
//! [`frame_builder`]; the frame step seals the frame at the present and
//! publishes it to the render thread.

use std::cell::Cell;
use std::sync::{Arc, Mutex};

use frame_scene::FrameScene;
use frame_types::{SlotAt, TargetRef};
use gfx::Clear;
use gfx::external::{ExternalAttachments, ExternalDraws, ExternalEncoded};
use gfx::present_camera::Present;

use crate::lighting::Lighting;
use crate::program::ViewInputs;

/// One present's work: the scene it draws from, the ops in the order the
/// frame step made them, and the present's camera metadata.
pub struct Frame {
    pub scene: Arc<FrameScene>,
    pub ops: Vec<FrameOp>,
    pub present: Present,
    /// Sprite systems collected at this scene's seal and shared by every draw of it.
    pub particles: Option<Arc<crate::particle_set::Set>>,
    /// Who wants this frame's pixels as presented (`render.capture`,
    /// `H2_BOOT_GFX`); `None` for nearly every frame.
    pub readback: Option<Readback>,
    /// Who watches this frame's walk (`render.frame`, `render.stats`);
    /// taken by the first draw of the frame.
    pub observe: Option<crate::frame_graph::Observe>,
    /// The display's projection factor as the frame step had it at the
    /// seal: what the frame's stages draw and cull by on every walk of it
    /// ([`drawing_projection_factor`]), the display frames drawn from it
    /// too, while the frame step goes on to set the next frame's.
    pub projection_factor: Option<f32>,
}

thread_local! {
    static DRAWING: Cell<Option<f32>> = const { Cell::new(None) };
}

/// The [`Frame::projection_factor`] of the frame this thread is walking;
/// `None` outside a walk or for a frame sealed without one.
pub fn drawing_projection_factor() -> Option<f32> {
    DRAWING.with(Cell::get)
}

/// A walk of a frame: [`drawing_projection_factor`] answers its factor
/// until the walk ends.
pub(crate) struct Drawing(Option<f32>);

impl Drawing {
    pub(crate) fn enter(frame: &Frame) -> Self {
        Self(DRAWING.with(|d| d.replace(frame.projection_factor)))
    }
}

impl Drop for Drawing {
    fn drop(&mut self) {
        DRAWING.with(|d| d.set(self.0));
    }
}

impl Frame {
    /// A capture reads this frame back, so the mailbox keeps it rather
    /// than replace it with a newer one (`frame_scene::mailbox::channel`).
    pub fn is_read_back(&self) -> bool {
        self.readback.is_some()
    }

    /// Plans the frame's [`FrameOp::Plan`]s from its sealed scene, each
    /// replaced in place by the ops it plans, in order. The render thread
    /// calls it as it takes the frame (`frame_owner`), and every draw and
    /// capture calls it first; a frame with nothing left to plan is
    /// untouched (docs/engine/frame-scene/frame-scene.md, "6.1 Object
    /// planning on the render thread").
    pub fn plan(&mut self) {
        if !self.ops.iter().any(|op| matches!(op, FrameOp::Plan(_))) {
            return;
        }
        let ops = std::mem::take(&mut self.ops);
        let mut planned = Vec::with_capacity(ops.len());
        for op in ops {
            match op {
                FrameOp::Plan(plan) => planned.extend(plan.plan(&self.scene)),
                op => planned.push(op),
            }
        }
        self.ops = planned;
    }
}

/// A [`FrameOp::Plan`] a walk met unplanned: logged once, drawn as
/// nothing (render gaps never panic).
pub(crate) fn unplanned(name: &str) {
    static LOGGED: std::sync::Once = std::sync::Once::new();
    LOGGED.call_once(|| eprintln!("native-render: plan {name} reached a walk unplanned: drawn as nothing"));
}

/// Work the frame step hands the render thread to plan from the sealed
/// scene ([`FrameOp::Plan`]): it holds only what the scene does not, by
/// value, and names no guest memory.
pub trait Plan: Send {
    /// Its name, for the frame report and `render.scene`'s stages.
    fn name(&self) -> &'static str;

    /// The ops it stands for, planned from `scene`; none when it draws
    /// nothing this frame.
    fn plan(self: Box<Self>, scene: &FrameScene) -> Vec<FrameOp>;
}

/// What a [`Readback`] is answered with: the presented frame's size and
/// tightly packed RGBA8 rows, or why there are none.
pub type ReadbackResult = Result<((u32, u32), Vec<u8>), String>;

/// A request for one frame's pixels as presented, answered once by the
/// frame owner after it presents the frame. Dropped unanswered (the
/// mailbox replaced the frame before it was drawn, past its kept
/// capacity), it is answered with an error.
///
/// It has up to two askers: the window's (a capture, `H2_BOOT_GFX`) and
/// the eye stream's. With a headset pose held the eye stream is answered
/// with the two eye targets side by side at their own size
/// ([`crate::renderer::Renderer::read_eyes`]); without one it gets the
/// window's frame like the other.
pub struct Readback {
    window: Option<Answer>,
    eyes: Option<EyeAnswer>,
    /// What the eye stream asks its answer in ([`EyeFormat`]).
    eyes_want: EyeFormat,
    /// Where an NV12 eye read writes its rows instead of a `Vec` (an
    /// encoder's pool buffer), if the asker gave one.
    eyes_sink: Option<Box<dyn gfx::readback::RowSink>>,
}

type Answer = Box<dyn FnOnce(ReadbackResult) + Send>;

/// The bytes the eye stream's answer carries.
///
/// `Rgba` is tightly packed RGBA8 rows (what the window's frame is too,
/// and what `vr.capture` and the preview stream need). `Nv12` is the
/// same pixels converted on the GPU ([`gfx::nv12::Nv12Pass`]) to the
/// planar-luma, interleaved-chroma frame the immersive sidecar encodes,
/// 1.5 bytes a pixel, the eyes squeezed to the stream's eye on the way
/// (foveated encoding, `crate::immersive::stream_warp`): the size in the
/// answer is the encoded frame's, and the answered draw's `warped` names
/// the warp.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum EyeFormat {
    #[default]
    Rgba,
    Nv12,
    /// [`Self::Nv12`] at ten bits a sample: P010, the Main10 stream's input
    /// (two bytes a sample, 3 bytes a pixel; `gfx::nv12::Depth::Ten`).
    P010,
}

impl EyeFormat {
    /// The depth of a planar answer (what [`gfx::nv12::Nv12Pass`] writes);
    /// none for RGBA.
    pub fn planar_depth(self) -> Option<gfx::nv12::Depth> {
        match self {
            EyeFormat::Rgba => None,
            EyeFormat::Nv12 => Some(gfx::nv12::Depth::Eight),
            EyeFormat::P010 => Some(gfx::nv12::Depth::Ten),
        }
    }
}

/// The eye stream's answer, taken off a [`Readback`] to be given to the
/// renderer's pipelined eye read
/// ([`crate::renderer::Renderer::read_eyes_async`]). It is told the
/// format the bytes are in, which is the one asked for unless the pass
/// could not take the size or the window's frame stood in (no pose held).
pub type EyeAnswer = Box<dyn FnOnce(ReadbackResult, EyeFormat) + Send>;

impl Readback {
    pub fn new(answer: impl FnOnce(ReadbackResult) + Send + 'static) -> Self {
        Self { window: Some(Box::new(answer)), eyes: None, eyes_want: EyeFormat::Rgba, eyes_sink: None }
    }

    /// A readback only the eye stream asks.
    pub fn eyes(answer: impl FnOnce(ReadbackResult) + Send + 'static) -> Self {
        Self { window: None, eyes: Some(Box::new(move |r, _| answer(r))), eyes_want: EyeFormat::Rgba, eyes_sink: None }
    }

    /// A readback only the eye stream asks, in `want`: the answer is told
    /// the format it got.
    pub fn eyes_in(want: EyeFormat, answer: impl FnOnce(ReadbackResult, EyeFormat) + Send + 'static) -> Self {
        Self { window: None, eyes: Some(Box::new(answer)), eyes_want: want, eyes_sink: None }
    }

    /// Has an NV12 eye read write its rows into `sink` (the answer then
    /// carries an empty `Vec`) when the sink takes them
    /// ([`gfx::readback::RowSink::take`]); an RGBA read ignores it.
    pub fn with_eyes_sink(mut self, sink: Box<dyn gfx::readback::RowSink>) -> Self {
        self.eyes_sink = Some(sink);
        self
    }

    /// Takes the eye stream's row sink, if any.
    pub fn take_eyes_sink(&mut self) -> Option<Box<dyn gfx::readback::RowSink>> {
        self.eyes_sink.take()
    }

    /// The format the eye stream asks for.
    pub fn eyes_want(&self) -> EyeFormat {
        self.eyes_want
    }

    /// Adds the eye stream as an asker.
    pub fn with_eyes(mut self, answer: impl FnOnce(ReadbackResult) + Send + 'static) -> Self {
        self.eyes = Some(Box::new(move |r, _| answer(r)));
        self.eyes_want = EyeFormat::Rgba;
        self
    }

    /// The window's answer is still owed.
    pub fn wants_window(&self) -> bool {
        self.window.is_some()
    }

    /// The eye stream's answer is still owed.
    pub fn wants_eyes(&self) -> bool {
        self.eyes.is_some()
    }

    /// Takes the eye stream's asker, if any, to answer later.
    pub fn take_eyes(&mut self) -> Option<EyeAnswer> {
        self.eyes.take()
    }

    /// Answers the eye stream's asker, if any.
    pub fn answer_eyes(&mut self, result: ReadbackResult) {
        if let Some(f) = self.eyes.take() {
            f(result, EyeFormat::Rgba);
        }
    }

    /// Answers every asker still waiting with the window's frame.
    pub fn answer(mut self, result: ReadbackResult) {
        match (self.window.take(), self.eyes.take()) {
            (Some(w), Some(e)) => {
                e(result.clone(), EyeFormat::Rgba);
                w(result);
            }
            (Some(f), None) => f(result),
            (None, Some(f)) => f(result, EyeFormat::Rgba),
            (None, None) => {}
        }
    }
}

impl Drop for Readback {
    fn drop(&mut self) {
        const GONE: &str = "the frame was replaced by a newer one before it was presented";
        if let Some(f) = self.window.take() {
            f(Err(GONE.into()));
        }
        if let Some(f) = self.eyes.take() {
            f(Err(GONE.into()), EyeFormat::Rgba);
        }
    }
}

/// A step of the frame, in order. Targets are named by [`TargetRef`];
/// the frame graph's `Targets` owns the textures behind them.
pub enum FrameOp {
    /// The attachments the following stages draw into.
    Bind { colour: TargetRef, depth: TargetRef },
    Clear { colour: TargetRef, depth: TargetRef, clear: Clear },
    Copy { from: TargetRef, to: TargetRef },
    /// The part `region` of `from` (normalized `[x, y, w, h]`) filtered onto
    /// the whole of `to`: the player chain's weapon screen copy
    /// (`0x0002afa0`), a fan over target `0x10` reading a window of the view.
    CopyRegion { from: TargetRef, to: TargetRef, region: [f32; 4] },
    /// A typed stage at its slot, drawn on the bound attachments.
    Stage { slot: SlotAt, stage: Box<dyn Stage> },
    /// The ocean's mirror (`0x0003bd00`, docs/engine/native-render/post/graphics-options.md,
    /// "Reflections"): with Reflections at Planar, the stages of game view
    /// `view`'s opaque slot that [`Stage::mirrors`] draw again on the bound
    /// attachments (target `0x15`, no depth) under the mirrored view whose
    /// `c[0..12]` are `words`, clipped to the side of the water plane at
    /// `height` the world lies on. Retail draws nothing for it.
    Mirror { view: u8, words: Box<[u32; 48]>, height: f32 },
    /// Ops the render thread plans from the sealed scene ([`Frame::plan`]):
    /// none is left when a walk starts.
    Plan(Box<dyn Plan>),
}

impl std::fmt::Debug for FrameOp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Bind { colour, depth } => f.debug_struct("Bind").field("colour", colour).field("depth", depth).finish(),
            Self::Clear { colour, depth, clear } => f
                .debug_struct("Clear")
                .field("colour", colour)
                .field("depth", depth)
                .field("clear", clear)
                .finish(),
            Self::Copy { from, to } => f.debug_struct("Copy").field("from", from).field("to", to).finish(),
            Self::CopyRegion { from, to, region } => {
                f.debug_struct("CopyRegion").field("from", from).field("to", to).field("region", region).finish()
            }
            Self::Stage { slot, stage } => f.debug_struct("Stage").field("slot", slot).field("stage", &stage.name()).finish(),
            Self::Mirror { view, height, .. } => f.debug_struct("Mirror").field("view", view).field("height", height).finish(),
            Self::Plan(plan) => f.debug_tuple("Plan").field(&plan.name()).finish(),
        }
    }
}

/// A native stage the frame graph records on its attachments.
pub trait Stage: Send {
    /// The stage's name, for panics and the frame report.
    fn name(&self) -> &'static str;

    /// The overlay the stage draws, when it is an overlay stage: the
    /// headset's layered frame reads which slots draw over the game
    /// ([`crate::immersive::layers_for`]).
    fn overlay(&self) -> Option<&frame_scene::Overlay> {
        None
    }

    /// A glow light's pass (docs/engine/native-render/lighting/glow-lights.md):
    /// drawn in frames whose Lighting emits glow alone
    /// (`crate::glow_lights::emits`, Dynamic).
    fn glow_light(&self) -> bool {
        false
    }

    /// A light pass that Lighting Dynamic draw another way
    /// (docs/engine/native-render/lighting/flashlight-spot.md: the
    /// first-person flashlight's retail program, which those frames replace
    /// with its spot): drawn in frames that do not emit glow alone
    /// (`crate::glow_lights::skips_replaced`).
    fn campaign_evolved_replaced(&self) -> bool {
        false
    }

    /// What the object-shadow stage's record did with the sun tiles
    /// (`frame_graph::shadows`): the shared plan's counts on every walk,
    /// the tile draws on the walk that drew them, this walk's receiver
    /// draws and offscreen casters. `None` for every other stage.
    fn sun_work(&self) -> Option<crate::sun_tiles::SunWork> {
        None
    }

    /// The pass the stage belongs to, which `render.toggle`'s `pass.*`
    /// switches skip live ([`crate::passes`]); `None` for a stage no
    /// switch covers.
    fn pass(&self) -> Option<crate::passes::Pass> {
        None
    }

    /// The guest layer this stage draws, when it draws one: the frame
    /// graph copies the view's colour and depth before layer 8's first
    /// stage when Reflections is Full ([`crate::frame_graph::reflections`]).
    fn layer(&self) -> Option<u8> {
        None
    }

    /// The targets the stage samples in place, in the order
    /// `ExternalAttachments::sampled` hands them to [`Stage::record`]
    /// (`None` there for [`TargetRef::None`]). A target bound as the
    /// stage's attachment panics by name.
    fn samples(&self) -> Vec<TargetRef> {
        Vec::new()
    }

    /// Set the model palettes for this draw. Scene-backed parts retain their
    /// row ranges when the display loop substitutes an interpolated pose.
    fn set_model_rows(&mut self, _rows: &[frame_scene::Row]) {}

    /// Set the object shadow casters for this draw: the stage that holds a
    /// view's casters (the Dynamic lighting's cascades) takes them again
    /// from `scene`, the scene as drawn (a display frame's blended pose),
    /// and none when `shadows` is Off.
    fn set_casters(&mut self, _scene: &FrameScene, _shadows: crate::options::Shadows) {}

    /// Set the auxiliary rows for this draw: `swaps` pairs each view's
    /// rows as the scene was sealed with them (what a draw toggling the
    /// auxiliary state copied at its plan) with the rows the display frame
    /// draws, re-based onto the view's blended camera; empty when the
    /// scene is drawn as it is.
    fn set_aux_depth(&mut self, _swaps: &[(frame_scene::AuxDepth, frame_scene::AuxDepth)]) {}

    /// Set the objects' bounds for this draw: a stage whose mirrored draw
    /// culls its objects against the mirror's volume
    /// ([`crate::frame_graph::mirror::frustum_of`]) takes their spheres
    /// from `scene`, the scene as drawn.
    fn set_bounds(&mut self, _scene: &FrameScene) {}

    /// The water planes this stage draws this frame: a structure layer's
    /// lakes and pools ([`crate::world::WaterPlane`]: layer 8's, layer
    /// 15's), which the frame graph gives a planar mirror each
    /// (`crate::frame_graph::lake`). None for any other stage.
    fn water_planes(&self) -> Vec<crate::world::WaterPlane> {
        Vec::new()
    }

    /// A generated sea with no baked environment requests the complete
    /// view probe at Full. It does not need a planar mirror per tile.
    fn water_probe(&self) -> bool {
        false
    }

    /// Generated opaque geometry sealed into this view, including when
    /// none of the static BSP is visible. Preserve device group indices.
    fn probe_groups(&self) -> &[Arc<crate::bodies::InstanceGroup>] {
        &[]
    }

    /// Whether every water plane from this stage samples the mirror
    /// through the resolution-aware bilinear water shader. Pixel-addressed
    /// lake and pool passes need the full-size target.
    fn filtered_water_mirrors(&self) -> bool {
        false
    }

    /// A conservative rectangle of all mirror texels this stage can read
    /// at the selected height. None keeps the whole target.
    fn water_mirror_scissor(&self, _camera: &frame_scene::RenderCamera, _height: f32, _size: (u32, u32)) -> Option<gfx::ScissorRect> {
        None
    }

    /// The reflective floors this stage draws this frame: a structure
    /// layer 8's flat parts of materials that are not water and reflect
    /// ([`crate::layers_load::LayerData::floors`]), of which the frame
    /// graph gives the view's dominant plane one shared mirror
    /// (`crate::frame_graph::lake`, "The floor mirror"). None for any other
    /// stage.
    fn reflective_planes(&self) -> Vec<crate::world::WaterPlane> {
        Vec::new()
    }

    /// Whether the stage's draws march the view's copies when the frame
    /// has them (`ExternalAttachments::reflections`): its stage timing is
    /// then reported as `reflection_march`.
    fn marches(&self) -> bool {
        false
    }

    /// The stage's work on `t` for `view`: packets appended to the open
    /// pass, or commands encoded on their own.
    fn record(&mut self, t: &ExternalAttachments, view: &ViewInputs) -> StageWork;

    /// Whether the ocean's mirror ([`FrameOp::Mirror`]) and the lakes'
    /// (`crate::frame_graph::lake`) draw this stage again: the opaque world
    /// and objects do, and the sky in a lake's, with
    /// [`Stage::record_mirrored`].
    fn mirrors(&self) -> bool {
        false
    }

    /// An opaque world material in this view reads the live probe. The
    /// frame graph shares a scheduled cube or budgets one face per frame.
    fn live_probe(&self) -> bool {
        false
    }

    /// The material family owns probe selection. A shared conversion
    /// format can mark its lightmaps for a different reflection path.
    fn material_probes_only(&self) -> bool {
        false
    }

    /// This view's opaque objects can draw into a Full world-material
    /// probe. Implementations must exclude the player's body and first
    /// person and cull to the face with [`crate::frame_graph::probe::ObjectCull`].
    fn probe_objects(&self) -> bool {
        false
    }

    /// Whether the stage draws the view's own sky, which the 3D sky's
    /// bodies follow (`crate::frame_graph::sky_stage::body_stages`) so the fog
    /// the view lays after its sky lies over them as it lies over the
    /// painted sky. A sky-pass stage that mirrors is it (the sky model's
    /// draw, not the ocean's reflection of it); a game's sky stage that
    /// does not mirror says so here.
    fn draws_sky(&self) -> bool {
        self.pass() == Some(crate::passes::Pass::Sky) && self.mirrors()
    }

    /// The 3D sky's bodies (bit `i` for body `i`) that draw right after
    /// this stage, because their painted parts came next in the sky's own
    /// order: a sky stage is a run of the sky's parts between two body
    /// parts, and the bodies' own stage (`crate::frame_graph::sky_stage`)
    /// follows it with the bodies of its mask alone. 0 for any other stage.
    fn bodies_after(&self) -> u32 {
        0
    }

    /// Whether the stage holds painted clouds that the clouds with depth
    /// stand in for (`sky_clouds::painted`): a sky with one leaves it out of
    /// the view while they draw (`sky_clouds::drawn`), and they draw in no
    /// sky without one (docs/engine/native-render/post/clouds.md, "One kind
    /// at a time").
    fn gives_clouds(&self) -> bool {
        false
    }

    /// Whether the stage draws the 3D sky's far models
    /// (`crate::sky_far_layer`): the walk draws it on a colour and depth of
    /// their own, cleared for the view, where the models hide only one
    /// another; the sky stage then lays the colour over the pixels the
    /// level's depth leaves to the sky. Nothing of the level's depth,
    /// colour or light is touched.
    fn far_layer(&self) -> bool {
        false
    }

    /// Whether the stage is its view's place of the effects in the sorted
    /// list ([`crate::frame_graph::EffectsPlace`]): the view's particle and
    /// ribbon stages follow it in place of its last stage before the
    /// sorted transparents.
    fn effects_place(&self) -> bool {
        false
    }

    /// On a view's effects place: the structure's transparent surfaces
    /// drawn before it, whose depth hides the soft particles on the
    /// camera's side of them ([`crate::surface_depth`]). `None` elsewhere.
    fn surfaces(&self) -> Option<std::sync::Arc<dyn crate::surface_depth::SurfaceSource>> {
        None
    }

    /// A mirror replay restricted to a rectangle in attachment pixels.
    /// A world stage can reject geometry outside it before making packets.
    /// The frame graph also intersects the returned draws with the scissor.
    fn record_mirrored_in(&mut self, t: &ExternalAttachments, view: &ViewInputs, _rect: gfx::ScissorRect) -> StageWork {
        self.record_mirrored(t, view)
    }

    /// The stage's work for the mirror: [`Stage::record`] under the
    /// mirrored view `view`, whose winding is reversed (the camera's basis
    /// is mirrored), so a stage draws with its cull's winding turned.
    fn record_mirrored(&mut self, _t: &ExternalAttachments, _view: &ViewInputs) -> StageWork {
        logging::error_once!(target: "native_render", "stage {}: it does not draw in the ocean's mirror; it draws nothing there", self.name());
        StageWork::Encoded(ExternalEncoded { ranges: 0, draws: 0, passes: 0, commands: Box::new(|_| {}) })
    }

    /// Whether the stage can draw both eyes of a stereo draw in one
    /// multiview pass ([`Stage::record_stereo`],
    /// docs/engine/native-render/stereo-single-pass.md) on attachments of
    /// `formats` (colour, depth) on `device`, under `lighting` (with the
    /// Sharp shadow edge when `sharp_shadows`): every per-eye input it
    /// reads is in the eye block. Asked before the frame is walked; a stage
    /// that says no is walked once per eye.
    fn stereo(
        &mut self,
        _device: &wgpu::Device,
        _formats: (wgpu::TextureFormat, wgpu::TextureFormat),
        _lighting: Lighting,
        _sharp_shadows: bool,
    ) -> bool {
        false
    }

    /// The stage's work for both eyes at once: `t`'s colour and depth are
    /// the two-layer targets' `D2Array` views, `view` the left eye's inputs
    /// (the right eye's registers are in the eye block), and the draws'
    /// pipelines are the multiview ones (`crate::program::multiview_scope`
    /// is held). A pass the stage begins itself takes
    /// `crate::stereo::single_pass::MULTIVIEW_MASK`. Its frustum tests take
    /// the eyes' cover ([`crate::immersive::stereo_cull_camera`]).
    fn record_stereo(&mut self, _t: &ExternalAttachments, _view: &ViewInputs) -> StageWork {
        unimplemented!("stage {}: recorded for both eyes but it said it could not be", self.name())
    }
}

/// What a [`Stage`] records.
pub enum StageWork {
    Draws(ExternalDraws),
    Encoded(ExternalEncoded),
}

/// The open frame's ops, pushed by the frame step's glue in order.
pub struct FrameBuilder {
    ops: Mutex<Vec<FrameOp>>,
}

impl FrameBuilder {
    /// Appends `op` to the open frame.
    pub fn push(&self, op: FrameOp) {
        self.lock().push(op);
    }

    /// Ends the open frame: its ops so far, drawn from `scene` and shown
    /// with `present`. The next push starts the next frame.
    pub fn seal(&self, scene: Arc<FrameScene>, present: Present) -> Frame {
        let ops = std::mem::take(&mut *self.lock());
        Frame { scene, ops, present, particles: None, readback: None, observe: None, projection_factor: None }
    }

    /// Drops the open frame's ops (a map load or a revert).
    pub fn discard(&self) {
        self.lock().clear();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<FrameOp>> {
        self.ops.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The process's one frame builder.
pub fn frame_builder() -> &'static FrameBuilder {
    static BUILDER: FrameBuilder = FrameBuilder { ops: Mutex::new(Vec::new()) };
    &BUILDER
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Named;
    impl Stage for Named {
        fn name(&self) -> &'static str {
            "named"
        }
        fn record(&mut self, _: &ExternalAttachments, _: &ViewInputs) -> StageWork {
            unimplemented!("test: record")
        }
    }

    struct Counting(std::sync::Arc<std::sync::atomic::AtomicUsize>);
    impl gfx::readback::RowSink for Counting {
        fn take(&mut self, mapped: &[u8], _: (u32, u32)) -> bool {
            self.0.store(mapped.len(), std::sync::atomic::Ordering::Relaxed);
            true
        }
    }

    /// An eye read's row sink rides the readback to the frame owner, which
    /// takes it once.
    #[test]
    fn a_readback_carries_the_eye_streams_row_sink_once() {
        let seen = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut readback = Readback::eyes_in(EyeFormat::Nv12, |_, _| {}).with_eyes_sink(Box::new(Counting(seen.clone())));
        let mut sink = readback.take_eyes_sink().expect("the sink given");
        assert!(readback.take_eyes_sink().is_none());
        assert!(sink.take(&[0; 12], (4, 2)));
        assert_eq!(seen.load(std::sync::atomic::Ordering::Relaxed), 12);
    }

    #[test]
    fn a_walk_answers_its_frames_projection_factor_until_it_ends() {
        let frame = |f| Frame {
            scene: Arc::new(FrameScene::default()),
            ops: Vec::new(),
            present: Present::Guest { image: None, reference: false },
            readback: None,
            observe: None,
            projection_factor: f,
            particles: None,
        };
        assert_eq!(drawing_projection_factor(), None);
        {
            let _outer = Drawing::enter(&frame(Some(0.75)));
            assert_eq!(drawing_projection_factor(), Some(0.75));
            {
                let _inner = Drawing::enter(&frame(None));
                assert_eq!(drawing_projection_factor(), None);
            }
            assert_eq!(drawing_projection_factor(), Some(0.75));
        }
        assert_eq!(drawing_projection_factor(), None);
    }

    /// Plans into a stage named by its count, or into nothing.
    struct Twice(usize);
    impl Plan for Twice {
        fn name(&self) -> &'static str {
            "twice"
        }
        fn plan(self: Box<Self>, scene: &FrameScene) -> Vec<FrameOp> {
            assert_eq!(scene.id.frame, 9, "planned from the frame's own scene");
            (0..self.0).map(|_| FrameOp::Stage { slot: SlotAt::default(), stage: Box::new(Named) }).collect()
        }
    }

    #[test]
    fn a_frame_plans_each_plan_in_place_once() {
        let mut scene = FrameScene::default();
        scene.id.frame = 9;
        let mut frame = Frame {
            scene: Arc::new(scene),
            ops: vec![
                FrameOp::Bind { colour: TargetRef::SceneColour, depth: TargetRef::SceneDepth },
                FrameOp::Plan(Box::new(Twice(2))),
                FrameOp::Copy { from: TargetRef::SceneColour, to: TargetRef::SceneDepth },
                FrameOp::Plan(Box::new(Twice(0))),
            ],
            present: Present::Guest { image: None, reference: false },
            readback: None,
            observe: None,
            projection_factor: None,
            particles: None,
        };
        frame.plan();
        let names: Vec<_> = frame.ops.iter().map(|op| format!("{op:?}")).collect();
        assert_eq!(frame.ops.len(), 4, "{names:?}");
        assert!(matches!(frame.ops[0], FrameOp::Bind { .. }));
        assert!(matches!(&frame.ops[1], FrameOp::Stage { stage, .. } if stage.name() == "named"));
        assert!(matches!(&frame.ops[2], FrameOp::Stage { .. }));
        assert!(matches!(frame.ops[3], FrameOp::Copy { .. }));
        frame.plan();
        assert_eq!(frame.ops.len(), 4, "nothing left to plan");
    }

    #[test]
    fn seal_takes_the_ops_in_push_order_and_empties_the_builder() {
        let b = FrameBuilder { ops: Mutex::new(Vec::new()) };
        b.push(FrameOp::Bind { colour: TargetRef::SceneColour, depth: TargetRef::SceneDepth });
        b.push(FrameOp::Stage { slot: SlotAt::default(), stage: Box::new(Named) });
        let ops = std::mem::take(&mut *b.lock());
        assert_eq!(ops.len(), 2);
        assert!(matches!(ops[0], FrameOp::Bind { .. }));
        assert!(matches!(&ops[1], FrameOp::Stage { stage, .. } if stage.name() == "named"));
        assert!(b.lock().is_empty());
    }
}

//! The level frame builder, with no guest (docs/engine/native-render/notes/2026-12-07-level-frame-spike.md):
//! a [`FrameScene`] and its [`FrameOp`]s made from a map document's typed
//! data, drawn by [`native_render::Renderer`] so every pass the game's
//! frame graph has (the sun's sky term, the clouds, exposure, the
//! shadows, the post) runs in the game's order with nothing copied.
//!
//! What the game's `native_*_glue` modules read from guest memory, a host
//! of this crate gives as [`LevelLayer`]s: each draws what it holds
//! (a world, the placed objects, one layer family) on the frame's
//! attachments, as one [`Stage`] at its [`Slot`].
//!
//! The process-global looks (`sun_live`, `day_cycle`, `sky_clouds`) are set
//! by [`Look::put_in_force`]: one look per process at a time (risk R2 of
//! the Studio plan).

use std::sync::{Arc, Mutex};

use frame_scene::{FrameScene, SceneBuilder, SceneId, Stamp, ViewKey, ViewKind};
use frame_types::{RenderCamera, Slot, SlotAt, TargetRef};
use gfx::Clear;
use gfx::external::{ExternalAttachments, ExternalEncoded};
use native_render::frame_graph::CapturedFrame;
use native_render::options::{Clouds, RenderOptions};
use native_render::program::ViewInputs;
use native_render::{Frame, FrameOp, HostedFrame, Lighting, Renderer, Stage, StageWork};

pub mod collision;

/// The view the level is drawn from: game view 0 of player 0.
pub const VIEW: ViewKey = ViewKey { kind: ViewKind::Game, player: 0, view: 0 };

/// The attachments a layer draws on: the frame graph's scene colour and
/// depth for the stage's view, owned so the stage's commands can hold them.
pub struct Attached {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub color: wgpu::TextureView,
    pub color_format: wgpu::TextureFormat,
    pub depth: wgpu::TextureView,
    pub depth_format: wgpu::TextureFormat,
    pub size: (u32, u32),
    /// The Lighting row the frame draws under (the graph's own).
    pub lighting: native_render::Lighting,
}

/// What a host draws on the level's attachments.
pub trait LevelLayer: Send {
    /// The stage's name for the frame report.
    fn name(&self) -> &'static str;

    /// Called as the stage records, before its commands exist: the place to
    /// note what later passes of the frame read (the live sun, the sky term).
    fn note(&mut self, _device: &wgpu::Device, _queue: &wgpu::Queue) {}

    /// Draws on `encoder` over the attachments' colour and depth. `view` is
    /// the graph's constants for the scene's camera (fog rows included).
    /// Returns how many draws it made.
    fn draw(&mut self, on: &Attached, encoder: &mut wgpu::CommandEncoder, camera: &RenderCamera, view: &ViewInputs) -> usize;

    /// The layer's work as a game stage records it, from the graph's own
    /// attachments (the uploads arena, the Lighting, the sampled targets):
    /// a layer that is the game's stage (the world's
    /// `native_render::level_world::GameWorldDraw`) answers here. `None`
    /// draws through [`Self::draw`].
    fn record(&mut self, _t: &ExternalAttachments, _camera: &RenderCamera, _view: &ViewInputs) -> Option<StageWork> {
        None
    }

    /// The frame's object shadow casters of its view, and the scene's map
    /// epoch, as the graph hands the game's world stage its scene's
    /// (`Stage::set_casters`; none under Shadows Off): the world's sun
    /// frame casts them under Dynamic.
    fn set_casters(&mut self, _map_epoch: u64, _casters: Vec<frame_scene::NearbyCaster>) {}

    /// The pass the layer is, as the game's stage of it says
    /// (`Stage::pass`): the sky's is `Pass::Sky`, which the clouds' sky
    /// cube replays (`Walk::sky_cube`) and `render.toggle pass.sky` skips.
    fn pass(&self) -> Option<native_render::passes::Pass> {
        None
    }

    /// Whether the frame draws the layer again in its mirrors and the
    /// clouds' sky cube faces (`Stage::mirrors`), through [`Self::draw`]
    /// with the mirrored view's constants: a layer that mirrors draws from
    /// `view`, not `camera` (the frame's).
    fn mirrors(&self) -> bool {
        false
    }
}

/// A layer shared between the host that holds its state and the frames
/// that draw it.
pub type Shared = Arc<Mutex<dyn LevelLayer>>;

/// What a host puts in the frame's scene before it is sealed, with the
/// game's own stages that draw it: the frame graph hands those stages the
/// sealed scene's rows and casters (`Stage::set_model_rows`,
/// `Stage::set_casters`) as it does the game's. The sky model is one
/// (game-render `native_objects_glue::host::HostSky`).
pub trait SceneLayer: Send {
    /// The layer's name for the frame report.
    fn name(&self) -> &'static str;

    /// Pushes into the open view of `scene` (its camera `camera`) and
    /// returns the stages that draw what it pushed, each with its slot.
    fn build(&mut self, scene: &mut SceneBuilder, camera: &RenderCamera) -> Vec<(Slot, Box<dyn Stage>)>;

    /// [`Self::build`] as frame ops, each with its slot, for a layer whose
    /// stages need ops of their own around them (a target bound before a
    /// stage and the scene's bound again after: an object's layer 1,
    /// game-render `HostObjects::stage_sorted`). The ops of a slot keep their
    /// order. By default, each of [`Self::build`]'s stages.
    fn build_ops(&mut self, scene: &mut SceneBuilder, camera: &RenderCamera) -> Vec<(Slot, FrameOp)> {
        self.build(scene, camera).into_iter().map(|(slot, stage)| (slot, FrameOp::Stage { slot: SlotAt { slot, view: 0 }, stage })).collect()
    }
}

/// A scene layer shared between its host and the frames.
pub type SharedScene = Arc<Mutex<dyn SceneLayer>>;

/// A layer made of a name and a closure, for hosts that hold their own state.
pub struct FnLayer<F>(pub &'static str, pub F);

impl<F> LevelLayer for FnLayer<F>
where
    F: FnMut(&Attached, &mut wgpu::CommandEncoder, &RenderCamera, &ViewInputs) -> usize + Send,
{
    fn name(&self) -> &'static str {
        self.0
    }

    fn draw(&mut self, on: &Attached, encoder: &mut wgpu::CommandEncoder, camera: &RenderCamera, view: &ViewInputs) -> usize {
        (self.1)(on, encoder, camera, view)
    }
}

/// Wraps a layer to be shared.
pub fn share(layer: impl LevelLayer + 'static) -> Shared {
    Arc::new(Mutex::new(layer))
}

/// One [`LevelLayer`] as a frame stage.
struct LayerStage {
    layer: Shared,
    camera: RenderCamera,
    name: &'static str,
}

impl Stage for LayerStage {
    fn name(&self) -> &'static str {
        self.name
    }

    fn pass(&self) -> Option<native_render::passes::Pass> {
        self.layer.lock().unwrap_or_else(|e| e.into_inner()).pass()
    }

    fn mirrors(&self) -> bool {
        self.layer.lock().unwrap_or_else(|e| e.into_inner()).mirrors()
    }

    fn record_mirrored(&mut self, t: &ExternalAttachments, view: &ViewInputs) -> StageWork {
        self.drawn(t, view)
    }

    fn set_casters(&mut self, scene: &FrameScene, shadows: native_render::options::Shadows) {
        let casters = if shadows == native_render::options::Shadows::Off {
            Vec::new()
        } else {
            scene.nearby_casters.iter()
                .filter(|(i, _)| scene.views.get(*i as usize).is_some_and(|v| v.key.kind == ViewKind::Game))
                .map(|(_, c)| c.clone())
                .collect()
        };
        self.layer.lock().unwrap_or_else(|e| e.into_inner()).set_casters(scene.id.map_epoch, casters);
    }

    fn record(&mut self, t: &ExternalAttachments, view: &ViewInputs) -> StageWork {
        if let Some(work) = self.layer.lock().unwrap_or_else(|e| e.into_inner()).record(t, &self.camera, view) {
            return work;
        }
        self.layer.lock().unwrap_or_else(|e| e.into_inner()).note(&t.device, &t.queue);
        self.drawn(t, view)
    }
}

impl LayerStage {
    /// The layer's [`LevelLayer::draw`] on `t` for `view`, as commands.
    fn drawn(&mut self, t: &ExternalAttachments, view: &ViewInputs) -> StageWork {
        let (layer, camera, view) = (Arc::clone(&self.layer), self.camera, *view);
        let on = Attached {
            device: t.device.clone(),
            queue: t.queue.clone(),
            color: t.color.clone(),
            color_format: t.color_format,
            depth: t.depth.clone(),
            depth_format: t.depth_format,
            size: t.size,
            lighting: t.lighting,
        };
        StageWork::Encoded(ExternalEncoded {
            ranges: 1,
            draws: 1,
            passes: 1,
            commands: Box::new(move |encoder| {
                layer.lock().unwrap_or_else(|e| e.into_inner()).draw(&on, encoder, &camera, &view);
            }),
        })
    }
}

/// Where the sun stands in a [`Look`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sun {
    /// The sky tag's own sun (retail's), no clock.
    Own,
    /// Where the map's world has it at this clock hour, noon 12.
    Hour(f32),
    /// Off the day's path: `[yaw, pitch]` degrees (z up, yaw about z from +x).
    Angles([f32; 2]),
}

/// The look the level is drawn in: what the process-global renderer state
/// holds while the frame draws.
#[derive(Clone, Debug)]
pub struct Look {
    pub sun: Sun,
    /// The sun's strength (`sun_live::set_scale`, `render.sun`'s `scale`):
    /// 1 the tag's.
    pub sun_scale: f32,
    /// Toward the sky tag's own sun, which the world's day turns from;
    /// `None` leaves what was noted.
    pub tag_sun: Option<[f32; 3]>,
    /// The map's cloud layer (`clds`), none for a clear sky.
    pub clouds: Option<sky_clouds::SkyClouds>,
    /// The sky's painted clouds they stand in for, by their shaders' datums
    /// (the `clds` tag's list, `sky_clouds::set_painted`).
    pub painted: Vec<u32>,
    /// The view's fog ramps (`ViewFog::of_sky` from the sky tag), which the
    /// stages' constants and the graph's volumes read; `None`: no fog.
    pub fog: Option<frame_scene::ViewFog>,
    /// The sky colour the frame clears to, as the scene colour holds it
    /// (gamma-space RGBA).
    pub sky: [f32; 4],
    pub lighting: Lighting,
    /// The game renderer's debug view the frame draws in
    /// (`native_render::debug_mode`: `lit` the game's picture, `flat`,
    /// `lightmap`, ...), as the game's `render.mode` sets it: in force for
    /// the frame's draw and put back after ([`LevelFrame::draw`]).
    pub debug: native_render::debug_mode::DebugMode,
}

impl Look {
    pub const fn noon() -> Self {
        Self {
            sun: Sun::Hour(12.0),
            sun_scale: 1.0,
            tag_sun: None,
            fog: None,
            clouds: None,
            painted: Vec::new(),
            sky: [0.45, 0.6, 0.85, 1.0],
            lighting: Lighting::Dynamic,
            debug: native_render::debug_mode::DebugMode::Lit,
        }
    }

    /// The renderer's options for the look: the Lighting row's values
    /// (`RenderOptions::set_lighting`, what the Graphics menu sets) and the
    /// Clouds row on when the map has a cloud layer.
    pub fn options(&self) -> RenderOptions {
        let mut options = RenderOptions::default();
        options.set_lighting(self.lighting);
        options.clouds = if self.clouds.is_some() { Clouds::On } else { Clouds::Off };
        options
    }

    /// Puts the look's sun and clouds in force: `sun_live`'s clock or
    /// angles and `sky_clouds`' layer, which the frame's passes read as the
    /// game's do.
    pub fn put_in_force(&self) {
        use native_render::sun_live;
        if let Some(tag) = self.tag_sun {
            sun_live::note_tag(tag);
        }
        match self.sun {
            Sun::Own => {
                sun_live::set_yaw(None);
                sun_live::set_pitch(None);
                sun_live::set_time(f32::NAN);
            }
            Sun::Hour(h) => {
                sun_live::set_yaw(None);
                sun_live::set_pitch(None);
                sun_live::set_time(h);
            }
            Sun::Angles([yaw, pitch]) => {
                sun_live::set_time(f32::NAN);
                sun_live::set(yaw.to_radians(), pitch.to_radians());
            }
        }
        sun_live::set_scale(self.sun_scale);
        sky_clouds::set(self.clouds);
        sky_clouds::set_painted(self.painted.clone());
    }
}

/// A level frame: the camera, the layers in the order they draw and the
/// look.
pub struct LevelFrame {
    pub camera: RenderCamera,
    /// The opaque slot's layers, in order: the world, then the objects.
    pub opaque: Vec<Shared>,
    /// The after-lights slot's layers, in order: the world's later layers,
    /// then the sky (the game's objects' late run, `ViewSlot::Late`, which
    /// draws the sky where nothing nearer was drawn).
    pub after_lights: Vec<Shared>,
    /// The layers that fill the scene, in order; their stages draw after
    /// the layers of the same slot.
    pub scene: Vec<SharedScene>,
    pub look: Look,
}

impl LevelFrame {
    /// The sealed scene and the ops, as the game's frame step makes them:
    /// the scene's one game view, bound and cleared scene targets, then
    /// each layer's stage at its slot.
    pub fn build(&self, tick: u32) -> Frame {
        let mut b = SceneBuilder::default();
        b.begin(SceneId { map_epoch: 1, frame: u64::from(tick), tick });
        b.set_clear_colour(self.look.sky).expect("a scene is open");
        b.open_view(VIEW, self.camera).expect("a scene is open");
        if let Some(fog) = self.look.fog {
            b.set_view_fog(fog).expect("a view is open");
        }
        let mut staged: Vec<(Slot, FrameOp)> = Vec::new();
        for layer in &self.scene {
            staged.extend(layer.lock().unwrap_or_else(|e| e.into_inner()).build_ops(&mut b, &self.camera));
        }
        let scene: Arc<FrameScene> = b.seal(Stamp { ticks_run: 1, ..Default::default() }).expect("a scene");
        // The frame clock ticks once a sealed frame, as the game's Swap
        // ticks it (`render_bridge::frame_wait::swapped`): a pipeline the
        // stages asked for is visible from the frame after it compiled
        // (`gfx::compile::Pending::previous_frame`). With no game in the
        // process nothing else ticks it, so the objects' and the sky's
        // pipelines would stay compiling and never draw.
        timeline::frame();
        let mut ops = vec![
            FrameOp::Bind { colour: TargetRef::SceneColour, depth: TargetRef::SceneDepth },
            FrameOp::Clear {
                colour: TargetRef::SceneColour,
                depth: TargetRef::SceneDepth,
                clear: Clear { color: Some(self.look.sky), depth: Some(1.0), stencil: Some(0), color_mask: None },
            },
        ];
        for (slot, layers) in [(Slot::Opaque, &self.opaque), (Slot::AfterLights, &self.after_lights)] {
            let at = SlotAt { slot, view: 0 };
            for layer in layers {
                let name = layer.lock().unwrap_or_else(|e| e.into_inner()).name();
                ops.push(FrameOp::Stage { slot: at, stage: Box::new(LayerStage { layer: Arc::clone(layer), camera: self.camera, name }) });
            }
            let (here, later): (Vec<_>, Vec<_>) = staged.into_iter().partition(|(s, _)| *s == slot);
            staged = later;
            ops.extend(here.into_iter().map(|(_, op)| op));
        }
        // A stage at a slot the frame has no layers for draws last.
        ops.extend(staged.into_iter().map(|(_, op)| op));
        Frame {
            scene,
            ops,
            present: gfx::present_camera::Present::Guest { image: None, reference: false },
            readback: None,
            observe: None,
            projection_factor: None,
            particles: None,
        }
    }

    /// Draws the frame offscreen at `size` (a multiple of the guest's
    /// 640 by 480) in the look and reads it back.
    pub fn capture(&self, renderer: &mut Renderer, size: (u32, u32), tick: u32) -> CapturedFrame {
        self.look.put_in_force();
        let mut frame = self.build(tick);
        self.in_debug_view(|| renderer.capture_frame_with(&mut frame, size, self.look.options()))
    }

    /// Runs `draw` with the look's debug view in force for this frame only:
    /// the world stages read it as they record (`level_world::encode_debug`),
    /// and the process's (a running game's `render.mode`) is put back after.
    fn in_debug_view<T>(&self, draw: impl FnOnce() -> T) -> T {
        let before = native_render::debug_mode::current();
        native_render::debug_mode::set(self.look.debug);
        let out = draw();
        native_render::debug_mode::set(before);
        out
    }

    /// Draws the frame at `size` (any size: the graph's targets are the
    /// guest's 640 by 480 scaled on each axis, so the camera is fitted to
    /// the aspect, [`fit_aspect`]) and leaves it in the renderer's targets
    /// for the host to copy or sample on the same device, with no readback.
    pub fn draw(&self, renderer: &mut Renderer, size: (u32, u32), tick: u32) -> HostedFrame {
        self.look.put_in_force();
        let fitted = Self { camera: fit_aspect(self.camera, size.0 as f32 / size.1.max(1) as f32), opaque: self.opaque.clone(), after_lights: self.after_lights.clone(), scene: self.scene.clone(), look: self.look.clone() };
        self.in_debug_view(|| renderer.draw_hosted(&mut fitted.build(tick), size, self.look.options()))
    }
}

/// `camera` with its lens fitted to a picture `aspect` wide over high: the
/// vertical field kept and the horizontal term made from the aspect, in
/// place of the guest view's 4 to 3 (the graph stretches the guest view to
/// the target).
pub fn fit_aspect(mut camera: RenderCamera, aspect: f32) -> RenderCamera {
    // The guest's own view: the graph reads window coordinates on it, and
    // the target is that view scaled on each axis.
    camera.viewport = [0, 0, 480, 640];
    let ys = camera.projection()[1][1];
    camera.projection_xy = Some([ys / aspect.max(1e-3), ys, 0.0, 0.0]);
    camera
}

/// The scene camera for a viewer at `eye` looking along `forward`, on the
/// guest's 640 by 480 view (the frame graph draws every view on it and
/// scales it to the display).
pub fn camera(eye: [f32; 3], forward: [f32; 3], up: [f32; 3], fov_y: f32) -> RenderCamera {
    RenderCamera {
        position: eye,
        forward,
        up,
        fov: fov_y,
        projection_xy: None,
        viewport: [0, 0, 480, 640],
        near: 0.05,
        far: 1000.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stage of the game's that a scene layer hands the frame.
    struct Probe;

    impl Stage for Probe {
        fn name(&self) -> &'static str {
            "probe"
        }

        fn record(&mut self, _: &ExternalAttachments, _: &ViewInputs) -> StageWork {
            unreachable!("the test builds the frame and draws nothing")
        }
    }

    /// Pushes one item with its rows, as the sky's planner does, and hands
    /// back its stage for the after-lights slot.
    struct Rows;

    impl SceneLayer for Rows {
        fn name(&self) -> &'static str {
            "rows"
        }

        fn build(&mut self, scene: &mut SceneBuilder, camera: &RenderCamera) -> Vec<(Slot, Box<dyn Stage>)> {
            use frame_scene::{InstanceKey, ItemKey, LayerItem, LayerOwner, LayerPass, PartFlags};
            assert_eq!(camera.position, [1.0, 2.0, 3.0], "the frame's camera");
            scene.push_layer(LayerPass { layer: 15, stencil_off: false, texaccum: false, items: 0..0, remainder: 0, inputs: Default::default() }).unwrap();
            let item = LayerItem {
                slot: 0,
                owner: LayerOwner::Object(InstanceKey(7)),
                key: ItemKey { record: 0, shader: 1, section: 0, part: 0, implementation: 0 },
                level: 0,
                pass: 0,
                model: 7,
                rows: 0..0,
                lighting: None,
                flags: PartFlags::STRIP,
                subparts: None,
                refusal: None,
                prt: None,
            };
            scene.push_layer_item(item, &[[2.0, 0.0, 0.0, 9.0]; 3]).unwrap();
            vec![(Slot::AfterLights, Box::new(Probe))]
        }
    }

    /// A scene layer fills the scene before it is sealed, and its stage
    /// draws after the layers of its slot: the sky after the world's later
    /// layers, with the sealed scene's rows the graph hands its stages.
    #[test]
    fn a_scene_layers_stage_draws_after_its_slots_layers_with_its_rows_sealed() {
        let world = share(FnLayer("world layers", |_: &Attached, _: &mut wgpu::CommandEncoder, _: &RenderCamera, _: &ViewInputs| 0));
        let frame = LevelFrame {
            camera: camera([1.0, 2.0, 3.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], 1.0),
            opaque: Vec::new(),
            after_lights: vec![world],
            scene: vec![Arc::new(Mutex::new(Rows))],
            look: Look::noon(),
        };
        let built = frame.build(1);
        let stages: Vec<(Slot, &str)> = built
            .ops
            .iter()
            .filter_map(|op| match op {
                FrameOp::Stage { slot, stage } => Some((slot.slot, stage.name())),
                _ => None,
            })
            .collect();
        assert_eq!(stages, [(Slot::AfterLights, "world layers"), (Slot::AfterLights, "probe")]);
        assert_eq!(built.scene.layer_passes.len(), 1);
        assert!(built.scene.rows.contains(&[2.0, 0.0, 0.0, 9.0]), "the item's rows are in the sealed scene");
    }

    /// A capture and a hosted draw both record in the look's debug view
    /// (the world's debug pass refuses under `lit`), and put the process's
    /// back after.
    #[test]
    fn a_frame_records_in_its_looks_debug_view_and_puts_the_processs_back() {
        use native_render::debug_mode::{self, DebugMode};
        let frame = LevelFrame {
            camera: camera([0.0; 3], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], 1.0),
            opaque: Vec::new(),
            after_lights: Vec::new(),
            scene: Vec::new(),
            look: Look { debug: DebugMode::Flat, ..Look::noon() },
        };
        let before = debug_mode::current();
        assert_eq!(frame.in_debug_view(debug_mode::current), DebugMode::Flat);
        assert_eq!(debug_mode::current(), before);
    }

    /// The look puts its layer in force, and takes a
    /// layer away with `None`: the frame draws the look, not what was there.
    #[test]
    fn the_look_puts_its_clouds_in_force() {
        let look = Look { clouds: Some(sky_clouds::SkyClouds::default()), painted: vec![0xe1a0_0003], ..Look::noon() };
        look.put_in_force();
        assert_eq!(sky_clouds::loaded(), look.clouds);
        assert_eq!(sky_clouds::painted(), look.painted, "with the painted clouds they stand in for");
        assert_eq!(look.options().clouds, Clouds::On);
        Look::noon().put_in_force();
        assert_eq!(sky_clouds::loaded(), None, "no layer in the look, none in force");
        assert!(sky_clouds::painted().is_empty());
        assert_eq!(Look::noon().options().clouds, Clouds::Off);
    }

    /// A frame of any shape draws with square pixels and the camera's
    /// vertical field (Hor+): the owner's wide pane (2752 by 1276) and a
    /// narrow one (700 by 1276) at a 1:1 blit.
    #[test]
    fn a_frame_of_any_shape_has_square_pixels_and_keeps_the_vertical_field() {
        let fov_y = 1.0f32;
        for (w, h) in [(2752u32, 1276u32), (700, 1276), (640, 480), (800, 800)] {
            let fitted = fit_aspect(camera([0.0; 3], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], fov_y), w as f32 / h as f32);
            let p = fitted.projection();
            assert!((p[1][1] - 1.0 / (fov_y * 0.5).tan()).abs() < 1e-5, "{w}x{h}: the vertical field is the camera's");
            // Pixels per unit of tangent, across and down: equal.
            let (across, down) = (p[0][0] * w as f32 * 0.5, p[1][1] * h as f32 * 0.5);
            assert!((across / down - 1.0).abs() < 1e-4, "{w}x{h}: {across} x {down}");
        }
    }
}

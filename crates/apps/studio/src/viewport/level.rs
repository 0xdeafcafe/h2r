//! The World viewport's picture through the game's renderer
//! (docs/apps/studio/frame.md, "One World"): the open map's sky,
//! world, layers and objects are stages of a [`level_frame::LevelFrame`],
//! which `native_render::Renderer` draws on the UI's own device with the
//! graph's sun, clouds, volumes, shadows and post. The picture is left in
//! the renderer's targets and copied, GPU to GPU, under Studio's gizmos,
//! markers, selection and overlays (`scenario_edit::render::Viewport::render_over`).
//!
//! ```text
//!  Studio's time of day, sky tag, cloud layer, Lighting
//!        |
//!        v
//!  LevelFrame:  Opaque       world base (layer 1, 3) -> objects
//!               AfterLights  layers 5, 8, 20, 7, 15 -> sky model (Pass::Sky,
//!                            where the depth is far; the game's late run)
//!        |   Renderer::draw_hosted (the graph: sun, clouds, volumes, post)
//!        v
//!  HostedFrame (colour, depth) -> Viewport::render_over -> glyphs, overlays, SMAA
//! ```
//!
//! What stays Studio's old path: a map with no native world, and a device
//! with no [`gfx::GfxContext`].

use std::sync::Arc;
use std::time::Instant;

use level_frame::{LevelFrame, LevelLayer, Look, Shared, Sun, share};
use native_render::program::ViewInputs;
use native_render::{HostedFrame, RenderOptions, Renderer};
use scenario_edit::layers::{LayerId, Layers};
use scenario_edit::native_view::{NativeWorld, Phase};
use scenario_edit::render::{SharedObjects, SharedWorlds, Viewport, lock};

use crate::app::App;
use crate::app::environment::{self as env, SunAt};

/// What a frame's look needs from the document, read before the frame.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Inputs {
    pub sun: Sun,
    pub tag_sun: Option<[f32; 3]>,
    pub clouds: Option<sky_clouds::SkyClouds>,
    pub lighting: native_render::Lighting,
    /// The render view: the game's renderer only, no stand-in look for a
    /// world it cannot draw (`NativeWorld::set_game_only`), the gap named.
    pub game_only: bool,
}

impl Default for Inputs {
    fn default() -> Self {
        Self { sun: Sun::Own, tag_sun: None, clouds: None, lighting: native_render::Lighting::Dynamic, game_only: true }
    }
}

impl Inputs {
    /// The time of day (the Environment's draft, which the bar drives), the
    /// sky tag's sun, the map's cloud layer and the Lighting the game would
    /// start under.
    pub(crate) fn of(app: &mut App, now: Instant) -> Self {
        let sun = match app.pairing.environment.sun_at(now) {
            SunAt::Own => Sun::Own,
            SunAt::Hour(h) => Sun::Hour(h),
            SunAt::Angles(a) => Sun::Angles(a),
        };
        let tag_sun = env::tag_sun(app).map(|(dir, _)| dir);
        // The layer in force: `clouds::sync` makes it the panels' layer.
        // The loaded layer, not `sky_clouds::get` (which has the render
        // overrides over it): the frame puts the look's layer back in the
        // global state (`Look::put_in_force`), and the overrides, which the
        // renderer applies itself, must not be written into it.
        let clouds = sky_clouds::loaded();
        let lighting = match app.pairing.engine.lighting.unwrap_or(crate::play::engine::Lighting::Dynamic) {
            crate::play::engine::Lighting::Retail => native_render::Lighting::Retail,
            crate::play::engine::Lighting::Evolved => native_render::Lighting::Vibey,
            crate::play::engine::Lighting::Dynamic => native_render::Lighting::Dynamic,
        };
        Self { sun, tag_sun, clouds, lighting, game_only: app.world_view.game_only() }
    }
}

/// What the last frame drew, for `view.stats`.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Drawn {
    pub stages: u32,
    pub draws: u64,
    pub passes: u64,
    pub size: [u32; 2],
    /// CPU milliseconds the frame took to record and submit.
    pub ms: f32,
    /// The stages the frame ran, in order (`sky` first when the map's
    /// sky model is drawn).
    pub names: Vec<&'static str>,
    /// Whether the worlds drew the game's world programs
    /// (`level_world::GameWorldDraw`), not the base look.
    pub game_world: bool,
    /// The render view's gaps: what the game's renderer could not draw and
    /// nothing stood in for (`NativeWorld::gap`), each named; shown over the
    /// picture and in `view.stats`. Empty in the edit view.
    pub gaps: Vec<String>,
    /// Whether the frame was the render view's (the game's renderer only).
    pub game_only: bool,
}

impl Drawn {
    /// The gaps line the viewport shows over the picture, `None` with none.
    pub(crate) fn gap_line(&self) -> Option<String> {
        match self.gaps.as_slice() {
            [] => None,
            [one] => Some(format!("Not drawn by the game's renderer: {one}")),
            [first, rest @ ..] => Some(format!("Not drawn by the game's renderer: {first} (and {} more, see view.stats)", rest.len())),
        }
    }
}

/// The renderer and the stages Studio's level feeds it.
#[derive(Default)]
pub(crate) struct LevelView {
    renderer: Option<Renderer>,
    tick: u32,
    pub(crate) drawn: Option<Drawn>,
    /// The base the last frame left for the viewport (kept alive here).
    frame: Option<HostedFrame>,
}

/// The world's phases as a stage.
struct WorldStage {
    worlds: SharedWorlds,
    phase: Phase,
}

impl LevelLayer for WorldStage {
    fn name(&self) -> &'static str {
        match self.phase {
            Phase::After => "world layers",
            _ => "world",
        }
    }

    /// The world stage's own call when Dynamic finds no sun bake: the live
    /// sky term follows the clock and the light is noted for the clouds and
    /// the volumes later in the frame.
    fn note(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        if self.phase == Phase::Opaque
            && let Some(first) = lock(&self.worlds).first().filter(|w| !w.draws_game_world())
        {
            first.sky_frame(device, queue);
        }
    }

    fn draw(&mut self, on: &level_frame::Attached, encoder: &mut wgpu::CommandEncoder, camera: &frame_types::RenderCamera, view: &ViewInputs) -> usize {
        let size = [on.size.0, on.size.1];
        NativeWorld::record_worlds(
            &mut lock(&self.worlds), self.phase, &on.device, &on.queue, encoder, &on.color, on.color_format, &on.depth,
            on.depth_format, size, camera, view, on.lighting,
        )
    }
}

/// The painted sky model as the game's sky stage
/// (`scenario_edit::render::SkyDraw::stage`): drawn where the depth is the
/// far plane, from the view the frame gives (its own camera, a mirror's or
/// a sky cube face's).
pub(crate) struct SkyStage(pub(crate) scenario_edit::render::SkyDraw);

impl LevelLayer for SkyStage {
    fn name(&self) -> &'static str {
        "sky"
    }

    fn pass(&self) -> Option<native_render::passes::Pass> {
        Some(native_render::passes::Pass::Sky)
    }

    fn mirrors(&self) -> bool {
        true
    }

    fn draw(&mut self, on: &level_frame::Attached, encoder: &mut wgpu::CommandEncoder, _: &frame_types::RenderCamera, view: &ViewInputs) -> usize {
        self.0.stage(&on.device, encoder, &on.color, on.color_format, &on.depth, on.depth_format, on.size, view)
    }
}

/// The placed objects' native models as a stage.
struct ObjectStage(SharedObjects);

impl LevelLayer for ObjectStage {
    fn name(&self) -> &'static str {
        "objects"
    }

    fn draw(&mut self, on: &level_frame::Attached, encoder: &mut wgpu::CommandEncoder, camera: &frame_types::RenderCamera, _: &ViewInputs) -> usize {
        let size = [on.size.0, on.size.1];
        match lock(&self.0).as_mut() {
            Some(objects) => objects.record(&on.device, &on.queue, encoder, &on.color, on.color_format, &on.depth, on.depth_format, size, camera),
            None => 0,
        }
    }
}

impl LevelView {
    /// Whether the viewport's picture comes from the game's renderer: the
    /// map has a native world (and the caller has a device context). The
    /// render view draws the game's world only (a world it cannot draw is
    /// a named gap, `Drawn::gaps`); in the edit view the editor's Flat,
    /// Lightmap only and Collision swap the images the world draws, under
    /// the same frame.
    pub(crate) fn applies(vp: &Viewport) -> bool {
        vp.has_native()
    }

    /// Draws the level at `size` (the viewport target's size) and returns
    /// the frame to compose under the overlays, or `None` to use the old
    /// path (the renderer could not be made).
    pub(crate) fn draw(
        &mut self,
        ctx: &gfx::GfxContext,
        vp: &Viewport,
        layers: &Layers,
        inputs: &Inputs,
        camera: &scenario_edit::geometry::Camera,
        size: [u32; 2],
    ) -> Option<&HostedFrame> {
        let started = Instant::now();
        let size = Viewport::target_size(size);
        let renderer = self
            .renderer
            .get_or_insert_with(|| Renderer::with_options(ctx.clone(), (size[0], size[1]), RenderOptions::default()));
        let (worlds, objects) = vp.native_shared();
        let mut gaps = Vec::new();
        for world in lock(&worlds).iter_mut() {
            world.set_transparent_geometry(layers.transparent_geometry);
            world.set_game_only(inputs.game_only);
            gaps.extend(world.gap());
        }

        let mut opaque: Vec<Shared> = Vec::new();
        let mut after_lights: Vec<Shared> = Vec::new();
        if layers.visible(LayerId::Structure) {
            opaque.push(share(WorldStage { worlds: Arc::clone(&worlds), phase: Phase::Opaque }));
            after_lights.push(share(WorldStage { worlds: Arc::clone(&worlds), phase: Phase::After }));
        }
        if layers.visible(LayerId::Objects) {
            opaque.push(share(ObjectStage(objects)));
        }
        // The sky model where the game draws it: its objects' late run
        // (`ViewSlot::Late`, after the world's later layers), `Pass::Sky`,
        // so the clouds' sky cube replays it and the frame's sky passes
        // (the tint, the disc, the volumes) come after it as in the game.
        if let Some(sky) = vp.sky_draw() {
            after_lights.push(share(SkyStage(sky)));
        }

        let fog = layers.visible(LayerId::Fog).then(|| vp.atmosphere().view_fog);
        let look = Look {
            sun: inputs.sun,
            tag_sun: inputs.tag_sun,
            fog,
            clouds: inputs.clouds,
            sky: Viewport::background(),
            lighting: inputs.lighting,
            bounds: vp.world_bounds(),
        };
        let mut view = scenario_edit::native_view::render_camera(camera, size);
        view.viewport = [0, 0, 480, 640];
        let names: Vec<&'static str> = opaque.iter().chain(&after_lights).map(|l| l.lock().unwrap_or_else(|e| e.into_inner()).name()).collect();
        let game_world = lock(&worlds).iter().any(NativeWorld::draws_game_world);
        let frame = LevelFrame { camera: view, opaque, after_lights, look };
        self.tick = self.tick.wrapping_add(1);
        let hosted = frame.draw(renderer, (size[0], size[1]), self.tick);
        self.drawn = Some(Drawn {
            stages: hosted.report.stages,
            draws: hosted.report.draws,
            passes: hosted.report.render_passes,
            size,
            ms: started.elapsed().as_secs_f32() * 1000.0,
            names,
            game_world,
            gaps,
            game_only: inputs.game_only,
        });
        self.frame = Some(hosted);
        self.frame.as_ref()
    }

    /// Whether the level has drawn through the game's renderer.
    pub(crate) fn drew(&self) -> bool {
        self.drawn.is_some()
    }
}

/// The render view's gaps over the picture at `rect` (origin and size): one
/// line at the bottom left, warning-coloured, naming what the game's
/// renderer did not draw ([`Drawn::gap_line`]). Nothing with no gap.
pub(crate) fn gap_overlay(ui: &dear_imgui_rs::Ui, drawn: Option<&Drawn>, rect: [f32; 4]) {
    let Some(text) = drawn.and_then(Drawn::gap_line) else { return };
    let dl = ui.get_window_draw_list();
    let [w, h] = ui.calc_text_size(&text);
    let a = [rect[0] + 10.0, rect[1] + rect[3] - h - 34.0];
    dl.add_rect([a[0] - 5.0, a[1] - 3.0], [a[0] + w + 5.0, a[1] + h + 3.0], crate::theme::faded(crate::theme::SHADOW, 0.85))
        .rounding(crate::theme::CONTROL_R)
        .filled(true)
        .build();
    dl.add_text(a, crate::theme::WARN, &text);
    crate::ui::controls::record_overlay(&text, a, [w, h]);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A gap is shown, named, in place of a stand-in look; with none the
    /// picture has no line.
    #[test]
    fn the_render_views_gaps_are_named_over_the_picture() {
        let mut drawn = Drawn { game_only: true, ..Drawn::default() };
        assert_eq!(drawn.gap_line(), None);
        drawn.gaps.push("BSP 0x7: the game's world compiles no material here".into());
        let line = drawn.gap_line().unwrap();
        assert!(line.starts_with("Not drawn by the game's renderer: BSP 0x7"), "{line}");
        drawn.gaps.push("BSP 0x8: the same".into());
        assert!(drawn.gap_line().unwrap().ends_with("(and 1 more, see view.stats)"));
    }

    /// The render view is the default: the frame's inputs ask for the
    /// game's renderer only until the edit view is chosen.
    #[test]
    fn the_inputs_default_to_the_render_view() {
        assert!(Inputs::default().game_only);
    }
}

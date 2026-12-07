//! Studio's World view against the game's frame path
//! (docs/engine/native-render/world/level-world.md, "Parity"): one invented
//! level, its world uploaded once through `level_world::GameWorld::upload`
//! as the game's load does, then drawn at one camera and one look
//!
//! - as the game's world stage records it (`GameWorldDraw::encoded` on the
//!   graph's own attachments, `encoded_world`'s pass), and
//! - as Studio's World view draws it (`scenario_edit::native_view::NativeWorld`
//!   in the Game mode, recorded by the level frame's world stage, as
//!   `studio::viewport::level::WorldStage` does),
//!
//! must give the same picture. A second check: a sky stage ahead of the
//! world (Studio's painted sky model) changes the frame, so the sky pass
//! runs in Studio's view and the graph keeps what it drew. No retail data:
//! the level, its program and its colours are invented here.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use frame_types::RenderCamera;
use gfx::GfxContext;
use gfx::external::ExternalAttachments;
use level_frame::{Attached, FnLayer, LevelFrame, LevelLayer, Look, Sun, share};
use native_render::gpu::{GpuWorld, PassStencil};
use native_render::level_world::{GameWorld, GameWorldDraw, On};
use native_render::look::{PassLook, Stage};
use native_render::program::ViewInputs;
use native_render::world::{Owner, PartInput, Placement, SectionInput, WorldBuilder};
use native_render::{Renderer, StageWork};
use scenario_edit::native_view::{NativeWorld, Phase};

/// A pass with no textures and the default combiners.
fn plain_look() -> PassLook {
    PassLook {
        pass: map::TagId(0xe000_0001),
        implementation: 0,
        vertex_shader: map::TagId(0xe000_0002),
        textures: [Stage::Empty; 4],
        stage_states: Vec::new(),
        pixel_shader: shaders::PixelShaderDef::default().to_bytes(),
        vertex_constants: Vec::new(),
        vertex_defaults: Vec::new(),
        per_draw_inputs: false,
    }
}

/// `dp4 oPos, v0, c[0..3]`: the view's rows place the vertex.
fn placing_program() -> Vec<u8> {
    use shaders::vsh::encode::{Inst, Operand as O, program};
    use shaders::vsh::{MacOp, OutReg};
    let row = |c, mask| Inst::mac(MacOp::Dp4, Some(O::v(0)), Some(O::c(c)), None).to_out(false, OutReg::Pos, mask);
    program(&[row(0, 8), row(1, 4), row(2, 2), row(3, 1)])
}

/// An invented floor, 16 units square at z 0, drawn by material 0's
/// program: the game's world as `GameWorld::read` leaves it.
fn invented_world() -> GameWorld {
    let floor = SectionInput {
        positions: vec![[-8.0, -8.0, 0.0], [8.0, -8.0, 0.0], [-8.0, 8.0, 0.0], [8.0, 8.0, 0.0]],
        uvs: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]],
        normals: vec![[0.0, 0.0, 1.0]; 4],
        parts: vec![PartInput { material: 0, transparent: false, triangles: vec![[0, 1, 2], [1, 3, 2]] }],
        ..Default::default()
    };
    let mut b = WorldBuilder::new();
    b.add_section(Owner::Cluster(0), &floor, &Placement::IDENTITY, None);
    let world = b.finish();
    let program = native_render::program::compile(&plain_look(), &placing_program()).expect("the invented program compiles");
    let parts = world.draws.iter().map(|d| (d.owner, d.part)).collect();
    GameWorld {
        world,
        programs: HashMap::from([(0, program)]),
        images: HashMap::new(),
        layered: HashMap::new(),
        pages: HashMap::new(),
        sky_sun: None,
        refused: BTreeMap::new(),
        parts,
    }
}

/// The world as the game's world stage records it: the shared draw on the
/// graph's attachments, under the graph's Lighting.
struct GameStage {
    gpu: GpuWorld,
    parts: Vec<(Owner, u8)>,
}

impl LevelLayer for GameStage {
    fn name(&self) -> &'static str {
        "world"
    }

    fn draw(&mut self, _: &Attached, _: &mut wgpu::CommandEncoder, _: &RenderCamera, _: &ViewInputs) -> usize {
        unreachable!("the game's stage records from the graph's attachments")
    }

    fn record(&mut self, t: &ExternalAttachments, camera: &RenderCamera, view: &ViewInputs) -> Option<StageWork> {
        let stencil = PassStencil::from_device(&native_render::object_state::structure_stencil(0), t.depth_format);
        let draw = GameWorldDraw { parts: &self.parts, camera, stencil, time: None };
        let on = On { uploads: &t.uploads, device: &t.device, queue: &t.queue, color: &t.color, depth: &t.depth, depth_format: t.depth_format, size: t.size };
        let encoded = draw.encoded(&mut self.gpu, &on, (t.color_format, t.depth_format), t.lighting, view, None).expect("the game's world draws");
        Some(StageWork::Encoded(encoded))
    }
}

/// The world as Studio's World view records it (`viewport::level::WorldStage`).
struct StudioStage(Arc<Mutex<Vec<NativeWorld>>>);

impl LevelLayer for StudioStage {
    fn name(&self) -> &'static str {
        "world"
    }

    fn draw(&mut self, on: &Attached, encoder: &mut wgpu::CommandEncoder, camera: &RenderCamera, view: &ViewInputs) -> usize {
        let mut worlds = self.0.lock().unwrap_or_else(|e| e.into_inner());
        NativeWorld::record_worlds(
            &mut worlds, Phase::Opaque, &on.device, &on.queue, encoder, &on.color, on.color_format, &on.depth,
            on.depth_format, [on.size.0, on.size.1], camera, view, on.lighting,
        )
    }
}

fn camera() -> RenderCamera {
    let eye: [f32; 3] = [0.0, -12.0, 6.0];
    let to = [0.0, 0.0, 0.0];
    let d = [to[0] - eye[0], to[1] - eye[1], to[2] - eye[2]];
    let n = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    level_frame::camera(eye, [d[0] / n, d[1] / n, d[2] / n], [0.0, 0.0, 1.0], 1.0)
}

fn differing(a: &[u8], b: &[u8]) -> usize {
    a.chunks_exact(4).zip(b.chunks_exact(4)).filter(|(x, y)| x.iter().zip(*y).any(|(p, q)| p.abs_diff(*q) > 6)).count()
}

fn look() -> Look {
    Look { sun: Sun::Hour(15.0), ..Look::noon() }
}

#[test]
fn studios_view_draws_the_games_picture_of_the_level() {
    let Ok(ctx) = GfxContext::headless() else { return };
    let game = invented_world();
    let mut renderer = Renderer::new(ctx.clone(), (640, 480));
    let size = (640, 480);

    let (gpu, _) = game.upload(&ctx.device, &ctx.queue);
    let games = LevelFrame { camera: camera(), opaque: vec![share(GameStage { gpu, parts: game.parts.clone() })], after_lights: Vec::new(), look: look() };
    let studio_world = Arc::new(Mutex::new(vec![NativeWorld::from_game(&ctx.device, &ctx.queue, &game)]));
    assert!(studio_world.lock().unwrap()[0].draws_game_world());
    let studios = LevelFrame { camera: camera(), opaque: vec![share(StudioStage(Arc::clone(&studio_world)))], after_lights: Vec::new(), look: look() };

    let a = games.capture(&mut renderer, size, 1);
    let b = studios.capture(&mut renderer, size, 2);
    let total = (size.0 * size.1) as usize;
    let sky = look().sky.map(|c| (c * 255.0) as u8);
    let drawn = a.rgba.chunks_exact(4).filter(|p| p[..3].iter().zip(&sky).any(|(x, y)| x.abs_diff(*y) > 24)).count();
    assert!(drawn > total / 50, "the game's frame drew no floor: {drawn} of {total} pixels leave the clear");
    let off = differing(&a.rgba, &b.rgba);
    assert!(off <= total / 1000, "Studio's view and the game's frame differ in {off} of {total} pixels");
}

#[test]
fn the_sky_pass_runs_in_studios_view() {
    let Ok(ctx) = GfxContext::headless() else { return };
    let game = invented_world();
    let mut renderer = Renderer::new(ctx.clone(), (640, 480));
    let size = (640, 480);
    let world = Arc::new(Mutex::new(vec![NativeWorld::from_game(&ctx.device, &ctx.queue, &game)]));
    // Studio's painted sky stands first in the opaque slot
    // (`viewport::level::LevelView::draw`): an invented one, a flat colour.
    let sky = share(FnLayer("sky", |on: &Attached, encoder: &mut wgpu::CommandEncoder, _: &RenderCamera, _: &ViewInputs| {
        drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("test sky"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &on.color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.9, g: 0.1, b: 0.6, a: 1.0 }), store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        }));
        1
    }));
    let with = LevelFrame { camera: camera(), opaque: vec![sky, share(StudioStage(Arc::clone(&world)))], after_lights: Vec::new(), look: look() };
    let without = LevelFrame { camera: camera(), opaque: vec![share(StudioStage(Arc::clone(&world)))], after_lights: Vec::new(), look: look() };
    let a = with.capture(&mut renderer, size, 1);
    let b = without.capture(&mut renderer, size, 2);
    assert!(a.report.stages >= 2, "{:?}", a.report);
    let total = (size.0 * size.1) as usize;
    let by_sky = differing(&a.rgba, &b.rgba);
    assert!(by_sky > total / 10, "the sky stage left the frame as it was: {by_sky} of {total} pixels differ");
}

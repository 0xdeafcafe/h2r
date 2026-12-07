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
//! must give the same picture: an unlit floor, a lightmapped floor under
//! Retail (the retail page) and under Dynamic with our bake bound
//! (`level_world::install_light`, the bundle's arm), and the sky: Studio's
//! painted sky model as the game's sky stage (after the world, `Pass::Sky`,
//! `scenario_edit::render::SkyDraw::stage`) keeps its pixels through
//! Dynamic's sky passes, behind the floor. No retail data: the level, its
//! programs, its bake and its colours are invented here.
//!
//! Not covered yet: an object casting a shadow (Studio's objects are not
//! scene instances; docs/engine/native-render/world/level-world.md,
//! "Rules and limits").

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use frame_types::RenderCamera;
use gfx::GfxContext;
use gfx::external::ExternalAttachments;
use level_frame::{Attached, LevelFrame, LevelLayer, Look, Sun, share};
use native_render::gpu::{GpuWorld, PassStencil};
use native_render::gpu::Image;
use native_render::level_world::{Baked, GameWorld, GameWorldDraw, On};
use native_render::look::{PassLook, Stage};
use native_render::program::{MaterialProgram, ViewInputs};
use native_render::world::{LightmapKey, Owner, PartInput, Placement, SectionInput, WorldBuilder};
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

/// The view's rows place the vertex as the game's programs do: `v0 · c[0..3]`,
/// the divide by w and the window (`c[10]`, `c[11]`), so the floor covers
/// only where it stands ([`native_render::base_look::world_position`]).
fn placing_program() -> Vec<u8> {
    use shaders::vsh::encode::{Operand as O, program};
    program(&native_render::base_look::world_position(O::v(0)))
}

/// An invented floor, 16 units square at z 0, of material 0, on lightmap
/// page `page` when given.
fn floor_world(page: Option<LightmapKey>) -> native_render::world::World {
    let floor = SectionInput {
        positions: vec![[-8.0, -8.0, 0.0], [8.0, -8.0, 0.0], [-8.0, 8.0, 0.0], [8.0, 8.0, 0.0]],
        uvs: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]],
        lightmap_uvs: if page.is_some() { vec![[0.5; 2]; 4] } else { Vec::new() },
        normals: vec![[0.0, 0.0, 1.0]; 4],
        parts: vec![PartInput { material: 0, transparent: false, triangles: vec![[0, 1, 2], [1, 3, 2]] }],
        ..Default::default()
    };
    let mut b = WorldBuilder::new();
    b.add_section(Owner::Cluster(0), &floor, &Placement::IDENTITY, page);
    b.finish()
}

/// The game's world as `GameWorld::read` leaves it: `world` drawn by
/// material 0's `program`, with its `pages`.
fn game_world(world: native_render::world::World, program: MaterialProgram, pages: HashMap<LightmapKey, Image>) -> GameWorld {
    let parts = world.draws.iter().map(|d| (d.owner, d.part)).collect();
    GameWorld {
        world,
        programs: HashMap::from([(0, program)]),
        images: HashMap::new(),
        layered: HashMap::new(),
        pages,
        sky_sun: None,
        refused: BTreeMap::new(),
        parts,
        cutouts: HashMap::new(),
    }
}

/// An invented unlit floor: the default combiners, no texture.
fn invented_world() -> GameWorld {
    let program = native_render::program::compile(&plain_look(), &placing_program()).expect("the invented program compiles");
    game_world(floor_world(None), program, HashMap::new())
}

/// The lightmap page the lit floor samples.
const PAGE: LightmapKey = LightmapKey { page: 0, palette: Some(0) };
/// Its colour: orange, so the page's light is told from the clear.
const PAGE_RGBA: [u8; 4] = [200, 120, 40, 255];

/// An invented lightmapped floor: its pass is the lightmap alone
/// (`t0`, stage 0 the page), compiled as the game's world load compiles a
/// lit pass (`compile_section_lit` under `bundle_scope`: the arm at the
/// lightmap stage, which draws the retail page under Retail and our bake
/// or the no-bake path under Dynamic).
fn lit_world() -> GameWorld {
    use shaders::psh::bits::{REG_T0, TEX_PROJECT2D, texture_modes};
    let shader = shaders::PixelShaderDef {
        // The final combiner's D: t0 alone.
        final_inputs_abcd: u32::from(REG_T0),
        texture_modes: texture_modes([TEX_PROJECT2D, 0, 0, 0]),
        ..Default::default()
    };
    let look = PassLook { textures: [Stage::Lightmap, Stage::Empty, Stage::Empty, Stage::Empty], pixel_shader: shader.to_bytes(), ..plain_look() };
    let state = native_render::pass_state::PassState {
        blend: None,
        blend_constant: wgpu::Color::TRANSPARENT,
        color_writes: wgpu::ColorWrites::ALL,
        depth_write: true,
        depth_compare: wgpu::CompareFunction::LessEqual,
        primitive: wgpu::PrimitiveState::default(),
        alpha_test: None,
        stencil: None,
        depth_offset: None,
    };
    let pass = native_render::look::WorldPass { look, state, texaccum_dimensions: Vec::new(), inherits_cull: false };
    let dims = [Some(native_render::light_gpu::TextureDim::D2), None, None, None];
    let program = {
        let _bundle = native_render::program::bundle_scope();
        native_render::program::compile_section_lit(&pass, &placing_program(), dims, true).expect("the invented lit pass compiles")
    };
    assert!(program.pixel_options.lightmap_arm.is_some(), "the arm stands at the lightmap stage");
    game_world(floor_world(Some(PAGE)), program, HashMap::from([(PAGE, Image::solid(PAGE_RGBA))]))
}

/// An invented bake of the lit floor: one page, one texel of ambient
/// light (`ambient`, linear page units), no sun, no live bounce.
fn invented_bake(ambient: [f32; 3]) -> Baked {
    use level_packs::lightmap_bundle::{Bundle, Level, Manifest, Page, Transfer, rgb9e5_pack};
    let level = Level { ambient: vec![rgb9e5_pack(ambient)], sh: [vec![[0; 4]], vec![[0; 4]], vec![[0; 4]]], suns: Vec::new() };
    let mut manifest = Manifest::new("parity", 0, 0, 0, content_hash::Sha256([7; 32]), "draft", 1, Vec::new());
    manifest.transfer = Some(Transfer::Linear);
    let bundle = Bundle {
        manifest,
        pages: vec![Page { index: 0, width: 1, height: 1, mips: vec![level], shade: None }],
        sh_pages: Vec::new(),
        streams: Vec::new(),
    };
    Baked { bundle: Arc::new(bundle), live: None }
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
        let drawn = draw.encoded(&mut self.gpu, &on, (t.color_format, t.depth_format), t.lighting, view, None).expect("the game's world draws");
        assert!(drawn.dropped.is_empty(), "{:?}", drawn.dropped);
        Some(StageWork::Encoded(drawn.encoded))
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

/// The frame of `game` (uploaded with `bake`) as the game's world stage
/// draws it and as Studio's World view does, under `look`.
fn both(ctx: &GfxContext, renderer: &mut Renderer, game: &GameWorld, bake: Option<&Baked>, look: &Look) -> (Vec<u8>, Vec<u8>) {
    let size = (640, 480);
    let (gpu, refused) = game.upload(&ctx.device, &ctx.queue, bake);
    assert!(!refused.keys().any(|why| why.starts_with("our bake is refused")), "{refused:?}");
    let games = LevelFrame { camera: camera(), opaque: vec![share(GameStage { gpu, parts: game.parts.clone() })], after_lights: Vec::new(), look: look.clone() };
    let studio_world = Arc::new(Mutex::new(vec![NativeWorld::from_game(&ctx.device, &ctx.queue, game, bake)]));
    assert!(studio_world.lock().unwrap()[0].draws_game_world());
    let studios = LevelFrame { camera: camera(), opaque: vec![share(StudioStage(Arc::clone(&studio_world)))], after_lights: Vec::new(), look: look.clone() };
    let a = games.capture(renderer, size, 1);
    let b = studios.capture(renderer, size, 2);
    (a.rgba, b.rgba)
}

/// The pixel at the frame's centre (on the floor).
fn centre(rgba: &[u8]) -> [u8; 4] {
    let at = (240 * 640 + 320) * 4;
    [rgba[at], rgba[at + 1], rgba[at + 2], rgba[at + 3]]
}

#[test]
fn studios_view_draws_the_games_picture_of_the_level() {
    let Ok(ctx) = GfxContext::headless() else { return };
    let mut renderer = Renderer::new(ctx.clone(), (640, 480));
    let (a, b) = both(&ctx, &mut renderer, &invented_world(), None, &look());
    let total = 640 * 480;
    let sky = look().sky.map(|c| (c * 255.0) as u8);
    let drawn = a.chunks_exact(4).filter(|p| p[..3].iter().zip(&sky).any(|(x, y)| x.abs_diff(*y) > 24)).count();
    assert!(drawn > total / 50, "the game's frame drew no floor: {drawn} of {total} pixels leave the clear");
    let off = differing(&a, &b);
    assert!(off <= total / 1000, "Studio's view and the game's frame differ in {off} of {total} pixels");
}

/// A lightmapped floor: under Retail both draw the retail page (orange),
/// and under Dynamic with our bake bound both draw the bundle's light in
/// its place, the same picture each time.
#[test]
fn a_lightmapped_floor_is_the_games_under_retail_and_our_bake() {
    let Ok(ctx) = GfxContext::headless() else { return };
    let mut renderer = Renderer::new(ctx.clone(), (640, 480));
    let total = 640 * 480;
    let game = lit_world();
    let retail = Look { lighting: native_render::Lighting::Retail, ..look() };
    let (a, b) = both(&ctx, &mut renderer, &game, None, &retail);
    let px = centre(&a);
    assert!(px[0] > px[2] + 40, "Retail draws the retail page's orange: {px:?}");
    let off = differing(&a, &b);
    assert!(off <= total / 1000, "Retail: Studio's view and the game's frame differ in {off} of {total} pixels");

    // Our bake: a cold blue ambient, so its light is told from the page's.
    let bake = invented_bake([0.05, 0.1, 0.4]);
    let (a, b) = both(&ctx, &mut renderer, &game, Some(&bake), &look());
    let px = centre(&a);
    assert!(px[2] > px[0], "Dynamic draws our bake, not the retail page: {px:?}");
    let off = differing(&a, &b);
    assert!(off <= total / 1000, "Dynamic with our bake: Studio's view and the game's frame differ in {off} of {total} pixels");
}

/// Studio's painted sky as the game's sky stage
/// (`studio::viewport::level::SkyStage`): `Pass::Sky`, mirrored, drawn by
/// `SkyDraw::stage` where the depth is the far plane.
struct SkyLayer(scenario_edit::render::SkyDraw);

impl LevelLayer for SkyLayer {
    fn name(&self) -> &'static str {
        "sky"
    }

    fn pass(&self) -> Option<native_render::passes::Pass> {
        Some(native_render::passes::Pass::Sky)
    }

    fn mirrors(&self) -> bool {
        true
    }

    fn draw(&mut self, on: &Attached, encoder: &mut wgpu::CommandEncoder, _: &RenderCamera, view: &ViewInputs) -> usize {
        self.0.stage(&on.device, encoder, &on.color, on.color_format, &on.depth, on.depth_format, on.size, view)
    }
}

/// An invented sky model: a red box about the eye (drawn at infinity).
fn red_sky(ctx: &GfxContext) -> scenario_edit::render::Viewport {
    use scenario_edit::scene::{Blend, Image as SceneImage, Look as SceneLook, Mesh, Scene, SceneSky};
    let half = 5.0;
    let mut part = scenario_edit::geometry::WorldPart::default();
    for z in [-half, half] {
        for y in [-half, half] {
            for x in [-half, half] {
                part.positions.push([x, y, z]);
                part.normals.push([0.0, 0.0, 1.0]);
                part.uvs.push([0.5, 0.5]);
            }
        }
    }
    for [a, b, c, d] in [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]] {
        part.tris.push([a, b, c]);
        part.tris.push([a, c, d]);
    }
    let mut mesh = Mesh::default();
    mesh.push_look(&SceneLook::plain(Some(0)), None, Blend::Opaque, &part);
    let scene = Scene {
        textures: vec![SceneImage { width: 1, height: 1, rgba: vec![230, 10, 10, 255] }],
        lifts: vec![1.0],
        sky: Some(SceneSky { name: "parity sky".into(), mesh, clear: [0.0; 3], parts: Vec::new() }),
        ..Scene::default()
    };
    let mut vp = scenario_edit::render::Viewport::new(&ctx.device);
    vp.set_scene(&ctx.device, &ctx.queue, &scene);
    vp
}

/// The owner's report (12-07: no ring or planet in Studio on coagulation):
/// the sky model must survive Lighting Dynamic's frame. Drawn where the
/// game draws it, after the world's layers, the invented red sky holds the
/// frame's top (over the floor's horizon) through the sun, the volumes'
/// sky tint and haze, and the floor still covers it at the centre.
#[test]
fn the_sky_models_pixels_survive_dynamic() {
    let Ok(ctx) = GfxContext::headless() else { return };
    let game = invented_world();
    let mut renderer = Renderer::new(ctx.clone(), (640, 480));
    let size = (640, 480);
    let world = Arc::new(Mutex::new(vec![NativeWorld::from_game(&ctx.device, &ctx.queue, &game, None)]));
    let vp = red_sky(&ctx);
    let sky = vp.sky_draw().expect("the scene's sky model, the Sky layer on");
    // The authored sun: the sky's tint is 1 there, the sky as painted.
    let dynamic = Look { sun: Sun::Own, ..look() };
    assert_eq!(dynamic.lighting, native_render::Lighting::Dynamic);
    let frame = LevelFrame {
        camera: camera(),
        opaque: vec![share(StudioStage(Arc::clone(&world)))],
        after_lights: vec![share(SkyLayer(sky))],
        look: dynamic,
    };
    let a = frame.capture(&mut renderer, size, 1);
    let red = |p: &[u8]| p[0] > 120 && p[0] > p[1].saturating_add(60) && p[0] > p[2].saturating_add(60);
    // The top tenth of the frame looks over the floor's far edge at the sky.
    let top = &a.rgba[..(size.0 * size.1 / 10 * 4) as usize];
    let kept = top.chunks_exact(4).filter(|p| red(p)).count();
    let n = top.len() / 4;
    assert!(kept > n * 9 / 10, "the sky model's red survives Dynamic in {kept} of {n} pixels at the top: {:?}", &top[..4]);
    let px = centre(&a.rgba);
    assert!(!red(&px), "the floor covers the sky: {px:?}");
}

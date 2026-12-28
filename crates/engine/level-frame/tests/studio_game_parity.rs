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
//! Retail (the retail page), under Dynamic with our bake bound
//! (the page's share at the authored daylight, and the cluster light alone;
//! both ignore the baked ambient), and under Dynamic with no bake (the
//! sky's sun, live, with the shadow at two sun angles).
//! The 3D sky's planet draws in Studio's frame and a sun behind it
//! dims the floor. No retail data: the level, its programs, its bake and
//! its colours are invented here.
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

/// The GPU these tests draw on. With no adapter a test says it was skipped
/// (a skip is not a pass) and returns; the acceptance run sets
/// `H2_REQUIRE_GPU` and a missing adapter fails it instead.
fn adapter() -> Option<GfxContext> {
    match GfxContext::headless() {
        Ok(ctx) => Some(ctx),
        Err(why) => {
            assert!(std::env::var_os("H2_REQUIRE_GPU").is_none(), "H2_REQUIRE_GPU is set and there is no GPU adapter: {why:?}");
            eprintln!("SKIPPED (no GPU adapter, not a pass): {why:?}");
            None
        }
    }
}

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
        clusters: native_render::level_world::clusters::open(&world, [0.0; 3]),
        volume: None,
        world,
        programs: HashMap::from([(0, program)]),
        images: HashMap::new(),
        layered: HashMap::new(),
        pages,
        sky_sun: None,
        refused: BTreeMap::new(),
        parts,
        cutouts: HashMap::new(),
        layer3_cutouts: HashMap::new(),
        shader_names: HashMap::new(),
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
/// light (`ambient`, linear page units), no sun.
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
    Baked { bundle: Arc::new(bundle), path: None }
}

/// The world as the game's world stage records it: the shared draw on the
/// graph's attachments, under the graph's Lighting.
struct GameStage {
    gpu: GpuWorld,
    parts: Vec<(Owner, u32)>,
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
        let draw = GameWorldDraw { parts: &self.parts, camera, stencil, time: None, casters: (0, &[]) };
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

/// The renderer's looks (`sun_live`, the sky choice and its bodies) are
/// the process's: one test draws at a time.
fn one_look() -> std::sync::MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The box the pixels that differ lie in, and the furthest one is off.
fn whereabouts(a: &[u8], b: &[u8]) -> String {
    let (mut from, mut to, mut most) = ([usize::MAX; 2], [0; 2], 0);
    for (n, (a, b)) in a.chunks_exact(4).zip(b.chunks_exact(4)).enumerate() {
        let off = (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0);
        if off > SOFT_EDGE {
            let at = [n % 640, n / 640];
            from = [from[0].min(at[0]), from[1].min(at[1])];
            to = [to[0].max(at[0]), to[1].max(at[1])];
            most = most.max(off);
        }
    }
    format!("from {from:?} to {to:?}, by {most} at most")
}

fn differing(a: &[u8], b: &[u8]) -> usize {
    differing_by(a, b, 6)
}

/// How many pixels differ by more than `most` of 255.
fn differing_by(a: &[u8], b: &[u8], most: u8) -> usize {
    a.chunks_exact(4).zip(b.chunks_exact(4)).filter(|(x, y)| x.iter().zip(*y).any(|(p, q)| p.abs_diff(*q) > most)).count()
}

/// What the soft edge of a cascade's shadow may differ by. Each view draws
/// a shadow map of its own, and the edges come out a little apart: by 4 of
/// 255 at most on an M1 Max, by 7 on the virtual GPU of GitHub's Macs. A
/// shadow that is missing or moved is far over it.
const SOFT_EDGE: u8 = 10;

fn look() -> Look {
    Look { sun: Sun::Hour(15.0), ..Look::noon() }
}

/// The frame of `game` (uploaded with `bake`) as the game's world stage
/// draws it and as Studio's World view does, under `look`.
fn both(ctx: &GfxContext, renderer: &mut Renderer, game: &GameWorld, bake: Option<&Baked>, look: &Look) -> (Vec<u8>, Vec<u8>) {
    let size = (640, 480);
    let (gpu, refused) = game.upload(&ctx.device, &ctx.queue, bake);
    assert!(!refused.keys().any(|why| why.starts_with("our bake is refused")), "{refused:?}");
    let games = LevelFrame { camera: camera(), opaque: vec![share(GameStage { gpu, parts: game.parts.clone() })], after_lights: Vec::new(), scene: Vec::new(), look: look.clone() };
    let studio_world = Arc::new(Mutex::new(vec![NativeWorld::from_game(&ctx.device, &ctx.queue, game, bake)]));
    assert!(studio_world.lock().unwrap()[0].draws_game_world());
    let studios = LevelFrame { camera: camera(), opaque: vec![share(StudioStage(Arc::clone(&studio_world)))], after_lights: Vec::new(), scene: Vec::new(), look: look.clone() };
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
    let _one = one_look();
    let Some(ctx) = adapter() else { return };
    let mut renderer = Renderer::new(ctx.clone(), (640, 480));
    let (a, b) = both(&ctx, &mut renderer, &invented_world(), None, &look());
    let total = 640 * 480;
    let sky = look().sky.map(|c| (c * 255.0) as u8);
    let drawn = a.chunks_exact(4).filter(|p| p[..3].iter().zip(&sky).any(|(x, y)| x.abs_diff(*y) > 24)).count();
    assert!(drawn > total / 50, "the game's frame drew no floor: {drawn} of {total} pixels leave the clear");
    let off = differing(&a, &b);
    assert!(off <= total / 1000, "Studio's view and the game's frame differ in {off} of {total} pixels");
}

/// `dynamic.detail` (the page's share of Dynamic at the authored daylight,
/// docs/engine/native-render/lighting/dynamic-cluster-light.md) at `share`
/// while held, back to its default when dropped, a failed assert included.
struct Detail;

impl Detail {
    fn at(share: f32) -> Self {
        native_render::cluster_light::dials::set_detail(share);
        Self
    }
}

impl Drop for Detail {
    fn drop(&mut self) {
        native_render::cluster_light::dials::set_detail(native_render::cluster_light::dials::DETAIL);
    }
}

/// A lightmapped floor: under Retail both draw the retail page (orange).
/// Under Dynamic with a custom bake bound, both keep the map's page as its
/// share at the authored daylight (`dynamic.detail`), and with that share
/// at 0 both draw the sky and cluster light alone. Changing the baked
/// ambient cannot tint either.
#[test]
fn a_lightmapped_floor_is_the_games_under_retail_and_our_bake() {
    let _one = one_look();
    let Some(ctx) = adapter() else { return };
    let mut renderer = Renderer::new(ctx.clone(), (640, 480));
    let total = 640 * 480;
    let game = lit_world();
    let retail = Look { lighting: native_render::Lighting::Retail, ..look() };
    let (a, b) = both(&ctx, &mut renderer, &game, None, &retail);
    let px = centre(&a);
    assert!(px[0] > px[2] + 40, "Retail draws the retail page's orange: {px:?}");
    let off = differing(&a, &b);
    assert!(off <= total / 1000, "Retail: Studio's view and the game's frame differ in {off} of {total} pixels");

    // Opposite baked colours must produce the same Dynamic light, with the
    // page's share (the default) and without it (the cluster light alone).
    let bake = invented_bake([0.05, 0.1, 0.4]);
    let warm = invented_bake([0.8, 0.1, 0.01]);
    for (share, which) in [(native_render::cluster_light::dials::DETAIL, "the page's share"), (0.0, "cluster light alone")] {
        let _detail = Detail::at(share);
        let (a, b) = both(&ctx, &mut renderer, &game, Some(&bake), &look());
        let px = centre(&a);
        if share > 0.0 {
            assert!(px[0] > px[2] + 40, "Dynamic at the authored daylight keeps the retail page's orange: {px:?}");
        } else {
            assert!(px[2] > px[0] && px[2] > 20, "Dynamic's cluster light alone draws the blue open sky: {px:?}");
        }
        let (warm_a, warm_b) = both(&ctx, &mut renderer, &game, Some(&warm), &look());
        assert_eq!(centre(&warm_a), px, "{which}: the game ignores the baked ambient");
        assert_eq!(centre(&warm_b), centre(&b), "{which}: Studio ignores the baked ambient");
        let off = differing(&a, &b);
        assert!(off <= total / 1000, "Dynamic with our bake, {which}: Studio's view and the game's frame differ in {off} of {total} pixels");
    }
}

/// A 16 unit floor at z 0 and a 4 unit roof at z 4 over the origin, both
/// of the lit floor's material on its page, as two clusters. The camera's
/// ray to the origin passes the roof's height at y -8, so the frame's
/// centre sees the floor under the roof.
fn roofed_world(sun: native_render::nobake::AuthoredSun) -> GameWorld {
    let square = |half: f32, z: f32| SectionInput {
        positions: vec![[-half, -half, z], [half, -half, z], [-half, half, z], [half, half, z]],
        uvs: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]],
        lightmap_uvs: vec![[0.5; 2]; 4],
        normals: vec![[0.0, 0.0, 1.0]; 4],
        parts: vec![PartInput { material: 0, transparent: false, triangles: vec![[0, 1, 2], [1, 3, 2]] }],
        ..Default::default()
    };
    let mut b = WorldBuilder::new();
    b.add_section(Owner::Cluster(0), &square(8.0, 0.0), &Placement::IDENTITY, Some(PAGE));
    b.add_section(Owner::Cluster(1), &square(2.0, 4.0), &Placement::IDENTITY, Some(PAGE));
    let mut game = lit_world();
    game.world = b.finish();
    game.clusters = native_render::level_world::clusters::open(&game.world, [0.0; 3]);
    game.parts = game.world.draws.iter().map(|d| (d.owner, d.part)).collect();
    game.sky_sun = Some(sun);
    game
}

/// The luminance of the frame's centre.
fn centre_light(rgba: &[u8]) -> u32 {
    let [r, g, b, _] = centre(rgba);
    (u32::from(r) * 3 + u32::from(g) * 6 + u32::from(b)) / 10
}

/// Dynamic with no bake of ours (the no-bake path: the sky's own sun,
/// live): the world stage's sun frame writes the block its programs read
/// and draws the cascades, so the roof shadows the floor under a high sun
/// and not under a low one from the side, and Studio's view draws the
/// game's picture at both. Pins the sun frame's writes in
/// `GameWorldDraw::encoded`: without them the block stays as made, with
/// no sun, no shadow and one picture at every hour. Drawn with the page's
/// share (`dynamic.detail`) at 0: at the authored sun the page carries the
/// static world's shade and the cascades subtract only moving casters'
/// (dynamic-cluster-light.md), and this floor's invented page is one
/// colour, so the roof's shade is the live light's alone.
#[test]
fn dynamic_follows_the_sun_with_the_cascades_shadow() {
    let _one = one_look();
    let _detail = Detail::at(0.0);
    let Some(ctx) = adapter() else { return };
    let mut renderer = Renderer::new(ctx.clone(), (640, 480));
    let total = 640 * 480;
    let sun = native_render::nobake::AuthoredSun::new([0.0, 0.0, 1.0], Some([1.0, 0.95, 0.8])).unwrap();
    let game = roofed_world(sun);
    let mut at = |angles: [f32; 2]| {
        let look = Look { sun: Sun::Angles(angles), tag_sun: Some(sun.to_sun), ..look() };
        // The second frame: the first notes the cascades live for the walks after.
        let _ = both(&ctx, &mut renderer, &game, None, &look);
        both(&ctx, &mut renderer, &game, None, &look)
    };
    let (high_game, high) = at([0.0, 89.0]);
    let (low_game, low) = at([0.0, 30.0]);
    for (a, b, which) in [(&high_game, &high, "high"), (&low_game, &low, "low")] {
        let off = differing_by(a, b, SOFT_EDGE);
        assert!(off <= total / 1000, "{which} sun: Studio's view and the game's frame differ in {off} of {total} pixels, {}", whereabouts(a, b));
    }
    let (shadowed, lit) = (centre_light(&high), centre_light(&low));
    assert!(lit > shadowed + 20, "the roof shadows the floor's centre under the high sun only: {shadowed} under it, {lit} beside it");
    assert!(differing(&high, &low) > total / 50, "moving the sun moves the light");
}

/// Studio's view of `game` (uploaded with no bake) from `camera` in `look`,
/// the second frame drawn (the first notes the cascades live).
fn studio_at(ctx: &GfxContext, renderer: &mut Renderer, game: &GameWorld, camera: RenderCamera, look: &Look) -> Vec<u8> {
    let world = Arc::new(Mutex::new(vec![NativeWorld::from_game(&ctx.device, &ctx.queue, game, None)]));
    let frame = LevelFrame { camera, opaque: vec![share(StudioStage(world))], after_lights: Vec::new(), scene: Vec::new(), look: look.clone() };
    let _ = frame.capture(renderer, (640, 480), 1);
    frame.capture(renderer, (640, 480), 2).rgba
}

/// A painted planet's part for the 3D sky: a card at `dir` holding a solid
/// grey disc `degrees` in angular radius, offered under `shader` (the
/// source a body names, `sky3d::Body::source`), as the sky's load offers a
/// part read from the level's own sky.
fn offer_painted_planet(shader: &str, dir: [f32; 3], degrees: f32) {
    let [u, v] = native_render::sky_bodies::sphere_frame(dir);
    // The disc fills 0.8 of the card's half-extent.
    let half = degrees.to_radians().tan() / 0.8;
    let at = |s: f32, t: f32| -> [f32; 3] { std::array::from_fn(|k| 5.0 * (dir[k] + u[k] * s * half + v[k] * t * half)) };
    let quad = [(at(-1.0, -1.0), [0.0, 0.0]), (at(1.0, -1.0), [1.0, 0.0]), (at(1.0, 1.0), [1.0, 1.0]), (at(-1.0, 1.0), [0.0, 1.0])];
    let corners = [quad[0], quad[1], quad[2], quad[0], quad[2], quad[3]];
    let edge = 64u32;
    let mut rgba = vec![0u8; (edge * edge * 4) as usize];
    for y in 0..edge {
        for x in 0..edge {
            let (s, t) = ((x as f32 + 0.5) / edge as f32 - 0.5, (y as f32 + 0.5) / edge as f32 - 0.5);
            if s * s + t * t <= 0.4 * 0.4 {
                rgba[((y * edge + x) * 4) as usize..][..4].copy_from_slice(&[200, 200, 200, 255]);
            }
        }
    }
    let picture = native_render::sky_paint::Picture { corners: &corners, rgba: &rgba, width: edge, height: edge };
    let part = native_render::sky_paint::part(shader, &picture, native_render::sky_paint::Look::default()).expect("a planet's part");
    native_render::sky_paint::offer(shader, part);
}

/// The 3D sky (`env.sky {choice: "3d"}`) in Studio's view is the game's,
/// from the same process state (`day_cycle::set_sky_3d`,
/// `sky_bodies::set_bodies`, which Studio's `app::sky3d::put` sets): the
/// frame graph's volumes pass draws a painted planet where the sky was, and
/// a sun behind it lights the level less (`sky_bodies::eclipse` in the live
/// light's weight, which the world stage's sun block carries). The bodies
/// cut the sun only while a clock turns them, so the search and the render
/// share the clock (`Sun::Hour`).
#[test]
fn the_3d_sky_draws_its_planet_and_the_planet_hides_the_sun() {
    use sky_light::sky3d::{Body, BodyKind};
    const SOURCE: &str = r"skies\test\shaders\test_planet";
    let _one = one_look();
    let Some(ctx) = adapter() else { return };
    let mut renderer = Renderer::new(ctx.clone(), (640, 480));
    let total = 640 * 480;
    // A tag sun 40 degrees up toward +x: the roof's shadow (offset
    // 4 / tan(pitch), past the roof's 2) misses the floor's centre.
    let (c, s) = (40f32.to_radians().cos(), 40f32.to_radians().sin());
    let sun = native_render::nobake::AuthoredSun::new([c, 0.0, s], Some([1.0, 0.95, 0.8])).unwrap();
    let game = roofed_world(sun);
    let world = native_render::day_cycle::world();
    // The hour the world has its sun 20 to 50 degrees up, and where it stands.
    let up = |h: f32| native_render::sky_bodies::sun_at(&world, sun.to_sun, h).0;
    let found = (0..96).map(|i| i as f32 * 0.25).map(|h| (h, up(h))).find(|(_, d)| (0.34..0.77).contains(&d[2]));
    let (hour, dir) = found.expect("the world has its sun 20 to 50 degrees up some hour");
    let mut planet = Body::of(BodyKind::Planet);
    planet.yaw = dir[1].atan2(dir[0]).to_degrees();
    planet.pitch = dir[2].asin().to_degrees();
    planet.size = 20.0;
    planet.source = Some(SOURCE.to_owned());
    // The painted part the planet wears, at the same place.
    offer_painted_planet(SOURCE, dir, planet.size);
    native_render::sky_bodies::set_bodies(&[planet]);
    native_render::day_cycle::set_sky_3d(true);
    let done = || {
        native_render::day_cycle::set_sky_3d(false);
        native_render::sky_bodies::set_bodies(&[]);
    };
    // The same clock for the search and the frame: the sun at `hour` is
    // behind the planet, and a clock six hours on has left it.
    let behind = native_render::sky_bodies::eclipse(dir, 1.0, Some(hour), 0.0);
    let clear_later = native_render::sky_bodies::eclipse(up(hour + 6.0), 1.0, Some(hour + 6.0), 0.0);
    // (A world whose sun does not move has no later hour to leave it.)
    let later = up(hour + 6.0);
    let moves = (0..3).map(|k| later[k] * dir[k]).sum::<f32>() < 0.99;
    if behind >= 0.1 || (moves && clear_later < 0.9) {
        done();
        panic!("at {hour} h the planet should hide the sun ({behind}) and six hours on not ({clear_later})");
    }
    let look = Look { sun: Sun::Hour(hour), tag_sun: Some(sun.to_sun), ..look() };
    let floor = camera();
    let at_sky = level_frame::camera([0.0, 0.0, 1.0], dir, [0.0, 0.0, 1.0], 1.0);
    let on = (studio_at(&ctx, &mut renderer, &game, floor, &look), studio_at(&ctx, &mut renderer, &game, at_sky, &look));
    native_render::day_cycle::set_sky_3d(false);
    let off = (studio_at(&ctx, &mut renderer, &game, floor, &look), studio_at(&ctx, &mut renderer, &game, at_sky, &look));
    done();
    let drawn = differing(&on.1, &off.1);
    assert!(drawn > total / 20, "the planet draws over the sky: {drawn} of {total} pixels change");
    let (hidden, clear) = (centre_light(&on.0), centre_light(&off.0));
    assert!(clear > hidden + 10, "the sun behind the planet at {hour} h lights the floor less: {hidden} with the 3D sky, {clear} without");
}

/// A sun placed by hand has no clock: the bodies leave its light whole,
/// whatever stands in front of it; under a clock the same sun is hidden.
#[test]
fn a_hand_placed_sun_is_not_eclipsed() {
    use sky_light::sky3d::{Body, BodyKind};
    let _one = one_look();
    let mut planet = Body::of(BodyKind::Planet);
    planet.yaw = 0.0;
    planet.pitch = 30.0;
    planet.size = 20.0;
    native_render::sky_bodies::set_bodies(&[planet]);
    native_render::day_cycle::set_sky_3d(true);
    let d = native_render::sun_live::sun_direction(0.0, 30f32.to_radians());
    let by_hand = native_render::sky_bodies::eclipse(d, 1.0, None, 0.0);
    let by_clock = native_render::sky_bodies::eclipse(d, 1.0, Some(12.0), 0.0);
    native_render::day_cycle::set_sky_3d(false);
    native_render::sky_bodies::set_bodies(&[]);
    assert_eq!(by_hand, 1.0, "no clock, no eclipse");
    assert!(by_clock < 0.1, "the same sun under a clock is behind the planet: {by_clock}");
}

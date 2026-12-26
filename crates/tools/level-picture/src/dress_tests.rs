use frame_types::{D24_SCALE, transform, w_depth};
use wgpu::naga;

use super::*;

fn camera() -> RenderCamera {
    RenderCamera {
        position: [10.0, -20.0, 5.0],
        forward: [0.6, 0.0, -0.8],
        up: [0.8, 0.0, 0.6],
        fov: 1.0,
        projection_xy: None,
        viewport: [0, 0, 480, 640],
        near: 0.05,
        far: 4000.0,
    }
}

fn pool() -> Pool {
    Pool {
        colour: [0.1, 0.2, 0.3],
        clarity: 2.0,
        ripples: 0.5,
        shine: 0.02,
        corners: vec![[0.0, 0.0, 1.0, 2.0, 0.0], [1.0, 0.0, 1.0, 2.0, 0.5], [0.0, 1.0, 1.0, 2.0, 1.0]],
        triangles: vec![[0, 1, 2]],
    }
}

#[test]
fn the_shader_is_one_the_gpu_takes() {
    let source = include_str!("dress.wgsl");
    let module = naga::front::wgsl::parse_str(source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
    let block = module.global_variables.iter().find(|(_, v)| v.name.as_deref() == Some("view")).unwrap().1;
    let mut layouter = naga::proc::Layouter::default();
    layouter.update(module.to_ctx()).unwrap();
    assert_eq!(layouter[block.ty].size as usize, UNIFORM * 4, "the shader's view and the bytes given for it");
}

/// Where the full-screen passes think a pixel looks is where the camera
/// draws what is there.
#[test]
fn a_ray_of_the_view_meets_what_is_drawn_there() {
    let camera = camera();
    let u = uniform(&Dressing::default(), true, &camera);
    let row = |n: usize| -> [f32; 3] { std::array::from_fn(|i| u[16 + 4 * n + i]) };
    let (middle, right, top) = (row(1), row(2), row(3));
    for ndc in [[0.0f32, 0.0], [1.0, 1.0], [-0.7, 0.3]] {
        let way: [f32; 3] = std::array::from_fn(|i| middle[i] + ndc[0] * right[i] + ndc[1] * top[i]);
        let at: [f32; 3] = std::array::from_fn(|i| camera.position[i] + 50.0 * way[i]);
        let clip = transform(&camera.view_projection(), [at[0], at[1], at[2], 1.0]);
        assert!((clip[3] - 50.0).abs() < 1e-2, "{ndc:?}: view depth {}", clip[3]);
        assert!((clip[0] / clip[3] - ndc[0]).abs() < 1e-3 && (clip[1] / clip[3] - ndc[1]).abs() < 1e-3, "{ndc:?}");
    }
}

/// The depth the water writes is the one the world's programs write
/// (`dress.wgsl`, `fs_water`).
#[test]
fn the_water_s_depth_is_the_world_s() {
    let u = uniform(&Dressing::default(), true, &camera());
    let (far, scale) = (u[19], u[32]);
    assert_eq!((far, scale), (4000.0, D24_SCALE));
    for w in [0.05f32, 12.0, 900.0, 3999.0] {
        let ours = ((w * scale / far).floor() / scale).clamp(0.0, 1.0);
        assert!((ours - w_depth(w, far, D24_SCALE)).abs() <= 2.0 / D24_SCALE, "{w}");
    }
}

#[test]
fn a_fog_that_is_not_shown_hides_nothing() {
    let fog = Haze { colour: [0.5; 3], starts: 10.0, full: 90.0, thickest: 0.7 };
    let dressing = Dressing { fog: Some(fog), ..Default::default() };
    assert_eq!(uniform(&dressing, true, &camera())[36..42], [0.5, 0.5, 0.5, 0.7, 10.0, 90.0]);
    assert_eq!(uniform(&dressing, false, &camera())[39], 0.0);
}

#[test]
fn the_pools_are_one_mesh_with_each_its_own_look() {
    let (corners, indices) = water(&[pool(), Pool { clarity: 9.0, ..pool() }]);
    assert_eq!((corners.len(), indices.as_slice()), (6 * CORNER, &[0, 1, 2, 3, 4, 5][..]));
    assert_eq!((corners[8], corners[3 * CORNER + 8]), (2.0, 9.0));
}

#[test]
fn what_cannot_be_drawn_is_refused() {
    let sky = |width, height, bytes| Dressing {
        sky: Some(Dome { width, height, rgba: vec![0; bytes] }),
        ..Default::default()
    };
    assert!(sky(4, 2, 32).check().is_ok());
    assert!(sky(4, 4, 64).check().is_err() && sky(4, 2, 31).check().is_err() && sky(0, 0, 0).check().is_err());
    let wet = |pool| Dressing { water: vec![pool], ..Default::default() };
    assert!(wet(pool()).check().is_ok());
    assert!(wet(Pool { triangles: vec![[0, 1, 3]], ..pool() }).check().is_err());
    assert!(wet(Pool { clarity: 0.0, ..pool() }).check().is_err());
    assert!(wet(Pool { corners: vec![[f32::NAN; 5]; 3], ..pool() }).check().is_err());
    let foggy = |fog| Dressing { fog: Some(fog), ..Default::default() };
    assert!(foggy(Haze::CLEAR).check().is_ok());
    assert!(foggy(Haze { full: 0.0, ..Haze::CLEAR }).check().is_err());
}

/// One frame with nothing in it but what the map wears: the sky above the
/// horizon, the water below it.
#[test]
fn a_map_wears_its_sky_and_its_water() {
    use level_frame::{FnLayer, LevelFrame, Look, share};
    let Ok(ctx) = gfx::GfxContext::headless() else { return eprintln!("SKIPPED (no GPU adapter, not a pass)") };
    let read = ctx.clone();
    // Red to the north, blue to the south.
    let rgba = |x: u32| if (2..6).contains(&x) { [255, 0, 0, 255] } else { [0, 0, 255, 255] };
    let sky = Dome { width: 8, height: 4, rgba: (0..4).flat_map(|_| (0..8).flat_map(rgba)).collect() };
    let far = 300.0;
    let lake = Pool {
        colour: [0.0, 0.5, 0.0],
        clarity: 0.1,
        ripples: 0.0,
        shine: 0.0,
        corners: vec![
            [-far, -far, 0.0, 9.0, 0.0],
            [far, -far, 0.0, 9.0, 0.0],
            [far, far, 0.0, 9.0, 0.0],
            [-far, far, 0.0, 9.0, 0.0],
        ],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
    };
    let mut renderer = native_render::Renderer::new(ctx, (640, 480));
    let mut draw = |forward: f32, dressing: Dressing| {
        let mut stage = DressStage::default();
        stage.wear(&Arc::new(dressing), true, true);
        let camera =
            RenderCamera { position: [0.0, 0.0, 10.0], forward: [forward, 0.0, 0.0], up: [0.0, 0.0, 1.0], ..camera() };
        let nothing =
            share(FnLayer("nothing", |_: &Attached, _: &mut wgpu::CommandEncoder, _: &RenderCamera, _: &ViewInputs| 0));
        let look = Look { lighting: native_render::Lighting::Retail, sky: [0.0; 4], ..Look::noon() };
        let frame =
            LevelFrame { camera, opaque: vec![nothing], after_lights: vec![share(stage)], scene: Vec::new(), look };
        let frame = frame.draw(&mut renderer, (64, 48), 1);
        let pixels = gfx::readback::read_texture(&read, &frame.colour, wgpu::TextureAspect::All, 4, frame.size);
        move |x: usize, y: usize| [0, 1, 2].map(|i| pixels[(y * 64 + x) * 4 + i])
    };
    let most = |p: [u8; 3]| (0..3).max_by_key(|&i| p[i]).unwrap();
    let both = Dressing { sky: Some(sky), fog: None, water: vec![lake.clone()] };
    let north = draw(1.0, both.clone());
    assert_eq!((most(north(32, 4)), most(north(32, 46))), (0, 1), "{:?} {:?}", north(32, 4), north(32, 46));
    let south = draw(-1.0, both);
    assert_eq!((most(south(32, 4)), most(south(32, 46))), (2, 1), "{:?} {:?}", south(32, 4), south(32, 46));
    let fog = Haze { colour: [1.0, 0.0, 0.0], starts: 0.0, full: 5.0, thickest: 1.0 };
    let hidden = draw(1.0, Dressing { sky: None, fog: Some(fog), water: vec![lake] });
    assert_eq!(most(hidden(32, 46)), 0, "{:?}", hidden(32, 46));
}

use sky_edit::mist::{Plan, STEPS};
use sky_edit::{Area, Beyond, Fog, Low, Plane, Shape, Sky, Tint, Veil, Volume};
use wgpu::naga;

use super::*;
use crate::dress::{DressStage, Dressing, Pool};

#[test]
fn the_shader_is_one_the_gpu_takes() {
    let source = include_str!("mist.wgsl");
    let module = naga::front::wgsl::parse_str(source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
    let block = module.global_variables.iter().find(|(_, v)| v.name.as_deref() == Some("view")).unwrap().1;
    let mut layouter = naga::proc::Layouter::default();
    layouter.update(module.to_ctx()).unwrap();
    assert_eq!(layouter[block.ty].size as usize, UNIFORM * 4, "the shader's view and the floats given for it");
    for (name, value) in [("PARTS", PARTS), ("MISTS", MAX_MISTS), ("HEIGHTS", HEIGHTS), ("STEPS", STEPS)] {
        assert!(source.contains(&format!("const {name}: u32 = {value}u;")), "{name}");
    }
}

fn camera(position: [f32; 3], forward: [f32; 3], up: [f32; 3]) -> RenderCamera {
    RenderCamera {
        position,
        forward,
        up,
        fov: 1.0,
        projection_xy: None,
        viewport: [0, 0, 480, 640],
        near: 0.05,
        far: 4000.0,
    }
}

/// Fog with every part of its own, one area inside another.
fn sky() -> Sky {
    let mut sky = Sky::default();
    let fog = Fog { colour: Tint::Own([0.6, 0.2, 0.1].into()), ..Fog::everywhere("near", 5.0, 90.0, 0.7) };
    let inside = Area::Inside(Volume {
        shape: Shape::Rectangle { at: [0.0; 2], size: [80.0; 2], turn: 20.0 },
        floor: -5.0,
        ceiling: 60.0,
    });
    let heights = [(-5.0, [0.0, 0.3, 0.8, 0.9]), (4.0, [0.9, 0.9, 0.1, 0.2])];
    let whole = Fog {
        colour: Tint::Own([0.1, 0.3, 0.6].into()),
        beyond: Some(Beyond {
            colour: Tint::Own([0.8, 0.8, 0.7].into()),
            starts: 60.0.into(),
            full: 200.0.into(),
            thickest: 0.8.into(),
        }),
        low: Some(Low { base: 1.0, fall: 12.0 }),
        heights: Some(heights_of(&heights)),
        ..Fog::everywhere("whole", 0.0, 120.0, 0.5)
    };
    sky.fog = vec![Fog { area: inside, soft: 30.0, ..fog }, whole];
    sky
}

/// It with four mists: one torn and blown, one round and even, one thin in its
/// middle, and the level's own.
fn veils() -> Veils {
    let veil = |at: [f32; 2], size: [f32; 2], turn: f32, [floor, ceiling]: [f32; 2]| Veil {
        at,
        size,
        turn: [turn.to_radians().cos(), turn.to_radians().sin()],
        floor,
        ceiling,
        top: 0.6,
        most: 1.0,
        ..Plane { sight: 18.0, ..Plane::over(0.0) }.veil()
    };
    let out = |share: [f32; 2]| 2.0 * (share[0] - 0.5).hypot(share[1] - 0.5);
    let torn = Veil {
        torn: 0.8,
        repeats: [36.0, 13.5],
        begins: [0.2, 0.6, 0.4],
        blown: [0.7, 1.9],
        colour: [0.2, 0.7, 0.3],
        ..veil([12.0, -8.0], [30.0, 40.0], -15.0, [0.0, 6.0])
    };
    let round = Plan::of(|s| 4.0 * (1.0 - out(s)).max(0.0));
    let round = Veil { colour: [0.9; 3], plan: round, ..veil([40.0, 5.0], [50.0, 24.0], 35.0, [-1.0, 4.0]) };
    let thin = Veil { plan: Plan::of(out), ..veil([55.0, 30.0], [70.0, 60.0], 0.0, [0.0, 9.0]) };
    let whole = Plane { colour: [0.1, 0.4, 0.05], sight: 30.0, ..Plane::over(-1.0) }.veil();
    let mut veils = sky().at(9.0, 0.0, None).expect("a sky").veils();
    veils.mists = vec![torn, round, thin, whole];
    veils
}

fn heights_of(stops: &[(f64, [f32; 4])]) -> key_curves::Keyed<[f32; 4]> {
    let keys = stops.iter().map(|(at, value)| key_curves::Key::new(*at, *value));
    key_curves::Keyed::Curve(key_curves::Curve::new(keys.collect()).unwrap())
}

/// The picture's fog and mist are those the document's own sums give, for an
/// eye outside the mists and for one in them.
#[test]
fn a_pixel_has_what_the_sums_say() {
    use level_frame::{FnLayer, LevelFrame, Look, share};
    let Ok(ctx) = gfx::GfxContext::headless() else { return eprintln!("SKIPPED (no GPU adapter, not a pass)") };
    let read = ctx.clone();
    let mut renderer = native_render::Renderer::new(ctx, (640, 480));
    // Something flat to see: its depth is what the air goes by.
    let far = 1500.0;
    let floor = Pool {
        colour: [0.2, 0.2, 0.2],
        light: Vec::new(),
        clarity: 0.01,
        ripples: 0.0,
        shine: 0.0,
        waves: [0.0; 2],
        shore: [0.0; 2],
        corners: [[-far, -far], [far, -far], [far, far], [-far, far]].map(|[x, y]| [x, y, 0.0, 9.0, 0.0]).to_vec(),
        triangles: vec![[0, 1, 2], [0, 2, 3]],
    };
    let floor = Arc::new(Dressing { sky: None, water: vec![floor], ..Dressing::default() });
    let size = (64usize, 48usize);
    let mut draw = |camera: RenderCamera, veils: &Arc<Veils>, seconds: f32| {
        let mut stage = DressStage::default();
        stage.wear(&floor, true);
        let mut air = AirLayer::default();
        air.wear(veils, seconds);
        let nothing = share(FnLayer(
            "nothing",
            |_: &level_frame::Attached, _: &mut wgpu::CommandEncoder, _: &RenderCamera, _: &ViewInputs| 0,
        ));
        let look = Look { lighting: native_render::Lighting::Retail, sky: [0.0; 4], ..Look::noon() };
        let frame = LevelFrame {
            camera,
            opaque: vec![nothing],
            after_lights: vec![share(stage)],
            scene: vec![Arc::new(Mutex::new(air))],
            look,
        };
        let frame = frame.draw(&mut renderer, (size.0 as u32, size.1 as u32), 1);
        gfx::readback::read_texture(&read, &frame.colour, wgpu::TextureAspect::All, 4, frame.size)
    };
    let veils = Arc::new(veils());
    let clear = Arc::new(Veils::default());
    let (down, seconds) = (0.6f32, 7.0);
    for eye in [[-30.0, -4.0, 14.0], [14.0, -6.0, 3.0]] {
        let forward = [down.cos(), 0.0, -down.sin()];
        let camera = camera(eye, forward, [down.sin(), 0.0, down.cos()]);
        let (bare, shown) = (draw(camera, &clear, 0.0), draw(camera, &veils, seconds));
        let fitted = level_frame::fit_aspect(camera, size.0 as f32 / size.1 as f32);
        let [middle, right, top] = rays(&fitted);
        let (mut looked, mut most) = (0, 0.0f32);
        for (x, y) in (0..size.1).step_by(3).flat_map(|y| (0..size.0).step_by(5).map(move |x| (x, y))) {
            let ndc = [(x as f32 + 0.5) / size.0 as f32 * 2.0 - 1.0, 1.0 - (y as f32 + 0.5) / size.1 as f32 * 2.0];
            let way: [f32; 3] = std::array::from_fn(|a| middle[a] + ndc[0] * right[a] + ndc[1] * top[a]);
            let to = way.map(|v| v * eye[2] / -way[2]);
            if way[2] > -0.02 {
                continue;
            }
            let (colour, hides) = veils.between(eye, [eye[0] + to[0], eye[1] + to[1], 0.0], seconds);
            let at = (y * size.0 + x) * 4;
            for (c, linear) in colour.into_iter().enumerate() {
                let [before, after] = [&bare, &shown].map(|p| f32::from(p[at + c]) / 255.0);
                let want = before * (1.0 - hides) + linear.clamp(0.0, 1.0).powf(1.0 / 2.2) * hides;
                assert!((after - want).abs() < 0.03, "{eye:?} pixel {x},{y} colour {c}: {after}, not {want}");
            }
            (looked, most) = (looked + 1, most.max(hides));
        }
        assert!(looked > 100 && most > 0.5, "{looked} pixels, {most} hidden at the most");
    }
}

#[test]
fn a_part_no_eye_is_in_is_left_out() {
    let veils = veils();
    let count = |at: [f32; 3]| uniform(&veils, 0.0, &camera(at, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]))[16];
    assert_eq!((count([0.0, 0.0, 10.0]), count([500.0, 0.0, 10.0])), (1.0, 1.0));
    assert_eq!(count([42.0, 14.0, 10.0]), 2.0, "in the soft edge of one, both are seen");
    assert_eq!(uniform(&veils, 0.0, &camera([0.0; 3], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0])).len(), UNIFORM);
}

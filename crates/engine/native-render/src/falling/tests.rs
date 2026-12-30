use super::*;
use crate::lighting::Lighting;

fn camera(at: [f32; 3]) -> RenderCamera {
    RenderCamera {
        position: at,
        forward: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        fov: 1.2,
        projection_xy: None,
        viewport: [0, 0, 480, 640],
        near: 0.1,
        far: 2000.0,
    }
}

fn rain(amount: f32) -> Weather {
    let rain = Fall { amount, speed: 3.0, size: 0.12, taken: 0.35 };
    Weather { rain, wind: Wind { blows: [1.0, 0.0], gusts: 0.3 }, ..Weather::default() }
}

fn seen(camera: &RenderCamera, struck: Struck) -> Seen<'_> {
    Seen {
        camera,
        rect: [0.0, 0.0, 640.0, 480.0],
        light: Light::default(),
        moved: [[0.0; 3]; 3],
        seconds: 0.0,
        struck,
        sheets: SHEETS,
        mist: 0.0,
        moving: &[],
    }
}

fn module() -> wgpu::naga::Module {
    let text = source();
    wgpu::naga::front::wgsl::parse_str(&text).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&text)))
}

#[test]
fn the_module_validates() {
    let text = source();
    wgpu::naga::valid::Validator::new(wgpu::naga::valid::ValidationFlags::all(), wgpu::naga::valid::Capabilities::empty())
        .validate(&module())
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&text)));
}

#[test]
fn the_block_is_the_shaders() {
    let module = module();
    let (_, block) = module.global_variables.iter().find(|(_, g)| g.name.as_deref() == Some("fp")).unwrap();
    let wgpu::naga::TypeInner::Struct { span, .. } = module.types[block.ty].inner else { panic!("no struct") };
    assert_eq!(span as usize, size_of::<Params>());
}

#[test]
fn the_shaders_numbers_are_these() {
    let text = include_str!("../falling.wgsl");
    let pieces = BOLT_PIECES - 24;
    for line in [
        format!("const LAMPS: u32 = {LAMPS}u;"),
        "const BOLT_PIECES: u32 = 24u;".to_owned(),
        format!("const BRANCH_PIECES: u32 = {}u;", pieces / 4),
        format!("vec2i({})", REPEATS as i32 - 1),
    ] {
        assert!(text.contains(&line), "{line}");
    }
}

/// A drop stays where it is in the world while the eye walks past it, and is
/// always inside the box round the eye.
#[test]
fn drops_stay_put_as_the_eye_moves_and_wrap_round_it() {
    let moved = [12_345.678, -987.25, -54_321.5];
    for side in BOXES {
        for thrown in [[0.1, 0.5, 0.9], [0.0, 0.25, 0.75], [0.999, 0.01, 0.5]] {
            let mut last: Option<[f32; 3]> = None;
            for step in 0..400 {
                let eye = camera([100.0 + 0.1 * step as f32, -40.0 + 0.03 * step as f32, 5.0]);
                let low = corner(&eye, side);
                let at = place(thrown, low, side, carried(moved, low, side));
                for i in 0..3 {
                    assert!(at[i] >= low[i] - 1e-3 && at[i] <= low[i] + side + 1e-3, "{at:?} in {low:?}");
                    if let Some(last) = last {
                        let by = (at[i] - last[i]).abs();
                        assert!(by < 2e-3 || (by - side).abs() < 2e-3, "it moved {by}");
                    }
                }
                last = Some(at);
            }
        }
    }
}

#[test]
fn a_drop_goes_with_the_air() {
    let low = corner(&camera([0.0; 3]), BOXES[0]);
    // Thrown well inside the box: at its edge a drop comes in at the other side.
    let at = |z: f64| place([0.25; 3], low, BOXES[0], carried([0.0, 0.0, z], low, BOXES[0]))[2];
    assert!((at(0.0) - at(-0.25) - 0.25).abs() < 1e-4);
}

#[test]
fn nothing_is_made_under_retail_or_with_none_put() {
    let options = |lighting| crate::RenderOptions { lighting, ..Default::default() };
    let level = Level::new(rain(1.0), None, []);
    assert!(drawn(&options(Lighting::Retail), Some(&level)).is_none());
    assert!(drawn(&options(Lighting::Dynamic), None).is_none());
    assert!(drawn(&options(Lighting::Dynamic), Some(&level)).is_some());
}

/// A document that says it is dry has the original's sheets out too.
#[test]
fn clear_weather_stands_in_for_the_original_s_and_draws_nothing() {
    let clear = Level::new(Weather::default(), None, []);
    assert!(!clear.weather.draws());
    let options = crate::RenderOptions { lighting: Lighting::Dynamic, ..Default::default() };
    assert!(drawn(&options, Some(&clear)).is_some());
}

#[test]
fn there_are_never_more_than_the_most_and_fewer_in_light_rain() {
    let total = |w: &Weather, most| counts(w, most).iter().flatten().sum::<u32>();
    let all = Weather { snow: Fall { amount: 1.0, speed: 0.4, size: 0.01, taken: 0.9 }, ..rain(1.0) };
    assert!(total(&all, MOST) <= MOST && total(&all, MOST) > MOST - 8);
    assert!(total(&rain(1.0), FAST_MOST) <= FAST_MOST);
    let light = total(&rain(0.25), MOST);
    assert!((light as i64 - i64::from(MOST) / 4).abs() < 8, "{light}");
    assert_eq!(total(&rain(0.0), MOST), 0);
    assert!(counts(&all, MOST).iter().flatten().all(|n| *n < 1 << 19), "a number holds its kind and its box");
}

#[test]
fn the_same_seconds_have_the_same_drops_and_a_pause_holds_them() {
    let weather = rain(1.0);
    assert_eq!(moved_at(&weather, 12.5), moved_at(&weather, 12.5));
    assert!(moved_at(&weather, 12.5)[0][2] < moved_at(&weather, 12.0)[0][2]);
    let mut motion = Motion { moved: [[0.0; 3]; 3], seconds: 1.0, tick: 5, stood: 0.0 };
    let first = motion.step(&weather, 1.016, 6);
    assert!((first[0][2] + 3.0 * 0.016).abs() < 1e-6 && first[0][0] > 0.0);
    assert_eq!(motion.step(&weather, 1.016, 6), first, "the other eye has the same");
    for i in 0..60 {
        motion.step(&weather, 1.032 + 0.016 * f64::from(i), 6);
    }
    let still = motion.moved;
    motion.step(&weather, 2.1, 6);
    assert_eq!(motion.moved, still, "the game is paused");
    motion.step(&weather, 2.116, 7);
    assert_ne!(motion.moved, still, "and goes on");
}

/// The wind an editor's picture is blown by is the one the game's steps come to.
#[test]
fn gusts_come_to_the_same_either_way() {
    let wind = Wind { blows: [1.0, 0.0], gusts: 0.8 };
    let summed: f64 = (0..20_000).map(|i| f64::from(wind.gust((f64::from(i) + 0.5) * 0.001)) * 0.001).sum();
    assert!((summed - wind.blown(20.0)).abs() < 1e-2, "{summed} and {}", wind.blown(20.0));
}

#[test]
fn a_warm_tint_makes_embers_of_ash_and_a_cold_one_colours_it() {
    let ash = Fall { amount: 1.0, speed: 0.2, size: 0.02, taken: 1.0 };
    let row = |tint| KindRow::of(&Weather { ash, tint, ..Weather::default() }, Kind::Ash, [0.0; 3], &[[0.0; 3]; 2], 1.0);
    let (plain, warm, cold) = (row(None), row(Some([1.0, 0.4, 0.1])), row(Some([0.4, 0.5, 1.0])));
    assert_eq!((plain.cell[3], cold.cell[3]), (0.0, 0.0));
    assert!(warm.cell[3] > 0.0);
    assert_eq!(warm.colour, plain.colour);
    assert!(cold.colour[0] < plain.colour[0]);
}

#[test]
fn a_strike_lights_the_air_and_softened_it_lights_it_less() {
    let storm = Storm { often: 60.0, strength: 1.0, near: 100.0, far: 100.0, seed: 3 };
    let strike = storm.strike(4).unwrap();
    let mut most = [0.0f32; 2];
    for (n, soft) in [false, true].into_iter().enumerate() {
        for i in 0..200 {
            let struck = Struck([Some((strike, strike.glow(strike.at + f64::from(i) * 0.01, soft))), None, None]);
            most[n] = most[n].max(struck.bright());
        }
    }
    assert!(most[0] > 3.0 * most[1] && most[1] > 0.0, "{most:?}");
    let eye = camera([10.0, 0.0, 0.0]);
    let lit = Params::new(&Level::default(), &seen(&eye, Struck([Some((strike, 1.0)), None, None])));
    assert!(lit.flash[0] > 0.0 && lit.strike[2] == 100.0);
    let dark = Params::new(&Level::default(), &seen(&eye, Struck::default()));
    assert_eq!((dark.flash, dark.strike), ([0.0; 4], [0.0; 4]));
}

/// A flake of a level's own snow is pale whatever the hour's light is; a
/// document's snow and a level's own rain take the hour's.
#[test]
fn a_level_s_own_snow_is_pale_under_a_dim_sky() {
    let dim = Light { sky: [0.05; 3], ..Light::default() };
    let flakes = Weather { snow: Fall { amount: 0.5, speed: 0.4, size: 0.01, taken: 0.9 }, ..Weather::default() };
    let own = Level::new(flakes.clone(), None, []).by_place();
    let lit = own.lit(dim);
    assert_eq!((lit.sky, lit.ground, lit.light, lit.day), (OWN_SNOW, OWN_SNOW, [0.0; 3], 1.0));
    assert_eq!(Level::new(flakes, None, []).lit(dim), dim);
    assert_eq!(Level::new(rain(1.0), None, []).by_place().lit(dim), dim);
}

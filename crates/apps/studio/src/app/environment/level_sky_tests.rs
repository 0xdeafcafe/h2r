use sky_edit::{Backdrop, Kind, Layer, Lit, Orb, Path as SunPath, Place, presets};

use super::*;

fn own(sky: Sky, worn: Option<built::Worn>) -> Own {
    let mut own = Own::default();
    own.sky.doc = Some(sky);
    own.made = Some(Made { eye: [0.0, 0.0, 0.62], worn });
    own
}

fn worn(sky: &Sky) -> built::Worn {
    let hour = sky.day.hour(0.0);
    let (lamp, _) = built::lamp(sky, hour, sky_edit::Pictures::default()).expect("a light");
    built::Worn { key: "k".into(), hour, lamp }
}

fn still_night() -> Sky {
    let place = Place::At { azimuth: 110.0.into(), up: 45.0.into() };
    let moon = Orb { lit: false, ..Orb::new(place, 6.0) };
    Sky {
        day: Day { clock: Clock::Still { hour: 22.0 }, path: SunPath::Fixed { azimuth: 135.0, up: -35.0 } },
        backdrop: Backdrop::Plain([0.02, 0.04, 0.08].into()),
        layers: vec![Layer::new("moon", Kind::Moon(moon))],
        light: Lit { moon: 0.2.into(), moon_colour: Some([0.1, 0.35, 0.8].into()), ..Lit::default() },
        ..Sky::default()
    }
}

#[test]
fn a_map_built_under_its_sky_has_nothing_set_over_it() {
    let sky = presets::named("golden evening").expect("a preset");
    let built_now = Light::of(&own(sky.clone(), Some(worn(&sky)))).0;
    assert_eq!((built_now.sun, built_now.hour, built_now.kind), (None, None, CycleKind::Static));
    assert!((built_now.strength - 1.0).abs() < 1e-4);

    // An hour later the map is still lit as it was built: the sun is set.
    let Clock::Still { hour } = sky.day.clock else { panic!("an evening stands still") };
    let mut later = sky.clone();
    later.apply(&Op::Day { day: Day { clock: Clock::Still { hour: hour - 1.0 }, ..sky.day } }).unwrap();
    let moved = Light::of(&own(later.clone(), Some(worn(&sky)))).0;
    let [yaw, pitch] = sky_edit::angles(later.day.sun(hour - 1.0));
    let sun = moved.sun.expect("it moved");
    assert!((sun[0] - yaw.rem_euclid(360.0)).abs() < 0.01 && (sun[1] - pitch).abs() < 0.01, "{sun:?}");
    assert!(moved.strength != 1.0);

    // One that was never built under a sky of its own has the tag's sun.
    assert!(Light::of(&own(sky, None)).0.sun.is_some());
}

#[test]
fn the_light_goes_over_what_else_is_saved() {
    let saved = EnvDoc {
        hour: Some(3.0),
        sun: None,
        period_minutes: 48.0,
        preset: Some("delta_halo".into()),
        ..EnvDoc::default()
    };
    let sky = presets::named("clear day").expect("a preset");
    let doc = Light::of(&own(sky, None)).over(&saved);
    assert_eq!((doc.hour, doc.preset.as_deref(), doc.period_minutes), (None, Some("delta_halo"), 48.0));
    let running = Light::of(&own(presets::named("a day that runs").expect("a preset"), None)).over(&saved);
    assert_eq!(running.kind, CycleKind::Cycle);
    assert_ne!(running.period_minutes, 48.0, "its own day");
    assert!(running.check().is_ok() && doc.check().is_ok(), "the game reads it");
    let none = Light::default().over(&doc);
    assert_eq!((none.sun, none.hour, none.strength, none.own_light), (None, None, 1.0, None));
}

/// The clouds and the mist of a level under a moon have that moon, on a level
/// of the disc and on a map built under the sky.
#[test]
fn a_sky_that_stands_still_lights_the_clouds_and_the_mist() {
    let moon = still_night();
    let built = own(moon.clone(), Some(worn(&moon)));
    let mut disc = own(moon.clone(), None);
    (disc.made, disc.tag_power) = (None, 2.0);
    let (light, there) = (Light::of(&built).0.own_light.expect("its light"), Light::of(&disc).0);
    assert_eq!(for_game(&disc, there.clone()).own_light, Some(light), "the game's file has it, though the tag has the sun");
    let [_, green, _] = light.lamp;
    // The full moon is up, the sun is down and there are no clouds. The
    // authored colour is therefore scaled only by the moon's strength.
    for (got, expected) in light.lamp.into_iter().zip([0.02, 0.07, 0.16]) {
        assert!((got - expected).abs() < 1e-5, "{:?}", light.lamp);
    }

    let day = Light::of(&own(presets::named("clear day").expect("a preset"), None)).0.own_light.expect("its light");
    assert!(day.lamp[1] > 2.0 * green && day.above[2] > light.above[2], "{day:?}");
    let running = Light::of(&own(presets::named("a day that runs").expect("a preset"), None)).0;
    assert_eq!(running.own_light, None, "the hour's sun and moon light them");
    let mut keeps = moon;
    keeps.light.keeps_level = true;
    (disc.sky.doc, disc.tag_power) = (Some(keeps), 2.0);
    assert_eq!(Light::of(&disc).0.own_light, None, "the level keeps its own");
}

#[test]
fn a_map_made_here_shows_the_dome_a_build_would_give_it() {
    let sky = presets::named("clear day").expect("a preset");
    let loaded = built::Loaded::default();
    let eye = [0.0, 0.0, 0.62];
    let drawn = draw(&sky, &loaded, Some(eye), None, false).expect("it draws");
    let dome = drawn.dome.expect("a dome");
    assert_eq!((dome.width as usize, dome.height as usize), (2 * ROWS_DRAGGED, ROWS_DRAGGED));
    let would = built::dress(&sky, &loaded, eye, ROWS_DRAGGED).expect("it dresses");
    assert!(dome.rgba == would.dome.picture.pixels, "the picture is the build's");
    assert_eq!(drawn.key, None, "a rough one says nothing of what is built");
    assert!(drawn.on_level[1] > 0.2, "{:?} at midday", drawn.on_level);
    let disc = draw(&sky, &loaded, None, None, false).expect("it draws");
    assert!(disc.dome.expect("a level of the disc has the paint too").rgba == dome.rgba);
    assert!(disc.air.is_none() && disc.key.is_none(), "it keeps its fog, and is not built here");
    assert_eq!(disc.on_level, drawn.on_level);
}

#[test]
fn a_level_of_the_disc_has_its_light_once_in_the_tag_or_in_the_file() {
    let own_of = |sky: Sky, power: f32| {
        let mut own = own(sky, None);
        (own.made, own.tag_power) = (None, power);
        own
    };
    let sky = still_night();
    let own = own_of(sky.clone(), 2.0);
    let light = Light::of(&own).0;
    let (lamp, _) = built::lamp(&sky, sky.day.hour(0.0), sky_edit::Pictures::default()).unwrap();
    assert!((light.strength - lamp.power / 2.0).abs() < 1e-4, "so much of the light the tag has now");
    assert!((light.sun.expect("the moon's way")[1] - lamp.up).abs() < 1e-3);
    let file = for_game(&own, light.clone());
    assert_eq!((file.sun, file.strength, &file.night), (None, 1.0, &light.night), "the built tag has the rest");

    let mut keeps = sky.clone();
    keeps.light.keeps_level = true;
    let light = Light::of(&own_of(keeps, 2.0)).0;
    assert_eq!((light.sun, light.strength), (None, 1.0));
    // With no light in a tag the file has it all, as it always did.
    let bare = own_of(sky, 0.0);
    let light = Light::of(&bare).0;
    assert!(light.sun.is_some() && for_game(&bare, light.clone()) == light);
}

#[test]
fn a_cube_has_the_way_each_texel_looks() {
    let side = 8;
    let faces = faces(side, |to| to);
    assert_eq!(faces.len(), 6 * 64);
    let middle = |face: usize| {
        let at = |i: usize| faces[face * 64 + i];
        let four = [at(27), at(28), at(35), at(36)];
        let sum: [f32; 3] = std::array::from_fn(|a| four.iter().map(|v| v[a]).sum::<f32>() / 4.0);
        sum.map(f32::round)
    };
    let ways =
        [[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]];
    for (face, way) in ways.into_iter().enumerate() {
        let got = middle(face);
        assert!((0..3).all(|a| (got[a] - way[a]).abs() < 1e-6), "face {face}: {got:?}");
    }
}

#[test]
fn a_drag_of_one_control_is_one_step_and_adding_a_layer_is_its_own() {
    let sky = Sky::default();
    let number = |name: &str| Op::Number { name: name.into(), value: 1.0.into() };
    assert_eq!(control(&sky, &number("sun.size")), control(&sky, &number("sun.size")));
    assert_ne!(control(&sky, &number("sun.size")), control(&sky, &number("sun.glow")));
    let clouds = sky.layer("clouds").expect("the plain sky has clouds").clone();
    assert!(control(&sky, &Op::PutLayer { layer: clouds.clone(), at: None }).is_some());
    let new = sky_edit::doc::Layer { id: "more".into(), ..clouds };
    assert_eq!(control(&sky, &Op::PutLayer { layer: new, at: None }), None);
    let step = |control: Option<&str>| Before {
        sky: None,
        draft: Box::default(),
        hour: 0.0,
        control: control.map(str::to_owned),
    };
    assert!(step(Some("a")).joins(&step(Some("a"))) && !step(Some("a")).joins(&step(Some("b"))));
    assert!(!step(None).joins(&step(None)), "two that stand alone stay two");
}

#[test]
fn a_file_s_name_becomes_one_a_document_can_have() {
    let got: Vec<String> = names("Sunset (2).final").take(2).collect();
    assert_eq!(got, ["Sunset -2--final", "Sunset -2--final-2"]);
    assert_eq!(names("").next().as_deref(), Some("picture"));
    for name in names(&"x".repeat(300)) {
        assert!(built::picture_file(Path::new("."), &name).is_ok(), "{name}");
    }
}

#[test]
fn the_pages_picture_is_lit_by_the_sky_the_level_has() {
    let mut app = App::new();
    assert_eq!(super::super::picture_light(&mut app, timeline::host_clock::Instant::now()), None, "no level");
    let sky = presets::named("clear day").expect("a preset");
    let env = &mut app.pairing.environment;
    env.hour = sky.day.hour(0.0);
    env.draft = Light::of(&own(sky.clone(), None)).over(&env.draft);
    env.own = own(sky, None);
    let day = super::super::picture_light(&mut app, timeline::host_clock::Instant::now()).expect("a light");
    assert!(day.to_light[2] > 0.3, "a clear day's sun is up: {day:?}");
    let ground = scenario_edit::render::day_live(&day, [0.0, 0.0, 1.0])[1];
    let wall = scenario_edit::render::day_live(&day, [-day.to_light[0], -day.to_light[1], 0.0])[1];
    assert!(ground > 1.2 * wall && wall > 0.0, "{ground} {wall}");
}

#[cfg(feature = "native")]
#[test]
fn the_pictures_of_a_sky_are_drawn_beside_the_window() {
    use crate::app::art_reads::is_reading;
    let mut app = App::new();
    app.pairing.environment.own = own(still_night(), None);
    app.loads.background = true;
    let size = [64, 48];
    let first = app.sky_outside(size, false).unwrap_err();
    assert!(is_reading(&first), "the page says it is on its way: {first}");
    let mut drawn = None;
    for _ in 0..5_000 {
        drawn = app.sky_outside(size, false).ok();
        if drawn.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let was = drawn.expect("a picture of it");
    // It is turned: the picture there is stands, and says where it is from.
    app.sky_screen.orbit[0] += 40.0;
    let now = app.sky_outside(size, false).unwrap();
    assert!(std::sync::Arc::ptr_eq(&was, &now) || now.camera != was.camera);
    // An agent that asks has the one it asked for.
    let asked = app.inline(|app| app.sky_outside(size, false)).unwrap();
    assert_ne!(asked.camera, was.camera);
}

/// Calm water draws a texel over metres of a lake: no speck of cloud and no
/// line at the horizon may stand out in what it mirrors.
#[test]
fn what_water_mirrors_is_smooth_and_the_same_under_the_horizon() {
    let side = 16;
    // A grey sky with one bright speck, over brown ground.
    let speck = |to: [f32; 3]| to[2] > 0.0 && to[0] > 0.0 && (to[1] / to[2]).abs() < 0.07 && (to[0] / to[2] - 1.0).abs() < 0.07;
    let sky = |to: [f32; 3]| if speck(to) { [1.0; 3] } else if to[2] > 0.0 { [0.2; 3] } else { [0.4, 0.2, 0.0] };
    let (ways, seen) = (faces(side, |to| to), mirrored(side, sky));
    assert_eq!(seen.len(), ways.len());
    assert!(seen.iter().all(|c| c[0] == c[2] && (0.19..0.6).contains(&c[0])), "no ground, and no bare speck");
    for (way, colour) in ways.iter().zip(&seen) {
        let over = ways.iter().position(|w| (w[0] - way[0]).abs() + (w[1] - way[1]).abs() + (w[2] + way[2]).abs() < 1e-4);
        assert_eq!(seen[over.expect("the way as far over the horizon")], *colour, "{way:?}");
    }
}

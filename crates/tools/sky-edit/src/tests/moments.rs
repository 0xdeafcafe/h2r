//! The day, the sky at a moment and its light.

use super::{bright, near, plain, same_way};
use crate::{
    Backdrop, Clock, Clouds, Day, Gradient, Kind, Layer, Number, Orb, Path, Place, Ring, Sky, Stars, angles, dot, presets, unit, way,
};

fn arc(noon: f32, high: f32, rise: f32) -> Day {
    Day { path: Path::Arc { noon, high, rise }, ..Day::default() }
}

fn moon(place: Place) -> Layer {
    Layer::new("moon", Kind::Moon(Orb::new(place, 4.0)))
}

#[test]
fn the_sun_rises_stands_highest_at_noon_and_sets() {
    let day = arc(180.0, 48.0, 6.5);
    same_way(day.sun(12.0), way(180.0, 48.0), 0.05);
    assert!(angles(day.sun(6.5))[1].abs() < 0.05 && angles(day.sun(17.5))[1].abs() < 0.05);
    assert!(angles(day.sun(0.0))[1] < -20.0);
    // Facing south, it comes from the left, which is east.
    assert!(day.sun(8.0)[1] < -0.3 && day.sun(16.0)[1] > 0.3);
    let heights = day.heights(48);
    assert!(heights.iter().all(|h| *h <= 48.05) && heights.iter().any(|h| *h > 47.0));
    for hour in [0.0, 7.0, 13.25, 20.0] {
        assert!((dot(day.sun(hour), day.sun(hour)) - 1.0).abs() < 1e-4);
        assert!((day.hour_at(day.sun(hour)).expect("it moves") - hour).abs() < 0.02, "{hour}");
    }
    assert_eq!(Day { path: Path::Fixed { azimuth: 0.0, up: 5.0 }, ..day }.hour_at([1.0, 0.0, 0.0]), None);
}

#[test]
fn a_day_that_runs_comes_round() {
    let day = Day { clock: Clock::Runs { from: 6.0, minutes: 24.0 }, ..Day::default() };
    assert!((day.hour(0.0) - 6.0).abs() < 1e-4);
    assert!((day.hour(600.0) - 16.0).abs() < 1e-3);
    assert!((day.hour(1_200.0) - 2.0).abs() < 1e-3);
}

#[test]
fn light_goes_from_white_to_red_to_night() {
    let sky = Sky { layers: Vec::new(), ..Sky::default() };
    let light = |hour: f32| sky.at(hour, 0.0, None).expect("a sky").light();
    let (noon, dusk, night) = (light(12.0), light(17.6), light(0.0));
    let red = |l: &crate::Light| l.sun.map(|s| s.colour[0] / s.colour[2]).expect("a sun");
    assert!(red(&dusk) > red(&noon) * 3.0, "{} at dusk and {} at noon", red(&dusk), red(&noon));
    assert!(bright(noon.on([0.0, 0.0, 1.0])) > bright(dusk.on([0.0, 0.0, 1.0])) * 2.0);
    assert!(night.sun.is_none() && night.casts().is_none());
    assert!(bright(night.above) < bright(noon.above) * 0.05);
    same_way(noon.casts().expect("a sun").way, sky.day.sun(12.0), 0.01);
}

#[test]
fn an_even_sky_lights_evenly_and_the_author_has_the_last_word() {
    let mut sky = plain([0.4, 0.5, 0.6]);
    sky.horizon = false;
    sky.sun.strength = 0.0.into();
    let light = sky.at(12.0, 0.0, None).expect("a sky").light();
    assert!(near(light.above, [0.4, 0.5, 0.6], 1e-3) && near(light.below, [0.4, 0.5, 0.6], 1e-3), "{light:?}");
    assert!(near(light.horizon, [0.4, 0.5, 0.6], 1e-3));
    sky.light.above = Some([0.1, 0.2, 0.3].into());
    sky.light.strength = 2.0.into();
    let light = sky.at(12.0, 0.0, None).expect("a sky").light();
    assert!(near(light.above, [0.2, 0.4, 0.6], 1e-3), "{light:?}");
}

#[test]
fn a_moon_across_from_the_sun_is_full_and_lights_the_night() {
    let mut sky = plain([0.01; 3]);
    sky.day = arc(180.0, 40.0, 6.0);
    sky.layers = vec![moon(Place::AcrossSun { on: 0.0 })];
    let now = sky.at(0.0, 0.0, None).expect("a sky");
    let lamp = now.light().moon.expect("moonlight");
    same_way(lamp.way, sky.day.sun(0.0).map(|v| -v), 0.05);
    assert!(lamp.way[2] > 0.3 && now.light().casts() == Some(lamp));
    assert!(bright(now.colour(lamp.way)) > 0.9);
    // By day it is down, and its light is off.
    assert!(sky.at(12.0, 0.0, None).expect("a sky").light().moon.is_none());
    // A quarter of the way round it is half lit, on the side to the sun.
    let mut half = sky.clone();
    half.day.path = Path::Fixed { azimuth: 0.0, up: 0.0 };
    half.horizon = false;
    half.layers = vec![moon(Place::At { azimuth: 90.0.into(), up: 0.0.into() })];
    let now = half.at(0.0, 0.0, None).expect("a sky");
    let (to_sun, from_sun) = (now.colour(way(89.0, 0.0)), now.colour(way(91.0, 0.0)));
    assert!(bright(to_sun) > 0.5 && bright(from_sun) < 0.05, "{to_sun:?} {from_sun:?}");
}

#[test]
fn stars_come_out_at_night_and_not_through_the_ground() {
    let mut sky = plain([0.0; 3]);
    sky.layers = vec![Layer::new("stars", Kind::Stars(Stars { size: 1.0.into(), ..Stars::default() }))];
    let lit = |hour: f32, up: f32| {
        let now = sky.at(hour, 0.0, None).expect("a sky");
        (0..720).map(|k| bright(now.colour(way(k as f32 / 2.0, up)))).sum::<f32>()
    };
    assert!(lit(0.0, 50.0) > 0.1, "{}", lit(0.0, 50.0));
    assert_eq!((lit(12.0, 50.0), lit(0.0, -20.0)), (0.0, 0.0));
}

#[test]
fn clouds_cover_the_share_they_say_and_go_with_the_wind() {
    let sky = |cover: f32| {
        let clouds = Clouds { cover: cover.into(), size: 20.0, drift: 2.0.into(), ..Clouds::default() };
        // Low in the west, as far from north as from overhead.
        let day = Day { path: Path::Fixed { azimuth: 90.0, up: 20.0 }, ..Day::default() };
        Sky { day, layers: vec![Layer::new("clouds", Kind::Clouds(clouds))], ..plain([0.0, 0.0, 1.0]) }
    };
    // The sky is blue only, so any red is cloud.
    let share = |cover: f32| {
        let sky = sky(cover);
        let now = sky.at(12.0, 0.0, None).expect("a sky");
        let ways =
            (0..40).flat_map(|x| (0..40).map(move |y| unit([x as f32 / 20.0 - 0.98, y as f32 / 20.0 - 0.98, 1.0])));
        ways.filter(|w| now.colour(*w)[0] > 0.2).count() as f32 / 1600.0
    };
    assert_eq!(share(0.0), 0.0);
    assert_eq!(share(1.0), 1.0);
    let (some, most) = (share(0.3), share(0.7));
    assert!((0.15..0.5).contains(&some) && (0.5..0.9).contains(&most), "{some} {most}");
    // Drifting north for 50 seconds takes a cloud 100 units: what was
    // overhead is now there.
    let sky = sky(0.5);
    let (first, later) = (sky.at(12.0, 0.0, None).expect("a sky"), sky.at(12.0, 50.0, None).expect("a sky"));
    // At 240 up, bent down by the same amount as `Cover::at` does.
    let over = |x: f32| {
        let (mut lo, mut hi) = (0.0f32, 1.5f32);
        for _ in 0..40 {
            let mid = (lo + hi) / 2.0;
            let to = unit([mid, 0.0, 1.0]);
            if to[0] * 240.0 / (to[2] + 0.06) < x { lo = mid } else { hi = mid }
        }
        unit([lo, 0.0, 1.0])
    };
    let red = |now: &crate::Now<'_>, x: f32| now.colour(over(x))[0];
    let off: f32 = (0..20).map(|k| (red(&first, k as f32 * 2.0) - red(&later, 100.0 + k as f32 * 2.0)).abs()).sum();
    let still: f32 = (0..20).map(|k| (red(&first, k as f32 * 2.0) - red(&later, k as f32 * 2.0)).abs()).sum();
    assert!(off < still * 0.5, "{off} against {still}");
}

#[test]
fn drift_never_jumps_when_the_speed_or_the_wind_is_keyed() {
    let mut sky = presets::named("a day that runs").expect("a preset");
    sky.wind.towards = super::keyed(&[(6.0, 0.0), (18.0, 170.0)]);
    let speed: Number = super::keyed(&[(0.0, 0.5), (12.0, 4.0)]);
    let mut last = sky.blown(&speed, 0.0);
    for k in 1..400 {
        let next = sky.blown(&speed, f64::from(k) * 10.0);
        let went = ((next[0] - last[0]).powi(2) + (next[1] - last[1]).powi(2)).sqrt();
        assert!(went < 4.0 * 10.0 * 1.2, "{went} in 10 seconds at {k}");
        last = next;
    }
}

#[test]
fn a_ring_is_narrow_overhead_and_wide_at_its_foot() {
    let mut sky = plain([0.0; 3]);
    sky.sun.strength = 0.0.into();
    sky.layers = vec![Layer::new("ring", Kind::Ring(Ring { azimuth: 0.0, tilt: 0.0, width: 4.0, art: None }))];
    let now = sky.at(12.0, 0.0, None).expect("a sky");
    // It stands north and south, so it is crossed going west.
    let wide = |up: f32| {
        let over = way(0.0, up);
        (0..900)
            .filter(|k| {
                let off = (*k as f32 / 10.0).to_radians();
                bright(now.colour(unit([over[0] * off.cos(), off.sin(), over[2] * off.cos()]))) > 1e-4
            })
            .count()
    };
    let (top, low) = (wide(90.0), wide(20.0));
    assert!((17..=21).contains(&top), "{top}");
    assert!(low > top * 2, "{low} at 20 degrees up and {top} overhead");
    assert_eq!(bright(now.colour(way(0.0, -10.0))), 0.0);
}

#[test]
fn every_preset_gives_a_sound_colour_every_way() {
    for (name, sky) in presets::all() {
        for hour in [0.0, 6.0, 12.0, 17.9, 24.0] {
            let now = sky.at(hour, 90.0, None).unwrap_or_else(|e| panic!("{name}: {e}"));
            for k in 0..400 {
                let c = now.colour(way(k as f32 * 7.3, k as f32 * 0.45 - 90.0));
                assert!(c.iter().all(|v| v.is_finite() && *v >= 0.0), "{name} at {hour}: {c:?}");
            }
        }
    }
}

#[test]
fn a_turned_sky_takes_all_but_the_sun_with_it() {
    let mut sky = plain([0.0; 3]);
    sky.day = arc(180.0, 40.0, 6.0);
    sky.horizon = false;
    let ring = Ring { azimuth: 10.0, ..Ring::default() };
    let there = Place::At { azimuth: 40.0.into(), up: 30.0.into() };
    let stars = Stars { size: 2.0.into(), ..Stars::default() };
    sky.layers = vec![
        Layer::new("stars", Kind::Stars(stars)),
        Layer::new("ring", Kind::Ring(ring)),
        Layer { kind: Kind::Planet(Orb { lit: false, ..Orb::new(there, 20.0) }), ..moon(Place::AcrossSun { on: 0.0 }) },
    ];
    let mut turned = sky.clone();
    turned.turn = 90.0;
    let (was, now) = (sky.at(0.0, 0.0, None).expect("a sky"), turned.at(0.0, 0.0, None).expect("a sky"));
    assert_eq!(was.sun, now.sun);
    // How a star or the ring catches the light aside, each way is dark or
    // bright as the way a quarter turn before it was.
    let same = (0..2_000)
        .map(|k| (k as f32 * 7.7, k as f32 * 0.08 - 80.0))
        .filter(|&(azimuth, up)| {
            let (a, b) = (was.colour(way(azimuth, up)), now.colour(way(azimuth + 90.0, up)));
            (bright(a) > 1e-3) == (bright(b) > 1e-3)
        })
        .count();
    assert!(same >= 1_980, "{same} of 2000");
}

/// A moon low in the north over a dark sky, with nothing else.
fn low_moon(kind: impl Fn(&mut Orb)) -> Sky {
    let mut orb = Orb { lit: false, ..Orb::new(Place::At { azimuth: 0.0.into(), up: 20.0.into() }, 20.0) };
    kind(&mut orb);
    let layer = Layer { tint: [1.0, 0.4, 0.1].into(), ..Layer::new("moon", Kind::Moon(orb)) };
    Sky { day: Day { clock: Clock::Still { hour: 0.0 }, ..Day::default() }, layers: vec![layer], ..plain([0.0; 3]) }
}

#[test]
fn a_halo_fades_out_from_the_moon_and_is_in_the_haze_under_it() {
    let bare = low_moon(|_| ());
    let lit = low_moon(|orb| {
        orb.halo.strength = 0.5.into();
        orb.halo.reach = 40.0.into();
    });
    let (was, now) = (bare.at(0.0, 0.0, None).expect("a sky"), lit.at(0.0, 0.0, None).expect("a sky"));
    assert_eq!(bright(was.colour(way(30.0, 20.0))), 0.0);
    let out: Vec<f32> = [11.0, 20.0, 35.0, 60.0].iter().map(|a| bright(now.colour(way(*a, 20.0)))).collect();
    assert!(out.windows(2).all(|w| w[0] > w[1] * 1.5), "{out:?}");
    assert!(out[0] > 0.1 && out[3] < 0.01, "{out:?}");
    let [r, g, b] = now.haze([1.0, 0.0, 0.0]);
    assert!(r > 0.02 && r > g * 2.0 && g > b * 2.0, "the haze under it has its colour: {r} {g} {b}");
    assert!(bright(now.haze([-1.0, 0.0, 0.0])) < r * 0.1);
    // Most of it is behind the moon, whose picture stays as it was painted.
    let face = way(0.0, 20.0);
    assert!(bright(now.colour(face)) < bright(was.colour(face)) * 1.25);
    // By day there is next to none, and none a while after it has set.
    let noon = lit.at(12.0, 0.0, None).expect("a sky");
    assert!(bright(noon.colour(way(20.0, 20.0))) < out[1] * 0.1);
    let mut set = lit.clone();
    let Kind::Moon(orb) = &mut set.layers[0].kind else { panic!("a moon") };
    orb.place = Place::At { azimuth: 0.0.into(), up: (-17.0).into() };
    assert_eq!(bright(set.at(0.0, 0.0, None).expect("a sky").colour(way(0.0, 5.0))), 0.0);
}

#[test]
fn clouds_take_a_moons_colour_near_it_and_cover_it_and_the_stars() {
    let mut sky = low_moon(|_| ());
    let clouds = |moonlit: f32| {
        let kind = Clouds { cover: 1.0.into(), moonlit: moonlit.into(), ..Clouds::default() };
        Layer::new("clouds", Kind::Clouds(kind))
    };
    sky.layers.push(clouds(0.5));
    let now = sky.at(0.0, 0.0, None).expect("a sky");
    let mean = |azimuth: f32| {
        let some = (0..60).map(|k| now.colour(way(azimuth + (k % 10) as f32, 30.0 + (k / 10) as f32 * 4.0)));
        some.fold([0.0; 3], |s, c| [s[0] + c[0] / 60.0, s[1] + c[1] / 60.0, s[2] + c[2] / 60.0])
    };
    let (by, away) = (mean(12.0), mean(150.0));
    assert!(by[0] > by[1] * 2.0 && by[1] > by[2] * 2.0, "orange by an orange moon: {by:?}");
    assert!(bright(by) > bright(away) * 2.0, "{by:?} against {away:?}");
    // What is behind a whole cloud shows by a hair.
    let mut starry = sky.clone();
    let many = Stars { count: 20_000, size: 2.0.into(), ..Stars::default() };
    starry.layers = vec![Layer::new("stars", Kind::Stars(many)), clouds(0.0)];
    let mut open = starry.clone();
    open.layers.pop();
    let most = |sky: &Sky| {
        let now = sky.at(0.0, 0.0, None).expect("a sky");
        (0..4_000).map(|k| bright(now.colour(way(k as f32 * 7.7, 30.0 + (k % 50) as f32)))).fold(0.0, f32::max)
    };
    assert!(most(&starry) < most(&open) * 0.06, "{} of {}", most(&starry), most(&open));
    // And a moon covers the stars behind it.
    let dark = Layer { tint: [0.0; 3].into(), ..low_moon(|_| ()).layers.remove(0) };
    open.layers.push(dark);
    let now = open.at(0.0, 0.0, None).expect("a sky");
    assert!((0..200).all(|k| bright(now.colour(way(k as f32 * 0.04 - 4.0, 16.0 + (k % 9) as f32))) < 1e-6));
}

#[test]
fn drawn_out_clouds_lie_along_their_way() {
    let sky = |along: f32| {
        let kind = Clouds { cover: 0.5.into(), size: 60.0, stretch: 6.0, along, ragged: 0.2, ..Clouds::default() };
        Sky { layers: vec![Layer::new("clouds", Kind::Clouds(kind))], ..plain([0.0, 0.0, 1.0]) }
    };
    // How much it changes over a step north and a step west, overhead.
    let steps = |sky: &Sky| {
        let now = sky.at(12.0, 0.0, None).expect("a sky");
        let red = |n: f32, w: f32| now.colour(unit([n, w, 1.0]))[0];
        let places = (0..400).map(|k| ((k % 20) as f32 * 0.05 - 0.5, (k / 20) as f32 * 0.05 - 0.5));
        places.fold([0.0f32; 2], |s, (n, w)| {
            let here = red(n, w);
            [s[0] + (red(n + 0.03, w) - here).abs(), s[1] + (red(n, w + 0.03) - here).abs()]
        })
    };
    let (north, west) = (steps(&sky(0.0)), steps(&sky(90.0)));
    assert!(north[1] > north[0] * 1.8, "streaks to the north: {north:?}");
    assert!(west[0] > west[1] * 1.8, "streaks to the west: {west:?}");
}

#[test]
fn a_coloured_moon_gives_its_own_light_and_the_author_may_give_another() {
    let mut sky = low_moon(|_| ());
    let lamp = |sky: &Sky| sky.at(0.0, 0.0, None).expect("a sky").light().casts().expect("moonlight");
    let own = lamp(&sky);
    same_way(own.way, way(0.0, 20.0), 0.05);
    assert!(own.colour[0] > own.colour[1] * 2.0 && own.colour[1] > own.colour[2] * 2.0, "{own:?}");
    sky.layers[0].tint = [1.0; 3].into();
    let white = lamp(&sky);
    assert!(white.colour[2] > white.colour[0] * 1.3, "a white one is blue on the ground: {white:?}");
    sky.light.moon_colour = Some([0.0, 1.0, 0.0].into());
    let green = lamp(&sky);
    assert!(green.colour[1] > 0.0 && green.colour[0] == 0.0 && green.colour[2] == 0.0, "{green:?}");
}

#[test]
fn a_night_gradient_colours_the_sky_and_fog_while_the_moon_lights_the_level() {
    let top = [0.01, 0.04, 0.08];
    let gradient = Gradient {
        top: top.into(),
        horizon: [0.08, 0.04, 0.01].into(),
        darkens: 0.0.into(),
        stops: Vec::new(),
        ..Gradient::default()
    };
    let low = gradient.colour(1.0, 0.0);
    let mut sky = low_moon(|_| ());
    sky.backdrop = Backdrop::Gradient(gradient);
    sky.light.moon = 0.25.into();
    let now = sky.at(0.0, 0.0, None).expect("a sky");
    assert!(near(now.haze(way(180.0, 0.0)), low, 1e-5), "the gradient colours the haze");
    assert!(near(now.colour([0.0, 0.0, 1.0]), top, 1e-5), "the gradient colours the sky overhead");
    let light = now.light();
    let lamp = light.casts().expect("the moon");
    same_way(lamp.way, way(0.0, 20.0), 0.05);
    assert!(lamp.colour[0] > lamp.colour[1] * 2.0 && (0.2..0.3).contains(&lamp.colour[0]), "dim and warm: {lamp:?}");
    assert!(bright(light.above) < bright(lamp.colour), "{light:?}");
    assert!(near(light.horizon, low, 1e-5), "fog that follows the sky has its horizon colour: {light:?}");
}

#[test]
fn a_moon_has_the_phase_it_is_given_on_the_side_the_sun_is() {
    let face = |phase: f32| {
        let mut sky = low_moon(|orb| {
            orb.lit = true;
            orb.phase = Some(phase.into());
        });
        // Below the horizon, and to the west of it.
        sky.day.path = Path::Fixed { azimuth: 60.0, up: -20.0 };
        sky
    };
    let share = |phase: f32| {
        let sky = face(phase);
        let now = sky.at(0.0, 0.0, None).expect("a sky");
        let places = (0..400).map(|k| ((k % 20) as f32 - 9.5, (k / 20) as f32 - 9.5));
        let on: Vec<f32> = places
            .filter(|(a, u)| a.hypot(*u) < 9.0)
            .map(|(a, u)| now.colour(way(a / 20f32.to_radians().cos(), 20.0 + u))[0])
            .collect();
        on.iter().filter(|v| **v > 0.02).count() as f32 / on.len() as f32
    };
    let of = [0.0, 0.25, 0.5, 1.0].map(share);
    assert!(of[0] < 0.02 && (of[1] - 0.25).abs() < 0.08 && (of[2] - 0.5).abs() < 0.08 && of[3] > 0.98, "{of:?}");
    let sky = face(0.5);
    let now = sky.at(0.0, 0.0, None).expect("a sky");
    assert!(now.colour(way(6.0, 20.0))[0] > 0.3 && now.colour(way(-6.0, 20.0))[0] < 0.02);
    // As much of its light is on the ground.
    let lamp = |phase: f32| face(phase).at(0.0, 0.0, None).expect("a sky").light().moon.map_or(0.0, |l| l.colour[0]);
    assert!((lamp(0.5) / lamp(1.0) - 0.5).abs() < 0.01 && lamp(0.0) == 0.0);
}

#[test]
fn a_moon_lights_the_ground_the_clouds_and_the_haze_as_much_as_it_is_told() {
    let bare = low_moon(|_| ());
    let light = |sky: &Sky| sky.at(0.0, 0.0, None).expect("a sky").light();
    let half = low_moon(|orb| orb.lights.ground = 0.5.into());
    let red = |sky: &Sky| light(sky).moon.map_or(0.0, |l| l.colour[0]);
    assert!((red(&half) / red(&bare) - 0.5).abs() < 1e-3);
    // One that lights nothing leaves the ground to the next.
    let mut two = low_moon(|orb| orb.lights.ground = 0.0.into());
    assert!(light(&two).moon.is_none());
    two.layers.push(Layer::new("other", Kind::Moon(Orb::new(Place::AcrossSun { on: 0.0 }, 2.0))));
    assert!(light(&two).moon.is_some());

    let clouded = |of: f32| {
        let mut sky = low_moon(|orb| orb.lights.clouds = of.into());
        let kind = Clouds { cover: 1.0.into(), moonlit: 0.5.into(), ..Clouds::default() };
        sky.layers.push(Layer::new("clouds", Kind::Clouds(kind)));
        bright(sky.at(0.0, 0.0, None).expect("a sky").colour(way(14.0, 40.0)))
    };
    assert!((clouded(2.0) / clouded(1.0) - 2.0).abs() < 0.05 && clouded(0.0) < clouded(1.0) * 0.01);

    let hazed = low_moon(|orb| orb.lights.haze = true);
    let now = hazed.at(0.0, 0.0, None).expect("a sky");
    let (under, across) = (now.haze(way(0.0, 0.0)), now.haze(way(180.0, 0.0)));
    assert!(under[0] > 0.08 && under[0] > under[2] * 5.0 && across[0] < under[0] * 0.4, "{under:?} {across:?}");
    assert!(bright(light(&hazed).horizon) > 0.01 && bright(light(&bare).horizon) == 0.0);
}

#[test]
fn a_soft_edge_is_as_wide_as_it_says_and_dark_places_have_their_colour() {
    let red = |sky: &Sky, a: f32| sky.at(0.0, 0.0, None).expect("a sky").colour(way(a, 0.0))[0];
    let level = |edge: f32| {
        low_moon(|orb| {
            orb.place = Place::At { azimuth: 0.0.into(), up: 0.0.into() };
            orb.edge = edge.into();
        })
    };
    let (hard, soft) = (Sky { horizon: false, ..level(0.0) }, Sky { horizon: false, ..level(4.0) });
    assert!(red(&hard, 9.0) > 0.99 && red(&hard, 10.5) == 0.0);
    assert!((red(&soft, 10.0) - 0.5).abs() < 0.02 && red(&soft, 11.5) > 0.0 && red(&soft, 12.1) == 0.0);
    assert!(red(&soft, 7.9) > 0.99);

    let grey = crate::Art::from_rgba8(2, 2, &[188u8, 188, 188, 255].repeat(4)).expect("a picture");
    let art = std::collections::BTreeMap::from([("moon.png".to_owned(), grey)]);
    let pictures = crate::Pictures { backdrop: None, art: Some(&art) };
    let mut sky = Sky { horizon: false, ..level(0.0) };
    let Kind::Moon(orb) = &mut sky.layers[0].kind else { panic!("a moon") };
    orb.art = Some("moon.png".into());
    orb.dark = Some([0.0, 0.0, 1.0].into());
    // Half way in linear light, so half of each.
    let c = sky.drawn(0.0, 0.0, pictures).expect("a sky").colour([1.0, 0.0, 0.0]);
    assert!(near(c, [0.5, 0.2, 0.55], 0.02), "{c:?}");
}

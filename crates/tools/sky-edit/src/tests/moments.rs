//! The day, the sky at a moment and its light.

use super::{bright, near, plain, same_way};
use crate::{
    Clock, Clouds, Day, Kind, Layer, Number, Orb, Path, Place, Ring, Sky, Stars, angles, dot, presets, unit, way,
};

fn arc(noon: f32, high: f32, rise: f32) -> Day {
    Day { path: Path::Arc { noon, high, rise }, ..Day::default() }
}

fn moon(place: Place) -> Layer {
    Layer::new("moon", Kind::Moon(Orb { place, size: 4.0.into(), roll: 0.0.into(), lit: true, art: None }))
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
        Layer {
            kind: Kind::Planet(Orb { place: there, size: 20.0.into(), roll: 0.0.into(), lit: false, art: None }),
            ..moon(Place::AcrossSun { on: 0.0 })
        },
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

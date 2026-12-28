//! Skies of ick's own at their hours, as `level_sky.state` answers them, and
//! what a flake and a mist show in each beside the sky behind them.
use super::*;
use crate::own_light::{OwnLight, by_day as day_of, in_mist};

/// A sky's light and its colour just over the horizon, linear.
struct Hour {
    light: OwnLight,
    horizon: [f32; 3],
}

fn hour(lamp: [f32; 3], above: [f32; 3], below: [f32; 3], horizon: [f32; 3]) -> Hour {
    Hour { light: OwnLight { lamp, above, below, through: 1.0 }, horizon }
}

/// 13:00 under a clear sky, its sun 55 degrees up.
fn noon() -> Hour {
    hour([0.988, 0.916, 0.792], [0.154, 0.285, 0.566], [0.173, 0.186, 0.219], [0.481, 0.585, 0.716])
}

/// 13:00 under rain, whose clouds take the sun.
fn wet_noon() -> Hour {
    hour([0.0266, 0.0246, 0.0213], [0.1755, 0.1837, 0.195], [0.0355, 0.0367, 0.0382], [0.196, 0.216, 0.237])
}

/// 18:00 in rain, the sun on the horizon.
fn dusk() -> Hour {
    hour([0.0152, 0.0054, 0.0005], [0.1117, 0.0973, 0.0973], [0.0201, 0.0175, 0.0175], [0.149, 0.159, 0.174])
}

/// 18:50 under a clear sky.
fn late() -> Hour {
    hour([0.0; 3], [0.0016, 0.0032, 0.0066], [0.0003, 0.0006, 0.0012], [0.0063, 0.0068, 0.0079])
}

/// A dim orange moon.
const MOON: OwnLight = OwnLight { lamp: [0.26, 0.12, 0.01], above: [0.02, 0.01, 0.04], below: [0.01, 0.0, 0.0], through: 0.5 };

const SNOW: [f32; 3] = [0.95, 0.96, 0.98];
const RAIN: [f32; 3] = [0.72, 0.76, 0.8];
/// The mist a level gets when one is laid over it.
const MIST: [f32; 3] = [0.3606, 0.4197, 0.4605];

/// The linear light on a thing of `colour` when `lamp` of the sun's comes to
/// the eye from it.
fn lit(colour: [f32; 3], own: &OwnLight, lamp: f32) -> [f32; 3] {
    let sun = in_mist(own);
    std::array::from_fn(|c| colour[c] * (0.5 * (own.above[c] + own.below[c]) + lamp * sun[c]))
}

/// What it shows: with the sky's own curve, and by the exposure alone.
fn both(colour: [f32; 3], own: &OwnLight, lamp: f32) -> [[f32; 3]; 2] {
    let light = lit(colour, own, lamp);
    [light.map(|v| shown(by_day(v, day_of(own)))), light.map(shown)]
}

/// The share of the sun's light a thing that falls gives on, seen away from
/// it (`falling.wgsl`, `air_light`).
const FALLING: f32 = 0.3;

/// The mist's phase times 4 pi (`mist.wgsl`, `mist_phase`).
fn phase(cosine: f32, g: f32) -> f32 {
    (1.0 - g * g) / (1.0 + g * g - 2.0 * g * cosine).powf(1.5)
}

#[test]
fn the_numbers_are_the_shaders() {
    for (name, value) in [("AIR_EXPOSURE", EXPOSURE), ("AIR_GAMMA", GAMMA), ("AIR_KNEE", KNEE)] {
        let line = format!("const {name}: f32 = {value:?};");
        assert!(WGSL.contains(&line), "{line}");
    }
    let falling = include_str!("../falling.wgsl");
    assert!(falling.contains(&format!("({FALLING:?} + 1.5 * towards)")));
}

#[test]
fn light_by_day_is_stored_as_the_sky_has_it_and_never_darker_than_before() {
    let mut last = 0.0;
    for i in 1..350 {
        let light = i as f32 * 0.01;
        let is = shown(by_day(light, 1.0));
        assert!((is - as_sky(light)).abs() < 2e-3, "{light}: {is}");
        assert!(is > last && is < 1.0 && is >= shown(light), "{light}: {is} after {last}");
        last = is;
        let half = shown(by_day(light, 0.5));
        assert!(half >= shown(light) && half <= is);
        assert_eq!(by_day(light, 0.0), light, "no day, not a bit of it");
    }
    assert!((as_sky(0.2) - 0.2f32.powf(1.0 / 2.2)).abs() < 1e-6, "the sky's own gamma under the knee");
}

/// The fault: a white flake at noon was drawn at half of the sky behind it.
#[test]
fn a_flake_at_noon_is_nearly_as_bright_as_the_sky_and_was_not() {
    let sky = noon();
    let [is, was] = both(SNOW, &sky.light, FALLING);
    for c in 0..3 {
        let behind = as_sky(sky.horizon[c]);
        assert!(is[c] > 0.9 * behind && is[c] < 1.05 * behind, "{is:?} on {behind}");
        assert!(was[c] < 0.6 * behind, "{was:?} on {behind}");
    }
    let [rain, _] = both(RAIN, &sky.light, FALLING);
    assert!((0..3).all(|c| rain[c] < is[c] && rain[c] > 0.8 * as_sky(sky.horizon[c])), "{rain:?}");
}

/// Under a deck of cloud a flake has the ground's dark half and the sky's.
#[test]
fn a_flake_under_rain_clouds_is_three_quarters_of_the_sky_and_was_a_fifth() {
    let sky = wet_noon();
    let ([snow, was], [rain, _]) = (both(SNOW, &sky.light, FALLING), both(RAIN, &sky.light, FALLING));
    for c in 0..3 {
        let behind = as_sky(sky.horizon[c]);
        assert!(snow[c] > 0.7 * behind && snow[c] < behind, "{snow:?} on {behind}");
        assert!(rain[c] > 0.62 * behind && rain[c] < snow[c], "{rain:?} on {behind}");
        assert!(was[c] < 0.22 * behind, "{was:?} on {behind}");
    }
}

#[test]
fn dusk_is_no_brighter_than_its_sky_and_night_is_as_it_was() {
    let sky = dusk();
    let [snow, _] = both(SNOW, &sky.light, FALLING);
    assert!((0..3).all(|c| snow[c] < 0.75 * as_sky(sky.horizon[c])), "{snow:?}");
    for own in [late().light, MOON] {
        assert_eq!(day_of(&own), 0.0);
        for (colour, lamp) in [(SNOW, 1.8), (RAIN, FALLING), (MIST, 1.0)] {
            let [is, was] = both(colour, &own, lamp);
            assert_eq!(is, was);
        }
    }
    assert_eq!([noon(), wet_noon(), dusk()].map(|h| day_of(&h.light)), [1.0; 3]);
}

/// Mist over ground at noon, seen level with the sun behind the eye: it has
/// all of the sun's light (a picture of it had 38, 48 and 62 of 255 by the
/// exposure alone, and 13, 22 and 38 are the sky's), and by the sky's curve it
/// is as pale as it was made.
#[test]
fn mist_under_a_high_sun_is_pale_and_was_dark_with_all_of_its_sun() {
    let sky = noon();
    let away = phase(-0.473, 0.5);
    let [is, was] = both(MIST, &sky.light, away);
    let [shade, dark] = both(MIST, &sky.light, 0.0);
    for (c, (pictured, by_sky)) in [(38.0, 13.0), (48.0, 22.0), (62.0, 38.0)].into_iter().enumerate() {
        assert!((was[c] * 255.0 - pictured).abs() < 3.0, "{was:?}");
        assert!((dark[c] * 255.0 - by_sky).abs() < 1.5, "{dark:?}");
        let behind = as_sky(sky.horizon[c]);
        assert!(is[c] > 0.6 * behind && is[c] < behind, "{is:?} on {behind}");
        assert!(is[c] > 1.2 * shade[c], "shafts show in it: {is:?} and {shade:?}");
    }
    let [towards, _] = both(MIST, &sky.light, phase(0.5, 0.5));
    assert!((0..3).all(|c| towards[c] > is[c] && towards[c] < 1.05 * as_sky(sky.horizon[c])), "{towards:?}");
}

/// The sky's light on a cloud stores at least as bright as the sky it is of.
#[test]
fn the_clouds_have_the_skys_light_as_the_air_has() {
    use crate::clouds::light::{seen_as_sky, tone};
    for light in [0.1, 0.2, 0.3, 0.5, 0.7] {
        let cloud = tone(light * seen_as_sky(light, 1.0));
        let air = shown(by_day(light, 1.0));
        assert!((cloud - air).abs() < 0.07, "{light}: {cloud} and {air}");
        assert!(shown(light) < 0.75 * cloud, "{light}: and by the exposure alone it had not");
    }
}

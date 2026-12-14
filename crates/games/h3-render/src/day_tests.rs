//! The Halo 3 day: the turn, the texel's light under the live light and
//! the header's words.

use super::*;

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-5
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = dot(v, v).sqrt();
    v.map(|x| x / l)
}

/// A texel whose dominant light points along `d` at intensity `i`
/// (`lights_tests::texel`).
fn texel(d: [f32; 3], i: f32) -> [[f32; 4]; 4] {
    [[0.5, 0.5, 0.5, i], [-d[1], -d[1], -d[1], i], [d[2], d[2], d[2], i], [-d[0], -d[0], -d[0], 0.0]]
}

/// The turn takes `a` to `b`, keeps lengths, leaves `d` alone when `a` is
/// `b`, and takes `-a`'s side when they are opposite.
#[test]
fn the_turn_takes_the_tag_sun_to_the_live_light() {
    let a = unit([0.3, 0.2, 0.9]);
    let b = unit([-0.6, 0.1, 0.4]);
    let t = turn(a, a, b);
    assert!((0..3).all(|i| close(t[i], b[i])), "{t:?}");
    let d = unit([0.5, -0.4, 0.3]);
    let td = turn(d, a, b);
    assert!(close(dot(td, td), 1.0));
    assert!(close(dot(td, b), dot(d, a)), "angles to the sun are kept");
    assert_eq!(turn(d, a, a), d);
    let o = turn(a, a, a.map(|v| -v));
    assert!((0..3).all(|i| close(o[i], -a[i])), "{o:?}");
}

/// At the tag's sun, lit, at full strength and white, the texel is
/// retail's, as `lights::sun_live` has it at the tag.
#[test]
fn at_the_tag_sun_the_texel_is_retail() {
    let sun = unit([0.2, 0.1, 1.0]);
    let t = texel(sun, 2.0);
    let n = [0.0, 0.0, 1.0];
    let e = [3.0, 2.0, 1.0];
    let got = lit(e, &t, n, sun, sun, 1.0, 1.0, [1.0; 3], [1.0; 3]);
    assert!((0..3).all(|c| close(got[c], e[c])), "{got:?}");
    let shade = lit(e, &t, n, sun, sun, 0.0, 1.0, [1.0; 3], [1.0; 3]);
    let reference = crate::lights::sun_live(&t, n, sun, 0.0, 1.0);
    assert!((0..3).all(|c| close(shade[c], e[c] + reference[c])), "{shade:?} vs {reference:?}");
}

/// The baked sun turns with the live one: a floor lit by a high sun loses
/// most of it to a low sun, and a wall facing the low sun gains it.
#[test]
fn the_baked_sun_turns_with_the_live_sun() {
    let high = [0.0, 0.0, 1.0];
    let low = unit([1.0, 0.0, 0.1]);
    let t = texel(high, 2.0);
    let e = [4.0; 3];
    let floor = lit(e, &t, [0.0, 0.0, 1.0], high, low, 1.0, 1.0, [1.0; 3], [1.0; 3]);
    let wall = lit(e, &t, [1.0, 0.0, 0.0], high, low, 1.0, 1.0, [1.0; 3], [1.0; 3]);
    let at_tag = lit(e, &t, [1.0, 0.0, 0.0], high, high, 1.0, 1.0, [1.0; 3], [1.0; 3]);
    assert!(floor[0] < e[0], "the floor dims: {floor:?}");
    assert!(wall[0] > at_tag[0], "the wall brightens: {wall:?} vs {at_tag:?}");
}

/// At night (no light) the texel keeps its sky light times the tint and
/// none of its sun.
#[test]
fn at_night_the_sun_goes_and_the_sky_dims() {
    let sun = [0.0, 0.0, 1.0];
    let t = texel(sun, 2.0);
    let n = [0.0, 0.0, 1.0];
    let e = [4.0; 3];
    let day = lit(e, &t, n, sun, sun, 1.0, 1.0, [1.0; 3], [1.0; 3]);
    let night = lit(e, &t, n, sun, sun, 1.0, 0.0, [1.0; 3], [0.1; 3]);
    let shade = crate::lights::sun_live(&t, n, sun, 0.0, 1.0);
    let sky = e[0] + shade[0];
    assert!(close(night[0], 0.1 * sky), "{night:?}, sky {sky}");
    assert!(night[0] < day[0]);
}

/// The words are all zero with no day, and carry the suns and the tint
/// with `day_from.w` 1 with one.
#[test]
fn the_words_are_off_without_a_day() {
    assert_eq!(Day::words(None), [[0.0; 4]; 3]);
    let d = Day { from: [0.0, 0.0, 1.0], to_sun: [1.0, 0.0, 0.0], tint: [0.5, 0.4, 0.3] };
    let w = Day::words(Some(d));
    assert_eq!(w[0], [0.0, 0.0, 1.0, 1.0]);
    assert_eq!(w[1], [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(w[2], [0.5, 0.4, 0.3, 0.0]);
}

#[test]
fn baked_static_occlusion_hands_over_to_the_moving_sun() {
    let from = [-0.7631295, 0.06676493, 0.6427877];
    let weight = |to_sun| Day::words(Some(Day { from, to_sun, tint: [1.0; 3] }))[1][3];
    assert_eq!(weight(from), 0.0);
    let a = (0.5 * native_render::sun_world::REDRAW_ANGLE_DEG).to_radians();
    let half = Day { from: [0.0, 0.0, 1.0], to_sun: [a.sin(), 0.0, a.cos()], tint: [1.0; 3] };
    assert!(close(Day::words(Some(half))[1][3], 0.5));
    assert_eq!(weight([0.0, 1.0, 0.0]), 1.0);
}

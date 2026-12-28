use super::*;

const EYE: Eye = Eye { at: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], fov: 1.0 };

/// One sheet whose layers fall at 4 units a second, in still air.
fn rain() -> Tag {
    let plate = Plate {
        at: SPACED,
        speed: [[0.0, 0.0, -4.0]; 3],
        scale: [0.1; 3],
        near: 1.0,
        far: 9.0,
        opacity: [0.5; 3],
        mass: [0.0; 3],
        forward: false,
        by_depth: false,
    };
    Tag { air: Air::default(), plates: vec![plate] }
}

/// The first sheet after each of `eyes`, a twentieth of a second apart.
fn after(tag: &Tag, eyes: &[Eye]) -> Vec<Sheet> {
    let mut moving = Moving::new(tag);
    eyes.iter().map(|eye| moving.step(tag, eye, 0.05).next().unwrap()).collect()
}

/// How far a number of pictures went, over the seam the short way.
fn went(from: f32, to: f32) -> f32 {
    (to - from + 0.5).rem_euclid(1.0) - 0.5
}

fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 1e-3, "{a} is not {b}");
}

/// Down the view is up its pictures: the picture's rows go down the view, and
/// a sheet that shows a higher row is one that has come down.
#[test]
fn rain_comes_down_at_the_speed_of_the_tag() {
    let now = after(&rain(), &[EYE; 2]);
    for layer in 0..3 {
        near(went(now[0].scroll[layer][1], now[1].scroll[layer][1]), -4.0 * 0.05 * 0.1);
        near(went(now[0].scroll[layer][0], now[1].scroll[layer][0]), 0.0);
    }
}

#[test]
fn it_stays_in_the_world_when_the_eye_goes_aside() {
    let mut tag = rain();
    tag.plates[0].speed = [[0.0; 3]; 3];
    // To the right, with x forward and z up, is -y.
    let aside = Eye { at: [0.0, -0.5, 0.0], ..EYE };
    let now = after(&tag, &[EYE, aside]);
    near(went(now[0].scroll[0][0], now[1].scroll[0][0]), 0.5 * 0.1);
    near(went(now[0].scroll[0][1], now[1].scroll[0][1]), 0.0);
}

#[test]
fn a_layer_comes_nearer_as_the_eye_goes_forward_and_is_not_seen_as_it_turns_over() {
    let mut tag = rain();
    (tag.plates[0].forward, tag.plates[0].by_depth) = (true, true);
    let ahead = |x: f32| Eye { at: [x, 0.0, 0.0], ..EYE };
    let now = after(&tag, &[ahead(0.0), ahead(1.0), ahead(2.0)]);
    // The middle layer is half way, where it is seen whole.
    near(now[0].seen[1], 0.5);
    assert!(now[1].size[1] < now[0].size[1]);
    // The first was a quarter in and two of eight units bring it to the eye.
    assert!(now[2].seen[0] < 0.01, "{:?}", now[2]);
}

#[test]
fn wind_leans_the_rain_and_makes_it_no_faster() {
    let mut tag = rain();
    tag.air = Air { wind: [0.0, 1.0, 0.0], least: 1.0, most: 1.0, ..Air::default() };
    let mut moving = Moving::new(&tag);
    for _ in 0..40 {
        moving.step(&tag, &EYE, 0.05).next().unwrap();
    }
    let [_, y, _] = moving.plates[0].speed[0];
    assert!(y > 1.0, "{y}");
    assert!(long(moving.plates[0].speed[0]) <= 4.001);
}

#[test]
fn nothing_it_is_given_makes_a_number_that_cannot_be_drawn() {
    let mut tag = rain();
    tag.plates[0].scale = [0.0, f32::MIN_POSITIVE, 1e20];
    tag.plates[0].far = tag.plates[0].near;
    tag.plates[0].forward = true;
    let far = Eye { at: [1e30, -1e30, 1e30], ..EYE };
    for sheet in after(&tag, &[EYE, far, EYE, far]) {
        let all = sheet.scroll.iter().flatten().chain(&sheet.size).chain(&sheet.seen);
        assert!(all.into_iter().all(|v| v.is_finite()), "{sheet:?}");
    }
}

#[test]
fn a_tag_is_read_where_the_game_reads_it() {
    let mut root = vec![0; ROOT];
    let mut element = vec![0; ELEMENT];
    let put = |of: &mut Vec<u8>, at: usize, v: f32| of[at..at + 4].copy_from_slice(&v.to_le_bytes());
    put(&mut root, 0x28, 3.0);
    put(&mut root, 0x9c, 0.5);
    for (at, v) in [(0x2c, -6.0), (0x48, 2.0), (0x78, 1.0), (0x7c, 5.0), (0x88, 0.25), (0xc4, 7.0)] {
        put(&mut element, at, v);
    }
    element[0x94] = 0b111;
    let tag = Tag::read(&root, &element).unwrap();
    assert_eq!((tag.air.most, tag.air.gravity), (3.0, 0.5));
    let [plate] = tag.plates[..] else { panic!("one sheet") };
    assert_eq!(plate.speed[0], [0.0, 0.0, -6.0]);
    assert_eq!((plate.scale[0], plate.near, plate.far, plate.opacity[0], plate.mass[2]), (2.0, 1.0, 5.0, 0.25, 7.0));
    assert_eq!((plate.at, plate.forward, plate.by_depth), (SPACED, true, true));
    assert!(Tag::read(&root[..0x60], &element).is_none());
    assert!(Tag::read(&root, &element[1..]).is_none());
}

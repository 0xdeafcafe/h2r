use super::*;

fn blob(a: f32, b: f32) -> Vec<u8> {
    let mut v = vec![1u8, 0x35, 0, 0];
    v.extend(a.to_be_bytes());
    v.extend(b.to_be_bytes());
    v.resize(32, 0);
    v
}

/// The assault rifle's flash lifespan, `0x35 .. 0.1 0.115`, reads as its
/// two floats, in either order; short or non-number bytes give none.
#[test]
fn a_function_s_range_is_its_two_words() {
    assert_eq!(range(&blob(0.1, 0.115)), Some([0.1, 0.115]));
    assert_eq!(range(&blob(0.115, 0.1)), Some([0.1, 0.115]));
    assert_eq!(range(&[1, 0x35, 0, 0]), None);
    assert_eq!(range(&blob(f32::NAN, 1.0)), None);
}

/// The flash's emission rate holds 14.7 to 15 at `+0x10`, its output words
/// zero; a rate with output words keeps them.
#[test]
fn a_rate_falls_back_to_the_input_range() {
    let mut v = vec![1u8, 0x34, 0, 0];
    v.extend([0u8; 12]);
    v.extend(14.7f32.to_be_bytes());
    v.extend(15.0f32.to_be_bytes());
    assert_eq!(rate_range(&v), Some([14.7, 15.0]));
    assert_eq!(rate_range(&blob(2.0, 4.0)), Some([2.0, 4.0]));
}

#[test]
fn additive_blends_pick_the_additive_stem() {
    assert_eq!(blend_code("add_src_times_srcalpha"), 3);
    assert_eq!(blend_code("additive"), 3);
    assert_eq!(blend_code("alpha_blend"), 0);
    assert_eq!(blend_code("pre_multiplied_alpha"), 0);
    assert_eq!(blend_code("multiply"), 0);
}

fn flash() -> Emitter {
    Emitter {
        start: [1.0, 1.0],
        rate: [14.7, 15.0],
        lifespan: [0.1, 0.115],
        velocity: [0.0, 0.0],
        size: [0.0625, 0.05],
        scale: [1.0, 1.0],
        alpha: 1.0,
    }
}

/// The flash: one starting particle and a rate over one tick is one
/// particle; the size is the middle of its range times the scales; the
/// lifespan carries.
#[test]
fn the_muzzle_flash_is_one_particle_of_its_size_and_life() {
    let key = TagKey::new(FourCC(*b"prt3"), "halo3\\fx\\flash");
    let s = spec(&flash(), &key, 3, 1.0 / 30.0, 0).unwrap();
    assert_eq!(s.prt3, key);
    assert_eq!(s.effect.count, [1, 1]);
    assert!((s.effect.radius[0] - 0.05625).abs() < 1e-6);
    assert_eq!(s.part.lifespan, [0.1, 0.115]);
    assert_eq!(s.part.blend, 3);
    assert_eq!(s.effect.tint[0][0], 1.0);
}

/// A longer event spawns its rate over its length; a system that emits
/// nothing or has no size is left out with its reason.
#[test]
fn rate_over_the_event_and_empty_systems() {
    let key = TagKey::new(FourCC(*b"prt3"), "p");
    let mut e = flash();
    e.start = [0.0; 2];
    e.rate = [30.0, 30.0];
    assert_eq!(spec(&e, &key, 0, 1.0, 2).unwrap().effect.count, [30, 30]);
    assert_eq!(spec(&e, &key, 0, 1.0, 2).unwrap().effect.location, 2);
    e.rate = [0.0; 2];
    assert!(spec(&e, &key, 0, 1.0, 0).unwrap_err().contains("no particles"));
    let mut e = flash();
    e.size = [0.0; 2];
    assert!(spec(&e, &key, 0, 1.0, 0).unwrap_err().contains("size"));
}

/// A sheet of two frames shows its first; one picture shows whole.
#[test]
fn a_sheet_shows_its_first_frame() {
    let sheet = [[2.0, 0.0, 0.0, 0.0], [0.5, 0.0, 0.5, 1.0], [0.0, 0.0, 0.5, 1.0]];
    assert_eq!(first_frame(&sheet), Some([0.5, 1.0, 0.0, 1.0]));
    assert_eq!(first_frame(&[[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 1.0]]), None);
    assert_eq!(first_frame(&[]), None);
}

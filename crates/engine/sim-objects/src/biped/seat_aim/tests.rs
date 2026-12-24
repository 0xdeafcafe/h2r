//! The seat aim's Rust callees on a fake guest: the axes test `a74c0`
//! (with `a0190` and `a0200`) and the transition function `17ca10` at their
//! edges. The differential against the lifted originals is `sim_bridge`'s
//! `the_typed_seat_aim_matches_df380`.

use super::axes::{self, valid_axes, valid_cmp, valid_normal, within};
use super::curve::{self, Transition, clamp_unit, transition};
use crate::damage::guest::fake::Mem;
use crate::damage::guest::{GuestMem, IMAGE_ONE};

const A: u32 = 0x9000;
const B: u32 = 0x9100;

/// The image constants both kernels read, at retail's values. The fake
/// already holds one.
fn mem() -> Mem {
    let mut m = Mem::new();
    m.write_u32(axes::global::TOLERANCE, 0x3a83_126f);
    m.write_u32(curve::global::SCALE, 0x447f_c000);
    m.write_u32(curve::global::BIAS, 0x3dcc_cccd);
    m.write_u32(curve::global::BYTE, 0x3b80_8081);
    m
}

fn vec3(m: &mut Mem, at: u32, v: [f32; 3]) {
    for (i, c) in v.into_iter().enumerate() {
        m.put_f32(at + 4 * i as u32, c);
    }
}

fn pair(a: [f32; 3], b: [f32; 3]) -> u32 {
    let mut m = mem();
    vec3(&mut m, A, a);
    vec3(&mut m, B, b);
    valid_axes(&m, A, B)
}

#[test]
fn two_unit_axes_at_right_angles_pass() {
    assert_eq!(pair([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]), 1);
    assert_eq!(pair([0.0, 0.0, -1.0], [0.0, 1.0, 0.0]), 1);
    assert_eq!(pair([1.0, 0.0, 0.0], [1.0, 0.0, 0.0]), 0, "parallel");
}

#[test]
fn either_length_off_by_the_tolerance_fails() {
    // 1.0004^2 - 1 is about 0.0008, 1.0006^2 - 1 about 0.0012.
    assert_eq!(pair([1.0004, 0.0, 0.0], [0.0, 1.0, 0.0]), 1);
    assert_eq!(pair([1.0006, 0.0, 0.0], [0.0, 1.0, 0.0]), 0);
    assert_eq!(pair([1.0, 0.0, 0.0], [0.0, 1.0006, 0.0]), 0);
    assert_eq!(pair([0.0, 0.0, 0.0], [0.0, 1.0, 0.0]), 0, "a zero vector");
}

#[test]
fn the_dot_product_must_be_strictly_inside_the_tolerance() {
    let tol = f32::from_bits(0x3a83_126f);
    // The second vector's length is within tolerance; the dot is exactly
    // the tolerance, which `fcomip; jbe` refuses.
    assert_eq!(pair([1.0, 0.0, 0.0], [tol, 1.0, 0.0]), 0);
    assert_eq!(pair([1.0, 0.0, 0.0], [-tol, 1.0, 0.0]), 0);
    assert_eq!(pair([1.0, 0.0, 0.0], [0.0009, 1.0, 0.0]), 1);
}

#[test]
fn a_nan_or_an_infinity_fails() {
    assert_eq!(pair([f32::NAN, 0.0, 0.0], [0.0, 1.0, 0.0]), 0);
    assert_eq!(pair([1.0, 0.0, 0.0], [0.0, f32::INFINITY, 0.0]), 0);
    assert_eq!(pair([1.0, 0.0, 0.0], [0.0, 1.0, f32::NAN]), 0);
}

/// Table 5 with byte `i` at `i * 7`, and the last byte 255.
fn curve_mem() -> Mem {
    let mut m = mem();
    let table = curve::global::SHAPES + (5 << 10);
    for i in 0..0x3ff {
        m.write_u8(table + i, (i * 7) as u8);
    }
    m.write_u8(table + 0x3ff, 255);
    m
}

fn byte(i: u32) -> f32 {
    f32::from((i * 7) as u8) * f32::from_bits(0x3b80_8081)
}

#[test]
fn sub_type_zero_clamps_and_keeps_eax() {
    let m = curve_mem();
    assert_eq!(transition(&m, 0x1234_0000, 2.0), Transition { value: 1.0, eax: 0x1234_0000 });
    assert_eq!(transition(&m, 0, -1.0), Transition { value: 0.0, eax: 0 });
    assert_eq!(transition(&m, 0, 0.25), Transition { value: 0.25, eax: 0 });
    assert_eq!(transition(&m, 0, -0.0).value.to_bits(), (-0.0f32).to_bits(), "-0 passes the clamp");
}

#[test]
fn the_table_is_blended_between_neighbours() {
    let m = curve_mem();
    // 0 indexes round(-0.1) = 0, with no fraction.
    let r = transition(&m, 5, 0.0);
    assert_eq!(r, Transition { value: byte(0), eax: 7 });
    // 0.5 scales to 511.5: bytes 511 and 512, half each.
    let r = transition(&m, 5, 0.5);
    let want = byte(511) * 0.5 + byte(512) * 0.5;
    assert_eq!(r.value, want.clamp(0.0, 1.0));
    assert_eq!(r.eax, u32::from((512 * 7) as u8));
}

#[test]
fn the_top_index_takes_its_byte_alone_and_clamps() {
    let m = curve_mem();
    // 1.0 scales to 1023: index round(1022.9) = 3ffh. 255/255 clamps to 1.
    assert_eq!(transition(&m, 5, 1.0), Transition { value: 1.0, eax: 255 });
    assert_eq!(transition(&m, 5, 7.0), Transition { value: 1.0, eax: 255 }, "the input clamps first");
}

#[test]
fn a_nan_reads_index_zero_and_stays_nan() {
    let m = curve_mem();
    // `fistp` of a NaN stores 80000000h: index 0. The blend carries the NaN.
    let r = transition(&m, 5, f32::NAN);
    assert!(r.value.is_nan());
    assert_eq!(r.eax, 7);
}

#[test]
fn a_negative_sub_type_reads_below_the_first_table() {
    let mut m = curve_mem();
    let table = curve::global::SHAPES.wrapping_sub(0x400);
    m.write_u8(table, 51);
    m.write_u8(table + 1, 102);
    let r = transition(&m, 0xffff, 0.0);
    assert_eq!(r, Transition { value: 51.0 * f32::from_bits(0x3b80_8081), eax: 102 });
}

#[test]
fn the_difference_test_is_strict_and_refuses_a_nan() {
    let m = mem();
    let tol = f32::from_bits(0x3a83_126f);
    assert!(valid_cmp(&m, 1.0, 1.0));
    assert!(valid_cmp(&m, 0.0009, 0.0));
    assert!(!valid_cmp(&m, tol, 0.0), "the tolerance itself fails");
    assert!(!valid_cmp(&m, 0.0, tol));
    assert!(!valid_cmp(&m, f32::NAN, 0.0));
    assert!(!valid_cmp(&m, f32::INFINITY, f32::INFINITY), "inf - inf is a NaN");
}

#[test]
fn a_normal_is_within_the_tolerance_of_unit_length() {
    let mut m = mem();
    vec3(&mut m, A, [0.6, 0.0, 0.8]);
    assert!(valid_normal(&m, A));
    vec3(&mut m, A, [0.6, 0.0, 0.81]);
    assert!(!valid_normal(&m, A));
    // The test reads one from the image, not a literal.
    m.put_f32(IMAGE_ONE, 0.5);
    vec3(&mut m, A, [0.5, 0.5, 0.0]);
    assert!(valid_normal(&m, A));
}

#[test]
fn the_clamp_keeps_minus_zero_and_a_nan_and_reads_one_from_the_image() {
    let mut m = mem();
    assert_eq!(clamp_unit(&m, -0.5), 0.0);
    assert_eq!(clamp_unit(&m, 2.0), 1.0);
    assert_eq!(clamp_unit(&m, 0.25), 0.25);
    assert_eq!(clamp_unit(&m, -0.0).to_bits(), (-0.0f32).to_bits());
    assert_eq!(clamp_unit(&m, f32::NAN).to_bits(), f32::NAN.to_bits());
    m.put_f32(IMAGE_ONE, 0.5);
    assert_eq!(clamp_unit(&m, 0.75), 0.5);
}

#[test]
fn the_shared_test_reads_the_tolerance_only_for_a_finite_difference() {
    let unread = || -> Result<f32, &'static str> { panic!("tolerance read for a non-finite difference") };
    assert_eq!(within(f32::NAN, 0.0, unread), Ok(false));
    assert_eq!(within(f32::INFINITY, 0.0, unread), Ok(false));
    assert_eq!(within(1.0, 1.0, || Err("fault")), Err("fault"), "the caller's fault comes back");
    assert_eq!(within(1.0005, 1.0, || Ok::<_, &str>(0.001)), Ok(true));
    assert_eq!(axes::dot([1.0, 2.0, 3.0], [4.0, 5.0, 6.0]), 32.0);
    assert_eq!(axes::length_squared([1.0, 2.0, 2.0]), 9.0);
}

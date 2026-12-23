//! The seat aim's Rust callees on a fake guest: the axis test `a74c0` and
//! the curve `17ca10` at their edges. The differential against the lifted
//! originals is `sim_bridge`'s `the_typed_seat_aim_matches_df380`.

use super::axes::{self, orthonormal};
use super::curve::{self, Shape, shape};
use crate::damage::guest::GuestMem;
use crate::damage::guest::fake::Mem;

const A: u32 = 0x9000;
const B: u32 = 0x9100;

/// The image constants both kernels read, at retail's values.
fn mem() -> Mem {
    let mut m = Mem::new();
    m.write_u32(axes::global::ONE, 0x3f80_0000);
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
    orthonormal(&m, A, B)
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
    assert_eq!(shape(&m, 0x1234_0000, 2.0), Shape { value: 1.0, eax: 0x1234_0000 });
    assert_eq!(shape(&m, 0, -1.0), Shape { value: 0.0, eax: 0 });
    assert_eq!(shape(&m, 0, 0.25), Shape { value: 0.25, eax: 0 });
    assert_eq!(shape(&m, 0, -0.0).value.to_bits(), (-0.0f32).to_bits(), "-0 passes the clamp");
}

#[test]
fn the_table_is_blended_between_neighbours() {
    let m = curve_mem();
    // 0 indexes round(-0.1) = 0, with no fraction.
    let r = shape(&m, 5, 0.0);
    assert_eq!(r, Shape { value: byte(0), eax: 7 });
    // 0.5 scales to 511.5: bytes 511 and 512, half each.
    let r = shape(&m, 5, 0.5);
    let want = byte(511) * 0.5 + byte(512) * 0.5;
    assert_eq!(r.value, want.clamp(0.0, 1.0));
    assert_eq!(r.eax, u32::from((512 * 7) as u8));
}

#[test]
fn the_top_index_takes_its_byte_alone_and_clamps() {
    let m = curve_mem();
    // 1.0 scales to 1023: index round(1022.9) = 3ffh. 255/255 clamps to 1.
    assert_eq!(shape(&m, 5, 1.0), Shape { value: 1.0, eax: 255 });
    assert_eq!(shape(&m, 5, 7.0), Shape { value: 1.0, eax: 255 }, "the input clamps first");
}

#[test]
fn a_nan_reads_index_zero_and_stays_nan() {
    let m = curve_mem();
    // `fistp` of a NaN stores 80000000h: index 0. The blend carries the NaN.
    let r = shape(&m, 5, f32::NAN);
    assert!(r.value.is_nan());
    assert_eq!(r.eax, 7);
}

#[test]
fn a_negative_sub_type_reads_below_the_first_table() {
    let mut m = curve_mem();
    let table = curve::global::SHAPES.wrapping_sub(0x400);
    m.write_u8(table, 51);
    m.write_u8(table + 1, 102);
    let r = shape(&m, 0xffff, 0.0);
    assert_eq!(r, Shape { value: 51.0 * f32::from_bits(0x3b80_8081), eax: 102 });
}

use super::*;
use crate::function_eval::constant::{BYTE, ZERO};
use guest_layout::memory::FlatMemory;

const CW: u16 = 0x027f;
const MXCSR: u32 = 0x1f80;
const MODEL: u32 = 0x004c_0000;
const BLOBS: u32 = 0x004c_2000;
const STATE: u32 = 0x004c_3000;
const AXIS_VECTOR: u32 = 0x004c_4000;

fn f(v: f32) -> u32 {
    v.to_bits()
}

fn put3(m: &mut FlatMemory, at: u32, v: [f32; 3]) {
    for (i, c) in v.into_iter().enumerate() {
        m.set_u32(at + 4 * i as u32, f(c)).unwrap();
    }
}

/// A property of input `input`, the identity mapped to `lo..hi`.
fn property(m: &mut FlatMemory, at: u32, input: i16, lo: f32, hi: f32) {
    let blob = BLOBS + (at & 0xfff) * 0x10;
    m.set_u16(at, input as u16).unwrap();
    m.set_u16(at + 2, 0).unwrap();
    m.set_u16(at + 4, 0).unwrap();
    m.set_u16(at + 6, u16::MAX).unwrap();
    m.set_u32(at + 8, 1).unwrap();
    m.set_u32(at + 0xc, blob).unwrap();
    m.set_u8(blob, 0).unwrap();
    m.set_u8(blob + 1, 0).unwrap();
    m.set_u32(blob + 4, f(lo)).unwrap();
    m.set_u32(blob + 8, f(hi)).unwrap();
}

/// A model of `class` whose spin property is `angle` (its input 0 is 0, so
/// the property is its low end) and whose scales are all 1, with the view
/// looking along +y with +z up and the spin axes +z.
fn world(class: u32, angle: f32) -> FlatMemory {
    let mut m = FlatMemory::new(0x0041_0000, 0x0012_0000);
    for (at, v) in [(ONE, 1.0), (ZERO, 0.0), (BYTE, 0.5), (ANGLE, std::f32::consts::PI / 128.0)] {
        m.set_u32(at, f(v)).unwrap();
    }
    m.set_u32(MODEL + 4, class).unwrap();
    property(&mut m, MODEL + SPIN, 0, angle, angle);
    for at in SCALE {
        property(&mut m, MODEL + at, 0, 1.0, 1.0);
    }
    put3(&mut m, FORWARD, [0.0, 1.0, 0.0]);
    put3(&mut m, UP, [0.0, 0.0, 1.0]);
    put3(&mut m, AXIS_VECTOR, [0.0, 0.0, 1.0]);
    m.set_u32(AXIS_A, AXIS_VECTOR).unwrap();
    m.set_u32(AXIS_B, AXIS_VECTOR).unwrap();
    m
}

fn particle(size: f32, axis: [f32; 3]) -> Emitted {
    Emitted {
        particle: 0,
        position: [f(3.0), f(4.0), f(5.0)],
        axis: axis.map(f),
        size: f(size),
        tint: [f(0.25), f(0.5), f(0.75), f(1.0)],
        inputs: [0; 16],
        cached: 0,
        words: 0,
        packed: 0,
        lane: 0,
    }
}

fn ops() -> Ops {
    Ops(Sse { mxcsr: MXCSR })
}

#[test]
fn no_turn_is_the_identity_and_a_quarter_turn_takes_x_to_y() {
    let mut o = ops();
    for form in [Axis::A, Axis::B] {
        let none = o.rotation(form, [0.0, 0.0, 1.0], 0.0, 1.0, 1.0).unwrap();
        assert_eq!(none, [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0], "{form:?}");
        // The columns are the images of the axes: x goes to y, y to -x.
        let quarter = o.rotation(form, [0.0, 0.0, 1.0], 1.0, 0.0, 1.0).unwrap();
        assert_eq!(quarter, [0.0, 1.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 1.0], "{form:?}");
    }
}

#[test]
fn the_two_spin_cases_associate_the_xy_product_differently() {
    // The cases keep the code's association: `vy * (1 - c)` then `vx`, or
    // `(1 - c) * vx` then `vy`.
    let mut o = ops();
    let (v, s, c) = ([0.3f32, 0.7, 0.1], 0.6f32, 0.8f32);
    let a = o.rotation(Axis::A, v, s, c, 1.0).unwrap();
    let b = o.rotation(Axis::B, v, s, c, 1.0).unwrap();
    let omc = 1.0f32 - c;
    let xy_a = (v[1] * omc) * v[0];
    let xy_b = (omc * v[0]) * v[1];
    assert_eq!(a[3], xy_a - v[2] * s);
    assert_eq!(b[3], xy_b - v[2] * s);
    assert_eq!(a[1], v[2] * s + xy_a);
    assert_eq!(b[1], v[2] * s + xy_b);
    assert_eq!(a[4], b[4], "the rest agree");
}

#[test]
fn the_perpendicular_follows_the_smallest_component() {
    let mut s = Sse { mxcsr: MXCSR };
    // Smallest x (and no smaller): (0, z, -y).
    assert_eq!(perpendicular(&mut s, [1.0, 2.0, 3.0]).unwrap(), [0.0, 3.0, -2.0]);
    assert_eq!(perpendicular(&mut s, [0.0, 0.0, 1.0]).unwrap(), [0.0, 1.0, 0.0]);
    // Smaller y than x, z the larger of the others: (-z, 0, x).
    assert_eq!(perpendicular(&mut s, [3.0, 1.0, 2.0]).unwrap(), [-2.0, 0.0, 3.0]);
    // Smallest z: (y, -x, 0).
    assert_eq!(perpendicular(&mut s, [3.0, 2.0, 1.0]).unwrap(), [2.0, -3.0, 0.0]);
}

#[test]
fn the_view_facing_basis_is_the_negated_forward_and_the_up() {
    let m = world(0, 0.0);
    let b = basis(&mut ops(), &m, 0, [0.0; 3], CW).unwrap();
    assert_eq!(b, [0.0, -1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
}

#[test]
fn the_axis_basis_normalises_the_axis_and_crosses_it_with_a_perpendicular() {
    let m = world(1, 0.0);
    for class in [1, 2] {
        let b = basis(&mut ops(), &m, class, [0.0, 0.0, 2.0], CW).unwrap();
        assert_eq!(b, [0.0, 1.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 1.0], "class {class}");
    }
}

#[test]
fn the_vertical_basis_is_about_the_view() {
    let m = world(3, 0.0);
    for class in [3, 4] {
        let b = basis(&mut ops(), &m, class, [0.0; 3], CW).unwrap();
        assert_eq!(b, [0.0, 1.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 1.0], "class {class}");
    }
}

#[test]
fn a_view_facing_particle_is_its_basis_times_the_size_with_the_position() {
    let m = world(0, 0.0);
    let p = place(&m, MXCSR, CW, MODEL, STATE, &particle(2.0, [0.0; 3])).unwrap();
    assert_eq!(p.rows, [[0.0, 2.0, 0.0, 3.0], [-2.0, 0.0, 0.0, 4.0], [0.0, 0.0, 2.0, 5.0]]);
    assert_eq!(p.tint, [0.5, 0.75, 1.0, 0.25], "red, green, blue, alpha");
}

#[test]
fn the_spin_turns_the_particle_by_the_angle_property_times_pi_over_128() {
    // 64 steps of pi / 128 is a quarter turn about +z.
    let m = world(0, 64.0);
    let p = place(&m, MXCSR, CW, MODEL, STATE, &particle(1.0, [0.0; 3])).unwrap();
    let basis = [0.0, -1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
    let quarter = [0.0, 1.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
    let want = mat3_mul(&basis, &quarter);
    let got = [
        p.rows[0][0], p.rows[1][0], p.rows[2][0], p.rows[0][1], p.rows[1][1], p.rows[2][1], p.rows[0][2], p.rows[1][2],
        p.rows[2][2],
    ];
    for (g, w) in got.iter().zip(want) {
        assert!((g - w).abs() < 1e-6, "{got:?} vs {want:?}");
    }
}

#[test]
fn a_class_past_the_table_is_refused_by_name() {
    let m = world(5, 0.0);
    assert_eq!(place(&m, MXCSR, CW, MODEL, STATE, &particle(1.0, [0.0; 3])), Err("orientation_other"));
}

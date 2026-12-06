//! The blend's ports on hand-worked values.
use super::*;
use guest_layout::FlatMemory;

const CONTROL: u16 = 0x027f;
const FPU: Fpu = Fpu {
    mxcsr: 0x1f80,
    x87_control: CONTROL,
};
const ROOT: u32 = 0x0001_0002;
const CHILD: u32 = 0x0002_0003;
const HEADERS: u32 = 0x2000;
const BODY: u32 = 0x3000;
const CHILD_BODY: u32 = 0x3400;
const RIGID_ARRAY: u32 = 0x8000;
const RIGID: u32 = 0x8000 + 5 * 0xa0;
const ENTRIES: u32 = 0x9000;
const SLEEPER: u32 = 0x9400;
const MOTION: u32 = 0x9800;
const VEC: u32 = 0xa000;

fn bits(v: f32) -> u32 {
    v.to_bits()
}

fn set_vec(m: &mut FlatMemory, at: u32, v: [f32; 3]) {
    for (i, c) in v.into_iter().enumerate() {
        m.set_f32(at + 4 * i as u32, c).unwrap();
    }
}

fn vec(m: &FlatMemory, at: u32) -> [u32; 3] {
    vec3(m, at).unwrap()
}

/// A root and its child, the root's rigid body 5 (body 0 of its list
/// awake, moving (1, 2, 3)), the body's own `+0x88` (7, 8, 9), and the
/// constants the blend reads.
fn world() -> FlatMemory {
    let mut m = FlatMemory::new(0, 0x60_0000);
    m.set_u32(OBJECTS, 0x1000).unwrap();
    m.set_u32(0x1000 + 0x44, HEADERS).unwrap();
    m.set_u32(HEADERS + 2 * 12 + 8, BODY).unwrap();
    m.set_u32(HEADERS + 3 * 12 + 8, CHILD_BODY).unwrap();
    m.set_u32(BODY + 0x14, NONE).unwrap();
    m.set_u32(CHILD_BODY + 0x14, ROOT).unwrap();
    m.set_u32(BODY + 0xb4, 0x0007_0005).unwrap();
    set_vec(&mut m, BODY + 0x88, [7.0, 8.0, 9.0]);
    m.set_u32(RIGID_BODIES, 0x7000).unwrap();
    m.set_u32(0x7000 + 0x44, RIGID_ARRAY).unwrap();
    m.set_u8(RIGID + 0x18, 0).unwrap();
    m.set_u32(RIGID + 0x74, 1).unwrap();
    m.set_u32(RIGID + 0x70, ENTRIES).unwrap();
    m.set_u32(ENTRIES + 0x40, SLEEPER).unwrap();
    m.set_u32(SLEEPER + 0x3c, MOTION).unwrap();
    set_vec(&mut m, MOTION + 0x40, [1.0, 2.0, 3.0]);
    m.set_u32(ZERO, 0x6000).unwrap();
    m.set_f32(EPSILON, 0.0001).unwrap();
    m.set_f32(ONE, 1.0).unwrap();
    m.set_f32(LONGEST, 100.0).unwrap();
    m.set_f32(PARALLEL, 0.99).unwrap();
    m.set_f32(INV_255, 1.0 / 255.0).unwrap();
    m.set_f32(super::super::BYTE_SCALE, 255.0).unwrap();
    m
}

#[test]
fn velocity_is_the_roots_rigid_body_or_its_own() {
    let mut m = world();
    let moving = [1.0, 2.0, 3.0].map(bits);
    assert_eq!(velocity(&m, ROOT), Ok(moving));
    assert_eq!(velocity(&m, CHILD), Ok(moving), "a child takes its root's");
    m.set_u8(SLEEPER + 0x40, 1).unwrap();
    assert_eq!(velocity(&m, ROOT), Ok([0; 3]), "a sleeping body");
    m.set_u8(SLEEPER + 0x40, 0).unwrap();
    m.set_u8(BODY + 0xc1, 1).unwrap();
    assert_eq!(velocity(&m, ROOT), Ok([0; 3]), "a body held still");
    let own = [7.0, 8.0, 9.0].map(bits);
    m.set_u8(RIGID + 0x18, 1).unwrap();
    assert_eq!(velocity(&m, ROOT), Ok(own), "byte 1 is past the count");
    m.set_u8(RIGID + 0x18, 0xff).unwrap();
    assert_eq!(velocity(&m, ROOT), Ok(own), "a negative byte");
    m.set_u32(BODY + 0xb4, NONE).unwrap();
    assert_eq!(velocity(&m, ROOT), Ok(own), "no rigid body");
}

/// (3, 4, 12) is 13 long; (1, 2, 3) to (4, 6, 3) is 5 apart.
#[test]
fn length_and_distance_are_exact_on_whole_triangles() {
    let mut x = X87::new(CONTROL);
    length(&mut x, [3.0, 4.0, 12.0].map(bits)).unwrap();
    assert_eq!(x.fstp_m32(), Ok(bits(13.0)));
    distance(&mut x, [1.0, 2.0, 3.0].map(bits), [4.0, 6.0, 3.0].map(bits)).unwrap();
    assert_eq!(x.fstp_m32(), Ok(bits(5.0)));
}

/// Header 2 at 0x5000 + 2 * 0x10, salt 1, type 7.
#[test]
fn typed_body_checks_the_salt_and_the_type() {
    let mut m = world();
    m.set_u32(0x1000 + 0x38, 4).unwrap();
    m.set_u32(0x1000 + 0x24, 0x10).unwrap();
    m.set_u32(0x1000 + 0x44, 0x5000).unwrap();
    m.set_u16(0x5020, 1).unwrap();
    m.set_u8(0x5023, 7).unwrap();
    m.set_u32(0x5028, BODY).unwrap();
    assert_eq!(typed_body(&m, ROOT, 0x80), Ok(BODY));
    assert_eq!(typed_body(&m, ROOT, 0x40), Ok(0), "another type");
    assert_eq!(typed_body(&m, 0x0002_0002, 0x80), Ok(0), "a stale salt");
    assert_eq!(typed_body(&m, 0x0001_0004, 0x80), Ok(0), "past the count");
    assert_eq!(typed_body(&m, NONE, 0x80), Ok(0));
}

#[test]
fn normalise_divides_by_the_length_unless_too_short() {
    let m = world();
    let mut s = Sse { mxcsr: FPU.mxcsr };
    assert_eq!(
        normalise(&m, &mut s, CONTROL, [0.0, 0.0, 2.0].map(bits)),
        Ok([0.0, 0.0, 1.0].map(bits))
    );
    let tiny = [0.00001, 0.0, 0.0].map(bits);
    assert_eq!(normalise(&m, &mut s, CONTROL, tiny), Ok(tiny));
}

/// acos(0) is π/2, acos(±1) are 0 and π, each rounded to f32 on store.
#[test]
fn acos_matches_the_crt_on_its_arms() {
    for (v, want) in [
        (0.0f32, std::f32::consts::FRAC_PI_2),
        (1.0, 0.0),
        (-1.0, std::f32::consts::PI),
    ] {
        let mut x = X87::new(CONTROL);
        x.fld(bits(v)).unwrap();
        acos(&mut x).unwrap();
        assert_eq!(x.fstp_m32(), Ok(bits(want)), "acos({v})");
    }
    let mut x = X87::new(CONTROL);
    x.fld(bits(2.0)).unwrap();
    assert!(acos(&mut x).is_err(), "outside the domain");
}

/// Near-parallel: (2, 0, 0) towards (3, 0, 0) by 0.25 a component.
#[test]
fn a_near_parallel_direction_steps_each_component() {
    let mut m = world();
    let mut s = Sse { mxcsr: FPU.mxcsr };
    set_vec(&mut m, VEC, [2.0, 0.0, 0.0]);
    set_vec(&mut m, VEC + 0x20, [3.0, 0.0, -1.0]);
    m.set_f32(PARALLEL, 0.5).unwrap();
    direction(&mut m, &mut s, CONTROL, VEC, VEC + 0x20, bits(0.25)).unwrap();
    assert_eq!(vec(&m, VEC), [2.25, 0.0, -0.25].map(bits));
}

/// (1, 0, 0) towards (0, 2, 0) at step 0.5: half of the right angle, π/4
/// about +z, and the length 1 + 0.5. `θ = f32(π/4)` = 0x3f490fdb, whose
/// sin and cos both round to 0x3f3504f3; times 1.5 is 0x3f87c3b6.
#[test]
fn a_direction_turns_about_the_cross_product() {
    let mut m = world();
    let mut s = Sse { mxcsr: FPU.mxcsr };
    set_vec(&mut m, VEC, [1.0, 0.0, 0.0]);
    set_vec(&mut m, VEC + 0x20, [0.0, 2.0, 0.0]);
    direction(&mut m, &mut s, CONTROL, VEC, VEC + 0x20, bits(0.5)).unwrap();
    assert_eq!(vec(&m, VEC), [0x3f87_c3b6, 0x3f87_c3b6, 0]);
}

/// `255 · f32(1/255)` is 1.00000006, which rounds to 1.
#[test]
fn unpack_scales_each_byte() {
    let m = world();
    assert_eq!(
        unpack(&m, CONTROL, 0x00ff_00ff),
        Ok([1.0, 0.0, 1.0].map(bits))
    );
}

/// Black towards red at 0.1: red takes 0.1, `0.1 · 255` = 25.5000004
/// rounds to 26 (0x1a); green and blue stay 0. A channel within the step
/// lands on its target.
#[test]
fn a_colour_steps_each_channel_by_at_most_the_step() {
    let mut m = world();
    let mut s = Sse { mxcsr: FPU.mxcsr };
    m.set_u32(VEC, 0).unwrap();
    m.set_u32(VEC + 4, 0x00ff_0000).unwrap();
    colour(&mut m, &mut s, FPU, VEC, VEC + 4, bits(0.1)).unwrap();
    assert_eq!(m.u32(VEC), Ok(0x001a_0000));
    m.set_u32(VEC + 4, 0x001a_0505).unwrap();
    colour(&mut m, &mut s, FPU, VEC, VEC + 4, bits(0.1)).unwrap();
    assert_eq!(m.u32(VEC), Ok(0x001a_0505));
}

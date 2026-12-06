use super::*;
use guest_layout::testing::FakeGuest;

const FPU: Fpu = Fpu {
    mxcsr: 0x1f80,
    x87_control: 0x027f,
};
const LIGHT: u32 = 0x1000;
const SAMPLE: u32 = 0x1100;
const VEC: u32 = 0x1200;
const STRUCT: u32 = 0x5000;
const TAG_ARRAY: u32 = 0x6000;
const TAG: u32 = 0x7000;
const ENTRIES: u32 = 0x7100;
const BLOBS: u32 = 0x8000;
const AXIS_AT: u32 = 0x9000;

fn put_f64(m: &mut FakeGuest, at: u32, v: f64) {
    m.put(at, &v.to_le_bytes());
}

/// The constants every port reads, with values that keep the arithmetic
/// exact: no fade, a half-scale, an axis along z.
fn world() -> FakeGuest {
    let mut m = FakeGuest::new();
    m.map(LIGHT, 0x300).map(VEC, 0x100);
    for (at, v) in [
        (k::ONE, 1.0),
        (k::LEAST, 1e-4),
        (k::DEGREES, 0.017_453_292),
        (k::HALF, 0.5),
        (k::INV_255, 1.0 / 255.0),
        (k::CONE_FLOOR, 1e-3),
        (k::Z_FLOOR, -1.0),
        (k::Z_CEILING, 0.5),
        (k::GREY_R, 0.3),
        (k::GREY_G, 0.59),
        (k::GREY_B, 0.11),
        (k::LUM_R, 0.25),
        (k::LUM_G, 0.5),
        (k::LUM_B, 0.25),
        (k::FADE, 0.0),
        (k::FADE_BASE, 0.0),
        (k::ENTRY_SCALE, 2.0),
        (k::SMALL_KIND, 2.5),
        (k::OTHER_KIND, 1.5),
        (k::SPREAD, 0.25),
        (k::KIND_BASE, 0.5),
        (k::BALANCE, 1.0),
        (CONE, 0.0),
        (TURN, 0.0),
    ] {
        m.put_f32(at, v);
    }
    put_f64(&mut m, k::COLOUR_LO, 0.0);
    put_f64(&mut m, k::COLOUR_HI, 1.0);
    m.put_u32(AXIS, AXIS_AT)
        .put_f32(AXIS_AT, 0.0)
        .put_f32(AXIS_AT + 4, 0.0)
        .put_f32(AXIS_AT + 8, 1.0);
    // The structure names light tag datum 7, whose address is 0: no tag.
    m.put_u32(STRUCTURE, STRUCT)
        .put_u32(STRUCT + 0x33c, 7)
        .put_u32(TAGS, TAG_ARRAY)
        .put_u32(TAG_ARRAY + 7 * 16 + 8, 0);
    m
}

fn run(m: &mut FakeGuest) -> Run<'_> {
    Run {
        m,
        f: Sse { mxcsr: FPU.mxcsr },
        x: X87::new(FPU.x87_control),
        control: FPU.x87_control,
    }
}

fn f(v: f32) -> u32 {
    v.to_bits()
}

fn put3(m: &mut FakeGuest, at: u32, v: [f32; 3]) {
    for (i, w) in v.into_iter().enumerate() {
        m.put_f32(at + 4 * i as u32, w);
    }
}

fn read3(m: &FakeGuest, at: u32) -> [u32; 3] {
    [0, 4, 8].map(|o| m.u32(at + o).unwrap())
}

/// `0x00030bf0`: (3, 0, 4) has length 5 (exact at 80 bits), so each lane
/// is the lane times `1 / 5` rounded to f32; (1e-6, 0, 0) is below the
/// least length and stays.
#[test]
fn normalise_divides_by_the_length_and_keeps_a_short_vector() {
    let mut m = world();
    put3(&mut m, VEC, [3.0, 0.0, 4.0]);
    run(&mut m).normalise(VEC).unwrap();
    let inv = 1.0f32 / 5.0;
    assert_eq!(read3(&m, VEC), [f(3.0 * inv), f(0.0), f(inv * 4.0)]);
    put3(&mut m, VEC, [1e-6, 0.0, 0.0]);
    run(&mut m).normalise(VEC).unwrap();
    assert_eq!(read3(&m, VEC), [f(1e-6), 0, 0]);
}

/// `0x00131bb0`: each byte times `[0x45dbb4]`; a byte times an f32 is
/// exact in 53 bits, so the only rounding is the store to f32.
#[test]
fn unpack_scales_each_byte() {
    let mut m = world();
    let inv = f64::from(1.0f32 / 255.0);
    let got = run(&mut m).unpack(0x00ff_8001).unwrap();
    let want = [255.0, 128.0, 1.0].map(|b: f64| ((b * inv) as f32).to_bits());
    assert_eq!(got, want);
    assert_eq!(got[0], f(1.0), "255/255 rounds to 1");
}

/// `cos(angle)` as `fcos` gives it under [`FPU`], stored f32 (Rust's
/// `cos` is libm's, which can differ from the x87's in the last place).
fn x87_cos(angle: f32) -> f32 {
    let mut x = X87::new(FPU.x87_control);
    x.fld(f(angle)).unwrap();
    x.fcos().unwrap();
    f32::from_bits(x.fstp_m32().unwrap())
}

/// `0x00117c80` with z steeper than the cone: z becomes `±cos(0.5)`
/// (`fcos`), and the planar part (none, so `1, 0`) is scaled to
/// `sqrt(1 - z·z)`, computed at 53 bits and stored f32.
#[test]
fn cone_pulls_a_steep_direction_to_its_edge() {
    for sign in [1.0f32, -1.0] {
        let mut m = world();
        run(&mut m).cone(VEC, [0, 0, f(sign)], f(0.5)).unwrap();
        let cos = x87_cos(0.5);
        let z = sign * cos;
        let s = (1.0 - f64::from(z) * f64::from(z)).sqrt() as f32;
        assert_eq!(read3(&m, VEC), [f(s), f(0.0), f(z)], "z sign {sign}");
    }
}

/// `0x00117c80` inside the cone: z (0.8 < cos 0.5) stays; x is
/// normalised twice (`x · (1 / x)`), then scaled by `sqrt(1 - 0.64)`.
#[test]
fn cone_keeps_a_shallow_direction_and_renormalises_its_plane() {
    let mut m = world();
    assert!(0.8 < x87_cos(0.5), "0.8 is inside the cone");
    run(&mut m).cone(VEC, [f(0.6), 0, f(0.8)], f(0.5)).unwrap();
    let x = 0.6f32 * (1.0 / 0.6f32);
    let x = x * (1.0 / x);
    let z = 0.8f32;
    let s = (1.0 - f64::from(z) * f64::from(z)).sqrt();
    assert_eq!(read3(&m, VEC), [f((s * f64::from(x)) as f32), f(0.0), f(z)]);
}

/// A function reference whose count is 0: `0x0013b390` gives 0 and the
/// clamped lerp gives the blob's `+4`.
fn function(m: &mut FakeGuest, at: u32, blob: u32, lo: f32) {
    m.put_u32(at, 0)
        .put_u32(at + 4, blob)
        .put_u8(blob + 1, 0)
        .put_f32(blob + 4, lo)
        .put_f32(blob + 8, 9.0);
}

/// Two entries: the first matches nothing, the second kind 0 (`1 << 1`).
/// Every clamp is 0..1, the cone and the turn are 0 degrees.
fn tag(m: &mut FakeGuest) -> u32 {
    m.put_u32(TAG, 2)
        .put_u32(TAG + 4, ENTRIES)
        .put_u32(ENTRIES, 0);
    let e = ENTRIES + 0x90;
    m.put_u32(e, 2).put_f32(e + 4, 0.25);
    for (lo, hi) in [(0x8, 0x14), (0x2c, 0x38), (0x44, 0x50), (0x68, 0x74)] {
        for i in 0..3 {
            m.put_f32(e + lo + 4 * i, 0.0).put_f32(e + hi + 4 * i, 1.0);
        }
    }
    m.put_f32(e + 0x20, 0.0).put_f32(e + 0x5c, 0.0);
    function(m, e + 0x88, BLOBS, 0.75);
    function(m, e + 0x24, BLOBS + 0x10, 2.0);
    function(m, e + 0x60, BLOBS + 0x20, 1.0);
    function(m, e + 0x80, BLOBS + 0x30, 1.0);
    TAG
}

/// `0x000d37f0`: sample (0, 0, 2), so distance 2 and d² 4, and b + 0.25
/// = (0.75, 0.5, 0.25) = c. `+0x20` = c · r2 (2); `+0x38` = a·q·d²·½ +
/// c·(1 - d²) = 1.5 - 2.25, 1 - 1.5, 0.5 - 0.75, times r3 (1); the cone
/// and its negation as the default arm's; `+0` = c · r4 · fade (1) · 2.
#[test]
fn entry_builds_from_the_matching_tag_entry() {
    let mut m = world();
    let tag = tag(&mut m);
    put3(&mut m, SAMPLE, [0.0, 0.0, 2.0]);
    let a = [f(1.0); 3];
    let b = [f(0.5), f(0.25), f(0.0)];
    assert!(
        !run(&mut m).entry(tag, 1, SAMPLE, LIGHT, a, b).unwrap(),
        "kind 1 matches nothing"
    );
    assert_eq!(m.u32(LIGHT + 0x18).unwrap(), 0, "no match writes nothing");
    assert!(run(&mut m).entry(tag, 0, SAMPLE, LIGHT, a, b).unwrap());
    assert_eq!(read3(&m, LIGHT), [f(1.5), f(1.0), f(0.5)]);
    assert_eq!(read3(&m, LIGHT + 0xc), [f(0.0), f(0.0), f(-1.0)]);
    assert_eq!(m.u32(LIGHT + 0x18).unwrap(), f(2.0));
    assert_eq!(m.u32(LIGHT + 0x1c).unwrap(), f(0.75));
    assert_eq!(read3(&m, LIGHT + 0x20), [f(1.5), f(1.0), f(0.5)]);
    assert_eq!(read3(&m, LIGHT + 0x2c), [f(0.0), f(0.0), f(-1.0)]);
    assert_eq!(read3(&m, LIGHT + 0x38), [f(-0.75), f(-0.5), f(-0.25)]);
    assert_eq!(read3(&m, LIGHT + 0x44), [f(0.0), f(0.0), f(1.0)]);
}

/// `0x000d4080`'s default arm (the tag datum names no tag): b = (1, 0, 0)
/// and a = (1, 1, 1) unpacked; L = 2, so `+0x38` = ½·4 - 3 = -1 before
/// the spread; the gain is `(base - ½)·lum + ½` with lum ¼ (1.5 → 0.75,
/// the small kinds' 2.5 → 1); the spread 2·¼ makes `+0x20` · 1.5 and
/// `+0x38` · 0.5; then every channel is clamped to 0..1.
#[test]
fn build_takes_the_default_arm_without_a_tag() {
    for (kind, gain) in [(NONE, 0.75), (0, 1.0)] {
        let mut m = world();
        put3(&mut m, SAMPLE, [0.0, 0.0, 2.0]);
        m.put_u32(SAMPLE + 0xc, 0x00ff_ffff)
            .put_u32(SAMPLE + 0x10, 0x00ff_0000);
        build(&mut m, FPU, LIGHT, SAMPLE, kind, 0).unwrap();
        let words: Vec<u32> = (0..0x14).map(|i| m.u32(LIGHT + 4 * i).unwrap()).collect();
        #[rustfmt::skip]
        let want = [
            f(gain), 0, 0,
            0, 0, f(-1.0),
            f(2.0), f(1.0),
            f(1.0), 0, 0,
            0, 0, f(-1.0),
            0, 0, 0,
            0, 0, f(1.0),
        ];
        assert_eq!(words, want, "kind {kind:#x}");
    }
}

/// With a tag whose entry matches, the default arm is skipped and only
/// the final clamp follows the entry's light.
#[test]
fn build_takes_the_tag_entry_when_one_matches() {
    let mut m = world();
    tag(&mut m);
    m.put_u32(TAG_ARRAY + 7 * 16 + 8, TAG);
    put3(&mut m, SAMPLE, [0.0, 0.0, 2.0]);
    m.put_u32(SAMPLE + 0xc, 0x00ff_ffff)
        .put_u32(SAMPLE + 0x10, 0x0080_4000);
    build(&mut m, FPU, LIGHT, SAMPLE, 0, 0).unwrap();
    assert_eq!(
        m.u32(LIGHT + 0x1c).unwrap(),
        f(0.75),
        "r1, not the default 1"
    );
    assert_eq!(
        read3(&m, LIGHT + 0x20),
        [f(1.0), f(1.0), f(0.5)],
        "clamped from c · 2"
    );
    assert_eq!(read3(&m, LIGHT + 0x38), [0; 3], "negatives clamped to 0");
}

/// Halo 1's record halved (`0x91660`) for Blood Gulch's Warthog as the
/// live record's fit gives its sample: light `b = (0.57, 0.53, 0.46)`,
/// ground `A = (0.6, 0.51, 0.46)`, the sun's incident direction (0.6, 0,
/// 0.8) at Halo 1's accuracy 0.9
/// (docs/rewrites/native-render/notes/2026-12-06-h1-object-lighting.md).
#[test]
fn halo1_builds_halo_1s_record_at_half_range() {
    let b = [0.57, 0.53, 0.46];
    let h = halo1([0.54, 0.0, 0.72], [0.6, 0.51, 0.46], b);
    let near = |got: [f32; 3], want: [f32; 3]| got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-4);
    assert!(near(h.ambient, [0.243, 0.227, 0.199]), "{:?}", h.ambient);
    assert_eq!(h.primary, b);
    assert!(near(h.primary_direction.unwrap(), [-0.6, 0.0, -0.8]));
    // lum(b) = 0.53398.
    assert!(near(h.secondary, [0.32039, 0.27233, 0.24563]), "{:?}", h.secondary);
    assert_eq!(h.secondary_direction, [0.0, 0.0, 1.0]);
    assert_eq!(halo1([0.0; 3], [0.0; 3], b).primary_direction, None);
}

const LTMP: u32 = 0xa000;

fn mark_halo1(m: &mut FakeGuest, word: u32) {
    m.put_u32(LIGHTMAP, LTMP).put_u32(LTMP + 0x38, word);
}

/// On a level whose lightmap root holds the marker the build writes
/// Halo 1's colours and directions; the default arm's other fields stay.
/// Any other word, or no lightmap, takes the default arm as before.
#[test]
fn build_takes_halo_1s_arm_on_a_marked_level() {
    let sample = |m: &mut FakeGuest| {
        put3(m, SAMPLE, [0.54, 0.0, 0.72]);
        m.put_u32(SAMPLE + 0xc, 0x0099_8275).put_u32(SAMPLE + 0x10, 0x0091_8775);
    };
    let words = |m: &FakeGuest| -> Vec<u32> { (0..0x14).map(|i| m.u32(LIGHT + 4 * i).unwrap()).collect() };

    let mut plain = world();
    sample(&mut plain);
    build(&mut plain, FPU, LIGHT, SAMPLE, 1, 0).unwrap();
    assert!(!halo1_level(&plain), "no lightmap");
    let mut other = world();
    sample(&mut other);
    mark_halo1(&mut other, 0);
    assert!(!halo1_level(&other));
    build(&mut other, FPU, LIGHT, SAMPLE, 1, 0).unwrap();
    assert_eq!(words(&other), words(&plain), "an unmarked lightmap is the default arm");

    let mut m = world();
    sample(&mut m);
    mark_halo1(&mut m, HALO1_MARKER);
    assert!(halo1_level(&m));
    build(&mut m, FPU, LIGHT, SAMPLE, 1, 0).unwrap();
    let a = run(&mut world()).unpack(0x0099_8275).unwrap().map(f32::from_bits);
    let b = run(&mut world()).unpack(0x0091_8775).unwrap().map(f32::from_bits);
    let h = halo1([0.54, 0.0, 0.72], a, b);
    let bits = |v: [f32; 3]| v.map(|c| c.clamp(0.0, 1.0).to_bits());
    assert_eq!(read3(&m, LIGHT), bits(h.ambient));
    assert_eq!(read3(&m, LIGHT + 0x20), bits(h.primary));
    assert_eq!(read3(&m, LIGHT + 0x2c), h.primary_direction.unwrap().map(f32::to_bits));
    assert_eq!(read3(&m, LIGHT + 0x38), bits(h.secondary));
    assert_eq!(read3(&m, LIGHT + 0x44), [0, 0, f(1.0)]);
    let (got, want) = (words(&m), words(&plain));
    assert_eq!(got[3..8], want[3..8], "the default arm's +0xc..+0x1c stay");
}

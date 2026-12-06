//! `0x0003dfe0` on hand-built records: the pacing, the move check, the
//! copy and the blend's choice. No structure is lit, so the centre
//! sample (`0x000d1850`) succeeds without taking one and leaves `+0x30`.
use super::*;
use crate::sim_lightmap::Store;
use runtime::GuestFault;

struct Flat(Vec<u8>);

impl Memory for Flat {
    fn read_bytes(&self, addr: u32, dst: &mut [u8], _: u32) -> Result<(), GuestFault> {
        let o = addr as usize;
        dst.copy_from_slice(&self.0[o..o + dst.len()]);
        Ok(())
    }
    fn write_bytes(&mut self, addr: u32, src: &[u8], _: u32) -> Result<(), GuestFault> {
        let o = addr as usize;
        self.0[o..o + src.len()].copy_from_slice(src);
        Ok(())
    }
}

const FPU: Fpu = Fpu {
    mxcsr: 0x1f80,
    x87_control: 0x027f,
};
const OBJECT: u32 = 0x0001_0002;
const HANDLE: u32 = 0x8000_0000;
const HEADERS: u32 = 0x2000;
const BODY: u32 = 0x3000;
const DATA: u32 = 0x11000;
const REC: u32 = DATA;
const ENTRY: u32 = 0x5f_0000;
const FRAME_NOW: u32 = 100;
/// 200 pixels: a sample lasts 3 frames.
const PIXELS: f32 = 200.0;

fn g(m: &mut Flat) -> Guest<'_, Flat> {
    Guest(m)
}

fn f(m: &mut Flat, at: u32, v: f32) {
    g(m).set_f32(at, v).unwrap();
}

fn w(m: &mut Flat, at: u32, v: u32) {
    g(m).set_u32(at, v).unwrap();
}

fn b(m: &mut Flat, at: u32, v: u8) {
    g(m).set_u8(at, v).unwrap();
}

fn vec(m: &mut Flat, at: u32, v: [f32; 3]) {
    for (i, c) in v.into_iter().enumerate() {
        f(m, at + 4 * i as u32, c);
    }
}

fn read(m: &mut Flat, at: u32) -> u32 {
    g(m).u32(at).unwrap()
}

/// One root object at (1, 2, 3), still, of type 0; its record 0, lit and
/// sampled at (1, 2, 3) on frame 98 and used on 99; no light tag, so the
/// light build takes its default arm.
fn world() -> Flat {
    let mut m = Flat(vec![0; 0x60_0000]);
    w(&mut m, CACHE, 0x10000);
    w(&mut m, 0x10000 + 0x44, DATA);
    w(&mut m, FRAME, FRAME_NOW);
    w(&mut m, super::super::OBJECTS, 0x1000);
    w(&mut m, 0x1000 + 0x44, HEADERS);
    w(&mut m, 0x1000 + 0x38, 4);
    w(&mut m, 0x1000 + 0x24, 12);
    g(&mut m).set_u16(HEADERS + 2 * 12, 1).unwrap();
    w(&mut m, HEADERS + 2 * 12 + 8, BODY);
    w(&mut m, BODY + 0x14, NONE);
    w(&mut m, BODY + 0xb4, NONE);
    vec(&mut m, BODY + 0x30, [1.0, 2.0, 3.0]);
    w(&mut m, REC + 4, NONE);
    w(&mut m, REC + 8, 98);
    w(&mut m, REC + 0xc, 99);
    b(&mut m, REC + 2, 1);
    b(&mut m, REC + 3, 1);
    vec(&mut m, REC + 0x10, [1.0, 2.0, 3.0]);
    // The light build's tag: none in the structure, the scenario's 0.
    w(&mut m, 0x004e_0350, 0x20000);
    w(&mut m, 0x20000 + 0x33c, NONE);
    w(&mut m, 0x004e_034c, 0x20100);
    w(&mut m, TAGS, 0x21000);
    for (at, v) in [
        (0x0045_e17c, 100.0),
        (0x0045_e314, 50.0),
        (0x0044_5420, 20.0),
        (0x0045_dc94, 10.0),
        (0x0045_dc00, 1.0),
        (MOVED, 0.25),
        (NEAR, 1.0),
        (LOW, 0.0),
        (SPEED_FLOOR, 0.0),
        (SPEED_SCALE, 1.0),
        (COLOUR_STEP, 0.1),
        (DIRECTION_STEP, 0.25),
        (blend::ONE, 1.0),
        (blend::EPSILON, 0.0001),
        (0x0045_dc78, 0.99),
        (0x0045_dbb4, 1.0 / 255.0),
        (super::super::BYTE_SCALE, 255.0),
    ] {
        f(&mut m, at, v);
    }
    m
}

fn run(m: &mut Flat) -> Result<Refresh, Error> {
    let store = Store::empty();
    let j = |_: &mut Flat, _: u32| -> Result<bool, GuestFault> {
        unreachable!("no structure is lit, so no ray is cast")
    };
    let mut r = Run::new(m, &store, FPU, j);
    refresh(&mut r, ENTRY, [HANDLE, OBJECT], PIXELS.to_bits())
}

#[test]
fn a_record_stamped_this_frame_is_current() {
    let mut m = world();
    w(&mut m, REC + 8, FRAME_NOW);
    assert_eq!(run(&mut m), Ok(Refresh::Current));
    assert_eq!(read(&mut m, REC + 0x54), 0, "no light built");
}

#[test]
fn a_body_that_holds_its_sample_is_left() {
    let mut m = world();
    b(&mut m, BODY + 0xc1, 1);
    assert_eq!(run(&mut m), Ok(Refresh::Held));
    b(&mut m, REC + 3, 0);
    assert!(
        matches!(run(&mut m), Ok(Refresh::Lit { .. })),
        "an unlit record is refreshed whatever the body holds"
    );
}

/// A new record: never sampled, so due; unlit, so the fresh sample is
/// copied whole and the light built.
#[test]
fn a_new_record_is_sampled_copied_and_lit() {
    let mut m = world();
    w(&mut m, REC + 8, NONE);
    w(&mut m, REC + 0xc, NONE);
    b(&mut m, REC + 2, 0);
    b(&mut m, REC + 3, 0);
    vec(&mut m, REC + 0x10, [0.0; 3]);
    vec(&mut m, REC + 0x30, [0.0, 0.0, 2.0]);
    w(&mut m, REC + 0x3c, 0x0011_2233);
    assert_eq!(run(&mut m), Ok(Refresh::Lit { sampled: true }));
    assert_eq!(read(&mut m, REC + 8), FRAME_NOW);
    assert_eq!(g(&mut m).u8(REC + 2), Ok(1));
    assert_eq!(g(&mut m).u8(REC + 3), Ok(1));
    assert_eq!(read(&mut m, REC + 0x10), 1.0f32.to_bits(), "the centre");
    assert_eq!(read(&mut m, REC + 0x24), 2.0f32.to_bits());
    assert_eq!(read(&mut m, REC + 0x28), 0x0011_2233, "+0x30 copied");
    assert_eq!(
        read(&mut m, REC + 0x54 + 0x1c),
        1.0f32.to_bits(),
        "the default arm's +0x1c"
    );
    assert_eq!(read(&mut m, ENTRY - 0x30), SAMPLE_RETURN);
    assert_eq!(read(&mut m, ENTRY - 0x2c), 1, "the unlit byte");
    assert_eq!(read(&mut m, ENTRY - 0x28), REC + 0x30);
}

/// Sampled on 98, used on 99: at 200 pixels a sample lasts 3 frames, so
/// none is due on 100; on 102 one is, once the object has moved 0.5
/// (0.25 squared, `[0x0045e178]`) or more from where it was sampled.
#[test]
fn a_sample_lasts_its_period_and_needs_a_move() {
    let mut m = world();
    assert_eq!(run(&mut m), Ok(Refresh::Lit { sampled: false }));
    assert_eq!(read(&mut m, REC + 8), 98);
    w(&mut m, FRAME, 102);
    w(&mut m, REC + 0xc, 101);
    assert_eq!(
        run(&mut m),
        Ok(Refresh::Lit { sampled: false }),
        "not moved"
    );
    assert_eq!(read(&mut m, REC + 8), 98);
    vec(&mut m, BODY + 0x30, [1.0, 2.0, 3.25]);
    assert_eq!(
        run(&mut m),
        Ok(Refresh::Lit { sampled: false }),
        "0.0625 moved"
    );
    vec(&mut m, BODY + 0x30, [1.0, 2.0, 3.5]);
    assert_eq!(
        run(&mut m),
        Ok(Refresh::Lit { sampled: true }),
        "0.25 is not below 0.25"
    );
    assert_eq!(read(&mut m, REC + 8), 102);
    assert_eq!(read(&mut m, REC + 0x18), 3.5f32.to_bits());
}

/// A record not used last frame takes the fresh sample whole.
#[test]
fn a_record_unused_last_frame_is_copied() {
    let mut m = world();
    b(&mut m, BLEND, 1);
    w(&mut m, REC + 0xc, 98);
    vec(&mut m, REC + 0x30, [5.0, 6.0, 7.0]);
    run(&mut m).unwrap();
    assert_eq!(read(&mut m, REC + 0x1c), 5.0f32.to_bits());
}

/// Moving at 2 (body `+0x88`, no rigid body): the share is `(2 - 0) · 1`,
/// past 1, so the steps are 0.1 a colour channel and 0.25 for the
/// direction. (2, 0, 0) and (3, 0, 0) are parallel, so the direction
/// steps a component; black steps to 26 of 255 (`0.1 · 255` = 25.5000004).
#[test]
fn a_moving_object_blends_by_its_speed() {
    let mut m = world();
    b(&mut m, BLEND, 1);
    vec(&mut m, BODY + 0x88, [2.0, 0.0, 0.0]);
    vec(&mut m, REC + 0x1c, [2.0, 0.0, 0.0]);
    vec(&mut m, REC + 0x30, [3.0, 0.0, 0.0]);
    w(&mut m, REC + 0x3c, 0x00ff_0000);
    w(&mut m, REC + 0x40, 0x0000_00ff);
    assert_eq!(run(&mut m), Ok(Refresh::Lit { sampled: false }));
    assert_eq!(read(&mut m, REC + 0x1c), 2.25f32.to_bits());
    assert_eq!(read(&mut m, REC + 0x28), 0x001a_0000);
    assert_eq!(read(&mut m, REC + 0x2c), 0x0000_001a);
}

/// Still and at its sample: the share is 0 and nothing is far, so only a
/// type-7 object blends (by 0, which leaves the copy); any other keeps
/// its copy without taking the fresh sample.
#[test]
fn a_still_object_blends_only_by_its_type() {
    let mut m = world();
    b(&mut m, BLEND, 1);
    vec(&mut m, REC + 0x1c, [2.0, 0.0, 0.0]);
    vec(&mut m, REC + 0x30, [3.0, 0.0, 0.0]);
    run(&mut m).unwrap();
    assert_eq!(read(&mut m, REC + 0x1c), 2.0f32.to_bits(), "type 0");
    b(&mut m, HEADERS + 2 * 12 + 3, 7);
    run(&mut m).unwrap();
    assert_eq!(read(&mut m, REC + 0x1c), 2.0f32.to_bits(), "type 7, by 0");
    // Moving at 0.5: the share 0.5 steps the direction by 0.125.
    b(&mut m, HEADERS + 2 * 12 + 3, 0);
    vec(&mut m, BODY + 0x88, [0.5, 0.0, 0.0]);
    run(&mut m).unwrap();
    assert_eq!(read(&mut m, REC + 0x1c), 2.125f32.to_bits());
}

/// A sample taken before the light it read changed (frame 99 here) is
/// forgotten, so the next refresh samples the still object again and
/// copies it whole; one taken on or after that frame is kept.
#[test]
fn a_sample_from_before_the_epoch_is_taken_again() {
    let mut m = world();
    assert_eq!(forget_before(&mut m, HANDLE, 98), Ok(false), "sampled on the epoch");
    assert_eq!(run(&mut m), Ok(Refresh::Lit { sampled: false }));
    assert_eq!(forget_before(&mut m, HANDLE, 99), Ok(true));
    assert_eq!(read(&mut m, REC + 8), NONE);
    assert_eq!(g(&mut m).u8(REC + 2), Ok(0));
    assert_eq!(forget_before(&mut m, HANDLE, 99), Ok(false), "nothing left to forget");
    vec(&mut m, REC + 0x30, [0.0, 0.0, 2.0]);
    w(&mut m, REC + 0x3c, 0x0011_2233);
    assert_eq!(run(&mut m), Ok(Refresh::Lit { sampled: true }), "still, yet sampled");
    assert_eq!(read(&mut m, REC + 8), FRAME_NOW);
    assert_eq!(read(&mut m, REC + 0x28), 0x0011_2233, "the fresh sample copied whole");
    assert_eq!(forget_before(&mut m, HANDLE, 99), Ok(false), "sampled after the epoch");
}

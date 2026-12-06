//! The kernel by hand. The differential against the lifted body is
//! `sim_bridge::sim_projectile_tree`'s.

use super::*;
use crate::damage::guest::fake::Mem;
use crate::lights::block_on;

const F: u32 = 0x6000;
const OUT: u32 = 0x6800;
const UP_AT: u32 = 0x6900;
const CLOCK_AT: u32 = 0x6a00;
const SEAT_OBJECT: u32 = 0xe000_0002;
const TAG: u32 = 7;

struct Target {
    m: Mem,
    /// What `f86f0` yields.
    point: [f32; 3],
    /// What `ba1d0` yields.
    vector: [f32; 3],
    log: Vec<String>,
}

crate::damage::guest::fake::delegate_guest_mem!(Target, m);

impl TargetHost for Target {
    async fn seat_point(&mut self, seat: u32, out: u32) {
        self.log.push(format!("seat {seat:x}"));
        for (i, c) in self.point.into_iter().enumerate() {
            self.m.put_f32(out + 4 * i as u32, c);
        }
    }
    async fn object_vector(&mut self, object: u32, out: u32) {
        self.log.push(format!("vector {object:x}"));
        for (i, c) in self.vector.into_iter().enumerate() {
            self.m.put_f32(out + 4 * i as u32, c);
        }
    }
    async fn normalize(&mut self, vector: u32) -> f32 {
        self.log.push("normalize".to_string());
        let v = [self.m.f32_at(vector), self.m.f32_at(vector + 4), self.m.f32_at(vector + 8)];
        let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        if n > 0.0 {
            for (i, c) in v.into_iter().enumerate() {
                self.m.put_f32(vector + 4 * i as u32, c / n);
            }
        }
        n
    }
    async fn noise(&mut self, channel: u32, x: f32) -> f32 {
        self.log.push(format!("noise {channel:x} {x}"));
        0.0
    }
}

/// A body at the origin of a definition with `flags` and `homing`, whose
/// seat names `SEAT_OBJECT`; the point is `point`.
fn world(flags: u32, homing: f32, point: [f32; 3]) -> Target {
    let mut m = Mem::new();
    m.object(1, 5, TAG);
    let b = Mem::slot_body(1);
    m.write_u32(b + body::SEAT, SEAT_OBJECT);
    let d = Mem::def_of(TAG);
    m.write_u32(d + def::FLAGS, flags);
    m.put_f32(d + def::HOMING, homing);
    for (at, v) in [(k::MAX_STEP, 10.0f32), (k::FAR, 100.0), (k::FAR_CAP, 3.0), (k::FAR_SCALE, 0.5), (k::CLOSE_SCALE, 0.5), (k::PHASE_SCALE, 1.0), (k::NOISE_SCALE, 1.0), (k::NOISE_A, 1.0), (k::NOISE_B, 1.0), (k::NOISE_BIAS, 0.0)] {
        m.put_f32(at, v);
    }
    m.write_u32(UP, UP_AT);
    m.put_f32(UP_AT + 8, 1.0);
    m.write_u32(CLOCK, CLOCK_AT);
    Target { m, point, vector: [0.0, 0.0, 1.0], log: vec![] }
}

fn run(h: &mut Target) -> [f32; 3] {
    block_on(target_point(h, F, Datum(0xe000_0001).raw(), OUT));
    [h.m.f32_at(OUT), h.m.f32_at(OUT + 4), h.m.f32_at(OUT + 8)]
}

fn near(a: [f32; 3], b: [f32; 3]) {
    for i in 0..3 {
        assert!((a[i] - b[i]).abs() < 1e-5, "{a:?} != {b:?}");
    }
}

#[test]
fn a_point_on_the_body_is_copied_unmoved() {
    let mut h = world(0x80, 0.0, [0.0; 3]);
    assert_eq!(run(&mut h), [0.0; 3]);
    assert_eq!(h.m.f32_at(F - 12 + slot::LENGTH), 0.0);
    assert_eq!(h.log, [format!("seat {:x}", Mem::slot_body(1) + body::SEAT)]);
}

#[test]
fn bit_seven_copies_the_point() {
    let mut h = world(0x80, 0.0, [3.0, 4.0, 0.0]);
    assert_eq!(run(&mut h), [3.0, 4.0, 0.0]);
    assert_eq!(h.log.len(), 1);
}

#[test]
fn a_homing_definition_leads_the_point_along_the_targets_vector() {
    let mut h = world(0x80, 1.0, [3.0, 4.0, 0.0]);
    // Speed 3, length 5: the ratio is 5/3; the vector's reach 2 (the fake's normalise).
    h.m.put_f32(Mem::slot_body(1) + body::VELOCITY, 3.0);
    h.vector = [0.0, 0.0, 2.0];
    let out = run(&mut h);
    near(out, [3.0, 4.0, 2.0 * (5.0 / 3.0)]);
    assert!(h.log.contains(&format!("vector {SEAT_OBJECT:x}")));
    // Not moving: nothing is asked.
    let mut h = world(0x80, 1.0, [3.0, 4.0, 0.0]);
    run(&mut h);
    assert_eq!(h.log.len(), 1);
}

#[test]
fn bit_nine_turns_the_point_about_the_cross_scaled_by_the_distance() {
    let mut h = world(0x200, 0.0, [3.0, 4.0, 0.0]);
    // Phase 0: sin 0, cos 1: the normalised cross of (0.6, 0.8, 0) and up, by 5 * 0.5.
    near(run(&mut h), [3.0 - 0.8 * 2.5, 4.0 + 0.6 * 2.5, 0.0]);
    // The direction is scaled by 1/length in the kernel; only the cross goes to the host.
    assert_eq!(h.log.iter().filter(|l| l.as_str() == "normalize").count(), 1);
}

#[test]
fn a_running_clock_gives_the_turn_a_phase() {
    let mut h = world(0x200, 0.0, [3.0, 4.0, 0.0]);
    h.m.write_u8(CLOCK_AT, 1);
    h.m.put_f32(CLOCK_AT + 4, 0.5);
    h.m.write_u32(CLOCK_AT + 8, 2);
    // Phase 1.0: rotated about the direction, so still perpendicular to it.
    let out = run(&mut h);
    // Perpendicular to the direction, at the reach 2.5 from the point.
    let rel = [out[0] - 3.0, out[1] - 4.0, out[2]];
    assert!((rel[0] * 0.6 + rel[1] * 0.8).abs() < 1e-4);
    assert!(((rel[0] * rel[0] + rel[1] * rel[1] + rel[2] * rel[2]).sqrt() - 2.5).abs() < 1e-4);
}

#[test]
fn the_wander_draws_two_noises_and_is_still_while_the_body_is_near() {
    let mut h = world(0, 0.0, [3.0, 4.0, 0.0]);
    h.m.put_f32(CLOCK_AT + 4, 1.0);
    h.m.write_u32(CLOCK_AT + 8, 5);
    // Distance 5 is under the max step: no amplitude, the point as it is.
    near(run(&mut h), [3.0, 4.0, 0.0]);
    assert_eq!(h.log.iter().filter(|l| l.starts_with("noise")).count(), 2);
}

#[test]
fn a_far_body_wanders_by_the_cap() {
    let mut h = world(0, 0.0, [200.0, 0.0, 0.0]);
    h.m.put_f32(CLOCK_AT + 4, 1.0);
    let out = run(&mut h);
    // Zero noise, bias 0: `cos 0 * cos 0` on x; sin 0 on y and z; the cap 3.
    near(out, [203.0, 0.0, 0.0]);
}

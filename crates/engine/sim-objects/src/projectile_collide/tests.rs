//! The kernel by hand. The differential against the lifted body is
//! `sim_bridge::sim_projectile_tree`'s.

use super::*;
use crate::damage::guest::fake::Mem;
use crate::lights::block_on;

const F: u32 = 0x6000;
const TO: u32 = 0x6100;
const UP_AT: u32 = 0x6200;
const FALLBACK_AT: u32 = 0x6210;
const RECORD: u32 = 0x6300;

struct Sweeps {
    m: Mem,
    /// What each sweep answers, in order.
    answers: Vec<bool>,
    /// Each sweep's arguments and the vectors it was handed.
    log: Vec<([u32; 6], [f32; 3], [f32; 3])>,
}

crate::damage::guest::fake::delegate_guest_mem!(Sweeps, m);

impl CollideHost for Sweeps {
    async fn sweep(&mut self, args: [u32; 6]) -> bool {
        let v = |m: &Mem, at: u32| [m.f32_at(at), m.f32_at(at + 4), m.f32_at(at + 8)];
        self.log.push((args, v(&self.m, args[1]), v(&self.m, args[2])));
        self.answers.remove(0)
    }
    async fn normalize(&mut self, vector: u32) -> f32 {
        let v = [self.m.f32_at(vector), self.m.f32_at(vector + 4), self.m.f32_at(vector + 8)];
        let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        if len > 1e-4 {
            for (i, c) in v.into_iter().enumerate() {
                self.m.put_f32(vector + 4 * i as u32, c / len);
            }
            len
        } else {
            0.0
        }
    }
}

/// An object (slot 1) at the origin, radius `radius`, mark `mark`, moving
/// to `to`; the up vector is +z.
fn world(radius: f32, mark: u32, to: [f32; 3], answers: Vec<bool>) -> (Sweeps, Datum) {
    let mut m = Mem::new();
    let o = m.object(1, 5, 9);
    let b = Mem::slot_body(1);
    m.write_u32(ObjectCore::DAMAGE_OWNER_PLAYER.at(b), mark);
    m.write_u32(ProjectilePart::HIT_MARKER.at(kind_part(b)), 0x42);
    m.put_f32(Proj::COLLISION_RADIUS.at(Mem::def_of(9)), radius);
    for (i, c) in to.into_iter().enumerate() {
        m.put_f32(TO + 4 * i as u32, c);
    }
    m.write_u32(UP, UP_AT);
    m.write_u32(FALLBACK, FALLBACK_AT);
    for (i, c) in [0.0f32, 0.0, 1.0].into_iter().enumerate() {
        m.put_f32(UP_AT + 4 * i as u32, c);
    }
    for (i, c) in [1.0f32, 0.0, 0.0].into_iter().enumerate() {
        m.put_f32(FALLBACK_AT + 4 * i as u32, c);
    }
    (Sweeps { m, answers, log: vec![] }, o)
}

#[test]
fn a_hit_by_the_centre_sweep_is_the_answer() {
    let (mut h, o) = world(0.5, 1, [3.0, 0.0, 0.0], vec![true]);
    assert!(block_on(collide(&mut h, F, o, TO, RECORD)));
    assert_eq!(h.log.len(), 1);
    let b = Mem::slot_body(1);
    assert_eq!(h.log[0], ([CENTRE_FLAGS, b + 0x64, F + 0x1c, 0x42, o.raw(), RECORD], [0.0; 3], [3.0, 0.0, 0.0]));
}

#[test]
fn a_miss_with_a_thin_definition_or_no_mark_stops() {
    let (mut h, o) = world(0.00001, 1, [3.0, 0.0, 0.0], vec![false]);
    assert!(!block_on(collide(&mut h, F, o, TO, RECORD)));
    assert_eq!(h.log.len(), 1);
    let (mut h, o) = world(0.5, u32::MAX, [3.0, 0.0, 0.0], vec![false]);
    assert!(!block_on(collide(&mut h, F, o, TO, RECORD)));
    assert_eq!(h.log.len(), 1);
}

#[test]
fn a_miss_sweeps_the_two_edges_one_radius_to_either_side() {
    // Moving along +x, up +z: the cross is (0, 3, 0), so the unit is +y.
    let (mut h, o) = world(0.5, 1, [3.0, 0.0, 0.0], vec![false, false, false]);
    assert!(!block_on(collide(&mut h, F, o, TO, RECORD)));
    assert_eq!(h.log.len(), 3);
    // Edge A: the position plus c * r; the displacement the same.
    assert_eq!(h.log[1], ([EDGE_FLAGS, F + 0x1c, F + 0x28, 0x42, u32::MAX, RECORD], [0.0, 0.5, 0.0], [3.0, 0.0, 0.0]));
    // Edge B: the position minus c * r.
    assert_eq!(h.log[2], ([EDGE_FLAGS, F + 0x10, F + 0x28, 0x42, u32::MAX, RECORD], [0.0, -0.5, 0.0], [3.0, 0.0, 0.0]));
}

#[test]
fn an_edge_hit_is_the_answer() {
    let (mut h, o) = world(0.5, 1, [3.0, 0.0, 0.0], vec![false, true]);
    assert!(block_on(collide(&mut h, F, o, TO, RECORD)));
    assert_eq!(h.log.len(), 2);
    let (mut h, o) = world(0.5, 1, [3.0, 0.0, 0.0], vec![false, false, true]);
    assert!(block_on(collide(&mut h, F, o, TO, RECORD)));
}

#[test]
fn moving_along_up_uses_the_fallback_vector() {
    let (mut h, o) = world(0.5, 1, [0.0, 0.0, 3.0], vec![false, false, false]);
    block_on(collide(&mut h, F, o, TO, RECORD));
    assert_eq!(h.log[1].1, [0.5, 0.0, 0.0]);
    assert_eq!(h.log[2].1, [-0.5, 0.0, 0.0]);
}

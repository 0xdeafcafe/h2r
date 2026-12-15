//! The kernel by hand. The differential against the lifted `d82e0` is
//! `sim_bridge::sim_damage_appliers::callees`'s.

use std::collections::HashMap;

use super::*;
use crate::damage::guest::fake::{Mem, delegate_guest_mem};
use crate::lights::block_on;

const F: u32 = 0x9_0000;
const FRAME: u32 = 0x6_0000;
const RECORD: u32 = 0x6000;
const INFO: u32 = 0x20000;
const SECTIONS: u32 = 0x21000;
const ENTRIES: u32 = 0x22000;
const EFFECTS: u32 = 0x23000;

struct S {
    m: Mem,
    /// The marker id to its `[position, direction]`.
    markers: HashMap<u32, [f32; 6]>,
    norm: f32,
    effect: f32,
    log: Vec<String>,
    /// The object's seat blocks headshots.
    blocks: bool,
}

delegate_guest_mem!(S, m);

impl ScaleHost for S {
    async fn lookup(&mut self, _handle: u32, _mask: u32) -> u32 {
        0
    }
    async fn ai_modifier(&mut self, _actor: u32, _amount: u32, _record: u32) {}
    async fn owner_chain(&mut self, _object: Datum) -> u32 {
        0
    }
    async fn relation(&mut self, _chain: u32, _owner: u32) -> f32 {
        1.0
    }
    async fn difficulty(&mut self) -> f32 {
        1.0
    }
}

impl ReportHost for S {
    async fn unit_report(&mut self, victim: Datum, _flags: u32, _record: u32, report: u32) {
        self.log.push(format!("report {:x} at {report:x}", victim.raw()));
    }
    async fn special_report(&mut self, _victim: Datum, _flags: u32, _report: u32) {}
}

impl ApplyHost for S {
    async fn marker(&mut self, _object: Datum, marker: u32, buffer: u32) -> bool {
        let Some(v) = self.markers.get(&marker).copied() else { return false };
        for k in 0..3 {
            self.m.put_f32(buffer + MARKER_POSITION + 4 * k, v[k as usize]);
            self.m.put_f32(buffer + MARKER_DIRECTION + 4 * k, v[3 + k as usize]);
        }
        true
    }
    async fn normalize(&mut self, vector: u32) -> f32 {
        let v: Vec<f32> = (0..3).map(|k| self.m.f32_at(vector + 4 * k)).collect();
        let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        for (k, x) in v.iter().enumerate() {
            self.m.put_f32(vector + 4 * k as u32, x / length);
        }
        length
    }
    async fn arc_cosine(&mut self, x: f64) -> f64 {
        x.acos()
    }
    async fn effect_scale(&mut self, _ecx: u32, _edx: u32, a: u32, b: u32) -> f32 {
        self.log.push(format!("effect {a:x} {b:x}"));
        self.effect
    }
    async fn norm(&mut self, _object: Datum, word: u32) -> f32 {
        self.log.push(format!("norm {word:x}"));
        self.norm
    }
    async fn section_effect(&mut self, _e: u32, _info: u32, object: Datum, owner: u32, index: u32, amount: f32, frame: u32) {
        self.log.push(format!("effect {:x} owner {owner:x} section {index} amount {amount} frame {frame:x}", object.raw()));
        // `daaa0` leaves the delete flag in the frame.
        let flags = self.m.read_u32(frame + 0x30);
        self.m.write_u32(frame + 0x30, flags | 4);
    }
    async fn apply_report(&mut self, report: u32, victim: Datum) {
        self.log.push(format!("apply report {:x} at {report:x}", victim.raw()));
    }
    async fn delete(&mut self, object: Datum) {
        self.log.push(format!("delete {:x}", object.raw()));
    }
    fn blocks_headshots(&self, _: Datum) -> bool {
        self.blocks
    }
}

/// An object (slot 1, tag 5) linked to tag 8 whose definition has two links
/// to sections of size 2.0 and 3.0, the first at marker 100 (the second at
/// a marker nothing answers). The record's point is `(1, 0, 0)` and the
/// marker at the origin looks along `x`; the damage definition reaches 2.
fn world() -> (S, Datum) {
    let mut m = Mem::new();
    let object = m.object(1, 0, 5);
    m.infos.insert(object.raw(), INFO);
    m.write_u32(Mem::def_of(5) + 0x38, 8);
    m.write_u32(Mem::def_of(8) + 0x68, 2);
    m.write_u32(Mem::def_of(8) + 0x6c, ENTRIES);
    m.write_u32(ENTRIES, 100);
    m.put_f32(ENTRIES + 8, 1.0);
    m.write_u16(ENTRIES + 0x0c, 0);
    m.write_u32(ENTRIES + 0x1c, 101);
    m.put_f32(ENTRIES + 0x1c + 8, 1.0);
    m.write_u16(ENTRIES + 0x1c + 0x0c, 1);
    m.write_u32(INFO + 0xbc, 2);
    m.write_u32(INFO + 0xc0, SECTIONS);
    m.put_f32(SECTIONS + 8, 2.0);
    m.put_f32(SECTIONS + 0x38 + 8, 3.0);
    m.write_u32(RECORD, 1);
    m.put_f32(Mem::def_of(1), 0.0);
    m.put_f32(Mem::def_of(1) + 4, 2.0);
    for (o, v) in [(0x0c, 1.0), (0x10, 1.0), (0x14, 1.0)] {
        m.put_f32(Mem::def_of(1) + 0x10 + o, v);
    }
    m.put_f32(RECORD + 0x54, 1.0);
    m.put_f32(RECORD + 0x5c, 1.0);
    m.put_f32(RECORD + 0x30, 1.0);
    m.write_u32(RECORD + 0x0c, u32::MAX);
    m.write_u16(RECORD + 0x10, 0xffff);
    m.write_u16(RECORD + 0x7c, 0xffff);
    m.write_u32(super::super::scale::WORLD, 0x7800);
    m.write_u32(super::super::scale::RANDOM, 0x7900);
    m.set_mode(0, 0);
    let mut markers = HashMap::new();
    markers.insert(100, [0.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    (S { m, markers, norm: 0.5, effect: 1.0, log: vec![], blocks: false }, object)
}

fn run(s: &mut S, object: Datum) {
    block_on(apply(s, F, RECORD, 0x1234, object, FRAME));
}

#[test]
fn a_link_in_range_and_cone_takes_its_share_of_the_scale() {
    let (mut s, o) = world();
    run(&mut s, o);
    // Weight 0.5 (a point 1 of 2 away); sum 0.5; the scale is 1 over the
    // norm 0.5 is a factor of 2; the section's size is 2.
    assert_eq!(
        s.log,
        [
            "norm 0".to_string(),
            format!("effect {:x} owner {:x} section 0 amount 1 frame {FRAME:x}", o.raw(), RECORD + 8),
        ]
    );
    // The word `norm` is handed: the offsets' end (2 * 0x1c) above the flag.
    assert!(s.m.lowest <= F - 0x20);
}

#[test]
fn a_point_out_of_range_or_outside_the_cone_keeps_no_link() {
    let (mut s, o) = world();
    s.m.put_f32(RECORD + 0x30, 5.0);
    run(&mut s, o);
    assert!(s.log.is_empty());
    let (mut s, o) = world();
    s.markers.insert(100, [0.0, 0.0, 0.0, -1.0, 0.0, 0.0]);
    run(&mut s, o);
    assert!(s.log.is_empty());
    // A section of no size is passed over before its marker is asked for.
    let (mut s, o) = world();
    s.m.put_f32(SECTIONS + 8, 0.0);
    run(&mut s, o);
    assert!(s.log.is_empty());
}

#[test]
fn no_information_or_no_link_skips_the_sections() {
    let (mut s, o) = world();
    s.m.infos.clear();
    run(&mut s, o);
    assert!(s.log.is_empty());
    let (mut s, o) = world();
    s.m.write_u32(Mem::def_of(5) + 0x38, u32::MAX);
    run(&mut s, o);
    assert!(s.log.is_empty());
}

#[test]
fn a_norm_of_zero_applies_nothing_and_the_effect_row_scales_the_scale() {
    let (mut s, o) = world();
    s.norm = 0.0;
    run(&mut s, o);
    assert_eq!(s.log.len(), 2);
    assert!(s.log[1].contains("amount 0 "));
    let (mut s, o) = world();
    s.m.write_u16(RECORD + 0x7c, 1);
    s.m.write_u32(0x004e_034c, EFFECTS);
    s.m.write_u32(EFFECTS + 0x150, 2);
    s.m.write_u32(EFFECTS + 0x154, EFFECTS + 0x1000);
    s.effect = 0.0;
    run(&mut s, o);
    assert_eq!(s.log, ["effect 0 0".to_string()]);
}

#[test]
fn each_live_child_is_applied_reported_and_deleted_when_it_asks() {
    let (mut s, o) = world();
    let child = s.m.object(2, 0, 5);
    s.m.infos.insert(child.raw(), INFO);
    s.m.write_u32(Mem::slot_body(1) + 0x10, child.raw());
    s.m.write_u32(Mem::slot_body(2) + 4, 1 << 26);
    run(&mut s, o);
    let report = F + local::REPORT;
    let want = [
        "norm 0".to_string(),
        format!("effect {:x} owner {:x} section 0 amount 1 frame {FRAME:x}", o.raw(), RECORD + 8),
        "norm 0".to_string(),
        format!("effect {:x} owner {:x} section 0 amount 1 frame {:x}", child.raw(), RECORD + 8, F + local::CHILD_FRAME),
        format!("report {:x} at {report:x}", child.raw()),
        format!("apply report {:x} at {report:x}", child.raw()),
        format!("delete {:x}", child.raw()),
    ];
    assert_eq!(s.log, want);
    // The silent game mode deletes nothing.
    let (mut s, o) = world();
    let child = s.m.object(2, 0, 5);
    s.m.infos.insert(child.raw(), INFO);
    s.m.write_u32(Mem::slot_body(1) + 0x10, child.raw());
    s.m.write_u32(Mem::slot_body(2) + 4, 1 << 26);
    s.m.set_mode(4, 0);
    run(&mut s, o);
    assert!(!s.log.iter().any(|l| l.starts_with("delete")));
}

#[test]
fn a_child_that_is_not_live_or_is_flagged_is_passed_by() {
    let (mut s, o) = world();
    let child = s.m.object(2, 0, 5);
    s.m.write_u32(Mem::slot_body(1) + 0x10, child.raw());
    run(&mut s, o);
    assert_eq!(s.log.len(), 2);
    let (mut s, o) = world();
    let child = s.m.object(2, 0, 5);
    s.m.write_u32(Mem::slot_body(1) + 0x10, child.raw());
    s.m.write_u32(Mem::slot_body(2) + 4, 1 << 26);
    s.m.write_u8(Mem::slot_body(2) + 0x10a, 0x80);
    run(&mut s, o);
    assert_eq!(s.log.len(), 2);
}

/// Both links in range: section 0 a head (size 2), section 1 the body (size 3).
fn two_links_one_head() -> (S, Datum) {
    let (mut s, o) = world();
    s.markers.insert(101, [0.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    s.m.write_u8(SECTIONS + 4, 0x80);
    (s, o)
}

fn sections_hit(s: &S) -> Vec<String> {
    s.log.iter().filter(|l| l.starts_with("effect") && l.contains("section")).map(|l| l.split(" amount").next().unwrap().to_owned()).collect()
}

#[test]
fn a_head_takes_its_hit_when_the_seat_does_not_block_headshots() {
    let (mut s, o) = two_links_one_head();
    run(&mut s, o);
    let want: Vec<String> = [0, 1].iter().map(|i| format!("effect {:x} owner {:x} section {i}", o.raw(), RECORD + 8)).collect();
    assert_eq!(sections_hit(&s), want);
}

#[test]
fn a_blocked_headshot_lands_on_the_body_section_with_the_amount_over_its_size() {
    let (mut s, o) = two_links_one_head();
    s.blocks = true;
    run(&mut s, o);
    let want = format!("effect {:x} owner {:x} section 1", o.raw(), RECORD + 8);
    assert_eq!(sections_hit(&s), [want.clone(), want]);
    // Sizes 2 and 3: the head link's share (1 of a total of 2, scale 1 over
    // the norm 0.5) now divides by the body's 3, not the head's 2.
    let amounts: Vec<&String> = s.log.iter().filter(|l| l.contains("section 1")).collect();
    assert!(amounts[0].contains("amount 0.3333333"), "{}", amounts[0]);
}

#[test]
fn a_blocked_headshot_with_no_body_section_still_lands_on_the_head() {
    let (mut s, o) = two_links_one_head();
    s.blocks = true;
    s.m.write_u8(SECTIONS + 0x38 + 4, 0x80);
    run(&mut s, o);
    let want: Vec<String> = [0, 1].iter().map(|i| format!("effect {:x} owner {:x} section {i}", o.raw(), RECORD + 8)).collect();
    assert_eq!(sections_hit(&s), want);
}

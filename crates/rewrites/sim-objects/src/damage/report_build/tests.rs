//! The kernel by hand. The differential against the lifted `d9490` is
//! `sim_bridge::sim_damage_appliers::callees`'s.

use super::*;
use crate::damage::guest::fake::{Mem, delegate_guest_mem};
use crate::lights::block_on;

const RECORD: u32 = 0x6000;
const FRAME: u32 = 0x6400;
const REPORT: u32 = 0x6800;

struct S {
    m: Mem,
    calls: Vec<String>,
}

delegate_guest_mem!(S, m);

impl ReportHost for S {
    async fn unit_report(&mut self, victim: Datum, flags: u32, record: u32, report: u32) {
        self.calls.push(format!("c9e70 {:x} {flags:x} {record:x} {report:x}", victim.raw()));
    }
    async fn special_report(&mut self, victim: Datum, flags: u32, report: u32) {
        self.calls.push(format!("119280 {:x} {flags:x} {report:x}", victim.raw()));
    }
}

fn world(kind: u8) -> (S, Datum) {
    let mut m = Mem::new();
    let v = m.object(1, kind, 5);
    for i in 0..0x90 {
        m.write_u8(RECORD + i, i as u8 + 1);
    }
    for i in 0..0x40 {
        m.write_u8(FRAME + i, 0);
    }
    m.write_u8(RECORD + 4, 0);
    m.write_u32(RECORD + 0x30, 0x3030);
    m.write_u32(RECORD + 0x3c, 0x3c3c);
    m.write_u32(RECORD + 0x48, 0x4848);
    m.put_f32(RECORD + 0x5c, 3.0);
    m.put_f32(RECORD + 0x54, 0.5);
    m.write_u16(FRAME + 8, 0xfffe);
    m.write_u16(FRAME + 0x10, 7);
    m.write_u32(FRAME + 0x20, 0x2020);
    m.write_u32(FRAME + 0x28, 0x2828);
    for i in 0..REPORT_BYTES as u32 {
        m.write_u8(REPORT + i, 0xee);
    }
    (S { m, calls: vec![] }, v)
}

fn run(s: &mut S, v: Datum) {
    block_on(build_report(s, REPORT, FRAME, RECORD, v));
}

#[test]
fn the_report_takes_the_records_and_the_frames_fields() {
    let (mut s, v) = world(3);
    run(&mut s, v);
    let r = |o| s.m.read_u32(REPORT + o);
    assert_eq!(r(8), s.m.read_u32(RECORD));
    assert_eq!(r(0x44), 0x2828);
    assert_eq!(r(0x48), 0x2020);
    assert_eq!(r(0x24), 0x3030);
    assert_eq!(r(0x0c), s.m.read_u32(RECORD + 8));
    assert_eq!(f32::from_bits(r(0x34)), 1.5);
    assert_eq!(r(0x38), s.m.read_u32(RECORD + 0x58));
    assert_eq!(r(0x3c), 0xffff_fffe);
    assert_eq!(s.m.read_u16(REPORT + 0x40), 7);
    assert_eq!(r(0x4c), s.m.read_u32(RECORD + 0x60));
    assert_eq!(r(0x50), 0);
    assert_eq!(s.m.read_u8(REPORT), s.m.read_u8(RECORD + 0x84));
    // No flags: the point is the record's `+3c`.
    assert_eq!(r(0x18), 0x3c3c);
    assert_eq!(r(4), 0);
    assert!(s.calls.is_empty());
}

#[test]
fn the_flag_word_is_built_from_the_frame_and_the_record() {
    let cases: [(u8, u32, u32, u32, f32, u32); 9] = [
        // frame byte, frame dword high, record byte, record word, frame +18, report bits
        (0x01, 0, 0x00, 0, 0.0, 0x001),
        (0x04, 0, 0x00, 0, 0.0, 0x400),
        (0x08, 0, 0x00, 0, 0.0, 0x002),
        (0xd0, 0, 0x00, 0, 0.0, 0x0d0),
        (0x00, 0x200, 0x00, 0, 0.0, 0x100),
        (0x00, 0, 0x81, 0, 0.0, 0x804),
        (0x00, 0, 0x10, 0, 0.0, 0x020),
        (0x00, 0, 0x00, 0x2000, 0.0, 0x200),
        (0x00, 0, 0x00, 0, 0.25, 0x008),
    ];
    for (fb, fhi, rb, rw, f18, want) in cases {
        let (mut s, v) = world(3);
        s.m.write_u8(FRAME + 0x30, fb);
        s.m.write_u32(FRAME + 0x30, u32::from(fb) | fhi);
        s.m.write_u32(RECORD + 4, u32::from(rb) | rw);
        s.m.put_f32(FRAME + 0x18, f32::from_bits(f18.to_bits()));
        run(&mut s, v);
        assert_eq!(s.m.read_u32(REPORT + 4), want, "frame {fb:#x}/{fhi:#x} record {rb:#x}/{rw:#x} {f18}");
    }
}

#[test]
fn a_flag_on_the_record_takes_its_other_point() {
    let (mut s, v) = world(3);
    s.m.write_u8(RECORD + 4, 1);
    run(&mut s, v);
    assert_eq!(s.m.read_u32(REPORT + 0x18), 0x4848);
}

#[test]
fn a_unit_victim_and_a_type_12_victim_run_their_callees() {
    let (mut s, v) = world(0);
    s.m.write_u32(FRAME + 0x30, 0x1234);
    run(&mut s, v);
    assert_eq!(s.calls, [format!("c9e70 {:x} 1234 {RECORD:x} {REPORT:x}", v.raw())]);
    let (mut s, v) = world(12);
    s.m.write_u32(FRAME + 0x30, 0x1234);
    run(&mut s, v);
    assert_eq!(s.calls, [format!("119280 {:x} 1234 {REPORT:x}", v.raw())]);
}

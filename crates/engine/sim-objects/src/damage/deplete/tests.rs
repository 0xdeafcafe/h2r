//! The kernel by hand. The differential against the lifted `d6800` is
//! `sim_bridge::sim_damage_appliers`'s.

use super::*;

const NONE: Datum = Datum::NONE;
use crate::lights::block_on;

const OBJECT: Datum = Datum(0xe200_0001);
const PARENT: Datum = Datum(0xe200_0002);
const CHILD_A: Datum = Datum(0xe200_0003);
const CHILD_B: Datum = Datum(0xe200_0004);

struct Fake {
    mode4: bool,
    flags: u16,
    parent_flags: u16,
    parent_kind: u8,
    kind: u8,
    child_kind: u8,
    child_word: u16,
    attach: u32,
    parent: u32,
    info: u32,
    section_bits: Vec<u8>,
    record: [u8; 0x34],
    after_effect: [u8; 0x34],
    entries: Vec<(Datum, u16)>,
    at: usize,
    calls: Vec<String>,
    high: Vec<u8>,
}

impl Default for Fake {
    fn default() -> Self {
        Self {
            mode4: false,
            flags: 0,
            parent_flags: 0,
            parent_kind: 0,
            kind: 0,
            child_kind: 0,
            child_word: 0,
            attach: 0,
            parent: 0,
            info: 0,
            section_bits: Vec::new(),
            record: [0; 0x34],
            after_effect: [0; 0x34],
            entries: Vec::new(),
            at: 0,
            calls: Vec::new(),
            high: Vec::new(),
        }
    }
}

impl DepleteHost for Fake {
    fn mode_is_silent(&self) -> bool {
        self.mode4
    }
    fn body_address(&self, _: Datum) -> u32 {
        0xb0d1
    }
    fn flag_byte(&self, _: Datum) -> u8 {
        self.flags as u8
    }
    fn flag_word(&self, _: Datum) -> u16 {
        self.parent_flags
    }
    fn or_flag_byte(&mut self, _: Datum, bits: u8) {
        self.flags |= u16::from(bits);
        self.calls.push(format!("flag {bits:#x}"));
    }
    fn or_flag_high(&mut self, _: Datum, bits: u8) {
        self.high.push(bits);
    }
    fn kind(&self, h: Datum) -> u8 {
        match h {
            OBJECT => self.kind,
            PARENT => self.parent_kind,
            _ => self.child_kind,
        }
    }
    fn attach_word(&self, _: Datum) -> Datum {
        Datum(self.attach)
    }
    fn first_child(&self, _: Datum) -> Datum {
        CHILD_A
    }
    fn next_sibling(&self, h: Datum) -> Datum {
        if h == CHILD_A { CHILD_B } else { NONE }
    }
    fn parent(&self, _: Datum) -> Datum {
        Datum(self.parent)
    }
    fn word_1fc(&self, _: Datum) -> u16 {
        self.child_word
    }
    fn info(&mut self) -> u32 {
        self.info
    }
    fn count(&self, _: u32) -> i32 {
        self.section_bits.len() as i32
    }
    fn section_flags(&self, _: u32, i: u32) -> u8 {
        self.section_bits[i as usize]
    }
    fn clear_record(&mut self) {
        self.record = [0; 0x34];
    }
    fn record(&self) -> [u8; 0x34] {
        self.record
    }
    fn set_record_flags(&mut self, v: u32) {
        self.record[0x30..0x34].copy_from_slice(&v.to_le_bytes());
    }
    fn iter_owner(&self) -> Datum {
        self.entries[self.at - 1].0
    }
    fn iter_word(&self) -> u16 {
        self.entries[self.at - 1].1
    }
    async fn announce(&mut self) {
        self.calls.push("announce".into());
    }
    async fn attach(&mut self, w: Datum) {
        self.calls.push(format!("attach {:#x}", w.0));
    }
    async fn section_effect(&mut self, _: u32, owner: u32, i: u32) {
        self.calls.push(format!("section {i} {owner:#x}"));
        // dae60 fills the record.
        self.record = self.after_effect;
    }
    async fn child_effect(&mut self, c: Datum, owner: u32) {
        self.calls.push(format!("child {:#x} {owner:#x}", c.0));
    }
    async fn shield_depleted(&mut self) {
        self.calls.push("shield".into());
    }
    async fn iter_begin(&mut self, p: Datum) {
        self.at = 0;
        self.calls.push(format!("begin {:#x}", p.0));
    }
    async fn iter_next(&mut self) -> bool {
        self.at += 1;
        self.at <= self.entries.len()
    }
    async fn parent_notice(&mut self, p: Datum) {
        self.calls.push(format!("notice {:#x}", p.0));
    }
    async fn record_effect(&mut self, a: u32, b: u32) -> u32 {
        self.calls.push(format!("record {a:#x} {b:#x}"));
        0xec01
    }
    async fn finish(&mut self) -> u32 {
        self.calls.push("finish".into());
        0xf1f1
    }
}

#[test]
fn an_already_depleted_body_does_nothing() {
    let mut h = Fake { flags: 4, ..Default::default() };
    assert_eq!(block_on(deplete(&mut h, OBJECT, 0x77, 1, 0)), 0xb0d1);
    assert!(h.calls.is_empty());
}

#[test]
fn the_plain_path_runs_the_announce_and_the_shield_step() {
    let mut h = Fake { parent: u32::MAX, attach: u32::MAX, ..Default::default() };
    block_on(deplete(&mut h, OBJECT, 0x77, 1, 1));
    assert_eq!(h.calls, ["flag 0x4", "announce", "shield"]);
    assert_eq!(u32::from_le_bytes(h.record[0x30..0x34].try_into().unwrap()), 0x400);
}

#[test]
fn the_sections_children_and_record_run_in_order() {
    let mut after = [0u8; 0x34];
    after[0x2c] = 1;
    after[0x30] = 4;
    let mut h = Fake {
        parent: u32::MAX,
        attach: 9,
        info: 0x1000,
        section_bits: vec![2, 0, 3],
        kind: 1,
        child_word: 5,
        after_effect: after,
        ..Default::default()
    };
    assert_eq!(block_on(deplete(&mut h, OBJECT, 0x77, 0, 0)), 0xf1f1);
    // The child kind is 0: both children are told.
    assert_eq!(
        h.calls,
        [
            "flag 0x4",
            "announce",
            "attach 0x9",
            "section 0 0x77",
            "section 2 0x77",
            "child 0xe2000003 0x77",
            "child 0xe2000004 0x77",
            "shield",
            "record 0x1 0x40000",
            "finish",
        ]
    );
}

#[test]
fn mode_4_skips_the_effects_but_not_the_shield_step() {
    let mut after = [0u8; 0x34];
    after[0x2c] = 1;
    after[0x30] = 4;
    let mut h = Fake {
        mode4: true,
        parent: PARENT.0,
        info: 1,
        section_bits: vec![2],
        kind: 1,
        after_effect: after,
        ..Default::default()
    };
    h.attach = u32::MAX;
    block_on(deplete(&mut h, OBJECT, 0, 1, 0));
    assert_eq!(h.calls, ["flag 0x4", "announce", "shield"]);
}

#[test]
fn the_parent_is_noticed_only_when_every_entry_is_the_object_or_empty() {
    let base = || Fake {
        parent: PARENT.0,
        attach: u32::MAX,
        parent_flags: 0x1000,
        parent_kind: 1,
        ..Default::default()
    };
    let mut h = Fake { entries: vec![(OBJECT, 3), (Datum(7), 0xffff)], ..base() };
    block_on(deplete(&mut h, OBJECT, 0, 1, 0));
    assert_eq!(h.calls.last().unwrap(), &format!("notice {:#x}", PARENT.0));
    assert_eq!(h.high, [0x20]);

    let mut h = Fake { entries: vec![(Datum(8), 3)], ..base() };
    block_on(deplete(&mut h, OBJECT, 0, 1, 0));
    assert!(h.high.is_empty());
    assert!(!h.calls.iter().any(|c| c.starts_with("notice")));

    // The notify byte clear, or a parent of type 2, skips the iterator.
    let mut h = base();
    block_on(deplete(&mut h, OBJECT, 0, 0, 0));
    assert!(!h.calls.iter().any(|c| c.starts_with("begin")));
    let mut h = Fake { parent_kind: 2, ..base() };
    block_on(deplete(&mut h, OBJECT, 0, 1, 0));
    assert!(!h.calls.iter().any(|c| c.starts_with("begin")));
}

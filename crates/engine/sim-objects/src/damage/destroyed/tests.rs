//! The kernel by hand. The differential against the lifted `d6bc0` is
//! `sim_bridge::sim_damage_appliers`'s.

use super::*;
use crate::lights::block_on;

#[derive(Default)]
struct Fake {
    kind: u8,
    info: u32,
    counts: Vec<i32>,
    flags: Vec<u8>,
    calls: Vec<String>,
    finish: u32,
    reads: usize,
}

impl DestroyedHost for Fake {
    fn kind(&self) -> u8 {
        self.kind
    }
    fn info(&mut self) -> u32 {
        self.calls.push("info".into());
        self.info
    }
    fn owner(&self) -> u32 {
        0xab
    }
    fn count(&self, _: u32) -> i32 {
        *self.counts.last().unwrap()
    }
    fn section_flags(&self, _: u32, index: u32) -> u8 {
        self.flags[index as usize]
    }
    fn clear_record(&mut self) {
        let _ = self.reads;
    }
    async fn deplete(&mut self, owner: u32) {
        self.calls.push(format!("deplete {owner:#x}"));
    }
    async fn section_effect(&mut self, _: u32, owner: u32, index: u32) {
        self.calls.push(format!("section {index} {owner:#x}"));
    }
    async fn unit_destroyed(&mut self) {
        self.calls.push("unit".into());
    }
    async fn detach_children(&mut self) {
        self.calls.push("detach".into());
    }
    async fn finish(&mut self) -> u32 {
        self.calls.push("finish".into());
        self.finish
    }
}

#[test]
fn sections_with_bit_three_get_an_effect_in_order() {
    let mut h = Fake { info: 7, counts: vec![3], flags: vec![8, 0, 0xff], finish: 9, ..Default::default() };
    assert_eq!(block_on(destroyed(&mut h)), 9);
    assert_eq!(h.calls, ["deplete 0xab", "info", "section 0 0xab", "section 2 0xab", "unit", "detach", "finish"]);
}

#[test]
fn no_information_or_no_sections_skips_the_loop_and_a_typed_kind_skips_the_unit() {
    for (info, count) in [(0u32, 5i32), (7, 0), (7, -1)] {
        let mut h = Fake { info, counts: vec![count], kind: 2, ..Default::default() };
        block_on(destroyed(&mut h));
        assert_eq!(h.calls, ["deplete 0xab", "info", "detach", "finish"], "info {info} count {count}");
    }
}

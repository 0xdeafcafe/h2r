//! The kernels by hand. The differentials against the lifted `d6b60` and
//! `e6460` are `sim_bridge::sim_damage_appliers`'s.

use super::*;
use crate::lights::block_on;
use std::collections::HashMap;

#[derive(Default)]
struct Tree {
    first: HashMap<u32, u32>,
    next: HashMap<u32, u32>,
    claimed: Vec<u32>,
    calls: Vec<u32>,
}

impl ChildrenHost for Tree {
    fn body_address(&self, handle: u32) -> u32 {
        0x1000 + handle
    }
    fn first_child(&self, handle: u32) -> u32 {
        self.first.get(&handle).copied().unwrap_or(NONE)
    }
    fn next_sibling(&self, handle: u32) -> u32 {
        self.next.get(&handle).copied().unwrap_or(NONE)
    }
    async fn child_test(&mut self, child: u32) -> u32 {
        self.calls.push(child);
        if self.claimed.contains(&child) { 0x0102_0301 } else { 0x0102_0300 }
    }
}

#[test]
fn an_object_without_children_answers_its_body() {
    let mut t = Tree::default();
    assert_eq!(block_on(detach_children(&mut t, 5)), 0x1005);
    assert!(t.calls.is_empty());
}

#[test]
fn children_are_tested_in_order_and_unclaimed_ones_are_walked() {
    // 1 -> [2, 3, 4]; 3 has [6]; 2 is claimed (not walked), 4 is claimed.
    let mut t = Tree::default();
    t.first.insert(1, 2);
    t.next.insert(2, 3);
    t.next.insert(3, 4);
    t.first.insert(3, 6);
    t.claimed = vec![2, 4];
    let eax = block_on(detach_children(&mut t, 1));
    // 3's walk tests 6 (unclaimed, no children: its body, 0x1006) and the last
    // call was 4's, claimed: its `eax`.
    assert_eq!(t.calls, [2, 3, 6, 4]);
    assert_eq!(eax, 0x0102_0301);
}

#[test]
fn a_walk_that_ends_in_a_childless_child_answers_that_childs_body() {
    let mut t = Tree::default();
    t.first.insert(1, 2);
    assert_eq!(block_on(detach_children(&mut t, 1)), 0x1002);
}

struct Unit {
    leaves: u32,
    flags: u32,
    word: u16,
    calls: Vec<String>,
}

impl UnitDestroyedHost for Unit {
    fn body_address(&self) -> u32 {
        0x7000
    }
    fn leaves(&self) -> u32 {
        self.leaves
    }
    fn flags(&self) -> u32 {
        self.flags
    }
    fn leaves_word(&self) -> u16 {
        self.word
    }
    async fn place(&mut self) {
        self.calls.push("place".into());
    }
    async fn spawn(&mut self, leaves: u32, word: u32) -> u32 {
        self.calls.push(format!("spawn {leaves:#x} {word:#x}"));
        0xabcd
    }
}

#[test]
fn a_unit_leaves_its_record_only_when_the_flag_and_the_definition_say_so() {
    let mut u = Unit { leaves: NONE, flags: 0, word: 0, calls: vec![] };
    assert_eq!(block_on(unit_destroyed(&mut u)), 0x7000);
    let mut u = Unit { leaves: 4, flags: 0x1234_5600, word: 0, calls: vec![] };
    assert_eq!(block_on(unit_destroyed(&mut u)), 0x0012_3456);
    assert!(u.calls.is_empty());
    let mut u = Unit { leaves: 4, flags: 0x0000_0100, word: 0xfffe, calls: vec![] };
    assert_eq!(block_on(unit_destroyed(&mut u)), 0xabcd);
    assert_eq!(u.calls, ["place", "spawn 0x4 0xfffe"]);
}

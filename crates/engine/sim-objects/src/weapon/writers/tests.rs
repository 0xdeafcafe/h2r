//! The writers by hand over a fake host. The differential against the lifted
//! bodies is `sim_bridge::sim_weapon_writers`'s.

use super::*;
use crate::lights::block_on;

const WEAPON: u32 = 0xe200_0001;

/// The magazine record's words the kernels read.
#[derive(Clone, Copy, Default)]
struct Magazine {
    flags: u8,
    capacity: i16,
    per_fill: i16,
    start_effect: u32,
    reload_effect: u32,
}

#[derive(Default)]
struct Fake {
    calls: Vec<String>,
    def: Definition,
    mag: Magazine,
    count: u32,
    notify: u32,
    effect: u32,
    replicate: u32,
}

impl WriterHost for Fake {
    fn definition(&self, _: &ObjectRecord) -> Definition {
        self.def
    }
    fn magazine(&self, _: &ObjectRecord, _: i32, at: u32, _: u32) -> u32 {
        match at {
            magazine_at::FLAGS => u32::from(self.mag.flags),
            magazine_at::CAPACITY => u32::from(self.mag.capacity as u16),
            magazine_at::PER_FILL => u32::from(self.mag.per_fill as u16),
            magazine_at::START_EFFECT => self.mag.start_effect,
            magazine_at::RELOAD_EFFECT => self.mag.reload_effect,
            _ => panic!("an unexpected magazine word {at:#x}"),
        }
    }
    async fn rounds(&mut self, _: &mut ObjectRecord, _: u32, magazine: i32) -> u32 {
        self.calls.push(format!("rounds {magazine}"));
        self.count
    }
    async fn set_state(&mut self, _: &mut ObjectRecord, _: u32, state: u32) -> u32 {
        self.calls.push(format!("state {state}"));
        0x1234_5678
    }
    async fn notify(&mut self, _: &mut ObjectRecord, code: u32, ecx: u32, _: u32, magazine: u32) -> u32 {
        assert_eq!(ecx, 0x1234_5678);
        self.calls.push(format!("notify {code} {magazine:#x}"));
        self.notify
    }
    async fn start_effect(&mut self, _: &mut ObjectRecord, effect: u32, _: u32) -> u32 {
        self.calls.push(format!("effect {effect:#x}"));
        self.effect
    }
    async fn rounds_changed(&mut self, _: &mut ObjectRecord, _: u32, magazine: i32, delta: i32) {
        self.calls.push(format!("changed {magazine} {delta}"));
    }
    async fn replicate(&mut self, _: &mut ObjectRecord, _: u32) -> u32 {
        self.calls.push("replicate".into());
        self.replicate
    }
}

fn body() -> ObjectRecord {
    ObjectRecord { body: vec![0; 0x248], ..Default::default() }
}

fn set_state(b: &mut ObjectRecord, magazine: i32, state: i16) {
    b.set_weapon_at::<i16>(part::magazine(magazine, 0), state);
}

#[test]
fn marking_a_barrel_sets_its_bit_and_answers_its_state() {
    let mut b = body();
    let eax = mark_barrel(&mut b, 0x5000_0000, WEAPON, 2, 1, 4);
    assert_eq!(eax, (0x5000_0000u32 + 0x1a4 + 0x34) & !0xff | 1);
    assert_eq!(b.body[0x1a8 + 0x34], 4);
    assert_eq!(b.body[0x1a8], 0);
    mark_barrel(&mut b, 0x5000_0000, WEAPON, 2, 1, 0x20);
    assert_eq!(b.body[0x1a8 + 0x34], 0x24);
}

#[test]
fn a_barrel_past_the_count_leaves_the_body_and_the_slot_times_three() {
    let mut b = body();
    let before = b.clone();
    assert_eq!(mark_barrel(&mut b, 0x5000_0000, WEAPON, 2, 2, 4), (1 * 3) & !0xff);
    assert_eq!(mark_barrel(&mut b, 0x5000_0000, 0xe200_0100, 0, 0, 4), 0x300 & !0xff);
    assert_eq!(b, before);
}

#[test]
fn a_start_refused_by_its_state_answers_the_state_less_five() {
    for (state, want) in [(1i16, 1u32.wrapping_sub(5) & !0xff), (2, 2u32.wrapping_sub(5) & !0xff), (4, 0), (6, 1 & !0xff)] {
        let mut b = body();
        set_state(&mut b, 0, state);
        let mut h = Fake::default();
        assert_eq!(block_on(magazine_start(&mut h, &mut b, WEAPON, 0)), want, "state {state}");
        assert!(h.calls.is_empty());
    }
}

#[test]
fn state_four_starts_only_for_a_kind_one_definition() {
    let mut b = body();
    set_state(&mut b, 0, 4);
    let mut h = Fake { def: Definition { kind: 1 }, count: 5, mag: Magazine { capacity: 9, ..Default::default() }, ..Default::default() };
    assert_eq!(block_on(magazine_start(&mut h, &mut b, WEAPON, 0)) as u8, 1);
    // The reload code was 3.
    assert!(h.calls.contains(&"notify 3 0x0".to_string()), "{:?}", h.calls);
}

#[test]
fn a_start_runs_its_callees_in_retails_order() {
    let mut b = body();
    let mut h = Fake {
        count: 3,
        effect: 0x1234_5678,
        mag: Magazine { capacity: 4, start_effect: 0xe1, ..Default::default() },
        ..Default::default()
    };
    // Magazine -1 is read at `0x224 - 0x10` and `+8`; use magazine 1.
    set_state(&mut b, 1, 0);
    let eax = block_on(magazine_start(&mut h, &mut b, WEAPON, 1));
    assert_eq!(eax, 0x1234_5601);
    assert_eq!(h.calls, ["rounds 1", "state 6", "notify 1 0x1", "effect 0xe1"]);
}

#[test]
fn a_start_stops_at_a_full_magazine_or_no_rounds() {
    let mut b = body();
    b.set_weapon_at::<u16>(part::magazine(0, 8), 4);
    let mut h = Fake { count: 0x1234, mag: Magazine { capacity: 4, ..Default::default() }, ..Default::default() };
    assert_eq!(block_on(magazine_start(&mut h, &mut b, WEAPON, 0)), 0x1200);
    assert_eq!(h.calls, ["rounds 0"]);
    let mut h = Fake { count: 0, mag: Magazine { capacity: 4, ..Default::default() }, ..Default::default() };
    let mut b = body();
    assert_eq!(block_on(magazine_start(&mut h, &mut b, WEAPON, 0)), 0);
}

#[test]
fn a_busy_weapon_refuses_a_start_with_the_idle_leaves_eax() {
    let mut b = body();
    b.body[0x20c] = 1;
    let mut h = Fake::default();
    assert_eq!(block_on(magazine_start(&mut h, &mut b, WEAPON, 0)), 0);
    assert_eq!(block_on(magazine_begin(&mut h, &mut b, WEAPON, 0)), 0);
    assert!(h.calls.is_empty());
}

#[test]
fn a_fill_adds_the_smaller_count_up_to_the_capacity() {
    let mut b = body();
    b.set_weapon_at::<u16>(part::magazine(0, 8), 2);
    let mut h = Fake { count: 10, replicate: 0x77, mag: Magazine { capacity: 5, per_fill: 8, ..Default::default() }, ..Default::default() };
    assert_eq!(block_on(magazine_fill(&mut h, &mut b, WEAPON, 0)), 0x77);
    assert_eq!(b.weapon_at::<u16>(part::magazine(0, 8)), 5);
    assert_eq!(b.weapon_at::<i16>(part::magazine(0, 0xc)), -1);
    assert_eq!(b.weapon_at::<i16>(part::magazine(0, 0xe)), -1);
    // The flag bit 3 is clear: `100b80` is not told.
    assert_eq!(h.calls, ["rounds 0", "replicate"]);
}

#[test]
fn a_fill_with_the_report_bit_tells_the_change() {
    let mut b = body();
    b.set_part_field(WeaponPart::FLAGS, 8);
    b.set_weapon_at::<u16>(part::magazine(1, 8), 2);
    let mut h = Fake { count: 2, mag: Magazine { capacity: 9, per_fill: 8, flags: 1, ..Default::default() }, ..Default::default() };
    block_on(magazine_fill(&mut h, &mut b, WEAPON, 0xffff_0001));
    // The flag emptied the magazine first; two rounds were loaded.
    assert_eq!(b.weapon_at::<u16>(part::magazine(1, 8)), 2);
    assert_eq!(h.calls, ["rounds 1", "changed 1 2", "replicate"]);
}

#[test]
fn a_begin_starts_the_reload_state() {
    let mut b = body();
    set_state(&mut b, 1, 5);
    let mut h = Fake { notify: 0x4242, mag: Magazine { reload_effect: 0xe2, ..Default::default() }, ..Default::default() };
    assert_eq!(block_on(magazine_begin(&mut h, &mut b, WEAPON, 1)), 0x4242);
    assert_eq!(h.calls, ["effect 0xe2", "state 4", "notify 6 0x1"]);
}

#[test]
fn a_begin_refused_by_its_state_answers_the_state_less_five_whole() {
    for (state, want) in [(4i16, 0u32), (1, 1u32.wrapping_sub(5)), (3, 3u32.wrapping_sub(5))] {
        let mut b = body();
        set_state(&mut b, 0, state);
        let mut h = Fake::default();
        assert_eq!(block_on(magazine_begin(&mut h, &mut b, WEAPON, 0)), want, "state {state}");
    }
}

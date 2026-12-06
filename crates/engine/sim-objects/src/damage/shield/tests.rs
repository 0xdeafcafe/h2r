//! The kernel by hand. The differential against the lifted `d6a70` is
//! `sim_bridge::sim_damage_appliers`'s.

use super::*;
use crate::lights::block_on;
use guest_layout::RecordImage;

#[derive(Default)]
struct Fake {
    body: DamageBody,
    info: u32,
    owner: u32,
    effect_word: u32,
    shield_effect: u32,
    calls: Vec<String>,
    sum: Option<f32>,
    flags: Option<u16>,
}

impl ShieldHost for Fake {
    fn body(&self) -> DamageBody {
        DamageBody::from_retail(&self.body.to_retail())
    }
    fn set_shield_sum(&mut self, v: f32) {
        self.sum = Some(v);
    }
    fn set_flags(&mut self, v: u16) {
        self.flags = Some(v);
    }
    fn info(&mut self) -> u32 {
        self.calls.push("info".into());
        self.info
    }
    fn info_effect(&self, _: u32) -> u32 {
        self.effect_word
    }
    fn owner(&self) -> u32 {
        self.owner
    }
    async fn recharge_effect(&mut self, effect: u32, owner: u32) {
        self.calls.push(format!("recharge {effect:#x} {owner:#x}"));
    }
    async fn shield_effect(&mut self) -> u32 {
        self.calls.push("shield".into());
        self.shield_effect
    }
}

fn fake(flags: u16, vitality: f32, info: u32) -> Fake {
    let mut body = DamageBody::default();
    body.set_flags(flags);
    body.set_shield_vitality(vitality);
    Fake { body, info, owner: 0xfeed, effect_word: 0xe5, shield_effect: 0x1234_5678, ..Default::default() }
}

#[test]
fn a_set_flag_ends_the_step_over_the_slot_times_three() {
    let mut h = fake(0x0008 | 0x40, 1.0, 1);
    assert_eq!(block_on(shield_depleted(&mut h, 5)), (15 & !0xff) | 0x40 >> 3 | 1);
    assert!(h.calls.is_empty() && h.sum.is_none() && h.flags.is_none());
    let mut h = fake(0x00f8, 1.0, 1);
    assert_eq!(block_on(shield_depleted(&mut h, 0x100)), 0x300 | 0x1f);
}

#[test]
fn a_positive_vitality_with_information_starts_the_recharge_effect() {
    let mut h = fake(0x0100, 0.5, 0x4000);
    assert_eq!(block_on(shield_depleted(&mut h, 1)), 0x1234_5678);
    assert_eq!(h.calls, ["info", "recharge 0xe5 0xfeed", "shield"]);
    assert_eq!(h.sum, Some(0.0));
    assert_eq!(h.flags, Some(0x0108));
}

#[test]
fn no_vitality_or_no_information_skips_the_recharge_effect() {
    for (vitality, info) in [(0.0, 7), (-1.0, 7), (f32::NAN, 7), (1.0, 0)] {
        let mut h = fake(0, vitality, info);
        block_on(shield_depleted(&mut h, 1));
        assert_eq!(h.calls, ["info", "shield"], "vitality {vitality} info {info}");
        assert_eq!(h.flags, Some(0x0008));
    }
}

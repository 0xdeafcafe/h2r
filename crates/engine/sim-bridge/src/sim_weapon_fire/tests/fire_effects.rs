//! `1039a0` and `103a60` against the lifted bodies. Their callees (`101ec0`,
//! `17b160`, `176780`, `1766b0`, `189060`) are stubs.

use super::*;
use sim_objects::weapon_fire::effects::{EFFECT_GROUP, SOUND_GROUP};

/// An effect handle whose low word is 5 (so its tag entry is `TAGS + 0x50`).
const EFFECT: u32 = 0x2222_0005;
/// One with the sign bit of its low word set: the entry is below the table.
const NEGATIVE: u32 = 0x2222_fff0;
const SOUND_A: u32 = 0x0046_87a8;
const SOUND_B: u32 = 0x0046_8788;
const INSTANCE: u32 = 0x3333_0007;
const ONE: u32 = 0x3f80_0000;

fn start_effect_fn(cx: Cx) -> EntryFuture {
    Box::pin(start_effect(cx))
}

fn holder_effect_fn(cx: Cx) -> EntryFuture {
    Box::pin(holder_effect(cx))
}

#[test]
fn start_effect_matches() {
    for effect in [NONE, EFFECT, NEGATIVE] {
        for group in [EFFECT_GROUP, SOUND_GROUP, 0x1111_2222] {
            for flags in [0u8, 1] {
                for holder in [NONE, GRAND] {
                    for probe in [0u32, 1, 0x100] {
                        for instance in [NONE, INSTANCE] {
                            let mut w = world([0; 3]);
                            put8(&mut w, body(1) + 0x12c, flags);
                            put(&mut w, body(1) + 0x154, 0x4455);
                            // The group word at the effect's tag entry.
                            let index = effect as u16 as i16 as i32;
                            let at = (TAGS as i32 + (index << 4)) as u32;
                            put(&mut w, at, group);
                            put(&mut w, SOUND_A, 0xa1a1_a1a1);
                            put(&mut w, SOUND_B, 0xb2b2_b2b2);
                            let stubs = [
                                Stub::new(callee::HOLDER, 0, 0, holder),
                                Stub::new(callee::EFFECT_PROBE, 1, 4, probe),
                                Stub::new(callee::EFFECT_SPAWN, 4, 16, 0x5150),
                                Stub::new(callee::SOUND_START, 3, 12, 0x9999),
                            ];
                            let name = format!("1039a0 {effect:#x} {group:#x} {flags} {holder:#x} {probe:#x} {instance:#x}");
                            let r = Regs { ecx: WEAPON, ..regs(effect) };
                            if !run(&name, points::WEAPON_START_EFFECT.base, &w, r, &[instance, ONE, 0x1234], &stubs, u32::MAX, &start_effect_fn) {
                                return;
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn holder_effect_matches() {
    for effect in [NONE, EFFECT] {
        for holder in [NONE, GRAND] {
            let w = world([0; 3]);
            let stubs = [Stub::new(callee::HOLDER, 0, 0, holder), Stub::new(callee::HOLDER_SPAWN, 4, 16, 0x6160)];
            let name = format!("103a60 {effect:#x} {holder:#x}");
            let r = Regs { esi: effect, ..regs(WEAPON) };
            if !run(&name, points::WEAPON_HOLDER_EFFECT.base, &w, r, &[], &stubs, u32::MAX, &holder_effect_fn) {
                return;
            }
        }
    }
}

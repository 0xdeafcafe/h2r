//! `1008f0` and `100b80` against the lifted bodies. Their callees (the
//! source test `106030` and the change mark `b7360`) are stubs; the rounds
//! of the object and of a second weapon of the same tag in the holder's slots
//! are compared after the take.

use super::*;
use sim_objects::weapon_fire::ammo::callee::{MARK_CHANGED, SOURCE_TEST};

const TABLE: u32 = 0x0062_6000;

fn ammo_total_fn(cx: Cx) -> EntryFuture {
    Box::pin(ammo_total(cx))
}

fn ammo_take_fn(cx: Cx) -> EntryFuture {
    Box::pin(ammo_take(cx))
}

/// The weapon (slot 1) and a second weapon of its tag (slot 2) in the
/// holder's (slot 3) first two slots, `holder` the weapon's holder.
fn weapons(holder: u32, own: i16, other: i16, index: u32) -> Writes {
    let mut w = world([0; 3]);
    put(&mut w, body(1) + 0x154, holder);
    put(&mut w, body(2), tag(1));
    put(&mut w, def(1) + 0x2c0, 2);
    put(&mut w, def(1) + 0x2c4, TABLE);
    put(&mut w, body(3) + 0x218, WEAPON);
    put(&mut w, body(3) + 0x21c, PARENT);
    put(&mut w, body(3) + 0x220, NONE);
    put(&mut w, body(3) + 0x224, GRAND);
    for slot in 0..3u32 {
        put16(&mut w, body(1) + 0x224 + 16 * slot + 6, own as u16);
        put16(&mut w, body(2) + 0x224 + 16 * slot + 6, other as u16);
        put16(&mut w, TABLE + 0x5c * slot + 0xc, (7 + slot) as u16);
    }
    let _ = index;
    w
}

#[test]
fn ammo_total_matches() {
    for source in [0u32, 1] {
        for holder in [NONE, GRAND] {
            for skip in [0u32, 1, 0x100] {
                for index in [0u32, 1, 2] {
                    let w = weapons(holder, 5, -3, index);
                    let stubs = [Stub::new(SOURCE_TEST, 0, 0, source)];
                    let case = Case {
                        point: points::WEAPON_AMMO_TOTAL.base,
                        writes: &w,
                        regs: regs(index),
                        stack: &[WEAPON, skip],
                        stubs: &stubs,
                        watch: &[],
                    };
                    let name = format!("1008f0 {source} {holder:#x} {skip:#x} {index}");
                    if !check(&name, &case, &ammo_total_fn) {
                        return;
                    }
                }
            }
        }
    }
}

#[test]
fn ammo_take_matches() {
    for source in [0u32, 1] {
        for holder in [NONE, GRAND] {
            for index in [0u32, 1, 2] {
                for amount in [0u32, 3, 5, 6, 9, 10, 100] {
                    let w = weapons(holder, 5, 4, index);
                    let stubs = [Stub::new(SOURCE_TEST, 0, 0, source), Stub::new(MARK_CHANGED, 0, 0, 0)];
                    let case = Case {
                        point: points::WEAPON_AMMO_TAKE.base,
                        writes: &w,
                        regs: regs(index),
                        stack: &[WEAPON, amount],
                        stubs: &stubs,
                        watch: &[(body(1) + 0x224, 0x30), (body(2) + 0x224, 0x30)],
                    };
                    let name = format!("100b80 {source} {holder:#x} {index:#x} {amount}");
                    if !check_masked(&name, &case, &ammo_take_fn, 0xff) {
                        return;
                    }
                }
            }
        }
    }
}

//! `fa100` and `15cca0` against the lifted bodies. `fa100`'s callee (`f8eb0`)
//! and `15cca0`'s (`196ef0`, `196e60`) are stubs.

use super::*;
use crate::lifted_diff::STACK;
use sim_objects::weapon_fire::shots::globals;

const MODE_GLOBALS: u32 = 0x0061_0000;
const CLOCK: u32 = 0x0061_0100;
const ARRAY_PTR: u32 = 0x0061_0200;
const RECORDS: u32 = 0x0061_1000;
/// The object whose slot is 3.
const OBJECT: u32 = 0xe300_0003;
const NOW: u32 = 10_000;

fn barrel_projectile_fn(cx: Cx) -> EntryFuture {
    Box::pin(barrel_projectile(cx))
}

fn shot_record_fn(cx: Cx) -> EntryFuture {
    Box::pin(shot_record(cx))
}

#[test]
fn barrel_projectile_matches() {
    for flags in [0u32, 1 << 5, !0, 1 << 4] {
        let mut w = world([0; 3]);
        put(&mut w, def(1) + 0xbc, flags);
        for (i, v) in [0x1111_1111u32, 0x2222_2222, 0x3333_3333].into_iter().enumerate() {
            put(&mut w, body(1) + 0x88 + 4 * i as u32, v);
        }
        let stubs = [Stub::new(addr::PROJECTILE_STEP, 2, 8, 0x7777)];
        let case = Case {
            point: points::BARREL_PROJECTILE.base,
            writes: &w,
            regs: Regs { ecx: WEAPON, ..regs(JUNK) },
            stack: &[],
            stubs: &stubs,
            watch: &[(STACK - 0xc, 12)],
        };
        if !check(&format!("fa100 {flags:#x}"), &case, &barrel_projectile_fn) {
            return;
        }
    }
}

/// The eight records' (id, time offset below now) patterns.
const PATTERNS: [[(u16, u32); 8]; 4] = [
    // All valid; one past the limit (slot 3).
    [(0x10, 5), (0x11, 10), (0x12, 3), (0x13, 200), (0x14, 1), (0x15, 2), (0x16, 4), (0x17, 8)],
    // All valid and recent: the oldest, slot 1.
    [(0x10, 5), (0x11, 9), (0x12, 3), (0x13, 7), (0x14, 1), (0x15, 2), (0x16, 4), (0x17, 6)],
    // An empty slot (5).
    [(0x10, 5), (0x11, 9), (0x12, 3), (0x13, 7), (0x14, 1), (0xffff, 2), (0x16, 4), (0x17, 6)],
    // All the same age: the first.
    [(0x10, 7), (0x11, 7), (0x12, 7), (0x13, 7), (0x14, 7), (0x15, 7), (0x16, 7), (0x17, 7)],
];

#[test]
fn shot_record_matches() {
    let slot_records = RECORDS + 3 * 0x21c + 0x1d8;
    for table in [0u32, 0x9000_0001] {
        for mode in [0u32, 2] {
            for object in [NONE, OBJECT] {
                for rate in [1u16, 30] {
                    for pattern in PATTERNS {
                        for counter in [7u32, 0x1234_ffff] {
                            for byte in [0u32, 0x21, 0xff, 0x1ff] {
                                let mut w = world([0; 3]);
                                put(&mut w, globals::MODE_GLOBALS, MODE_GLOBALS);
                                put(&mut w, MODE_GLOBALS + 0xc14, mode);
                                // The tables of every mode index the case may name.
                                for m in [0u32, 2] {
                                    put(&mut w, globals::MODE_TABLE + 4 * m, table);
                                }
                                put(&mut w, globals::CLOCK, CLOCK);
                                put16(&mut w, CLOCK + 2, rate);
                                put(&mut w, CLOCK + 8, NOW);
                                put(&mut w, globals::RECORDS, ARRAY_PTR);
                                put(&mut w, ARRAY_PTR + 0x44, RECORDS);
                                for (i, (id, below)) in pattern.iter().enumerate() {
                                    let at = slot_records + 8 * i as u32;
                                    put16(&mut w, at, *id);
                                    put8(&mut w, at + 2, 0xee);
                                    put(&mut w, at + 4, NOW - below);
                                }
                                put(&mut w, globals::COUNTER, counter);
                                let stubs = [
                                    Stub::new(addr::SHOT_CODE, 0, 0, 0x1234_5678),
                                    Stub::new(addr::SHOT_TELL, 1, 4, 0xabcd_0001),
                                ];
                                let case = Case {
                                    point: points::WEAPON_SHOT_RECORD.base,
                                    writes: &w,
                                    regs: regs(JUNK),
                                    stack: &[object, byte],
                                    stubs: &stubs,
                                    watch: &[(slot_records, 64), (globals::COUNTER, 4)],
                                };
                                let name = format!("15cca0 {table:#x} {mode} {object:#x} {rate} {counter:#x} {byte:#x}");
                                if !check(&name, &case, &shot_record_fn) {
                                    return;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

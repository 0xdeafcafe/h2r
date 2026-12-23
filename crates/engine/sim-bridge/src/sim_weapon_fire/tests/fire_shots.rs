//! `fa100` and `15cca0` against the lifted bodies. `fa100`'s callee (`f8eb0`)
//! and `15cca0`'s (`196ef0`, `196e60`) are stubs.

use super::*;
use crate::lifted_diff::STACK;
use sim_objects::weapon_fire::shots::globals;
use sim_objects::weapon_fire::support::global::MOVERS;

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
        let stubs = [Stub::new(callee::PROJECTILE_STEP, 2, 8, 0x7777)];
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
                                    Stub::new(callee::SHOT_CODE, 0, 0, 0x1234_5678),
                                    Stub::new(callee::SHOT_TELL, 1, 4, 0xabcd_0001),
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

const TABLE: u32 = 0x0062_1000;
const OUT: u32 = 0x0062_0000;

fn support_velocity_fn(cx: Cx) -> EntryFuture {
    Box::pin(support_velocity(cx))
}

fn f(v: f32) -> Vec<u8> {
    v.to_bits().to_le_bytes().to_vec()
}

#[test]
fn support_velocity_matches() {
    // The object's chain is the weapon (slot 1) under slot 2, the root; the
    // support id is slot 3's handle.
    for word in [0u16, 1, 2, 4, 6] {
        for flag in [0u32, 1, 0x100] {
            for def_flag in [0u8, 0x80] {
                for count in [0u32, 1, 3] {
                    let mut w = world([0; 3]);
                    put(&mut w, body(1) + 0x14, PARENT);
                    put(&mut w, body(2) + 0x14, NONE);
                    put16(&mut w, body(2) + 0xc0, word);
                    put(&mut w, body(2) + 0xb8, GRAND);
                    put8(&mut w, def(3) + 2, def_flag);
                    put(&mut w, MOVERS, TABLE);
                    put(&mut w, TABLE + 0x1d80, count);
                    let keys = [GRAND, 0x1111, GRAND];
                    let active = [1u8, 1, 0];
                    for i in 0..3u32 {
                        put(&mut w, TABLE + 0x1d00 + 4 * i, keys[i as usize]);
                        let edi = TABLE + 0x40 + 0xe8 * i;
                        put8(&mut w, edi + 0xa5, active[i as usize]);
                        let fi = i as f32;
                        for (d, v) in [(-0x34i32, 0.5f32), (-0x30, -1.0), (-0x2c, 2.0), (-0x1c, 0.1), (-0x18, 0.2), (-0x14, 0.3), (-4, 0.7), (0, 0.9), (4, -0.4)] {
                            w.push(((edi as i32 + d) as u32, f(v + fi * 0.25)));
                        }
                    }
                    for (i, v) in [1.5f32, -2.0, 0.25].into_iter().enumerate() {
                        w.push((STACK - 0xc + 4 * i as u32, f(v)));
                    }
                    for i in 0..3u32 {
                        w.push((OUT + 4 * i, f(0.0)));
                    }
                    let stubs = [Stub::new(callee::WORLD_POSITION, 0, 0, 0)];
                    let case = Case {
                        point: points::OBJECT_SUPPORT_VELOCITY.base,
                        writes: &w,
                        regs: regs(JUNK),
                        stack: &[WEAPON, OUT, flag],
                        stubs: &stubs,
                        watch: &[(OUT, 12)],
                    };
                    if !check_masked(&format!("109e00 {word} {flag:#x} {def_flag:#x} {count}"), &case, &support_velocity_fn, 0xff) {
                        return;
                    }
                }
            }
        }
    }
}

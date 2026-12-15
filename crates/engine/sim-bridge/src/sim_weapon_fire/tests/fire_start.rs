//! `105e80`, `10d4e0` and `102540` against the lifted bodies. Their guest
//! callees (the animation records `1caed0`..`1cb0a0`, the effect spawn
//! `176780`, the gate `106030`, the import fraction `d1210`, the location
//! test `11c120`, `b9dd0`, the feedback `105fa0` and the slot installer
//! `105a80`) are stubs. `105e80`'s graph reset `105be0` runs as Rust, so
//! the lifted side runs its body.

use super::*;
use crate::lifted_diff::STACK;
use sim_objects::damage::guest::{ONE, ZERO};
use sim_objects::weapon_fire::addr;
use sim_objects::weapon_fire::detach::{CLOCK as DETACH_CLOCK, DRAW_SCALE, RNG};
use sim_objects::weapon_fire::ready::*;
use sim_objects::weapon_fire::start::*;

const CELL: u32 = 0x0062_b000;
const CLOCK_REC: u32 = 0x0062_b100;
const TRIGGERS: u32 = 0x0062_b200;
const BLOCKS: u32 = 0x0062_b400;
const VECTOR: u32 = 0x0062_b800;

fn ready_fn(cx: Cx) -> EntryFuture {
    Box::pin(weapon_ready(cx))
}

fn detached_fn(cx: Cx) -> EntryFuture {
    Box::pin(weapon_detached(cx))
}

fn start_fn(cx: Cx) -> EntryFuture {
    Box::pin(weapon_start(cx))
}

fn fl(v: f32) -> u32 {
    v.to_bits()
}

#[test]
fn ready_matches() {
    let a = STACK - 0x90;
    let b = STACK - 0xb0;
    for graph in [NONE, 3] {
        for word in [0xffffu16, 0] {
            for found in [0u32, 1] {
                for action in [NONE, 5] {
                    for action_ok in [0u32, 1] {
                        for flags in [0u8, 8] {
                            let mut w = world([0; 3]);
                            put(&mut w, body(1) + 0x250, graph);
                            put16(&mut w, body(1) + 0x256, word);
                            put(&mut w, body(1) + 0x254, 0x1357);
                            put(&mut w, body(1) + 0x258, fl(1.5));
                            put(&mut w, READY_SCALE_IN, fl(2.0));
                            put(&mut w, READY_SCALE_OUT, fl(0.25));
                            let find = Stub { effect: Some((a + 0x68, action)), ..Stub::new(READY_FIND_GRAPH, 1, 4, found) };
                            let run = Stub {
                                effect: Some((b + 0x10, u32::from(flags) << 8)),
                                second: Some((b + 0x1c, fl(6.0))),
                                ..Stub::new(READY_RUN, 2, 8, 0)
                            };
                            let stubs = [
                                Stub::new(READY_INIT_A, 0, 0, a),
                                find,
                                Stub::new(READY_INIT_B, 0, 0, 0),
                                Stub::new(READY_FIND_ACTION, 5, 20, action_ok),
                                Stub::new(READY_SET_RATE, 1, 4, 0),
                                run,
                                Stub::new(READY_RELEASE_A, 0, 0, 0),
                            ];
                            let case = Case {
                                point: points::WEAPON_READY.base,
                                writes: &w,
                                regs: regs(0),
                                stack: &[WEAPON],
                                stubs: &stubs,
                                watch: &[(body(1) + 0x250, 0x10)],
                            };
                            let name = format!("105e80 {graph:#x} {word:#x} {found} {action:#x} {action_ok} {flags}");
                            if !check_masked(&name, &case, &ready_fn, 0xff) {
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
fn detached_matches() {
    for timer in [0u16, 7] {
        for rate in [30i16, 1, -1] {
            for (low, high) in [(1.0f32, 3.0f32), (0.5, 0.5), (2.0, 1.0)] {
                for state in [0u32, 0x1234_5678, 0xffff_ffff] {
                    let mut w = world([0; 3]);
                    put(&mut w, RNG, CELL);
                    put(&mut w, CELL, state);
                    put(&mut w, DRAW_SCALE, 0x3780_0000);
                    put(&mut w, DETACH_CLOCK, CLOCK_REC);
                    put16(&mut w, CLOCK_REC + 2, rate as u16);
                    put16(&mut w, body(1) + 0x12e, timer);
                    put(&mut w, def(1) + 0x114, fl(low));
                    put(&mut w, def(1) + 0x118, fl(high));
                    put(&mut w, def(1) + 0x120, 0x3333_0001);
                    put(&mut w, body(1) + 0xc4, 0x1111_1111);
                    put(&mut w, body(1) + 0xc8, 0x2222_2222);
                    put16(&mut w, body(1) + 0xc2, 0x3333);
                    let stubs = [Stub::new(addr::EFFECT_SPAWN, 4, 16, 0x99)];
                    let case = Case {
                        point: points::WEAPON_DETACHED.base,
                        writes: &w,
                        regs: Regs { edx: WEAPON, ..regs(0) },
                        stack: &[],
                        stubs: &stubs,
                        watch: &[(body(1) + 0x12e, 2), (CELL, 4), (STACK - 0x14, 0x10), (STACK - 4, 2)],
                    };
                    let name = format!("10d4e0 {timer} {rate} {low} {high} {state:#x}");
                    if !check_masked(&name, &case, &detached_fn, 0) {
                        return;
                    }
                }
            }
        }
    }
}

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }

    fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.next() as usize % of.len()]
    }
}

#[test]
fn start_matches() {
    let mut r = Lcg(0x0010_2540);
    for case_no in 0..6000 {
        let mut w = world([0, 1, 1]);
        let barrels = r.pick(&[1u32, 2, 3]);
        let barrel = r.pick(&[0u32, 1, 0xffff, 0xffff_0001, 2, 3]);
        let magazine = r.pick(&[0xffffu16, 0, 1]);
        put(&mut w, ONE, fl(1.0));
        put(&mut w, ZERO, fl(0.0));
        put(&mut w, def(1) + 0x12c, r.pick(&[0u32, 1 << 11, 1 << 19, 1 << 25, (1 << 11) | (1 << 19), (1 << 25) | (1 << 11) | (1 << 19)]));
        put(&mut w, def(1) + 0x2d0, barrels);
        put(&mut w, def(1) + 0x2d4, BLOCKS);
        put(&mut w, def(1) + 0x2c8, r.pick(&[1u32, 2]));
        put(&mut w, def(1) + 0x2cc, TRIGGERS);
        put16(&mut w, def(1) + 0x292, r.pick(&[0u16, 1, 2]));
        put16(&mut w, TRIGGERS + 6, r.pick(&[5u16, 3]));
        for i in 0..3u32 {
            let rec = BLOCKS + 0xec * i;
            put(&mut w, rec, r.pick(&[0u32, 4]));
            put16(&mut w, rec + 0x28, magazine);
            put16(&mut w, rec + 0x2a, r.pick(&[0u16, 2, 5]));
            put16(&mut w, rec + 0x2c, r.pick(&[0u16, 1, 3]));
            let at = body(1) + 0x1a4 + 0x34 * i;
            put16(&mut w, at + 4, r.pick(&[0u16, 4, 0x40, 0x44]));
            put8(&mut w, at + 1, r.pick(&[0u8, 1, 2]));
        }
        for m in 0..2u32 {
            put16(&mut w, body(1) + 0x224 + (m << 4), r.pick(&[0u16, 1]));
            put16(&mut w, body(1) + 0x224 + (m << 4) + 8, r.pick(&[0u16, 1, 3, 6, 0xffff]));
        }
        put8(&mut w, body(1) + 0x12c, r.pick(&[0u8, 1]));
        put(&mut w, body(1) + 0x154, r.pick(&[GRAND, NONE]));
        put(&mut w, body(1) + 0x184, fl(r.pick(&[0.5f32, 1.0, 2.0])));
        put8(&mut w, body(1) + 0x16c, r.pick(&[0u8, 2]));
        put(&mut w, body(1) + 0x14, r.pick(&[PARENT, NONE]));
        put8(&mut w, body(2) + 0x10a, r.pick(&[0u8, 4]));
        let deferred = r.pick(&[0u32, 1, 0x100]);
        let stubs = [
            Stub::new(START_MODE_GATE, 0, 0, r.pick(&[0u32, 1])),
            Stub { xmm0: fl(r.pick(&[0.0f32, 1.0])), ..Stub::new(START_IMPORT_FRACTION, 0, 0, 0) },
            Stub::new(addr::WORLD_POSITION, 0, 0, VECTOR),
            Stub::new(START_LOCATION_TEST, 1, 4, r.pick(&[0u32, 1])),
            Stub::new(START_FEEDBACK, 1, 4, 0),
            Stub::new(START_SLOT, 2, 8, 0),
        ];
        let case = Case {
            point: points::WEAPON_START.base,
            writes: &w,
            regs: regs(JUNK),
            stack: &[WEAPON, barrel, deferred],
            stubs: &stubs,
            watch: &[],
        };
        let name = format!("102540 case {case_no} barrel {barrel:#x} deferred {deferred:#x}");
        if !check_masked(&name, &case, &start_fn, 0xff) {
            return;
        }
    }
}

//! `104150` against the lifted body, for a barrel that fires with no unit
//! (so no seat and no player aim: the marker's own point and direction),
//! with and without the aiming error and the cone, one projectile. Every
//! guest callee is a stub: the barrel's effect `101b10`, the holder `101ec0`,
//! the markers `b8d30`, the placement `b7930`, the cone `146320` and the
//! object `b7b40` (a slot-3 object, whose definition has no projectile
//! step). The frame is compared from its direction to the placement.

use super::*;
use crate::lifted_diff::STACK;
use sim_objects::damage::guest::{MODE_RECORD, ONE, SMALL, ZERO};
use sim_objects::weapon_fire::barrel::{BUFFER, FRAME, call};
use sim_objects::weapon_fire::eye::MARKER;
use sim_objects::weapon_fire::spread::HALF;

const MODES: u32 = 0x0062_5000;
const BARRELS: u32 = 0x0062_5100;
const START: u32 = 0x0062_5400;
const SEED: u32 = 0x0062_5500;
/// The frame's lowest address.
const S: u32 = STACK - FRAME;

fn barrel_fire_fn(cx: Cx) -> EntryFuture {
    Box::pin(barrel_fire(cx))
}

fn f(v: f32) -> Vec<u8> {
    v.to_bits().to_le_bytes().to_vec()
}

#[test]
fn barrel_fire_matches() {
    for error in [false, true] {
        for record_flags in [0u32, 1 << 5, 1 << 7, (1 << 5) | (1 << 7)] {
            for charged in [false, true] {
                let mut w = world([0; 3]);
                put(&mut w, MODE_RECORD, MODES);
                put8(&mut w, MODES + 0xc, 0);
                for (at, v) in [
                    (ONE, 1.0),
                    (ZERO, 0.0),
                    (SMALL, 1e-4),
                    (HALF, 0.5),
                    (call::ANGLE_SCALE, 0.0174533),
                    (call::RANDOM_SCALE, 1.0 / 65536.0),
                    (call::TURN_SCALE, 6.2831855),
                    (call::NEGATIVE_FIX, 4294967296.0),
                ] {
                    w.push((at, f(v)));
                }
                // The weapon: no parent, not held, one barrel.
                put(&mut w, body(1) + 0x14, NONE);
                put8(&mut w, body(1) + 0x12c, 0);
                put16(&mut w, body(1) + 0x1a2, 0);
                put(&mut w, def(1) + 0x12c, 0);
                put(&mut w, def(1) + 0x2d4, BARRELS);
                let block = body(1) + 0x1a4;
                put(&mut w, block + 4, if error { 0x20 } else { 0 });
                w.push((block + 0x10, f(if charged { 2.0 } else { 0.0 })));
                put16(&mut w, block + 0xe, 0);
                w.push((block + 0x1c, f(0.5)));
                put16(&mut w, block + 0x2c, 0);
                put8(&mut w, block + 0x2e, 0);
                // The barrel's record.
                put(&mut w, BARRELS, record_flags);
                put16(&mut w, BARRELS + 0x34, 0);
                put16(&mut w, BARRELS + 0x2e, 3);
                w.push((BARRELS + 0x40, f(0.5)));
                w.push((BARRELS + 0x44, f(2.0)));
                w.push((BARRELS + 0x58, f(0.1)));
                w.push((BARRELS + 0x5c, f(0.0)));
                w.push((BARRELS + 0x60, f(0.3)));
                w.push((BARRELS + 0x64, f(1.5)));
                put16(&mut w, BARRELS + 0x68, 1);
                put16(&mut w, BARRELS + 0x6a, 1);
                w.push((BARRELS + 0x6c, f(0.2)));
                w.push((BARRELS + 0x70, f(0.4)));
                w.push((BARRELS + 0x74, f(0.6)));
                w.push((BARRELS + 0x78, f(0.8)));
                put(&mut w, BARRELS + 0x90, tag(2));
                put(&mut w, BARRELS + 0x98, NONE);
                put(&mut w, def(2) + 0x17c, 0);
                // The projectile's object and its definition.
                put(&mut w, def(3) + 0xbc, 0);
                put(&mut w, body(3) + 0x12c, 0xffff_ffff);
                // The marker the stub "found": its direction `+3c`, a vector `+54` and its point `+60`.
                for i in 0..3u32 {
                    let x = i as f32;
                    w.push((S + BUFFER + 0x3c + 4 * i, f([0.0, 0.6, 0.8][i as usize])));
                    w.push((S + BUFFER + 0x54 + 4 * i, f(0.1 + 0.2 * x)));
                    w.push((S + BUFFER + 0x60 + 4 * i, f(1.0 + x)));
                }
                put(&mut w, call::VELOCITY_START, START);
                put(&mut w, call::RANDOM_STATE, SEED);
                put(&mut w, SEED, 0x1234_5678);
                for i in 0..3u32 {
                    w.push((START + 4 * i, f(0.25 * i as f32)));
                }
                let stubs = [
                    Stub::new(call::BARREL_EFFECT, 0, 0, 0x1234),
                    Stub::new(addr::HOLDER, 0, 0, WEAPON),
                    Stub::new(MARKER, 3, 12, 1),
                    Stub::new(call::PLACEMENT_INIT, 3, 12, 0),
                    Stub::new(call::CONE, 2, 8, 0),
                    Stub::new(call::OBJECT_CREATE, 1, 4, 0xe300_0003),
                ];
                let case = Case {
                    point: points::WEAPON_FIRE.base,
                    writes: &w,
                    regs: regs(JUNK),
                    stack: &[WEAPON, 0xabcd_0000],
                    stubs: &stubs,
                    watch: &[(S + 0x20, 0x30), (S + 0x104, 0x40)],
                };
                let name = format!("104150 {error} {record_flags:#x} {charged}");
                if !check_masked(&name, &case, &barrel_fire_fn, 0) {
                    return;
                }
            }
        }
    }
}

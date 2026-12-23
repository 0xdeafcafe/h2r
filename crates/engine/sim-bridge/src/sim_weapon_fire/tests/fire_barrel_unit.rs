//! `104150` against the lifted body for a weapon its unit holds, the unit
//! aimed by a player with no seat link (the player-aim path of
//! `barrel::aim`): the unit's shot origin (`c8290`, whose eye is the root's
//! position through `b9ef0`), the support velocity (no mover), the aim source
//! (`1fddd0`, mode 2, the stored aim vector) and one projectile. The seat
//! (`1a4c00`) and the seat link's node point (`142570`) are the next cases.
//! The weapon's slot is 1, the unit's 2 (the player's `PLAYER`), the unit's
//! parent, the root, slot 4; slot 3 stays the projectile the stub creates.

use super::fire_barrel::{fire_stubs, fire_world};
use super::*;
use crate::lifted_diff::STACK;
use sim_objects::weapon_fire::aim_source::{self as aim_kernel, callee::PLAYER_AIM, global::{PLAYERS, THRESHOLD}};
use sim_objects::weapon_fire::barrel::FRAME;
use sim_objects::weapon_fire::eye::callee::{CHILD_POSITION, NORMALIZE};
use sim_objects::weapon_fire::origin::{self, callee::{CARRIER, ROOT_VELOCITY, SEGMENT_CLIP}};

const PLAYER_ARRAY: u32 = 0x0063_0000;
const PLAYER_DATA: u32 = 0x0063_1000;
/// The player's handle: slot 1, junk above.
const PLAYER: u32 = 0xabcd_0001;
const RECORD: u32 = PLAYER_DATA + 0x888;
/// The unit's parent, slot 4.
const ROOT: u32 = 0xe200_0004;
/// The barrel frame's lowest address, and those of `c8290` and `1fddd0`
/// called from it (a return address and the pushed arguments between).
const S: u32 = STACK - FRAME;
const S_ORIGIN: u32 = S - 28 - origin::FRAME;
const S_AIM: u32 = S - 16 - aim_kernel::FRAME;

fn barrel_fire_fn(cx: Cx) -> EntryFuture {
    Box::pin(barrel_fire(cx))
}

fn f(v: f32) -> Vec<u8> {
    v.to_bits().to_le_bytes().to_vec()
}

#[test]
fn barrel_fire_player_aim_matches() {
    for error in [false, true] {
        for record_flags in [0u32, 1 << 5] {
            for towards in [false, true] {
                let mut w = fire_world(error, record_flags, false);
                // Slot 4, the unit's parent: its header, body and tag.
                let header = DATA_PTR + 12 * 4;
                put8(&mut w, header + 3, 0);
                put(&mut w, header + 8, body(4));
                put(&mut w, body(4), tag(4));
                put(&mut w, TAGS + 4 * 16 + 8, def(4));
                put(&mut w, body(4) + 0x14, NONE);
                put16(&mut w, body(4) + 0xc0, 0);
                // The weapon is held by the unit, in no hands and with no parent.
                put8(&mut w, body(1) + 0x12c, 1);
                put(&mut w, body(1) + 0x154, PARENT);
                // The unit: no seat link, no owner, the player, and no charge.
                put8(&mut w, body(2) + 0x10a, 0);
                put(&mut w, def(2) + 0xbc, 0);
                put(&mut w, body(2) + 0x13c, NONE);
                put(&mut w, body(2) + 0x12c, PLAYER);
                put(&mut w, body(2) + 0x24c, NONE);
                put8(&mut w, body(2) + 0x212, 0xff);
                put8(&mut w, body(2) + 0x1fa, 0);
                // Its eye is its parent's position (`b9ef0`), and `c8290` aims it along `+168`.
                put(&mut w, body(2) + 0x14, ROOT);
                put16(&mut w, body(2) + 0x1fc, 0xffff);
                for i in 0..3u32 {
                    let x = i as f32;
                    w.push((body(2) + 0x168 + 4 * i, f(0.9 - 0.3 * x)));
                    w.push((S_ORIGIN + 0x10 + 4 * i, f(0.2 + x)));
                    w.push((S_ORIGIN + 0x1c + 4 * i, f(0.3 - x)));
                    w.push((S_ORIGIN + 0x28 + 4 * i, f(2.0 + 0.5 * x)));
                    w.push((RECORD + 0x7b0 + 4 * i, f(0.6 - 0.3 * x)));
                }
                // The players: mode 2 with the stored aim vector, no target.
                put(&mut w, PLAYERS, PLAYER_ARRAY);
                put(&mut w, PLAYER_ARRAY + 0x44, PLAYER_DATA);
                put16(&mut w, RECORD + 0x6fe, 2);
                put16(&mut w, RECORD + 0x722, 1);
                put(&mut w, RECORD + 0x724, NONE);
                put8(&mut w, RECORD + 0x7a8, 1);
                put(&mut w, RECORD + 0x7ac, 0x1357_9bdf);
                put(&mut w, RECORD + 0x7bc, 0x2468_ace0);
                // No turn toward the aim vector: the dot is never below the threshold.
                w.push((THRESHOLD, f(-2.0)));
                let (ax, ay) = if towards { (0.6f32, 0.3f32) } else { (-0.6, -0.3) };
                w.push((S_AIM + 0x28, f(0.1)));
                let mut stubs = fire_stubs().to_vec();
                stubs.extend([
                    Stub { effect: Some((S_ORIGIN + 0x28, 0x4010_0000)), second: Some((S_ORIGIN + 0x2c, 0x3f40_0000)), ..Stub::new(CHILD_POSITION, 0, 0, 0) },
                    Stub::new(NORMALIZE, 0, 0, 0),
                    Stub::new(CARRIER, 0, 0, ROOT),
                    Stub::new(SEGMENT_CLIP, 1, 4, 0),
                    Stub::new(ROOT_VELOCITY, 1, 4, 0),
                    Stub { effect: Some((S_AIM + 0x20, ax.to_bits())), second: Some((S_AIM + 0x24, ay.to_bits())), ..Stub::new(PLAYER_AIM, 0, 0, 0) },
                ]);
                let case = Case {
                    point: points::WEAPON_FIRE.base,
                    writes: &w,
                    regs: regs(JUNK),
                    stack: &[WEAPON, 0xabcd_0000],
                    stubs: &stubs,
                    watch: &[(S + 0x20, 0x30), (S + 0x104, 0x40), (S + 0x40, 8), (S + 0x54, 4), (S + 0x64, 4)],
                };
                let name = format!("104150 player {error} {record_flags:#x} {towards}");
                if !check_masked(&name, &case, &barrel_fire_fn, 0) {
                    return;
                }
            }
        }
    }
}

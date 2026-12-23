//! `102d60`, `102e10`, `102f10`, `103dd0` and `104030` against the lifted
//! bodies. Their guest callees (the state setter `1058b0`, the overheat
//! state `105fa0`, the effect start `1039a0`, the deletion `b8540`) are
//! stubs. `eax` of the ones that answer none is not compared. The barrel
//! magazine `1023d0` runs its holder notice `fdc70` as Rust; the unit
//! action `e68c0` below it is a stub.

use super::*;
use sim_objects::damage::guest::{MODE_RECORD, ZERO};
use sim_objects::weapon_fire::magazine::callee::UNIT_ACTION;
use sim_objects::weapon_fire::states::callee::{SET_STATE, START_EFFECT};
use sim_objects::weapon_fire::triggers::callee::{AMMO_TOTAL, BARREL_RECOVER, DELETE, DESTROY, OVERHEAT_STATE, TRIGGER_NOTICE};
use sim_objects::weapon_fire::triggers::global::{CHARGE_SCALE, RATE_RECORD};

const TRIGGERS: u32 = 0x0062_8000;
const WORDS: u32 = 0x0062_8400;
const BLOCK: u32 = 0x0062_8500;
const MODES: u32 = 0x0062_8800;

fn arm_fn(cx: Cx) -> EntryFuture {
    Box::pin(trigger_arm(cx))
}

fn release_fn(cx: Cx) -> EntryFuture {
    Box::pin(trigger_release(cx))
}

fn dispatch_fn(cx: Cx) -> EntryFuture {
    Box::pin(trigger_dispatch(cx))
}

fn barrel_clear_fn(cx: Cx) -> EntryFuture {
    Box::pin(barrel_clear(cx))
}

fn destroy_fn(cx: Cx) -> EntryFuture {
    Box::pin(destroy(cx))
}

fn fl(v: f32) -> u32 {
    v.to_bits()
}

/// The definition's trigger records, the rate word and the body's trigger
/// records (junk, so a clear shows) and barrel flags for two triggers.
fn triggers_world(rate: u16, delay: f32, release: f32, barrel: u16, word24: u16) -> Writes {
    let mut w = world([0; 3]);
    put(&mut w, ZERO, fl(0.0));
    put(&mut w, def(1) + 0x2cc, TRIGGERS);
    put(&mut w, RATE_RECORD, WORDS);
    put16(&mut w, WORDS + 2, rate);
    for t in 0..2u32 {
        let r = TRIGGERS + (t << 6);
        put(&mut w, r + 0x20, fl(delay));
        put(&mut w, r + 0x2c, fl(release));
        put16(&mut w, r + 0xa, barrel);
        put16(&mut w, r + 0x24, word24);
        put8(&mut w, body(1) + 0x20c + 12 * t, 0x77);
        put16(&mut w, body(1) + 0x20e + 12 * t, 0x7777);
        put(&mut w, body(1) + 0x210 + 12 * t, 0xffff_ffff);
    }
    for b in 0..2u32 {
        put8(&mut w, body(1) + 0x1a8 + 0x34 * b, 0xf0);
    }
    w
}

const WATCH: [(u32, u32); 2] = [(0x20c, 0x18), (0x1a8, 0x38)];

fn watch() -> Vec<(u32, u32)> {
    WATCH.iter().map(|&(at, n)| (body(1) + at, n)).collect()
}

#[test]
fn trigger_arm_matches() {
    for trigger in [0u32, 1] {
        for rate in [30u16, 0xffff, 0] {
            for delay in [0.0f32, 0.5, 1.7, 2.5, 1.0e12] {
                let w = triggers_world(rate, delay, 0.0, 0xffff, 0);
                let stubs = [Stub::new(SET_STATE, 3, 12, 1), Stub::new(OVERHEAT_STATE, 1, 4, 0x6161)];
                let watch = watch();
                let case = Case {
                    point: points::WEAPON_TRIGGER_ARM.base,
                    writes: &w,
                    regs: Regs { ecx: trigger, ..regs(WEAPON) },
                    stack: &[],
                    stubs: &stubs,
                    watch: &watch,
                };
                if !check(&format!("102d60 {trigger} {rate:#x} {delay}"), &case, &arm_fn) {
                    return;
                }
            }
        }
    }
}

#[test]
fn trigger_release_matches() {
    for trigger in [0u32, 1] {
        for rate in [30u16, 0xffff] {
            for release in [0.0f32, 0.5, 2.5, -1.0, 1.0e12] {
                for barrel in [0xffffu16, 0, 1] {
                    let w = triggers_world(rate, 0.0, release, barrel, 0);
                    let watch = watch();
                    let case = Case {
                        point: points::WEAPON_TRIGGER_RELEASE.base,
                        writes: &w,
                        regs: Regs { edx: trigger, ..regs(WEAPON) },
                        stack: &[],
                        stubs: &[],
                        watch: &watch,
                    };
                    if !check_masked(&format!("102e10 {trigger} {rate:#x} {release} {barrel:#x}"), &case, &release_fn, 0) {
                        return;
                    }
                }
            }
        }
    }
}

#[test]
fn trigger_dispatch_matches() {
    for trigger in [0u32, 1] {
        for word24 in [0u16, 1, 2, 3, 0xffff] {
            for release in [0.0f32, 2.5] {
                let w = triggers_world(30, 0.0, release, 0, word24);
                let stubs = [Stub::new(DESTROY, 0, 0, 0x7171)];
                let watch = watch();
                let case = Case {
                    point: points::WEAPON_TRIGGER_DISPATCH.base,
                    writes: &w,
                    regs: Regs { edx: trigger, ..regs(WEAPON) },
                    stack: &[],
                    stubs: &stubs,
                    watch: &watch,
                };
                if !check_masked(&format!("102f10 {trigger} {word24:#x} {release}"), &case, &dispatch_fn, 0) {
                    return;
                }
            }
        }
    }
}

#[test]
fn barrel_clear_matches() {
    for barrel in [0u32, 1] {
        for bit in [0u32, 1 << 11] {
            let mut w = world([0; 3]);
            put(&mut w, def(1) + 0x2d4, BLOCK);
            for b in 0..2u32 {
                put(&mut w, BLOCK + 0xec * b, if b == barrel { bit } else { 0 });
                for at in [0x1a4u32, 0x1a5, 0x1a8, 0x1aa, 0x1ab] {
                    put8(&mut w, body(1) + 0x34 * b + at, 0xff);
                }
            }
            let case = Case {
                point: points::WEAPON_BARREL_CLEAR.base,
                writes: &w,
                regs: regs(WEAPON),
                stack: &[barrel],
                stubs: &[],
                watch: &[(body(1) + 0x1a4, 0x70)],
            };
            if !check_masked(&format!("103dd0 {barrel} {bit:#x}"), &case, &barrel_clear_fn, 0) {
                return;
            }
        }
    }
}

fn trigger_charge_fn(cx: Cx) -> EntryFuture {
    Box::pin(trigger_charge(cx))
}

fn barrel_magazine_fn(cx: Cx) -> EntryFuture {
    Box::pin(barrel_magazine(cx))
}

#[test]
fn trigger_charge_matches() {
    for flags in [0u8, 1] {
        for holder in [NONE, GRAND] {
            for trigger in [0u32, 1] {
                for rate in [30u16, 0xffff] {
                    let mut w = triggers_world(rate, 0.0, 0.0, 0xffff, 0);
                    put(&mut w, CHARGE_SCALE, fl(0.75));
                    put8(&mut w, body(1) + 0x12c, flags);
                    put(&mut w, body(1) + 0x154, holder);
                    let stubs = [Stub::new(TRIGGER_NOTICE, 1, 4, 0x4242)];
                    let watch = watch();
                    let case = Case {
                        point: points::WEAPON_TRIGGER_CHARGE.base,
                        writes: &w,
                        regs: regs(WEAPON),
                        stack: &[trigger],
                        stubs: &stubs,
                        watch: &watch,
                    };
                    if !check(&format!("103c40 {flags} {holder:#x} {trigger} {rate:#x}"), &case, &trigger_charge_fn) {
                        return;
                    }
                }
            }
        }
    }
}

const MAGAZINES: u32 = 0x0062_8a00;
const BARRELS: u32 = 0x0062_8c00;

#[test]
fn barrel_magazine_matches() {
    for magazine in [0xffffu16, 0, 1] {
        for rounds in [-1i16, 0, 3, 5, 9] {
            for flags in [0u32, 4] {
                for total in [0u32, 7] {
                    for capacity in [4i16, 10] {
                        for (action_flags, parent) in [(0u8, GRAND), (0x20, GRAND), (0, NONE)] {
                            for fired in [0u8, 1] {
                                let mut w = triggers_world(30, 0.0, 0.0, 0xffff, 0);
                                put(&mut w, def(1) + 0x2d4, BARRELS);
                                put(&mut w, def(1) + 0x2c4, MAGAZINES);
                                put(&mut w, def(1) + 0x2c8, 2);
                                put(&mut w, def(1) + 0x2d0, 2);
                                put(&mut w, BARRELS, flags);
                                put16(&mut w, BARRELS + 0x28, magazine);
                                put16(&mut w, BARRELS + 0x2a, 5);
                                put16(&mut w, BARRELS + 0x2c, 2);
                                put(&mut w, BARRELS + 0xec, 0);
                                for m in 0..2u32 {
                                    put16(&mut w, MAGAZINES + 0x5c * m + 0xa, capacity as u16);
                                    put16(&mut w, body(1) + 0x224 + (m << 4) + 8, rounds as u16);
                                }
                                put8(&mut w, body(1) + 0x16e, action_flags);
                                put(&mut w, body(1) + 0x14, parent);
                                // The holder the notice `fdc70` (Rust in `1023d0`) tells: slot 3, the weapon in its first hand.
                                put8(&mut w, body(1) + 0x12c, 1);
                                put(&mut w, body(1) + 0x154, GRAND);
                                put8(&mut w, body(3) + 0x212, 0);
                                put8(&mut w, body(3) + 0x213, 0xff);
                                put(&mut w, body(3) + 0x218, WEAPON);
                                for b in 0..2u32 {
                                    put8(&mut w, body(1) + 0x1a5 + 0x34 * b, fired);
                                }
                                let stubs = [
                                    Stub::new(AMMO_TOTAL, 2, 8, total),
                                    Stub::new(UNIT_ACTION, 1, 4, 0),
                                    Stub::new(BARREL_RECOVER, 1, 4, 0),
                                ];
                                let watch = watch();
                                let case = Case {
                                    point: points::WEAPON_BARREL_MAGAZINE.base,
                                    writes: &w,
                                    regs: regs(0),
                                    stack: &[WEAPON],
                                    stubs: &stubs,
                                    watch: &watch,
                                };
                                let name = format!("1023d0 {magazine:#x} {rounds} {flags} {total} {capacity} {action_flags:#x} {parent:#x} {fired}");
                                if !check_masked(&name, &case, &barrel_magazine_fn, 0xff) {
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

#[test]
fn destroy_matches() {
    for mode in [0u8, 3, 4, 5] {
        let mut w = world([0; 3]);
        put(&mut w, MODE_RECORD, MODES);
        put8(&mut w, MODES + 0xc, mode);
        put(&mut w, def(1) + 0x180, 0x2222_0009);
        let stubs = [Stub::new(START_EFFECT, 3, 12, 0x5151), Stub::new(DELETE, 1, 4, 0x8181)];
        let case = Case {
            point: points::WEAPON_DESTROY.base,
            writes: &w,
            regs: Regs { esi: WEAPON, ..regs(JUNK) },
            stack: &[],
            stubs: &stubs,
            watch: &[],
        };
        if !check(&format!("104030 {mode}"), &case, &destroy_fn) {
            return;
        }
    }
}

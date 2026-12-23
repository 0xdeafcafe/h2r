//! The state callees of the weapon update against the lifted bodies:
//! `103a90`, `103b10`, `103b70`, `103bd0`, `105740`, `105800` and `105840`.
//! Their guest callees (the holder's notice `c86e0`, the state setter
//! `1058b0`, the effect start `1039a0`) are stubs.

use super::*;
use sim_objects::damage::guest::{ONE, ZERO};
use sim_objects::weapon_fire::states::callee::{SET_STATE, START_EFFECT, TRIGGER_NOTICE};
use sim_objects::weapon_fire::states::global::WORD_RECORD;

const TRIGGERS: u32 = 0x0062_7000;
const BLOCK: u32 = 0x0062_7400;
const EFFECTS: u32 = 0x0062_7800;
const WORDS: u32 = 0x0062_7900;

fn can_fire_fn(cx: Cx) -> EntryFuture {
    Box::pin(can_fire(cx))
}

fn mark_3_fn(cx: Cx) -> EntryFuture {
    Box::pin(mark_3(cx))
}

fn mark_7_fn(cx: Cx) -> EntryFuture {
    Box::pin(mark_7(cx))
}

fn mark_6_fn(cx: Cx) -> EntryFuture {
    Box::pin(mark_6(cx))
}

fn flash_fn(cx: Cx) -> EntryFuture {
    Box::pin(flash(cx))
}

fn reset_state_fn(cx: Cx) -> EntryFuture {
    Box::pin(reset_state(cx))
}

fn idle_effect_fn(cx: Cx) -> EntryFuture {
    Box::pin(idle_effect(cx))
}

fn fl(v: f32) -> u32 {
    v.to_bits()
}

#[test]
fn can_fire_matches() {
    for trigger in [0u32, 1, 2] {
        for barrel in [0xffffu16, 0, 1, 2, 3] {
            for count in [0u32, 2, 3] {
                for byte in [0u8, 1] {
                    for heat in [0.0f32, 0.5, 1.0, 2.0, f32::NAN] {
                        let mut w = world([0; 3]);
                        put(&mut w, ONE, fl(1.0));
                        put(&mut w, def(1) + 0x2cc, TRIGGERS);
                        put(&mut w, def(1) + 0x2d0, count);
                        put16(&mut w, TRIGGERS + (trigger << 6) + 0xa, barrel);
                        for b in 0..4u32 {
                            put8(&mut w, body(1) + b * 0x34 + 0x1a5, byte);
                        }
                        put(&mut w, body(1) + 0x184, fl(heat));
                        let name = format!("103a90 {trigger} {barrel:#x} {count} {byte} {heat}");
                        if !run(&name, points::WEAPON_CAN_FIRE.base, &w, regs(WEAPON), &[trigger], &[], 0xff, &can_fire_fn) {
                            return;
                        }
                    }
                }
            }
        }
    }
}

fn mark_case(name: &str, point: u32, entry: &EntryFn, holder: u32, flags: u8, trigger: u32, notice: u32) -> bool {
    let mut w = world([0; 3]);
    put8(&mut w, body(1) + 0x12c, flags);
    put(&mut w, body(1) + 0x154, holder);
    put(&mut w, WORD_RECORD, WORDS);
    put16(&mut w, WORDS + 2, 0xbeef);
    for t in 0..3u32 {
        put8(&mut w, body(1) + 0x20c + 12 * t, 0x77);
        put16(&mut w, body(1) + 0x20e + 12 * t, 0x7777);
    }
    let stubs = [Stub::new(TRIGGER_NOTICE, 1, 4, notice)];
    let case = Case {
        point,
        writes: &w,
        regs: regs(WEAPON),
        stack: &[trigger],
        stubs: &stubs,
        watch: &[(body(1) + 0x20c, 0x24)],
    };
    check(name, &case, entry)
}

#[test]
fn mark_trigger_matches() {
    let entries: [(&str, u32, &EntryFn); 3] = [
        ("103b10", points::WEAPON_TRIGGER_MARK_3.base, &mark_3_fn),
        ("103b70", points::WEAPON_TRIGGER_MARK_7.base, &mark_7_fn),
        ("103bd0", points::WEAPON_TRIGGER_MARK_6.base, &mark_6_fn),
    ];
    for (label, point, entry) in entries {
        for flags in [0u8, 1] {
            for holder in [NONE, GRAND] {
                for trigger in [0u32, 1, 2] {
                    let name = format!("{label} {flags} {holder:#x} {trigger}");
                    if !mark_case(&name, point, entry, holder, flags, trigger, 0x4242) {
                        return;
                    }
                }
            }
        }
    }
}

#[test]
fn flash_matches() {
    for state in [0u32, 2, 3, 4, 5, 0xffff_ffff] {
        for limit in [0.0f32, 0.25, -1.0] {
            for flags in [0u32, 0x10, 0x20] {
                for (limit_at, flags_at, slot) in [(0x9cu32, 0u32, 0x1b8u32), (0x188, 0xec, 0x1ec)] {
                    let mut w = world([0; 3]);
                    put(&mut w, ZERO, fl(0.0));
                    put(&mut w, ONE, fl(1.0));
                    put(&mut w, body(1) + 0x178, state);
                    put(&mut w, def(1) + 0x2d4, BLOCK);
                    put(&mut w, BLOCK + limit_at, fl(limit));
                    put(&mut w, BLOCK + flags_at, flags);
                    put(&mut w, body(1) + slot, fl(0.5));
                    put(&mut w, body(1) + 0x1b8, fl(0.5));
                    put(&mut w, body(1) + 0x1ec, fl(0.5));
                    let case = Case {
                        point: points::WEAPON_FLASH.base,
                        writes: &w,
                        regs: regs(WEAPON),
                        stack: &[],
                        stubs: &[],
                        watch: &[(body(1) + 0x1b8, 4), (body(1) + 0x1ec, 4)],
                    };
                    let name = format!("105740 {state:#x} {limit} {flags:#x} {slot:#x}");
                    if !check(&name, &case, &flash_fn) {
                        return;
                    }
                }
            }
        }
    }
}

#[test]
fn reset_state_matches() {
    for state in [0u32, 1, 6, 7, 8, 9, 10, 11, 0xffff_ffff] {
        let mut w = world([0; 3]);
        put(&mut w, body(1) + 0x178, state);
        let stubs = [Stub::new(SET_STATE, 3, 12, 0x1)];
        let case = Case { point: points::WEAPON_RESET_STATE.base, writes: &w, regs: Regs { ecx: WEAPON, ..regs(JUNK) }, stack: &[], stubs: &stubs, watch: &[] };
        if !check(&format!("105800 {state:#x}"), &case, &reset_state_fn) {
            return;
        }
    }
}

#[test]
fn idle_effect_matches() {
    for count in [0u32, 1, 2] {
        for blocks in [0u32, 1] {
            for effect in [NONE, 0x2222_0005] {
                let mut w = world([0; 3]);
                put(&mut w, def(1) + 0x2d0, count);
                put(&mut w, def(1) + 0x2d4, BLOCK);
                put(&mut w, BLOCK + 0xe4, blocks);
                put(&mut w, BLOCK + 0xe8, EFFECTS);
                put(&mut w, EFFECTS + 0x18, effect);
                let stubs = [Stub::new(START_EFFECT, 3, 12, 0x5151)];
                let case = Case { point: points::WEAPON_IDLE_EFFECT.base, writes: &w, regs: Regs { ecx: WEAPON, ..regs(JUNK) }, stack: &[], stubs: &stubs, watch: &[] };
                if !check(&format!("105840 {count} {blocks} {effect:#x}"), &case, &idle_effect_fn) {
                    return;
                }
            }
        }
    }
}

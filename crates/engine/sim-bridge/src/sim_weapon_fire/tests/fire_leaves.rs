//! `101f20`, `101fb0`, `101690`, `106400` and `106320` against the lifted
//! bodies. Their callees (`badc0`, `cd660`, `cbd50`) are stubs.

use super::*;

const BLOCK: u32 = 0x0060_a000;
const RECORD: u32 = 0x0060_b000;
const SEAT_BLOCK: u32 = 0x0060_c000;

fn held_by_fn(cx: Cx) -> EntryFuture {
    Box::pin(held_by(cx))
}

fn owner_fn(cx: Cx) -> EntryFuture {
    Box::pin(owner(cx))
}

fn in_hands_fn(cx: Cx) -> EntryFuture {
    Box::pin(in_hands(cx))
}

fn entry_shape_fn(cx: Cx) -> EntryFuture {
    Box::pin(entry_shape(cx))
}

fn seat_test_fn(cx: Cx) -> EntryFuture {
    Box::pin(seat_test(cx))
}

#[test]
fn held_by_matches() {
    for flags in [0u8, 1, 2, 3, 0xfe, 0xff] {
        for holder in [NONE, GRAND, 0x1234] {
            let mut w = world([0; 3]);
            put8(&mut w, body(1) + 0x12c, flags);
            put(&mut w, body(1) + 0x154, holder);
            let name = format!("101f20 {flags:#x} {holder:#x}");
            if !run(&name, points::WEAPON_HELD_BY.base, &w, regs(WEAPON), &[], &[], u32::MAX, &held_by_fn) {
                return;
            }
        }
    }
}

#[test]
fn owner_matches() {
    let lookup = |answer: u32| [Stub::new(callee::GET_TYPED, 1, 4, answer)];
    for parent in [NONE, PARENT] {
        for answer in [0, body(2)] {
            for flags in [0u32, 1 << 26, !0] {
                for grand_link in [NONE, GRAND] {
                    for grand_type in [0u8, 1, 2, 33] {
                        for own in [NONE, 0x77] {
                            for grand_own in [NONE, 0x88] {
                                let mut w = world([0, 0, grand_type]);
                                put(&mut w, body(1) + 0x14, parent);
                                put(&mut w, def(2) + 0xbc, flags);
                                put(&mut w, body(2) + 0x14, grand_link);
                                put(&mut w, body(2) + 0x24c, own);
                                put(&mut w, body(3) + 0x24c, grand_own);
                                let name = format!("101fb0 {parent:#x} {answer:#x} {flags:#x} {grand_link:#x} {grand_type} {own:#x} {grand_own:#x}");
                                if !run(&name, points::WEAPON_OWNER.base, &w, regs(WEAPON), &[], &lookup(answer), u32::MAX, &owner_fn) {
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

static HIT_FIRST: [Answer; 1] = [Answer { eax: WEAPON, effect: None }];
static HIT_SECOND: [Answer; 2] = [ANSWER_NONE, Answer { eax: WEAPON, effect: None }];
static MISS: [Answer; 2] = [ANSWER_NONE, Answer { eax: 0x99, effect: None }];

#[test]
fn in_hands_matches() {
    let scripts: [&'static [Answer]; 3] = [&HIT_FIRST, &HIT_SECOND, &MISS];
    for parent in [NONE, PARENT] {
        for unit_type in [0u8, 1, 2, 5, 33] {
            for acts in [0u32, 1, 0x100] {
                for (a, b) in [(0u8, 1u8), (0xff, 0x80), (2, 3)] {
                    for script in scripts {
                        let mut w = world([0; 3]);
                        put(&mut w, body(1) + 0x14, parent);
                        put8(&mut w, body(2) + 0xaa, unit_type);
                        put8(&mut w, body(2) + 0x212, a);
                        put8(&mut w, body(2) + 0x213, b);
                        let stubs = [
                            Stub::new(callee::UNIT_CAN_ACT, 0, 0, acts),
                            Stub { script, ..Stub::new(callee::UNIT_SLOT_WEAPON, 0, 0, 0) },
                        ];
                        let name = format!("101690 {parent:#x} {unit_type} {acts:#x} {a:#x} {b:#x}");
                        if !run(&name, points::WEAPON_IN_HANDS.base, &w, regs(JUNK), &[WEAPON], &stubs, 0xff, &in_hands_fn) {
                            return;
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn entry_shape_matches() {
    for count in [-1i32, 0, 1, 5] {
        for strict in [0u32, 1, 0x100, 2] {
            for state in [0u8, 2] {
                for (six, eighteen) in [(2u16, 1u16), (1, 1), (2, 0), (0, 0)] {
                    let mut w = world([0; 3]);
                    put(&mut w, body(1), tag(0xc1));
                    put(&mut w, TAGS + 0xc1 * 16 + 8, def(1));
                    put(&mut w, def(1) + 0x2c8, count as u32);
                    put(&mut w, def(1) + 0x2cc, BLOCK);
                    put8(&mut w, body(1) + 0x20c, state);
                    put16(&mut w, BLOCK + 6, six);
                    put16(&mut w, BLOCK + 0x18, eighteen);
                    let name = format!("106400 {count} {strict:#x} {state} {six} {eighteen}");
                    if !run(&name, points::WEAPON_ENTRY_SHAPE.base, &w, regs(WEAPON), &[strict], &[], u32::MAX, &entry_shape_fn) {
                        return;
                    }
                }
            }
        }
    }
}

#[test]
fn seat_test_matches() {
    let lookup = |answer: u32| [Stub::new(callee::GET_TYPED, 1, 4, answer)];
    for handle in [NONE, PARENT] {
        for answer in [0, body(2)] {
            for (health, shield) in [(1.0f32, 1.0f32), (0.0, 1.0), (1.0, -1.0)] {
                for unit_type in [0u8, 1, 32] {
                    for flags in [0u32, 2, 6] {
                        for seat in [NONE, tag(3)] {
                            for index in [NONE, 0, 5] {
                                for count in [1u32, 6] {
                                    for seat_flags in [0u32, 2, 0x10] {
                                        let mut w = world([0; 3]);
                                        put(&mut w, RECORD, handle);
                                        put(&mut w, RECORD + 4, index);
                                        w.push((body(2) + 0xf0, health.to_le_bytes().to_vec()));
                                        w.push((body(2) + 0xe8, shield.to_le_bytes().to_vec()));
                                        put8(&mut w, body(2) + 0xaa, unit_type);
                                        put(&mut w, def(2) + 0x240, flags);
                                        put(&mut w, def(2) + 0x38, seat);
                                        put(&mut w, def(3) + 0x68, count);
                                        put(&mut w, def(3) + 0x6c, SEAT_BLOCK);
                                        for i in [0u32, 5] {
                                            put(&mut w, SEAT_BLOCK + i * 0x1c + 0x14, seat_flags);
                                        }
                                        let name = format!("106320 {handle:#x} {answer:#x} {health} {shield} {unit_type} {flags:#x} {seat:#x} {index:#x} {count} {seat_flags:#x}");
                                        let r = Regs { edi: RECORD, ..regs(JUNK) };
                                        if !run(&name, points::WEAPON_SEAT_TEST.base, &w, r, &[], &lookup(answer), 0xff, &seat_test_fn) {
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
    }
}

const CLOCK_AT: u32 = 0x0060_d000;

fn charge_fn(cx: Cx) -> EntryFuture {
    Box::pin(charge(cx))
}

#[test]
fn charge_matches() {
    use sim_objects::weapon_fire::leaves::global::{CHARGE_SCALE, CLOCK};
    let f = |v: f32| v.to_bits().to_le_bytes().to_vec();
    for unit in [NONE, PARENT] {
        for weapon in [NONE, WEAPON, GRAND] {
            for slot in [0xffu8, 0, 1, 2] {
                for (fa, fb) in [(0u8, 0u8), (1, 200), (200, 1), (255, 255)] {
                    for seconds in [0.0f32, 0.5, 2.0] {
                        for scale in [0.5f32, 1.0, -1.0, 0.004] {
                            let mut w = world([0; 3]);
                            put8(&mut w, body(2) + 0x212, slot);
                            for k in 0..3u32 {
                                put(&mut w, body(2) + 0x218 + 4 * k, if k == 0 { WEAPON } else { GRAND });
                            }
                            put8(&mut w, body(2) + 0x1fa, fa);
                            put8(&mut w, body(2) + 0x1fb, fb);
                            put(&mut w, CLOCK, CLOCK_AT);
                            w.push((CLOCK_AT + 4, f(seconds)));
                            w.push((CHARGE_SCALE, f(scale)));
                            w.push((0x0045_dbc0, f(1.0)));
                            let r = Regs { esi: weapon, ..regs(unit) };
                            let case = Case { point: points::WEAPON_CHARGE.base, writes: &w, regs: r, stack: &[], stubs: &[], watch: &[] };
                            let name = format!("d1490 {unit:#x} {weapon:#x} {slot:#x} {fa} {fb} {seconds} {scale}");
                            if !check_masked(&name, &case, &charge_fn, 0) {
                                return;
                            }
                        }
                    }
                }
            }
        }
    }
}

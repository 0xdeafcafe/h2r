//! `102f70`, `106280`, `1061c0`, `105fa0`, `103ce0`, `103e60` and `103f60`
//! against the lifted bodies. Their guest callees (the lookup `bae20`, the
//! seat `166244`, the feedback `ee680`, the effect start `1039a0`, the
//! holder's notice `c86e0`) are stubs; the `floor` and `_ftol2` of the
//! counters run as the lifted runtime has them.

use super::*;
use sim_objects::damage::guest::ONE;
use sim_objects::weapon_fire::owner::callee::{NOTIFY_FEEDBACK, NOTIFY_SEAT_OF, OWNER_LOOKUP};
use sim_objects::weapon_fire::owner::global::{CLOCK, PLAYERS, SEATS};
use sim_objects::weapon_fire::states::callee::{START_EFFECT, TRIGGER_NOTICE};
use sim_objects::weapon_fire::triggers::global::RATE_RECORD;

const OUT: u32 = 0x0062_9000;
const CLOCK_RECORD: u32 = 0x0062_9100;
const OBJECT: u32 = 0x0062_9200;
const LINKS: u32 = 0x0062_9300;
const SEAT_TABLE: u32 = 0x0062_9400;
const PLAYER_HEADER: u32 = 0x0062_9500;
const PLAYER_DATA: u32 = 0x0062_9600;
const TRIGGERS: u32 = 0x0062_a000;
const WORDS: u32 = 0x0062_a400;
const BLOCKS: u32 = 0x0062_a600;

fn fl(v: f32) -> u32 {
    v.to_bits()
}

fn stop_fn(cx: Cx) -> EntryFuture {
    Box::pin(weapon_stop(cx))
}

fn owner_test_fn(cx: Cx) -> EntryFuture {
    Box::pin(owner_test(cx))
}

fn owner_link_fn(cx: Cx) -> EntryFuture {
    Box::pin(owner_link(cx))
}

fn feedback_fn(cx: Cx) -> EntryFuture {
    Box::pin(feedback(cx))
}

fn trigger_fire_fn(cx: Cx) -> EntryFuture {
    Box::pin(trigger_fire(cx))
}

fn recover_fn(cx: Cx) -> EntryFuture {
    Box::pin(barrel_recover(cx))
}

fn drain_fn(cx: Cx) -> EntryFuture {
    Box::pin(barrel_drain(cx))
}

#[test]
fn stop_matches() {
    for barrel in [0u32, 1, 2, 0xffff, 0xffff_ffff, 0x8000_0001] {
        for byte1 in [0u8, 1, 2] {
            let mut w = world([0; 3]);
            for b in 0..2u32 {
                put8(&mut w, body(1) + 0x1a4 + 0x34 * b + 1, if b == 0 { byte1 } else { 1 - byte1.min(1) });
                put8(&mut w, body(1) + 0x1a4 + 0x34 * b + 4, 0xff);
            }
            let case = Case {
                point: points::WEAPON_STOP.base,
                writes: &w,
                regs: Regs { ecx: barrel, ..regs(WEAPON) },
                stack: &[],
                stubs: &[],
                watch: &[(body(1) + 0x1a4, 0x70)],
            };
            if !check_masked(&format!("102f70 {barrel:#x} {byte1}"), &case, &stop_fn, 0) {
                return;
            }
        }
    }
}

#[test]
fn owner_test_matches() {
    for rate in [30i16, 0, -1] {
        for last in [0u32, 20, 29, 30, 31, 0xffff_fff0] {
            for owner in [NONE, GRAND] {
                for found in [0u32, 1] {
                    let mut w = world([0; 3]);
                    put(&mut w, CLOCK, CLOCK_RECORD);
                    put16(&mut w, CLOCK_RECORD + 2, rate as u16);
                    put(&mut w, CLOCK_RECORD + 8, 40);
                    put(&mut w, body(1) + 0x24c, last);
                    put(&mut w, body(1) + 0x194, owner);
                    put8(&mut w, body(1) + 0x177, 0x5a);
                    let stubs = [Stub::new(OWNER_LOOKUP, 1, 4, found * OBJECT)];
                    let case = Case {
                        point: points::WEAPON_OWNER_TEST.base,
                        writes: &w,
                        regs: regs(WEAPON),
                        stack: &[OUT, OUT + 8],
                        stubs: &stubs,
                        watch: &[(OUT, 0x10)],
                    };
                    let name = format!("106280 {rate} {last:#x} {owner:#x} {found}");
                    if !check_masked(&name, &case, &owner_test_fn, 0xff) {
                        return;
                    }
                }
            }
        }
    }
}

#[test]
fn owner_link_matches() {
    for handle in [NONE, GRAND] {
        for charge in [0.5f32, 1.0, 2.0, f32::NAN] {
            for found in [0u32, 1] {
                for index in [NONE, 0xffff_fffe, 0, 1, 2] {
                    for parent in [NONE, tag(3)] {
                        for flags in [0u8, 1, 2] {
                            let mut w = world([0; 3]);
                            put(&mut w, ONE, fl(1.0));
                            put(&mut w, body(1) + 0x1c8, handle);
                            put(&mut w, body(1) + 0x1c8 + 4, index);
                            put(&mut w, body(1) + 0x1c8 + 0x1c, fl(charge));
                            put(&mut w, OBJECT, tag(2));
                            put(&mut w, def(2) + 0x38, parent);
                            put(&mut w, def(3) + 0x68, 2);
                            put(&mut w, def(3) + 0x6c, LINKS);
                            for i in 0..2u32 {
                                put8(&mut w, LINKS + 0x1c * i + 0x14, flags);
                            }
                            let stubs = [Stub::new(OWNER_LOOKUP, 1, 4, found * OBJECT)];
                            let case = Case {
                                point: points::WEAPON_OWNER_LINK.base,
                                writes: &w,
                                regs: regs(WEAPON),
                                stack: &[OUT, OUT + 8],
                                stubs: &stubs,
                                watch: &[(OUT, 0x10)],
                            };
                            let name = format!("1061c0 {handle:#x} {charge} {found} {index:#x} {parent:#x} {flags}");
                            if !check_masked(&name, &case, &owner_link_fn, 0xff) {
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
fn feedback_matches() {
    for seat in [NONE, 0, 1] {
        for player in [NONE, 0x0001_0002] {
            for unit in [NONE, PARENT] {
                for hand in [0xffu8, 0, 1] {
                    for held in [WEAPON, GRAND] {
                        let mut w = world([0; 3]);
                        put(&mut w, SEATS, SEAT_TABLE);
                        put(&mut w, PLAYERS, PLAYER_HEADER);
                        put(&mut w, PLAYER_HEADER + 0x44, PLAYER_DATA);
                        for s in 0..2u32 {
                            put(&mut w, SEAT_TABLE + 4 * s + 0xc, player);
                        }
                        put(&mut w, PLAYER_DATA + 2 * 0x21c + 0x2c, unit);
                        put8(&mut w, body(2) + 0x212, hand);
                        for s in 0..2u32 {
                            put(&mut w, body(2) + 0x218 + 4 * s, held);
                        }
                        let stubs = [Stub::new(NOTIFY_SEAT_OF, 1, 4, seat), Stub::new(NOTIFY_FEEDBACK, 1, 4, 0x2468)];
                        let case = Case {
                            point: points::WEAPON_FEEDBACK.base,
                            writes: &w,
                            regs: Regs { ebx: WEAPON, ..regs(0x77) },
                            stack: &[0xd],
                            stubs: &stubs,
                            watch: &[],
                        };
                        let name = format!("105fa0 {seat:#x} {player:#x} {unit:#x} {hand:#x} {held:#x}");
                        if !check(&name, &case, &feedback_fn) {
                            return;
                        }
                    }
                }
            }
        }
    }
}

/// The definition's trigger and barrel records, the clock's rate word and
/// the body's trigger and barrel blocks.
fn counters_world(rate: u16, scale: f32, kept: f32, fraction: f32) -> Writes {
    let mut w = world([0; 3]);
    put(&mut w, ONE, fl(1.0));
    put(&mut w, def(1) + 0x2cc, TRIGGERS);
    put(&mut w, def(1) + 0x2d4, BLOCKS);
    put(&mut w, RATE_RECORD, WORDS);
    put16(&mut w, WORDS + 2, rate);
    for t in 0..2u32 {
        put(&mut w, TRIGGERS + (t << 6) + 0x1c, fl(scale));
        put(&mut w, TRIGGERS + (t << 6) + 0x34, 0x2222_0009);
    }
    for b in 0..2u32 {
        put(&mut w, BLOCKS + 0xec * b, 0);
        put(&mut w, BLOCKS + 0xec * b + 0x20, fl(scale));
        put(&mut w, BLOCKS + 0xec * b + 0x24, fl(kept));
        let at = body(1) + 0x1a4 + 0x34 * b;
        put8(&mut w, at, 0x33);
        put8(&mut w, at + 1, 0x77);
        put16(&mut w, at + 2, 0x7777);
        put8(&mut w, at + 4, 0x44);
        put8(&mut w, at + 5, 0x55);
        put16(&mut w, at + 6, 0x6666);
        put(&mut w, at + 0x28, fl(fraction));
    }
    for t in 0..3u32 {
        put8(&mut w, body(1) + 0x20c + 12 * t, 0x77);
        put16(&mut w, body(1) + 0x20e + 12 * t, 0x7777);
        put(&mut w, body(1) + 0x210 + 12 * t, 0xffff_ffff);
        put(&mut w, body(1) + 0x214 + 12 * t, 0xffff_ffff);
    }
    w
}

#[test]
fn trigger_fire_matches() {
    for flags in [0u8, 1] {
        for holder in [NONE, GRAND] {
            for trigger in [0u32, 1] {
                for rate in [30u16, 0xffff] {
                    for scale in [0.0f32, 0.75, 2.5, 1.0e12] {
                        let mut w = counters_world(rate, scale, 0.0, 0.0);
                        put8(&mut w, body(1) + 0x12c, flags);
                        put(&mut w, body(1) + 0x154, holder);
                        let stubs = [Stub::new(START_EFFECT, 3, 12, 0x5151), Stub::new(TRIGGER_NOTICE, 1, 4, 0x4242)];
                        let case = Case {
                            point: points::WEAPON_TRIGGER_FIRE.base,
                            writes: &w,
                            regs: Regs { ecx: WEAPON, ..regs(JUNK) },
                            stack: &[trigger],
                            stubs: &stubs,
                            watch: &[(body(1) + 0x20c, 0x20)],
                        };
                        let name = format!("103ce0 {flags} {holder:#x} {trigger} {rate:#x} {scale}");
                        if !check(&name, &case, &trigger_fire_fn) {
                            return;
                        }
                    }
                }
            }
        }
    }
}

const SCALES: [f32; 4] = [0.5, 1.0, 2.5, 7.25];
const KEPT: [f32; 3] = [0.0, 0.5, 1.0];
const FRACTIONS: [f32; 4] = [0.0, 0.3, 0.75, 0.95];

#[test]
fn barrel_recover_matches() {
    for barrel in [0u32, 1] {
        for rate in [30u16, 1, 0xffff] {
            for scale in SCALES {
                for kept in KEPT {
                    for fraction in FRACTIONS {
                        let w = counters_world(rate, scale, kept, fraction);
                        let case = Case {
                            point: points::WEAPON_BARREL_RECOVER.base,
                            writes: &w,
                            regs: regs(WEAPON),
                            stack: &[barrel],
                            stubs: &[],
                            watch: &[(body(1) + 0x1a4, 0x70)],
                        };
                        let name = format!("103e60 {barrel} {rate:#x} {scale} {kept} {fraction}");
                        if !check_masked(&name, &case, &recover_fn, 0) {
                            return;
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn barrel_drain_matches() {
    for barrel in [0u32, 1] {
        for rate in [30u16, 1, 0xffff] {
            for scale in SCALES {
                for kept in KEPT {
                    let w = counters_world(rate, scale, kept, 0.0);
                    let case = Case {
                        point: points::WEAPON_BARREL_DRAIN.base,
                        writes: &w,
                        regs: regs(JUNK),
                        stack: &[WEAPON, barrel],
                        stubs: &[],
                        watch: &[(body(1) + 0x1a4, 0x70)],
                    };
                    let name = format!("103f60 {barrel} {rate:#x} {scale} {kept}");
                    if !check_masked(&name, &case, &drain_fn, 0) {
                        return;
                    }
                }
            }
        }
    }
}

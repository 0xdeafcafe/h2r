//! The four biped leaves against their lifted bodies (`crate::lifted_diff`;
//! needs `H2_XBE`, else each test passes without running). None calls
//! guest code, so no case has a stub: each compares `eax` (`al` for
//! `dd300`, which leaves the rest of the caller's `eax`) and the bytes
//! popped, over seeded objects pools, tick rates and names.
//!
//! `dd300` compares with immediates in its own instructions: the typed
//! side reads them from memory, the lifted side has them in its code, so
//! the case writes the image's own bytes there. `e4050`'s landing seconds
//! (`[45df20]`) is data both sides read, so the case seeds it.

use super::*;
use crate::lifted_diff::{Case, Rng, Writes, check, check_masked, put};
use guest_layout::entry::{EntryFn, Regs};
use lifted::image::Image;

const ARRAY: u32 = 0x0060_0000;
const DATA: u32 = 0x0060_0100;
const BODIES: u32 = 0x0060_1000;
const BODY_SIZE: u32 = 0x400;
const TIME: u32 = 0x0060_4000;
const SLOTS: u32 = 8;
const NONE: u32 = u32::MAX;
const SEEDS: u32 = 64;

fn put8(w: &mut Writes, at: u32, v: u8) {
    w.push((at, vec![v]));
}

fn put16(w: &mut Writes, at: u32, v: u16) {
    w.push((at, v.to_le_bytes().to_vec()));
}

fn body(slot: u32) -> u32 {
    BODIES + BODY_SIZE * slot
}

/// The tick rate `[[510c54] + 2]`, one of the game's or a seeded one.
fn time(w: &mut Writes, rng: &mut Rng) {
    put(w, points::GAME_TIME.base, TIME);
    let rate = rng.pick(&[30, 30, 60, 15, 1, 0, 0x7fff, 0x8001]) as u16;
    put16(w, TIME + 2, rate);
}

/// A seeded pool: each slot's handle is its index under a salt, its body
/// flags word (`+4`, bit 26 the carried bit), its parent (`+14`, none or
/// an earlier slot), and the landing test's bytes.
fn world(rng: &mut Rng) -> (Writes, Vec<u32>) {
    let mut w = Writes::new();
    put(&mut w, points::OBJECTS.base, ARRAY);
    put(&mut w, ARRAY + 0x44, DATA);
    let handles: Vec<u32> = (0..SLOTS).map(|slot| ((0x8000 | (rng.next() & 0x7fff)) << 16) | slot).collect();
    for slot in 0..SLOTS {
        let b = body(slot);
        put(&mut w, DATA + 12 * slot + 8, b);
        let carried = if rng.next() % 3 != 0 { 1 << 26 } else { 0 };
        put(&mut w, b + 4, (rng.next() & !(1 << 26)) | carried);
        let parent = if slot > 0 && rng.next() % 4 != 0 { handles[(rng.next() % slot) as usize] } else { NONE };
        put(&mut w, b + 0x14, parent);
        put8(&mut w, b + 0xc1, rng.pick(&[0, 0, 0, 1, 2, 0xff]) as u8);
        put8(&mut w, b + 0x348, rng.pick(&[1, 1, 1, 0, 3, 0xfe]) as u8);
        put8(&mut w, b + 0x399, rng.pick(&[0, 1, 2, 5, 10, 30, 0x7f, 0x80, 0xff]) as u8);
        put8(&mut w, b + 0x3dc, rng.pick(&[1, 3, 3, 1, 0, 2, 4]) as u8);
    }
    (w, handles)
}

/// Distinct junk in every register the entry does not take.
fn regs(rng: &mut Rng) -> Regs {
    Regs {
        eax: rng.next(),
        ecx: rng.next(),
        edx: rng.next(),
        ebx: rng.next(),
        ebp: rng.next(),
        esi: rng.next(),
        edi: rng.next(),
        ..Default::default()
    }
}

#[test]
fn the_typed_carrier_matches_the_lifted_one() {
    let f: &EntryFn = &|cx| -> EntryFuture { Box::pin(carrier(cx)) };
    for seed in 1..=SEEDS {
        let mut rng = Rng::new(seed);
        let (w, handles) = world(&mut rng);
        for object in handles.iter().copied().chain([NONE]) {
            let case = Case {
                point: points::OBJECT_CARRIER.base,
                writes: &w,
                regs: Regs { eax: object, ..regs(&mut rng) },
                stack: &[],
                stubs: &[],
                watch: &[],
            };
            if !check(&format!("baf40 seed {seed} object {object:#x}"), &case, f) {
                return;
            }
        }
    }
}

#[test]
fn the_typed_seconds_to_ticks_match_the_lifted_ones() {
    let f: &EntryFn = &|cx| -> EntryFuture { Box::pin(seconds_to_ticks(cx)) };
    for seed in 1..=SEEDS {
        let mut rng = Rng::new(seed);
        let mut w = Writes::new();
        time(&mut w, &mut rng);
        let seconds = match seed % 6 {
            0 => 0.5,
            1 => 0.05,
            2 => -rng.float() * 4.0,
            3 => f32::from_bits(rng.next()),
            _ => rng.float() * 10.0,
        };
        let case = Case {
            point: points::GAME_SECONDS_TO_TICKS.base,
            writes: &w,
            regs: regs(&mut rng),
            stack: &[seconds.to_bits()],
            stubs: &[],
            watch: &[],
        };
        if !check(&format!("1469f0 seed {seed} seconds {seconds}"), &case, f) {
            return;
        }
    }
}

#[test]
fn the_typed_animation_kind_matches_the_lifted_one() {
    let Some(image) = Image::get() else { return };
    let byte = |at: u32| image.ram.bytes[(at - image.ram.base) as usize];
    let word = |at: u32| u32::from_le_bytes([0, 1, 2, 3].map(|i| byte(at + i)));
    let mut w = Writes::new();
    for (i, &at) in KIND.iter().enumerate() {
        let len = if i == 7 { 1 } else { 4 };
        w.push((at, (0..len).map(|k| byte(at + k)).collect()));
    }
    // Every compared name, either side of it, and the names the reductions
    // above `a` reach.
    let ids: Vec<u32> = [0, 1, 2, 3, 4, 5, 6, 8].map(|i| word(KIND[i])).to_vec();
    let (g, step, last) = (ids[6], byte(KIND[7]) as i8 as i32 as u32, ids[7]);
    let mut names: Vec<u32> = ids.iter().flat_map(|&n| [n.wrapping_sub(1), n, n.wrapping_add(1)]).collect();
    names.extend([g.wrapping_add(step), g.wrapping_add(step).wrapping_add(last), 0, NONE, 0x8000_0000]);
    let mut rng = Rng::new(7);
    names.extend((0..32).map(|_| rng.next()));
    let f: &EntryFn = &|cx| -> EntryFuture { Box::pin(animation_kind(cx)) };
    for name in names {
        let case = Case {
            point: points::BIPED_ANIMATION_KIND.base,
            writes: &w,
            regs: Regs { ecx: name, ..regs(&mut rng) },
            stack: &[],
            stubs: &[],
            watch: &[],
        };
        if !check_masked(&format!("dd300 name {name:#x}"), &case, f, 0xff) {
            return;
        }
    }
}

#[test]
fn the_typed_landing_test_matches_the_lifted_one() {
    let f: &EntryFn = &|cx| -> EntryFuture { Box::pin(airborne(cx)) };
    for seed in 1..=SEEDS {
        let mut rng = Rng::new(seed);
        let (mut w, handles) = world(&mut rng);
        time(&mut w, &mut rng);
        let seconds = [0.0f32, 0.1, 0.25, 1.0, rng.float()][(seed % 5) as usize];
        put(&mut w, LANDING_SECONDS, seconds.to_bits());
        for object in handles {
            let case = Case {
                point: points::BIPED_AIRBORNE_TEST.base,
                writes: &w,
                regs: Regs { eax: object, ..regs(&mut rng) },
                stack: &[],
                stubs: &[],
                watch: &[],
            };
            if !check(&format!("e4050 seed {seed} object {object:#x}"), &case, f) {
                return;
            }
        }
    }
}

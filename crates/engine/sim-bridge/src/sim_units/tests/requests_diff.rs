//! The unit animation requests' entries (`sim_units::anim_leaves`,
//! `sim_units::requests`): the slot request `10ff40`, the channel restart
//! `114330`, the notice `10f430` and the add weapon `cd0c0`, each against
//! its lifted body on one memory (`crate::lifted_diff`; needs `H2_XBE`, else
//! the test passes without running). In `10ff40` the lifted side runs the
//! lifted `1103a0` and `10f430` inside it, the typed side their kernels;
//! every other callee is a seeded stub on both sides. The two must agree on
//! the callout log, `al` (`eax` for `10f430`), the bytes popped, the MXCSR
//! and x87 state, the out byte, the frame words and the body, and the stack
//! words below the entry `ESP` retail writes (`lifted_diff::stack_matches`;
//! a return address differs by construction and is skipped).

use crate::lifted_diff::{Case, Rng, STACK, Stub, Typed, Writes, check_balanced, check_balanced_typed, put, putf, stack_matches};
use guest_layout::entry::{Cx, EntryFuture, Regs};
use guest_layout::points;
use guest_layout::testing::FakeGuest;
use ir::interp::FlatMemory;
use lifted::image::Image;
use sim_objects::unit_update::anim_notice::{callee as na, global as nag};
use sim_objects::unit_update::anim_request::{callee as ar, global as arg};

use super::super::anim_leaves;

const ARRAY: u32 = 0x0060_0000;
const DATA_PTR: u32 = 0x0060_0100;
const BODY: u32 = 0x0060_1000;
const BODY_SIZE: u32 = 0x800;
const OTHER: u32 = 0x0060_1800;
const TAGS: u32 = 0x0060_2000;
const DEF: u32 = 0x0060_2800;
const OUT: u32 = 0x0060_3000;
const UNIT: u32 = 0xe200_0001;
const SEATED: u32 = 0xe200_0002;
const TAG: u32 = 0x1234_0007;
const NONE: u32 = u32::MAX;
/// The blocks' offsets in the body: the animation block `A`, the channels
/// block `C`.
const A_OFF: u32 = 0x380;
const C_OFF: u32 = 0x500;

fn image_word(at: u32) -> Option<u32> {
    Image::get()?.ram.read_u32(at)
}

fn e_request(cx: Cx) -> EntryFuture {
    Box::pin(anim_leaves::slot_request_entry(cx))
}

/// One case's memory: the objects (the unit, slot 1, and a seated object,
/// slot 2), the definition, the image's slot tables and scale, and the
/// out byte. `None` without the image.
fn world(r: &mut Rng) -> Option<Writes> {
    let mut w: Writes = Vec::new();
    put(&mut w, points::OBJECTS.base, ARRAY);
    put(&mut w, ARRAY + 0x44, DATA_PTR);
    w.push((DATA_PTR, vec![0; 36]));
    w.push((DATA_PTR + 12 + 3, vec![r.pick(&[0, 0, 1, 3]) as u8]));
    put(&mut w, DATA_PTR + 12 + 8, BODY);
    put(&mut w, DATA_PTR + 24 + 8, OTHER);
    w.push((OTHER, vec![0; 0x200]));
    w.push((OTHER + 0x17c, (r.pick(&[0, 1, 0xffff]) as u16).to_le_bytes().to_vec()));
    let mut body = vec![0u8; BODY_SIZE as usize];
    let mut set = |off: u32, v: &[u8]| body[off as usize..off as usize + v.len()].copy_from_slice(v);
    set(0, &TAG.to_le_bytes());
    set(0x14, &r.pick(&[NONE, 0x55]).to_le_bytes());
    set(0x1fc, &(r.pick(&[0xffff, 0, 1]) as u16).to_le_bytes());
    set(0x12a, &(A_OFF as u16).to_le_bytes());
    set(0x33e, &(C_OFF as u16).to_le_bytes());
    set(0x13c, &r.pick(&[NONE, 0, 7]).to_le_bytes());
    set(0x212, &[r.pick(&[0xff, 0]) as u8, r.pick(&[0xff, 1]) as u8]);
    set(0x17c, &(r.pick(&[0, 1, 0xffff]) as u16).to_le_bytes());
    set(0x218, &r.pick(&[NONE, UNIT, SEATED]).to_le_bytes());
    set(0x21c, &r.pick(&[NONE, UNIT, SEATED]).to_le_bytes());
    // The animation block: live words, rate, flag and overlay.
    let a = A_OFF;
    set(a, &r.pick(&[NONE, 3]).to_le_bytes());
    set(a + 6, &(r.pick(&[0xffff, 2]) as u16).to_le_bytes());
    set(a + 0x14, &[r.pick(&[0, 0x10]) as u8]);
    set(a + 0x1c, &r.pick(&[0.0f32.to_bits(), 0.5f32.to_bits(), 3.0f32.to_bits(), f32::NAN.to_bits()]).to_le_bytes());
    let overlays = [0x0600_008c, 0x0600_008c, 0x0a00_022d, 0x0500_0024, 0x0800_001c, 0x0700_005c, 0x55, NONE];
    set(a + 0x7c, &r.pick(&overlays).to_le_bytes());
    // The notice's earlier name and flag byte.
    set(a + 0x6c, &[r.pick(&[0, 0x10, 0xef]) as u8]);
    set(a + 0x70, &r.pick(&[NONE, 0x55, 0x0700_0101]).to_le_bytes());
    // The channels block: bit 7 of its first byte, the channel `+dc`, the
    // name `+a4` and flag `+b0`.
    let c = C_OFF;
    set(c, &[r.pick(&[0, 0x80, 0x81, 0x7f]) as u8]);
    set(c + 0xa4, &r.pick(&[0x0a00_022d, 0x0c00_06b3, 0x55, NONE]).to_le_bytes());
    set(c + 0xb0, &[r.pick(&[0, 0x10]) as u8]);
    set(c + 0xdc, &r.pick(&[NONE, 4]).to_le_bytes());
    set(c + 0xdc + 6, &(r.pick(&[0xffff, 1]) as u16).to_le_bytes());
    set(c + 0xdc + 0x1c, &r.pick(&[0.0f32.to_bits(), 1.0f32.to_bits(), 2.5f32.to_bits()]).to_le_bytes());
    w.push((BODY, body));
    put(&mut w, points::TAG_ENTRIES.base, TAGS);
    put(&mut w, TAGS + (TAG & 0xffff) * 16 + 8, DEF);
    putf(&mut w, DEF + 0x108, f32::from_bits(r.pick(&[0.0f32.to_bits(), 1.0f32.to_bits(), 3.0f32.to_bits()])));
    putf(&mut w, DEF + 0x110, f32::from_bits(r.pick(&[0.0f32.to_bits(), 1.0f32.to_bits(), f32::NAN.to_bits()])));
    w.push((OUT, vec![0x5a]));
    for at in [arg::SLOT_NAME, arg::SLOT_CHANNEL, arg::SLOT_INDEX] {
        for k in 0..8 {
            put(&mut w, at + 4 * k, image_word(at + 4 * k)?);
        }
    }
    for i in 0..64 {
        put(&mut w, arg::REQUEST_NAMES + 4 * i, image_word(arg::REQUEST_NAMES + 4 * i)?);
    }
    put(&mut w, arg::RATE_SCALE, image_word(arg::RATE_SCALE)?);
    // The notice's image words: its name table, speeds and split byte.
    for i in 0..8 {
        put(&mut w, nag::NAME_TABLE + 4 * i, image_word(nag::NAME_TABLE + 4 * i)?);
    }
    for at in [nag::K_BASE, nag::K_SLOW, nag::K_ZERO] {
        put(&mut w, at, image_word(at)?);
    }
    w.push((nag::SPLIT_FLAG, vec![r.pick(&[0, 0, 1]) as u8]));
    Some(w)
}

/// A stub answering `al` 0 or 1 from the case's draw.
fn stub(target: u32, args: usize, pop: u32, r: &mut Rng) -> Stub {
    Stub::new(target, args, pop, r.pick(&[0, 1, 1, 0x100]))
}

#[test]
fn the_typed_slot_request_matches_10ff40() {
    if Image::get().is_none() {
        return;
    }
    // `e70b0`'s word lands at `S+12` (`S` = the entry `ESP` less `0x48`).
    let word_at = STACK - 0x48 + 0x12;
    for seed in 1..=600u32 {
        let mut r = Rng::new(seed);
        let Some(mut writes) = world(&mut r) else { return };
        // Below `S`: the inline kernels' call frames and their callees'
        // arguments, over seeded words on both sides.
        crate::lifted_diff::fill(&mut writes, STACK - 0x48 - 0x60, 0x60, &mut r);
        let k = r.pick(&[0, 1, 2, 3, 4, 5, 6, 7]);
        // `e70b0` keeps `eax`, the word's address, which `110048` reads
        // through.
        let _ = r.pick(&[0, 1, 1, 0x100]);
        let mut e70b0 = Stub::new(ar::UNIT_E70B0, 0, 0, word_at);
        e70b0.effect = Some((word_at, r.pick(&[0, 0, 1])));
        let stubs = [
            stub(0x000c_7070, 0, 0, &mut r),
            stub(ar::UNIT_C8FC0, 0, 0, &mut r),
            e70b0,
            stub(ar::LANDING_TEST, 0, 0, &mut r),
            stub(ar::CHANNEL_COPY, 0, 0, &mut r),
            stub(ar::CHANNEL_START, 6, 0x18, &mut r),
            stub(ar::BLOCK_START, 3, 0xc, &mut r),
            stub(na::START, 5, 0x14, &mut r),
            stub(na::RESET, 0, 0, &mut r),
            stub(na::BUSY, 0, 0, &mut r),
            stub(na::RATE, 1, 4, &mut r),
            stub(na::UPDATE, 1, 4, &mut r),
        ];
        let stack = [UNIT, r.pick(&[0, 0x11]), r.pick(&[0, 0x22]), OUT, r.pick(&[0, 0x33]), r.pick(&[0, 0x44])];
        let case = Case {
            point: 0x0010_ff40,
            writes: &writes,
            regs: Regs { ecx: k, ..Default::default() },
            stack: &stack,
            stubs: &stubs,
            watch: &[(OUT, 1), (BODY, BODY_SIZE)],
        };
        let name = format!("10ff40 seed {seed}");
        let s = STACK - 0x48;
        let compare = |ram: &FlatMemory, g: &FakeGuest| stack_matches(&name, ram, g, s - 0x60, s);
        check_balanced_typed(&name, &case, &e_request, 0xff, &Typed { prepare: &|_| {}, compare: &compare });
    }
}

fn e_restart(cx: Cx) -> EntryFuture {
    Box::pin(anim_leaves::channel_restart_entry(cx))
}

#[test]
fn the_typed_channel_restart_matches_114330() {
    if Image::get().is_none() {
        return;
    }
    for seed in 1..=300u32 {
        let mut r = Rng::new(seed);
        let Some(mut writes) = world(&mut r) else { return };
        // The graph `A+68` and the words passed with it; the tag entry it
        // names.
        put(&mut writes, BODY + A_OFF + 0x68, r.pick(&[NONE, TAG, TAG]));
        for off in [0x70, 0x74, 0x78] {
            put(&mut writes, BODY + A_OFF + off, r.next());
        }
        // `1dbc80` writes the kept word (`E-4`): found (`ffff` not its high
        // word) or not, or leaves the entry's `ecx` there.
        let mut find = Stub::new(ar::GRAPH_FIND, 8, 0x20, r.next());
        find.effect = match r.next() % 3 {
            0 => Some((STACK - 4, 0x0003_0012)),
            1 => Some((STACK - 4, 0xffff_0012)),
            _ => None,
        };
        let stubs = [find, Stub::new(ar::CHANNEL_RESTART, 6, 0x18, r.pick(&[0, 1, 0x100]))];
        let regs = Regs { eax: UNIT, ecx: r.pick(&[0x1234_5678, 0xffff_0000]), ebx: r.next(), ..Default::default() };
        let case = Case {
            point: 0x0011_4330,
            writes: &writes,
            regs,
            stack: &[],
            stubs: &stubs,
            watch: &[(BODY, BODY_SIZE), (STACK - 4, 4)],
        };
        check_balanced(&format!("114330 seed {seed}"), &case, &e_restart, 0);
    }
}

// `cd0c0`.

mod add_weapon {
    use super::*;
    use crate::sim_units::requests;
    use sim_objects::unit_update::weapon_add::callee as wa;

    const WEAPON: u32 = 0xe200_0002;
    const HELD: u32 = 0xe200_0003;
    const WBODY: u32 = 0x0060_4000;
    const HBODY: u32 = 0x0060_4400;
    const WTAG: u32 = 0x1234_0008;
    const WDEF: u32 = 0x0060_4800;

    fn e_add(cx: Cx) -> EntryFuture {
        Box::pin(requests::add_weapon_entry(cx))
    }

    /// The unit (slot 1), the weapon (slot 2) and a weapon the unit holds
    /// (slot 3), the weapons' definition flags, and the frame.
    fn world(r: &mut Rng) -> Writes {
        let mut w: Writes = Vec::new();
        put(&mut w, points::OBJECTS.base, ARRAY);
        put(&mut w, ARRAY + 0x44, DATA_PTR);
        w.push((DATA_PTR, vec![0; 48]));
        put(&mut w, DATA_PTR + 12 + 8, BODY);
        put(&mut w, DATA_PTR + 24 + 8, WBODY);
        put(&mut w, DATA_PTR + 36 + 8, HBODY);
        let mut body = vec![0u8; BODY_SIZE as usize];
        body[0x212] = r.pick(&[0, 1, 0xff]) as u8;
        body[0x213] = r.pick(&[0, 2, 0xff]) as u8;
        body[0x216] = 0x33;
        body[0x217] = 0x44;
        body[0x13c..0x140].copy_from_slice(&r.pick(&[NONE, 9]).to_le_bytes());
        w.push((BODY, body));
        for (b, flags) in [(WBODY, true), (HBODY, false)] {
            let mut v = vec![0u8; 0x200];
            v[..4].copy_from_slice(&WTAG.to_le_bytes());
            if flags {
                v[4..8].copy_from_slice(&r.pick(&[0, 0, 0, 0x80]).to_le_bytes());
                v[0x12c] = r.pick(&[0, 0, 0, 1]) as u8;
                v[0x14..0x18].copy_from_slice(&r.pick(&[NONE, 0x55]).to_le_bytes());
            }
            w.push((b, v));
        }
        put(&mut w, points::TAG_ENTRIES.base, TAGS);
        put(&mut w, TAGS + (WTAG & 0xffff) * 16 + 8, WDEF);
        put(&mut w, WDEF + 0x12c, r.pick(&[0, 1 << 22, 1 << 23, 3 << 22]));
        // The frame: the requests and the pair `cd7b0` fills.
        w.push((STACK - 0x60, vec![0; 0x60]));
        w
    }

    #[test]
    fn the_typed_add_weapon_matches_cd0c0() {
        if Image::get().is_none() {
            return;
        }
        let s = STACK - 0x60;
        for seed in 1..=800u32 {
            let mut r = Rng::new(seed);
            let writes = world(&mut r);
            let mode = r.pick(&[0, 1, 2, 3, 4, 5, 6, 7, 3, 4, 6, 7]);
            let a = |t, n, p, r: &mut Rng| Stub::new(t, n, p, r.pick(&[0, 1, 1, 0x100]));
            let mut fits = a(wa::FITS, 3, 0xc, &mut r);
            // The first cd7b0 in modes 3/4 writes the local pair only.
            // The second writes over the unit slot after its flag was read.
            fits.output_arg = Some(2);
            fits.effect = Some((s + 0x1c, r.pick(&[0, 0x100, 0x101])));
            fits.second = Some((STACK + 4, r.pick(&[0, 1, 0x100, 0x101])));
            let stubs = [
                a(wa::MAY_TAKE, 2, 8, &mut r),
                a(wa::DROP_HELD, 1, 4, &mut r),
                Stub::new(wa::SLOT_WEAPON, 0, 0, r.pick(&[NONE, HELD, HELD])),
                a(wa::REQUEST, 0, 0, &mut r),
                fits,
                a(wa::SWAP, 2, 8, &mut r),
                a(wa::ACTION, 1, 4, &mut r),
                Stub::new(wa::SECOND_WEAPON, 0, 0, r.pick(&[NONE, HELD])),
                Stub::new(wa::FREE_SLOT, 0, 0, r.pick(&[0x0001_0001, 0x0002_ffff, 0x0000_0000])),
                a(wa::DETACH, 0, 0, &mut r),
                a(wa::ATTACH, 1, 4, &mut r),
                Stub::new(wa::READY_SLOT, 4, 0x10, r.pick(&[0, 1, 0xff])),
                a(wa::ACTOR_NOTICE, 0, 0, &mut r),
                a(wa::PICKUP_NOTICE, 0, 0, &mut r),
            ];
            let case = Case {
                point: 0x000c_d0c0,
                writes: &writes,
                regs: Regs { ebx: r.next(), ..Default::default() },
                stack: &[UNIT, WEAPON, mode],
                stubs: &stubs,
                watch: &[(BODY, BODY_SIZE), (STACK + 4, 4), (s + 0x20, 0x40)],
            };
            check_balanced(&format!("cd0c0 seed {seed}"), &case, &e_add, 0xff);
        }
    }
}

// `10f430`.

mod notice {
    use super::*;

    const PROBE: u32 = 0x0700_0101;

    fn e_notice(cx: Cx) -> EntryFuture {
        Box::pin(anim_leaves::notice_entry(cx))
    }

    #[test]
    fn the_typed_notice_matches_10f430() {
        if Image::get().is_none() {
            return;
        }
        let slow_or_cut = [0x0900_0020, 0x0900_06b2, 0x0a00_0014, 0x0900_0016, 0x0400_000c, 0x55];
        for seed in 1..=800u32 {
            let mut r = Rng::new(seed);
            let Some(mut writes) = world(&mut r) else { return };
            // The table's names, to map `a4` onto the block name.
            let k = r.next() % 4;
            let Some(table_name) = image_word(nag::NAME_TABLE + 8 * k) else { return };
            let Some(table_block) = image_word(nag::NAME_TABLE + 8 * k + 4) else { return };
            let block_name = r.pick(&[NONE, table_block, 0x0900_0015, 0x0400_000c, 0x66, 0x77]);
            put(&mut writes, BODY + A_OFF + 0x7c, block_name);
            let before = r.pick(&[NONE, PROBE, 0x11, 0x22]);
            put(&mut writes, BODY + A_OFF + 0x70, before);
            let a1 = r.pick(&[PROBE, PROBE, before, 0x11, 0x0900_0101]);
            let a4 = match r.next() % 4 {
                0 => PROBE,
                1 => table_name,
                2 => block_name,
                _ => r.pick(&slow_or_cut),
            };
            let a5 = r.pick(&[0, 0.5f32.to_bits(), 2.0f32.to_bits(), (-1.0f32).to_bits(), f32::NAN.to_bits()]);
            let a6 = r.pick(&[0, 1, 0x100, 0xffff_ff00]);
            crate::lifted_diff::fill(&mut writes, STACK - 0x40, 0x2c, &mut r);
            let stack = [UNIT, a1, r.next(), r.next(), a4, a5, a6];
            let stubs = [
                Stub::new(na::START, 5, 0x14, r.pick(&[0, 1, 0x100, 0x2_0001])),
                Stub::new(na::RESET, 0, 0, r.next()),
                Stub::new(na::BUSY, 0, 0, r.pick(&[0, 1, 0x100])),
                Stub::new(na::RATE, 1, 4, r.next()),
                Stub::new(na::UPDATE, 1, 4, r.next()),
            ];
            let regs = Regs { eax: r.pick(&[2, 0xe, 0x0401, 0x1234_5602]), ..Default::default() };
            let case = Case {
                point: 0x0010_f430,
                writes: &writes,
                regs,
                stack: &stack,
                stubs: &stubs,
                watch: &[(BODY, BODY_SIZE), (STACK - 4, 4), (STACK + 4, 0x1c)],
            };
            // Under the pushes (`E-14`): `1137b0`'s frame and the callees'
            // arguments and return addresses.
            let name = format!("10f430 seed {seed}");
            let compare = |ram: &FlatMemory, g: &FakeGuest| stack_matches(&name, ram, g, STACK - 0x40, STACK - 0x14);
            check_balanced_typed(&name, &case, &e_notice, u32::MAX, &Typed { prepare: &|_| {}, compare: &compare });
        }
    }
}

// `c5740` and `c5890`.

mod camo {
    use super::*;
    use crate::sim_units::requests;
    use sim_objects::unit_update::camo_switch::{callee as ca, global as cag};

    const PLAYERS_ARRAY: u32 = 0x0060_5000;
    const PLAYERS_DATA: u32 = 0x0060_5100;
    const GAME: u32 = 0x0060_6000;
    const RATE: u32 = 0x0060_6200;
    const GLOBALS: u32 = 0x0060_6400;
    const SOUNDS: u32 = 0x0060_6800;

    fn e_camo(cx: Cx) -> EntryFuture {
        Box::pin(requests::camo_set_entry(cx))
    }

    fn e_sound(cx: Cx) -> EntryFuture {
        Box::pin(requests::state_sound_entry(cx))
    }

    /// The globals' sounds by state (none or one), the scales from the
    /// image, and the zeroed frames below the entry. `None` without the
    /// image.
    fn sounds(w: &mut Writes, r: &mut Rng) -> Option<()> {
        put(w, cag::GLOBALS, GLOBALS);
        w.push((GLOBALS, vec![0; 0x200]));
        put(w, GLOBALS + 0x134, SOUNDS);
        w.push((SOUNDS, vec![0; 0x140]));
        for state in 0..8 {
            put(w, SOUNDS + 8 * state + 0xe8, r.pick(&[NONE, 0x1234_0042]));
        }
        for at in [cag::K_ONE, cag::K_HARD, cag::K_LEGEND, cag::K_TICKS, cag::K_RATE_ON, cag::K_TICKS_OFF, cag::K_RATE_OFF] {
            put(w, at, image_word(at)?);
        }
        w.push((STACK - 0x40, vec![0; 0x40]));
        Some(())
    }

    /// The unit (slot 1) with its player link, the player's flag, the game
    /// mode and difficulty, the Envy skull and the tick rate.
    fn world(r: &mut Rng) -> Option<Writes> {
        let mut w: Writes = Vec::new();
        put(&mut w, points::OBJECTS.base, ARRAY);
        put(&mut w, ARRAY + 0x44, DATA_PTR);
        w.push((DATA_PTR, vec![0; 24]));
        put(&mut w, DATA_PTR + 12 + 8, BODY);
        let mut body = vec![0u8; BODY_SIZE as usize];
        body[0x13c..0x140].copy_from_slice(&r.pick(&[NONE, 0x0007_0002, 0x0007_0002]).to_le_bytes());
        body[0x1fc..0x1fe].copy_from_slice(&(r.pick(&[0xffff, 0xffff, 3]) as u16).to_le_bytes());
        body[0x2bc] = r.pick(&[0, 1, 1, 2]) as u8;
        body[0x2be..0x2c0].copy_from_slice(&0x5555u16.to_le_bytes());
        body[0x134..0x138].copy_from_slice(&r.pick(&[0, 8, 0xffff_ffff]).to_le_bytes());
        w.push((BODY, body));
        put(&mut w, cag::PLAYERS, PLAYERS_ARRAY);
        put(&mut w, PLAYERS_ARRAY + 0x44, PLAYERS_DATA);
        w.push((PLAYERS_DATA + 2 * 0x21c + 0x88, vec![r.pick(&[0, 1, 1, 2]) as u8]));
        put(&mut w, cag::GAME_GLOBALS, GAME);
        w.push((GAME, vec![0; 0x140]));
        put(&mut w, GAME + 8, r.pick(&[1, 1, 2]));
        w.push((GAME + 0x132, (r.pick(&[0, 1, 2, 3]) as u16).to_le_bytes().to_vec()));
        w.push((cag::ENVY, vec![r.pick(&[0, 1]) as u8]));
        put(&mut w, cag::TICK_RATE, RATE);
        w.push((RATE + 2, (r.pick(&[30, 60, 0xfff0, 0x7fff]) as u16).to_le_bytes().to_vec()));
        sounds(&mut w, r)?;
        Some(w)
    }

    #[test]
    fn the_typed_camo_set_matches_c5740() {
        if Image::get().is_none() {
            return;
        }
        for seed in 1..=600u32 {
            let mut r = Rng::new(seed);
            let Some(writes) = world(&mut r) else { return };
            let stubs = [Stub::new(ca::SOUND, 0, 0, r.next())];
            let regs = Regs { eax: UNIT, ecx: r.next(), ebx: r.next(), ..Default::default() };
            let on = r.pick(&[0, 1, 0x100, 0xffff_ff01]);
            let case = Case {
                point: 0x000c_5740,
                writes: &writes,
                regs,
                stack: &[on],
                stubs: &stubs,
                watch: &[(BODY, BODY_SIZE), (STACK - 4, 4), (STACK + 4, 4), (STACK - 0x24, 8)],
            };
            check_balanced(&format!("c5740 seed {seed}"), &case, &e_camo, u32::MAX);
        }
    }

    #[test]
    fn the_typed_state_sound_matches_c5890() {
        if Image::get().is_none() {
            return;
        }
        for seed in 1..=200u32 {
            let mut r = Rng::new(seed);
            let mut w: Writes = Vec::new();
            if sounds(&mut w, &mut r).is_none() {
                return;
            }
            let stubs = [Stub::new(ca::SOUND, 0, 0, r.next())];
            let state = r.pick(&[0, 1, 2, 3, 4, 5, 7]) | (r.next() & 0xffff_0000);
            let regs = Regs { eax: state, ebx: r.next(), esi: r.next(), edi: r.next(), ..Default::default() };
            let case = Case {
                point: 0x000c_5890,
                writes: &w,
                regs,
                stack: &[],
                stubs: &stubs,
                watch: &[(STACK - 0x10, 0x10)],
            };
            check_balanced(&format!("c5890 seed {seed}"), &case, &e_sound, u32::MAX);
        }
    }
}

// `df5f0` and `e18d0` (`sim_units::biped_leaves`).

mod biped {
    use super::*;
    use crate::lifted_diff::fill;
    use crate::sim_units::biped_leaves;
    use sim_objects::biped::clearance::{callee as cl, global as clg};
    use sim_objects::biped::fallback::{callee as fb, global as fbg};

    const GAME: u32 = 0x0060_6000;
    const OUT3: u32 = 0x0060_3100;

    fn e_clearance(cx: Cx) -> EntryFuture {
        Box::pin(biped_leaves::clearance_entry(cx))
    }

    fn e_fallback(cx: Cx) -> EntryFuture {
        Box::pin(biped_leaves::fallback_entry(cx))
    }

    /// The clearance's definition words and the crouch.
    fn dress(w: &mut Writes, r: &mut Rng) -> Option<()> {
        put(w, DEF + 0x264, r.pick(&[0, 1, 2, 3]));
        for off in [0x268, 0x26c, 0x270] {
            putf(w, DEF + off, r.float());
        }
        putf(w, BODY + 0x2c4, r.float());
        put(w, clg::HALF, image_word(clg::HALF)?);
        Some(())
    }

    #[test]
    fn the_typed_clearance_matches_df5f0() {
        if Image::get().is_none() {
            return;
        }
        for seed in 1..=300u32 {
            let mut r = Rng::new(seed);
            let Some(mut writes) = super::world(&mut r) else { return };
            if dress(&mut writes, &mut r).is_none() {
                return;
            }
            fill(&mut writes, OUT3, 16, &mut r);
            let mut position = Stub::new(cl::POSITION, 0, 0, r.next());
            position.effect = Some((OUT3 + 8, r.float().to_bits()));
            let case = Case {
                point: 0x000d_f5f0,
                writes: &writes,
                regs: Regs { eax: UNIT, ecx: OUT3, ..Default::default() },
                stack: &[OUT3 + 0x10, OUT3 + 0x14],
                stubs: &[position],
                watch: &[(OUT3, 0x18)],
            };
            check_balanced(&format!("df5f0 seed {seed}"), &case, &e_clearance, 0);
        }
    }

    #[test]
    fn the_typed_fallback_matches_e18d0() {
        if Image::get().is_none() {
            return;
        }
        let s = STACK - 0x28;
        for seed in 1..=600u32 {
            let mut r = Rng::new(seed);
            let Some(mut writes) = super::world(&mut r) else { return };
            if dress(&mut writes, &mut r).is_none() {
                return;
            }
            put(&mut writes, BODY + 4, r.pick(&[0, 1 << 29, 0xffff_ffff]));
            writes.push((BODY + 0x112, (r.pick(&[0xffff, 3]) as u16).to_le_bytes().to_vec()));
            writes.push((BODY + 0x349, vec![r.pick(&[0, 0xff]) as u8]));
            writes.push((BODY + 0x34b, vec![r.pick(&[0, 1, 2]) as u8]));
            put(&mut writes, fbg::GAME_GLOBALS, GAME);
            put(&mut writes, GAME + 0x1130, r.next());
            for at in [fbg::HALF, fbg::FLOOR, fbg::SMALL, fbg::ZERO, fbg::BLOCK_VECTOR_ARG] {
                put(&mut writes, at, image_word(at).expect("the image holds the word"));
            }
            // The frame: the clearance's out words and the velocity
            // `ba1d0` leaves at `S+10` (its level part zero at times).
            fill(&mut writes, s, 0x28, &mut r);
            // Below `S`: the notice's, the clearance's and `30bf0`'s call frames
            // and the callees' arguments, over seeded words on both sides.
            fill(&mut writes, s - 0x80, 0x80, &mut r);
            if r.next() % 3 == 0 {
                put(&mut writes, s + 0x10, 0);
                put(&mut writes, s + 0x14, 0);
            }
            let a = |t, n, p, r: &mut Rng| Stub::new(t, n, p, r.pick(&[0, 1, 0x100]));
            let mut b9b90 = a(fb::UNLATCH, 1, 4, &mut r);
            b9b90.edx_low = true;
            // `1c3770` may set the state byte again.
            let mut c3770 = a(fb::REQUEST, 2, 8, &mut r);
            c3770.effect = Some((BODY + 0x348, r.pick(&[0, 0x0100_0000])));
            let stubs = [
                a(fb::UNWAKE, 1, 4, &mut r),
                a(fb::RATE, 1, 4, &mut r),
                a(na::START, 5, 0x14, &mut r),
                a(na::RESET, 0, 0, &mut r),
                a(na::BUSY, 0, 0, &mut r),
                a(na::UPDATE, 1, 4, &mut r),
                b9b90,
                c3770,
                a(cl::POSITION, 0, 0, &mut r),
                a(fb::PUSH, 7, 0x1c, &mut r),
                a(fb::VELOCITY, 1, 4, &mut r),
                a(fb::BLOCK_VECTOR, 3, 0xc, &mut r),
            ];
            let push = r.pick(&[0, 1, 0x100]);
            let case = Case {
                point: 0x000e_18d0,
                writes: &writes,
                regs: Regs { eax: UNIT, ebx: r.next(), ebp: r.next(), ..Default::default() },
                stack: &[push],
                stubs: &stubs,
                watch: &[(BODY, BODY_SIZE), (STACK - 0x1c, 0x1c), (STACK + 4, 4), (GAME + 0x1130, 4)],
            };
            let name = format!("e18d0 seed {seed}");
            let compare = |ram: &FlatMemory, g: &FakeGuest| stack_matches(&name, ram, g, s - 0x80, s);
            check_balanced_typed(&name, &case, &e_fallback, 0, &Typed { prepare: &|_| {}, compare: &compare });
        }
    }
}

// `e6f90` and `e5930`.

mod state_steps {
    use super::*;
    use crate::lifted_diff::fill;
    use crate::sim_units::biped_leaves;
    use sim_objects::biped::state_steps::callee as st;

    fn e_finish(cx: Cx) -> EntryFuture {
        Box::pin(biped_leaves::state4_finish_entry(cx))
    }

    fn e_timer(cx: Cx) -> EntryFuture {
        Box::pin(biped_leaves::state_timer_entry(cx))
    }

    #[test]
    fn the_typed_state4_finish_matches_e6f90() {
        if Image::get().is_none() {
            return;
        }
        for seed in 1..=50u32 {
            let mut r = Rng::new(seed);
            let Some(mut writes) = super::world(&mut r) else { return };
            writes.push((BODY + 0x346, 0x600u16.to_le_bytes().to_vec()));
            fill(&mut writes, BODY + 0x600, 0x40, &mut r);
            let stubs = [Stub::new(st::REQUEST, 3, 0xc, r.next())];
            let case = Case {
                point: 0x000e_6f90,
                writes: &writes,
                regs: Regs { eax: UNIT, ebx: r.next(), edi: r.next(), ..Default::default() },
                stack: &[],
                stubs: &stubs,
                watch: &[(BODY, BODY_SIZE)],
            };
            check_balanced(&format!("e6f90 seed {seed}"), &case, &e_finish, u32::MAX);
        }
    }

    #[test]
    fn the_typed_state_timer_matches_e5930() {
        if Image::get().is_none() {
            return;
        }
        for seed in 1..=100u32 {
            let mut r = Rng::new(seed);
            let Some(mut writes) = super::world(&mut r) else { return };
            // The pushed `ebx` (and `edi` for kind 1), the callees' return
            // addresses, over seeded words; kind 2 leaves by its jump.
            fill(&mut writes, STACK - 0x10, 0x10, &mut r);
            let stubs = [
                Stub::new(st::KIND, 0, 0, r.pick(&[0, 1, 2, 3, 7, 0xffff_ffff])),
                Stub::new(st::MACHINE, 1, 4, r.next()),
                Stub::new(st::KIND2, 0, 0, r.next()),
                Stub::new(st::OTHER, 0, 0, r.next()),
            ];
            let case = Case {
                point: 0x000e_5930,
                writes: &writes,
                regs: Regs { eax: UNIT, ebx: r.next(), esi: r.next(), edi: r.next(), ..Default::default() },
                stack: &[],
                stubs: &stubs,
                watch: &[(BODY, BODY_SIZE)],
            };
            let name = format!("e5930 seed {seed}");
            let compare = |ram: &FlatMemory, g: &FakeGuest| stack_matches(&name, ram, g, STACK - 0x10, STACK);
            check_balanced_typed(&name, &case, &e_timer, u32::MAX, &Typed { prepare: &|_| {}, compare: &compare });
        }
    }
}

// `df380`.

mod seat_aim {
    use super::*;
    use crate::lifted_diff::fill;
    use crate::sim_units::biped_leaves;
    use guest_layout::entry::f80_from_f32;
    use sim_objects::biped::seat_aim::{CURVE_SUB, axes, callee as sa, curve, global as sag};

    const POINT: u32 = 0x0060_3200;
    const FROM: u32 = 0x0060_3300;
    const ARG: u32 = 0x0060_3340;
    /// The CRT's per-thread data pointer (`326079` reads it when the
    /// current thread has no TLS block), and a block for it.
    const CRT_THREAD_DATA: u32 = 0x0056_3b60;
    const THREAD_BLOCK: u32 = 0x0060_3400;

    fn e_aim(cx: Cx) -> EntryFuture {
        Box::pin(biped_leaves::seat_aim_entry(cx))
    }

    /// `from` and `arg` for `a74c0`: random, a right-angled unit pair
    /// (`from` below, level or above the arc cosine's range), a parallel
    /// pair, or one holding a NaN.
    fn vectors(w: &mut Writes, r: &mut Rng) {
        const PAIRS: [([f32; 3], [f32; 3]); 6] = [
            ([0.0, 0.6, -0.8], [1.0, 0.0, 0.0]),
            ([0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
            ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            ([0.0, 0.8, 0.6], [1.0, 0.0, 0.0]),
            ([0.0, 0.6, -0.8], [0.0, 0.6, -0.8]),
            ([0.0, f32::NAN, -0.5], [1.0, 0.0, 0.0]),
        ];
        match r.next() % 8 {
            0..=5 => {
                let (from, arg) = PAIRS[r.next() as usize % PAIRS.len()];
                for i in 0..3 {
                    putf(w, FROM + 4 * i as u32, from[i]);
                    putf(w, ARG + 4 * i as u32, arg[i]);
                }
            }
            _ => {
                fill(w, FROM, 12, r);
                fill(w, ARG, 12, r);
            }
        }
    }

    /// `df380` with its Rust callees `a74c0` and `17ca10` against the lifted
    /// originals (with `a0190`, `a0200` and the CRT's `fmod`), which run on
    /// the lifted side; the arc cosine and the basis are stubs.
    #[test]
    fn the_typed_seat_aim_matches_df380() {
        for seed in 1..=600u32 {
            check_seed(seed, false);
        }
    }

    /// The arc cosine answering a NaN: the weight is a NaN, which `17ca10`
    /// clamps through, `fmod` quiets on its error path, `fistp` turns into
    /// index 0, and the pull skips.
    #[test]
    fn the_typed_seat_aim_carries_a_nan_weight_like_df380() {
        for seed in 1..=60u32 {
            check_seed(seed, true);
        }
    }

    fn check_seed(seed: u32, nan: bool) {
        if Image::get().is_none() {
            return;
        }
        let s = STACK - 0x38;
        let table = curve::global::SHAPES + (CURVE_SUB << 10);
        let mut r = Rng::new(seed);
        let Some(mut writes) = super::world(&mut r) else { return };
        for off in [0x224, 0x228, 0x22c, 0x230, 0x234, 0x238] {
            putf(&mut writes, DEF + off, r.float());
        }
        writes.push((BODY + 0x116, (r.pick(&[0x40, 0x80]) as u16).to_le_bytes().to_vec()));
        fill(&mut writes, BODY + 0x68, 0x10, &mut r);
        fill(&mut writes, BODY + 0xa8, 0x10, &mut r);
        writes.push((BODY + 0x3c8, vec![r.pick(&[0, 1]) as u8]));
        fill(&mut writes, BODY + 0x3cc, 12, &mut r);
        fill(&mut writes, POINT, 12, &mut r);
        vectors(&mut writes, &mut r);
        if nan {
            // The span positive and `from` in the arc cosine's range.
            putf(&mut writes, DEF + 0x224, 0.25);
            putf(&mut writes, DEF + 0x228, 1.5);
            putf(&mut writes, FROM + 8, -0.5);
            // `fmod` of the NaN takes the CRT's error path (`3733cc`,
            // `_87except` `3293f0`), which sets `errno` through `3248a2`
            // in the thread's CRT block. A running thread has that block;
            // without it `326079` allocates one (`328283`), and the heap
            // lock is a kernel call. The block's `errno` is the CRT's own
            // state, which the typed curve does not write and the case
            // does not compare.
            put(&mut writes, CRT_THREAD_DATA, THREAD_BLOCK);
            writes.push((THREAD_BLOCK, vec![0; 0x88]));
        }
        fill(&mut writes, s, 0x38, &mut r);
        let words = [sag::K_HIGH, sag::K_ACOS, sag::K_ONE, sag::K_ZERO, axes::global::TOLERANCE, curve::global::SCALE, curve::global::BIAS, curve::global::BYTE];
        for at in words.into_iter().chain((0..0x100).map(|i| table + 4 * i)) {
            put(&mut writes, at, image_word(at).expect("the image holds the word"));
        }
        let mut acos = Stub::new(sa::ACOS, 0, 0, r.next());
        acos.st_pops = 1;
        acos.st0 = Some(f80_from_f32(if nan { f32::NAN } else { r.float() }));
        let stubs = [acos, Stub::new(sa::BASIS, 0, 0, r.next())];
        let case = Case {
            point: 0x000d_f380,
            writes: &writes,
            regs: Regs { eax: UNIT, ..Default::default() },
            stack: &[POINT, FROM, ARG],
            stubs: &stubs,
            watch: &[(POINT, 12), (s + 0x10, 0x28)],
        };
        let name = format!("df380 seed {seed}{}", if nan { " nan" } else { "" });
        check_balanced(&name, &case, &e_aim, u32::MAX);
    }
}

// Items: `10b360`.

mod item {
    use super::*;
    use crate::lifted_diff::fill;
    use crate::sim_units::biped_leaves;
    use sim_objects::item::upright as up;

    const VECS: u32 = 0x0060_3400;

    fn e_upright(cx: Cx) -> EntryFuture {
        Box::pin(biped_leaves::upright_entry(cx))
    }

    #[test]
    fn the_typed_upright_matches_10b360() {
        if Image::get().is_none() {
            return;
        }
        for seed in 1..=400u32 {
            let mut r = Rng::new(seed);
            let Some(mut writes) = super::world(&mut r) else { return };
            put(&mut writes, BODY + 0x14, r.pick(&[NONE, NONE, 3]));
            put(&mut writes, BODY + 4, r.pick(&[0, 0, 0x80]));
            writes.push((DEF + 0xbc, vec![r.pick(&[1, 1, 0]) as u8]));
            putf(&mut writes, BODY + 0x84, f32::from_bits(r.pick(&[1.0f32.to_bits(), 1.5f32.to_bits(), 0.25f32.to_bits()])));
            fill(&mut writes, BODY + 0x64, 0x24, &mut r);
            if r.next() % 4 == 0 {
                for off in [0x70, 0x74, 0x78] {
                    put(&mut writes, BODY + off, 0);
                }
            }
            put(&mut writes, up::UP_VECTOR, VECS);
            put(&mut writes, up::FALLBACK_FORWARD, VECS + 0x10);
            fill(&mut writes, VECS, 0x20, &mut r);
            for at in [up::ONE, up::SMALL, up::ZERO] {
                put(&mut writes, at, image_word(at).expect("the image holds the word"));
            }
            let stubs = [Stub::new(up::SET_FRAME, 3, 0xc, r.next())];
            let case = Case {
                point: 0x0010_b360,
                writes: &writes,
                regs: Regs::default(),
                stack: &[UNIT],
                stubs: &stubs,
                watch: &[(BODY, BODY_SIZE)],
            };
            check_balanced(&format!("10b360 seed {seed}"), &case, &e_upright, 0);
        }
    }
}

// Items: `10c850`, `10cf50`, `10ca00`, `10ccc0`.

mod item_flags {
    use super::*;
    use crate::lifted_diff::Answer;
    use crate::sim_units::biped_leaves;
    use sim_objects::item::flags as fl;

    fn e_drop(cx: Cx) -> EntryFuture {
        Box::pin(biped_leaves::drop_reset_entry(cx))
    }
    fn e_held(cx: Cx) -> EntryFuture {
        Box::pin(biped_leaves::held_entry(cx))
    }
    fn e_first(cx: Cx) -> EntryFuture {
        Box::pin(biped_leaves::first_counted_entry(cx))
    }
    fn e_refresh(cx: Cx) -> EntryFuture {
        Box::pin(biped_leaves::refresh_entry(cx))
    }

    /// The item's flag bytes; the seated object (slot 2) as its `+154`.
    fn dress(w: &mut Writes, r: &mut Rng) {
        w.push((BODY + 0x12c, vec![r.next() as u8]));
        w.push((BODY + 0x13a, vec![0x77]));
        w.push((BODY + 0x16c, vec![r.pick(&[0, 0x40, 0xff]) as u8]));
        put(w, BODY + 0x154, SEATED);
        put(w, OTHER + 0x13c, r.pick(&[NONE, 4]));
        w.push((DATA_PTR + 12 + 3, vec![r.pick(&[0, 1, 2, 2]) as u8]));
    }

    #[test]
    fn the_typed_item_flags_match_10c850_10cf50_and_10ccc0() {
        if Image::get().is_none() {
            return;
        }
        for seed in 1..=200u32 {
            let mut r = Rng::new(seed);
            let Some(mut writes) = super::world(&mut r) else { return };
            dress(&mut writes, &mut r);
            let mut b9b90 = Stub::new(fl::WAKE_OBJECT, 1, 4, r.next());
            b9b90.edx_low = true;
            let regs = Regs { eax: r.next(), ecx: UNIT, ebx: r.next(), ..Default::default() };
            let case = Case { point: 0x0010_c850, writes: &writes, regs, stack: &[], stubs: &[b9b90], watch: &[(BODY, BODY_SIZE)] };
            check_balanced(&format!("10c850 seed {seed}"), &case, &e_drop, u32::MAX);
            let case = Case { point: 0x0010_cf50, writes: &writes, regs, stack: &[], stubs: &[], watch: &[] };
            check_balanced(&format!("10cf50 seed {seed}"), &case, &e_held, u32::MAX);
            let regs = Regs { eax: UNIT, ecx: r.next(), ebx: r.next(), esi: r.next(), edi: r.next(), ..Default::default() };
            let stubs = [Stub::new(fl::ITEM_NOTICE, 0, 0, r.next())];
            let case = Case { point: 0x0010_ccc0, writes: &writes, regs, stack: &[], stubs: &stubs, watch: &[(BODY, BODY_SIZE)] };
            check_balanced(&format!("10ccc0 seed {seed}"), &case, &e_refresh, u32::MAX);
        }
    }

    const BODY_A: u32 = BODY;
    const SCRIPTS: [&[Answer]; 3] = [
        &[Answer { eax: 0, effect: None }],
        &[Answer { eax: BODY_A, effect: Some((STACK - 8, 0xe200_0001)) }, Answer { eax: 0, effect: None }],
        &[
            Answer { eax: OTHER, effect: Some((STACK - 8, 0xe200_0002)) },
            Answer { eax: BODY_A, effect: Some((STACK - 8, 0xe200_0001)) },
            Answer { eax: 0, effect: None },
        ],
    ];

    #[test]
    fn the_typed_first_counted_matches_10ca00() {
        if Image::get().is_none() {
            return;
        }
        for seed in 1..=60u32 {
            let mut r = Rng::new(seed);
            let Some(mut writes) = super::world(&mut r) else { return };
            writes.push((BODY + 0x12e, (r.pick(&[0, 1, 0xffff]) as u16).to_le_bytes().to_vec()));
            writes.push((OTHER + 0x12e, (r.pick(&[0, 2]) as u16).to_le_bytes().to_vec()));
            writes.push((STACK - 0x20, vec![0; 0x20]));
            put(&mut writes, OUT, 0x5a5a_5a5a);
            let mut next = Stub::new(fl::NEXT_OBJECT, 1, 4, 0);
            next.script = SCRIPTS[r.next() as usize % 3];
            let case = Case {
                point: 0x0010_ca00,
                writes: &writes,
                regs: Regs { ebx: r.next(), ..Default::default() },
                stack: &[OUT],
                stubs: &[next],
                watch: &[(OUT, 4), (STACK - 0x10, 0x10)],
            };
            check_balanced(&format!("10ca00 seed {seed}"), &case, &e_first, 0xff);
        }
    }
}

// Items: `10b010`, its scale seeded in `xmm6` on both sides.

mod item_push {
    use super::*;
    use crate::lifted_diff::fill;
    use crate::sim_units::biped_leaves;
    use sim_objects::item::push as pu;

    fn e_push(cx: Cx) -> EntryFuture {
        Box::pin(biped_leaves::push_entry(cx))
    }

    #[test]
    fn the_typed_push_matches_10b010() {
        if Image::get().is_none() {
            return;
        }
        for seed in 1..=300u32 {
            let mut r = Rng::new(seed);
            let Some(mut writes) = super::world(&mut r) else { return };
            fill(&mut writes, BODY + 0x70, 0x18, &mut r);
            writes.push((STACK - 0x20, vec![0; 0x20]));
            put(&mut writes, pu::SMALL, image_word(pu::SMALL).expect("the image holds the word"));
            let mut b9b90 = Stub::new(pu::WAKE_OBJECT, 1, 4, r.next());
            b9b90.edx_low = true;
            // `1c4b00` writes the velocity back (one word changed at times).
            let mut back = Stub::new(pu::PHYSICS_UPDATE, 2, 8, r.next());
            back.effect = Some((STACK - 0xc + 4 * (r.next() % 3), r.pick(&[0, 0, 0x4000_0000])));
            let stubs = [Stub::new(pu::SET_VELOCITY, 1, 4, r.next()), back, b9b90, Stub::new(pu::WAKE_MARKS, 0, 0, r.next()), Stub::new(pu::WAKE_FOR_POST, 0, 0, r.next())];
            let item = r.pick(&[UNIT, UNIT, NONE]);
            // `xmm6`, the forward's scale; `xmm3..xmm7` otherwise 0.
            let mut xmm_hi = [0u128; 5];
            xmm_hi[3] = u128::from(r.float().to_bits());
            let case = Case {
                point: 0x0010_b010,
                writes: &writes,
                regs: Regs { esi: item, ebx: r.next(), edi: r.next(), edx: r.next(), xmm_hi, ..Default::default() },
                stack: &[r.float().to_bits(), r.float().to_bits()],
                stubs: &stubs,
                watch: &[(STACK - 0xc, 0xc)],
            };
            // Below the velocity: the pushed `ebx` and `edi`, the callees'
            // arguments and return addresses.
            let name = format!("10b010 seed {seed}");
            let compare = |ram: &FlatMemory, g: &FakeGuest| stack_matches(&name, ram, g, STACK - 0x20, STACK - 0xc);
            check_balanced_typed(&name, &case, &e_push, 0, &Typed { prepare: &|_| {}, compare: &compare });
        }
    }
}

// `d8b50`.

mod recent {
    use super::*;
    use crate::sim_units::biped_leaves;
    use sim_objects::damage::recent::global as rc;

    const RATES: u32 = 0x0060_3500;
    const COUNT: u32 = 0x0060_3600;
    const PEND: u32 = 0x0060_3604;
    const SUM: u32 = 0x0060_3608;
    const TICKS: u32 = 0x0060_3700;

    fn e_recent(cx: Cx) -> EntryFuture {
        Box::pin(biped_leaves::recent_entry(cx))
    }

    #[test]
    fn the_typed_recent_matches_d8b50() {
        if Image::get().is_none() {
            return;
        }
        let small = [0.0f32, 0.0005, 0.1, 0.5, 2.0, -1.0];
        for seed in 1..=600u32 {
            let mut r = Rng::new(seed);
            let mut w: Writes = Vec::new();
            for off in [0x30, 0x34, 0x38, 0x3c] {
                putf(&mut w, RATES + off, small[r.next() as usize % small.len()]);
            }
            w.push((COUNT, vec![r.pick(&[0xff, 0, 1, 5, 30, 0x7f, 0x80]) as u8]));
            putf(&mut w, PEND, small[r.next() as usize % small.len()]);
            putf(&mut w, SUM, small[r.next() as usize % small.len()]);
            put(&mut w, rc::TICK_RATE, TICKS);
            w.push((TICKS, vec![0; 2]));
            w.push((TICKS + 2, (r.pick(&[30, 60, 1]) as u16).to_le_bytes().to_vec()));
            for at in [rc::DEFAULT_RATE, rc::ONE, rc::FLOOR] {
                put(&mut w, at, image_word(at).expect("the image holds the word"));
            }
            w.push((STACK - 8, vec![0; 8]));
            let regs = Regs { eax: r.next(), edx: r.pick(&[0, RATES]), esi: COUNT, ebx: PEND, edi: SUM, ..Default::default() };
            let case = Case {
                point: 0x000d_8b50,
                writes: &w,
                regs,
                stack: &[r.pick(&[0, 1, 0x100])],
                stubs: &[],
                watch: &[(COUNT, 12), (STACK - 8, 8)],
            };
            check_balanced(&format!("d8b50 seed {seed}"), &case, &e_recent, u32::MAX);
        }
    }
}

// Items: `10ca80`.

mod set_unit {
    use super::*;
    use crate::sim_units::biped_leaves;
    use sim_objects::item::flags as fl;
    use sim_objects::item::set_unit as su;

    const GAME: u32 = 0x0060_6000;
    const TICKS: u32 = 0x0060_6200;
    const MP: u32 = 0x0060_6400;

    fn e_set(cx: Cx) -> EntryFuture {
        Box::pin(biped_leaves::set_unit_entry(cx))
    }

    #[test]
    fn the_typed_set_unit_matches_10ca80() {
        if Image::get().is_none() {
            return;
        }
        for seed in 1..=600u32 {
            let mut r = Rng::new(seed);
            let Some(mut w) = super::world(&mut r) else { return };
            put(&mut w, BODY + 4, r.pick(&[0, 1, 1 << 29, 0xffff_ffff]));
            w.push((BODY + 0x112, (r.pick(&[0xffff, 2]) as u16).to_le_bytes().to_vec()));
            w.push((BODY + 0x12c, vec![r.next() as u8, r.next() as u8]));
            put(&mut w, BODY + 0x154, r.pick(&[NONE, SEATED]));
            w.push((BODY + 0x16c, vec![r.pick(&[0, 0x40]) as u8]));
            w.push((DATA_PTR + 12 + 3, vec![r.pick(&[2, 2, 1]) as u8]));
            w.push((su::PICKUP_WORD, vec![0x34, 0x12]));
            put(&mut w, su::GAME_GLOBALS, GAME);
            put(&mut w, GAME + 8, r.pick(&[1, 2]));
            put(&mut w, su::TICK_RATE, TICKS);
            w.push((TICKS, vec![0; 12]));
            w.push((TICKS + 2, (r.pick(&[30, 60]) as u16).to_le_bytes().to_vec()));
            put(&mut w, TICKS + 8, r.next());
            put(&mut w, su::DROP_SECONDS, image_word(su::DROP_SECONDS).expect("the image holds the word"));
            put(&mut w, su::MP_GLOBALS, MP);
            put(&mut w, MP + 0xc14, 3);
            put(&mut w, su::MP_TABLE + 12, r.pick(&[0, 1]));
            w.push((STACK - 0x40, vec![0; 0x40]));
            // The watched frame spans the caller's return word. The
            // interpreter pushes it, but the typed entry starts in Rust.
            put(&mut w, STACK, runtime::exec::HARNESS_EXIT);
            let a = |t, n, p, r: &mut Rng| Stub::new(t, n, p, r.pick(&[0, 1, 0x100]));
            let stubs = [
                a(su::UNWAKE, 1, 4, &mut r),
                a(su::STOP_MOVING, 0, 0, &mut r),
                a(su::DETACH, 5, 0x14, &mut r),
                a(su::STOPPED, 0, 0, &mut r),
                a(su::CLEAR_TIMER, 2, 8, &mut r),
                a(su::ITEM_SETTLE, 0, 0, &mut r),
                a(su::TAKEN, 0, 0, &mut r),
                a(su::TAKEN_NOTICE, 2, 8, &mut r),
                a(su::WEAPON_UNIT, 0, 0, &mut r),
                a(su::MAY_KEEP, 0, 0, &mut r),
                a(su::DROPPED, 1, 4, &mut r),
                a(su::DROPPED_NOTICE, 1, 4, &mut r),
                a(fl::ITEM_NOTICE, 0, 0, &mut r),
            ];
            let unit = r.pick(&[NONE, SEATED]);
            let case = Case {
                point: 0x0010_ca80,
                writes: &w,
                regs: Regs { eax: UNIT, ecx: r.next(), edx: r.next(), ebx: r.next(), ..Default::default() },
                stack: &[unit],
                stubs: &stubs,
                watch: &[(BODY, BODY_SIZE), (STACK - 0xc, 0x14)],
            };
            check_balanced(&format!("10ca80 seed {seed}"), &case, &e_set, 0);
        }
    }
}

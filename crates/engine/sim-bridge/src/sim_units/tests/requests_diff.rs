//! The unit animation requests' entries (`sim_units::anim_leaves`): the
//! slot request `10ff40` and the channel restart `114330`, each against its lifted body on one memory
//! (`crate::lifted_diff`; needs `H2_XBE`, else the test passes without
//! running). The lifted side runs the lifted `1103a0` inside it, the typed
//! side its kernel; every other callee (`c7070`, `c8fc0`, `e70b0`,
//! `e4050`, `1c6390`, `1cbb50`, `10f430`, `1cbcb0`) is a seeded stub on
//! both sides. The two must agree on the callout log, `al`, the bytes
//! popped, the MXCSR and x87 state, the out byte and the body.

use crate::lifted_diff::{Case, Rng, STACK, Stub, Writes, check_balanced, put, putf};
use guest_layout::entry::{Cx, EntryFuture, Regs};
use guest_layout::points;
use lifted::image::Image;
use sim_objects::unit_update::anim_request::addr;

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
    for at in [addr::SLOT_NAME, addr::SLOT_CHANNEL, addr::SLOT_INDEX] {
        for k in 0..8 {
            put(&mut w, at + 4 * k, image_word(at + 4 * k)?);
        }
    }
    for i in 0..64 {
        put(&mut w, addr::REQUEST_NAMES + 4 * i, image_word(addr::REQUEST_NAMES + 4 * i)?);
    }
    put(&mut w, addr::RATE_SCALE, image_word(addr::RATE_SCALE)?);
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
        let Some(writes) = world(&mut r) else { return };
        let k = r.pick(&[0, 1, 2, 3, 4, 5, 6, 7]);
        let mut e70b0 = stub(addr::UNIT_E70B0, 0, 0, &mut r);
        e70b0.effect = Some((word_at, r.pick(&[0, 0, 1])));
        let stubs = [
            stub(0x000c_7070, 0, 0, &mut r),
            stub(addr::UNIT_C8FC0, 0, 0, &mut r),
            e70b0,
            stub(addr::LANDING_TEST, 0, 0, &mut r),
            stub(addr::CHANNEL_COPY, 0, 0, &mut r),
            stub(addr::CHANNEL_START, 6, 0x18, &mut r),
            stub(addr::BLOCK_START, 3, 0xc, &mut r),
            stub(addr::NOTICE, 7, 0x1c, &mut r),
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
        check_balanced(&format!("10ff40 seed {seed}"), &case, &e_request, 0xff);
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
        let mut find = Stub::new(addr::GRAPH_FIND, 8, 0x20, r.next());
        find.effect = match r.next() % 3 {
            0 => Some((STACK - 4, 0x0003_0012)),
            1 => Some((STACK - 4, 0xffff_0012)),
            _ => None,
        };
        let stubs = [find, Stub::new(addr::CHANNEL_RESTART, 6, 0x18, r.pick(&[0, 1, 0x100]))];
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

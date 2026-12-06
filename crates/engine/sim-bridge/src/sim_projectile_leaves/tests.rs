//! The typed projectile leaves against the lifted bodies on one memory
//! (`crate::lifted_diff`; needs `H2_XBE`, else each test passes without
//! running). Only `17bbd0` calls guest code (`17c040`, `17c0e0`), stubbed.
//! `eax` and the bytes popped are compared, and the memory each leaf writes.

use super::*;
use crate::lifted_diff::{Case, Stub, check, check_masked};
use guest_layout::datum::layout::DATA;
use guest_layout::entry::Regs;

const ARRAY: u32 = 0x0062_0000;
const DATA_PTR: u32 = 0x0062_0100;
const BODIES: u32 = 0x0062_1000;
const VEC_IN: u32 = 0x0062_8000;
const VEC_OUT: u32 = 0x0062_8100;
const OBJECT: u32 = 0xe200_0001;
const PARENT: u32 = 0xe200_0002;
const ROOT: u32 = 0xe200_0003;
const TABLE: u32 = 0x200;

type Writes = Vec<(u32, Vec<u8>)>;

fn put(w: &mut Writes, at: u32, v: u32) {
    w.push((at, v.to_le_bytes().to_vec()));
}

fn put16(w: &mut Writes, at: u32, v: u16) {
    w.push((at, v.to_le_bytes().to_vec()));
}

fn put8(w: &mut Writes, at: u32, v: u8) {
    w.push((at, vec![v]));
}

fn body(slot: u32) -> u32 {
    BODIES + slot * 0x400
}

/// Three objects (slots 1 to 3, each a body of `0x400` bytes, the header's
/// byte `+2` as given), a child of a child.
fn world(header_bytes: [u8; 3]) -> Writes {
    let mut w = Writes::new();
    put(&mut w, points::OBJECTS.base, ARRAY);
    put(&mut w, ARRAY + DATA, DATA_PTR);
    for slot in 1..=3u32 {
        let header = DATA_PTR + 12 * slot;
        put8(&mut w, header + 2, header_bytes[slot as usize - 1]);
        put(&mut w, header + 8, body(slot));
        for link in [0x0c, 0x10, 0x14] {
            put(&mut w, body(slot) + link, u32::MAX);
        }
    }
    put(&mut w, body(1) + 0x14, PARENT);
    put(&mut w, body(2) + 0x14, ROOT);
    w
}

fn regs(eax: u32, ecx: u32) -> Regs {
    Regs { eax, ecx, edx: 0x5678, ebx: 9, ebp: 10, esi: 11, edi: 12, ..Default::default() }
}

fn attachment_fn(cx: Cx) -> EntryFuture {
    Box::pin(attachment(cx))
}

fn attachment_set_fn(cx: Cx) -> EntryFuture {
    Box::pin(attachment_set(cx))
}

fn raise_state_fn(cx: Cx) -> EntryFuture {
    Box::pin(raise_state(cx))
}

fn perpendicular_fn(cx: Cx) -> EntryFuture {
    Box::pin(perpendicular(cx))
}

fn root_flag_fn(cx: Cx) -> EntryFuture {
    Box::pin(root_flag(cx))
}

fn attachment_world(index: u32, size: u16, offset: u16, kind: u8) -> Writes {
    let mut w = world([0; 3]);
    let b = body(1);
    put(&mut w, b + leaves::body::SLOT, index);
    put16(&mut w, b + leaves::body::SIZE, size);
    put16(&mut w, b + leaves::body::OFFSET, offset);
    for i in 0..4u32 {
        put8(&mut w, b + TABLE + i * 8, if i == 1 { kind } else { 0 });
        put(&mut w, b + TABLE + i * 8 + 4, 0x70 + i);
    }
    w
}

#[test]
fn the_typed_attachment_matches_the_lifted_one() {
    for index in [0u32, 1, 3, 4, u32::MAX, u32::MAX - 1, 0x8000_0000] {
        for size in [0u16, 8, 16, 32, 0xfff8, 0x8000] {
            for kind in [0u8, 3] {
                let w = attachment_world(index, size, TABLE as u16, kind);
                let case = Case { point: points::PROJECTILE_ATTACHMENT.base, writes: &w, regs: regs(OBJECT, 3), stack: &[], stubs: &[], watch: &[(body(1), 0x400)] };
                if !check(&format!("fd410 index {index:#x} size {size:#x} kind {kind}"), &case, &attachment_fn) {
                    return;
                }
            }
        }
    }
}

#[test]
fn the_typed_attachment_set_matches_the_lifted_one() {
    for index in [0u32, 1, 3, 4, u32::MAX, 0x8000_0000] {
        for size in [0u16, 16, 32, 0xfff8] {
            // An offset that puts the table over the slot itself.
            for offset in [TABLE as u16, 0x14c - 8, 0u16] {
                let w = attachment_world(index, size, offset, 3);
                let case = Case { point: points::PROJECTILE_ATTACHMENT_SET.base, writes: &w, regs: regs(OBJECT, 3), stack: &[0x99], stubs: &[], watch: &[(body(1), 0x400)] };
                if !check(&format!("fd460 index {index:#x} size {size:#x} offset {offset:#x}"), &case, &attachment_set_fn) {
                    return;
                }
            }
        }
    }
}

#[test]
fn the_typed_raise_state_matches_the_lifted_one() {
    for current in [0u16, 3, 0xfffe, 0x7fff, 0x8000] {
        for state in [0u32, 3, 4, 0xffff, 0x1_0005, 0x8000, 0x7fff] {
            let mut w = world([0; 3]);
            put16(&mut w, body(1) + leaves::body::STATE, current);
            let case = Case { point: points::PROJECTILE_RAISE_STATE.base, writes: &w, regs: regs(OBJECT, state), stack: &[], stubs: &[], watch: &[(body(1) + 0x130, 4)] };
            if !check(&format!("faa30 current {current:#x} state {state:#x}"), &case, &raise_state_fn) {
                return;
            }
        }
    }
}

#[test]
fn the_typed_perpendicular_matches_the_lifted_one() {
    let values = [0.0f32, -0.0, 1.0, -2.0, 0.5, 3.0, f32::NAN, f32::INFINITY, -f32::INFINITY, 1e-30, f32::from_bits(0x7fc0_0001)];
    for x in values {
        for y in values {
            for z in values {
                let mut w = Writes::new();
                for (i, c) in [x, y, z].into_iter().enumerate() {
                    put(&mut w, VEC_IN + 4 * i as u32, c.to_bits());
                    put(&mut w, VEC_OUT + 4 * i as u32, 0xa5a5_a5a5);
                }
                let case = Case { point: points::VECTOR_PERPENDICULAR.base, writes: &w, regs: regs(VEC_OUT, VEC_IN), stack: &[], stubs: &[], watch: &[(VEC_OUT, 12), (VEC_IN, 12)] };
                if !check(&format!("11d000 ({x}, {y}, {z})"), &case, &perpendicular_fn) {
                    return;
                }
            }
        }
    }
}

#[test]
fn the_typed_root_flag_matches_the_lifted_one() {
    for bytes in [[0u8, 0, 0], [0x40, 0, 0], [0, 0x40, 0], [0, 0, 0x40], [0xbf, 0xbf, 0xbf], [0xff, 0xff, 0xff]] {
        for object in [OBJECT, PARENT, ROOT] {
            let w = world(bytes);
            let case = Case { point: points::OBJECT_ROOT_FLAG.base, writes: &w, regs: regs(object, 3), stack: &[], stubs: &[], watch: &[(DATA_PTR, 0x40)] };
            if !check(&format!("b9d20 {bytes:?} object {object:#x}"), &case, &root_flag_fn) {
                return;
            }
        }
    }
}

const EFFECTS_PTR: u32 = 0x0062_9000;
const EFFECT_DATA: u32 = 0x0062_9100;

fn attachment_update_fn(cx: Cx) -> EntryFuture {
    Box::pin(attachment_update(cx))
}

#[test]
fn the_typed_attachment_update_matches_the_lifted_one() {
    let handle = 0xe500_0002u32;
    let at = EFFECT_DATA + 2 * 0x48;
    for flags in [0u8, 1, 2, 3, 0xff] {
        for reset in [0u32, 1, 0x100, 0xff] {
            for counted in [0u32, 1, 3, 0xffff, 0x8000, 0x1_0002] {
                for elapsed in [0.0f32, 0.25, -1.0, 1e30] {
                    let mut w = Writes::new();
                    put(&mut w, 0x004e_a944, EFFECTS_PTR);
                    put(&mut w, EFFECTS_PTR + 0x44, EFFECT_DATA);
                    put8(&mut w, at + 2, flags);
                    put(&mut w, at + 8, 5);
                    put(&mut w, at + 0x2c, 1.5f32.to_bits());
                    let stubs = [Stub::new(super::COUNT, 1, 4, counted), Stub::new(super::RUN, 2, 8, 0)];
                    let case = Case {
                        point: points::ATTACHMENT_UPDATE.base,
                        writes: &w,
                        regs: Regs { esi: handle, ..regs(0x77, 3) },
                        stack: &[reset, elapsed.to_bits()],
                        stubs: &stubs,
                        watch: &[(at, 0x48)],
                    };
                    // Retail leaves `eax` as what its last step set (the reset byte
                    // merged into the index, or the runner's answer); no caller
                    // reads it (the table says "none"), so it is not compared.
                    if !check_masked(&format!("17bbd0 flags {flags:#x} reset {reset:#x} count {counted:#x} elapsed {elapsed}"), &case, &attachment_update_fn, 0) {
                        return;
                    }
                }
            }
        }
    }
}

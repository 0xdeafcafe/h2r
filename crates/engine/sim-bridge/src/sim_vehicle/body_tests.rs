//! The vehicle update's callees `efb60`, `f6bd0`, `b77d0` and `ef870`
//! ([`sim_objects::vehicle_leaves`]) against the lifted originals on one
//! memory (`crate::lifted_diff`). Needs the base XBE (`H2_XBE`); without it
//! the cases pass untested.
//!
//! Every case writes the memory both sides read; the callees of each are
//! stubs, and the callout log (registers and stack arguments) is compared as
//! well as `eax` (its low byte, where retail leaves frame leftovers above it)
//! and the body.

use super::*;
use crate::lifted_diff::{Case, Stub, check_masked};
use guest_layout::entry::Regs;

const ARRAY: u32 = 0x0060_0000;
const DATA_PTR: u32 = 0x0060_0100;
const BODY: u32 = 0x0060_1000;
const TIME: u32 = 0x0060_3000;
const TAGS: u32 = 0x0060_4000;
const DEFINITION: u32 = 0x0060_4800;
const CONTACTS_AT: u32 = 0x0060_6000;
const COMPONENTS: u32 = 0x0060_9000;
const COMPONENT_DATA: u32 = 0x0060_9100;
const VEC_A: u32 = 0x0060_a000;
const VEC_B: u32 = 0x0060_a100;
const OBJECT: u32 = 0xe200_0001;
const SIZE: usize = 0x500;
const STACK: u32 = crate::lifted_diff::STACK;

fn le(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

fn f(v: f32) -> Vec<u8> {
    le(v.to_bits())
}

/// A 12-byte object header: flags, type, cluster, body size and body.
fn header(body: u32) -> Vec<u8> {
    let mut h = vec![0u8; 12];
    h[2] = 0x10;
    h[3] = 1;
    h[6..8].copy_from_slice(&(SIZE as u16).to_le_bytes());
    h[8..12].copy_from_slice(&body.to_le_bytes());
    h
}

/// The pool (slot 1 holds the vehicle), the tag table and the definition.
fn world(kind: u16) -> Vec<(u32, Vec<u8>)> {
    vec![
        (points::OBJECTS.base, le(ARRAY)),
        (ARRAY + DATA, le(DATA_PTR)),
        (DATA_PTR + 12, header(BODY)),
        (points::TAG_ENTRIES.base, le(TAGS)),
        (TAGS + (0x12 << 4) + 8, le(DEFINITION)),
        (DEFINITION + 0x1f0, kind.to_le_bytes().to_vec()),
    ]
}

/// A deterministic stream for the cases.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }
    fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.next() as usize % of.len()]
    }
}

const FLOATS: [f32; 9] = [0.0, -0.0, 0.25, -0.25, 0.5, 1.0, -3.5, 100.0, f32::NAN];

#[test]
fn the_image_addresses_are_the_points() {
    assert_eq!(points::OBJECTS.base, 0x004e_0300);
    assert_eq!(points::TAG_ENTRIES.base, 0x004e_3b44);
    assert_eq!(points::GAME_TIME.base, 0x0051_0c54);
    assert_eq!(points::PHYSICS_COMPONENTS.base, 0x0051_e9b8);
}

fn inputs_entry(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let object = cx.entry().eax;
        let (addr, mut body) = VehicleCalls::record(&cx, object);
        let mut host = VehicleCalls::new(cx, addr, &body);
        let live = host.vehicle_should_override_deactivation(&mut body, object).await;
        Ok(Ret::new(u32::from(live), 0))
    })
}

#[test]
fn the_live_inputs_match_the_lifted_efb60() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for n in 0..300 {
        let flags = rng.next() & 0x2f;
        let mut body = vec![0u8; SIZE];
        body[..4].copy_from_slice(&0xe000_0012u32.to_le_bytes());
        for at in [0x354usize, 0x35c, 0x25c, 0x260, 0x358] {
            // Mostly zero, so the later tests are reached.
            let v = if rng.next() % 3 == 0 { rng.pick(&FLOATS) } else { 0.0 };
            body[at..at + 4].copy_from_slice(&v.to_bits().to_le_bytes());
        }
        body[0x38b] = rng.pick(&[0xff, 0xff, 0x00, 0x7f]);
        let mut writes = world(0);
        writes.push((DEFINITION + 0x1ec, le(flags)));
        writes.push((BODY, body));
        let case = Case {
            point: 0x000e_fb60,
            writes: &writes,
            regs: Regs { eax: OBJECT, ecx: 0x1111, edx: 0x2222, ..Default::default() },
            stack: &[],
            stubs: &[],
            watch: &[(BODY, SIZE as u32)],
        };
        check_masked(&format!("efb60 case {n} flags {flags:#x}"), &case, &inputs_entry, u32::MAX);
    }
}

fn counters_entry(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let object = cx.entry().eax;
        let contacts = cx.arg(0)?;
        let (addr, mut body) = VehicleCalls::record(&cx, object);
        let mut host = VehicleCalls::new(cx, addr, &body);
        host.scratch.base = contacts - CONTACTS;
        host.compute_airborne_ticks(&mut body, object).await;
        host.flush(&body);
        Ok(Ret::new(0, 4))
    })
}

#[test]
fn the_contact_counters_match_the_lifted_f6bd0() {
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    for n in 0..400 {
        let kind = rng.pick(&[5u16, 5, 2, 0]);
        let counts = (rng.pick(&[0i32, 1, 3, -1]), rng.pick(&[0i32, 1, 4, -2]));
        let mut body = vec![0u8; SIZE];
        body[..4].copy_from_slice(&0xe000_0012u32.to_le_bytes());
        let component = rng.pick(&[u32::MAX, 0xe300_0003, 0xe300_0004]);
        body[0xb4..0xb8].copy_from_slice(&component.to_le_bytes());
        body[0x34c] = rng.pick(&[0, 7, 0xfe, 0xff]);
        body[0x34f] = rng.pick(&[0, 9, 0xff]);
        body[0x34b] = rng.pick(&[0, 3, 0xff]);
        body[0x84..0x88].copy_from_slice(&rng.pick(&[0.25f32, 0.5, 1.0, f32::NAN, -1.0]).to_bits().to_le_bytes());
        let mut contacts = vec![0u8; 0x1800];
        for i in 0..4 {
            contacts[0x110 + 0xa8 * i] = rng.pick(&[0, 0, 0, 1]);
            contacts[0xb90 + 0xd8 * i] = rng.pick(&[0, 0, 0, 2]);
        }
        let mut data = vec![0u8; 0x400];
        for index in [3usize, 4] {
            data[index * 0xa0 + 0x8c] = rng.pick(&[0, 1]);
        }
        let mut writes = world(kind);
        writes.push((DEFINITION + 0x2e8, le(counts.0 as u32)));
        writes.push((DEFINITION + 0x2f0, le(counts.1 as u32)));
        writes.push((K_CONTACT_LIMIT, f(0.5)));
        writes.push((points::PHYSICS_COMPONENTS.base, le(COMPONENTS)));
        writes.push((COMPONENTS + 0x44, le(COMPONENT_DATA)));
        writes.push((COMPONENT_DATA, data));
        writes.push((CONTACTS_AT, contacts));
        writes.push((BODY, body));
        let case = Case {
            point: 0x000f_6bd0,
            writes: &writes,
            regs: Regs { eax: OBJECT, ecx: 0x1111, edx: 0x2222, ..Default::default() },
            stack: &[CONTACTS_AT],
            stubs: &[],
            watch: &[(BODY, SIZE as u32)],
        };
        check_masked(&format!("f6bd0 case {n} type {kind} counts {counts:?}"), &case, &counters_entry, 0);
    }
}

/// `b77d0 (object: esi, second: eax; first: stack 0)`: the vectors are read
/// from where the pointers say.
fn impulse_entry(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let (object, second) = (cx.entry().esi, cx.entry().eax);
        let first = cx.arg(0)?;
        let (addr, mut body) = VehicleCalls::record(&cx, object);
        let mut host = VehicleCalls::new(cx, addr, &body);
        let place = |host: &VehicleCalls, at: u32| (at != 0).then(|| VecRef { addr: at, v: host.vector_at(at) });
        let (first, second) = (place(&host, first), place(&host, second));
        let threshold = host.f32_at(K_WAKE);
        vehicle_leaves::impulse(&mut host, &mut body, object, first, second, threshold).await;
        host.flush(&body);
        Ok(Ret::new(0, 4))
    })
}

const STUBS_IMPULSE: [Stub; 5] = [
    Stub::new(0x000b_7740, 1, 4, 0),
    Stub::new(0x001c_4b00, 2, 8, 0),
    Stub { edx_low: true, ..Stub::new(0x000b_9b90, 1, 4, 0) },
    Stub::new(0x000b_7360, 0, 0, 0),
    Stub::new(0x000b_ba20, 0, 0, 0),
];

fn vector_bytes(v: [f32; 3]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_bits().to_le_bytes()).collect()
}

#[test]
fn the_impulse_matches_the_lifted_b77d0() {
    let mut rng = Rng(0x1234_5678_9abc_def1);
    for n in 0..300 {
        let mut writes = world(0);
        writes.push((BODY, vec![0u8; SIZE]));
        writes.push((K_WAKE, f(0.25)));
        let vector = |rng: &mut Rng| [rng.pick(&FLOATS), rng.pick(&FLOATS), rng.pick(&FLOATS)];
        let (a, b) = (vector(&mut rng), vector(&mut rng));
        writes.push((VEC_A, vector_bytes(a)));
        writes.push((VEC_B, vector_bytes(b)));
        let first = rng.pick(&[0, VEC_A, VEC_A]);
        let second = rng.pick(&[0, VEC_B, VEC_B]);
        let case = Case {
            point: 0x000b_77d0,
            writes: &writes,
            regs: Regs { eax: second, esi: OBJECT, ecx: 0x1111, edx: 0x2222, ..Default::default() },
            stack: &[first],
            stubs: &STUBS_IMPULSE,
            watch: &[(VEC_A, 12), (VEC_B, 12)],
        };
        check_masked(&format!("b77d0 case {n} {a:?} {b:?}"), &case, &impulse_entry, 0);
    }
}

/// `ef870 (object: eax) -> al`, the typed host's slots placed where the
/// retail frame had its vectors: the first at `esp - 0x24`, the second 0x18
/// above it.
fn tick_entry(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let object = cx.entry().eax;
        let (addr, mut body) = VehicleCalls::record(&cx, object);
        let mut host = VehicleCalls::new(cx, addr, &body);
        host.scratch.base = STACK - 0x44;
        let live = host.vehicle_update_flipping(&mut body, object).await;
        host.flush(&body);
        Ok(Ret::new(u32::from(live), 0))
    })
}

const STUBS_TICK: [Stub; 6] = [
    Stub::new(0x000b_a1d0, 1, 4, 0),
    Stub::new(0x000b_7740, 1, 4, 0),
    Stub::new(0x001c_4b00, 2, 8, 0),
    Stub { edx_low: true, ..Stub::new(0x000b_9b90, 1, 4, 0) },
    Stub::new(0x000b_7360, 0, 0, 0),
    Stub::new(0x000b_ba20, 0, 0, 0),
];

#[test]
fn the_scripted_impulse_matches_the_lifted_ef870() {
    let mut rng = Rng(0x0dd_ba11_f00d_cafe);
    let reals = [0.0f32, 0.25, -0.25, 0.5, 1.0, -2.0, 3.0, 40.0];
    for n in 0..500 {
        let kind = rng.pick(&[0u16, 0, 1, 2]);
        let mode = rng.pick(&[0u8, 1, 2, 3, 4, 5]);
        let mut body = vec![0u8; SIZE];
        body[..4].copy_from_slice(&0xe000_0012u32.to_le_bytes());
        body[0x348] = rng.pick(&[0x40, 0x40, 0x40, 0x00, 0xff]);
        body[0x34d] = mode;
        body[0x34e] = rng.pick(&[0, 1, 2, 5, 200]);
        for at in [0x70usize, 0x74, 0x78, 0x7c, 0x80, 0x84] {
            let v = rng.pick(&reals);
            body[at..at + 4].copy_from_slice(&v.to_bits().to_le_bytes());
        }
        let mut writes = world(kind);
        writes.push((DEFINITION + 0x23c, f(rng.pick(&[-1.0f32, 0.0, 0.5, f32::NAN]))));
        writes.push((DEFINITION + 0x240, f(rng.pick(&[0.5f32, 2.0, 100.0, f32::NAN]))));
        writes.push((points::GAME_TIME.base, le(TIME)));
        writes.push((TIME + 2, rng.pick(&[0i16, 30, 60, -5]).to_le_bytes().to_vec()));
        writes.push((TIME + 4, f(rng.pick(&[0.0333f32, 0.5, 1.0, 0.0]))));
        writes.push((K_LIMIT_SCALE, f(rng.pick(&[0.25f32, 0.5, 1.5, 2.5]))));
        writes.push((K_HEIGHT, f(rng.pick(&[1.0f32, 3.0, 50.0]))));
        writes.push((K_RATIO, f(rng.pick(&[0.5f32, 1.0, 4.0]))));
        writes.push((K_WAKE, f(0.25)));
        writes.push((K_SPIN, rng.pick(&[1.5f64, 0.75, -2.0]).to_bits().to_le_bytes().to_vec()));
        writes.push((K_SLIDE, rng.pick(&[0.5f64, 3.25]).to_bits().to_le_bytes().to_vec()));
        // The root velocity ba1d0 leaves in the first slot.
        let v = [rng.pick(&reals), rng.pick(&reals), rng.pick(&reals)];
        writes.push((STACK - 0x24, vector_bytes(v)));
        writes.push((BODY, body));
        let case = Case {
            point: 0x000e_f870,
            writes: &writes,
            regs: Regs { eax: OBJECT, ecx: 0x1111, edx: 0x2222, ..Default::default() },
            stack: &[],
            stubs: &STUBS_TICK,
            watch: &[(BODY, SIZE as u32), (STACK - 0x24, 12), (STACK - 0xc, 12)],
        };
        check_masked(&format!("ef870 case {n} type {kind} mode {mode}"), &case, &tick_entry, 0xff);
    }
}

fn marks_entry(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let object = cx.entry().eax;
        let (addr, mut body) = VehicleCalls::record(&cx, object);
        let mut host = VehicleCalls::new(cx, addr, &body);
        host.object_reset_interpolation(&mut body, object).await;
        host.flush(&body);
        Ok(Ret::new(0, 0))
    })
}

#[test]
fn the_marks_match_the_lifted_ba3d0() {
    for (n, offset) in [0x100i16, 0x200, 0x0f0].into_iter().enumerate() {
        let mut body = vec![0x5au8; SIZE];
        body[..4].copy_from_slice(&0xe000_0012u32.to_le_bytes());
        body[0x12a..0x12c].copy_from_slice(&offset.to_le_bytes());
        let mut writes = world(0);
        writes.push((BODY, body));
        let stubs = [Stub::new(0x000b_7360, 0, 0, 0)];
        let case = Case {
            point: 0x000b_a3d0,
            writes: &writes,
            regs: Regs { eax: OBJECT, ecx: 0x1111, edx: 0x2222, ..Default::default() },
            stack: &[],
            stubs: &stubs,
            watch: &[(BODY, SIZE as u32)],
        };
        check_masked(&format!("ba3d0 case {n}"), &case, &marks_entry, u32::MAX);
    }
}

const CELL_AT: u32 = 0x0060_b000;
const PTR_A: u32 = 0x0060_b100;
const PTR_B: u32 = 0x0060_b200;
const PTR_C: u32 = 0x0060_b300;

/// `ef4f0 (object: stack 0, cell: stack 1)`; `ret 8`.
fn attach_entry(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let object = cx.arg(0)?;
        let cell_at = cx.arg(1)?;
        let (addr, mut body) = VehicleCalls::record(&cx, object);
        let mut host = VehicleCalls::new(cx, addr, &body);
        host.scratch.base = cell_at - CELL;
        let mut cell = host.f32_at(cell_at);
        host.attach(&mut body, object, &mut cell).await;
        host.flush(&body);
        Ok(Ret::new(0, 8))
    })
}

#[test]
fn the_attach_matches_the_lifted_ef4f0() {
    let mut rng = Rng(0x7e57_ab1e_5eed_0001);
    let reals = [0.0f32, 0.5, -0.5, 1.0, -1.0, 5.0, f32::NAN];
    for n in 0..600 {
        let kind = rng.pick(&[5u16, 5, 2]);
        // Style 2's `ef070` is a typed kernel, with its own differential.
        let style = rng.pick(&[0u16, 1]);
        let mut body = vec![0u8; SIZE];
        body[..4].copy_from_slice(&0xe000_0012u32.to_le_bytes());
        let b148 = rng.pick(&[0u32, 2, 0x800, 0x802]);
        body[0x148..0x14c].copy_from_slice(&b148.to_le_bytes());
        for at in [0x1b0usize, 0x334, 0x338, 0x354, 0x358, 0x3dc, 0x3e0, 0x3e4, 0x3e8, 0x3ec] {
            body[at..at + 4].copy_from_slice(&rng.pick(&reals).to_bits().to_le_bytes());
        }
        body[0x348] = rng.next() as u8;
        body[0x350] = rng.pick(&[0u8, 1, 2, 3, 4]);
        body[0x351] = rng.pick(&[0u8, 2, 30, 255]);
        body[0x116..0x118].copy_from_slice(&0x418i16.to_le_bytes());
        for n in 0..3 {
            let at = 0x440 + 4 * n;
            body[at..at + 4].copy_from_slice(&rng.pick(&reals).to_bits().to_le_bytes());
        }
        let mut writes = world(kind);
        writes.push((DEFINITION + 0x1f2, style.to_le_bytes().to_vec()));
        writes.push((DEFINITION + 0x1ec, le(rng.pick(&[0u32, 0x10, 0x2_0000, 0x2_0010]))));
        writes.push((DEFINITION + 0xbc, le(rng.pick(&[0u32, 0x1000_0000]))));
        for at in [0x22cu32, 0x230, 0x1f4, 0x1f8] {
            writes.push((DEFINITION + at, f(rng.pick(&reals))));
        }
        writes.push((points::GAME_TIME.base, le(TIME)));
        writes.push((TIME + 4, f(rng.pick(&[0.0333f32, 1.0]))));
        writes.push((K_ATTACH_LIMIT, f(rng.pick(&[0.5f32, 2.0]))));
        for (global, ptr) in [(G_VECTOR_A, PTR_A), (G_VECTOR_B, PTR_B), (G_VECTOR_C, PTR_C)] {
            writes.push((global, le(ptr)));
            writes.push((ptr, vector_bytes([rng.pick(&reals), rng.pick(&reals), rng.pick(&reals)])));
        }
        writes.push((CELL_AT, f(7.0)));
        // What `eec90`, `2053c0` and `d1210` read besides the body.
        let plain = [0.0f32, 0.25, -0.5, 1.0, -1.0, 5.0];
        for at in [0x1d4u32, 0x1d8, 0x1dc, 0x1e0, 0x1fc, 0x200, 0x204, 0x208, 0x210, 0x234, 0x238] {
            writes.push((DEFINITION + at, f(rng.pick(&reals))));
        }
        for at in [0x250u32, 0x254] {
            writes.push((DEFINITION + at, f(rng.pick(&[0.0f32, 0.5, 2.0, -1.0, 1.5]))));
        }
        for (at, v) in [(K_ONE, 1.0f32), (0x0045_dbcc, -1.0), (0x0045_dc54, 0.5), (0x0045_df50, -1.5), (0x0045_dddc, 1.5)] {
            writes.push((at, f(v)));
        }
        for (at, v) in [(0x0045_dcc0u32, 1.0f64), (0x0045_e0a0, rng.pick(&[0.5f64, 2.0, 57.29]))] {
            writes.push((at, v.to_bits().to_le_bytes().to_vec()));
        }
        for at in [0x70u32, 0x74, 0x78, 0x7c, 0x80, 0x84, 0x150, 0x154, 0x158] {
            let at = at as usize;
            body[at..at + 4].copy_from_slice(&rng.pick(&plain).to_bits().to_le_bytes());
        }
        for at in [0x1b4usize, 0x35c] {
            body[at..at + 4].copy_from_slice(&rng.pick(&reals).to_bits().to_le_bytes());
        }
        body[0x38b] = rng.pick(&[0u8, 1, 0xff]);
        writes.push((K_TRICK_SHORT, f(rng.pick(&[0.5f32, 4.0, 40.0]))));
        writes.push((K_TRICK_LONG, f(rng.pick(&[1.0f32, 8.0, 80.0]))));
        writes.push((BODY, body));
        // The lifted `eec90`, `2053c0`, `2054b0`, `d1210` and `f42f0` run:
        // the typed ones are kernels. The CRT's `pow` is the one callee.
        let pow = rng.pick(&[0.0f64, 0.5, 1.0, 2.5, -1.0, 1e-3, 40.0]);
        let stubs = [Stub { st0: Some(sim_objects::x80::f80_from_f64(pow)), ..Stub::new(0x0037_2d48, 0, 0, 0) }];
        let case = Case {
            point: 0x000e_f4f0,
            writes: &writes,
            regs: Regs { ecx: 0x1111, edx: 0x2222, ..Default::default() },
            stack: &[OBJECT, CELL_AT],
            stubs: &stubs,
            watch: &[(BODY, SIZE as u32), (CELL_AT, 4)],
        };
        check_masked(&format!("ef4f0 case {n} type {kind} style {style}"), &case, &attach_entry, 0);
    }
}

const MOVER_RECORD: u32 = 0x0060_c000;
const MOVER_ELEMENT: u32 = 0x0060_c200;
const MOVER_OUT: u32 = 0x0060_d000;

/// `205510 (out: ecx, record: edx) -> al`, the out block placed where the
/// caller says.
fn mover_entry(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let (out, record) = (cx.entry().ecx, cx.entry().edx);
        let (addr, mut body) = VehicleCalls::record(&cx, OBJECT);
        let mut host = VehicleCalls::new(cx, addr, &body);
        host.scratch.base = out - VECTOR;
        let mut vector = [0.0f32; 3];
        let moved = host.mover(&mut body, 0, record, &mut vector).await;
        Ok(Ret::new(u32::from(moved), 0))
    })
}

#[test]
fn the_early_mover_matches_the_lifted_205510() {
    let mut rng = Rng(0x0e41_1e57_0005_5510);
    for n in 0..300 {
        let count = rng.pick(&[0u32, 1, 3]);
        let flags = rng.pick(&[0u8, 1, 2, 3]);
        let mut writes = world(0);
        writes.push((BODY, vec![0u8; SIZE]));
        writes.push((MOVER_RECORD + 0x4c, le(count)));
        writes.push((MOVER_RECORD + 0x50, le(MOVER_ELEMENT)));
        let mut element = vec![0u8; 0x60];
        element[0x3c] = flags;
        for at in (0x48..0x60).step_by(4) {
            element[at..at + 4].copy_from_slice(&rng.next().to_le_bytes());
        }
        writes.push((MOVER_ELEMENT, element));
        let case = Case {
            point: 0x0020_5510,
            writes: &writes,
            regs: Regs { ecx: MOVER_OUT, edx: MOVER_RECORD, esi: 0x3333, ..Default::default() },
            stack: &[],
            stubs: &[],
            watch: &[(MOVER_OUT, 0x18)],
        };
        check_masked(&format!("205510 case {n} count {count} flags {flags}"), &case, &mover_entry, 0xff);
    }
}

const STEER_DIR: u32 = 0x0060_e000;

/// `ef070 (object: eax)`: the steering follow.
fn steer_entry(cx: Cx) -> EntryFuture {
    Box::pin(async move {
        let object = cx.entry().eax;
        let (addr, mut body) = VehicleCalls::record(&cx, object);
        let mut host = VehicleCalls::new(cx, addr, &body);
        host.vehicle_update_control_tank(&mut body, object).await;
        host.flush(&body);
        Ok(Ret::new(0, 0))
    })
}

#[test]
// The tag's own 3.14, not pi.
#[allow(clippy::approx_constant)]
fn the_steering_matches_the_lifted_ef070() {
    let mut rng = Rng(0x00ef_0700_5eed_0070);
    let reals = [0.0f32, 0.5, -0.5, 1.0, -1.0, 0.001, 3.0, -2.0, 100.0, 1e-6];
    for n in 0..600 {
        let mut body = vec![0u8; SIZE];
        body[..4].copy_from_slice(&0xe000_0012u32.to_le_bytes());
        for at in [0x70usize, 0x74, 0x150, 0x154, 0x1b0, 0x1b4, 0x1b8, 0x358] {
            body[at..at + 4].copy_from_slice(&rng.pick(&reals).to_bits().to_le_bytes());
        }
        body[0x38b] = rng.next() as u8;
        body[0x349] = rng.next() as u8;
        let mut writes = world(0);
        writes.push((DEFINITION + 0x220, f(rng.pick(&reals))));
        for at in [0x22cu32, 0x230, 0x234, 0x238] {
            writes.push((DEFINITION + at, f(rng.pick(&reals))));
        }
        for (at, v) in [
            (K_ONE, 1.0f32),
            (K_WAKE, 0.01),
            (0x0045_e098, 1.0),
            (0x0045_df50, 3.14),
            (0x0045_dddc, -3.14),
            (0x0045_dfe0, -1.0),
            (0x0045_e01c, 1.0),
            (0x0045_e094, 2.0),
            (0x0045_df88, 1.0),
        ] {
            writes.push((at, f(v)));
        }
        writes.push((G_DEFAULT_DIRECTION, le(STEER_DIR)));
        writes.push((STEER_DIR, [f(0.0), f(1.0)].concat()));
        writes.push((points::GAME_TIME.base, le(TIME)));
        writes.push((TIME + 4, f(rng.pick(&[0.0333f32, 1.0]))));
        writes.push((BODY, body));
        let case = Case {
            point: 0x000e_f070,
            writes: &writes,
            regs: Regs { eax: OBJECT, ecx: 0x1111, edx: 0x2222, ..Default::default() },
            stack: &[],
            stubs: &[],
            watch: &[(BODY, SIZE as u32)],
        };
        check_masked(&format!("ef070 case {n}"), &case, &steer_entry, 0);
    }
}

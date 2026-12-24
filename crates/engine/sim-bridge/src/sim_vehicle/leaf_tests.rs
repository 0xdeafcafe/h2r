//! The vehicle update's leaf callees, ported to Rust, against the lifted
//! originals on one memory (`crate::lifted_diff`): `efc30`
//! ([`vehicle::decay_inputs`]) and `cc380` ([`vehicle::carrier_word_set`]).
//! Needs the base XBE (`H2_XBE`); without it the cases pass untested.

use super::*;
use crate::lifted_diff::{Case, check, check_masked};
use guest_layout::entry::Regs;

const ARRAY: u32 = 0x0060_0000;
const DATA_PTR: u32 = 0x0060_0100;
const BODY: u32 = 0x0060_1000;
const OTHER_BODY: u32 = 0x0060_2000;
const TIME: u32 = 0x0060_3000;
const OBJECT: u32 = 0xe200_0001;
const OTHER: u32 = 0xe200_0002;
const SIZE: usize = 0x500;

const DECAY_RATE: u32 = 0x0045_dc00;
const INPUT_FLOOR: u32 = 0x0045_dc1c;
const FLOATS: [usize; 6] = [0x378, 0x354, 0x35c, 0x358, 0x370, 0x374];

fn le(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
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

/// The pool: slot 1 holds the vehicle, slot 2 another object.
fn pool() -> Vec<(u32, Vec<u8>)> {
    vec![
        (points::OBJECTS.base, le(ARRAY)),
        (ARRAY + DATA, le(DATA_PTR)),
        (DATA_PTR + 12, header(BODY)),
        (DATA_PTR + 24, header(OTHER_BODY)),
    ]
}

async fn decay_entry(cx: Cx) -> EntryResult {
    let object = cx.entry().eax;
    let (addr, mut body) = VehicleCalls::record(&cx, object);
    let mut host = VehicleCalls::new(cx, addr, &body);
    host.gated(&mut body, object).await;
    host.flush(&body);
    // `efc30` leaves the body's address in `eax`.
    Ok(Ret::new(addr, 0))
}

async fn carrier_entry(cx: Cx) -> EntryResult {
    let object = cx.entry().eax;
    let (addr, mut body) = VehicleCalls::record(&cx, object);
    let mut host = VehicleCalls::new(cx, addr, &body);
    let set = host.unit_driven_by_ai(&mut body, object).await;
    Ok(Ret::new(u32::from(set), 0))
}

fn decay_entry_fn(cx: Cx) -> EntryFuture {
    Box::pin(decay_entry(cx))
}

fn carrier_entry_fn(cx: Cx) -> EntryFuture {
    Box::pin(carrier_entry(cx))
}

#[test]
fn the_decay_matches_the_lifted_efc30() {
    let nan = f32::from_bits(0x7fc0_0001);
    // (name, the six floats, the state byte, step, rate, floor)
    let cases: [(&str, [f32; 6], u8, f32, f32, f32); 6] = [
        ("mixed", [1.0, -2.0, 0.05, -0.05, 0.125, 0.3], 0xff, 0.5, 0.5, 0.125),
        ("all small", [0.01, -0.01, 0.0, -0.0, 0.1, -0.12], 0x20, 0.5, 0.9, 0.125),
        ("a nan", [nan, 1.0, nan, 1.0, nan, 1.0], 0, 0.25, 0.75, 0.125),
        ("a zero step", [4.0, -4.0, 8.0, -8.0, 1.0, 2.0], 0xdf, 0.0, 0.5, 0.125),
        ("a negative rate", [4.0, -4.0, 8.0, -8.0, 1.0, 2.0], 0x20, 0.5, -1.0, 0.125),
        ("the floor is zero", [0.0, -0.0, 1.0e-30, -1.0e-30, 3.0, -3.0], 0x01, 1.0, 1.0, 0.0),
    ];
    for (name, values, state, step, rate, floor) in cases {
        let mut body = vec![0u8; SIZE];
        for (at, v) in FLOATS.iter().zip(values) {
            body[*at..*at + 4].copy_from_slice(&v.to_bits().to_le_bytes());
        }
        body[0x348] = state;
        body[0x38b] = 0x11;
        // Bytes the decay must leave: a marker in two neighbours.
        body[0x34c] = 0x5a;
        body[0x37c] = 0xa5;
        let mut writes = pool();
        writes.push((BODY, body));
        writes.push((points::GAME_TIME.base, le(TIME)));
        writes.push((TIME + 4, le(step.to_bits())));
        writes.push((DECAY_RATE, le(rate.to_bits())));
        writes.push((INPUT_FLOOR, le(floor.to_bits())));
        let case = Case {
            point: 0x000e_fc30,
            writes: &writes,
            regs: Regs { eax: OBJECT, ecx: 0x1111, edx: 0x2222, ..Default::default() },
            stack: &[],
            stubs: &[],
            watch: &[(BODY, SIZE as u32)],
        };
        check(&format!("efc30 {name}"), &case, &decay_entry_fn);
    }
}

#[test]
fn the_carrier_word_matches_the_lifted_cc380() {
    // (name, own `+12c`, carrier `+248`, the carrier's `+12c`)
    let cases: [(&str, u32, u32, u32); 5] = [
        ("no carrier, own none", u32::MAX, u32::MAX, 0),
        ("no carrier, own set", 7, u32::MAX, u32::MAX),
        ("a carrier with a word", u32::MAX, OTHER, 9),
        ("a carrier with none", 7, OTHER, u32::MAX),
        ("a carrier of the vehicle itself", 3, OBJECT, 3),
    ];
    for (name, own, carrier, theirs) in cases {
        let mut body = vec![0u8; SIZE];
        body[0x12c..0x130].copy_from_slice(&own.to_le_bytes());
        body[0x248..0x24c].copy_from_slice(&carrier.to_le_bytes());
        let mut other = vec![0u8; SIZE];
        other[0x12c..0x130].copy_from_slice(&theirs.to_le_bytes());
        let mut writes = pool();
        writes.push((BODY, body));
        writes.push((OTHER_BODY, other));
        let case = Case {
            point: 0x000c_c380,
            writes: &writes,
            regs: Regs { eax: OBJECT, ecx: 0x1111, edx: 0x2222, ..Default::default() },
            stack: &[],
            stubs: &[],
            watch: &[],
        };
        check(&format!("cc380 {name}"), &case, &carrier_entry_fn);
    }
}

/// `d6660 (edx: record; stack: tag) -> eax -1`; `ret 4`: the record the
/// vehicle and item hosts write where the call was.
fn record_entry(cx: Cx) -> EntryFuture {
    Box::pin(record_body(cx))
}

async fn record_body(cx: Cx) -> EntryResult {
    let record_at = cx.entry().edx;
    let tag = cx.arg(0)?;
    let read = |at: u32| cx.read(|m| m.u32(at)).unwrap_or_else(|e| panic!("d6660: read {at:#x}: {e:?}"));
    let record = damage::initial_record(
        tag,
        read(damage::INIT_WORD_7C) as u16,
        read(damage::INIT_WORD_22) as u16,
        read(damage::INIT_ONE),
    );
    cx.write(|m| m.write(record_at, &record)).unwrap_or_else(|e| panic!("d6660: write: {e:?}"));
    Ok(Ret::new(u32::MAX, 4))
}

#[test]
fn the_damage_record_matches_the_lifted_d6660() {
    const RECORD: u32 = 0x0060_4000;
    for (tag, word_7c, word_22) in [(0xe1a2_0031u32, 0xffffu32, 0xbeefu32), (u32::MAX, 0x0102, 0), (0, 0, 0xffff)] {
        let writes = vec![
            // Garbage the init must clear.
            (RECORD, vec![0xaa; 0x90]),
            (damage::INIT_WORD_7C, le(word_7c)),
            (damage::INIT_WORD_22, le(word_22)),
            (damage::INIT_ONE, le(1.0f32.to_bits())),
        ];
        let case = Case {
            point: 0x000d_6660,
            writes: &writes,
            regs: Regs { edx: RECORD, ..Default::default() },
            stack: &[tag],
            stubs: &[],
            watch: &[(RECORD, 0x90)],
        };
        check(&format!("d6660 {tag:#x}"), &case, &record_entry);
    }
}

const TAGS: u32 = 0x0060_4000;
const DEFINITION: u32 = 0x0060_4800;

/// `f6010 (object: ecx)`: the callee the definition's type names, with the
/// stubs answering `eax` 0; the other types leave `eax` as retail's `sub`
/// and `dec` do.
async fn dispatch_entry(cx: Cx) -> EntryResult {
    let object = cx.entry().ecx;
    let (addr, mut body) = VehicleCalls::record(&cx, object);
    let mut host = VehicleCalls::new(cx, addr, &body);
    let kind = host.u16_at(host.definition_address(body.field(ObjectCore::DEFINITION).raw()) + 0x1f0) as i16;
    host.create_vehicle_specific_effects(&mut body, object).await;
    host.flush(&body);
    let eax = if kind == 3 || kind == 4 { 0 } else { i32::from(kind).wrapping_sub(4) as u32 };
    Ok(Ret::new(eax, 0))
}

fn dispatch_entry_fn(cx: Cx) -> EntryFuture {
    Box::pin(dispatch_entry(cx))
}

#[test]
fn the_contact_update_dispatch_matches_the_lifted_f6010() {
    use crate::lifted_diff::Stub;
    for kind in [0u16, 2, 3, 4, 5, 6, 0xffff] {
        let mut writes = pool();
        writes.push((BODY, {
            let mut body = vec![0u8; SIZE];
            body[..4].copy_from_slice(&0xe000_0012u32.to_le_bytes());
            body
        }));
        writes.push((points::TAG_ENTRIES.base, le(TAGS)));
        writes.push((TAGS + (0x12 << 4) + 8, le(DEFINITION)));
        writes.push((DEFINITION + 0x1f0, kind.to_le_bytes().to_vec()));
        // The contact effect updates run (`sim_objects::vehicle_effects`):
        // the definition's effect none and `f62f0`'s switch clear end each
        // before any callee, and what they leave in `eax` is not read.
        writes.push((DEFINITION + 0x2a0, le(u32::MAX)));
        writes.push((0x0051_07ee, vec![0]));
        let stubs: [Stub; 0] = [];
        let case = Case {
            point: 0x000f_6010,
            writes: &writes,
            regs: Regs { ecx: OBJECT, eax: 0x3333, edx: 0x2222, ..Default::default() },
            stack: &[],
            stubs: &stubs,
            watch: &[(BODY, SIZE as u32)],
        };
        let mask = if kind == 3 || kind == 4 { 0 } else { u32::MAX };
        check_masked(&format!("f6010 type {kind}"), &case, &dispatch_entry_fn, mask);
    }
}

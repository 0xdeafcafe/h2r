//! The type function imports' typed entries (`bcc20`, `c6b90`, `d1410`,
//! `de3b0`) against their lifted bodies on one memory
//! (`crate::lifted_diff`; needs `H2_XBE`, else each test passes without
//! running). The original runs the base import's quiet and emblem
//! helpers. Calendar cases supply only GetLocalTime. For the other
//! callouts both sides use the same seeded stubs. The two
//! must agree on the callout log (registers and stack words), `eax` (`al`
//! for `bcc20`, none for `d1410`, whose answer is `xmm0`), the bytes
//! popped, the x87 stack left balanced, and the watched memory: the value
//! and active outs, the body, and the frame bytes retail writes (`bcc20`'s
//! value slot `E-4`; the argument slots `E+4`..`E+10`). `c6b90`'s lifted
//! side runs the lifted `d1410` inside it. A case writes every word the
//! typed side reads (the image constants copied from the image), since it
//! faults on the rest.

use super::*;
use crate::lifted_diff::{Case, Rng, STACK, Stub, Writes, check_balanced, put, putf};
use guest_layout::entry::{EntryFn, Regs};
use lifted::image::Image;
use sim_objects::base_import::{callee as base_addr, names as base_names};
use sim_objects::unit_import::{addr as unit_addr, names as unit_names};

const ARRAY: u32 = 0x0060_0000;
const DATA_PTR: u32 = 0x0060_0100;
const BODY: u32 = 0x0060_1000;
const BODY_SIZE: usize = 0x400;
const TAGS: u32 = 0x0060_2000;
const DEF: u32 = 0x0060_2800;
const DEF_SIZE: usize = 0x300;
const MODEL: u32 = 0x0060_2c00;
const WORLD_AT: u32 = 0x0060_3000;
const GAME_AT: u32 = 0x0060_3100;
const FACING_AT: u32 = 0x0060_3200;
const MARKER_AT: u32 = 0x0060_3300;
const VALUE: u32 = 0x0060_3400;
const ACTIVE: u32 = 0x0060_3408;
/// The object: slot 1.
const OBJECT: u32 = 0xe200_0001;
const TAG: u32 = 0x1234_0007;
const MODEL_TAG: u32 = 0x1234_0009;
const NONE: u32 = u32::MAX;

/// The unit's animation record, at a body offset its `+12a` word names.
const RECORD_OFF: u16 = 0x300;

/// The image constants the kernels read.
const CONSTANTS: [u32; 7] = [
    0x0045_dbc0, // one
    0x0045_dbd8, // zero
    0x0045_dbb4, // the byte scale
    0x0045_dbe8, // the facing limit
    0x0045_e0b4, // the facing scale
    0x0045_dbbc, // the facing offset
    0x0045_dc50, // the random scale
];

fn image_word(at: u32) -> Option<u32> {
    Image::get()?.ram.read_u32(at)
}

fn set32(b: &mut [u8], off: u32, v: u32) {
    b[off as usize..off as usize + 4].copy_from_slice(&v.to_le_bytes());
}

fn set16(b: &mut [u8], off: u32, v: u16) {
    b[off as usize..off as usize + 2].copy_from_slice(&v.to_le_bytes());
}

fn setf(b: &mut [u8], off: u32, v: f32) {
    set32(b, off, v.to_bits());
}

/// The object table, the tag table and the outs around `body` and `def`,
/// with the image's constants. `None` without the image.
fn world(body: Vec<u8>, def: Vec<u8>) -> Option<Writes> {
    let mut w: Writes = Vec::new();
    put(&mut w, points::OBJECTS.base, ARRAY);
    put(&mut w, ARRAY + 0x44, DATA_PTR);
    put(&mut w, DATA_PTR + 12 + 8, BODY);
    w.push((BODY, body));
    put(&mut w, points::TAG_ENTRIES.base, TAGS);
    put(&mut w, TAGS + (TAG & 0xffff) * 16 + 8, DEF);
    w.push((DEF, def));
    put(&mut w, VALUE, 0xdead_beef);
    put(&mut w, ACTIVE, 0x5a5a_5a5a);
    for at in CONSTANTS {
        put(&mut w, at, image_word(at)?);
    }
    Some(w)
}

/// The value and active outs, the body, and the argument slots.
const WATCH: &[(u32, u32)] = &[(VALUE, 4), (ACTIVE, 4), (BODY, BODY_SIZE as u32), (STACK + 4, 16)];
/// `bcc20` also writes its value slot below the entry `ESP`.
const BASE_WATCH: &[(u32, u32)] = &[(VALUE, 4), (ACTIVE, 4), (BODY, BODY_SIZE as u32), (STACK + 4, 16), (STACK - 4, 4)];

fn e_base(cx: Cx) -> EntryFuture {
    Box::pin(base_entry(cx))
}
fn e_unit(cx: Cx) -> EntryFuture {
    Box::pin(unit_entry(cx))
}
fn e_animation(cx: Cx) -> EntryFuture {
    Box::pin(animation_entry(cx))
}
fn e_biped(cx: Cx) -> EntryFuture {
    Box::pin(biped_entry(cx))
}

/// A float a case reads: zeros of both signs, small and large of both
/// signs, and around one.
fn float(r: &mut Rng) -> f32 {
    match r.next() % 6 {
        0 => [0.0f32, -0.0, 1.0, 0.5, 2.0, -1.0, 1.0e-3, 30.0][(r.next() % 8) as usize],
        _ => r.float(),
    }
}

// `bcc20`.

/// Every name `bcc20` answers, and names beside its ranges and others it
/// does not.
fn base_names_all() -> Vec<u32> {
    use base_names::*;
    let mut v = vec![
        ONE, ZERO, FLAG, FACING, VARIANT, ALL_QUIET, ONE_B, BODY_EC, COMPONENT, BODY_F0, RANDOM, SHIELD, ONE_C,
        BODY_F8, C18E0, BODY_F4, F0_LESS_ONE, COMPONENT_C, WORLD_70, WORLD_74, WORLD_78, WORLD_7C,
    ];
    v.extend(COMPONENT_B);
    v.extend(COMPONENT_D);
    // Unknown: either side of each range, between names, zero, negative.
    v.extend([0x1700_05f9, 0x1700_05fc, 0x1d00_05fc, 0x1d00_05ff, 0x1a00_0719, 0x1a00_071e, 0x0c00_06b9, 0x0a00_06b8, 0, 0x8000_0000, 0x7fff_ffff]);
    v
}

fn base_world(r: &mut Rng, seed: u32) -> Option<Writes> {
    let mut b = vec![0u8; BODY_SIZE];
    set32(&mut b, 0, TAG);
    b[0xaa] = r.pick(&[0, 1, 2, 3, 32, 33]) as u8;
    b[0xb1] = r.pick(&[0xff, 0x80, 0x7f, 0, 1, 2, 5, 0xfe]) as u8;
    b[0x10a] = r.next() as u8;
    b[0x24] = r.next() as u8;
    b[0x25] = r.next() as u8;
    b[0x26] = seed as u8;
    for off in [0xec, 0xf0, 0xf4, 0xf8] {
        setf(&mut b, off, float(r));
    }
    set32(&mut b, 0x13c, r.pick(&[NONE, 0x0003_0002, NONE]));
    let mut def = vec![0u8; DEF_SIZE];
    set32(&mut def, 0x38, MODEL_TAG);
    let mut w = world(b, def)?;
    put(&mut w, TAGS + (MODEL_TAG & 0xffff) * 16 + 8, MODEL);
    put(&mut w, MODEL + 0x50, r.pick(&[0, NONE, 1, 3, 4, 200, 0x8000_0000]));
    use base_import::global::{
        EMBLEM_BACKGROUND, EMBLEM_CLEAR, EMBLEM_FOREGROUND, QUIET_OFFSET, QUIET_SCALE, QUIET_THRESHOLD, WORLD,
    };
    for at in [QUIET_THRESHOLD, QUIET_OFFSET, QUIET_SCALE, EMBLEM_FOREGROUND, EMBLEM_BACKGROUND, EMBLEM_CLEAR] {
        put(&mut w, at, image_word(at)?);
    }
    put(&mut w, WORLD, WORLD_AT);
    let time = WORLD_AT + 0x80;
    put(&mut w, sim_objects::damage::guest::TICK_RECORD, time);
    let (start, now) = match seed {
        0 => (0, 100),
        1 => (5, 5),
        2 => (6, 5),
        3 => (i32::MIN, i32::MAX),
        _ => (-1, 0),
    };
    put(&mut w, WORLD_AT + 0x14, start as u32);
    put(&mut w, time + 8, now as u32);
    let threshold = image_word(QUIET_THRESHOLD)?;
    let dt = match seed {
        4 => threshold - 1,
        5 => threshold,
        6 => threshold + 1,
        7 => image_word(QUIET_OFFSET)?,
        8 => 1.0f32.to_bits(),
        9 => 1.0f32.to_bits() + 1,
        10 => f32::NAN.to_bits(),
        _ => float(r).to_bits(),
    };
    put(&mut w, time + 4, dt);
    for k in 0..4 {
        putf(&mut w, WORLD_AT + 0x70 + 4 * k, float(r));
    }
    put(&mut w, base_import::global::GAME, GAME_AT);
    put(&mut w, GAME_AT + 8, r.pick(&[1, 2, 2, 3]));
    put(&mut w, base_import::global::FACING_BASE, FACING_AT);
    put(&mut w, FACING_AT + 0x10, seed % 3);
    put(&mut w, FACING_AT + 0x1c, r.next());
    for k in 1..4 {
        putf(&mut w, MARKER_AT + 4 * k, float(r));
    }
    Some(w)
}

fn base_stubs(r: &mut Rng) -> Vec<Stub> {
    use base_addr::*;
    vec![
        Stub::new(MARKER, 1, 4, MARKER_AT),
        Stub { xmm0: float(r).to_bits(), ..Stub::new(ANGLE, 1, 4, 0x1111) },
        Stub { xmm0: float(r).to_bits(), ..Stub::new(C18E0, 0, 0, 0x7777) },
        Stub { xmm0: float(r).to_bits(), ..Stub::new(SHIELD_QUERY, 1, 4, 0x8888) },
    ]
}

#[test]
fn the_typed_base_import_matches_bcc20() {
    for (i, name) in base_names_all().into_iter().enumerate() {
        for seed in 0..24u32 {
            let mut r = Rng::new(seed * 131 + i as u32);
            let Some(mut w) = base_world(&mut r, seed) else { return };
            let emblem = name == base_names::COMPONENT || name == base_names::COMPONENT_C
                || base_names::COMPONENT_B.contains(&name) || base_names::COMPONENT_D.contains(&name);
            let object = if emblem && seed == 23 {
                // The parent looks up the slot before the helper checks NONE.
                put(&mut w, DATA_PTR + 12 * 0xffff + 8, BODY);
                NONE
            } else {
                OBJECT
            };
            if emblem && seed == 6 {
                put(&mut w, base_import::global::FACING_BASE, 0);
            }
            let stubs = base_stubs(&mut r);
            let stack = [object, name, VALUE, ACTIVE];
            let regs = Regs { ecx: 0x0bad_0ecc, ebx: 0x0bad_0ebb, esi: 0x0bad_0e51, ..Default::default() };
            let case = Case { point: points::BASE_OBJECT_IMPORT.base, writes: &w, regs, stack: &stack, stubs: &stubs, watch: BASE_WATCH };
            if !check_balanced(&format!("bcc20 name {name:#x} seed {seed}"), &case, &e_base as &EntryFn, 0xff) {
                return;
            }
        }
    }
}

/// Run through the original date conversion, event dispatch and clock
/// imports. GetLocalTime is the only external service supplied here.
#[test]
fn calendar_imports_match_the_original_image() {
    use guest_layout::entry::{Mem, Step, poll};
    use guest_layout::memory::GuestMemory;
    use guest_layout::testing::FakeGuest;
    use ir::interp::Cpu;
    use lifted::code::{Code, step};
    use runtime::exec::HARNESS_EXIT;
    use std::sync::Mutex;
    use base_import::global::{HOUR_SCALE, MINUTE_SCALE, QUARTER, THREE_QUARTERS};
    use base_names::{HOLIDAY, TIME_HOURS, TIME_MINUTES, TIME_SECONDS};

    struct CalendarGuest(Mutex<FakeGuest>, [u16; 6]);
    impl Mem for CalendarGuest {
        fn with(&self, f: &mut dyn FnMut(&mut dyn GuestMemory)) {
            f(&mut *self.0.lock().unwrap());
        }
        fn calendar(&self) -> Option<[u16; 6]> {
            Some(self.1)
        }
    }

    if lifted::image::xbe_path().is_none() {
        return;
    }
    let image = crate::lifted_diff::original_image();
    let mut code = image.original();
    for pc in [points::BASE_OBJECT_IMPORT.base, 0xbcad0, 0xbcb10, 0xbcb60, 0xbcbb0, 0x139030, 0x139090] {
        code.prime(pc);
    }
    let mut ram = image.fixture_ram(ARRAY..STACK + 0x100);
    for date in [
        [2004u16, 1, 1, 0, 0, 0],
        [2004, 12, 25, 12, 59, 59],
        [2004, 10, 31, 23, 1, 58],
        [2004, 7, 7, 1, 58, 1],
        [2004, 7, 4, 24, 60, 61],
        [2004, 12, 12, 25, 99, 99],
        [2004, 2, 29, 13, 30, 45],
    ] {
        let [year, month, day, hour, minute, second] = date;
        for name in [TIME_HOURS, TIME_MINUTES, TIME_SECONDS, HOLIDAY] {
            let mut w = world(vec![0; BODY_SIZE], vec![0; DEF_SIZE]).unwrap();
            for at in [HOUR_SCALE, MINUTE_SCALE, QUARTER, THREE_QUARTERS] {
                put(&mut w, at, image_word(at).unwrap());
            }
            for (i, v) in [HARNESS_EXIT, OBJECT, name, VALUE, ACTIVE].into_iter().enumerate() {
                put(&mut w, STACK + i as u32 * 4, v);
            }
            let mut g = FakeGuest::new();
            g.map(STACK - 64, 128);
            for (at, bytes) in w {
                assert!(ram.load(at, &bytes));
                g.put(at, &bytes);
            }
            let mut cpu = Cpu { eip: points::BASE_OBJECT_IMPORT.base, ..Default::default() };
            cpu.gpr[4] = STACK;
            let mut calls = 0;
            for _ in 0..300 {
                match cpu.eip {
                    HARNESS_EXIT => break,
                    0x33198b => {
                        let sp = cpu.gpr[4];
                        let out = ram.read_u32(sp + 4).unwrap();
                        let fields = [year, month, 0, day, hour, minute, second, 0];
                        for (i, field) in fields.into_iter().enumerate() {
                            assert!(ram.load(out + 2 * i as u32, &field.to_le_bytes()));
                        }
                        cpu.eip = ram.read_u32(sp).unwrap();
                        cpu.gpr[4] += 8;
                        calls += 1;
                    }
                    _ => { step(&mut code, &mut cpu, &mut ram).unwrap(); }
                }
            }
            assert_eq!((cpu.eip, calls), (HARNESS_EXIT, 1));
            let cx = Cx::new(CalendarGuest(Mutex::new(g), date), Regs { esp: STACK, ..Default::default() });
            let Step::Done(Ok(ret)) = poll(&mut e_base(cx.clone()), &cx) else {
                panic!("calendar import {name:#x} did not finish in Rust");
            };
            assert_eq!((ret.eax, u32::from(ret.pop)), (cpu.gpr[0] & 255, cpu.gpr[4] - STACK - 4));
            for at in [VALUE, ACTIVE, STACK - 4, STACK + 4] {
                assert_eq!(cx.read(|m| m.u32(at)).unwrap(), ram.read_u32(at).unwrap(), "{date:?} {name:#x} {at:#x}");
            }
        }
    }
}

// `c6b90` and `d1410`.

fn unit_names_all() -> Vec<u32> {
    use unit_names::*;
    let mut v = vec![
        BOOST,
        CROUCH,
        UNIT_OPEN,
        CAN_BLINK,
        UNIT_CLOSED,
        AIMING_CHANGE,
        MOUTH_APERTURE,
        VERTICAL_THRUST,
        ACTIVE_CAMOUFLAGE,
        DRIVER_SEAT_POWER,
        GUNNER_SEAT_POWER,
        DRIVER_SEAT_OCCUPIED,
        GUNNER_SEAT_OCCUPIED,
        INTEGRATED_LIGHT_POWER,
        HORIZONTAL_AIMING_CHANGE,
    ];
    v.extend(WEAPON.iter().map(|(n, _)| *n));
    // Unknown: in each arm's range, the `c6cd0` arm's own, zero, negative.
    v.extend([0x1100_0089, 0x1100_059d, 0x1300_05a9, 0x0b00_05aa, 0x0400_0000, 0x1900_0000, 0, 0x8000_0001]);
    v
}

/// A unit's body: its fields, flags, held weapon and animation record.
fn unit_body(r: &mut Rng) -> Vec<u8> {
    let mut b = vec![0u8; BODY_SIZE];
    set32(&mut b, 0, TAG);
    b[0x10a] = r.next() as u8;
    set32(&mut b, 0x134, r.next());
    for off in [0x1b8, 0x208, 0x25c, 0x260, 0x264, 0x2b0, 0x2c4] {
        setf(&mut b, off, float(r));
    }
    b[0x1f8] = r.pick(&[0, 1, 0x80, 0xff]) as u8;
    b[0x243] = r.pick(&[0, 1, 0x80, 0xff]) as u8;
    b[0x212] = r.pick(&[0xff, 0, 1, 3, 0xfe]) as u8;
    for k in 0..4 {
        set32(&mut b, 0x218 + 4 * k, r.pick(&[NONE, 0xe300_0002 + k]));
    }
    set32(&mut b, 0x248, r.pick(&[NONE, 0x55]));
    set32(&mut b, 0x24c, r.pick(&[NONE, 0x66]));
    set16(&mut b, 0x12a, RECORD_OFF);
    let rec = u32::from(RECORD_OFF);
    set32(&mut b, rec, r.pick(&[NONE, 0x0001_0002]));
    set16(&mut b, rec + 6, r.pick(&[0xffff, 0, 7]) as u16);
    set32(&mut b, rec + 0x7c, r.pick(&[unit_names::KIND_RATIO, unit_names::KIND_COMPLEMENT, unit_names::KIND_COMPLEMENT, 0x0700_005e]));
    b
}

fn unit_stubs(r: &mut Rng) -> Vec<Stub> {
    use unit_addr::*;
    let (fraction, ratio) = (float(r).to_bits(), float(r).to_bits());
    let answer = r.pick(&[0, 1, 0x1234_5601, 0x0000_0100]);
    vec![
        Stub { xmm0: fraction, ..Stub::new(FRACTION, 0, 0, 0x2222) },
        Stub::new(WEAPON_IMPORT, 4, 16, answer),
        Stub { xmm0: ratio, ..Stub::new(RATIO, 0, 0, 0x3333) },
    ]
}

#[test]
fn the_typed_unit_import_matches_c6b90() {
    for (i, name) in unit_names_all().into_iter().enumerate() {
        for seed in 0..24u32 {
            let mut r = Rng::new(seed * 137 + i as u32);
            let Some(w) = world(unit_body(&mut r), vec![0u8; DEF_SIZE]) else { return };
            let stubs = unit_stubs(&mut r);
            let stack = [OBJECT, name, VALUE, ACTIVE];
            let regs = Regs { ebx: 0x0bad_0ebb, esi: 0x0bad_0e51, ..Default::default() };
            let case = Case { point: points::UNIT_FUNCTION_IMPORT.base, writes: &w, regs, stack: &stack, stubs: &stubs, watch: WATCH };
            if !check_balanced(&format!("c6b90 name {name:#x} seed {seed}"), &case, &e_unit as &EntryFn, u32::MAX) {
                return;
            }
        }
    }
}

#[test]
fn the_typed_unit_animation_matches_d1410() {
    for seed in 0..200u32 {
        let mut r = Rng::new(seed);
        let Some(w) = world(unit_body(&mut r), vec![0u8; DEF_SIZE]) else { return };
        let stubs = unit_stubs(&mut r);
        let unit = if seed % 10 == 0 { NONE } else { OBJECT };
        let regs = Regs { eax: unit, esi: 0x0bad_0e51, ..Default::default() };
        let case = Case { point: points::UNIT_IMPORT_ANIMATION.base, writes: &w, regs, stack: &[], stubs: &stubs, watch: WATCH };
        if !check_balanced(&format!("d1410 seed {seed}"), &case, &e_animation as &EntryFn, 0) {
            return;
        }
    }
}

// `de3b0`.

#[test]
fn the_typed_biped_import_matches_de3b0() {
    use sim_objects::biped_import::names::*;
    for name in [STATE, FLAG, SPEED, 0, 0x0600_0543, 0x0c00_05a3, 0x8000_0000] {
        for seed in 0..48u32 {
            let mut r = Rng::new(seed * 139 + name);
            let mut b = vec![0u8; BODY_SIZE];
            set32(&mut b, 0, TAG);
            b[0x3dc] = r.pick(&[2, 0, 1, 3, 2]) as u8;
            b[0x39d] = r.pick(&[0, 1, 0x80]) as u8;
            for off in [0x88, 0x8c, 0x90] {
                setf(&mut b, off, float(&mut r));
            }
            let mut def = vec![0u8; DEF_SIZE];
            setf(&mut def, 0x2dc, [0.0f32, -1.0, 0.5, 2.0, 1.0e-3, 4.0][(r.next() % 6) as usize]);
            let Some(w) = world(b, def) else { return };
            let stack = [OBJECT, name, VALUE, ACTIVE];
            let regs = Regs { esi: 0x0bad_0e51, ..Default::default() };
            let case = Case { point: points::BIPED_FUNCTION_IMPORT.base, writes: &w, regs, stack: &stack, stubs: &[], watch: WATCH };
            if !check_balanced(&format!("de3b0 name {name:#x} seed {seed}"), &case, &e_biped as &EntryFn, u32::MAX) {
                return;
            }
        }
    }
}

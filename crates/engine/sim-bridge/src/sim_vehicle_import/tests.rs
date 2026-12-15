//! The vehicle function import's typed entry against its lifted body
//! `f6d10`, run alone over seeded worlds (`crate::lifted_diff`). Every
//! guest callee is a seeded stub on both sides (`d1210`, `f78e0` and
//! `f78b0` answer `xmm0`, `24590` leaves an 80-bit `st(0)`, `f8070` answers
//! a scripted `al` per call); the two sides must agree on the callout log
//! (registers and stack words), `eax` and the bytes popped, the value and
//! active outs, the frame retail keeps (`E-28`..`E-1`: the four pushes and
//! the cross product) and the argument slots it writes (`E+4`, `E+8`), and
//! the lifted body must leave the x87 stack as it found it.
//!
//! `f78b0`'s stub answers `eax` the tag table pointer, as the real one
//! leaves it (`f76ae` reads it after the call). The name is drawn from
//! every string ID the body compares with (and the second name of each
//! `sub edi` chain), their neighbours and a random word. Needs the base XBE
//! (`H2_XBE`); skipped without it.

use super::*;
use crate::lifted_diff::{Answer, Case, Rng, STACK, Stub, Writes, check_balanced, fill, put, putf};
use guest_layout::entry::{EntryFn, testing};
use guest_layout::testing::FakeGuest;
use lifted::image::Image;
use sim_objects::vehicle::import::{FRAME_BYTES, addr, call, name};

const ARRAY: u32 = 0x0060_0000;
const HEADERS: u32 = 0x0060_0100;
const BODY: u32 = 0x0060_1000;
const TAGS: u32 = 0x0060_3000;
const DEF: u32 = 0x0060_4000;
const OUT_VALUE: u32 = 0x0060_6000;
const OUT_ACTIVE: u32 = 0x0060_6010;
/// Slot 1.
const OBJECT: u32 = 0xe200_0001;
/// Its tag: entry 2 of the tag table.
const TAG: u32 = 0x1234_0002;
const SIZE: u32 = 0x400;
/// The registers at entry; retail pushes `ebx`, `ebp`, `esi`, `edi`.
const REGS: Regs = Regs {
    eax: 0x1111_1111,
    ecx: 0x2222_2222,
    edx: 0x3333_3333,
    ebx: 0x4444_4444,
    esp: 0,
    ebp: 0x5555_5555,
    esi: 0x6666_6666,
    edi: 0x7777_7777,
    xmm0: 0,
    xmm_hi: [0; 5],
    st0: None,
};

/// `f8070`'s answers to its two calls on the `f709b` path.
static FLAGS: [&[Answer]; 4] = [
    &[Answer { eax: 0, effect: None }],
    &[Answer { eax: 1, effect: None }],
    &[Answer { eax: 0x100, effect: None }, Answer { eax: 0xffff_ff01, effect: None }],
    &[Answer { eax: 1, effect: None }, Answer { eax: 0, effect: None }],
];

/// The image's dword at `at`.
fn image_u32(image: &Image, at: u32) -> u32 {
    let i = (at - image.ram.base) as usize;
    u32::from_le_bytes(image.ram.bytes[i..i + 4].try_into().unwrap())
}

/// The image's byte at `at`.
fn image_u8(image: &Image, at: u32) -> u8 {
    image.ram.bytes[(at - image.ram.base) as usize]
}

/// Every string ID the body compares with, and the second name of each
/// `sub edi` chain.
fn names(image: &Image) -> Vec<u32> {
    let mut v: Vec<u32> = name::ALL.iter().map(|&at| image_u32(image, at)).collect();
    for (first, second) in name::CHAINS {
        let a = image_u32(image, first);
        v.push(a);
        v.push(a.wrapping_add(image_u8(image, second) as i8 as i32 as u32));
    }
    v
}

/// A name from `ids` (and their neighbours) or a random word.
fn pick_name(rng: &mut Rng, ids: &[u32]) -> u32 {
    let id = ids[rng.next() as usize % ids.len()];
    match rng.next() % 10 {
        0 => id.wrapping_add(1),
        1 => id.wrapping_sub(1),
        2 => rng.next(),
        _ => id,
    }
}

/// The object, its header, its body and definition (random floats, the
/// tested bytes and words seeded), the image's constants and string IDs,
/// the outs and the frame bytes.
fn world(image: &Image, rng: &mut Rng) -> Writes {
    let mut w = Writes::new();
    put(&mut w, points::OBJECTS.base, ARRAY);
    put(&mut w, ARRAY + 0x44, HEADERS);
    put(&mut w, HEADERS + 12 + 8, BODY);
    put(&mut w, points::TAG_ENTRIES.base, TAGS);
    put(&mut w, TAGS + (TAG & 0xffff) * 16 + 8, DEF);
    fill(&mut w, BODY, SIZE, rng);
    put(&mut w, BODY, TAG);
    fill(&mut w, DEF, SIZE, rng);
    for at in name::ALL {
        put(&mut w, at, image_u32(image, at));
    }
    for (first, second) in name::CHAINS {
        put(&mut w, first, image_u32(image, first));
        w.push((second, vec![image_u8(image, second)]));
    }
    for at in [
        addr::ONE,
        addr::HALF,
        addr::SPEED_SCALE,
        addr::BLEND_SCALE,
        addr::FLOOR,
        addr::OFFSET,
        addr::PUSH_F75FB,
        addr::PUSH_F77AE,
    ] {
        put(&mut w, at, image_u32(image, at));
    }
    // The flags and counts the cases test.
    w.push((BODY + 4, vec![rng.next() as u8]));
    put(&mut w, BODY + 0x148, rng.next() & rng.pick(&[0, 2, 0x1000, 0x1002, 0xffff_ffff]));
    w.push((BODY + 0x348, vec![rng.next() as u8]));
    w.push((BODY + 0x34c, vec![rng.pick(&[0, 1, 7, 0x40, 0xff]) as u8]));
    w.push((BODY + 0x34f, vec![rng.pick(&[0, 0, 1, 0x80]) as u8]));
    w.push((BODY + 0x38b, vec![rng.pick(&[0xfe, 0xff, 0, 7]) as u8]));
    putf(&mut w, BODY + 0x25c, [-1.0, 0.0, -0.0, 0.5, f32::NAN][(rng.next() % 5) as usize]);
    w.push((DEF + 0x1f0, (rng.pick(&[0, 1, 2, 3, 0x100]) as u16).to_le_bytes().to_vec()));
    put(&mut w, OUT_VALUE, 0xdead_beef);
    put(&mut w, OUT_ACTIVE, 0xdead_beef);
    // The frame retail keeps and the words it pushes below it.
    w.push((STACK - 0x40, vec![0x5a; 0x40]));
    w
}

/// An 80-bit length: a binary32 widened, or a value with a full 64-bit
/// significand that `fstp dword` must round.
fn length(rng: &mut Rng) -> [u8; 10] {
    if rng.next() % 3 == 0 {
        return guest_layout::entry::f80_from_f32(rng.float().abs());
    }
    let sig = (u64::from(rng.next()) << 32 | u64::from(rng.next())) | 1 << 63;
    let exp = (0x3fff - 3 + rng.next() % 6) as u16;
    let mut v = [0; 10];
    v[..8].copy_from_slice(&sig.to_le_bytes());
    v[8..].copy_from_slice(&exp.to_le_bytes());
    v
}

fn f(v: f32) -> u32 {
    v.to_bits()
}

/// Every callee, seeded.
fn stubs(rng: &mut Rng) -> [Stub; 8] {
    let limit = [0.0f32, -0.0, 0.25, 1.0, 3.5, -2.0][(rng.next() % 6) as usize];
    [
        Stub { xmm0: f(rng.float()), ..Stub::new(call::FRACTION, 0, 0, rng.next()) },
        Stub::new(call::HOLD, 0, 0, rng.pick(&[0, 1, 0x100, 0xffff_ff01])),
        Stub::new(call::STATE, 0, 0, rng.pick(&[0, 1, 0x200])),
        Stub { xmm0: f(limit), ..Stub::new(call::LIMIT, 1, 4, rng.next()) },
        Stub { xmm0: f(rng.float()), ..Stub::new(call::RATIO, 2, 8, TAGS) },
        Stub { st0: Some(length(rng)), ..Stub::new(call::LENGTH, 0, 0, rng.next()) },
        Stub { script: FLAGS[(rng.next() % 4) as usize], ..Stub::new(call::FLAG, 1, 4, 0) },
        Stub::new(call::ACROSS, 0, 0, rng.next()),
    ]
}

fn vehicle_fn(cx: Cx) -> EntryFuture {
    Box::pin(vehicle_entry(cx))
}

#[test]
fn the_typed_vehicle_import_matches_f6d10() {
    let Some(image) = Image::get() else { return };
    let ids = names(image);
    let mut answered = 0;
    for seed in 1..=6000u32 {
        let mut rng = Rng::new(seed);
        let writes = world(image, &mut rng);
        let name = pick_name(&mut rng, &ids);
        let stubs = stubs(&mut rng);
        let stack = [OBJECT, name, OUT_VALUE, OUT_ACTIVE];
        let case = Case {
            point: points::VEHICLE_FUNCTION_IMPORT.base,
            writes: &writes,
            regs: REGS,
            stack: &stack,
            stubs: &stubs,
            watch: &[(OUT_VALUE, 4), (OUT_ACTIVE, 4), (STACK - FRAME_BYTES, FRAME_BYTES), (STACK + 4, 0x10)],
        };
        let what = format!("f6d10 seed {seed} name {name:#x}");
        let entry: &EntryFn = &vehicle_fn;
        if !check_balanced(&what, &case, entry, u32::MAX) {
            return;
        }
        answered += usize::from(ids.contains(&name));
    }
    assert!(answered > 3000, "the cases name the vehicle's string IDs ({answered} of 6000)");
}

/// Each guest call starts at the `ESP` retail's gives: below the four
/// pushes and the locals (`E-28`), below the words pushed for a later call,
/// its arguments and the return address.
#[test]
fn each_guest_call_starts_at_retails_esp() {
    let Some(image) = Image::get() else { return };
    let e = |x: u32| STACK - x;
    // The name's compare, the overrides that take its case, and the
    // callees' `ESP`s in order.
    let cases: [(u32, &[(u32, u32)], &[u32]); 6] = [
        // `f6da6`: `d1210` at `E-28`.
        (name::F6D9A, &[(BODY + 0x148, 0)], &[e(0x2c)]),
        // `f6ed7`: one ratio, two arguments.
        (name::F6E56, &[], &[e(0x34)]),
        // `f702b`: `24590` over the pushed limit, then the ratio.
        (name::F6F69, &[], &[e(0x30), e(0x34)]),
        // `f709b` past `f71aa`: two flags, a limit, a ratio, a limit, a ratio.
        (name::F6F7B, &[(DEF + 0x1f0, 2)], &[e(0x30), e(0x30), e(0x30), e(0x34), e(0x30), e(0x34)]),
        // `f75e5`: `11d580`, `24590` over the pushed limit, the ratio.
        (name::F73FA, &[], &[e(0x2c), e(0x30), e(0x34)]),
        // `f77ae`: the limit over the pushed limit, `24590` below both,
        // the ratio over the first, the ratio at `E-28`.
        (name::F7787, &[], &[e(0x34), e(0x34), e(0x38), e(0x34)]),
    ];
    let one = guest_layout::entry::f80_from_f32(1.0);
    for (at, overrides, esps) in cases {
        let mut rng = Rng::new(at);
        let mut writes = world(image, &mut rng);
        for &(a, v) in overrides {
            put(&mut writes, a, v);
        }
        let mut g = FakeGuest::new();
        g.map(STACK - 0x3000, 0x3800);
        for (a, bytes) in &writes {
            g.put(*a, bytes);
        }
        let name = image_u32(image, at);
        for (i, v) in [OBJECT, name, OUT_VALUE, OUT_ACTIVE].iter().enumerate() {
            g.put_u32(STACK + 4 + 4 * i as u32, *v);
        }
        let entry: &EntryFn = &vehicle_fn;
        let run = testing::run(entry, g, Regs { esp: STACK, ..REGS }, |_, _| Regs {
            eax: TAGS,
            xmm0: u128::from(0.5f32.to_bits()),
            st0: Some(one),
            ..Default::default()
        });
        run.result.as_ref().unwrap_or_else(|e| panic!("{at:#x}: {e}"));
        let got: Vec<u32> = run.calls.iter().map(|c| c.esp(STACK)).collect();
        assert_eq!(got, esps, "{at:#x}: the callees' ESPs");
    }
}

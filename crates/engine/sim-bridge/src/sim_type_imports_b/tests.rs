//! The type function imports' typed entries against their lifted bodies,
//! each run alone over seeded worlds (`crate::lifted_diff`): `ff5f0`,
//! `fbe70`, `106d70` and `11bd60`. Every guest callee is a seeded stub on
//! both sides (`102070` and `162b70` answer `xmm0`); the two sides must
//! agree on the callout log, `eax` and the bytes popped, the value and
//! active outs, the words retail pushes below the entry `ESP` and the
//! argument slots it writes (`ff5f0`'s trigger count, `106d70`'s spilled
//! quotient), and the lifted body must leave the x87 stack as it found it.
//!
//! The name is drawn from every string ID the body compares with (and the
//! sums its `sub` chains reach), their neighbours and a random word, so
//! every case of each search is taken. Needs the base XBE (`H2_XBE`);
//! skipped without it.

use super::*;
use crate::lifted_diff::{Case, Rng, STACK, Stub, Writes, check_balanced, fill, put, putf};
use guest_layout::entry::EntryFn;
use lifted::image::Image;
use sim_objects::device::import as device;
use sim_objects::projectile::import as projectile;

const ARRAY: u32 = 0x0060_0000;
const HEADERS: u32 = 0x0060_0100;
const BODY: u32 = 0x0060_1000;
const TAGS: u32 = 0x0060_3000;
const DEF: u32 = 0x0060_4000;
const OUT_VALUE: u32 = 0x0060_6000;
const OUT_ACTIVE: u32 = 0x0060_6010;
const TRIGGERS: u32 = 0x0060_7000;
const MAGAZINES: u32 = 0x0060_7800;
const GLOBAL_BLOCK: u32 = 0x0060_8000;
const GAME_BLOCK: u32 = 0x0060_8100;
const TIME_BLOCK: u32 = 0x0060_8200;
const GROUPS_ARRAY: u32 = 0x0060_8300;
const GROUPS_DATA: u32 = 0x0060_8400;
const COMPONENTS_ARRAY: u32 = 0x0060_8600;
const COMPONENTS_DATA: u32 = 0x0060_8700;
/// Slot 1.
const OBJECT: u32 = 0xe200_0001;
/// Its tag: entry 2 of the tag table.
const TAG: u32 = 0x1234_0002;
const SIZE: u32 = 0x400;
/// The registers at entry; retail pushes `ebx`, `ebp`, `esi`, `edi` (and
/// `ecx`, overwritten).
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

/// The image's dword at `at`.
fn image_u32(image: &Image, at: u32) -> u32 {
    let i = (at - image.ram.base) as usize;
    u32::from_le_bytes(image.ram.bytes[i..i + 4].try_into().unwrap())
}

/// Copies the image's dword at `at` into the case.
fn copy(w: &mut Writes, image: &Image, at: u32) {
    put(w, at, image_u32(image, at));
}

/// The object, its header, its body (random floats) and its definition
/// (random floats), the outs and the frame bytes.
fn world(rng: &mut Rng) -> Writes {
    let mut w = Writes::new();
    put(&mut w, points::OBJECTS.base, ARRAY);
    put(&mut w, ARRAY + 0x44, HEADERS);
    put(&mut w, HEADERS + 12 + 8, BODY);
    put(&mut w, points::TAG_ENTRIES.base, TAGS);
    put(&mut w, TAGS + (TAG & 0xffff) * 16 + 8, DEF);
    fill(&mut w, BODY, SIZE, rng);
    put(&mut w, BODY, TAG);
    fill(&mut w, DEF, SIZE, rng);
    put(&mut w, OUT_VALUE, 0xdead_beef);
    put(&mut w, OUT_ACTIVE, 0xdead_beef);
    // The frame retail pushes into and the argument slots it writes.
    w.push((STACK - 0x20, vec![0x5a; 0x20]));
    w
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

fn f(v: f32) -> u32 {
    v.to_bits()
}

const STACK_ARGS: [u32; 4] = [OBJECT, 0, OUT_VALUE, OUT_ACTIVE];

fn weapon_fn(cx: Cx) -> EntryFuture {
    Box::pin(weapon_entry(cx))
}

fn projectile_fn(cx: Cx) -> EntryFuture {
    Box::pin(projectile_entry(cx))
}

fn device_fn(cx: Cx) -> EntryFuture {
    Box::pin(device_entry(cx))
}

fn machine_fn(cx: Cx) -> EntryFuture {
    Box::pin(machine_entry(cx))
}

fn run(what: &str, point: u32, writes: &Writes, name: u32, stubs: &[Stub], frame: u32, entry: &EntryFn) -> bool {
    let stack = [STACK_ARGS[0], name, STACK_ARGS[2], STACK_ARGS[3]];
    let case = Case {
        point,
        writes,
        regs: REGS,
        stack: &stack,
        stubs,
        watch: &[(OUT_VALUE, 4), (OUT_ACTIVE, 4), (STACK - frame, frame), (STACK + 4, 0x10)],
    };
    check_balanced(what, &case, entry, u32::MAX)
}

// `ff5f0`.

/// The weapon's names: every string ID it compares with, and the sums its
/// two `sub` chains reach.
fn weapon_names(image: &Image) -> Vec<u32> {
    use weapon::name::*;
    let step = |at: u32| (image_u32(image, at) & 0xff) as u8 as i8 as i32 as u32;
    let mut v: Vec<u32> = ALL.iter().map(|&at| image_u32(image, at)).collect();
    let primary = image_u32(image, PRIMARY_RATE_OF_FIRE);
    v.push(primary.wrapping_add(step(PRIMARY_TRIGGER_DOWN_STEP)));
    let secondary = image_u32(image, SECONDARY_RATE_OF_FIRE);
    let trigger = secondary.wrapping_add(step(SECONDARY_TRIGGER_DOWN_STEP));
    v.push(trigger);
    v.push(trigger.wrapping_add(image_u32(image, PRIMARY_AMMUNITION_ONES_STEP)));
    v
}

fn weapon_world(image: &Image, rng: &mut Rng) -> Writes {
    use weapon::{global as addr, name};
    let mut w = world(rng);
    for at in name::ALL {
        copy(&mut w, image, at);
    }
    for at in [name::PRIMARY_TRIGGER_DOWN_STEP, name::SECONDARY_TRIGGER_DOWN_STEP] {
        let i = (at - image.ram.base) as usize;
        w.push((at, vec![image.ram.bytes[i]]));
    }
    for at in [addr::ONE, addr::BYTE_SCALE, addr::TENTH] {
        copy(&mut w, image, at);
    }
    // The body: flag bytes, the scaled byte, the multiplayer word, the
    // trigger states, the magazines' rounds and the barrels' tick.
    w.push((BODY + 0x16c, vec![rng.next() as u8]));
    w.push((BODY + 0x16e, vec![rng.next() as u8]));
    w.push((BODY + 0x175, vec![rng.next() as u8]));
    w.push((BODY + 0x17e, (rng.pick(&[0xffff, 3]) as u16).to_le_bytes().to_vec()));
    for t in 0..4 {
        w.push((BODY + 0x20c + 0xc * t, vec![rng.pick(&[0, 1, 2, 2]) as u8]));
    }
    for m in 0..2 {
        let rounds = rng.pick(&[0, 7, 42, 199, 0xfff3, 0x8000]) as u16;
        w.push((BODY + 0x22c + 0x10 * m, rounds.to_le_bytes().to_vec()));
    }
    let now = rng.next() >> 1;
    put(&mut w, BODY + 0x248, now.wrapping_sub(rng.pick(&[0, 1, 2, 0xffff_ffff, 0x8000_0000])));
    putf(&mut w, BODY + 0x188, rng.float());
    // The definition: counts, the records, the two floats.
    put(&mut w, DEF + 0x2c0, rng.pick(&[0, 1, 2, NONE]));
    put(&mut w, DEF + 0x2c4, MAGAZINES);
    put(&mut w, DEF + 0x2c8, rng.pick(&[0, 1, 2, 3, NONE]));
    put(&mut w, DEF + 0x2cc, TRIGGERS);
    put(&mut w, DEF + 0x2d0, rng.pick(&[0, 1, 2, 3, 4, 5, 8, 9, NONE]));
    putf(&mut w, DEF + 0x150, [1.0, 0.25, -2.0, 1.0][(rng.next() % 4) as usize]);
    for t in 0..3 {
        let r = TRIGGERS + 0x40 * t;
        putf(&mut w, r + 0x1c, rng.float());
        putf(&mut w, r + 0x28, rng.float());
    }
    for m in 0..2 {
        let r = MAGAZINES + 0x5c * m;
        w.push((r + 0x0a, (rng.pick(&[0, 30, 0xfff0]) as u16).to_le_bytes().to_vec()));
    }
    put(&mut w, addr::MAXIMUM_OFF, GLOBAL_BLOCK);
    w.push((GLOBAL_BLOCK + 0x82, vec![rng.pick(&[0, 0, 1]) as u8]));
    put(&mut w, addr::GAME_GLOBALS, GAME_BLOCK);
    put(&mut w, GAME_BLOCK + 8, rng.pick(&[1, 2, 2]));
    put(&mut w, addr::GAME_TIME, TIME_BLOCK);
    put(&mut w, TIME_BLOCK + 8, now);
    w
}

#[test]
fn the_typed_weapon_import_matches_ff5f0() {
    let Some(image) = Image::get() else { return };
    let names = weapon_names(image);
    let mut answered = 0;
    for seed in 1..=4000u32 {
        let mut rng = Rng::new(seed);
        let writes = weapon_world(image, &mut rng);
        let name = pick_name(&mut rng, &names);
        let mp = [0.0f32, -0.0, 0.5, 1.0, 2.0, f32::NAN][(rng.next() % 6) as usize];
        let stubs = [
            Stub { xmm0: f(rng.float()), ..Stub::new(weapon::callee::TRIGGER_VALUE, 1, 4, rng.next()) },
            Stub::new(weapon::callee::HELD_TEST, 0, 0, rng.pick(&[0, 1, 0x100, 0xffff_ff01])),
            Stub::new(weapon::callee::MP_GATE, 0, 0, rng.pick(&[0, 1, 0x200])),
            Stub { xmm0: f(mp), ..Stub::new(weapon::callee::MP_VALUE, 1, 4, rng.next()) },
        ];
        let what = format!("ff5f0 seed {seed} name {name:#x}");
        if !run(&what, points::WEAPON_FUNCTION_IMPORT.base, &writes, name, &stubs, weapon::FRAME_BYTES, &weapon_fn) {
            return;
        }
        answered += usize::from(names.contains(&name));
    }
    assert!(answered > 2000, "the cases name the weapon's string IDs ({answered} of 4000)");
}

// `fbe70`.

#[test]
fn the_typed_projectile_import_matches_fbe70() {
    let Some(image) = Image::get() else { return };
    let names: Vec<u32> = projectile::name::ALL.iter().map(|&at| image_u32(image, at)).collect();
    for seed in 1..=1500u32 {
        let mut rng = Rng::new(seed);
        let mut w = world(&mut rng);
        for at in projectile::name::ALL {
            copy(&mut w, image, at);
        }
        copy(&mut w, image, projectile::addr::ONE);
        put(&mut w, BODY + projectile::FLAGS, rng.next());
        for off in [0xe0, 0x17c, 0x180] {
            putf(&mut w, DEF + off, [0.0, -0.0, 0.5, 3.0][(rng.next() % 4) as usize]);
        }
        let name = pick_name(&mut rng, &names);
        let what = format!("fbe70 seed {seed} name {name:#x}");
        if !run(&what, points::PROJECTILE_FUNCTION_IMPORT.base, &w, name, &[], 4, &projectile_fn) {
            return;
        }
    }
}

// `106d70`.

#[test]
fn the_typed_device_import_matches_106d70() {
    let Some(image) = Image::get() else { return };
    let names: Vec<u32> = device::name::ALL.iter().map(|&at| image_u32(image, at)).collect();
    let small = f32::from_bits(image_u32(image, device::addr::EPSILON));
    for seed in 1..=3000u32 {
        let mut rng = Rng::new(seed);
        let mut w = world(&mut rng);
        for at in device::name::ALL {
            copy(&mut w, image, at);
        }
        for at in [device::addr::ONE, device::addr::THRESHOLD, device::addr::EPSILON] {
            copy(&mut w, image, at);
        }
        let mag = |rng: &mut Rng| [0.0, -0.0, small, -small * 0.5, 0.75, -3.0, 1.0][(rng.next() % 7) as usize];
        put(&mut w, BODY + 0x12c, rng.next());
        for off in [0x134, 0x138, 0x140, 0x144, 0x164] {
            putf(&mut w, BODY + off, mag(&mut rng));
        }
        for off in [0xc0, 0xc8, 0x10c] {
            putf(&mut w, DEF + off, mag(&mut rng));
        }
        w.push((BODY + 0x148, (rng.pick(&[0, 3, 0xfffe]) as u16).to_le_bytes().to_vec()));
        w.push((BODY + 0xaa, vec![rng.pick(&[7, 7, 3]) as u8]));
        put(&mut w, BODY + 0x13c, rng.pick(&[NONE, 0xabcd_0002]));
        put(&mut w, BODY + 0x1cc, rng.next() & 0x1d & rng.next());
        put(&mut w, device::addr::GROUPS, GROUPS_ARRAY);
        put(&mut w, GROUPS_ARRAY + 0x44, GROUPS_DATA);
        w.push((GROUPS_DATA + 2 * 12 + 2, (rng.next() as u16 & 3).to_le_bytes().to_vec()));
        put(&mut w, device::addr::GAME_TIME, TIME_BLOCK);
        putf(&mut w, TIME_BLOCK + 4, rng.float());
        let name = pick_name(&mut rng, &names);
        let what = format!("106d70 seed {seed} name {name:#x}");
        if !run(&what, points::DEVICE_FUNCTION_IMPORT.base, &w, name, &[], 4, &device_fn) {
            return;
        }
    }
}

// `11bd60`.

#[test]
fn the_typed_machine_import_matches_11bd60() {
    let Some(_) = Image::get() else { return };
    for seed in 1..=400u32 {
        let mut rng = Rng::new(seed);
        let mut w = world(&mut rng);
        put(&mut w, BODY + 0xb4, rng.pick(&[NONE, 0xabcd_0003, 0x0001_0000]));
        put(&mut w, machine::COMPONENTS, COMPONENTS_ARRAY);
        put(&mut w, COMPONENTS_ARRAY + 0x44, COMPONENTS_DATA);
        let stubs = [Stub::new(machine::COMPONENT_IMPORT, 1, 4, rng.pick(&[0, 1, 0x1234_5600, 0xffff_ff01]))];
        let name = rng.next();
        let what = format!("11bd60 seed {seed}");
        if !run(&what, points::MACHINE_FUNCTION_IMPORT.base, &w, name, &stubs, machine::FRAME_BYTES, &machine_fn) {
            return;
        }
    }
}

const NONE: u32 = u32::MAX;

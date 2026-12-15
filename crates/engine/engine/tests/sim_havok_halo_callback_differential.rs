//! Halo's contact listener `0x00277a00` and callback `0x00277b80`
//! (`sim_havok::halo::callback`), and the contact manager's removal
//! `0x00318e60` with its walks and Halo's removal listener
//! (`sim_havok::halo::removal`), against the lifted original.
//!
//! A seeded constraint, island, world, two entities and a component table
//! are laid out in free RAM and the lifted function runs to a return
//! sentinel; the model runs on a journal over the same memory. eax, edx
//! and every byte outside the dead stack must agree, under the MXCSR and
//! x87 rounding modes. A seed the model declines (a constraint
//! destructor, an unported callee) is counted and not compared. The
//! resumed removal makes those calls out in the guest and is compared
//! with them answered by a stub on both sides.
#![cfg(feature = "differential")]

use ir::interp::{Cpu, FlatMemory};
use lifted::Code as _;
use lifted::image::{Image, Rng};
use sim_havok::halo::{removal, Fallback};
use sim_havok::jacobian::Fpu;
use sim_havok::mem::{Journal, Words};

const RAM: usize = 8 << 20;
const STACK: u32 = 0x007f_0000;
const EXIT: u32 = 0xffff_fffc;

const G_COMPONENTS: u32 = 0x0051_e9b8;
const G_ACTIVITY: u32 = 0x0051_ebfc;
const G_LISTS: u32 = 0x0051_ec00;
const G_OBJECTS: u32 = 0x004e_0300;
/// The contact constraint's vtable and the island's, from the image.
const CONSTRAINT_VTABLE: u32 = 0x0041_53c8;
const ISLAND_VTABLE: u32 = 0x0041_4fd0;

const MGR: u32 = 0x007c_0000;
const WORLD: u32 = 0x007c_1000;
const ISLAND: u32 = 0x007c_2000;
const ENTITY_A: u32 = 0x007c_3000;
const ENTITY_B: u32 = 0x007c_3200;
const POINTS: u32 = 0x007c_4000;
const IDS: u32 = 0x007c_4400;
const ISLAND_CONSTRAINTS: u32 = 0x007c_4800;
const WORLD_LISTENERS: u32 = 0x007c_4c00;
const ENTITY_LISTENERS_A: u32 = 0x007c_4e00;
const ENTITY_LISTENERS_B: u32 = 0x007c_5000;
const LISTENER_SUB: u32 = 0x007c_5300;
const PROPS_A: u32 = 0x007c_5600;
const PROPS_B: u32 = 0x007c_5700;
const COMP_HEADER: u32 = 0x007c_6000;
const COMP_DATA: u32 = 0x007c_6100;
const CONTACTS: u32 = 0x007c_7000;
const MAP: u32 = 0x007c_8000;

struct Flat<'a>(&'a FlatMemory);

impl Words for Flat<'_> {
    fn get(&self, addr: u32) -> Option<u32> {
        self.0.read_u32(addr)
    }
}

fn word(m: &mut FlatMemory, a: u32, v: u32) {
    assert!(m.load(a, &v.to_le_bytes()));
}

fn half(m: &mut FlatMemory, a: u32, v: u16) {
    m.bytes[a as usize..a as usize + 2].copy_from_slice(&v.to_le_bytes());
}

fn ram() -> Option<(&'static Image, FlatMemory)> {
    let image = Image::get()?;
    let mut ram = image.ram.clone();
    ram.bytes.truncate(RAM);
    ram.bytes.resize(RAM, 0);
    Some((image, ram))
}

fn fpu(seed: u64) -> Fpu {
    Fpu { mxcsr: 0x1f80 | ((seed % 4) as u32) << 13, control: 0x027f | (((seed / 4) % 4) as u16) << 10 }
}

fn first_difference(a: &FlatMemory, b: &FlatMemory) -> Option<String> {
    a.bytes.iter().zip(&b.bytes).position(|(x, y)| x != y).map(|f| {
        let at = f as u32 & !3;
        format!("{f:#x} (word {at:#x}: lifted {:08x?}, model {:08x?})", a.read_u32(at), b.read_u32(at))
    })
}

fn clear_dead_stack(ms: [&mut FlatMemory; 2]) {
    for m in ms {
        m.bytes[(STACK - 0x1000) as usize..(STACK + 0x40) as usize].fill(0);
    }
}

fn run(code: &mut lifted::Original, cpu: &mut Cpu, mem: &mut FlatMemory) {
    for _ in 0..2_000_000 {
        if cpu.eip == EXIT {
            return;
        }
        lifted::code::step(code, cpu, mem).unwrap_or_else(|e| panic!("{e}"));
    }
    panic!("the lifted entry did not return");
}

fn apply(m: &mut FlatMemory, j: Journal) {
    for (a, v) in j.finish() {
        word(m, a, v);
    }
}

/// One seeded removal: the manager's constraint with `n` points, the
/// island holding it, the world and entity listener arrays holding Halo's
/// removal listener in some of them, the entities' components with a
/// contact that matches the removal in some seeds. Returns the ID removed.
fn world(r: &mut Rng, m: &mut FlatMemory, seed: u64) -> u32 {
    let n = 1 + r.below(4);
    let k = MGR + 0x10;
    word(m, MGR + 8, WORLD);
    word(m, MGR + 0x1c, ENTITY_A);
    word(m, MGR + 0x20, ENTITY_B);
    word(m, k, CONSTRAINT_VTABLE);
    half(m, k + 6, 2 + r.below(3) as u16);
    word(m, k + 0x14, ISLAND);
    word(m, k + 0x20, IDS);
    let ids = n + r.below(3);
    word(m, k + 0x24, ids);
    word(m, k + 0x38, n);
    word(m, k + 0x50, r.u32() & !5);
    word(m, k + 0x90, POINTS);
    word(m, k + 0x94, n);
    // Points, and an ID map with the first `n` indices on distinct IDs.
    for i in 0..n * 7 {
        word(m, POINTS + 4 * i, r.u32());
    }
    let mut free: Vec<u32> = (0..ids).collect();
    for i in 0..ids {
        m.bytes[(IDS + i) as usize] = 0xff;
    }
    let mut assigned = Vec::new();
    for index in 0..n {
        let id = free.remove(r.below(free.len() as u32) as usize);
        m.bytes[(IDS + id) as usize] = index as u8;
        assigned.push(id);
    }
    // The island: both bodies' `+0x44`, the constraint in its array.
    word(m, ENTITY_A + 0x44, ISLAND);
    word(m, ENTITY_B + 0x44, ISLAND);
    word(m, k + 0x0c, ENTITY_A);
    word(m, k + 0x10, ENTITY_B);
    word(m, ISLAND, ISLAND_VTABLE);
    word(m, ISLAND + 0x24, r.below(8));
    for off in [0x08, 0x0c, 0x10, 0x18] {
        word(m, ISLAND + off, 0x1000 + r.below(0x1000));
    }
    let held = 1 + r.below(3);
    word(m, ISLAND + 0x58, ISLAND_CONSTRAINTS);
    word(m, ISLAND + 0x5c, held);
    let at = r.below(held);
    for i in 0..held {
        word(m, ISLAND_CONSTRAINTS + 4 * i, if i == at { k } else { 0x7c_9000 + 4 * i });
    }
    // The world: the byte at `+0x12c` is 0 or 2; the listener arrays.
    word(m, WORLD + 0x12c, if r.below(2) == 0 { 0 } else { 2 });
    let in_world = r.below(2) == 0;
    let in_a = r.below(3) == 0;
    let in_b = r.below(3) == 0;
    // Halo's listener sub-object: its vtable is the image's `0x0045a74c`.
    word(m, LISTENER_SUB, 0x0045_a74c);
    for (array, data, listens) in [(WORLD + 0xb4, WORLD_LISTENERS, in_world), (ENTITY_A + 0x60, ENTITY_LISTENERS_A, in_a), (ENTITY_B + 0x60, ENTITY_LISTENERS_B, in_b)] {
        word(m, array, data);
        word(m, array + 4, u32::from(listens));
        word(m, array + 8, 4);
        if listens {
            word(m, data, LISTENER_SUB);
        }
    }
    // The component table and the entities' `0x2001` and `0x2002`.
    word(m, G_COMPONENTS, COMP_HEADER);
    word(m, COMP_HEADER + 0x44, COMP_DATA);
    for (props, entity, comp) in [(PROPS_A, ENTITY_A, 0u32), (PROPS_B, ENTITY_B, 1)] {
        word(m, entity + 0x30, props);
        word(m, entity + 0x34, 2);
        word(m, props, 0x2001);
        word(m, props + 4, 0x1_0000 | comp);
        word(m, props + 8, 0x2002);
        word(m, props + 12, r.below(4));
        let element = COMP_DATA + 0xa0 * comp;
        word(m, element + 4, r.u32() & 0xffff_ff00 | u32::from(r.below(3) != 0));
        word(m, element + 8, 0xffff_ffff);
        word(m, element + 0x88, CONTACTS + 0x400 * comp);
        word(m, element + 0x8c, 0);
        word(m, element + 0x90, 4);
    }
    // The removed ID, and in most seeds a contact on each component that
    // matches it: the listener takes entity A's component when the walk is
    // at A (`+0x14` B's handle, the key bytes A's then B's) and entity B's
    // otherwise (`+0x14` A's handle, the key bytes B's then A's).
    let id = assigned[r.below(n) as usize];
    let key = |m: &FlatMemory, e: u32| m.read_u32(m.read_u32(e + 0x30).unwrap() + 12).unwrap() as u8;
    let (key_a, key_b) = (key(m, ENTITY_A), key(m, ENTITY_B));
    for comp in 0..2u32 {
        let contacts = 1 + r.below(3);
        let element = COMP_DATA + 0xa0 * comp;
        word(m, element + 0x8c, contacts);
        let base = CONTACTS + 0x400 * comp;
        let matching = r.below(contacts);
        for c in 0..contacts {
            let at = base + 0x48 * c;
            for w in 0..18 {
                word(m, at + 4 * w, r.u32());
            }
            half(m, at, (id as u16).wrapping_add(1 + c as u16));
            word(m, at + 8, 0xffff_ffff);
            m.bytes[(at + 0x44) as usize] &= !0x20;
            if c == matching && seed % 8 != 0 {
                half(m, at, id as u16);
                let (handle, first, second) = if comp == 0 { (0x1_0001, key_a, key_b) } else { (0x1_0000, key_b, key_a) };
                word(m, at + 0x14, handle);
                m.bytes[(at + 0x45) as usize] = first;
                m.bytes[(at + 0x46) as usize] = second;
            }
        }
    }
    // The tables the effects read when a hold is released stay empty.
    word(m, G_ACTIVITY, 0);
    word(m, G_LISTS, 0);
    word(m, G_OBJECTS, 0);
    id
}

#[test]
fn the_manager_removal_matches_the_lifted_call() {
    let Some((image, base)) = ram() else { return };
    let mut code = image.original();
    for f in [0x318e60, 0x3183b0, 0x315d90, 0x31bc90, 0x30ca30, 0x3182b0, 0x316060, 0x279740, 0x315fb0, 0x278030, 0x1d05d0, 0x1d06c0] {
        code.prime(f);
    }
    let (mut compared, mut declined) = (0, 0);
    for seed in 0..512u64 {
        let mut r = Rng(0x318e_0000 + seed);
        let mut lifted_mem = base.clone();
        let id = world(&mut r, &mut lifted_mem, seed);
        let fpu = fpu(seed);
        let before = lifted_mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let modelled = removal::remove(&mut j, fpu, MGR, id, STACK);
        let (eax, edx) = match modelled {
            Ok(regs) => regs,
            Err(Fallback::Virtual(_) | Fallback::Memory) => {
                declined += 1;
                continue;
            }
            Err(f) => panic!("seed {seed}: {f:?}"),
        };
        let mut expected = before.clone();
        apply(&mut expected, j);
        // thiscall on the manager; `id` the stack argument.
        for (i, v) in [EXIT, id].into_iter().enumerate() {
            word(&mut lifted_mem, STACK + 4 * i as u32, v);
        }
        let mut cpu = Cpu { gpr: [0, MGR, 0, 0x1111, STACK, 0x2222, 0x3333, 0x4444], eip: 0x318e60, ..Cpu::default() };
        cpu.mxcsr = fpu.mxcsr;
        cpu.x87.control = fpu.control;
        run(&mut code, &mut cpu, &mut lifted_mem);
        let why = format!("seed {seed} {fpu:x?}");
        assert_eq!((cpu.gpr[0], cpu.gpr[2]), (eax, edx), "{why}: eax and edx");
        assert_eq!((cpu.gpr[3], cpu.gpr[5], cpu.gpr[6], cpu.gpr[7], cpu.gpr[4]), (0x1111, 0x2222, 0x3333, 0x4444, STACK + 8), "{why}: kept, ret 4");
        clear_dead_stack([&mut lifted_mem, &mut expected]);
        assert_eq!(first_difference(&lifted_mem, &expected), None, "{why}: first different byte");
        compared += 1;
    }
    assert!(compared > 256, "{compared} compared, {declined} declined");
}

// The removal resumed across its calls out (`sim_havok::halo::resume::removal`,
// docs/engine/sim-havok/havok-convex.md, "The commit arm"): listeners other
// than Halo's removal listener in the world's and the entities' arrays, the
// world's constraint listeners, and the constraint's destructor on its last
// reference are each a guest call at retail's stack, which the test makes
// on the model's memory before the next run.

use sim_havok::commit::{Removed, Resume};
use sim_havok::halo::resume;

/// Every call out: thiscall, one argument, `ret 4`.
const STUB: u32 = 0x0060_0fe0;
const STUBS: u32 = 0x007c_a000;
const STUB_VTABLE: u32 = 0x007c_a800;
/// A copy of the contact constraint's vtable whose `vt[0]` (the
/// destructor) is [`STUB`].
const K_VTABLE: u32 = 0x007c_a900;
const LOG: u32 = 0x007c_b000;
const CONSTRAINT_LISTENERS: u32 = 0x007c_c000;
/// The return sites of the calls out: the world walk's, an entity walk's,
/// the constraint walk's and the island's remove after the destructor.
const SITES: [u32; 4] = [0x0031_83e3, 0x0031_5db4, 0x0031_82d1, 0x0031_60fb];

/// The stub on either memory: `(ecx, argument, esp, return address)`
/// appended to [`LOG`]; a listener whose `+0x04` is `1` clears its own
/// entry (its `+0x08`).
fn stub(m: &mut FlatMemory, this: u32, esp: u32) {
    let arg = m.read_u32(esp + 4).unwrap();
    let ret = m.read_u32(esp).unwrap();
    let n = m.read_u32(LOG).unwrap();
    for (k, v) in [this, arg, esp, ret].into_iter().enumerate() {
        word(m, LOG + 4 + 16 * n + 4 * k as u32, v);
    }
    word(m, LOG, n + 1);
    if this != MGR + 0x10 && m.read_u32(this + 4).unwrap() & 1 != 0 {
        let entry = m.read_u32(this + 8).unwrap();
        word(m, entry, 0);
    }
}

/// [`run`] with [`STUB`] answered in place, eax `0`.
fn run_stubbed(code: &mut lifted::Original, cpu: &mut Cpu, mem: &mut FlatMemory) {
    for _ in 0..2_000_000 {
        if cpu.eip == EXIT {
            return;
        }
        if cpu.eip == STUB {
            let sp = cpu.gpr[4];
            stub(mem, cpu.gpr[1], sp);
            cpu.gpr[0] = 0;
            cpu.eip = mem.read_u32(sp).unwrap();
            cpu.gpr[4] = sp + 8;
            continue;
        }
        lifted::code::step(code, cpu, mem).unwrap_or_else(|e| panic!("{e}"));
    }
    panic!("the lifted entry did not return");
}

/// A stub listener appended to the array at `array`, clearing its own
/// entry in one seed of three; before Halo's in the walk (which runs from
/// the top down) or, in half the seeds, after it.
fn stub_listener(r: &mut Rng, m: &mut FlatMemory, array: u32, next: &mut u32) {
    let data = m.read_u32(array).unwrap();
    let count = m.read_u32(array + 4).unwrap();
    let l = STUBS + 0x10 * *next;
    *next += 1;
    let entry = data + 4 * count;
    word(m, entry, l);
    word(m, l, STUB_VTABLE);
    word(m, l + 4, u32::from(r.below(3) == 0));
    word(m, l + 8, entry);
    word(m, array + 4, count + 1);
    if count == 1 && r.below(2) == 0 {
        let first = m.read_u32(data).unwrap();
        word(m, data, l);
        word(m, entry, first);
        word(m, l + 8, data);
        if first != LISTENER_SUB {
            word(m, first + 8, entry);
        }
    }
}

/// [`world`]'s removal with calls out: stub listeners in the world's and
/// the entities' contact arrays and the world's constraint array, and in
/// half the seeds the constraint's last reference (its destructor runs
/// when its last point goes).
fn calls_out(r: &mut Rng, m: &mut FlatMemory) {
    word(m, LOG, 0);
    word(m, STUB_VTABLE + 4, STUB);
    word(m, STUB_VTABLE + 0x0c, STUB);
    for i in 0..0x40 {
        let v = m.read_u32(CONSTRAINT_VTABLE + 4 * i).unwrap();
        word(m, K_VTABLE + 4 * i, v);
    }
    word(m, K_VTABLE, STUB);
    word(m, MGR + 0x10, K_VTABLE);
    if r.below(2) == 0 {
        half(m, MGR + 0x16, 1);
    }
    let mut next = 0;
    for array in [WORLD + 0xb4, ENTITY_A + 0x60, ENTITY_B + 0x60] {
        if r.below(3) != 0 {
            stub_listener(r, m, array, &mut next);
        }
    }
    word(m, WORLD + 0x60, CONSTRAINT_LISTENERS);
    word(m, WORLD + 0x64, 0);
    word(m, WORLD + 0x68, 4);
    for _ in 0..r.below(3) {
        stub_listener(r, m, WORLD + 0x60, &mut next);
    }
}

/// The removal with its calls out, run as the commit arm runs it: each
/// stop a guest call at one of [`SITES`] with the stub's convention, made
/// on the model's memory, then the removal replayed past it. eax, the
/// stub log (each call's `ecx`, argument, `esp` and return address) and
/// every byte outside the dead stack equal the lifted call's.
#[test]
fn the_resumed_removal_makes_its_calls_out_as_the_lifted_call() {
    let Some((image, base)) = ram() else { return };
    let mut code = image.original();
    for f in [0x318e60, 0x3183b0, 0x315d90, 0x31bc90, 0x30ca30, 0x3182b0, 0x316060, 0x279740, 0x315fb0, 0x278030, 0x1d05d0, 0x1d06c0] {
        code.prime(f);
    }
    let (mut compared, mut declined, mut sites) = (0, 0, [0u32; 4]);
    'seeds: for seed in 0..256u64 {
        let mut r = Rng(0x318e_1000 + seed);
        let mut lifted_mem = base.clone();
        let id = world(&mut r, &mut lifted_mem, seed);
        calls_out(&mut r, &mut lifted_mem);
        let fpu = fpu(seed);
        let why = format!("seed {seed} {fpu:x?}");
        let mut expected = lifted_mem.clone();
        let mut state = Resume::default();
        let eax = loop {
            let before = expected.clone();
            let view = Flat(&before);
            let mut j = Journal::new(&view);
            let got = match resume::removal(&mut j, fpu, MGR, id, STACK, &mut state) {
                Ok(got) => got,
                Err(Fallback::Virtual(_) | Fallback::Memory) if state.answers.is_empty() => {
                    declined += 1;
                    continue 'seeds;
                }
                Err(f) => panic!("{why}: declined {f:?} after {} calls out", state.answers.len()),
            };
            apply(&mut expected, j);
            match got {
                Removed::Done(eax) => break eax,
                Removed::Guest(call) => {
                    assert_eq!((call.target, call.pop), (STUB, 4), "{why}: the stub's convention");
                    let site = SITES.iter().position(|&s| s == call.ret).unwrap_or_else(|| panic!("{why}: a site retail names: {call:x?}"));
                    assert_eq!(expected.read_u32(call.esp), Some(call.ret), "{why}: the return address stored");
                    stub(&mut expected, call.ecx, call.esp);
                    state.answers.push(0);
                    sites[site] += 1;
                }
            }
        };
        for (i, v) in [EXIT, id].into_iter().enumerate() {
            word(&mut lifted_mem, STACK + 4 * i as u32, v);
        }
        let mut cpu = Cpu { gpr: [0, MGR, 0, 0x1111, STACK, 0x2222, 0x3333, 0x4444], eip: 0x318e60, ..Cpu::default() };
        cpu.mxcsr = fpu.mxcsr;
        cpu.x87.control = fpu.control;
        run_stubbed(&mut code, &mut cpu, &mut lifted_mem);
        assert_eq!(cpu.gpr[0], eax, "{why}: eax");
        assert_eq!((cpu.gpr[3], cpu.gpr[5], cpu.gpr[6], cpu.gpr[7], cpu.gpr[4]), (0x1111, 0x2222, 0x3333, 0x4444, STACK + 8), "{why}: kept, ret 4");
        clear_dead_stack([&mut lifted_mem, &mut expected]);
        assert_eq!(first_difference(&lifted_mem, &expected), None, "{why}: first different byte");
        compared += 1;
    }
    assert!(compared > 128, "{compared} compared, {declined} declined");
    assert!(sites.iter().all(|&n| n > 8), "calls out by site {sites:?}");
}

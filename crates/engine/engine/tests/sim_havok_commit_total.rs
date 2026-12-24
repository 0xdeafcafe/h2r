//! The contact commit (`sim_havok::commit::Commit`) on the cases its arm
//! once sent to the lifted `0x00318c10`, against the lifted call.
//!
//! A seeded manager is laid out at free addresses: a constraint with no
//! point yet, of each class (the contact constraint, Halo's event and
//! scaled ones), its two bodies in the world's fixed island or in one or
//! two others, each active or not, and listeners on the world's activation
//! (`+0x78`), constraint (`+0x60`) and contact (`+0xb4`) arrays and on each
//! body's activation array (`+0x70`), some null, some clearing their own
//! entry, a contact listener sometimes rejecting the contact. Every
//! listener and the manager's removal are one stub, which logs its `ecx`,
//! argument, `esp` and return address. The lifted call runs with the stubs
//! answered in the interpreter; the model runs as a [`Commit`] that stops
//! at each stub, which the test answers on the model's memory before the
//! next advance. Registers, both logs and every byte outside the dead
//! stack must agree. The arm's tests add a stand-in contact listener
//! answered in Rust that makes effect calls (`commit::Step::Guest`), run in
//! place on the lifted side. Without the image the tests return.
#![cfg(feature = "differential")]

use ir::interp::{Cpu, FlatMemory};
use lifted::Code as _;
use lifted::image::{Image, Rng};
use sim_havok::commit::{self, Commit, Committed, Step};
use sim_havok::jacobian::Fpu;
use sim_havok::mem::{Journal, Words};

use crate::sim_havok_differential::first_difference;

const RAM: usize = 8 << 20;
const STACK: u32 = 0x007f_0000;
const EXIT: u32 = 0xffff_fffc;

/// Every listener slot and the manager's removal: thiscall, one
/// argument, `ret 4`.
const STUB: u32 = 0x0060_0fe0;
const LOG: u32 = 0x0075_f000;

/// The return sites of the removal's listener calls (`0x00318e60`'s world,
/// entity and constraint walks): a stub called there does not reject.
const REMOVAL_SITES: [u32; 3] = [0x0031_83e3, 0x0031_5db4, 0x0031_82d1];
/// A stub listener's `+0x04` bit: called from the removal on guest memory,
/// it points the constraint's island past guest memory, so the removal
/// declines after that call.
const UNLINK_STRANDS: u32 = 0x400;

const MANAGER: u32 = 0x0075_0000;
const M_VTABLE: u32 = 0x0075_0200;
const WORLD: u32 = 0x0075_0400;
const A: u32 = 0x0075_0800;
const B: u32 = 0x0075_0900;
const ISLANDS: u32 = 0x0075_1000;
const ENTITY_A: u32 = 0x0075_2000;
const ENTITY_B: u32 = 0x0075_2100;
const MOTION_A: u32 = 0x0075_2200;
const MOTION_B: u32 = 0x0075_2300;
const INPUT: u32 = 0x0075_2400;
const CONTACT: u32 = 0x0075_2500;
const POINTS: u32 = 0x0075_3000;
const PROPERTIES: u32 = 0x0075_3400;
const IDS: u32 = 0x0075_3800;
const ACTIVE: u32 = 0x0075_4000;
const INACTIVE: u32 = 0x0075_4100;
const QUEUE: u32 = 0x0075_4200;
const CONSTRAINTS: u32 = 0x0075_4400;
const MEMBERS: u32 = 0x0075_4800;
const LISTS: u32 = 0x0075_5000;
// Five list regions, including the world's contact list at LISTS + 0x400.
// The removal test appends its own listener beyond the seeded objects.
const LISTENERS: u32 = LISTS + 5 * 0x100;
const REMOVAL_LISTENER: u32 = LISTENERS + 16 * 0x20;
const L_VTABLE: u32 = 0x0075_5800;
const _: () = assert!(REMOVAL_LISTENER + 0x20 <= L_VTABLE);

/// The image's island vtable (`vt[+0x08]` `0x00315f60`) and a sphere
/// motion's (`vt[+0x58]` `0x003198b0`).
const ISLAND_VTABLE: u32 = 0x0041_4fd0;
const SPHERE_MOTION_VTABLE: u32 = 0x0041_43a8;
/// The three constraint classes' vtables in the image: `vt[+0x28]`
/// `0x0031bd90`, `0x00315720` and `0x003155f0`.
const CLASSES: [u32; 3] = [commit::CONSTRAINT_VTABLE, 0x0041_4d0c, 0x0041_4ce0];

struct Flat<'a>(&'a FlatMemory);

impl Words for Flat<'_> {
    fn get(&self, addr: u32) -> Option<u32> {
        self.0.read_u32(addr)
    }
}

fn word(m: &mut FlatMemory, a: u32, v: u32) {
    assert!(m.load(a, &v.to_le_bytes()));
}

fn byte(m: &mut FlatMemory, a: u32, v: u8) {
    m.bytes[a as usize] = v;
}

fn ram() -> Option<(&'static Image, FlatMemory)> {
    let image = Image::get()?;
    let mut ram = image.ram.clone();
    ram.bytes.truncate(RAM);
    ram.bytes.resize(RAM, 0);
    Some((image, ram))
}

fn code(image: &Image) -> lifted::Original {
    let mut code = image.original();
    for f in [
        0x318c10, 0x31be80, 0x31be20, 0x315f60, 0x3198b0, 0x318320, 0x315d20, 0x30d2b0, 0x316cf0, 0x30d160, 0x30ccd0, 0x318540, 0x318240,
        0x31bd90, 0x315720, 0x3155f0,
    ] {
        code.prime(f);
    }
    code
}

fn bits(r: &mut Rng, lo: f32, hi: f32) -> u32 {
    (lo + (r.u32() >> 8) as f32 / (1u32 << 24) as f32 * (hi - lo)).to_bits()
}

fn vector(r: &mut Rng, m: &mut FlatMemory, at: u32) {
    for k in 0..4 {
        word(m, at + 4 * k, bits(r, -2.0, 2.0));
    }
}

/// One rounding mode of each unit, every exception masked.
fn fpu(seed: u64) -> Fpu {
    Fpu { mxcsr: 0x1f80 | ((seed % 4) as u32) << 13, control: 0x027f | (((seed / 4) % 4) as u16) << 10 }
}

fn apply(m: &mut FlatMemory, j: Journal) {
    for (a, v) in j.finish() {
        word(m, a, v);
    }
}

/// The dead stack and the argument slots.
fn clear_frame(ms: [&mut FlatMemory; 2]) {
    for m in ms {
        m.bytes[(STACK - 0x1000) as usize..(STACK + 0x20) as usize].fill(0);
    }
}

/// The stub on either memory: `(ecx, argument, esp, return address)`
/// appended to [`LOG`]. A listener's `+0x04` says what else it does: bit 0
/// rejects the contact (its argument is the event), bit 1 clears the word
/// at its `+0x08` (its own entry). The manager has neither bit.
fn stub(m: &mut FlatMemory, this: u32, esp: u32) {
    let arg = m.read_u32(esp + 4).unwrap();
    let ret = m.read_u32(esp).unwrap();
    let n = m.read_u32(LOG).unwrap();
    for (k, v) in [this, arg, esp, ret].into_iter().enumerate() {
        word(m, LOG + 4 + 16 * n + 4 * k as u32, v);
    }
    word(m, LOG, n + 1);
    if this == MANAGER {
        return;
    }
    let does = m.read_u32(this + 4).unwrap();
    if does & 1 != 0 && !REMOVAL_SITES.contains(&ret) {
        word(m, arg + commit::event::REJECT, 1);
    }
    if does & 2 != 0 {
        let entry = m.read_u32(this + 8).unwrap();
        word(m, entry, 0);
    }
}

fn run(code: &mut lifted::Original, cpu: &mut Cpu, mem: &mut FlatMemory) {
    for _ in 0..2_000_000 {
        if cpu.eip == EXIT {
            return;
        }
        if cpu.eip == STUB {
            let sp = cpu.gpr[4];
            stub(mem, cpu.gpr[1], sp);
            cpu.eip = mem.read_u32(sp).unwrap();
            cpu.gpr[4] = sp + 8;
            continue;
        }
        if cpu.eip == FX_ENTRY {
            let sp = cpu.gpr[4];
            fx_lifted(mem, cpu.gpr[1], sp);
            cpu.eip = mem.read_u32(sp).unwrap();
            cpu.gpr[4] = sp + 8;
            continue;
        }
        lifted::code::step(code, cpu, mem).unwrap_or_else(|e| panic!("{e}"));
    }
    panic!("the lifted entry did not return");
}

/// A listener array at `list` of `count` entries, each null in one seed
/// of five, else listener `next` onwards; `reject` lets a listener reject.
fn listeners(r: &mut Rng, m: &mut FlatMemory, list: u32, count: u32, next: &mut u32, reject: bool) {
    word(m, list, list + 0x10);
    word(m, list + 4, count);
    word(m, list + 8, count + 1);
    for i in 0..count {
        let entry = list + 0x10 + 4 * i;
        if r.below(5) == 0 {
            word(m, entry, 0);
            continue;
        }
        let l = LISTENERS + 0x20 * *next;
        assert!(l < REMOVAL_LISTENER);
        *next += 1;
        word(m, entry, l);
        word(m, l, L_VTABLE);
        let clears = if r.below(3) == 0 { 2 } else { 0 };
        let rejects = if reject && r.below(2) == 0 { 1 } else { 0 };
        let does = clears | rejects;
        word(m, l + 4, does);
        word(m, l + 8, entry);
    }
}

/// A manager whose constraint (of class `class`) takes its first point.
fn first_world(r: &mut Rng, m: &mut FlatMemory, class: u32) {
    word(m, MANAGER, M_VTABLE);
    word(m, M_VTABLE + 8, STUB);
    word(m, MANAGER + commit::manager::WORLD, WORLD);
    let k = MANAGER + commit::manager::CONSTRAINT;
    word(m, k, class);
    word(m, k + 4, 0x1234_0003);
    word(m, k + 0x0c, ENTITY_A);
    word(m, k + 0x10, ENTITY_B);
    word(m, k + commit::constraint::FLAGS, r.u32());
    for (array, data, cap) in
        [(commit::constraint::POINTS, POINTS, 4), (commit::constraint::PROPERTIES, PROPERTIES, 4), (commit::constraint::ID_MAP, IDS, 8)]
    {
        word(m, k + array, data);
        word(m, k + array + 4, 0);
        word(m, k + array + 8, cap);
    }
    for i in 0..0x40 {
        word(m, POINTS + 4 * i, r.u32());
        word(m, PROPERTIES + 4 * i, r.u32());
    }
    word(m, A + commit::COLLIDABLE_PARENT, 0);
    word(m, A + commit::COLLIDABLE_ENTITY, ENTITY_A);
    word(m, B + commit::COLLIDABLE_PARENT, 0);
    word(m, B + commit::COLLIDABLE_ENTITY, ENTITY_B);
    let mut next = 0;
    for (e, motion, i) in [(ENTITY_A, MOTION_A, 0), (ENTITY_B, MOTION_B, 1)] {
        word(m, e + commit::entity::MOTION, motion);
        word(m, e + commit::entity::FRICTION, bits(r, 0.0, 1.0));
        word(m, e + commit::entity::RESTITUTION, bits(r, 0.0, 1.0));
        word(m, e + commit::entity::LISTENERS, 0);
        word(m, e + commit::entity::LISTENERS + 4, 0);
        let count = r.below(3);
        listeners(r, m, LISTS + 0x100 * (2 + i), count, &mut next, false);
        word(m, e + 0x70, LISTS + 0x100 * (2 + i) + 0x10);
        word(m, e + 0x74, count);
        word(m, e + 0x78, count + 1);
        word(m, motion, SPHERE_MOTION_VTABLE);
        word(m, motion + 0x2c, bits(r, 0.0, 2.0));
        for o in [0x40, 0x50, 0x70] {
            vector(r, m, motion + o);
        }
    }
    word(m, INPUT + commit::INPUT_RESTITUTION, bits(r, 0.0, 1.0));
    vector(r, m, CONTACT);
    word(m, CONTACT + 0x0c, bits(r, -0.1, 0.1));
    vector(r, m, CONTACT + 0x10);
    // The world's activation, constraint and contact listeners.
    for (list, at, count, reject) in [(LISTS, 0x78, r.below(3), false), (LISTS + 0x100, 0x60, r.below(3), false), (LISTS + 0x400, 0xb4, r.below(2), true)] {
        listeners(r, m, list, count, &mut next, reject);
        let data = m.read_u32(list).unwrap();
        word(m, WORLD + at, data);
        word(m, WORLD + at + 4, count);
    }
    for slot in [0, 4, 8] {
        word(m, L_VTABLE + slot, STUB);
    }
    // The islands: 0 is the fixed one.
    let island = |i: u32| ISLANDS + 0x100 * i;
    let a = r.below(2);
    let b = r.below(3);
    word(m, ENTITY_A + 0x44, island(a));
    word(m, ENTITY_B + 0x44, island(b));
    word(m, WORLD + 0x2c, island(0));
    let mut inactive = Vec::new();
    for i in 0..3 {
        let at = island(i);
        word(m, at, ISLAND_VTABLE);
        for o in [0x08, 0x0c, 0x10, 0x18] {
            word(m, at + o, r.below(0x400));
        }
        let active = r.below(2) == 0;
        byte(m, at + 0x29, u8::from(active));
        word(m, at + 0x24, if active { r.below(3) } else { inactive.len() as u32 });
        if !active {
            inactive.push(at);
        }
        word(m, at + 0x34, r.u32());
        word(m, at + 0x38, r.u32());
        byte(m, at + 0x30, 1);
        let members = 1 + r.below(2);
        word(m, at + 0x3c, MEMBERS + 0x10 * i);
        word(m, at + 0x40, members);
        word(m, MEMBERS + 0x10 * i, ENTITY_A);
        word(m, MEMBERS + 0x10 * i + 4, ENTITY_B);
        let c = r.below(3);
        word(m, at + 0x58, CONSTRAINTS + 0x100 * i);
        word(m, at + 0x5c, c);
        word(m, at + 0x60, c + 2);
    }
    let active = r.below(3);
    word(m, WORLD + 0x08, ACTIVE);
    word(m, WORLD + 0x0c, active);
    word(m, WORLD + 0x10, active + 2);
    for (i, at) in inactive.iter().enumerate() {
        word(m, INACTIVE + 4 * i as u32, *at);
    }
    word(m, WORLD + 0x14, INACTIVE);
    word(m, WORLD + 0x18, inactive.len() as u32);
    let queued = r.below(3);
    word(m, WORLD + 0x20, QUEUE);
    word(m, WORLD + 0x24, queued);
    word(m, WORLD + 0x28, queued + 2);
    word(m, LOG, 0);
}

fn args() -> commit::Args {
    commit::Args { manager: MANAGER, a: A, b: B, input: INPUT, contact: CONTACT, esp: STACK, eax: B, ebx: 0x1111, ebp: 0x2222, esi: 0x3333, edi: 0x4444 }
}

fn stack(m: &mut FlatMemory) {
    for (i, v) in [EXIT, A, B, INPUT, CONTACT].into_iter().enumerate() {
        word(m, STACK + 4 * i as u32, v);
    }
}

/// Every listener and the removal are the guest's.
struct Guest;

impl commit::Calls for Guest {
    fn world_add(&mut self, _: &mut Journal, _: u32, _: u32, _: u32) -> Result<(), commit::Fallback> {
        unreachable!("the commit walks its world add")
    }
    fn reserve(&mut self, j: &mut Journal, array: u32, capacity: u32, bytes: u32, _: u32) -> Result<(), commit::Fallback> {
        commit::grow_array(j, array, Some(capacity), bytes)
    }
    fn expand(&mut self, j: &mut Journal, array: u32, bytes: u32, _: u32) -> Result<(), commit::Fallback> {
        commit::grow_array(j, array, None, bytes)
    }
    fn listener(&mut self, _: &mut Journal, _: u32, _: u32, _: u32) -> Result<(), commit::Fallback> {
        unreachable!("no listener is answered in Rust")
    }
    fn remove(&mut self, _: &mut Journal, _: u32, _: u32, _: u32) -> Result<u32, commit::Fallback> {
        unreachable!("the removal is the guest's")
    }
    fn answers(&mut self, _: &Journal, _: u32) -> bool {
        false
    }
    fn answers_removal(&mut self, _: &Journal, _: u32) -> bool {
        false
    }
}

/// The model to the end: each call out answered by [`stub`] on `m`.
/// Returns how it ended and how many calls out it made.
fn drive(m: &mut FlatMemory, fpu: Fpu, why: &str) -> (Committed, u32) {
    let mut c = Commit::new(args());
    let mut calls = 0;
    loop {
        let before = m.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let step = c.advance(&mut j, fpu, &mut Guest).unwrap_or_else(|f| panic!("{why}: declined {f:?} after {calls} calls"));
        apply(m, j);
        match step {
            Step::Done(done) => return (done, calls),
            Step::Call(call) => {
                assert_eq!(m.read_u32(call.esp), Some(call.ret), "{why}: the return address");
                assert_eq!(m.read_u32(call.esp + 4), Some(call.arg), "{why}: the argument");
                assert_eq!(call.target, STUB, "{why}: the target");
                stub(m, call.this, call.esp);
            }
            Step::Remove(call) => {
                assert_eq!(call.this, MANAGER, "{why}: the removal's manager");
                stub(m, call.this, call.esp);
                // The stub leaves eax as the call found it: the vtable.
                return (c.removed(m.read_u32(MANAGER).unwrap()), calls + 1);
            }
            // Only a listener answered in Rust stops inside itself
            // (`sim_havok_halo_hold_differential`, the resumed release).
            Step::Guest(call) => panic!("{why}: a guest call inside a listener no one answers in Rust: {call:x?}"),
        }
        calls += 1;
    }
}

/// A first point of each constraint class, through its island's
/// activation and every listener walk: the stubs see the same calls (in
/// order, with the same `esp` and return address), the registers and
/// every byte outside the dead stack equal the lifted call's, under every
/// rounding mode.
#[test]
fn the_first_point_and_its_listeners_match_the_lifted_call() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    let (mut called, mut rejected, mut classes) = (0, 0, [0; 3]);
    for seed in 0..384u64 {
        let mut r = Rng(0x318c_7000 + seed);
        let mut mem = base.clone();
        let class = (seed % 3) as usize;
        first_world(&mut r, &mut mem, CLASSES[class]);
        stack(&mut mem);
        let fpu = fpu(seed);
        let why = format!("seed {seed} class {class} {fpu:x?}");
        let mut expected = mem.clone();
        let (done, calls) = drive(&mut expected, fpu, &why);
        let mut cpu = lifted::cpu::to_interp(&{
            let mut abi = runtime::CpuAbi { eax: B, ecx: MANAGER, ebx: 0x1111, ebp: 0x2222, esi: 0x3333, edi: 0x4444, esp: STACK, mxcsr: fpu.mxcsr, ..runtime::CpuAbi::default() };
            abi.x87.control = fpu.control;
            abi
        });
        cpu.eip = commit::ADD;
        run(&mut code, &mut cpu, &mut mem);
        let after = lifted::cpu::from_interp(&cpu);
        match done {
            Committed::Added { eax, ecx, edx } => assert_eq!((after.eax, after.ecx, after.edx), (eax, ecx, edx), "{why}: added"),
            Committed::Rejected { eax } => {
                assert_eq!(after.eax, eax, "{why}: rejected");
                rejected += 1;
            }
            Committed::Full { .. } => panic!("{why}: a first point is never full"),
        }
        assert_eq!((after.ebx, after.ebp, after.esi, after.edi, after.esp), (0x1111, 0x2222, 0x3333, 0x4444, STACK + 0x14), "{why}: kept, ret 0x10");
        clear_frame([&mut mem, &mut expected]);
        assert_eq!(first_difference(&mem, &expected), None, "{why}: first different byte");
        called += u32::from(calls > 0);
        classes[class] += 1;
    }
    assert!(called > 200 && rejected > 16, "called {called} rejected {rejected}");
    assert!(classes.iter().all(|&n| n == 128), "{classes:?}");
}

/// A full manager (more than 250 properties) answered by Halo's
/// `PointCalls::add`: the entry's own exit, eax the caller's B with
/// `0xffff` in the low half, as the lifted call leaves it.
#[test]
fn a_full_manager_returns_the_entry_eax_as_the_lifted_call() {
    use sim_havok::manifold::PointCalls;
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    for seed in 0..8u64 {
        let mut r = Rng(0x318c_7f00 + seed);
        let mut mem = base.clone();
        first_world(&mut r, &mut mem, CLASSES[0]);
        word(&mut mem, M_VTABLE + 4, commit::ADD);
        word(&mut mem, MANAGER + commit::manager::PROPERTIES, 251 + r.below(4));
        stack(&mut mem);
        let fpu = fpu(seed);
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let eax = sim_havok::halo::calls::Halo::new(fpu).add(&mut j, MANAGER, [A, B, INPUT, CONTACT], STACK).unwrap();
        let mut cpu = lifted::cpu::to_interp(&{
            let mut abi = runtime::CpuAbi { eax: B, ecx: MANAGER, esp: STACK, mxcsr: fpu.mxcsr, ..runtime::CpuAbi::default() };
            abi.x87.control = fpu.control;
            abi
        });
        cpu.eip = commit::ADD;
        run(&mut code, &mut cpu, &mut mem);
        assert_eq!(lifted::cpu::from_interp(&cpu).eax, eax, "seed {seed}");
        assert_eq!(eax, B | 0xffff, "seed {seed}");
    }
}

/// On one journal a call out is the commit's `first`; a constraint
/// class outside the three is too, before anything is written.
#[test]
fn a_call_out_on_one_journal_is_first() {
    let Some((_, base)) = ram() else { return };
    let mut seen = 0;
    for seed in 0..64u64 {
        let mut r = Rng(0x318c_7e00 + seed);
        let mut mem = base.clone();
        first_world(&mut r, &mut mem, CLASSES[(seed % 3) as usize]);
        stack(&mut mem);
        let mut probe = mem.clone();
        let (_, calls) = drive(&mut probe, fpu(seed), &format!("seed {seed}"));
        let view = Flat(&mem);
        let mut j = Journal::new(&view);
        let got = commit::add(&mut j, &args(), fpu(seed), &mut Guest);
        if calls > 0 {
            assert_eq!(got, Err(commit::Fallback::First), "seed {seed}");
            seen += 1;
        } else {
            assert!(got.is_ok(), "seed {seed}: {got:?}");
        }
    }
    assert!(seen > 0);
    let mut r = Rng(0x318c_7d00);
    let mut mem = base.clone();
    first_world(&mut r, &mut mem, 0x0075_5900);
    let view = Flat(&mem);
    let mut j = Journal::new(&view);
    assert_eq!(commit::world_add(&mut j, WORLD, MANAGER + commit::manager::CONSTRAINT), Err(commit::Fallback::First));
}

// The arm (`engine::sim_physics::contact_commit::Drive`, docs/engine/sim-havok/havok-convex.md,
// "The commit arm") on the same managers: it stores each advance into guest
// memory, leaves each guest call at retail's esp with ecx and its argument
// set, and returns with the registers the call leaves.

use engine::sim_physics::contact_commit::{Drive, Next};
use engine::sim_physics::parity;

fn guest(m: &FlatMemory) -> runtime::Guest {
    let mut g = runtime::Guest::new();
    g.map_zeroed(0, RAM as u32, runtime::guest::Permissions::RW).unwrap();
    g.write_bytes(0, &m.bytes, 1).unwrap();
    g
}

fn flat(g: &runtime::Guest, base: &FlatMemory) -> FlatMemory {
    let start = g.mappings()[0].physical_start as usize;
    FlatMemory { bytes: g.physical_ram()[start..start + RAM].to_vec(), ..base.clone() }
}

/// [`stub`] on guest memory: the callee the runtime would enter, with
/// `ret 4` (esp past the return address and the argument). eax is left as
/// the call found it: the manager's vtable for the removal.
fn stub_guest(g: &mut runtime::Guest, cpu: &mut runtime::CpuAbi, esp: u32) {
    let this = cpu.ecx;
    let get = |g: &runtime::Guest, a: u32| g.u32(a).unwrap();
    let arg = get(g, esp + 4);
    let ret = get(g, esp);
    let n = get(g, LOG);
    for (k, v) in [this, arg, esp, ret].into_iter().enumerate() {
        g.set_u32(LOG + 4 + 16 * n + 4 * k as u32, v).unwrap();
    }
    g.set_u32(LOG, n + 1).unwrap();
    if this == MANAGER {
        cpu.eax = get(g, MANAGER);
    } else {
        let does = get(g, this + 4);
        if does & 1 != 0 && !REMOVAL_SITES.contains(&ret) {
            g.set_u32(arg + commit::event::REJECT, 1).unwrap();
        }
        if does & UNLINK_STRANDS != 0 && REMOVAL_SITES.contains(&ret) {
            g.set_u32(MANAGER + commit::manager::CONSTRAINT + 0x14, PAST_RAM).unwrap();
        }
        if does & 2 != 0 {
            let entry = get(g, this + 8);
            g.set_u32(entry, 0).unwrap();
        }
    }
    cpu.esp = esp + 8;
}

fn entry_cpu(fpu: Fpu) -> runtime::CpuAbi {
    let mut abi = runtime::CpuAbi { eax: B, ecx: MANAGER, ebx: 0x1111, ebp: 0x2222, esi: 0x3333, edi: 0x4444, esp: STACK, mxcsr: fpu.mxcsr, ..runtime::CpuAbi::default() };
    abi.x87.control = fpu.control;
    abi
}

/// The arm to its return on guest memory, each guest call answered by
/// [`stub_guest`] (a listener or the removal) or [`fx_guest`] (an effect
/// call inside the [`fx_walk`] listener, answered in Rust) as the runtime
/// would make it. How it ended and the guest calls it made.
fn drive_arm(g: &mut runtime::Guest, cpu: &mut runtime::CpuAbi, why: &str) -> (Committed, u32) {
    let (mut drive, mut next) = Drive::begin_with(cpu, g, Some(effect_listener_descriptor())).unwrap_or_else(|f| panic!("{why}: declined {f:?}"));
    assert_eq!(drive.target, EXIT, "{why}: the return address");
    loop {
        match next {
            Next::Done(done) => return (done, drive.calls),
            Next::Call(call) => {
                assert_eq!((cpu.esp, cpu.ecx), (call.esp + 4, call.this), "{why}: esp and ecx at the call");
                assert_eq!(g.u32(call.esp).unwrap(), call.ret, "{why}: retail's return address");
                assert_eq!(g.u32(call.esp + 4).unwrap(), call.arg, "{why}: the argument");
                assert_eq!(call.target, STUB, "{why}: the target");
                // The runtime pushes its token where retail's return is.
                cpu.esp = call.esp;
                stub_guest(g, cpu, call.esp);
                // The callee leaves the callee-saved registers as it found
                // them and scratches the rest.
                cpu.ecx = 0xdead_0001;
                cpu.edx = 0xdead_0002;
                next = drive.resume(cpu, g).unwrap_or_else(|f| panic!("{why}: declined {f:?} after {} calls", drive.calls));
            }
            Next::Guest(call) => {
                fx_guest(g, cpu, call, why);
                next = drive.resume(cpu, g).unwrap_or_else(|f| panic!("{why}: declined {f:?} after {} calls", drive.calls));
            }
        }
    }
}

/// A first point of each constraint class through the arm, with every
/// activation, constraint and contact listener and the removal a guest
/// call: the stubs see the same calls as the lifted call's (in order, with
/// the same `esp` and return address), and the registers and every byte
/// outside the dead stack equal the lifted call's, under every rounding
/// mode.
#[test]
fn the_arm_drives_its_guest_calls_as_the_lifted_call() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    let (mut called, mut rejected) = (0, 0);
    for seed in 0..192u64 {
        let mut r = Rng(0x318c_6000 + seed);
        let mut mem = base.clone();
        first_world(&mut r, &mut mem, CLASSES[(seed % 3) as usize]);
        stack(&mut mem);
        let fpu = fpu(seed);
        let why = format!("seed {seed} {fpu:x?}");
        let mut g = guest(&mem);
        let mut regs = entry_cpu(fpu);
        let (done, calls) = drive_arm(&mut g, &mut regs, &why);
        let mut cpu = lifted::cpu::to_interp(&entry_cpu(fpu));
        cpu.eip = commit::ADD;
        run(&mut code, &mut cpu, &mut mem);
        let after = lifted::cpu::from_interp(&cpu);
        match done {
            Committed::Added { .. } => assert_eq!((regs.eax, regs.ecx, regs.edx), (after.eax, after.ecx, after.edx), "{why}: added"),
            Committed::Rejected { .. } => {
                assert_eq!(regs.eax, after.eax, "{why}: rejected");
                rejected += 1;
            }
            Committed::Full { .. } => panic!("{why}: a first point is never full"),
        }
        assert_eq!((regs.ebx, regs.ebp, regs.esi, regs.edi, regs.esp), (0x1111, 0x2222, 0x3333, 0x4444, STACK + 0x14), "{why}: kept, ret 0x10");
        let mut model = flat(&g, &base);
        clear_frame([&mut mem, &mut model]);
        assert_eq!(first_difference(&mem, &model), None, "{why}: first different byte");
        called += u32::from(calls > 0);
    }
    assert!(called > 100 && rejected > 8, "called {called} rejected {rejected}");
}

/// A constraint class outside the three: the kernel declines before any
/// store or guest call, so the arm writes nothing, counts the decline by
/// reason and on the arm, and leaves the call to the lifted body.
#[test]
fn a_decline_before_any_guest_call_leaves_the_call_to_the_lifted_body() {
    let Some((_, base)) = ram() else { return };
    let mut r = Rng(0x318c_6f00);
    let mut mem = base.clone();
    first_world(&mut r, &mut mem, 0x0075_5900);
    stack(&mut mem);
    let mut g = guest(&mem);
    let mut cpu = entry_cpu(fpu(0));
    let index = commit::Fallback::ALL.iter().position(|f| *f == commit::Fallback::First).unwrap();
    let before = commit::fallbacks()[index].1;
    let declined = parity::status()[parity::index::CONTACT_COMMIT].3;
    assert!(parity::commit_begin(&mut cpu, &mut g).is_none());
    assert!(commit::fallbacks()[index].1 > before, "counted by reason");
    assert!(parity::status()[parity::index::CONTACT_COMMIT].3 > declined, "counted on the arm");
    assert_eq!((cpu.esp, cpu.ecx, cpu.eax), (STACK, MANAGER, B), "the registers are the guest's");
    assert!(flat(&g, &base).bytes == mem.bytes, "nothing written");
}

// A contact listener answered in Rust that makes effect calls
// (`commit::Step::Guest`), as Halo's `0x00277a00` does under its holds: the
// stand-in [`fx_walk`] reads the listener and the event, calls the
// effect code once or twice in one of the seven callees' conventions
// ([`convention`], checked against each prologue in the lifted code) and
// reads back what each call returned and stored, the frame-pointer
// callees through its frame. On the lifted
// side the listener's slot is [`FX_ENTRY`], run in place with each effect
// call made at once ([`Direct`]); in the arm it is a resumable listener
// ([`Listener`]) whose effect calls the test makes as the runtime would
// ([`fx_guest`]), reading the callee's inputs from the registers and the
// stack the arm set.

use engine::sim_physics::contact_commit::Listener;
use engine::sim_physics::parity::CommitNext;
use sim_havok::commit::GuestCall;
use sim_havok::halo::Fallback as HaloFallback;
use sim_havok::halo::activity_hold::{Calls as HoldCalls, Frame};

/// The stand-in listener's `vt[+0x00]`, its vtable and the listener.
const FX_ENTRY: u32 = 0x0060_0fc0;
const FX_VTABLE: u32 = 0x0075_5b00;
const FX_LISTENER: u32 = 0x0075_5c00;
/// The return address of the listener's effect call `n` is `FX_RET + n`.
const FX_RET: u32 = 0x0060_0f00;
/// The effect stub's log (count, then one entry of [`LOG_WORDS`] words a
/// call) and the word it stores for the listener to read back.
const FX_LOG: u32 = 0x0075_e000;
const FX_OUT: u32 = 0x0075_dff0;
const LOG_WORDS: u32 = 16;
/// The effect callees the stand-in calls.
const ADOPT: u32 = 0x0018_a6c0;
const DESTROY: u32 = 0x0017_7260;
const UPDATE: u32 = 0x0017_b030;
const SPAWN: u32 = 0x0017_5fa0;
const ATTACH: u32 = 0x0018_9650;
const CONTACT_EFFECT: u32 = 0x0022_84c0;
const GEOMETRY: u32 = 0x0022_7af0;
/// The listener's `+0x04`: the effect calls (1 or 2) in the low bits; it
/// rejects the contact; it reads a word past guest memory after its first
/// effect call; which callees it calls (`mode << MODE`, [`fx_walk`]).
const REJECTS: u32 = 0x100;
const STRANDS: u32 = 0x200;
const MODE: u32 = 12;
const PAST_RAM: u32 = 0x0100_0000;

/// What each effect callee reads, from its prologue in the lifted code:
/// the registers (in this order) and the stack arguments its `ret` pops.
/// `0x0017b030` reads xmm0's low lane (`0x0017b0c9`) besides ecx and eax;
/// `0x00177260`'s body is not in the lifted source, and its callers set edi.
fn convention(target: u32) -> (Vec<&'static str>, u32) {
    match target {
        // `or eax, -1` first: the handle is esi.
        ADOPT => (vec!["esi"], 1),
        DESTROY => (vec!["edi"], 1),
        UPDATE => (vec!["ecx", "eax", "xmm0"], 3),
        SPAWN => (vec![], 1),
        ATTACH => (vec!["eax"], 1),
        CONTACT_EFFECT => (vec!["ecx"], 10),
        GEOMETRY => (vec!["eax", "edi"], 8),
        t => panic!("an effect call to {t:#x}"),
    }
}

/// One effect call as its callee sees it: the target, its registers in
/// [`convention`] order, its stack arguments.
struct Effect {
    target: u32,
    regs: Vec<u32>,
    args: Vec<u32>,
}

/// Guest memory as the effect stub sees it.
trait Bus {
    fn rd(&self, a: u32) -> u32;
    fn wr(&mut self, a: u32, v: u32);
}

impl Bus for runtime::Guest {
    fn rd(&self, a: u32) -> u32 {
        self.u32(a).unwrap()
    }
    fn wr(&mut self, a: u32, v: u32) {
        self.set_u32(a, v).unwrap();
    }
}

/// The lifted side's memory: the journal, with the hold's frame over it
/// when the call takes pointers into it.
struct Model<'a, 'b> {
    j: &'a mut Journal<'b>,
    f: Option<&'a mut Frame>,
}

impl Bus for Model<'_, '_> {
    fn rd(&self, a: u32) -> u32 {
        match &self.f {
            Some(f) => f.read(&*self.j, a).unwrap(),
            None => self.j.get(a).unwrap(),
        }
    }
    fn wr(&mut self, a: u32, v: u32) {
        match &mut self.f {
            Some(f) => f.write(self.j, a, v).unwrap(),
            None => self.j.put(a, v).unwrap(),
        }
    }
}

/// `words` words at `at` folded into `fold`.
fn fold_in(fold: &mut u32, bus: &dyn Bus, at: u32, words: u32) {
    for k in 0..words {
        *fold = fold.rotate_left(3) ^ bus.rd(at + 4 * k);
    }
}

/// The effect callee on either side: logs the target, its registers and
/// its stack arguments; reads and writes through the pointers it is given
/// as the callee's kind does; stores [`FX_OUT`]; returns the entry's
/// number (al alternating for `0x0017b030`'s bool).
fn fx(bus: &mut dyn Bus, e: &Effect) -> u32 {
    let n = bus.rd(FX_LOG);
    let mut fold = 0u32;
    let out = |n: u32, k: u32| 0x0100_0193u32.wrapping_mul(n + 1) ^ k.wrapping_mul(0x9e37_79b1);
    match e.target {
        UPDATE => {
            fold_in(&mut fold, bus, e.regs[1], 3);
            fold_in(&mut fold, bus, e.args[1], 2);
            bus.wr(e.args[2], out(n, 1));
        }
        SPAWN => {
            fold_in(&mut fold, bus, e.args[0], 4);
            bus.wr(e.args[0] + 0x10, out(n, 2));
        }
        ATTACH => {
            fold_in(&mut fold, bus, e.regs[0], 3);
            fold_in(&mut fold, bus, e.args[0], 2);
            bus.wr(e.args[0] + 0x0c, out(n, 3));
        }
        CONTACT_EFFECT => {
            fold_in(&mut fold, bus, e.args[0], 3);
            for (k, &p) in e.args[4..6].iter().enumerate() {
                if p != 0 {
                    bus.wr(p, out(n, 4 + k as u32));
                }
            }
        }
        GEOMETRY => {
            for (k, p) in [e.regs[0], e.regs[1], e.args[3]].into_iter().enumerate() {
                bus.wr(p, out(n, 6 + k as u32));
            }
        }
        _ => {}
    }
    let at = FX_LOG + 4 + 4 * LOG_WORDS * n;
    let words: Vec<u32> = [e.target, fold].into_iter().chain(e.regs.iter().copied()).chain(e.args.iter().copied()).collect();
    assert!(words.len() as u32 <= LOG_WORDS);
    for (k, v) in words.into_iter().enumerate() {
        bus.wr(at + 4 * k as u32, v);
    }
    bus.wr(FX_LOG, n + 1);
    bus.wr(FX_OUT, fold ^ out(n, 0));
    0x5500_0000 | n
}

fn rd(j: &Journal, a: u32) -> Result<u32, HaloFallback> {
    j.get(a).ok_or(HaloFallback::Memory)
}

fn wr(j: &mut Journal, a: u32, v: u32) -> Result<(), HaloFallback> {
    j.put(a, v).ok_or(HaloFallback::Memory)
}

/// The stand-in contact listener, thiscall `(event)`: a word of the
/// listener and the event's ID to `+0x0c`; then each effect call, its
/// site named first, what it returned and stored folded in and kept at
/// `+0x10 + 4 n`; then the reject. Its frame (`activity_hold::Frame`,
/// below its entry) holds what the frame-pointer callees read and write.
///
/// | Mode | First call | Second call |
/// |---|---|---|
/// | 0 | `0x0018a6c0` (esi) | `0x00177260` (edi) |
/// | 1 | `0x0017b030` (ecx, eax, xmm0, three arguments) | the same |
/// | 2 | `0x00175fa0` (a frame pointer) | `0x00189650` (eax and a frame pointer) |
/// | 3 | `0x002284c0` (ecx, ten arguments) | `0x00227af0` (eax, edi, eight arguments) |
fn fx_walk(j: &mut Journal, fpu: Fpu, calls: &mut dyn HoldCalls, this: u32, event: u32, esp: u32) -> Result<(), HaloFallback> {
    let does = rd(j, this + 4)?;
    let mode = does >> MODE & 3;
    let mut acc = rd(j, this + 8)? ^ (rd(j, event)? & 0xffff);
    wr(j, this + 0x0c, acc)?;
    let mut f = Frame::at(esp - 0x200);
    let base = f.base();
    for off in (0x10..0xd0).step_by(4) {
        f.put(base + off, acc.rotate_left(off) ^ off)?;
    }
    for n in 0..does & 3 {
        // Ten arguments at most, then the return address, below the frame.
        calls.site(base - 0x30, FX_RET + n);
        let (eax, back) = match (mode, n) {
            (0, 0) => (calls.adopt_effect(j, fpu, acc | 1, this)?, None),
            (0, _) => {
                calls.destroy_effect(j, fpu, acc, 1)?;
                (0, None)
            }
            (1, _) => {
                let alive = calls.update_effect(j, &mut f, fpu, acc, base + 0x20, acc ^ 0x3f80_0000, [acc, base + 0x30, base + 0x40])?;
                (u32::from(alive), Some(base + 0x40))
            }
            (2, 0) => (calls.spawn_effect(j, &mut f, fpu, base + 0x10)?, Some(base + 0x20)),
            (2, _) => {
                calls.attach_effect(j, &mut f, fpu, base + 0x60, base + 0x90)?;
                (0, Some(base + 0x9c))
            }
            (_, 0) => {
                let args = [base + 0x20, acc & 0xffff, 7, acc, base + 0x50, base + 0x54, 0, 0, 0, 0];
                calls.contact_effects(j, &mut f, fpu, acc, args)?;
                (0, Some(base + 0x54))
            }
            (_, _) => {
                let args = [acc, 1, 2, base + 0x80, base + 0x90, base + 0xa0, base + 0xb0, 3];
                calls.contact_geometry(j, &mut f, fpu, base + 0x60, base + 0x70, args)?;
                (0, Some(base + 0x80))
            }
        };
        if does & STRANDS != 0 {
            rd(j, PAST_RAM)?;
        }
        acc = acc.wrapping_add(eax).rotate_left(5) ^ rd(j, FX_OUT)?;
        if let Some(at) = back {
            acc ^= f.get(at)?;
        }
        wr(j, this + 0x10 + 4 * n, acc)?;
    }
    if does & REJECTS != 0 {
        wr(j, event + commit::event::REJECT, 1)?;
    }
    Ok(())
}

fn effect_listener_descriptor() -> Listener {
    Listener { entry: FX_ENTRY, walk: fx_walk }
}

/// The lifted side's effect calls: each made at once on the journal (and
/// the frame), its inputs where its convention puts them.
struct Direct;

fn direct(j: &mut Journal, f: Option<&mut Frame>, target: u32, regs: &[u32], args: &[u32]) -> u32 {
    fx(&mut Model { j, f }, &Effect { target, regs: regs.to_vec(), args: args.to_vec() })
}

impl HoldCalls for Direct {
    fn adopt_effect(&mut self, j: &mut Journal, _: Fpu, handle: u32, owner: u32) -> Result<u32, HaloFallback> {
        Ok(direct(j, None, ADOPT, &[handle], &[owner]))
    }
    fn destroy_effect(&mut self, j: &mut Journal, _: Fpu, handle: u32, arg: u32) -> Result<(), HaloFallback> {
        direct(j, None, DESTROY, &[handle], &[arg]);
        Ok(())
    }
    fn update_effect(&mut self, j: &mut Journal, f: &mut Frame, _: Fpu, effect: u32, vector: u32, level: u32, args: [u32; 3]) -> Result<bool, HaloFallback> {
        Ok(direct(j, Some(f), UPDATE, &[effect, vector, level], &args) & 0xff != 0)
    }
    fn spawn_effect(&mut self, j: &mut Journal, f: &mut Frame, _: Fpu, request: u32) -> Result<u32, HaloFallback> {
        Ok(direct(j, Some(f), SPAWN, &[], &[request]))
    }
    fn attach_effect(&mut self, j: &mut Journal, f: &mut Frame, _: Fpu, block: u32, record: u32) -> Result<(), HaloFallback> {
        direct(j, Some(f), ATTACH, &[block], &[record]);
        Ok(())
    }
    fn contact_effects(&mut self, j: &mut Journal, f: &mut Frame, _: Fpu, entry: u32, args: [u32; 10]) -> Result<(), HaloFallback> {
        direct(j, Some(f), CONTACT_EFFECT, &[entry], &args);
        Ok(())
    }
    fn contact_geometry(&mut self, j: &mut Journal, f: &mut Frame, _: Fpu, out_a: u32, out_b: u32, args: [u32; 8]) -> Result<(), HaloFallback> {
        direct(j, Some(f), GEOMETRY, &[out_a, out_b], &args);
        Ok(())
    }
}

/// The stand-in listener in the lifted run, at its entry `esp`.
fn fx_lifted(m: &mut FlatMemory, this: u32, esp: u32) {
    let event = m.read_u32(esp + 4).unwrap();
    let before = m.clone();
    let view = Flat(&before);
    let mut j = Journal::new(&view);
    fx_walk(&mut j, Fpu { mxcsr: 0x1f80, control: 0x027f }, &mut Direct, this, event, esp).unwrap();
    apply(m, j);
}

/// An effect call the arm left at `call`, made as the runtime would: the
/// return token where retail's return address is; the callee reading the
/// registers its prologue reads ([`convention`]) and the stack arguments
/// its `ret` pops; eax its result, ecx and edx scratched.
fn fx_guest(g: &mut runtime::Guest, cpu: &mut runtime::CpuAbi, call: GuestCall, why: &str) {
    assert_eq!(cpu.esp, call.esp + 4, "{why}: esp at the effect call");
    assert_eq!(g.u32(call.esp).unwrap(), call.ret, "{why}: the effect call's return address");
    assert!(call.ret == FX_RET || call.ret == FX_RET + 1, "{why}: the site named: {call:x?}");
    let (names, argc) = convention(call.target);
    assert_eq!(call.pop, 4 * argc, "{why}: {:#x} pops {argc} arguments", call.target);
    let regs = names
        .iter()
        .map(|&r| match r {
            "eax" => cpu.eax,
            "ecx" => cpu.ecx,
            "edi" => cpu.edi,
            "esi" => cpu.esi,
            "xmm0" => u32::from_le_bytes(cpu.xmm[0][..4].try_into().unwrap()),
            _ => unreachable!(),
        })
        .collect();
    cpu.esp = call.esp;
    let args = (0..argc).map(|k| g.u32(call.esp + 4 + 4 * k).unwrap()).collect();
    cpu.eax = fx(g, &Effect { target: call.target, regs, args });
    cpu.ecx = 0xdead_0001;
    cpu.edx = 0xdead_0002;
    cpu.esp = call.esp + 4 + call.pop;
}

/// The stand-in listener appended to the world's contact listeners (so
/// the walk, last to first, calls it first), its `+0x04` `does`.
fn fx_listener(r: &mut Rng, m: &mut FlatMemory, does: u32) {
    word(m, FX_VTABLE, FX_ENTRY);
    word(m, FX_LISTENER, FX_VTABLE);
    word(m, FX_LISTENER + 4, does);
    word(m, FX_LISTENER + 8, r.u32());
    let data = m.read_u32(WORLD + 0xb4).unwrap();
    let count = m.read_u32(WORLD + 0xb8).unwrap();
    word(m, data + 4 * count, FX_LISTENER);
    word(m, WORLD + 0xb8, count + 1);
    word(m, FX_LOG, 0);
}

/// A first point of each class whose world contact walk meets the
/// stand-in listener making one or two effect calls in each of its four
/// modes (every effect callee's convention: xmm0 for `0x0017b030`, frame
/// pointers for `0x00175fa0`, `0x00189650`, `0x002284c0` and `0x00227af0`),
/// sometimes rejecting the contact so the removal follows them, among stub
/// listeners: through the arm every effect call is a `Next::Guest` with
/// the registers and stack arguments its callee's prologue reads, its eax and stores reach the
/// listener's replay, and the registers and every byte outside the dead
/// stack (the effect log, the words the listener kept) equal the lifted
/// call's with the listener run in place.
#[test]
fn the_arm_runs_the_effect_calls_inside_a_rust_listener_as_the_lifted_call() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    let (mut made, mut rejected) = ([[0u32; 2]; 4], 0);
    for seed in 0..96u64 {
        let mut r = Rng(0x318c_5000 + seed);
        let mut mem = base.clone();
        first_world(&mut r, &mut mem, CLASSES[(seed % 3) as usize]);
        let effects = 1 + ((seed / 3) % 2) as u32;
        let mode = ((seed / 6) % 4) as u32;
        let rejects = if r.below(4) == 0 { REJECTS } else { 0 };
        fx_listener(&mut r, &mut mem, effects | rejects | mode << MODE);
        stack(&mut mem);
        let fpu = fpu(seed);
        let why = format!("seed {seed} mode {mode} {effects} effect calls {fpu:x?}");
        let mut g = guest(&mem);
        let mut regs = entry_cpu(fpu);
        let (done, calls) = drive_arm(&mut g, &mut regs, &why);
        assert_eq!(g.u32(FX_LOG).unwrap(), effects, "{why}: the effect calls made");
        assert!(calls >= effects, "{why}: {calls} guest calls");
        let mut cpu = lifted::cpu::to_interp(&entry_cpu(fpu));
        cpu.eip = commit::ADD;
        run(&mut code, &mut cpu, &mut mem);
        let after = lifted::cpu::from_interp(&cpu);
        match done {
            Committed::Added { .. } => assert_eq!((regs.eax, regs.ecx, regs.edx), (after.eax, after.ecx, after.edx), "{why}: added"),
            Committed::Rejected { .. } => {
                assert_eq!(regs.eax, after.eax, "{why}: rejected");
                rejected += 1;
            }
            Committed::Full { .. } => panic!("{why}: a first point is never full"),
        }
        assert_eq!((regs.ebx, regs.ebp, regs.esi, regs.edi, regs.esp), (0x1111, 0x2222, 0x3333, 0x4444, STACK + 0x14), "{why}: kept, ret 0x10");
        let mut model = flat(&g, &base);
        clear_frame([&mut mem, &mut model]);
        assert_eq!(first_difference(&mem, &model), None, "{why}: first different byte");
        made[mode as usize][effects as usize - 1] += 1;
    }
    assert!(made.iter().flatten().all(|&n| n == 12) && rejected > 8, "made {made:?} rejected {rejected}");
}

/// The stand-in listener declining after its first effect call has run (a
/// word past guest memory): the kernel's decline comes after a guest
/// call, so the arm cannot leave the call to the lifted body. Through
/// `parity::commit_resume` it is counted as stranded, logged as a gap (a
/// panic under `H2_GAPS=panic`, caught here), and the call returns as a
/// full manager's does, nothing of the declined advance written.
#[test]
fn a_decline_after_an_effect_call_strands_the_call() {
    let Some((_, base)) = ram() else { return };
    for seed in 0..12u64 {
        let mut r = Rng(0x318c_5f00 + seed);
        let mut mem = base.clone();
        first_world(&mut r, &mut mem, CLASSES[(seed % 3) as usize]);
        let effects = 1 + ((seed / 3) % 2) as u32;
        fx_listener(&mut r, &mut mem, effects | STRANDS);
        stack(&mut mem);
        let fpu = fpu(seed);
        let why = format!("seed {seed} {effects} effect calls {fpu:x?}");
        let mut g = guest(&mem);
        let mut cpu = entry_cpu(fpu);
        // The probe stops at the first effect call, so the arm takes the call.
        let (mut drive, mut next) = Drive::begin_with(&mut cpu, &mut g, Some(effect_listener_descriptor())).unwrap_or_else(|f| panic!("{why}: declined {f:?}"));
        loop {
            match next {
                Next::Call(call) => {
                    cpu.esp = call.esp;
                    stub_guest(&mut g, &mut cpu, call.esp);
                    next = drive.resume(&mut cpu, &mut g).unwrap_or_else(|f| panic!("{why}: declined {f:?}"));
                }
                Next::Guest(call) => {
                    assert_eq!(call.target, ADOPT, "{why}: the first effect call");
                    fx_guest(&mut g, &mut cpu, call, &why);
                    break;
                }
                Next::Done(_) => panic!("{why}: returned before the effect call"),
            }
        }
        let held = flat(&g, &base);
        let mut again = drive.clone();
        let mut regs = cpu;
        assert_eq!(again.resume(&mut regs, &mut g).err(), Some(commit::Fallback::Memory), "{why}: the replay past the call declines");
        assert!(flat(&g, &base).bytes == held.bytes, "{why}: a declined resume writes nothing");
        let stranded = parity::commit_counts().1;
        let mut regs = cpu;
        let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| parity::commit_resume(&mut drive, &mut regs, &mut g)));
        assert!(parity::commit_counts().1 > stranded, "{why}: counted as stranded");
        if let Ok(next) = got {
            assert_eq!(next, CommitNext::Return { target: EXIT }, "{why}: the call returns");
        }
        assert_eq!(regs.eax, B | 0xffff, "{why}: a full manager's eax");
        assert_eq!((regs.ebx, regs.ebp, regs.esi, regs.edi, regs.esp), (0x1111, 0x2222, 0x3333, 0x4444, STACK + 0x14), "{why}: kept, ret 0x10");
        assert!(flat(&g, &base).bytes == held.bytes, "{why}: nothing of the declined advance written");
        assert_eq!(g.u32(FX_LOG).unwrap(), 1, "{why}: the one effect call made");
    }
}

// The manager's removal answered in Rust by the arm (`M_VTABLE + 8` the
// image's `0x00318e60`, `sim_havok::halo::resume::removal`): a listener it
// does not transcribe is a `Next::Guest` at retail's stack inside the
// removal, made here by [`stub_guest`] as the runtime would make it; the
// lifted side runs `0x00318e60` with the same stubs answered in place.

use sim_havok::halo::removal::MANAGER_REMOVE;

/// A first point whose world contact walk meets a stub listener with
/// `does` (appended, so the walk calls it first; the only one when
/// `alone`), the manager's removal the image's and the world's constraint
/// listeners stubs at `vt[+0x0c]` too.
fn removal_world(r: &mut Rng, m: &mut FlatMemory, class: u32, does: u32, alone: bool) {
    first_world(r, m, class);
    word(m, M_VTABLE + 8, MANAGER_REMOVE);
    word(m, L_VTABLE + 0x0c, STUB);
    if alone {
        word(m, WORLD + 0xb8, 0);
    }
    let l = REMOVAL_LISTENER;
    let data = m.read_u32(WORLD + 0xb4).unwrap();
    let count = m.read_u32(WORLD + 0xb8).unwrap();
    word(m, l, L_VTABLE);
    word(m, l + 4, does);
    word(m, l + 8, data + 4 * count);
    word(m, data + 4 * count, l);
    word(m, WORLD + 0xb8, count + 1);
}

/// A call out the removal answered in Rust left at `call`, made by
/// [`stub_guest`]: the stub's convention (thiscall, one argument, `ret 4`)
/// at one of the removal's walk sites.
fn removal_call(g: &mut runtime::Guest, cpu: &mut runtime::CpuAbi, call: GuestCall, why: &str) {
    assert_eq!((call.target, call.pop), (STUB, 4), "{why}: the stub's convention");
    assert!(REMOVAL_SITES.contains(&call.ret), "{why}: a site the removal names: {call:x?}");
    assert_eq!((cpu.esp, cpu.ecx), (call.esp + 4, call.ecx), "{why}: esp and ecx at the call out");
    assert_eq!(g.u32(call.esp).unwrap(), call.ret, "{why}: retail's return address");
    cpu.esp = call.esp;
    stub_guest(g, cpu, call.esp);
    cpu.ecx = 0xdead_0001;
    cpu.edx = 0xdead_0002;
}

/// The arm to its return as [`drive_arm`], the removal's calls out made by
/// [`removal_call`]. How it ended and the removal's calls out; `None` when
/// the removal's port declined before any and went to the guest whole.
fn drive_removal(g: &mut runtime::Guest, cpu: &mut runtime::CpuAbi, why: &str) -> Option<(Committed, u32)> {
    let (mut drive, mut next) = Drive::begin(cpu, g).unwrap_or_else(|f| panic!("{why}: declined {f:?}"));
    let mut out = 0;
    loop {
        match next {
            Next::Done(done) => return Some((done, out)),
            Next::Call(call) if call.target == MANAGER_REMOVE => return None,
            Next::Call(call) => {
                assert_eq!((cpu.esp, cpu.ecx, call.target), (call.esp + 4, call.this, STUB), "{why}: esp, ecx and the target");
                cpu.esp = call.esp;
                stub_guest(g, cpu, call.esp);
                cpu.ecx = 0xdead_0001;
                cpu.edx = 0xdead_0002;
            }
            Next::Guest(call) => {
                removal_call(g, cpu, call, why);
                out += 1;
            }
        }
        next = drive.resume(cpu, g).unwrap_or_else(|f| panic!("{why}: declined {f:?} after {} calls", drive.calls));
    }
}

/// A first point of each class rejected by a stub listener, the removal
/// answered in Rust: its world walk meets the stub listeners again (the
/// rejecting one first), each a `Next::Guest` inside the removal with
/// retail's stack, and the registers and every byte outside the dead stack
/// (the stub log with each call's `esp` and return address included) equal
/// the lifted call's, `0x00318e60` and its walks run in the interpreter.
#[test]
fn the_arm_runs_the_removal_in_rust_with_its_calls_out_as_the_lifted_call() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    for f in [0x318e60, 0x3183b0, 0x315d90, 0x31bc90, 0x30ca30, 0x3182b0, 0x316060, 0x279740, 0x315fb0] {
        code.prime(f);
    }
    let (mut removed, mut handed, mut out) = (0, 0, 0);
    for seed in 0..96u64 {
        let mut r = Rng(0x318e_6000 + seed);
        let mut mem = base.clone();
        removal_world(&mut r, &mut mem, CLASSES[(seed % 3) as usize], 1, false);
        stack(&mut mem);
        let fpu = fpu(seed);
        let why = format!("seed {seed} {fpu:x?}");
        let mut g = guest(&mem);
        let mut regs = entry_cpu(fpu);
        let Some((done, calls_out)) = drive_removal(&mut g, &mut regs, &why) else {
            handed += 1;
            continue;
        };
        let mut cpu = lifted::cpu::to_interp(&entry_cpu(fpu));
        cpu.eip = commit::ADD;
        run(&mut code, &mut cpu, &mut mem);
        let after = lifted::cpu::from_interp(&cpu);
        assert!(matches!(done, Committed::Rejected { .. }), "{why}: the stub rejects: {done:x?}");
        assert_eq!(regs.eax, after.eax, "{why}: rejected");
        assert_eq!((regs.ebx, regs.ebp, regs.esi, regs.edi, regs.esp), (0x1111, 0x2222, 0x3333, 0x4444, STACK + 0x14), "{why}: kept, ret 0x10");
        let mut model = flat(&g, &base);
        clear_frame([&mut mem, &mut model]);
        assert_eq!(first_difference(&mem, &model), None, "{why}: first different byte");
        assert!(calls_out >= 1, "{why}: the rejecting listener is called from the removal");
        removed += 1;
        out += calls_out;
    }
    assert!(removed > 32, "removed {removed} handed over {handed} calls out {out}");
}

/// The removal declining after its first call out has run (the stub
/// points the constraint's island past guest memory): the decline comes
/// after a guest call, so the arm cannot hand the removal to the guest.
/// Through `parity::commit_resume` it is counted as stranded, logged as a
/// gap (a panic under `H2_GAPS=panic`, caught here), and the call returns
/// as a full manager's does, nothing of the declined advance written.
#[test]
fn a_decline_after_a_removal_call_out_strands_the_call() {
    let Some((_, base)) = ram() else { return };
    for seed in 0..12u64 {
        let mut r = Rng(0x318e_6f00 + seed);
        let mut mem = base.clone();
        removal_world(&mut r, &mut mem, CLASSES[(seed % 3) as usize], 1 | UNLINK_STRANDS, true);
        stack(&mut mem);
        let fpu = fpu(seed);
        let why = format!("seed {seed} {fpu:x?}");
        let mut g = guest(&mem);
        let mut cpu = entry_cpu(fpu);
        let (mut drive, mut next) = Drive::begin(&mut cpu, &mut g).unwrap_or_else(|f| panic!("{why}: declined {f:?}"));
        loop {
            match next {
                Next::Call(call) => {
                    assert_ne!(call.target, MANAGER_REMOVE, "{why}: the removal is answered in Rust");
                    cpu.esp = call.esp;
                    stub_guest(&mut g, &mut cpu, call.esp);
                    next = drive.resume(&mut cpu, &mut g).unwrap_or_else(|f| panic!("{why}: declined {f:?}"));
                }
                Next::Guest(call) => {
                    removal_call(&mut g, &mut cpu, call, &why);
                    break;
                }
                Next::Done(_) => panic!("{why}: returned before the removal's call out"),
            }
        }
        let held = flat(&g, &base);
        let mut again = drive.clone();
        let mut regs = cpu;
        assert_eq!(again.resume(&mut regs, &mut g).err(), Some(commit::Fallback::Memory), "{why}: the replay past the call declines");
        assert!(flat(&g, &base).bytes == held.bytes, "{why}: a declined resume writes nothing");
        let stranded = parity::commit_counts().1;
        let mut regs = cpu;
        let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| parity::commit_resume(&mut drive, &mut regs, &mut g)));
        assert!(parity::commit_counts().1 > stranded, "{why}: counted as stranded");
        if let Ok(next) = got {
            assert_eq!(next, CommitNext::Return { target: EXIT }, "{why}: the call returns");
        }
        assert_eq!(regs.eax, B | 0xffff, "{why}: a full manager's eax");
        assert_eq!((regs.ebx, regs.ebp, regs.esi, regs.edi, regs.esp), (0x1111, 0x2222, 0x3333, 0x4444, STACK + 0x14), "{why}: kept, ret 0x10");
        assert!(flat(&g, &base).bytes == held.bytes, "{why}: nothing of the declined advance written");
    }
}

/// The curve function a contact's response reads (`0x0013b390`), at a
/// free address: its count and record pointer, then the record.
const FUNCTION: u32 = 0x0075_6000;
const RECORD: u32 = 0x0075_6100;

/// `[0x00480cd4]`: the CRT's fast flag (set, `pow` skips its range check).
const CRT_FAST: u32 = 0x0048_0cd4;

/// Run the lifted `eip` from `cpu` until it returns to [`EXIT`]; no stubs.
fn run_plain(code: &mut lifted::Original, cpu: &mut Cpu, mem: &mut FlatMemory) {
    for _ in 0..2_000_000 {
        if cpu.eip == EXIT {
            return;
        }
        lifted::code::step(code, cpu, mem).unwrap_or_else(|e| panic!("{e}"));
    }
    panic!("the lifted entry did not return");
}

/// The two curve types that call `pow` (`0x00372d48`): type 9 (`x` to
/// a power on a line) and type 10 (the cubic of `x` mapped through four
/// control points), each with and without its second segment, the CRT's
/// fast flag set and clear, under every rounding mode. The model's value
/// equals the lifted call's xmm0 wherever the model answers; where it
/// refuses (one of the CRT's error paths) it names `pow`, and most seeds
/// answer.
#[test]
fn the_pow_curve_types_match_the_lifted_function() {
    use sim_havok::halo::object_contacts as oc;
    let Some((image, base)) = ram() else { return };
    let mut code = image.original();
    code.prime(0x13b390);
    code.prime(0x372d48);
    let (mut answered, mut refused) = ([0u32; 2], 0);
    for seed in 0..512u64 {
        let mut r = Rng(0x13b3_9000 + seed);
        let mut mem = base.clone();
        let kind = if seed % 2 == 0 { 9 } else { 10 };
        for k in 0..0x40 {
            word(&mut mem, RECORD + 4 * k, bits(&mut r, 0.0, 1.0));
        }
        let second = ((seed / 2) % 2) as u32;
        word(&mut mem, RECORD, kind | second << 8);
        if kind == 9 {
            // Exponents mostly positive, some negative, some near zero.
            for at in [RECORD + 0x1c, RECORD + 0x28] {
                let e = match r.below(8) {
                    0 => bits(&mut r, -2.0, 0.0),
                    1 => 0,
                    _ => bits(&mut r, 0.0, 3.0),
                };
                word(&mut mem, at, e);
            }
            for at in [RECORD + 0x14, RECORD + 0x18, RECORD + 0x20, RECORD + 0x24] {
                word(&mut mem, at, bits(&mut r, -2.0, 2.0));
            }
        }
        word(&mut mem, FUNCTION, 1);
        word(&mut mem, FUNCTION + 4, RECORD);
        word(&mut mem, CRT_FAST, ((seed / 4) % 2) as u32);
        let x = match r.below(8) {
            0 => 0,
            1 => bits(&mut r, -1.0, 0.0),
            _ => bits(&mut r, 0.0, 2.0),
        };
        let y = bits(&mut r, 0.0, 1.0);
        let fpu = fpu(seed / 8);
        let why = format!("seed {seed} kind {kind} second {second} x {x:#x} y {y:#x} {fpu:x?}");
        let model = {
            let view = Flat(&mem);
            let j = Journal::new(&view);
            oc::function_value(&j, fpu, FUNCTION, x, y)
        };
        let value = match model {
            Ok(v) => v,
            Err(sim_havok::halo::Fallback::Virtual(oc::POW)) => {
                refused += 1;
                continue;
            }
            Err(f) => panic!("{why}: declined {f:?}"),
        };
        for (i, v) in [EXIT, x, y].into_iter().enumerate() {
            word(&mut mem, STACK + 4 * i as u32, v);
        }
        let mut cpu = lifted::cpu::to_interp(&{
            let mut abi = runtime::CpuAbi { edi: FUNCTION, ebx: 0x1111, ebp: 0x2222, esi: 0x3333, esp: STACK, mxcsr: fpu.mxcsr, ..runtime::CpuAbi::default() };
            abi.x87.control = fpu.control;
            abi
        });
        cpu.eip = 0x13b390;
        run_plain(&mut code, &mut cpu, &mut mem);
        let after = lifted::cpu::from_interp(&cpu);
        let got = u32::from_le_bytes(after.xmm[0][..4].try_into().unwrap());
        assert_eq!(got, value, "{why}: xmm0 (lifted {:e}, model {:e})", f32::from_bits(got), f32::from_bits(value));
        assert_eq!((after.ebx, after.ebp, after.esi, after.esp), (0x1111, 0x2222, 0x3333, STACK + 0xc), "{why}: kept, ret 8");
        assert_eq!(after.x87.control, fpu.control, "{why}: pow restores the control word");
        answered[(kind - 9) as usize] += 1;
    }
    assert!(answered.iter().all(|&n| n > 150), "answered {answered:?} refused {refused}");
}

/// The island's removal of a constraint (`0x00316060`) of each class the
/// image builds a contact constraint of: the class's sizes (`vt[+0x28]`,
/// the contact constraint's, the event constraint's `+0x88` and the
/// scaled one's `+0x28`) taken back from the island, every byte as the
/// lifted call leaves it. A class outside the three is a named gap.
#[test]
fn the_island_removal_of_each_class_matches_the_lifted_call() {
    use sim_havok::halo::removal;
    let Some((image, base)) = ram() else { return };
    let mut code = image.original();
    for f in [0x316060, 0x31bd90, 0x315720, 0x3155f0, 0x315fb0, 0x279740] {
        code.prime(f);
    }
    let island = ISLANDS;
    let k = MANAGER + commit::manager::CONSTRAINT;
    for seed in 0..96u64 {
        let mut r = Rng(0x3160_6000 + seed);
        let mut mem = base.clone();
        let class = (seed % 3) as usize;
        word(&mut mem, k, CLASSES[class]);
        // The reference half-word (`+6`) stays above one: no destructor.
        word(&mut mem, k + 4, (2 + r.below(3)) << 16);
        word(&mut mem, k + 0x14, island);
        word(&mut mem, k + 0x94, r.below(5));
        word(&mut mem, island, ISLAND_VTABLE);
        for o in [0x0c, 0x10, 0x18] {
            word(&mut mem, island + o, 0x400 + r.below(0x400));
        }
        let count = 1 + r.below(4);
        let at = r.below(count);
        word(&mut mem, island + 0x58, CONSTRAINTS);
        word(&mut mem, island + 0x5c, count);
        for i in 0..count {
            word(&mut mem, CONSTRAINTS + 4 * i, if i == at { k } else { 0x0075_7000 + 0x100 * i });
        }
        let why = format!("seed {seed} class {class}");
        let mut expected = mem.clone();
        {
            let before = expected.clone();
            let view = Flat(&before);
            let mut j = Journal::new(&view);
            removal::island_remove(&mut j, island, k).unwrap_or_else(|f| panic!("{why}: declined {f:?}"));
            apply(&mut expected, j);
        }
        for (i, v) in [EXIT, k].into_iter().enumerate() {
            word(&mut mem, STACK + 4 * i as u32, v);
        }
        let mut cpu = lifted::cpu::to_interp(&runtime::CpuAbi { ecx: island, ebx: 0x1111, ebp: 0x2222, esi: 0x3333, edi: 0x4444, esp: STACK, mxcsr: 0x1f80, ..runtime::CpuAbi::default() });
        cpu.eip = 0x316060;
        run_plain(&mut code, &mut cpu, &mut mem);
        let after = lifted::cpu::from_interp(&cpu);
        assert_eq!((after.ebx, after.ebp, after.esi, after.edi, after.esp), (0x1111, 0x2222, 0x3333, 0x4444, STACK + 8), "{why}: kept, ret 4");
        clear_frame([&mut mem, &mut expected]);
        assert_eq!(first_difference(&mem, &expected), None, "{why}: first different byte");
    }
    let mut mem = base.clone();
    word(&mut mem, k, 0x0075_5900);
    word(&mut mem, 0x0075_5900 + 0x28, 0x1234);
    word(&mut mem, island + 0x5c, 0);
    let view = Flat(&mem);
    let mut j = Journal::new(&view);
    assert_eq!(removal::island_remove(&mut j, island, k), Err(sim_havok::halo::Fallback::Virtual(0x1234)));
}

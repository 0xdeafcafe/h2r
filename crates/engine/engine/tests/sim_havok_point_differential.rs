//! The add-point call `0x00302c70` where the manager refuses the point or
//! the cut `0x00302a10` keeps four slots (`sim_havok::contact_point`,
//! docs/engine/sim-havok/havok-convex.md, "The add-point call") against
//! the lifted call.
//!
//! Seeded manifolds of zero to five slots and a new point no slot
//! matches. The manager's add and removal are synthetic addresses the
//! harness answers, logging their arguments (`ADD_STUB`, `REMOVE_STUB`);
//! the add refuses (`0xffff` in ax) in a third of the seeds. Some seeds
//! put every position on one point, or two slots on one, or a NaN in a
//! slot, so the cut's searches mark fewer than four. A last test gives
//! the manager the game's contact commit as its add, holding more than
//! 250 properties, so the lifted commit refuses at its first exit. eax,
//! ebx, ebp, esi, edi, esp and every byte outside the frame must agree,
//! under every rounding mode. Without the image the tests return.
#![cfg(feature = "differential")]

use ir::interp::{Cpu, FlatMemory};
use lifted::Code as _;
use lifted::cpu::from_interp as abi_cpu;
use lifted::image::{Image, Rng};
use sim_havok::commit;
use engine::sim_physics::contact_point as point_arm;
use runtime::{Guest, guest::Permissions};
use sim_havok::contact_point;
use sim_havok::convex;
use sim_havok::jacobian::Fpu;
use sim_havok::manifold::{self, Added, PointArgs, PointCalls};
use sim_havok::mem::{Journal, Words};

const RAM: usize = 8 << 20;
const STACK: u32 = 0x007f_0000;
const EXIT: u32 = 0xffff_fffc;
/// The manager's removal: `ret 4`, the manager and the ID appended to
/// `REMOVE_LOG` (a count, then pairs).
const REMOVE_STUB: u32 = 0x0060_0f40;
const REMOVE_LOG: u32 = 0x0078_f000;
/// The manager's add: `ret 0x10`, eax the word at `ADD_NEXT` (then raised
/// by one), the manager, the four arguments and the contact's eight words
/// appended to `ADD_LOG` (a count, then thirteen words each).
const ADD_STUB: u32 = 0x0060_0f80;
const ADD_LOG: u32 = 0x0079_0000;
const ADD_NEXT: u32 = 0x0079_8000;

const A: u32 = 0x007a_0000;
const B: u32 = 0x007a_0100;
const MOTION_A: u32 = 0x007a_1000;
const MOTION_B: u32 = 0x007a_1100;
const INPUT: u32 = 0x007a_2000;
const TOLERANCES: u32 = 0x007a_2100;
const POINT: u32 = 0x007a_3000;
const SLOTS: u32 = 0x007a_4000;
const COUNT: u32 = 0x007a_4200;
const MANAGER: u32 = 0x007a_5000;
const VTABLE: u32 = 0x007a_5100;
const ARGS: [u32; 7] = [A, B, INPUT, POINT, MANAGER, SLOTS, COUNT];

struct Flat<'a>(&'a FlatMemory);

impl Words for Flat<'_> {
    fn get(&self, addr: u32) -> Option<u32> {
        self.0.read_u32(addr)
    }
}

fn word(m: &mut FlatMemory, a: u32, v: u32) {
    assert!(m.load(a, &v.to_le_bytes()));
}

fn ram() -> Option<(&'static Image, FlatMemory)> {
    let image = Image::get()?;
    let mut ram = image.ram.clone();
    ram.bytes.truncate(RAM);
    ram.bytes.resize(RAM, 0);
    Some((image, ram))
}

/// The add-point call, its cut, the placement it calls and the contact
/// commit, lifted.
fn code(image: &Image) -> lifted::Original {
    let mut code = image.original();
    for f in [0x302c70, 0x302a10, 0x2da610, commit::ADD] {
        code.prime(f);
    }
    code
}

/// Run the lifted original from `cpu.eip` until it returns to `EXIT`,
/// answering `ADD_STUB` and `REMOVE_STUB` as their logs say.
fn run(code: &mut lifted::Original, cpu: &mut Cpu, mem: &mut FlatMemory) {
    for _ in 0..2_000_000 {
        if cpu.eip == EXIT {
            return;
        }
        if cpu.eip == REMOVE_STUB {
            let sp = cpu.gpr[4];
            let n = mem.read_u32(REMOVE_LOG).unwrap();
            word(mem, REMOVE_LOG + 4 + 8 * n, cpu.gpr[1]);
            word(mem, REMOVE_LOG + 8 + 8 * n, mem.read_u32(sp + 4).unwrap());
            word(mem, REMOVE_LOG, n + 1);
            cpu.eip = mem.read_u32(sp).unwrap();
            cpu.gpr[4] = sp + 8;
            continue;
        }
        if cpu.eip == ADD_STUB {
            let sp = cpu.gpr[4];
            let n = mem.read_u32(ADD_LOG).unwrap();
            let args: [u32; 4] = std::array::from_fn(|i| mem.read_u32(sp + 4 + 4 * i as u32).unwrap());
            let contact: [u32; 8] = std::array::from_fn(|i| mem.read_u32(args[3] + 4 * i as u32).unwrap());
            let at = ADD_LOG + 4 + 52 * n;
            for (k, v) in std::iter::once(cpu.gpr[1]).chain(args).chain(contact).enumerate() {
                word(mem, at + 4 * k as u32, v);
            }
            word(mem, ADD_LOG, n + 1);
            let id = mem.read_u32(ADD_NEXT).unwrap();
            word(mem, ADD_NEXT, id.wrapping_add(1));
            cpu.gpr[0] = id;
            cpu.eip = mem.read_u32(sp).unwrap();
            cpu.gpr[4] = sp + 20;
            continue;
        }
        lifted::code::step(code, cpu, mem).unwrap_or_else(|e| panic!("{e}"));
    }
    panic!("the lifted call did not return");
}

/// `0x00302c70` from `EXIT` and the seven arguments on the stack.
fn run_call(code: &mut lifted::Original, mem: &mut FlatMemory, fpu: Fpu) -> runtime::CpuAbi {
    let mut cpu = Cpu { gpr: [0, 0, 0, 0x1111, STACK, 0x2222, 0x3333, 0x4444], eip: 0x302c70, ..Cpu::default() };
    cpu.mxcsr = fpu.mxcsr;
    cpu.x87.control = fpu.control;
    run(code, &mut cpu, mem);
    abi_cpu(&cpu)
}

/// The stubs' logs on the journal, word for word as [`run`] writes them.
struct Stubs;

impl PointCalls for Stubs {
    fn add(&mut self, j: &mut Journal, manager: u32, args: [u32; 4], _: u32) -> Result<u32, convex::Fallback> {
        let n = j.get(ADD_LOG).unwrap();
        let contact: [u32; 8] = std::array::from_fn(|i| j.get(args[3] + 4 * i as u32).unwrap());
        let at = ADD_LOG + 4 + 52 * n;
        for (k, v) in std::iter::once(manager).chain(args).chain(contact).enumerate() {
            j.put(at + 4 * k as u32, v).unwrap();
        }
        j.put(ADD_LOG, n + 1).unwrap();
        let id = j.get(ADD_NEXT).unwrap();
        j.put(ADD_NEXT, id.wrapping_add(1)).unwrap();
        Ok(id)
    }

    fn remove(&mut self, j: &mut Journal, manager: u32, id: u32, _: u32) -> Result<(), convex::Fallback> {
        let n = j.get(REMOVE_LOG).unwrap();
        j.put(REMOVE_LOG + 4 + 8 * n, manager).unwrap();
        j.put(REMOVE_LOG + 8 + 8 * n, id).unwrap();
        j.put(REMOVE_LOG, n + 1).unwrap();
        Ok(())
    }
}

fn float(r: &mut Rng, lo: f32, hi: f32) -> f32 {
    lo + (r.u32() >> 8) as f32 / (1u32 << 24) as f32 * (hi - lo)
}

fn bits(r: &mut Rng, lo: f32, hi: f32) -> u32 {
    float(r, lo, hi).to_bits()
}

/// A float that is sometimes zero or a small integer, so equal and
/// degenerate positions come up.
fn coord(r: &mut Rng) -> f32 {
    match r.below(8) {
        0 => 0.0,
        1 => (r.below(5) as f32) - 2.0,
        _ => float(r, -4.0, 4.0),
    }
}

fn put_lanes(m: &mut FlatMemory, at: u32, lanes: [f32; 4]) {
    for (i, v) in lanes.into_iter().enumerate() {
        word(m, at + 4 * i as u32, v.to_bits());
    }
}

fn seed_vector(r: &mut Rng, m: &mut FlatMemory, at: u32) -> [f32; 4] {
    let v = [coord(r), coord(r), coord(r), coord(r)];
    put_lanes(m, at, v);
    v
}

/// Each MXCSR rounding mode, each x87 rounding mode, the MXCSR's DAZ bit
/// in one seed of five (the call never reloads the MXCSR).
fn fpu(seed: u64) -> Fpu {
    let daz = if seed % 5 == 0 { 0x40 } else { 0 };
    Fpu { mxcsr: 0x1f80 | daz | ((seed % 4) as u32) << 13, control: 0x027f | (((seed / 4) % 4) as u16) << 10 }
}

/// The dead stack and the argument slots, which the call uses as scratch.
fn clear_frame(ms: [&mut FlatMemory; 2]) {
    for m in ms {
        m.bytes[(STACK - 0x1000) as usize..(STACK + 4 + 4 * ARGS.len() as u32) as usize].fill(0);
    }
}

fn first_difference(a: &FlatMemory, b: &FlatMemory) -> Option<String> {
    a.bytes.iter().zip(&b.bytes).position(|(x, y)| x != y).map(|f| {
        let at = f as u32 & !3;
        format!("{f:#x} (word {at:#x}: lifted {:08x?}, model {:08x?})", a.read_u32(at), b.read_u32(at))
    })
}

fn apply(m: &mut FlatMemory, j: Journal) {
    for (a, v) in j.finish() {
        word(m, a, v);
    }
}

fn args() -> PointArgs {
    PointArgs { a: A, b: B, input: INPUT, point: POINT, manager: MANAGER, slots: SLOTS, count: COUNT, esp: STACK }
}

/// How a seed lays out its positions.
#[derive(Clone, Copy)]
enum Layout {
    Spread,
    /// Every slot and the new point on one position.
    One,
    /// Slot 1 on slot 0's position.
    Pair,
    /// A NaN in one lane of a slot's position.
    Nan,
}

/// A pair of seeded motions, `count` slots (six laid out), a new point no
/// slot matches (the match radius is zero), the manager's add `add` and
/// removal `REMOVE_STUB`, and the stack's return and arguments.
fn world(r: &mut Rng, m: &mut FlatMemory, count: u32, layout: Layout, add: u32) {
    word(m, A + manifold::COLLIDABLE_MOTION, MOTION_A);
    word(m, B + manifold::COLLIDABLE_MOTION, MOTION_B);
    for i in 0..4 {
        seed_vector(r, m, MOTION_A + manifold::MOTION_TRANSFORM + 16 * i);
        seed_vector(r, m, MOTION_B + manifold::MOTION_TRANSFORM + 16 * i);
    }
    word(m, INPUT + manifold::INPUT_TOLERANCES, TOLERANCES);
    word(m, TOLERANCES + manifold::TOLERANCE_MATCH, 0);
    word(m, COUNT, count);
    let one = [coord(r), coord(r), coord(r), 1.0];
    let nan = r.below(count.max(1));
    for i in 0..6 {
        let s = SLOTS + manifold::slot::BYTES * i;
        let p = seed_vector(r, m, s);
        match layout {
            Layout::One => put_lanes(m, s, [one[0], one[1], one[2], p[3]]),
            Layout::Pair if i == 1 => {
                let first: [f32; 4] = std::array::from_fn(|k| f32::from_bits(m.read_u32(SLOTS + 4 * k as u32).unwrap()));
                put_lanes(m, s, [first[0], first[1], first[2], p[3]]);
            }
            Layout::Nan if i == nan => {
                let lane = r.below(3);
                word(m, s + 4 * lane, 0x7fc0_0000);
            }
            _ => {}
        }
        seed_vector(r, m, s + manifold::slot::POINT_B);
        // The removal reads the ID's low half: the high half is any word.
        let id = if r.below(4) == 0 { r.u32() } else { 0x3f00_0000 | r.below(0x10000) };
        word(m, s + manifold::slot::ID, id);
        seed_vector(r, m, s + manifold::slot::NORMAL);
    }
    let a = seed_vector(r, m, POINT + manifold::point::WORLD_A);
    if let Layout::One = layout {
        put_lanes(m, POINT + manifold::point::WORLD_A, [one[0], one[1], one[2], a[3]]);
    }
    seed_vector(r, m, POINT + manifold::point::NORMAL);
    seed_vector(r, m, POINT + manifold::point::LOCAL_B);
    word(m, POINT + manifold::point::DISTANCE, bits(r, -0.5, 0.5));
    word(m, POINT + manifold::point::WEIGHT, bits(r, 0.0, 1.0));
    word(m, MANAGER, VTABLE);
    word(m, VTABLE + 4, add);
    word(m, VTABLE + 8, REMOVE_STUB);
    word(m, ADD_LOG, 0);
    word(m, REMOVE_LOG, 0);
    for (i, v) in std::iter::once(EXIT).chain(ARGS).enumerate() {
        word(m, STACK + 4 * i as u32, v);
    }
}

/// eax, the kept registers and every byte outside the frame, the model's
/// journal applied to `before` against the lifted run in `lifted`.
fn compare(why: &str, before: &FlatMemory, j: Journal, lifted: &mut FlatMemory, after: &runtime::CpuAbi, added: Added) {
    assert_eq!(after.eax, added.eax(), "{why}: eax");
    assert_eq!((after.ebx, after.ebp, after.esi, after.edi, after.esp), (0x1111, 0x2222, 0x3333, 0x4444, STACK + 4), "{why}: kept, ret");
    let mut model = before.clone();
    apply(&mut model, j);
    clear_frame([&mut *lifted, &mut model]);
    assert_eq!(first_difference(lifted, &model), None, "{why}: first different byte");
}

/// Seeded points the manager refuses, against zero to five slots, and
/// points that make a fifth slot, cut back: eax (the add's whole eax, or
/// the count the cut leaves), the slots, the count, the frame slot a
/// fifth point takes, and the stubs' logs (the removals' order and IDs)
/// equal the lifted call's.
#[test]
fn refused_and_cut_points_match_the_lifted_call() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    let (mut refused, mut cut, mut short) = (0, 0, 0);
    for seed in 0..1024u64 {
        let mut r = Rng(0x302a_1000 + seed);
        let mut mem = base.clone();
        let refuse = seed % 3 == 0;
        let count = if refuse { r.below(6) } else { 4 + r.below(2) };
        let layout = match seed % 7 {
            1 | 4 => Layout::One,
            2 => Layout::Pair,
            3 => Layout::Nan,
            _ => Layout::Spread,
        };
        world(&mut r, &mut mem, count, layout, ADD_STUB);
        let next = if refuse { r.u32() | 0xffff } else { 0x5a5a_0000 | r.below(0x8000) };
        word(&mut mem, ADD_NEXT, next);
        let fpu = fpu(seed);
        let why = format!("seed {seed} count {count} {fpu:x?}");
        let before = mem.clone();
        let view = Flat(&before);
        let mut j = Journal::new(&view);
        let added = contact_point::answer_with(&mut j, &args(), fpu, &mut Stubs).unwrap_or_else(|f| panic!("{why}: declined {f:?}"));
        match added {
            Added::Refused { eax } => {
                assert!(refuse && eax == next, "{why}: {added:?}");
                refused += 1;
            }
            Added::Cut { count } => {
                assert!(!refuse && (1..=4).contains(&count), "{why}: {added:?}");
                cut += 1;
                if count < 4 {
                    short += 1;
                }
            }
            _ => panic!("{why}: {added:?}"),
        }
        assert_eq!(added.ecx_edx(), None, "{why}");
        let after = run_call(&mut code, &mut mem, fpu);
        compare(&why, &before, j, &mut mem, &after, added);
    }
    assert!(refused >= 300 && cut >= 600 && short >= 100, "{refused} refused, {cut} cut, {short} cut below four");
}

fn guest(m: &FlatMemory) -> Guest {
    let mut g = Guest::new();
    g.map_zeroed(0, RAM as u32, Permissions::RW).unwrap();
    g.write_bytes(0, &m.bytes, 1).unwrap();
    g
}

/// A manager whose add is the contact commit, past 250 properties: the
/// lifted commit returns at its first exit with B's low half set to
/// `0xffff`, so the call refuses with that eax. The model answers it
/// through `answer_all`, and so does the arm's entry; the arm
/// (`sim_physics::contact_point`) applied leaves eax, the kept registers
/// and every byte outside the frame as the lifted call does.
#[test]
fn a_full_manager_refuses_as_the_lifted_commit() {
    let Some((image, base)) = ram() else { return };
    let mut code = code(image);
    for seed in 0..64u64 {
        let mut r = Rng(0x318d_e500 + seed);
        let mut mem = base.clone();
        let count = r.below(6);
        world(&mut r, &mut mem, count, Layout::Spread, commit::ADD);
        word(&mut mem, MANAGER + commit::manager::PROPERTIES, 251 + r.below(0x1000));
        let fpu = fpu(seed);
        let why = format!("seed {seed} {fpu:x?}");
        let before = mem.clone();
        let view = Flat(&before);
        assert_eq!(contact_point::answer(&mut Journal::new(&view), &args(), fpu), Ok(Added::Refused { eax: B | 0xffff }), "{why}: the arm's entry");
        let mut j = Journal::new(&view);
        let added = contact_point::answer_all(&mut j, &args(), fpu).unwrap_or_else(|f| panic!("{why}: declined {f:?}"));
        assert_eq!(added, Added::Refused { eax: B | 0xffff }, "{why}");
        // The arm on the same memory.
        let mut cpu = runtime::CpuAbi { ebx: 0x1111, ebp: 0x2222, esi: 0x3333, edi: 0x4444, esp: STACK, mxcsr: fpu.mxcsr, ..runtime::CpuAbi::default() };
        cpu.x87.control = fpu.control;
        let prediction = point_arm::capture(&cpu, &guest(&before)).unwrap_or_else(|f| panic!("{why}: the arm declined {f:?}"));
        assert_eq!(prediction.added, added, "{why}: the arm");
        let mut applied = guest(&before);
        assert!(prediction.apply(&mut cpu, &mut applied), "{why}: applied");
        let after = run_call(&mut code, &mut mem, fpu);
        assert_eq!((cpu.eax, cpu.ebx, cpu.ebp, cpu.esi, cpu.edi, cpu.esp), (after.eax, 0x1111, 0x2222, 0x3333, 0x4444, STACK + 4), "{why}: the arm's registers");
        let mut model = FlatMemory { bytes: applied.physical_ram()[applied.mappings()[0].physical_start as usize..][..RAM].to_vec(), ..before.clone() };
        let mut lifted = mem.clone();
        clear_frame([&mut lifted, &mut model]);
        assert_eq!(first_difference(&lifted, &model), None, "{why}: the arm, first different byte");
        compare(&why, &before, j, &mut mem, &after, added);
    }
}

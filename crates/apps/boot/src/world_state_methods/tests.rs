//! Each method stepped beside the lifted original: every register, flag and
//! byte of the world at each call, resume, return, fault and exception.

use super::*;
use runtime::{abi, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;

#[test]
fn sites_are_ordered_disjoint_and_complete() {
    assert_eq!(SITES.len(), 20);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 6259);
    assert!(targets().all(|t| entries().all(|e| e != t)));
}

/// The virtual methods, one address per slot.
const STUBS: u32 = 0x50_0000;
const WORLD: u32 = 0x60_0000;
const SIZE: u32 = 0x61_0000;
const VTABLE: u32 = WORLD;
const MANAGER: u32 = WORLD + 0x100;
/// The SEH chain head.
const CHAIN: u32 = WORLD + 0x200;
/// A byte a filter virtual points at.
const ANSWER: u32 = WORLD + 0x300;
const OBJECTS: u32 = WORLD + 0x1000;
const COUNT: u32 = 16;
const LISTS: u32 = WORLD + 0x6000;
const SP: u32 = WORLD + 0xf000;

/// The world (or first object), the argument and the output array.
const OWNER: u32 = OBJECTS;
const ARG: u32 = OBJECTS + 0x400;
const OUT: u32 = OBJECTS + 0x800;

struct Random(u32);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }

    fn pick<const N: usize>(&mut self, from: &[u32; N]) -> u32 {
        from[self.below(N as u32) as usize]
    }

    fn object(&mut self) -> u32 {
        OBJECTS + self.below(COUNT) * 0x400
    }

    fn capacity(&mut self) -> u32 {
        self.pick(&[0, 1, 2, 4, 0x8000_0000, 0x8000_0004])
    }

    fn float(&mut self) -> u32 {
        match self.below(12) {
            0 => self.next(),
            1 => self.pick(&[0x7fc0_0000, 0x7fa0_0000, 1, 0x7f80_0000]),
            2 => 0,
            _ => ((self.below(64) as f32 - 32.0) * 0.125).to_bits(),
        }
    }
}

struct World(Vec<u8>);

impl World {
    /// Objects whose every word points at another, so any chain resolves.
    fn new(r: &mut Random) -> Self {
        let mut world = Self(vec![0; (SIZE - WORLD) as usize]);
        for slot in 0..16 {
            world.set(VTABLE + slot * 4, STUBS + slot * 16);
        }
        world.set(MANAGER, VTABLE);
        world.set(MANAGER + 8, LISTS + 0x4000);
        let available = r.pick(&[0, 0x10, 0x40, 0x1000]);
        world.set(MANAGER + 0x0c, available);
        let block = r.pick(&[0, LISTS + 0x4000, LISTS]);
        world.set(MANAGER + 0x14, block);
        world.set(CHAIN, r.next());
        for i in 0..COUNT {
            let object = OBJECTS + i * 0x400;
            for at in (0..0x400).step_by(4) {
                let pointer = r.object();
                world.set(object + at, pointer);
            }
            world.set(object, VTABLE);
            let half = r.pick(&[0x40, 0x40, 0x8040]);
            world.set(object + 4, r.pick(&[0, 1, 1, 2]) << 16 | half);
        }
        for at in (LISTS..LISTS + 0x800).step_by(4) {
            let pointer = r.object();
            world.set(at, pointer);
        }
        world
    }

    fn set(&mut self, at: u32, v: u32) {
        self.0[(at - WORLD) as usize..][..4].copy_from_slice(&v.to_le_bytes());
    }
}

/// The counts and flags `entry` branches on, and its registers.
fn inputs(entry: u32, r: &mut Random, world: &mut World) -> CpuAbi {
    let mut cpu = CpuAbi {
        eip: entry,
        esp: SP,
        fs_base: CHAIN,
        eax: r.next(),
        ecx: OWNER,
        edx: r.next(),
        ebx: r.next(),
        ebp: r.next(),
        esi: r.next(),
        edi: r.next(),
        xmm: std::array::from_fn(|_| u128::from(r.float()).to_le_bytes()),
        ..CpuAbi::default()
    };
    world.set(SP, HARNESS_EXIT);
    world.set(SP + 4, ARG);
    world.set(SP + 8, r.below(2));
    match entry {
        0x30_c200 => {
            for at in [0x244, 0x248] {
                world.set(OWNER + at, r.float());
            }
        }
        0x30_c330 => {
            for at in [0x44, 0x4c] {
                world.set(ARG + at, r.float());
            }
        }
        0x30_c4d0 => {
            world.set(ARG + 0x14, OUT);
            world.set(OUT + 0x0c, r.float());
            world.set(OWNER + 8, r.float());
        }
        0x30_c8e0 | 0x30_f2d0 => {
            world.set(ARG + 0x40, r.below(2));
            world.set(OWNER + 0x0c, r.below(3));
            world.set(OWNER + 0x10, r.capacity());
            world.set(OWNER + 0x23c, r.below(2));
        }
        0x30_cf70 => {
            cpu.esi = OUT;
            world.set(SP + 4, OWNER);
            islands(r, world);
            output(r, world);
        }
        0x30_d480 => {
            world.set(SP + 4, OWNER);
            world.set(SP + 8, OUT);
            output(r, world);
            world.set(OWNER + 0x124, r.pick(&[0, 1, 3, NEGATIVE]));
            let filter = r.pick(&[0, ARG]);
            world.set(OWNER + 0xd0, filter);
        }
        0x30_d740 => world.set(SP + 4, r.below(24)),
        0x30_d7d0 => {
            world.set(OWNER + 8, r.capacity());
            let data = r.pick(&[LISTS, LISTS + 0x4000]);
            world.set(OWNER + 0x0c, data);
            world.set(OWNER + 0x10, r.below(12));
        }
        0x30_dce0 => {
            world.set(OWNER + 0x234, r.below(8));
            // The collision filter is called through its `+8` interface,
            // which has a vtable of its own.
            world.set(OWNER + 0xd0, OUT);
            world.set(OUT + 8, VTABLE);
            for i in 3..COUNT {
                if r.below(2) != 0 {
                    world.set(OBJECTS + i * 0x400 + 0x18, 2);
                }
            }
        }
        0x30_df80 => {
            let shape = r.pick(&[0, OUT, OUT, OUT]);
            world.set(ARG + 0x0c, shape);
            world.set(ARG + 0x40, r.below(2));
            let filter = r.pick(&[0, OUT]);
            world.set(OWNER + 0xd0, filter);
        }
        0x30_e3b0 => {
            let island = |i: u32| OBJECTS + (3 + i) * 0x400;
            for i in 0..4 {
                let entity = LISTS + 0x800 + i * 0x80;
                world.set(LISTS + 0x400 + i * 4, entity);
                world.set(entity + 0x44, island(r.below(2)));
            }
            for i in 0..2 {
                world.set(island(i) + 0x24, r.pick(&[u32::MAX, 0, 0]));
                world.set(island(i) + 0x28, r.below(2) << 8);
            }
        }
        0x30_e4b0 | 0x30_e5e0 => {
            let count = r.pick(&[0, 1, 3]);
            world.set(OWNER + 0x124, count);
            world.set(OWNER + 0x128, r.capacity());
            world.set(OWNER + 0x120, LISTS);
            if r.below(3) != 0 {
                world.set(LISTS + r.below(3) * 4, ARG);
            }
            let filter = r.pick(&[0, OUT]);
            world.set(OWNER + 0xd0, filter);
        }
        0x31_0a70 => destructor(r, world),
        _ => {}
    }
    cpu
}

const NEGATIVE: u32 = 0x8000_0001;

fn output(r: &mut Random, world: &mut World) {
    world.set(OUT, LISTS + 0x2000);
    world.set(OUT + 4, r.below(3));
    world.set(OUT + 8, r.capacity());
}

/// Active and inactive islands, each with up to two entities.
fn islands(r: &mut Random, world: &mut World) {
    for (data, count) in [(8, 0x0c), (0x14, 0x18)] {
        world.set(OWNER + data, LISTS + data * 8);
        world.set(OWNER + count, r.below(3));
    }
    for i in 0..COUNT {
        let object = OBJECTS + i * 0x400;
        if object == OWNER || object == OUT {
            continue;
        }
        world.set(object + 0x58, LISTS + 0x100 + i * 8);
        world.set(object + 0x5c, r.below(3));
    }
    // Islands are never the world or the output.
    for at in (LISTS + 0x40..LISTS + 0x100).step_by(4) {
        let island = OBJECTS + (3 + r.below(COUNT - 3)) * 0x400;
        world.set(at, island);
    }
    for at in (LISTS + 0x100..LISTS + 0x200).step_by(4) {
        let entity = OBJECTS + (3 + r.below(COUNT - 3)) * 0x400;
        world.set(at, entity);
    }
}

fn destructor(r: &mut Random, world: &mut World) {
    for at in [0x24, 0x0c, 0x18, 0x124, 0x118, 0xf4] {
        let count = r.pick(&[0, 1, 2]);
        world.set(OWNER + at, count);
    }
    for at in [
        0x10, 0x1c, 0x28, 0x44, 0x50, 0x5c, 0x68, 0x74, 0x80, 0x8c, 0x98, 0xa4, 0xb0, 0xbc, 0xf8,
        0x104, 0x110, 0x11c, 0x128,
    ] {
        world.set(OWNER + at, r.capacity());
    }
    for (at, list) in [
        (8, 0),
        (0x14, 0x40),
        (0xf0, 0x80),
        (0x114, 0xc0),
        (0x120, 0x100),
    ] {
        world.set(OWNER + at, LISTS + list);
    }
    let fixed = r.pick(&[ARG, OUT]);
    world.set(OWNER + 0x2c, fixed);
    world.set(fixed + 0x40, r.below(3));
    for at in [0x138, 0x13c, 0x254] {
        let object = r.pick(&[0, OUT]);
        world.set(OWNER + at, object);
    }
}

fn pops(target: u32, resume: u32) -> u32 {
    if (STUBS..STUBS + 0x1000).contains(&target) {
        return match resume {
            0x30_cfb7 | 0x30_d057 | 0x30_dea8 => 0,
            0x30_c862 | 0x30_c88b | 0x30_c8c4 | 0x30_d791 | 0x30_dd2b | 0x30_de74 | 0x30_de8f
            | 0x30_e3fb | 0x30_e4fd | 0x30_e6b2 | 0x31_0b60 | 0x31_0bab | 0x31_0be0 | 0x31_0c2e
            | 0x31_0c77 | 0x31_0cae | 0x31_0cde | 0x31_0d11 | 0x31_0d3b | 0x31_0d79 => 4,
            0x30_c79f | 0x30_c7ce | 0x30_c7fb | 0x30_c931 | 0x30_c9ba | 0x30_d820 | 0x30_dd40
            | 0x30_ded9 | 0x30_defd | 0x30_e638 => 8,
            _ => 12,
        };
    }
    match target {
        FREE_SIZED
        | NEW_AGENT_FACTORY
        | NEW_CONSTRAINT_FACTORY
        | NEW_ISLAND
        | NEW_ISLAND_ADD
        | ISLAND_ADD_ENTITY
        | REMOVE_CONSTRAINT_ISLANDS
        | STACK_ARRAY
        | REMOVE_PHANTOM
        | ADD_ISLAND
        | ADD_BROADPHASE => 4,
        ADD_FILTER | REQUEST_MERGE | REMOVE_ENTITY | ARRAY_APPEND => 8,
        PROCESS_PAIRS => 0x10,
        PAIRS_UPDATE => 0x14,
        _ => 0,
    }
}

/// A callee's effect, returning what it writes. Both sides run the same one.
fn callee(target: u32, resume: u32, cpu: &mut CpuAbi, mem: &Guest, seed: u32) -> Vec<(u32, u32)> {
    let mut r = Random(seed.wrapping_mul(0x9e37_79b9) | 1);
    let word = |at: u32| mem.u32(at).unwrap_or(0);
    let (ecx, ebx, esi) = (cpu.ecx, cpu.ebx, cpu.esi);
    let arg = |i: u32| word(cpu.esp.wrapping_add(4 * i));
    let mut writes = vec![];
    // Allocations and factories answer with an object; the rest with noise.
    let mut answer = match r.below(4) {
        0 => r.next() & !0xff,
        _ => r.next(),
    };
    let object = OBJECTS + (4 + r.below(COUNT - 4)) * 0x400;
    let array = |at: u32, data: u32, size: u32, capacity: u32| {
        [(at, data), (at + 4, size), (at + 8, capacity)]
    };
    match (target, resume) {
        (ARRAY_GROW, _) => {
            let at = arg(1);
            if word(at) == 0 {
                writes.push((at, LISTS + 0x3000 + (resume & 0xff) * 4));
                writes.push((at + 8, r.pick(&[0x8000_0008, 8])));
            }
        }
        (NEW_CONSTRAINT_FACTORY | NEW_AGENT_FACTORY | NEW_ISLAND, _) => answer = object,
        (_, 0x30_c79f | 0x30_c7ce | 0x30_c7fb | 0x30_c931 | 0x30_c9ba) => answer = object,
        (_, 0x30_cfb7 | 0x30_d057) => answer = r.pick(&[0x0a, 0x0b]),
        (ALL_ENTITIES, _) => writes.extend(array(esi, LISTS, r.below(3), r.capacity())),
        (ALL_CONSTRAINTS, _) => writes.extend(array(esi, LISTS, r.below(3), r.capacity())),
        (ALL_ACTIONS, _) => writes.extend(array(ebx, LISTS, r.below(3), r.capacity())),
        (STACK_ARRAY, _) => writes.extend(array(ecx, LISTS + 0x1000, 0, r.capacity())),
        // The phantom query: pairs of nothing, the phantom itself or others.
        (_, 0x30_dd40) => {
            let out = arg(2);
            writes.extend([(out, LISTS + 0x1800), (out + 4, r.below(4))]);
            for i in 0..3 {
                let other = r.pick(&[0, ARG + 0x1c, object + 0x10, object + 0x410]);
                writes.push((LISTS + 0x1800 + i * 8 + 4, other));
            }
        }
        (_, 0x30_ddba) => {
            answer = ANSWER;
            writes.push((ANSWER, r.below(2)));
        }
        (_, 0x30_de74 | 0x30_ded9) => {}
        (_, 0x30_e00e) => writes.push((arg(3) + 4, r.below(3))),
        (PAIRS_UPDATE, 0x30_e086) => {
            let collector = word(word(OWNER + 0x138) + 0x24);
            writes.extend([
                (collector + 8, LISTS + 0x200),
                (collector + 0x0c, r.below(3)),
            ]);
        }
        (_, 0x30_e3fb) => {
            let out = arg(1);
            // The action may grow the array, which the caller then frees.
            let capacity = r.pick(&[0x8000_0004, 8]);
            writes.extend(array(out, LISTS + 0x400, r.below(4), capacity));
        }
        (_, 0x30_e521) => writes.push((arg(3) + 4, r.below(2))),
        (_, 0x30_e638) => writes.push((arg(2) + 4, r.below(2))),
        // The teardown loops end as the callees take entities out.
        (REMOVE_PHANTOM, _) => writes.push((OWNER + 0x124, word(OWNER + 0x124) - 1)),
        (REMOVE_ENTITY, 0x31_0af7) => writes.push((OWNER + 0x0c, word(OWNER + 0x0c) - 1)),
        (REMOVE_ENTITY, 0x31_0b18) => writes.push((OWNER + 0x18, word(OWNER + 0x18) - 1)),
        (REMOVE_ENTITY, 0x31_0bcb) => {
            let fixed = word(OWNER + 0x2c);
            writes.push((fixed + 0x40, word(fixed + 0x40) - 1));
        }
        _ => {}
    }
    cpu.eax = answer;
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
    cpu.eflags = 0xad7;
    cpu.eflags_defined = u32::MAX;
    writes
}

/// What a site's walks went through.
#[derive(Default)]
struct Coverage {
    resumes: BTreeSet<u32>,
    faults: u32,
    raised: u32,
    /// Broken chains may call anywhere; the walk ends there.
    broken: bool,
}

struct Pair {
    code: lifted::code::Original,
    ram: ir::interp::FlatMemory,
    mem: Guest,
}

impl Pair {
    /// Steps `site` from `cpu` beside the original, faking every callee.
    fn walk(&mut self, site: &Site, mut cpu: CpuAbi, case: u32, seen: &mut Coverage) {
        let entry = site.entry;
        let name = format!("{entry:#x} case {case}");
        let mut oracle = lifted::cpu::to_interp(&cpu);
        let mut pc = entry;
        for n in 0..200u32 {
            let step = (site.run)(
                &mut Op {
                    c: &mut cpu,
                    m: &mut self.mem,
                },
                pc,
            );
            let mut ran = lifted::code::segment(&mut self.code, &mut oracle, &mut self.ram, 20_000);
            // A jump table stays inside the body.
            while ran.is_ok() && (entry..entry + site.len as u32).contains(&oracle.eip) {
                ran = lifted::code::segment(&mut self.code, &mut oracle, &mut self.ram, 20_000);
            }
            let mut expected = lifted::cpu::from_interp(&oracle);
            let at = expected.eip;
            // A port does not keep `eip`.
            expected.eip = cpu.eip;
            assert_eq!(cpu, expected, "{name} at {at:#x}");
            crate::callback_abi::assert_memory(
                &self.mem,
                WORLD,
                &self.ram.bytes[WORLD as usize..],
                &name,
            );
            if seen.broken && matches!(&step, Err(f) if f.access == Access::Execute && f.len != 0) {
                return;
            }
            let original = match ran {
                Ok(flow) => flow,
                Err(error) => {
                    self.raised(error, step, &name, seen);
                    return;
                }
            };
            let transfer = step.unwrap_or_else(|f| panic!("{name}: {f:?}, original at {at:#x}"));
            assert_eq!(transfer, original, "{name}");
            if transfer.kind == abi::RETURN {
                assert_eq!(at, HARNESS_EXIT, "{name}");
                return;
            }
            assert_eq!(transfer.kind, abi::CALL, "{name}");
            if !site.calls.contains(&at) && !(STUBS..STUBS + 0x100).contains(&at) {
                assert!(seen.broken, "{name} unexpected callee {at:#x}");
                return;
            }
            let resume = self.mem.u32(cpu.esp).unwrap();
            assert_eq!(transfer.resume_pc, resume, "{name}");
            seen.resumes.insert(resume);
            let seed = case.wrapping_add(n << 20) ^ at;
            let mut faked = expected;
            let writes = callee(at, resume, &mut cpu, &self.mem, seed);
            let again = callee(at, resume, &mut faked, &self.mem, seed);
            assert_eq!(writes, again, "{name}");
            for (to, v) in writes {
                // A broken chain may send a fake outside the world.
                if (WORLD..SIZE - 4).contains(&to) {
                    assert!(
                        self.ram.load(to, &v.to_le_bytes()),
                        "{name} fake at {to:#x}"
                    );
                    self.mem.set_u32(to, v).unwrap();
                }
            }
            cpu.esp += 4 + pops(at, resume);
            faked.esp += 4 + pops(at, resume);
            faked.eip = resume;
            oracle = lifted::cpu::to_interp(&faked);
            pc = resume;
        }
        assert!(seen.broken, "{name}: still calling");
    }

    /// The original stopped on `error`, and the port must have too.
    fn raised(&self, error: lifted::StepError, step: Step, name: &str, seen: &mut Coverage) {
        use ir::interp::Exit as Stop;
        let lifted::StepError::Exit(stop) = error else {
            panic!("{name}: {error}");
        };
        let fault = step.err().unwrap_or_else(|| panic!("{name}: {stop:?}"));
        match stop {
            Stop::Memory {
                fault: original, ..
            } => {
                assert_eq!(
                    (fault.addr, fault.access == Access::Write),
                    (original.addr, original.write),
                    "{name}"
                );
                seen.faults += 1;
            }
            Stop::Fault {
                pc,
                fault: ir::Fault::FpError,
                ..
            } => {
                assert_eq!(fault, raise(pc, PENDING), "{name}");
                seen.raised += 1;
            }
            // An inexact or out-of-range store with its exception unmasked.
            Stop::Stop {
                pc,
                reason: ir::StopReason::Unmodelled,
            } => {
                assert_eq!(fault, raise(pc, UNMODELLED), "{name}");
                seen.raised += 1;
            }
            other => panic!("{name}: {other:?}"),
        }
    }

    fn load(&mut self, world: &World, manager: u32) {
        assert!(self.ram.load(WORLD, &world.0));
        self.mem.write_bytes(WORLD, &world.0, 1).unwrap();
        assert!(self.ram.load(MEMORY, &manager.to_le_bytes()));
        self.mem.set_u32(MEMORY, manager).unwrap();
    }
}

fn pair(image: &lifted::image::Image) -> Pair {
    let mut ram = image.fixture_ram(WORLD..SIZE);
    // The constants, and the vtables the bodies install: slot 0 is called.
    for (at, v) in [
        (HALF, 0.5f32.to_bits()),
        (ONE, 1.0f32.to_bits()),
        (0x41_38b8, STUBS),
        (0x41_39d8, STUBS),
    ] {
        assert!(ram.load(at, &v.to_le_bytes()));
    }
    let mut mem = Guest::new();
    mem.map_zeroed(0, SIZE, Permissions::RW).unwrap();
    mem.write_bytes(0, &ram.bytes, 1).unwrap();
    for site in SITES {
        let first = site.entry & !0xfff;
        let end = (site.entry + site.len as u32 + 0xfff) & !0xfff;
        mem.protect_range(first, end - first, Permissions::RX)
            .unwrap();
    }
    for pc in targets().chain([STUBS]) {
        mem.protect_range(pc & !0xfff, 0x1000, Permissions::RX)
            .unwrap();
    }
    Pair {
        code: image.original(),
        ram,
        mem,
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_world_state_method_matches_the_original() {
    let image = crate::callback_abi::image();
    let roots: Vec<_> = entries()
        .map(|entry| Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        })
        .collect();
    install(&mut Dispatch::default(), image.xbe, &roots).unwrap();
    let mut pair = pair(image);
    for site in SITES {
        let entry = site.entry;
        let mut seen = Coverage::default();
        for case in 1..=4096u32 {
            let mut r = Random(entry ^ case.wrapping_mul(0x9e37_79b9) | 1);
            let mut world = World::new(&mut r);
            let mut cpu = inputs(entry, &mut r, &mut world);
            cpu.eflags = if case & 1 == 0 { 2 } else { 0xad7 };
            // A pending x87 exception, and unmasked x87 ones.
            if case % 16 == 5 {
                cpu.x87.status = 0x8081;
                cpu.x87.control = 0x037e;
            }
            if case % 16 == 7 {
                cpu.x87.control = 0x0360;
            }
            pair.load(&world, MANAGER);
            pair.walk(site, cpu, case, &mut seen);
        }
        // The world's copies never own their data, so those frees are dead.
        let dead = [0x30_d51a, 0x30_d5a8, 0x30_d624, 0x30_d6c9];
        let live = site.resumes.iter().filter(|r| !dead.contains(r));
        assert_eq!(seen.resumes, live.copied().collect(), "{entry:#x} resumes");
        if [0x30_c200, 0x30_c330, 0x30_c4d0, 0x30_df80].contains(&entry) {
            assert!(seen.raised > 0, "{entry:#x} never raised");
        }
    }
}

// The object, argument and manager pointers run off the world, so both sides
// stop on the same access with the same state.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn broken_pointers_fault_like_the_original() {
    const CUTS: [u32; 8] = [0, 0x10, 0x20, 0x40, 0x100, 0x140, 0x240, 0x300];
    let image = crate::callback_abi::image();
    let mut pair = pair(image);
    for site in SITES {
        let entry = site.entry;
        let mut seen = Coverage {
            broken: true,
            ..Coverage::default()
        };
        let mut case = 0;
        for cut in CUTS {
            for chain in 0..4 {
                for round in 0..8u32 {
                    case += 1;
                    let mut r = Random(entry ^ (case + round).wrapping_mul(0x9e37_79b9) | 1);
                    let mut world = World::new(&mut r);
                    let mut cpu = inputs(entry, &mut r, &mut world);
                    let end = SIZE - cut;
                    let mut manager = MANAGER;
                    match chain {
                        0 => cpu.ecx = end,
                        1 => {
                            world.set(SP + 4, end);
                            cpu.esi = end;
                        }
                        2 => manager = end,
                        _ => cpu.fs_base = end,
                    }
                    pair.load(&world, manager);
                    pair.walk(site, cpu, case, &mut seen);
                }
            }
        }
        assert!(seen.faults > 0, "{entry:#x} never faulted");
    }
}

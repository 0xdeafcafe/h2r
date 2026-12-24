//! Each method stepped beside the lifted original: every register, flag and
//! byte of the world at each call, resume, return, fault and exception.

use super::*;
use runtime::{abi, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;

#[test]
fn sites_are_ordered_disjoint_and_complete() {
    assert_eq!(SITES.len(), 22);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 5048);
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
const OBJECTS: u32 = WORLD + 0x1000;
const COUNT: u32 = 32;
const LISTS: u32 = WORLD + 0x6000;
/// What the faked allocators hand out.
const SCRATCH: u32 = WORLD + 0x9000;
const SP: u32 = WORLD + 0xf000;
/// The node field offsets by end and axis.
const NODE_FIELDS: u32 = 0x46_1ef0;

const fn object(i: u32) -> u32 {
    OBJECTS + i * 0x200
}

const OWNER: u32 = object(0);
const ARG: u32 = object(1);
const FIXED: u32 = object(2);
const OUT: u32 = object(3);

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

    fn capacity(&mut self) -> u32 {
        self.pick(&[0, 1, 2, 4, 16, 0x8000_0000, 0x8000_0010])
    }

    fn float(&mut self) -> u32 {
        match self.below(12) {
            0 => self.next(),
            1 => self.pick(&[0x7fc0_0000, 0x7fa0_0000, 1, 0x7f80_0000]),
            2 => 0,
            3 => 1.0f32.to_bits(),
            _ => ((self.below(64) as f32 - 32.0) * 0.5).to_bits(),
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
        world.set(MANAGER + 8, SCRATCH + 0x4000);
        let available = r.pick(&[0, 0x10, 0x100, 0x1000]);
        world.set(MANAGER + 0x0c, available);
        let block = r.pick(&[0, SCRATCH + 0x4000, SCRATCH]);
        world.set(MANAGER + 0x14, block);
        world.set(CHAIN, r.next());
        for i in 0..COUNT {
            for at in (0..0x200).step_by(4) {
                world.set(object(i) + at, object(r.below(COUNT)));
            }
            world.set(object(i), VTABLE);
        }
        world
    }

    fn set(&mut self, at: u32, v: u32) {
        self.0[(at - WORLD) as usize..][..4].copy_from_slice(&v.to_le_bytes());
    }

    fn half(&mut self, at: u32, v: u32) {
        self.0[(at - WORLD) as usize..][..2].copy_from_slice(&(v as u16).to_le_bytes());
    }

    fn byte(&mut self, at: u32, v: u32) {
        self.0[(at - WORLD) as usize] = v as u8;
    }

    /// An endpoint `{value, node}`.
    fn endpoint(&mut self, at: u32, value: u32, node: u32) {
        self.half(at, value);
        self.half(at + 2, node);
    }

    /// `{data, size, capacity}`.
    fn array(&mut self, at: u32, data: u32, size: u32, capacity: u32) {
        self.set(at, data);
        self.set(at + 4, size);
        self.set(at + 8, capacity);
    }
}

fn ascending(r: &mut Random, count: u32) -> Vec<u32> {
    let mut values: Vec<_> = (0..count).map(|_| 1 + r.below(40)).collect();
    values.sort_unstable();
    values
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
        xmm: std::array::from_fn(|_| {
            let lanes: [u32; 4] = std::array::from_fn(|_| r.float());
            let mut out = [0; 16];
            for (to, lane) in out.chunks_mut(4).zip(lanes) {
                to.copy_from_slice(&lane.to_le_bytes());
            }
            out
        }),
        ..CpuAbi::default()
    };
    world.set(SP, HARNESS_EXIT);
    for (i, v) in [ARG, FIXED, OUT, r.below(3)].into_iter().enumerate() {
        world.set(SP + 4 + 4 * i as u32, v);
    }
    let scales = |r: &mut Random, world: &mut World| {
        for at in [0x30, 0x34, 0x38] {
            let scale = r.pick(&[1.0f32, 2.0, 0.5, 0.0, 3.0].map(f32::to_bits));
            world.set(OWNER + at, scale);
        }
        for at in (0x10..0x30).step_by(4) {
            world.set(OWNER + at, r.float());
        }
    };
    match entry {
        0x2e_0020 => {
            scales(r, world);
            for (i, at) in [0x4c, 0x58, 0x64].into_iter().enumerate() {
                let table = LISTS + i as u32 * 0x400;
                world.set(OWNER + at, table);
                for j in 0..64 {
                    world.set(table + j * 4, r.next());
                }
            }
            for at in (0..12).step_by(2) {
                world.half(ARG + at, r.below(64));
            }
        }
        0x2e_0120 => {
            scales(r, world);
            for at in (0..16).step_by(4) {
                world.set(ARG + at, r.float());
            }
        }
        0x2e_1640 => {
            scales(r, world);
            for at in (0..16).step_by(4) {
                let shift = r.pick(&[16.0f32, -16.0, 3.0, -5.0, 0.0, 1e9].map(f32::to_bits));
                world.set(ARG + at, shift);
            }
            let size = r.below(3);
            let capacity = r.pick(&[size, 0x8000_0000 | size, 32]);
            world.array(OUT, SCRATCH, size, capacity);
            world.set(OWNER + 0x40, LISTS + 0x1000);
            for i in 0..16 {
                world.set(LISTS + 0x1000 + i * 16 + 0x0c, object(8 + r.below(8)));
            }
            for axis in 0..3 {
                let data = LISTS + axis * 0x100;
                world.set(OWNER + 0x4c + axis * 12, data);
                world.set(OWNER + 0x50 + axis * 12, r.below(8));
                for i in 0..8 {
                    let value = r.pick(&[0, 1, 2, 3, 8, 0x100, 0xfff8, 0xfffb, 0xfffc, 0xfffd]);
                    world.endpoint(data + i * 4, value, r.below(16));
                }
            }
        }
        0x2e_17d0 => {
            world.set(OWNER + 8, r.capacity());
        }
        0x2e_1850 | 0x2e_1980 | 0x2e_1ab0 | 0x2e_1be0 => world.set(SP + 4, r.below(48)),
        0x2e_18e0 | 0x2e_1a10 | 0x2e_1b40 | 0x2e_1c70 => {
            world.set(OWNER + 8, r.capacity());
            let data = r.pick(&[SCRATCH, SCRATCH + 0x4000]);
            world.set(OWNER + 0x0c, data);
            world.set(OWNER + 0x10, r.pick(&[0, 1, 3, 12, 0xffff_fff1]));
        }
        0x2e_2190 => {
            // `n` old endpoints between sentinels, then `m` sorted new ones.
            let (n, m) = (2 + r.below(5), 1 + r.below(4));
            let data = LISTS;
            world.set(OWNER, data);
            let mut old = ascending(r, n);
            (old[0], old[n as usize - 1]) = (0, 0xffff);
            for (i, v) in old.into_iter().chain(ascending(r, m)).enumerate() {
                world.endpoint(data + i as u32 * 4, v, r.below(8));
            }
            for (i, v) in [LISTS + 0x1000, n, m, r.below(3)].into_iter().enumerate() {
                world.set(SP + 4 + 4 * i as u32, v);
            }
        }
        0x2e_2370 => {
            let n = 3 + r.below(8);
            let capacity = r.pick(&[0, 1, 2, 32, 0x8000_0020]);
            world.array(OWNER, LISTS, n, capacity);
            for i in 0..n {
                world.endpoint(LISTS + i * 4, i, r.below(8));
            }
            // Ascending positions to remove, past the first sentinel.
            let removed: Vec<_> = (1..n - 1).filter(|_| r.below(3) == 0).collect();
            let removed = if removed.is_empty() {
                vec![1 + r.below(n - 2)]
            } else {
                removed
            };
            world.array(ARG, LISTS + 0x800, removed.len() as u32, 16);
            for (i, at) in removed.iter().enumerate() {
                world.half(LISTS + 0x800 + i as u32 * 2, *at);
            }
            for i in 0..8 {
                world.half(LISTS + 0x900 + i * 2, r.below(8));
            }
            world.set(FIXED, LISTS + 0x900);
            for (i, v) in [LISTS + 0x1000, ARG, r.below(3), FIXED]
                .into_iter()
                .enumerate()
            {
                world.set(SP + 4 + 4 * i as u32, v);
            }
        }
        0x2e_3b00 => nodes(r, world),
        0x2e_4f70 => {
            let requested = r.pick(&[0, 1, 2, 100, 0x7fff_ffff, u32::MAX]);
            world.set(SP + 0x0c, requested);
        }
        0x2e_4ff0 => {
            world.set(OWNER + 0x70, r.below(4));
            world.set(OWNER + 0x78, LISTS);
            for i in 0..4 {
                world.set(LISTS + i * 16 + 0x0c, r.capacity());
            }
            world.set(OWNER + 0x48, r.capacity());
        }
        0x30_f380 => to_dynamic(r, world),
        0x30_f960 => to_fixed(r, world),
        0x37_4093 | 0x37_41c3 => {
            cpu.ebp = ARG + 0x100;
            world.set(ARG + 0x100 - 0x34, OWNER);
            world.set(ARG + 0x100 - 0x10, FIXED);
        }
        _ => {}
    }
    cpu
}

/// The nodes, markers and axes the defragmentation renumbers.
fn nodes(r: &mut Random, world: &mut World) {
    let n = r.below(6);
    let (table, axes) = (LISTS, LISTS + 0x400);
    world.set(OWNER + 0x40, table);
    world.set(OWNER + 0x44, n);
    for i in 0..n {
        world.half(table + i * 16 + 8, i);
        let handle = r.pick(&[object(8) + 4 * i, 1 | 16 * i]);
        world.set(table + i * 16 + 0x0c, handle);
    }
    for axis in 0..3 {
        let data = axes + axis * 0x100;
        let size = r.below(8);
        world.set(OWNER + 0x4c + axis * 12, data);
        world.set(OWNER + 0x50 + axis * 12, size);
        for i in 0..8 {
            world.endpoint(data + i * 4, i, r.below(n.max(1)));
        }
    }
    let markers = LISTS + 0x800;
    world.set(OWNER + 0x70, r.below(3));
    world.set(OWNER + 0x78, markers);
    for i in 0..3 {
        let list = LISTS + 0x900 + i * 0x20;
        world.set(markers + i * 16 + 4, list);
        world.set(markers + i * 16 + 8, r.below(4));
        for j in 0..4 {
            world.half(list + j * 2, r.below(n.max(1)));
        }
    }
}

fn entity(r: &mut Random) -> u32 {
    object(16 + r.below(4))
}

/// Constraints among a few entities, and actions naming them.
fn graph(r: &mut Random, world: &mut World) {
    for i in 16..20 {
        world.byte(object(i) + 0x40, r.below(2));
        world.set(object(i) + 0x44, object(4));
    }
    for i in 8..16 {
        world.set(object(i) + 0x0c, entity(r));
        world.set(object(i) + 0x10, entity(r));
    }
    for i in 0..8 {
        world.set(LISTS + i * 4, object(8 + r.below(8)));
        world.set(LISTS + 0x100 + i * 4, object(24 + r.below(4)));
        world.set(LISTS + 0x200 + i * 4, object(24 + r.below(4)));
    }
}

/// The entity's constraint and action lists.
fn lists(r: &mut Random, world: &mut World, at: u32) {
    world.set(at + 0x88, LISTS);
    world.set(at + 0x8c, r.below(4));
    world.set(at + 0x94, LISTS + 0x100);
    world.set(at + 0x98, r.below(4));
}

fn to_dynamic(r: &mut Random, world: &mut World) {
    graph(r, world);
    let e = object(16);
    world.set(SP + 4, e);
    world.set(SP + 8, ARG);
    lists(r, world, e);
    let n = r.below(3);
    world.array(ARG, LISTS + 0x300, n, 4);
    for i in 0..3 {
        world.set(LISTS + 0x300 + i * 4, entity(r));
    }
    // The entity's island, the world's pending list and its fixed island.
    let size = r.below(3);
    let capacity = r.pick(&[size, 16]);
    world.array(object(4) + 0x58, SCRATCH + 0x100, size, capacity);
    let pending = r.below(4);
    let capacity = r.pick(&[0, pending, pending + 1, 16]);
    world.array(OWNER + 0x20, SCRATCH + 0x200, pending, capacity);
    world.set(OWNER + 0x2c, FIXED);
    world.array(FIXED + 0x4c, LISTS + 0x200, r.below(4), 16);
}

fn to_fixed(r: &mut Random, world: &mut World) {
    graph(r, world);
    let e = object(16);
    world.set(SP + 4, e);
    lists(r, world, e);
    world.array(object(4) + 0x58, LISTS, r.below(4), 16);
    world.set(OWNER + 0x2c, FIXED);
    let size = r.below(3);
    let capacity = r.pick(&[size, 16]);
    world.array(FIXED + 0x58, SCRATCH + 0x100, size, capacity);
}

fn pops(target: u32, resume: u32) -> u32 {
    if (STUBS..STUBS + 0x1000).contains(&target) {
        return match resume {
            0x30_f48e | 0x30_f99f => 0,
            0x2e_189e | 0x2e_19d2 | 0x2e_1b01 | 0x2e_1c2d | 0x2e_5072 | 0x30_f42f | 0x30_f5f7
            | 0x30_fa05 | 0x30_faa3 => 4,
            0x2e_192d | 0x2e_1a5f | 0x2e_1b90 | 0x2e_1cbc | 0x2e_4fb9 | 0x30_f443 | 0x30_fa12
            | 0x30_fa54 => 8,
            _ => 12,
        };
    }
    match target {
        batch::TAKE_WORDS
        | batch::TAKE_NODES
        | motion::ADD_ISLAND
        | motion::ADD_BROADPHASE
        | motion::STACK_ARRAY
        | motion::ISLAND_ADD_ENTITY
        | motion::ISLAND_REMOVE_ENTITY => 4,
        motion::SPLIT_CONSTRAINTS => 8,
        lifetime::CONSTRUCT => 0x0c,
        lifetime::DESTROY_EACH => 0x10,
        _ => 0,
    }
}

/// A callee's effect, returning what it writes. Both sides run the same one.
fn callee(target: u32, resume: u32, cpu: &mut CpuAbi, mem: &Guest, seed: u32) -> Vec<(u32, u32)> {
    let mut r = Random(seed.wrapping_mul(0x9e37_79b9) | 1);
    let word = |at: u32| mem.u32(at).unwrap_or(0);
    let ecx = cpu.ecx;
    let arg = |i: u32| word(cpu.esp.wrapping_add(4 * i));
    let mut writes = vec![];
    let mut answer = r.next();
    match (target, resume) {
        (ARRAY_GROW, _) => {
            let at = arg(1);
            writes.push((at + 8, r.pick(&[0x8000_0040, 0x40])));
        }
        (batch::TAKE_WORDS, 0x2e_3b58) => writes.push((ecx, SCRATCH + 0x800)),
        (batch::TAKE_WORDS, _) => writes.push((ecx, SCRATCH + 0x400)),
        (batch::TAKE_NODES, _) => writes.push((ecx, SCRATCH + 0x1000)),
        (motion::STACK_ARRAY, _) => {
            writes.extend([(ecx, SCRATCH + 0x2000), (ecx + 4, 0), (ecx + 8, 0x10)]);
        }
        (_, 0x2e_4fb9) => answer = object(4 + r.below(COUNT - 4)),
        (_, 0x30_f48e | 0x30_f99f) => answer = r.pick(&[0x0a, 0x0b, 1]),
        // An action's entities.
        (_, 0x30_f5f7 | 0x30_faa3) => {
            let out = arg(1);
            writes.extend([(out, SCRATCH + 0x2000), (out + 4, r.below(4))]);
            for i in 0..3 {
                writes.push((SCRATCH + 0x2000 + i * 4, object(16 + r.below(4))));
            }
        }
        (_, 0x2e_0156) => {
            let out = arg(2);
            writes.extend((0..4).map(|i| (out + 4 * i, r.float())));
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
        for n in 0..400u32 {
            let step = (site.run)(
                &mut Op {
                    c: &mut cpu,
                    m: &mut self.mem,
                },
                pc,
            );
            let mut ran = lifted::code::segment(&mut self.code, &mut oracle, &mut self.ram, 20_000);
            // Loops stay inside the body.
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
                if !seen.broken {
                    assert_eq!(at, HARNESS_EXIT, "{name}");
                }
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
                fault: kind @ (ir::Fault::SimdException | ir::Fault::FpError),
                ..
            } => {
                let reason = if matches!(kind, ir::Fault::SimdException) {
                    SIMD
                } else {
                    PENDING
                };
                assert_eq!(fault, raise(pc, reason), "{name}");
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
    // The quantisation range, the sign mask and the node field offsets.
    let mut constants = vec![(0x45_dbc0, 65532.0f32.to_bits())];
    constants.extend((0..4).map(|i| (0x41_24a0 + 4 * i, 0x8000_0000)));
    constants.extend((0..6).map(|i| (NODE_FIELDS + 4 * i, 2 * i)));
    for (at, v) in constants {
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
fn every_sweep_state_method_matches_the_original() {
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
            // A pending x87 exception, unmasked x87 and unmasked SSE ones.
            if case % 16 == 5 {
                cpu.x87.status = 0x8081;
                cpu.x87.control = 0x037e;
            }
            if case % 16 == 7 {
                cpu.x87.control = 0x0360;
            }
            if case % 16 == 3 {
                cpu.mxcsr = r.pick(&[0x1f00, 0x1e80, 0x0f80]);
            }
            pair.load(&world, MANAGER);
            pair.walk(site, cpu, case, &mut seen);
        }
        assert_eq!(
            seen.resumes,
            site.resumes.iter().copied().collect(),
            "{entry:#x} resumes"
        );
        if [0x2e_0020, 0x2e_0120, 0x2e_1640].contains(&entry) {
            assert!(seen.raised > 0, "{entry:#x} never raised");
        }
    }
}

// The object, argument, frame and manager pointers run off the world, so both
// sides stop on the same access with the same state.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn broken_pointers_fault_like_the_original() {
    const CUTS: [u32; 8] = [0, 0x10, 0x20, 0x40, 0x80, 0x140, 0x240, 0x300];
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
            for chain in 0..5 {
                for round in 0..8u32 {
                    case += 1;
                    let mut r = Random(entry ^ (case + round).wrapping_mul(0x9e37_79b9) | 1);
                    let mut world = World::new(&mut r);
                    let mut cpu = inputs(entry, &mut r, &mut world);
                    let end = SIZE - cut;
                    let mut manager = MANAGER;
                    match chain {
                        0 => cpu.ecx = end,
                        1 => world.set(SP + 4, end),
                        2 => manager = end,
                        3 => cpu.ebp = end + 0x40,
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

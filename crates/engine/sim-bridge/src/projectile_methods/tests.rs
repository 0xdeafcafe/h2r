use super::cpu::Trap;
use super::*;
use lifted::image::Image;
use runtime::TransferAbi;
use runtime::guest::Permissions;
use std::collections::{BTreeMap, BTreeSet};

const WORLD: u32 = 0x60_0000;
const SIZE: u32 = 0x64_0000;
const SP: u32 = 0x62_8000;
const STOP: u32 = 0x0bad_0000;
/// The pages holding every port and callee, mapped executable.
const CODE: std::ops::Range<u32> = 0x3_0000..0x20_0000;

const OBJECT_TABLE: u32 = WORLD;
const HEADERS: u32 = WORLD + 0x100;
const TAG_TABLE: u32 = WORLD + 0x200;
const GAME: u32 = WORLD + 0x300;
const MATERIALS: u32 = WORLD + 0x500;
const RANDOM: u32 = WORLD + 0x800;
const STRUCTURE: u32 = WORLD + 0x900;
const CLUSTERS: u32 = WORLD + 0xa00;
const PLANES: u32 = WORLD + 0xc00;
const TICKS: u32 = WORLD + 0xd00;
const VECTOR: u32 = WORLD + 0xd40;
const GRAVITY: u32 = WORLD + 0xd80;
const GLOBALS: u32 = WORLD + 0xe00;
const POINT: u32 = WORLD + 0x1000;
const OUT: u32 = WORLD + 0x1100;
const PARAMS: u32 = WORLD + 0x1200;
const GROUPS: u32 = WORLD + 0x1400;
const RESPONSES: u32 = WORLD + 0x1500;
const TAG: u32 = WORLD + 0x1800;
const OBJECTS: u32 = WORLD + 0x2000;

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

    fn pick(&mut self, from: &[u32]) -> u32 {
        from[self.below(from.len() as u32) as usize]
    }

    fn float(&mut self) -> u32 {
        self.pick(&[
            0,
            0,
            0x8000_0000,
            0x3f00_0000,
            0x3f80_0000,
            0x4040_0000,
            0xbf80_0000,
            0x7fc0_0000,
        ])
    }
}

struct World(Vec<u8>);

impl World {
    fn put(&mut self, at: u32, bytes: &[u8]) {
        let at = (at - WORLD) as usize;
        self.0[at..at + bytes.len()].copy_from_slice(bytes);
    }

    fn word(&mut self, at: u32, v: u32) {
        self.put(at, &v.to_le_bytes());
    }

    fn half(&mut self, at: u32, v: u32) {
        self.put(at, &(v as u16).to_le_bytes());
    }

    fn byte(&mut self, at: u32, v: u32) {
        self.put(at, &[v as u8]);
    }
}

fn world(r: &mut Random) -> World {
    let mut w = World(vec![0; (SIZE - WORLD) as usize]);
    for at in (WORLD..WORLD + 0x4000).step_by(4) {
        let v = r.float();
        w.word(at, v);
    }
    for at in (SP - 0x400..SP + 0x100).step_by(4) {
        let v = r.float();
        w.word(at, v);
    }
    w.word(OBJECT_TABLE + 0x44, HEADERS);
    for i in 0..4 {
        let object = OBJECTS + i * 0x400;
        w.byte(HEADERS + i * 12 + 3, r.below(3));
        w.word(HEADERS + i * 12 + 8, object);
        w.word(TAG_TABLE + i * 16 + 8, TAG);
        w.word(object, r.below(4));
        w.word(object + 4, r.below(16));
        // Parents only run forward, so every climb ends.
        let parent = i + 1 + r.below(3);
        w.word(object + 0x14, if parent < 4 { parent } else { u32::MAX });
        w.half(object + 0x2c, r.pick(&[0xffff, 0, 1]));
        w.byte(object + 0xc0, r.below(8));
        w.word(object + 0x144, r.pick(&[u32::MAX, 1]));
        w.word(object + 0x3e4, r.pick(&[u32::MAX, 1]));
        w.word(object + 0x3e8, r.pick(&[u32::MAX, 1]));
    }
    w.word(TAG + 0x94, r.below(3));
    w.word(TAG + 0x98, GROUPS);
    for i in 0..3 {
        w.word(GROUPS + i * 24, r.pick(&[0x636f_6e74, 0]));
    }
    w.word(TAG + 0xbc, r.below(0x800));
    for field in [0xec, 0x124, 0x144] {
        let v = r.pick(&[u32::MAX, 0, 7]);
        w.word(TAG + field, v);
    }
    w.word(GAME + 8, r.below(3));
    w.half(GAME + 0x132, r.below(4));
    w.word(GLOBALS + 0x150, 3);
    w.word(GLOBALS + 0x154, MATERIALS);
    // Material parents only run forward.
    for i in 0..3 {
        let parent = i + 1 + r.below(2);
        w.half(
            MATERIALS + i * 0xb4 + 8,
            if parent < 3 { parent } else { 0xffff },
        );
    }
    w.word(PARAMS + 0x19c, r.below(3));
    w.word(PARAMS + 0x1a0, RESPONSES);
    for i in 0..3 {
        w.half(RESPONSES + i * 0x58 + 0x10, r.below(4));
    }
    let owner = r.pick(&[u32::MAX, 0, 1, 2]);
    w.word(PARAMS + 0x60, owner);
    let team = r.pick(&[u32::MAX, 0]);
    w.word(PARAMS + 0x5c, team);
    w.word(RANDOM, r.next());
    w.word(STRUCTURE + 0x68, PLANES);
    w.word(STRUCTURE + 0xa0, CLUSTERS);
    for i in 0..2 {
        w.byte(CLUSTERS + i * 0xb0 + 0x70, r.pick(&[0xff, 0, 1, 0x81]));
        w.half(PLANES + i * 24 + 2, r.pick(&[0, 0xffff]));
    }
    w.half(TICKS + 2, r.pick(&[0, 30, 60]));
    w.word(GRAVITY, VECTOR + 0x20);
    w
}

fn globals() -> [(u32, u32); 12] {
    [
        (0x4e_0300, OBJECT_TABLE),
        (0x4e_3b44, TAG_TABLE),
        (0x4e_034c, GLOBALS),
        (0x4e_6948, GAME),
        (0x4e_7408, RANDOM),
        (0x4e_0348, STRUCTURE),
        (0x51_0c54, TICKS),
        (0x47_d8e0, 0x1234),
        (0x46_87b0, VECTOR),
        (0x46_87a4, VECTOR),
        (0x51_e9c4, VECTOR + 0x20),
        (0x46_86c4, 0),
    ]
}

/// The registers and stack arguments a port is entered with.
fn enter(entry: u32, cpu: &mut CpuAbi, w: &mut World, r: &mut Random) {
    let handle = r.below(4);
    let mut args = [0; 11];
    for arg in &mut args {
        *arg = r.below(2);
    }
    let maybe = |r: &mut Random, at: u32| r.pick(&[0, at]);
    (cpu.eax, cpu.ecx, cpu.edx) = (handle, r.next(), r.next());
    (cpu.ebx, cpu.esi, cpu.edi) = (r.next(), r.next(), r.next());
    match entry {
        0x0f_8200 => args[..2].copy_from_slice(&[handle, PARAMS]),
        0x0f_8db0 => cpu.ecx = POINT,
        0x0f_a580 => {
            (cpu.eax, cpu.edx) = (POINT + 12, OUT);
            (cpu.edi, cpu.ebx) = (maybe(r, OUT + 0x40), maybe(r, OUT + 0x20));
            args[..3].copy_from_slice(&[r.float(), POINT, maybe(r, OUT + 0x30)]);
        }
        0x0f_a6a0 => {
            cpu.ecx = maybe(r, POINT + 24);
            args = [
                POINT,
                POINT + 12,
                r.float(),
                r.float(),
                r.float(),
                r.float(),
                OUT,
                maybe(r, OUT + 0x20),
                maybe(r, OUT + 0x30),
                maybe(r, OUT + 0x40),
                maybe(r, OUT + 0x50),
            ];
        }
        0x0f_a7b0 => args[0] = r.float(),
        0x0f_a9a0 => args[0] = OUT,
        0x0f_a9f0 => args[..2].copy_from_slice(&[handle, r.below(2)]),
        0x0f_cdd0 => cpu.edi = POINT,
        0x0f_d0e0 => args[3] = POINT,
        0x0f_d3c0 => args[0] = handle,
        0x0f_d4c0 => args[..2].copy_from_slice(&[PARAMS, r.pick(&[0, 1, 2, 3, 0xffff])]),
        0x0f_d8b0 => args[0] = r.pick(&[u32::MAX, 0]),
        _ => {}
    }
    w.word(SP, STOP);
    for (i, &arg) in args.iter().enumerate() {
        w.word(SP + 4 + 4 * i as u32, arg);
    }
}

/// The stack bytes a callee pops.
fn pops(target: u32) -> u32 {
    match target {
        0x0f_a1a0 => 0x2c,
        0x0f_d740 => 0x18,
        0x0f_a580 => 0xc,
        0x0f_d8b0 | 0x1e_96a0 | 0x0b_aeb0 | 0x18_95f0 | 0x17_63a0 | 0x17_5fa0 | 0x18_9fe0 => 4,
        _ => 0,
    }
}

/// Apply a stubbed callee to a CPU stopped at it, and return the words it
/// stores.
fn callee(cpu: &mut CpuAbi, target: u32, r: &mut Random) -> Vec<(u32, u32)> {
    let mut stored = Vec::new();
    cpu.esp = cpu.esp.wrapping_add(4 + pops(target));
    if target == 0x0f_d740 {
        // Three sound tags, then three effect tags, in the caller's frame.
        for slot in 0..6 {
            stored.push((cpu.esp + 0x14 + 4 * slot, r.pick(&[u32::MAX, 0, 7])));
        }
    }
    cpu.eax = r.pick(&[0, 1, 7, u32::MAX]);
    cpu.ecx = 0x4444;
    cpu.edx = 0xdead;
    cpu.xmm[0] = u128::from(r.float()).to_le_bytes();
    cpu.eflags = 0x8d7;
    cpu.eflags_defined = 0x8d5;
    stored
}

fn assert_same(cpu: &CpuAbi, expected: &CpuAbi, tag: &str) {
    let registers = |c: &CpuAbi| [c.eax, c.ecx, c.edx, c.ebx, c.esp, c.ebp, c.esi, c.edi];
    assert_eq!(registers(cpu), registers(expected), "{tag}");
    assert_eq!(cpu.xmm, expected.xmm, "{tag}");
    assert_eq!(cpu.x87, expected.x87, "{tag}");
    assert_eq!(cpu.mxcsr, expected.mxcsr, "{tag}");
    assert_eq!(cpu.eflags, expected.eflags, "{tag}");
    assert_eq!(cpu.eflags_defined, expected.eflags_defined, "{tag}");
}

#[test]
fn ports_are_ordered_disjoint_and_resume_inside_themselves() {
    assert_eq!(PORTS.len(), 14);
    assert!(
        PORTS
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    assert_eq!(PORTS.iter().map(|p| p.len).sum::<usize>(), 3658);
    for port in PORTS {
        let end = port.entry + port.len as u32;
        assert!(CODE.contains(&port.entry) && CODE.contains(&end));
        assert!(
            port.resumes.iter().all(|&pc| pc > port.entry && pc < end),
            "{:#x}",
            port.entry
        );
    }
}

// Every register, flag, x87, SSE and byte against the lifted original at each
// call and at the return or fault.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_projectile_method_matches_retail_cpu_and_memory() {
    let image = Image::require();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let mut mem = Guest::new();
    mem.map_zeroed(0, SIZE, Permissions::RW).unwrap();
    mem.write_bytes(0, &ram.bytes, 1).unwrap();
    mem.protect_range(CODE.start, CODE.end - CODE.start, Permissions::RX)
        .unwrap();
    let same_memory = |mem: &Guest, bytes: &[u8], tag: &str| {
        let mut actual = vec![0; (SIZE - WORLD) as usize];
        mem.read_bytes(WORLD, &mut actual, 1).unwrap();
        assert!(actual == bytes[WORLD as usize..], "{tag} memory");
    };
    let mut reached = BTreeMap::<u32, BTreeSet<u32>>::new();
    for port in PORTS {
        let entry = port.entry;
        assert_eq!(
            fnv1a(image.xbe.bytes_at(entry, port.len).unwrap()),
            port.hash,
            "{entry:#x}"
        );
        for case in 0..1024u32 {
            let mut r = Random(entry ^ case.wrapping_mul(0x9e37_79b9) | 1);
            let tag = format!("{entry:#x} case {case}");
            let mut w = world(&mut r);
            let mut cpu = CpuAbi {
                eip: entry,
                esp: SP,
                ebp: r.next(),
                eflags: [2, 0x8d7][case as usize % 2],
                xmm: std::array::from_fn(|i| [i as u8 + 0x31; 16]),
                mxcsr: r.pick(&[0x1f80, 0x1f00, 0x1fc0, 0x7f80, 0x9f80]),
                ..CpuAbi::default()
            };
            enter(entry, &mut cpu, &mut w, &mut r);
            // Some cases fault: no objects, or no tags.
            match case % 16 {
                1 => w.word(OBJECT_TABLE + 0x44, 0xf000_0000),
                2 => w.word(TAG_TABLE + 8, 0xf000_0000),
                _ => {}
            }
            assert!(ram.load(WORLD, &w.0));
            mem.write_bytes(WORLD, &w.0, 1).unwrap();
            for (at, v) in globals() {
                assert!(ram.load(at, &v.to_le_bytes()));
                mem.write_bytes(at, &v.to_le_bytes(), 1).unwrap();
            }
            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut native = (port.body)(&mut cpu, &mut mem);
            for calls in 0.. {
                assert!(calls < 32, "{tag}");
                let retail = if entry == 0x0f_d8b0 {
                    // The speed multiplier can tail-jump without making a call.
                    lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100_000, |c| {
                        c.eip == STOP || c.eip == 0x1e_96a0
                    })
                    .map(|_| {
                        if oracle.eip == STOP {
                            TransferAbi::ret(STOP)
                        } else {
                            TransferAbi::jump(oracle.eip)
                        }
                    })
                } else {
                    lifted::code::segment(&mut code, &mut oracle, &mut ram, 100_000)
                };
                {
                    use ir::interp::Exit as ExitKind;
                    use lifted::code::StepError::Exit as Left;
                    match (&native, &retail) {
                        (Ok(_), Ok(_)) => {}
                        (Err(Trap::Memory(a)), Err(Left(ExitKind::Memory { fault, .. })))
                            if a.addr == fault.addr
                                && (a.access == runtime::guest::Access::Write) == fault.write => {}
                        (
                            Err(Trap::Simd(at)),
                            Err(Left(ExitKind::Fault {
                                pc,
                                fault: ir::Fault::SimdException,
                                ..
                            })),
                        ) if at == pc => {}
                        (
                            Err(Trap::Pending(at)),
                            Err(Left(ExitKind::Fault {
                                pc,
                                fault: ir::Fault::FpError,
                                ..
                            })),
                        ) if at == pc => {}
                        (
                            Err(Trap::Unmodelled(at)),
                            Err(Left(ExitKind::Stop {
                                pc,
                                reason: ir::StopReason::Unmodelled,
                            })),
                        ) if at == pc => {}
                        _ => panic!("{tag}: {native:?} {retail:?}"),
                    }
                }
                let mut expected = lifted::cpu::from_interp(&oracle);
                assert_same(&cpu, &expected, &tag);
                same_memory(&mem, &ram.bytes, &tag);
                let Ok(transfer) = native else {
                    break;
                };
                assert_eq!(Ok(transfer), retail, "{tag}");
                let (target, pc) = (transfer.target_pc, transfer.resume_pc);
                // A return, or `0xfd8b0`'s tail jump.
                if target == STOP || (port.resumes.is_empty() && port.calls.contains(&target)) {
                    break;
                }
                assert!(port.calls.contains(&target), "{tag} {target:#x}");
                assert!(port.resumes.contains(&pc), "{tag} {pc:#x}");
                reached.entry(entry).or_default().insert(pc);
                let seed = r.next() | 1;
                let stored = callee(&mut cpu, target, &mut Random(seed));
                callee(&mut expected, target, &mut Random(seed));
                for (at, v) in stored {
                    assert!(ram.load(at, &v.to_le_bytes()));
                    mem.write_bytes(at, &v.to_le_bytes(), 1).unwrap();
                }
                expected.eip = pc;
                oracle = lifted::cpu::to_interp(&expected);
                native = (port.resume)(&mut cpu, &mut mem, pc);
            }
        }
    }
    for port in PORTS
        .iter()
        .filter(|port| !port.resumes.is_empty() && !port.calls.is_empty())
    {
        assert!(reached.contains_key(&port.entry), "{:#x}", port.entry);
    }
    let mut dispatch = Dispatch::default();
    let bytes = |va, len| image.xbe.bytes_at(va, len).ok();
    install(&mut dispatch, bytes, entries()).unwrap();
    assert!(entries().all(|e| dispatch.override_name(e) == Some(NAME)));
    assert!(install(&mut dispatch, bytes, entries()).is_err());
}

#[test]
fn pending_x87_precedes_operand_and_failed_store_keeps_stack() {
    let mut c = CpuAbi::default();
    let mut g = Guest::new();
    c.x87.status = 0x8081;
    let fault = cpu::fld(&mut c, &g, (0xfa587, 0x100), WORLD).unwrap_err();
    let mut ctx =
        runtime::ExecCtx::new(runtime::Runtime::new(Guest::new(), Dispatch::default()), 1);
    let transfer = finish(&mut c, &mut ctx, Err(fault)).unwrap();
    assert!(matches!(
        ctx.event(transfer.event_id),
        Some(runtime::Event::GuestException {
            pc: 0xfa587,
            saved_eip: 0xfa587,
            exception: runtime::events::GuestException::FpError { status: 0x8081 },
            ..
        })
    ));
    c.x87.status = 0;
    g.map_zeroed(WORLD, 0x1000, Permissions::RW).unwrap();
    g.set_u32(WORLD, 1.0f32.to_bits()).unwrap();
    cpu::fld(&mut c, &g, (0xfa587, 0x100), WORLD).unwrap();
    let x = c.x87;
    assert_eq!(
        (x.instruction_pointer, x.opcode, x.data_pointer),
        (0xfa587, 0x100, WORLD)
    );
    assert_eq!((x.instruction_selector, x.data_selector), (8, 16));
    g.protect(WORLD, Permissions::RX).unwrap();
    assert!(matches!(
        cpu::fstp(&mut c, &mut g, (0xf834b, 0x19e), WORLD),
        Err(Trap::Memory(_))
    ));
    assert_eq!(c.x87, x);
}

#[test]
fn cyclic_parent_walks_resume_without_replaying_the_frame() {
    let mut g = Guest::new();
    g.map_zeroed(WORLD, SIZE - WORLD, Permissions::RW).unwrap();
    g.set_u32(HEADERS + 8, OBJECTS).unwrap();
    g.set_u32(GLOBALS + 0x150, 1).unwrap();
    g.set_u32(GLOBALS + 0x154, MATERIALS).unwrap();
    for pc in [0xf8291, 0xf8460, 0xf8626, 0xfd4e0, 0xfd520] {
        let port = PORTS
            .iter()
            .find(|port| port.resumes.contains(&pc))
            .unwrap();
        let mut c = CpuAbi {
            esp: SP,
            edx: HEADERS,
            ebp: GLOBALS,
            ..CpuAbi::default()
        };
        if pc == 0xf8460 {
            c.ebx = OBJECTS;
            c.edx = 0x8000;
        }
        if pc == 0xfd520 {
            c.ebx = 600;
            c.esi = 1;
            c.edx = OBJECTS;
        }
        for _ in 0..2 {
            assert_eq!(
                (port.resume)(&mut c, &mut g, pc).unwrap(),
                TransferAbi::resume(pc)
            );
            assert_eq!(c.esp, SP);
        }
        if pc == 0xf8460 {
            assert_eq!((c.ecx, c.eax), (512, 512));
        }
        if pc == 0xfd520 {
            assert_eq!((c.ecx, c.edx), (512, OBJECTS + 512 * 0x58));
        }
    }
}

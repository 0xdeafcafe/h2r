use super::cpu::Trap;
use super::*;
use lifted::image::Image;
use runtime::guest::Permissions;
use std::collections::{BTreeMap, BTreeSet};

const WORLD: u32 = 0x60_0000;
const SIZE: u32 = 0x64_0000;
const SP: u32 = 0x62_8000;
const STOP: u32 = 0x0bad_0000;

// Each of these is a block of its own.
const OBJECT_TABLE: u32 = WORLD;
const HEADERS: u32 = WORLD + 0x100;
const TAG_TABLE: u32 = WORLD + 0x200;
const GLOBALS: u32 = WORLD + 0x400;
const DEATH: u32 = WORLD + 0x600;
const SCALE: u32 = WORLD + 0x700;
const MODE: u32 = WORLD + 0x780;
const ORIGIN: u32 = WORLD + 0x7a0;
const VTABLE: u32 = WORLD + 0x7c0;
const VOBJECT: u32 = WORLD + 0x7e0;
const USERS: u32 = WORLD + 0x800;
const USER_DATA: u32 = WORLD + 0x900;
const USER_BITS: u32 = WORLD + 0xd00;
const ALLOCATOR: u32 = WORLD + 0xd40;
const EFFECT_TABLE: u32 = WORLD + 0xd80;
const PHYSICS_TABLE: u32 = WORLD + 0xe00;
const POINT: u32 = WORLD + 0xe80;
const PHYSICS: u32 = WORLD + 0x1000;
const REGIONS: u32 = WORLD + 0x1400;
const INDICES: u32 = WORLD + 0x1600;
const ENTRIES: u32 = WORLD + 0x1700;
const SECTIONS: u32 = WORLD + 0x1900;
const CONSTRAINTS: u32 = WORLD + 0x1b00;
const DAMAGE: u32 = WORLD + 0x1d00;
const ITERATOR: u32 = WORLD + 0x1f00;
const RECORD: u32 = WORLD + 0x2000;
const OUT: u32 = WORLD + 0x2400;
const POOLS: u32 = WORLD + 0x2800;
const EFFECTS: u32 = WORLD + 0x2c00;
const SCALES: u32 = WORLD + 0x2d00;
const OBJECTS: u32 = WORLD + 0x3000;
const TAG: u32 = WORLD + 0x4000;

const VCALLS: [u32; 2] = [0x7_0000, 0x7_0100];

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
        let value = self.pick(&[0, 0, 0x8000_0000, 0x3f00_0000, 0x3f80_0000, 0xbf80_0000]);
        if self.below(4) == 0 {
            f32::NAN.to_bits()
        } else {
            value
        }
    }

    /// `-1` or one of the four handles.
    fn handle(&mut self) -> u32 {
        self.pick(&[u32::MAX, 0, 1, 2, 3])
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
    for at in (WORLD..WORLD + 0x8000).step_by(4) {
        let v = r.float();
        w.word(at, v);
    }
    // The stack holds small values: counts, indices and bytes.
    for at in (SP - 0x5000..SP + 0x100).step_by(4) {
        let v = r.pick(&[0, 0, 1, 2, u32::MAX]);
        w.word(at, v);
    }
    for (table, data) in [
        (OBJECT_TABLE, HEADERS),
        (EFFECT_TABLE, EFFECTS),
        (PHYSICS_TABLE, PHYSICS),
    ] {
        w.word(table + 0x44, data);
    }
    for i in 0..4 {
        let object = OBJECTS + i * 0x400;
        w.byte(HEADERS + i * 12 + 3, r.below(4));
        w.word(HEADERS + i * 12 + 8, object);
        w.word(TAG_TABLE + i * 16 + 8, TAG);
        w.word(object, r.below(4));
        w.byte(object + 0xaa, r.below(4));
        // Links only run forward, so every walk ends.
        for link in [0xc, 0x10, 0x248, 0xd4] {
            let next = i + 1 + r.below(3);
            w.word(object + link, if next < 4 { next } else { u32::MAX });
        }
        for field in [0xb4, 0x12c, 0x13c] {
            let v = r.pick(&[u32::MAX, 0]);
            w.word(object + field, v);
        }
        w.half(object + 0x10a, r.pick(&[0, 4, 0x4000, 0x1000]));
        w.half(object + 0x120, r.below(5) * 8);
        w.half(object + 0x122, 0x300);
        for entry in 0..4 {
            w.byte(object + 0x302 + entry * 8, r.below(2));
        }
        w.byte(object + 0x3dc, r.below(2));
        let at = PHYSICS + i * 0xa0;
        w.word(at + 8, i);
        w.word(at + 0x70, REGIONS);
        w.word(at + 0x74, r.below(3));
    }
    let collision = r.handle();
    w.word(TAG + 0x38, collision);
    let physics = r.handle();
    w.word(TAG + 0x24, physics);
    w.word(TAG + 0x3c, ENTRIES);
    w.word(TAG + 0x5c, ENTRIES);
    w.word(TAG + 0x70, r.below(4));
    w.word(TAG + 0x74, ENTRIES);
    for i in 0..3 {
        w.word(REGIONS + 0x48 + i * 0x60, INDICES);
        w.word(REGIONS + 0x4c + i * 0x60, r.below(4));
    }
    for i in 0..4 {
        w.byte(INDICES + i, r.below(4));
        w.half(ENTRIES + i * 0x90, r.below(5));
        w.half(ENTRIES + i * 0x90 + 2, r.below(3));
        w.byte(ENTRIES + 5 + i * 0x10, r.below(3));
        let section = SECTIONS + i * 0x38;
        w.word(section, r.below(4));
        w.byte(section + 4, r.pick(&[0, 0x10]));
        w.word(section + 0x10, ENTRIES);
        w.half(section + 0x34, r.pick(&[0, 1, 0xffff]));
        w.half(CONSTRAINTS + 0x10 + i * 0x14, r.below(3));
        w.half(CONSTRAINTS + 0x12 + i * 0x14, r.below(3));
    }
    w.word(DAMAGE, r.pick(&[0, 0x80]));
    w.word(DAMAGE + 0xbc, r.below(5));
    w.word(DAMAGE + 0xc0, SECTIONS);
    w.word(DAMAGE + 0xe0, r.below(4));
    w.word(DAMAGE + 0xe4, CONSTRAINTS);
    w.word(GLOBALS + 0xd4, SCALE);
    w.word(GLOBALS + 0x144, DEATH);
    let effects = r.handle();
    w.word(DEATH + 0x14, effects);
    w.word(SCALE, POINT);
    w.word(SCALE + 4, SCALES);
    for i in 0..4 {
        w.word(SCALES + i * 12 + 4, POINT);
        w.word(SCALES + i * 12 + 8, SCALES + 0x40);
    }
    w.byte(MODE + 0xc, r.pick(&[0, 0, 4]));
    w.word(VOBJECT, VTABLE);
    w.word(VTABLE, VCALLS[0]);
    w.word(VTABLE + 4, VCALLS[1]);
    w.word(ALLOCATOR, VTABLE);
    for i in 0..2 {
        let owner = r.pick(&[0, VOBJECT]);
        w.word(POOLS + i * 0x200 + 0x30, owner);
    }
    w.word(ITERATOR, r.below(4));
    w.word(ITERATOR + 4, ENTRIES);
    for i in 0..4 {
        w.half(ENTRIES + 0x44 + i * 0x10, r.pick(&[0, 1, 0xffff]));
        w.half(ENTRIES + 0x46 + i * 0x10, r.pick(&[0, 1, 0xffff]));
    }
    w.word(USERS + 0x24, 0x40);
    w.word(USERS + 0x38, r.below(8));
    w.word(USERS + 0x44, USER_DATA);
    w.word(USERS + 0x48, USER_BITS);
    w.word(USER_BITS, r.next());
    for i in 0..8 {
        w.half(USER_DATA + i * 0x40 + 0x28, r.pick(&[0, 1, 0xffff]));
    }
    w
}

fn globals(r: &mut Random) -> [(u32, u32); 14] {
    [
        (0x4e_0300, OBJECT_TABLE),
        (0x4e_3b44, TAG_TABLE),
        (0x4e_034c, GLOBALS),
        (0x4e_6948, MODE),
        (0x46_7420, ORIGIN),
        (0x47_d8e0, r.next()),
        (0x46_86c4, r.pick(&[0, 0xffff])),
        (0x4e_8c24, USERS),
        (0x46_8758, ALLOCATOR),
        (0x51_ebfc, POOLS),
        (0x51_ec00, POOLS + 0x200),
        (0x4e_d28c, EFFECT_TABLE),
        (0x51_e9b8, PHYSICS_TABLE),
        (0x51_0c50, 0),
    ]
}

/// The registers and stack arguments a port is entered with.
fn enter(entry: u32, cpu: &mut CpuAbi, w: &mut World, r: &mut Random) {
    let handle = r.below(4);
    let mut args = [r.below(3), r.below(3), r.below(3), r.below(3)];
    (cpu.eax, cpu.ecx, cpu.edx) = (handle, handle, r.below(3));
    (cpu.ebx, cpu.esi, cpu.edi) = (handle, handle, handle);
    match entry {
        0x12_2cf0 => args = [POINT, POINT + 4, 0, 0],
        0x0d_5bc0 => cpu.edx = r.float(),
        0x0d_5c90 => {
            cpu.edi = r.pick(&[0, POINT]);
            cpu.ebx = r.pick(&[0, POINT + 4]);
        }
        0x0d_6660 => (cpu.edx, args[0]) = (RECORD, r.next()),
        0x0d_66d0 => args = [r.handle(), OUT, 0, 0],
        0x0d_8a40 => cpu.ebx = r.handle(),
        0x0d_8ae0 => {
            (cpu.eax, cpu.ecx, cpu.esi) = (OUT, r.handle(), r.below(3));
        }
        0x0d_9d60 => cpu.eax = r.below(2),
        0x0d_b760 => (cpu.eax, args[0], args[1]) = (r.below(4), handle, r.below(3)),
        0x0d_c0a0 | 0x0d_b5c0 | 0x0d_b670 => args[0] = handle,
        0x0d_b810 => args = [handle, r.below(32), 0, 0],
        0x0d_c310 => cpu.ecx = r.handle(),
        0x22_77b0 => cpu.eax = RECORD,
        0x22_a060 => {
            (cpu.eax, cpu.esi, args[0]) = (r.below(2), RECORD, r.below(2));
            for i in 0..4 {
                let v = r.handle();
                w.word(RECORD + 0x30 + i * 4, v);
            }
        }
        0x22_a4b0 => {
            cpu.edi = RECORD;
            w.word(RECORD + 0x24, r.below(4));
        }
        0x22_a560 => (cpu.ebx, args[0]) = (POINT, r.below(4)),
        _ => {}
    }
    if entry == 0x22_77b0 {
        w.half(RECORD + 8, r.pick(&[1, 1, 2]));
        w.byte(RECORD + 0x10, r.pick(&[0, 1, 2, 0xff]));
    }
    w.word(SP, STOP);
    for (i, &arg) in args.iter().enumerate() {
        w.word(SP + 4 + 4 * i as u32, arg);
    }
}

/// The stack bytes a callee pops.
fn pops(target: u32) -> u32 {
    match target {
        0x17_6ad0 => 0x1c,
        0x0d_aaa0 => 0x18,
        0x17_6870 | 0x13_ddd0 | 0x0d_a110 => 0x14,
        0x0b_a6f0 | 0x0d_6800 | 0x22_7990 => 0x10,
        0x0b_8d30 | 0x0d_b110 | 0x0d_bc80 | 0x22_94a0 | 0x16_b5f0 => 0xc,
        0x0b_58c0 | 0x0d_9d60 | 0x0d_b4c0 | 0x18_1a80 => 8,
        0x0b_adc0 | 0x0b_a1d0 | 0x0d_6660 | 0x0d_6bc0 | 0x0d_9490 | 0x0d_9640 | 0x17_7260
        | 0x07_0000 | 0x07_0100 => 4,
        _ => 0,
    }
}

/// Apply a stubbed callee to a CPU stopped at it, and return the words it
/// stores.
fn callee(
    cpu: &mut CpuAbi,
    target: u32,
    calls: u32,
    stack: &[u32; 6],
    r: &mut Random,
) -> Vec<(u32, u32)> {
    let mut stored = Vec::new();
    let allocation = cpu.eax;
    cpu.eax = match target {
        0x0d_5b60 => r.pick(&[0, DAMAGE, DAMAGE]),
        0x0b_adc0 => r.pick(&[0, OBJECTS]),
        0x13_ddd0 => r.pick(&[u32::MAX, 0, 1]),
        0x1e_b1b0 => ITERATOR,
        0x07_0000 => r.pick(&[0, RECORD]),
        // The walk over children ends.
        0x0d_0690 => u32::from(calls < 6 && r.below(3) != 0),
        _ => r.pick(&[0, 1, 2, 0x100, 0x101, u32::MAX]),
    };
    match target {
        0x0d_aaa0 => {
            for i in 0..13 {
                stored.push((stack[5] + i * 4, r.pick(&[0, 0, 4, 0x1_0001])));
            }
        }
        0x1e_b1b0 => {
            stored.push((cpu.ecx, 0x10));
            stored.push((cpu.edx, calls << 16));
        }
        _ => {}
    }
    if target == 0x32_0560 {
        // `__chkstk` moves the stack down by `eax`.
        cpu.esp = cpu.esp.wrapping_add(4).wrapping_sub(allocation);
    } else {
        cpu.esp = cpu.esp.wrapping_add(4 + pops(target));
    }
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
    assert_eq!(PORTS.len(), 28);
    assert!(targets().any(|target| target == 0x12_2cf0));
    assert!(
        PORTS
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    assert_eq!(PORTS.iter().map(|p| p.len).sum::<usize>(), 4984);
    for port in PORTS {
        let end = port.entry + port.len as u32;
        assert!(
            port.resumes.iter().all(|&pc| pc > port.entry && pc < end),
            "{:#x}",
            port.entry
        );
    }
}

// Every register, flag, SSE state and byte against the lifted original at each
// call and at the return or fault.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_damage_math_port_matches_retail_cpu_and_memory() {
    let image = Image::require();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let mut mem = Guest::new();
    mem.map_zeroed(0, SIZE, Permissions::RW).unwrap();
    mem.write_bytes(0, &ram.bytes, 1).unwrap();
    mem.protect_range(0x3_0000, 0x30_0000, Permissions::RX)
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
            for (at, v) in globals(&mut r) {
                assert!(ram.load(at, &v.to_le_bytes()));
                mem.write_bytes(at, &v.to_le_bytes(), 1).unwrap();
            }
            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut native = (port.body)(&mut cpu, &mut mem);
            for calls in 0.. {
                assert!(calls < 512, "{tag}");
                let retail = lifted::code::segment(&mut code, &mut oracle, &mut ram, 100_000);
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
                if transfer.target_pc == STOP {
                    break;
                }
                let (target, pc) = (transfer.target_pc, transfer.resume_pc);
                assert!(
                    port.calls.contains(&target) || VCALLS.contains(&target),
                    "{tag} {target:#x}"
                );
                assert!(port.resumes.contains(&pc), "{tag} {pc:#x}");
                reached.entry(entry).or_default().insert(pc);
                let stack = std::array::from_fn(|i| mem.u32(cpu.esp + 4 + 4 * i as u32).unwrap());
                let mut side = Random(r.next() | 1);
                let mut again = Random(side.0);
                let stored = callee(&mut cpu, target, calls, &stack, &mut side);
                // The stub saw the CPU before the call on both sides.
                callee(&mut expected, target, calls, &stack, &mut again);
                for (at, v) in stored {
                    if ram.load(at, &v.to_le_bytes()) {
                        mem.write_bytes(at, &v.to_le_bytes(), 1).unwrap();
                    }
                }
                expected.eip = pc;
                oracle = lifted::cpu::to_interp(&expected);
                native = (port.resume)(&mut cpu, &mut mem, pc);
            }
        }
    }
    for port in PORTS.iter().filter(|port| !port.resumes.is_empty()) {
        assert!(reached.contains_key(&port.entry), "{:#x}", port.entry);
    }
    let mut dispatch = Dispatch::default();
    let bytes = |va, len| image.xbe.bytes_at(va, len).ok();
    install(&mut dispatch, bytes, entries()).unwrap();
    assert!(entries().all(|e| dispatch.override_name(e) == Some(NAME)));
    assert!(install(&mut dispatch, bytes, entries()).is_err());
}

#[test]
fn comiss_preserves_flags_on_invalid_and_ignores_daz() {
    let mut c = CpuAbi {
        mxcsr: 0x1f00,
        eflags: 0x8d7,
        ..CpuAbi::default()
    };
    let before = c;
    let fault = cpu::comiss(&mut c, 0xd67c2, 0, 0x7fc0_0000).unwrap_err();
    assert_eq!(
        (c.eflags, c.eflags_defined),
        (before.eflags, before.eflags_defined)
    );
    assert_eq!(c.mxcsr, 0x1f01);
    let mut ctx =
        runtime::ExecCtx::new(runtime::Runtime::new(Guest::new(), Dispatch::default()), 1);
    let transfer = finish(&mut c, &mut ctx, Err(fault)).unwrap();
    assert!(matches!(
        ctx.event(transfer.event_id),
        Some(runtime::Event::GuestException {
            pc: 0xd67c2,
            saved_eip: 0xd67c2,
            exception: runtime::events::GuestException::SimdException,
            ..
        })
    ));
    // The guest CPU has no DAZ. Zero is less than the smallest positive
    // subnormal either way, and the denormal operand flag is sticky.
    for mxcsr in [0x1f80, 0x1fc0] {
        c.mxcsr = mxcsr;
        cpu::comiss(&mut c, 0xd67c2, 0, 1).unwrap();
        assert_eq!(c.eflags & cpu::STATUS, 1);
        assert_eq!(c.mxcsr, mxcsr | 2);
        cpu::comiss(&mut c, 0xd67c2, 0, 0).unwrap();
        assert_eq!(c.eflags & cpu::STATUS, 0x40);
        assert_eq!(c.mxcsr, mxcsr | 2);
    }
}

#[test]
fn failed_effect_count_write_keeps_flags() {
    let mut m = Guest::new();
    m.map_zeroed(WORLD, 0x1000, Permissions::RX).unwrap();
    let mut c = CpuAbi {
        ebx: WORLD,
        esp: SP,
        eflags: 0x8d7,
        ..CpuAbi::default()
    };
    let before = c;
    let Err(Trap::Memory(fault)) = impacts::expire_resume(&mut c, &mut m, 0x22_7801) else {
        panic!("expected a write fault");
    };
    assert_eq!(fault.addr, WORLD + 8);
    assert_eq!(c, before);
}

#[test]
fn cyclic_damage_owner_yields_at_the_tail_jump() {
    let mut g = Guest::new();
    g.map_zeroed(WORLD, SIZE - WORLD, Permissions::RW).unwrap();
    g.map_zeroed(0x4e_0000, 0x1000, Permissions::RW).unwrap();
    g.set_u32(0x4e_0300, OBJECT_TABLE).unwrap();
    g.set_u32(OBJECT_TABLE + 0x44, HEADERS).unwrap();
    g.set_u32(HEADERS + 8, OBJECTS).unwrap();
    let mut c = CpuAbi {
        esp: SP,
        esi: 42,
        ..CpuAbi::default()
    };
    assert_eq!(
        queries::owner(&mut c, &mut g).unwrap(),
        runtime::TransferAbi::jump(0xd66d0)
    );
    assert_eq!((c.esp, c.esi), (SP, 42));
    g.set_u32(OBJECTS + 0x248, u32::MAX).unwrap();
    g.set_u32(SP, STOP).unwrap();
    g.set_u32(SP + 8, OUT).unwrap();
    assert_eq!(
        queries::owner(&mut c, &mut g).unwrap(),
        runtime::TransferAbi::ret(STOP)
    );
    assert_eq!(c.esp, SP + 12);
}

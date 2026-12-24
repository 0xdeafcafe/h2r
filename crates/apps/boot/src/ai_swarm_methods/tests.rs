use super::usb_tree::{BUSY_HUBS, DEVICES, FREE_DEVICE, NOTIFY_ENDPOINT, PARENT_HUB, UNLINK_CHILD};
use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};

const SCRATCH: std::ops::Range<u32> = 0x60_0000..0x64_0000;
const DATA_GLOBALS: std::ops::Range<u32> = 0x44_0000..0x52_0000;
/// What a hidden component reads: `28f290` takes a null component pointer
/// and reads `+0x2c` and `+0x2b` from it, in retail too.
const LOW_PAGE: std::ops::Range<u32> = 0..0x1000;
/// Every entry, resume and stand-in.
const CODE: std::ops::Range<u32> = 0x3_0000..0x2a_0000;
const SP: u32 = 0x63_f000;

const OBJECT: u32 = 0x60_3000;
const COMPONENT: u32 = 0x200;
const SWARM: u32 = 0x60_5000;
const SPAWNER: u32 = 0x60_6000;
const ACTOR: u32 = 0x60_8000;
const PROP: u32 = 0x60_d000;
const CHARACTER: u32 = 0x61_2100;
const FLAGS: u32 = 0x61_2700;
const HEAP_AT: u32 = 0x61_3000;
const BLOCK: u32 = 0x61_4000;
const NORMAL: u32 = 0x61_4100;
const OUT: [u32; 3] = [0x61_4200, 0x61_4300, 0x61_4400];
const HUB: u32 = 0x61_5000;
const NODES: u32 = 0x61_6000;
const BITMAP: u32 = 0x61_5100;
const DEVICE: u32 = 0x61_5200;
const PARENT: u32 = 0x61_5600;
const ALLOCATED: u32 = 0x61_7000;
const STATE: u32 = 0x61_7100;

/// The allocator's virtual allocate.
const ALLOCATE: u32 = 0x70_0000;

const CASES: u32 = 400;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }
    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }
    fn pick<const N: usize>(&mut self, from: [u32; N]) -> u32 {
        from[self.below(N as u32) as usize]
    }
    fn float(&mut self) -> u32 {
        [0.0f32, 0.0, 1.5, -2.0, 1000.0, 3.25, 0.1, 50.0][self.below(8) as usize].to_bits()
    }
}

fn handle(rng: &mut Rng) -> u32 {
    rng.pick([u32::MAX, 0, 1, 2, 3])
}

/// The case's initial words.
fn world(rng: &mut Rng) -> Vec<(u32, u32)> {
    let mut w = vec![
        (OBJECTS, 0x60_1000),
        (0x60_1044, 0x60_2000),
        (SWARMS, 0x60_4000),
        (0x60_4044, SWARM),
        (SPAWNERS, SPAWNER),
        (ACTORS, 0x60_7000),
        (0x60_7044, ACTOR),
        (TIME, 0x60_b000),
        (0x60_b004, (1.0f32 / 30.0).to_bits()),
        (0x60_b008, 1000),
        (PROPS, 0x60_c000),
        (0x60_c044, PROP),
        (PROP_STATES, 0x60_e000),
        (0x60_e044, 0x60_f000),
        (TAGS, 0x61_1000),
        (ORIGIN, 0x61_2200),
        (UP_VECTOR, 0x61_2300),
        (ZERO_VECTOR, 0x61_2400),
        (ALLOCATOR, 0x61_2500),
        (0x61_2500, 0x61_2600),
        (0x61_2600, ALLOCATE),
        (HEAP, HEAP_AT),
        (HEAP_USED, rng.below(4) * 16),
        (EPSILON, 0.0001f32.to_bits()),
        (LENGTH_EPSILON, 0.0001f32.to_bits()),
        (ONE, 1.0f32.to_bits()),
        (STALE_SECONDS, 2.0f32.to_bits()),
        (JUMP_HEIGHT, 0.5f32.to_bits()),
        (BUSY_HUBS, rng.pick([0, 1, u32::MAX, 0x7fff_ffff])),
        (CHARACTER + 0x2c, rng.pick([0xffff, 0, 1, 2, 3]) << 16),
        (FLAGS, rng.pick([0, 1, 1, 1])),
        (ALLOCATED + 0x28, rng.next()),
        (STATE + 4, rng.next()),
        (BLOCK, rng.next()),
    ];
    for tag in 0..4 {
        w.push((0x61_1008 + 16 * tag, 0x61_2000));
    }
    w.push((0x61_2018, rng.pick([u32::MAX, 1, 2])));
    for at in [0x61_2200, 0x61_2300, 0x61_2400, NORMAL, BLOCK + 0x3c] {
        w.extend((0..3).map(|i| (at + 4 * i, 0)));
    }
    for at in [NORMAL, BLOCK + 0x3c] {
        for i in 0..3 {
            w.push((at + 4 * i, rng.float()));
        }
    }
    for i in 0..4 {
        let object = OBJECT + 0x400 * i;
        let component = object + COMPONENT;
        w.extend([
            (0x60_2000 + 12 * i, rng.next() & 0x01ff_0000),
            (0x60_2008 + 12 * i, object),
            (object + 0x14, handle(rng)),
            (object + 0xa8, rng.pick([0xc, 0xc, 0xc, 2]) << 16),
            (object + 0x108, rng.pick([0, 4]) << 16),
            (object + 0x12c, rng.pick([0, 1, 0x20, 0x21]) | 0x0005_0000),
            (object + 0x134, rng.pick([0, 0, 0, 0, 0, 1])),
            // The component, at `+0x200`; a set `+0x134` hides it.
            (object + 0x138, COMPONENT << 16),
        ]);
        // The next creature is always a later object, so chains end.
        let next = if i == 3 || rng.below(4) == 0 {
            u32::MAX
        } else {
            i + 1 + rng.below(3 - i)
        };
        w.extend([
            (component + 4, handle(rng)),
            (component + 8, handle(rng)),
            (component + 0xc, next),
            (component + 0x28, rng.pick([0, 1, 0x40, 0x41]) << 24),
            (component + 0x2c, rng.pick([0, 0, 0, 1])),
            (component + 0x4c, rng.pick([0, 1, 5, 0xffff])),
            (component + 0x50, handle(rng)),
            (
                component + 0x54,
                rng.next() & 0x0000_ffff | rng.below(2) << 24,
            ),
            (component + 0xa4, rng.below(2)),
            (component + 0xa8, rng.next()),
            (component + 0xac, rng.next()),
        ]);
        for at in (0x30..0x48).chain(0x58..0x64).chain(0x80..0xa4).step_by(4) {
            if at != 0x4c && at != 0x50 && at != 0x54 {
                w.push((component + at, rng.float()));
            }
        }
    }
    for i in 0..4 {
        let swarm = SWARM + 0x34 * i;
        w.extend([
            (swarm + 4, handle(rng)),
            (swarm + 0x14, rng.pick([0, 1, 1, 2])),
            (swarm + 0x18, handle(rng)),
            (swarm + 0x20, rng.pick([900, 999])),
            (swarm + 0x30, rng.below(2) << 8),
        ]);
        let actor = ACTOR + 0x888 * i;
        w.extend([
            (actor + 0xc, rng.below(2)),
            (actor + 0x18, rng.next()),
            (actor + 0x1c, rng.below(4)),
            (actor + 0x30, rng.next()),
            (actor + 0x7c, handle(rng)),
            (actor + 0x338, handle(rng)),
        ]);
        for at in (0x22c..0x244).step_by(4) {
            w.push((actor + at, rng.float()));
        }
        let prop = PROP + 0x3c * i;
        w.extend([(prop + 8, rng.below(4)), (prop + 0x20, rng.next())]);
    }
    for i in 0..5 {
        w.push((SPAWNER + 0x48 + 0x50 * i, handle(rng)));
    }
    // The USB tree: a device, its hub's endpoint table and free list.
    w.extend([
        (HUB + 0x78, rng.next()),
        (HUB + 0xe0, NODES),
        (DEVICES + 0x78, rng.next()),
        (DEVICES + 0xe0, NODES),
        (DEVICE, rng.pick([5, 2]) | rng.below(80) << 8),
        (
            DEVICE + 4,
            rng.pick([0xff, 0, 1, 2]) << 24 | rng.below(80) << 8,
        ),
        (DEVICE + 0xc, BITMAP),
        (DEVICE + 0x10, 0x61_5300),
        (DEVICE + 0x14, rng.next()),
        (0x61_5314, 0x61_5400),
        (PARENT + 4, rng.below(80) << 8),
        (PARENT + 0xc, BITMAP),
    ]);
    for i in 0..3 {
        w.push((0x61_5400 + 4 * i, rng.pick([0, 0x61_5500])));
    }
    for i in 0..12 {
        w.push((BITMAP + 4 * i, rng.next()));
    }
    w
}

/// `[eax, ecx, edx, ebx, esi, edi]` and the stack arguments.
fn inputs(entry: u32, rng: &mut Rng) -> ([u32; 6], Vec<u32>) {
    let mut r: [u32; 6] = std::array::from_fn(|_| rng.next());
    let mut args = Vec::new();
    let [eax, ecx, edx, ebx, esi, edi] = &mut r;
    let component = |rng: &mut Rng| OBJECT + 0x400 * rng.below(4) + COMPONENT;
    match entry {
        0x28dab0 => args = vec![rng.below(4), CHARACTER],
        0x28e200 => args = vec![rng.below(4)],
        0x28e390 => {
            args = vec![rng.below(4), rng.below(4), rng.below(2), rng.below(2)];
        }
        0x28e4b0 => {
            (*ecx, *edx) = (handle(rng), rng.pick([0, 1, 2, 3, 4]));
            (*ebx, *edi) = (OUT[0], OUT[1]);
            args = vec![OUT[2]];
        }
        0x28e5c0 => (*ecx, *eax) = (component(rng), rng.below(4)),
        0x28f0e0 => {
            (*eax, *ebx) = (NORMAL, BLOCK);
            args = vec![rng.below(4), rng.below(4)];
        }
        0x28f290 => {
            *eax = rng.below(4);
            args = vec![OUT[0], OUT[1]];
        }
        0x28f600 => *eax = rng.below(4),
        0x28f700 => args = vec![rng.below(4)],
        0x28fd00 => *esi = rng.below(4),
        0x28fe50 => args = vec![rng.below(4)],
        0x2900b0 => {
            (*edi, *ebx) = (rng.below(4), OUT[0]);
            args = vec![rng.float(), rng.float()];
        }
        0x290190 => (*ecx, *esi) = (rng.below(4), OUT[0]),
        0x2901e0 => (*eax, *ecx) = (rng.below(4), NORMAL),
        0x40c263 => {
            *ecx = HUB;
            args = vec![NODES + 32 * rng.below(16)];
        }
        0x40c428 => *ecx = BITMAP,
        0x40c4e6 => *ecx = DEVICE,
        _ => {}
    }
    (r, args)
}

/// A callee's effects and the bytes its `ret` pops. `seed` picks the result,
/// `arg` is the callee's first stack argument.
fn stand_in(
    target: u32,
    seed: u32,
    arg: u32,
    cpu: &mut CpuAbi,
    mut write: impl FnMut(u32, u32),
) -> u32 {
    let pick = |from: &[u32]| from[seed as usize % from.len()];
    let floats = [
        pick(&[0, 1.25f32.to_bits()]),
        (-3.5f32).to_bits(),
        8.0f32.to_bits(),
    ];
    let mut vector = |at: u32| {
        for (i, v) in (0..).zip(floats) {
            write(at.wrapping_add(4 * i), v);
        }
    };
    match target {
        OBJECT_POSITION => vector(cpu.esi),
        DIFFERENCE => vector(cpu.edi),
        CAST_JUMP => {
            vector(cpu.ecx);
            vector(cpu.esi);
        }
        CONTROL_DATA => {
            for i in 0..12 {
                write(cpu.edx + 4 * i, seed.rotate_left(i));
            }
        }
        NORMALIZE => cpu.xmm[0] = u128::from(pick(&[0, 1.0f32.to_bits()])).to_le_bytes(),
        // Let the deletion loop and the placement count move on.
        REMOVE_CREATURE => write(SWARM + 0x34 * (arg & 0xffff) + 0x18, u32::MAX),
        CREATE_CREATURE => write(SWARM + 0x34 * (arg & 0xffff) + 0x14, seed & 1),
        _ => {}
    }
    cpu.eax = match target {
        ALLOCATE => pick(&[0, ALLOCATED]),
        CHARACTER_FLAGS => FLAGS,
        NEW_DATUM => pick(&[u32::MAX, 0, 1, 2, 3]),
        PROP_STATE => STATE,
        DEATH_PROP => pick(&[u32::MAX, 0, 1, 2, 3]),
        PARENT_HUB => PARENT,
        CAST_JUMP | UNLINK_CHILD => seed & 1,
        _ => seed,
    };
    cpu.ecx = 0xdddd;
    if target != NEW_DATUM {
        cpu.edx = 0xeeee;
    }
    cpu.eflags = 0x246;
    match target {
        CAST_JUMP => 0x2c,
        PROP_NOTICE => 0x18,
        REMOVE_CREATURE => 0x10,
        NEW_DATA_ARRAY | CREATE_CREATURE | DEATH_PROP | DEATH_EFFECT | DEATH_DAMAGE
        | NOTIFY_ENDPOINT => 0xc,
        DELETE_ACTOR | CLUMP_NOTICE | MOVE_CREATURE => 8,
        ALLOCATE | CHECKSUM | DELETE_SWARM | FORGET_PROP | DETACH_OBJECT | ACCELERATE
        | UPDATE_CREATURE | UNLINK_CHILD | FREE_DEVICE => 4,
        _ => 0,
    }
}

#[test]
fn cyclic_creature_list_yields_at_the_next_link() {
    let mut m = Guest::new();
    m.map_zeroed(OBJECT, 0x1000, Permissions::RW).unwrap();
    m.set_u32(OBJECT + 8, OBJECT).unwrap();
    m.set_u32(OBJECT + 0x13a, COMPONENT).unwrap();
    m.set_u32(OBJECT + 0x818, 1).unwrap();
    let link = OBJECT + COMPONENT + 0xc;
    let mut c = CpuAbi {
        eax: OBJECT,
        edx: link,
        esp: OBJECT + 0x800,
        ..CpuAbi::default()
    };
    assert_eq!(
        walk_creatures(&mut c, &mut m).unwrap(),
        TransferAbi::resume(CREATURE_LOOP)
    );
    assert_eq!((c.edx, c.esp), (link, OBJECT + 0x800));
}

#[test]
fn jump_multiply_traps_after_the_first_store() {
    let mut m = Guest::new();
    m.map_zeroed(SP, 0x1000, Permissions::RW).unwrap();
    let mut c = CpuAbi {
        esp: SP,
        ebx: SP + 0x100,
        mxcsr: 0x1f00,
        eflags: 0xad7,
        ..CpuAbi::default()
    };
    m.set_u32(SP + 4, 2.0f32.to_bits()).unwrap();
    m.set_u32(SP + 8, 3.0f32.to_bits()).unwrap();
    m.set_u32(SP + 12, 0x7f80_0001).unwrap();
    m.set_u32(c.ebx + 4, 0xcccc_cccc).unwrap();
    let mut ctx = ExecCtx::new(Runtime::new(m, Dispatch::default()), 1);
    let step = jump_found(&mut c, &mut ctx.memory());
    let transfer = finish(&mut c, &mut ctx, step).unwrap();
    assert!(matches!(
        ctx.event(transfer.event_id),
        Some(Event::GuestException {
            pc: 0x290165,
            saved_eip: 0x290165,
            exception: runtime::events::GuestException::SimdException,
            ..
        })
    ));
    assert_eq!((c.eip, c.esp, c.eflags), (0x290165, SP, 0xad7));
    assert_eq!(low(&c, 1), 0x7f80_0001);
    assert_eq!(c.mxcsr & 0x3f, 1);
    let m = ctx.memory();
    assert_eq!(m.u32(c.ebx).unwrap(), 6.0f32.to_bits());
    assert_eq!(m.u32(c.ebx + 4).unwrap(), 0xcccc_cccc);
}

#[test]
fn busy_hub_write_fault_preserves_flags() {
    let mut m = Guest::new();
    m.map_zeroed(BUSY_HUBS & !0xfff, 0x1000, Permissions::READ)
        .unwrap();
    for site in &usb_tree::SITES[2..4] {
        let mut c = CpuAbi {
            eflags: 0x8d7,
            eflags_defined: 0x41,
            ..CpuAbi::default()
        };
        let fault = (site.run)(site.entry, &mut c, &mut m).unwrap_err();
        assert_eq!(fault.addr, BUSY_HUBS);
        assert_eq!((c.eflags, c.eflags_defined), (0x8d7, 0x41));
    }
}

#[test]
fn sites_are_in_address_order() {
    assert_eq!(SITES.len(), 15);
    assert_eq!(usb_tree::SITES.len(), 5);
    for sites in [SITES, usb_tree::SITES] {
        assert!(
            sites
                .windows(2)
                .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
        );
    }
    assert!(entries().chain(targets()).all(|p| p < 0x40_0000));
    assert!(
        usb_tree::entries()
            .chain(usb_tree::targets())
            .all(|p| p >= 0x40_0000)
    );
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_swarm_function_matches_the_original() {
    compare_sites(SITES, false);
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_usb_tree_function_matches_the_original() {
    compare_sites(usb_tree::SITES, true);
}

fn compare_sites(sites: &[Site], usb: bool) {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(SCRATCH);
    for site in sites {
        let entry = site.entry;
        let mut stands = site.calls.to_vec();
        if !usb {
            stands.push(ALLOCATE);
        }
        let mut reached = BTreeSet::new();
        for case in 0..CASES {
            let mut rng = Rng(u64::from(entry) << 32 | u64::from(case) * 0x9e37_79b9 + 1);
            let words = world(&mut rng);
            let (registers, args) = inputs(entry, &mut rng);
            let seed = rng.next();
            let label = format!("{entry:#x} case {case} {registers:x?} {args:x?}");

            let mut mem = Guest::new();
            if usb {
                mem.map_zeroed(0x40_9000, 0x4000, Permissions::RX).unwrap();
            } else {
                mem.map_zeroed(CODE.start, CODE.end - CODE.start, Permissions::RX)
                    .unwrap();
                mem.map_zeroed(ALLOCATE, 0x1000, Permissions::RX).unwrap();
            }
            for range in [LOW_PAGE, DATA_GLOBALS, SCRATCH] {
                let len = range.end - range.start;
                mem.map_zeroed(range.start, len, Permissions::RW).unwrap();
                assert!(ram.load(range.start, &vec![0; len as usize]));
            }
            let stack = [(SP, HARNESS_EXIT)].into_iter().chain(
                args.iter()
                    .enumerate()
                    .map(|(i, &v)| (SP + 4 + 4 * i as u32, v)),
            );
            for (at, value) in words.into_iter().chain(stack) {
                mem.set_u32(at, value).unwrap();
                assert!(ram.load(at, &value.to_le_bytes()));
            }

            let mut dispatch = Dispatch::default();
            if usb {
                usb_tree::install(
                    &mut dispatch,
                    |at, len| image.xbe.bytes_at(at, len).ok(),
                    std::iter::once(entry),
                )
                .unwrap();
            } else {
                let root = Root {
                    entry,
                    feature: FEATURE.into(),
                    point: NAME.into(),
                };
                install(&mut dispatch, image.xbe, &[root]).unwrap();
            }
            let calls = Arc::new(Mutex::new(0));
            for &target in &stands {
                let calls = calls.clone();
                dispatch.register_override(target, "test callee", move |c, ctx, _| {
                    let mut m = ctx.memory();
                    let mut call = calls.lock().unwrap();
                    *call += 1;
                    let arg = m.u32(c.esp.wrapping_add(4))?;
                    let pop = stand_in(target, seed.rotate_left(*call), arg, c, |at, v| {
                        m.set_u32(at, v).unwrap()
                    });
                    m.ret(c, pop)
                });
            }
            let rt = Runtime::new(mem, dispatch);
            let mut ctx = ExecCtx::new(rt.clone(), 1);
            let [eax, ecx, edx, ebx, esi, edi] = registers;
            let mut cpu = CpuAbi {
                eip: entry,
                esp: SP,
                eax,
                ecx,
                edx,
                ebx,
                ebp: 0x6666_0002,
                esi,
                edi,
                eflags: 0x8d7,
                xmm: [[0x55; 16]; 8],
                ..CpuAbi::default()
            };
            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut call = 0;
            loop {
                assert!(call < 2000, "{label}: no return");
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100_000, |c| {
                    c.eip == HARNESS_EXIT || stands.contains(&c.eip)
                })
                .unwrap_or_else(|e| panic!("{label}: {e}"));
                let mut c = lifted::cpu::from_interp(&oracle);
                if c.eip == HARNESS_EXIT {
                    break;
                }
                let word = |at: u32| {
                    let at = at as usize;
                    u32::from_le_bytes(ram.bytes[at..at + 4].try_into().unwrap())
                };
                let (resume, arg) = (word(c.esp), word(c.esp + 4));
                reached.insert(resume);
                call += 1;
                let target = c.eip;
                let pop = stand_in(target, seed.rotate_left(call), arg, &mut c, |at, v| {
                    assert!(ram.load(at, &v.to_le_bytes()));
                });
                c.esp += 4 + pop;
                c.eip = resume;
                oracle = lifted::cpu::to_interp(&c);
            }

            let result = Runner {
                max_transfers: 2000,
            }
            .run(&mut cpu, &mut ctx, entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{label}: {result:?}"
            );
            let mut expected = lifted::cpu::from_interp(&oracle);
            expected.eip = cpu.eip;
            assert_eq!(cpu, expected, "{label}");
            let m = rt.memory();
            for range in [LOW_PAGE, DATA_GLOBALS, SCRATCH] {
                let original = &ram.bytes[range.start as usize..range.end as usize];
                crate::callback_abi::assert_memory(&m, range.start, original, &label);
            }
        }
        for resume in site.resumes {
            assert!(
                *resume == CREATURE_LOOP || reached.contains(resume),
                "{entry:#x} never called to {resume:#x}"
            );
        }
    }
}

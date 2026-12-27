use super::*;
use lifted::image::Rng;
use runtime::events::GuestException;
use runtime::guest::{Access, FaultReason, Permissions};
use runtime::{Dispatch, Event, ExecCtx, Runtime};

const WORLD: u32 = 0x70_0000;
const SIZE: u32 = 0x72_0000;
const SP: u32 = WORLD + 0x1_e000;
const STOP: u32 = 0x00ff_0000;

const POOL: u32 = WORLD + 0x100;
const USERS_AT: u32 = WORLD + 0x200;
const OBJECT_POOL: u32 = WORLD + 0x300;
const GLOBALS_AT: u32 = WORLD + 0x400;
const SCENARIO_AT: u32 = WORLD + 0x600;
const DATA: u32 = WORLD + 0x1000;
const ENTRIES: u32 = WORLD + 0x3400;
const UNITS: u32 = WORLD + 0x3800;
const TAGS_AT: u32 = WORLD + 0x5000;
const BIPED: u32 = WORLD + 0x7000;
const EFFECTS: u32 = WORLD + 0x7800;
const NETPOINTS: u32 = WORLD + 0x8000;
const OPTIONS_AT: u32 = WORLD + 0x8800;
const ENGINE_AT: u32 = WORLD + 0x9c00;
const CLOCK_AT: u32 = WORLD + 0xac00;
const JUGGERNAUT_AT: u32 = WORLD + 0xad00;
const CTF_AT: u32 = WORLD + 0xb000;
const VECTORS: u32 = WORLD + 0xb400;
const ARG: u32 = WORLD + 0xc000;
const POINTS: u32 = WORLD + 0xc400;
const OUT: u32 = WORLD + 0xc800;

#[test]
fn ports_are_ordered_disjoint_and_resume_inside_themselves() {
    assert_eq!(PORTS.len(), 14);
    assert!(
        PORTS
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    for port in PORTS {
        let end = port.entry + port.len as u32;
        assert!(
            port.resumes.iter().all(|&pc| pc > port.entry && pc < end),
            "{:#x}",
            port.entry
        );
    }
}

fn pick<const N: usize>(rng: &mut Rng, from: [u32; N]) -> u32 {
    from[rng.below(N as u32) as usize]
}

fn float(rng: &mut Rng) -> u32 {
    const VALUES: [f32; 8] = [0.0, 0.25, 0.5, 1.0, 2.5, -3.0, 100.0, f32::NAN];
    VALUES[rng.below(8) as usize].to_bits()
}

fn player_id(index: u32) -> u32 {
    ((index + 1) << 16) | index
}

fn some_player(rng: &mut Rng) -> u32 {
    match rng.below(4) {
        0 => u32::MAX,
        _ => player_id(rng.below(4)),
    }
}

#[derive(Default)]
struct Writes(Vec<(u32, Vec<u8>)>);

impl Writes {
    fn d(&mut self, at: u32, value: u32) {
        self.0.push((at, value.to_le_bytes().into()));
    }
    fn h(&mut self, at: u32, value: u32) {
        self.0.push((at, (value as u16).to_le_bytes().into()));
    }
    fn b(&mut self, at: u32, value: u32) {
        self.0.push((at, vec![value as u8]));
    }
}

/// The pointer chains and fields the bodies follow.
fn world(rng: &mut Rng) -> Writes {
    let mut w = Writes::default();
    for (global, value) in [
        (0x4e_8c20, USERS_AT),
        (0x4e_8c24, POOL),
        (0x4e_0300, OBJECT_POOL),
        (0x4e_034c, GLOBALS_AT),
        (0x4e_0350, SCENARIO_AT),
        (0x4e_3b44, TAGS_AT),
        (0x4e_6948, OPTIONS_AT),
        (0x4e_9ae8, ENGINE_AT),
        (0x51_0c54, CLOCK_AT),
        (0x51_0c9c, JUGGERNAUT_AT),
        (0x51_ec80, CTF_AT),
        (0x46_87b0, VECTORS),
        (0x46_87bc, VECTORS + 0x10),
        (0x46_8788, VECTORS + 0x20),
    ] {
        w.d(global, value);
    }
    for slot in 0..4 {
        w.d(0x55_e4d0 + slot * 4, pick(rng, [0, 1]));
    }
    w.d(POOL + 0x44, DATA);
    w.d(OBJECT_POOL + 0x44, ENTRIES);
    w.d(SCENARIO_AT + 0x11c, NETPOINTS);
    w.d(GLOBALS_AT + 0x16c, 1);
    w.d(TAGS_AT + 16 + 8, BIPED);
    w.d(BIPED + 0xc, BIPED + 0x100);
    w.d(BIPED + 0x100 + 0x534, EFFECTS);
    for offset in [0xe0, 0xe8, 0xf0] {
        w.d(EFFECTS + offset, pick(rng, [u32::MAX, 3]));
    }
    w.b(OPTIONS_AT + 0xc, pick(rng, [0, 4]));
    w.d(OPTIONS_AT + 0x180, pick(rng, [0, 9]));
    w.b(OPTIONS_AT + 0x22c, pick(rng, [0, 2]));
    w.h(OPTIONS_AT + 0x230, rng.below(4));
    w.d(OPTIONS_AT + 0x234, rng.below(4));
    w.d(OPTIONS_AT + 0x240, rng.below(3));
    w.b(OPTIONS_AT + 0x1128, pick(rng, [0, 0, 1]));
    w.d(ENGINE_AT + 0x24, pick(rng, [u32::MAX, 3]));
    w.d(ENGINE_AT + 0xc14, rng.below(4));
    w.h(CLOCK_AT + 2, 30);
    w.d(CLOCK_AT + 4, float(rng));
    w.d(CLOCK_AT + 8, rng.below(64));
    w.h(JUGGERNAUT_AT, rng.below(0x10));
    for team in 0..8 {
        w.h(CTF_AT + 0x14 + team * 2, pick(rng, [0xffff, 0, 3]));
        w.h(CTF_AT + 0x26 + team * 2, pick(rng, [0xffff, 1, 2]));
        w.b(CTF_AT + 0x170 + team, rng.below(16));
    }
    for slot in 0..16 {
        w.d(CTF_AT + 0x17c + slot * 4, some_player(rng));
        w.d(CTF_AT + 0x1b4 + slot * 4, rng.below(64));
    }
    w.b(CTF_AT + 0x1fc, rng.below(2));
    w.d(CTF_AT + 0x200, rng.below(64));
    for user in 0..4 {
        w.d(USERS_AT + 0xc + user * 4, some_player(rng));
    }
    for player in 0..16 {
        let at = DATA + player * 0x21c;
        w.d(at + 0x2c, pick(rng, [u32::MAX, 0, 1]));
    }
    for unit in 0..4 {
        let at = UNITS + unit * 0x400;
        w.d(ENTRIES + unit * 12 + 8, at);
        w.d(at + 0x14, pick(rng, [u32::MAX, 0]));
        w.b(at + 0xaa, rng.below(3));
        w.d(at + 0x13c, some_player(rng));
        w.h(at + 0x17e, pick(rng, [0xffff, 0, 1, 3]));
    }
    for point in 0..8 {
        let at = NETPOINTS + point * 32;
        for offset in [0, 4, 8, 0xc] {
            w.d(at + offset, float(rng));
        }
        w.h(at + 0x16, rng.below(8));
    }
    for word in 0..64 {
        w.d(VECTORS + word * 4, float(rng));
        w.d(POINTS + word * 4, float(rng));
    }
    w
}

/// The registers and arguments of `entry`.
fn enter(entry: u32, rng: &mut Rng, cpu: &mut CpuAbi, w: &mut Writes) {
    let arg = match entry {
        0x19_cb90 => {
            cpu.edx = ARG;
            w.d(ARG + 4, rng.below(8));
            player_id(rng.below(4))
        }
        0x19_ce10 => {
            cpu.eax = ARG;
            w.d(ARG, rng.below(8));
            w.d(ARG + 8, pick(rng, [0, 0, 1]));
            0
        }
        0x19_cf20 => {
            w.d(ARG, rng.below(8));
            w.d(ARG + 4, rng.below(8));
            w.d(ARG + 8, pick(rng, [0, 0, 1]));
            w.d(ARG + 0xc, rng.below(2));
            ARG
        }
        0x24_1320 => {
            cpu.eax = rng.below(128);
            rng.below(2)
        }
        0x24_2510 | 0x24_2660 => {
            cpu.eax = player_id(rng.below(4));
            rng.below(2)
        }
        0x24_30a0 => {
            cpu.ecx = player_id(rng.below(20));
            cpu.eax = rng.below(2);
            0
        }
        0x24_3c00 => {
            cpu.edi = rng.below(4);
            0
        }
        0x2b_dd70 => {
            (cpu.ecx, cpu.edx, cpu.eax) = (POINTS, rng.below(4), OUT);
            w.d(ARG + 0x60, 8);
            ARG
        }
        0x2b_de90 => {
            (cpu.edx, cpu.esi) = (POINTS, OUT);
            cpu.xmm[2][..4].copy_from_slice(&float(rng).to_le_bytes());
            0
        }
        0x2b_e6d0 => {
            cpu.edi = pick(rng, [u32::MAX, 0, 1]);
            w.d(ARG + 0x60, pick(rng, [2, 4, 5, 8]));
            for offset in [0x164, 0x168, 0x16c, 0x170] {
                w.d(ARG + offset, float(rng));
            }
            ARG
        }
        _ => rng.below(4),
    };
    w.d(SP, STOP);
    w.d(SP + 4, arg);
    w.d(SP + 8, rng.below(2));
    w.d(SP + 0xc, rng.below(2));
}

fn vector(w: &mut Writes, rng: &mut Rng, at: u32) {
    for offset in [0, 4, 8] {
        w.d(at + offset, float(rng));
    }
}

/// A callee, the same on both sides: what it writes, its result and how many
/// argument bytes it pops.
fn callee(target: u32, cpu: &mut CpuAbi, mem: &Guest, rng: &mut Rng, call: usize) -> (Writes, u32) {
    let mut w = Writes::default();
    let arg = |offset: u32| mem.u32(cpu.esp + offset).unwrap();
    // The stack probe preserves ECX and EDX. The teleporter reads the
    // exit through EDX immediately after allocating its large frame.
    if target == 0x32_0560 {
        let frame = cpu.eax;
        assert_eq!(frame, 0xb85c);
        w.d(cpu.esp - 4, cpu.ecx);
        cpu.eax = arg(0);
        w.d(cpu.esp - frame, cpu.eax);
        return (w, 0u32.wrapping_sub(frame));
    }
    let ends = call > 24 || rng.below(4) == 0;
    let mut eax = rng.next_u64() as u32;
    match target {
        // A player standing on the entrance exercises both the blocked
        // and the clear exit. Independent random coordinates rarely do.
        0x0b_9dd0 if arg(0) == 0x19_cfc2 && rng.below(2) == 0 => {
            for (offset, register) in [(0, 7), (4, 6), (8, 5)] {
                w.d(cpu.esi + offset, cpu::low_ss(cpu, register));
            }
        }
        0x0b_9dd0 => vector(&mut w, rng, cpu.esi),
        0x0b_c190 => vector(&mut w, rng, cpu.ecx),
        0x19_ec40 => {
            eax = rng.below(5);
            for slot in 0..eax {
                w.d(arg(0x1c) + slot * 4, rng.below(8));
            }
        }
        0x19_f300 => {
            let index = rng.below(4);
            w.d(cpu.esi, DATA + index * 0x21c);
            w.d(cpu.esi + 8, player_id(index));
            eax = u32::from(!ends);
        }
        0x24_5ef0 => {
            w.d(arg(0xc), pick(rng, [u32::MAX, player_id(1)]));
            eax = rng.below(2);
        }
        0x19_f3c0 => eax = pick(rng, [u32::MAX, 0]),
        0x15_8990 => eax = pick(rng, [0, 1, 3, 0xffff]),
        0x24_2510 => eax = pick(rng, [u32::MAX, 0, 1]),
        0x24_21d0 => eax = pick(rng, [u32::MAX, 0, 3]),
        0x16_1e10 | 0x16_a440 | 0x16_bae0 | 0x19_cb90 => eax = rng.below(2),
        _ => {}
    }
    cpu.eax = eax;
    cpu.ecx = 0xdddd;
    cpu.edx = 0xeeee;
    cpu.eflags = 0x246;
    let pop = match target {
        0x19_ec40 => 0x1c,
        0x16_a440 => 0x20,
        0x0b_75a0 | 0x24_5ef0 => 0xc,
        0x0d_f5f0 | 0x0a_7840 | 0x0d_6c80 | 0x0b_58c0 => 8,
        0x19_cb90 | 0x19_f3c0 | 0x15_8990 | 0x24_2e00 | 0x0a_7810 | 0x17_6b60 | 0x0a_8040
        | 0x0d_6660 | 0x15_e360 | 0x2b_e3b0 | 0x24_e59f => 4,
        _ => 0,
    };
    (w, pop)
}

/// How a run ended other than by a call or return.
#[derive(Debug, PartialEq)]
enum Raised {
    /// The address, and whether it was a write.
    Memory(u32, bool),
    Guest(u32, GuestException),
    Unmodelled(u32),
}

/// What the lifted original raised, under the x87 status word it left.
fn retail_raised(error: lifted::StepError, status: u16) -> Raised {
    use ir::interp::Exit;
    let lifted::StepError::Exit(exit) = error else {
        panic!("{error}");
    };
    match exit {
        Exit::Memory { fault, .. } => Raised::Memory(fault.addr, fault.write),
        Exit::Fault {
            pc,
            fault: ir::Fault::SimdException,
            ..
        } => Raised::Guest(pc, GuestException::SimdException),
        Exit::Fault {
            pc,
            fault: ir::Fault::FpError,
            ..
        } => Raised::Guest(pc, GuestException::FpError { status }),
        Exit::Stop {
            pc,
            reason: ir::StopReason::Unmodelled,
        } => Raised::Unmodelled(pc),
        other => panic!("{other:?}"),
    }
}

/// The port's transfer, or what it raised, reported as its installed override
/// reports it.
fn delivered(cpu: &mut CpuAbi, ctx: &mut ExecCtx, step: cpu::Step) -> Result<TransferAbi, Raised> {
    let transfer = match cpu::finish(cpu, ctx, step) {
        Ok(transfer) => transfer,
        Err(fault) => {
            return Err(Raised::Memory(fault.addr, fault.access == Access::Write));
        }
    };
    match ctx.event(transfer.event_id) {
        None => Ok(transfer),
        Some(Event::GuestException {
            pc,
            saved_eip,
            exception,
            ..
        }) => {
            assert_eq!((pc, cpu.eip), (saved_eip, *pc));
            Err(Raised::Guest(*pc, *exception))
        }
        Some(Event::GeneratedStop {
            pc,
            saved_eip,
            reason: runtime::events::StopReason::Unmodelled,
            ..
        }) => {
            assert_eq!((pc, cpu.eip), (saved_eip, *pc));
            Err(Raised::Unmodelled(*pc))
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_refused_flag_or_timer_write_preserves_the_previous_flags() {
    let mut mem = Guest::new();
    mem.map_zeroed(WORLD, 0x1000, Permissions::READ).unwrap();
    let mut c = CpuAbi {
        eflags: 0x8d7,
        eflags_defined: 0x845,
        ..CpuAbi::default()
    };
    let before = (c.eflags, c.eflags_defined);
    let byte = cpu::update_byte(&mut c, &mut mem, WORLD, |value| value | 4).unwrap_err();
    assert_eq!(byte.access, Access::Write);
    assert_eq!((c.eflags, c.eflags_defined), before);
    let timer = cpu::dec_dword(&mut c, &mut mem, WORLD).unwrap_err();
    assert_eq!(timer.access, Access::Write);
    assert_eq!((c.eflags, c.eflags_defined), before);
    assert_eq!(mem.u32(WORLD).unwrap(), 0);
}

#[test]
fn a_pending_x87_exception_comes_before_the_operand_read() {
    let mem = Guest::new();
    let mut c = CpuAbi::default();
    c.x87.status = 0x0081;
    let fault = cpu::fld32(&mut c, &mem, (0x1234, 0xd944), 0x10).unwrap_err();
    assert_eq!(fault, cpu::raise(0x1234, FaultReason::UnsupportedDevice));
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_multiplayer_math_port_matches_retail_cpu_memory_and_calls() {
    let image = crate::lifted_diff::original_image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    let mut mem = Guest::new();
    mem.map_zeroed(0, SIZE, Permissions::RW).unwrap();
    mem.write_bytes(0, &ram.bytes, 1).unwrap();
    let mut ctx = ExecCtx::new(Runtime::new(Guest::new(), Dispatch::default()), 1);
    let (mut simd, mut pending) = (0, 0);
    let mut placed_exits = 0;
    let mut unvisited = Vec::new();
    let mut actual = vec![0; (SIZE - WORLD) as usize];
    for port in PORTS {
        let entry = port.entry;
        assert_eq!(
            fnv1a(image.xbe.bytes_at(entry, port.len).unwrap()),
            port.hash,
            "{entry:#x}"
        );
        let mut returned = 0;
        let mut resumes = std::collections::BTreeSet::new();
        for case in 0..1024u32 {
            let tag = format!("{entry:#x} case {case}");
            let mut rng = Rng(u64::from(entry) << 32 | u64::from(case));
            let noise = &mut ram.bytes[WORLD as usize..SIZE as usize];
            for word in noise.chunks_exact_mut(4) {
                word.copy_from_slice(&float(&mut rng).to_le_bytes());
            }
            mem.write_bytes(WORLD, noise, 1).unwrap();
            let mut cpu = CpuAbi {
                eip: entry,
                esp: SP,
                eax: rng.next_u64() as u32,
                ecx: rng.next_u64() as u32,
                edx: rng.next_u64() as u32,
                ebx: rng.next_u64() as u32,
                ebp: rng.next_u64() as u32,
                esi: rng.next_u64() as u32,
                edi: rng.next_u64() as u32,
                eflags: pick(&mut rng, [2, 0x8d7]),
                xmm: std::array::from_fn(|i| [i as u8 + 0x31; 16]),
                // Each rounding mode and flush to zero, then every exception, the
                // invalid one and the precision one unmasked.
                mxcsr: pick(
                    &mut rng,
                    [
                        0x1f80, 0x1f80, 0x1f80, 0x3f80, 0x5f80, 0x7f80, 0x9f80, 0x0000, 0x1f00,
                        0x0f80,
                    ],
                ),
                ..CpuAbi::default()
            };
            cpu.x87.control = pick(&mut rng, [0x37f, 0x37f, 0x27f, 0xc7f, 0x37e, 0x35f]) as u16;
            cpu.x87.tag = 0xffff;
            if case % 11 == 7 {
                // An invalid-operation exception already pending.
                cpu.x87.status = 0x0081;
            }
            let mut writes = world(&mut rng);
            enter(entry, &mut rng, &mut cpu, &mut writes);
            for (at, bytes) in writes.0 {
                assert!(ram.load(at, &bytes));
                mem.write_bytes(at, &bytes, 1).unwrap();
            }

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut step = (port.body)(&mut cpu, &mut mem);
            for call in 1.. {
                assert!(call < 256, "{tag}");
                let mut retail = lifted::code::segment(&mut code, &mut oracle, &mut ram, 100_000)
                    .map_err(|error| retail_raised(error, oracle.x87.status));
                if retail
                    .as_ref()
                    .is_ok_and(|transfer| transfer.target_pc == 0x11_c800)
                {
                    assert_eq!(entry, 0x19_cf20);
                    assert_eq!(retail, Ok(TransferAbi::call(0x11_c800, 0x19_d0b5)));
                    // Retail pushes ESI and EDI below its return address. The
                    // retained announce call overwrites that return slot.
                    let spill = oracle.gpr[4] - 8;
                    let range = spill as usize..spill as usize + 8;
                    let before: [u8; 8] = ram.bytes[range.clone()].try_into().unwrap();
                    let saved = [oracle.gpr[7].to_le_bytes(), oracle.gpr[6].to_le_bytes()].concat();
                    assert_eq!(
                        lifted::code::segment(&mut code, &mut oracle, &mut ram, 32).unwrap(),
                        TransferAbi::ret(0x19_d0b5),
                        "{tag} netpoint return"
                    );
                    assert_eq!(
                        &ram.bytes[range.clone()],
                        saved.as_slice(),
                        "{tag} netpoint spills"
                    );
                    assert_eq!(
                        mem.read::<8>(spill).unwrap(),
                        before,
                        "{tag} native scratch"
                    );
                    // Discard the verified dead frame before comparing the
                    // entire memory and CPU at the next retained call.
                    ram.bytes[range].copy_from_slice(&before);
                    placed_exits += 1;
                    retail = lifted::code::segment(&mut code, &mut oracle, &mut ram, 100_000)
                        .map_err(|error| retail_raised(error, oracle.x87.status));
                }
                let native = delivered(&mut cpu, &mut ctx, step);
                assert_eq!(native, retail, "{tag} call {call}");
                let mut expected = lifted::cpu::from_interp(&oracle);
                expected.eip = cpu.eip;
                assert_eq!(cpu, expected, "{tag} call {call}");
                mem.read_bytes(WORLD, &mut actual, 1).unwrap();
                assert!(
                    actual == ram.bytes[WORLD as usize..SIZE as usize],
                    "{tag} call {call} memory"
                );
                let transfer = match native {
                    Ok(transfer) => transfer,
                    Err(raised) => {
                        match raised {
                            Raised::Guest(_, GuestException::SimdException) => simd += 1,
                            Raised::Guest(_, GuestException::FpError { .. }) => pending += 1,
                            _ => {}
                        }
                        break;
                    }
                };
                if transfer == TransferAbi::ret(STOP) {
                    returned += 1;
                    break;
                }
                let (target, pc) = (transfer.target_pc, transfer.resume_pc);
                assert!(port.calls.contains(&target), "{tag} {target:#x}");
                assert!(port.resumes.contains(&pc), "{tag} {pc:#x}");
                resumes.insert(pc);
                let (writes, pop) = callee(target, &mut cpu, &mem, &mut rng, call);
                for (at, bytes) in writes.0 {
                    assert!(ram.load(at, &bytes), "{tag} {at:#x}");
                    mem.write_bytes(at, &bytes, 1).unwrap();
                }
                cpu.esp = cpu.esp.wrapping_add(4).wrapping_add(pop);
                cpu.eip = pc;
                oracle = lifted::cpu::to_interp(&cpu);
                step = (port.resume)(&mut cpu, &mut mem, pc);
            }
        }
        assert!(returned > 0, "{entry:#x} never returned");
        let missing: Vec<_> = port
            .resumes
            .iter()
            .filter(|pc| !resumes.contains(*pc))
            .collect();
        if !missing.is_empty() {
            unvisited.push((entry, missing));
        }
    }
    assert!(unvisited.is_empty(), "missed resumes {unvisited:x?}");
    assert!(simd > 0 && pending > 0, "{simd} {pending}");
    assert!(placed_exits > 0, "missed the clear teleporter exit");
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn netpoint_pose_matches_retail_word_for_word() {
    use engine::objectives::{NETGAME_FLAG_STRIDE, netgame_flag_facings, netgame_flags};
    use ir::interp::Memory;
    use sim_tags::{generated::layout::Scnr, netpoint::NetpointPose, read::f32_at};

    let image = crate::lifted_diff::original_image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WORLD..SIZE);
    assert!(ram.load(0x4e_0350, &SCENARIO_AT.to_le_bytes()));
    assert!(ram.load(
        Scnr::NETGAME_FLAGS.at(SCENARIO_AT),
        &NETPOINTS.to_le_bytes()
    ));
    assert!(ram.load(SP, &STOP.to_le_bytes()));

    let mut objectives = Guest::new();
    objectives.map_zeroed(0, SIZE, Permissions::RW).unwrap();
    objectives.set_u32(0x4e_0350, SCENARIO_AT).unwrap();
    objectives
        .set_u32(Scnr::NETGAME_FLAGS.at(SCENARIO_AT), NETPOINTS)
        .unwrap();

    let rows = [
        [0x0000_0000u32, 0x8000_0000, 0x3f80_0000, 0xc049_0fdb],
        [0x7f80_0000, 0xff80_0000, 0x7fc0_4321, 0x7f80_0001],
        [0x0000_0001, 0x807f_ffff, 0xc002_1000, 0x0000_0000],
    ];
    objectives
        .set_u32(Scnr::NETGAME_FLAGS_COUNT.at(SCENARIO_AT), rows.len() as u32)
        .unwrap();
    for (index, row) in rows.into_iter().enumerate() {
        let prefix = row.map(u32::to_le_bytes).concat();
        let address = NETPOINTS + index as u32 * NETGAME_FLAG_STRIDE;
        assert!(ram.load(address, &prefix));
        objectives.write_bytes(address, &prefix, 1).unwrap();
        let pose = NetpointPose::position_and_facing(|offset| {
            Ok::<_, core::convert::Infallible>(f32_at(&prefix, offset as usize))
        })
        .unwrap();
        let position = netgame_flags(&objectives).unwrap()[index].0;
        let facing = netgame_flag_facings(&objectives).unwrap()[index];
        for wrap in [0, 1 << 27] {
            let initial = CpuAbi {
                eip: 0x11_c800,
                eax: index as u32 + wrap,
                ecx: OUT,
                edx: OUT + 0x20,
                esp: SP,
                ..CpuAbi::default()
            };
            let mut cpu = lifted::cpu::to_interp(&initial);
            assert_eq!(
                lifted::code::segment(&mut code, &mut cpu, &mut ram, 32).unwrap(),
                TransferAbi::ret(STOP)
            );
            let mut expected = [0; 12];
            ram.read(OUT, &mut expected).unwrap();
            assert_eq!(
                pose.position
                    .map(|coordinate| coordinate.to_bits().to_le_bytes())
                    .concat(),
                expected
            );
            assert_eq!(position.map(f32::to_bits), pose.position.map(f32::to_bits));
            assert_eq!(pose.facing.to_bits(), ram.read_u32(OUT + 0x20).unwrap());
            assert_eq!(facing.to_bits(), pose.facing.to_bits());
        }
    }
}

use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

/// Entries, resumes and callees must be executable for the runner to take them.
const CODE: (u32, u32) = (0x1_0000, 0x40_0000);
/// The stand-in for virtual method `+0x1c`.
const VIRTUAL: u32 = 0x70_0000;
const SCRATCH: (u32, u32) = (0x61_0000, 0x62_0000);
/// The image's pages the bodies read or write, and the scratch.
const REGIONS: [(u32, u32); 6] = [
    (0x45_d000, 0x2000),
    (0x4c_e000, 0x2000),
    (0x4e_0000, 0x1000),
    (0x4e_3000, 0x1000),
    (0x46_8000, 0x1000),
    (SCRATCH.0, SCRATCH.1 - SCRATCH.0),
];

const SP: u32 = 0x61_f000;
const THIS: u32 = 0x61_5000;
const VTABLE: u32 = 0x61_5100;
const TABLE: u32 = 0x61_6000;
const HEADERS: u32 = 0x61_6100;
const TAGDATA: u32 = 0x61_6400;
const DEFINITION: u32 = 0x61_6800;

const UNIT: u32 = 0x61_7000;
const WEAPON: u32 = 0x61_8000;
const MAGAZINE: u32 = 0x61_9000;
const BARRELS: u32 = 0x61_9400;
const MAP: u32 = 0x61_a000;
const GLOBALS: u32 = 0x61_b000;
const EFFECTS: u32 = 0x61_c000;
const UNIT_ID: u32 = 0x1_0001;
const WEAPON_ID: u32 = 0x2_0002;
const TAG: u32 = 0x3_0003;

const fn record(i: u32) -> u32 {
    0x61_1000 + 0x400 * i
}

fn stubs() -> Vec<(u32, u32)> {
    CALLEES.into_iter().chain([(VIRTUAL + 0x1c, 12)]).collect()
}

fn pick(values: &[u32], k: u32) -> u32 {
    values[k as usize % values.len()]
}

/// Stand in for retained calls only. Give both paths identical clobbers,
/// writes and stack cleanup. Exercise error and success responses.
fn answer(target: u32, k: u32, n: u32, c: &mut CpuAbi) -> impl Iterator<Item = (u32, u32)> {
    let write = match target {
        0x0a_6900 => Some((c.edx, k * 3 % 0x50)),
        0x0b_8c00 => Some((c.ecx, 3)),
        0x0c_d7b0 => Some((
            c.eax,
            if k % 7 == 3 {
                0
            } else {
                0x0101_0101 >> (8 * ((k / 8) % 4))
            },
        )),
        0x08_2b30 => Some((c.edi, WEAPON_ID)),
        0x0b_5760 => Some((c.edi + 0x14, k << 8)),
        _ => None,
    };
    c.eax = match target {
        0x0a_58d0 if k % 13 == 12 => NONE,
        0x0a_58d0 if c.ecx == 2 => WEAPON_ID,
        0x0a_58d0 => UNIT_ID,
        0x0b_8c00 => record(10),
        0x19_59c0 => pick(
            &[0, 1, 2, 3, 4, 5, 7, 9, 10, 125, 126, 127, NONE],
            k + n * 3,
        ),
        0x19_57d0 => u32::from(k % 5 != n % 5),
        0x0b_56e0 => u32::from(k % 7 != n % 7),
        0x0a_0540 | 0x0e_6900 | 0x0c_d7b0 => u32::from(k % 9 != 8),
        _ => pick(&[0, 1, 2, 0x100, 0x101, 3], k + n * 5),
    };
    c.ecx = 0x4444;
    c.edx = 0xdead;
    c.eflags = 0x246;
    let aim =
        (target == 0x08_2b30 && k % 3 != 0).then(|| (c.edi + 0x1c + 4 * (k % 2), 1f32.to_bits()));
    write.into_iter().chain(aim)
}

fn world(entry: u32, k: u32, put: &mut impl FnMut(u32, u32)) -> [u32; 8] {
    let mut args = std::array::from_fn(|i| record(i as u32));
    put(THIS, VTABLE);
    put(VTABLE + 0x1c, VIRTUAL + 0x1c);
    put(OBJECTS, TABLE);
    put(TABLE + 0x44, HEADERS);
    put(HEADERS + 12, (k % 2) << 24);
    put(HEADERS + 12 + 8, UNIT);
    put(HEADERS + 24, 2 << 24);
    put(HEADERS + 24 + 8, WEAPON);
    put(TAGS, TAGDATA);
    put(TAGDATA + 3 * 16 + 8, DEFINITION);
    put(DEFINITION + 0x290, pick(&[1, 1, 1, 0, 2], k));
    put(DEFINITION + 0x2c0, k % 3);
    put(DEFINITION + 0x2c4, MAGAZINE);
    put(MAGAZINE + 10, 10 | (50 << 16));
    put(DEFINITION + 0x2d0, 2);
    put(DEFINITION + 0x2d4, BARRELS);
    put(BARRELS, 1 << 13);
    put(BARRELS + 0xec, 1 << 13);
    put(SCENARIO, if k % 7 == 6 { 0 } else { MAP });
    put(MAP + 0x3d8, k % 5);
    put(MAP + 0x3dc, record(9));
    put(0x4e_034c, MAP);
    put(MAP + 0x16c, TAG);
    put(DEFINITION + 12, GLOBALS);
    put(GLOBALS + 0x534, EFFECTS);
    put(EFFECTS + 0xe0, if k % 7 == 0 { NONE } else { 55 });
    put(EFFECTS + 0xf0, 79);
    put(0x46_87b0, record(11));
    put(0x46_87bc, record(12));
    put(UNIT, TAG);
    put(UNIT + 0x108, if k % 11 == 10 { 4 << 16 } else { 0 });
    put(UNIT + 0x210, 0x0100_0004);
    put(UNIT + 0x218, WEAPON_ID);
    put(UNIT + 0x21c, WEAPON_ID);
    put(UNIT + 0x24c, if k % 4 == 0 { UNIT_ID } else { NONE });
    put(WEAPON, TAG);
    put(WEAPON + 0x12c, u32::from(k % 9 == 7));
    put(WEAPON + 0x14c, NONE);
    put(WEAPON + 0x16c, 0xa500 | ((k & 1) << 6));
    put(WEAPON + 0x17e, 3);
    put(WEAPON + 0x184, 0.5f32.to_bits());
    put(WEAPON + 0x22a, 4 << 16 | 17);

    let stream = if entry == 0x0a_2470 {
        args[6]
    } else if entry == 0x0a_26d0 {
        args[4]
    } else {
        args[2]
    };
    put(stream, record(13));
    put(stream + 4, 8);
    put(stream + 16, pick(&[0, 7, 32, 63, 64, 65, NONE], k));
    let state = if entry == 0x0a_2470 { args[4] } else { args[3] };
    put(
        state + 0x94,
        pick(&[5, 12, 16, 24], k) | pick(&[2, 3, 0xffff, 31], k / 2) << 16,
    );
    put(
        state + 0x98,
        pick(&[4, 10, 11, 256], k) | pick(&[17, 50, 51, 2048], k / 2) << 16,
    );
    put(
        state + 0x9c,
        pick(&[0.5f32.to_bits(), 0, 1, f32::NAN.to_bits()], k),
    );
    let payload = args[3];
    put(args[1], 1);
    put(args[1] + 4, 2);
    match entry {
        0x0a_1eb0 | 0x0a_1f70 | 0x0a_2140 => {
            args[0] = WEAPON_ID;
            args[1] = if k % 5 == 1 {
                0x3fff
            } else {
                (k << 10) & 0x3fff
            };
        }
        0x0a_2310 => {
            put(args[0] + 4, 0);
            put(0x4c_ef68, if k % 2 == 0 { 0 } else { 1f32.to_bits() });
        }
        0x0a_23f0 => put(args[1], k << 10),
        0x0a_2470 => {
            args[1] = 0x3fff;
            args[7] = 3;
        }
        0x0a_27f0 => {
            put(args[0] + 0x9c, 0.5f32.to_bits());
            put(
                args[1] + 0x9c,
                pick(
                    &[0.5f32.to_bits(), 0.51f32.to_bits(), f32::NAN.to_bits()],
                    k / 2,
                ),
            );
        }
        0x0a_2870 => {
            put(args[0] + 0x18, payload);
            put(payload + 12, k & 1);
            put(payload + 0x38, (k >> 1) & 1);
        }
        0x0a_28e0 | 0x0a_2ba0 => {
            let p = if entry == 0x0a_28e0 { args[1] } else { payload };
            if entry == 0x0a_2ba0 && k % 6 == 5 {
                put(args[1], 2);
            }
            put(p, pick(&[0, 1, 0, 0, NONE, 8], k));
            put(p + 4, if k % 11 == 9 { NONE } else { TAG });
            put(p + 8, pick(&[0, 1, 0, 2], k));
            put(p + 12, (k & 1) | pick(&[0, 1, 4, 256], k / 2) << 16);
            put(p + 0x38, (k >> 1) & 1);
            put(p + 0x3c, 2);
            put(p + 0x40, k);
        }
        0x0a_30b0 | 0x0a_31c0 => {
            put(payload, (k & 1) | ((k / 2) % 3) << 16);
            put(payload + 4, if k % 3 == 2 { NONE } else { TAG });
        }
        0x0a_2f80 => put(args[1], k % 3 | (k % 10) << 16),
        0x0a_32d0 => {
            put(args[1], k | ((k % 10) << 16) | ((k % 11) << 24));
            put(args[1] + 4, k % 9);
        }
        0x0a_3420 => {
            put(payload, 0x0100_0004);
            put(payload + 4, k % 8);
        }
        0x0a_3600 => put(args[1], k % 3),
        0x0a_36a0 => {
            put(args[1], 2);
            put(payload, k % 3);
        }
        _ => {}
    }
    args
}
#[test]
fn the_bodies_are_ordered_and_resumes_are_their_own() {
    assert_eq!(SITES.len(), 34);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    let mut resumes = BTreeSet::new();
    for s in SITES {
        for &pc in s.resumes {
            assert!(pc > s.entry && pc < s.entry + s.len as u32, "{pc:#x}");
            assert!(resumes.insert(pc), "{pc:#x}");
        }
    }
    assert!(targets().all(|t| entries().all(|e| e != t)));
}

#[test]
fn reverse_baseline_fill_keeps_progress_on_fault() {
    let mut mem = Guest::new();
    mem.map_zeroed(SP, 0x1000, Permissions::RW).unwrap();
    let mut cpu = CpuAbi {
        esp: SP + 0x800,
        eflags: 0x402,
        ..CpuAbi::default()
    };
    mem.set_u32(cpu.esp + 0x10, SP + 4).unwrap();
    mem.set_u32(SP, NONE).unwrap();
    mem.set_u32(SP + 4, NONE).unwrap();
    let fault = baseline(0x0a_1f10, &mut cpu, &mut mem).unwrap_err();
    assert_eq!(fault.addr, SP - 4);
    assert_eq!((cpu.edi, cpu.ecx), (SP - 4, 0x26));
    assert_eq!((mem.u32(SP).unwrap(), mem.u32(SP + 4).unwrap()), (0, 0));
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_simulation_weapon_method_matches_retail_cpu_memory_and_calls() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(SCRATCH.0..SCRATCH.1);
    let pristine = ram.bytes.clone();
    let stubs = stubs();
    let roots: Vec<_> = entries()
        .map(|entry| Root {
            entry,
            point: NAME.into(),
            feature: FEATURE.into(),
        })
        .collect();
    let mut reached = BTreeSet::new();
    let mut resumed = BTreeSet::new();
    for s in SITES {
        for k in 0..64u32 {
            let label = format!("{:#x} case {k}", s.entry);

            let mut mem = Guest::new();
            mem.map_zeroed(CODE.0, CODE.1 - CODE.0, Permissions::RX)
                .unwrap();
            mem.map_zeroed(VIRTUAL, 0x1000, Permissions::RX).unwrap();
            for (start, len) in REGIONS {
                let range = start as usize..(start + len) as usize;
                ram.bytes[range.clone()].copy_from_slice(&pristine[range]);
                mem.map_zeroed(start, len, Permissions::RW).unwrap();
                if start == SCRATCH.0 {
                    for at in (start..start + len).step_by(4) {
                        let value = (at ^ k).wrapping_mul(0x9e37_79b9).rotate_left(k);
                        assert!(ram.load(at, &value.to_le_bytes()));
                    }
                }
                let range = start as usize..(start + len) as usize;
                mem.write_bytes(start, &ram.bytes[range], 1).unwrap();
            }
            let mut put = |at: u32, value: u32| {
                mem.set_u32(at, value).unwrap();
                assert!(ram.load(at, &value.to_le_bytes()));
            };
            let args = world(s.entry, k, &mut put);
            put(SP, HARNESS_EXIT);
            for (i, value) in (1..).zip(args) {
                put(SP + 4 * i, value);
            }

            let mut dispatch = Dispatch::default();
            install(&mut dispatch, image.xbe, &roots).unwrap();
            let seen = Arc::new(Mutex::new(Vec::new()));
            for &(target, pops) in &stubs {
                let seen = seen.clone();
                dispatch.register_override(target, "test callee", move |c, ctx, _| {
                    let n = {
                        let mut seen = seen.lock().unwrap();
                        seen.push(CpuAbi { eip: target, ..*c });
                        seen.len() as u32 - 1
                    };
                    let mut memory = ctx.memory();
                    for (at, value) in answer(target, k, n, c) {
                        memory.set_u32(at, value)?;
                    }
                    memory.ret(c, pops)
                });
            }
            let rt = Runtime::new(mem, dispatch);
            let mut ctx = ExecCtx::new(rt.clone(), 1);
            let mut cpu = CpuAbi {
                eip: s.entry,
                esp: SP,
                eax: 0x1111,
                ecx: THIS,
                edx: 0x3333,
                ebx: 0x4444,
                ebp: 0x6666,
                esi: 0x7777,
                edi: 0x8888,
                eflags: if matches!(s.entry, 0x09_dcd0 | 0x0a_1f10) && k & 1 != 0 {
                    0xed7
                } else {
                    0xad7
                },
                mxcsr: 0x1f80,
                xmm: [[0x55; 16]; 8],
                ..CpuAbi::default()
            };
            cpu.x87.control = 0x37f;
            cpu.x87.tag = 0xffff;

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut expected_seen = Vec::new();
            loop {
                assert!(expected_seen.len() < 24, "{label}: no return");
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 10_000, |c| {
                    c.eip == HARNESS_EXIT || stubs.iter().any(|&(t, _)| t == c.eip)
                })
                .unwrap_or_else(|e| panic!("{label}: {e}"));
                if oracle.eip == HARNESS_EXIT {
                    break;
                }
                let mut at = lifted::cpu::from_interp(&oracle);
                let (target, pops) = *stubs.iter().find(|&&(t, _)| t == at.eip).unwrap();
                let n = expected_seen.len() as u32;
                expected_seen.push(at);
                reached.insert(target);
                at.eip = ram.read_u32(at.esp).unwrap();
                if at.eip != HARNESS_EXIT {
                    resumed.insert(at.eip);
                }
                at.esp += 4 + pops;
                for (address, value) in answer(target, k, n, &mut at) {
                    assert!(ram.load(address, &value.to_le_bytes()));
                }
                oracle = lifted::cpu::to_interp(&at);
            }
            let result = Runner { max_transfers: 100 }.run(&mut cpu, &mut ctx, s.entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{label}: {result:?}"
            );
            assert_eq!(*seen.lock().unwrap(), expected_seen, "{label}: calls");
            let mut expected = lifted::cpu::from_interp(&oracle);
            expected.eip = cpu.eip;
            assert_eq!(cpu, expected, "{label}");
            let m = rt.memory();
            for (start, len) in REGIONS {
                let range = start as usize..(start + len) as usize;
                crate::callback_abi::assert_memory(&m, start, &ram.bytes[range], &label);
            }
        }
    }
    assert_eq!(
        reached,
        stubs.iter().map(|&(t, _)| t).collect(),
        "every callee"
    );
    assert_eq!(
        resumed,
        SITES
            .iter()
            .flat_map(|s| s.resumes.iter().copied())
            .collect(),
        "every return address"
    );
}

fn x87_input(value: u32, control: u16) -> (Guest, CpuAbi) {
    let mut m = Guest::new();
    m.map_zeroed(SP, 0x1000, Permissions::RW).unwrap();
    m.set_u32(SP + 0x14, value).unwrap();
    let mut c = CpuAbi {
        esp: SP,
        ..CpuAbi::default()
    };
    c.x87.control = control;
    x87(
        &mut c,
        &mut m,
        0x0a_2676,
        &[0xd9, 0x44, 0x24, 0x14],
        SP + 0x14,
    )
    .unwrap();
    (m, c)
}

#[test]
fn pending_x87_precedes_operand_read_and_preserves_raiser() {
    // An unmasked signalling NaN suppresses FLD. FSUB would read an
    // unmapped address and must deliver the pending #MF first.
    let (mut m, mut c) = x87_input(0x7f80_0001, 0x037e);
    assert_eq!(c.x87.status, 0x8081);
    assert_eq!(c.x87.tag, 0xffff);
    assert_eq!(c.x87.instruction_pointer, 0x0a_2676);
    assert_eq!(c.x87.instruction_selector, ir::x87::GUEST_CS);
    assert_eq!(c.x87.opcode, 0x144);
    assert_eq!(c.x87.data_pointer, SP + 0x14);
    assert_eq!(c.x87.data_selector, ir::x87::GUEST_DS);
    c.edi = UNIT;
    let before = c;
    let pc = 0x0a_2812;
    let fault = x87(
        &mut c,
        &mut m,
        pc,
        &[0xd8, 0xa7, 0x9c, 0, 0, 0],
        UNIT + 0x9c,
    )
    .unwrap_err();
    assert_eq!(c, before);
    let mut ctx = ExecCtx::new(Runtime::new(m, Dispatch::default()), 1);
    let transfer = finish(&mut c, &mut ctx, Err(fault)).unwrap();
    assert_eq!(c, CpuAbi { eip: pc, ..before });
    assert_eq!(transfer, TransferAbi::fault(transfer.event_id));
    assert!(matches!(
        ctx.event(transfer.event_id),
        Some(Event::GuestException {
            pc: at,
            saved_eip,
            exception: runtime::events::GuestException::FpError { status: 0x8081 },
            ..
        }) if (*at, *saved_eip) == (pc, pc)
    ));
}

#[test]
fn register_x87_keeps_last_data_pointer_and_selector() {
    let (mut m, mut c) = x87_input((-1.0f32).to_bits(), 0x037f);
    c.x87.data_selector = 0x33;
    x87(&mut c, &mut m, 0x0a_2818, &[0xd9, 0xe1], 0).unwrap();
    assert_eq!(c.x87.data_selector, 0x33);
    assert_eq!(c.x87.data_pointer, SP + 0x14);
    assert_eq!(c.x87.instruction_pointer, 0x0a_2818);
    assert_eq!(c.x87.opcode, 0x1e1);
}

#[test]
fn suppressed_x87_store_records_the_raiser_without_writing_or_popping() {
    let (mut m, mut c) = x87_input(f32::INFINITY.to_bits(), 0x037e);
    let before = c.x87;
    m.set_u32(SP + 0x10, 0x1234_5678).unwrap();
    x87(
        &mut c,
        &mut m,
        0x0a_267a,
        &[0xdb, 0x5c, 0x24, 0x10],
        SP + 0x10,
    )
    .unwrap();
    assert_eq!(m.u32(SP + 0x10).unwrap(), 0x1234_5678);
    assert_eq!(c.x87.tag, before.tag);
    assert_eq!(c.x87.st, before.st);
    assert_eq!(c.x87.status & 0x3800, before.status & 0x3800);
    assert_eq!(c.x87.status & 0x8081, 0x8081);
    assert_eq!(c.x87.instruction_pointer, 0x0a_267a);
    assert_eq!(c.x87.opcode, 0x35c);
    assert_eq!(c.x87.data_pointer, SP + 0x10);
}

#[test]
fn x87_unmasked_precision_stops_before_store_commit() {
    // 1.5 cannot be converted to an integer exactly. The runtime treats
    // unmasked post-computation exceptions as unmodelled.
    let (mut m, mut c) = x87_input(1.5f32.to_bits(), 0x035f);
    m.set_u32(SP + 0x10, 0x1234_5678).unwrap();
    let before = c;
    let pc = 0x0a_267a;
    let fault = x87(&mut c, &mut m, pc, &[0xdb, 0x5c, 0x24, 0x10], SP + 0x10).unwrap_err();
    assert_eq!(c, before);
    assert_eq!(m.u32(SP + 0x10).unwrap(), 0x1234_5678);
    let mut ctx = ExecCtx::new(Runtime::new(m, Dispatch::default()), 1);
    let transfer = finish(&mut c, &mut ctx, Err(fault)).unwrap();
    assert_eq!(c, CpuAbi { eip: pc, ..before });
    assert_eq!(transfer, TransferAbi::stop(transfer.event_id));
    assert!(matches!(
        ctx.event(transfer.event_id),
        Some(Event::GeneratedStop {
            pc: at,
            saved_eip,
            reason: runtime::events::StopReason::Unmodelled,
            ..
        }) if (*at, *saved_eip) == (pc, pc)
    ));
}

#[test]
fn x87_failed_stores_keep_stack_status_record_and_destination() {
    use runtime::guest::{Access, FaultReason};
    // The description's FSTP and the update's FISTP each straddle a
    // permission boundary. Neither may write even the first half.
    for (pc, bytes, offset, width) in [
        (0x0a_28c1, &[0xdd, 0x1c, 0x24][..], 0, 8),
        (0x0a_267a, &[0xdb, 0x5c, 0x24, 0x10][..], 0x10, 4),
    ] {
        let (mut m, mut c) = x87_input(1.5f32.to_bits(), 0x037f);
        m.map_zeroed(SP + 0x1000, 0x1000, Permissions::READ)
            .unwrap();
        m.set_u32(SP + 0xffc, 0x1234_5678).unwrap();
        let addr = SP + 0x1000 - width / 2;
        c.esp = addr - offset;
        let before = c;
        let fault = x87(&mut c, &mut m, pc, bytes, addr).unwrap_err();
        assert_eq!(c, before);
        assert_eq!(m.u32(SP + 0xffc).unwrap(), 0x1234_5678);
        assert_eq!(
            fault,
            GuestFault {
                addr,
                len: width as usize,
                access: Access::Write,
                reason: FaultReason::Protection
            }
        );
        let mut ctx = ExecCtx::new(Runtime::new(m, Dispatch::default()), 1);
        assert_eq!(finish(&mut c, &mut ctx, Err(fault.clone())), Err(fault));
        assert_eq!(c, before);
    }
}

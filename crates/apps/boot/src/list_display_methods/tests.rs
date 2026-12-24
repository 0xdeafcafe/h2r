use super::*;
use runtime::{Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;

#[test]
fn rectangle_fault_keeps_the_last_completed_word_add() {
    let mut mem = Guest::new();
    mem.map_zeroed(WIDGET, 0x1000, Permissions::RW).unwrap();
    let mut cpu = CpuAbi {
        ebp: WIDGET + 0x1000 - 0x6e,
        eflags: 0x403,
        ..CpuAbi::default()
    };
    set_half(&mut mem, cpu.ebp + 0x60, 1).unwrap();
    set_half(&mut mem, cpu.ebp + 0x6a, 0x7fff).unwrap();
    assert!(
        matches!(offset(&mut cpu, &mut mem), Err(Trap::Memory(f)) if f.addr == WIDGET + 0x1000)
    );
    assert_eq!(half(&mem, cpu.ebp + 0x6a).unwrap(), 0x8000);
    assert_eq!(cpu.eflags & (STATUS | 0x400), 0xc94);
    assert_eq!(cpu.eflags_defined & STATUS, STATUS);
}

#[test]
fn cyclic_child_list_yields_before_the_next_test() {
    let mut mem = Guest::new();
    mem.map_zeroed(WIDGET, 0x4000, Permissions::RW).unwrap();
    mem.set_u32(CHILD + 0x18, CHILD).unwrap();
    let mut cpu = CpuAbi {
        ecx: CHILD,
        esp: SP,
        ..CpuAbi::default()
    };
    assert!(
        matches!(update_child_bitmaps(0x24_ae22, &mut cpu, &mut mem), Ok(t) if t == TransferAbi::resume(0x24_ae22))
    );
    assert_eq!((cpu.esp, cpu.ecx), (SP, CHILD));
}

#[test]
fn the_bodies_are_ordered_and_resumes_lie_inside_them() {
    assert_eq!(SITES.len(), 21);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
    assert_eq!(SITES.iter().map(|s| s.len).sum::<usize>(), 1973);
    let mut resumes = BTreeSet::new();
    for s in SITES {
        for &pc in s.resumes {
            assert!((s.entry..s.entry + s.len as u32).contains(&pc), "{pc:#x}");
            assert!(resumes.insert(pc), "{pc:#x}");
        }
    }
    assert!(targets().all(|t| entries().all(|e| e != t)));
}

const WIDGET: u32 = 0x60_0000;
const PARENT: u32 = 0x60_1000;
/// What the text interface virtual answers.
const INTERFACE: u32 = 0x60_1800;
const VTABLE: u32 = 0x60_2000;
const BLOCK: u32 = 0x60_2400;
const EVENT: u32 = 0x60_2800;
const CHILD: u32 = 0x60_2c00;
const SIGNAL: u32 = 0x60_3000;
const NODES: u32 = 0x60_3100;
const GLOBALS: u32 = 0x60_3400;
const TABLE: u32 = 0x60_3800;
const ENTRIES: u32 = 0x60_3900;
const IDS: u32 = 0x60_3a00;
const RECTANGLE: u32 = 0x60_3b00;
const PAIR: u32 = 0x60_3b40;
const ANIMATION: u32 = 0x60_3c00;
const SP: u32 = 0x61_0800;
const VIRTUAL: u32 = 0x70_0000;

/// Entries, resumes and callees must be executable for the runner.
const CODE: [(u32, u32); 2] = [(0x13_0000, 0x1c_0000), (VIRTUAL, 0x1000)];
const REGIONS: [(u32, u32); 5] = [
    (0x45_d000, 0x1000),
    (0x46_8000, 0x1000),
    (0x54_d000, 0x1000),
    (WIDGET, 0x4000),
    (0x60_f000, 0x2000),
];

/// Virtual slots and the argument bytes each pops.
const SLOTS: [(u32, u32); 9] = [
    (0, 0),
    (4, 4),
    (8, 0),
    (0x14, 4),
    (0x28, 4),
    (0x3c, 0),
    (0x44, 0),
    (0x50, 8),
    (0x54, 4),
];

/// Direct callees and the argument bytes each pops in retail.
const POPS: [(u32, u32); 31] = [
    (0x13_ee20, 4),
    (0x13_fb70, 0),
    (0x14_8350, 0),
    (0x14_96f6, 4),
    (0x22_cc8e, 0),
    (0x22_cd0a, 0x1c),
    (0x22_cd48, 0x14),
    (0x22_d0e3, 0x14),
    (0x22_d108, 0x10),
    (0x22_e27b, 4),
    (0x22_e391, 0),
    (0x22_e3b4, 0),
    (0x22_e9aa, 0),
    (0x22_e9c6, 0),
    (0x22_ec73, 4),
    (0x22_eeee, 0),
    (0x22_f0ff, 0),
    (0x22_f871, 0),
    (0x22_f899, 0),
    (0x23_0134, 0),
    (0x23_5d69, 4),
    (0x23_6299, 0),
    (0x23_63d4, 0),
    (0x24_bd3b, 4),
    (0x24_c0b3, 0),
    (0x24_c40b, 4),
    (0x24_c7c1, 4),
    (0x25_3b1a, 4),
    (0x2b_0a14, 0),
    (0x2b_0a57, 0),
    (0x2b_ac82, 4),
];

/// A callee's registers, and the dwords it stores.
fn answer(target: u32, k: u32, cpu: &mut CpuAbi) -> Vec<(u32, u32)> {
    let bit = (target.wrapping_mul(0x9e37_79b9) ^ k.wrapping_mul(0x85eb_ca6b)) >> 31;
    let mut stores = Vec::new();
    match target {
        0x22_e9aa => {
            cpu.xmm[0] = u128::from((k as f32 * 1.25 + 0.5).to_bits()).to_le_bytes();
        }
        0x22_e9c6 => stores.extend([(cpu.eax, 0x0014_000a), (cpu.eax + 4, 0x0064_00c8)]),
        0x23_63d4 => stores.extend([(cpu.edx, k), (cpu.esi, k * 3)]),
        0x23_0134 => stores.push((cpu.esi, 0x41 + k)),
        0x13_fb70 => stores.push((cpu.edi, 0x42 + k)),
        0x14_96f6 => stores.push((cpu.eax, 0x43 + k)),
        0x22_cc8e => stores.push((cpu.ecx + 4, k)),
        _ => {}
    }
    cpu.eax = match target {
        0x14_8350 => [0, GLOBALS][bit as usize],
        0x22_eeee => [0, PARENT][usize::from(k % 3 != 0)],
        0x22_f871 | 0x22_f899 => [0, TABLE][bit as usize],
        0x24_bd3b => ANIMATION,
        t if t == VIRTUAL + 0x3c => INTERFACE,
        _ => 0x1200 | bit,
    };
    // Retail reads ECX past the bitmap callees and EDX past `0x22eeee`.
    if !matches!(target, 0x2b_0a14 | 0x2b_0a57) {
        cpu.ecx = 0x4444;
    }
    if target != 0x22_eeee {
        cpu.edx = 0xdead;
    }
    stores
}

fn fixtures(k: u32, put: &mut dyn FnMut(u32, u32)) {
    for (slot, _) in SLOTS {
        put(VTABLE + slot, VIRTUAL + slot);
    }
    for object in [WIDGET, PARENT, INTERFACE] {
        put(object, VTABLE);
    }
    put(PARENT + 4, if k % 4 == 3 { 2 } else { 1 });
    put(WIDGET + 8, [0xffff, 0, 1, 5][k as usize % 4] << 16);
    put(WIDGET + 0x10, PARENT);
    put(WIDGET + 0x14, if k % 5 == 0 { 0 } else { CHILD });
    put(WIDGET + 0x1c, k % 2);
    put(WIDGET + 0x50, 10 - k % 4);
    put(0x54_d5b8, 10);
    put(0x54_d59c, (k & 1) << 24);
    for (i, offset) in [0x28, 0x2c, 0x30, 0x64].into_iter().enumerate() {
        put(WIDGET + offset, ((i as u32 + k) as f32 * 0.5).to_bits());
    }
    for i in 0..4 {
        put(INTERFACE + 8 + 4 * i, ((k + i) as f32 * 1.5).to_bits());
    }
    put(WIDGET + 0x70, if k % 2 == 0 { u32::MAX } else { 5 });
    put(WIDGET + 0x78, if k % 4 == 0 { 0 } else { NODES + 0x10 });
    put(SIGNAL, if k % 4 == 0 { 0 } else { NODES + 0x10 });
    for (node, next) in [(NODES + 0x10, NODES + 0x30), (NODES + 0x30, 0)] {
        put(node - 4, VTABLE);
        put(node + 4, next);
    }
    for i in 0..3 {
        let child = CHILD + 0x40 * i;
        put(child + 4, if (i + k) % 3 == 0 { 7 } else { 8 });
        put(child + 0x18, if i < 2 { child + 0x40 } else { 0 });
    }
    put(EVENT, if k % 5 == 4 { 4 } else { 5 });
    put(EVENT + 8, [0, 0xc, 3][k as usize % 3]);
    put(BLOCK, k % 16);
    put(GLOBALS + 0x4c, (k as f32).to_bits());
    put(TABLE + 0x1c, 2);
    put(TABLE + 0x20, ENTRIES);
    put(TABLE + 0x30, 2);
    put(TABLE + 0x34, ENTRIES);
    for i in 0..3 {
        put(ENTRIES + 12 * i + 4, 2);
        put(ENTRIES + 12 * i + 8, IDS);
    }
}

fn setup(entry: u32, k: u32) -> (CpuAbi, [u32; 3]) {
    let mut cpu = CpuAbi {
        eip: entry,
        esp: SP,
        ebp: 0x2000,
        eax: k,
        ebx: 0x5555_5555,
        ecx: WIDGET,
        edx: RECTANGLE,
        esi: WIDGET,
        edi: WIDGET,
        eflags: if k % 2 == 0 { 0x8d7 } else { 2 },
        xmm: [[0x55; 16]; 8],
        ..CpuAbi::xbox_thread()
    };
    let mut arguments = [k, k + 1, k + 2];
    let index = |n: u32| [0, 1, 2, u32::MAX][n as usize % 4];
    match entry {
        0x24_ac05 => arguments[0] = EVENT,
        0x24_ae28 => cpu.eax = SIGNAL,
        0x25_371e => {
            cpu.eax = WIDGET;
            cpu.ecx = [u32::MAX, 0, 1, 3, 31, 33][k as usize % 6];
        }
        0x25_3746 => cpu.eax = WIDGET,
        0x25_3765 => arguments = [WIDGET, k, BLOCK],
        0x25_38a6 => {
            cpu.ecx = k;
            cpu.eax = PAIR;
            arguments = [WIDGET, k * 3, k * 5];
        }
        0x25_3b65 => arguments[0] = if k % 4 == 0 { u32::MAX } else { 7 },
        0x25_3c3a => {
            cpu.eax = index(k);
            cpu.esi = index(k / 4);
        }
        _ => {}
    }
    (cpu, arguments)
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_method_matches_retail_cpu_and_memory() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(WIDGET..0x61_1000);
    let mut mem = Guest::new();
    for (start, len) in REGIONS {
        mem.map_zeroed(start, len, Permissions::RW).unwrap();
    }
    for (start, len) in CODE {
        mem.map_zeroed(start, len, Permissions::RX).unwrap();
    }
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    let roots: Vec<_> = entries()
        .map(|entry| Root {
            entry,
            feature: FEATURE.into(),
            point: NAME.into(),
        })
        .collect();
    let mut dispatch = Dispatch::default();
    install(&mut dispatch, image.xbe, &roots).unwrap();
    let rt = Runtime::new(mem, dispatch);
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    let stubs: Vec<_> = POPS
        .into_iter()
        .chain(SLOTS.map(|(slot, pops)| (VIRTUAL + slot, pops)))
        .collect();
    assert!(targets().eq(POPS.iter().map(|p| p.0)));

    for s in SITES {
        let body = image.xbe.bytes_at(s.entry, s.len).unwrap();
        for &pc in s.resumes {
            if pc == 0x24_ae22 {
                assert_eq!(s.entry, 0x24_add8);
                continue;
            }
            let end = (pc - s.entry) as usize;
            assert!(
                (end >= 5 && body[end - 5] == 0xe8)
                    || (end >= 3 && body[end - 3] == 0xff)
                    || body[end - 2] == 0xff,
                "{pc:#x} follows no call"
            );
        }
        assert!(graph.functions.contains_key(&s.entry), "{:#x}", s.entry);
        assert!(
            graph.interior.get(&s.entry).is_none_or(|&o| o == s.entry),
            "{:#x}",
            s.entry
        );
        for k in 0..48u32 {
            for (start, len) in REGIONS {
                for at in (start..start + len).step_by(4) {
                    let noise = (at ^ k).wrapping_mul(0x9e37_79b9).rotate_left(k);
                    assert!(ram.load(at, &noise.to_le_bytes()));
                }
                let bytes = &ram.bytes[start as usize..(start + len) as usize];
                rt.memory().write_bytes(start, bytes, 1).unwrap();
            }
            let mut put = |at: u32, value: u32| {
                assert!(ram.load(at, &value.to_le_bytes()));
                rt.memory().set_u32(at, value).unwrap();
            };
            fixtures(k, &mut put);
            // Only these two test for a widget without a parent.
            if matches!(s.entry, 0x24_ad0b | 0x24_add8) && k % 8 == 7 {
                put(WIDGET + 0x10, 0);
            }
            let (mut cpu, arguments) = setup(s.entry, k);
            put(SP, HARNESS_EXIT);
            for (i, argument) in (1..).zip(arguments) {
                put(SP + 4 * i, argument);
            }
            rt.edit_dispatch(|d| {
                for &(target, pops) in &stubs {
                    d.register_override(target, "test callee", move |c, ctx, _| {
                        for (at, value) in answer(target, k, c) {
                            ctx.memory().set_u32(at, value)?;
                        }
                        ctx.memory().ret(c, pops)
                    });
                }
            });

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut calls = 0;
            loop {
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 4096, |c| {
                    c.eip == HARNESS_EXIT || stubs.iter().any(|&(t, _)| t == c.eip)
                })
                .unwrap();
                if oracle.eip == HARNESS_EXIT {
                    break;
                }
                calls += 1;
                assert!(calls <= 16, "{:#x} case {k}: unbounded", s.entry);
                let mut at = lifted::cpu::from_interp(&oracle);
                let (target, pops) = *stubs.iter().find(|&&(t, _)| t == at.eip).unwrap();
                at.eip = ram.read_u32(at.esp).unwrap();
                at.esp += 4 + pops;
                for (address, value) in answer(target, k, &mut at) {
                    assert!(ram.load(address, &value.to_le_bytes()));
                }
                oracle = lifted::cpu::to_interp(&at);
            }
            let result = Runner { max_transfers: 64 }.run(&mut cpu, &mut ctx, s.entry);
            assert!(
                matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
                "{:#x} case {k}: {result:?}",
                s.entry
            );
            assert_eq!(
                cpu,
                lifted::cpu::from_interp(&oracle),
                "{:#x} case {k}",
                s.entry
            );
            for (start, len) in REGIONS {
                let bytes = &ram.bytes[start as usize..(start + len) as usize];
                let case = format!("{:#x} case {k}", s.entry);
                crate::callback_abi::assert_memory(&rt.memory(), start, bytes, &case);
            }
        }
    }
}

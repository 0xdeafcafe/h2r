use super::*;
use runtime::guest::Permissions;
use runtime::{CpuAbi, Event, ExecCtx, Guest, Runner, Runtime, runner::HARNESS_EXIT};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

/// The scratch operands and stack.
const WORLD: (u32, u32) = (0x60_0000, 0x61_0000);
const SP: u32 = 0x60_f000;
/// Past both memories: an access there faults.
const UNMAPPED: u32 = 0x90_0000;
/// The page of the image's constants.
const CONSTANTS: (u32, u32) = (0x45_d000, 0x45_e000);

struct Random(u32);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    /// Mostly ordinary reals, with the values the branches turn on.
    fn real(&mut self) -> u32 {
        const ODD: [u32; 8] = [
            0,
            0x8000_0000,
            0x3f80_0000,
            0xbf80_0000,
            0x7f80_0000,
            0x7fc0_0001,
            1,
            0x3880_0000,
        ];
        match self.next() % 3 {
            0 => ODD[self.next() as usize % ODD.len()],
            _ => (((self.next() % 4001) as f32 - 2000.0) / 512.0).to_bits(),
        }
    }
}

/// The registers and memory of one case. Operand pointers come from a small
/// set of places, so outputs often alias inputs.
fn case(entry: u32, seed: u32) -> (CpuAbi, Vec<u32>) {
    let mut r = Random(entry ^ seed.wrapping_mul(0x9e37_79b9) | 1);
    let mut words: Vec<u32> = (0..(WORLD.1 - WORLD.0) / 4).map(|_| r.real()).collect();
    let mut pointer = || {
        if seed % 16 == 1 && r.next() % 4 == 0 {
            UNMAPPED
        } else {
            WORLD.0 + 0x1000 * (r.next() % 4 + 1)
        }
    };
    let [eax, ecx, edx, ebx, esi, edi] = std::array::from_fn(|_| pointer());
    let args: [u32; 4] = std::array::from_fn(|_| pointer());
    let mut cpu = CpuAbi {
        eip: entry,
        esp: SP,
        eax,
        ecx,
        edx,
        ebx,
        ebp: r.next(),
        esi,
        edi,
        eflags: if seed & 1 == 0 { 2 } else { 0x8d7 },
        xmm: std::array::from_fn(|i| [i as u8 + 0x31; 16]),
        mxcsr: [0x1f80, 0x7f80, 0x9f80, 0x1fc0][r.next() as usize % 4],
        ..CpuAbi::default()
    };
    let mut word = |at: u32, v: u32| words[((at - WORLD.0) / 4) as usize] = v;
    word(SP, HARNESS_EXIT);
    for (i, v) in args.into_iter().enumerate() {
        word(SP + 4 + 4 * i as u32, v);
    }
    let count = r.next() % 12;
    match entry {
        // The optional outputs.
        0x11_d580 => {
            cpu.eax *= u32::from(r.next() % 3 != 0);
            cpu.esi *= u32::from(r.next() % 3 != 0);
        }
        0x11_f580 => {
            cpu.ecx = r.next() % 20;
            for i in 0..3 {
                let v = [0, 1, 5, 1 << 20, u32::MAX][r.next() as usize % 5];
                if (WORLD.0..WORLD.1).contains(&args[0]) {
                    word(args[0] + 4 * i, v);
                }
            }
        }
        0x11_f5f0 => cpu.ebx = count.wrapping_sub(1),
        0x11_f770 => cpu.edx = count.wrapping_sub(1),
        0x14_29d0 => word(SP + 8, count.wrapping_sub(1)),
        // Plane, side, epsilon, count, points, limit, out.
        0x11_fc80 => {
            let (side, epsilon, limit) = (r.next() % 2, r.real(), r.next() % 10);
            word(SP + 8, side);
            word(SP + 0xc, epsilon);
            word(SP + 0x10, count.wrapping_sub(1));
            word(SP + 0x14, args[1]);
            word(SP + 0x18, limit);
            word(SP + 0x1c, args[2]);
        }
        _ => {}
    }
    (cpu, words)
}

/// The retained callees that are not ports.
const EXTERNAL: [(u32, u32); 6] = [
    (0x03_0bf0, 0),
    (0x11_d000, 0),
    (0x11_d790, 0),
    (0x14_1ce0, 12),
    (0x14_1f60, 0),
    (0x14_2a60, 4),
];

fn clobber(cpu: &mut CpuAbi) {
    cpu.eax = 0xaaaa;
    cpu.eflags = 0x246;
    // A length of zero or not, by which operands the case drew.
    let length = if cpu.edi & 0x1000 == 0 {
        0
    } else {
        0x3f80_0000_u32
    };
    cpu.xmm[0][..4].copy_from_slice(&length.to_le_bytes());
}

#[test]
fn ports_are_ordered_and_disjoint() {
    assert_eq!(PORTS.len(), 29);
    assert!(
        PORTS
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
}

// Every register, flag, SSE lane and byte against the lifted original, with
// the registers each external callee is entered with.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_math_callback_matches_retail() {
    let image = crate::lifted_diff::original_image();
    let mut code = image.original();
    // The scratch region lies past the image, and nothing lies past it.
    assert!(
        image.xbe.base + image.xbe.size_of_image <= WORLD.0,
        "scratch overlaps the image"
    );
    let mut pristine = image.ram.clone();
    pristine.bytes.resize(WORLD.1 as usize, 0);
    // The runner only enters executable pages.
    let mut code_pages: Vec<u32> = EXTERNAL.iter().map(|e| e.0 & !0xfff).collect();
    for port in PORTS {
        code_pages.extend((port.entry & !0xfff..port.entry + port.len as u32).step_by(0x1000));
    }
    code_pages.sort_unstable();
    code_pages.dedup();
    let external = |pc| EXTERNAL.iter().find(|e| e.0 == pc).map(|e| e.1);
    for port in PORTS {
        let entry = port.entry;
        const CASES: u32 = 192;
        let mut returned = 0;
        // The target and return address of every call, over all cases.
        let calls = Arc::new(Mutex::new(BTreeSet::new()));
        for seed in 0..CASES {
            let tag = format!("{entry:#x} case {seed}");
            let (mut cpu, words) = case(entry, seed);
            let mut ram = pristine.clone();
            let mut mem = Guest::new();
            for &page in &code_pages {
                mem.map_zeroed(page, 0x1000, Permissions::RX).unwrap();
            }
            for (start, end) in [CONSTANTS, WORLD] {
                mem.map_zeroed(start, end - start, Permissions::RW).unwrap();
            }
            let constants = ram.bytes[CONSTANTS.0 as usize..CONSTANTS.1 as usize].to_vec();
            mem.write_bytes(CONSTANTS.0, &constants, 1).unwrap();
            let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
            assert!(ram.load(WORLD.0, &bytes));
            mem.write_bytes(WORLD.0, &bytes, 1).unwrap();

            let mut dispatch = Dispatch::default();
            install(
                &mut dispatch,
                |at, len| image.xbe.bytes_at(at, len).ok(),
                entries(),
            )
            .unwrap();
            let seen = Arc::new(Mutex::new(Vec::new()));
            for (target, popped) in EXTERNAL {
                let (seen, calls) = (seen.clone(), calls.clone());
                dispatch.register_override(target, "test callee", move |c, ctx, _| {
                    seen.lock().unwrap().push(CpuAbi { eip: target, ..*c });
                    let resume = ctx.memory().u32(c.esp)?;
                    calls.lock().unwrap().insert((target, resume));
                    clobber(c);
                    ctx.memory().ret(c, popped)
                });
            }
            // A callee that is itself a port runs its body, seen the same way.
            for &target in port.calls {
                let Some(callee) = PORTS.iter().find(|p| p.entry == target) else {
                    continue;
                };
                assert!(callee.resume.is_none(), "{target:#x} is not a leaf");
                let (seen, calls, body) = (seen.clone(), calls.clone(), callee.body);
                dispatch.register_override(target, "test callee port", move |c, ctx, _| {
                    seen.lock().unwrap().push(CpuAbi { eip: target, ..*c });
                    let resume = ctx.memory().u32(c.esp)?;
                    calls.lock().unwrap().insert((target, resume));
                    body(&mut Op {
                        c,
                        pc: target,
                        m: &mut ctx.memory(),
                    })
                });
                dispatch.mark_context_only(target);
            }

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut expected_seen = Vec::new();
            let retail = loop {
                let run = lifted::code::run_until(&mut code, &mut oracle, &mut ram, 10_000, |c| {
                    // A port callee runs on: note how it was entered.
                    if port.calls.contains(&c.eip) && external(c.eip).is_none() {
                        expected_seen.push(lifted::cpu::from_interp(c));
                    }
                    c.eip == HARNESS_EXIT || external(c.eip).is_some()
                });
                if run.is_err() {
                    break false;
                }
                let mut c = lifted::cpu::from_interp(&oracle);
                let Some(popped) = external(c.eip) else {
                    break true;
                };
                expected_seen.push(c);
                let at = c.esp as usize;
                c.eip = u32::from_le_bytes(ram.bytes[at..at + 4].try_into().unwrap());
                c.esp += 4 + popped;
                clobber(&mut c);
                oracle = lifted::cpu::to_interp(&c);
            };

            returned += u32::from(retail);

            let rt = Runtime::new(mem, dispatch);
            let mut ctx = ExecCtx::new(rt.clone(), 1);
            let result = Runner { max_transfers: 100 }.run(&mut cpu, &mut ctx, entry);
            let native = matches!(ctx.event(result.event_id), Some(Event::HarnessExit));
            assert_eq!(native, retail, "{tag}: {result:?}");
            assert_eq!(*seen.lock().unwrap(), expected_seen, "{tag}: calls");
            let mut expected = lifted::cpu::from_interp(&oracle);
            expected.eip = cpu.eip;
            assert_eq!(cpu, expected, "{tag}");
            let m = rt.memory();
            for at in (WORLD.0..WORLD.1).step_by(4) {
                let index = at as usize;
                let original = u32::from_le_bytes(ram.bytes[index..index + 4].try_into().unwrap());
                assert_eq!(m.u32(at).unwrap(), original, "{tag} at {at:#x}");
            }
        }
        // The fixtures reach the port's end, every callee and every call.
        assert!(
            returned * 4 >= CASES,
            "{entry:#x}: {returned} cases returned"
        );
        let calls = calls.lock().unwrap();
        let targets: BTreeSet<u32> = calls.iter().map(|c| c.0).collect();
        let wanted: BTreeSet<u32> = port.calls.iter().copied().collect();
        assert_eq!(targets, wanted, "{entry:#x} callees");
        let resumes: BTreeSet<u32> = calls.iter().map(|c| c.1).collect();
        let wanted: BTreeSet<u32> = port.resume.iter().flat_map(|r| r.0).copied().collect();
        assert_eq!(resumes, wanted, "{entry:#x} call sites");
    }
}

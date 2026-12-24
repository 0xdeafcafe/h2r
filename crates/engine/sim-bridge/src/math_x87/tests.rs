use super::*;
use runtime::guest::Permissions;
use runtime::{CpuAbi, Event, ExecCtx, Guest, Runner, Runtime, runner::HARNESS_EXIT};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use x87::abi::{self, X87Abi};

/// The scratch operands and stack.
const WORLD: (u32, u32) = (0x60_0000, 0x61_0000);
const SP: u32 = 0x60_f000;
/// Past both memories: an access there faults.
const UNMAPPED: u32 = 0x90_0000;
/// Pointers to the image's global vectors, quaternion and matrix.
const GLOBALS: [u32; 6] = [
    0x46_87a4, 0x46_87a8, 0x46_87b0, 0x46_87bc, 0x46_87cc, 0x46_87d0,
];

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

fn x87_of(x: &runtime::cpu::X87Abi) -> X87Abi {
    X87Abi {
        st: x.st,
        control: x.control,
        status: x.status,
        tag: x.tag,
        opcode: x.opcode,
        instruction_pointer: x.instruction_pointer,
        data_pointer: x.data_pointer,
        instruction_selector: x.instruction_selector,
        data_selector: x.data_selector,
    }
}

fn set_x87(cpu: &mut CpuAbi, s: &X87Abi) {
    (cpu.x87.st, cpu.x87.control, cpu.x87.status, cpu.x87.tag) = (s.st, s.control, s.status, s.tag);
}

/// The registers and memory of one case. Operand pointers come from a small
/// set of places, so outputs often alias inputs.
fn case(entry: u32, seed: u32) -> (CpuAbi, Vec<u32>) {
    let mut r = Random(entry ^ seed.wrapping_mul(0x9e37_79b9) | 1);
    let mut words: Vec<u32> = (0..(WORLD.1 - WORLD.0) / 4).map(|_| r.real()).collect();
    // Some places hold a unit axis, often the same one, for the parallel and
    // orthogonal branches.
    let axis = r.next() % 3;
    for place in 1..5 {
        if r.next() % 2 == 0 {
            let at = 0x1000 * place / 4;
            words[at..at + 3].fill(0);
            let one = if r.next() % 2 == 0 {
                0x3f80_0000
            } else {
                0xbf80_0000
            };
            let turned = u32::from(r.next() % 4 == 0);
            words[at + ((axis + turned) % 3) as usize] = one;
        }
    }
    let mut pointer = || {
        if seed % 16 == 1 && r.next() % 4 == 0 {
            UNMAPPED
        } else {
            WORLD.0 + 0x1000 * (r.next() % 4 + 1)
        }
    };
    let [eax, ecx, edx, ebx, esi, edi] = std::array::from_fn(|_| pointer());
    let out = pointer();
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
    // Rounding and precision, rarely an unmasked invalid operation, over a
    // stack that is sometimes nearly full.
    let mut x = x87_of(&cpu.x87);
    x.control = [0x027f, 0x037f, 0x0c7f, 0x007f][r.next() as usize % 4];
    if seed % 32 == 5 {
        x.control &= !1;
    }
    if seed % 8 == 3 {
        for _ in 0..r.next() % 8 {
            abi::ld_f32(&mut x, r.real());
        }
    }
    set_x87(&mut cpu, &x);

    let mut args = [out, r.real(), r.real()];
    match entry {
        // Values rather than pointers.
        0x11_da10 | 0x11_ea30 | 0x11_f0d0 | 0x11_f470 | 0x14_1ce0 | 0x14_2da0 => {
            args[0] = r.real();
        }
        // Two matrices.
        0x12_0220 => args[1] = WORLD.0 + 0x1000 * (r.next() % 4 + 1),
        // `cl` is a bit count.
        0x11_f4f0 => cpu.ecx = r.next() % 33,
        _ => {}
    }
    let mut word = |at: u32, v: u32| words[((at - WORLD.0) / 4) as usize] = v;
    word(SP, HARNESS_EXIT);
    for (i, v) in args.into_iter().enumerate() {
        word(SP + 4 + 4 * i as u32, v);
    }
    (cpu, words)
}

/// The return address of the `acos` call at `0x11cfc1`. Retail never makes that
/// call: its `comiss` at `0x11cfb4` repeats the one at `0x11cf98` on unchanged
/// registers, so `jbe` is always taken. The continuation is compared by
/// entering it directly.
const DEAD_RESUME: u32 = 0x11_cfc6;

/// The retained callees and the bytes each pops.
const EXTERNAL: [(u32, u32); 9] = [
    (0x03_0bf0, 0),
    (0x0a_0190, 0),
    (0x0a_0200, 4),
    (0x11_d000, 0),
    (0x11_e000, 0),
    (0x11_e5e0, 4),
    (0x14_3120, 0),
    (0x32_2b0c, 0),
    (0x32_2bd8, 0),
];

fn clobber(target: u32, cpu: &mut CpuAbi) {
    let seed = u32::from_le_bytes(cpu.xmm[0][..4].try_into().unwrap()) ^ cpu.eax ^ cpu.esp;
    cpu.eflags = 0x246;
    match target {
        // A length of zero or not, by which operands the case drew.
        0x03_0bf0 => {
            let length = if cpu.edi & 0x1000 == 0 {
                0
            } else {
                0x3f80_0000_u32
            };
            cpu.eax = 0xaaaa;
            cpu.xmm[0][..4].copy_from_slice(&length.to_le_bytes());
        }
        // The CRT's truncation pops `st(0)` into `eax`.
        0x32_2b0c => {
            let mut x = x87_of(&cpu.x87);
            let top = x.st[((x.status >> 11) & 7) as usize];
            abi::st_st(&mut x, 0, true);
            set_x87(cpu, &x);
            cpu.eax = [0, 0xff, u32::from(top[7]), u32::from(top[6])][usize::from(top[5] % 4)];
        }
        // `acos` answers in `st(0)`.
        0x32_2bd8 => cpu.eax = 0x5555,
        // A squared distance.
        0x11_e000 => {
            let distance = (seed >> 7) % 64;
            cpu.xmm[0][..4].copy_from_slice(&(distance as f32 / 8.0).to_bits().to_le_bytes());
        }
        // The checks, mostly passing.
        _ => cpu.eax = u32::from((seed >> 9) % 7 != 0),
    }
}

#[test]
fn ports_are_ordered_and_disjoint() {
    assert_eq!(PORTS.len(), 22);
    assert!(
        PORTS
            .windows(2)
            .all(|p| p[0].entry + p[0].len as u32 <= p[1].entry)
    );
}

// Every register, flag, SSE and x87 lane and byte against the lifted
// original, with the registers each callee is entered with.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_x87_math_callback_matches_retail() {
    let image = crate::lifted_diff::original_image();
    let mut code = image.original();
    // The scratch region lies past the image, and nothing lies past it.
    assert!(
        image.xbe.base + image.xbe.size_of_image <= WORLD.0,
        "scratch overlaps the image"
    );
    let mut pristine = image.ram.clone();
    pristine.bytes.resize(WORLD.1 as usize, 0);
    let external = |pc| EXTERNAL.iter().find(|e| e.0 == pc).map(|e| e.1);
    // The constants, the globals and what they point at, the ported code,
    // whose opcodes the x87 instructions record, and the callees: the runner
    // only enters executable pages.
    let mut pages = vec![0x44_a000, 0x45_d000, 0x46_8000, 0x54_7000];
    pages.extend(EXTERNAL.iter().map(|e| e.0 & !0xfff));
    for at in GLOBALS {
        let at = at as usize;
        let to = u32::from_le_bytes(pristine.bytes[at..at + 4].try_into().unwrap());
        pages.extend([to & !0xfff, (to + 51) & !0xfff]);
    }
    for port in PORTS {
        pages.extend((port.entry & !0xfff..port.entry + port.len as u32).step_by(0x1000));
    }
    pages.sort_unstable();
    pages.dedup();
    for port in PORTS {
        let entry = port.entry;
        const CASES: u32 = 384;
        let mut returned = 0;
        // The target and return address of every call, over all cases.
        let calls = Arc::new(Mutex::new(BTreeSet::new()));
        for seed in 0..CASES {
            let tag = format!("{entry:#x} case {seed}");
            let (mut cpu, words) = case(entry, seed);
            let mut ram = pristine.clone();
            let mut mem = Guest::new();
            for &page in &pages {
                mem.map_zeroed(page, 0x1000, Permissions::RWX).unwrap();
                let from = page as usize;
                mem.write_bytes(page, &ram.bytes[from..from + 0x1000], 1)
                    .unwrap();
            }
            mem.map_zeroed(WORLD.0, WORLD.1 - WORLD.0, Permissions::RW)
                .unwrap();
            let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
            assert!(ram.load(WORLD.0, &bytes));
            mem.write_bytes(WORLD.0, &bytes, 1).unwrap();

            let mut dispatch = Dispatch::default();
            install(
                &mut dispatch,
                |at, len| image.xbe.bytes_at(at, len).ok(),
                [entry],
            )
            .unwrap();
            let seen = Arc::new(Mutex::new(Vec::new()));
            for (target, popped) in EXTERNAL {
                if target == entry {
                    continue;
                }
                let (seen, calls) = (seen.clone(), calls.clone());
                dispatch.register_override(target, "test callee", move |c, ctx, _| {
                    seen.lock().unwrap().push(CpuAbi { eip: target, ..*c });
                    let resume = ctx.memory().u32(c.esp)?;
                    calls.lock().unwrap().insert((target, resume));
                    clobber(target, c);
                    ctx.memory().ret(c, popped)
                });
            }

            let mut oracle = lifted::cpu::to_interp(&cpu);
            let mut expected_seen = Vec::new();
            let retail = loop {
                let run = lifted::code::run_until(&mut code, &mut oracle, &mut ram, 10_000, |c| {
                    c.eip == HARNESS_EXIT || (c.eip != entry && external(c.eip).is_some())
                });
                if run.is_err() {
                    break false;
                }
                let mut c = lifted::cpu::from_interp(&oracle);
                let Some(popped) = external(c.eip) else {
                    break true;
                };
                expected_seen.push(c);
                let (at, target) = (c.esp as usize, c.eip);
                c.eip = u32::from_le_bytes(ram.bytes[at..at + 4].try_into().unwrap());
                c.esp += 4 + popped;
                clobber(target, &mut c);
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
        let wanted: BTreeSet<u32> = port
            .resume
            .iter()
            .flat_map(|r| r.0)
            .copied()
            .filter(|&pc| pc != DEAD_RESUME)
            .collect();
        assert_eq!(resumes, wanted, "{entry:#x} call sites");
    }
}

// The continuation no call reaches, from the state `acos` would return in.
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn the_uncalled_normal_angle_continuation_matches_retail() {
    let image = crate::lifted_diff::original_image();
    let mut code = image.original();
    let port = PORTS.iter().find(|port| port.entry == 0x11_cf50).unwrap();
    let (resumes, after) = port.resume.unwrap();
    assert!(resumes.contains(&DEAD_RESUME));
    // The x87 store records its own opcode.
    let page = DEAD_RESUME & !0xfff;
    let mut ram = image.fixture_ram(WORLD.0..WORLD.1);
    let mut mem = Guest::new();
    mem.map_zeroed(page, 0x1000, Permissions::RWX).unwrap();
    mem.write_bytes(page, &ram.bytes[page as usize..][..0x1000], 1)
        .unwrap();
    mem.map_zeroed(WORLD.0, WORLD.1 - WORLD.0, Permissions::RW)
        .unwrap();
    for seed in 0..384 {
        let tag = format!("{DEAD_RESUME:#x} case {seed}");
        let (mut cpu, mut words) = case(port.entry, seed);
        cpu.eip = DEAD_RESUME;
        // Above the scratch slot `push ecx` made lies the return address.
        let top = ((SP - WORLD.0) / 4) as usize;
        words[top + 1] = HARNESS_EXIT;
        let mut x = x87_of(&cpu.x87);
        abi::ld_f32(&mut x, Random(seed + 1).real());
        set_x87(&mut cpu, &x);

        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        assert!(ram.load(WORLD.0, &bytes));
        mem.write_bytes(WORLD.0, &bytes, 1).unwrap();

        let mut oracle = lifted::cpu::to_interp(&cpu);
        let retail = lifted::code::run_until(&mut code, &mut oracle, &mut ram, 16, |c| {
            c.eip == HARNESS_EXIT
        });
        let native = after(&mut Op {
            c: &mut cpu,
            m: &mut mem,
            pc: DEAD_RESUME,
        });
        assert_eq!(native.is_ok(), retail.is_ok(), "{tag}: {retail:?}");
        if let Ok(transfer) = native {
            assert_eq!(transfer, runtime::TransferAbi::ret(HARNESS_EXIT), "{tag}");
        }
        let mut expected = lifted::cpu::from_interp(&oracle);
        expected.eip = cpu.eip;
        assert_eq!(cpu, expected, "{tag}");
        for at in (WORLD.0..WORLD.1).step_by(4) {
            let index = at as usize;
            let original = u32::from_le_bytes(ram.bytes[index..index + 4].try_into().unwrap());
            assert_eq!(mem.u32(at).unwrap(), original, "{tag} at {at:#x}");
        }
    }
}

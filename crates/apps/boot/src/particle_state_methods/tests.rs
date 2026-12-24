use super::*;
use crate::callback_abi::assert_memory;
use runtime::{Event, Runtime, guest::Permissions, runner::HARNESS_EXIT};
use std::collections::BTreeSet;

const START: u32 = 0x610000;
const END: u32 = 0x620000;
const SP: u32 = 0x61f000;
const TABLE: u32 = 0x611000;
const H: u32 = 0x81230001;
const ONE: u32 = 1.0f32.to_bits();
const TWO: u32 = 2.0f32.to_bits();

#[test]
fn sites_and_resumes_are_unique() {
    let mut pcs = BTreeSet::new();
    assert!(SITES.windows(2).all(|s| s[0].entry < s[1].entry));
    for site in SITES {
        assert!(pcs.insert(site.entry));
        for &pc in site.resumes {
            assert!(pcs.insert(pc));
            assert!(pc > site.entry && pc < site.entry + site.len as u32);
        }
    }
}

const SYSTEM: u32 = 0x612000;
const SECOND: u32 = SYSTEM + 0x54;
const CHILD: u32 = 0xa2340002;
const LOCATION: u32 = 0x613000;
const DEF: u32 = 0x614000;
const OUT: u32 = 0x615000;
const TAG_TABLE: u32 = 0x616000;
const VTABLE: u32 = 0x617000;
const MATERIAL: u32 = VTABLE + 0x100;
const CACHE: u32 = 0x618000;
const ENTRY: u32 = 0x619000;
const BLOCK: u32 = 0x61a000;
const BITMAP: u32 = 0x61b000;
const STOLEN: u32 = 0x12000;
const SHADER: u32 = 0x12010;
const DRAW: u32 = 0x12020;
const DEFINITION: u32 = 0x12030;

fn fixture(entry: u32, n: u32) -> (CpuAbi, Vec<(u32, u32)>) {
    let mut c = CpuAbi {
        eip: entry,
        esp: SP,
        eax: SYSTEM,
        ebx: SYSTEM,
        ecx: SYSTEM,
        edx: H,
        esi: SYSTEM,
        edi: DEF,
        ebp: 0x55555555,
        eflags: 0xad7,
        xmm: [[0xaa; 16]; 8],
        mxcsr: 0x1f80,
        ..Default::default()
    };
    let flag = n & 1;
    let handle = if flag == 0 { NONE } else { H };
    let child = if flag == 0 { NONE } else { CHILD };
    let mut words = vec![
        (SP, HARNESS_EXIT),
        (SP + 4, OUT),
        (SP + 8, OUT + 0x100),
        (SP + 12, flag),
        (SP + 16, 0),
        (SP + 20, 0),
        (SP + 24, H),
        (SP + 28, OUT),
        (TAGS, TAG_TABLE),
        (TAG_TABLE + 16, 0x65666665),
        (TAG_TABLE + 24, DEF),
        (TAG_TABLE + 32, 0x62736474),
        (TAG_TABLE + 40, DEF),
        (DEF + 4, H),
        (DEF + 0x16, n),
        (DEF + 24, DEF + 0x200),
        (DEF + 0x30, 1),
        (DEF + 0x234, DEF),
        (DEF + 0x44, 2),
        (0x45dbc0, ONE),
        (0x45dc0c, TWO),
        (0x45dbbc, 0.5f32.to_bits()),
    ];
    if entry < 0x170000 {
        texture(&mut c, &mut words, n);
        return (c, words);
    }
    words.extend([
        (SYSTEMS, TABLE),
        (TABLE + 0x44, SYSTEM - 0x54),
        (TABLE + 0x24, 0x54),
        (TABLE + 0x38, 2),
        (TABLE + 0x48, TABLE + 0x80),
        (TABLE + 0x80, 2),
        (SYSTEM, 0x8123),
        (SYSTEM + 8, TWO),
        (SYSTEM + 16, 1),
        (SYSTEM + 24, handle),
        (SYSTEM + 32, 0x20001),
        (SYSTEM + 48, handle),
        (SYSTEM + 0x38, NONE),
        (SYSTEM + 0x3c, NONE),
        (SYSTEM + 0x40, child),
        (SYSTEM + 0x44, child),
        (SYSTEM + 0x48, SECOND),
        (SYSTEM + 0x4c, NONE),
        (SECOND, 0xa234),
        (SECOND + 16, 2),
        (SECOND + 24, NONE),
        (SECOND + 0x38, NONE),
        (SECOND + 0x40, NONE),
        (LOCATIONS, TABLE + 0x100),
        (TABLE + 0x144, LOCATION - 0x34),
        (LOCATION + 12, NONE),
        (0x4686c4, 3),
        (0x4e033c, OUT),
        (0x4e0348, TABLE + 0x200),
        (TABLE + 0x230, OUT),
        (OUT, ONE),
        (OUT + 4, TWO),
        (MATERIAL, VTABLE),
        (VTABLE + 28, DEFINITION),
        (VTABLE + 40, SHADER),
        (VTABLE + 44, DRAW),
    ]);
    match entry {
        0x173ba0 => words.extend([(SP + 4, if n == 0 { 0 } else { 0x8005 }), (SP + 20, OUT)]),
        0x173c10 => c.edi = 5,
        0x173c30 => words.extend([
            (SP + 8, [0x3000577, 0xd00069e, 0xd00069f, 0][n as usize % 4]),
            (OUT + 40, ONE),
            (OUT + 44, TWO),
        ]),
        0x173cb0 => {
            if flag != 0 {
                words.push((TAG_TABLE + 16, 0x5052544d));
            }
            words.extend([
                (SP + 4, 1),
                (SP + 12, 0),
                (SP + 24, 3),
                (DEF + 0x24, OUT + 0x100),
                (OUT + 0x100, 2),
                (DEF + 0x5c, OUT + 0x200),
                (OUT + 0x204, OUT + 0x240),
                (OUT + 0x20c, OUT + 0x260),
                (OUT + 0x214, OUT + 0x280),
                (OUT + 0x284, 2),
                (DEF + 32, OUT + 0x300),
                (OUT + 0x304, H),
            ]);
        }
        0x173fd0 => words.extend([
            (SP + 4, H),
            (SP + 8, 1),
            (SP + 12, 0),
            (0x4e7408, TABLE + 0x400),
            (TABLE + 0x404, 0xabcd0000 + n),
            (0x510c54, OUT),
            (0x45dc50, (1.0f32 / 65536.0).to_bits()),
        ]),
        0x174180 => words.push((SP + 4, H)),
        0x174220 => words.extend([
            (SP + 4, flag),
            (0x5481a4, 0),
            (0x4ea93c, TABLE + 0x500),
            (TABLE + 0x544, OUT),
            (0x4b9ed8, if n < 4 { 0 } else { NONE }),
            (0x4ed284, OUT),
            (OUT + 0x42, NONE),
        ]),
        0x174f80 => words.extend([
            (0x45dbdc, ONE),
            (0x4b9fa4, TWO),
            (0x4b9ff8, (-(n as f32)).to_bits()),
        ]),
        0x175070 => {
            c.ebx = OUT + 4;
            words.extend([(OUT, child), (OUT + 4, child)]);
        }
        0x175100 => {
            c.ebx = OUT;
            words.extend([
                (SP + 4, OUT + 4),
                (OUT, H),
                (OUT + 4, H),
                (SYSTEM + 0x38, child),
                (SYSTEM + 0x3c, child),
            ]);
        }
        0x1751d0 => words.push((
            TAG_TABLE + 16,
            [0x5052544d, 0x70727433, 0x65666665, 0][n as usize % 4],
        )),
        0x175270 => words.push((OUT + 8, handle)),
        0x175430 => {
            words.extend([
                (SP + 4, SYSTEM),
                (SP + 8, OUT),
                (SP + 12, OUT + 0x100),
                (0x45e30c, (-100f32).to_bits()),
                (0x45de10, 100f32.to_bits()),
                (0x45ddd4, (-100f32).to_bits()),
                (0x445420, 100f32.to_bits()),
            ]);
            if n > 1 {
                words.push((
                    OUT + (n - 2) / 3 * 0x100 + (n - 2) % 3 * 4,
                    if flag == 0 {
                        f32::NAN.to_bits()
                    } else {
                        101f32.to_bits()
                    },
                ));
            }
        }
        0x175a80 => {
            c.eax = flag;
            words.push((SP + 4, (n >> 1) & 1));
        }
        _ => {}
    }
    (c, words)
}

fn texture(c: &mut CpuAbi, words: &mut Vec<(u32, u32)>, n: u32) {
    let flag = n & 1;
    let handle = if flag == 0 { NONE } else { H };
    let flags = 0x200 | ((n & 3) << 4);
    load(c, 0, if n < 3 { ONE } else { TWO });
    load(c, 1, 0);
    words.extend([
        (TEXTURES, CACHE),
        (CACHE + 0x44, ENTRY - 40),
        (CACHE + 41, 1),
        (CACHE + 0x38, 2),
        (CACHE + 0x24, 40),
        (CACHE + 0x48, CACHE + 0x80),
        (CACHE + 0x80, 2),
        (PREDICTIONS, CACHE + 0x100),
        (CACHE + 0x144, OUT),
        (CACHE + 0x129, 1),
        (CACHE + 0x124, 8),
        (OUT + 12, BITMAP),
        (LRU, CACHE + 0x200),
        (CACHE + 0x230, 100),
        (CACHE + 0x238, if flag == 0 { 123 } else { 0x7fffffff }),
        (CACHE + 0x264, CACHE + 0x300),
        (CACHE + 0x344, BLOCK - 24),
        (ENTRY, flag << 16 | (n >> 2) << 24),
        (ENTRY + 4, n),
        (ENTRY + 16, BITMAP),
        (AGE, 4),
        (BIAS, 0),
        (0x4e645c, OUT + 0x400),
        (OUT + 0x414, STOLEN),
        (OUT + 0x500, H),
        (OUT + 0x51c, if flag == 0 { 0 } else { OUT + 0x400 }),
        (0x4e28f0, 0),
        (0x4e6484, 0),
        (0x4e6468, 1),
        (0x4e6470, 0),
        (0x4e647a, 256),
        (0x468841, flag),
        (0x46883c, 0),
        (BITMAP + 4, 0x00200040),
        (BITMAP + 8, 1 | ((n % 3) << 16)),
        (BITMAP + 12, 10 | (flags << 16)),
        (BITMAP + 20, 0x03000005),
        (BITMAP + 28, 7),
        (BITMAP + 32, 8),
        (BITMAP + 36, 9),
        (BITMAP + 40, handle),
        (BITMAP + 44, NONE),
        (BITMAP + 48, NONE),
        (BITMAP + 52, 2048 + n),
        (BITMAP + 56, 2048),
        (BITMAP + 60, 2048),
        (BITMAP + 0x58, TWO),
        (BITMAP + 0x64, 1),
        (BITMAP + 0x68, 0x0020000a),
        (BITMAP + 0x6c, 0x00010020),
    ]);
    match c.eip {
        0x12c5b0 => words.push((AGE, handle)),
        0x12c640 => words.extend([
            (0x547858, 123),
            (0x54785c, 1024 + n),
            (0x4e6420, 0),
            (0x4e6440, 50000),
            (0x4e642c, 0),
        ]),
        0x12c820 => c.esi = BITMAP,
        0x12c960 => c.eax = BITMAP,
        0x12c990 => {
            c.eax = 0;
            c.ebx = 7;
            c.ecx = u32::from(n < 6);
            words.extend([
                (SP + 4, BITMAP),
                (SP + 8, flag),
                (SP + 12, 2),
                (SP + 16, OUT),
                (SP + 20, OUT + 4),
            ]);
        }
        0x12cb10 => c.edx = BITMAP,
        0x12cb80 => words.push((SP + 4, BITMAP)),
        0x12cc10 => {
            c.eax = BITMAP;
            words.push((0x55e724, 0));
        }
        0x12ccb0 => c.ecx = [0, 1, 11, 12, 16, 17, 18, 19][n as usize],
        0x12ccf0 => {
            c.esi = BITMAP;
            c.edx = n & 4;
        }
        0x12ce00 => words.extend([(SP + 4, BITMAP), (SP + 8, 2 | n & 5)]),
        0x12d160 => words.push((SP + 4, H)),
        0x12d520 => c.esi = OUT + 0x524,
        0x12d5a0 => {
            c.ecx = BITMAP;
            c.eax = flag;
            words.extend([(SP + 4, n % 3), (SP + 8, n >> 1), (SP + 12, 3)]);
        }
        0x12d6d0 => {
            c.eax = BITMAP;
            words.extend([(SP + 4, n % 3), (SP + 8, OUT)]);
        }
        _ => {}
    }
}

fn pop_bytes(target: u32) -> u32 {
    match target {
        0x13d8b0 | 0x120ce0 | 0x175180 | 0x175100 | 0x174180 | 0x17afd0 | 0x248d90 | 0x2486e0
        | DEFINITION => 4,
        0x13d950 | 0x12ce00 | 0x12d6d0 | 0x178b30 | STOLEN => 8,
        0x2d15da | 0x12d5a0 | 0x13d370 | 0x174f80 => 12,
        0x359e0 | 0x174420 | 0x248cc0 | DRAW => 16,
        0x12c990 | 0x173ba0 | 0x248970 => 20,
        0x213760 => 24,
        _ => 0,
    }
}

// Deterministic peer effects, applied only after checking both call frames.
fn answer(c: &mut CpuAbi, n: u32, entry: u32, resume: u32) -> Vec<(u32, u32)> {
    let mut effects = vec![];
    c.eax = match c.eip {
        STOLEN if n & 1 != 0 => {
            effects.push((0x4e645c, 0));
            0
        }
        0x16bc00 => {
            if c.edx == 0 {
                1
            } else {
                NONE
            }
        }
        0x16b840 => {
            if n == 0 {
                NONE
            } else {
                H
            }
        }
        0x3314b0 => 100,
        0x137bd0 => MATERIAL,
        0x1751d0 | DEFINITION => DEF,
        SHADER => OUT + 0x100,
        0x16e210 => n & 1,
        0x14a280 => {
            if n < 4 {
                0
            } else {
                NONE
            }
        }
        0x155760 | 0x12ccf0 | 0x12cb10 => 0,
        0x248620 => H,
        0x248d90 => {
            effects.push((SYSTEM + 0x30, H));
            1
        }
        0x131bb0 => {
            effects.extend([
                (c.eax, ONE),
                (c.eax + 4, TWO),
                (c.eax + 8, 0.25f32.to_bits()),
            ]);
            c.eax
        }
        0x248df0 => {
            load(c, 0, TWO);
            1
        }
        0x122c70 => {
            if resume == 0x12c65d {
                H
            } else {
                NONE
            }
        }
        0x2d2084 if entry == 0x12c640 => {
            effects.push((SP - 21, 1));
            1
        }
        0x13d950 => n * 16,
        0x13d370 => {
            if n == 0 {
                NONE
            } else {
                H
            }
        }
        0x12d5a0 => {
            effects.push((BITMAP + 40, H));
            1
        }
        0x125d60 => {
            effects.push((ENTRY, 1 << 24));
            1
        }
        0x12ccb0 => u32::from(n & 2 != 0),
        0x12c990 => {
            if n & 1 == 0 {
                0
            } else {
                ENTRY + 20
            }
        }
        0x1365a0 => 128,
        _ => 1,
    };
    effects
}
#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn particle_state_matches_original_at_every_call_and_return() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut reached = BTreeSet::new();
    for site in SITES {
        let entry = site.entry;
        for n in 0..8 {
            let (mut c, words) = fixture(entry, n);
            let mut ram = image.fixture_ram(START..END);
            for (addr, v) in words {
                assert!(ram.load(addr, &v.to_le_bytes()));
            }
            let mut mem = Guest::new();
            mem.map_zeroed(0x10000, 0x430000, Permissions::RX).unwrap();
            let ranges = [0x440000..0x560000, START..END];
            for r in &ranges {
                mem.map_zeroed(r.start, r.end - r.start, Permissions::RW)
                    .unwrap();
                mem.write_bytes(r.start, &ram.bytes[r.start as usize..r.end as usize], 1)
                    .unwrap();
            }
            let mut dispatch = Dispatch::default();
            let root = Root {
                entry,
                feature: FEATURE.into(),
                point: NAME.into(),
            };
            install(&mut dispatch, image.xbe, &[root]).unwrap();
            assert!(dispatch.is_context_only(entry));
            for &resume in site.resumes {
                assert!(dispatch.resume_claimed(resume));
            }
            let rt = Runtime::new(mem, dispatch);
            let mut ctx = ExecCtx::new(rt.clone(), 1);
            let mut oracle = lifted::cpu::to_interp(&c);
            for _ in 0..128 {
                let pc = c.eip;
                let label = format!("{entry:#x} case {n} at {pc:#x}");
                assert!(pc == entry || site.resumes.contains(&pc), "{label}");
                let expected = lifted::code::segment(&mut code, &mut oracle, &mut ram, 100000)
                    .unwrap_or_else(|e| panic!("{label}: {e}"));
                let step =
                    invoke(site, pc, &mut c, &mut ctx).unwrap_or_else(|e| panic!("{label}: {e:?}"));
                assert_eq!(step, expected, "{label}");
                let target = step.target_pc;
                c.eip = target;
                assert_eq!(c, lifted::cpu::from_interp(&oracle), "{label}");
                for r in &ranges {
                    assert_memory(
                        &rt.memory(),
                        r.start,
                        &ram.bytes[r.start as usize..r.end as usize],
                        &label,
                    );
                }
                if step == TransferAbi::ret(HARNESS_EXIT) {
                    break;
                }
                if step == TransferAbi::ret(target) && site.resumes.contains(&target) {
                    continue;
                }
                assert!(
                    site.targets.contains(&target)
                        || matches!(target, STOLEN | SHADER | DRAW | DEFINITION),
                    "{label} {step:?}"
                );
                let resume = ram.read_u32(c.esp).unwrap();
                assert_eq!(step, TransferAbi::call(target, resume), "{label}");
                assert!(site.resumes.contains(&resume), "{label} {step:?}");
                reached.insert(resume);
                if target == entry {
                    continue;
                }
                for (a, v) in answer(&mut c, n, entry, resume) {
                    assert!(ram.load(a, &v.to_le_bytes()));
                    rt.memory().set_u32(a, v).unwrap();
                }
                c.eip = resume;
                c.esp += 4 + pop_bytes(target);
                oracle = lifted::cpu::to_interp(&c);
            }
            assert!(matches!(c.eip, HARNESS_EXIT), "{entry:#x} case {n}");
        }
    }
    assert_eq!(
        reached,
        SITES
            .iter()
            .flat_map(|s| s.resumes.iter().copied())
            .collect()
    );
}

#[test]
fn stolen_cycle_without_a_callback_returns_control() {
    let mut m = Guest::new();
    m.map_zeroed(START, END - START, Permissions::RW).unwrap();
    m.map_zeroed(0x4e6000, 0x1000, Permissions::RW).unwrap();
    m.set_u32(0x4e645c, BLOCK).unwrap();
    m.set_u32(BLOCK + 32, BLOCK).unwrap();
    let mut c = CpuAbi {
        esp: SP,
        esi: H,
        ..Default::default()
    };
    assert_eq!(
        cache::idle_stolen_blocks(0x12c400, &mut c, &mut m),
        Err(invalid(BLOCK))
    );
    assert_eq!(m.u32(SP - 4).unwrap(), H);
}

#[test]
fn format_fault_keeps_the_partial_header_and_frame() {
    let mut m = Guest::new();
    m.map_zeroed(START, END - START, Permissions::RW).unwrap();
    m.set_u32(SP + 8, END - 8).unwrap();
    m.set_u32(END - 4, NONE).unwrap();
    let mut c = CpuAbi {
        esp: SP,
        eax: BITMAP,
        esi: H,
        edi: CHILD,
        ..Default::default()
    };
    let fault = format::initialize_hardware_format(0x12d6d0, &mut c, &mut m).unwrap_err();
    assert_eq!((fault.addr, fault.access), (END, Access::Write));
    assert_eq!((c.esp, c.edi, c.esi), (SP - 28, END - 8, BITMAP));
    assert_eq!(
        (
            m.u32(SP - 24).unwrap(),
            m.u32(SP - 28).unwrap(),
            m.u32(END - 4).unwrap()
        ),
        (H, CHILD, 0)
    );
}

#[test]
fn invalid_particle_position_raises_before_location_allocation() {
    let mut m = Guest::new();
    m.map_zeroed(START, END - START, Permissions::RW).unwrap();
    m.map_zeroed(0x45d000, 0x2000, Permissions::RW).unwrap();
    m.set_u32(SP + 8, OUT).unwrap();
    m.set_u32(OUT, 0x7f800001).unwrap();
    let mut ctx = ExecCtx::new(Runtime::new(m, Dispatch::default()), 1);
    let mut c = CpuAbi {
        esp: SP,
        mxcsr: 0x1f00,
        ..Default::default()
    };
    let site = SITES.iter().find(|site| site.entry == 0x175430).unwrap();
    let step = invoke(site, site.entry, &mut c, &mut ctx).unwrap();
    assert!(matches!(
        ctx.event(step.event_id),
        Some(Event::GuestException {
            pc: 0x175448,
            saved_eip: 0x175448,
            ..
        })
    ));
    assert_eq!((c.esp, c.ebp, c.mxcsr & 1), (SP - 0x58, OUT, 1));
}

#[test]
fn pending_x87_fault_keeps_shader_temporary_on_stack() {
    let mut m = Guest::new();
    m.map_zeroed(START, END - START, Permissions::RW).unwrap();
    m.set_u32(SP + 4, OUT).unwrap();
    m.set_u32(SP + 8, 0x3000577).unwrap();
    m.set_u32(OUT + 4, TWO).unwrap();
    let rt = Runtime::new(m, Dispatch::default());
    let mut ctx = ExecCtx::new(rt.clone(), 1);
    let mut c = CpuAbi {
        esp: SP,
        ..Default::default()
    };
    c.x87.status |= ir::x87::SW_ES;
    let site = SITES.iter().find(|site| site.entry == 0x173c30).unwrap();
    let step = invoke(site, site.entry, &mut c, &mut ctx).unwrap();
    assert!(matches!(
        ctx.event(step.event_id),
        Some(Event::GuestException {
            pc: 0x173c86,
            saved_eip: 0x173c86,
            ..
        })
    ));
    assert_eq!((c.esp, rt.memory().u32(SP - 4).unwrap()), (SP - 4, TWO));
}

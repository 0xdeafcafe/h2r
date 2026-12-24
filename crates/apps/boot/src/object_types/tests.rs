use super::*;
use runtime::{Event, ExecCtx, Runner, Runtime, guest::Permissions, runner::HARNESS_EXIT};

const SP: u32 = 0x61f000;
/// Entries, resumes and callees must be executable for the runner to take them.
const CODE: (u32, u32) = (0x1_0000, 0x40_0000);
/// The scratch data and stack, and the image's globals the bodies use.
const DATA: (u32, u32) = (0x610000, 0x620000);
const GLOBALS: (u32, u32) = (0x450000, 0x520000);

const TABLE: u32 = 0x610000;
const ENTRIES: u32 = 0x610100;
/// Thirteen type definitions and the parent they share, `0x100` apart.
const DEFS: u32 = 0x611000;
const BASE: u32 = DEFS + 13 * 0x100;
const OWN: u32 = DEFS + 0x100;
const PLACED: u32 = DEFS + 0x200;
const TAGDATA: u32 = 0x612000;
const DEFINITION: u32 = 0x612100;
const MODEL: u32 = 0x612200;
const VARIANT: u32 = 0x612300;
const OBJECT: u32 = 0x613000;
const RECORD: u32 = 0x613800;
const VECTOR: u32 = 0x613900;
const THIS: u32 = 0x613a00;
const VTABLE: u32 = 0x613b00;
const ENTITIES: u32 = 0x613c00;
const NET: u32 = 0x613d00;
const SCEN: u32 = 0x614000;
const PLACEMENTS: u32 = 0x614800;
const NAMES: u32 = 0x614c00;
const STREAM: u32 = 0x615000;
const BITS: u32 = 0x615100;
const OUT: u32 = 0x615400;
const STATE: u32 = 0x615800;
const ROWS: u32 = 0x615c00;
const NETWORK_STATE: u32 = 0x616000;

/// Stand-ins for the callbacks, by the bytes their `ret` pops.
const CB0: u32 = 0x12000;
const CB4: u32 = 0x12010;
const CB8: u32 = 0x12020;
const CB12: u32 = 0x12030;
const CB16: u32 = 0x12040;
const CB20: u32 = 0x12050;
const CALLBACKS: [u32; 6] = [CB0, CB4, CB8, CB12, CB16, CB20];

const HANDLE: u32 = 0x1111_0000;
const NONE: u32 = u32::MAX;
const GROUP: u32 = 0x6f62_6a65;

/// The static world; [`world`] adds the type definitions.
const WORLD: &[(u32, u32)] = &[
    (OBJECTS, TABLE),
    (TABLE + 0x44, ENTRIES),
    (ENTRIES, 0x1111),
    (ENTRIES + 8, OBJECT),
    (TAGS, TAGDATA),
    (TAGDATA, GROUP),
    (TAGDATA + 8, DEFINITION),
    (TAGDATA + 0x18, MODEL),
    (DEFINITION, 2),
    (DEFINITION + 0x38, 1),
    (MODEL + 0x60, 1),
    (MODEL + 0x64, VARIANT),
    (VARIANT + 0xe0, 7),
    (OBJECT, 0),
    (OBJECT + 0x14, NONE),
    (OBJECT + 0xa8, 0x0001_0000),
    (OBJECT + 0xd4, NONE),
    (THIS, VTABLE),
    (VTABLE + 0x1c, CB4),
    (VTABLE + 0x68, CB4),
    (VTABLE + 0x6c, CB16),
    (VTABLE + 0x70, CB4),
    (VTABLE + 0x74, CB20),
    (VTABLE + 0x78, CB4),
    (VTABLE + 0x7c, CB16),
    (VTABLE + 0x80, CB4),
    (NETWORK, NET),
    (NET + 4, NETWORK_STATE),
    (NETWORK_STATE + 0x20a4, ROWS),
    (ENTITY_TYPES, ENTITIES),
    (ENTITIES + 4, THIS),
    (SCENARIO, SCEN),
    // Type 2's placements at +0x40 and names at +0x50 of the scenario.
    (SCEN + 0x40, 1),
    (SCEN + 0x44, PLACEMENTS),
    (SCEN + 0x50, 1),
    (SCEN + 0x54, NAMES),
    (SCEN + 0x120, 3),
    (SCEN + 0x3d8, 2),
    (SCEN + 0x3dc, VECTOR),
    (VECTOR, 0x3f80_0000),
    (VECTOR + 4, 0x4000_0000),
    (VECTOR + 8, 0x4040_0000),
    (ONE, 0x3f80_0000),
    (0x468788, VECTOR),
    (0x4687a8, VECTOR),
    (0x4687b0, VECTOR),
    (TYPE_LIST, 0),
    (STREAM, BITS),
    (STREAM + 4, 0x40),
    (STREAM + 0x10, 0),
];

fn world() -> Vec<(u32, u32)> {
    let mut out = WORLD.to_vec();
    for kind in 0..13 {
        let definition = DEFS + 0x100 * kind;
        out.extend([
            (TYPES + 4 * kind, definition),
            (definition + 4, 0x100 + kind),
            (definition + 8, 0x0040_0000),
            (definition + 0xc, 0x0040_0050),
            (definition + 0x84, BASE),
            (definition + 0x88, definition),
            (definition + 0x8c, 0),
        ]);
    }
    out.extend([(BASE + 0x84, BASE), (BASE + 0x88, 0)]);
    out
}

#[derive(Default)]
struct Case {
    entry: u32,
    /// eax, ecx, edx, ebx, esi, edi.
    registers: [u32; 6],
    words: Vec<(u32, u32)>,
    args: Vec<u32>,
    /// What a callee returns in eax; 0 for the others.
    answers: Vec<(u32, u32)>,
}

fn case(entry: u32, registers: [u32; 6], args: &[u32], words: &[(u32, u32)]) -> Case {
    Case {
        entry,
        registers,
        words: words.to_vec(),
        args: args.to_vec(),
        answers: Vec::new(),
    }
}

impl Case {
    fn answering(mut self, target: u32, value: u32) -> Self {
        self.answers.push((target, value));
        self
    }
}

const PLAIN: [u32; 6] = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66];

/// `PLAIN` with some of eax, ecx, edx, ebx, esi, edi replaced.
fn with(replaced: &[(usize, u32)]) -> [u32; 6] {
    let mut out = PLAIN;
    for &(index, value) in replaced {
        out[index] = value;
    }
    out
}

const EAX: usize = 0;
const ECX: usize = 1;
const EDX: usize = 2;
const EBX: usize = 3;
const ESI: usize = 4;
const EDI: usize = 5;

fn dispatches(out: &mut Vec<Case>) {
    let object = with(&[(EBX, HANDLE), (EDI, HANDLE)]);
    for (entry, slot, callback, args) in [
        (0x108960, 0x20, CB4, vec![]),
        (0x1089d0, 0x24, CB4, vec![]),
        (0x108b10, 0x30, CB8, vec![0xaa]),
        (0x108b80, 0x38, CB4, vec![]),
        (0x108bf0, 0x3c, CB4, vec![]),
        (0x108d30, 0x48, CB12, vec![0xaa]),
        (0x108e10, 0x50, CB4, vec![]),
        (0x108e80, 0x54, CB4, vec![]),
        (0x108ef0, 0x58, CB8, vec![0xaa]),
        (0x108f60, 0x5c, CB8, vec![0xaa]),
        (0x108fd0, 0x64, CB4, vec![HANDLE]),
        (0x1091b0, 0x78, CB4, vec![]),
        (0x109220, 0x7c, CB12, vec![0xaa, 0xbb]),
        (0x109290, 0x68, CB16, vec![0xaa, 0xbb]),
    ] {
        for present in 0..4 {
            for answer in [0, 1] {
                let words = [
                    (BASE + slot, if present & 1 != 0 { callback } else { 0 }),
                    (OWN + slot, if present & 2 != 0 { callback } else { 0 }),
                ];
                out.push(case(entry, object, &args, &words).answering(callback, answer));
            }
        }
        out.push(case(entry, object, &args, &[(OWN + 0x84, 0)]));
    }
    for present in 0..4 {
        let words = [
            (RECORD, 0),
            (TAGDATA, 0x101),
            (BASE + 0x28, if present & 1 != 0 { CB4 } else { 0 }),
            (OWN + 0x28, if present & 2 != 0 { CB4 } else { 0 }),
        ];
        out.push(case(0x108a40, with(&[(EBX, RECORD)]), &[], &words));
    }
    let empty = [(RECORD, 0), (TAGDATA, 0x101), (OWN + 0x84, 0)];
    out.push(case(0x108a40, with(&[(EBX, RECORD)]), &[], &empty));
    for group in [0x100, 0x10c, GROUP] {
        out.push(case(0x1088a0, PLAIN, &[0], &[(TAGDATA, group)]));
    }
    for callbacks in [0, 1, 2] {
        let words = [
            (BASE + 0x10, if callbacks > 0 { CB0 } else { 0 }),
            (OWN + 0x10, if callbacks > 1 { CB0 } else { 0 }),
        ];
        out.push(case(0x1088e0, PLAIN, &[], &words));
    }
}

fn entities(out: &mut Vec<Case>) {
    let row = NETWORK_STATE + 0x2098 + 0x14 + 5 * 32;
    for id in [NONE, 5, 0x405] {
        for answer in [0, 1] {
            for object in [NONE, HANDLE] {
                let words = [(row, 5), (row + 4, 0), (row + 8, object)];
                out.push(case(0x0a58d0, with(&[(ECX, id)]), &[], &words).answering(CB4, answer));
            }
        }
    }
    for entry in [0x0a5930, 0x0a5980] {
        for handle in [NONE, HANDLE] {
            for entity in [NONE, 0x403] {
                for flags in [0, 4] {
                    let words = [(OBJECT + 0xd4, entity), (ROWS + 3 * 8 + 0x44, flags)];
                    out.push(case(entry, with(&[(ECX, handle)]), &[], &words));
                }
            }
        }
    }
    let this = with(&[(ECX, THIS)]);
    for object in [NONE, HANDLE] {
        let words = [(RECORD + 8, object), (OUT, 0x1234_5678)];
        for entry in [0x0a59d0, 0x0a5b80] {
            out.push(case(entry, this, &[RECORD], &words));
        }
        out.push(case(0x0a5b10, this, &[RECORD, 2, 3, 4], &words));
        for kind in [1, 2] {
            let mut words = words.to_vec();
            words.push((OBJECT + 0xa8, kind << 16));
            out.push(case(0x0a5a00, this, &[RECORD, OUT, 3, 4], &words).answering(CB16, 9));
        }
        for kept in [0, 1] {
            out.push(case(0x0a5b40, this, &[RECORD], &words).answering(CB4, kept));
        }
        for flag in [0, 1] {
            let words = [(RECORD + 8, object), (RECORD + 4, flag << 16)];
            out.push(case(0x0a5bb0, PLAIN, &[RECORD], &words));
        }
    }
    out.push(case(0x0a59f0, this, &[RECORD], &[(RECORD + 8, HANDLE)]));
    for made in [NONE, HANDLE] {
        for flags in [0, 0x10] {
            for data in [0, RECORD] {
                let words = [(ENTRIES, 0x1111 | flags << 16), (OWN + 0x50, CB4)];
                let args = [OUT, 2, 3, data, 5, 6];
                out.push(case(0x0a5a60, this, &args, &words).answering(CB20, made));
            }
        }
    }
}

fn baselines(out: &mut Vec<Case>) {
    let registers = with(&[(EAX, RECORD), (ESI, OUT)]);
    for found in [0, 1] {
        for index in [NONE, 0, 1, 0x8000_0000] {
            for scale in [0, 1, 0x4000_0000, 0xbf80_0000, 0x7fc0_0000] {
                for model in [NONE, 1] {
                    let words = [
                        (RECORD, index),
                        (RECORD + 4, 0),
                        (PLACEMENTS + 8, 0x10),
                        (PLACEMENTS + 0x20, scale),
                        (DEFINITION + 0x38, model),
                        (VARIANT + 0x28, scale),
                        (VARIANT + 0x8c, 0x3f00_0000),
                        (MODEL + 0x70, 3),
                    ];
                    out.push(case(0x0a5bd0, registers, &[], &words).answering(0x122c10, found));
                }
            }
        }
    }
    // A type without placements.
    let words = [(PLACED + 8, 0xffff_0000), (RECORD, 0), (RECORD + 4, 0)];
    out.push(case(0x0a5bd0, registers, &[], &words).answering(0x122c10, 1));
    let registers = with(&[(EAX, OUT), (EBX, RECORD), (EDI, STATE)]);
    for index in [NONE, 0] {
        for flags in [0, 2, 4, 8, 0x10, 0x20, 0x3e] {
            let mut words = vec![(RECORD, index), (RECORD + 0xc, 0x77), (STATE, flags)];
            words.extend((0..16).map(|i| (RECORD + 0x800 + 4 * i, 0x40 + i)));
            out.push(case(0x0a5d90, registers, &[RECORD + 0x800], &words));
        }
    }
}

fn updates(out: &mut Vec<Case>) {
    let registers = with(&[(ESI, HANDLE), (EDI, STATE)]);
    let masks = [
        0, 1, 2, 4, 8, 0x10, 0x20, 0x34, 0x40, 0x80, 0x100, 0x200, 0x3ff,
    ];
    for mask in masks {
        for set in [0, 1] {
            for parent in [NONE, HANDLE] {
                let words = [
                    (OBJECT + 0x14, parent),
                    (ENTRIES, 0x1111 | (2 * set) << 24),
                    (OBJECT + 0x118, 30),
                    (STATE + 0x40, 0x4040),
                    (STATE + 0x44, set),
                    (STATE + 0x48, 0x3f00_0000),
                    (STATE + 0x4c, set << 8 | set),
                    (STATE + 0x50, 3 * set),
                    (STATE + 0x60, 7 << 8),
                    (STATE + 0x64, set),
                ];
                out.push(case(0x0a6430, registers, &[mask], &words).answering(0x0a76b0, set));
            }
        }
    }
    for data in [(0, 0), (5, 0), (0, 6)] {
        let words = [
            (STATE + 0x60, data.0 << 16 | 7 << 8),
            (STATE + 0x64, data.1),
        ];
        out.push(case(0x0a6430, registers, &[0x200], &words));
    }
}

fn codecs(out: &mut Vec<Case>) {
    let registers = with(&[(EDI, STREAM)]);
    for index in [NONE, 0x1f, 0x2000] {
        for team in [0, 0x7f, 0xff] {
            for bytes in [0, 0x0003_0201, 0x0010_4040, 0x0001_0000] {
                for position in [0, 0x1ff, 0x200] {
                    let words = [
                        (RECORD, index),
                        (RECORD + 8, team),
                        (RECORD + 0xc, bytes),
                        (STREAM + 0x10, position),
                    ];
                    out.push(case(0x0a6660, registers, &[RECORD], &words));
                }
            }
        }
    }
    let registers = with(&[(EAX, STREAM), (ESI, OUT)]);
    for value in [0, 1, 2, 3, 0x100] {
        for present in [0, 1] {
            for position in [0, 0x201] {
                let words = [(STREAM + 0x10, position)];
                out.push(
                    case(0x0a6810, registers, &[], &words)
                        .answering(0x1959c0, value)
                        .answering(0x1957d0, present),
                );
            }
        }
    }
    for fields in (0..10).map(|i| 1 << i).chain([0, 0x3ff, 0x201]) {
        let registers = with(&[(ECX, RECORD), (EDX, OUT)]);
        out.push(case(0x0a6900, registers, &[], &[(RECORD, fields)]));
    }
}

fn placements(out: &mut Vec<Case>) {
    for index in [NONE, 0, 1] {
        for name in [0xffff, 0, 1, 0x8000] {
            for definition in [0, 9] {
                for existing in [NONE, HANDLE] {
                    let words = [
                        (RECORD, index),
                        (RECORD + 4, 0),
                        (PLACEMENTS, name),
                        (NAMES + 4, definition),
                    ];
                    out.push(
                        case(0x0a73b0, PLAIN, &[RECORD], &words).answering(0x0bf760, existing),
                    );
                }
            }
        }
    }
    let words = [(PLACED + 8, 0xffff_0000), (RECORD + 4, 0)];
    out.push(case(0x0a73b0, PLAIN, &[RECORD], &words));
}

fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    dispatches(&mut out);
    entities(&mut out);
    baselines(&mut out);
    updates(&mut out);
    codecs(&mut out);
    placements(&mut out);
    out
}

/// The bytes a callee's `ret` pops.
fn popped(target: u32) -> u32 {
    match target {
        0x0dc0a0 | 0x0a76b0 | 0x0b7680 | 0x0bf830 | 0x0bf890 => 4,
        0x0aa8e0 | 0x195720 | 0x1959c0 | 0x0b8540 | 0x0b9b90 => 4,
        0x0a9f70 | 0x0dbc80 | 0x0b7930 => 12,
        0x0aa260 | 0x0bf0f0 => 20,
        0x12010 => 4,
        0x12020 => 8,
        0x12030 => 12,
        0x12040 => 16,
        0x12050 => 20,
        _ => 0,
    }
}

fn clobber(cpu: &mut CpuAbi, answers: &[(u32, u32)], target: u32) {
    cpu.ecx = 0xdddd;
    cpu.edx = 0xeeee;
    cpu.eflags = 0x246;
    cpu.eax = answers.iter().find(|a| a.0 == target).map_or(0, |a| a.1);
}

/// The callees that are not bodies of this module.
fn external() -> Vec<u32> {
    let mut out: Vec<_> = targets()
        .filter(|&t| !entries().any(|e| e == t))
        .chain(CALLBACKS)
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

#[test]
fn entries_are_in_address_order() {
    assert_eq!(SITES.len(), 35);
    assert!(SITES.windows(2).all(|p| p[0].entry < p[1].entry));
}

#[test]
fn baseline_comiss_preserves_prior_stores_and_traps_before_the_next_one() {
    let site = SITES.iter().find(|s| s.entry == 0x0a5bd0).unwrap();
    let mut mem = Guest::new();
    for (start, end) in [GLOBALS, DATA] {
        mem.map_zeroed(start, end - start, Permissions::RW).unwrap();
    }
    for &(addr, value) in WORLD {
        mem.set_u32(addr, value).unwrap();
    }
    // At the return from 0x11df60, the saved definition is above the saved EBP.
    mem.set_u32(SP + 0x10, DEFINITION).unwrap();
    let mut ctx = ExecCtx::new(Runtime::new(mem, Dispatch::default()), 1);
    let one = 1.0f32.to_bits();
    for (pc, operand, dst, popped) in [
        (0x0a5cdf, PLACEMENTS + 0x20, OUT + 0x24, 0),
        (0x0a5d42, VARIANT + 0x28, OUT + 0x40, 4),
        (0x0a5d54, VARIANT + 0x8c, OUT + 0x48, 4),
    ] {
        for (bits, raised) in [(0x7fc0_0000, 1), (1, 2)] {
            {
                let mut m = ctx.memory();
                for at in [PLACEMENTS + 0x20, VARIANT + 0x28, VARIANT + 0x8c] {
                    m.set_u32(at, one).unwrap();
                }
                m.set_u32(operand, bits).unwrap();
                m.set_u32(dst, NONE).unwrap();
            }
            let mut cpu = CpuAbi {
                esp: SP,
                edi: PLACEMENTS,
                esi: OUT,
                mxcsr: 0x1f80 & !(raised << 7),
                eflags: 0xad7,
                ..CpuAbi::default()
            };
            let transfer = resume(site, 0x0a5cd7, &mut cpu, &mut ctx).unwrap();
            let Some(Event::GuestException {
                pc: at,
                saved_eip,
                exception,
                ..
            }) = ctx.event(transfer.event_id)
            else {
                panic!("{transfer:?}");
            };
            assert_eq!(
                (*at, *saved_eip, *exception),
                (pc, pc, GuestException::SimdException)
            );
            assert_eq!((cpu.eip, cpu.esp), (pc, SP + popped));
            assert_eq!(cpu.mxcsr & 0x3f, raised);
            assert_eq!(cpu.eflags, if popped == 0 { 0xad7 } else { 0x202 });
            let m = ctx.memory();
            assert_eq!(m.u32(dst).unwrap(), NONE);
            if pc == 0x0a5d54 {
                assert_eq!(m.u32(OUT + 0x40).unwrap(), one);
            }
        }
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn each_object_type_entry_matches_the_original() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut pristine = image.ram.clone();
    if pristine.bytes.len() < DATA.1 as usize {
        pristine.bytes.resize(DATA.1 as usize, 0);
    }
    let roots: Vec<_> = entries()
        .map(|entry| Root {
            entry,
            point: NAME.into(),
            feature: FEATURE.into(),
        })
        .collect();
    let external = external();
    let world = world();
    for (index, case) in cases().into_iter().enumerate() {
        let label = format!("case {index}, {:#x}", case.entry);
        let mut ram = pristine.clone();
        let mut mem = Guest::new();
        mem.map_zeroed(CODE.0, CODE.1 - CODE.0, Permissions::RX)
            .unwrap();
        for (start, end) in [GLOBALS, DATA] {
            mem.map_zeroed(start, end - start, Permissions::RW).unwrap();
        }
        assert!(ram.load(DATA.0, &vec![0; (DATA.1 - DATA.0) as usize]));
        let args = case
            .args
            .iter()
            .enumerate()
            .map(|(i, &v)| (SP + 4 + 4 * i as u32, v));
        for (a, value) in world
            .iter()
            .copied()
            .chain(case.words.iter().copied())
            .chain([(SP, HARNESS_EXIT)])
            .chain(args)
        {
            mem.set_u32(a, value).unwrap();
            assert!(ram.load(a, &value.to_le_bytes()));
        }
        let mut dispatch = Dispatch::default();
        install(&mut dispatch, image.xbe, &roots).unwrap();
        for &target in &external {
            let answers = case.answers.clone();
            dispatch.register_override(target, "test callee", move |c, ctx, _| {
                clobber(c, &answers, target);
                ctx.memory().ret(c, popped(target))
            });
        }
        let rt = Runtime::new(mem, dispatch);
        let mut ctx = ExecCtx::new(rt.clone(), 1);
        let [eax, ecx, edx, ebx, esi, edi] = case.registers;
        let mut cpu = CpuAbi {
            eip: case.entry,
            esp: SP,
            eax,
            ecx,
            edx,
            ebx,
            ebp: 0x6666,
            esi,
            edi,
            eflags: 0xad7,
            xmm: [[0x55; 16]; 8],
            ..CpuAbi::default()
        };
        let mut oracle = lifted::cpu::to_interp(&cpu);
        for calls in 0.. {
            assert!(calls < 100, "{label}: the original does not return");
            // Stops at a callee however it is reached: several are jumps.
            lifted::code::run_until(&mut code, &mut oracle, &mut ram, 100_000, |c| {
                c.eip == HARNESS_EXIT || external.contains(&c.eip)
            })
            .unwrap_or_else(|e| panic!("{label}: {e}"));
            let mut c = lifted::cpu::from_interp(&oracle);
            let target = c.eip;
            if target == HARNESS_EXIT {
                break;
            }
            let at = c.esp as usize;
            let resume = u32::from_le_bytes(ram.bytes[at..at + 4].try_into().unwrap());
            clobber(&mut c, &case.answers, target);
            c.eip = resume;
            c.esp += 4 + popped(target);
            oracle = lifted::cpu::to_interp(&c);
        }
        let result = Runner { max_transfers: 500 }.run(&mut cpu, &mut ctx, case.entry);
        assert!(
            matches!(ctx.event(result.event_id), Some(Event::HarnessExit)),
            "{label}: {result:?}"
        );
        let mut expected = lifted::cpu::from_interp(&oracle);
        expected.eip = cpu.eip;
        assert_eq!(cpu, expected, "{label}");
        let m = rt.memory();
        let data = &ram.bytes[DATA.0 as usize..DATA.1 as usize];
        crate::callback_abi::assert_memory(&m, DATA.0, data, &label);
        let slot = &ram.bytes[TYPE_LIST as usize..TYPE_LIST as usize + 4];
        crate::callback_abi::assert_memory(&m, TYPE_LIST, slot, &label);
    }
}

use super::*;
use runtime::guest::Permissions;

const SP: u32 = 0x610000;
const STOP: u32 = 0xff00_aa00;
/// The bytes around the entry ESP that must come through unchanged.
const STACK: std::ops::Range<u32> = SP - 64..SP + 64;

fn stack() -> Vec<u8> {
    let mut bytes: Vec<u8> = STACK.map(|at| at as u8 ^ 0x5a).collect();
    let at = (SP - STACK.start) as usize;
    bytes[at..at + 4].copy_from_slice(&STOP.to_le_bytes());
    bytes
}

fn guest() -> Guest {
    let mut mem = Guest::new();
    mem.map_zeroed(SP - 4096, 8192, Permissions::RW).unwrap();
    for (at, word) in STACK.step_by(4).zip(stack().chunks_exact(4)) {
        mem.set_u32(at, u32::from_le_bytes(word.try_into().unwrap()))
            .unwrap();
    }
    mem
}

fn assert_stack(mem: &Guest, entry: u32) {
    for (at, word) in STACK.step_by(4).zip(stack().chunks_exact(4)) {
        assert_eq!(
            mem.u32(at).unwrap().to_le_bytes(),
            word,
            "{entry:#x} {at:#x}"
        );
    }
}

fn cpu(eflags: u32) -> CpuAbi {
    CpuAbi {
        esp: SP,
        ebp: SP + 32,
        eax: 0x89ab_cdef,
        ecx: 0x1234,
        edx: 0x5678,
        ebx: 0x9abc,
        esi: 0xdef0,
        edi: 0x1357,
        xmm: [[0x55; 16]; 8],
        eflags,
        ..CpuAbi::default()
    }
}

#[test]
fn each_shape_sets_only_its_register_flags_and_stack_pointer() {
    // Code, EAX after, status flags after (None: untouched).
    let cases: [(&[u8], u32, Option<u32>); 7] = [
        (&[0xb8, 1, 2, 3, 4], 0x0403_0201, None),
        (&[0x66, 0xb8, 3, 0], 0x89ab_0003, None),
        (&[0xb0, 1], 0x89ab_cd01, None),
        (&[0x33, 0xc0], 0, Some(0x44)),
        (&[0x66, 0x33, 0xc0], 0x89ab_0000, Some(0x44)),
        (&[0x32, 0xc0], 0x89ab_cd00, Some(0x44)),
        (&[0x83, 0xc8, 0xff], u32::MAX, Some(0x84)),
    ];
    let one: (&[u8], u32, Option<u32>) = (&[0x33, 0xc0, 0x40], 1, Some(0));
    let mem = guest();
    for (code, eax, status) in cases.into_iter().chain([one]) {
        for (ret, pop) in [(&[0xc3][..], 0), (&[0xc2, 12, 0][..], 12)] {
            let body = [code, ret].concat();
            let (op, popped) = bind(&body).unwrap();
            assert_eq!(popped, pop);
            for eflags in [2, 0xad7] {
                let mut got = cpu(eflags);
                let transfer = answer(op, popped, &mut got, &mem).unwrap();
                assert_eq!(transfer, TransferAbi::ret(STOP), "{body:x?}");
                let mut want = cpu(eflags);
                want.eax = eax;
                want.esp = SP + 4 + u32::from(pop);
                if let Some(status) = status {
                    want.eflags = want.eflags & !0x8d5 | status;
                    // XOR and OR leave AF undefined; INC defines it.
                    if op != Op::One {
                        want.eflags_defined &= !0x10;
                    }
                }
                assert_eq!(got, want, "{body:x?} {eflags:#x}");
                assert_stack(&mem, 0);
            }
        }
    }
}

#[test]
fn an_incomplete_or_different_body_does_not_bind() {
    assert!(ENTRIES.windows(2).all(|pair| pair[0] < pair[1]));
    for body in [
        &[0x33, 0xc0][..],
        &[0x33, 0xc0, 0xc2, 4],
        &[0x33, 0xc0, 0xc3, 0xcc],
        &[0x33, 0xc9, 0xc3],
        &[0x33, 0xc0, 0x41, 0xc3],
        &[0x83, 0xc8, 0, 0xc3],
        &[0xb9, 0, 0, 0, 0, 0xc3],
    ] {
        assert_eq!(bind(body), None, "{body:x?}");
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_entry_matches_the_complete_retail_body() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.ram.clone();
    ram.bytes.resize(SP as usize + 4096, 0);
    let mem = guest();
    for &entry in ENTRIES {
        let (op, pop, _) = body(image.xbe, entry).unwrap_or_else(|| panic!("{entry:#x}"));
        for eflags in [2, 0xad7] {
            assert!(ram.load(STACK.start, &stack()));
            let mut cpu = cpu(eflags);
            cpu.eip = entry;
            let mut oracle = lifted::cpu::to_interp(&cpu);
            lifted::code::run_until(&mut code, &mut oracle, &mut ram, 3, |c| c.eip == STOP)
                .unwrap();
            let transfer = answer(op, pop, &mut cpu, &mem).unwrap();
            assert_eq!(transfer, TransferAbi::ret(STOP), "{entry:#x}");
            cpu.eip = transfer.target_pc;
            assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{entry:#x}");
            let range = STACK.start as usize..STACK.end as usize;
            assert_eq!(ram.bytes[range], stack(), "{entry:#x}");
            assert_stack(&mem, entry);
        }
    }
}

use super::*;
use runtime::guest::Permissions;

#[test]
fn the_eight_bodies_are_ordered_and_apart() {
    assert_eq!(SITES.len(), 8);
    assert!(
        SITES
            .windows(2)
            .all(|p| p[0].entry + p[0].body.len() as u32 <= p[1].entry)
    );
    assert_eq!(SITES.iter().map(|s| s.body.len()).sum::<usize>(), 137);
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_method_matches_retail_cpu_and_memory() {
    const OBJECT: u32 = 0x60_0000;
    const SP: u32 = 0x61_0000;
    const PAGE: u32 = 0x1000;
    const STOP: u32 = 0xff00_aa00;
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.ram.clone();
    assert_eq!(ram.base, 0);
    ram.bytes.resize((SP + PAGE) as usize, 0);
    let mut mem = Guest::new();
    for start in [OBJECT, SP] {
        mem.map_zeroed(start, PAGE, Permissions::RW).unwrap();
    }
    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    // Each flag word sets and clears every gate. The low half of ECX also
    // feeds the rank setter, including -1 and the sign boundary.
    let flags = [0, u32::MAX, 0x54a5_55ab, 0xab5a_aa54, 0x40, 1];
    let ranks = [0, 1, 0x7fff, 0x8000, 0xfffe, 0x1234_ffff];
    for s in SITES {
        assert!(!graph.interior.contains_key(&s.entry), "{:#x}", s.entry);
        assert_eq!(image.xbe.bytes_at(s.entry, s.body.len()).unwrap(), s.body);
        for word in flags {
            for rank in ranks {
                for at in (OBJECT..OBJECT + 0x80).step_by(4) {
                    let value = if at == OBJECT {
                        word
                    } else {
                        at.wrapping_mul(0x9e37_79b9)
                    };
                    mem.set_u32(at, value).unwrap();
                    assert!(ram.load(at, &value.to_le_bytes()));
                }
                mem.set_u32(SP, STOP).unwrap();
                assert!(ram.load(SP, &STOP.to_le_bytes()));
                let mut cpu = CpuAbi {
                    eip: s.entry,
                    esp: SP,
                    ebp: 0x2000,
                    eax: OBJECT,
                    ebx: 0x5555_5555,
                    ecx: rank,
                    edx: 0x2222_2222,
                    esi: 0x1234_5678,
                    edi: 0x8765_4321,
                    xmm: [[0x55; 16]; 8],
                    eflags: 0xad7,
                    ..CpuAbi::default()
                };
                let mut oracle = lifted::cpu::to_interp(&cpu);
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, s.body.len() as u64, |c| c.eip == STOP)
                    .unwrap();
                let ret = s.method.run(&mut cpu, &mut mem).unwrap();
                assert_eq!(ret, TransferAbi::ret(STOP), "{:#x}", s.entry);
                cpu.eip = ret.target_pc;
                assert_eq!(
                    cpu,
                    lifted::cpu::from_interp(&oracle),
                    "{:#x} flags {word:#x} rank {rank:#x}",
                    s.entry
                );
                for at in (OBJECT..OBJECT + 0x80).step_by(4) {
                    assert_eq!(Some(mem.u32(at).unwrap()), ram.read_u32(at), "{at:#x}");
                }
            }
        }
    }
}

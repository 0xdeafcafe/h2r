use super::*;
use runtime::guest::Permissions;
use std::collections::BTreeSet;

#[test]
fn only_a_whole_setter_body_binds() {
    assert_eq!(entries().collect::<BTreeSet<_>>().len(), 33);
    assert_eq!(entries().count(), 33);
    let out = [0x8b, 0x44, 0x24, 4, 0xc6, 0x00, 1, 0xc2, 0x18, 0];
    assert_eq!(Setter::bind(&out), Some(Setter::Out { value: 1, pop: 0x18 }));
    for len in 0..out.len() {
        assert_eq!(Setter::bind(&out[..len]), None);
    }
    for (at, byte) in [(3, 8), (5, 0x01), (7, 0xc3), (9, 1)] {
        let mut bad = out;
        bad[at] = byte;
        assert_eq!(Setter::bind(&bad), None, "{bad:02x?}");
    }
    // A store of something other than zero is not a global clear.
    assert_eq!(Setter::bind(&[0xc7, 0x05, 0, 0, 0x50, 0, 1, 0, 0, 0, 0xc3]), None);
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_setter_matches_retail_cpu_and_memory() {
    const GLOBALS: u32 = 0x4e_0000;
    const GLOBALS_LEN: u32 = 0x8_0000;
    const OBJECT: u32 = 0x60_0000;
    const OUT: u32 = 0x60_0800;
    const SP: u32 = 0x61_0000;
    const PAGE: u32 = 0x1000;
    const STOP: u32 = 0xff00_aa00;
    const REGIONS: [(u32, u32); 3] = [(GLOBALS, GLOBALS_LEN), (OBJECT, PAGE), (SP, PAGE)];
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.fixture_ram(OBJECT..SP + PAGE);
    let mut mem = Guest::new();
    for (start, len) in REGIONS {
        mem.map_zeroed(start, len, Permissions::RW).unwrap();
    }

    let graph = analyze::prune::Graph::build(image.xbe, image.analysis);
    // Generate the same distinctive words once for all setters.
    let regions = REGIONS.map(|(start, len)| {
        let bytes: Vec<u8> = (start..start + len)
            .step_by(4)
            .flat_map(|at| at.wrapping_mul(0x9e37_79b9).to_le_bytes())
            .collect();
        (start, bytes)
    });
    for entry in entries() {
        assert!(!graph.interior.contains_key(&entry), "{entry:#x}");
        let len = length(entry).unwrap();
        let setter = Setter::bind(image.xbe.bytes_at(entry, len).unwrap())
            .unwrap_or_else(|| panic!("{entry:#x}"));
        for (start, bytes) in &regions {
            mem.write_bytes(*start, bytes, 1).unwrap();
            assert!(ram.load(*start, bytes));
        }
        let mut words = vec![(SP, STOP), (SP + 4, OUT), (SP + 8, OUT)];
        if let Setter::Through { global, .. } = setter {
            words.push((global, OUT));
        }
        for (at, value) in words {
            mem.set_u32(at, value).unwrap();
            assert!(ram.load(at, &value.to_le_bytes()));
        }
        let mut cpu = CpuAbi {
            eip: entry,
            esp: SP,
            ebp: 0x2000,
            eax: !entry,
            ecx: OBJECT,
            edx: entry,
            xmm: [[0x55; 16]; 8],
            eflags: 0xad7,
            ..CpuAbi::default()
        };
        let mut oracle = lifted::cpu::to_interp(&cpu);
        // A straight-line setter executes at most one instruction per byte.
        lifted::code::run_until(&mut code, &mut oracle, &mut ram, len as u64, |c| c.eip == STOP)
            .unwrap_or_else(|error| panic!("{entry:#x}: {error:?}"));
        let ret = setter.run(&mut cpu, &mut mem).unwrap();
        assert_eq!(ret, TransferAbi::ret(STOP), "{entry:#x}");
        cpu.eip = ret.target_pc;
        assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{entry:#x}");
        for (start, len) in REGIONS {
            let expected = &ram.bytes[start as usize..(start + len) as usize];
            crate::callback_abi::assert_memory(&mem, start, expected, &format!("{entry:#x}"));
        }
    }
}

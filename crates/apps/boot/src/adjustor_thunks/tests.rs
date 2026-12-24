use super::*;
use std::collections::BTreeSet;

#[test]
fn every_thunk_has_one_destination() {
    assert_eq!(entries().collect::<BTreeSet<_>>().len(), 13);
    assert_eq!(entries().count(), 13);
    assert_eq!(targets().collect::<BTreeSet<_>>().len(), 10);
    assert!(targets().all(|target| !entries().any(|entry| entry == target)));
}

#[test]
fn a_wrong_opcode_register_length_or_destination_does_not_bind() {
    let code = [0x83, 0xe9, 0xff, 0xe9, 0, 0, 0, 0];
    assert_eq!(bind(0, 8, &code), Some(u32::MAX));
    for len in 0..code.len() {
        assert_eq!(bind(0, 8, &code[..len]), None);
    }
    assert_eq!(bind(0, 9, &code), None);
    for (pos, byte) in [(0, 0x81), (1, 0xc1), (3, 0xeb)] {
        let mut bad = code;
        bad[pos] = byte;
        assert_eq!(bind(0, 8, &bad), None);
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_thunk_matches_retail_including_sub_flags() {
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.ram.clone();
    for &(target, group) in GROUPS {
        for &entry in group {
            let bytes = image.xbe.bytes_at(entry, LEN).unwrap();
            let adjust = bind(entry, target, bytes).unwrap_or_else(|| panic!("{entry:#x}"));
            // Borrow, zero, signed overflow, and the nibble and parity edges.
            for value in [
                0,
                adjust,
                adjust - 1,
                adjust + 1,
                0x10,
                0x1234_5678,
                0x8000_0000,
                u32::MAX,
            ] {
                for eflags in [2, 0xad7] {
                    let mut cpu = CpuAbi {
                        eip: entry,
                        esp: 0x1000,
                        ebp: 0x2000,
                        eax: !entry,
                        ecx: value,
                        edx: !target,
                        eflags,
                        xmm: [[0x55; 16]; 8],
                        ..CpuAbi::default()
                    };
                    let mut oracle = lifted::cpu::to_interp(&cpu);
                    lifted::code::run_until(&mut code, &mut oracle, &mut ram, 2, |c| {
                        c.eip == target
                    })
                    .unwrap();
                    let transfer = jump(adjust, &mut cpu, target);
                    assert_eq!(transfer, TransferAbi::jump(target), "{entry:#x}");
                    cpu.eip = transfer.target_pc;
                    assert_eq!(
                        cpu,
                        lifted::cpu::from_interp(&oracle),
                        "{entry:#x}, {value:#x}, {eflags:#x}"
                    );
                }
            }
        }
    }
}

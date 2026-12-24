use super::*;
use runtime::CpuAbi;
use std::collections::BTreeSet;

fn jmp(entry: u32, target: u32) -> [u8; LEN] {
    let [a, b, c, d] = target
        .wrapping_sub(entry.wrapping_add(LEN as u32))
        .to_le_bytes();
    [JMP_REL32, a, b, c, d]
}

#[test]
fn every_tail_is_listed_once_and_leaves_the_list() {
    assert_eq!(TAILS.len(), 31);
    assert!(TAILS.windows(2).all(|pair| pair[0].0 < pair[1].0));
    let entries: BTreeSet<_> = entries().collect();
    assert!(targets().all(|target| !entries.contains(&target)));
    // The named hook point keeps its own registration.
    assert!(!entries.contains(&0x2c02e0));
}

#[test]
fn only_the_listed_near_jump_binds() {
    for &(entry, target) in TAILS {
        let code = jmp(entry, target);
        assert_eq!(bind(entry, &code), Some(target), "{entry:#x}");
        for len in 0..LEN {
            assert_eq!(bind(entry, &code[..len]), None, "{entry:#x}");
        }
        assert_eq!(bind(entry, &jmp(entry, target.wrapping_add(1))), None);
        for op in [0xe8, 0xeb] {
            let mut bad = code;
            bad[0] = op;
            assert_eq!(bind(entry, &bad), None);
        }
        assert_eq!(bind(entry + 1, &jmp(entry + 1, target)), None);
    }
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_tail_matches_the_retail_jump() {
    const SP: u32 = 0x610000;
    let image = crate::callback_abi::image();
    let mut code = image.original();
    let mut ram = image.ram.clone();
    ram.bytes.resize(SP as usize + 4096, 0);
    for &(entry, target) in TAILS {
        let bytes = image.xbe.bytes_at(entry, LEN).unwrap();
        assert_eq!(bind(entry, bytes), Some(target), "{entry:#x}");
        let mut cpu = CpuAbi {
            eip: entry,
            esp: SP,
            ebp: SP + 64,
            eax: !entry,
            ecx: !target,
            edx: entry,
            eflags: 0xad7,
            xmm: [[0x55; 16]; 8],
            ..CpuAbi::default()
        };
        let mut oracle = lifted::cpu::to_interp(&cpu);
        lifted::code::run_until(&mut code, &mut oracle, &mut ram, 2, |c| c.eip == target).unwrap();
        cpu.eip = target;
        assert_eq!(cpu, lifted::cpu::from_interp(&oracle), "{entry:#x}");
    }
}

use super::*;
use lifted::image::Image;
use runtime::guest::Permissions;
use std::collections::BTreeSet;

#[test]
fn every_callback_has_one_destination() {
    assert_eq!(entries().collect::<BTreeSet<_>>().len(), 588);
    assert_eq!(entries().count(), 588);
    assert_eq!(targets().collect::<BTreeSet<_>>().len(), 56);
    for &(target, group) in GROUPS {
        assert!(group.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(!entries().any(|entry| entry == target));
    }
}

#[test]
fn a_wrong_destination_register_or_tail_does_not_bind() {
    let code = [0x8b, 0x4d, 0xfc, 0x83, 0xc1, 0xff, 0xe9, 0, 0, 0, 0];
    assert_eq!(
        bind(0, 11, &code),
        Some(Source::Object {
            offset: (-4i32) as u32,
            add: Some(u32::MAX)
        })
    );
    for len in 0..code.len() {
        assert_eq!(bind(0, 11, &code[..len]), None);
    }
    assert_eq!(bind(0, 12, &code), None);
    assert_eq!(bind(FRAME_HANDLER - 11, FRAME_HANDLER, &code), None);
    for (pos, byte) in [(0, 0x8d), (1, 0x45), (4, 0xc0), (6, 0xe8)] {
        let mut bad = code;
        bad[pos] = byte;
        assert_eq!(bind(0, 11, &bad), None);
    }
}

#[test]
fn only_an_indirect_cleanup_reads_the_frame() {
    let mut cpu = CpuAbi {
        ebp: 4,
        ..CpuAbi::default()
    };
    let mem = Guest::new();
    Source::Address(u32::MAX).jump(&mut cpu, &mem, 1).unwrap();
    assert_eq!(cpu.ecx, 3);
    let before = cpu.clone();
    let load = Source::Object {
        offset: 0,
        add: Some(4),
    };
    assert!(load.jump(&mut cpu, &mem, 1).is_err());
    assert_eq!(cpu, before);
}

#[test]
#[ignore = "needs the retail default.xbe in $H2_XBE"]
fn every_handoff_matches_retail_including_add_flags() {
    const BASE: u32 = 0x610000;
    const BP: u32 = BASE + 0x1000;
    const SP: u32 = BASE + 0x400;
    let image = Image::require();
    let mut code = image.original();
    let mut ram = image.ram.clone();
    ram.bytes.resize(BASE as usize + 0x2000, 0);
    let mut mem = Guest::new();
    mem.map_zeroed(BASE, 0x2000, Permissions::RW).unwrap();
    for (i, word) in [0xfeed_face_u32, 1, 2, 3, 4].into_iter().enumerate() {
        let at = SP + 4 * i as u32;
        mem.set_u32(at, word).unwrap();
        assert!(ram.load(at, &word.to_le_bytes()));
    }
    for &(target, group) in GROUPS {
        for &entry in group {
            let bytes = image.xbe.bytes_at(entry, MAX_LEN).unwrap();
            let source = bind(entry, target, bytes).unwrap_or_else(|| panic!("{entry:#x}"));
            for value in [0u32, 0x1234_5678, i32::MAX as u32, u32::MAX] {
                if let Source::Object { offset, .. } = source {
                    let at = BP.wrapping_add(offset);
                    mem.set_u32(at, value).unwrap();
                    assert!(ram.load(at, &value.to_le_bytes()));
                }
                let mut cpu = CpuAbi {
                    eip: entry,
                    esp: SP,
                    ebp: BP,
                    eax: !entry,
                    ecx: !target,
                    edx: value,
                    eflags: if value == 0 { 2 } else { 0xad7 },
                    xmm: [[0x55; 16]; 8],
                    ..CpuAbi::default()
                };
                let mut oracle = lifted::cpu::to_interp(&cpu);
                lifted::code::run_until(&mut code, &mut oracle, &mut ram, 4, |c| c.eip == target)
                    .unwrap();
                let jump = source.jump(&mut cpu, &mem, target).unwrap();
                assert_eq!(jump, TransferAbi::jump(target), "{entry:#x}");
                cpu.eip = jump.target_pc;
                assert_eq!(
                    cpu,
                    lifted::cpu::from_interp(&oracle),
                    "{entry:#x}, {value:#x}"
                );
            }
        }
    }
    let mut frame = [0; 0x2000];
    mem.read_bytes(BASE, &mut frame, 1).unwrap();
    assert_eq!(frame.as_slice(), &ram.bytes[BASE as usize..]);
}

//! Each real callback and return selector, including edits by the leaf calls.
use super::*;

const RECORD: u32 = DATA + 0x2000;
const OBJECT: u32 = DATA + 0x4000;
const USER: u32 = DATA + 0x8000;

pub(super) fn cases(h: &mut Harness<'_>) {
    for (slot, pc) in [0x166d50, 0x166d62].into_iter().enumerate() {
        h.case(
            pc,
            slot as u32,
            |_, m| {
                word(m, STACK + 4, 3);
                word(m, STACK + 8, 4f32.to_bits());
                word(m, STACK + 12, RECORD);
            },
            |target, _, c, m| {
                assert_eq!(target, 0x166cd1);
                assert_eq!(c.eax, slot as u32);
                assert_eq!(m.read_u32(c.esp + 4), Some(3));
                assert_eq!(m.read_u32(c.esp + 8), Some(RECORD));
                8
            },
        );
    }
    for seed in 0..7 {
        h.case(
            0x166cd1,
            seed,
            |c, m| {
                c.eax = seed & 1;
                word(m, STACK + 4, 0);
                word(m, STACK + 8, RECORD);
                word(m, 0x4e9bc8, if seed == 0 { 0 } else { USER });
                half(m, RECORD, if seed == 1 { 2 } else { 1 });
                word(m, RECORD + 4, if seed == 2 { u32::MAX } else { 7 });
                word(m, RECORD + 12, 0);
                half(m, USER + 12 + c.eax * 0x1010 + 0x84, 77);
            },
            |target, _, c, m| match target {
                0x155760 => {
                    c.eax = u32::from(seed != 4);
                    if seed == 3 {
                        word(m, RECORD + 12, 8);
                    }
                    0
                }
                0x189060 => {
                    c.eax = 0x70651234;
                    12
                }
                _ => panic!("weapon animation event calls {target:#x}"),
            },
        );
    }

    for seed in 0..12 {
        h.case(
            0xbf600,
            seed,
            |_, m| {
                word(m, STACK + 4, 0xa1230002);
                word(m, STACK + 12, RECORD);
                word(m, 0x4e0300, DATA);
                word(m, DATA + 0x44, DATA + 0x1000);
                word(m, DATA + 0x1000 + 24 + 8, OBJECT);
                m.bytes[(DATA + 0x1000 + 24 + 3) as usize] = u8::from(seed == 0);
                m.bytes[(OBJECT + 0xaa) as usize] = if seed == 6 { 3 } else { 1 };
                half(
                    m,
                    RECORD,
                    match seed {
                        0 | 1 => 0,
                        2 | 3 => 2,
                        _ => 1,
                    },
                );
                word(
                    m,
                    RECORD + 4,
                    if matches!(seed, 2 | 4) { u32::MAX } else { 17 },
                );
                word(m, RECORD + 12, u32::from(seed == 8));
                word(
                    m,
                    RECORD + 16,
                    match seed {
                        5 => u32::MAX,
                        6 => 0x0600008a,
                        _ => 12345,
                    },
                );
                word(
                    m,
                    OBJECT + 0x13c,
                    if matches!(seed, 7 | 8) { 23 } else { u32::MAX },
                );
                word(m, 0x468788, DATA + 0x5000);
                word(m, 0x4687a8, DATA + 0x5100);
                for i in 0..3 {
                    word(m, DATA + 0x5000 + i * 4, 0x11110000 + i);
                    word(m, DATA + 0x5100 + i * 4, 0xaaaa0000 + i);
                }
            },
            |target, _, c, m| match target {
                0xbadc0 => {
                    c.eax = if seed == 5 { 0 } else { OBJECT };
                    4
                }
                0xe5040 => 4,
                0x176780 => 16,
                0xb8d30 => {
                    c.eax = u32::from(seed == 9);
                    word(m, RECORD + 4, 0xa1100001);
                    word(m, c.ebx, 19);
                    12
                }
                0x189060 => 12,
                _ => panic!("object animation event calls {target:#x}"),
            },
        );
    }
}

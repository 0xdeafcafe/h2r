//! Cache allocator and read submission boundaries, including retry exhaustion.
use super::*;

const CACHE: u32 = DATA + 0x1000;
const RECORD: u32 = DATA + 0x2000;
const PLACED: u32 = DATA + 0x3000;
const ARRAY: u32 = DATA + 0x4000;
const ENTRIES: u32 = DATA + 0x5000;

pub(super) fn cases(h: &mut Harness<'_>) {
    for seed in 0..5 {
        let mut attempts = 0;
        h.case(
            0x1234a0,
            seed,
            |_, m| {
                word(m, 0x4e3b54, CACHE);
                word(m, CACHE + 0x38, if seed == 3 { i32::MAX as u32 } else { 5 });
                word(m, STACK + 4, RECORD);
                word(m, STACK + 8, u32::from(seed != 1));
                word(m, RECORD + 4, 0x200);
            },
            |target, _, c, m| match target {
                0x13d370 => {
                    attempts += 1;
                    c.eax = if seed == 0 || (seed >= 3 && attempts == 2) {
                        17
                    } else {
                        u32::MAX
                    };
                    12
                }
                0x13d230 => {
                    word(m, CACHE + 0x38, 0x100);
                    0
                }
                _ => panic!("unexpected allocator callback {target:#x}"),
            },
        );
    }
    for seed in 0..2 {
        h.case(
            0x123550,
            seed,
            |c, m| {
                c.eax = seed;
                c.edi = RECORD;
                word(m, RECORD + 4, 0x200);
                word(m, 0x4e3b54, CACHE);
                word(m, 0x4e3b48, ARRAY);
                word(m, ARRAY + 0x44, PLACED);
            },
            |target, _, c, _| match target {
                0x13d370 => {
                    c.eax = if seed == 0 { u32::MAX } else { 0xa0000002 };
                    12
                }
                0x16b910 => {
                    c.eax = 0xb0000003;
                    0
                }
                _ => panic!("unexpected placement callback {target:#x}"),
            },
        );
        h.case(
            0x1235b0,
            seed,
            |c, m| {
                c.eax = PLACED;
                word(m, PLACED + 12, RECORD);
                word(m, RECORD + 4, 0x200 + seed);
                word(m, RECORD + 8, 0x1234567);
                word(m, RECORD + 12, 0x80000001);
                word(m, 0x4e3b54, CACHE);
                word(m, CACHE + 0x64, ARRAY);
                word(m, ARRAY + 0x44, ENTRIES);
                word(m, CACHE + 0x34, 9);
                word(m, CACHE + 0x38, 55);
                word(m, ENTRIES + 24 + 8, 7);
                word(m, STACK + 8, seed);
            },
            |target, _, c, _| match target {
                0x213760 => {
                    c.eax = 0xabcd;
                    24
                }
                0x1237a0 => 0,
                _ => panic!("unexpected read callback {target:#x}"),
            },
        );
    }
    for seed in 0..4 {
        h.case(
            0x123970,
            seed,
            |_, m| {
                word(m, 0x4e3b48, ARRAY);
                word(m, ARRAY + 0x38, if seed == 0 { 0 } else { 35 });
                word(m, ARRAY + 0x24, 16);
                word(m, ARRAY + 0x44, if seed == 3 { 0 } else { PLACED });
                word(m, ARRAY + 0x48, ARRAY + 0x80);
                word(m, ARRAY + 0x80, if seed == 2 { 0 } else { 5 });
                word(m, ARRAY + 0x84, 1);
                m.bytes[(PLACED + 4 + 32) as usize] = 1;
            },
            |_, _, _, _| unreachable!(),
        );
    }
}

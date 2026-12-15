use super::*;
use runtime::guest::Permissions;

const START: u32 = 0x0061_0000;
const SIZE: u32 = 0x18000;
const SP: u32 = START + 0x40;
const STOP: u32 = 0xf0f0_1000;
const INPUT: u32 = START + 0x1000;
const OUTPUT: u32 = START + 0x5000;
const TABLE: u32 = START + 0x9000;
const ORDER: u32 = START + 0xd000;
const SCRATCH: u32 = START + 0x10000;

fn memory() -> Guest {
    let mut mem = Guest::new();
    mem.map_zeroed(START, SIZE, Permissions::RW).unwrap();
    mem.map_zeroed(ROOTS_8 & !4095, 4096, Permissions::RW)
        .unwrap();
    mem
}

#[test]
fn all_four_overrides_register_together() {
    let mut dispatch = Dispatch::default();
    register(&mut dispatch).unwrap();
    for k in KERNELS {
        assert_eq!(dispatch.override_name(k.entry), Some(k.name));
    }
    let mut busy = Dispatch::default();
    busy.register_override(KERNELS[3].entry, "existing", |_, _, _| unreachable!());
    assert!(register(&mut busy).is_err());
    assert_eq!(busy.override_name(KERNELS[0].entry), None);
    assert_eq!(busy.override_name(KERNELS[3].entry), Some("existing"));
}

#[test]
fn an_impulse_reaches_every_bin() {
    for k in KERNELS {
        let mut mem = memory();
        let mut cpu = CpuAbi {
            esp: SP,
            ..CpuAbi::default()
        };
        let out = if k.gather { OUTPUT + 4 } else { INPUT };
        let args = if k.gather {
            [STOP, INPUT, out, 8, TABLE, ORDER, SCRATCH]
        } else {
            [STOP, INPUT, 8, TABLE, SCRATCH, 1, 0]
        };
        for (i, word) in args.into_iter().enumerate() {
            mem.set_u32(SP + 4 * i as u32, word).unwrap();
        }
        mem.set_u32(ORDER + 4, 2).unwrap();
        mem.set_f32(INPUT, 1.0).unwrap();
        let ret = k.run(&mut cpu, &mut mem).unwrap();
        assert_eq!(ret, TransferAbi::ret(STOP));
        assert_eq!(cpu.esp, SP + 4);
        for i in 0..8 {
            assert_eq!(mem.f32(out + 8 * i).unwrap(), 1.0, "{} bin {i}", k.name);
            assert_eq!(mem.f32(out + 8 * i + 4).unwrap(), 0.0);
        }
    }
}

#[test]
fn unmasked_invalid_operation_stops_the_transform() {
    let mut mem = memory();
    let mut m = 0x1f80 & !(simd::IE << simd::MASK_SHIFT);
    mem.set_f32(INPUT, f32::INFINITY).unwrap();
    mem.set_f32(INPUT + 16, f32::INFINITY).unwrap();
    let result = quartet(&mem, &mut m, 0, INPUT, [0, 8, 16, 24]);
    assert!(matches!(result, Err(Error::Simd)));
    assert_ne!(m & simd::IE, 0);
}

// Differential check against the four original entry points. Supply
// synthetic data and coefficients so that even lane and sign errors which
// cancel on real, symmetric voice frames can be seen.
#[test]
fn long_transforms_match_retail_registers_stack_and_work_buffers() {
    let Some(image) = lifted::image::Image::get() else {
        return;
    };
    let mut original = image.original();
    let mut ram = image.ram.clone();
    assert_eq!(ram.base, 0);
    ram.bytes.resize((START + SIZE) as usize, 0);
    let mut mem = memory();
    let roots = &ram.bytes[ROOTS_8 as usize..ROOTS_8 as usize + 64];
    mem.write_bytes(ROOTS_8, roots, 1).unwrap();
    let mut scratch = vec![0; SIZE as usize];
    let mut seed = 0x7cad_d01fu32;
    for k in KERNELS {
        for (n, offset, interleave, alias) in [
            (8, 0, 0, false),
            (8, 4, 1, true),
            (16, 0, 0, true),
            (16, 8, 0, false),
            (32, 4, 0, false),
            (64, 0, 1, false),
            (128, 8, 1, true),
            (256, 4, 0, true),
            (512, 0, 0, false),
            (1024, 8, 1, false),
        ] {
            let context = format!(
                "{} n={n} offset={offset} interleave={interleave} alias={alias}",
                k.name
            );
            scratch.fill(0xa5);
            mem.write_bytes(START, &scratch, 1).unwrap();
            let input = INPUT + if !k.gather || alias { offset } else { 0 };
            let out = if alias { input } else { OUTPUT + offset };
            let args = if k.gather {
                [STOP, input, out, n, TABLE, ORDER, SCRATCH]
            } else {
                [STOP, input, n, TABLE, SCRATCH, interleave, 0]
            };
            for (i, word) in args.into_iter().enumerate() {
                mem.set_u32(SP + 4 * i as u32, word).unwrap();
            }
            for i in 0..n / 4 {
                mem.set_u32(ORDER + 4 * i, 2 * ((i * 5) % (n / 4))).unwrap();
            }
            mem.set_u32(ORDER + n, if alias { u32::MAX } else { 0 })
                .unwrap();
            for base in [input, TABLE] {
                for i in 0..2 * n {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    let word = if n == 128 {
                        seed
                    } else {
                        ((seed as i32 as f32) / 2147483648.0).to_bits()
                    };
                    mem.set_u32(base + 4 * i, word).unwrap();
                }
            }
            mem.read_bytes(START, &mut scratch, 1).unwrap();
            assert!(ram.load(START, &scratch));
            let mut native = CpuAbi {
                esp: SP,
                eip: k.entry,
                ebx: 123,
                esi: 456,
                edi: 789,
                ebp: 1024,
                ecx: 0x3456_7890,
                edx: 0x5678_90ab,
                eflags: 0xad7,
                mxcsr: 0x1f80 | ((n.trailing_zeros() % 4) << 13),
                xmm: [[0x35; 16]; 8],
                ..CpuAbi::default()
            };
            let mut oracle = lifted::cpu::to_interp(&native);
            lifted::code::run_until(&mut original, &mut oracle, &mut ram, 200_000, |c| {
                c.eip == STOP
            })
            .unwrap_or_else(|e| panic!("{context}: {e:?}"));
            let ret = k.run(&mut native, &mut mem).unwrap();
            assert_eq!(ret, TransferAbi::ret(STOP), "{context}");
            native.eip = ret.target_pc;
            mem.read_bytes(START, &mut scratch, 1).unwrap();
            let expected = &ram.bytes[START as usize..];
            if let Some(i) = scratch.iter().zip(expected).position(|(a, b)| a != b) {
                panic!(
                    "{context}: first difference at {:#x}, native {:02x} retail {:02x}",
                    START + i as u32,
                    scratch[i],
                    expected[i]
                );
            }
            assert_eq!(native, lifted::cpu::from_interp(&oracle), "{context}");
        }
    }
}

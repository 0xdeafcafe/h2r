//! Compare the two tag walks inside 0x3c3c0 without running the device.
use super::*;
use ir::interp::Cpu;
use lifted::{code::step_original, image::Image};

const STACK: u32 = 0x0055_1000;
const INDEX: u32 = 0xbeef_0000 | SHADER_TAG;

fn start(eip: u32) -> Cpu {
    let mut cpu = Cpu {
        eip,
        ..Cpu::default()
    };
    cpu.gpr[0] = INDEX;
    cpu.gpr[4] = STACK;
    cpu
}

#[test]
fn shader_and_image_stamps_match_the_lifted_ocean() {
    let Some(image) = Image::get() else { return };
    let mut code = image.original();
    let mut ram = image.ram.clone();
    // Load only the fixture's tag table and records. Keep the executable's
    // particle objects and vtables so the two virtual calls run in full.
    let load = |ram: &mut ir::interp::FlatMemory, m: &FlatMemory| {
        assert!(ram.load(TAGS, &m.bytes[(TAGS - m.base) as usize..]));
    };
    for (group, flags) in [
        (u32::from_be_bytes(*b"shad"), 0),
        (GROUP_3TRP, 1 << PASS_BIT),
        (GROUP_MTRP, 1 << COPY_BIT),
    ] {
        let mut m = mem(flags);
        m.set_u32(TABLE + 16, group).unwrap();
        if group == GROUP_3TRP {
            m.set_u32(0x0050_6000 + 0x90, BLOCK).unwrap();
        } else if group == GROUP_MTRP {
            m.set_u32(0x0050_6000 + 0x1c, 0xabcd_0005).unwrap();
            m.set_u32(TABLE + 16 * 5 + 8, 0x0050_6d00).unwrap();
            m.set_u32(0x0050_6d00 + 0x24, BLOCK).unwrap();
        }
        load(&mut ram, &m);
        for object in [OBJECT_3TRP, OBJECT_MTRP] {
            assert!(ram.load(object + 4, &[0; 8]));
        }
        let mut cpu = start(0x3c439);
        for _ in 0..256 {
            if cpu.eip == 0x3c4ce {
                break;
            }
            step_original(&mut code, &mut cpu, &mut ram).unwrap();
        }
        assert_eq!((cpu.eip, cpu.gpr[4]), (0x3c4ce, STACK));
        let [flags, ecx, edx, _, _, _, esi, word] = cpu.gpr;
        assert_eq!(
            shader(&mut m, INDEX),
            Ok(Shader {
                index: INDEX,
                word,
                flags,
                esi,
                ecx,
                edx
            }),
            "{group:#x}"
        );
        for object in [OBJECT_3TRP, OBJECT_MTRP] {
            for at in [object + 4, object + 8] {
                assert_eq!(
                    m.u32(at).unwrap(),
                    ram.read_u32(at).unwrap(),
                    "{group:#x} at {at:#x}"
                );
            }
        }
    }

    // The last case crosses 255 iterations so EAX keeps a high byte.
    // Shrink both counts at the stamp to distinguish ECX from the number
    // of iterations and catch a walk which queues the images in advance.
    for count in [-2i32, 0, 1, 257] {
        let mut m = mem(0);
        m.set_u32(BLOCK + 4, count as u32).unwrap();
        let shrink = count == 257;
        if shrink {
            let entries = 0x0052_0000;
            m.set_u32(BLOCK + 8, entries).unwrap();
            m.write(entries, &[0xff; 257 * 12]).unwrap();
            m.set_u32(entries + 255 * 12, 4).unwrap();
        }
        load(&mut ram, &m);
        let mut expected = Vec::new();
        let mut cpu = start(0x3c5a9);
        for _ in 0..5000 {
            match cpu.eip {
                0x3c637 => break, // after mov al, 1
                0x3bcb0 => {
                    expected.push(cpu.gpr[0]);
                    if shrink {
                        assert!(ram.load(BITMAP + 0x44, &1u32.to_le_bytes()));
                        assert!(ram.load(BLOCK + 4, &1u32.to_le_bytes()));
                    }
                    cpu.eip = ram.read_u32(cpu.gpr[4]).unwrap();
                    cpu.gpr[4] += 4;
                }
                _ => {
                    step_original(&mut code, &mut cpu, &mut ram).unwrap();
                }
            }
        }
        assert_eq!(cpu.eip, 0x3c637);
        let mut seen = Vec::new();
        let end = stamp_images(&mut m, INDEX, |mem, image| {
            seen.push(image);
            if shrink {
                mem.set_u32(BITMAP + 0x44, 1).unwrap();
                mem.set_u32(BLOCK + 4, 1).unwrap();
            }
            Ok(true)
        })
        .unwrap();
        assert_eq!(seen, expected, "bitmap count {count}");
        assert_eq!(
            end,
            Ended {
                eax: cpu.gpr[0],
                ecx: cpu.gpr[1]
            },
            "bitmap count {count}"
        );
    }
}

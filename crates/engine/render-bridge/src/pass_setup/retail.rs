//! Both lookups are leaf calls. Run their complete bodies over the same
//! synthetic tag table as the port, including reads outside the fixture.
use super::{program_function, tests::bitmap_element};
use guest_layout::memory::{FlatMemory, GuestMemory};
use ir::interp::{Cpu, Exit};
use lifted::{
    code::{StepError, segment},
    image::Image,
};

const TABLE: u32 = 0x0050_0000;
const ROOT: u32 = 0x0060_0000;
const STACK: u32 = 0x0060_1000;
const RETURN: u32 = 0xdead_beef;

fn fixture() -> FlatMemory {
    let mut m = FlatMemory::new(0x0046_0000, 0x001b_0000);
    m.set_u32(STACK, RETURN).unwrap();
    m.set_u32(0x004e_3b44, TABLE).unwrap();
    m.set_u32(TABLE + 16 * 0x8001 + 8, ROOT).unwrap();
    m.set_u32(TABLE + 16 * 2 + 8, 0xdead_0000).unwrap();
    m
}

fn lookup(
    image: &Image,
    m: &FlatMemory,
    eip: u32,
) -> impl FnMut(u32, u32) -> Result<u32, &'static str> {
    let mut code = image.original();
    let mut ram = ir::interp::FlatMemory {
        base: m.base,
        bytes: m.bytes.clone(),
    };
    move |eax, ecx| {
        let mut cpu = Cpu {
            eip,
            ..Cpu::default()
        };
        cpu.gpr[0] = eax;
        cpu.gpr[1] = ecx;
        cpu.gpr[2] = 0; // No program size output.
        cpu.gpr[4] = STACK;
        match segment(&mut code, &mut cpu, &mut ram, 32) {
            Err(StepError::Exit(Exit::Memory { fault, .. })) if !fault.write => Err("unread"),
            result => {
                assert_eq!(result.unwrap(), runtime::TransferAbi::ret(RETURN));
                assert_eq!(cpu.gpr[4], STACK + 4);
                Ok(cpu.gpr[0])
            }
        }
    }
}

#[test]
#[ignore = "reads the owner's base XBE (H2_XBE)"]
fn bitmap_element_matches_retail() {
    let image = Image::require();
    let mut m = fixture();
    m.set_u32(ROOT + 0x44, 3).unwrap();
    m.set_u32(ROOT + 0x48, 0xffff_ff80).unwrap(); // Image 2 wraps.
    m.set_u32(TABLE + 16 * 3 + 8, ROOT + 0x100).unwrap();
    m.set_i32(ROOT + 0x144, -1).unwrap();
    m.set_u32(ROOT + 0x148, 0x1234).unwrap();
    m.set_u32(TABLE + 16 * 0xffff + 8, ROOT).unwrap();
    let mut retail = lookup(image, &m, 0x0013_7550);
    for (tag, element) in [
        (0xbeef_8001, 0i16),
        (0xbeef_8001, 2),
        (0xbeef_8001, 3),
        (u32::MAX, 1), // Still a slot for this lookup.
        (1, 0),        // Null root.
        (2, -1),       // Reject CX before touching the unreadable root.
        (2, 0),
        (3, 0), // Signed count.
    ] {
        let ecx = 0xcafe_0000 | u32::from(element as u16);
        assert_eq!(
            bitmap_element(&m, tag, element),
            retail(tag, ecx),
            "tag {tag:#x}, element {element}"
        );
    }
}

#[test]
#[ignore = "reads the owner's base XBE (H2_XBE)"]
fn program_function_matches_retail() {
    let image = Image::require();
    let mut m = fixture();
    let functions = ROOT + 0x100;
    m.set_u32(TABLE + 16 * 0xffff + 8, ROOT).unwrap();
    m.set_u32(ROOT + 8, functions).unwrap();
    for kind in [0, 3] {
        m.set_u32(functions + 28 * kind + 0x10, 0xab00 + kind)
            .unwrap();
        m.set_u32(0x0046_70ec + 20 * kind, 0xcd00 + kind).unwrap();
    }
    let mut retail = lookup(image, &m, 0x0001_c2e0);
    for program in [0xbeef_8001, 0x1234_ffff, u32::MAX, 2] {
        // The high bit wraps away in both strides.
        for kind in [0, 3, 0x8000_0003] {
            assert_eq!(
                program_function(&m, program, kind),
                retail(kind, program),
                "program {program:#x}, kind {kind:#x}"
            );
        }
    }
}

use super::{SPLIT_LAYOUT, VIEW_COUNT, draw};
use guest_layout::memory::{FlatMemory, GuestMemory};
use ir::interp::{Cpu, FlatMemory as RetailMemory};
use lifted::code::{Assembled, segment};
use lifted::image::Image;
use runtime::{TransferAbi, abi::RETURN};

const ENTRY: u32 = 0x0013_e635;
const BODY_LEN: usize = 206;
const RECTANGLE_FILL: u32 = 0x0013_c050;
const EXIT: u32 = 0xffff_fff0;
const STACK: u32 = 0x004b_a200;

type Draw = ([i16; 4], u32);

fn retail_draws(
    code: &mut Assembled,
    mut ram: RetailMemory,
    after_first: Option<(i32, i32)>,
) -> (Vec<Draw>, [i32; 2]) {
    let mut cpu = Cpu {
        eip: ENTRY,
        ..Cpu::default()
    };
    cpu.gpr[4] = STACK;
    assert!(ram.load(STACK, &EXIT.to_le_bytes()));

    let mut draws = Vec::new();
    for _ in 0..3 {
        let transfer = segment(code, &mut cpu, &mut ram, 128).unwrap();
        if transfer.kind == RETURN {
            assert_eq!(transfer, TransferAbi::ret(EXIT));
            assert_eq!(cpu.gpr[4], STACK + 4);
            let final_inputs =
                [VIEW_COUNT, SPLIT_LAYOUT].map(|at| ram.read_u32(at).unwrap() as i32);
            return (draws, final_inputs);
        }

        // The original divider body runs up to the shared rectangle
        // renderer. Record its full typed input at each draw boundary.
        assert_eq!(
            transfer,
            TransferAbi::call(RECTANGLE_FILL, transfer.resume_pc)
        );
        let bounds = cpu.gpr[1];
        let first = ram.read_u32(bounds).unwrap();
        let second = ram.read_u32(bounds + 4).unwrap();
        draws.push((
            [
                first as i16,
                (first >> 16) as i16,
                second as i16,
                (second >> 16) as i16,
            ],
            cpu.gpr[0],
        ));
        if draws.len() == 1
            && let Some((count, layout)) = after_first
        {
            assert!(ram.load(VIEW_COUNT, &count.to_le_bytes()));
            assert!(ram.load(SPLIT_LAYOUT, &layout.to_le_bytes()));
        }
        let return_address = ram.read_u32(cpu.gpr[4]).unwrap();
        assert_eq!(return_address, transfer.resume_pc);
        cpu.eip = return_address;
        cpu.gpr[4] += 4;
    }
    panic!("retail split dividers did not return after at most two draws");
}

#[test]
#[ignore = "reads the owner's base XBE (H2_XBE)"]
fn split_divider_draws_match_the_original_image() {
    let image = Image::require();
    let mut code = Assembled::new(ENTRY, image.xbe.bytes_at(ENTRY, BODY_LEN).unwrap());
    for layout in [i32::MIN, 0, 1, 2] {
        for count in [-1, 0, 1, 2, 3, 4, i32::MAX] {
            for after_first in [
                None,
                Some((1, i32::from(layout != 1))),
                Some((3, 1)),
                Some((4, 0)),
            ] {
                let mut native = FlatMemory::new(SPLIT_LAYOUT, (STACK + 4 - SPLIT_LAYOUT) as usize);
                native.set_i32(VIEW_COUNT, count).unwrap();
                native.set_i32(SPLIT_LAYOUT, layout).unwrap();
                let retail = RetailMemory {
                    base: native.base,
                    bytes: native.bytes.clone(),
                };
                let expected = retail_draws(&mut code, retail, after_first);

                let mut actual = Vec::new();
                draw(&mut native, |mem, bounds, colour| {
                    actual.push((bounds, colour));
                    if actual.len() == 1
                        && let Some((count, layout)) = after_first
                    {
                        mem.set_i32(VIEW_COUNT, count).unwrap();
                        mem.set_i32(SPLIT_LAYOUT, layout).unwrap();
                    }
                })
                .unwrap();
                let final_inputs = [VIEW_COUNT, SPLIT_LAYOUT].map(|at| native.i32(at).unwrap());
                assert_eq!(
                    (actual, final_inputs),
                    expected,
                    "count {count}, layout {layout}, after first {after_first:?}"
                );
            }
        }
    }
}

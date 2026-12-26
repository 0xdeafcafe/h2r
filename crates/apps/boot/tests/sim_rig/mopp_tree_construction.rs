//! Both registered tree constructors retain the same kind of MOPP program.

use lifted::{code::run_until, cpu, image::Image, memory::assert_memory};
use runtime::{
    CpuAbi, Dispatch, Event, ExecCtx, Guest, Runner, Runtime, TransferAbi,
    guest::Permissions, runner::HARNESS_EXIT,
};

const HEAP: u32 = 0x60_0000;
const HEAP_BYTES: u32 = 0x2000;
const FS_LINK: u32 = HEAP + 0x100;
const TREE: u32 = HEAP + 0x200;
const COLLECTION: u32 = HEAP + 0x300;
const PROGRAM: u32 = HEAP + 0x400;
const RECORD: u32 = HEAP + 0x500;
const SP: u32 = HEAP + 0x1800;
const RETAIN_RETURN_SLOT: u32 = SP - 0x18;

#[test]
#[ignore = "disc tier: needs the retail default.xbe"]
fn mopp_tree_constructors_match_the_original() {
    let image = Image::get_with(|xbe| recomp::discover_original(xbe).unwrap())
        .expect("set H2_XBE to the private base image");
    let family = physics_bridge::FAMILIES
        .iter()
        .find(|f| f.feature == "host:havok_shape_queries")
        .unwrap();
    let mut original = image.original();

    for (entry, original_retain_return, stack_arg, next_arg) in [
        (0x2d_f760, 0x2d_f7af, COLLECTION, PROGRAM),
        (0x2d_f7d0, 0x2d_f82b, RECORD, 0),
    ] {
        let mut dispatch = Dispatch::default();
        family
            .install(&mut dispatch, |at, len| image.xbe.bytes_at(at, len).ok(), std::iter::once(entry))
            .unwrap();
        let mut guest = Guest::new();
        guest.map_zeroed(HEAP, HEAP_BYTES, Permissions::RW).unwrap();
        guest
            .map_zeroed(0x1_0000, 0x40_0000, Permissions::RX)
            .unwrap();
        let runtime = Runtime::new(guest, dispatch);
        let mut ctx = ExecCtx::new(runtime.clone(), 1);
        let mut ram = image.fixture_ram(HEAP..HEAP + HEAP_BYTES);

        for (case, references) in [0u32, 1, 9, 0x7fff_ffff, u32::MAX].into_iter().enumerate() {
            let canary = 0x51u8 + case as u8;
            let mut initial = vec![canary; HEAP_BYTES as usize];
            for (addr, value) in [
                (SP, HARNESS_EXIT),
                (SP + 4, stack_arg),
                (SP + 8, next_arg),
                (FS_LINK, 0x1234_5678),
                (COLLECTION + 4, (case as u32) << 16 | 0x1234),
                (PROGRAM + 0x24, references),
                (RECORD, 0x5280_21c0),
                (RECORD + 4, COLLECTION),
                (RECORD + 8, PROGRAM),
            ] {
                let offset = (addr - HEAP) as usize;
                initial[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
            }
            assert!(ram.load(HEAP, &initial));
            runtime.memory().write_bytes(HEAP, &initial, 1).unwrap();

            let mut native = CpuAbi {
                eip: entry,
                esp: SP,
                ecx: TREE,
                esi: 0x65fe_7acb,
                edx: 0xc07d_48bf,
                fs_base: FS_LINK,
                eflags: 0x8d7,
                ..CpuAbi::default()
            };
            let mut oracle = cpu::to_interp(&native);
            run_until(&mut original, &mut oracle, &mut ram, 256, |cpu| {
                cpu.eip == HARNESS_EXIT
            })
            .unwrap();

            let result = Runner { max_transfers: 8 }.run_from(
                &mut native,
                &mut ctx,
                TransferAbi::jump(entry),
            );
            let label = format!("{entry:#x}, MOPP reference count {references:#x}");
            assert!(matches!(ctx.event(result.event_id), Some(Event::HarnessExit)), "{label}");
            assert_eq!(native, cpu::from_interp(&oracle), "{label}");

            // The one retired CALL store was in the constructor's dead
            // stack frame. Assert both values, then compare every other byte.
            assert_eq!(ram.read_u32(RETAIN_RETURN_SLOT), Some(original_retain_return), "{label}");
            assert_eq!(
                runtime.memory().u32(RETAIN_RETURN_SLOT).unwrap(),
                u32::from_le_bytes([canary; 4]),
                "{label}"
            );
            let expected = &ram.bytes[HEAP as usize..(HEAP + HEAP_BYTES) as usize];
            let slot = (RETAIN_RETURN_SLOT - HEAP) as usize;
            let mem = runtime.memory();
            assert_memory(&mem, HEAP, &expected[..slot], &label);
            assert_memory(&mem, RETAIN_RETURN_SLOT + 4, &expected[slot + 4..], &label);
        }
    }
}

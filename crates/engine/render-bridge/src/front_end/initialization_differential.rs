use guest_layout::game_state;
use guest_layout::global::{
    GAME_STATE_ALLOCATOR, GAME_STATE_BASE, GAME_STATE_CRC, GAME_STATE_USED,
};
use guest_layout::memory::{FlatMemory, GuestMemory, MemFault};
use ir::interp::{Cpu, FlatMemory as OracleMemory};
use lifted::code::{Code, run_until};
use lifted::image::Image;

use super::{object_render_cache, shader_externals, transparent_planes};

const STACK_PAGE: u32 = 0x0063_f000;
const STACK: u32 = STACK_PAGE + 0x800;
const RETURN: u32 = 0xffff_fffc;

fn compare(
    entry: u32,
    seed: impl FnOnce(&mut FlatMemory),
    initialize: fn(&mut dyn GuestMemory) -> Result<(), MemFault>,
) {
    let image = Image::require();
    let mut oracle = image.fixture_ram(0x0060_0000..STACK_PAGE + 0x1000);
    let mut native = FlatMemory {
        base: oracle.base,
        bytes: oracle.bytes.clone(),
    };
    native.set_u32(STACK, RETURN).unwrap();
    seed(&mut native);
    oracle.bytes.copy_from_slice(&native.bytes);

    let mut original = image.original();
    original.prime(entry);
    let mut cpu = Cpu {
        eip: entry,
        ..Cpu::default()
    };
    cpu.gpr[4] = STACK;
    run_until(&mut original, &mut cpu, &mut oracle, 32_768, |cpu| {
        cpu.eip == RETURN
    })
    .unwrap();
    assert_eq!(cpu.gpr[4], STACK + 4);
    initialize(&mut native).unwrap();

    // A native call has no x86 frame. Compare all other bytes, including
    // untouched neighbors, allocator metadata and unused table entries.
    let OracleMemory { bytes, .. } = oracle;
    let end = STACK_PAGE as usize;
    if native.bytes[..end] != bytes[..end] {
        let at = native.bytes[..end]
            .iter()
            .zip(&bytes[..end])
            .position(|(native, original)| native != original)
            .unwrap();
        assert_eq!(
            native.bytes[at], bytes[at],
            "{entry:#010x}, memory {at:#010x}"
        );
    }
}

#[test]
#[ignore = "needs H2_XBE"]
fn shader_external_masks_match_original() {
    compare(
        0x0001_67a0,
        |mem| mem.fill(0x0048_5054, 29 * 4, 0xa5).unwrap(),
        shader_externals::initialize,
    );
}

#[test]
#[ignore = "needs H2_XBE"]
fn transparent_plane_table_matches_original() {
    const BSP: u32 = 0x0060_0000;
    const PLANES: u32 = 0x0060_0400;
    const TABLE: u32 = 0x0060_1000;
    const FREE: u32 = 0x0060_2000;
    const EXISTING: u32 = 0x0060_2400;
    const ENTRY_BYTES: u32 = 0x20;

    for (has_table, count, slots, payload) in [
        (false, 3, 3, 16),
        (true, -1, 3, 16),
        (true, 0, 3, 16),
        (true, 3, 0, 16),
        (true, 3, 1, 16),
        (true, 3, 3, 16),
        (true, 3, 3, 7),
    ] {
        compare(
            0x0001_e1c0,
            |mem| {
                mem.set_u32(0x004e_0348, if has_table { BSP } else { u32::MAX })
                    .unwrap();
                mem.set_u32(0x0051_f400, if has_table { TABLE } else { 0 })
                    .unwrap();
                mem.set_i32(BSP + 0x158, count).unwrap();
                mem.set_u32(BSP + 0x15c, PLANES).unwrap();
                mem.set_u32(TABLE + 0x20, 7).unwrap();
                mem.set_u32(TABLE + 0x28, payload).unwrap();
                mem.set_u32(TABLE + 0x2c, 0x0001_e8c0).unwrap();
                mem.set_u32(TABLE + 0x38, if slots > 0 { FREE } else { 0 })
                    .unwrap();
                for bucket in 0..7 {
                    mem.set_u32(TABLE + 0x3c + bucket * 4, EXISTING).unwrap();
                }
                for index in 0..slots {
                    let entry = FREE + index * ENTRY_BYTES;
                    mem.fill(entry, ENTRY_BYTES, 0x57).unwrap();
                    let next = if index + 1 == slots {
                        0
                    } else {
                        entry + ENTRY_BYTES
                    };
                    mem.set_u32(entry + 8, next).unwrap();
                }
                for (index, key) in [0x80ff_1280, 0x80ff_1280, 0x227e_317f]
                    .into_iter()
                    .enumerate()
                {
                    let plane = PLANES + index as u32 * 0x14;
                    mem.set_u32(plane, key).unwrap();
                    for byte in 0..16 {
                        mem.set_u8(plane + 4 + byte, (17 * index as u32 + byte) as u8)
                            .unwrap();
                    }
                }
            },
            transparent_planes::rebuild,
        );
    }
}

#[test]
#[ignore = "needs H2_XBE"]
fn object_render_cache_allocation_matches_original() {
    const ALLOCATOR: u32 = 0x0060_0100;
    const ARENA: u32 = 0x0061_0000;

    for (base, used, ready) in [(ARENA, 0x18, false), (ARENA, 0x18, true), (0, 0, false)] {
        compare(
            0x0003_d270,
            |mem| {
                mem.set_u32(GAME_STATE_ALLOCATOR.base, ALLOCATOR).unwrap();
                mem.set_u32(ALLOCATOR, 0x0045_3498).unwrap();
                mem.set_u32(GAME_STATE_BASE.base, base).unwrap();
                mem.set_u32(GAME_STATE_USED.base, used).unwrap();
                mem.set_u32(GAME_STATE_CRC.base, 0x5ca7_9e03).unwrap();
                mem.set_u8(game_state::CRC_TABLE_READY, 0).unwrap();
                if ready {
                    game_state::ensure_crc_table(mem).unwrap();
                }
                mem.set_u32(0x0050_9434, u32::MAX).unwrap();
                mem.set_u32(0x004c_1bd0, 23).unwrap();
                mem.fill(ARENA, 0x11000, 0xac).unwrap();
            },
            object_render_cache::initialize,
        );
    }
}

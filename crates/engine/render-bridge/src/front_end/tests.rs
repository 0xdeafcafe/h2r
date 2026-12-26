use super::*;
use guest_layout::memory::FlatMemory;

fn mem() -> FlatMemory {
    FlatMemory::new(0, 0x0060_0000)
}

#[test]
fn colour_unpack_writes_alpha_first() {
    let mut m = mem();
    m.set_f32(0x0045_dbb4, 0.5).unwrap();
    colour_unpack(&mut m, 0x1000, 0x0408_1020).unwrap();
    assert_eq!(m.f32(0x1000).unwrap(), 2.0);
    assert_eq!(m.f32(0x1004).unwrap(), 4.0);
    assert_eq!(m.f32(0x1008).unwrap(), 8.0);
    assert_eq!(m.f32(0x100c).unwrap(), 16.0);
}

#[test]
fn the_none_format_has_no_bits() {
    assert_eq!(format_bits(&mem(), 0xffff).unwrap(), 0);
}

#[test]
fn sphere_contains_is_inclusive() {
    let mut m = mem();
    m.set_f32(0x10c, 3.0).unwrap();
    m.set_f32(0x114, 4.0).unwrap();
    assert!(sphere_contains(&m, 0x100, 0x10c, 5.0).unwrap());
    assert!(!sphere_contains(&m, 0x100, 0x10c, 4.9).unwrap());
}

#[test]
fn freeing_a_flare_clears_its_bit_and_words() {
    let mut m = mem();
    m.set_u32(FLARE_BITMAPS, 0xffff_ffff).unwrap();
    m.set_u32(FLARE_ENTRIES, 0x10).unwrap();
    flare_free(&mut m, 0).unwrap();
    assert_eq!(m.u32(FLARE_BITMAPS).unwrap(), 0xffff_fffe);
    assert_eq!(m.u32(FLARE_ENTRIES).unwrap(), 0);
    assert_eq!(m.u32(FLARE_ENTRIES + 4).unwrap(), 0xff80);
}

/// The chain's entries are listed once, and none is a function Rust calls
/// into: a declared-replaced body that a Rust call reached would stop.
#[test]
fn the_scene_chain_is_declared_once_and_called_by_no_rust() {
    let mut seen = std::collections::BTreeSet::new();
    let calls: Vec<u32> = crate::GUEST_CALL_LISTS.iter().flat_map(|(_, list)| list.iter().copied()).collect();
    for &(addr, name) in SCENE_CHAIN {
        assert!(seen.insert(addr), "{name} is listed twice");
        assert!(!calls.contains(&addr), "{name} is a declared guest call");
    }
}

/// The residual D3D sites of a view all lie inside the declared chain's
/// functions: the five base target selections and the clear in
/// `render_scene_passes`, the alternate view's three sites in its body.
#[test]
fn every_residual_view_site_lies_in_a_declared_function() {
    let scene = 0x0002_bcd0..0x0002_c336;
    for site in [0x0002_bde2, 0x0002_be83, 0x0002_bf0e, 0x0002_bf7f, 0x0002_bfe3, 0x0002_be01] {
        assert!(scene.contains(&site), "{site:#x}");
    }
    let alternate = 0x0002_c790..0x0002_c8a0;
    for site in [0x0002_c863, 0x0002_c884, 0x0002_c889] {
        assert!(alternate.contains(&site), "{site:#x}");
    }
    for entry in [0x0002_bcd0, 0x0002_c790] {
        assert!(SCENE_CHAIN.iter().any(|&(addr, _)| addr == entry), "{entry:#x}");
    }
}

/// The object render cache's start-up takes its `0x18`-byte record from the
/// bottom of the game state in Rust: the block's cursor moves, the size word
/// is stored in the body's frame, the checksum register folds the size, and
/// the record's address is kept at `[0x50942c]`, with no checksum guest call.
#[test]
fn the_object_cache_record_is_taken_from_the_game_state_without_a_checksum_call() {
    use guest_layout::entry::Regs;
    use guest_layout::global::{GAME_STATE_BASE, GAME_STATE_CRC, GAME_STATE_USED};
    use guest_layout::testing::FakeGuest;

    const STACK: u32 = 0x0030_0800;
    const BLOCK: u32 = 0x0100_0000;
    const USED: u32 = 0x40;
    const ARRAY_BYTES: u32 = 0x1006c;
    const ALLOCATOR: u32 = 0x0050_0000;
    const VTABLE: u32 = 0x0045_3498;
    const CRC: u32 = 0x1234_5678;
    let mut g = FakeGuest::new();
    // The image's globals (the checksum's table among them) and a stack.
    g.map(0x0040_0000, 0x0020_0000).map(0x0030_0000, 0x1000).map(BLOCK, 0x11000);
    g.set_u32(GAME_STATE_BASE.base, BLOCK).unwrap();
    g.set_u32(GAME_STATE_USED.base, USED).unwrap();
    g.set_u32(GAME_STATE_CRC.base, CRC).unwrap();
    g.set_u32(guest_layout::global::GAME_STATE_ALLOCATOR.base, ALLOCATOR).unwrap();
    g.set_u32(ALLOCATOR, VTABLE).unwrap();
    g.set_u32(VTABLE, game_state::ALLOCATE_ENTRY).unwrap();
    let f = |cx: Cx| -> EntryFuture { object_cache_init(cx) };
    let run = entry::testing::run(&f, g, Regs { esp: STACK, ..Default::default() }, |_, _| Regs::default());
    assert_eq!(run.result, Ok(Ret::new(0, 0)));
    let targets: Vec<u32> = run.calls.iter().map(|c| c.target).collect();
    assert_eq!(targets, [DEVICE_BUFFERS_CREATE]);
    let g = run.guest;
    assert_eq!(g.u32(OBJECT_CACHE).unwrap(), BLOCK + USED);
    assert_eq!(g.u32(0x0050_942c).unwrap(), BLOCK + USED + ARRAY_BYTES);
    assert_eq!(g.u32(GAME_STATE_USED.base).unwrap(), USED + ARRAY_BYTES + 0x18);
    assert_eq!(g.u32(STACK - 4).unwrap(), 0x18, "the size word the checksum reads");
    // Both allocations fold their sizes into the register.
    let mut crc = CRC;
    for b in [ARRAY_BYTES, 0x18].into_iter().flat_map(u32::to_le_bytes) {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    assert_eq!(g.u32(GAME_STATE_CRC.base).unwrap(), crc);
}

/// The decal pool's data array comes from `game_state::allocate` when the
/// game's allocator is the game-state one, and from the allocator's own
/// function when it is another; `POOL_CREATE` follows either with the block.
#[test]
fn the_decal_pool_array_is_allocated_in_rust_only_for_the_game_state_allocator() {
    use guest_layout::entry::Regs;
    use guest_layout::global::{GAME_STATE_ALLOCATOR, GAME_STATE_BASE, GAME_STATE_CRC, GAME_STATE_USED};
    use guest_layout::testing::FakeGuest;

    const STACK: u32 = 0x0030_0800;
    const BLOCK: u32 = 0x0100_0000;
    const USED: u32 = 0x40;
    const POOL: u32 = 0x0060_0000;
    const ALLOCATOR: u32 = 0x0050_0000;
    const VTABLE: u32 = 0x0045_3498;
    const OTHER_ALLOCATE: u32 = 0x0012_4750;
    const OTHER_BLOCK: u32 = 0x0070_0000;

    let run_with = |slot0: u32| {
        let mut g = FakeGuest::new();
        g.map(0x0040_0000, 0x0020_0000).map(0x0030_0000, 0x1000).map(POOL, 0x1000);
        g.set_u32(GAME_STATE_BASE.base, BLOCK).unwrap();
        g.set_u32(GAME_STATE_USED.base, USED).unwrap();
        g.set_u32(GAME_STATE_CRC.base, 0x1234_5678).unwrap();
        g.set_u32(GAME_STATE_ALLOCATOR.base, ALLOCATOR).unwrap();
        g.set_u32(ALLOCATOR, VTABLE).unwrap();
        g.set_u32(VTABLE, slot0).unwrap();
        let f = |cx: Cx| -> EntryFuture { decal_pool_make(cx) };
        entry::testing::run(&f, g, Regs { esp: STACK, ..Default::default() }, |c, _| match c.target {
            VIRTUAL_ALLOC => Regs { eax: POOL, ..Default::default() },
            OTHER_ALLOCATE => Regs { eax: OTHER_BLOCK, ..Default::default() },
            _ => Regs::default(),
        })
    };

    // The game-state allocator: no call for the array, the cursor moved by its bytes.
    let run = run_with(game_state::ALLOCATE_ENTRY);
    assert_eq!(run.result, Ok(Ret::new(0, 0)));
    let targets: Vec<u32> = run.calls.iter().map(|c| c.target).collect();
    assert_eq!(targets, [VIRTUAL_ALLOC, POOL_CREATE]);
    assert_eq!(run.calls[1].args[0], BLOCK + USED, "POOL_CREATE gets the block");
    assert_eq!(run.calls[1].args[8], ALLOCATOR);
    assert_eq!(run.guest.u32(DECAL_GEOMETRY).unwrap(), BLOCK + USED);
    assert_eq!(run.guest.u32(GAME_STATE_USED.base).unwrap(), USED + DECAL_POOL_BYTES);

    // Another allocator keeps its own call, with the size and the allocator as `ecx`.
    let run = run_with(OTHER_ALLOCATE);
    let targets: Vec<u32> = run.calls.iter().map(|c| c.target).collect();
    assert_eq!(targets, [VIRTUAL_ALLOC, OTHER_ALLOCATE, POOL_CREATE]);
    assert_eq!((run.calls[1].ecx, run.calls[1].args.clone()), (Some(ALLOCATOR), vec![DECAL_POOL_BYTES]));
    assert_eq!(run.calls[2].args[0], OTHER_BLOCK);
    assert_eq!(run.guest.u32(DECAL_GEOMETRY).unwrap(), OTHER_BLOCK);
    assert_eq!(run.guest.u32(GAME_STATE_USED.base).unwrap(), USED, "the bottom cursor is the other allocator's");
}

use super::*;
use guest_layout::datum::{self, layout};
use guest_layout::testing::FakeGuest;

const STACK: u32 = 0x00d0_0000;
const ACTOR_ARRAY: u32 = 0x0060_0000;

/// A guest with the block's cursors (`used` bytes taken), a stack and the record.
fn guest(used: u32) -> FakeGuest {
    set_record(TEST_RECORD);
    let mut g = FakeGuest::new();
    g.put_u32(BLOCK_USED, used).put_u32(BLOCK_TOP, 0).map(STACK, 0x100).map(TEST_RECORD, RECORD_BYTES);
    g
}

/// The allocator's entry as `pool`'s maker reaches it: the bytes `[esp+4]` holds after the hook,
/// and the answer.
fn allocate(pools: &Pools, g: &mut FakeGuest, pool: &Pool) -> (u32, Answer) {
    g.put_u32(STACK, pool.allocated_from).put_u32(STACK + 4, pool.retail_bytes());
    let answer = pools.on_allocate(g, STACK).unwrap();
    (g.u32(STACK + 4).unwrap(), answer)
}

/// `0x16b5f0`'s entry as `pool`'s maker reaches it: the count `ebx` holds after the hook.
fn make(pools: &Pools, g: &mut FakeGuest, pool: &Pool) -> u32 {
    g.put_u32(STACK, pool.made_from);
    match pools.on_make(g, STACK, pool.retail, 0).unwrap() {
        Answer::Set(_, count) => count,
        Answer::Outside(..) => panic!("{}: outside", pool.name),
        Answer::Pass => pool.retail,
        Answer::Refused(r) => panic!("{r}"),
    }
}

#[test]
fn the_table_is_retails_immediates() {
    let sizes = [0x8886c, 0x6d0, 0xc46c, 0xf0cc, 0x726c, 0xc760, 0x163c, 0x690, 0xf00, 0x440c, 0x2174, 0x5c8, 0x53c, 0x1e0];
    for (pool, size) in POOLS.iter().zip(sizes) {
        assert_eq!(pool.retail, pool.field.of(&Limits::RETAIL), "{}", pool.name);
        assert_eq!(pool.retail_bytes(), size, "{}", pool.name);
    }
    assert_eq!(POOLS[SQUADS].retail as usize, squads::RETAIL_SQUADS);
    assert_eq!(POOLS[SQUADS].global, squads::SQUAD_ARRAY);
    assert_eq!(POOLS[GROUPS].global, squads::GROUP_ARRAY);
    assert_eq!(POOLS[GROUPS].retail_bytes(), squads::GROUP_BYTES);
    assert_eq!(POOLS[ACTORS].global, guest_layout::global::ACTORS.base);
}

#[test]
fn retail_installs_no_hook_and_keeps_every_size() {
    for limits in [Limits::RETAIL, Limits::GAME] {
        for room in [0, WIDE_ROOM, u32::MAX] {
            let pools = Pools::new(&limits, Reservation::NONE, room);
            assert!(pools.is_retail());
            assert!(pools.refused().is_empty());
            let mut g = guest(0x1000);
            for pool in &POOLS {
                assert_eq!(allocate(&pools, &mut g, pool), (pool.retail_bytes(), Answer::Pass), "{}", pool.name);
                assert_eq!(make(&pools, &mut g, pool), pool.retail, "{}", pool.name);
            }
        }
    }
}

#[test]
fn wide_sizes_match_the_table() {
    let pools = Pools::new(&Limits::WIDE, Reservation::NONE, u32::MAX);
    assert!(!pools.is_retail());
    assert!(pools.refused().is_empty());
    let mut g = guest(0x1000);
    for (i, pool) in POOLS.iter().enumerate() {
        let count = pool.field.of(&Limits::WIDE);
        let size = bytes(count as usize, pool.element as usize);
        let (asked, answer) = allocate(&pools, &mut g, pool);
        assert_eq!(asked, size, "{}", pool.name);
        if count == pool.retail {
            assert_eq!(answer, Answer::Pass, "{}", pool.name);
        } else {
            assert_eq!(answer, Answer::Set(i, size), "{}", pool.name);
        }
        assert_eq!(make(&pools, &mut g, pool), count, "{}", pool.name);
    }
    assert_eq!(POOLS[ACTORS].field.of(&Limits::WIDE), 512);
    assert_eq!(pools.rows()[ACTORS].count, 512);
    assert_eq!(squads_made(&g).unwrap(), (670, 670), "the record holds what was made");
    assert_eq!(group_tail_made(&g).unwrap(), 0);
}

#[test]
fn the_unmeasured_room_puts_every_wide_row_outside() {
    let pools = Pools::new(&Limits::WIDE, Reservation::NONE, WIDE_ROOM);
    assert!(pools.refused().is_empty());
    let outside: Vec<_> = POOLS.iter().zip(pools.rows()).filter(|(_, r)| r.place == Place::Outside).map(|(p, _)| p.name).collect();
    assert_eq!(outside, ["actors", "props", "prop refs", "tracks", "squads", "command scripts"], "WIDE_ROOM is 0 until a measuring run sets it");
    assert!(pools.rows().iter().all(|r| r.place != Place::Block));
}

#[test]
fn the_room_is_spent_in_table_order() {
    let actors = bytes(512, 0x888) - bytes(256, 0x888);
    let pools = Pools::new(&Limits::WIDE, Reservation::NONE, actors);
    assert_eq!((pools.rows()[ACTORS].count, pools.rows()[ACTORS].place), (512, Place::Block));
    assert!(pools.refused().is_empty());
    let outside = pools.rows().iter().filter(|r| r.place == Place::Outside).count();
    assert_eq!(outside, 5, "the rest go outside");
}

#[test]
fn a_full_block_refuses_the_row_and_leaves_retails_call() {
    let pools = Pools::new(&Limits::WIDE, Reservation::NONE, u32::MAX);
    let actors = &POOLS[ACTORS];
    let mut g = guest(BLOCK_SIZE - actors.retail_bytes());
    let (asked, answer) = allocate(&pools, &mut g, actors);
    assert_eq!(asked, actors.retail_bytes());
    assert!(matches!(answer, Answer::Refused(Refusal { pool: "actors", .. })), "{answer:?}");
    assert_eq!(make(&pools, &mut g, actors), 256);
}

#[test]
fn a_maker_that_is_not_retails_is_refused() {
    let pools = Pools::new(&Limits::WIDE, Reservation::NONE, u32::MAX);
    let props = &POOLS[2];
    let mut g = guest(0x1000);
    g.put_u32(STACK, props.allocated_from).put_u32(STACK + 4, 0x1234);
    assert!(matches!(pools.on_allocate(&mut g, STACK).unwrap(), Answer::Refused(_)));
    assert_eq!(g.u32(STACK + 4).unwrap(), 0x1234);
    assert_eq!(make(&pools, &mut g, props), 256);
}

#[test]
fn a_reservation_widens_the_squads_and_the_group_tail_only() {
    let reservation = Reservation { squad_rows: 386, group_tail_per_actor: squads::ACTOR_STATE_SIZE };
    let pools = Pools::new(&Limits::RETAIL, reservation, 0);
    assert!(!pools.is_retail());
    assert!(pools.refused().is_empty(), "a reservation is not counted against the room");
    let mut g = guest(0x1000);
    g.put_u32(guest_layout::global::ACTORS.base, ACTOR_ARRAY)
        .put_u32(ACTOR_ARRAY + layout::SIGNATURE, datum::SIGNATURE)
        .put_u32(ACTOR_ARRAY + layout::MAXIMUM_COUNT, 256);
    for (i, pool) in POOLS.iter().enumerate() {
        let (asked, _) = allocate(&pools, &mut g, pool);
        let want = match i {
            SQUADS => squads::SQUAD_BYTES,
            GROUPS => squads::group_allocation_bytes(256),
            _ => pool.retail_bytes(),
        };
        assert_eq!(asked, want, "{}", pool.name);
        assert_eq!(make(&pools, &mut g, pool), pool.retail, "{}: the header keeps retail's count", pool.name);
    }
    assert_eq!(group_tail_made(&g).unwrap(), squads::ACTOR_STATE_SIZE);
    assert_eq!(squads_made(&g).unwrap(), (335, 386));
}

#[test]
fn a_reservation_under_wide_takes_the_larger_rows() {
    let reservation = Reservation { squad_rows: 386, group_tail_per_actor: squads::ACTOR_STATE_SIZE };
    let pools = Pools::new(&Limits::WIDE, reservation, u32::MAX);
    let squads = pools.rows()[SQUADS];
    assert_eq!((squads.count, squads.rows), (670, 670));
    let groups = pools.rows()[GROUPS];
    assert_eq!((groups.count, groups.tail_per_actor), (100, squads::ACTOR_STATE_SIZE));
    let mut g = guest(0x1000);
    g.put_u32(guest_layout::global::ACTORS.base, ACTOR_ARRAY)
        .put_u32(ACTOR_ARRAY + layout::SIGNATURE, datum::SIGNATURE)
        .put_u32(ACTOR_ARRAY + layout::MAXIMUM_COUNT, 512);
    assert_eq!(allocate(&pools, &mut g, &POOLS[GROUPS]).0, squads::group_allocation_bytes(512));
}

#[test]
fn a_group_tail_without_an_actor_array_is_refused() {
    let reservation = Reservation { squad_rows: 0, group_tail_per_actor: squads::ACTOR_STATE_SIZE };
    let pools = Pools::new(&Limits::RETAIL, reservation, 0);
    let mut g = guest(0x1000);
    g.put_u32(guest_layout::global::ACTORS.base, 0);
    let (asked, answer) = allocate(&pools, &mut g, &POOLS[GROUPS]);
    assert_eq!(asked, POOLS[GROUPS].retail_bytes());
    assert!(matches!(answer, Answer::Refused(Refusal { pool: "squad groups", .. })), "{answer:?}");
}

#[test]
fn a_count_under_retails_is_refused() {
    let (rows, refused) = plan(&Limits { actors: 128, ..Limits::RETAIL }, Reservation::NONE, u32::MAX);
    assert_eq!(rows[ACTORS].place, Place::Retail);
    assert_eq!(refused.len(), 1);
}

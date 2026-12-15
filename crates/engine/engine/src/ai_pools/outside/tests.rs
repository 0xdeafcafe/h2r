use super::super::{ACTORS, Answer, BLOCK_TOP, BLOCK_USED, POOLS, Place, Pools, RECORD_BYTES, Reservation, TEST_RECORD, set_record};
use super::*;
use guest_layout::DatumHandle;
use guest_layout::datum::{DatumArray, layout};
use guest_layout::testing::FakeGuest;
use sim_ai::limits::Limits;

const STACK: u32 = 0x00d0_0000;
/// Where the feature's memory starts in these tests (the hooks arena's start).
const ARENA: u32 = 0xa0c8_1000;
/// Where the block's retail allocations go in these tests.
const BLOCK: u32 = 0x0080_0000;
/// The arrays' name string: the init copies its first bytes into each header.
const NAME: u32 = 0x00d1_0000;

/// A WIDE plan with no room in the block, settled from a bump allocator over the arena.
fn wide() -> Pools {
    let mut pools = Pools::new(&Limits::WIDE, Reservation::NONE, 0);
    let mut next = ARENA;
    pools.settle(|len| {
        let at = next;
        next += len.next_multiple_of(0x10);
        Some(at)
    });
    pools
}

/// The guest after every maker ran through the hooks: each array made, at the address its
/// maker stored in its global.
fn made(pools: &Pools) -> FakeGuest {
    set_record(TEST_RECORD);
    let mut g = FakeGuest::new();
    g.put_u32(BLOCK_USED, 0x1000).put_u32(BLOCK_TOP, 0).map(STACK, 0x100).map(TEST_RECORD, RECORD_BYTES);
    g.put(NAME, b"ai\0");
    for &(at, len) in &pools.outside_spans() {
        g.map(at, len);
    }
    let mut cursor = BLOCK;
    for pool in &POOLS {
        // 0x124700: the maker's push, then what the allocator hands back.
        g.put_u32(STACK, pool.allocated_from).put_u32(STACK + 4, pool.retail_bytes());
        pools.on_allocate(&mut g, STACK).unwrap();
        let size = g.u32(STACK + 4).unwrap();
        let block = cursor;
        g.map(block, size);
        cursor += size.next_multiple_of(4);
        // 0x16b5f0: esi holds the allocation, the buffer argument is it.
        g.put_u32(STACK, pool.made_from).put_u32(STACK + 4, block);
        let (buffer, count) = match pools.on_make(&mut g, STACK, pool.retail, block).unwrap() {
            Answer::Outside(_, at, count) => {
                assert_eq!(g.u32(STACK + 4).unwrap(), at, "{}: the buffer argument", pool.name);
                (at, count)
            }
            Answer::Set(_, count) => (block, count),
            Answer::Pass => (block, pool.retail),
            Answer::Refused(r) => panic!("{r}"),
        };
        DatumArray::at(buffer).initialize_contiguous(&mut g, NAME, count as i32, pool.element as i32, 0, 0).unwrap();
        g.put_u32(pool.global, buffer);
    }
    g.put_u16(CHECKPOINT_SLOT, u16::MAX);
    g
}

/// Makes slot `index` of the actor array live with `salt`, and writes `word` into it.
fn spawn(g: &mut FakeGuest, index: u32, salt: u16, word: u32) -> DatumHandle {
    let actors = g.u32(POOLS[ACTORS].global).unwrap();
    let data = g.u32(actors + layout::DATA).unwrap();
    let row = data + index * POOLS[ACTORS].element;
    g.put_u16(row, salt).put_u32(row + 0x10, word);
    let high = g.u32(actors + layout::HIGH_WATER).unwrap();
    g.put_u32(actors + layout::HIGH_WATER, high.max(index + 1));
    DatumHandle::new(salt, index)
}

fn word(g: &FakeGuest, handle: DatumHandle) -> Option<u32> {
    let actors = DatumArray::at(g.u32(POOLS[ACTORS].global).unwrap());
    actors.try_get(g, handle).unwrap().map(|row| g.u32(row + 0x10).unwrap())
}

/// What the guest's own save does to the slot index.
fn guest_saved(g: &mut FakeGuest) {
    let last = g.u16(CHECKPOINT_SLOT).unwrap();
    g.put_u16(CHECKPOINT_SLOT, next_slot(last));
}

#[test]
fn every_wide_row_past_the_room_lives_outside() {
    let pools = wide();
    assert!(pools.refused().is_empty());
    let outside: Vec<_> = POOLS.iter().zip(pools.rows()).filter(|(_, r)| r.place == Place::Outside).map(|(p, _)| p.name).collect();
    assert_eq!(outside, ["actors", "props", "prop refs", "tracks", "squads", "command scripts"]);
    let g = made(&pools);
    let actors = g.u32(POOLS[ACTORS].global).unwrap();
    assert_eq!(actors, ARENA, "the actor array is outside the block");
    assert_eq!(g.u32(actors + layout::MAXIMUM_COUNT).unwrap(), 512);
    // The block's allocations are retail's, so its layout and size CRC are.
    assert_eq!(g.u32(POOLS[1].global).unwrap(), BLOCK + POOLS[0].retail_bytes().next_multiple_of(4));
}

#[test]
fn a_revert_after_death_keeps_every_actor_handle_valid() {
    let pools = wide();
    let mut carry = Carry::new(pools.outside_spans());
    let mut g = made(&pools);
    // Past retail's 256: a handle only the wide array holds.
    let early = spawn(&mut g, 3, 0x8003, 11);
    let wide_one = spawn(&mut g, 400, 0x8190, 22);
    assert_eq!(carry.on_save(&g), Ok(0));
    guest_saved(&mut g);

    // The player dies; the actors move on, one is killed and its slot reused.
    spawn(&mut g, 3, 0, 0);
    let reused = spawn(&mut g, 400, 0x8191, 99);
    assert_eq!(word(&g, early), None);
    assert_eq!(word(&g, wide_one), None);
    assert_eq!(word(&g, reused), Some(99));

    // The revert copies slot 0 back into the block, then runs the state callbacks.
    assert_eq!(carry.on_revert(&mut g), Ok(0));
    assert_eq!(word(&g, early), Some(11));
    assert_eq!(word(&g, wide_one), Some(22));
    assert_eq!(word(&g, reused), None);

    // A second save goes to slot 1; a revert to the older slot 0 still holds.
    spawn(&mut g, 401, 0x8192, 33);
    assert_eq!(carry.on_save(&g), Ok(1));
    guest_saved(&mut g);
    g.put_u16(CHECKPOINT_SLOT, 0);
    carry.on_revert(&mut g).unwrap();
    assert_eq!(word(&g, DatumHandle::new(0x8192, 401)), None);
    assert_eq!(word(&g, wide_one), Some(22));

    // A machine snapshot carries the copies.
    let mut loaded = Carry::new(pools.outside_spans());
    loaded.load_section(&carry.save_section()).unwrap();
    assert_eq!(loaded, carry);
    g.put_u16(CHECKPOINT_SLOT, 1);
    loaded.on_revert(&mut g).unwrap();
    assert_eq!(word(&g, DatumHandle::new(0x8192, 401)), Some(33));
}

#[test]
fn a_full_restore_drops_the_copies() {
    let pools = wide();
    let mut carry = Carry::new(pools.outside_spans());
    let mut g = made(&pools);
    carry.on_save(&g).unwrap();
    guest_saved(&mut g);
    assert_eq!(carry.on_full_restore(), 1);
    assert!(carry.on_revert(&mut g).is_err(), "no copy belongs to the restored world");
    assert!(Carry::new(pools.outside_spans()).on_revert(&mut g).is_err(), "nothing saved yet");
}

#[test]
fn a_join_copy_carries_the_outside_arrays_to_the_same_plan() {
    let pools = wide();
    let spans = pools.outside_spans();
    let mut host = made(&pools);
    let handle = spawn(&mut host, 300, 0x812c, 44);
    let copy = join_copy(&host, &spans).unwrap();

    let mut client = made(&pools);
    assert_eq!(word(&client, handle), None);
    join_restore(&mut client, &spans, &copy).unwrap();
    assert_eq!(word(&client, handle), Some(44));
    assert_eq!(capture(&client, &spans).unwrap(), capture(&host, &spans).unwrap());

    // Another plan's arrays are refused, and nothing is written.
    let mut other = made(&pools);
    let before = capture(&other, &spans).unwrap();
    let fewer = &spans[..spans.len() - 1];
    assert!(join_restore(&mut other, fewer, &copy).is_err());
    assert!(join_restore(&mut other, &spans, &copy[..copy.len() - 1]).is_err());
    assert!(join_restore(&mut other, &spans, b"nope").is_err());
    assert_eq!(capture(&other, &spans).unwrap(), before);
}

#[test]
fn no_room_outside_leaves_the_row_at_its_base() {
    let mut pools = Pools::new(&Limits::WIDE, Reservation::NONE, 0);
    pools.settle(|_| None);
    assert!(pools.is_retail());
    assert_eq!(pools.refused().len(), 6);
    assert!(pools.outside_spans().is_empty());

    let reservation = Reservation { squad_rows: 386, group_tail_per_actor: 0x1c };
    let mut pools = Pools::new(&Limits::WIDE, reservation, 0);
    pools.settle(|_| None);
    let squads = pools.rows()[super::super::SQUADS];
    assert_eq!((squads.count, squads.rows, squads.place), (335, 386, Place::Block), "the reservation still holds");
}

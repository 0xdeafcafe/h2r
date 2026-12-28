use guest_layout::datum::DatumArray;
use guest_layout::testing::FakeGuest;

use super::*;

const BLOCK: u32 = 0x0100_0000;
const BLOCK_LEN: u32 = 0x4_0000;
const NAME: u32 = 0x0200_0000;
const SIZE: u32 = 0x40;
const COUNT: u32 = 512;
const LEN: u32 = 0x4c + COUNT * SIZE + COUNT / 8;

/// Two larger pools with their unused places in a block.
fn game() -> (FakeGuest, [Entry; 2]) {
    let mut m = FakeGuest::new();
    m.map(BLOCK, BLOCK_LEN).map(NAME, 0x20).map(REGION.start, 0x4_0000);
    m.put(NAME, b"actor\0");
    let entry = |pool, at, idle| Entry { pool, at, len: LEN, idle, idle_len: 0x4000 };
    let list = [entry(Pool::Actors, CHARACTERS_AT, BLOCK + 0x1000), entry(Pool::Lights, CHARACTERS_AT + 0x1_0000, BLOCK + 0x8000)];
    clear(&mut m).unwrap();
    for e in list {
        let a = DatumArray::at(e.at);
        a.initialize_contiguous(&mut m, NAME, COUNT as i32, SIZE as i32, 0, 0).unwrap();
        a.make_valid(&mut m).unwrap();
        note(&mut m, e).unwrap();
    }
    (m, list)
}
/// Somewhere mapped in the region: the tests need no more of it.
const CHARACTERS_AT: u32 = REGION.start + 0x1000;

fn fill(m: &mut FakeGuest, e: &Entry, n: u32) -> Vec<u32> {
    let a = DatumArray::at(e.at);
    (0..n)
        .map(|i| {
            let h = a.new_datum(m).unwrap().unwrap();
            let at = a.try_get(m, h).unwrap().unwrap();
            m.put_u32(at + 8, 0x1234_0000 + i);
            h.raw()
        })
        .collect()
}

fn block(m: &FakeGuest) -> Vec<u8> {
    m.bytes(BLOCK, BLOCK_LEN as usize).unwrap()
}

/// All the pools hold.
fn state(m: &FakeGuest) -> Vec<u8> {
    let mut out = Vec::new();
    for e in entries(m) {
        put_pool(m, &e, &mut out).unwrap();
    }
    out
}

fn seen(m: &FakeGuest, drawn: bool) -> Vec<u8> {
    let mut b = block(m);
    as_seen(m, BLOCK, &mut b, drawn);
    b
}

#[test]
fn more_than_the_original_held_travels_in_the_block_and_comes_back() {
    let (mut m, list) = game();
    let made = fill(&mut m, &list[0], 400);
    fill(&mut m, &list[1], 3);
    let a = DatumArray::at(list[0].at);
    a.delete(&mut m, guest_layout::handle::DatumHandle::from_raw(made[300]).unwrap()).unwrap();
    let before = state(&m);
    let whole = m.bytes(list[0].at, LEN as usize).unwrap();

    assert!(matches!(pack(&mut m).unwrap(), Packed::In { bytes, room: 0x8000 } if bytes < 0x4000));
    let saved = block(&m);

    // The game goes on: more characters, some gone.
    fill(&mut m, &list[0], 60);
    a.delete(&mut m, guest_layout::handle::DatumHandle::from_raw(made[7]).unwrap()).unwrap();
    pack(&mut m).unwrap();
    m.put(BLOCK, &saved);
    unpack(&mut m).unwrap();

    let after = state(&m);
    assert_eq!(before, after);
    // Every live element, the header and the bitmap are as they were; a
    // slot in use since is free again.
    let back = m.bytes(list[0].at, LEN as usize).unwrap();
    let bits = (0x4c + COUNT * SIZE) as usize;
    assert_eq!(whole[..0x4c], back[..0x4c]);
    assert_eq!(whole[bits..], back[bits..]);
    assert_eq!(back[0x4c + 420 * SIZE as usize], 0);
    // The next one made gets the handle it would have got.
    assert_eq!(a.new_datum(&mut m).unwrap().unwrap().raw() & 0xffff, 300);
}

#[test]
fn a_copy_of_the_block_carries_them_without_touching_the_game() {
    let (mut m, list) = game();
    fill(&mut m, &list[0], 300);
    let before = block(&m);
    let mut copy = before.clone();
    pack_copy(&m, BLOCK, &mut copy).unwrap();
    assert_eq!(block(&m), before);
    assert_ne!(copy, before);
    check(&m, BLOCK, &copy).unwrap();
    DatumArray::at(list[0].at).delete_all(&mut m).unwrap();
    m.put(BLOCK, &copy);
    unpack(&mut m).unwrap();
    assert_eq!(DatumArray::at(list[0].at).header_field(&m, layout::ACTIVE_COUNT).unwrap(), 300);
}

#[test]
fn a_block_of_another_make_is_refused_in_words_and_nothing_changes() {
    let (mut m, list) = game();
    fill(&mut m, &list[0], 300);
    let before = state(&m);
    let unchanged = |m: &FakeGuest| {
        let now = state(m);
        assert_eq!(before, now);
    };

    // The original's own block: nothing of ours in it.
    assert!(unpack(&mut m).unwrap_err().contains("H2_POOLS=original"));
    unchanged(&m);
    assert!(check(&m, BLOCK, &block(&m)).unwrap_err().contains("H2_POOLS=original"));
    // Another build's sizes.
    pack(&mut m).unwrap();
    m.put_u32(list[0].idle + 4, crate::fingerprint() ^ 1);
    assert!(unpack(&mut m).unwrap_err().contains("other sizes"));
    unchanged(&m);
    // A byte lost on the way.
    pack(&mut m).unwrap();
    let at = list[0].idle + IMAGE_HEAD as u32 + 9;
    let b = m.u8(at).unwrap();
    m.put_u8(at, b ^ 0x40);
    assert!(unpack(&mut m).unwrap_err().contains("damaged"));
    unchanged(&m);
}

#[test]
fn pools_too_full_for_the_block_come_back_in_this_process_only() {
    let (mut m, mut list) = game();
    for e in &mut list {
        e.idle_len = 0x40;
        note(&mut m, *e).unwrap();
    }
    fill(&mut m, &list[0], 500);
    let before = state(&m);
    assert!(matches!(pack(&mut m).unwrap(), Packed::KeptHere { room: 0x80, .. }));
    fill(&mut m, &list[0], 5);
    unpack(&mut m).unwrap();
    let after = state(&m);
    assert_eq!(before, after);

    // A copy that may outlive the process is refused instead.
    assert!(pack_copy(&m, BLOCK, &mut block(&m)).unwrap_err().contains("too full"));

    let kept = save_kept();
    load_kept(&[]).unwrap();
    assert!(unpack(&mut m).unwrap_err().contains("has ended"));
    load_kept(&kept).unwrap();
    unpack(&mut m).unwrap();
}

#[test]
fn a_hash_sees_the_game_and_not_what_a_save_left_in_the_block() {
    let (mut m, list) = game();
    let made = fill(&mut m, &list[0], 300);
    fill(&mut m, &list[1], 3);
    let before = seen(&m, true);
    let at = (list[0].idle - BLOCK) as usize;
    assert_eq!(&before[at..at + 5], b"actor", "the array is under its name");
    pack(&mut m).unwrap();
    assert_eq!(seen(&m, true), before);
    // A character past the original's count, and a light.
    let a = DatumArray::at(list[0].at);
    let last = a.try_get(&m, guest_layout::handle::DatumHandle::from_raw(made[299]).unwrap()).unwrap().unwrap();
    m.put_u32(last + 8, 1);
    assert_ne!(seen(&m, false), before);
    let simulation = seen(&m, false);
    let light = m.u32(list[1].at + layout::DATA).unwrap();
    m.put_u32(light + 8, 1);
    assert_eq!(seen(&m, false), simulation, "a light is only drawn");
}

#[test]
fn salts_start_again_from_the_name() {
    let (mut m, list) = game();
    fill(&mut m, &list[0], 9);
    assert_eq!(seed_salts(&mut m).unwrap(), 2);
    assert_eq!(m.u16(list[0].at + layout::NEXT_SALT).unwrap(), 0x8000 | u16::from_le_bytes(*b"ac"));
}

#[test]
fn room_runs_out_in_words_not_over_the_end() {
    let mut take = room(0x1000..0x1040);
    assert_eq!(take(0x11), Some(0x1000));
    assert_eq!(take(0x20), Some(0x1020));
    assert_eq!(take(1), None);
}

fn block_of(m: &FakeGuest) -> Vec<u8> {
    m.bytes(BLOCK, 0x1000).unwrap()
}

#[test]
fn a_game_with_no_larger_pool_does_nothing() {
    let mut m = FakeGuest::new();
    m.map(BLOCK, 0x1000);
    assert_eq!(pack(&mut m).unwrap(), Packed::Nothing);
    unpack(&mut m).unwrap();
    let mut copy = block_of(&m);
    as_seen(&m, BLOCK, &mut copy, true);
    assert_eq!(copy, block_of(&m));
}

#[test]
fn a_pool_made_again_keeps_one_entry() {
    let (mut m, list) = game();
    note(&mut m, Entry { idle: BLOCK, ..list[0] }).unwrap();
    assert_eq!(entries(&m), [Entry { idle: BLOCK, ..list[0] }, list[1]]);
}

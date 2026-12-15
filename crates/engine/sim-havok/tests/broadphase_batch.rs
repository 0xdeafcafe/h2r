//! The batch update's kernel (`sim_havok::broadphase::capture`) and its
//! pair-list and marker-array helpers over a flat test memory.

use sim_havok::broadphase::{append_pair, capture, marker_add, marker_remove, Decline, Memory};
use sim_havok::mem::{Journal, Words};

/// Bytes from `BASE`, little-endian; reads outside it fail.
struct Flat {
    bytes: Vec<u8>,
}

const BASE: u32 = 0x0010_0000;

impl Flat {
    fn new(len: usize) -> Self {
        Self { bytes: vec![0; len] }
    }

    fn set(&mut self, at: u32, value: u32) {
        let i = (at - BASE) as usize;
        self.bytes[i..i + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn set16(&mut self, at: u32, value: u16) {
        let i = (at - BASE) as usize;
        self.bytes[i..i + 2].copy_from_slice(&value.to_le_bytes());
    }
}

impl Words for Flat {
    fn get(&self, addr: u32) -> Option<u32> {
        let i = addr.checked_sub(BASE)? as usize;
        Some(u32::from_le_bytes(self.bytes.get(i..i + 4)?.try_into().ok()?))
    }
}

impl Memory for Flat {
    fn vector(&self, at: u32) -> Option<[u8; 16]> {
        let i = at.checked_sub(BASE)? as usize;
        self.bytes.get(i..i + 16)?.try_into().ok()
    }

    fn read_bytes(&self, at: u32, out: &mut [u8]) -> Option<()> {
        let i = at.checked_sub(BASE)? as usize;
        out.copy_from_slice(self.bytes.get(i..i + out.len())?);
        Some(())
    }
}

const ARRAY: u32 = BASE + 0x100;
const DATA: u32 = BASE + 0x200;

/// A marker array of data 7, 9, 11 (count 3, capacity 4).
fn markers() -> Flat {
    let mut m = Flat::new(0x1000);
    for (i, v) in [7u16, 9, 11].into_iter().enumerate() {
        m.set16(DATA + 2 * i as u32, v);
    }
    m.set(ARRAY, DATA);
    m.set(ARRAY + 4, 3);
    m.set(ARRAY + 8, 4);
    m
}

/// A phantom marker array's append and swap-remove, in place: the node id
/// lands at the end of the list and the count follows.
#[test]
fn marker_appends_and_swap_removes_are_journaled_in_place() {
    let m = markers();
    let mut j = Journal::new(&m);
    marker_add(&mut j, ARRAY, 13).unwrap();
    assert_eq!((j.load(ARRAY + 4, 4), j.load(DATA + 6, 2)), (Some(4), Some(13)));
    marker_remove(&mut j, ARRAY, 7).unwrap();
    assert_eq!((j.load(ARRAY + 4, 4), j.load(DATA, 2), j.load(DATA + 6, 2)), (Some(3), Some(13), Some(13)));
    // A node that is not listed drops the count and writes the last word
    // over the word before the data.
    marker_remove(&mut j, ARRAY, 99).unwrap();
    assert_eq!((j.load(ARRAY + 4, 4), j.load(DATA - 2, 2)), (Some(2), j.load(DATA + 4, 2)));
    // An empty list underflows to -1 and writes its own word back.
    let mut j = Journal::new(&m);
    j.store(ARRAY + 4, 4, 0).unwrap();
    marker_remove(&mut j, ARRAY, 5).unwrap();
    assert_eq!(j.load(ARRAY + 4, 4), Some(u32::MAX));
}

#[test]
fn a_pair_append_raises_the_count_and_stores_both_handles_at_the_old_end() {
    let mut m = Flat::new(0x1000);
    m.set(ARRAY, DATA);
    m.set(ARRAY + 8, 4);
    let mut j = Journal::new(&m);
    append_pair(&mut j, ARRAY, [8, 16]).unwrap();
    append_pair(&mut j, ARRAY, [24, 32]).unwrap();
    assert_eq!(j.load(ARRAY + 4, 4), Some(2));
    let words: Vec<_> = (0..4).map(|i| j.load(DATA + 4 * i, 4)).collect();
    assert_eq!(words, [Some(8), Some(16), Some(24), Some(32)]);
}

/// A pair list at capacity grows through the allocator, which this memory
/// does not model: the append declines by reason.
#[test]
fn a_full_pair_list_declines_as_grow_without_the_allocator() {
    let mut m = Flat::new(0x1000);
    m.set(ARRAY, DATA);
    let mut j = Journal::new(&m);
    assert_eq!(append_pair(&mut j, ARRAY, [8, 16]).err(), Some(Decline::Grow));
}

#[test]
fn an_empty_batch_answers_the_frame_alone_and_an_unreadable_frame_declines() {
    let stack = BASE + 0x400;
    let mut m = Flat::new(0x1000);
    m.set(stack + 4, BASE + 0x500);
    let batch = capture(&m, stack, BASE, 0x1f80).unwrap();
    assert_eq!((batch.esp, batch.end, batch.update.is_none()), (stack + 24, BASE + 0x500, true));
    assert_eq!(capture(&m, 0x10, BASE, 0x1f80).err(), Some(Decline::Memory));
}

#[test]
fn decline_names_follow_all_order() {
    let names: Vec<_> = Decline::ALL.iter().map(|d| d.name()).collect();
    assert_eq!(names, ["memory", "float", "sweep", "grow", "alias", "apply"]);
    for (i, d) in Decline::ALL.into_iter().enumerate() {
        assert_eq!(d as usize, i);
    }
}

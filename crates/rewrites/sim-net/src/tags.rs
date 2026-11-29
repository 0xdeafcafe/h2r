//! The five writers `0x984d0` picks by a candidate's tag (jump table
//! `0x98608`): what each puts on the wire for one entity, and what the
//! client records once it is in. Each opens a marked span, writes a 3-bit
//! tag (the writer's own number), the entity ids and, for three of them,
//! a body from the entity manager; then it checks that the packet still
//! has `reserve` bits free, and keeps the span or takes it all back.
//!
//! ```text
//!  tag  retail    name                 on the wire                                manager slot  records afterwards
//!   1   0x98620   create                id, creation body                          +0x00         created, then updated if the body wrote a mask
//!   2   0x986d0   delete                id                                         -             deleted
//!   3   0x98750   create_with_parents   n-2 (2 bits), n ids, a creation body each  +0x00         per id: created, then updated if mask
//!   4   0x988f0   delete_with_parents   n-2 (2 bits), n ids                        -             per id: deleted
//!   5   0x989f0   update                id, update body                            +0x14         updated (mask as written, even 0)
//! ```
//!
//! An id is 14 bits in retail: the row index (10 bits) and the salt (4 bits,
//! `id >> 28`), `0xb5650`. In memory the index is the low 28 bits
//! ([`INDEX_MASK`]); the wire holds as many of them as the table has rows
//! need ([`IdWire`], from [`NetLimits::entities`]): 10 for retail's 1,024, so
//! the retail profile's wire is retail's. A codec that writes an id with the
//! retail width ([`write_entity_id`]) panics by name for a row past 1,023.
//! The parent chain of tags 3 and 4 starts
//! at the row's own id and follows the parent id kept in the entity table
//! (`table + 0x48 + index * 8`, -1 at the end); the count field holds 2 to
//! 5. Retail asserts outside it (`0xb66f0`) and writes the field masked;
//! here it is a panic by name.
//!
//! A body is the entity manager's slot (`[[client + 0x14]]`, vtable +0x0
//! creation, +0x14 update), called with the id, the row's dirty mask
//! (`row + 0x28`), the fill's context word (what the view's source object
//! returns at `0x97ad4`), the stream, the reserve and a place for the mask
//! it wrote. The type's encode slot (the type table at `0x4797b0`, slot
//! 14) is behind it.
//!
//! The client's bookkeeping after a write is not done here; each writer
//! returns what retail's helpers do, as [`Effect`]s in order:
//!
//! | Effect | Retail | What it does there |
//! |---|---|---|
//! | [`Effect::Created`] | `0x98ac0` | pushes a kind-1 record on `client + 0x1c`, sets bit 0 of the row's flag byte (`row + 0x34`), moves the row to state 2 (`0x99690`) |
//! | [`Effect::Deleted`] | `0x98b60` | pushes a kind-2 record, moves the row to state 4 |
//! | [`Effect::Updated`] | `0x98bf0` | pushes an in-flight record of the mask, clears it from the row's dirty mask, stamps the row |
//!
//! Tag 2 as deletion is judged (**S**): its body is the id alone and its
//! effect moves the row to state 4; the receiver (`0x8a460`) is not read.

use crate::candidate::Tag;
use crate::limits::NetLimits;
use crate::stream::Stream;
use crate::wire::index_bits;

/// An entity id with no entity.
pub const NO_ENTITY: u32 = 0xffff_ffff;

/// The row index of an id: its low 28 bits (the salt is the top 4).
pub const INDEX_MASK: u32 = 0x0fff_ffff;

/// The row an id names.
pub fn slot_of(id: u32) -> usize {
    (id & INDEX_MASK) as usize
}

/// How many bits of the row index an id takes on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdWire {
    pub index_bits: u32,
}

impl IdWire {
    /// Retail's: 10 bits of row, 4 of salt.
    pub const RETAIL: IdWire = IdWire { index_bits: 10 };

    /// Wide enough for every row of a table of `limits`.
    pub fn of(limits: &NetLimits) -> IdWire {
        IdWire { index_bits: index_bits(limits.entities) }
    }

    /// Bits of one id: the index and the 4-bit salt.
    pub const fn bits(self) -> u32 {
        self.index_bits + 4
    }
}

/// What the client does after a writer kept its span.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// `0x98ac0`.
    Created { id: u32 },
    /// `0x98b60`.
    Deleted { id: u32 },
    /// `0x98bf0`: the mask the body wrote.
    Updated { id: u32, mask: u32 },
}

/// What the writers read: the client's rows, the entity table's parent
/// links and the entity manager's two body slots.
pub trait Entities {
    /// `client + 0x24 + slot * 20`: the id of the row in `slot`.
    fn row_id(&self, slot: usize) -> u32;
    /// `client + 0x28 + index * 20`: the row's dirty mask, by row index.
    fn dirty(&self, index: usize) -> u32;
    /// `table + 0x48 + (id & 0x3ff) * 8`: the parent's id, or [`NO_ENTITY`].
    fn parent(&self, id: u32) -> u32;
    /// The width ids take on this table's wire.
    fn wire(&self) -> IdWire {
        IdWire::RETAIL
    }
    /// Manager slot +0x0. Writes the creation body and the mask it wrote;
    /// false if it cannot.
    fn create_body(&mut self, id: u32, dirty: u32, context: u32, w: &mut Stream, reserve: i32, written: &mut u32) -> bool;
    /// Manager slot +0x14, the same for an update.
    fn update_body(&mut self, id: u32, dirty: u32, context: u32, w: &mut Stream, reserve: i32, written: &mut u32) -> bool;
}

/// `0xb5650`: the index in `wire`'s bits, then the 4-bit salt. A row the
/// width cannot name is a panic by name.
pub fn write_id(w: &mut Stream, id: u32, wire: IdWire) {
    let index = id & INDEX_MASK;
    assert!(
        u64::from(index) < 1u64 << wire.index_bits,
        "sim-net: entity row {index} does not fit the {}-bit index of this wire (a codec that names entities still writes retail's 10 bits)",
        wire.index_bits
    );
    w.write_bits(index, wire.index_bits);
    w.write_bits(id >> 28, 4);
}

/// Reads an id written by [`write_id`].
pub fn read_id(r: &mut Stream, wire: IdWire) -> u32 {
    let index = r.read_bits(wire.index_bits);
    let salt = r.read_bits(4);
    index | salt << 28
}

/// [`write_id`] with retail's 10-bit index.
pub fn write_entity_id(w: &mut Stream, id: u32) {
    write_id(w, id, IdWire::RETAIL);
}

/// [`read_id`] with retail's 10-bit index (bits 10 to 27 are 0).
pub fn read_entity_id(r: &mut Stream) -> u32 {
    read_id(r, IdWire::RETAIL)
}

fn open(w: &mut Stream, tag: u32) {
    w.push_marker();
    w.write_bits(tag, 3);
}

/// The close every writer shares: room for `reserve` bits keeps the span,
/// else it is taken back.
fn close(w: &mut Stream, reserve: i32) -> bool {
    if w.remaining() >= reserve {
        w.pop_marker();
        true
    } else {
        w.rollback();
        false
    }
}

/// Tag 1, `0x98620`: the row's entity, created on the receiver.
pub fn create(e: &mut impl Entities, slot: usize, context: u32, w: &mut Stream, reserve: i32) -> Option<Vec<Effect>> {
    let id = e.row_id(slot);
    open(w, 1);
    write_id(w, id, e.wire());
    let mut mask = 0;
    let dirty = e.dirty(slot);
    if !e.create_body(id, dirty, context, w, reserve, &mut mask) {
        w.rollback();
        return None;
    }
    if !close(w, reserve) {
        return None;
    }
    let mut fx = vec![Effect::Created { id }];
    if mask != 0 {
        fx.push(Effect::Updated { id, mask });
    }
    Some(fx)
}

/// Tag 2, `0x986d0`: the row's entity, deleted on the receiver.
pub fn delete(e: &impl Entities, slot: usize, w: &mut Stream, reserve: i32) -> Option<Vec<Effect>> {
    let id = e.row_id(slot);
    open(w, 2);
    write_id(w, id, e.wire());
    close(w, reserve).then(|| vec![Effect::Deleted { id }])
}

/// The row's own id and its parents, in that order (`0x98780`).
fn chain(e: &impl Entities, slot: usize) -> Vec<u32> {
    let mut ids = Vec::new();
    let mut id = e.row_id(slot);
    while id != NO_ENTITY {
        ids.push(id);
        assert!(ids.len() <= 0x400, "sim-net: a parent chain longer than the entity table (a loop)");
        id = e.parent(id);
    }
    ids
}

fn open_chain(w: &mut Stream, tag: u32, ids: &[u32]) {
    assert!(
        (2..=5).contains(&ids.len()),
        "sim-net: a parent chain of {} entities (retail's count field holds 2 to 5)",
        ids.len()
    );
    open(w, tag);
    w.write_bits(ids.len() as u32 - 2, 2);
}

/// Tag 3, `0x98750`: the row's entity and its parents, each created.
pub fn create_with_parents(e: &mut impl Entities, slot: usize, context: u32, w: &mut Stream, reserve: i32) -> Option<Vec<Effect>> {
    let ids = chain(e, slot);
    open_chain(w, 3, &ids);
    let mut masks = vec![0u32; ids.len()];
    for (k, &id) in ids.iter().enumerate() {
        write_id(w, id, e.wire());
        let dirty = e.dirty(slot_of(id));
        if !e.create_body(id, dirty, context, w, reserve, &mut masks[k]) {
            w.rollback();
            return None;
        }
    }
    if !close(w, reserve) {
        return None;
    }
    let mut fx = Vec::new();
    for (&id, &mask) in ids.iter().zip(&masks) {
        fx.push(Effect::Created { id });
        if mask != 0 {
            fx.push(Effect::Updated { id, mask });
        }
    }
    Some(fx)
}

/// Tag 4, `0x988f0`: the row's entity and its parents, each deleted.
pub fn delete_with_parents(e: &impl Entities, slot: usize, w: &mut Stream, reserve: i32) -> Option<Vec<Effect>> {
    let ids = chain(e, slot);
    open_chain(w, 4, &ids);
    for &id in &ids {
        write_id(w, id, e.wire());
    }
    close(w, reserve).then(|| ids.iter().map(|&id| Effect::Deleted { id }).collect())
}

/// Tag 5, `0x989f0`: the row's entity, updated.
pub fn update(e: &mut impl Entities, slot: usize, context: u32, w: &mut Stream, reserve: i32) -> Option<Vec<Effect>> {
    let id = e.row_id(slot);
    open(w, 5);
    write_id(w, id, e.wire());
    let mut mask = 0;
    let dirty = e.dirty(slot);
    if !e.update_body(id, dirty, context, w, reserve, &mut mask) {
        w.rollback();
        return None;
    }
    close(w, reserve).then(|| vec![Effect::Updated { id, mask }])
}

/// `0x984d0`: the writer for `tag`. `None` if it was taken back.
pub fn write(tag: Tag, e: &mut impl Entities, slot: usize, context: u32, w: &mut Stream, reserve: i32) -> Option<Vec<Effect>> {
    match tag {
        Tag::Create => create(e, slot, context, w, reserve),
        Tag::Delete => delete(e, slot, w, reserve),
        Tag::CreateWithParents => create_with_parents(e, slot, context, w, reserve),
        Tag::DeleteWithParents => delete_with_parents(e, slot, w, reserve),
        Tag::Update => update(e, slot, context, w, reserve),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows 0 to 3 hold ids 0, 1, 2 (salt 3) and 3; entity 1 has parent 2, 2 has parent 3.
    struct World {
        body_bits: u32,
        fail: bool,
        calls: Vec<(u32, u32, u32)>,
    }

    const ID2: u32 = 2 | 3 << 28;

    impl Entities for World {
        fn row_id(&self, slot: usize) -> u32 {
            [0, 1, ID2, 3][slot]
        }
        fn dirty(&self, index: usize) -> u32 {
            0x10 + index as u32
        }
        fn parent(&self, id: u32) -> u32 {
            match id & 0x3ff {
                1 => ID2,
                2 => 3,
                _ => NO_ENTITY,
            }
        }
        fn create_body(&mut self, id: u32, dirty: u32, ctx: u32, w: &mut Stream, _r: i32, written: &mut u32) -> bool {
            self.calls.push((id, dirty, ctx));
            w.write_bits(0x15, self.body_bits);
            *written = 0b101;
            !self.fail
        }
        fn update_body(&mut self, id: u32, dirty: u32, ctx: u32, w: &mut Stream, _r: i32, written: &mut u32) -> bool {
            self.calls.push((id, dirty, ctx));
            w.write_bits(0x2a, self.body_bits);
            *written = dirty;
            !self.fail
        }
    }

    fn world() -> World {
        World { body_bits: 6, fail: false, calls: vec![] }
    }

    #[test]
    fn an_id_is_ten_bits_of_index_and_four_of_salt() {
        let mut w = Stream::writer(8);
        write_entity_id(&mut w, ID2);
        assert_eq!(w.pos, 14);
        let mut r = Stream::reader(w.bytes());
        assert_eq!(read_entity_id(&mut r), ID2);
    }

    #[test]
    fn create_writes_tag_id_body_and_records_created_then_updated() {
        let mut e = world();
        let mut w = Stream::writer(16);
        let fx = create(&mut e, 2, 99, &mut w, 8).unwrap();
        assert_eq!(fx, [Effect::Created { id: ID2 }, Effect::Updated { id: ID2, mask: 0b101 }]);
        assert_eq!(e.calls, [(ID2, 0x12, 99)]);
        assert_eq!(w.pos, 3 + 14 + 6);
        let mut r = Stream::reader(w.bytes());
        assert_eq!((r.read_bits(3), read_entity_id(&mut r), r.read_bits(6)), (1, ID2, 0x15));
        assert_eq!(w.open_spans(), 0);
    }

    #[test]
    fn a_create_that_leaves_less_than_the_reserve_is_taken_back() {
        // 32 bits; one already in, the write takes 23: 8 left.
        let mut e = world();
        let mut w = Stream::writer(4);
        w.write_bits(1, 1);
        assert_eq!(create(&mut e, 0, 0, &mut w, 9), None);
        assert_eq!((w.pos, w.bytes()), (1, &[1, 0, 0, 0][..]));
        assert_eq!(w.open_spans(), 0);
        let mut w = Stream::writer(4);
        w.write_bits(1, 1);
        assert!(create(&mut e, 0, 0, &mut w, 8).is_some());
    }

    #[test]
    fn a_body_that_fails_takes_the_write_back_without_effects() {
        let mut e = World { fail: true, ..world() };
        let mut w = Stream::writer(16);
        assert_eq!(create(&mut e, 1, 0, &mut w, 0), None);
        assert_eq!(update(&mut e, 1, 0, &mut w, 0), None);
        assert_eq!((w.pos, w.open_spans()), (0, 0));
        assert!(w.bytes().iter().all(|&b| b == 0));
    }

    #[test]
    fn delete_is_the_tag_and_the_id() {
        let e = world();
        let mut w = Stream::writer(8);
        assert_eq!(delete(&e, 2, &mut w, 0), Some(vec![Effect::Deleted { id: ID2 }]));
        assert_eq!(w.pos, 17);
        let mut r = Stream::reader(w.bytes());
        assert_eq!((r.read_bits(3), read_entity_id(&mut r)), (2, ID2));
    }

    #[test]
    fn create_with_parents_writes_the_count_then_each_id_and_body() {
        let mut e = world();
        let mut w = Stream::writer(32);
        let fx = create_with_parents(&mut e, 1, 7, &mut w, 0).unwrap();
        // chain: 1, ID2, 3
        assert_eq!(e.calls, [(1, 0x11, 7), (ID2, 0x12, 7), (3, 0x13, 7)]);
        assert_eq!(fx.len(), 6);
        assert_eq!(fx[0], Effect::Created { id: 1 });
        assert_eq!(fx[1], Effect::Updated { id: 1, mask: 0b101 });
        let mut r = Stream::reader(w.bytes());
        assert_eq!((r.read_bits(3), r.read_bits(2)), (3, 1));
        for id in [1, ID2, 3] {
            assert_eq!(read_entity_id(&mut r), id);
            assert_eq!(r.read_bits(6), 0x15);
        }
        assert_eq!(w.pos, 5 + 3 * 20);
    }

    #[test]
    fn create_with_parents_stops_at_the_first_failing_body() {
        let mut e = World { fail: true, ..world() };
        let mut w = Stream::writer(32);
        assert_eq!(create_with_parents(&mut e, 1, 0, &mut w, 0), None);
        assert_eq!((e.calls.len(), w.pos), (1, 0));
    }

    #[test]
    fn delete_with_parents_is_the_count_and_the_ids() {
        let e = world();
        let mut w = Stream::writer(16);
        let fx = delete_with_parents(&e, 2, &mut w, 0).unwrap();
        assert_eq!(fx, [Effect::Deleted { id: ID2 }, Effect::Deleted { id: 3 }]);
        assert_eq!(w.pos, 3 + 2 + 28);
        let mut r = Stream::reader(w.bytes());
        assert_eq!((r.read_bits(3), r.read_bits(2)), (4, 0));
    }

    #[test]
    #[should_panic(expected = "parent chain of 1 entities")]
    fn a_chain_of_one_is_retails_assert() {
        let mut w = Stream::writer(16);
        delete_with_parents(&world(), 3, &mut w, 0);
    }

    #[test]
    fn update_records_the_mask_the_body_wrote_even_when_zero() {
        let mut e = world();
        let mut w = Stream::writer(16);
        assert_eq!(update(&mut e, 3, 5, &mut w, 0), Some(vec![Effect::Updated { id: 3, mask: 0x13 }]));
        let mut r = Stream::reader(w.bytes());
        assert_eq!((r.read_bits(3), read_entity_id(&mut r), r.read_bits(6)), (5, 3, 0x2a));
    }

    #[test]
    fn write_picks_the_writer_by_tag() {
        let mut e = world();
        let mut w = Stream::writer(16);
        write(Tag::Delete, &mut e, 0, 0, &mut w, 0);
        assert_eq!(Stream::reader(w.bytes()).read_bits(3), 2);
    }
}

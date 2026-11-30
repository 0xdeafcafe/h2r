//! `DefTable`: object definitions read through the typed tag store
//! (docs/rewrites/sim-objects/sim-rewrite-objects.md section 4, docs/rewrites/sim-tags/tag-store.md).
//!
//! A definition is the object header (`sim_tags::generated::Obje`) of the
//! tag an object names, decoded once per epoch from the tag bytes resident
//! in guest memory: the bytes the guest itself would read, so it cannot
//! disagree with them. Map patching writes tags at load, before any object
//! exists, so decoding on first use sees the patched bytes. The table is
//! derived state: it is dropped when the epoch moves (map load, revert,
//! restore, snapshot load) and one tag is decoded again after a tag write
//! ([`DefTable::written`]); dropping it never changes a result.

use guest_layout::{Datum, Fault, Mem, TagEntry, TagIndex};
use sim_core::Epoch;
use sim_tags::generated::Obje;
use sim_tags::{TagBytes, TagLoc, TagStore};

/// What the object kernels read from a definition. Slices add fields as
/// their kernels need them (functions, change colours, attachments,
/// nodes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Def {
    /// The definition's tag.
    pub tag: Datum,
    /// Definition flags (`+0x02`).
    pub flags: u16,
    pub bounding_radius: f32,
    pub bounding_offset: [f32; 3],
    pub dynamic_scale: f32,
    pub dynamic_offset: [f32; 3],
}

impl Def {
    /// The definition of `tag` from its decoded header.
    pub fn from_header(tag: Datum, o: &Obje) -> Def {
        Def {
            tag,
            flags: o.flags,
            bounding_radius: o.bounding_radius,
            bounding_offset: o.bounding_offset,
            dynamic_scale: o.light_volume_radius,
            dynamic_offset: o.dynamic_light_sphere_offset,
        }
    }
}

/// The guest's tag index as a [`TagBytes`] source: the entry table at
/// `[0x4e3b44]` and the index header at `[0x547f00]`
/// (docs/hooking/guest-layout/tag_get_checked.md). A slot resolves when it is below the
/// index's count and its entry has data.
pub struct GuestTags<'a, M: Mem + ?Sized>(pub &'a M);

fn fault(f: Fault) -> sim_tags::Fault {
    sim_tags::Fault::Read { at: f.addr, len: f.len }
}

impl<M: Mem + ?Sized> TagBytes for GuestTags<'_, M> {
    fn tag_count(&self) -> u32 {
        let Ok(Some(index)) = guest_layout::global::TAG_INDEX.pointer(self.0) else {
            return 0;
        };
        TagIndex::at(index).tag_count(self.0).map_or(0, |n| n.max(0) as u32)
    }

    fn locate(&self, index: u16) -> Result<Option<TagLoc>, sim_tags::Fault> {
        let Some(entries) = guest_layout::global::TAG_ENTRIES.pointer(self.0).map_err(fault)? else {
            return Ok(None);
        };
        let entry = TagEntry::at(entries.wrapping_add(u32::from(index) * TagEntry::SIZE));
        let address = entry.address(self.0).map_err(fault)?;
        if address == 0 {
            return Ok(None);
        }
        Ok(Some(TagLoc {
            datum: entry.datum(self.0).map_err(fault)?.raw(),
            // The word holds the four characters most significant first.
            group: entry.group(self.0).map_err(fault)?.to_be_bytes(),
            address,
        }))
    }

    fn read(&self, at: u32, buf: &mut [u8]) -> Result<(), sim_tags::Fault> {
        self.0
            .read_bytes(at, buf)
            .map_err(|f| sim_tags::Fault::Read { at: f.addr, len: f.len })
    }
}

/// A store fault as a guest fault, for callers that speak `guest_layout`.
pub fn guest_fault(f: sim_tags::Fault) -> Fault {
    match f {
        sim_tags::Fault::Read { at, len } => Fault { addr: at, len, write: false },
        sim_tags::Fault::Count { at, .. } => Fault { addr: at, len: 0, write: false },
    }
}

/// Definitions by tag, held in a [`TagStore`]: the first reader of it.
#[derive(Default)]
pub struct DefTable {
    store: TagStore,
}

impl DefTable {
    pub const fn new() -> DefTable {
        DefTable { store: TagStore::new() }
    }

    /// Decoded tags held now.
    pub fn len(&self) -> usize {
        self.store.len()
    }

    pub fn is_empty(&self) -> bool {
        self.store.is_empty()
    }

    /// Drop every entry.
    pub fn clear(&mut self) {
        self.store.clear();
    }

    /// The definition `tag` names, decoded now if this epoch has not seen
    /// it. `None` when the tag does not resolve. The group is not checked;
    /// callers pass a definition the object names. A stale salt resolves
    /// again rather than returning the other tag's entry.
    pub fn get<M: Mem + ?Sized>(&mut self, m: &M, epoch: &Epoch, tag: Datum) -> Result<Option<Def>, Fault> {
        let header = self.store.get::<Obje>(&GuestTags(m), epoch, tag.raw()).map_err(guest_fault)?;
        Ok(header.map(|o| Def::from_header(tag, &o)))
    }

    /// The tag's bytes were written (a `hot-tags` `TagWrite`): drop it so
    /// the next `get` reads the new bytes.
    pub fn written<M: Mem + ?Sized>(&mut self, m: &M, epoch: &Epoch, tag: Datum) -> Result<(), Fault> {
        self.store.written(&GuestTags(m), epoch, tag.raw()).map_err(guest_fault)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth::Pool;

    #[test]
    fn a_definition_decodes_once_per_epoch_from_guest_bytes() {
        let epoch = Epoch::new();
        let mut pool = Pool::new();
        let (tag, data) = pool.tag(3, 0xe001, 0.5, [1.0, 2.0, 3.0]);
        pool.put_u16(data + 2, 0x1000);
        pool.put_f32s(data + 0x20, &[2.0]);
        let mut t = DefTable::new();
        let d = t.get(&pool.ram, &epoch, tag).unwrap().unwrap();
        assert_eq!(d.tag, tag);
        assert_eq!((d.flags, d.bounding_radius, d.bounding_offset), (0x1000, 0.5, [1.0, 2.0, 3.0]));
        assert_eq!(d.dynamic_scale, 2.0);
        assert_eq!(t.len(), 1);

        // Within the epoch the decoded entry stands, even if the bytes
        // move (tags are immutable after load; this shows it is cached).
        pool.put_f32s(data + 4, &[9.0]);
        assert_eq!(t.get(&pool.ram, &epoch, tag).unwrap().unwrap().bounding_radius, 0.5);
        assert_eq!(t.len(), 1);

        // A tag write decodes it again, and so does a new epoch.
        t.written(&pool.ram, &epoch, tag).unwrap();
        assert_eq!(t.get(&pool.ram, &epoch, tag).unwrap().unwrap().bounding_radius, 9.0);
        pool.put_f32s(data + 4, &[4.0]);
        epoch.bump();
        assert_eq!(t.get(&pool.ram, &epoch, tag).unwrap().unwrap().bounding_radius, 4.0);
        assert_eq!(t.len(), 1);
    }

    #[test]
    fn tags_that_do_not_resolve_are_none() {
        let epoch = Epoch::new();
        let mut pool = Pool::new();
        let (tag, _) = pool.tag(5, 0xe002, 1.0, [0.0; 3]);
        let mut t = DefTable::new();
        assert!(t.get(&pool.ram, &epoch, Datum::NONE).unwrap().is_none());
        // A stale salt.
        let stale = Datum(tag.raw() ^ 0x0001_0000);
        assert!(t.get(&pool.ram, &epoch, stale).unwrap().is_none());
        // Past the index's count.
        pool.set_tag_count(5);
        assert!(t.get(&pool.ram, &epoch, tag).unwrap().is_none());
        pool.set_tag_count(6);
        assert!(t.get(&pool.ram, &epoch, tag).unwrap().is_some());
        // An entry with no data.
        let (empty, _) = pool.tag(6, 0xe003, 1.0, [0.0; 3]);
        let entry = TagEntry::at(crate::synth::TAG_ENTRIES + 6 * TagEntry::SIZE);
        entry.set(&mut pool.ram, TagEntry::ADDRESS, 0).unwrap();
        pool.set_tag_count(64);
        assert!(t.get(&pool.ram, &epoch, empty).unwrap().is_none());
        // A negative index (the high bit of the low half).
        assert!(t.get(&pool.ram, &epoch, Datum(0xe004_8001)).unwrap().is_none());
    }

    #[test]
    fn a_reused_index_with_a_new_salt_is_decoded_again() {
        let epoch = Epoch::new();
        let mut pool = Pool::new();
        let (old, _) = pool.tag(2, 0xe010, 1.0, [0.0; 3]);
        let mut t = DefTable::new();
        assert!(t.get(&pool.ram, &epoch, old).unwrap().is_some());
        let (new, _) = pool.tag(2, 0xe011, 4.0, [0.0; 3]);
        assert_eq!(t.get(&pool.ram, &epoch, new).unwrap().unwrap().bounding_radius, 4.0);
        assert!(t.get(&pool.ram, &epoch, old).unwrap().is_none());
    }
}

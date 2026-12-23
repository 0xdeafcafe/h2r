//! Object definitions in the live tag index and the checked tag store.
//! See docs/engine/sim-objects/sim-rewrite-objects.md section 4.

use crate::transforms::ObjectMemory;
use guest_layout::tags::{TAG_ENTRIES_GLOBAL, entry_layout};
use guest_layout::{Datum, Fault, Mem, TagEntry, TagIndex};
use sim_tags::generated::Obje;
use sim_tags::{TagBytes, TagLoc};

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
    /// Resolve the object layer as the bounds update does. Only the unsigned
    /// slot participates. Keep the view across the component call, then read
    /// only the fields needed by the selected sphere paths.
    pub fn live(h: &impl ObjectMemory, tag: Datum) -> sim_tags::generated::layout::Obje {
        let entries = h.read32(TAG_ENTRIES_GLOBAL);
        sim_tags::generated::layout::Obje::at(h.read32(entry_layout::data_field(entries, tag.raw())))
    }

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth::Pool;
    use sim_core::Epoch;
    use sim_tags::TagStore;

    fn definition(store: &mut TagStore, pool: &Pool, epoch: &Epoch, tag: Datum) -> Option<Def> {
        store.get::<Obje>(&GuestTags(&pool.ram), epoch, tag.raw()).unwrap().map(|o| Def::from_header(tag, &o))
    }

    #[test]
    fn a_definition_decodes_once_per_epoch_from_guest_bytes() {
        let epoch = Epoch::new();
        let mut pool = Pool::new();
        let (tag, data) = pool.tag(3, 0xe001, 0.5, [1.0, 2.0, 3.0]);
        pool.put_u16(data + 2, 0x1000);
        pool.put_f32s(data + 0x20, &[2.0]);
        let mut t = TagStore::new();
        let d = definition(&mut t, &pool, &epoch, tag).unwrap();
        assert_eq!(d.tag, tag);
        assert_eq!((d.flags, d.bounding_radius, d.bounding_offset), (0x1000, 0.5, [1.0, 2.0, 3.0]));
        assert_eq!(d.dynamic_scale, 2.0);
        assert_eq!(t.len(), 1);

        // Within the epoch the decoded entry stands, even if the bytes
        // move (tags are immutable after load; this shows it is cached).
        pool.put_f32s(data + 4, &[9.0]);
        assert_eq!(definition(&mut t, &pool, &epoch, tag).unwrap().bounding_radius, 0.5);
        assert_eq!(t.len(), 1);

        // A tag write decodes it again, and so does a new epoch.
        t.written(&GuestTags(&pool.ram), &epoch, tag.raw()).unwrap();
        assert_eq!(definition(&mut t, &pool, &epoch, tag).unwrap().bounding_radius, 9.0);
        pool.put_f32s(data + 4, &[4.0]);
        epoch.bump();
        assert_eq!(definition(&mut t, &pool, &epoch, tag).unwrap().bounding_radius, 4.0);
        assert_eq!(t.len(), 1);
    }

    #[test]
    fn tags_that_do_not_resolve_are_none() {
        let epoch = Epoch::new();
        let mut pool = Pool::new();
        let (tag, _) = pool.tag(5, 0xe002, 1.0, [0.0; 3]);
        let mut t = TagStore::new();
        assert!(definition(&mut t, &pool, &epoch, Datum::NONE).is_none());
        // A stale salt.
        let stale = Datum(tag.raw() ^ 0x0001_0000);
        assert!(definition(&mut t, &pool, &epoch, stale).is_none());
        // Past the index's count.
        pool.set_tag_count(5);
        assert!(definition(&mut t, &pool, &epoch, tag).is_none());
        pool.set_tag_count(6);
        assert!(definition(&mut t, &pool, &epoch, tag).is_some());
        // An entry with no data.
        let (empty, _) = pool.tag(6, 0xe003, 1.0, [0.0; 3]);
        let entry = TagEntry::at(crate::synth::TAG_ENTRIES + 6 * TagEntry::SIZE);
        entry.set(&mut pool.ram, TagEntry::ADDRESS, 0).unwrap();
        pool.set_tag_count(64);
        assert!(definition(&mut t, &pool, &epoch, empty).is_none());
        // A negative index (the high bit of the low half).
        assert!(definition(&mut t, &pool, &epoch, Datum(0xe004_8001)).is_none());
    }

    #[test]
    fn a_reused_index_with_a_new_salt_is_decoded_again() {
        let epoch = Epoch::new();
        let mut pool = Pool::new();
        let (old, _) = pool.tag(2, 0xe010, 1.0, [0.0; 3]);
        let mut t = TagStore::new();
        assert!(definition(&mut t, &pool, &epoch, old).is_some());
        let (new, _) = pool.tag(2, 0xe011, 4.0, [0.0; 3]);
        assert_eq!(definition(&mut t, &pool, &epoch, new).unwrap().bounding_radius, 4.0);
        assert!(definition(&mut t, &pool, &epoch, old).is_none());
    }
}

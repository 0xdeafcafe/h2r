//! `TagStore`: decoded tags by tag index, valid for one epoch.

use crate::generated::decode_any;
use crate::{Fault, Group, Record, TagBytes};
use sim_core::Epoch;
use std::any::{Any, TypeId};
use std::sync::Arc;

/// One tag's decoded records.
struct Slot {
    /// The datum they were decoded for: a slot reused with a new salt does
    /// not answer for the old tag.
    datum: u32,
    /// One record per type asked for: the group's root, and the layers
    /// (`Obje`, `Item`, `Unit`) that start every tag of a group.
    records: Vec<(TypeId, Arc<dyn Any + Send + Sync>)>,
}

/// The decoded tags of the simulation's groups.
///
/// A record is decoded at most once per epoch, from the bytes the source
/// holds then: eagerly for a list of groups ([`TagStore::load_all`], at map
/// load), else the first time it is asked for ([`TagStore::get`]). An epoch
/// bump drops everything; [`TagStore::written`] decodes one tag again after
/// a write. The store is derived state: dropping it never changes a result.
#[derive(Default)]
pub struct TagStore {
    slots: Vec<Option<Slot>>,
    epoch: Option<u64>,
}

impl TagStore {
    pub const fn new() -> TagStore {
        TagStore {
            slots: Vec::new(),
            epoch: None,
        }
    }

    /// Tags held now.
    pub fn len(&self) -> usize {
        self.slots.iter().flatten().count()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(Option::is_none)
    }

    /// Drop every tag.
    pub fn clear(&mut self) {
        self.slots.clear();
    }

    /// Drop everything when the epoch moved since the last call.
    fn sync(&mut self, epoch: &Epoch) {
        let now = epoch.get();
        if self.epoch != Some(now) {
            self.clear();
            self.epoch = Some(now);
        }
    }

    /// Hold `record` for the tag in slot `index`, replacing the slot when
    /// it holds another datum.
    fn put(&mut self, index: u16, datum: u32, id: TypeId, record: Arc<dyn Any + Send + Sync>) {
        let i = usize::from(index);
        if self.slots.len() <= i {
            self.slots.resize_with(i + 1, || None);
        }
        let slot = &mut self.slots[i];
        if let Some(s) = slot
            && s.datum == datum
        {
            s.records.retain(|(t, _)| *t != id);
            s.records.push((id, record));
            return;
        }
        *slot = Some(Slot {
            datum,
            records: vec![(id, record)],
        });
    }

    /// Decode every tag of `groups` the source holds, for map load.
    /// Returns how many. A tag that does not decode is the error: the store
    /// never holds a half-read tag.
    pub fn load_all(
        &mut self,
        src: &dyn TagBytes,
        epoch: &Epoch,
        groups: &[[u8; 4]],
    ) -> Result<usize, Fault> {
        self.sync(epoch);
        let mut n = 0;
        for index in 0..src.tag_count().min(0x8000) {
            let index = index as u16;
            let Some(loc) = src.locate(index)? else {
                continue;
            };
            if !groups.contains(&loc.group) {
                continue;
            }
            if let Some(record) = decode_any(loc.group, src, loc.address) {
                {
                    let (id, record) = record?;
                    self.put(index, loc.datum, id, record);
                }
                n += 1;
            }
        }
        Ok(n)
    }

    /// The `T` that `tag` names, decoded now if this epoch has not seen it.
    /// `None` when the tag does not resolve, has no data, or is not of
    /// `T`'s group (a layer such as `Obje` has no one group and takes any).
    /// A stale salt resolves again rather than answering with the other
    /// tag's record.
    pub fn get<T: Record>(
        &mut self,
        src: &dyn TagBytes,
        epoch: &Epoch,
        tag: u32,
    ) -> Result<Option<Arc<T>>, Fault> {
        self.sync(epoch);
        if tag == 0xffff_ffff {
            return Ok(None);
        }
        let index = tag as u16;
        // The high bit of the low half is a negative slot in the guest.
        if (index as i16) < 0 {
            return Ok(None);
        }
        let want = TypeId::of::<T>();
        if let Some(Some(slot)) = self.slots.get(usize::from(index))
            && slot.datum == tag
            && let Some((_, r)) = slot.records.iter().find(|(t, _)| *t == want)
        {
            return Ok(Arc::clone(r).downcast::<T>().ok());
        }
        if u32::from(index) >= src.tag_count() {
            return Ok(None);
        }
        let Some(loc) = src.locate(index)? else {
            return Ok(None);
        };
        let group = <T::G as Group>::FOURCC;
        if loc.datum != tag || (group != [0; 4] && loc.group != group) {
            return Ok(None);
        }
        let record = Arc::new(T::decode(src, loc.address)?);
        self.put(index, tag, want, record.clone());
        Ok(Some(record))
    }

    /// A tag's bytes changed (a `hot-tags` `TagWrite`, after `edit.set` or a
    /// revert): drop its records and, when it was held, decode its group's
    /// record again from the source. Other records of the tag are decoded
    /// when next asked for.
    pub fn written(&mut self, src: &dyn TagBytes, epoch: &Epoch, tag: u32) -> Result<(), Fault> {
        self.sync(epoch);
        let index = tag as u16;
        let held = matches!(self.slots.get(usize::from(index)), Some(Some(_)));
        if let Some(slot) = self.slots.get_mut(usize::from(index)) {
            *slot = None;
        }
        if !held || u32::from(index) >= src.tag_count() {
            return Ok(());
        }
        let Some(loc) = src.locate(index)? else {
            return Ok(());
        };
        if let Some(record) = decode_any(loc.group, src, loc.address) {
            {
                    let (id, record) = record?;
                    self.put(index, loc.datum, id, record);
                }
        }
        Ok(())
    }
}

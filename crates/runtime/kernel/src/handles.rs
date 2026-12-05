//! Monotonic guest handle identities; closing a handle never aliases an old
//! value to a new object. Objects may outlive all handles (e.g. live threads).
use crate::status::{self, NtStatus};
use std::collections::BTreeMap;
pub type ObjectId = u32;
#[derive(Debug, Clone, Default)]
pub struct HandleTable {
    next: u32,
    entries: BTreeMap<u32, ObjectId>,
    /// Live handles per object: `entries` inverted, so `references` is a
    /// lookup rather than a scan. Derived; not saved.
    counts: BTreeMap<ObjectId, usize>,
}
impl HandleTable {
    /// Fails with STATUS_INSUFFICIENT_RESOURCES once `limits::MAX_HANDLES`
    /// handles are live or the monotonic value space is exhausted.
    pub fn insert(&mut self, object: ObjectId) -> Result<u32, NtStatus> {
        let handle = self.next_value()?;
        self.next = handle;
        self.entries.insert(handle, object);
        *self.counts.entry(object).or_default() += 1;
        Ok(handle)
    }
    /// Whether one more `insert` would succeed. Callers with side effects
    /// (opening a file, mapping a stack) check this first so a full table
    /// fails before anything is changed; the kernel lock keeps it valid until
    /// the following `insert`.
    pub fn check_capacity(&self) -> Result<(), NtStatus> {
        self.next_value().map(|_| ())
    }
    fn next_value(&self) -> Result<u32, NtStatus> {
        if self.entries.len() >= crate::limits::MAX_HANDLES {
            return Err(status::INSUFFICIENT_RESOURCES);
        }
        self.next
            .checked_add(4)
            .filter(|h| *h < 0xffff_fff0)
            .ok_or(status::INSUFFICIENT_RESOURCES)
    }
    pub fn get(&self, handle: u32) -> Result<ObjectId, NtStatus> {
        self.entries
            .get(&handle)
            .copied()
            .ok_or(status::INVALID_HANDLE)
    }
    pub fn close(&mut self, handle: u32) -> Result<ObjectId, NtStatus> {
        let object = self.entries.remove(&handle).ok_or(status::INVALID_HANDLE)?;
        if let Some(count) = self.counts.get_mut(&object) {
            *count -= 1;
            if *count == 0 {
                self.counts.remove(&object);
            }
        }
        Ok(object)
    }
    pub fn duplicate(&mut self, handle: u32) -> Result<u32, NtStatus> {
        let id = self.get(handle)?;
        self.insert(id)
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    /// Live handles to `object`.
    pub fn references(&self, object: ObjectId) -> usize {
        self.counts.get(&object).copied().unwrap_or(0)
    }
}

/// Saved as `next` and `entries`; the counts are rebuilt on load.
impl crate::snapshot::Persist for HandleTable {
    fn put(&self, w: &mut snapshot::codec::Writer) {
        crate::snapshot::Persist::put(&self.next, w);
        crate::snapshot::Persist::put(&self.entries, w);
    }
    fn get(r: &mut snapshot::codec::Reader<'_>) -> Result<Self, crate::snapshot::CodecError> {
        use crate::snapshot::Persist;
        let next = u32::get(r)?;
        let entries: BTreeMap<u32, ObjectId> = Persist::get(r)?;
        let mut counts = BTreeMap::<ObjectId, usize>::new();
        for object in entries.values() {
            *counts.entry(*object).or_default() += 1;
        }
        Ok(Self {
            next,
            entries,
            counts,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `references` counts live handles per object through insert,
    /// duplicate and close, as a scan of the table would.
    #[test]
    fn references_track_insert_duplicate_close() {
        let mut t = HandleTable::default();
        let scan = |t: &HandleTable, o| t.entries.values().filter(|id| **id == o).count();
        let a = t.insert(0x100).unwrap();
        let b = t.duplicate(a).unwrap();
        let c = t.insert(0x200).unwrap();
        for o in [0x100, 0x200, 0x300] {
            assert_eq!(t.references(o), scan(&t, o));
        }
        assert_eq!(t.references(0x100), 2);
        t.close(a).unwrap();
        assert_eq!(t.references(0x100), 1);
        t.close(b).unwrap();
        assert_eq!(t.references(0x100), 0);
        assert!(t.close(b).is_err());
        assert_eq!(t.references(0x100), 0);
        t.close(c).unwrap();
        assert_eq!(t.references(0x200), 0);
        assert!(t.counts.is_empty());
    }

    /// A saved table loads with the same counts.
    #[test]
    fn references_survive_a_save_and_load() {
        use crate::snapshot::Persist;
        let mut t = HandleTable::default();
        let a = t.insert(0x100).unwrap();
        t.duplicate(a).unwrap();
        t.insert(0x200).unwrap();
        let mut w = snapshot::codec::Writer::new();
        t.put(&mut w);
        let bytes = w.into_bytes();
        let mut r = snapshot::codec::Reader::new(&bytes, "handles");
        let back = <HandleTable as Persist>::get(&mut r).unwrap();
        assert_eq!(back.entries, t.entries);
        assert_eq!(back.counts, t.counts);
        assert_eq!(back.references(0x100), 2);
    }
}

//! The fixed-capacity hash table stores bucket heads followed by packed
//! entries. Each entry has a key, a hash, a link and the caller's payload.

#[derive(Clone, Copy)]
pub struct Entries {
    pub payload_bytes: u32,
    pub capacity: i32,
}

pub const ENTRY_HEADER_BYTES: u32 = 12;

pub fn entry_stride(payload_bytes: u32) -> u32 {
    payload_bytes.wrapping_add(ENTRY_HEADER_BYTES)
}

impl Entries {
    pub fn stride(self) -> u32 {
        entry_stride(self.payload_bytes)
    }

    pub fn bytes(self) -> u32 {
        self.stride().wrapping_mul(self.capacity as u32)
    }
}

#[derive(Clone, Copy)]
pub struct Storage {
    pub first: Link,
    pub bucket_bytes: u32,
    pub total_bytes: u32,
}

impl Storage {
    pub fn new(start: Link, buckets: u32, entries: Entries) -> Self {
        let bucket_bytes = buckets.wrapping_mul(4);
        Self {
            first: Link(start.0.wrapping_add(bucket_bytes)),
            bucket_bytes,
            total_bytes: bucket_bytes.wrapping_add(entries.bytes()),
        }
    }
}

/// A link is a packed 32-bit reference in the table's own address space.
#[derive(Clone, Copy)]
pub struct Link(pub u32);

pub trait Table {
    type Error;

    fn clear_storage(&mut self, storage: Storage) -> Result<(), Self::Error>;
    fn entries(&mut self) -> Result<Entries, Self::Error>;
    fn clear_head(&mut self) -> Result<(), Self::Error>;
    fn set_free_head(&mut self, head: Link) -> Result<(), Self::Error>;
    fn free_head(&mut self) -> Result<Link, Self::Error>;
    fn set_next(&mut self, entry: Link, next: Link) -> Result<(), Self::Error>;
}

/// Empty all buckets and prepend each entry in allocation order. Read the
/// entry layout again after the clear, and read the actual head on every
/// insertion so aliased storage observes the writes in order.
pub fn reset<T: Table>(table: &mut T, storage: Storage) -> Result<Link, T::Error> {
    table.clear_storage(storage)?;
    let entries = table.entries()?;
    table.clear_head()?;
    let mut entry = storage.first;
    for _ in 0..entries.capacity {
        let head = table.free_head()?;
        table.set_next(entry, head)?;
        table.set_free_head(entry)?;
        entry = Link(entry.0.wrapping_add(entries.stride()));
    }
    Ok(entry)
}

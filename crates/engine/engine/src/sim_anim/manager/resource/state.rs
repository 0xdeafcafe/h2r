//! Sparse projections of the resource records and resident entries. A
//! pending stack or age store may alias the next load in this segment.
//!
//! Each value is held with the folded address it was read from. A guest
//! write drains the watch's written pages and drops the values on them
//! alone; the subscription and the pages it watches are kept
//! ([`Watch::drain`]). A new layout, sim epoch or a full table drops all.
use super::super::{
    Bus, Memory,
    watch::{Drained, Watch, written_at},
};
use runtime::GuestFault;
use sim_world::{Handle, cache::Entry};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

const MAX_RECORDS: usize = 4096;
const OWNER: &str = "animation-resources";

/// Guest addresses as keys: one multiply, its high bits folded into the low
/// bits the table indexes by (the keys are 4-aligned).
#[derive(Default)]
struct AddrHasher(u64);

impl Hasher for AddrHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u32(u32::from(b) ^ (self.0 as u32).rotate_left(8));
        }
    }
    fn write_u32(&mut self, n: u32) {
        let p = u64::from(n).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.0 = p ^ (p >> 29);
    }
}

/// A held value and the folded address (`0x80000000 | pa`) it was read at.
type Held<T> = HashMap<u32, (T, u32), BuildHasherDefault<AddrHasher>>;

#[derive(Default)]
pub struct ResourceState {
    watch: Watch,
    bindings: Held<Handle>,
    ages: Held<Entry>,
    blocks: Held<u32>,
}

impl ResourceState {
    fn read<T: Copy>(
        &mut self,
        g: &mut Bus<'_>,
        addr: u32,
        table: impl FnOnce(&mut Self) -> &mut Held<T>,
        decode: impl FnOnce(u32) -> T,
    ) -> Result<T, GuestFault> {
        let Some(ram) = g.unstaged_read(addr, 4) else {
            return Ok(decode(g.u32(addr)?));
        };
        let full = self.bindings.len() + self.ages.len() + self.blocks.len() >= MAX_RECORDS;
        let (id, drained) = self.watch.drain(ram, OWNER, full);
        match drained {
            Drained::Clean => {}
            Drained::Written(written) => {
                self.bindings.retain(|_, (_, at)| !written_at(written, *at));
                self.ages.retain(|_, (_, at)| !written_at(written, *at));
                self.blocks.retain(|_, (_, at)| !written_at(written, *at));
            }
            Drained::Reset => {
                self.bindings.clear();
                self.ages.clear();
                self.blocks.clear();
            }
        }
        let slot = table(self).entry(addr);
        if let std::collections::hash_map::Entry::Occupied(hit) = slot {
            return Ok(hit.get().0);
        }
        let value = decode(ram.u32(addr)?);
        // A value on two pages is not held: its drop would name one page.
        let folded = (addr & 0xfff <= 0xffc)
            .then(|| ram.fold_address(addr))
            .flatten();
        if let Some(at) = folded
            && ram.watch_virtual_read(id, addr, 4).is_ok()
        {
            slot.or_insert((value, at));
        }
        Ok(value)
    }

    /// Values held, for the tests.
    #[cfg(test)]
    fn held(&self) -> usize {
        self.bindings.len() + self.ages.len() + self.blocks.len()
    }
}

pub(super) struct View<'a>(pub Option<&'a mut ResourceState>);

impl View<'_> {
    pub(super) fn binding(&mut self, g: &mut Bus<'_>, record: u32) -> Result<Handle, GuestFault> {
        let addr = record.wrapping_add(12);
        match self.0.as_deref_mut() {
            Some(s) => s.read(g, addr, |s| &mut s.bindings, Handle::from_raw),
            None => Ok(Handle::from_raw(g.u32(addr)?)),
        }
    }

    pub(super) fn age(&mut self, g: &mut Bus<'_>, addr: u32) -> Result<Entry, GuestFault> {
        match self.0.as_deref_mut() {
            Some(s) => s.read(g, addr, |s| &mut s.ages, |age| Entry { age }),
            None => Ok(Entry { age: g.u32(addr)? }),
        }
    }

    pub(super) fn block(&mut self, g: &mut Bus<'_>, addr: u32) -> Result<u32, GuestFault> {
        match self.0.as_deref_mut() {
            Some(s) => s.read(g, addr, |s| &mut s.blocks, |n| n),
            None => g.u32(addr),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim_native::plan::segment;
    use runtime::{CpuAbi, Guest, TransferAbi, guest::Permissions};

    #[test]
    fn bindings_follow_external_and_staged_writes_through_aliases() {
        let mut guest = Guest::new();
        let mut state = ResourceState::default();
        let text = 0x30000;
        let record = 0x10000;
        let alias = 0x20000;
        for addr in [record, alias] {
            guest.map(addr, 0x1000, 0, Permissions::RW).unwrap();
        }
        guest.map(text, 0x100, 0x1000, Permissions::RX).unwrap();
        guest.set_u32(record + 12, u32::MAX).unwrap();
        for (external, staged, expected) in [
            (None, None, u32::MAX),
            (Some(0x8001_0003), None, 0x8001_0003),
            (None, Some(0x8002_0001), 0x8002_0001),
            (None, None, 0x8002_0001),
        ] {
            if let Some(value) = external {
                guest.set_u32(alias + 12, value).unwrap();
            }
            let transfer = segment::<128, _>(
                &mut CpuAbi::default(),
                &mut guest,
                text,
                text..text + 4,
                &[],
                |_, g, _| {
                    if let Some(value) = staged {
                        g.set_u32(alias + 12, value)?;
                    }
                    assert_eq!(View(Some(&mut state)).binding(g, record)?.raw(), expected);
                    Ok(TransferAbi::ret(0))
                },
            )
            .unwrap();
            assert!(transfer.is_some());
        }
    }

    /// One segment at `text` running `body` on the bus.
    fn in_segment(
        guest: &mut Guest,
        text: u32,
        mut body: impl FnMut(&mut Bus<'_>) -> Result<(), GuestFault>,
    ) {
        let transfer = segment::<128, _>(
            &mut CpuAbi::default(),
            guest,
            text,
            text..text + 4,
            &[],
            |_, g, _| {
                body(g)?;
                Ok(TransferAbi::ret(0))
            },
        )
        .unwrap();
        assert!(transfer.is_some());
    }

    fn subscriptions(guest: &Guest) -> Vec<runtime::WatchId> {
        guest
            .write_watch_owners()
            .into_iter()
            .filter(|(_, o)| *o == OWNER)
            .map(|(id, _)| id)
            .collect()
    }

    #[test]
    fn a_write_drops_the_values_on_its_page_and_keeps_the_subscription() {
        let mut guest = Guest::new();
        let mut state = ResourceState::default();
        let (text, record, ages) = (0x30000, 0x10000, 0x40000);
        guest.map(record, 0x1000, 0, Permissions::RW).unwrap();
        guest.map(ages, 0x1000, 0x2000, Permissions::RW).unwrap();
        guest.map(text, 0x100, 0x1000, Permissions::RX).unwrap();
        guest.set_u32(record + 12, 0x8001_0003).unwrap();
        guest.set_u32(ages + 8, 7).unwrap();
        in_segment(&mut guest, text, |g| {
            assert_eq!(
                View(Some(&mut state)).binding(g, record)?.raw(),
                0x8001_0003
            );
            assert_eq!(View(Some(&mut state)).age(g, ages + 8)?.age, 7);
            Ok(())
        });
        assert_eq!(state.held(), 2);
        let first = subscriptions(&guest);
        assert_eq!(first.len(), 1);

        // Another word on the ages' page: the age goes, the binding stays.
        guest.set_u32(ages + 0x10, 9).unwrap();
        in_segment(&mut guest, text, |g| {
            assert_eq!(
                View(Some(&mut state)).binding(g, record)?.raw(),
                0x8001_0003
            );
            Ok(())
        });
        assert_eq!(state.held(), 1);
        assert_eq!(subscriptions(&guest), first);

        // The age itself and the binding, written: both read again.
        guest.set_u32(ages + 8, 11).unwrap();
        guest.set_u32(record + 12, 0x8002_0001).unwrap();
        in_segment(&mut guest, text, |g| {
            assert_eq!(View(Some(&mut state)).age(g, ages + 8)?.age, 11);
            assert_eq!(
                View(Some(&mut state)).binding(g, record)?.raw(),
                0x8002_0001
            );
            Ok(())
        });
        assert_eq!(state.held(), 2);
        assert_eq!(subscriptions(&guest), first);
    }

    #[test]
    fn a_value_across_two_pages_is_read_every_time() {
        let mut guest = Guest::new();
        let mut state = ResourceState::default();
        let (text, blocks) = (0x30000, 0x10000);
        guest.map(blocks, 0x2000, 0, Permissions::RW).unwrap();
        guest.map(text, 0x100, 0x2000, Permissions::RX).unwrap();
        let at = blocks + 0xffe;
        guest.set_u32(at, 5).unwrap();
        in_segment(&mut guest, text, |g| {
            assert_eq!(View(Some(&mut state)).block(g, at)?, 5);
            Ok(())
        });
        assert_eq!(state.held(), 0);
        guest.set_u32(at, 6).unwrap();
        in_segment(&mut guest, text, |g| {
            assert_eq!(View(Some(&mut state)).block(g, at)?, 6);
            Ok(())
        });
    }

    #[test]
    fn written_at_names_the_pages_of_the_ranges() {
        use runtime::DirtyRange;
        let written = [
            DirtyRange {
                addr: 0x8000_1000,
                len: 0x2000,
            },
            DirtyRange {
                addr: 0x8000_8000,
                len: 0x1000,
            },
        ];
        for (at, hit) in [
            (0x8000_0ffc, false),
            (0x8000_1000, true),
            (0x8000_2ffc, true),
            (0x8000_3000, false),
            (0x8000_8004, true),
            (0x8000_9000, false),
        ] {
            assert_eq!(written_at(&written, at), hit, "{at:#x}");
        }
        assert!(!written_at(&[], 0x8000_1000));
    }
}

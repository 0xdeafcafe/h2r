//! Sparse projections of the resource records and resident entries. A
//! pending stack or age store may alias the next load in this segment.
use super::super::{Bus, Memory, watch::Watch};
use runtime::GuestFault;
use sim_world::{Handle, cache::Entry};
use std::collections::HashMap;

const MAX_RECORDS: usize = 4096;

#[derive(Default)]
pub struct ResourceState {
    watch: Watch,
    bindings: HashMap<u32, Handle>,
    ages: HashMap<u32, Entry>,
    blocks: HashMap<u32, u32>,
}

impl ResourceState {
    fn read<T: Copy>(
        &mut self,
        g: &mut Bus<'_>,
        addr: u32,
        table: impl FnOnce(&mut Self) -> &mut HashMap<u32, T>,
        decode: impl FnOnce(u32) -> T,
    ) -> Result<T, GuestFault> {
        let Some(ram) = g.unstaged_read(addr, 4) else {
            return Ok(decode(g.u32(addr)?));
        };
        let full = self.bindings.len() + self.ages.len() + self.blocks.len() >= MAX_RECORDS;
        let (id, changed) = self.watch.refresh(ram, "animation-resources", full);
        if changed {
            self.bindings.clear();
            self.ages.clear();
            self.blocks.clear();
        }
        let slot = table(self).entry(addr);
        if let std::collections::hash_map::Entry::Occupied(hit) = slot {
            return Ok(*hit.get());
        }
        let value = decode(ram.u32(addr)?);
        if ram.watch_virtual_read(id, addr, 4).is_ok() {
            slot.or_insert(value);
        }
        Ok(value)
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
}

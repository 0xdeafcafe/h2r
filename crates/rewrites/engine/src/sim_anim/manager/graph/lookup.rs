//! Index graph names and clip dependencies by their source block. A write
//! through any alias invalidates the tables sharing this subscription.
use super::{Bus, CLIPS};
use crate::sim_native::Memory;
use ::sim_anim::graph_resolve::{CLIP_BYTES, Dependencies};
use runtime::{Guest, WatchId};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

const CLIP_OWNER: &str = "animation-graph-clips";
const NAME_OWNER: &str = "animation-graph-names";
const MAX_BLOCKS: usize = 128;
const MAX_RECORDS: u32 = 16 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Block {
    records: u32,
    count: u32,
    stride: u32,
}

impl Block {
    fn span(self) -> Option<usize> {
        if self.records == 0 || !(1..=MAX_RECORDS).contains(&self.count) || self.stride < 4 {
            return None;
        }
        let end = (self.count - 1).checked_mul(self.stride)?.checked_add(4)?;
        self.records.checked_add(end - 1)?;
        Some(end as usize)
    }
}

#[derive(Default)]
struct Watch {
    sim_epoch: u64,
    subscription: Option<((u64, u64), WatchId)>,
}

#[derive(Default)]
struct Cache<T> {
    watch: Watch,
    tables: T,
    records: u32,
}

static CLIPS_CACHE: LazyLock<Mutex<Cache<HashMap<(u32, u32), Arc<Dependencies>>>>> =
    LazyLock::new(Mutex::default);

/// Decoded names copied out of the graph blocks. World holds this derived
/// data across calls; the guest write watch governs the lifetime of each copy.
#[derive(Default)]
pub struct GraphNames(Cache<HashMap<Block, Box<[i32]>>>);

impl Watch {
    fn refresh(&mut self, ram: &mut Guest, owner_name: &'static str, full: bool) -> (WatchId, bool) {
        let epoch = ram.write_watch_epoch();
        let sim_epoch = sim_core::epoch::SIM.get();
        if let Some((old, id)) = self.subscription
            && old == epoch && self.sim_epoch == sim_epoch && !full && !ram.has_dirty(id)
        {
            return (id, false);
        }
        for (id, owner) in ram.write_watch_owners() {
            if owner == owner_name {
                ram.unsubscribe_writes(id);
            }
        }
        let id = ram.subscribe_writes(owner_name);
        self.sim_epoch = sim_epoch;
        self.subscription = Some((epoch, id));
        (id, true)
    }
}

impl GraphNames {
    pub(super) fn block(
        &mut self, plan: &mut Bus<'_>, records: u32, count: u32, stride: u32,
    ) -> Option<&[i32]> {
        let block = Block { records, count, stride };
        let span = block.span()?;
        // The exclusive guest guard excludes concurrent writes. Staged
        // writes can alias the block, so leave those to the ordered walk.
        let ram = plan.unstaged_read(records, span)?;
        self.read_block(ram, block, span)
    }

    fn read_block(&mut self, ram: &mut Guest, block: Block, span: usize) -> Option<&[i32]> {
        let cache = &mut self.0;
        let full = !cache.tables.contains_key(&block)
            && (cache.tables.len() >= MAX_BLOCKS || cache.records + block.count > MAX_RECORDS);
        let (watch, reset) = cache.watch.refresh(ram, NAME_OWNER, full);
        if reset {
            cache.tables.clear();
            cache.records = 0;
        }
        if let std::collections::hash_map::Entry::Vacant(slot) = cache.tables.entry(block) {
            ram.watch_virtual_read(watch, block.records, span).ok()?;
            let names = (0..block.count)
                .map(|index| ram.u32(block.records + index * block.stride).map(|name| name as i32))
                .collect::<Result<Box<[_]>, _>>()
                .ok()?;
            cache.records += block.count;
            slot.insert(names);
        }
        cache.tables.get(&block).map(Box::as_ref)
    }
}

/// A return from a cache request can change the clip block, a link, or the
/// resource table. Re-read the block header on each segment and use the live
/// plan for resource residency. Only contiguous, unstaged clip bytes qualify.
pub(super) fn dependencies(
    plan: &mut Bus<'_>, graph: u32, clip: u32,
) -> Option<(u32, usize, Arc<Dependencies>)> {
    let count = plan.u32(graph.wrapping_add(CLIPS - 4)).ok()?;
    if !(1..=MAX_RECORDS).contains(&count) {
        return None;
    }
    let base = plan.u32(graph.wrapping_add(CLIPS)).ok()?;
    let offset = clip.checked_sub(base)? as usize;
    let len = count as usize * CLIP_BYTES;
    if offset >= len || !offset.is_multiple_of(CLIP_BYTES) {
        return None;
    }
    let ram = plan.unstaged_read(base, len)?;
    let key = (base, count);
    let mut cache = CLIPS_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let full = !cache.tables.contains_key(&key)
        && (cache.tables.len() >= MAX_BLOCKS || cache.records + count > MAX_RECORDS);
    let (watch, reset) = cache.watch.refresh(ram, CLIP_OWNER, full);
    if reset {
        cache.tables.clear();
        cache.records = 0;
    }
    if let Some(table) = cache.tables.get(&key) {
        return Some((base, offset / CLIP_BYTES, Arc::clone(table)));
    }
    let physical = ram.physical_read(base, len)? as usize;
    ram.watch_virtual_read(watch, base, len).ok()?;
    let table = Arc::new(Dependencies::decode(&ram.physical_ram()[physical..physical + len])?);
    cache.tables.insert(key, Arc::clone(&table));
    cache.records += count;
    Some((base, offset / CLIP_BYTES, table))
}

#[cfg(test)]
mod tests {
    use super::*;
    use runtime::guest::Permissions;

    #[test]
    fn tables_follow_aliased_edits_and_guest_replacement() {
        let block = Block {
            records: 0x10000,
            count: 3,
            stride: 8,
        };
        let len = block.span().unwrap();
        let mut cache = GraphNames::default();
        let fixture = || {
            let mut g = Guest::new();
            for addr in [block.records, 0x20000] {
                g.map(addr, 0x1000, 0, Permissions::RW).unwrap();
            }
            for (i, value) in [3, 6, 9].into_iter().enumerate() {
                g.set_u32(block.records + i as u32 * block.stride, value)
                    .unwrap();
            }
            g
        };
        let mut a = fixture();
        let mut b = fixture();
        assert_eq!(cache.read_block(&mut a, block, len), Some(&[3, 6, 9][..]));
        a.set_u32(0x20008, 5).unwrap();
        assert_eq!(cache.read_block(&mut a, block, len), Some(&[3, 5, 9][..]));
        assert_eq!(cache.read_block(&mut b, block, len), Some(&[3, 6, 9][..]));
        assert_eq!(cache.read_block(&mut a, block, len), Some(&[3, 5, 9][..]));
        assert_eq!(a.write_watch_owners().len(), 1);
        a.set_u32(0x20008, 3).unwrap();
        assert_eq!(cache.read_block(&mut a, block, len), Some(&[3, 3, 9][..]));
        a.unmap(block.records, 0x1000).unwrap();
        a.map(block.records, 0x1000, 0x4000, Permissions::RW).unwrap();
        for (i, value) in [11, 12, 13].into_iter().enumerate() {
            a.set_u32(block.records + i as u32 * block.stride, value).unwrap();
        }
        assert_eq!(cache.read_block(&mut a, block, len), Some(&[11, 12, 13][..]));
    }

    #[test]
    fn a_staged_stack_alias_bypasses_the_warm_table() {
        use crate::sim_anim::manager;
        use runtime::CpuAbi;

        let mut g = Guest::new();
        let text = 0x1dd560;
        g.map(text, 0x63, 0x3000, Permissions::RX).unwrap();
        for va in [0x10000, 0x20000] {
            g.map(va, 0x1000, 0, Permissions::RW).unwrap();
        }
        g.map(0x30000, 0x1000, 0x4000, Permissions::RW).unwrap();
        let header = 0x10100;
        let records = 0x10080;
        g.set_u32(header, 3).unwrap();
        g.set_u32(header + 4, records).unwrap();
        g.set_u32(records, 3).unwrap();
        g.set_u32(records + 8, 6).unwrap();

        // The second stack aliases the names. Its first argument also
        // initializes the third record before the initial index build.
        let warm = 0x30100;
        let alias = 0x2008c;
        for sp in [warm, alias] {
            for (offset, word) in [(0, 0x40000), (4, header), (8, 6), (12, 8)] {
                g.set_u32(sp + offset, word).unwrap();
            }
        }
        let mut names = GraphNames::default();
        for (sp, expected) in [(warm, records + 8), (alias, 0)] {
            let mut cpu = CpuAbi {
                esp: sp,
                ebx: 17,
                esi: 2,
                ..Default::default()
            };
            assert!(manager::run_graph_record(&mut cpu, &mut g, &mut names).unwrap().is_some());
            assert_eq!(cpu.eax, expected);
        }
        // The pushes of EBX and ESI replace the first two keys.
        assert_eq!(g.u32(records).unwrap(), 2);
        assert_eq!(g.u32(records + 8).unwrap(), 17);
    }
}

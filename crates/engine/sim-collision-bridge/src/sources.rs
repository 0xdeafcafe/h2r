//! A generation for the bytes the BSP decoder reads. One physical page
//! subscription covers all cached BSPs and the projection constants. It
//! observes writes through any guest mapping of those bytes, and a written
//! page starts a new generation only when it changed a watched byte: the
//! constants sit in `.data` pages the game writes every tick.
use crate::bsp::Read;
use sim_collision::bsp::{Bsp, HEADER_BYTES, block};
use sim_collision::{Bail, layout};
use runtime::watch::CONTIGUOUS_BASE;
use runtime::{Guest, WatchId};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};

static REUSE: AtomicBool = AtomicBool::new(true);

/// A/B control for exact BSP revalidation across journal rounds.
pub fn set_journal_reuse(enabled: bool) {
    REUSE.store(enabled, Ordering::Relaxed);
}

pub(crate) fn reuse_journal(g: &Guest) -> bool {
    g.journaling() && REUSE.load(Ordering::Relaxed)
}

const OWNER: &str = "collision-bsp-sources";
// Bound the auxiliary address index even for a guest presenting fresh
// header addresses on every call. Resetting the generation only costs a decode.
const MAX_WATCHED_BSPS: usize = 1024;

struct Subscription {
    // The mapping proof can cross a live/alias boundary. The watch cannot.
    layout: u64,
    epoch: (u64, u64),
    id: WatchId,
    bsps: HashSet<u32>,
    /// The watched bytes as they were when watched, by physical address.
    /// The watch is a page's: the header, the constants and the blocks
    /// share their pages with data the game writes every tick, so a dirty
    /// page moves the generation only when one of these bytes changed.
    copies: Vec<(u32, Box<[u8]>)>,
}

impl Subscription {
    fn subscribe(g: &mut Guest) -> WatchId {
        for (id, owner) in g.write_watch_owners() {
            if owner == OWNER {
                g.unsubscribe_writes(id);
            }
        }
        g.subscribe_writes(OWNER)
    }

    /// At alias open/undo the watch loses its dirty history. Compare ALL
    /// bytes, including descriptors and constants, before retaining a
    /// decode. The caller established identical virtual-to-physical spans.
    fn revalidate(&mut self, g: &mut Guest, epoch: (u64, u64)) -> Result<bool, Bail> {
        let ram = g.physical_ram();
        if !self.copies.iter().all(|(pa, bytes)| {
            let start = *pa as usize;
            ram.get(start..start + bytes.len()) == Some(bytes.as_ref())
        }) {
            return Ok(false);
        }
        if self.epoch.0 != epoch.0 {
            // Different Guest. Arm its own watch before accepting the
            // revision. The original owner's watch is untouched.
            let id = Self::subscribe(g);
            for (pa, bytes) in &self.copies {
                g.watch_writes(id, CONTIGUOUS_BASE + *pa, bytes.len() as u32)
                    .map_err(|_| Bail::Fault)?;
            }
            self.id = id;
        }
        self.epoch = epoch;
        Ok(true)
    }

    /// Watch `[start, start + len)` and keep a copy of its bytes.
    fn watch(&mut self, g: &mut Guest, start: u32, len: u32) -> Result<(), Bail> {
        // watch_virtual_read validates the whole non-wrapping virtual read
        // and subscribes each backing physical span.
        g.watch_virtual_read(self.id, start, len as usize)
            .map_err(|_| Bail::Fault)?;
        let ram = g.physical_ram();
        for (pa, n) in physical_spans(g, start, len).ok_or(Bail::Fault)? {
            let bytes = ram.get(pa as usize..(pa + n) as usize).ok_or(Bail::Fault)?;
            self.copies.push((pa, bytes.into()));
        }
        Ok(())
    }

    /// Drain the watch: true when a byte of a copy changed in a page
    /// written since the last drain.
    fn changed(&self, g: &mut Guest) -> Result<bool, Bail> {
        if !g.has_dirty(self.id) {
            return Ok(false);
        }
        let dirty = g.take_dirty(self.id).map_err(|_| Bail::Fault)?;
        let ram = g.physical_ram();
        Ok(self.copies.iter().any(|(pa, bytes)| {
            let (lo, hi) = (u64::from(*pa), u64::from(*pa) + bytes.len() as u64);
            dirty.iter().any(|d| {
                let start = u64::from(d.addr - CONTIGUOUS_BASE);
                let (from, to) = (lo.max(start), hi.min(start + u64::from(d.len)));
                from < to
                    && ram.get(from as usize..to as usize)
                        != bytes.get((from - lo) as usize..(to - lo) as usize)
            })
        }))
    }
}

/// The physical spans behind virtual `[addr, addr + len)`, mapping by
/// mapping; None when a byte is unmapped.
fn physical_spans(g: &Guest, addr: u32, len: u32) -> Option<Vec<(u32, u32)>> {
    let maps = g.mappings();
    let mut i = maps.partition_point(|m| m.virtual_start <= addr).checked_sub(1)?;
    let (mut at, end) = (u64::from(addr), u64::from(addr) + u64::from(len));
    let mut out = Vec::new();
    while at < end {
        let m = maps.get(i)?;
        let start = u64::from(m.virtual_start);
        let stop = start + u64::from(m.len);
        if at < start || at >= stop {
            return None;
        }
        let n = end.min(stop) - at;
        out.push(((u64::from(m.physical_start) + at - start) as u32, n as u32));
        at += n;
        i += 1;
    }
    Some(out)
}

#[derive(Default)]
struct Sources {
    active: Option<Subscription>,
    generation: u64,
}

impl Sources {
    fn revision(&mut self, g: &mut Guest, addr: u32) -> Result<(u64, u64), Bail> {
        self.revision_with(g, addr, REUSE.load(Ordering::Relaxed))
    }

    fn revision_with(&mut self, g: &mut Guest, addr: u32, reuse: bool) -> Result<(u64, u64), Bail> {
        let epoch = g.write_watch_epoch();
        let layout = if reuse { g.journal_layout() } else { epoch.0 };
        let reset = match &mut self.active {
            None => true,
            Some(s) if s.layout != layout => true,
            Some(s) if s.bsps.len() >= MAX_WATCHED_BSPS && !s.bsps.contains(&addr) => true,
            Some(s) if s.epoch == epoch => s.changed(g)?,
            Some(s) => !reuse || !s.revalidate(g, epoch)?,
        };
        if reset {
            self.generation += 1;
            self.active = Some(Subscription {
                layout,
                epoch,
                id: Subscription::subscribe(g),
                bsps: HashSet::new(),
                copies: Vec::new(),
            });
        }
        let s = self.active.as_mut().expect("source subscription installed");
        if !s.bsps.contains(&addr) {
            // A failed validation never enters the index, so an edited
            // header can recover even when no decode was admitted.
            let header = Bsp::read_header(&Read(&*g, (0, 0)), addr)?;
            Bsp::essential_bytes(&header)?;
            let blocks = block::STRIDE
                .into_iter()
                .enumerate()
                .map(|(i, stride)| (header[2 * i + 1], header[2 * i] * stride));
            let fixed = [
                (addr, HEADER_BYTES),
                (layout::ZERO, 4),
                (layout::PROJECTION, 36),
            ];
            for (start, len) in fixed.into_iter().chain(blocks) {
                if len != 0 {
                    s.watch(g, start, len)?;
                }
            }
            s.bsps.insert(addr);
        }
        Ok((layout, self.generation))
    }
}

const MOPP_OWNER: &str = "collision-mopp-sources";
const MAX_WATCHED_MOPPS: usize = 1024;

struct MoppSubscription {
    epoch: (u64, u64),
    id: WatchId,
    // Largest watched span at this address and the generation its size was checked in.
    codes: HashMap<u32, (u32, u64)>,
}

/// A generation for the bytes under the MOPP programs the box query
/// names. A program's reference count (`+0x24`) shares its page and moves
/// whenever the engine wraps the code in a shape, so a write here does not
/// drop the decoded trees: it moves the generation, and the world compares
/// each held program's bytes with the guest's again before using it.
#[derive(Default)]
struct MoppSources {
    active: Option<MoppSubscription>,
    generation: u64,
}

impl MoppSources {
    fn revision(&mut self, g: &mut Guest, code: u32) -> Result<u64, Bail> {
        let epoch = g.write_watch_epoch();
        let reset = self.active.as_ref().is_none_or(|s| {
            s.epoch != epoch
                || (s.codes.len() >= MAX_WATCHED_MOPPS && !s.codes.contains_key(&code))
        });
        if reset {
            for (id, owner) in g.write_watch_owners() {
                if owner == MOPP_OWNER {
                    g.unsubscribe_writes(id);
                }
            }
            self.generation += 1;
            self.active = Some(MoppSubscription {
                epoch,
                id: g.subscribe_writes(MOPP_OWNER),
                codes: HashMap::new(),
            });
        }
        let id = self.active.as_ref().expect("mopp subscription installed").id;
        if g.has_dirty(id) {
            g.take_dirty(id).map_err(|_| Bail::Fault)?;
            self.generation += 1;
        }
        let s = self.active.as_mut().expect("mopp subscription installed");
        let previous = s.codes.get(&code).copied();
        if previous.is_none_or(|(_, generation)| generation != self.generation) {
            let header = sim_collision::mopp::Header::read(&Read(&*g, (0, 0)), code)?;
            let watched = previous.map_or(0, |(size, _)| size);
            if header.size > watched {
                g.watch_virtual_read(s.id, code, header.size as usize)
                    .map_err(|_| Bail::Fault)?;
            }
            s.codes.insert(code, (watched.max(header.size), self.generation));
        }
        Ok(self.generation)
    }
}

/// The version entry F passes to `CollisionWorld::mopp`.
pub(super) fn mopp_revision(g: &mut Guest, code: u32) -> Result<u64, Bail> {
    static SOURCES: LazyLock<Mutex<MoppSources>> = LazyLock::new(Mutex::default);
    SOURCES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .revision(g, code)
}

/// The Guest guard excludes a write between arming/checking these pages
/// and gathering or committing the call. The token travels with the
/// reader, so switching Guests on another executor cannot relabel it.
///
/// A wide BSP's name (docs/engine/wide-geometry.md) answers from host
/// memory that no guest write reaches: it reads as immutable, `(0, 0)`,
/// and arms no watch.
pub(super) fn revision(g: &mut Guest, addr: u32) -> Result<(u64, u64), Bail> {
    if sim_collision::wide_level::named(addr).is_some() {
        return Ok((0, 0));
    }
    static SOURCES: LazyLock<Mutex<Sources>> = LazyLock::new(Mutex::default);
    SOURCES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .revision(g, addr)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bsp::{location, point_to_leaf};
    use sim_collision::bsp::NONE;
    use sim_collision::synth::{Builder, SOLID, leaf};
    use sim_collision::{CollisionWorld, Entry};
    use runtime::{CpuAbi, guest::Permissions};
    use sim_core::Epoch;

    #[test]
    fn journal_seats_keep_an_unchanged_decode_and_recheck_both_sides_of_undo() {
        use runtime::{Dispatch, Runtime, executor::SecondExecutor};

        const BSP: u32 = 0x10_000;
        const ALIAS: u32 = 0x20_000;
        static EPOCH: Epoch = Epoch::new();
        let mut g = Guest::new();
        g.map(BSP, 0x1000, 0, Permissions::RW).unwrap();
        g.map(ALIAS, 0x1000, 0, Permissions::RW).unwrap();
        g.map(layout::PROJECTION, 36, 0x1000, Permissions::RW).unwrap();
        g.map(layout::ZERO, 4, 0x2000, Permissions::RW).unwrap();
        let mut b = Builder::default();
        b.planes.push([1.0, 0.0, 0.0, 0.0]);
        b.nodes.push((0, leaf(0), SOLID));
        b.leaves.push((0, 0, 0));
        b.write(BSP, |at, bytes| g.write_bytes(at, bytes, 1).unwrap());
        let plane = g.u32(BSP + (8 * block::PLANES + 4) as u32).unwrap();
        let distance = ALIAS + (plane - BSP) + 12;
        let main = Runtime::new(g, Dispatch::default());
        let mut exec = SecondExecutor::new(&main, |_, _| false);
        for reuse in [false, true] {
            let world = CollisionWorld::new(&EPOCH);
            let mut sources = Sources::default();
            let mut decode = |g: &mut Guest| {
                let token = sources.revision_with(g, BSP, reuse).unwrap();
                let read = Read(&*g, token);
                world.bsp(&read, BSP, || crate::bsp::consts(&read))
                    .unwrap()
                    .point_to_leaf(0, [0.5f32.to_bits(), 0, 0])
                    .unwrap()
            };
            let original = decode(&mut main.memory());
            for _ in 0..4 {
                let _alias = exec.alias(&main).unwrap();
                let mut seat = exec.runtime().memory();
                seat.set_u32(ALIAS + 0xff0, 1).unwrap();
                assert_eq!(decode(&mut seat), original);
            }
            assert_eq!(decode(&mut main.memory()), original);
            assert_eq!(world.stats().decodes, if reuse { 1 } else { 6 });

            let _alias = exec.alias(&main).unwrap();
            assert_eq!(decode(&mut exec.runtime().memory()), original);
            exec.runtime().memory().set_u32(distance, 1f32.to_bits()).unwrap();
            let changed = decode(&mut exec.runtime().memory());
            assert_ne!(changed, original);
            exec.undo();
            assert_eq!(decode(&mut exec.runtime().memory()), original);
            drop(_alias);
            // No collision query in the live Guest before the next alias.
            main.memory().set_u32(distance, 1f32.to_bits()).unwrap();
            let _alias = exec.alias(&main).unwrap();
            assert_eq!(decode(&mut exec.runtime().memory()), changed);
            drop(_alias);
            assert_eq!(decode(&mut main.memory()), changed);
            main.memory().set_u32(distance, 0).unwrap();
            assert_eq!(decode(&mut main.memory()), original);
        }
    }

    #[test]
    fn growing_a_mopp_watches_its_new_tail_even_after_another_query() {
        use sim_collision::mopp::{HEADER_BYTES, SIZE};
        let code = 0x10000;
        let other = code + 0x2000;
        let alias = 0x20000;
        let mut g = Guest::new();
        g.map(code, 0x3000, 0, Permissions::RW).unwrap();
        g.map(alias, 0x1000, 0x1000, Permissions::RW).unwrap();
        for at in [code, other] {
            g.set_u32(at + SIZE, HEADER_BYTES + 1).unwrap();
        }
        let mut sources = MoppSources::default();
        let first = sources.revision(&mut g, code).unwrap();
        sources.revision(&mut g, other).unwrap();
        g.set_u32(code + SIZE, 0x1010).unwrap();
        // This lookup consumes the dirty notification for the changed header.
        let grown = sources.revision(&mut g, other).unwrap();
        assert_ne!(first, grown);
        assert_eq!(grown, sources.revision(&mut g, code).unwrap());
        g.set_u8(alias + 0x0f, 1).unwrap();
        assert_ne!(grown, sources.revision(&mut g, code).unwrap());
    }

    #[test]
    fn decode_constants_are_watched_and_incomplete_subscriptions_retry() {
        const BSP: u32 = 0x10_000;
        let mut g = Guest::new();
        g.map(BSP, HEADER_BYTES, 0, Permissions::RW).unwrap();
        g.map(layout::PROJECTION, 36, 0x1000, Permissions::RW)
            .unwrap();
        g.map(layout::ZERO, 4, 0x2000, Permissions::RW).unwrap();
        let mut sources = Sources::default();
        let first = sources.revision(&mut g, BSP).unwrap();
        assert_eq!(first, sources.revision(&mut g, BSP).unwrap());
        g.set_u32(layout::ZERO, (-0.0f32).to_bits()).unwrap();
        let second = sources.revision(&mut g, BSP).unwrap();
        assert_ne!(first, second);
        g.set_u16(layout::PROJECTION, 2).unwrap();
        let third = sources.revision(&mut g, BSP).unwrap();
        assert_ne!(second, third);

        // A temporarily unreadable node block must be retried even though
        // neither the virtual layout nor the header address changes.
        g.set_u32(BSP, 1).unwrap();
        g.set_u32(BSP + 4, 0x70_000).unwrap();
        assert_eq!(sources.revision(&mut g, BSP), Err(Bail::Fault));
        g.set_u32(BSP, 0).unwrap();
        assert_ne!(sources.revision(&mut g, BSP).unwrap(), third);
    }

    /// The game writes the globals beside the decode constants every tick:
    /// a write to a watched page that leaves the watched bytes alone keeps
    /// the generation (and so the decoded BSPs), through any alias.
    #[test]
    fn a_write_beside_the_watched_bytes_keeps_the_generation() {
        const BSP: u32 = 0x10_000;
        const ALIAS: u32 = 0x20_000;
        let mut g = Guest::new();
        g.map(BSP, HEADER_BYTES, 0, Permissions::RW).unwrap();
        // The constants' page, and a second view of all of it.
        g.map(layout::PROJECTION, 36, 0x1000, Permissions::RW).unwrap();
        g.map(layout::ZERO, 4, 0x1100, Permissions::RW).unwrap();
        g.map(ALIAS, 0x1000, 0x1000, Permissions::RW).unwrap();
        let mut sources = Sources::default();
        let first = sources.revision(&mut g, BSP).unwrap();
        g.set_u32(ALIAS + 0x80, 7).unwrap();
        g.set_u32(layout::ZERO, 0).unwrap();
        assert_eq!(first, sources.revision(&mut g, BSP).unwrap(), "unchanged bytes");
        g.set_u32(ALIAS + 0x104, 7).unwrap();
        assert_eq!(first, sources.revision(&mut g, BSP).unwrap(), "past ZERO");
        g.set_u8(ALIAS + 0x23, 1).unwrap();
        let second = sources.revision(&mut g, BSP).unwrap();
        assert_ne!(first, second, "PROJECTION's last byte through the alias");
        g.set_u8(ALIAS + 0x101, 1).unwrap();
        assert_ne!(second, sources.revision(&mut g, BSP).unwrap(), "ZERO through the alias");
    }

    #[test]
    fn a_warm_point_walk_observes_aliased_edits_and_relocated_planes() {
        const BSP: u32 = 0x10_000;
        const ALIAS: u32 = 0x20_000;
        const QUERY: u32 = 0x30_000;
        const STACK: u32 = QUERY + 0x1800;
        const OTHER_PLANE: u32 = QUERY + 0x2200;
        static EPOCH: Epoch = Epoch::new();
        let world = CollisionWorld::new(&EPOCH);
        let mut g = Guest::new();
        g.map(BSP, 0x1000, 0, Permissions::RW).unwrap();
        g.map(ALIAS, 0x1000, 0, Permissions::RW).unwrap();
        g.map(QUERY, 0x3000, 0x1000, Permissions::RW).unwrap();
        g.map(layout::PROJECTION, 36, 0x4000, Permissions::RW)
            .unwrap();
        g.map(layout::ZERO, 4, 0x5000, Permissions::RW).unwrap();
        g.map(layout::BSP_INDEX, 2, 0x6000, Permissions::RW)
            .unwrap();
        g.map(layout::STRUCTURE_BSP, 4, 0x7000, Permissions::RW)
            .unwrap();
        let mut b = Builder::default();
        b.planes.push([1.0, 0.0, 0.0, 0.0]);
        b.nodes.push((0, leaf(0), SOLID));
        b.leaves.push((0, 0, 0));
        b.write(BSP, |at, bytes| g.write_bytes(at, bytes, 1).unwrap());
        g.set_u32(QUERY, 1.0f32.to_bits()).unwrap();
        let cpu = CpuAbi {
            ecx: BSP,
            edx: QUERY,
            esp: STACK,
            esi: QUERY + 32,
            mxcsr: 0x1fa0,
            ..CpuAbi::default()
        };
        let point = |g: &mut Guest| {
            let mut c = cpu;
            assert!(point_to_leaf(&mut c, g, &world).unwrap().is_some());
            c.eax
        };
        assert_eq!(point(&mut g), NONE);
        let plane_field = BSP + (8 * block::PLANES + 4) as u32;
        let plane = g.u32(plane_field).unwrap();
        g.set_u32(ALIAS + (plane - BSP) + 12, 2.0f32.to_bits())
            .unwrap();
        assert_eq!(point(&mut g), 0);
        // The descriptor moves to a different physical page. Future writes
        // there must be watched as well as the edit that moved the pointer.
        g.set_u32(OTHER_PLANE, 1.0f32.to_bits()).unwrap();
        g.set_u32(plane_field, OTHER_PLANE).unwrap();
        assert_eq!(point(&mut g), NONE);
        g.set_u32(OTHER_PLANE + 12, 3.0f32.to_bits()).unwrap();
        assert_eq!(point(&mut g), 0);
        g.set_u32(OTHER_PLANE + 12, 0).unwrap();

        // B's active solid path elides one call to A. The inactive and
        // declined paths must leave A's histogram alone.
        g.set_u16(layout::BSP_INDEX, 3).unwrap();
        g.set_u32(layout::STRUCTURE_BSP, BSP).unwrap();
        let mut active = cpu;
        assert!(location(&mut active, &mut g, &world).unwrap().is_some());
        // Rounding down: an environment the walk does not run.
        let mut declined = CpuAbi {
            mxcsr: 0x3f80,
            ..cpu
        };
        assert!(location(&mut declined, &mut g, &world).unwrap().is_none());
        g.set_u16(layout::BSP_INDEX, u16::MAX).unwrap();
        let mut inactive = cpu;
        assert!(location(&mut inactive, &mut g, &world).unwrap().is_some());
        let stats = world.stats();
        let entry = &stats.entries[Entry::PointToLeaf as usize];
        assert_eq!(entry.mxcsr[&cpu.mxcsr], 1);
        assert_eq!(entry.x87_control[&cpu.x87.control], 1);
        assert_eq!(
            g.write_watch_owners()
                .iter()
                .filter(|(_, owner)| *owner == OWNER)
                .count(),
            1
        );
    }
}

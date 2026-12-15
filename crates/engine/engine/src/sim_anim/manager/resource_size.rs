//! The animation cache's size (docs/engine/sim-anim/animation-cache.md).
//!
//! `0x123230(stack mode)` carves the cache's data store from the top of the
//! physical arena at the current depth when the memory mode changes, and
//! sizes the cache's page allocator (`0x13d8b0`) to it. [`Limits::RETAIL`]
//! is retail's pair: 4 MiB (`0x800` pages of `0x800` bytes) for mode 1 and
//! below, 3 MiB (`0x600` pages) for modes 2 to 5. The body here is retail's
//! carve, register for register, at those limits.
//!
//! The mode store is carved before a map's tags load, so it cannot know the
//! map. [`fit_to_map`] runs after the map's tags are in and before the pool
//! takes the arena's free pages (`0x12c1e0`): when the loaded map has an
//! animation resource larger than the mode store holds, it carves a store
//! of [`Limits::fit`]'s size at the map's arena depth, which the map's
//! teardown pops with the rest of the map's carves. A map whose resources
//! fit keeps (or gets back) the mode store, so a retail map sees retail's
//! pages, evictions and returned addresses.
use super::*;
use crate::sim_native::sub_flags;
use crate::sim_physics::logic;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// `[0x4e3b54]`: the cache's page allocator (the lruv record `0x13d170` builds).
const CACHE: u32 = 0x004e_3b54;
/// `[0x4e3b50]`: the data store's base, virtual.
const DATA: u32 = 0x004e_3b50;
/// `[0x4e3b58]`: the mode store's bytes.
const SIZE: u32 = 0x004e_3b58;
/// `[0x4e3b5c]`: the mode store's pages.
const PAGES: u32 = 0x004e_3b5c;
/// The arena's stack depth (`map::arena::cursors`, one word before the bounds).
const DEPTH: u32 = 0x004e_6420;
/// The depth-0 low cursor; depth `d` is `+ 4 * d`.
const LOW: u32 = 0x004e_642c;
/// The depth-0 high cursor; depth `d` is `+ 4 * d`.
const HIGH: u32 = 0x004e_6440;
/// The deepest depth the cursor table has room for (`0x4e642c..0x4e6440`).
const MAX_DEPTH: u32 = 4;
/// `XPhysicalProtect(base, bytes, protect)`, stdcall.
const PROTECT: u32 = 0x002d_15da;
/// `0x13d8b0(eax allocator, stack pages)`: frees entries past the new page
/// count and stores it at `+0x30` (a Rust entry, `sim_bridge::sim_page_pool`).
const RESIZE: u32 = guest_layout::points::PAGE_POOL_RESIZE.base;
/// The allocator's page count.
const ALLOCATOR_PAGES: u32 = 0x30;
/// The allocator's entry array (a datum array of `0x18`-byte entries).
const ALLOCATOR_ENTRIES: u32 = 0x64;
/// A datum array's active count.
const ACTIVE: u32 = 0x3c;
/// The contiguous alias: physical `p` is virtual `p | ALIAS`.
const ALIAS: u32 = 0x8000_0000;

/// `log2` of a page: `0x123180` builds the allocator with shift `0xb`.
pub const PAGE_SHIFT: u32 = 11;
/// A page of the store.
pub const PAGE: u32 = 1 << PAGE_SHIFT;
/// The carve's rounding (`0x123273..0x12328d`).
pub const CARVE: u32 = 0x1000;

pub const GUEST_CALLS: &[u32] = &[PROTECT, RESIZE];

pub(super) const BODIES: &[Body] = &[body!(0x123230, 0x1232d4, &[0x1232b5], size)];

/// The cache's bytes in each memory mode: `0x123230`'s two arms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Mode 1 and below (`jle` at `0x123242`).
    pub first: u32,
    /// Modes 2 to 5.
    pub other: u32,
}

impl Limits {
    pub const RETAIL: Limits = Limits { first: 0x40_0000, other: 0x30_0000 };

    /// The arm for `mode`, as `cmp [esp+4],1; jle` picks it.
    pub const fn bytes(self, mode: i32) -> u32 {
        if mode <= 1 { self.first } else { self.other }
    }

    /// The allocator's page count for a store of `bytes`.
    pub const fn pages(bytes: u32) -> u32 {
        bytes >> PAGE_SHIFT
    }

    /// The limits for a map whose largest animation resource is `largest`
    /// bytes: each arm that holds it as it is stays retail's, and an arm
    /// that does not grows by the resource, rounded up to a carve, so the
    /// resource has its room and retail's whole store stays beside it.
    pub fn fit(largest: u32) -> Limits {
        Limits { first: fit_arm(Self::RETAIL.first, largest), other: fit_arm(Self::RETAIL.other, largest) }
    }
}

/// One arm of [`Limits::fit`]: `arm` when `largest` fits its pages (the
/// allocator `0x13d370` rounds a request up to whole pages), else `arm`
/// plus `largest` rounded up to a carve. Saturates at the page-aligned top
/// of the address space, which no arena reaches.
pub fn fit_arm(arm: u32, largest: u32) -> u32 {
    let need = u64::from(largest).div_ceil(u64::from(PAGE));
    if need <= u64::from(Limits::pages(arm)) {
        return arm;
    }
    let extra = u64::from(largest).next_multiple_of(u64::from(CARVE));
    (u64::from(arm) + extra).min(u64::from(u32::MAX & !(CARVE - 1))) as u32
}

/// The mode store `0x123230` carved: its virtual base and pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Home {
    base: u32,
    pages: u32,
}

/// The current mode store, set by each `0x123230`. A snapshot loaded into a
/// fresh process has none until the next mode change; [`fit_to_map`] then
/// carves a retail-sized store at the map depth.
static HOME: Mutex<Option<Home>> = Mutex::new(None);

fn set_home(home: Option<Home>) {
    *HOME.lock().unwrap_or_else(|e| e.into_inner()) = home;
}

fn home() -> Option<Home> {
    *HOME.lock().unwrap_or_else(|e| e.into_inner())
}

/// `0x123230(stack mode)`: with an allocator, carve the mode's store from
/// the arena's high cursor at the current depth (none when it would cross
/// the low cursor), protect it read-write and tail-jump into the
/// allocator's resize with the mode's pages.
fn size(c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32) -> sim_native::Result {
    match pc {
        0x123230 => {
            c.eax = g.u32(CACHE)?;
            logic(c, c.eax, 1 << 31);
            if c.eax == 0 {
                return g.ret(c, 4);
            }
            let mode = g.u32(at(c.esp, 4))?;
            sub_flags(c, mode, 1, 32);
            let limits = Limits::RETAIL;
            c.eax = limits.bytes(mode as i32);
            g.set_u32(PAGES, Limits::pages(c.eax))?;
            c.edx = g.u32(DEPTH)?;
            push(c, g, c.ebx)?;
            c.ebx = g.u32(at(LOW, c.edx.wrapping_shl(2)))?;
            push(c, g, c.esi)?;
            c.ecx = c.eax.wrapping_add(CARVE - 1);
            push(c, g, c.edi)?;
            g.set_u32(SIZE, c.eax)?;
            c.edi = at(HIGH, c.edx.wrapping_shl(2));
            c.eax = g.u32(c.edi)?;
            c.ecx &= !(CARVE - 1);
            c.eax = c.eax.wrapping_sub(c.ecx);
            c.esi = 0;
            sub_flags(c, c.eax, c.ebx, 32);
            if (c.eax as i32) < (c.ebx as i32) {
                return finish(c, g);
            }
            logic(c, c.eax, 1 << 31);
            g.set_u32(c.edi, c.eax)?;
            c.esi = c.eax;
            if c.eax == 0 {
                return finish(c, g);
            }
            c.eax |= ALIAS;
            logic(c, c.eax, 1 << 31);
            c.esi = c.eax;
            push(c, g, 4)?;
            push(c, g, c.ecx)?;
            push(c, g, c.esi)?;
            g.call(c, PROTECT, 0x1232b5)
        }
        0x1232b5 => finish(c, g),
        _ => Err(bad(pc)),
    }
}

/// `0x1232b5`: publish the base, restore, and hand the pages to the resize.
fn finish(c: &mut CpuAbi, g: &mut Bus<'_>) -> sim_native::Result {
    c.eax = g.u32(PAGES)?;
    c.edi = pop(c, g)?;
    g.set_u32(DATA, c.esi)?;
    set_home((c.esi != 0).then_some(Home { base: c.esi, pages: c.eax }));
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    g.set_u32(at(c.esp, 4), c.eax)?;
    c.eax = g.u32(CACHE)?;
    Ok(TransferAbi::jump(RESIZE))
}

/// The tag group of an animation graph, as the tag index stores it.
const JMAD: u32 = u32::from_be_bytes(*b"jmad");
/// A graph's resource block: count at `+0xac`, address at `+0xb0`.
const GRAPH_RESOURCES: u32 = 0xac;
/// A resource record (`0x14` bytes): `+4` its size.
const RESOURCE_STRIDE: u32 = 0x14;
const RESOURCE_SIZE: u32 = 4;
/// More tags or resources than this is not a loaded map's index.
const MAX_TAGS: u32 = 0x1_0000;
const MAX_RESOURCES: u32 = 0x1_0000;

/// The largest animation resource of the loaded map: the walk over the tag
/// index (`[TAG_INDEX]` `+0x18` the count, `[TAG_ENTRIES]` `0x10` each: group,
/// datum, address, size) and each graph's resource block. `None` when the
/// index cannot be read or names no resource.
pub fn largest_resource(read: impl Fn(u32) -> Option<u32>) -> Option<u32> {
    use guest_layout::tags::{TAG_ENTRIES_GLOBAL, TAG_INDEX_GLOBAL, entry_layout, index_layout};
    let index = read(TAG_INDEX_GLOBAL)?;
    let count = read(index.wrapping_add(index_layout::TAG_COUNT))?;
    let entries = read(TAG_ENTRIES_GLOBAL)?;
    if index == 0 || entries == 0 || count > MAX_TAGS {
        return None;
    }
    let mut largest = None;
    for i in 0..count {
        let entry = entries.wrapping_add(i * entry_layout::STRIDE);
        if read(entry.wrapping_add(entry_layout::GROUP)) != Some(JMAD) {
            continue;
        }
        let Some(graph) = read(entry.wrapping_add(entry_layout::ADDRESS)).filter(|&a| a != 0) else { continue };
        let (Some(n), Some(block)) = (read(graph.wrapping_add(GRAPH_RESOURCES)), read(graph.wrapping_add(GRAPH_RESOURCES + 4)))
        else {
            continue;
        };
        if n > MAX_RESOURCES || block == 0 {
            continue;
        }
        for j in 0..n {
            if let Some(size) = read(block.wrapping_add(j * RESOURCE_STRIDE + RESOURCE_SIZE)) {
                largest = largest.max(Some(size));
            }
        }
    }
    largest
}

/// What [`fit_to_map`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// No allocator (no memory mode yet).
    Off,
    /// The mode store holds the map: retail's store and pages.
    Retail,
    /// Back on the mode store after a map that needed more.
    Restored,
    /// A store of `bytes` carved at the map depth, at virtual `base`.
    Grown { base: u32, bytes: u32 },
    /// The allocator still holds entries: left as it is.
    Busy,
    /// The map depth's free pages cannot hold `bytes`: left as it is.
    NoRoom { bytes: u32 },
}

static BUSY_LOGGED: AtomicBool = AtomicBool::new(false);
static ROOM_LOGGED: AtomicBool = AtomicBool::new(false);
static UNKNOWN_HOME_LOGGED: AtomicBool = AtomicBool::new(false);

fn once(flag: &AtomicBool) -> bool {
    !flag.swap(true, Relaxed)
}

/// Size the cache to the map just loaded. Called after `0x1233a0` turns
/// the cache on (the map's tags are in, the request and placed arrays are
/// reset, the allocator was emptied by the last map's `0x1233f0`) and
/// before `0x12c1e0` gives the arena's free pages to the pool.
///
/// The allocator is resized by storing its page count: with no live entry
/// `0x13d8b0` frees nothing and does only that store. The new store is not
/// protected: the arena is allocated read-write (`push 4` at `0x12b403`),
/// and the pages the map depth hands out are read-write in every carve
/// that leaves them free.
pub fn fit_to_map(g: &mut runtime::Guest) -> Result<Fit, GuestFault> {
    let cache = g.u32(CACHE)?;
    if cache == 0 {
        return Ok(Fit::Off);
    }
    let arm = g.u32(SIZE)?;
    let arm_pages = g.u32(PAGES)?;
    let largest = largest_resource(|a| g.u32(a).ok()).unwrap_or(0);
    let bytes = fit_arm(arm, largest);
    let entries = g.u32(at(cache, ALLOCATOR_ENTRIES))?;
    if g.u32(at(entries, ACTIVE))? != 0 {
        if once(&BUSY_LOGGED) {
            logging::warn!(target: "anim_cache", "the animation cache holds entries at map start; its size is left at {arm:#x} bytes");
        }
        return Ok(Fit::Busy);
    }
    let base = g.u32(DATA)?;
    let depth = g.u32(DEPTH)?.min(MAX_DEPTH);
    let low = g.u32(at(LOW, depth * 4))?;
    let high_at = at(HIGH, depth * 4);
    let high = g.u32(high_at)?;
    if bytes == arm {
        match home() {
            Some(h) if base == h.base || base == 0 => return Ok(Fit::Retail),
            Some(h) => {
                g.set_u32(DATA, h.base)?;
                g.set_u32(at(cache, ALLOCATOR_PAGES), h.pages)?;
                return Ok(Fit::Restored);
            }
            // A base above the high cursor is still carved: the mode store.
            None if base == 0 || (base & !ALIAS) >= high || (base & !ALIAS) < low => return Ok(Fit::Retail),
            None => {
                if once(&UNKNOWN_HOME_LOGGED) {
                    logging::warn!(target: "anim_cache", "the animation cache's mode store is not known (a loaded snapshot); a retail-sized store is carved per map, at other addresses than retail's");
                }
            }
        }
    }
    let carve = bytes.next_multiple_of(CARVE);
    let top = high.wrapping_sub(carve);
    if (top as i32) < (low as i32) || top == 0 || carve > high {
        if once(&ROOM_LOGGED) {
            logging::warn!(target: "anim_cache", "no room at the map depth for a {bytes:#x}-byte animation cache ({:#x} free); the map's largest animation resource ({largest:#x} bytes) will not load", high.wrapping_sub(low));
        }
        return Ok(Fit::NoRoom { bytes });
    }
    g.set_u32(high_at, top)?;
    let base = top | ALIAS;
    g.set_u32(DATA, base)?;
    let pages = if bytes == arm { arm_pages } else { Limits::pages(bytes) };
    g.set_u32(at(cache, ALLOCATOR_PAGES), pages)?;
    Ok(Fit::Grown { base, bytes })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn retail_limits_are_retail_carves_and_pages() {
        assert_eq!(Limits::RETAIL.bytes(1), 0x40_0000);
        assert_eq!(Limits::RETAIL.bytes(0), 0x40_0000);
        assert_eq!(Limits::RETAIL.bytes(2), 0x30_0000);
        assert_eq!(Limits::RETAIL.bytes(5), 0x30_0000);
        assert_eq!(Limits::pages(Limits::RETAIL.first), 0x800);
        assert_eq!(Limits::pages(Limits::RETAIL.other), 0x600);
    }

    #[test]
    fn a_map_whose_resources_fit_keeps_retail_limits() {
        assert_eq!(Limits::fit(0), Limits::RETAIL);
        assert_eq!(Limits::fit(0x9cd8), Limits::RETAIL);
        assert_eq!(Limits::fit(0x30_0000), Limits::RETAIL);
        // Fits the first arm only: the other grows.
        let l = Limits::fit(0x30_0001);
        assert_eq!(l.first, 0x40_0000);
        assert_eq!(l.other, 0x30_0000 + 0x30_1000);
    }

    #[test]
    fn a_graph_larger_than_the_cache_gets_its_room_and_retails_beside_it() {
        // The Spartan's one resource.
        let l = Limits::fit(0x40_75d0);
        assert_eq!(l.first, 0x40_0000 + 0x40_8000);
        assert_eq!(l.other, 0x30_0000 + 0x40_8000);
        for arm in [l.first, l.other] {
            assert_eq!(arm % CARVE, 0);
            let resource_pages = 0x40_75d0u32.div_ceil(PAGE);
            assert!(Limits::pages(arm) >= resource_pages + 0x600);
        }
    }

    const INDEX: u32 = 0x0055_0000;
    const ENTRIES: u32 = 0x0055_1000;

    fn index(tags: &[(u32, u32)]) -> HashMap<u32, u32> {
        use guest_layout::tags::{TAG_ENTRIES_GLOBAL, TAG_INDEX_GLOBAL, index_layout};
        let mut m = HashMap::new();
        m.insert(TAG_INDEX_GLOBAL, INDEX);
        m.insert(INDEX + index_layout::TAG_COUNT, tags.len() as u32);
        m.insert(TAG_ENTRIES_GLOBAL, ENTRIES);
        for (i, &(group, address)) in tags.iter().enumerate() {
            m.insert(ENTRIES + i as u32 * 16, group);
            m.insert(ENTRIES + i as u32 * 16 + 8, address);
        }
        m
    }

    fn graph(m: &mut HashMap<u32, u32>, at: u32, sizes: &[u32]) {
        let block = at + 0x1000;
        m.insert(at + 0xac, sizes.len() as u32);
        m.insert(at + 0xb0, block);
        for (j, &s) in sizes.iter().enumerate() {
            m.insert(block + j as u32 * 0x14 + 4, s);
        }
    }

    #[test]
    fn the_largest_resource_is_over_every_graph_and_no_other_group() {
        let hlmt = u32::from_be_bytes(*b"hlmt");
        let mut m = index(&[(JMAD, 0x8060_0000), (hlmt, 0x8061_0000), (JMAD, 0x8062_0000)]);
        graph(&mut m, 0x8060_0000, &[0x7ff0, 0x200]);
        graph(&mut m, 0x8061_0000, &[0x90_0000]);
        graph(&mut m, 0x8062_0000, &[0x40_75d0]);
        assert_eq!(largest_resource(|a| m.get(&a).copied()), Some(0x40_75d0));
    }

    #[test]
    fn no_index_or_no_graph_is_no_resource() {
        assert_eq!(largest_resource(|_| None), None);
        let m = index(&[(u32::from_be_bytes(*b"bitm"), 0x8060_0000)]);
        assert_eq!(largest_resource(|a| m.get(&a).copied()), None);
    }
}

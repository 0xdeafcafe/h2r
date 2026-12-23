//! Physical availability comes from Runtime (`Guest::find_free_physical`),
//! which counts every mapping and physical reservation, so image pages, DATA
//! exports, stacks, aliases and reserved arenas are never handed out twice.
//! Contiguous requests bounded by a reservation (Halo 2's title arena) are
//! mapped onto it with `Guest::map_reserved`.
use crate::ord;
use crate::{
    Action,
    abi::{Args, Value},
    status::{self, NtStatus},
};
use runtime::{
    Guest, GuestFault,
    guest::{Access, MapError, Mapping, PAGE_SIZE, Permissions, RAM_SIZE, ReservationId},
};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

/// Guest virtual range reserved for HLE-owned memory (first user: the Bink
/// movie arena). No kernel allocator places anything here, and fixed
/// NtAllocateVirtualMemory requests into it fail with
/// STATUS_CONFLICTING_ADDRESSES. Kernel internals use 0xa1000000..0xb0000000.
/// Contiguous memory is mapped at `0x80000000 + physical`, as on retail.
pub const CONTIGUOUS_ALIAS: u32 = runtime::loader::CONTIGUOUS_ALIAS_BASE;
pub const HLE_RESERVED_START: u32 = 0xa000_0000;
pub const HLE_RESERVED_END: u32 = 0xa100_0000;
pub const HLE_RESERVED: std::ops::Range<u32> = HLE_RESERVED_START..HLE_RESERVED_END;

pub const MEM_COMMIT: u32 = 0x1000;
pub const MEM_RESERVE: u32 = 0x2000;
pub const MEM_DECOMMIT: u32 = 0x4000;
pub const MEM_RELEASE: u32 = 0x8000;
pub const MEM_FREE: u32 = 0x10000;
pub const MEM_PRIVATE: u32 = 0x20000;
pub const MEM_TOP_DOWN: u32 = 0x100000;
pub const MEM_NOZERO: u32 = 0x800000;
pub const PAGE_NOCACHE: u32 = 0x200;
pub const PAGE_WRITECOMBINE: u32 = 0x400;
pub const PAGE_NOACCESS: u32 = 1;
pub const PAGE_READONLY: u32 = 2;
pub const PAGE_READWRITE: u32 = 4;
pub const PAGE_EXECUTE_READ: u32 = 0x20;
pub const PAGE_EXECUTE_READWRITE: u32 = 0x40;

#[derive(Debug, Clone)]
pub struct Region {
    pub base: u32,
    pub size: u32,
    pub allocation_protect: u32,
    pages: BTreeMap<u32, u32>,
}
impl Region {
    fn span(&self) -> Span {
        Span::new(self.base, self.size)
    }
}
#[derive(Debug, Clone)]
pub struct PoolBlock {
    pub size: u32,
    pub capacity: u32,
    pub tag: u32,
    pub live: bool,
}
/// A live stack from MmCreateKernelStack, by its lowest mapped address.
#[derive(Debug, Clone, Copy)]
pub struct KernelStack {
    pub size: u32,
}
#[derive(Debug, Default, Clone)]
pub struct Memory {
    pub regions: BTreeMap<u32, Region>,
    pub pool: BTreeMap<u32, PoolBlock>,
    pub contiguous: BTreeMap<u32, (u32, u32)>,
    /// MmSetAddressProtect values for contiguous pages, which override the
    /// allocation's protection in MmQueryAddressProtect.
    pub contiguous_pages: BTreeMap<u32, u32>,
    pub kernel_stacks: BTreeMap<u32, KernelStack>,
    guards: BTreeSet<u32>,
}

/// Marks a failure the preflights make unreachable. Debug builds assert; a
/// release build reports the caller's error instead of panicking.
fn unreachable_failure(what: &str) {
    debug_assert!(false, "unreachable after preflight: {what}");
}
/// Clear page-aligned guest RAM using fixed host scratch, whatever its size.
fn zero(memory: &mut Guest, base: u32, size: u32) -> Result<(), GuestFault> {
    let page = [0u8; PAGE_SIZE as usize];
    let mut offset = 0;
    while offset < size {
        let count = (size - offset).min(PAGE_SIZE);
        let at = base
            .checked_add(offset)
            .ok_or_else(|| crate::strings::overflow(base))?;
        memory.write_bytes(at, &page[..count as usize], 1)?;
        offset += count;
    }
    Ok(())
}

/// A half-open guest address range `[start, end)` in 64-bit arithmetic, so
/// a range that ends at 2^32 neither wraps nor needs a special case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Span {
    start: u64,
    end: u64,
}
impl Span {
    fn new(start: u32, len: u32) -> Self {
        Self {
            start: start as u64,
            end: start as u64 + len as u64,
        }
    }
    fn of(mapping: &Mapping) -> Self {
        Self::new(mapping.virtual_start, mapping.len)
    }
    fn contains(self, address: u32) -> bool {
        self.start <= address as u64 && (address as u64) < self.end
    }
    /// `inner` lies wholly inside this range.
    fn covers(self, inner: Span) -> bool {
        self.start <= inner.start && inner.end <= self.end
    }
    fn overlaps(self, other: Span) -> bool {
        self.start < other.end && other.start < self.end
    }
}
/// The address of every page in `[first, end)`: `first` page-aligned, `end`
/// at most 2^32.
fn pages_in(first: u32, end: u64) -> impl Iterator<Item = u32> {
    (first as u64..end)
        .step_by(PAGE_SIZE as usize)
        .map(|page| page as u32)
}
/// Maximal runs of consecutive pages in ascending `pages`, each as the span
/// they cover: one check per run in place of one per page.
fn page_runs(pages: &[u32]) -> Vec<Span> {
    let mut runs: Vec<Span> = Vec::new();
    for &page in pages {
        match runs.last_mut() {
            Some(run) if run.end == page as u64 => run.end += PAGE_SIZE as u64,
            _ => runs.push(Span::new(page, PAGE_SIZE)),
        }
    }
    runs
}
pub(crate) fn round_up(v: u32, alignment: u32) -> Option<u32> {
    if !alignment.is_power_of_two() {
        return None;
    }
    v.checked_add(alignment - 1).map(|x| x & !(alignment - 1))
}
pub(crate) fn permissions(protect: u32) -> Option<Permissions> {
    let cache = protect & (PAGE_NOCACHE | PAGE_WRITECOMBINE);
    if cache == (PAGE_NOCACHE | PAGE_WRITECOMBINE) {
        return None;
    }
    match protect & !(PAGE_NOCACHE | PAGE_WRITECOMBINE) {
        PAGE_NOACCESS => Some(Permissions::NONE),
        PAGE_READONLY => Some(Permissions::READ),
        PAGE_READWRITE => Some(Permissions::RW),
        PAGE_EXECUTE_READ => Some(Permissions::RX),
        PAGE_EXECUTE_READWRITE => Some(Permissions::RWX),
        _ => None,
    }
}
/// Commit `pages` (ascending, page-aligned, none mapped), each over its
/// `physical` page, zeroed, at protection `perms`. All or nothing: a page
/// that cannot be readied (unreachable after the caller's preflight) undoes
/// every page mapped so far and reports false.
fn commit_pages(memory: &mut Guest, pages: &[u32], physical: &[u32], perms: Permissions) -> bool {
    for (i, (&page, &frame)) in pages.iter().zip(physical).enumerate() {
        let mapped = memory.map(page, PAGE_SIZE, frame, Permissions::RW).is_ok();
        let ready = mapped
            && zero(memory, page, PAGE_SIZE).is_ok()
            && memory.protect(page, perms).is_ok();
        if !ready {
            unreachable_failure("committing a preflighted page");
            if mapped {
                let _ = memory.unmap(page, PAGE_SIZE);
            }
            for &done in &pages[..i] {
                let _ = memory.unmap(done, PAGE_SIZE);
            }
            return false;
        }
    }
    true
}
/// Whether [va, va + len) touches a page Runtime guards as lifted guest code
/// (`Guest::guard_code`; the loader guards executable XBE sections).
fn lifted_code(memory: &Guest, va: u32, len: u32) -> bool {
    let wanted = Span::new(va, len);
    memory
        .code_ranges()
        .iter()
        .any(|r| wanted.overlaps(Span { start: r.start, end: r.end }))
}
/// Whether `Guest::map` would accept `wanted`: no existing mapping and no
/// physical reservation alias window overlaps it.
fn mappable(memory: &Guest, wanted: Span) -> bool {
    !memory.mappings().iter().any(|m| wanted.overlaps(Span::of(m)))
        && !memory
            .physical_reservations()
            .iter()
            .flat_map(|r| r.aliases.iter().map(move |&a| Span::new(a, r.len)))
            .any(|window| wanted.overlaps(window))
}
/// The mapping holding `address`, if any.
fn mapping_at(memory: &Guest, address: u32) -> Option<&Mapping> {
    memory
        .mappings()
        .iter()
        .find(|m| Span::of(m).contains(address))
}
/// Why `Guest::unmap(page, PAGE_SIZE)` would refuse, as a stop reason, or
/// None if it would succeed: it refuses HLE claims, holes and lifted code.
fn unmap_refusal(memory: &Guest, page: u32) -> Option<&'static str> {
    let wanted = Span::new(page, PAGE_SIZE);
    if memory
        .virtual_claims()
        .iter()
        .any(|c| wanted.overlaps(Span::new(c.virtual_start, c.len)))
    {
        return Some("freeing virtual memory inside an HLE-owned claim");
    }
    if !memory.mappings().iter().any(|m| Span::of(m).covers(wanted)) {
        return Some("freeing committed virtual memory that is no longer mapped");
    }
    lifted_code(memory, page, PAGE_SIZE).then_some("freeing virtual memory that holds lifted code")
}
/// `sizeof(MM_STATISTICS)`: nine ULONGs.
pub const MM_STATISTICS_SIZE: u32 = 0x24;
/// `sizeof(MEMORY_BASIC_INFORMATION)`: seven ULONGs.
const MEMORY_BASIC_INFORMATION_SIZE: usize = 0x1c;

/// Physical pages no mapping or reservation uses. `find_free_physical`
/// jumps over each occupied run, so this costs one probe per free page.
fn free_physical_pages(memory: &Guest) -> u32 {
    let mut n = 0;
    let mut cursor = 0u32;
    while let Some(page) = memory.find_free_physical(PAGE_SIZE, cursor..RAM_SIZE as u32, PAGE_SIZE)
    {
        n += 1;
        match page.checked_add(PAGE_SIZE) {
            Some(next) => cursor = next,
            None => break,
        }
    }
    n
}

impl Memory {
    // Follow-up: range indexing; allocation/commit can scan O(pages × mappings).
    /// Every occupied range overlapping `[base, base + size)`: the HLE
    /// range, stack guards, kernel regions, Runtime mappings and the alias
    /// windows of physical reservations (which only `map_reserved` can
    /// fill). `own` exempts that reservation's windows, for placements made
    /// inside them.
    fn occupants(
        &self,
        memory: &Guest,
        base: u32,
        size: u32,
        own: Option<ReservationId>,
    ) -> Vec<Span> {
        let wanted = Span::new(base, size);
        let windows = memory
            .physical_reservations()
            .iter()
            .filter(|r| Some(r.id) != own)
            .flat_map(|r| r.aliases.iter().map(move |&a| Span::new(a, r.len)));
        std::iter::once(Span::new(
            HLE_RESERVED_START,
            HLE_RESERVED_END - HLE_RESERVED_START,
        ))
        .chain(self.guards.iter().map(|&g| Span::new(g, PAGE_SIZE)))
        .chain(self.regions.values().map(Region::span))
        .chain(memory.mappings().iter().map(Span::of))
        .chain(windows)
        .filter(|occupied| occupied.overlaps(wanted))
        .collect()
    }
    /// The reservation containing `address`.
    fn region_at(&self, address: u32) -> Option<&Region> {
        // Regions never overlap, so only the last one starting at or below
        // `address` can hold it.
        self.regions
            .range(..=address)
            .next_back()
            .map(|(_, region)| region)
            .filter(|region| region.span().contains(address))
    }
    /// The contiguous allocation containing `address`, as its base, size and
    /// protection.
    fn contiguous_at(&self, address: u32) -> Option<(u32, u32, u32)> {
        let (&base, &(size, protect)) = self.contiguous.range(..=address).next_back()?;
        Span::new(base, size)
            .contains(address)
            .then_some((base, size, protect))
    }
    /// Whether `page` is a committed page of a reservation.
    fn committed(&self, page: u32) -> bool {
        self.region_at(page)
            .is_some_and(|region| region.pages.contains_key(&page))
    }
    fn vacant(&self, memory: &Guest, base: u32, size: u32) -> bool {
        self.occupants(memory, base, size, None).is_empty()
    }
    fn find_virtual(
        &self,
        memory: &Guest,
        size: u32,
        start: u32,
        end: u32,
        align: u32,
    ) -> Option<u32> {
        self.find_virtual_in(memory, size, start..end, align, None)
    }
    /// Lowest vacant `align`ed range of `size` bytes inside `range`, with
    /// `own`'s alias windows treated as free.
    fn find_virtual_in(
        &self,
        memory: &Guest,
        size: u32,
        range: Range<u32>,
        align: u32,
        own: Option<ReservationId>,
    ) -> Option<u32> {
        let mut base = round_up(range.start, align)?;
        while base as u64 + size as u64 <= range.end as u64 {
            let occupied_end = self
                .occupants(memory, base, size, own)
                .into_iter()
                .map(|occupied| occupied.end)
                .max();
            let Some(occupied_end) = occupied_end else {
                return Some(base);
            };
            base = round_up(u32::try_from(occupied_end).ok()?, align)?;
        }
        None
    }
    /// Highest vacant `align`ed range of `size` bytes inside [start, end):
    /// MEM_TOP_DOWN placement.
    fn find_virtual_top_down(
        &self,
        memory: &Guest,
        size: u32,
        start: u32,
        end: u32,
        align: u32,
    ) -> Option<u32> {
        let mut top = end;
        loop {
            let base = top.checked_sub(size)? & !(align - 1);
            if base < start {
                return None;
            }
            // Retry below the lowest occupant overlapping this candidate.
            let lowest = self
                .occupants(memory, base, size, None)
                .into_iter()
                .map(|occupied| occupied.start)
                .min();
            let Some(lowest) = lowest else {
                return Some(base);
            };
            top = lowest as u32;
        }
    }
    /// Lowest free physical range in [low, high] (inclusive, as the
    /// MmAllocateContiguousMemoryEx bounds are): Runtime's occupancy, which
    /// includes mappings and physical reservations.
    fn find_physical(
        memory: &Guest,
        size: u32,
        low: u32,
        high: u32,
        alignment: u32,
    ) -> Option<u32> {
        let end = (high as u64 + 1).min(RAM_SIZE as u64) as u32;
        memory.find_free_physical(size, low..end, alignment)
    }
    /// A distinct free physical page for each virtual page of `pages`,
    /// lowest first, placed so the flat RAM window can hold each 16 KiB
    /// host page: beside a page of the same host page placed earlier in
    /// this commit or already mapped (`Guest::physical_beside`), else in a
    /// free 16 KiB block no other host page of this commit uses, at its
    /// residue (`Guest::find_free_physical_for`); congruent with it modulo
    /// 16 KiB where only that is left; any free page otherwise.
    fn physical_pages(memory: &Guest, pages: &[u32]) -> Option<Vec<u32>> {
        const HOST: u32 = 0x4000;
        let block = |p: u32| p & !(HOST - 1);
        let mut out: Vec<u32> = Vec::with_capacity(pages.len());
        // Each 16 KiB virtual host page of this commit and the physical
        // block it took.
        let mut blocks: Vec<(u32, u32)> = Vec::new();
        // Per residue, where the next congruent search starts.
        let mut cursor = [0u32; 4];
        let mut any = 0u32;
        for &va in pages {
            let residue = ((va >> 12) & 3) as usize;
            let taken = |p: u32, blocks: &[(u32, u32)]| {
                out.contains(&p) || blocks.iter().any(|&(v, b)| b == block(p) && v != block(va))
            };
            let beside = blocks
                .iter()
                .find(|&&(v, _)| v == block(va))
                .map(|&(_, b)| b | (va & (HOST - 1)))
                .or_else(|| memory.physical_beside(va, PAGE_SIZE))
                .filter(|&p| memory.physical_free(p, PAGE_SIZE) && !taken(p, &blocks));
            let fresh = || {
                let mut from = 0u32;
                loop {
                    let p = memory.find_free_physical_for(va, PAGE_SIZE, from..RAM_SIZE as u32)?;
                    if (p ^ va) & 0x3000 != 0 {
                        return None;
                    }
                    if !taken(p, &blocks) {
                        return Some(p);
                    }
                    from = block(p) + HOST;
                }
            };
            let page = match beside.or_else(fresh) {
                Some(p) => p,
                None => {
                    let congruent = memory
                        .find_free_physical_for(va, PAGE_SIZE, cursor[residue]..RAM_SIZE as u32)
                        .filter(|p| (p ^ va) & 0x3000 == 0 && !out.contains(p));
                    match congruent {
                        Some(p) => {
                            cursor[residue] = p + PAGE_SIZE;
                            p
                        }
                        None => loop {
                            let p = memory.find_free_physical(PAGE_SIZE, any..RAM_SIZE as u32, PAGE_SIZE)?;
                            any = p + PAGE_SIZE;
                            if !out.contains(&p) {
                                break p;
                            }
                        },
                    }
                }
            };
            if !blocks.iter().any(|&(v, _)| v == block(va)) {
                blocks.push((block(va), block(page)));
            }
            out.push(page);
        }
        Some(out)
    }
    /// Internal objects use a separate harness VA range, but the same physical
    /// occupancy as every other allocation. A single map makes failure atomic.
    pub(crate) fn internal(&mut self, memory: &mut Guest, size: u32) -> Result<u32, NtStatus> {
        let size = round_up(size.max(1), PAGE_SIZE).ok_or(status::NO_MEMORY)?;
        let base = self
            .find_virtual(memory, size, 0xa100_0000, 0xb000_0000, PAGE_SIZE)
            .ok_or(status::NO_MEMORY)?;
        let physical = memory
            .find_free_physical_for(base, size, 0..RAM_SIZE as u32)
            .ok_or(status::NO_MEMORY)?;
        memory
            .map(base, size, physical, Permissions::RW)
            .map_err(|_| status::NO_MEMORY)?;
        // A newly used gap can contain bytes written through an earlier alias.
        if zero(memory, base, size).is_err() {
            unreachable_failure("zeroing a fresh internal mapping");
            let _ = memory.unmap(base, size);
            return Err(status::NO_MEMORY);
        }
        Ok(base)
    }
    pub(crate) fn guarded_thread(
        &mut self,
        memory: &mut Guest,
        stack_size: u32,
    ) -> Result<(u32, u32, u32), NtStatus> {
        let span = stack_size
            .checked_add(2 * PAGE_SIZE)
            .ok_or(status::NO_MEMORY)?;
        let base = self
            .find_virtual(memory, span, 0xa100_0000, 0xb000_0000, PAGE_SIZE)
            .ok_or(status::NO_MEMORY)?;
        let bottom = base + 2 * PAGE_SIZE;
        // The object and the stack are each placed congruent with their own
        // address (`Guest::find_free_physical_for`), so apart.
        let object = memory
            .find_free_physical_for(base, PAGE_SIZE, 0..RAM_SIZE as u32)
            .ok_or(status::NO_MEMORY)?;
        if memory
            .map(base, PAGE_SIZE, object, Permissions::RW)
            .is_err()
        {
            unreachable_failure("mapping a thread object");
            return Err(status::NO_MEMORY);
        }
        let Some(stack) = memory.find_free_physical_for(bottom, stack_size, 0..RAM_SIZE as u32)
        else {
            let _ = memory.unmap(base, PAGE_SIZE);
            return Err(status::NO_MEMORY);
        };
        if memory
            .map(bottom, stack_size, stack, Permissions::RW)
            .is_err()
        {
            unreachable_failure("mapping a thread stack");
            let _ = memory.unmap(base, PAGE_SIZE);
            return Err(status::NO_MEMORY);
        }
        if zero(memory, base, PAGE_SIZE).is_err() || zero(memory, bottom, stack_size).is_err() {
            unreachable_failure("zeroing a fresh thread mapping");
            let _ = memory.unmap(bottom, stack_size);
            let _ = memory.unmap(base, PAGE_SIZE);
            return Err(status::NO_MEMORY);
        }
        self.guards.insert(base + PAGE_SIZE);
        Ok((base, bottom, bottom + stack_size))
    }
    /// MmCreateKernelStack: `size` (page multiple) RW zeroed bytes in the
    /// kernel's internal range with an unmapped guard page below. Returns
    /// the lowest stack address.
    pub(crate) fn kernel_stack(&mut self, memory: &mut Guest, size: u32) -> Result<u32, NtStatus> {
        let span = size.checked_add(PAGE_SIZE).ok_or(status::NO_MEMORY)?;
        let base = self
            .find_virtual(memory, span, 0xa100_0000, 0xb000_0000, PAGE_SIZE)
            .ok_or(status::NO_MEMORY)?;
        let bottom = base + PAGE_SIZE;
        let physical = memory
            .find_free_physical_for(bottom, size, 0..RAM_SIZE as u32)
            .ok_or(status::NO_MEMORY)?;
        memory
            .map(bottom, size, physical, Permissions::RW)
            .map_err(|_| status::NO_MEMORY)?;
        if zero(memory, bottom, size).is_err() {
            unreachable_failure("zeroing a fresh kernel stack");
            let _ = memory.unmap(bottom, size);
            return Err(status::NO_MEMORY);
        }
        self.guards.insert(base);
        self.kernel_stacks.insert(bottom, KernelStack { size });
        Ok(bottom)
    }
    /// MmDeleteKernelStack(StackBase = top, StackLimit = bottom): unmap the
    /// stack and release its guard. A range MmCreateKernelStack did not hand
    /// out, or one Runtime refuses to unmap (an HLE claim inside it), is a
    /// stop reason, and the stack stays live and unchanged.
    pub(crate) fn delete_kernel_stack(
        &mut self,
        memory: &mut Guest,
        top: u32,
        bottom: u32,
    ) -> Result<(), &'static str> {
        let Some(stack) = self
            .kernel_stacks
            .get(&bottom)
            .copied()
            .filter(|s| bottom as u64 + s.size as u64 == top as u64)
        else {
            return Err("deleting a stack MmCreateKernelStack did not create");
        };
        match memory.unmap(bottom, stack.size) {
            Ok(()) => {}
            Err(MapError::Claimed) => {
                return Err("deleting a kernel stack inside an HLE-owned claim");
            }
            Err(MapError::LiftedCode) => {
                return Err("deleting a kernel stack that holds lifted code");
            }
            Err(_) => return Err("kernel stack unmap rejected by Runtime"),
        }
        self.kernel_stacks.remove(&bottom);
        self.guards.remove(&(bottom - PAGE_SIZE));
        Ok(())
    }
    pub(crate) fn allocate_pool(&mut self, memory: &mut Guest, size: u32, tag: u32) -> u32 {
        let Some(size) = round_up(size.max(1), 16) else {
            return 0;
        };
        if let Some((&base, block)) = self
            .pool
            .iter_mut()
            .find(|(_, b)| !b.live && b.capacity >= size)
        {
            block.size = size;
            block.tag = tag;
            block.live = true;
            return base;
        }
        let Some(capacity) = round_up(size, PAGE_SIZE) else {
            return 0;
        };
        let Ok(base) = self.internal(memory, size) else {
            return 0;
        };
        self.pool.insert(
            base,
            PoolBlock {
                size,
                capacity,
                tag,
                live: true,
            },
        );
        base
    }
    pub(crate) fn free_pool(&mut self, base: u32) -> bool {
        if let Some(b) = self.pool.get_mut(&base).filter(|b| b.live) {
            b.live = false;
            true
        } else {
            false
        }
    }
    fn allocate_virtual(&mut self, memory: &mut Guest, a: &Args) -> Result<Action, GuestFault> {
        let base_ptr = a.get(0);
        let size_ptr = a.get(2);
        memory.check(base_ptr, 4, Access::Write, 1)?;
        memory.check(size_ptr, 4, Access::Write, 1)?;
        let requested = memory.u32(base_ptr)?;
        let requested_size = memory.u32(size_ptr)?;
        let zero_bits = a.get(1);
        let flags = a.get(3);
        let protect = a.get(4);
        if flags & MEM_NOZERO != 0 {
            return Ok(Action::Stop("MEM_NOZERO initialization policy unsupported"));
        }
        if requested_size == 0
            || zero_bits > 21
            || flags & (MEM_COMMIT | MEM_RESERVE) == 0
            || flags & !(MEM_COMMIT | MEM_RESERVE | MEM_TOP_DOWN) != 0
        {
            return Ok(Action::status(status::INVALID_PARAMETER));
        }
        // MEM_TOP_DOWN only chooses where a new reservation goes; with an
        // explicit base address it changes nothing.
        let top_down = flags & MEM_TOP_DOWN != 0;
        let Some(perms) = permissions(protect) else {
            return Ok(Action::Stop("unsupported page protection"));
        };
        let reserve = flags & MEM_RESERVE != 0 || requested == 0;
        let base = if requested == 0 {
            let end = if zero_bits == 0 {
                0x7fff_0000
            } else {
                (1u32 << (32 - zero_bits)).min(0x7fff_0000)
            };
            let Some(size) = round_up(requested_size, PAGE_SIZE) else {
                return Ok(Action::status(status::NO_MEMORY));
            };
            let start = if end <= 0x1000_0000 {
                0x10000
            } else {
                0x1000_0000
            };
            let found = if top_down {
                self.find_virtual_top_down(memory, size, start, end, 0x10000)
            } else {
                self.find_virtual(memory, size, start, end, 0x10000)
            };
            let Some(base) = found else {
                return Ok(Action::status(status::NO_MEMORY));
            };
            base
        } else if reserve {
            requested & !0xffff
        } else {
            requested & !(PAGE_SIZE - 1)
        };
        let Some(size) = requested_size
            .checked_add(requested.saturating_sub(base))
            .and_then(|v| round_up(v, PAGE_SIZE))
        else {
            return Ok(Action::status(status::INVALID_PARAMETER));
        };
        if base < 0x10000
            || base as u64 + size as u64 > 0x7fff_0000
            || (zero_bits != 0 && base as u64 + size as u64 > 1u64 << (32 - zero_bits))
        {
            return Ok(Action::status(status::CONFLICTING_ADDRESSES));
        }
        let region_base = if reserve {
            if !self.vacant(memory, base, size) {
                return Ok(Action::status(status::CONFLICTING_ADDRESSES));
            }
            base
        } else {
            let wanted = Span::new(base, size);
            let Some(r) = self
                .region_at(base)
                .filter(|region| region.span().covers(wanted))
            else {
                return Ok(Action::status(status::CONFLICTING_ADDRESSES));
            };
            r.base
        };
        // A new reservation commits every page; a commit inside an existing
        // one skips the pages already committed.
        let pages: Vec<u32> = pages_in(base, base as u64 + size as u64)
            .filter(|&page| reserve || !self.committed(page))
            .collect();
        let commit = flags & MEM_COMMIT != 0;
        let physical = if commit {
            // Guest::map refuses existing mappings and reservation alias
            // windows; checking both here keeps the commit all-or-nothing.
            // One check per run of adjacent pages, not per page.
            if page_runs(&pages).into_iter().any(|run| !mappable(memory, run)) {
                return Ok(Action::status(status::CONFLICTING_ADDRESSES));
            }
            let Some(p) = Self::physical_pages(memory, &pages) else {
                return Ok(Action::status(status::NO_MEMORY));
            };
            p
        } else {
            Vec::new()
        };
        if reserve {
            self.regions.insert(
                base,
                Region {
                    base,
                    size,
                    allocation_protect: protect,
                    pages: BTreeMap::new(),
                },
            );
        }
        if commit {
            if !commit_pages(memory, &pages, &physical, perms) {
                if reserve {
                    self.regions.remove(&base);
                }
                return Ok(Action::status(status::CONFLICTING_ADDRESSES));
            }
            let r = self.regions.get_mut(&region_base).unwrap();
            r.pages.extend(pages.iter().map(|&page| (page, protect)));
        }
        memory.set_u32(base_ptr, base)?;
        memory.set_u32(size_ptr, size)?;
        Ok(Action::status(status::SUCCESS))
    }
    fn query(&self, memory: &mut Guest, base: u32, out: u32) -> Result<Action, GuestFault> {
        memory.check(out, MEMORY_BASIC_INFORMATION_SIZE, Access::Write, 1)?;
        if base >= 0x8000_0000 {
            return Ok(Action::status(status::INVALID_PARAMETER));
        }
        let page = base & !(PAGE_SIZE - 1);
        let info = if let Some(r) = self.region_at(page) {
            let protect = r.pages.get(&page).copied();
            // The run of pages after this one that share its protection (or
            // lack of it), up to the end of the reservation.
            let mut end = page as u64 + PAGE_SIZE as u64;
            while end < r.span().end && r.pages.get(&(end as u32)).copied() == protect {
                end += PAGE_SIZE as u64;
            }
            [
                page,
                r.base,
                r.allocation_protect,
                (end - page as u64) as u32,
                if protect.is_some() {
                    MEM_COMMIT
                } else {
                    MEM_RESERVE
                },
                protect.unwrap_or(0),
                MEM_PRIVATE,
            ]
        } else if mapping_at(memory, base).is_some() {
            return Ok(Action::Stop(
                "query of a mapping without allocation-type provenance",
            ));
        } else {
            let end = self
                .regions
                .keys()
                .copied()
                .chain(memory.mappings().iter().map(|m| m.virtual_start))
                .filter(|v| *v > page && *v < 0x8000_0000)
                .min()
                .unwrap_or(0x8000_0000);
            [page, 0, 0, end - page, MEM_FREE, 0, 0]
        };
        // Written a dword at a time, as the guest's stores would be: the
        // range was checked writable above.
        for (i, word) in info.into_iter().enumerate() {
            memory.set_u32(out + i as u32 * 4, word)?;
        }
        Ok(Action::status(status::SUCCESS))
    }
    /// MmSetAddressProtect(BaseAddress, NumberOfBytes, NewProtect) over pages
    /// of contiguous allocations or committed virtual memory. The range is
    /// checked first, then changed with `Guest::protect_range` (which splits
    /// mappings at the range edges; other aliases keep their protection);
    /// MmQueryAddressProtect and NtQueryVirtualMemory report the new value.
    fn set_protect(&mut self, memory: &mut Guest, a: &Args) -> Result<Action, GuestFault> {
        let (base, size, protect) = (a.get(0), a.get(1), a.get(2));
        let Some(perms) = permissions(protect) else {
            return Ok(Action::Stop("unsupported page protection"));
        };
        if size == 0 {
            return Ok(Action::Complete(Value::Void));
        }
        let first = base & !(PAGE_SIZE - 1);
        let Some(end) = (base as u64 + size as u64)
            .checked_next_multiple_of(PAGE_SIZE as u64)
            .filter(|e| *e <= 1 << 32)
        else {
            return Ok(Action::Stop("protection range overflows the address space"));
        };
        if !pages_in(first, end)
            .all(|page| self.contiguous_at(page).is_some() || self.committed(page))
        {
            return Ok(Action::Stop(
                "protection change outside contiguous or committed memory",
            ));
        }
        match memory.protect_range(first, (end - first as u64) as u32, perms) {
            Ok(()) => {}
            Err(MapError::Unmapped) => {
                return Ok(Action::Stop("protection change over unmapped pages"));
            }
            Err(MapError::Claimed) => {
                return Ok(Action::Stop("protection change inside an HLE-owned claim"));
            }
            Err(MapError::LiftedCode) => {
                return Ok(Action::Stop(
                    "protection change would remove Execute from lifted code",
                ));
            }
            Err(_) => return Ok(Action::Stop("protection range rejected by Runtime")),
        }
        for page in pages_in(first, end) {
            // A committed page sits inside its reservation: the last one
            // starting at or below it.
            let owner = self
                .regions
                .range_mut(..=page)
                .next_back()
                .map(|(_, region)| region)
                .filter(|region| region.pages.contains_key(&page));
            if let Some(r) = owner {
                r.pages.insert(page, protect);
            } else {
                self.contiguous_pages.insert(page, protect);
            }
        }
        Ok(Action::Complete(Value::Void))
    }
    /// NtFreeVirtualMemory(&BaseAddress, &RegionSize, FreeType). Decommit
    /// covers [base & ~0xfff, round_up(base + size)), or to the end of the
    /// allocation when size is 0; release takes the allocation base and size
    /// 0. Committed pages are unmapped, so their physical pages are free again.
    fn free_virtual(&mut self, memory: &mut Guest, a: &Args) -> Result<Action, GuestFault> {
        let (base_ptr, size_ptr, kind) = (a.get(0), a.get(1), a.get(2));
        let base = memory.u32(base_ptr)?;
        let size = memory.u32(size_ptr)?;
        let Some(r) = self.region_at(base) else {
            return Ok(Action::status(status::MEMORY_NOT_ALLOCATED));
        };
        let region_end = r.span().end;
        if kind == MEM_RELEASE && base != r.base {
            return Ok(Action::Stop(
                "release at an interior address is not implemented",
            ));
        }
        if kind != MEM_RELEASE && kind != MEM_DECOMMIT || kind == MEM_RELEASE && size != 0 {
            return Ok(Action::status(status::INVALID_PARAMETER));
        }
        let start = base & !(PAGE_SIZE - 1);
        let end = if size == 0 {
            region_end
        } else {
            (base as u64 + size as u64).next_multiple_of(PAGE_SIZE as u64)
        };
        if end > region_end {
            return Ok(Action::Stop("decommit range extends past its allocation"));
        }
        memory.check(base_ptr, 4, Access::Write, 1)?;
        memory.check(size_ptr, 4, Access::Write, 1)?;
        let region = r.base;
        let committed: Vec<u32> = r
            .pages
            .range(start..)
            .map(|(&page, _)| page)
            .take_while(|&page| (page as u64) < end)
            .collect();
        // Every page Guest::unmap would refuse is found before any page is
        // unmapped, so a refusal leaves the mappings and the region as they
        // were.
        if let Some(reason) = committed
            .iter()
            .find_map(|&page| unmap_refusal(memory, page))
        {
            return Ok(Action::Stop(reason));
        }
        let Some(r) = self.regions.get_mut(&region) else {
            unreachable_failure("region vanished during decommit");
            return Ok(Action::status(status::MEMORY_NOT_ALLOCATED));
        };
        for page in committed {
            if memory.unmap(page, PAGE_SIZE).is_err() {
                // The refusal scan above admitted every page; keep the
                // bookkeeping of what is still mapped and stop here.
                unreachable_failure("preflighted unmap refused");
                return Ok(Action::Stop("preflighted unmap refused"));
            }
            r.pages.remove(&page);
        }
        if kind == MEM_RELEASE {
            self.regions.remove(&region);
        }
        memory.set_u32(base_ptr, start)?;
        memory.set_u32(size_ptr, (end - start as u64) as u32)?;
        Ok(Action::status(status::SUCCESS))
    }
    /// `MmQueryStatistics(PMM_STATISTICS)`. The caller sets `Length`; any
    /// other length is STATUS_INVALID_PARAMETER and nothing is written.
    /// Pages come from the same accounting the allocators use: available
    /// pages are the physical pages Runtime has neither mapped nor reserved,
    /// the virtual totals are the NtAllocateVirtualMemory regions, pool and
    /// stack pages are the kernel's own. Cache and image pages are not
    /// tracked separately and read 0. Halo 2 reaches this through
    /// `GlobalMemoryStatus` (the movie wrapper logs the free memory).
    fn statistics(&self, memory: &mut Guest, out: u32) -> Result<Action, GuestFault> {
        if memory.u32(out)? != MM_STATISTICS_SIZE {
            return Ok(Action::status(status::INVALID_PARAMETER));
        }
        let total = RAM_SIZE as u32 / PAGE_SIZE;
        let available = free_physical_pages(memory);
        let reserved: u64 = self.regions.values().map(|r| r.size as u64).sum();
        let committed: u64 = self
            .regions
            .values()
            .map(|r| r.pages.len() as u64 * PAGE_SIZE as u64)
            .sum();
        let pool: u64 = self
            .pool
            .values()
            .map(|b| (b.capacity / PAGE_SIZE) as u64)
            .sum();
        let stacks: u64 = self
            .kernel_stacks
            .values()
            .map(|s| s.size.div_ceil(PAGE_SIZE) as u64)
            .sum();
        let clamp = |n: u64| n.min(u32::MAX as u64) as u32;
        let fields = [
            MM_STATISTICS_SIZE,
            total,
            available,
            clamp(committed),
            clamp(reserved),
            0,
            clamp(pool),
            clamp(stacks),
            0,
        ];
        // A dword at a time, so a range that is only partly writable faults
        // at the dword the guest's own stores would.
        for (i, v) in fields.iter().enumerate() {
            memory.set_u32(out + 4 * i as u32, *v)?;
        }
        Ok(Action::status(status::SUCCESS))
    }
    pub(crate) fn call(&mut self, memory: &mut Guest, a: &Args) -> Result<Action, GuestFault> {
        Ok(match a.export.ordinal {
            ord::EX_ALLOCATE_POOL | ord::EX_ALLOCATE_POOL_WITH_TAG => {
                Action::value(self.allocate_pool(
                    memory,
                    a.get(0),
                    if a.export.ordinal == ord::EX_ALLOCATE_POOL_WITH_TAG {
                        a.get(1)
                    } else {
                        0
                    },
                ))
            }
            ord::EX_FREE_POOL => {
                if self.free_pool(a.get(0)) {
                    Action::Complete(Value::Void)
                } else {
                    Action::Stop("invalid pool free")
                }
            }
            ord::EX_QUERY_POOL_BLOCK_SIZE => match self.pool.get(&a.get(0)).filter(|b| b.live) {
                Some(b) => Action::value(b.size),
                None => Action::Stop("unknown pool block"),
            },
            ord::MM_ALLOCATE_CONTIGUOUS_MEMORY | ord::MM_ALLOCATE_CONTIGUOUS_MEMORY_EX => {
                let size = round_up(a.get(0), PAGE_SIZE).filter(|v| *v != 0);
                let (low, high, alignment, protect) =
                    if a.export.ordinal == ord::MM_ALLOCATE_CONTIGUOUS_MEMORY {
                        (0, u32::MAX, PAGE_SIZE, PAGE_READWRITE)
                    } else {
                        (a.get(1), a.get(2), a.get(3).max(PAGE_SIZE), a.get(4))
                    };
                // Cache attributes need a device/cache policy, not silently RW.
                let Some(perms) = permissions(protect) else {
                    return Ok(Action::Stop(
                        "unsupported contiguous cache/protection policy",
                    ));
                };
                if a.export.ordinal == ord::MM_ALLOCATE_CONTIGUOUS_MEMORY_EX
                    && a.get(3) != 0
                    && !a.get(3).is_power_of_two()
                {
                    return Ok(Action::value(0));
                }
                let Some(size) = size else {
                    return Ok(Action::value(0));
                };
                // Bounds wholly inside a physical reservation (Halo 2's title
                // arena: XPhysicalAlloc(0x30e4000, 0x61000..0x3144fff) at
                // 0x12b43e) allocate from it, through its 0x80000000 alias.
                if let Some(r) = memory
                    .physical_reservations()
                    .iter()
                    .find(|r| {
                        low >= r.physical_start
                            && (high as u64) < r.physical_start as u64 + r.len as u64
                    })
                    .cloned()
                {
                    if !r.aliases.contains(&(CONTIGUOUS_ALIAS + r.physical_start)) {
                        return Ok(Action::Stop(
                            "reservation has no contiguous (0x80000000) alias window",
                        ));
                    }
                    let Some(va) = self.find_virtual_in(
                        memory,
                        size,
                        CONTIGUOUS_ALIAS + low
                            ..(CONTIGUOUS_ALIAS as u64 + high as u64 + 1).min(u32::MAX as u64)
                                as u32,
                        alignment,
                        Some(r.id),
                    ) else {
                        return Ok(Action::value(0));
                    };
                    if memory.map_reserved(r.id, va, size, perms).is_err() {
                        unreachable_failure("vacant window inside the reservation");
                        return Ok(Action::value(0));
                    }
                    self.contiguous.insert(va, (size, protect));
                    return Ok(Action::value(va));
                }
                let physical = {
                    let mut candidate = Self::find_physical(memory, size, low, high, alignment);
                    while let Some(c) = candidate {
                        if self.vacant(memory, CONTIGUOUS_ALIAS + c, size) {
                            break;
                        }
                        candidate = c.checked_add(alignment).and_then(|next| {
                            Self::find_physical(memory, size, next, high, alignment)
                        });
                    }
                    candidate
                };
                match physical {
                    Some(physical) => {
                        let va = CONTIGUOUS_ALIAS + physical;
                        if memory.map(va, size, physical, perms).is_err() {
                            unreachable_failure("preflighted contiguous map");
                            return Ok(Action::value(0));
                        }
                        self.contiguous.insert(va, (size, protect));
                        Action::value(va)
                    }
                    None => Action::value(0),
                }
            }
            ord::MM_FREE_CONTIGUOUS_MEMORY => {
                // Reserved pages stay reserved after the unmap.
                let base = a.get(0);
                let Some(&(size, _)) = self.contiguous.get(&base) else {
                    return Ok(Action::Stop(
                        "freeing memory MmAllocateContiguousMemory did not return",
                    ));
                };
                // Checked first so a refusal changes nothing.
                if lifted_code(memory, base, size) {
                    return Ok(Action::Stop(
                        "freeing contiguous memory that holds lifted code",
                    ));
                }
                match memory.unmap(base, size) {
                    Ok(()) => {}
                    Err(MapError::LiftedCode) => {
                        return Ok(Action::Stop(
                            "freeing contiguous memory that holds lifted code",
                        ));
                    }
                    Err(_) => return Ok(Action::Stop("contiguous unmap rejected by Runtime")),
                }
                self.contiguous.remove(&base);
                // Protections recorded for the freed pages go with it.
                let freed: Vec<u32> = self
                    .contiguous_pages
                    .range(base..=base + (size - 1))
                    .map(|(&page, _)| page)
                    .collect();
                for page in freed {
                    self.contiguous_pages.remove(&page);
                }
                Action::Complete(Value::Void)
            }
            ord::MM_GET_PHYSICAL_ADDRESS => {
                let va = a.get(0);
                match mapping_at(memory, va) {
                    // Offset first: virtual_start + len may equal 2^32.
                    Some(m) => Action::value(m.physical_start + (va - m.virtual_start)),
                    None => Action::Stop("physical translation of unmapped address"),
                }
            }
            ord::MM_MAP_IO_SPACE => Action::Stop("MmMapIoSpace requires a device model"),
            ord::MM_QUERY_ADDRESS_PROTECT => {
                let address = a.get(0);
                let page = address & !(PAGE_SIZE - 1);
                let value = self
                    .region_at(page)
                    .and_then(|r| r.pages.get(&page).copied())
                    .or_else(|| self.contiguous_pages.get(&page).copied())
                    .or_else(|| self.contiguous_at(address).map(|(_, _, protect)| protect));
                match value {
                    Some(p) => Action::value(p),
                    None => Action::Stop("unknown allocation protection"),
                }
            }
            ord::MM_QUERY_ALLOCATION_SIZE => {
                let address = a.get(0);
                let size = self
                    .region_at(address)
                    .map(|r| r.size)
                    .or_else(|| self.contiguous_at(address).map(|(_, size, _)| size));
                match size {
                    Some(n) => Action::value(n),
                    None => Action::Stop("unknown allocation size"),
                }
            }
            ord::MM_QUERY_STATISTICS => return self.statistics(memory, a.get(0)),
            ord::MM_SET_ADDRESS_PROTECT => return self.set_protect(memory, a),
            ord::MM_CREATE_KERNEL_STACK => {
                if a.boolean(1) {
                    return Ok(Action::Stop("debugger kernel stacks unsupported"));
                }
                let Some(size) = round_up(a.get(0), PAGE_SIZE).filter(|n| *n != 0) else {
                    return Ok(Action::Stop("kernel stack size unsupported"));
                };
                // Returns the top: the initial stack pointer side (the
                // caller at 0x335653 deletes it as (top, top - 0x6000)).
                match self.kernel_stack(memory, size) {
                    Ok(bottom) => Action::value(bottom + size),
                    Err(_) => Action::value(0),
                }
            }
            ord::MM_DELETE_KERNEL_STACK => {
                match self.delete_kernel_stack(memory, a.get(0), a.get(1)) {
                    Ok(()) => Action::Complete(Value::Void),
                    Err(reason) => Action::Stop(reason),
                }
            }
            ord::NT_ALLOCATE_VIRTUAL_MEMORY => return self.allocate_virtual(memory, a),
            ord::NT_FREE_VIRTUAL_MEMORY => return self.free_virtual(memory, a),
            ord::NT_QUERY_VIRTUAL_MEMORY => return self.query(memory, a.get(0), a.get(1)),
            _ => Action::Stop("declared export has no handler"),
        })
    }
}

impl crate::Core {
    /// MmPersistContiguousMemory (178): mark or unmark whole pages of a
    /// contiguous allocation to survive a quick reboot. There is no quick
    /// reboot yet, so the effect is the recorded page set
    /// (`Kernel::persistent_pages`). Ranges outside contiguous memory stop.
    pub(crate) fn persist_call(
        &mut self,
        _memory: &mut Guest,
        a: &Args,
    ) -> Result<Action, GuestFault> {
        let (base, size, persist) = (a.get(0), a.get(1), a.boolean(2));
        if size == 0 {
            return Ok(Action::Complete(Value::Void));
        }
        let first = base & !(PAGE_SIZE - 1);
        let Some(end) = base
            .checked_add(size - 1)
            .map(|last| last & !(PAGE_SIZE - 1))
        else {
            return Ok(Action::Stop("persistent range overflows the address space"));
        };
        let pages = Span {
            start: first as u64,
            end: end as u64 + PAGE_SIZE as u64,
        };
        let inside = self
            .memory
            .contiguous_at(first)
            .is_some_and(|(va, len, _)| Span::new(va, len).covers(pages));
        if !inside {
            return Ok(Action::Stop(
                "persisting memory outside a contiguous allocation",
            ));
        }
        for page in pages_in(first, pages.end) {
            if persist {
                self.persistent.insert(page);
            } else {
                self.persistent.remove(&page);
            }
        }
        Ok(Action::Complete(Value::Void))
    }
}

crate::snapshot::persist_struct!(Region {
    base,
    size,
    allocation_protect,
    pages,
});
crate::snapshot::persist_struct!(PoolBlock {
    size,
    capacity,
    tag,
    live,
});
crate::snapshot::persist_struct!(KernelStack { size });
crate::snapshot::persist_struct!(Memory {
    regions,
    pool,
    contiguous,
    contiguous_pages,
    kernel_stacks,
    guards,
});

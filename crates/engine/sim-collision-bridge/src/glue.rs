//! The guest-CPU plumbing the collision ABI bodies share: the memory
//! trait the runtime's checked bus and the test doubles implement, the
//! EFLAGS helpers the replayed exits need, and the fast-path environment
//! test.
use runtime::guest::Access;
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};

pub type Result = std::result::Result<TransferAbi, GuestFault>;

/// The fast-path float environment: masked SSE exceptions, all x87
/// exceptions masked, no stack fault pending, and no extended x87
/// precision.
pub fn supported(cpu: &CpuAbi) -> bool {
    cpu.mxcsr & 0x1f80 == 0x1f80
        && cpu.x87.control & 0x3f == 0x3f
        && cpu.x87.status & 0x80 == 0
        && cpu.x87.control & 0x300 != 0x100
}

/// The runtime uses its checked guest bus. The differential harness records
/// each store here, including temporary stores that later get overwritten.
pub trait Memory {
    fn read_bytes(
        &self,
        addr: u32,
        dst: &mut [u8],
        alignment: u32,
    ) -> std::result::Result<(), GuestFault>;
    fn write_bytes(
        &mut self,
        addr: u32,
        src: &[u8],
        alignment: u32,
    ) -> std::result::Result<(), GuestFault>;
    /// Start of a physically contiguous readable span. Flat memory providers
    /// have identity addresses. A mapped provider must translate aliases.
    fn physical_read(&self, addr: u32, len: usize) -> Option<u32> {
        (u64::from(addr).checked_add(len as u64)? <= 1 << 32).then_some(addr)
    }
    fn call(&mut self, c: &mut CpuAbi, target: u32, site: u32) -> Result
    where
        Self: Sized,
    {
        call(c, self, target, site)
    }
    fn ret(&self, c: &mut CpuAbi, pop: u32) -> Result
    where
        Self: Sized,
    {
        ret(self, c, pop)
    }
    fn load<const N: usize>(&self, addr: u32) -> std::result::Result<[u8; N], GuestFault> {
        let mut bytes = [0; N];
        self.read_bytes(addr, &mut bytes, 1)?;
        Ok(bytes)
    }
    fn u8(&self, a: u32) -> std::result::Result<u8, GuestFault> {
        Ok(self.load::<1>(a)?[0])
    }
    fn u16(&self, a: u32) -> std::result::Result<u16, GuestFault> {
        Ok(u16::from_le_bytes(self.load(a)?))
    }
    fn u32(&self, a: u32) -> std::result::Result<u32, GuestFault> {
        Ok(u32::from_le_bytes(self.load(a)?))
    }
    fn u64(&self, a: u32) -> std::result::Result<u64, GuestFault> {
        Ok(u64::from_le_bytes(self.load(a)?))
    }
    fn u128(&self, a: u32) -> std::result::Result<u128, GuestFault> {
        Ok(u128::from_le_bytes(self.load(a)?))
    }
    fn set_u8(&mut self, a: u32, v: u8) -> std::result::Result<(), GuestFault> {
        self.write_bytes(a, &[v], 1)
    }
    fn set_u16(&mut self, a: u32, v: u16) -> std::result::Result<(), GuestFault> {
        self.write_bytes(a, &v.to_le_bytes(), 1)
    }
    fn set_u32(&mut self, a: u32, v: u32) -> std::result::Result<(), GuestFault> {
        self.write_bytes(a, &v.to_le_bytes(), 1)
    }
    fn set_u64(&mut self, a: u32, v: u64) -> std::result::Result<(), GuestFault> {
        self.write_bytes(a, &v.to_le_bytes(), 1)
    }
}

impl Memory for Guest {
    fn physical_read(&self, addr: u32, len: usize) -> Option<u32> {
        if self.has_trap() {
            return None;
        }
        // One page of the fast page table answers most accesses with one
        // lookup; it gives the physical offset the walk below would.
        if let Some(physical) = self.fast_physical(addr, len, Access::Read, 1) {
            return Some(physical);
        }
        self.check(addr, len, Access::Read, 1).ok()?;
        contiguous(self, addr, len)
    }

    // Preserve the constant byte count of the typed loads and stores
    // through this adapter to the runtime's inline fast-page checks.
    #[inline]
    fn read_bytes(
        &self,
        a: u32,
        dst: &mut [u8],
        alignment: u32,
    ) -> std::result::Result<(), GuestFault> {
        Guest::read_bytes(self, a, dst, alignment)
    }
    #[inline]
    fn write_bytes(
        &mut self,
        a: u32,
        src: &[u8],
        alignment: u32,
    ) -> std::result::Result<(), GuestFault> {
        Guest::write_bytes_from(self, 0, a, src, alignment)
    }

    // In the volume walk the generic slice adapter survives inlining
    // and sends even four-byte stack spills through a variable-length
    // copy. Keep the width known at the checked bus, preserving the
    // original store order, write barrier and per-access trap events.
    fn set_u32(&mut self, a: u32, v: u32) -> std::result::Result<(), GuestFault> {
        Guest::write_bytes_from(self, 0, a, &v.to_le_bytes(), 1)
    }
}

#[test]
fn collision_word_stores_preserve_unaligned_overlapping_writes() {
    use runtime::guest::Permissions;

    let mut g = Guest::new();
    g.map(0x1000, 0x1000, 0x1000, Permissions::RW).unwrap();
    g.prepare_fast_pages();
    let ((), recorded) = g.capture_hle_writes(8, |g| {
        Memory::set_u32(g, 0x1003, 0x1122_3344).unwrap();
        Memory::set_u32(g, 0x1001, 0x5566_7788).unwrap();
    });
    assert_eq!(
        recorded.unwrap().writes,
        [
            (0x1003, vec![0x44, 0x33, 0x22, 0x11]),
            (0x1001, vec![0x88, 0x77, 0x66, 0x55]),
        ]
    );
    assert_eq!(g.load::<6>(0x1001).unwrap(), [0x88, 0x77, 0x66, 0x55, 0x22, 0x11]);
}

/// The physical start of `[addr, addr + len)` when its bytes run on in
/// physical RAM: one mapping, or virtually adjacent mappings whose physical
/// pages follow each other (the loader and the kernel map page by page,
/// usually onto consecutive storage). Permissions are not checked here.
pub fn contiguous(g: &Guest, addr: u32, len: usize) -> Option<u32> {
    let maps = g.mappings();
    let mut i = maps.partition_point(|m| m.virtual_start <= addr).checked_sub(1)?;
    let first = &maps[i];
    let offset = addr - first.virtual_start;
    let start = first.physical_start.checked_add(offset)?;
    let end = u64::from(addr) + len as u64;
    let (mut virt_end, mut phys_end) = (
        u64::from(first.virtual_start) + u64::from(first.len),
        u64::from(first.physical_start) + u64::from(first.len),
    );
    if u64::from(addr) >= virt_end {
        return None;
    }
    while virt_end < end {
        i += 1;
        let m = maps.get(i)?;
        if u64::from(m.virtual_start) != virt_end || u64::from(m.physical_start) != phys_end {
            return None;
        }
        virt_end += u64::from(m.len);
        phys_end += u64::from(m.len);
    }
    Some(start)
}

const PAGE: u32 = 0x1000;

/// Every physical piece of a readable range, half-open, page by page:
/// the loader and the kernel map page by page onto unrelated storage, so
/// a range that crosses a page need not be contiguous. Contiguous pieces
/// merge.
pub fn physical_spans(g: &Guest, addr: u32, len: usize) -> Option<crate::preflight::Spans> {
    let end = u64::from(addr).checked_add(len as u64).filter(|&e| e <= 1 << 32)?;
    let mut spans = crate::preflight::Spans::new();
    let mut at = u64::from(addr);
    while at < end {
        let next = ((at | u64::from(PAGE - 1)) + 1).min(end);
        let lo = u64::from(g.physical_read(at as u32, (next - at) as usize)?);
        match spans.last_mut() {
            Some(last) if last.1 == lo => last.1 = lo + (next - at),
            _ => spans.push((lo, lo + (next - at))),
        }
        at = next;
    }
    Some(spans)
}

pub fn at(base: u32, offset: u32) -> u32 {
    base.wrapping_add(offset)
}

/// Guest memory as `sim_collision`'s readers take it ([`sim_collision::GuestRead`]):
/// the wide searches and key filters read a pane's mask word through it.
pub struct Words<'a, M: ?Sized>(pub &'a M);

impl<M: Memory + ?Sized> sim_collision::GuestRead for Words<'_, M> {
    fn read(&self, addr: u32, dst: &mut [u8]) -> std::result::Result<(), sim_collision::Fault> {
        self.0.read_bytes(addr, dst, 1).map_err(|_| sim_collision::Fault { addr })
    }
}

pub fn push(c: &mut CpuAbi, g: &mut impl Memory, value: u32) -> std::result::Result<(), GuestFault> {
    let addr = c.esp.wrapping_sub(4);
    g.set_u32(addr, value)?;
    c.esp = addr;
    Ok(())
}

pub fn pop(c: &mut CpuAbi, g: &impl Memory) -> std::result::Result<u32, GuestFault> {
    let value = g.u32(c.esp)?;
    c.esp = at(c.esp, 4);
    Ok(value)
}

pub fn ret(g: &impl Memory, c: &mut CpuAbi, cleanup: u32) -> Result {
    Ok(TransferAbi::ret({
        let target = pop(c, g)?;
        c.esp = at(c.esp, cleanup);
        target
    }))
}

pub fn call(c: &mut CpuAbi, g: &mut impl Memory, target: u32, resume: u32) -> Result {
    push(c, g, resume)?;
    Ok(TransferAbi::call(target, resume))
}

const STATUS: u32 = 0x8d5;

fn flags(c: &mut CpuAbi, value: u32, valid: u32) {
    c.eflags = (c.eflags & !STATUS) | value;
    c.eflags_defined = (c.eflags_defined & !STATUS) | valid;
}

fn szp(v: u32) -> u32 {
    ((v >> 31) << 7) | (u32::from(v == 0) << 6) | (u32::from((v as u8).count_ones() % 2 == 0) << 2)
}

/// The flags `and`/`or`/`xor`/`test` leave: SF, ZF, PF from the result,
/// CF and OF clear.
pub fn logic_flags(c: &mut CpuAbi, v: u32) {
    flags(c, szp(v), STATUS & !0x10);
}

/// The flags `inc a` leaves: CF preserved.
pub fn inc_flags(c: &mut CpuAbi, a: u32) {
    let r = a.wrapping_add(1);
    let overflow = u32::from(a == 0x7fff_ffff);
    flags(
        c,
        szp(r) | ((a ^ r) & 0x10) | (overflow << 11),
        STATUS & !1,
    );
}

/// The flags `add a, b` leaves.
pub fn add_flags(c: &mut CpuAbi, a: u32, b: u32) {
    let (r, carry) = a.overflowing_add(b);
    let overflow = (!(a ^ b) & (a ^ r)) >> 31;
    flags(
        c,
        szp(r) | u32::from(carry) | ((a ^ b ^ r) & 0x10) | (overflow << 11),
        STATUS,
    );
}

/// The flags `sub a, b` leaves, at `width` bits.
pub fn sub_flags(c: &mut CpuAbi, a: u32, b: u32, width: u32) {
    let mask = u32::MAX >> (32 - width);
    let (a, b) = (a & mask, b & mask);
    let r = a.wrapping_sub(b) & mask;
    let sign = 1 << (width - 1);
    let f = (szp(r) & !0x80)
        | (u32::from(r & sign != 0) << 7)
        | u32::from(a < b)
        | ((a ^ b ^ r) & 0x10)
        | (u32::from((a ^ b) & (a ^ r) & sign != 0) << 11);
    flags(c, f, STATUS);
}

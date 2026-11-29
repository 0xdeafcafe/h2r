//! The first-person block store as the phase's memory.
//!
//! The block of `[0x4e9bc8]` is `sim_players::PlayersState::first_person`;
//! the phase's reads and writes of it land there, not in guest memory. The
//! phase's leaves address the block by its guest address (they are shared
//! with the differential tests that run them on guest memory), so the row's
//! [`Host`](super::Host) lends them a view of guest memory with the block's
//! span served from the store: [`View`] to read, [`ViewMut`] to write. The
//! guest sees the block only when the row moves it out (before a guest
//! call, and at the end of the row).

use guest_layout::memory::{GuestMemory, MemFault};

/// Where an access of `n` bytes at `addr` meets the store's span at `base`,
/// `len` bytes long: the buffer range, and the store offset it starts at.
fn overlap(base: u32, len: usize, addr: u32, n: usize) -> Option<(std::ops::Range<usize>, usize)> {
    let (a, b) = (u64::from(addr), u64::from(base));
    let lo = a.max(b);
    let hi = (a + n as u64).min(b + len as u64);
    if len == 0 || lo >= hi {
        return None;
    }
    Some(((lo - a) as usize..(hi - a) as usize, (lo - b) as usize))
}

/// Guest memory with the store's bytes over `[base, base + bytes.len())`.
pub struct View<'a> {
    pub inner: &'a dyn GuestMemory,
    pub base: u32,
    pub bytes: &'a [u8],
}

impl GuestMemory for View<'_> {
    fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        let Some((span, at)) = overlap(self.base, self.bytes.len(), addr, buf.len()) else {
            return self.inner.read(addr, buf);
        };
        let (start, end) = (span.start, span.end);
        if start > 0 {
            self.inner.read(addr, &mut buf[..start])?;
        }
        buf[start..end].copy_from_slice(&self.bytes[at..at + (end - start)]);
        if end < buf.len() {
            self.inner.read(addr.wrapping_add(end as u32), &mut buf[end..])?;
        }
        Ok(())
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), MemFault> {
        // A read view is never written; a write is a bug in the caller.
        Err(MemFault { addr, len: data.len() as u32, write: true })
    }

    fn sim_objects(&self) -> Option<&dyn guest_layout::Mem> {
        self.inner.sim_objects()
    }

    fn sim_players(&self) -> Option<&dyn guest_layout::Mem> {
        self.inner.sim_players()
    }
}

/// [`View`] to write: stores into the span go to the store, the rest to the
/// guest.
pub struct ViewMut<'a> {
    pub inner: &'a mut dyn GuestMemory,
    pub base: u32,
    pub bytes: &'a mut [u8],
}

impl GuestMemory for ViewMut<'_> {
    fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        View { inner: &*self.inner, base: self.base, bytes: &*self.bytes }.read(addr, buf)
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), MemFault> {
        let Some((span, at)) = overlap(self.base, self.bytes.len(), addr, data.len()) else {
            return self.inner.write(addr, data);
        };
        let (start, end) = (span.start, span.end);
        if start > 0 {
            self.inner.write(addr, &data[..start])?;
        }
        self.bytes[at..at + (end - start)].copy_from_slice(&data[start..end]);
        if end < data.len() {
            self.inner.write(addr.wrapping_add(end as u32), &data[end..])?;
        }
        Ok(())
    }

    fn sim_objects(&self) -> Option<&dyn guest_layout::Mem> {
        self.inner.sim_objects()
    }

    fn sim_players(&self) -> Option<&dyn guest_layout::Mem> {
        self.inner.sim_players()
    }
}

#[cfg(test)]
mod tests {
    use guest_layout::memory::FlatMemory;

    use super::*;

    fn guest() -> FlatMemory {
        let mut m = FlatMemory::new(0x1000, 0x100);
        m.write(0x1000, &[1; 0x100]).unwrap();
        m
    }

    #[test]
    fn a_read_inside_the_span_is_the_store() {
        let g = guest();
        let bytes = [7u8; 8];
        let v = View { inner: &g, base: 0x1010, bytes: &bytes };
        assert_eq!(v.u32(0x1010).unwrap(), 0x0707_0707);
        assert_eq!(v.u32(0x1020).unwrap(), 0x0101_0101);
    }

    #[test]
    fn a_read_across_the_edge_joins_both() {
        let g = guest();
        let bytes = [7u8; 8];
        let v = View { inner: &g, base: 0x1010, bytes: &bytes };
        assert_eq!(v.bytes(0x100e, 4).unwrap(), [1, 1, 7, 7]);
        assert_eq!(v.bytes(0x1016, 4).unwrap(), [7, 7, 1, 1]);
        assert_eq!(v.bytes(0x100e, 12).unwrap(), [1, 1, 7, 7, 7, 7, 7, 7, 7, 7, 1, 1]);
    }

    #[test]
    fn a_write_goes_to_the_store_inside_and_the_guest_outside() {
        let mut g = guest();
        let mut bytes = [0u8; 8];
        {
            let mut v = ViewMut { inner: &mut g, base: 0x1010, bytes: &mut bytes };
            v.write(0x100e, &[9, 9, 9, 9]).unwrap();
            v.set_u32(0x1014, 0xaabb_ccdd).unwrap();
            v.write(0x1016, &[5, 5, 5, 5]).unwrap();
        }
        assert_eq!(bytes, [9, 9, 0, 0, 0xdd, 0xcc, 5, 5]);
        assert_eq!(g.bytes(0x100e, 2).unwrap(), [9, 9]);
        assert_eq!(g.bytes(0x1018, 2).unwrap(), [5, 5]);
        assert_eq!(g.bytes(0x1010, 8).unwrap(), [1; 8], "the guest's copy of the span is untouched");
    }

    #[test]
    fn an_empty_span_is_the_guest() {
        let g = guest();
        let v = View { inner: &g, base: 0, bytes: &[] };
        assert_eq!(v.u32(0x1000).unwrap(), 0x0101_0101);
    }
}

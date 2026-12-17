//! Guest memory under a model's writes, the guest never written: the
//! callback's ([`super::predict`]), the walk's (`crate::particle_walk`),
//! the particle model's start and the contrail ribbon's.
//!
//! The written bytes are kept in 64-byte aligned chunks sorted by address
//! ([`Writes`]), each with a mask of the bytes it holds. A model writes a
//! few small spans (the walk the 0x54-byte input block and a singleton's
//! two words), so a read finds the chunks under it in a short search and
//! lays a whole chunk's bytes in one copy, where a map of bytes takes a
//! tree lookup a read and a node a byte written. A read sees exactly the
//! bytes the map would hold: the last write to each byte, over the guest.

use std::collections::BTreeMap;

use guest_layout::memory::{GuestMemory, MemFault};

/// A chunk's bytes (and its alignment).
const CHUNK: u32 = 64;

#[derive(Clone)]
struct Chunk {
    /// The first byte's address, a multiple of [`CHUNK`].
    base: u32,
    bytes: [u8; CHUNK as usize],
    /// Bit `i`: byte `i` is written.
    written: u64,
}

/// The mask of bytes `lo..=hi` of a chunk.
fn span(lo: u32, hi: u32) -> u64 {
    (u64::MAX >> (63 - hi)) & (u64::MAX << lo)
}

/// The bytes a model has written, by address.
#[derive(Clone, Default)]
pub(crate) struct Writes {
    /// Sorted by `base`, no two the same.
    chunks: Vec<Chunk>,
    /// The bytes written.
    len: usize,
}

impl Writes {
    /// The bytes written.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn find(&self, base: u32) -> Result<usize, usize> {
        self.chunks.binary_search_by_key(&base, |c| c.base)
    }

    /// The byte written at `at`, if one is.
    pub(crate) fn get(&self, at: u32) -> Option<u8> {
        let c = &self.chunks[self.find(at & !(CHUNK - 1)).ok()?];
        let o = at & (CHUNK - 1);
        (c.written >> o & 1 != 0).then_some(c.bytes[o as usize])
    }

    /// Whether every byte of `addr..=last` (`last >= addr`) is written.
    fn covers(&self, addr: u32, last: u32) -> bool {
        let mut a = addr;
        loop {
            let base = a & !(CHUNK - 1);
            let hi = last.min(base | (CHUNK - 1));
            let Ok(i) = self.find(base) else { return false };
            let m = span(a - base, hi - base);
            if self.chunks[i].written & m != m {
                return false;
            }
            if hi == last {
                return true;
            }
            a = hi + 1;
        }
    }

    /// The written bytes of `addr..=last` (`last >= addr`) laid over
    /// `buf`, whose first byte is `addr`'s.
    fn lay(&self, addr: u32, last: u32, buf: &mut [u8]) {
        let first = self.chunks.partition_point(|c| c.base < addr & !(CHUNK - 1));
        for c in &self.chunks[first..] {
            if c.base > last {
                break;
            }
            let (lo, hi) = (addr.max(c.base) - c.base, last.min(c.base | (CHUNK - 1)) - c.base);
            let whole = span(lo, hi);
            let m = c.written & whole;
            let at = (c.base + lo - addr) as usize;
            if m == whole {
                buf[at..at + (hi - lo + 1) as usize].copy_from_slice(&c.bytes[lo as usize..=hi as usize]);
            } else {
                let mut bits = m;
                while bits != 0 {
                    let o = bits.trailing_zeros();
                    bits &= bits - 1;
                    buf[(c.base + o - addr) as usize] = c.bytes[o as usize];
                }
            }
        }
    }

    /// `data` written at `addr`, byte `i` at `addr + i` wrapping the
    /// address space.
    fn set(&mut self, addr: u32, data: &[u8]) {
        let mut i = 0;
        while i < data.len() {
            let a = addr.wrapping_add(i as u32);
            let base = a & !(CHUNK - 1);
            let o = (a - base) as usize;
            let n = (CHUNK as usize - o).min(data.len() - i);
            let k = match self.find(base) {
                Ok(k) => k,
                Err(k) => {
                    self.chunks.insert(k, Chunk { base, bytes: [0; CHUNK as usize], written: 0 });
                    k
                }
            };
            let c = &mut self.chunks[k];
            c.bytes[o..o + n].copy_from_slice(&data[i..i + n]);
            let m = span(o as u32, (o + n - 1) as u32);
            self.len += (m & !c.written).count_ones() as usize;
            c.written |= m;
            i += n;
        }
    }

    /// Every byte written, by address.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (u32, u8)> + '_ {
        self.chunks.iter().flat_map(|c| {
            (0..CHUNK).filter(move |&o| c.written >> o & 1 != 0).map(move |o| (c.base + o, c.bytes[o as usize]))
        })
    }

    /// The bytes written as a map, the models' answer.
    pub(crate) fn into_map(self) -> BTreeMap<u32, u8> {
        self.iter().collect()
    }
}

/// Guest memory under the model's writes; the guest is never written.
pub(crate) struct Overlay<'a> {
    pub(crate) base: &'a dyn GuestMemory,
    pub(crate) writes: Writes,
}

impl<'a> Overlay<'a> {
    /// Over `base`, nothing written yet.
    pub(crate) fn new(base: &'a dyn GuestMemory) -> Self {
        Overlay { base, writes: Writes::default() }
    }
}

impl GuestMemory for Overlay<'_> {
    fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        self.base.read(addr, buf)?;
        if buf.is_empty() || self.writes.is_empty() {
            return Ok(());
        }
        // The chunks under the read; one that wraps the address space goes
        // by byte.
        match addr.checked_add(buf.len() as u32 - 1) {
            Some(last) => self.writes.lay(addr, last, buf),
            None => {
                for (i, b) in buf.iter_mut().enumerate() {
                    if let Some(w) = self.writes.get(addr.wrapping_add(i as u32)) {
                        *b = w;
                    }
                }
            }
        }
        Ok(())
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), MemFault> {
        // The guest's store faults where its read would. Bytes all written
        // before were read then (the base is not written), so they read.
        let len = data.len() as u32;
        let rewritten = len > 0 && addr.checked_add(len - 1).is_some_and(|last| self.writes.covers(addr, last));
        if !rewritten {
            let mut small = [0u8; 16];
            if data.len() <= small.len() {
                self.base.read(addr, &mut small[..data.len()])?;
            } else {
                self.base.read(addr, &mut vec![0; data.len()])?;
            }
        }
        self.writes.set(addr, data);
        Ok(())
    }
}

#[cfg(test)]
mod tests;

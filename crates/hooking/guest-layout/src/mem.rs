//! The memory a view reads: two byte-level methods, generic so a field
//! read through a concrete memory compiles to a bounds check and a load.

/// A failed guest access. `addr` is where the access started.
///
/// `guest_layout::memory::MemFault` is this type, so `?` moves faults between views and
/// engine code without a conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fault {
    pub addr: u32,
    pub len: u32,
    pub write: bool,
}

/// Byte-addressed guest memory a view reads. All or nothing: a read that
/// faults leaves `buf` unspecified.
///
/// `engine` implements it for `dyn guest_layout::memory::GuestMemory`, its fake guest
/// and its flat memory, so views take what engine code already holds.
///
/// A span method ([`Self::read_fields`], [`MemMut::write_fields`]) moves
/// several fields of one record in one access when the memory can promise
/// that is what the field accesses would do ([`Self::read_plain`]), and
/// otherwise makes the field accesses one by one, in order: the same bytes,
/// the same fault at the same address (docs/hooking/guest-layout/guest-layout.md,
/// "Span accesses").
pub trait Mem {
    fn read_bytes(&self, addr: u32, buf: &mut [u8]) -> Result<(), Fault>;

    /// Fill `buf` from `addr` in one access when every byte of the span is
    /// plain memory: readable, so the read cannot fault, and read as it is
    /// (no zeros for an unmapped page, nothing noted), so one read gives
    /// exactly what reading any split of the span in turn gives. `false`,
    /// with `buf` unspecified and nothing else changed, when this memory
    /// cannot promise that; the caller then reads field by field. The
    /// default promises nothing.
    #[inline]
    fn read_plain(&self, _addr: u32, _buf: &mut [u8]) -> bool {
        false
    }

    /// The fields `fields` (each `(offset, len)` into `buf`, `buf` being
    /// the span from `base`) read into `buf` at their offsets: the whole
    /// span in one [`Self::read_plain`] when there is more than one field
    /// and the memory allows it, else each field's [`Self::read_bytes`] in
    /// the order given, the first fault returned. The bytes of `buf`
    /// outside the fields are unspecified.
    #[inline]
    fn read_fields(&self, base: u32, buf: &mut [u8], fields: &[(u32, u32)]) -> Result<(), Fault> {
        if fields.len() > 1 && self.read_plain(base, buf) {
            return Ok(());
        }
        for &(off, len) in fields {
            let (at, n) = (off as usize, len as usize);
            self.read_bytes(base.wrapping_add(off), &mut buf[at..at + n])?;
        }
        Ok(())
    }
}

/// Guest memory a view writes.
pub trait MemMut: Mem {
    fn write_bytes(&mut self, addr: u32, data: &[u8]) -> Result<(), Fault>;

    /// Store `data` at `addr` in one access when every byte of the span is
    /// plain writable memory, so the store cannot fault or be dropped and
    /// lands as storing any split of it in turn would (a write watch or
    /// write log sees the one range). `false`, nothing written, when this
    /// memory cannot promise that. The default promises nothing.
    #[inline]
    fn write_plain(&mut self, _addr: u32, _data: &[u8]) -> bool {
        false
    }

    /// The fields `fields` (each `(offset, len)` into `image`, `image`
    /// being the span from `base`) written from `image`, in the order
    /// given. Fields that follow each other with no gap form a run, stored
    /// in one [`Self::write_plain`] when the memory allows it; any other
    /// field, and each field of a run the memory refuses, is its own
    /// [`Self::write_bytes`], the first fault returned. Only the fields'
    /// bytes are written: a gap between fields is never stored.
    #[inline]
    fn write_fields(&mut self, base: u32, image: &[u8], fields: &[(u32, u32)]) -> Result<(), Fault> {
        let mut i = 0;
        while i < fields.len() {
            let (start, mut end, mut j) = (fields[i].0, fields[i].0 + fields[i].1, i + 1);
            while j < fields.len() && fields[j].0 == end {
                end += fields[j].1;
                j += 1;
            }
            let run = &image[start as usize..end as usize];
            if j - i == 1 || !self.write_plain(base.wrapping_add(start), run) {
                for &(off, len) in &fields[i..j] {
                    let (at, n) = (off as usize, len as usize);
                    self.write_bytes(base.wrapping_add(off), &image[at..at + n])?;
                }
            }
            i = j;
        }
        Ok(())
    }
}

impl<M: Mem + ?Sized> Mem for &M {
    #[inline]
    fn read_bytes(&self, addr: u32, buf: &mut [u8]) -> Result<(), Fault> {
        (**self).read_bytes(addr, buf)
    }
    #[inline]
    fn read_plain(&self, addr: u32, buf: &mut [u8]) -> bool {
        (**self).read_plain(addr, buf)
    }
}

impl<M: Mem + ?Sized> Mem for &mut M {
    #[inline]
    fn read_bytes(&self, addr: u32, buf: &mut [u8]) -> Result<(), Fault> {
        (**self).read_bytes(addr, buf)
    }
    #[inline]
    fn read_plain(&self, addr: u32, buf: &mut [u8]) -> bool {
        (**self).read_plain(addr, buf)
    }
}

impl<M: MemMut + ?Sized> MemMut for &mut M {
    #[inline]
    fn write_bytes(&mut self, addr: u32, data: &[u8]) -> Result<(), Fault> {
        (**self).write_bytes(addr, data)
    }
    #[inline]
    fn write_plain(&mut self, addr: u32, data: &[u8]) -> bool {
        (**self).write_plain(addr, data)
    }
}

/// One contiguous run of guest memory starting at `base`, for tests and
/// for consumers that copied a region out (a snapshot, a film keyframe).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlatRam {
    base: u32,
    bytes: Vec<u8>,
}

impl FlatRam {
    /// `len` zero bytes at `base`.
    pub fn new(base: u32, len: usize) -> Self {
        FlatRam {
            base,
            bytes: vec![0; len],
        }
    }

    /// `bytes` at `base`.
    pub fn from_bytes(base: u32, bytes: Vec<u8>) -> Self {
        FlatRam { base, bytes }
    }

    pub fn base(&self) -> u32 {
        self.base
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    fn span(&self, addr: u32, len: usize) -> Option<std::ops::Range<usize>> {
        let start = addr.checked_sub(self.base)? as usize;
        let end = start.checked_add(len)?;
        (end <= self.bytes.len()).then_some(start..end)
    }
}

impl Mem for FlatRam {
    #[inline]
    fn read_bytes(&self, addr: u32, buf: &mut [u8]) -> Result<(), Fault> {
        let r = self.span(addr, buf.len()).ok_or(Fault {
            addr,
            len: buf.len() as u32,
            write: false,
        })?;
        buf.copy_from_slice(&self.bytes[r]);
        Ok(())
    }
    /// A flat run has no partial mappings: a read that succeeds is plain.
    #[inline]
    fn read_plain(&self, addr: u32, buf: &mut [u8]) -> bool {
        self.read_bytes(addr, buf).is_ok()
    }
}

impl MemMut for FlatRam {
    #[inline]
    fn write_bytes(&mut self, addr: u32, data: &[u8]) -> Result<(), Fault> {
        let r = self.span(addr, data.len()).ok_or(Fault {
            addr,
            len: data.len() as u32,
            write: true,
        })?;
        self.bytes[r].copy_from_slice(data);
        Ok(())
    }
    #[inline]
    fn write_plain(&mut self, addr: u32, data: &[u8]) -> bool {
        self.write_bytes(addr, data).is_ok()
    }
}

//! The visitor's disc as a `Read + Seek` stream: what `vfs::DiscBackend`
//! takes for D:. The page keeps the `File`; every read is a synchronous
//! `h2rt.read_at` into this module's memory, so a 7 GB image is never
//! loaded whole ([`PageDisc`], as `h2-web`'s `PageFile`).

use std::io::{self, Read, Seek, SeekFrom};

/// Random-access bytes of a known size.
pub trait DiscSource {
    /// Size in bytes.
    fn size(&self) -> u64;
    /// Copy up to `buf.len()` bytes at `offset`; 0 at the end.
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize>;
}

/// A disc held in memory: tests, and images small enough to fetch whole.
pub struct BytesDisc(pub Vec<u8>);

impl DiscSource for BytesDisc {
    fn size(&self) -> u64 {
        self.0.len() as u64
    }
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let Some(rest) = usize::try_from(offset).ok().and_then(|o| self.0.get(o..)) else {
            return Ok(0);
        };
        let n = rest.len().min(buf.len());
        buf[..n].copy_from_slice(&rest[..n]);
        Ok(n)
    }
}

/// A file the page holds under `handle`.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
#[derive(Debug, Clone, Copy)]
pub struct PageDisc {
    handle: u32,
    size: u64,
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
impl PageDisc {
    pub fn new(handle: u32) -> Self {
        // SAFETY: a plain import with no pointers.
        let size = unsafe { crate::host::file_size(handle) } as u64;
        Self { handle, size }
    }
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
impl DiscSource for PageDisc {
    fn size(&self) -> u64 {
        self.size
    }
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let len = buf.len().min(u32::MAX as usize) as u32;
        // SAFETY: `buf` is this module's writable memory, at least `len` bytes.
        Ok(unsafe { crate::host::read_at(self.handle, offset as f64, buf.as_mut_ptr(), len) } as usize)
    }
}

/// A [`DiscSource`] as a stream.
pub struct DiscReader<S> {
    source: S,
    pos: u64,
}

impl<S: DiscSource> DiscReader<S> {
    pub fn new(source: S) -> Self {
        Self { source, pos: 0 }
    }
}

impl<S: DiscSource> Read for DiscReader<S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let size = self.source.size();
        if self.pos >= size || buf.is_empty() {
            return Ok(0);
        }
        let want = buf.len().min(usize::try_from(size - self.pos).unwrap_or(usize::MAX));
        let got = self.source.read_at(self.pos, &mut buf[..want])?;
        self.pos += got as u64;
        Ok(got)
    }
}

impl<S: DiscSource> Seek for DiscReader<S> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let next = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(d) => self.source.size().checked_add_signed(d),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        };
        self.pos = next.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "seek before the start"))?;
        Ok(self.pos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reader_reads_seeks_and_stops_at_the_end() {
        let mut r = DiscReader::new(BytesDisc((0..10).collect()));
        let mut b = [0u8; 4];
        r.read_exact(&mut b).unwrap();
        assert_eq!(b, [0, 1, 2, 3]);
        assert_eq!(r.seek(SeekFrom::End(-2)).unwrap(), 8);
        assert_eq!(r.read(&mut b).unwrap(), 2);
        assert_eq!(&b[..2], &[8, 9]);
        assert_eq!(r.read(&mut b).unwrap(), 0);
        assert_eq!(r.seek(SeekFrom::Current(-9)).unwrap(), 1);
        assert!(r.seek(SeekFrom::Current(-2)).is_err());
        assert_eq!(r.seek(SeekFrom::Start(20)).unwrap(), 20);
        assert_eq!(r.read(&mut b).unwrap(), 0);
    }
}

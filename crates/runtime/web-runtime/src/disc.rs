//! The visitor's disc as random-access bytes ([`DiscSource`]):
//! `storage::open_disc` shares it between the guest's D: backend and the
//! host-side readers (`storage::SharedDisc`). The page keeps the `File`;
//! every read is a synchronous `h2rt.read_at` into this module's memory, so
//! a 7 GB image is never loaded whole ([`PageDisc`], as `h2-web`'s
//! `PageFile`).

use std::io;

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

//! A file's bytes read through a shared reader rather than opened by a
//! host path: the browser's disc, which the page holds as a `File` and
//! reads on demand (docs/runtime/vfs/storage.md, "Filesystem implementations";
//! docs/runtime/web-runtime/web-runtime.md, "Host services").

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::Arc;

/// Random-access bytes of a known size, shared between readers. Reads take
/// `&self`: an implementor with a stateful handle locks it inside.
pub trait ReadAt {
    /// Size in bytes.
    fn size(&self) -> u64;
    /// Copy up to `buf.len()` bytes at `offset`; 0 at the end.
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize>;
}

/// `len` bytes at `offset` of a [`ReadAt`]: a file inside an image read
/// through the image's shared reader. Read-only; clones share the reader.
#[derive(Clone)]
pub struct StreamFile {
    pub reader: Arc<dyn ReadAt + Send + Sync>,
    pub offset: u64,
    pub len: u64,
}

impl std::fmt::Debug for StreamFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamFile")
            .field("offset", &self.offset)
            .field("len", &self.len)
            .finish_non_exhaustive()
    }
}

impl StreamFile {
    /// The whole of `reader`.
    pub fn whole(reader: Arc<dyn ReadAt + Send + Sync>) -> Self {
        let len = reader.size();
        Self { reader, offset: 0, len }
    }
    /// The region's length.
    pub fn len(&self) -> u64 {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    /// Up to `buf.len()` bytes at `offset` within the region; 0 at its end.
    pub fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.len.saturating_sub(offset).min(buf.len() as u64) as usize;
        if n == 0 {
            return Ok(0);
        }
        self.reader.read_at(self.offset + offset, &mut buf[..n])
    }
    /// Exactly `buf.len()` bytes at `offset` within the region.
    pub fn read_exact_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        let mut at = 0;
        while at < buf.len() {
            match self.read_at(offset + at as u64, &mut buf[at..])? {
                0 => return Err(io::ErrorKind::UnexpectedEof.into()),
                n => at += n,
            }
        }
        Ok(())
    }
    /// All of the region, in memory.
    pub fn read_all(&self) -> io::Result<Vec<u8>> {
        let len = usize::try_from(self.len).map_err(|_| io::Error::other("file too large"))?;
        let mut out = vec![0; len];
        self.read_exact_at(0, &mut out)?;
        Ok(out)
    }
    /// The region as a seekable stream, its offsets from the region's start.
    pub fn reader(&self) -> StreamReader {
        StreamReader { file: self.clone(), pos: 0 }
    }
}

/// A [`StreamFile`] as `Read + Seek`.
#[derive(Debug, Clone)]
pub struct StreamReader {
    file: StreamFile,
    pos: u64,
}

impl Read for StreamReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.file.read_at(self.pos, buf)?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for StreamReader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let next = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(d) => self.file.len.checked_add_signed(d),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        };
        self.pos = next
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "seek before the start"))?;
        Ok(self.pos)
    }
}

impl ReadAt for [u8] {
    fn size(&self) -> u64 {
        self.len() as u64
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let Some(rest) = usize::try_from(offset).ok().and_then(|o| self.get(o..)) else {
            return Ok(0);
        };
        let n = rest.len().min(buf.len());
        buf[..n].copy_from_slice(&rest[..n]);
        Ok(n)
    }
}

impl ReadAt for Vec<u8> {
    fn size(&self) -> u64 {
        self.len() as u64
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.as_slice().read_at(offset, buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region() -> StreamFile {
        let bytes: Arc<dyn ReadAt + Send + Sync> = Arc::new((0..32u8).collect::<Vec<_>>());
        StreamFile { reader: bytes, offset: 10, len: 8 }
    }

    #[test]
    fn a_region_reads_its_own_bytes_and_stops_at_its_end() {
        let file = region();
        assert_eq!(file.read_all().unwrap(), (10..18).collect::<Vec<u8>>());
        let mut b = [0u8; 4];
        assert_eq!(file.read_at(6, &mut b).unwrap(), 2);
        assert_eq!(&b[..2], &[16, 17]);
        assert_eq!(file.read_at(8, &mut b).unwrap(), 0);
        assert!(file.read_exact_at(6, &mut b).is_err());
    }

    #[test]
    fn its_reader_seeks_within_the_region() {
        let mut r = region().reader();
        let mut b = [0u8; 3];
        r.read_exact(&mut b).unwrap();
        assert_eq!(b, [10, 11, 12]);
        assert_eq!(r.seek(SeekFrom::End(-2)).unwrap(), 6);
        assert_eq!(r.read(&mut b).unwrap(), 2);
        assert_eq!(&b[..2], &[16, 17]);
        assert_eq!(r.read(&mut b).unwrap(), 0);
        assert_eq!(r.seek(SeekFrom::Current(-7)).unwrap(), 1);
        r.read_exact(&mut b).unwrap();
        assert_eq!(b, [11, 12, 13]);
        assert!(r.seek(SeekFrom::Current(-5)).is_err());
        assert_eq!(r.seek(SeekFrom::Start(40)).unwrap(), 40);
        assert_eq!(r.read(&mut b).unwrap(), 0);
    }
}

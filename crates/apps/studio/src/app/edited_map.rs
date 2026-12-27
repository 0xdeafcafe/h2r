//! A map opened with a document's edits laid over its bytes, so that what
//! reads a map reads it as it is once the edits save.

use std::io::{Read, Seek};

use map::Map;

/// A map reader of any kind. A worker can have it.
pub trait ReadSeek: Read + Seek + Send {}
impl<T: Read + Seek + Send> ReadSeek for T {}
/// A map opened through [`ReadSeek`].
pub type AnyMap = Map<Box<dyn ReadSeek>>;

pub(super) fn open_reader(
    r: Box<dyn ReadSeek>,
    region: Option<(u64, u64)>,
    name: &str,
) -> Result<AnyMap, String> {
    match region {
        None => Map::from_reader(r),
        Some((base, len)) => Map::from_region(r, base, len),
    }
    .map_err(|e| format!("{name}: {e}"))
}

/// A reader with byte runs laid over it, `(offset in the reader, bytes)`:
/// a read returns the runs' bytes where they cover it and the reader's
/// elsewhere.
pub struct Patched<R> {
    inner: R,
    /// Where the next read starts.
    at: u64,
    /// Where `inner` is, when known: a read that starts there does not
    /// seek it (a buffered reader's seek drops its buffer).
    inner_at: Option<u64>,
    runs: Vec<(u64, Vec<u8>)>,
}

impl<R> Patched<R> {
    pub fn new(inner: R, mut runs: Vec<(u64, Vec<u8>)>) -> Self {
        runs.sort_by_key(|r| r.0);
        Self {
            inner,
            at: 0,
            inner_at: None,
            runs,
        }
    }
}

impl<R: Read + Seek> Read for Patched<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.inner_at != Some(self.at) {
            self.inner.seek(std::io::SeekFrom::Start(self.at))?;
        }
        let n = self.inner.read(buf)?;
        let (lo, hi) = (self.at, self.at + n as u64);
        for (start, bytes) in &self.runs {
            let end = start + bytes.len() as u64;
            if *start >= hi {
                break;
            }
            if end <= lo {
                continue;
            }
            let (from, to) = (lo.max(*start), hi.min(end));
            buf[(from - lo) as usize..(to - lo) as usize]
                .copy_from_slice(&bytes[(from - start) as usize..(to - start) as usize]);
        }
        self.at = hi;
        self.inner_at = Some(hi);
        Ok(n)
    }
}

impl<R: Read + Seek> Seek for Patched<R> {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        let at = match to {
            std::io::SeekFrom::Start(n) => Some(n),
            std::io::SeekFrom::Current(d) => self.at.checked_add_signed(d),
            std::io::SeekFrom::End(d) => {
                let end = self.inner.seek(std::io::SeekFrom::End(0))?;
                self.inner_at = Some(end);
                end.checked_add_signed(d)
            }
        };
        self.at = at.ok_or_else(|| std::io::Error::other("seek before the start"))?;
        Ok(self.at)
    }
}

/// What opens a map: its reader, its region in it, a name for its errors.
pub(super) type Reader = (Box<dyn ReadSeek>, Option<(u64, u64)>, String);

/// The map `reader` opens with `patches` laid over it, by address.
pub(super) fn open_edited(reader: impl Fn() -> Result<Reader, String>, patches: Vec<(u32, Vec<u8>)>) -> Result<AnyMap, String> {
    let (r, region, name) = edited_reader(reader, patches)?;
    open_reader(r, region, &name)
}

/// The reader [`open_edited`] opens the map from.
pub(super) fn edited_reader(reader: impl Fn() -> Result<Reader, String>, patches: Vec<(u32, Vec<u8>)>) -> Result<Reader, String> {
    let (r, region, name) = reader()?;
    if patches.is_empty() {
        return Ok((r, region, name));
    }
    let plain = open_reader(r, region, &name)?;
    let base = region.map_or(0, |(at, _)| at);
    let mut runs = Vec::with_capacity(patches.len());
    for (address, bytes) in patches {
        let len = u32::try_from(bytes.len()).map_err(|_| "an edit too long to place")?;
        let at = plain
            .file_offset(address, len)
            .map_err(|e| format!("the edit at {address:#010x}: {e}"))?;
        runs.push((base + at, bytes));
    }
    let (r, region, name) = reader()?;
    Ok((Box::new(Patched::new(r, runs)), region, name))
}

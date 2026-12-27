//! A map opened with a document's edits laid over its bytes, so that what
//! reads a map reads it as it is once the edits save.

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::Arc;

use ::content::patch::{self, Overlay};
use map::Map;
use scenario_edit::TagMove;
use scenario_edit::save::move_tag;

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

/// A map's bytes in the file or disc image that holds it.
pub(super) struct MapBytes {
    from: Box<dyn ReadSeek>,
    base: u64,
    len: u64,
    /// Where `from` is, when known: a read that starts there does not seek
    /// it, which would drop its buffer.
    at: Option<u64>,
}

impl MapBytes {
    pub(super) fn new(mut from: Box<dyn ReadSeek>, region: Option<(u64, u64)>) -> Result<Self, String> {
        let (base, len) = match region {
            Some(region) => region,
            None => (0, from.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?),
        };
        Ok(Self { from, base, len, at: None })
    }
}

impl patch::Source for MapBytes {
    fn size(&self) -> u64 {
        self.len
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let want = self.len.saturating_sub(offset).min(buf.len() as u64) as usize;
        if want == 0 {
            return Ok(0);
        }
        let at = self.base + offset;
        if self.at != Some(at) {
            self.from.seek(SeekFrom::Start(at))?;
        }
        self.at = None;
        let n = self.from.read(&mut buf[..want])?;
        self.at = Some(at + n as u64);
        Ok(n)
    }
}

/// A map's bytes with others over them and after them.
pub(super) struct Built {
    pub(super) overlay: Arc<Overlay>,
    pub(super) map: MapBytes,
}

impl patch::Source for Built {
    fn size(&self) -> u64 {
        self.overlay.len()
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.overlay.read_at(&mut self.map, offset, buf)
    }
}

/// The map `reader` opens with `moved` in it: tags written whole after
/// everything else, where a save writes them ([`move_tag`]). They name raw
/// data that is there already.
pub(super) fn with_moved(reader: impl Fn() -> Result<Reader, String>, moved: &[TagMove]) -> Result<Reader, String> {
    if moved.is_empty() {
        return reader();
    }
    let (from, region, name) = reader()?;
    let mut map = open_reader(from, region, &name)?;
    let mut editor = map.edit();
    for tag in moved {
        move_tag(&mut editor, tag).map_err(|e| format!("{name}: {e}"))?;
    }
    let runs = editor.over_source().map_err(|e| format!("{name}: {e}"))?;
    let (from, region, name) = reader()?;
    let map = MapBytes::new(from, region)?;
    let mut overlay = Overlay::new(map.len);
    for (at, bytes) in runs {
        overlay.write_owned(at, bytes);
    }
    Ok((Box::new(patch::Reader::new(Built { overlay: Arc::new(overlay), map })), None, name))
}

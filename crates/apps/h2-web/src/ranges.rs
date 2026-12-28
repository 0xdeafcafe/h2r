//! A map's document carried between the disc worker and Studio's page
//! (docs/apps/studio-web/web-editor.md, "How files get in").
//!
//! The worker reads the disc; Studio, on the page's main thread, cannot
//! (`FileReaderSync` is a worker's only). So the worker loads the
//! document over a [`Recorder`], which keeps every byte range the load
//! read, and sends those ranges as one buffer ([`Ranges::encode`]). Studio
//! gives them a path in its file system as a [`SentMap`] and loads the same
//! document from it: the same reads, the same answers, and a read outside
//! them is an error, not a stall. Only
//! the map's header, index, strings and metadata cross, not the map.
//!
//! The save goes the other way: Studio sends the document's edits as
//! patches ([`encode_patches`]) and the worker writes the patched map
//! from the disc ([`save_patched`]).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{self, Read, Seek, SeekFrom, Write};

use std::rc::Rc;

use map::Map;
use tags::registry::Registry;

use crate::doc::WebDoc;

const MAGIC: &[u8; 4] = b"H2RR";
const VERSION: u32 = 2;
const PATCH_MAGIC: &[u8; 4] = b"H2RP";

/// The bytes a load read from a container: where the map sits in it and
/// every range read, by absolute offset, merged where they touch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ranges {
    /// The map's region of the container.
    pub base: u64,
    pub len: u64,
    /// The container's length, as `SeekFrom::End` answers it.
    pub end: u64,
    pub(crate) runs: BTreeMap<u64, Vec<u8>>,
    /// For an open document only, the worker's tag references in map order.
    pub links: Vec<u8>,
}

impl Ranges {
    /// Every byte held.
    pub fn held(&self) -> u64 {
        self.runs.values().map(|r| r.len() as u64).sum()
    }

    /// The runs, by offset.
    pub fn runs(&self) -> impl Iterator<Item = (u64, &[u8])> {
        self.runs.iter().map(|(&o, b)| (o, b.as_slice()))
    }

    /// Keep `run`, which touches no run kept before it.
    pub(crate) fn keep_run(&mut self, offset: u64, run: Vec<u8>) {
        self.runs.insert(offset, run);
    }

    /// Keep `bytes` read at `offset`, merged with the runs they touch.
    pub(crate) fn keep(&mut self, offset: u64, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        let mut start = offset;
        let mut end = offset + bytes.len() as u64;
        // Runs that overlap or touch [start, end), the first possibly
        // starting before it.
        let touching: Vec<u64> = self
            .runs
            .range(..=end)
            .filter(|(o, b)| **o + b.len() as u64 >= start)
            .map(|(o, _)| *o)
            .collect();
        let mut parts = Vec::new();
        for o in touching {
            let b = self.runs.remove(&o).expect("a run just listed");
            start = start.min(o);
            end = end.max(o + b.len() as u64);
            parts.push((o, b));
        }
        let mut run = vec![0u8; (end - start) as usize];
        for (o, b) in parts {
            let at = (o - start) as usize;
            run[at..at + b.len()].copy_from_slice(&b);
        }
        let at = (offset - start) as usize;
        run[at..at + bytes.len()].copy_from_slice(bytes);
        self.runs.insert(start, run);
    }

    /// The bytes at `offset`, as many as one run holds up to `want`.
    pub(crate) fn at(&self, offset: u64, want: usize) -> Option<&[u8]> {
        let (&o, b) = self.runs.range(..=offset).next_back()?;
        let skip = (offset - o) as usize;
        (skip < b.len()).then(|| &b[skip..b.len().min(skip + want)])
    }

    /// One buffer: `"H2RR"`, version, base, len, end, the run count, then
    /// each run's offset, length and bytes, then the length and bytes
    /// of the document's reference list. Little-endian.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.encoded_len());
        self.encode_into(&mut out);
        out
    }

    /// How long [`Ranges::encode`]'s buffer is.
    pub fn encoded_len(&self) -> usize {
        40 + self.held() as usize + self.runs.len() * 12 + self.links.len()
    }

    /// [`Ranges::encode`] at the end of `out`.
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&VERSION.to_le_bytes());
        for v in [self.base, self.len, self.end] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&(self.runs.len() as u32).to_le_bytes());
        for (o, b) in &self.runs {
            out.extend_from_slice(&o.to_le_bytes());
            out.extend_from_slice(&(b.len() as u32).to_le_bytes());
            out.extend_from_slice(b);
        }
        out.extend_from_slice(&(self.links.len() as u32).to_le_bytes());
        out.extend_from_slice(&self.links);
    }

    /// The ranges [`Ranges::encode`] wrote.
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        let mut r = Cursor { bytes, at: 0 };
        if r.take(4)? != MAGIC {
            return Err("not a map's ranges".into());
        }
        let version = r.u32()?;
        if version != VERSION {
            return Err(format!("ranges version {version}, this build reads {VERSION}"));
        }
        let (base, len, end) = (r.u64()?, r.u64()?, r.u64()?);
        let mut out = Ranges { base, len, end, ..Default::default() };
        for _ in 0..r.u32()? {
            let o = r.u64()?;
            let n = r.u32()? as usize;
            out.keep(o, r.take(n)?);
        }
        let len = r.u32()? as usize;
        out.links = r.take(len)?.to_vec();
        if r.at != bytes.len() {
            return Err("bytes after the last range".into());
        }
        Ok(out)
    }
}

pub(crate) struct Cursor<'a> {
    pub(crate) bytes: &'a [u8],
    pub(crate) at: usize,
}

impl<'a> Cursor<'a> {
    pub(crate) fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.bytes.len()).ok_or("the buffer ends early")?;
        let s = &self.bytes[self.at..end];
        self.at = end;
        Ok(s)
    }
    pub(crate) fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().expect("four bytes")))
    }
    fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().expect("eight bytes")))
    }
}

/// A reader that keeps every range read through it, in ranges its
/// maker holds too (the map that reads through it keeps the reader).
pub struct Recorder<R> {
    inner: R,
    pos: u64,
    ranges: Rc<RefCell<Ranges>>,
}

impl<R: Read + Seek> Recorder<R> {
    pub fn new(mut inner: R, base: u64, len: u64) -> io::Result<Self> {
        let end = inner.seek(SeekFrom::End(0))?;
        inner.seek(SeekFrom::Start(0))?;
        let ranges = Rc::new(RefCell::new(Ranges { base, len, end, ..Default::default() }));
        Ok(Self { inner, pos: 0, ranges })
    }

    /// The ranges this reader fills.
    pub fn ranges(&self) -> Rc<RefCell<Ranges>> {
        Rc::clone(&self.ranges)
    }
}

impl<R: Read> Read for Recorder<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        // Once the recorded region has been taken, later reads (BSP
        // references) go straight through without retaining another copy.
        let mut ranges = self.ranges.borrow_mut();
        if ranges.len != 0 {
            ranges.keep(self.pos, &buf[..n]);
        }
        self.pos += n as u64;
        Ok(n)
    }
}

impl<R: Seek> Seek for Recorder<R> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.pos = self.inner.seek(to)?;
        Ok(self.pos)
    }
}

/// A map as a file made of the [`Ranges`] a load read: offset zero is the
/// map's first byte, the size is the map's, and a read outside the ranges
/// is an error.
pub struct SentMap(Ranges);

impl SentMap {
    /// Refused when the map does not fit the container the ranges name.
    pub fn new(ranges: Ranges) -> Result<Self, String> {
        match ranges.base.checked_add(ranges.len) {
            Some(end) if end <= ranges.end => Ok(Self(ranges)),
            _ => Err(format!("a map of {} bytes does not fit its container's {}", ranges.len, ranges.end)),
        }
    }
}

impl hostfs::ReadOnly for SentMap {
    fn size(&self) -> u64 {
        self.0.len
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let left = self.0.len.saturating_sub(offset);
        let want = buf.len().min(usize::try_from(left).unwrap_or(usize::MAX));
        if want == 0 {
            return Ok(0);
        }
        let got = self.0.at(self.0.base + offset, want).ok_or_else(|| {
            io::Error::other(format!("{offset:#x}: not among the bytes the disc worker sent"))
        })?;
        buf[..got.len()].copy_from_slice(got);
        Ok(got.len())
    }
}

/// Load the document of the map at `base`, `len` of `reader`, and the
/// ranges the load read.
pub fn record<R: Read + Seek>(
    reader: R,
    base: u64,
    len: u64,
    registry: &'static Registry,
) -> Result<(WebDoc, Ranges), String> {
    let rec = Recorder::new(reader, base, len).map_err(|e| e.to_string())?;
    let ranges = rec.ranges();
    let mut map = Map::from_region(rec, base, len).map_err(|e| e.to_string())?;
    let doc = WebDoc::load(&mut map, registry).map_err(|e| e.to_string())?;
    // End the recording before looking at BSPs. Their references cross
    // to the page, but the structures' payloads stay on the worker.
    let mut sent = std::mem::take(&mut *ranges.borrow_mut());
    sent.links = crate::tag_lists::from_metadata(&mut map, registry, &doc.meta, true)
        .map_err(|e| e.to_string())?.encode();
    Ok((doc, sent))
}

/// Patches as one buffer: `"H2RP"`, the count, then each patch's
/// metadata address, length and bytes. Little-endian.
pub fn encode_patches(patches: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(PATCH_MAGIC);
    out.extend_from_slice(&(patches.len() as u32).to_le_bytes());
    for (a, b) in patches {
        out.extend_from_slice(&a.to_le_bytes());
        out.extend_from_slice(&(b.len() as u32).to_le_bytes());
        out.extend_from_slice(b);
    }
    out
}

/// The patches [`encode_patches`] wrote.
pub fn decode_patches(bytes: &[u8]) -> Result<Vec<(u32, Vec<u8>)>, String> {
    let mut r = Cursor { bytes, at: 0 };
    if r.take(4)? != PATCH_MAGIC {
        return Err("not a list of patches".into());
    }
    let mut out = Vec::new();
    for _ in 0..r.u32()? {
        let a = r.u32()?;
        let n = r.u32()? as usize;
        out.push((a, r.take(n)?.to_vec()));
    }
    if r.at != bytes.len() {
        return Err("bytes after the last patch".into());
    }
    Ok(out)
}

/// Write `map` with `patches` written into its metadata, through the
/// lossless writer: every other byte is the source's, and the header
/// checksum is refreshed. Returns the bytes written.
pub fn save_patched<R: Read + Seek>(
    map: &mut Map<R>,
    patches: &[(u32, Vec<u8>)],
    out: &mut (impl Write + Seek),
) -> Result<u64, String> {
    let mut e = map.edit();
    for (address, bytes) in patches {
        e.patch_metadata(*address, bytes).map_err(|err| format!("{address:#x}: {err}"))?;
    }
    e.write_to(out).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests;

//! A cache slot file served as a view of its source map: the slot's
//! 0x800-byte header is an overlay the VFS keeps, every byte past it is
//! read from the source, and the file is as long as the slot's capacity
//! (docs/runtime/cache-slots.md, "Slot views").

use crate::{Error, FileSource, HostFile, SLOT_HEADER_LEN, StreamFile};
use content::patch::Source;
use std::sync::Arc;

const HEADER: u64 = SLOT_HEADER_LEN as u64;

/// How many bytes of a write are compared with the source at a time.
const COMPARE_CHUNK: usize = 64 * 1024;

/// The bytes a [`SlotView`] reads past its header.
pub type ViewSource = Box<dyn Source + Send>;

/// Why a [`SlotView`] refused an operation, or that its source changed.
/// Each names the slot file (and the offset, for a write).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SlotViewError {
    #[error("{slot}: a write of {len:#x} bytes at offset {offset:#x} differs from its source {map} at offset {at:#x}; refused")]
    Differs { slot: String, map: String, offset: u64, len: u64, at: u64 },
    #[error("{slot}: a write of {len:#x} bytes at offset {offset:#x} ends past the slot's capacity {capacity:#x}; refused")]
    PastCapacity { slot: String, offset: u64, len: u64, capacity: u64 },
    #[error("{slot}: a length of {len:#x} bytes was asked; a bound slot stays at its capacity {capacity:#x}")]
    Resize { slot: String, len: u64, capacity: u64 },
    #[error("{slot}: its source {map} needs {len:#x} bytes, past the slot's capacity {capacity:#x}")]
    TooLarge { slot: String, map: String, len: u64, capacity: u64 },
    #[error("{slot}: its source {map} could not be read at offset {offset:#x}: {message}")]
    Unreadable { slot: String, map: String, offset: u64, message: String },
    #[error("{slot}: its source {map} changed since it was bound (was {was}; now {now})")]
    SourceChanged { slot: String, map: String, was: String, now: String },
}

impl SlotViewError {
    /// The NTSTATUS the guest is given for it.
    pub fn status(&self) -> Error {
        match self {
            Self::Differs { .. } | Self::PastCapacity { .. } | Self::Resize { .. } => {
                Error::MediaWriteProtected
            }
            Self::TooLarge { .. } => Error::FileTooLarge,
            Self::Unreadable { .. } => Error::IoDeviceError,
            Self::SourceChanged { .. } => Error::FileCorrupt,
        }
    }
    /// The slot file it names.
    pub fn slot(&self) -> &str {
        match self {
            Self::Differs { slot, .. }
            | Self::PastCapacity { slot, .. }
            | Self::Resize { slot, .. }
            | Self::TooLarge { slot, .. }
            | Self::Unreadable { slot, .. }
            | Self::SourceChanged { slot, .. } => slot,
        }
    }
}

/// A cache slot file served from its source, with nothing copied:
///
/// - bytes `0..0x800` ([`SLOT_HEADER_LEN`]) are a writable overlay, zeros
///   when bound (the copy zeroes the header first and writes the map's
///   header last);
/// - bytes from `0x800` to the source's end are the source's;
/// - bytes from there to the capacity read as zeros, and the file's length
///   is the capacity.
///
/// A write past the header whose bytes equal what the view serves there is
/// accepted and discarded; any other is refused with a [`SlotViewError`]
/// naming the slot and offset, and nothing of it is applied. The source is
/// opened once, when bound, and held ([`HostFile::generation`] included):
/// [`SlotView::check_identity`] reports it once its identity differs from
/// the one bound.
pub struct SlotView {
    slot: String,
    map: String,
    identity: Option<String>,
    source: ViewSource,
    source_len: u64,
    capacity: u64,
    header: Box<[u8; SLOT_HEADER_LEN]>,
    changed: Option<SlotViewError>,
    refused: Option<SlotViewError>,
    discarded: u64,
}

impl std::fmt::Debug for SlotView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SlotView")
            .field("slot", &self.slot)
            .field("map", &self.map)
            .field("identity", &self.identity)
            .field("source_len", &self.source_len)
            .field("capacity", &self.capacity)
            .field("changed", &self.changed)
            .field("refused", &self.refused)
            .field("discarded", &self.discarded)
            .finish_non_exhaustive()
    }
}

impl SlotView {
    /// The slot file `slot` (its device path, for errors) served from
    /// `source`, the map `map`, at `capacity` bytes. `identity` names the
    /// source's bytes as bound (`Backend::identity`, the third line of a
    /// slot-sources record without its `v<SLOT_FORMAT>`); `None` for a
    /// source with no host identity, which never reports a change. Fails
    /// when the source or the header is longer than `capacity`.
    pub fn new(
        slot: impl Into<String>,
        map: impl Into<String>,
        identity: Option<String>,
        source: ViewSource,
        capacity: u64,
    ) -> Result<Self, SlotViewError> {
        let (slot, map) = (slot.into(), map.into());
        let source_len = source.size();
        let need = source_len.max(HEADER);
        if need > capacity {
            return Err(SlotViewError::TooLarge { slot, map, len: need, capacity });
        }
        Ok(Self {
            slot,
            map,
            identity,
            source,
            source_len,
            capacity,
            header: Box::new([0; SLOT_HEADER_LEN]),
            changed: None,
            refused: None,
            discarded: 0,
        })
    }
    /// The slot file's device path.
    pub fn slot(&self) -> &str {
        &self.slot
    }
    /// The source's device path.
    pub fn map(&self) -> &str {
        &self.map
    }
    /// The source's identity as bound.
    pub fn identity(&self) -> Option<&str> {
        self.identity.as_deref()
    }
    /// The file's length: the slot's capacity.
    pub fn capacity(&self) -> u64 {
        self.capacity
    }
    /// The source's length as bound.
    pub fn source_len(&self) -> u64 {
        self.source_len
    }
    /// The header overlay.
    pub fn header(&self) -> &[u8; SLOT_HEADER_LEN] {
        &self.header
    }
    /// Puts back a header overlay the game wrote in an earlier process or
    /// before a snapshot (docs/runtime/cache-slots-host-copy.md, "Bound
    /// slots across launches").
    pub(crate) fn set_header(&mut self, header: &[u8; SLOT_HEADER_LEN]) {
        self.header.copy_from_slice(header);
    }
    /// The change [`SlotView::check_identity`] found, if any.
    pub fn changed(&self) -> Option<&SlotViewError> {
        self.changed.as_ref()
    }
    /// The last operation refused, if any.
    pub fn refused(&self) -> Option<&SlotViewError> {
        self.refused.as_ref()
    }
    /// Bytes past the header accepted (they matched) and discarded.
    pub fn discarded_bytes(&self) -> u64 {
        self.discarded
    }

    /// Up to `buf.len()` bytes at `offset`; 0 at or past the capacity.
    pub fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<usize, SlotViewError> {
        if offset >= self.capacity {
            return Ok(0);
        }
        let n = (self.capacity - offset).min(buf.len() as u64) as usize;
        let buf = &mut buf[..n];
        let end = offset + n as u64;
        if offset < HEADER {
            let h = (HEADER.min(end) - offset) as usize;
            buf[..h].copy_from_slice(&self.header[offset as usize..offset as usize + h]);
        }
        let from = offset.max(HEADER);
        let to = end.min(self.source_len);
        if from < to {
            let dst = &mut buf[(from - offset) as usize..(to - offset) as usize];
            if let Err(e) = self.source.read_exact_at(from, dst) {
                return Err(SlotViewError::Unreadable {
                    slot: self.slot.clone(),
                    map: self.map.clone(),
                    offset: from,
                    message: e.to_string(),
                });
            }
        }
        let zeros = from.max(self.source_len);
        if zeros < end {
            buf[(zeros - offset) as usize..].fill(0);
        }
        Ok(n)
    }

    /// `data` at `offset`: the part in the header goes to the overlay; the
    /// part past it must equal what the view serves there, and is then
    /// discarded. Refused whole, changing nothing, when it does not or
    /// when it ends past the capacity. Returns `data.len()`.
    pub fn write_at(&mut self, offset: u64, data: &[u8]) -> Result<usize, SlotViewError> {
        let Some(end) = offset.checked_add(data.len() as u64).filter(|&e| e <= self.capacity) else {
            return Err(self.refuse(SlotViewError::PastCapacity {
                slot: self.slot.clone(),
                offset,
                len: data.len() as u64,
                capacity: self.capacity,
            }));
        };
        let from = offset.max(HEADER);
        if from < end {
            if let Some(at) = self.first_difference(from, &data[(from - offset) as usize..])? {
                return Err(self.refuse(SlotViewError::Differs {
                    slot: self.slot.clone(),
                    map: self.map.clone(),
                    offset,
                    len: data.len() as u64,
                    at,
                }));
            }
            self.discarded += end - from;
        }
        if offset < HEADER {
            let h = (HEADER.min(end) - offset) as usize;
            self.header[offset as usize..offset as usize + h].copy_from_slice(&data[..h]);
        }
        Ok(data.len())
    }

    /// The file's length set to `len`: accepted only at the capacity.
    pub fn set_len(&mut self, len: u64) -> Result<(), SlotViewError> {
        if len == self.capacity {
            return Ok(());
        }
        Err(self.refuse(SlotViewError::Resize { slot: self.slot.clone(), len, capacity: self.capacity }))
    }

    /// Compares the source's identity `now` (`None` when it can no longer
    /// be named) with the one bound. Once they differ the view stays
    /// changed, and every later check returns the same error, until the
    /// caller binds the slot again. A view bound with no identity never
    /// changes.
    pub fn check_identity(&mut self, now: Option<String>) -> Result<(), SlotViewError> {
        if let Some(changed) = &self.changed {
            return Err(changed.clone());
        }
        let Some(was) = &self.identity else { return Ok(()) };
        if now.as_deref() == Some(was.as_str()) {
            return Ok(());
        }
        let changed = SlotViewError::SourceChanged {
            slot: self.slot.clone(),
            map: self.map.clone(),
            was: was.clone(),
            now: now.unwrap_or_else(|| "unreadable".into()),
        };
        self.changed = Some(changed.clone());
        Err(changed)
    }

    /// The offset of the first byte of `bytes` (meant for `at`, past the
    /// header) that differs from what the view serves there.
    fn first_difference(&mut self, at: u64, bytes: &[u8]) -> Result<Option<u64>, SlotViewError> {
        let mut expected = vec![0u8; COMPARE_CHUNK.min(bytes.len())];
        for (i, chunk) in bytes.chunks(COMPARE_CHUNK).enumerate() {
            let start = at + (i * COMPARE_CHUNK) as u64;
            let want = &mut expected[..chunk.len()];
            self.read_at(start, want)?;
            if let Some(k) = chunk.iter().zip(want.iter()).position(|(a, b)| a != b) {
                return Ok(Some(start + k as u64));
            }
        }
        Ok(None)
    }

    fn refuse(&mut self, e: SlotViewError) -> SlotViewError {
        self.refused = Some(e.clone());
        e
    }
}

/// The bytes `source` serves, opened once for a [`SlotView`]: a host file
/// region is opened by its path now and held, so a replacement of the path
/// later does not reach the view.
pub fn open_source(source: FileSource) -> std::io::Result<ViewSource> {
    Ok(match source {
        FileSource::Host(file) => Box::new(HostRegion { open: std::fs::File::open(&file.path)?, file }),
        FileSource::Spliced(file) => Box::new(file.open()?),
        FileSource::Stream(file) => Box::new(StreamRegion(file)),
        FileSource::Memory(bytes) => Box::new(MemoryBytes(bytes)),
    })
}

/// A host file's region, opened once.
struct HostRegion {
    open: std::fs::File,
    /// Held for its lease ([`HostFile::generation`]) as well as its region.
    file: HostFile,
}

impl Source for HostRegion {
    fn size(&self) -> u64 {
        self.file.len
    }
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        use std::io::{Read, Seek, SeekFrom};
        let n = self.file.len.saturating_sub(offset).min(buf.len() as u64) as usize;
        if n == 0 {
            return Ok(0);
        }
        self.open.seek(SeekFrom::Start(self.file.offset + offset))?;
        self.open.read(&mut buf[..n])
    }
}

struct StreamRegion(StreamFile);

impl Source for StreamRegion {
    fn size(&self) -> u64 {
        self.0.len()
    }
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.read_at(offset, buf)
    }
}

struct MemoryBytes(Arc<[u8]>);

impl Source for MemoryBytes {
    fn size(&self) -> u64 {
        self.0.len() as u64
    }
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        let start = usize::try_from(offset).unwrap_or(usize::MAX).min(self.0.len());
        let n = (self.0.len() - start).min(buf.len());
        buf[..n].copy_from_slice(&self.0[start..start + n]);
        Ok(n)
    }
}

/// A slot file whose row capacity is past what its host file holds
/// (docs/runtime/cache-slots.md, "Rows past the host files"): bound, its
/// view answers the capacity; not bound, its host file holds `held` bytes
/// (the size it has without the raise) and the bytes from there to
/// `capacity` are answered with no host bytes behind them:
///
/// - a host length in `held..=capacity` reads as `capacity` (stat,
///   directory listings);
/// - a length set to `capacity` sets the host file to `held` (left as it
///   is when already in `held..=capacity`); any other length is set as asked;
/// - reads past the host file's end and before `capacity` are zeros;
/// - writes go to the host file as asked, so a copy past `held` takes
///   partition space and can fail as a full disk does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RaisedSlot {
    /// The slot file's name at the root of its volume (`cache004.map`).
    pub file: String,
    /// What its host file is preallocated to.
    pub held: u64,
    /// The row's capacity the guest sees: at least `held`.
    pub capacity: u64,
}

impl RaisedSlot {
    /// The length the guest sees for a host file of `len` bytes.
    pub fn guest_len(&self, len: u64) -> u64 {
        if (self.held..=self.capacity).contains(&len) { self.capacity } else { len }
    }
    /// The host length a guest's `len` asks for, the host file being
    /// `now` bytes long.
    pub fn host_len(&self, len: u64, now: u64) -> u64 {
        match len == self.capacity {
            true if (self.held..=self.capacity).contains(&now) => now,
            true => self.held,
            false => len,
        }
    }
    /// How many bytes of a read of `want` at `at` that the host file
    /// (`host_len` long) gave `got` of are, with the zeros past its end up
    /// to the capacity.
    pub fn read_len(&self, at: u64, want: usize, got: usize, host_len: u64) -> usize {
        let end = at.saturating_add(got as u64);
        if got >= want || end < host_len || end >= self.capacity {
            return got;
        }
        (self.capacity - at).min(want as u64) as usize
    }
}

/// A slot bound in the VFS: its view, and the source's mount and path, to
/// name the source again ([`crate::Vfs::check_slot_views`]).
pub(crate) struct BoundSlot {
    pub(crate) view: SlotView,
    pub(crate) source: (usize, String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(source: &[u8], capacity: u64) -> SlotView {
        let bytes: Arc<[u8]> = source.into();
        SlotView::new("N\\cache001.map", "D\\maps\\a.map", Some("id".into()), Box::new(MemoryBytes(bytes)), capacity)
            .unwrap()
    }

    #[test]
    fn a_write_across_the_header_edge_is_split_or_refused_whole() {
        let source: Vec<u8> = (0..0x1000u32).map(|i| i as u8).collect();
        let mut v = view(&source, 0x2000);
        // Header part new, payload part matching: both accepted.
        let mut data = vec![0xAA; 0x10];
        data.extend_from_slice(&source[0x800..0x810]);
        assert_eq!(v.write_at(0x7f0, &data), Ok(0x20));
        assert_eq!(&v.header()[0x7f0..], &[0xAA; 0x10]);
        assert_eq!(v.discarded_bytes(), 0x10);
        // Header part new, payload part different: nothing applied.
        let mut bad = vec![0xBB; 0x10];
        bad.extend_from_slice(&[0xFF; 0x10]);
        let e = v.write_at(0x7f0, &bad).unwrap_err();
        assert!(matches!(e, SlotViewError::Differs { offset: 0x7f0, at: 0x800, .. }), "{e}");
        assert_eq!(&v.header()[0x7f0..], &[0xAA; 0x10]);
    }

    #[test]
    fn a_raised_slot_answers_its_capacity_past_what_its_host_file_holds() {
        let r = RaisedSlot { file: "cache004.map".into(), held: 0x400, capacity: 0x1000 };
        // Lengths: the held range reads as the capacity, others as they are.
        for (host, guest) in [(0, 0), (0x3ff, 0x3ff), (0x400, 0x1000), (0x800, 0x1000), (0x1000, 0x1000), (0x1001, 0x1001)] {
            assert_eq!(r.guest_len(host), guest, "{host:#x}");
        }
        // The capacity asked: held, or left in the held range; else as asked.
        assert_eq!(r.host_len(0x1000, 0), 0x400);
        assert_eq!(r.host_len(0x1000, 0x2000), 0x400);
        assert_eq!(r.host_len(0x1000, 0x800), 0x800);
        assert_eq!(r.host_len(0x200, 0x400), 0x200);
        // Reads: zeros from the host file's end to the capacity.
        assert_eq!(r.read_len(0x3f0, 0x20, 0x10, 0x400), 0x20);
        assert_eq!(r.read_len(0xff0, 0x20, 0, 0x400), 0x10);
        assert_eq!(r.read_len(0x1000, 0x20, 0, 0x400), 0);
        assert_eq!(r.read_len(0x100, 0x20, 0x20, 0x400), 0x20);
        // A short read inside the host file is the host's.
        assert_eq!(r.read_len(0x100, 0x20, 0x8, 0x400), 0x8);
    }

    #[test]
    fn past_the_source_reads_and_matches_zeros() {
        let mut v = view(&[7u8; 0x900], 0x1000);
        let mut buf = [1u8; 0x20];
        assert_eq!(v.read_at(0x8f0, &mut buf), Ok(0x20));
        assert_eq!(&buf[..0x10], &[7; 0x10]);
        assert_eq!(&buf[0x10..], &[0; 0x10]);
        assert_eq!(v.write_at(0xf00, &[0; 0x100]), Ok(0x100));
        assert!(v.write_at(0xf00, &[1; 0x101]).is_err());
        assert_eq!(v.read_at(0x1000, &mut buf), Ok(0));
    }
}

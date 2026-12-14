use crate::{Error, Result};
use std::time::{SystemTime, UNIX_EPOCH};

pub const FATX_MAX_NAME: usize = 42;
pub const FATX_MAX_PATH: usize = 250;
pub const FATX_MAX_FILE_SIZE: u64 = u32::MAX as u64;
pub const FATX_MAX_DIRECTORY_ENTRIES: usize = 4096;
pub const FATX_CLUSTER_SIZE: u64 = 16 * 1024;
pub const ATTR_READONLY: u32 = 0x01;
pub const ATTR_HIDDEN: u32 = 0x02;
pub const ATTR_SYSTEM: u32 = 0x04;
pub const ATTR_DIRECTORY: u32 = 0x10;
pub const ATTR_ARCHIVE: u32 = 0x20;
pub const ATTR_NORMAL: u32 = 0x80;
pub const FATX_ATTRIBUTES: u32 =
    ATTR_READONLY | ATTR_HIDDEN | ATTR_SYSTEM | ATTR_DIRECTORY | ATTR_ARCHIVE;

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
static WEB_NOW: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// NT file time: 100 ns ticks since 1601-01-01, UTC.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Timestamp(pub u64);
impl Timestamp {
    const UNIX_BIAS: u64 = 116_444_736_000_000_000;
    pub fn from_system(time: SystemTime) -> Self {
        let ticks = match time.duration_since(UNIX_EPOCH) {
            Ok(d) => {
                Self::UNIX_BIAS.saturating_add((d.as_nanos() / 100).min(u64::MAX as u128) as u64)
            }
            Err(e) => Self::UNIX_BIAS
                .saturating_sub((e.duration().as_nanos() / 100).min(u64::MAX as u128) as u64),
        };
        Self(ticks)
    }
    pub fn now() -> Self {
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            Self::from_system(timeline::host_clock::system_now()).fatx()
        }
        // `SystemTime::now` panics in the browser: the web runtime sets
        // the page's wall clock before each step (docs/apps/web-runtime/web-runtime.md).
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            Self(WEB_NOW.load(std::sync::atomic::Ordering::Relaxed)).fatx()
        }
    }
    /// The wall clock [`Timestamp::now`] answers in the browser.
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    pub fn set_web_now(now: Self) {
        WEB_NOW.store(now.0, std::sync::atomic::Ordering::Relaxed);
    }
    /// FATX uses a 2000 epoch and two-second resolution; use UTC deterministically.
    pub fn fatx(self) -> Self {
        const MIN: u64 = 125_911_584_000_000_000; // 2000-01-01
        const MAX: u64 = 166_304_447_980_000_000; // 2127-12-31 23:59:58
        Self(self.0.clamp(MIN, MAX) / 20_000_000 * 20_000_000)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BasicInfo {
    pub attributes: u32,
    pub creation_time: Timestamp,
    pub last_access_time: Timestamp,
    pub last_write_time: Timestamp,
    pub change_time: Timestamp,
}
impl BasicInfo {
    pub fn new(attributes: u32) -> Self {
        let now = Timestamp::now();
        Self {
            attributes,
            creation_time: now,
            last_access_time: now,
            last_write_time: now,
            change_time: now,
        }
    }
    pub fn is_directory(self) -> bool {
        self.attributes & ATTR_DIRECTORY != 0
    }
}

/// Where a file's bytes sit on the host: `len` bytes at `offset` in the file
/// at `path` (a whole file, or one entry inside a disc image). For readers
/// outside the VFS that open the same data themselves, read-only.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HostFile {
    /// Keep this lease while a reader may still open the returned path.
    pub generation: Option<crate::MapGeneration>,
    pub path: std::path::PathBuf,
    pub offset: u64,
    pub len: u64,
}

/// Read-only backing for a file as the VFS serves it.
#[derive(Debug, Clone)]
pub enum FileSource {
    Host(HostFile),
    Memory(std::sync::Arc<[u8]>),
    /// A base region (a host file's, or the browser disc's shared
    /// reader's) with an overlay over it: a map a rewrite streamed
    /// (`docs/runtime/vfs/storage.md`, "Filesystem implementations"), whose
    /// unchanged bytes stay in the base.
    Spliced(SplicedFile),
    /// A region of a file read through a shared reader, not opened by a
    /// host path: a file on the browser's disc, which the page reads
    /// (`docs/apps/web-runtime/web-runtime.md`, "Host services").
    Stream(crate::StreamFile),
}

/// A file served as a base region (the original) with an overlay over it:
/// the ranges the overlay does not hold are read from the base by offset.
#[derive(Debug, Clone)]
pub struct SplicedFile {
    pub base: SpliceBase,
    pub overlay: std::sync::Arc<content::patch::Overlay>,
}

/// Where a [`SplicedFile`]'s unchanged bytes are read: a host file's
/// region, or a region of a shared reader (the browser's disc, which has
/// no host path: `docs/apps/web-runtime/web-runtime.md`, "Host services").
#[derive(Debug, Clone)]
pub enum SpliceBase {
    Host(HostFile),
    Stream(crate::StreamFile),
}

impl SpliceBase {
    /// The base an inner backend's [`FileSource`] gives, when that is one
    /// region read by offset (not bytes rewritten on their own).
    pub fn of(source: FileSource) -> Option<Self> {
        match source {
            FileSource::Host(file) => Some(Self::Host(file)),
            FileSource::Stream(file) => Some(Self::Stream(file)),
            FileSource::Memory(_) | FileSource::Spliced(_) => None,
        }
    }
    /// The region's length.
    pub fn len(&self) -> u64 {
        match self {
            Self::Host(file) => file.len,
            Self::Stream(file) => file.len(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl SplicedFile {
    /// The served length.
    pub fn len(&self) -> u64 {
        self.overlay.len()
    }
    pub fn is_empty(&self) -> bool {
        self.overlay.is_empty()
    }
    /// The served bytes, opening the base.
    pub fn open(&self) -> std::io::Result<SplicedSource> {
        let base = match &self.base {
            SpliceBase::Host(file) => OpenBase::Host(std::fs::File::open(&file.path)?, file.clone()),
            SpliceBase::Stream(file) => OpenBase::Stream(file.clone()),
        };
        Ok(SplicedSource { base, overlay: std::sync::Arc::clone(&self.overlay) })
    }
    /// The served bytes as a seekable stream (a map parsed from them).
    pub fn reader(&self) -> std::io::Result<content::patch::Reader<SplicedSource>> {
        Ok(content::patch::Reader::new(self.open()?))
    }
    /// All of the served bytes, in memory.
    pub fn read_all(&self) -> std::io::Result<Vec<u8>> {
        content::patch::Source::read_all(&mut self.open()?)
    }
}

/// An open [`SplicedFile`].
pub struct SplicedSource {
    base: OpenBase,
    overlay: std::sync::Arc<content::patch::Overlay>,
}

/// The base region of a [`SplicedSource`]: a host file opened once, or a
/// shared reader's region (read as the overlay asks, a whole unchanged
/// range per call).
enum OpenBase {
    Host(std::fs::File, HostFile),
    Stream(crate::StreamFile),
}

impl content::patch::Source for OpenBase {
    fn size(&self) -> u64 {
        match self {
            Self::Host(_, file) => file.len,
            Self::Stream(file) => file.len(),
        }
    }
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        use std::io::{Read, Seek, SeekFrom};
        match self {
            Self::Host(open, file) => {
                let n = file.len.saturating_sub(offset).min(buf.len() as u64) as usize;
                if n == 0 {
                    return Ok(0);
                }
                open.seek(SeekFrom::Start(file.offset + offset))?;
                open.read(&mut buf[..n])
            }
            Self::Stream(file) => file.read_at(offset, buf),
        }
    }
}

impl content::patch::Source for SplicedSource {
    fn size(&self) -> u64 {
        self.overlay.len()
    }
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        self.overlay
            .read_at(&mut self.base, offset, buf)
    }
}

/// A file the VFS just opened, as [`crate::Vfs::set_open_observer`] reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenedFile {
    /// The mounted device (`\Device\CdRom0`, `\Device\Harddisk0\Partition1`).
    pub device: String,
    /// The path within the device, as the backend sees it.
    pub path: String,
    /// Its bytes on the host, if they are one contiguous region of a host file.
    pub host: Option<HostFile>,
}

/// What happened to a file or directory, as [`crate::Vfs::set_change_observer`]
/// reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChangeKind {
    /// A file object that created, overwrote, wrote or truncated the file
    /// was closed for the last time: its bytes are on the host.
    Written,
    /// The file or (empty) directory was deleted.
    Removed,
}

/// A change the VFS just finished, as [`crate::Vfs::set_change_observer`]
/// reports it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Changed {
    /// The mounted device (`\Device\Harddisk0\Partition1`).
    pub device: String,
    /// The path within the device, as the backend sees it
    /// (`UDATA\4D530064\0123456789AB\SaveMeta.xbx`).
    pub path: String,
    pub kind: ChangeKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Metadata {
    pub basic: BasicInfo,
    pub end_of_file: u64,
    pub allocation_size: u64,
}
impl Metadata {
    pub fn is_directory(&self) -> bool {
        self.basic.is_directory()
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectoryEntry {
    pub name: String,
    pub metadata: Metadata,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeInfo {
    pub label: String,
    pub filesystem: &'static str,
    pub serial: u32,
    pub read_only: bool,
    pub bytes_per_sector: u32,
    pub sectors_per_allocation_unit: u32,
    pub total_allocation_units: u64,
    pub available_allocation_units: u64,
    pub maximum_component_name_length: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Access(pub u32);
impl Access {
    pub const READ: Self = Self(0x1); // also FILE_LIST_DIRECTORY
    pub const WRITE: Self = Self(0x2);
    pub const APPEND: Self = Self(0x4);
    pub const EXECUTE: Self = Self(0x20);
    pub const READ_ATTRIBUTES: Self = Self(0x80);
    pub const WRITE_ATTRIBUTES: Self = Self(0x100);
    pub const DELETE: Self = Self(0x10000);
    pub const ALL: Self = Self(0x001F_01FF);
    pub fn from_nt(mask: u32) -> Result<Self> {
        // Expand generic rights here; do not silently grant MAXIMUM_ALLOWED.
        if mask & 0x0200_0000 != 0 {
            return Err(Error::NotSupported);
        }
        let mut rights = mask & 0x0FFF_FFFF;
        if mask & 0x8000_0000 != 0 {
            rights |= 0x0012_0089;
        }
        if mask & 0x4000_0000 != 0 {
            rights |= 0x0012_0116;
        }
        if mask & 0x2000_0000 != 0 {
            rights |= 0x0012_00A0;
        }
        if mask & 0x1000_0000 != 0 {
            rights |= Self::ALL.0;
        }
        if rights & !Self::ALL.0 != 0 {
            return Err(Error::InvalidParameter);
        }
        Ok(Self(rights))
    }
    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
    pub(crate) fn sharing(self) -> u32 {
        u32::from(self.0 & (Self::READ.0 | Self::EXECUTE.0) != 0)
            | (u32::from(self.0 & (Self::WRITE.0 | Self::APPEND.0) != 0) << 1)
            | (u32::from(self.contains(Self::DELETE)) << 2)
    }
}
impl std::ops::BitOr for Access {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ShareAccess(pub u32);
impl ShareAccess {
    pub const NONE: Self = Self(0);
    pub const READ: Self = Self(1);
    pub const WRITE: Self = Self(2);
    pub const DELETE: Self = Self(4);
    pub const ALL: Self = Self(7);
}
impl std::ops::BitOr for ShareAccess {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum CreateDisposition {
    Supersede = 0,
    Open = 1,
    Create = 2,
    OpenIf = 3,
    Overwrite = 4,
    OverwriteIf = 5,
}
impl TryFrom<u32> for CreateDisposition {
    type Error = Error;
    fn try_from(value: u32) -> Result<Self> {
        match value {
            0 => Ok(Self::Supersede),
            1 => Ok(Self::Open),
            2 => Ok(Self::Create),
            3 => Ok(Self::OpenIf),
            4 => Ok(Self::Overwrite),
            5 => Ok(Self::OverwriteIf),
            _ => Err(Error::InvalidParameter),
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum CreateInformation {
    Superseded = 0,
    Opened = 1,
    Created = 2,
    Overwritten = 3,
}

#[derive(Debug, Clone, Copy)]
pub struct OpenOptions {
    pub access: Access,
    pub share: ShareAccess,
    pub disposition: CreateDisposition,
    /// None accepts either kind; Some(true) is FILE_DIRECTORY_FILE.
    pub directory: Option<bool>,
    pub attributes: u32,
    pub delete_on_close: bool,
}
impl Default for OpenOptions {
    fn default() -> Self {
        Self {
            access: Access::READ | Access::READ_ATTRIBUTES,
            share: ShareAccess::ALL,
            disposition: CreateDisposition::Open,
            directory: None,
            attributes: 0,
            delete_on_close: false,
        }
    }
}
/// Owned by VFS, never a guest HANDLE. Kernel must put this in its own object table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Handle(pub(crate) u64);
impl Handle {
    /// The handle's number, for a machine snapshot ([`crate::VfsState`]).
    pub fn raw(self) -> u64 {
        self.0
    }
    /// A handle saved with [`Handle::raw`], valid once the VFS state it
    /// belongs to is restored ([`crate::Vfs::restore_state`]).
    pub fn from_raw(raw: u64) -> Self {
        Self(raw)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenResult {
    pub handle: Handle,
    pub information: CreateInformation,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offset {
    Current,
    Absolute(u64),
    EndOfFile,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileInformation {
    pub metadata: Metadata,
    pub position: u64,
    pub access: Access,
    pub delete_pending: bool,
    pub device_path: String,
}

impl OpenOptions {
    /// Decode the subset of Xbox NtCreateFile flags implemented by this synchronous VFS.
    /// Write-through and unbuffered flags are accepted as hints; guest alignment/completion belongs to the kernel.
    pub fn from_nt(
        access: u32,
        share: u32,
        disposition: u32,
        create_options: u32,
        attributes: u32,
    ) -> Result<Self> {
        const DIRECTORY: u32 = 0x1;
        const NON_DIRECTORY: u32 = 0x40;
        const DELETE_ON_CLOSE: u32 = 0x1000;
        // WRITE_THROUGH, NO_INTERMEDIATE_BUFFERING, SEQUENTIAL_ONLY, SYNCHRONOUS_IO_*, RANDOM_ACCESS,
        // NO_EA_KNOWLEDGE, OPEN_FOR_BACKUP_INTENT and NO_COMPRESSION are harmless hints here.
        const SUPPORTED: u32 =
            0x1 | 0x2 | 0x4 | 0x8 | 0x10 | 0x20 | 0x40 | 0x200 | 0x800 | 0x1000 | 0x4000 | 0x8000;
        if create_options & !SUPPORTED != 0 {
            return Err(Error::NotSupported);
        }
        if (create_options & DIRECTORY != 0 && create_options & NON_DIRECTORY != 0)
            || create_options & 0x30 == 0x30
            || share & !7 != 0
            || attributes & !(FATX_ATTRIBUTES | ATTR_NORMAL) != 0
        {
            return Err(Error::InvalidParameter);
        }
        let access = Access::from_nt(access)?;
        if create_options & 0x30 != 0 && access.0 & 0x100000 == 0 {
            return Err(Error::InvalidParameter);
        }
        if create_options & DELETE_ON_CLOSE != 0 && !access.contains(Access::DELETE) {
            return Err(Error::AccessDenied);
        }
        Ok(Self {
            access,
            share: ShareAccess(share),
            disposition: disposition.try_into()?,
            directory: if create_options & DIRECTORY != 0 {
                Some(true)
            } else if create_options & NON_DIRECTORY != 0 {
                Some(false)
            } else {
                None
            },
            attributes,
            delete_on_close: create_options & DELETE_ON_CLOSE != 0,
        })
    }
}

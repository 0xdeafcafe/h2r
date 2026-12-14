//! A writable FATX-like volume held in memory: the browser's hard disk
//! partitions (docs/apps/web-runtime/web-runtime.md, "How it works"), where there is no
//! host filesystem. It follows [`crate::HostBackend`]'s rules for names,
//! collisions, capacity and attributes, so the kernel's file calls behave
//! the same on it. [`MemoryBackend::entries`] and
//! [`MemoryBackend::restore`] carry its contents to and from the page,
//! which keeps them (OPFS, IndexedDB) between visits; timestamps are not
//! carried.

use crate::{
    ATTR_ARCHIVE, ATTR_DIRECTORY, ATTR_NORMAL, BasicInfo, DirectoryEntry, Error, FATX_ATTRIBUTES,
    FATX_CLUSTER_SIZE, FATX_MAX_DIRECTORY_ENTRIES, FATX_MAX_FILE_SIZE, FATX_MAX_NAME, Metadata,
    Result, Timestamp, VolumeInfo, backend::Backend, path::validate_fatx_path,
};
use crate::{FileSource, StreamFile};
use std::collections::BTreeMap;

/// One volume. Paths are backend paths: root-relative, backslashes, any
/// case; the case a name was created with is the case it lists with.
pub struct MemoryBackend {
    label: String,
    serial: u32,
    capacity: u64,
    sparse: bool,
    /// By lower-case path, so a parent sorts before its children.
    nodes: BTreeMap<String, Node>,
    changed: bool,
}

struct Node {
    path: String,
    basic: BasicInfo,
    /// `None`: a directory.
    data: Option<FileData>,
    /// A file whose bytes are a region of a shared reader (the visitor's
    /// disc), read in place: it holds no bytes, takes no space, is not
    /// carried by [`MemoryBackend::entries`] and is read-only.
    stream: Option<StreamFile>,
}

enum FileData {
    Saved(Vec<u8>),
    Cache(SparseFile),
}

impl FileData {
    fn len(&self) -> usize {
        match self {
            Self::Saved(bytes) => bytes.len(),
            Self::Cache(cache) => cache.len,
        }
    }

    fn resize(&mut self, len: usize) {
        match self {
            Self::Saved(bytes) => bytes.resize(len, 0),
            Self::Cache(cache) => cache.resize(len),
        }
    }
}

// A title can reserve the entire utility volume up front and then write
// individual cache slots. Charge its logical length to FATX, but keep only
// the clusters it actually fills in the browser's linear memory.
const PAGE: usize = FATX_CLUSTER_SIZE as usize;

#[derive(Default)]
struct SparseFile {
    len: usize,
    pages: BTreeMap<usize, Box<[u8]>>,
}

impl SparseFile {
    fn resize(&mut self, len: usize) {
        if len < self.len {
            drop(self.pages.split_off(&len.div_ceil(PAGE)));
            // A subsequent extension must never reveal the old tail.
            if !len.is_multiple_of(PAGE)
                && let Some(page) = self.pages.get_mut(&(len / PAGE))
            {
                page[len % PAGE..].fill(0);
            }
        }
        self.len = len;
    }

    // Both ranges are clipped to the logical length by the caller.
    fn read(&self, mut at: usize, mut out: &mut [u8]) {
        while !out.is_empty() {
            let offset = at % PAGE;
            let n = (PAGE - offset).min(out.len());
            let (part, rest) = out.split_at_mut(n);
            match self.pages.get(&(at / PAGE)) {
                Some(page) => part.copy_from_slice(&page[offset..offset + n]),
                None => part.fill(0),
            }
            at += n;
            out = rest;
        }
    }

    fn write(&mut self, mut at: usize, mut input: &[u8]) {
        while !input.is_empty() {
            let index = at / PAGE;
            let offset = at % PAGE;
            let n = (PAGE - offset).min(input.len());
            let (part, rest) = input.split_at(n);
            // Cache initialization may explicitly zero the entire file.
            if part.iter().all(|&b| b == 0) {
                if n == PAGE {
                    self.pages.remove(&index);
                } else if let Some(page) = self.pages.get_mut(&index) {
                    page[offset..offset + n].fill(0);
                }
            } else {
                let page = self
                    .pages
                    .entry(index)
                    .or_insert_with(|| vec![0; PAGE].into_boxed_slice());
                page[offset..offset + n].copy_from_slice(part);
            }
            at += n;
            input = rest;
        }
    }
}

fn clusters(bytes: u64) -> u64 {
    bytes.div_ceil(FATX_CLUSTER_SIZE) * FATX_CLUSTER_SIZE
}

fn parent(path: &str) -> &str {
    path.rsplit_once('\\').map_or("", |(p, _)| p)
}

impl Node {
    fn metadata(&self) -> Metadata {
        let len = match &self.stream {
            Some(s) => s.len(),
            None => self.data.as_ref().map_or(0, |d| d.len() as u64),
        };
        Metadata {
            basic: self.basic,
            end_of_file: len,
            allocation_size: if self.data.is_some() { clusters(len) } else { 0 },
        }
    }
}

impl MemoryBackend {
    /// An empty volume of `capacity` bytes.
    pub fn new(label: impl Into<String>, serial: u32, capacity: u64) -> Self {
        Self {
            label: label.into(),
            serial,
            capacity,
            sparse: false,
            nodes: BTreeMap::new(),
            changed: false,
        }
    }

    /// A temporary cache volume. Holes read as zero and count towards
    /// capacity. Its contents are excluded from [`Self::entries`].
    pub fn new_sparse(label: impl Into<String>, serial: u32, capacity: u64) -> Self {
        Self {
            sparse: true,
            ..Self::new(label, serial, capacity)
        }
    }

    /// Raise this volume's quota to at least `bytes`, keeping every file.
    pub fn grow_capacity(&mut self, bytes: u64) {
        self.capacity = self.capacity.max(bytes);
    }

    /// Whether anything was created, written, removed or formatted since
    /// the last call: the page persists the volume when it was.
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// Persistent directories (`None`) and files, parents before their children.
    pub fn entries(&self) -> Vec<(&str, Option<&[u8]>)> {
        if self.sparse {
            return Vec::new();
        }
        self.nodes
            .values()
            .filter(|n| n.stream.is_none())
            .filter_map(|n| match &n.data {
                None => Some((n.path.as_str(), None)),
                Some(FileData::Saved(bytes)) => Some((n.path.as_str(), Some(bytes.as_slice()))),
                Some(FileData::Cache(_)) => None,
            })
            .collect()
    }

    /// Put back one of [`entries`](Self::entries): a directory for `None`,
    /// else a file holding `data`. Its parent must be there already.
    pub fn restore(&mut self, path: &str, data: Option<&[u8]>) -> Result<()> {
        self.create(path, data.is_none(), 0)?;
        if let Some(data) = data {
            self.write_at(path, 0, data)?;
        }
        Ok(())
    }

    /// Put `file` at `path` as a read-only file (an existing file there
    /// is replaced). Its parent directory must exist.
    pub fn mount_stream(&mut self, path: &str, file: StreamFile) -> Result<()> {
        validate_fatx_path(path)?;
        if self.nodes.get(&path.to_ascii_lowercase()).is_some_and(|n| n.data.is_none()) {
            return Err(Error::FileIsADirectory);
        }
        if self.nodes.contains_key(&path.to_ascii_lowercase()) {
            self.remove(path)?;
        }
        self.create(path, false, 0)?;
        if let Some(node) = self.nodes.get_mut(&path.to_ascii_lowercase()) {
            node.stream = Some(file);
        }
        Ok(())
    }

    fn root() -> Metadata {
        Metadata {
            basic: BasicInfo {
                attributes: ATTR_DIRECTORY,
                ..BasicInfo::default()
            },
            end_of_file: 0,
            allocation_size: 0,
        }
    }

    fn is_directory(&self, path: &str) -> bool {
        path.is_empty()
            || self
                .nodes
                .get(&path.to_ascii_lowercase())
                .is_some_and(|n| n.data.is_none())
    }

    /// The error for a `path` that is not there, as `HostBackend` gives it.
    fn missing(&self, path: &str) -> Error {
        if self.is_directory(parent(path)) {
            Error::ObjectNameNotFound
        } else {
            Error::ObjectPathNotFound
        }
    }

    fn node(&self, path: &str) -> Result<&Node> {
        validate_fatx_path(path)?;
        self.nodes
            .get(&path.to_ascii_lowercase())
            .ok_or_else(|| self.missing(path))
    }

    fn file_mut(&mut self, path: &str) -> Result<&mut Node> {
        validate_fatx_path(path)?;
        if path.is_empty() {
            return Err(Error::FileIsADirectory);
        }
        let missing = self.missing(path);
        match self.nodes.get_mut(&path.to_ascii_lowercase()) {
            Some(n) if n.data.is_some() => Ok(n),
            Some(_) => Err(Error::FileIsADirectory),
            None => Err(missing),
        }
    }

    fn children(&self, path: &str) -> Vec<&Node> {
        let base = if path.is_empty() {
            String::new()
        } else {
            format!("{}\\", path.to_ascii_lowercase())
        };
        self.nodes
            .iter()
            .filter(|(key, _)| {
                key.strip_prefix(base.as_str())
                    .is_some_and(|rest| !rest.is_empty() && !rest.contains('\\'))
            })
            .map(|(_, n)| n)
            .collect()
    }

    /// Bytes allocated: whole clusters per file, one per directory.
    fn used(&self) -> u64 {
        self.nodes
            .values()
            .map(|n| match &n.data {
                Some(d) => clusters(d.len() as u64),
                None => FATX_CLUSTER_SIZE,
            })
            .sum()
    }

    fn check_growth(&self, old: u64, new: u64) -> Result<()> {
        if new > FATX_MAX_FILE_SIZE {
            return Err(Error::FileTooLarge);
        }
        let growth = clusters(new).saturating_sub(clusters(old));
        if growth > 0 && self.used().saturating_add(growth) > self.capacity {
            return Err(Error::DiskFull);
        }
        Ok(())
    }

    fn len_of(&mut self, path: &str) -> Result<u64> {
        let node = self.file_mut(path)?;
        if node.stream.is_some() {
            return Err(Error::AccessDenied);
        }
        Ok(node.data.as_ref().map_or(0, |d| d.len() as u64))
    }

    /// A write or truncation: new write and change times, and the archive bit.
    fn touch(node: &mut Node) {
        let now = Timestamp::now();
        node.basic.last_write_time = now;
        node.basic.change_time = now;
        node.basic.attributes |= ATTR_ARCHIVE;
    }
}

impl Backend for MemoryBackend {
    fn read_only(&self) -> bool {
        false
    }
    fn stat(&mut self, path: &str) -> Result<Metadata> {
        if path.is_empty() {
            return Ok(Self::root());
        }
        Ok(self.node(path)?.metadata())
    }
    fn read_directory(&mut self, path: &str) -> Result<Vec<DirectoryEntry>> {
        if !self.stat(path)?.is_directory() {
            return Err(Error::InvalidParameter);
        }
        Ok(self
            .children(path)
            .into_iter()
            .map(|n| DirectoryEntry {
                name: n.path.rsplit('\\').next().unwrap_or(&n.path).to_owned(),
                metadata: n.metadata(),
            })
            .collect())
    }
    fn read_at(&mut self, path: &str, offset: u64, buffer: &mut [u8]) -> Result<usize> {
        if path.is_empty() {
            return Err(Error::FileIsADirectory);
        }
        let node = self.node(path)?;
        if let Some(stream) = &node.stream {
            return stream.read_at(offset, buffer).map_err(|_| Error::FileCorrupt);
        }
        let Some(data) = &node.data else {
            return Err(Error::FileIsADirectory);
        };
        if offset >= data.len() as u64 {
            return Ok(0);
        }
        let start = offset as usize;
        let n = (data.len() - start).min(buffer.len());
        match data {
            FileData::Saved(bytes) => buffer[..n].copy_from_slice(&bytes[start..start + n]),
            FileData::Cache(cache) => cache.read(start, &mut buffer[..n]),
        }
        Ok(n)
    }
    fn volume_info(&mut self) -> Result<VolumeInfo> {
        let total = self.capacity / FATX_CLUSTER_SIZE;
        Ok(VolumeInfo {
            label: self.label.clone(),
            filesystem: "FATX",
            serial: self.serial,
            read_only: false,
            bytes_per_sector: 512,
            sectors_per_allocation_unit: (FATX_CLUSTER_SIZE / 512) as u32,
            total_allocation_units: total,
            available_allocation_units: total.saturating_sub(self.used() / FATX_CLUSTER_SIZE),
            maximum_component_name_length: FATX_MAX_NAME as u32,
        })
    }
    fn create(&mut self, path: &str, directory: bool, attributes: u32) -> Result<()> {
        if attributes & !(FATX_ATTRIBUTES | ATTR_NORMAL) != 0 {
            return Err(Error::InvalidParameter);
        }
        if path.is_empty() {
            return Err(Error::ObjectNameCollision);
        }
        validate_fatx_path(path)?;
        let key = path.to_ascii_lowercase();
        if self.nodes.contains_key(&key) {
            return Err(Error::ObjectNameCollision);
        }
        let parent = parent(path);
        if !self.is_directory(parent) {
            return Err(Error::ObjectPathNotFound);
        }
        if self.children(parent).len() >= FATX_MAX_DIRECTORY_ENTRIES {
            return Err(Error::DiskFull);
        }
        let growth = if directory { FATX_CLUSTER_SIZE } else { 0 };
        if self.used().saturating_add(growth) > self.capacity {
            return Err(Error::DiskFull);
        }
        let attributes = (attributes & FATX_ATTRIBUTES & !ATTR_DIRECTORY)
            | if directory { ATTR_DIRECTORY } else { ATTR_ARCHIVE };
        self.nodes.insert(
            key,
            Node {
                path: path.to_owned(),
                basic: BasicInfo::new(attributes),
                data: (!directory).then(|| {
                    if self.sparse {
                        FileData::Cache(SparseFile::default())
                    } else {
                        FileData::Saved(Vec::new())
                    }
                }),
                stream: None,
            },
        );
        self.changed = true;
        Ok(())
    }
    fn write_at(&mut self, path: &str, offset: u64, buffer: &[u8]) -> Result<usize> {
        let len = self.len_of(path)?;
        if buffer.is_empty() {
            return Ok(0);
        }
        let end = offset
            .checked_add(buffer.len() as u64)
            .ok_or(Error::FileTooLarge)?;
        self.check_growth(len, end.max(len))?;
        // Both fit: `end` is at most FATX_MAX_FILE_SIZE (u32::MAX).
        let (start, end) = (offset as usize, end as usize);
        let node = self.file_mut(path)?;
        let data = node.data.as_mut().expect("file_mut answers files");
        if data.len() < end {
            data.resize(end);
        }
        match data {
            FileData::Saved(bytes) => bytes[start..end].copy_from_slice(buffer),
            FileData::Cache(cache) => cache.write(start, buffer),
        }
        Self::touch(node);
        self.changed = true;
        Ok(buffer.len())
    }
    fn set_len(&mut self, path: &str, size: u64) -> Result<()> {
        let len = self.len_of(path)?;
        self.check_growth(len, size)?;
        let node = self.file_mut(path)?;
        node.data
            .as_mut()
            .expect("file_mut answers files")
            .resize(size as usize);
        Self::touch(node);
        self.changed = true;
        Ok(())
    }
    fn set_basic_info(&mut self, path: &str, mut basic: BasicInfo) -> Result<()> {
        let metadata = self.stat(path)?;
        if basic.attributes & !(FATX_ATTRIBUTES | ATTR_NORMAL) != 0
            || basic.is_directory() != metadata.is_directory()
        {
            return Err(Error::InvalidParameter);
        }
        if path.is_empty() {
            return Err(Error::AccessDenied);
        }
        basic.attributes &= FATX_ATTRIBUTES;
        if let Some(node) = self.nodes.get_mut(&path.to_ascii_lowercase()) {
            node.basic = basic;
        }
        self.changed = true;
        Ok(())
    }
    fn remove(&mut self, path: &str) -> Result<()> {
        if path.is_empty() {
            return Err(Error::AccessDenied);
        }
        let directory = self.node(path)?.data.is_none();
        if directory && !self.children(path).is_empty() {
            return Err(Error::DirectoryNotEmpty);
        }
        self.nodes.remove(&path.to_ascii_lowercase());
        self.changed = true;
        Ok(())
    }
    fn file_source(&mut self, path: &str) -> Option<FileSource> {
        self.node(path).ok()?.stream.clone().map(FileSource::Stream)
    }
    fn format(&mut self) -> Result<()> {
        self.nodes.clear();
        self.changed = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn volume() -> MemoryBackend {
        MemoryBackend::new("Partition1", 1, 4 * FATX_CLUSTER_SIZE)
    }

    fn resident_pages(v: &MemoryBackend) -> usize {
        match &v.node("cache").unwrap().data {
            Some(FileData::Cache(file)) => file.pages.len(),
            _ => panic!("expected a sparse cache file"),
        }
    }

    #[test]
    fn sparse_reservations_charge_the_volume_without_allocating_the_file() {
        let mut v = MemoryBackend::new_sparse("Partition5", 5, 750 << 20);
        v.create("cache", false, 0).unwrap();
        v.set_len("cache", 750 << 20).unwrap();
        assert_eq!(resident_pages(&v), 0);
        assert_eq!(v.volume_info().unwrap().available_allocation_units, 0);
        assert_eq!(v.write_at("cache", 750 << 20, b"x"), Err(Error::DiskFull));
        assert_eq!(v.stat("cache").unwrap().end_of_file, 750 << 20);
        v.grow_capacity(1 << 32);
        v.grow_capacity(750 << 20);
        v.set_len("cache", FATX_MAX_FILE_SIZE).unwrap();
        let meta = v.stat("cache").unwrap();
        assert_eq!(meta.end_of_file, FATX_MAX_FILE_SIZE);
        assert_eq!(meta.allocation_size, 1 << 32);
        assert_eq!(v.volume_info().unwrap().available_allocation_units, 0);
        assert_eq!(resident_pages(&v), 0);
        v.write_at("CACHE", FATX_MAX_FILE_SIZE - 1, b"z").unwrap();
        assert_eq!(resident_pages(&v), 1);
        let mut out = [1; 4];
        assert_eq!(v.read_at("cache", FATX_MAX_FILE_SIZE - 2, &mut out), Ok(2));
        assert_eq!(out, [0, b'z', 1, 1]);
        assert_eq!(v.read_at("cache", u64::MAX, &mut out), Ok(0));
        assert_eq!(v.write_at("cache", FATX_MAX_FILE_SIZE, b"x"), Err(Error::FileTooLarge));
        assert!(v.entries().is_empty());
    }

    #[test]
    fn sparse_truncation_clears_the_partial_cluster_and_reclaims_later_ones() {
        let mut v = MemoryBackend::new_sparse("Partition3", 3, 4 * FATX_CLUSTER_SIZE);
        v.create("cache", false, 0).unwrap();
        v.write_at("cache", FATX_CLUSTER_SIZE - 2, b"abcd").unwrap();
        v.write_at("cache", 3 * FATX_CLUSTER_SIZE, b"e").unwrap();
        assert_eq!(resident_pages(&v), 3);
        let mut out = [9; 6];
        let start = FATX_CLUSTER_SIZE - 3;
        assert_eq!(v.read_at("cache", start, &mut out), Ok(6));
        assert_eq!(&out, b"\0abcd\0");
        v.set_len("cache", FATX_CLUSTER_SIZE - 1).unwrap();
        assert_eq!(resident_pages(&v), 1);
        v.set_len("cache", 4 * FATX_CLUSTER_SIZE).unwrap();
        let mut tail = vec![9; 3 * PAGE + 3];
        let n = v.read_at("cache", start, &mut tail).unwrap();
        assert_eq!(n, tail.len());
        assert_eq!(&tail[..2], b"\0a");
        assert!(tail[2..].iter().all(|&b| b == 0));
        v.set_len("cache", 0).unwrap();
        assert_eq!(resident_pages(&v), 0);
        assert_eq!(v.volume_info().unwrap().available_allocation_units, 4);
    }

    #[test]
    fn sparse_zero_writes_extend_files_and_preserve_neighboring_bytes() {
        let mut v = MemoryBackend::new_sparse("Partition4", 4, 4 * FATX_CLUSTER_SIZE);
        v.create("cache", false, 0).unwrap();
        let zeros = vec![0; 2 * PAGE];
        v.write_at("cache", 1, &zeros).unwrap();
        assert_eq!(v.stat("cache").unwrap().end_of_file, 1 + 2 * FATX_CLUSTER_SIZE);
        assert_eq!(resident_pages(&v), 0);
        v.write_at("cache", 0, b"abc").unwrap();
        v.write_at("cache", 1, &[0]).unwrap();
        let mut out = [9; 3];
        v.read_at("cache", 0, &mut out).unwrap();
        assert_eq!(&out, b"a\0c");
        v.write_at("cache", 0, &zeros).unwrap();
        assert_eq!(resident_pages(&v), 0);
        v.format().unwrap();
        assert_eq!(v.stat("cache"), Err(Error::ObjectNameNotFound));
        assert_eq!(v.volume_info().unwrap().available_allocation_units, 4);
    }

    #[test]
    fn files_and_directories_read_back_and_list_in_their_own_case() {
        let mut v = volume();
        v.create("TDATA", true, 0).unwrap();
        v.create("TDATA\\Save.bin", false, 0).unwrap();
        assert_eq!(v.write_at("tdata\\save.bin", 2, b"abc").unwrap(), 3);
        let mut out = [9u8; 8];
        assert_eq!(v.read_at("TDATA\\SAVE.BIN", 0, &mut out).unwrap(), 5);
        assert_eq!(&out[..5], b"\0\0abc");
        assert_eq!(v.read_at("TDATA\\Save.bin", 5, &mut out).unwrap(), 0);
        let m = v.stat("TDATA\\Save.bin").unwrap();
        assert_eq!((m.end_of_file, m.allocation_size), (5, FATX_CLUSTER_SIZE));
        assert_ne!(m.basic.attributes & ATTR_ARCHIVE, 0);
        let names: Vec<_> = v.read_directory("tdata").unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(names, ["Save.bin"]);
        assert_eq!(v.read_directory("").unwrap().len(), 1);
        assert_eq!(v.read_directory("TDATA\\Save.bin"), Err(Error::InvalidParameter));
        assert_eq!(v.read_at("TDATA", 0, &mut out), Err(Error::FileIsADirectory));
    }

    #[test]
    fn a_stream_file_reads_in_place_and_is_not_kept() {
        use std::sync::Arc;
        struct Bytes(Vec<u8>);
        impl crate::ReadAt for Bytes {
            fn size(&self) -> u64 {
                self.0.len() as u64
            }
            fn read_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
                let rest = self.0.get(offset as usize..).unwrap_or(&[]);
                let n = rest.len().min(buf.len());
                buf[..n].copy_from_slice(&rest[..n]);
                Ok(n)
            }
        }
        let mut v = volume();
        v.create("c", true, 0).unwrap();
        let reader: Arc<dyn crate::ReadAt + Send + Sync> = Arc::new(Bytes((0..100).collect()));
        v.mount_stream("c\\a.map", StreamFile { reader: reader.clone(), offset: 10, len: 20 }).unwrap();
        assert_eq!(v.stat("c\\A.MAP").unwrap().end_of_file, 20);
        let mut out = [0u8; 8];
        assert_eq!(v.read_at("c\\a.map", 18, &mut out).unwrap(), 2);
        assert_eq!(out[..2], [28, 29]);
        assert_eq!(v.write_at("c\\a.map", 0, b"x"), Err(Error::AccessDenied));
        assert!(matches!(v.file_source("c\\a.map"), Some(FileSource::Stream(_))));
        assert!(v.file_source("c").is_none());
        assert_eq!(v.entries().len(), 1, "only the directory is kept");
        // Mounting again replaces it.
        v.mount_stream("c\\a.map", StreamFile { reader, offset: 0, len: 5 }).unwrap();
        assert_eq!(v.stat("c\\a.map").unwrap().end_of_file, 5);
    }

    #[test]
    fn names_follow_the_host_backends_rules() {
        let mut v = volume();
        assert_eq!(v.stat("missing"), Err(Error::ObjectNameNotFound));
        assert_eq!(v.stat("missing\\file"), Err(Error::ObjectPathNotFound));
        assert_eq!(v.create("missing\\file", false, 0), Err(Error::ObjectPathNotFound));
        v.create("dir", true, 0).unwrap();
        assert_eq!(v.create("DIR", false, 0), Err(Error::ObjectNameCollision));
        assert_eq!(v.create("", true, 0), Err(Error::ObjectNameCollision));
        assert_eq!(v.create("bad?name", false, 0), Err(Error::ObjectNameInvalid));
        assert_eq!(v.create("x", false, 0x4000), Err(Error::InvalidParameter));
        v.create("dir\\f", false, 0).unwrap();
        assert_eq!(v.remove("dir"), Err(Error::DirectoryNotEmpty));
        v.remove("dir\\f").unwrap();
        v.remove("dir").unwrap();
        assert_eq!(v.remove(""), Err(Error::AccessDenied));
        assert!(v.entries().is_empty());
    }

    #[test]
    fn a_write_past_the_capacity_fails_and_changes_nothing() {
        let mut v = volume();
        v.create("a", false, 0).unwrap();
        v.write_at("a", 0, &[1; 100]).unwrap();
        // Five clusters where one is held and three are free.
        let big = vec![2u8; 4 * FATX_CLUSTER_SIZE as usize + 1];
        assert_eq!(v.write_at("a", 0, &big), Err(Error::DiskFull));
        assert_eq!(v.stat("a").unwrap().end_of_file, 100);
        assert_eq!(v.set_len("a", 5 * FATX_CLUSTER_SIZE), Err(Error::DiskFull));
        v.set_len("a", 10).unwrap();
        assert_eq!(v.stat("a").unwrap().end_of_file, 10);
        let info = v.volume_info().unwrap();
        assert_eq!((info.total_allocation_units, info.available_allocation_units), (4, 3));
    }

    #[test]
    fn entries_restore_into_an_equal_volume() {
        let mut v = volume();
        v.create("UDATA", true, 0).unwrap();
        v.create("UDATA\\4d530064", true, 0).unwrap();
        v.create("UDATA\\4d530064\\profile", false, 0).unwrap();
        v.write_at("UDATA\\4d530064\\profile", 0, b"spartan").unwrap();
        assert!(v.take_changed());
        assert!(!v.take_changed());
        let mut copy = volume();
        for (path, data) in v.entries() {
            copy.restore(path, data).unwrap();
        }
        let a: Vec<_> = v.entries().into_iter().map(|(p, d)| (p.to_owned(), d.map(<[u8]>::to_vec))).collect();
        let b: Vec<_> = copy.entries().into_iter().map(|(p, d)| (p.to_owned(), d.map(<[u8]>::to_vec))).collect();
        assert_eq!(a, b);
        copy.format().unwrap();
        assert!(copy.entries().is_empty());
        assert!(copy.take_changed());
    }
}

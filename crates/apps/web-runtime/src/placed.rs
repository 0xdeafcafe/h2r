//! A map file of the page's in the place of one the game has
//! (docs/apps/web-runtime/web-forge.md, "The builds of a session"): the map
//! Forge built of the running one, which the game loads again under its own
//! name. The layer is over both mounts a map is read from, the disc and the
//! packages on Partition1, and there is one such file at a time.
//!
//! The file is read as it is needed, never held here. A reader that has the
//! old file keeps it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

use vfs::{
    ATTR_READONLY, Backend, BasicInfo, DirectoryEntry, FileSource, HostFile, Metadata, Result, StreamFile, VolumeInfo,
};

struct Placed {
    /// The object name: `\Device\CdRom0\maps\lockout.map`.
    at: String,
    file: StreamFile,
}

static PLACED: Mutex<Option<Placed>> = Mutex::new(None);
/// Whether there is one: every read of the two volumes asks.
static ANY: AtomicBool = AtomicBool::new(false);

fn lock() -> MutexGuard<'static, Option<Placed>> {
    PLACED.lock().unwrap_or_else(|e| e.into_inner())
}

/// `file` is the file at the object name `at` from here on.
pub fn place(at: &str, file: StreamFile) {
    *lock() = Some(Placed { at: at.to_owned(), file });
    ANY.store(true, Ordering::Release);
}

/// The game's own file is back. True when there was one in its place.
pub fn clear() -> bool {
    ANY.store(false, Ordering::Release);
    lock().take().is_some()
}

/// One of the volumes maps are read from, with the page's file over it.
pub struct Over<B> {
    device: &'static str,
    inner: B,
}

impl<B: Backend> Over<B> {
    /// `inner`, mounted on `device`.
    pub fn new(device: &'static str, inner: B) -> Self {
        Self { device, inner }
    }

    /// The page's file and its path here, when it is on this volume.
    fn here(&self) -> Option<(String, StreamFile)> {
        if !ANY.load(Ordering::Acquire) {
            return None;
        }
        let placed = lock();
        let placed = placed.as_ref()?;
        let head = placed.at.get(..self.device.len())?;
        let path = placed.at[head.len()..].strip_prefix('\\')?;
        head.eq_ignore_ascii_case(self.device).then(|| (path.to_owned(), placed.file.clone()))
    }

    fn file(&self, path: &str) -> Option<StreamFile> {
        self.here().filter(|(at, _)| at.eq_ignore_ascii_case(path)).map(|(_, file)| file)
    }
}

fn meta(file: &StreamFile) -> Metadata {
    let len = file.len();
    Metadata {
        basic: BasicInfo { attributes: ATTR_READONLY, ..Default::default() },
        end_of_file: len,
        allocation_size: len.next_multiple_of(2048),
    }
}

impl<B: Backend> Backend for Over<B> {
    fn snapshot_map_bindings(&self) -> std::result::Result<Vec<(String, String)>, vfs::StateError> {
        self.inner.snapshot_map_bindings()
    }
    fn read_only(&self) -> bool {
        self.inner.read_only()
    }
    fn stat(&mut self, path: &str) -> Result<Metadata> {
        match self.file(path) {
            Some(file) => Ok(meta(&file)),
            None => self.inner.stat(path),
        }
    }
    fn read_directory(&mut self, path: &str) -> Result<Vec<DirectoryEntry>> {
        let mut entries = self.inner.read_directory(path)?;
        let Some((at, file)) = self.here() else {
            return Ok(entries);
        };
        let Some((folder, name)) = at.rsplit_once('\\') else {
            return Ok(entries);
        };
        if folder.eq_ignore_ascii_case(path)
            && let Some(entry) = entries.iter_mut().find(|e| e.name.eq_ignore_ascii_case(name))
        {
            entry.metadata = meta(&file);
        }
        Ok(entries)
    }
    fn read_at(&mut self, path: &str, offset: u64, buffer: &mut [u8]) -> Result<usize> {
        match self.file(path) {
            Some(file) => file.read_at(offset, buffer).map_err(|_| vfs::Error::IoDeviceError),
            None => self.inner.read_at(path, offset, buffer),
        }
    }
    fn volume_info(&mut self) -> Result<VolumeInfo> {
        self.inner.volume_info()
    }
    fn host_file(&mut self, path: &str) -> Option<HostFile> {
        if self.file(path).is_some() {
            return None;
        }
        self.inner.host_file(path)
    }
    fn identity(&mut self, path: &str) -> Option<String> {
        if self.file(path).is_some() {
            return None;
        }
        self.inner.identity(path)
    }
    fn file_source(&mut self, path: &str) -> Option<FileSource> {
        match self.file(path) {
            Some(file) => Some(FileSource::Stream(file)),
            None => self.inner.file_source(path),
        }
    }
    fn film_source(&mut self, path: &str) -> Result<Option<vfs::FilmMapSource>> {
        if self.file(path).is_some() {
            return Ok(None);
        }
        self.inner.film_source(path)
    }
    fn map_id(&mut self, path: &str) -> Option<content::MapId> {
        if self.file(path).is_some() {
            return None;
        }
        self.inner.map_id(path)
    }
    fn map_ranges(&mut self, path: &str) -> Option<Vec<(u64, u64)>> {
        if self.file(path).is_some() {
            return None;
        }
        self.inner.map_ranges(path)
    }
    // An open pairs with its close, whatever stands here between them.
    fn opened(&mut self, path: &str) {
        self.inner.opened(path)
    }
    fn closed(&mut self, path: &str) {
        self.inner.closed(path)
    }
    fn rescan(&mut self) {
        self.inner.rescan()
    }
    fn map_changed(&mut self, path: &str) -> bool {
        self.inner.map_changed(path)
    }
    fn resolves_on_use(&mut self, path: &str) -> bool {
        self.file(path).is_none() && self.inner.resolves_on_use(path)
    }
    fn prepare(&mut self, path: &str) -> bool {
        self.file(path).is_none() && self.inner.prepare(path)
    }
    fn create(&mut self, path: &str, directory: bool, attributes: u32) -> Result<()> {
        self.inner.create(path, directory, attributes)
    }
    fn create_allocated(&mut self, path: &str, directory: bool, attributes: u32, allocation: u64, owner: u64) -> Result<()> {
        self.inner.create_allocated(path, directory, attributes, allocation, owner)
    }
    fn overwrite_allocated(&mut self, path: &str, allocation: u64, owner: u64) -> Result<()> {
        self.inner.overwrite_allocated(path, allocation, owner)
    }
    fn release_allocation(&mut self, path: &str, owner: u64) -> Result<()> {
        self.inner.release_allocation(path, owner)
    }
    fn write_at(&mut self, path: &str, offset: u64, buffer: &[u8]) -> Result<usize> {
        self.inner.write_at(path, offset, buffer)
    }
    fn set_len(&mut self, path: &str, size: u64) -> Result<()> {
        self.inner.set_len(path, size)
    }
    fn set_basic_info(&mut self, path: &str, basic: BasicInfo) -> Result<()> {
        self.inner.set_basic_info(path, basic)
    }
    fn remove(&mut self, path: &str) -> Result<()> {
        self.inner.remove(path)
    }
    fn flush(&mut self, path: &str) -> Result<()> {
        self.inner.flush(path)
    }
    fn format(&mut self) -> Result<()> {
        self.inner.format()
    }
    fn format_keeping(&mut self, keep: &[String]) -> Result<Vec<String>> {
        self.inner.format_keeping(keep)
    }
    fn seed(&mut self, seed: &std::path::Path) -> Result<usize> {
        self.inner.seed(seed)
    }
    fn guard_writes(&mut self, scratch: &std::path::Path) -> Result<()> {
        self.inner.guard_writes(scratch)
    }
    fn end_guard(&mut self) {
        self.inner.end_guard()
    }
    fn cleanup(&mut self, path: &str, write_access: bool) -> Result<()> {
        self.inner.cleanup(path, write_access)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use vfs::MemoryBackend;

    #[test]
    fn the_pages_map_stands_in_for_one_file_of_one_volume_until_it_is_cleared() {
        let mut volume = MemoryBackend::new("disc", 1, 1 << 20);
        volume.create("maps", true, 0).unwrap();
        for name in ["maps\\lockout.map", "maps\\turf.map"] {
            volume.create(name, false, 0).unwrap();
            volume.write_at(name, 0, b"the disc's").unwrap();
        }
        let mut disc = Over::new(vfs::CDROM_DEVICE, volume);
        let mut other = Over::new(vfs::DATA_DEVICE, MemoryBackend::new("data", 2, 1 << 20));
        assert_eq!(disc.stat("maps\\lockout.map").unwrap().end_of_file, 10);

        let file = StreamFile::whole(Arc::new(b"built".to_vec()));
        place(&format!("{}\\maps\\lockout.map", vfs::CDROM_DEVICE), file);
        assert_eq!(disc.stat("MAPS\\Lockout.map").unwrap().end_of_file, 5);
        assert_eq!(disc.stat("maps\\turf.map").unwrap().end_of_file, 10);
        let mut buf = [0; 16];
        assert_eq!(disc.read_at("maps\\lockout.map", 1, &mut buf).unwrap(), 4);
        assert_eq!(&buf[..4], b"uilt");
        let sizes: Vec<u64> = disc.read_directory("maps").unwrap().iter().map(|e| e.metadata.end_of_file).collect();
        assert_eq!(sizes.iter().sum::<u64>(), 15);
        assert!(other.stat("maps\\lockout.map").is_err());
        // Writes go on to the volume.
        other.create("save", false, 0).unwrap();
        assert_eq!(other.write_at("save", 0, b"kept").unwrap(), 4);

        assert!(clear() && !clear());
        assert_eq!(disc.stat("maps\\lockout.map").unwrap().end_of_file, 10);
    }
}

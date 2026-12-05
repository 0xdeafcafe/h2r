use crate::{
    ATTR_ARCHIVE, ATTR_DIRECTORY, ATTR_NORMAL, BasicInfo, DirectoryEntry, Error, FATX_ATTRIBUTES,
    FATX_CLUSTER_SIZE, FATX_MAX_DIRECTORY_ENTRIES, FATX_MAX_FILE_SIZE, FATX_MAX_NAME, HostFile,
    Metadata, Result, Timestamp, VolumeInfo,
    backend::Backend,
    path::{components, validate_fatx_name, validate_fatx_path},
    write_behind::{self, WriteBehind},
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime},
};
use timeline::host_clock::Instant;

#[path = "host_format.rs"]
mod format;

#[derive(Clone)]
struct Child {
    name: String,
    host: fs::Metadata,
}
struct DirectoryIndex {
    eligible_count: usize,
    modified: Option<SystemTime>,
    children: Arc<BTreeMap<String, Vec<Child>>>,
}
struct Reservation {
    owner: u64,
    bytes: u64,
}
#[derive(Default)]
struct Cache {
    directories: BTreeMap<PathBuf, DirectoryIndex>,
    used_bytes: Option<u64>,
    atimes: BTreeMap<String, Timestamp>,
    dirty_data: BTreeSet<String>,
    // Logical FATX preallocation, trimmed only by its owning file object's close.
    reservations: BTreeMap<String, Reservation>,
    #[cfg(test)]
    directory_scans: usize,
    #[cfg(test)]
    usage_scans: usize,
    #[cfg(test)]
    data_syncs: usize,
    #[cfg(test)]
    metadata_stores: usize,
}

/// How long write metadata may stay unstored: a crash or an exit that
/// skips the backend's drop loses at most this much (plus one
/// [`FLUSH_TICK`]) of write/change-time and archive-bit updates, never
/// file data. docs/runtime/vfs/storage.md "Write metadata".
pub const METADATA_STALE: Duration = Duration::from_secs(1);
/// How often the flusher thread looks for stale write metadata.
/// Writable host files kept open at once (`HostBackend::handles`).
const MAX_HANDLES: usize = 8;
const FLUSH_TICK: Duration = Duration::from_millis(250);

/// Basic info that writes and truncations changed (write and change times,
/// the archive bit), not yet stored. Storing the record durably on every
/// write cost two syncs per guest write; instead it is stored at the next
/// flush, close or drop, by the write path once the oldest entry is
/// [`METADATA_STALE`], by the backend's flusher thread when no write comes,
/// and by [`flush_pending_metadata`]. Every record store holds `entries`,
/// so a flusher's store and the backend's own are never reordered.
struct Written {
    metadata_root: PathBuf,
    /// The flusher thread runs, so the write path leaves stale entries to
    /// it: a record store (two syncs) on the game thread once a second
    /// while the game streams writes was the bulk of `touch`'s cost.
    flusher: AtomicBool,
    /// [`METADATA_STALE`]; longer in tests that count stores.
    stale: Mutex<Duration>,
    /// Lowercase path: the info and when it first became pending.
    entries: Mutex<BTreeMap<String, (BasicInfo, Instant)>>,
}

impl Written {
    fn lock(&self) -> MutexGuard<'_, BTreeMap<String, (BasicInfo, Instant)>> {
        self.entries.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Store every entry pending since before `older_than` (all with
    /// `None`); failed ones stay pending. Returns the first error.
    fn flush(&self, older_than: Option<Instant>) -> Result<()> {
        let mut entries = self.lock();
        let due: Vec<String> = entries
            .iter()
            .filter(|(_, (_, since))| older_than.is_none_or(|t| *since <= t))
            .map(|(k, _)| k.clone())
            .collect();
        let mut first = Ok(());
        for key in due {
            let (info, _) = entries[&key];
            match write_record(&record_path(&self.metadata_root, &key), info) {
                Ok(()) => {
                    entries.remove(&key);
                }
                Err(e) => {
                    if first.is_ok() {
                        first = Err(e);
                    }
                }
            }
        }
        first
    }
    fn flush_stale(&self) -> Result<()> {
        let stale = *self.stale.lock().unwrap_or_else(|e| e.into_inner());
        match Instant::now().checked_sub(stale) {
            Some(t) => self.flush(Some(t)),
            None => Ok(()),
        }
    }
}

/// Every live backend's pending write metadata, for [`flush_pending_metadata`].
static LIVE: Mutex<Vec<Weak<Written>>> = Mutex::new(Vec::new());

/// Land every live [`HostBackend`]'s queued data writes and store its
/// pending write metadata now, including backends that were leaked and
/// will never be dropped. For
/// exit paths: call it before `process::exit` or from a signal-handling
/// thread. Errors are reported on stderr.
pub fn flush_pending_metadata() {
    // Queued data first: it lands before the process goes.
    write_behind::drain_live();
    let live: Vec<Arc<Written>> = {
        let mut l = LIVE.lock().unwrap_or_else(|e| e.into_inner());
        l.retain(|w| w.strong_count() > 0);
        l.iter().filter_map(Weak::upgrade).collect()
    };
    for w in live {
        if let Err(e) = w.flush(None) {
            eprintln!("vfs: storing pending write metadata failed: {e:?}");
        }
    }
}

/// Run until `written` is dropped, storing what has been pending for
/// [`METADATA_STALE`] every [`FLUSH_TICK`].
fn spawn_flusher(written: &Arc<Written>) {
    written.flusher.store(true, Ordering::Relaxed);
    let weak = Arc::downgrade(written);
    let spawned = std::thread::Builder::new()
        .name("vfs-metadata".into())
        .spawn(move || {
            let mut failed = false;
            loop {
                std::thread::sleep(FLUSH_TICK);
                let Some(w) = weak.upgrade() else { return };
                match w.flush_stale() {
                    Err(e) if !failed => {
                        eprintln!("vfs: storing write metadata failed (retrying): {e:?}");
                        failed = true;
                    }
                    Err(_) => {}
                    Ok(()) => failed = false,
                }
            }
        });
    if let Err(e) = spawned {
        // The write path stores stale entries itself.
        written.flusher.store(false, Ordering::Relaxed);
        eprintln!("vfs: no metadata flusher thread: {e}");
    }
}

/// Where `path`'s record lives: one directory per component, named by the
/// lowercase component's bytes in hex, then `record`.
fn record_path(metadata_root: &Path, path: &str) -> PathBuf {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut result = metadata_root.to_owned();
    let mut name = String::new();
    for part in path.split('\\').filter(|p| !p.is_empty()) {
        name.clear();
        for b in part.bytes().map(|b| b.to_ascii_lowercase()) {
            name.push(HEX[usize::from(b >> 4)] as char);
            name.push(HEX[usize::from(b & 0xf)] as char);
        }
        result.push(&name);
    }
    result.push("record");
    result
}

/// [`record_path`]s already built, by guest path. Every read asks for its
/// file's record ([`HostBackend::load_basic`]); the path is built once.
/// The metadata root never changes, so an entry never goes stale.
#[derive(Default)]
struct RecordPaths(RefCell<std::collections::HashMap<String, PathBuf>>);

impl RecordPaths {
    /// Paths kept before the map starts again: guest paths are few, so this
    /// bounds a game that walks many files without costing a hit.
    const MAX: usize = 4096;

    fn get(&self, metadata_root: &Path, path: &str) -> PathBuf {
        let mut paths = self.0.borrow_mut();
        if let Some(p) = paths.get(path) {
            return p.clone();
        }
        if paths.len() >= Self::MAX {
            paths.clear();
        }
        let p = record_path(metadata_root, path);
        paths.insert(path.to_owned(), p.clone());
        p
    }
}

/// Write the 40-byte record durably: a staged file, synced, renamed over
/// the record, then the directory synced.
fn write_record(target: &Path, info: BasicInfo) -> Result<()> {
    let mut bytes = Vec::with_capacity(40);
    bytes.extend_from_slice(b"HVF1");
    bytes.extend_from_slice(&info.attributes.to_le_bytes());
    for time in [
        info.creation_time,
        info.last_access_time,
        info.last_write_time,
        info.change_time,
    ] {
        bytes.extend_from_slice(&time.fatx().0.to_le_bytes());
    }
    let parent = target.parent().unwrap();
    durable_create_dirs(parent)?;
    let staged = target.with_extension("new");
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&staged)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    fs::rename(staged, target)?;
    sync_directory(parent)
}

/// FATX view of a private host directory. Metadata is outside the mounted tree.
/// One owner must serialize mutations, including direct Backend calls. The Vfs checks access at open.
pub struct HostBackend {
    root: PathBuf,
    metadata_root: PathBuf,
    record_paths: RecordPaths,
    format_roots: [format::FormatRoot; 2],
    capacity: u64,
    label: String,
    serial: u32,
    cache: RefCell<Cache>,
    written: Arc<Written>,
    /// Files kept open for writing between `write_at`/`set_len` calls, most
    /// recent last. Opening and closing the host file per guest write made
    /// close(2) a large share of the game thread while the game copies maps
    /// to its cache. Anything that can change which file a host path names
    /// (create, remove, format) drops them, and so do flush and cleanup.
    /// Shared with queued write-behind jobs, which close their last copy.
    handles: Vec<(PathBuf, Arc<File>)>,
    /// While [`Backend::guard_writes`] holds, this backend is the private
    /// copy and `guarded` keeps the real backend, untouched, and the
    /// directory the copy lives in.
    guarded: Option<Guarded>,
    /// Host data writes queued off the calling thread; `None` writes
    /// synchronously (`with_write_behind(false)`). docs/runtime/vfs/storage.md
    /// "Write-behind".
    write_behind: Option<WriteBehind>,
    #[cfg(test)]
    next_create_sync_error: std::cell::Cell<Option<Error>>,
    #[cfg(test)]
    next_metadata_retire_error: std::cell::Cell<Option<Error>>,
    #[cfg(test)]
    next_unlink_error: std::cell::Cell<Option<Error>>,
    #[cfg(test)]
    next_format_error: std::cell::Cell<Option<Error>>,
    /// Fail the next format after this many root-swap renames.
    #[cfg(test)]
    format_error_after_renames: std::cell::Cell<Option<usize>>,
}

struct Guarded {
    real: Box<HostBackend>,
    scratch: PathBuf,
}

/// Clones the tree at `from` into the new directory `to`: files by
/// [`crate::clone_or_copy`] (shared blocks on APFS), directories by
/// recursion. Links are left out, as the volume never serves them.
fn clone_tree(from: &Path, to: &Path) -> Result<()> {
    durable_create_dirs(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            clone_tree(&entry.path(), &target)?;
        } else if kind.is_file() {
            crate::clone_or_copy(&entry.path(), &target)?;
        }
    }
    Ok(())
}

fn host_litter(name: &str) -> bool {
    name.eq_ignore_ascii_case(".DS_Store")
        || name.starts_with("._")
        || name.eq_ignore_ascii_case(".Spotlight-V100")
        || name.eq_ignore_ascii_case(".fseventsd")
}
fn visible_name(name: &str) -> bool {
    !host_litter(name) && validate_fatx_name(name).is_ok()
}
fn representable(host: &fs::Metadata) -> bool {
    if !host.is_dir() && !host.is_file() {
        return false;
    }
    if host.is_file() && host.len() > FATX_MAX_FILE_SIZE {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if host.is_file() && host.nlink() != 1 {
            return false;
        }
    }
    true
}
fn allocated(host: &fs::Metadata) -> u64 {
    if host.is_dir() {
        FATX_CLUSTER_SIZE
    } else {
        host.len().div_ceil(FATX_CLUSTER_SIZE) * FATX_CLUSTER_SIZE
    }
}
/// Makes a directory's entries durable. On Windows there is nothing to do,
/// and nothing that could be done: `File::open` on a directory fails with
/// ERROR_ACCESS_DENIED (it needs FILE_FLAG_BACKUP_SEMANTICS), and NTFS
/// journals directory changes itself. That failure stopped the hard disk
/// from mounting on the Xbox (docs/apps/uwp-host/xbox.md).
fn sync_directory(path: &Path) -> Result<()> {
    if cfg!(windows) {
        let _ = path;
        return Ok(());
    }
    File::open(path)?.sync_all().map_err(Into::into)
}

/// `path` (already absolute) with its links resolved, so nested roots are
/// caught below. Not on Windows: there `canonicalize` opens the directory
/// and asks for its final path, which an Xbox app container refuses
/// (ERROR_ACCESS_DENIED for the app's own LocalState); the absolute path is
/// used as it is, and the roots are the app's own private directories.
fn resolved(path: PathBuf) -> Result<PathBuf> {
    if cfg!(windows) { Ok(path) } else { Ok(fs::canonicalize(path)?) }
}

/// Makes a file's data durable. Windows' FlushFileBuffers needs a handle
/// with write access, which `File::open` does not give.
fn sync_file(path: &Path) -> Result<()> {
    let file = if cfg!(windows) { fs::OpenOptions::new().write(true).open(path)? } else { File::open(path)? };
    file.sync_all().map_err(Into::into)
}
fn durable_create_dirs(path: &Path) -> Result<()> {
    let mut missing = Vec::new();
    let mut parent = path;
    while !parent.try_exists()? {
        missing.push(parent.to_owned());
        parent = parent.parent().ok_or(Error::InvalidParameter)?;
    }
    for directory in missing.into_iter().rev() {
        fs::create_dir(&directory)?;
        sync_directory(directory.parent().unwrap())?;
    }
    Ok(())
}
impl HostBackend {
    pub fn new(root: impl AsRef<Path>, metadata_root: impl AsRef<Path>) -> Result<Self> {
        let root = std::path::absolute(root)?;
        let metadata_root = std::path::absolute(metadata_root)?;
        durable_create_dirs(&root)?;
        durable_create_dirs(&metadata_root)?;
        let root = resolved(root)?;
        let metadata_root = resolved(metadata_root)?;
        if metadata_root.starts_with(&root) || root.starts_with(&metadata_root) {
            return Err(Error::InvalidParameter);
        }
        let format_roots = [
            format::FormatRoot::new(&root)?,
            format::FormatRoot::new(&metadata_root)?,
        ];
        let written = Arc::new(Written {
            metadata_root: metadata_root.clone(),
            stale: Mutex::new(METADATA_STALE),
            flusher: AtomicBool::new(false),
            entries: Mutex::new(BTreeMap::new()),
        });
        LIVE.lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(Arc::downgrade(&written));
        spawn_flusher(&written);
        Ok(Self {
            written,
            root,
            metadata_root,
            record_paths: RecordPaths::default(),
            format_roots,
            capacity: 5 * 1024 * 1024 * 1024,
            label: "Xbox Data".into(),
            serial: 1,
            cache: RefCell::new(Cache::default()),
            handles: Vec::new(),
            guarded: None,
            write_behind: WriteBehind::spawn(),
            #[cfg(test)]
            next_create_sync_error: std::cell::Cell::new(None),
            #[cfg(test)]
            next_metadata_retire_error: std::cell::Cell::new(None),
            #[cfg(test)]
            next_unlink_error: std::cell::Cell::new(None),
            #[cfg(test)]
            next_format_error: std::cell::Cell::new(None),
            #[cfg(test)]
            format_error_after_renames: std::cell::Cell::new(None),
        })
    }
    pub fn with_volume(mut self, label: impl Into<String>, serial: u32, capacity: u64) -> Self {
        self.label = label.into();
        self.serial = serial;
        self.capacity = capacity / FATX_CLUSTER_SIZE * FATX_CLUSTER_SIZE;
        self
    }
    /// Queue host data writes on a background thread (`true`, the default)
    /// or write them on the calling thread.
    /// Guest-visible results are the same either way.
    pub fn with_write_behind(mut self, enabled: bool) -> Self {
        if !enabled {
            self.settle_all();
            self.write_behind = None;
        } else if self.write_behind.is_none() {
            self.write_behind = WriteBehind::spawn();
        }
        self
    }
    /// Wait for `host`'s queued writes to land and return the error one of
    /// them latched. Bookkeeping assumed the failed write landed, so usage
    /// and listings are rebuilt from the host.
    fn settle(&self, host: &Path) -> Result<()> {
        let Some(wb) = &self.write_behind else {
            return Ok(());
        };
        let settled = wb.settle(host);
        if settled.is_err() {
            self.forget_host_state();
        }
        settled
    }
    /// The error latched for `host`, without waiting for its writes.
    fn take_write_error(&self, host: &Path) -> Result<()> {
        let Some(wb) = &self.write_behind else {
            return Ok(());
        };
        let taken = wb.take_error(host);
        if taken.is_err() {
            self.forget_host_state();
        }
        taken
    }
    /// Wait for every queued write to land. Latched errors stay latched.
    fn settle_all(&self) {
        if let Some(wb) = &self.write_behind {
            wb.drain();
        }
    }
    fn forget_host_state(&self) {
        self.settle_all();
        let mut cache = self.cache.borrow_mut();
        cache.directories.clear();
        cache.used_bytes = None;
    }
    /// Cache names, not guest metadata. A directory timestamp change refreshes its index.
    fn children(&self, directory: &Path) -> Result<Arc<BTreeMap<String, Vec<Child>>>> {
        let host = fs::symlink_metadata(directory)?;
        if !host.is_dir() {
            return Err(Error::ObjectPathNotFound);
        }
        let modified = host.modified().ok();
        if let Some(index) = self.cache.borrow().directories.get(directory)
            && modified.is_some()
            && index.modified == modified
        {
            return Ok(index.children.clone());
        }
        let mut children: BTreeMap<String, Vec<Child>> = BTreeMap::new();
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if !visible_name(&name) {
                continue;
            }
            let host = fs::symlink_metadata(entry.path())?;
            children
                .entry(name.to_ascii_lowercase())
                .or_default()
                .push(Child { name, host });
        }
        let children = Arc::new(children);
        let mut cache = self.cache.borrow_mut();
        #[cfg(test)]
        {
            cache.directory_scans += 1;
        }
        cache.directories.insert(
            directory.to_owned(),
            DirectoryIndex {
                eligible_count: children
                    .values()
                    .filter(|c| c.len() == 1 && representable(&c[0].host))
                    .count(),
                modified,
                children: children.clone(),
            },
        );
        Ok(children)
    }
    fn update_parent(&self, host: &Path, exists: bool) -> Result<()> {
        let parent = host.parent().ok_or(Error::InvalidParameter)?;
        let name = host
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or(Error::ObjectNameInvalid)?;
        let metadata = if exists {
            Some(fs::symlink_metadata(host)?)
        } else {
            None
        };
        let modified = fs::symlink_metadata(parent)?.modified().ok();
        let mut cache = self.cache.borrow_mut();
        if let Some(index) = cache.directories.get_mut(parent) {
            let key = name.to_ascii_lowercase();
            let entries = Arc::make_mut(&mut index.children);
            let old = entries
                .get(&key)
                .is_some_and(|c| c.len() == 1 && representable(&c[0].host));
            if let Some(host) = metadata {
                entries.insert(
                    key.clone(),
                    vec![Child {
                        name: name.to_owned(),
                        host,
                    }],
                );
            } else {
                entries.remove(&key);
            }
            let new = entries
                .get(&key)
                .is_some_and(|c| c.len() == 1 && representable(&c[0].host));
            index.eligible_count = index.eligible_count - usize::from(old) + usize::from(new);
            index.modified = modified;
        }
        Ok(())
    }
    fn resolve(&self, path: &str, allow_missing_leaf: bool) -> Result<PathBuf> {
        validate_fatx_path(path)?;
        let parts = components(path)?;
        let mut host = self.root.clone();
        for (i, part) in parts.iter().enumerate() {
            let children = self.children(&host)?;
            let found = children.get(&part.to_ascii_lowercase());
            if let Some(found) = found {
                if found.len() != 1 {
                    return Err(Error::FileCorrupt);
                }
                let child = &found[0];
                if child.host.file_type().is_symlink() {
                    return Err(Error::AccessDenied);
                }
                host.push(&child.name);
            } else if allow_missing_leaf && i + 1 == parts.len() && !host_litter(part) {
                host.push(part);
            } else {
                return Err(if i + 1 == parts.len() {
                    Error::ObjectNameNotFound
                } else {
                    Error::ObjectPathNotFound
                });
            }
        }
        Ok(host)
    }
    fn metadata_path(&self, path: &str) -> PathBuf {
        self.record_paths.get(&self.metadata_root, path)
    }
    fn retire_metadata(&self, path: &str) -> Result<()> {
        #[cfg(test)]
        if let Some(error) = self.next_metadata_retire_error.take() {
            return Err(error);
        }
        let state = self.metadata_path(path).parent().unwrap().to_owned();
        match fs::remove_dir_all(&state) {
            Ok(()) => sync_directory(state.parent().unwrap()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
    fn remove_litter(&self, directory: &Path) -> Result<()> {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            if !entry.file_name().to_str().is_some_and(host_litter) {
                continue;
            }
            // Inspect the link itself: Finder litter may be a link to unrelated data.
            if fs::symlink_metadata(entry.path())?.is_dir() {
                fs::remove_dir_all(entry.path())?;
            } else {
                fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }
    fn sync_created_parent(&self, parent: &Path) {
        #[cfg(test)]
        let injected = self.next_create_sync_error.take();
        #[cfg(not(test))]
        let injected: Option<Error> = None;
        let synced = injected.map_or_else(|| sync_directory(parent), Err);
        if let Err(error) = synced {
            eprintln!("vfs: created entry, but parent directory sync failed: {error}");
        }
    }
    fn host_basic(host: &fs::Metadata) -> Result<BasicInfo> {
        let modified = Timestamp::from_system(host.modified()?).fatx();
        Ok(BasicInfo {
            attributes: if host.is_dir() {
                ATTR_DIRECTORY
            } else {
                ATTR_ARCHIVE
            },
            creation_time: host
                .created()
                .map(Timestamp::from_system)
                .unwrap_or(modified)
                .fatx(),
            last_access_time: host
                .accessed()
                .map(Timestamp::from_system)
                .unwrap_or(modified)
                .fatx(),
            last_write_time: modified,
            change_time: modified,
        })
    }
    fn load_basic(&self, path: &str, host: &fs::Metadata) -> Result<BasicInfo> {
        let key = path.to_ascii_lowercase();
        let written = self.written.lock().get(&key).map(|(b, _)| *b);
        let read = match written {
            Some(basic) => Ok(Ok(basic)),
            None => fs::read(self.metadata_path(path)).map(Err),
        };
        let mut info = match read {
            Ok(Ok(basic)) => basic,
            Ok(Err(bytes))
                if bytes.len() == 40
                    && &bytes[..4] == b"HVF1"
                    && u32::from_le_bytes(bytes[4..8].try_into().unwrap()) & !FATX_ATTRIBUTES
                        == 0 =>
            {
                let time = |at| {
                    Timestamp(u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())).fatx()
                };
                BasicInfo {
                    attributes: u32::from_le_bytes(bytes[4..8].try_into().unwrap()),
                    creation_time: time(8),
                    last_access_time: time(16),
                    last_write_time: time(24),
                    change_time: time(32),
                }
            }
            Ok(Err(_)) => Self::host_basic(host)?, // Torn/old metadata must never hide intact game data.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::host_basic(host)?,
            Err(e) => return Err(e.into()),
        };
        info.attributes =
            (info.attributes & !ATTR_DIRECTORY) | if host.is_dir() { ATTR_DIRECTORY } else { 0 };
        if let Some(atime) = self.cache.borrow().atimes.get(&key) {
            info.last_access_time = *atime;
        }
        Ok(info)
    }
    fn store_basic(&self, path: &str, info: BasicInfo) -> Result<()> {
        let key = path.to_ascii_lowercase();
        // Held across the store: a flusher's store of older info for the
        // same path cannot land after this one.
        let mut written = self.written.lock();
        write_record(&self.metadata_path(path), info)?;
        written.remove(&key);
        drop(written);
        let mut cache = self.cache.borrow_mut();
        cache.atimes.remove(&key);
        #[cfg(test)]
        {
            cache.metadata_stores += 1;
        }
        Ok(())
    }
    /// Store the access time and written basic info kept in the cache.
    fn flush_metadata(&self, path: &str) -> Result<()> {
        let key = path.to_ascii_lowercase();
        if !self.cache.borrow().atimes.contains_key(&key) && !self.written.lock().contains_key(&key)
        {
            return Ok(());
        }
        let host = self.resolve(path, false)?;
        let metadata = fs::symlink_metadata(host)?;
        self.store_basic(path, self.load_basic(path, &metadata)?)
    }
    fn metadata(&self, path: &str, host_path: &Path) -> Result<Metadata> {
        // Before the host length: a queued write that lands in between is
        // still covered by the pending end.
        let pending_end = self
            .write_behind
            .as_ref()
            .and_then(|wb| wb.pending_end(host_path));
        let host = fs::symlink_metadata(host_path)?;
        // The end of file once queued writes land, as a synchronous write
        // would have left it already.
        let len = if host.is_dir() {
            0
        } else {
            host.len().max(pending_end.unwrap_or(0))
        };
        if !representable(&host) || len > FATX_MAX_FILE_SIZE {
            return Err(if host.is_file() && len > FATX_MAX_FILE_SIZE {
                Error::FileTooLarge
            } else {
                Error::AccessDenied
            });
        }
        Ok(Metadata {
            basic: self.load_basic(path, &host)?,
            end_of_file: len,
            allocation_size: if host.is_dir() {
                FATX_CLUSTER_SIZE
            } else {
                len.div_ceil(FATX_CLUSTER_SIZE) * FATX_CLUSTER_SIZE
            }
            .max(
                self.cache
                    .borrow()
                    .reservations
                    .get(&path.to_ascii_lowercase())
                    .map(|reservation| reservation.bytes)
                    .unwrap_or(0),
            ),
        })
    }
    /// An open writable handle for `host`, reused across calls.
    fn handle(&mut self, host: &Path) -> Result<&Arc<File>> {
        if let Some(i) = self.handles.iter().position(|(p, _)| p == host) {
            let entry = self.handles.remove(i);
            self.handles.push(entry);
        } else {
            let file = OpenOptions::new().write(true).open(host)?;
            if self.handles.len() >= MAX_HANDLES {
                self.handles.remove(0);
            }
            self.handles.push((host.to_path_buf(), Arc::new(file)));
        }
        Ok(&self.handles.last().expect("just pushed").1)
    }
    fn drop_handle(&mut self, host: &Path) {
        self.handles.retain(|(p, _)| p != host);
    }
    fn mutable_file(&self, path: &str) -> Result<(PathBuf, Metadata)> {
        let host = self.resolve(path, false)?;
        let info = self.metadata(path, &host)?;
        if info.is_directory() {
            return Err(Error::FileIsADirectory);
        }
        // Desired access was granted at open; later READONLY changes cannot revoke a handle's rights.
        Ok((host, info))
    }
    fn used_bytes(&self) -> Result<u64> {
        if let Some(used) = self.cache.borrow().used_bytes {
            return Ok(used);
        }
        // Indexed host lengths predate queued writes (write-behind writes
        // do not refresh them): scan only landed data, freshly listed.
        if self.write_behind.as_ref().is_some_and(|wb| !wb.idle()) {
            self.settle_all();
            self.cache.borrow_mut().directories.clear();
        }
        let mut bytes = 0u64;
        let mut dirs = vec![self.root.clone()];
        while let Some(dir) = dirs.pop() {
            for entries in self.children(&dir)?.values() {
                // Ambiguous or unrepresentable host objects are outside the guest allocation model.
                if entries.len() != 1 {
                    continue;
                }
                let entry = &entries[0];
                if !representable(&entry.host) {
                    continue;
                }
                bytes = bytes.saturating_add(allocated(&entry.host));
                if entry.host.is_dir() {
                    dirs.push(dir.join(&entry.name));
                }
            }
        }
        let mut cache = self.cache.borrow_mut();
        #[cfg(test)]
        {
            cache.usage_scans += 1;
        }
        cache.used_bytes = Some(bytes);
        Ok(bytes)
    }
    fn update_usage(&self, before: u64, after: u64) {
        let mut cache = self.cache.borrow_mut();
        if let Some(used) = &mut cache.used_bytes {
            *used = used.saturating_sub(before).saturating_add(after);
        }
    }
    fn check_growth(&self, old: u64, new: u64) -> Result<()> {
        if new > FATX_MAX_FILE_SIZE {
            return Err(Error::FileTooLarge);
        }
        let growth = new
            .div_ceil(FATX_CLUSTER_SIZE)
            .saturating_sub(old.div_ceil(FATX_CLUSTER_SIZE))
            * FATX_CLUSTER_SIZE;
        if growth > 0 && self.used_bytes()?.saturating_add(growth) > self.capacity {
            return Err(Error::DiskFull);
        }
        Ok(())
    }
    /// A write or truncation: new write and change times and the archive
    /// bit, pending in [`Written`] rather than stored now. Stores whatever
    /// has been pending for [`METADATA_STALE`].
    fn touch(&self, path: &str, mut basic: BasicInfo) -> Result<()> {
        // As a stored and reloaded record would read.
        let now = Timestamp::now().fatx();
        basic.last_write_time = now;
        basic.change_time = now;
        basic.attributes |= ATTR_ARCHIVE;
        let at = Instant::now();
        self.written
            .lock()
            .entry(path.to_ascii_lowercase())
            .and_modify(|e| e.0 = basic)
            .or_insert((basic, at));
        if self.written.flusher.load(Ordering::Relaxed) {
            return Ok(());
        }
        self.written.flush_stale()
    }
    /// Pending write metadata, for tests.
    #[cfg(test)]
    fn pending_written(&self) -> usize {
        self.written.lock().len()
    }
    /// Keep write metadata pending for `stale` instead of [`METADATA_STALE`].
    #[cfg(test)]
    fn set_stale(&self, stale: Duration) {
        *self.written.stale.lock().unwrap() = stale;
    }
}
impl Backend for HostBackend {
    fn read_only(&self) -> bool {
        false
    }
    fn stat(&mut self, path: &str) -> Result<Metadata> {
        self.metadata(path, &self.resolve(path, false)?)
    }
    fn read_directory(&mut self, path: &str) -> Result<Vec<DirectoryEntry>> {
        let dir = self.resolve(path, false)?;
        if !self.metadata(path, &dir)?.is_directory() {
            return Err(Error::InvalidParameter);
        }
        let mut out = Vec::new();
        for children in self.children(&dir)?.values() {
            if children.len() != 1 {
                return Err(Error::FileCorrupt);
            }
            let child = &children[0];
            if !representable(&child.host) {
                continue;
            }
            let relative = if path.is_empty() {
                child.name.clone()
            } else {
                format!("{path}\\{}", child.name)
            };
            let metadata = match self.metadata(&relative, &dir.join(&child.name)) {
                Ok(info) => info,
                Err(
                    Error::AccessDenied
                    | Error::FileTooLarge
                    | Error::FileCorrupt
                    | Error::ObjectNameNotFound,
                ) => continue,
                Err(e) => return Err(e),
            };
            out.push(DirectoryEntry {
                name: child.name.clone(),
                metadata,
            });
        }
        Ok(out)
    }
    fn read_at(&mut self, path: &str, offset: u64, buffer: &mut [u8]) -> Result<usize> {
        let host = self.resolve(path, false)?;
        self.settle(&host)?;
        let info = self.metadata(path, &host)?;
        if info.is_directory() {
            return Err(Error::FileIsADirectory);
        }
        if buffer.is_empty() || offset >= info.end_of_file {
            return Ok(0);
        }
        let mut file = File::open(host)?;
        file.seek(SeekFrom::Start(offset))?;
        let read = file.read(buffer)?;
        if read != 0 {
            self.cache
                .borrow_mut()
                .atimes
                .insert(path.to_ascii_lowercase(), Timestamp::now());
        }
        Ok(read)
    }
    fn create(&mut self, path: &str, directory: bool, attributes: u32) -> Result<()> {
        self.handles.clear();
        if attributes & !(FATX_ATTRIBUTES | ATTR_NORMAL) != 0 {
            return Err(Error::InvalidParameter);
        }
        if path.is_empty() {
            return Err(Error::ObjectNameCollision);
        }
        let host = self.resolve(path, true)?;
        self.settle(&host)?;
        if host.try_exists()? {
            return Err(Error::ObjectNameCollision);
        }
        // Count names/kinds, not sidecar metadata, so damaged/unrepresentable neighbors cannot block create.
        let parent = host.parent().ok_or(Error::InvalidParameter)?;
        self.children(parent)?;
        let count = self.cache.borrow().directories[parent].eligible_count;
        if count >= FATX_MAX_DIRECTORY_ENTRIES {
            return Err(Error::DiskFull);
        }
        let growth = if directory { FATX_CLUSTER_SIZE } else { 0 };
        if self.used_bytes()?.saturating_add(growth) > self.capacity {
            return Err(Error::DiskFull);
        }
        // A successful directory unlink may leave metadata if its cleanup failed.
        // Never attach that orphaned subtree to a newly created object. The
        // pending lock is held from the retirement until the entry exists, so
        // no flusher stores a record for the name in between.
        {
            let mut pending = self.written.lock();
            pending.remove(&path.to_ascii_lowercase());
            self.retire_metadata(path)?;
            if directory {
                fs::create_dir(&host)?;
            } else {
                OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&host)?;
            }
        }
        self.update_parent(&host, true)?;
        let attributes = (attributes & FATX_ATTRIBUTES & !ATTR_DIRECTORY)
            | if directory {
                ATTR_DIRECTORY
            } else {
                ATTR_ARCHIVE
            };
        if let Err(e) = self.store_basic(path, BasicInfo::new(attributes)) {
            if directory {
                let _ = fs::remove_dir(&host);
            } else {
                let _ = fs::remove_file(&host);
            }
            // A rollback failure leaves an entry: refresh its cached kind/count without hiding the original error.
            let _ = self.update_parent(&host, host.try_exists().unwrap_or(true));
            return Err(e);
        }
        self.update_usage(0, growth);
        if !directory {
            self.cache
                .borrow_mut()
                .dirty_data
                .insert(path.to_ascii_lowercase());
        }
        self.sync_created_parent(parent);
        Ok(())
    }
    fn create_allocated(
        &mut self,
        path: &str,
        directory: bool,
        attributes: u32,
        allocation: u64,
        owner: u64,
    ) -> Result<()> {
        if directory {
            return self.create(path, true, attributes);
        }
        // Capacity failures happen before publishing a new directory entry.
        self.check_growth(0, allocation)?;
        self.create(path, false, attributes)?;
        let allocation = allocation.div_ceil(FATX_CLUSTER_SIZE) * FATX_CLUSTER_SIZE;
        if allocation != 0 {
            self.cache.borrow_mut().reservations.insert(
                path.to_ascii_lowercase(),
                Reservation {
                    owner,
                    bytes: allocation,
                },
            );
            self.update_usage(0, allocation);
        }
        Ok(())
    }
    fn overwrite_allocated(&mut self, path: &str, allocation: u64, owner: u64) -> Result<()> {
        let info = self.stat(path)?;
        self.check_growth(info.allocation_size, allocation)?;
        self.set_len(path, 0)?;
        let allocation = allocation.div_ceil(FATX_CLUSTER_SIZE) * FATX_CLUSTER_SIZE;
        if allocation != 0 {
            self.cache.borrow_mut().reservations.insert(
                path.to_ascii_lowercase(),
                Reservation {
                    owner,
                    bytes: allocation,
                },
            );
            self.update_usage(0, allocation);
        }
        Ok(())
    }
    fn write_at(&mut self, path: &str, offset: u64, buffer: &[u8]) -> Result<usize> {
        let (host, info) = self.mutable_file(path)?;
        self.take_write_error(&host)?;
        if buffer.is_empty() {
            return Ok(0);
        }
        let end = offset
            .checked_add(buffer.len() as u64)
            .ok_or(Error::FileTooLarge)?;
        self.used_bytes()?;
        self.check_growth(info.allocation_size, end.max(info.end_of_file))?;
        let behind = self.write_behind.is_some();
        let written = if behind {
            // Everything below is decided now, as if the bytes had landed;
            // only the host write itself is queued.
            let file = self.handle(&host)?.clone();
            let wb = self.write_behind.as_ref().expect("checked");
            wb.enqueue(&host, file, offset, buffer);
            buffer.len()
        } else {
            let mut file = &**self.handle(&host)?;
            file.seek(SeekFrom::Start(offset))?;
            file.write(buffer)?
        };
        if written != 0 {
            self.cache
                .borrow_mut()
                .dirty_data
                .insert(path.to_ascii_lowercase());
        }
        let after = info
            .end_of_file
            .max(offset + written as u64)
            .div_ceil(FATX_CLUSTER_SIZE)
            * FATX_CLUSTER_SIZE;
        self.update_usage(info.allocation_size, after.max(info.allocation_size));
        // A write changes no directory entry the index keys on; it only
        // refreshes the indexed host length, which a queued write has not
        // changed yet. `used_bytes` rescans after settling instead.
        if !behind {
            self.update_parent(&host, true)?;
        }
        self.touch(path, info.basic)?;
        Ok(written)
    }
    fn set_len(&mut self, path: &str, size: u64) -> Result<()> {
        let (host, info) = self.mutable_file(path)?;
        self.settle(&host)?;
        self.used_bytes()?;
        self.check_growth(info.allocation_size, size)?;
        self.handle(&host)?.set_len(size)?;
        self.cache
            .borrow_mut()
            .reservations
            .remove(&path.to_ascii_lowercase());
        self.cache
            .borrow_mut()
            .dirty_data
            .insert(path.to_ascii_lowercase());
        self.update_usage(
            info.allocation_size,
            size.div_ceil(FATX_CLUSTER_SIZE) * FATX_CLUSTER_SIZE,
        );
        self.update_parent(&host, true)?;
        self.touch(path, info.basic)
    }
    fn set_basic_info(&mut self, path: &str, mut basic: BasicInfo) -> Result<()> {
        let metadata = self.stat(path)?;
        if basic.attributes & !(FATX_ATTRIBUTES | ATTR_NORMAL) != 0
            || basic.is_directory() != metadata.is_directory()
        {
            return Err(Error::InvalidParameter);
        }
        basic.attributes &= FATX_ATTRIBUTES;
        self.store_basic(path, basic)
    }
    /// Replace both roots with staged empty directories before clearing any
    /// cached or pending metadata. A swap error rolls back the renames.
    /// Old trees are cleaned up separately, so an unreadable entry cannot
    /// cause partial deletion on a failed format.
    fn format(&mut self) -> Result<()> {
        // Land queued writes before their files move aside.
        self.settle_all();
        self.handles.clear();
        // Held throughout so no flusher stores a record mid-format.
        let mut written = self.written.lock();
        #[cfg(test)]
        if let Some(error) = self.next_format_error.take() {
            return Err(error);
        }
        let swaps = format::swap_roots(&self.format_roots, || {
            #[cfg(test)]
            if let Some(remaining) = self.format_error_after_renames.get() {
                if remaining == 0 {
                    self.format_error_after_renames.set(None);
                    return Err(Error::IoDeviceError);
                }
                self.format_error_after_renames.set(Some(remaining - 1));
            }
            Ok(())
        })?;
        if let Some(wb) = &self.write_behind {
            wb.clear_errors();
        }
        written.clear();
        *self.cache.borrow_mut() = Cache::default();
        drop(written);
        format::finish(&mut self.format_roots, swaps);
        Ok(())
    }
    /// The files named in `keep` (root files the volume shows) and their
    /// records move beside the volume (`.<root>-kept`), the volume is
    /// formatted, and they move back: renames, so a kept slot costs no
    /// copy. A file that cannot move aside is formatted with the rest; one
    /// that cannot move back is lost as a format would lose it, and said.
    fn format_keeping(&mut self, keep: &[String]) -> Result<Vec<String>> {
        if keep.is_empty() {
            return self.format().map(|()| Vec::new());
        }
        self.settle_all();
        self.handles.clear();
        let root_name = self.root.file_name().and_then(|n| n.to_str()).ok_or(Error::InvalidParameter)?.to_owned();
        let aside = self.root.parent().ok_or(Error::InvalidParameter)?.join(format!(".{root_name}-kept"));
        let _ = fs::remove_dir_all(&aside);
        let (disk, records) = (aside.join("disk"), aside.join("metadata"));
        fs::create_dir_all(&disk)?;
        let mut moved = Vec::new();
        for name in keep {
            if !visible_name(name) || name.contains('\\') {
                continue;
            }
            let from = self.root.join(name);
            if !from.is_file() || fs::rename(&from, disk.join(name)).is_err() {
                continue;
            }
            let record = record_path(&self.metadata_root, name);
            if record.is_file() {
                let to = record_path(&records, name);
                let placed = to.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| fs::rename(&record, &to));
                if placed.is_err() {
                    // Its times go with the format; the file reads with the host file's.
                    let _ = fs::remove_file(&record);
                }
            }
            moved.push(name.clone());
        }
        // Into the new empty volume, or back into the old one if the format
        // failed (which leaves the volume as it was).
        let formatted = self.format();
        let mut kept = Vec::new();
        for name in moved {
            let record = record_path(&records, &name);
            if record.is_file() {
                let to = record_path(&self.metadata_root, &name);
                if durable_create_dirs(to.parent().ok_or(Error::InvalidParameter)?).is_ok() {
                    let _ = fs::rename(&record, &to);
                }
            }
            match fs::rename(disk.join(&name), self.root.join(&name)) {
                Ok(()) => kept.push(name),
                Err(e) => eprintln!("vfs: {name} could not be kept across the format ({e}); the title copies it again"),
            }
        }
        let _ = sync_directory(&self.root);
        let _ = fs::remove_dir_all(&aside);
        // The volume changed behind the cached listings and usage.
        *self.cache.borrow_mut() = Cache::default();
        formatted.map(|()| kept)
    }
    /// The seed's root files, cloned (`crate::clone_or_copy`), each with its
    /// record when the seed has one. Subdirectories and names FATX cannot
    /// hold are skipped; a name already on the volume is a collision.
    fn seed(&mut self, seed: &Path) -> Result<usize> {
        self.settle_all();
        self.handles.clear();
        let records = seed.join("metadata");
        let mut placed = 0;
        let result = (|| -> Result<()> {
            for entry in fs::read_dir(seed.join("disk"))? {
                let entry = entry?;
                let name = entry.file_name();
                let Some(name) = name.to_str() else { continue };
                if !entry.file_type()?.is_file() || !visible_name(name) {
                    continue;
                }
                let target = self.root.join(name);
                if target.symlink_metadata().is_ok() {
                    return Err(Error::ObjectNameCollision);
                }
                crate::clone_or_copy(&entry.path(), &target)?;
                let record = record_path(&records, name);
                if record.is_file() {
                    let to = record_path(&self.metadata_root, name);
                    durable_create_dirs(to.parent().ok_or(Error::InvalidParameter)?)?;
                    crate::clone_or_copy(&record, &to)?;
                }
                placed += 1;
            }
            Ok(())
        })();
        // The volume changed behind the cached listings and usage.
        *self.cache.borrow_mut() = Cache::default();
        result.map(|()| placed)
    }
    /// The volume's files and records are cloned under `scratch`
    /// (`disk`, `metadata`), a second backend of the same volume is built
    /// on the clones and takes this one's place, and this one is kept whole
    /// in `guarded`. The real files are read once, by the clone, and never
    /// written: the real backend does no I/O until [`end_guard`].
    fn guard_writes(&mut self, scratch: &Path) -> Result<()> {
        if self.guarded.is_some() {
            return Err(Error::InvalidParameter);
        }
        // Queued data and pending write metadata land first, so the clone
        // is the volume as it is now.
        self.settle_all();
        self.handles.clear();
        self.written.flush(None)?;
        let scratch = std::path::absolute(scratch)?;
        let result = (|| -> Result<HostBackend> {
            clone_tree(&self.root, &scratch.join("disk"))?;
            clone_tree(&self.metadata_root, &scratch.join("metadata"))?;
            let copy = HostBackend::new(scratch.join("disk"), scratch.join("metadata"))?
                .with_volume(self.label.clone(), self.serial, self.capacity)
                .with_write_behind(self.write_behind.is_some());
            Ok(copy)
        })();
        let mut copy = match result {
            Ok(copy) => copy,
            Err(e) => {
                let _ = fs::remove_dir_all(&scratch);
                return Err(e);
            }
        };
        std::mem::swap(self, &mut copy);
        // `copy` is now the real backend.
        self.guarded = Some(Guarded {
            real: Box::new(copy),
            scratch,
        });
        Ok(())
    }
    fn end_guard(&mut self) {
        let Some(guarded) = self.guarded.take() else {
            return;
        };
        let Guarded { real, scratch } = guarded;
        // The copy's queued writes land before its directory goes.
        self.settle_all();
        self.handles.clear();
        let copy = std::mem::replace(self, *real);
        drop(copy);
        let _ = fs::remove_dir_all(&scratch);
    }
    fn remove(&mut self, path: &str) -> Result<()> {
        self.handles.clear();
        if path.is_empty() {
            return Err(Error::AccessDenied);
        }
        let host = self.resolve(path, false)?;
        self.settle(&host)?;
        let info = self.metadata(path, &host)?;
        if info.is_directory() && !self.read_directory(path)?.is_empty() {
            return Err(Error::DirectoryNotEmpty);
        }
        // The host entry goes first and the record after, for files as for
        // directories: a failed unlink or rmdir leaves both the durable
        // record and any pending write metadata in place. The pending entry
        // is dropped, under the lock a flusher stores with, only once the
        // host entry is gone, so no flusher stores the record again.
        let mut pending = self.written.lock();
        if info.is_directory() {
            self.remove_litter(&host)?;
            // ENOTEMPTY or another host error must preserve the directory's metadata.
            fs::remove_dir(&host)?;
            self.cache.borrow_mut().directories.remove(&host);
        } else {
            #[cfg(test)]
            if let Some(error) = self.next_unlink_error.take() {
                return Err(error);
            }
            fs::remove_file(&host)?;
        }
        pending.remove(&path.to_ascii_lowercase());
        drop(pending);
        self.cache
            .borrow_mut()
            .atimes
            .remove(&path.to_ascii_lowercase());
        self.cache
            .borrow_mut()
            .dirty_data
            .remove(&path.to_ascii_lowercase());
        self.update_usage(info.allocation_size, 0);
        self.cache
            .borrow_mut()
            .reservations
            .remove(&path.to_ascii_lowercase());
        self.update_parent(&host, false)?;
        // A record left by a failed retirement is never read: nothing is
        // there to describe, and creation clears it before a new entry.
        if let Err(error) = self.retire_metadata(path) {
            eprintln!("vfs: removed entry, but metadata cleanup failed: {error}");
        }
        if let Err(error) = sync_directory(host.parent().unwrap()) {
            eprintln!("vfs: removed entry, but parent directory sync failed: {error}");
        }
        Ok(())
    }
    fn flush(&mut self, path: &str) -> Result<()> {
        let host = self.resolve(path, false)?;
        // Durability as for a synchronous write: queued data lands first.
        self.settle(&host)?;
        self.flush_metadata(path)?;
        self.drop_handle(&host);
        if host.is_dir() {
            sync_directory(&host)?;
        } else {
            sync_file(&host)?;
        }
        #[cfg(test)]
        {
            self.cache.borrow_mut().data_syncs += 1;
        }
        self.cache
            .borrow_mut()
            .dirty_data
            .remove(&path.to_ascii_lowercase());
        Ok(())
    }
    fn cleanup(&mut self, path: &str, write_access: bool) -> Result<()> {
        if write_access
            || self
                .cache
                .borrow()
                .dirty_data
                .contains(&path.to_ascii_lowercase())
        {
            self.flush(path)?;
        } else {
            self.flush_metadata(path)?;
        }
        Ok(())
    }
    fn release_allocation(&mut self, path: &str, owner: u64) -> Result<()> {
        if !self
            .cache
            .borrow()
            .reservations
            .get(&path.to_ascii_lowercase())
            .is_some_and(|reservation| reservation.owner == owner)
        {
            return Ok(());
        }
        let info = self.stat(path)?;
        self.cache
            .borrow_mut()
            .reservations
            .remove(&path.to_ascii_lowercase());
        let after = if info.is_directory() {
            FATX_CLUSTER_SIZE
        } else {
            info.end_of_file.div_ceil(FATX_CLUSTER_SIZE) * FATX_CLUSTER_SIZE
        };
        self.update_usage(info.allocation_size, after);
        Ok(())
    }
    fn film_source(&mut self, path: &str) -> Result<Option<crate::FilmMapSource>> {
        self.host_file(path).map(|h| {
            Ok(crate::FilmMapSource::region(fs::File::open(h.path)?, h.offset))
        }).transpose()
    }
    fn host_file(&mut self, path: &str) -> Option<HostFile> {
        let host = self.resolve(path, false).ok()?;
        // An outside reader sees the bytes; a latched error stays for the
        // file's next operation.
        if let Some(wb) = &self.write_behind {
            drop(wb.wait_for(&host));
        }
        let meta = fs::metadata(&host).ok().filter(fs::Metadata::is_file)?;
        Some(HostFile {
            generation: None,
            path: host,
            offset: 0,
            len: meta.len(),
        })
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
            available_allocation_units: total
                .saturating_sub(self.used_bytes()? / FATX_CLUSTER_SIZE),
            maximum_component_name_length: FATX_MAX_NAME as u32,
        })
    }
}
impl Drop for HostBackend {
    fn drop(&mut self) {
        // Every queued write lands before the cleanups sync the files.
        // A latched error was logged when the write failed.
        self.settle_all();
        let paths: BTreeSet<_> = self
            .cache
            .borrow()
            .atimes
            .keys()
            .cloned()
            .chain(self.written.lock().keys().cloned())
            .chain(self.cache.borrow().dirty_data.iter().cloned())
            .collect();
        for path in paths {
            let _ = self.cleanup(&path, false);
        }
        // A process that ends under the guard leaves no copy behind.
        if let Some(guarded) = &self.guarded {
            let _ = fs::remove_dir_all(&guarded.scratch);
        }
    }
}

#[cfg(test)]
#[path = "host_write_behind_tests.rs"]
mod write_behind_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ATTR_HIDDEN;
    use std::sync::atomic::{AtomicU64, Ordering};
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "vfs-host-regression-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn backend(&self) -> HostBackend {
            HostBackend::new(self.0.join("root"), self.0.join("metadata")).unwrap()
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Records sit at the same paths as ever: lowercase components in hex,
    /// empty components skipped. A path asked for again, in any case of
    /// the map's key, is the one built the first time.
    #[test]
    fn record_paths_are_hex_components_built_once() {
        let root = Path::new("/meta");
        assert_eq!(
            record_path(root, "\\Saves\\\\Ab\u{e9}"),
            Path::new("/meta/7361766573/6162c3a9/record")
        );
        assert_eq!(record_path(root, ""), Path::new("/meta/record"));
        let paths = RecordPaths::default();
        for path in ["maps\\X.map", "MAPS\\x.map", "maps\\X.map"] {
            assert_eq!(paths.get(root, path), record_path(root, path));
        }
        assert_eq!(paths.0.borrow().len(), 2);
        for i in 0..RecordPaths::MAX + 1 {
            paths.get(root, &format!("f{i}"));
        }
        assert!(paths.0.borrow().len() <= RecordPaths::MAX);
        assert_eq!(paths.get(root, "maps\\X.map"), record_path(root, "maps\\x.map"));
    }

    /// A formatted volume's old tree is deleted without following links:
    /// the links go with it, their targets survive.
    #[test]
    fn format_never_follows_links_in_the_old_tree() {
        let temp = Temp::new();
        let mut backend = temp.backend();
        let outside = temp.0.join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("precious"), b"keep").unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, backend.root.join("dir-link")).unwrap();
            std::os::unix::fs::symlink(
                outside.join("precious"),
                backend.root.join("file-link"),
            )
            .unwrap();
        }
        backend.create("file", false, 0).unwrap();
        backend.format().unwrap();
        assert_eq!(fs::read_dir(&backend.root).unwrap().count(), 0);
        assert_eq!(
            fs::read(outside.join("precious")).unwrap(),
            b"keep",
            "no link was followed"
        );
    }

    #[test]
    fn writes_under_the_guard_never_reach_the_real_volume() {
        let temp = Temp::new();
        let mut backend = temp.backend();
        let read = |b: &mut HostBackend, path: &str| {
            let mut v = vec![0; 64];
            let got = b.read_at(path, 0, &mut v).unwrap();
            v.truncate(got);
            v
        };
        backend.create("profile", false, 0).unwrap();
        backend.write_at("profile", 0, b"player").unwrap();
        backend.flush("profile").unwrap();
        let real = temp.0.join("root").join("profile");
        let bytes = fs::read(&real).unwrap();
        let time = fs::metadata(&real).unwrap().modified().unwrap();
        let before = backend.stat("profile").unwrap();
        let scratch = temp.0.join("scratch");

        backend.guard_writes(&scratch).unwrap();
        assert_eq!(backend.guard_writes(&scratch), Err(Error::InvalidParameter));
        // The copy answers as the volume did.
        assert_eq!(read(&mut backend, "profile"), b"player");
        backend.write_at("profile", 0, b"FILM!!").unwrap();
        backend.create("checkpoint", false, 0).unwrap();
        backend.write_at("checkpoint", 0, b"made in the film").unwrap();
        backend.flush("profile").unwrap();
        // Later reads see the writes; the real volume does not.
        assert_eq!(read(&mut backend, "profile"), b"FILM!!");
        assert_eq!(read(&mut backend, "checkpoint"), b"made in the film");
        assert_eq!(fs::read(&real).unwrap(), bytes);
        assert_eq!(fs::metadata(&real).unwrap().modified().unwrap(), time);
        assert!(!temp.0.join("root").join("checkpoint").exists());
        assert!(scratch.exists());

        backend.end_guard();
        assert_eq!(read(&mut backend, "profile"), b"player");
        assert_eq!(backend.stat("checkpoint"), Err(Error::ObjectNameNotFound));
        let after = backend.stat("profile").unwrap();
        assert_eq!(after.basic.last_write_time, before.basic.last_write_time);
        assert_eq!(after.end_of_file, before.end_of_file);
        assert_eq!(fs::read(&real).unwrap(), bytes);
        assert_eq!(fs::metadata(&real).unwrap().modified().unwrap(), time);
        assert!(!scratch.exists());
        // A guard can be taken again, and a drop under it leaves no copy.
        backend.guard_writes(&scratch).unwrap();
        assert!(scratch.exists());
        drop(backend);
        assert!(!scratch.exists());
        assert_eq!(fs::read(&real).unwrap(), bytes);
    }

    #[test]
    fn kept_handles_never_write_into_a_replaced_file() {
        let temp = Temp::new();
        let mut backend = temp.backend();
        let read = |b: &mut HostBackend, path: &str, n: usize| {
            let mut v = vec![0; n];
            let got = b.read_at(path, 0, &mut v).unwrap();
            v.truncate(got);
            v
        };
        backend.create("a", false, 0).unwrap();
        backend.write_at("a", 0, b"one").unwrap();
        backend.write_at("a", 3, b"two").unwrap();
        assert_eq!(read(&mut backend, "a", 16), b"onetwo");
        // Removed and created again at the same path: a new, empty file.
        backend.remove("a").unwrap();
        backend.create("a", false, 0).unwrap();
        backend.write_at("a", 0, b"new").unwrap();
        assert_eq!(read(&mut backend, "a", 16), b"new");
        backend.set_len("a", 2).unwrap();
        assert_eq!(read(&mut backend, "a", 16), b"ne");
        // More files than kept handles: every write still lands.
        for i in 0..2 * MAX_HANDLES {
            let name = format!("f{i}");
            backend.create(&name, false, 0).unwrap();
            backend.write_at(&name, 0, name.as_bytes()).unwrap();
        }
        assert!(backend.handles.len() <= MAX_HANDLES);
        for i in 0..2 * MAX_HANDLES {
            let name = format!("f{i}");
            backend.write_at(&name, name.len() as u64, b"!").unwrap();
            assert_eq!(read(&mut backend, &name, 16), format!("{name}!").as_bytes());
        }
        // A flush lets go of the file.
        backend.flush("a").unwrap();
        assert!(!backend.handles.iter().any(|(p, _)| p.ends_with("a")));
    }

    #[test]
    fn initial_allocation_reserves_capacity_without_exposing_bytes() {
        let temp = Temp::new();
        let mut backend = temp.backend().with_volume("test", 1, 3 * FATX_CLUSTER_SIZE);
        backend
            .create_allocated("meta", false, 0, FATX_CLUSTER_SIZE + 1, 1)
            .unwrap();
        let info = backend.stat("meta").unwrap();
        assert_eq!(info.end_of_file, 0);
        assert_eq!(info.allocation_size, 2 * FATX_CLUSTER_SIZE);
        assert_eq!(backend.read_at("meta", 0, &mut [0; 1]), Ok(0));
        backend.create_allocated("other", false, 0, 1, 2).unwrap();
        assert_eq!(backend.volume_info().unwrap().available_allocation_units, 0);
        // Writes and EOF growth inside the reservation consume no more space.
        assert_eq!(backend.write_at("meta", 0, b"Name=synthetic"), Ok(14));
        assert_eq!(
            backend.stat("meta").unwrap().allocation_size,
            2 * FATX_CLUSTER_SIZE
        );
        assert_eq!(
            backend.create_allocated("failed", false, 0, 1, 3),
            Err(Error::DiskFull)
        );
        assert_eq!(backend.stat("failed"), Err(Error::ObjectNameNotFound));
        assert_eq!(
            backend.overwrite_allocated("meta", 3 * FATX_CLUSTER_SIZE, 4),
            Err(Error::DiskFull)
        );
        let mut data = [0; 14];
        assert_eq!(backend.read_at("meta", 0, &mut data), Ok(14));
        assert_eq!(&data, b"Name=synthetic");
        backend.set_len("meta", FATX_CLUSTER_SIZE + 1).unwrap();
        backend.cleanup("other", true).unwrap();
        backend.release_allocation("other", 2).unwrap();
        assert_eq!(backend.stat("other").unwrap().allocation_size, 0);
        assert_eq!(backend.volume_info().unwrap().available_allocation_units, 1);
        backend.cleanup("meta", true).unwrap();
        drop(backend);
        let mut backend = temp.backend().with_volume("test", 1, 3 * FATX_CLUSTER_SIZE);
        assert_eq!(
            backend.stat("meta").unwrap().end_of_file,
            FATX_CLUSTER_SIZE + 1
        );
        assert_eq!(backend.volume_info().unwrap().available_allocation_units, 1);
    }

    #[test]
    fn writes_keep_their_metadata_until_flush_close_or_drop() {
        let temp = Temp::new();
        let mut backend = temp.backend();
        // Nothing goes stale while this test counts stores.
        backend.set_stale(Duration::from_secs(3600));
        backend.create("data", false, 0).unwrap();
        backend.flush("data").unwrap();
        let mut basic = backend.stat("data").unwrap().basic;
        basic.attributes = 0;
        basic.last_write_time = Timestamp(125_911_584_000_000_000);
        backend.set_basic_info("data", basic).unwrap();
        let record = backend.metadata_path("data");
        let before = fs::read(&record).unwrap();
        let stores = backend.cache.borrow().metadata_stores;
        for i in 0..50u64 {
            assert_eq!(backend.write_at("data", i, b"x"), Ok(1));
        }
        backend.set_len("data", 64).unwrap();
        // No record was stored for any of them, but stat sees the change.
        assert_eq!(backend.cache.borrow().metadata_stores, stores);
        assert_eq!(fs::read(&record).unwrap(), before);
        let seen = backend.stat("data").unwrap().basic;
        assert!(seen.last_write_time > basic.last_write_time);
        assert_ne!(seen.attributes & ATTR_ARCHIVE, 0);
        // Flush stores it once.
        backend.flush("data").unwrap();
        assert_eq!(backend.cache.borrow().metadata_stores, stores + 1);
        assert_ne!(fs::read(&record).unwrap(), before);
        assert!(backend.pending_written() == 0);
        assert_eq!(backend.stat("data").unwrap().basic, seen);
        // Close (cleanup) stores what a later write left; so does drop.
        backend.write_at("data", 0, b"y").unwrap();
        backend.cleanup("data", false).unwrap();
        assert!(backend.pending_written() == 0);
        backend.write_at("data", 0, b"z").unwrap();
        let pending = backend.stat("data").unwrap().basic;
        drop(backend);
        let mut reopened = temp.backend();
        assert_eq!(
            reopened.stat("data").unwrap().basic.last_write_time,
            pending.last_write_time
        );
        // A removed file's pending metadata goes with it.
        reopened.write_at("data", 0, b"w").unwrap();
        reopened.remove("data").unwrap();
        assert!(reopened.pending_written() == 0);
    }

    #[test]
    fn write_metadata_pending_past_the_stale_window_is_stored_without_a_flush() {
        let temp = Temp::new();
        let mut backend = temp.backend();
        backend.set_stale(Duration::from_secs(3600));
        backend.create("data", false, 0).unwrap();
        backend.flush("data").unwrap();
        // An old record, so storing a write's times changes its bytes.
        let mut basic = backend.stat("data").unwrap().basic;
        basic.attributes = 0;
        basic.last_write_time = Timestamp(125_911_584_000_000_000);
        basic.change_time = basic.last_write_time;
        backend.set_basic_info("data", basic).unwrap();
        let record = backend.metadata_path("data");
        let old = fs::read(&record).unwrap();
        // The write path, when no flusher thread runs: with no window, the
        // write that makes the entry finds it stale and stores it.
        backend.written.flusher.store(false, Ordering::Relaxed);
        backend.set_stale(Duration::ZERO);
        backend.write_at("data", 0, b"x").unwrap();
        assert_eq!(backend.pending_written(), 0);
        assert_ne!(fs::read(&record).unwrap(), old, "stored by the write");
        backend.written.flusher.store(true, Ordering::Relaxed);
        // The flusher thread: an entry made under a long window, with no
        // write after the window shrinks, is stored by the thread alone.
        backend.set_basic_info("data", basic).unwrap();
        backend.set_stale(Duration::from_secs(3600));
        backend.write_at("data", 1, b"y").unwrap();
        assert_eq!(backend.pending_written(), 1);
        assert_eq!(fs::read(&record).unwrap(), old);
        backend.set_stale(Duration::from_millis(50));
        let deadline = Instant::now() + Duration::from_secs(10);
        while backend.pending_written() != 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(backend.pending_written(), 0, "the flusher stored it");
        assert_ne!(fs::read(&record).unwrap(), old);
    }

    /// `cargo test -p vfs --release bench_write_metadata -- --ignored --nocapture`:
    /// a write with its metadata pending against a write followed by the
    /// durable record store every write used to make.
    #[test]
    #[ignore = "manual benchmark: release mode"]
    fn bench_write_metadata() {
        let temp = Temp::new();
        let mut backend = temp.backend();
        backend.create("data", false, 0).unwrap();
        let n = 200u64;
        let t = Instant::now();
        for i in 0..n {
            backend.write_at("data", i * 512, &[1; 512]).unwrap();
        }
        let deferred = t.elapsed() / n as u32;
        let t = Instant::now();
        for i in 0..n {
            backend.write_at("data", i * 512, &[2; 512]).unwrap();
            let basic = backend.stat("data").unwrap().basic;
            backend.store_basic("data", basic).unwrap();
        }
        let stored = t.elapsed() / n as u32;
        eprintln!("write_at, metadata pending: {deferred:?}; stored every write: {stored:?}");
        assert!(deferred < stored);
    }

    #[test]
    fn repeated_reads_defer_atime_record_writes_until_flush() {
        let temp = Temp::new();
        let mut backend = temp.backend();
        backend.create("data", false, 0).unwrap();
        backend.write_at("data", 0, b"contents").unwrap();
        let mut basic = backend.stat("data").unwrap().basic;
        basic.last_access_time = Timestamp(125_911_584_000_000_000);
        backend.set_basic_info("data", basic).unwrap();
        let record = backend.metadata_path("data");
        let before = fs::read(&record).unwrap();
        for _ in 0..20 {
            assert_eq!(backend.read_at("DATA", 0, &mut [0]), Ok(1));
        }
        assert_eq!(fs::read(&record).unwrap(), before);
        assert!(backend.stat("data").unwrap().basic.last_access_time > basic.last_access_time);
        assert_eq!(backend.cache.borrow().atimes.len(), 1);
        backend.flush("data").unwrap();
        assert_ne!(fs::read(record).unwrap(), before);
        assert!(backend.cache.borrow().atimes.is_empty());
    }

    #[test]
    fn growth_and_volume_queries_reuse_usage_and_directory_indexes() {
        let temp = Temp::new();
        let mut backend = temp.backend();
        backend.create("data", false, 0).unwrap();
        backend.write_at("data", 0, b"x").unwrap();
        let (usage_scans, directory_scans) = {
            let cache = backend.cache.borrow();
            (cache.usage_scans, cache.directory_scans)
        };
        for n in 1..12 {
            backend
                .write_at("DATA", n * FATX_CLUSTER_SIZE, b"x")
                .unwrap();
            let volume = backend.volume_info().unwrap();
            assert_eq!(
                volume.total_allocation_units - volume.available_allocation_units,
                n + 1
            );
        }
        for n in 0..8 {
            let name = format!("extra{n}");
            backend.create(&name, false, 0).unwrap();
            backend.remove(&name).unwrap();
        }
        let cache = backend.cache.borrow();
        assert_eq!(cache.usage_scans, usage_scans);
        assert_eq!(cache.directory_scans, directory_scans);
        drop(cache);
        backend.set_len("data", 0).unwrap();
        assert_eq!(
            backend.volume_info().unwrap().available_allocation_units,
            backend.volume_info().unwrap().total_allocation_units
        );
        backend.remove("data").unwrap();
        backend.create("folder", true, 0).unwrap();
        let volume = backend.volume_info().unwrap();
        assert_eq!(
            volume.total_allocation_units - volume.available_allocation_units,
            1
        );
        backend.remove("folder").unwrap();
        let volume = backend.volume_info().unwrap();
        assert_eq!(
            volume.total_allocation_units,
            volume.available_allocation_units
        );
    }

    #[test]
    fn metadata_retirement_failure_after_unlink_leaves_an_orphan_recreation_clears() {
        let temp = Temp::new();
        let mut backend = temp.backend();
        backend.create("save", false, ATTR_HIDDEN).unwrap();
        backend.write_at("save", 0, b"payload").unwrap();
        let record = backend.metadata_path("save");
        let state = record.parent().unwrap();
        let moved = temp.0.join("old-state");
        fs::rename(state, &moved).unwrap();
        fs::write(state, b"blocked metadata directory").unwrap();
        // The file goes first; the record's retirement then fails, which is
        // logged, not an error: the remove happened.
        assert_eq!(backend.remove("save"), Ok(()));
        assert!(!backend.root.join("save").exists());
        fs::remove_file(state).unwrap();
        fs::rename(moved, state).unwrap();
        assert!(record.exists(), "an orphan record");
        backend.create("save", false, 0).unwrap();
        assert_eq!(backend.stat("save").unwrap().basic.attributes, ATTR_ARCHIVE);
        let bytes = fs::read(&record).unwrap();
        assert_eq!(bytes.len(), 40);
        assert_eq!(&bytes[..4], b"HVF1");
        assert!(!state.join("record.new").exists());
    }
    #[test]
    fn failed_directory_unlink_preserves_metadata_and_litter_cleanup_never_follows_links() {
        let temp = Temp::new();
        let mut backend = temp.backend();
        backend.create("folder", true, ATTR_HIDDEN).unwrap();
        let folder = backend.root.join("folder");
        fs::write(folder.join(".DS_Store"), b"finder").unwrap();
        fs::write(folder.join("unaddressable:"), b"keep").unwrap();
        let record = backend.metadata_path("folder");
        let before = fs::read(&record).unwrap();
        assert!(backend.read_directory("folder").unwrap().is_empty());
        assert_eq!(backend.remove("folder"), Err(Error::DirectoryNotEmpty));
        assert_eq!(fs::read(&record).unwrap(), before);
        assert_eq!(
            backend.stat("folder").unwrap().basic.attributes,
            ATTR_HIDDEN | ATTR_DIRECTORY
        );
        assert_eq!(fs::read(folder.join("unaddressable:")).unwrap(), b"keep");
        fs::remove_file(folder.join("unaddressable:")).unwrap();
        #[cfg(unix)]
        {
            let outside = temp.0.join("outside");
            fs::create_dir(&outside).unwrap();
            fs::write(outside.join("payload"), b"private").unwrap();
            std::os::unix::fs::symlink(&outside, folder.join("._link")).unwrap();
        }
        backend.remove("folder").unwrap();
        assert!(!folder.exists());
        assert!(!record.parent().unwrap().exists());
        #[cfg(unix)]
        assert_eq!(
            fs::read(temp.0.join("outside/payload")).unwrap(),
            b"private"
        );
    }

    #[test]
    fn read_only_cleanup_persists_atime_without_syncing_file_data_or_directories() {
        let temp = Temp::new();
        let mut backend = temp.backend();
        backend.create("file", false, 0).unwrap();
        backend.write_at("file", 0, b"data").unwrap();
        backend.flush("file").unwrap();
        backend.create("folder", true, 0).unwrap();
        let before = backend.cache.borrow().data_syncs;
        backend.cleanup("file", false).unwrap();
        backend.cleanup("folder", false).unwrap();
        assert_eq!(backend.cache.borrow().data_syncs, before);
        backend.read_at("file", 0, &mut [0]).unwrap();
        assert_eq!(backend.cache.borrow().atimes.len(), 1);
        backend.cleanup("file", false).unwrap();
        assert!(backend.cache.borrow().atimes.is_empty());
        assert_eq!(backend.cache.borrow().data_syncs, before);
        backend.cleanup("file", true).unwrap();
        assert_eq!(backend.cache.borrow().data_syncs, before + 1);
        backend.write_at("file", 0, b"x").unwrap();
        backend.cleanup("file", false).unwrap();
        assert_eq!(backend.cache.borrow().data_syncs, before + 2);
    }

    #[test]
    fn parent_sync_failure_does_not_turn_successful_create_into_an_error() {
        let temp = Temp::new();
        let mut backend = temp.backend();
        for (name, directory) in [("file", false), ("folder", true)] {
            backend
                .next_create_sync_error
                .set(Some(Error::IoDeviceError));
            assert_eq!(backend.create(name, directory, ATTR_HIDDEN), Ok(()));
            assert_eq!(backend.next_create_sync_error.get(), None);
            assert!(backend.root.join(name).exists());
            assert_eq!(backend.stat(name).unwrap().is_directory(), directory);
            assert!(backend.stat(name).unwrap().basic.attributes & ATTR_HIDDEN != 0);
            assert_eq!(
                backend.create(name, directory, 0),
                Err(Error::ObjectNameCollision)
            );
        }
        let volume = backend.volume_info().unwrap();
        assert_eq!(
            volume.total_allocation_units - volume.available_allocation_units,
            1
        );
    }

    #[test]
    fn a_failed_remove_keeps_the_writes_pending_metadata() {
        let temp = Temp::new();
        let mut backend = temp.backend();
        backend.set_stale(Duration::from_secs(3600));
        backend.create("data", false, 0).unwrap();
        backend.flush("data").unwrap();
        let mut basic = backend.stat("data").unwrap().basic;
        basic.attributes = 0;
        basic.last_write_time = Timestamp(125_911_584_000_000_000);
        backend.set_basic_info("data", basic).unwrap();
        backend.write_at("data", 0, b"x").unwrap();
        let written = backend.stat("data").unwrap().basic;
        assert!(written.last_write_time > basic.last_write_time);
        let record = fs::read(backend.metadata_path("data")).unwrap();
        // Unlink fails: the file, its durable record and the pending write
        // all stay.
        backend.next_unlink_error.set(Some(Error::AccessDenied));
        assert_eq!(backend.remove("data"), Err(Error::AccessDenied));
        assert!(backend.root.join("data").exists());
        assert_eq!(fs::read(backend.metadata_path("data")).unwrap(), record);
        assert_eq!(backend.pending_written(), 1);
        assert_eq!(backend.stat("data").unwrap().basic, written);
        // An exit right then (no drop, no flush) keeps the old record: the
        // reopened file has its old times, not host defaults.
        std::mem::forget(backend);
        let mut reopened = temp.backend();
        assert_eq!(reopened.stat("data").unwrap().basic, basic);
        // A remove that succeeds drops the entry and the record with the
        // file; a retirement that fails after the unlink only leaves an
        // orphan record, cleared when the name is created again.
        reopened.set_stale(Duration::from_secs(3600));
        reopened.write_at("data", 0, b"y").unwrap();
        assert_eq!(reopened.remove("data"), Ok(()));
        assert_eq!(reopened.pending_written(), 0);
        assert!(!reopened.metadata_path("data").exists());
        reopened.create("data", false, ATTR_HIDDEN).unwrap();
        reopened
            .next_metadata_retire_error
            .set(Some(Error::IoDeviceError));
        assert_eq!(reopened.remove("data"), Ok(()));
        assert!(!reopened.root.join("data").exists());
        assert!(reopened.metadata_path("data").exists(), "orphan");
        reopened.create("data", false, 0).unwrap();
        assert_eq!(
            reopened.stat("data").unwrap().basic.attributes,
            ATTR_ARCHIVE
        );
    }

    #[test]
    fn a_failed_format_keeps_pending_metadata() {
        let temp = Temp::new();
        let mut backend = temp.backend();
        backend.set_stale(Duration::from_secs(3600));
        backend.create("data", false, 0).unwrap();
        backend.write_at("data", 0, b"x").unwrap();
        assert_eq!(backend.pending_written(), 1);
        backend.next_format_error.set(Some(Error::IoDeviceError));
        assert_eq!(backend.format(), Err(Error::IoDeviceError));
        assert!(backend.root.join("data").exists());
        assert_eq!(backend.pending_written(), 1);
        backend.format().unwrap();
        assert_eq!(backend.pending_written(), 0);
        assert!(!backend.root.join("data").exists());
    }

    #[test]
    fn successive_formats_use_the_replacement_roots() {
        let temp = Temp::new();
        let mut backend = temp.backend();
        for _ in 0..2 {
            backend.create("data", false, ATTR_HIDDEN).unwrap();
            let record = backend.metadata_path("data");
            assert!(record.exists());
            backend.format().unwrap();
            assert_eq!(backend.stat("data"), Err(Error::ObjectNameNotFound));
            assert!(!record.exists());
        }
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_old_tree_does_not_fail_or_break_a_format() {
        use std::os::unix::fs::PermissionsExt;

        let temp = Temp::new();
        let mut backend = temp.backend().with_write_behind(false);
        backend.set_stale(Duration::from_secs(3600));
        backend.create("folder", true, 0).unwrap();
        backend.create("folder\\data", false, 0).unwrap();
        backend.write_at("folder\\data", 0, b"x").unwrap();
        assert_eq!(backend.pending_written(), 1);
        let folder = backend.root.join("folder");
        let permissions = fs::metadata(&folder).unwrap().permissions();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o000)).unwrap();
        // A privileged test process can still read a mode-000 directory.
        if fs::read_dir(&folder).is_ok() {
            fs::set_permissions(&folder, permissions).unwrap();
            return;
        }
        // The swap does not read the tree: the volume is emptied, the
        // unreadable old tree cannot be deleted and stays aside, out of
        // the guest's sight, until the next mount sweeps it.
        backend.format().unwrap();
        assert_eq!(
            backend.stat("folder\\data"),
            Err(Error::ObjectPathNotFound)
        );
        assert_eq!(backend.pending_written(), 0);
        let leftover = |prefix: &str| {
            fs::read_dir(&temp.0)
                .unwrap()
                .flatten()
                .filter(|e| e.file_name().to_str().is_some_and(|n| n.starts_with(prefix)))
                .count()
        };
        assert_eq!(leftover(".root.h2format-old-"), 1, "the old tree awaits deletion");
        // The unreadable folder moved aside with the old tree.
        let aside = fs::read_dir(&temp.0)
            .unwrap()
            .flatten()
            .find(|e| e.file_name().to_str().is_some_and(|n| n.starts_with(".root.h2format-old-")))
            .unwrap()
            .path()
            .join("folder");
        fs::set_permissions(&aside, permissions).unwrap();
        drop(backend);
        let _reopened = temp.backend();
        assert_eq!(leftover(".root.h2format-"), 0, "the mount swept it");
    }

    #[test]
    fn a_format_failing_partway_rolls_back_everything() {
        // Each root swaps with two renames (root aside, staged into place):
        // fail the format at every one of the four.
        for renames in 0..4 {
            let temp = Temp::new();
            let mut backend = temp.backend();
            backend.set_stale(Duration::from_secs(3600));
            for name in ["one", "two"] {
                backend.create(name, false, 0).unwrap();
                backend.write_at(name, 0, b"x").unwrap();
            }
            assert_eq!(backend.pending_written(), 2);
            backend.format_error_after_renames.set(Some(renames));
            assert_eq!(backend.format(), Err(Error::IoDeviceError));
            // Nothing moved: every file, its bytes and its pending metadata.
            for name in ["one", "two"] {
                assert_eq!(backend.read_at(name, 0, &mut [0]), Ok(1));
                let info = backend.stat(name).unwrap();
                assert_eq!(info.end_of_file, 1);
                assert_eq!(info.basic.attributes, ATTR_ARCHIVE);
            }
            assert_eq!(backend.pending_written(), 2);
            assert!(backend.cache.borrow().dirty_data.contains("one"));
            // The next, unfailed format empties the volume.
            backend.format().unwrap();
            assert_eq!(backend.stat("one"), Err(Error::ObjectNameNotFound));
            assert_eq!(backend.stat("two"), Err(Error::ObjectNameNotFound));
            assert_eq!(backend.pending_written(), 0);
        }
    }

    #[test]
    fn orphaned_directory_metadata_is_not_attached_to_recreated_directory() {
        let temp = Temp::new();
        let mut backend = temp.backend();
        backend.create("folder", true, ATTR_HIDDEN).unwrap();
        let record = backend.metadata_path("folder");
        backend
            .next_metadata_retire_error
            .set(Some(Error::IoDeviceError));
        assert_eq!(backend.remove("folder"), Ok(()));
        assert!(!backend.root.join("folder").exists());
        assert!(record.exists());
        backend
            .next_metadata_retire_error
            .set(Some(Error::IoDeviceError));
        assert_eq!(backend.create("folder", true, 0), Err(Error::IoDeviceError));
        assert!(!backend.root.join("folder").exists());
        backend.create("folder", true, 0).unwrap();
        assert_eq!(
            backend.stat("folder").unwrap().basic.attributes,
            ATTR_DIRECTORY
        );
    }
}

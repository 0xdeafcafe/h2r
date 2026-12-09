//! A read-only backend that serves some files with different contents.
//!
//! [`RewriteBackend`] wraps another backend. For a path the [`Rewrite`] wants,
//! it hands the rewrite the inner file as a [`Source`] and serves what comes
//! back ([`Rewritten`]): new contents whole, or an overlay over the
//! original whose unchanged ranges are read from the inner file by offset,
//! so a map of any size is rewritten holding only what changed. Its size
//! comes from `stat` and directory listings, its bytes from `read_at`. A
//! level's rewritten bytes can be evicted once its file objects close. The
//! shared resource maps stay available across level loads. Everything else
//! passes through. The inner backend is never written.
//!
//! The boot runner uses it to swap button-icon glyphs in the disc's font
//! files (`docs/platform/input/button-icons.md`) and to serve the package set's maps
//! (`docs/runtime/vfs/storage.md`, "Filesystem implementations").
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use content::patch::{Overlay, OverlayView, Source};

use crate::{
    Backend, DirectoryEntry, Error, FileSource, HostFile, Metadata, Result, SpliceBase,
    SplicedFile, VolumeInfo,
};

/// A directory enumeration can visit every map before the game opens one.
/// Retain only a bounded set of their rewritten payloads.
const MAP_CACHE_BYTES: u64 = 64 * 1024 * 1024;
/// A rewritten file holding at least this many bytes is written to the
/// spill directory ([`RewriteBackend::with_spill_dir`]) and served from a
/// read-only mapping of it, so its bytes are clean file-backed pages the OS
/// can drop, not heap.
const SPILL_MIN_BYTES: u64 = 1024 * 1024;
/// Spill files this old are removed when a spill directory is set.
const SPILL_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(14 * 24 * 3600);
static MAP_BYTES: mem_watch::Counter = mem_watch::Counter::new("assets.rewritten_map_cache_bytes");
static SHARED_MAP_BYTES: mem_watch::Counter =
    mem_watch::Counter::new("assets.rewritten_shared_map_cache_bytes");

fn shared_map(name: &str) -> bool {
    // Match the native renderer's fixed raw-resource selectors. Native map
    // opens request these alongside their level, including in multiplayer.
    ["mainmenu.map", "shared.map", "single_player_shared.map"]
        .iter()
        .any(|shared| name.eq_ignore_ascii_case(shared))
}

fn level_map(path: &str) -> bool {
    crate::map_override::is_map_path(path).is_some_and(|name| !shared_map(name))
}

/// What a rewrite serves for a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rewritten {
    /// New contents, whole.
    Whole(Vec<u8>),
    /// The original with an overlay over it: what the overlay does not
    /// hold is read from the original by offset, never copied.
    Over(Overlay),
}

impl Rewritten {
    /// The served length.
    pub fn len(&self) -> u64 {
        match self {
            Self::Whole(b) => b.len() as u64,
            Self::Over(o) => o.len(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Bytes held in memory.
    pub fn held(&self) -> u64 {
        match self {
            Self::Whole(b) => b.len() as u64,
            Self::Over(o) => o.held(),
        }
    }
    /// `next`, made over this one's output, as one result over this one's
    /// original.
    pub fn then(self, next: Rewritten) -> Rewritten {
        match (self, next) {
            (_, Self::Whole(b)) => Self::Whole(b),
            (Self::Whole(a), Self::Over(o)) => Self::Whole(o.materialise(a)),
            (Self::Over(a), Self::Over(b)) => Self::Over(a.then(&b)),
        }
    }
    /// The served bytes, from the whole original.
    pub fn materialise(self, original: &[u8]) -> Vec<u8> {
        match self {
            Self::Whole(b) => b,
            Self::Over(o) => o.materialise(original.to_vec()),
        }
    }
}

/// Decides which files change and produces their new contents.
pub trait Rewrite: Send {
    /// Whether `path` (root-relative, backslash-separated, any case) may be
    /// rewritten. Must be cheap: it runs on every `stat` and `read_at`.
    fn wants(&self, path: &str) -> bool;
    /// New contents for `path`, or `None` to serve `original` unchanged.
    /// A rewritten map can be requested again after its cached bytes are
    /// evicted, so rewriting the same input must produce the same bytes.
    fn rewrite(&mut self, path: &str, original: &[u8]) -> Option<Vec<u8>>;
    /// [`Rewrite::rewrite`] from the file's `source`, the original, which
    /// it reads as it needs; what the backend calls. The default reads the
    /// whole file and calls `rewrite`. A rewrite that changes part of a
    /// large file returns [`Rewritten::Over`], whose unchanged ranges stay
    /// in `source`.
    fn rewrite_streamed(
        &mut self,
        path: &str,
        source: &mut dyn Source,
    ) -> io::Result<Option<Rewritten>> {
        let original = source.read_all()?;
        Ok(self.rewrite(path, &original).map(Rewritten::Whole))
    }
}

/// No rewrite: wants nothing.
impl<R: Rewrite> Rewrite for Option<R> {
    fn wants(&self, path: &str) -> bool {
        self.as_ref().is_some_and(|r| r.wants(path))
    }
    fn rewrite(&mut self, path: &str, original: &[u8]) -> Option<Vec<u8>> {
        self.as_mut()?.rewrite(path, original)
    }
    fn rewrite_streamed(
        &mut self,
        path: &str,
        source: &mut dyn Source,
    ) -> io::Result<Option<Rewritten>> {
        match self {
            Some(r) => r.rewrite_streamed(path, source),
            None => Ok(None),
        }
    }
}

/// Two rewrites, the first's output the second's input. A file either
/// wants is rewritten; one neither changes is served unchanged.
pub struct Chain<A, B>(pub A, pub B);

impl<A: Rewrite, B: Rewrite> Rewrite for Chain<A, B> {
    fn wants(&self, path: &str) -> bool {
        self.0.wants(path) || self.1.wants(path)
    }
    fn rewrite(&mut self, path: &str, original: &[u8]) -> Option<Vec<u8>> {
        let first = if self.0.wants(path) {
            self.0.rewrite(path, original)
        } else {
            None
        };
        let input = first.as_deref().unwrap_or(original);
        let second = if self.1.wants(path) {
            self.1.rewrite(path, input)
        } else {
            None
        };
        second.or(first)
    }
    fn rewrite_streamed(
        &mut self,
        path: &str,
        source: &mut dyn Source,
    ) -> io::Result<Option<Rewritten>> {
        let first = if self.0.wants(path) {
            self.0.rewrite_streamed(path, source)?
        } else {
            None
        };
        if !self.1.wants(path) {
            return Ok(first);
        }
        let second = match &first {
            None => self.1.rewrite_streamed(path, source)?,
            Some(Rewritten::Whole(b)) => self.1.rewrite_streamed(path, &mut b.as_slice())?,
            Some(Rewritten::Over(o)) => self.1.rewrite_streamed(
                path,
                &mut OverlayView {
                    overlay: o,
                    base: source,
                },
            )?,
        };
        Ok(match (first, second) {
            (Some(a), Some(b)) => Some(a.then(b)),
            (a, b) => b.or(a),
        })
    }
}

/// The inner backend's file at `path` as a [`Source`], keeping the
/// backend's own error when a read fails.
struct InnerFile<'a, B> {
    inner: &'a mut B,
    path: &'a str,
    len: u64,
    failed: Option<Error>,
    /// The inner file's host bytes' name ([`Source::identity`]), when it is
    /// one region of a host file.
    identity: Option<String>,
}

impl<B: Backend> Source for InnerFile<'_, B> {
    fn size(&self) -> u64 {
        self.len
    }
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.len.saturating_sub(offset).min(buf.len() as u64) as usize;
        if n == 0 {
            return Ok(0);
        }
        self.inner.read_at(self.path, offset, &mut buf[..n]).map_err(|e| {
            self.failed = Some(e);
            io::Error::other(format!("{e:?}"))
        })
    }
    fn identity(&self) -> Option<String> {
        self.identity.clone()
    }
}

/// The identity of the inner file at `path`, `len` bytes long, when the
/// inner backend serves it as that many bytes of one host file.
fn inner_identity<B: Backend>(inner: &mut B, path: &str, len: u64) -> Option<String> {
    let file = inner.host_file(path)?;
    (file.len == len).then(|| content::patch::host_identity(&file.path, file.offset, file.len))?
}

fn io_error(e: io::Error) -> Error {
    match e.kind() {
        io::ErrorKind::UnexpectedEof => Error::FileCorrupt,
        _ => e.into(),
    }
}

/// A rewritten file as served.
#[derive(Clone)]
enum Served {
    Bytes(Arc<[u8]>),
    /// An overlay over the inner file, which is `base_len` bytes; `id`
    /// names the served bytes for a film's stamp.
    Over {
        overlay: Arc<Overlay>,
        base_len: u64,
        id: content::MapId,
    },
    /// The whole served file in a spill file, read through a read-only
    /// mapping: no heap holds it.
    Mapped(Arc<Spilled>),
}

/// A rewritten file as a spill file and its mapping.
struct Spilled {
    map: memmap2::Mmap,
    path: PathBuf,
    /// How the served bytes are named, for a film's stamp.
    name: SpilledName,
}

enum SpilledName {
    /// The hash of whole new bytes.
    Bytes(content_hash::Sha256),
    /// An overlay's id.
    Over(content::MapId),
}

impl Spilled {
    fn host_file(&self) -> HostFile {
        HostFile {
            generation: None,
            path: self.path.clone(),
            offset: 0,
            len: self.map.len() as u64,
        }
    }
}

/// `file` in `dir` as a read-only mapping, written first by `fill` when it
/// is not there with `len` bytes. The name is the hash of the inputs, so a
/// file that is there holds the same bytes.
fn spill_file(
    dir: &Path,
    file: &str,
    len: u64,
    fill: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<(memmap2::Mmap, PathBuf)> {
    let path = dir.join(file);
    let there = std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() == len);
    if !there {
        std::fs::create_dir_all(dir)?;
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp = dir.join(format!(".{file}.{}.{n}.tmp", std::process::id()));
        let done = File::create_new(&tmp).and_then(|mut f| {
            fill(&mut f)?;
            f.flush()
        });
        let done = done.and_then(|()| std::fs::rename(&tmp, &path));
        if let Err(e) = done {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
    }
    let map = crate::disc::map_immutable(&File::open(&path)?)?;
    if map.len() as u64 != len {
        return Err(io::Error::other("spill file has the wrong length"));
    }
    Ok((map, path))
}

/// Removes files in `dir` older than [`SPILL_MAX_AGE`] (stale temporaries too).
fn prune_spill_dir(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > SPILL_MAX_AGE);
        if old {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

impl Served {
    fn len(&self) -> u64 {
        match self {
            Self::Bytes(b) => b.len() as u64,
            Self::Over { overlay, .. } => overlay.len(),
            Self::Mapped(m) => m.map.len() as u64,
        }
    }
    fn held(&self) -> u64 {
        match self {
            Self::Bytes(b) => b.len() as u64,
            Self::Over { overlay, .. } => overlay.held(),
            // File-backed pages, not heap.
            Self::Mapped(_) => 0,
        }
    }
}

/// A name for an overlay's bytes over the inner file at `path`.
fn overlay_id(path: &str, base_len: u64, overlay: &Overlay) -> content::MapId {
    let mut h = content_hash::Hasher::default();
    h.update(b"H2 rewrite overlay v1\0");
    h.update(path.to_ascii_lowercase().as_bytes());
    for v in [base_len, overlay.base_visible(), overlay.len()] {
        h.update(&v.to_le_bytes());
    }
    for r in overlay.runs() {
        h.update(&r.offset.to_le_bytes());
        h.update(&(r.bytes.len() as u64).to_le_bytes());
        h.update(&r.bytes);
    }
    content::MapId(h.finish().0)
}

enum Cached {
    Unchanged,
    Served(Served),
    /// Retain the directory listing size without rebuilding an idle map.
    Evicted(u64),
}

struct Entry {
    contents: Cached,
    last_use: u64,
}

pub struct RewriteBackend<B, R> {
    inner: B,
    rewrite: R,
    /// By lowercase path, including declined files so they are asked once.
    files: HashMap<String, Entry>,
    open_maps: HashMap<String, usize>,
    access: u64,
    map_bytes: mem_watch::Gauge,
    shared_map_bytes: mem_watch::Gauge,
    map_byte_limit: u64,
    /// Where large rewritten files are written and mapped from.
    spill_dir: Option<PathBuf>,
    /// [`SPILL_MIN_BYTES`], unless a test narrows it.
    spill_min_bytes: u64,
}

impl<B: Backend, R: Rewrite> RewriteBackend<B, R> {
    pub fn new(inner: B, rewrite: R) -> Self {
        Self {
            inner,
            rewrite,
            files: HashMap::new(),
            open_maps: HashMap::new(),
            access: 0,
            map_bytes: MAP_BYTES.track(0),
            shared_map_bytes: SHARED_MAP_BYTES.track(0),
            map_byte_limit: MAP_CACHE_BYTES,
            spill_dir: None,
            spill_min_bytes: SPILL_MIN_BYTES,
        }
    }

    /// Keep each rewritten file holding [`SPILL_MIN_BYTES`] or more in
    /// `dir`, one file per hash of its bytes (or of the overlay and the
    /// inner file it lies over), served from a read-only mapping: clean
    /// file-backed pages the OS can drop, no heap. A rewrite served again,
    /// in this run or the next, finds its file there. Without a directory,
    /// or when the file cannot be written, the bytes are held in memory.
    pub fn with_spill_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        let dir = dir.into();
        prune_spill_dir(&dir);
        self.spill_dir = Some(dir);
        self
    }

    /// `rewritten` served from a spill file, or handed back to be held in
    /// memory. `identity` is the inner file's ([`inner_identity`]), which
    /// names an overlay's file.
    fn spill(
        spill_dir: Option<&Path>,
        spill_min_bytes: u64,
        path: &str,
        base_len: u64,
        identity: Option<&str>,
        inner: &mut B,
        rewritten: Rewritten,
    ) -> std::result::Result<Served, Rewritten> {
        let Some(dir) = spill_dir else { return Err(rewritten) };
        if rewritten.held() < spill_min_bytes {
            return Err(rewritten);
        }
        let done = match &rewritten {
            Rewritten::Whole(bytes) => {
                let sha = content_hash::Sha256::of(bytes);
                spill_file(dir, &format!("{sha}.bin"), bytes.len() as u64, |f| f.write_all(bytes))
                    .map(|(map, path)| Spilled { map, path, name: SpilledName::Bytes(sha) })
            }
            Rewritten::Over(overlay) => {
                // Only an inner file with an identity names the file.
                let Some(identity) = identity else { return Err(rewritten) };
                let id = overlay_id(path, base_len, overlay);
                let mut h = content_hash::Hasher::default();
                h.update(&id.0);
                h.update(identity.as_bytes());
                let name = h.finish();
                spill_file(dir, &format!("{name}.bin"), overlay.len(), |f| {
                    let mut source = InnerFile {
                        inner,
                        path,
                        len: base_len,
                        failed: None,
                        identity: None,
                    };
                    let mut at = 0u64;
                    let mut chunk = vec![0u8; 1 << 20];
                    while at < overlay.len() {
                        let n = overlay.read_at(&mut source, at, &mut chunk)?;
                        if n == 0 {
                            return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
                        }
                        f.write_all(&chunk[..n])?;
                        at += n as u64;
                    }
                    Ok(())
                })
                .map(|(map, path)| Spilled { map, path, name: SpilledName::Over(id) })
            }
        };
        match done {
            Ok(spilled) => Ok(Served::Mapped(Arc::new(spilled))),
            Err(e) => {
                eprintln!(
                    "vfs: {path}: could not keep the rewritten file in {} ({e}); it stays in memory",
                    dir.display()
                );
                Err(rewritten)
            }
        }
    }

    /// The rewritten contents of `path`, loading it when there is no cached
    /// payload. `None` when the file is served from the inner backend.
    fn rewritten(&mut self, path: &str) -> Result<Option<Served>> {
        if path.is_empty() || !self.rewrite.wants(path) {
            return Ok(None);
        }
        let key = path.to_ascii_lowercase();
        let map_name = crate::map_override::is_map_path(path);
        let level = map_name.is_some_and(|name| !shared_map(name));
        self.access += 1;
        if self
            .files
            .get(&key)
            .is_none_or(|entry| matches!(&entry.contents, Cached::Evicted(_)))
        {
            let _scope = mem_watch::scope(if map_name.is_some() {
                "assets.map_rewrite"
            } else {
                "assets.file_rewrite"
            });
            let meta = self.inner.stat(path)?;
            let mut inner_id = None;
            let new = if meta.is_directory() {
                None
            } else {
                let identity = inner_identity(&mut self.inner, path, meta.end_of_file);
                inner_id = identity.clone();
                let mut source = InnerFile {
                    inner: &mut self.inner,
                    path,
                    len: meta.end_of_file,
                    failed: None,
                    identity,
                };
                let done = self.rewrite.rewrite_streamed(path, &mut source);
                if let Some(e) = source.failed {
                    return Err(e);
                }
                done.map_err(io_error)?
            };
            let contents = match new {
                Some(rewritten) => {
                    let served = match Self::spill(
                        self.spill_dir.as_deref(),
                        self.spill_min_bytes,
                        path,
                        meta.end_of_file,
                        inner_id.as_deref(),
                        &mut self.inner,
                        rewritten,
                    ) {
                        Ok(served) => served,
                        Err(Rewritten::Whole(bytes)) => Served::Bytes(Arc::from(bytes)),
                        Err(Rewritten::Over(overlay)) => Served::Over {
                            id: overlay_id(path, meta.end_of_file, &overlay),
                            overlay: Arc::new(overlay),
                            base_len: meta.end_of_file,
                        },
                    };
                    let held = served.held();
                    if level {
                        self.map_bytes.set(self.map_bytes.get() + held);
                    } else if map_name.is_some() {
                        self.shared_map_bytes
                            .set(self.shared_map_bytes.get() + held);
                    }
                    Cached::Served(served)
                }
                None => Cached::Unchanged,
            };
            self.files.insert(
                key.clone(),
                Entry {
                    contents,
                    last_use: self.access,
                },
            );
            if level {
                self.trim_maps(Some(&key));
            }
        }
        let entry = self.files.get_mut(&key).expect("rewrite is cached");
        entry.last_use = self.access;
        match &entry.contents {
            Cached::Served(served) => Ok(Some(served.clone())),
            Cached::Unchanged => Ok(None),
            Cached::Evicted(_) => unreachable!("the current entry is retained"),
        }
    }

    /// Keep open files and the payload serving the current lookup. Trim
    /// idle maps when a file closes or a payload is added.
    fn trim_maps(&mut self, current: Option<&str>) {
        while self.map_bytes.get() > self.map_byte_limit {
            let Some((_, entry)) = self
                .files
                .iter_mut()
                .filter(|(key, entry)| {
                    current != Some(key.as_str())
                        && level_map(key)
                        && !self.open_maps.contains_key(key.as_str())
                        && matches!(&entry.contents, Cached::Served(_))
                })
                .min_by_key(|(_, entry)| entry.last_use)
            else {
                break;
            };
            let Cached::Served(served) = &entry.contents else {
                unreachable!("the eviction candidate is served");
            };
            let (len, held) = (served.len(), served.held());
            entry.contents = Cached::Evicted(len);
            self.map_bytes.set(self.map_bytes.get() - held);
        }
    }

    fn rewritten_size(&mut self, path: &str) -> Result<Option<u64>> {
        if !self.rewrite.wants(path) {
            return Ok(None);
        }
        let evicted_size = self
            .files
            .get(&path.to_ascii_lowercase())
            .and_then(|entry| match &entry.contents {
                Cached::Evicted(len) => Some(*len),
                _ => None,
            });
        if evicted_size.is_some() {
            return Ok(evicted_size);
        }
        let size = self.rewritten(path)?.map(|served| served.len());
        self.trim_maps(None);
        Ok(size)
    }

    fn resize(meta: &mut Metadata, len: u64) {
        let unit = xiso::SECTOR;
        meta.end_of_file = len;
        meta.allocation_size = len.div_ceil(unit) * unit;
    }
}

impl<B: Backend, R: Rewrite> Backend for RewriteBackend<B, R> {
    fn snapshot_map_bindings(&self) -> std::result::Result<Vec<(String, String)>, crate::StateError> {
        self.inner.snapshot_map_bindings()
    }

    fn opened(&mut self, path: &str) {
        if level_map(path) {
            *self.open_maps.entry(path.to_ascii_lowercase()).or_default() += 1;
        }
        self.inner.opened(path)
    }
    fn closed(&mut self, path: &str) {
        let key = path.to_ascii_lowercase();
        if let Some(count) = self.open_maps.get_mut(&key) {
            *count -= 1;
            if *count == 0 {
                self.open_maps.remove(&key);
                self.trim_maps(None);
            }
        }
        self.inner.closed(path)
    }
    fn rescan(&mut self) {
        self.inner.rescan()
    }
    fn resolves_on_use(&mut self, path: &str) -> bool {
        self.inner.resolves_on_use(path)
    }
    fn map_changed(&mut self, path: &str) -> bool {
        self.inner.map_changed(path)
    }
    fn film_source(&mut self, path: &str) -> Result<Option<crate::FilmMapSource>> {
        match self.rewritten(path)? {
            Some(Served::Bytes(bytes)) => Ok(Some(crate::FilmMapSource::memory(bytes))),
            Some(Served::Mapped(spilled)) => Ok(Some(crate::FilmMapSource::region(
                File::open(&spilled.path)?,
                0,
            ))),
            Some(Served::Over {
                overlay,
                base_len,
                id,
            }) => Ok(self
                .inner
                .film_source(path)?
                .map(|base| crate::FilmMapSource::overlay(base, base_len, overlay, id))),
            None => self.inner.film_source(path),
        }
    }
    fn map_ranges(&mut self, path: &str) -> Option<Vec<(u64, u64)>> {
        if self.rewritten_size(path).ok().flatten().is_some() {
            None
        } else {
            self.inner.map_ranges(path)
        }
    }
    fn map_id(&mut self, path: &str) -> Option<content::MapId> {
        self.inner.map_id(path)
    }
    fn read_only(&self) -> bool {
        true
    }
    fn stat(&mut self, path: &str) -> Result<Metadata> {
        let mut meta = self.inner.stat(path)?;
        if let Some(len) = self.rewritten_size(path)? {
            Self::resize(&mut meta, len);
        }
        Ok(meta)
    }
    fn read_directory(&mut self, path: &str) -> Result<Vec<DirectoryEntry>> {
        let mut entries = self.inner.read_directory(path)?;
        for e in &mut entries {
            if e.metadata.is_directory() {
                continue;
            }
            let child = if path.is_empty() {
                e.name.clone()
            } else {
                format!("{path}\\{}", e.name)
            };
            if let Some(len) = self.rewritten_size(&child)? {
                Self::resize(&mut e.metadata, len);
            }
        }
        Ok(entries)
    }
    fn read_at(&mut self, path: &str, offset: u64, buffer: &mut [u8]) -> Result<usize> {
        match self.rewritten(path)? {
            None => self.inner.read_at(path, offset, buffer),
            Some(Served::Bytes(bytes)) => {
                let start = usize::try_from(offset)
                    .unwrap_or(usize::MAX)
                    .min(bytes.len());
                let n = (bytes.len() - start).min(buffer.len());
                buffer[..n].copy_from_slice(&bytes[start..start + n]);
                Ok(n)
            }
            Some(Served::Mapped(spilled)) => {
                let bytes: &[u8] = &spilled.map;
                let start = usize::try_from(offset)
                    .unwrap_or(usize::MAX)
                    .min(bytes.len());
                let n = (bytes.len() - start).min(buffer.len());
                buffer[..n].copy_from_slice(&bytes[start..start + n]);
                Ok(n)
            }
            Some(Served::Over {
                overlay, base_len, ..
            }) => {
                let mut source = InnerFile {
                    inner: &mut self.inner,
                    path,
                    len: base_len,
                    failed: None,
                    identity: None,
                };
                let done = overlay.read_at(&mut source, offset, buffer);
                if let Some(e) = source.failed {
                    return Err(e);
                }
                done.map_err(io_error)
            }
        }
    }
    fn volume_info(&mut self) -> Result<VolumeInfo> {
        self.inner.volume_info()
    }
    /// The inner file's identity and what this rewrite made of it: the
    /// overlay's id, or the hash of whole new bytes.
    fn identity(&mut self, path: &str) -> Option<String> {
        if !self.rewrite.wants(path) {
            return self.inner.identity(path);
        }
        let inner = self.inner.identity(path);
        match self.rewritten(path).ok()? {
            None => inner.map(|i| format!("{i} unchanged")),
            Some(Served::Over { id, .. }) => Some(format!("{} over {id}", inner?)),
            Some(Served::Bytes(bytes)) => Some(format!("bytes {}", content_hash::Sha256::of(&bytes))),
            Some(Served::Mapped(spilled)) => match &spilled.name {
                SpilledName::Bytes(sha) => Some(format!("bytes {sha}")),
                SpilledName::Over(id) => Some(format!("{} over {id}", inner?)),
            },
        }
    }
    /// The inner file's host bytes, unless this file may be rewritten.
    fn host_file(&mut self, path: &str) -> Option<HostFile> {
        if self.rewrite.wants(path) {
            return None;
        }
        self.inner.host_file(path)
    }
    /// A rewritten file's bytes in memory, or the inner file's region (a
    /// host file's, or the browser disc's shared reader's) with the overlay
    /// over it. An overlay over an inner file that is neither has no source
    /// outside the VFS.
    fn file_source(&mut self, path: &str) -> Option<FileSource> {
        match self.rewritten(path).ok()? {
            Some(Served::Bytes(bytes)) => Some(FileSource::Memory(bytes)),
            Some(Served::Mapped(spilled)) => Some(FileSource::Host(spilled.host_file())),
            Some(Served::Over { overlay, .. }) => Some(FileSource::Spliced(SplicedFile {
                base: SpliceBase::of(self.inner.file_source(path)?)?,
                overlay,
            })),
            None => self.inner.file_source(path),
        }
    }
    fn create(&mut self, _path: &str, _directory: bool, _attributes: u32) -> Result<()> {
        Err(Error::MediaWriteProtected)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ATTR_DIRECTORY, ATTR_READONLY, BasicInfo};

    /// Files by path; `fonts` and the root are directories.
    struct Mem {
        files: Vec<(&'static str, Vec<u8>)>,
        reads: usize,
    }
    fn meta(len: u64, dir: bool) -> Metadata {
        Metadata {
            basic: BasicInfo {
                attributes: ATTR_READONLY | if dir { ATTR_DIRECTORY } else { 0 },
                ..Default::default()
            },
            end_of_file: len,
            allocation_size: len,
        }
    }
    impl Backend for Mem {
        fn read_only(&self) -> bool {
            true
        }
        fn stat(&mut self, path: &str) -> Result<Metadata> {
            if path.is_empty() || path.eq_ignore_ascii_case("fonts") || path.eq_ignore_ascii_case("maps")
            {
                return Ok(meta(0, true));
            }
            self.files
                .iter()
                .find(|f| f.0.eq_ignore_ascii_case(path))
                .map(|f| meta(f.1.len() as u64, false))
                .ok_or(Error::ObjectNameNotFound)
        }
        fn read_directory(&mut self, path: &str) -> Result<Vec<DirectoryEntry>> {
            Ok(self
                .files
                .iter()
                .filter_map(|(p, d)| {
                    let name = p.strip_prefix(path)?.strip_prefix('\\')?;
                    Some(DirectoryEntry {
                        name: name.to_owned(),
                        metadata: meta(d.len() as u64, false),
                    })
                })
                .collect())
        }
        fn read_at(&mut self, path: &str, offset: u64, buffer: &mut [u8]) -> Result<usize> {
            self.reads += 1;
            let f = self
                .files
                .iter()
                .find(|f| f.0.eq_ignore_ascii_case(path))
                .ok_or(Error::ObjectNameNotFound)?;
            // Short reads, to exercise the loop.
            let start = (offset as usize).min(f.1.len());
            let n = (f.1.len() - start).min(buffer.len()).min(3);
            buffer[..n].copy_from_slice(&f.1[start..start + n]);
            Ok(n)
        }
        fn volume_info(&mut self) -> Result<VolumeInfo> {
            Err(Error::InvalidParameter)
        }
    }

    /// Doubles files under `fonts\` except `.txt`; declines ones starting with `!`.
    struct Double(usize);
    impl Rewrite for Double {
        fn wants(&self, path: &str) -> bool {
            let p = path.to_ascii_lowercase();
            p.starts_with("fonts\\") && !p.ends_with(".txt")
        }
        fn rewrite(&mut self, _path: &str, original: &[u8]) -> Option<Vec<u8>> {
            self.0 += 1;
            (original.first() != Some(&b'!')).then(|| [original, original].concat())
        }
    }

    fn backend() -> RewriteBackend<Mem, Double> {
        let files = vec![
            ("fonts\\a", b"abcdefg".to_vec()),
            ("fonts\\table.txt", b"a\r\n".to_vec()),
            ("fonts\\no", b"!keep".to_vec()),
            ("other", b"xyz".to_vec()),
        ];
        RewriteBackend::new(Mem { files, reads: 0 }, Double(0))
    }
    fn read_all(b: &mut impl Backend, path: &str) -> Vec<u8> {
        let mut out = Vec::new();
        let mut buf = [0u8; 5];
        loop {
            match b.read_at(path, out.len() as u64, &mut buf).unwrap() {
                0 => return out,
                n => out.extend_from_slice(&buf[..n]),
            }
        }
    }

    #[test]
    fn wanted_file_is_served_rewritten_with_its_new_size() {
        let mut b = backend();
        assert_eq!(b.stat("FONTS\\A").unwrap().end_of_file, 14);
        assert_eq!(read_all(&mut b, "fonts\\a"), b"abcdefgabcdefg");
        // Past the end, and a read spanning the end.
        let mut buf = [0u8; 8];
        assert_eq!(b.read_at("fonts\\a", 14, &mut buf).unwrap(), 0);
        assert_eq!(b.read_at("fonts\\a", u64::MAX, &mut buf).unwrap(), 0);
        assert_eq!(b.read_at("fonts\\a", 10, &mut buf).unwrap(), 4);
        assert_eq!(&buf[..4], b"defg");
        // Rewritten once, however many stats and reads follow.
        assert_eq!(b.rewrite.0, 1);
    }

    #[test]
    fn other_files_pass_through_untouched() {
        let mut b = backend();
        assert_eq!(read_all(&mut b, "other"), b"xyz");
        assert_eq!(read_all(&mut b, "fonts\\table.txt"), b"a\r\n");
        assert_eq!(b.stat("other").unwrap().end_of_file, 3);
        assert_eq!(b.rewrite.0, 0);
        assert!(b.files.is_empty());
    }

    #[test]
    fn declined_file_is_served_from_the_inner_backend_and_asked_once() {
        let mut b = backend();
        assert_eq!(b.stat("fonts\\no").unwrap().end_of_file, 5);
        assert_eq!(read_all(&mut b, "fonts\\no"), b"!keep");
        assert_eq!(read_all(&mut b, "fonts\\no"), b"!keep");
        assert_eq!(b.rewrite.0, 1);
    }

    #[test]
    fn directory_listing_reports_rewritten_sizes() {
        let mut b = backend();
        let sizes: Vec<(String, u64)> = b
            .read_directory("fonts")
            .unwrap()
            .into_iter()
            .map(|e| (e.name, e.metadata.end_of_file))
            .collect();
        assert_eq!(
            sizes,
            [
                ("a".to_owned(), 14),
                ("table.txt".to_owned(), 3),
                ("no".to_owned(), 5)
            ]
        );
    }

    #[derive(Default)]
    struct Maps(usize);
    impl Rewrite for Maps {
        fn wants(&self, path: &str) -> bool {
            crate::map_override::is_map_path(path).is_some()
        }
        fn rewrite(&mut self, _path: &str, original: &[u8]) -> Option<Vec<u8>> {
            self.0 += 1;
            Some([original, original].concat())
        }
    }

    const MAP_A: &str = "maps\\a.map";
    const MAP_B: &str = "maps\\b.map";

    fn map_backend() -> RewriteBackend<Mem, Maps> {
        let files = vec![(MAP_A, b"ab".to_vec()), (MAP_B, b"cd".to_vec())];
        let mut backend = RewriteBackend::new(Mem { files, reads: 0 }, Maps::default());
        backend.map_byte_limit = 4;
        backend
    }

    #[test]
    fn directory_listing_remembers_evicted_sizes_without_retaining_the_maps() {
        let mut backend = map_backend();
        for _ in 0..2 {
            let sizes: Vec<_> = backend
                .read_directory("maps")
                .unwrap()
                .into_iter()
                .map(|e| e.metadata.end_of_file)
                .collect();
            assert_eq!(sizes, [4, 4]);
            assert_eq!(backend.map_bytes.get(), 4);
        }
        assert_eq!(backend.stat(MAP_A).unwrap().end_of_file, 4);
        assert_eq!(backend.rewrite.0, 2);
        assert_eq!(read_all(&mut backend, MAP_A), b"abab");
        assert_eq!(backend.rewrite.0, 3);
        assert_eq!(backend.map_bytes.get(), 4);
    }

    #[test]
    fn an_oversized_listing_payload_is_released_after_reported() {
        let mut backend = map_backend();
        backend.map_byte_limit = 3;
        let entries = backend.read_directory("maps").unwrap();
        assert!(entries.iter().all(|e| e.metadata.end_of_file == 4));
        assert_eq!(backend.map_bytes.get(), 0);
    }

    #[test]
    fn shared_resources_do_not_displace_a_level() {
        let mut backend = map_backend();
        let shared = "maps\\mainmenu.map";
        backend.inner.files.push((shared, b"ef".to_vec()));

        assert_eq!(read_all(&mut backend, MAP_A), b"abab");
        assert_eq!(read_all(&mut backend, shared), b"efef");
        assert_eq!(read_all(&mut backend, MAP_A), b"abab");
        assert_eq!(backend.rewrite.0, 2);
        assert_eq!(backend.map_bytes.get(), 4);
        assert_eq!(backend.shared_map_bytes.get(), 4);
    }

    #[test]
    fn eviction_releases_the_backend_owner_after_the_last_file_object_closes() {
        let mut backend = map_backend();
        let Some(FileSource::Memory(first)) = backend.file_source(MAP_A) else {
            panic!("the first map has no rewritten source");
        };
        backend.opened("MAPS\\A.MAP");
        backend.opened(MAP_A);
        assert_eq!(read_all(&mut backend, MAP_B), b"cdcd");
        backend.opened(MAP_B);
        assert_eq!(backend.map_bytes.get(), 8);

        backend.closed(MAP_A);
        assert_eq!(Arc::strong_count(&first), 2);
        assert_eq!(read_all(&mut backend, MAP_A), b"abab");
        assert_eq!(backend.rewrite.0, 2);
        backend.closed(MAP_A);
        assert_eq!(backend.map_bytes.get(), 4);
        assert_eq!(Arc::strong_count(&first), 1);
        assert_eq!(&*first, b"abab");
        backend.closed(MAP_B);
    }

    #[test]
    fn missing_files_directories_and_writes_fail_as_on_the_inner_backend() {
        let mut b = backend();
        assert_eq!(b.stat("fonts\\missing"), Err(Error::ObjectNameNotFound));
        assert!(b.stat("fonts").unwrap().is_directory());
        assert!(b.read_only());
        assert_eq!(
            b.create("fonts\\new", false, 0),
            Err(Error::MediaWriteProtected)
        );
        assert_eq!(
            b.write_at("fonts\\a", 0, b"x"),
            Err(Error::MediaWriteProtected)
        );
    }
    #[test]
    fn short_source_is_not_rewritten() {
        struct Source(u64);
        impl Backend for Source {
            fn read_only(&self) -> bool {
                true
            }
            fn stat(&mut self, _: &str) -> Result<Metadata> {
                Ok(meta(self.0, false))
            }
            fn read_at(&mut self, _: &str, _: u64, _: &mut [u8]) -> Result<usize> {
                Ok(0)
            }
            fn read_directory(&mut self, _: &str) -> Result<Vec<DirectoryEntry>> {
                Ok(vec![])
            }
            fn volume_info(&mut self) -> Result<VolumeInfo> {
                Err(Error::NotSupported)
            }
        }
        struct Never;
        impl Rewrite for Never {
            fn wants(&self, _: &str) -> bool {
                true
            }
            fn rewrite(&mut self, _: &str, _: &[u8]) -> Option<Vec<u8>> {
                panic!("incomplete source must not reach the rewrite")
            }
        }
        let mut short = RewriteBackend::new(Source(5), Never);
        assert_eq!(short.stat("font"), Err(Error::FileCorrupt));
    }

    /// Over every map, an overlay: `head` over the first bytes, then the
    /// file's first byte, the file cut to `keep` and `tail` appended. It
    /// reads only that byte.
    struct Splice {
        head: Vec<u8>,
        keep: u64,
        tail: Vec<u8>,
        asked: usize,
    }
    impl Rewrite for Splice {
        fn wants(&self, path: &str) -> bool {
            crate::map_override::is_map_path(path).is_some()
        }
        fn rewrite(&mut self, _: &str, _: &[u8]) -> Option<Vec<u8>> {
            unreachable!("the backend asks for the streamed rewrite")
        }
        fn rewrite_streamed(
            &mut self,
            _: &str,
            source: &mut dyn content::patch::Source,
        ) -> io::Result<Option<Rewritten>> {
            self.asked += 1;
            let mut first = [0];
            source.read_exact_at(0, &mut first)?;
            let mut o = Overlay::new(source.size());
            o.set_len(self.keep);
            o.write(0, &self.head);
            o.write(self.head.len() as u64, &first);
            o.write(self.keep, &self.tail);
            Ok(Some(Rewritten::Over(o)))
        }
    }

    /// An inner map that counts the bytes read from it.
    struct Big {
        len: u64,
        read: u64,
    }
    fn big_byte(at: u64) -> u8 {
        (at.wrapping_mul(0x9e37_79b9) >> 7) as u8
    }
    impl Backend for Big {
        fn read_only(&self) -> bool {
            true
        }
        fn stat(&mut self, path: &str) -> Result<Metadata> {
            Ok(meta(if path.is_empty() { 0 } else { self.len }, path.is_empty()))
        }
        fn read_at(&mut self, _: &str, offset: u64, buffer: &mut [u8]) -> Result<usize> {
            let n = self.len.saturating_sub(offset).min(buffer.len() as u64) as usize;
            for (i, b) in buffer[..n].iter_mut().enumerate() {
                *b = big_byte(offset + i as u64);
            }
            self.read += n as u64;
            Ok(n)
        }
        fn read_directory(&mut self, _: &str) -> Result<Vec<DirectoryEntry>> {
            Ok(vec![])
        }
        fn volume_info(&mut self) -> Result<VolumeInfo> {
            Err(Error::NotSupported)
        }
    }

    #[test]
    fn an_overlay_serves_the_unchanged_ranges_from_the_inner_file() {
        let len = 1 << 30;
        let splice = Splice {
            head: b"daeh".to_vec(),
            keep: len - 4096,
            tail: vec![7; 10_000],
            asked: 0,
        };
        let mut b = RewriteBackend::new(Big { len, read: 0 }, splice);
        let size = len - 4096 + 10_000;
        assert_eq!(b.stat(MAP_A).unwrap().end_of_file, size);
        // The rewrite read one byte; it holds the head, that byte and the tail.
        assert_eq!(b.inner.read, 1);
        assert_eq!(b.map_bytes.get(), 4 + 1 + 10_000);
        let want = |at: u64| match at {
            0..4 => b"daeh"[at as usize],
            4 => big_byte(0),
            at if at < len - 4096 => big_byte(at),
            _ => 7,
        };
        let mut seed = 1u64;
        for _ in 0..200 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let at = (seed >> 20) % (size + 16);
            let mut buf = vec![0xee; ((seed >> 8) % 9000) as usize];
            let n = b.read_at(MAP_A, at, &mut buf).unwrap();
            assert_eq!(n as u64, size.saturating_sub(at).min(buf.len() as u64));
            for (i, &got) in buf[..n].iter().enumerate() {
                assert_eq!(got, want(at + i as u64), "byte {:#x}", at + i as u64);
            }
        }
        assert_eq!(b.rewrite.asked, 1);
        // No host region under it: no source outside the VFS.
        assert!(b.file_source(MAP_A).is_none());
    }

    /// The browser's disc: bytes the page reads through one shared reader,
    /// counting its calls, with no host path.
    struct PageDisc {
        bytes: Vec<u8>,
        calls: std::sync::atomic::AtomicUsize,
    }
    impl crate::ReadAt for PageDisc {
        fn size(&self) -> u64 {
            self.bytes.len() as u64
        }
        fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let at = (offset as usize).min(self.bytes.len());
            let n = buf.len().min(self.bytes.len() - at);
            buf[..n].copy_from_slice(&self.bytes[at..at + n]);
            Ok(n)
        }
    }
    /// A disc backend whose files are regions of a [`PageDisc`].
    struct Shared(std::sync::Arc<PageDisc>);
    impl Backend for Shared {
        fn read_only(&self) -> bool {
            true
        }
        fn stat(&mut self, path: &str) -> Result<Metadata> {
            Ok(meta(if path.is_empty() { 0 } else { self.0.bytes.len() as u64 }, path.is_empty()))
        }
        fn read_at(&mut self, _: &str, offset: u64, buffer: &mut [u8]) -> Result<usize> {
            Ok(crate::ReadAt::read_at(&*self.0, offset, buffer).expect("in memory"))
        }
        fn read_directory(&mut self, _: &str) -> Result<Vec<DirectoryEntry>> {
            Ok(vec![])
        }
        fn volume_info(&mut self) -> Result<VolumeInfo> {
            Err(Error::NotSupported)
        }
        fn file_source(&mut self, _: &str) -> Option<FileSource> {
            Some(FileSource::Stream(crate::StreamFile::whole(self.0.clone())))
        }
    }

    /// A map the content set splices (the browser's mainmenu.map) over a
    /// disc read through the page's reader has a source outside the VFS:
    /// the overlay over the reader's region, read a whole unchanged range
    /// per call, not a byte at a time.
    #[test]
    fn an_overlay_over_a_shared_reader_is_a_source_outside_the_vfs() {
        let bytes: Vec<u8> = (0..200_000u64).map(big_byte).collect();
        let disc = std::sync::Arc::new(PageDisc { bytes: bytes.clone(), calls: 0.into() });
        let splice = Splice { head: b"daeh".to_vec(), keep: 150_000, tail: vec![7; 100], asked: 0 };
        let mut b = RewriteBackend::new(Shared(disc.clone()), splice);
        let Some(FileSource::Spliced(file)) = b.file_source(MAP_A) else {
            panic!("no spliced source over the shared reader")
        };
        assert!(matches!(file.base, crate::SpliceBase::Stream(_)));
        let mut want = bytes[..150_000].to_vec();
        want[..4].copy_from_slice(b"daeh");
        want[4] = bytes[0];
        want.extend([7; 100]);
        let before = disc.calls.load(std::sync::atomic::Ordering::Relaxed);
        assert_eq!(file.read_all().unwrap(), want);
        let calls = disc.calls.load(std::sync::atomic::Ordering::Relaxed) - before;
        assert!(calls <= 2, "{calls} reads of the page's disc for one unchanged range");
        // As the guest reads it through the VFS.
        assert_eq!(read_all(&mut b, MAP_A), want);
    }

    #[test]
    fn a_chain_of_overlays_reads_as_one() {
        struct Upper;
        impl Rewrite for Upper {
            fn wants(&self, _: &str) -> bool {
                true
            }
            fn rewrite(&mut self, _: &str, original: &[u8]) -> Option<Vec<u8>> {
                Some(original.to_ascii_uppercase())
            }
        }
        let files = vec![(MAP_A, b"abcdefghij".to_vec())];
        let splice = || Splice {
            head: b"X".to_vec(),
            keep: 6,
            tail: b"tail".to_vec(),
            asked: 0,
        };
        let mut both = RewriteBackend::new(Mem { files: files.clone(), reads: 0 }, Chain(splice(), splice()));
        // The second reads its byte 0 from the first's output (`X`).
        assert_eq!(read_all(&mut both, MAP_A), b"XXcdeftail");
        assert!(matches!(
            both.rewritten(MAP_A).unwrap(),
            Some(Served::Over { .. })
        ));
        let mut then_whole = RewriteBackend::new(Mem { files: files.clone(), reads: 0 }, Chain(splice(), Upper));
        assert_eq!(read_all(&mut then_whole, MAP_A), b"XACDEFTAIL");
        let mut whole_then = RewriteBackend::new(Mem { files, reads: 0 }, Chain(Upper, splice()));
        assert_eq!(read_all(&mut whole_then, MAP_A), b"XACDEFtail");
    }

    /// Appends `!` to files under `other`.
    struct Bang;
    impl Rewrite for Bang {
        fn wants(&self, path: &str) -> bool {
            path.to_ascii_lowercase().starts_with("other")
        }
        fn rewrite(&mut self, _path: &str, original: &[u8]) -> Option<Vec<u8>> {
            Some([original, b"!"].concat())
        }
    }

    #[test]
    fn a_chain_rewrites_what_either_wants_one_after_the_other() {
        let files = vec![
            ("fonts\\a", b"ab".to_vec()),
            ("fonts\\no", b"!keep".to_vec()),
            ("other", b"xyz".to_vec()),
            ("rest", b"r".to_vec()),
        ];
        let mut b = RewriteBackend::new(
            Mem { files, reads: 0 },
            Chain(Some(Double(0)), Chain(None::<Double>, Bang)),
        );
        assert_eq!(read_all(&mut b, "fonts\\a"), b"abab");
        assert_eq!(read_all(&mut b, "other"), b"xyz!");
        assert_eq!(read_all(&mut b, "fonts\\no"), b"!keep", "declined by both");
        assert_eq!(read_all(&mut b, "rest"), b"r");
        assert!(!b.rewrite.wants("rest"));
        assert_eq!(b.rewrite.0.as_ref().unwrap().0, 2);

        // Both want it: the second sees the first's output.
        struct Both;
        impl Rewrite for Both {
            fn wants(&self, _: &str) -> bool {
                true
            }
            fn rewrite(&mut self, _: &str, original: &[u8]) -> Option<Vec<u8>> {
                Some([original, b"+"].concat())
            }
        }
        let mut c = Chain(Both, Bang);
        assert_eq!(c.rewrite("other", b"o").unwrap(), b"o+!");
        // The second declining keeps the first's.
        let mut d = Chain(Both, None::<Bang>);
        assert_eq!(d.rewrite("other", b"o").unwrap(), b"o+");
    }

    /// Reads every byte `b` serves for `path`, in window sizes that stride
    /// page boundaries and the file's end, and reads past the end.
    fn walk_every_byte(b: &mut impl Backend, path: &str) -> Vec<u8> {
        let len = b.stat(path).unwrap().end_of_file as usize;
        let mut out = vec![0u8; len];
        for w in [1, 2, 3, 7, 4095, 4096, 4097, 1 << 20] {
            let mut at = 0usize;
            while at < len {
                let end = (at + w).min(len);
                let mut buf = vec![0xeeu8; end - at];
                let mut done = 0;
                while done < buf.len() {
                    match b.read_at(path, (at + done) as u64, &mut buf[done..]).unwrap() {
                        0 => panic!("{w}-byte window at {at} ended early"),
                        n => done += n,
                    }
                }
                out[at..end].copy_from_slice(&buf);
                at = end;
            }
        }
        let mut eof = [0u8; 8];
        assert_eq!(b.read_at(path, len as u64, &mut eof).unwrap(), 0);
        assert_eq!(b.read_at(path, u64::MAX, &mut eof).unwrap(), 0);
        out
    }

    #[test]
    fn a_large_whole_rewrite_is_served_from_a_mapped_spill_file_not_the_heap() {
        let dir = std::env::temp_dir().join(format!("h2-rewrite-spill-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let original: Vec<u8> = (0..600 * 1024u32).map(|i| (i % 251) as u8).collect();
        let files = || vec![("fonts\\big", original.clone())];
        let mut held = RewriteBackend::new(Mem { files: files(), reads: 0 }, Double(0));
        let mut spilled =
            RewriteBackend::new(Mem { files: files(), reads: 0 }, Double(0)).with_spill_dir(&dir);
        // Every byte the mapping serves equals the bytes held in memory.
        let want = walk_every_byte(&mut held, "fonts\\big");
        assert_eq!(want.len(), original.len() * 2);
        assert_eq!(walk_every_byte(&mut spilled, "fonts\\big"), want);
        // The backend holds a mapping of a file, and no heap copy.
        let entry = &spilled.files["fonts\\big"];
        match &entry.contents {
            Cached::Served(Served::Mapped(m)) => assert_eq!(m.map.len(), want.len()),
            _ => panic!("the large rewrite should be mapped"),
        }
        assert_eq!(spilled.map_bytes.get(), 0);
        assert!(matches!(
            &held.files["fonts\\big"].contents,
            Cached::Served(Served::Bytes(_))
        ));
        // Its file source is the spill file, byte for byte.
        let Some(FileSource::Host(file)) = spilled.file_source("fonts\\big") else {
            panic!("a mapped file is a host file");
        };
        assert_eq!(std::fs::read(&file.path).unwrap(), want);
        // A second backend finds the file already there.
        let mut again =
            RewriteBackend::new(Mem { files: files(), reads: 0 }, Double(0)).with_spill_dir(&dir);
        assert_eq!(walk_every_byte(&mut again, "fonts\\big"), want);
        assert_eq!(again.identity("fonts\\big"), spilled.identity("fonts\\big"));
        drop((spilled, again));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An inner file on the host, so an overlay over it has an identity and
    /// can be spilled: the region of a real file.
    struct Hosted {
        file: File,
        path: std::path::PathBuf,
        len: u64,
    }
    impl Backend for Hosted {
        fn read_only(&self) -> bool {
            true
        }
        fn stat(&mut self, _: &str) -> Result<Metadata> {
            Ok(meta(self.len, false))
        }
        fn read_at(&mut self, _: &str, offset: u64, buffer: &mut [u8]) -> Result<usize> {
            use std::io::{Read, Seek, SeekFrom};
            let n = self
                .len
                .saturating_sub(offset)
                .min(buffer.len() as u64) as usize;
            self.file
                .seek(SeekFrom::Start(offset))
                .map_err(Error::from)?;
            self.file
                .read_exact(&mut buffer[..n])
                .map_err(Error::from)?;
            Ok(n)
        }
        fn read_directory(&mut self, _: &str) -> Result<Vec<DirectoryEntry>> {
            Ok(Vec::new())
        }
        fn volume_info(&mut self) -> Result<VolumeInfo> {
            Err(Error::NotSupported)
        }
        fn host_file(&mut self, _: &str) -> Option<HostFile> {
            Some(HostFile {
                generation: None,
                path: self.path.clone(),
                offset: 0,
                len: self.len,
            })
        }
    }

    #[test]
    fn a_large_overlay_rewrite_is_served_from_a_mapped_spill_file_not_the_heap() {
        use std::io::Read;
        let dir = std::env::temp_dir().join(format!("h2-rewrite-spill-over-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // A map of 300 KiB whose first 256 KiB the rewrite replaces: the
        // overlay holds more than the lowered spill minimum, so it spills.
        let len: u64 = 300 * 1024;
        let file = dir.join("inner.map");
        std::fs::create_dir_all(&dir).unwrap();
        let bytes: Vec<u8> = (0..len as u32).map(|i| (i % 249) as u8).collect();
        std::fs::write(&file, &bytes).unwrap();
        struct Replace;
        impl Rewrite for Replace {
            fn wants(&self, path: &str) -> bool {
                crate::map_override::is_map_path(path).is_some()
            }
            fn rewrite(&mut self, _: &str, _: &[u8]) -> Option<Vec<u8>> {
                unreachable!("the backend asks for the streamed rewrite")
            }
            fn rewrite_streamed(
                &mut self,
                _: &str,
                source: &mut dyn content::patch::Source,
            ) -> io::Result<Option<Rewritten>> {
                let mut o = Overlay::new(source.size());
                let held = 256 * 1024;
                let head: Vec<u8> = (0..held as u32).map(|i| (i % 181) as u8).collect();
                o.write(0, &head);
                Ok(Some(Rewritten::Over(o)))
            }
        }
        let open = || Hosted {
            file: File::options().read(true).open(&file).unwrap(),
            path: file.clone(),
            len,
        };
        let mut held = RewriteBackend::new(open(), Replace);
        held.spill_min_bytes = 64 * 1024;
        let mut spilled = RewriteBackend::new(open(), Replace).with_spill_dir(&dir);
        spilled.spill_min_bytes = 64 * 1024;
        // Every byte through the mapping equals the bytes served in memory.
        let want = walk_every_byte(&mut held, MAP_A);
        assert_eq!(want[..256 * 1024], (0..256 * 1024u32).map(|i| (i % 181) as u8).collect::<Vec<u8>>()[..]);
        assert_eq!(&want[256 * 1024..], &bytes[256 * 1024..]);
        assert_eq!(walk_every_byte(&mut spilled, MAP_A), want);
        assert!(matches!(
            &spilled.files[MAP_A].contents,
            Cached::Served(Served::Mapped(_))
        ));
        assert!(matches!(
            &held.files[MAP_A].contents,
            Cached::Served(Served::Over { .. })
        ));
        // The spill file is the overlay materialised over the inner file.
        let Some(FileSource::Host(f)) = spilled.file_source(MAP_A) else {
            panic!("a mapped overlay is a host file");
        };
        let mut on_disk = Vec::new();
        File::open(&f.path).unwrap().read_to_end(&mut on_disk).unwrap();
        assert_eq!(on_disk, want);
        assert_eq!(spilled.identity(MAP_A), held.identity(MAP_A));
        drop((held, spilled));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

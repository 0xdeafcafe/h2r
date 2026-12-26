//! `std::fs`'s functions and types over a [`Fs`]: the surface the converters
//! and the data root's readers use. Compiled on every target so host tests
//! run it; `hostfs`'s facade exports it on `wasm32` only.

use crate::fs::{FileOps, Fs, OpenFlags, Stat};
use crate::mem::{self, MemFs};
use std::cell::RefCell;
use std::ffi::OsString;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

static GLOBAL: OnceLock<Mutex<Arc<dyn Fs>>> = OnceLock::new();

thread_local! {
    static SCOPED: RefCell<Option<Arc<dyn Fs>>> = const { RefCell::new(None) };
}

fn global() -> &'static Mutex<Arc<dyn Fs>> {
    GLOBAL.get_or_init(|| Mutex::new(Arc::new(MemFs::new())))
}

fn current() -> Arc<dyn Fs> {
    if let Some(fs) = SCOPED.with(|s| s.borrow().clone()) {
        return fs;
    }
    Arc::clone(&global().lock().unwrap_or_else(|e| e.into_inner()))
}

/// Make `fs` the data root's file system (the browser starts with an empty
/// [`MemFs`]; the page may install one over the origin private file system).
pub fn install(fs: Arc<dyn Fs>) {
    *global().lock().unwrap_or_else(|e| e.into_inner()) = fs;
}

/// The installed file system ([`install`]), to wrap in another (an
/// [`crate::Overlay`]) and install that.
pub fn installed() -> Arc<dyn Fs> {
    Arc::clone(&global().lock().unwrap_or_else(|e| e.into_inner()))
}

/// Run `f` with `fs` as this thread's file system (tests).
pub fn scoped<R>(fs: Arc<dyn Fs>, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<Arc<dyn Fs>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let back = self.0.take();
            SCOPED.with(|s| *s.borrow_mut() = back);
        }
    }
    let before = SCOPED.with(|s| s.borrow_mut().replace(fs));
    let _restore = Restore(before);
    f()
}

/// A file, as `std::fs::File`.
pub struct File {
    ops: Box<dyn FileOps>,
}

impl File {
    pub fn open<P: AsRef<Path>>(path: P) -> io::Result<File> {
        OpenOptions::new().read(true).open(path)
    }
    pub fn create<P: AsRef<Path>>(path: P) -> io::Result<File> {
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)
    }
    pub fn create_new<P: AsRef<Path>>(path: P) -> io::Result<File> {
        OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(path)
    }
    pub fn options() -> OpenOptions {
        OpenOptions::new()
    }
    pub fn metadata(&self) -> io::Result<Metadata> {
        Ok(Metadata {
            stat: Stat {
                dir: false,
                len: self.ops.len()?,
            },
        })
    }
    pub fn set_len(&self, size: u64) -> io::Result<()> {
        // `std`'s takes `&self`; a duplicate shares the bytes.
        self.ops.duplicate()?.set_len(size)
    }
    pub fn sync_all(&self) -> io::Result<()> {
        Ok(())
    }
    pub fn sync_data(&self) -> io::Result<()> {
        Ok(())
    }
    /// No file system here keeps times.
    pub fn set_modified(&self, _time: std::time::SystemTime) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "no modification times",
        ))
    }
    pub fn try_clone(&self) -> io::Result<File> {
        Ok(File {
            ops: self.ops.duplicate()?,
        })
    }
}

impl std::fmt::Debug for File {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("hostfs::File")
    }
}

impl Read for File {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.ops.read(buf)
    }
}

impl Write for File {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.ops.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for File {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.ops.seek(pos)
    }
}

/// As `std::fs::OpenOptions`.
#[derive(Clone, Debug, Default)]
pub struct OpenOptions(OpenFlags);

impl OpenOptions {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn read(&mut self, v: bool) -> &mut Self {
        self.0.read = v;
        self
    }
    pub fn write(&mut self, v: bool) -> &mut Self {
        self.0.write = v;
        self
    }
    pub fn append(&mut self, v: bool) -> &mut Self {
        self.0.append = v;
        self
    }
    pub fn truncate(&mut self, v: bool) -> &mut Self {
        self.0.truncate = v;
        self
    }
    pub fn create(&mut self, v: bool) -> &mut Self {
        self.0.create = v;
        self
    }
    pub fn create_new(&mut self, v: bool) -> &mut Self {
        self.0.create_new = v;
        self
    }
    pub fn open<P: AsRef<Path>>(&self, path: P) -> io::Result<File> {
        Ok(File {
            ops: current().open(path.as_ref(), self.0)?,
        })
    }
}

/// As `std::fs::Metadata`, without times or permissions.
#[derive(Clone, Debug)]
pub struct Metadata {
    stat: Stat,
}

impl Metadata {
    pub fn len(&self) -> u64 {
        self.stat.len
    }
    pub fn is_empty(&self) -> bool {
        self.stat.len == 0
    }
    pub fn is_dir(&self) -> bool {
        self.stat.dir
    }
    pub fn is_file(&self) -> bool {
        !self.stat.dir
    }
    pub fn is_symlink(&self) -> bool {
        false
    }
    pub fn file_type(&self) -> FileType {
        FileType(self.stat.dir)
    }
    /// The memory file system keeps no times.
    pub fn modified(&self) -> io::Result<std::time::SystemTime> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "no modification times",
        ))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileType(bool);

impl FileType {
    pub fn is_dir(&self) -> bool {
        self.0
    }
    pub fn is_file(&self) -> bool {
        !self.0
    }
    pub fn is_symlink(&self) -> bool {
        false
    }
}

pub struct DirEntry {
    dir: PathBuf,
    name: String,
    stat: Stat,
}

impl DirEntry {
    pub fn path(&self) -> PathBuf {
        self.dir.join(&self.name)
    }
    pub fn file_name(&self) -> OsString {
        OsString::from(&self.name)
    }
    pub fn metadata(&self) -> io::Result<Metadata> {
        Ok(Metadata { stat: self.stat })
    }
    pub fn file_type(&self) -> io::Result<FileType> {
        Ok(FileType(self.stat.dir))
    }
}

pub struct ReadDir(std::vec::IntoIter<DirEntry>);

impl Iterator for ReadDir {
    type Item = io::Result<DirEntry>;
    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(Ok)
    }
}

pub fn read_dir<P: AsRef<Path>>(path: P) -> io::Result<ReadDir> {
    let dir = path.as_ref();
    let entries = current().list(dir)?;
    Ok(ReadDir(
        entries
            .into_iter()
            .map(|(name, stat)| DirEntry {
                dir: dir.to_path_buf(),
                name,
                stat,
            })
            .collect::<Vec<_>>()
            .into_iter(),
    ))
}

pub fn metadata<P: AsRef<Path>>(path: P) -> io::Result<Metadata> {
    Ok(Metadata {
        stat: current().stat(path.as_ref())?,
    })
}

/// The memory file system has no links: as [`metadata`].
pub fn symlink_metadata<P: AsRef<Path>>(path: P) -> io::Result<Metadata> {
    metadata(path)
}

pub fn read<P: AsRef<Path>>(path: P) -> io::Result<Vec<u8>> {
    let mut f = File::open(path)?;
    // Sized up front, as `std::fs::read`: a file read whole is then few
    // large reads of its source (a page file is a call into the page each).
    let len = usize::try_from(f.metadata()?.len()).unwrap_or(0);
    let mut out = vec![0u8; len];
    let mut at = 0;
    while at < len {
        match f.read(&mut out[at..])? {
            0 => break,
            n => at += n,
        }
    }
    out.truncate(at);
    f.read_to_end(&mut out)?;
    Ok(out)
}

pub fn read_to_string<P: AsRef<Path>>(path: P) -> io::Result<String> {
    String::from_utf8(read(path)?).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "stream did not contain valid UTF-8",
        )
    })
}

pub fn write<P: AsRef<Path>, C: AsRef<[u8]>>(path: P, contents: C) -> io::Result<()> {
    File::create(path)?.write_all(contents.as_ref())
}

pub fn create_dir<P: AsRef<Path>>(path: P) -> io::Result<()> {
    current().create_dir(path.as_ref())
}

pub fn create_dir_all<P: AsRef<Path>>(path: P) -> io::Result<()> {
    let fs = current();
    let mut at = PathBuf::new();
    for name in mem::parts(path.as_ref()) {
        at.push(name);
        match fs.stat(&at) {
            Ok(s) if s.dir => {}
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "a file is in the way",
                ));
            }
            Err(_) => match fs.create_dir(&at) {
                Ok(()) => {}
                // Made by someone between the check and here.
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            },
        }
    }
    Ok(())
}

pub fn remove_file<P: AsRef<Path>>(path: P) -> io::Result<()> {
    current().remove_file(path.as_ref())
}

pub fn remove_dir<P: AsRef<Path>>(path: P) -> io::Result<()> {
    current().remove_dir(path.as_ref())
}

pub fn remove_dir_all<P: AsRef<Path>>(path: P) -> io::Result<()> {
    fn all(fs: &dyn Fs, dir: &Path) -> io::Result<()> {
        for (name, stat) in fs.list(dir)? {
            let child = dir.join(name);
            if stat.dir {
                all(fs, &child)?;
            } else {
                fs.remove_file(&child)?;
            }
        }
        fs.remove_dir(dir)
    }
    let fs = current();
    all(&*fs, path.as_ref())
}

pub fn rename<P: AsRef<Path>, Q: AsRef<Path>>(from: P, to: Q) -> io::Result<()> {
    current().rename(from.as_ref(), to.as_ref())
}

/// The bytes copied.
pub fn copy<P: AsRef<Path>, Q: AsRef<Path>>(from: P, to: Q) -> io::Result<u64> {
    let mut src = File::open(from)?;
    let mut dst = File::create(to)?;
    io::copy(&mut src, &mut dst)
}

/// The path as an absolute, normalized one that exists.
pub fn canonicalize<P: AsRef<Path>>(path: P) -> io::Result<PathBuf> {
    current().stat(path.as_ref())?;
    let mut out = PathBuf::from("/");
    for name in mem::parts(path.as_ref()) {
        out.push(name);
    }
    Ok(out)
}

pub fn exists<P: AsRef<Path>>(path: P) -> io::Result<bool> {
    match current().stat(path.as_ref()) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

pub fn is_dir(path: &Path) -> bool {
    current().stat(path).is_ok_and(|s| s.dir)
}

pub fn is_file(path: &Path) -> bool {
    current().stat(path).is_ok_and(|s| !s.dir)
}

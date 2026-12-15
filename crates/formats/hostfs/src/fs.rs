//! The cut: what the data root needs of a file system. [`crate::MemFs`]
//! implements it in memory; the page can install another over the origin
//! private file system ([`crate::install`]).

use std::io;
use std::path::Path;

/// What a path is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stat {
    pub dir: bool,
    /// Bytes; 0 for a directory.
    pub len: u64,
}

/// How a file is opened, as `std::fs::OpenOptions` sets it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OpenFlags {
    pub read: bool,
    pub write: bool,
    pub append: bool,
    pub truncate: bool,
    pub create: bool,
    pub create_new: bool,
}

/// An open file: a cursor over bytes. A clone ([`FileOps::duplicate`])
/// shares the bytes and has its own cursor.
#[allow(clippy::len_without_is_empty)]
pub trait FileOps: Send + Sync {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize>;
    fn write(&mut self, buf: &[u8]) -> io::Result<usize>;
    fn seek(&mut self, pos: io::SeekFrom) -> io::Result<u64>;
    fn len(&self) -> io::Result<u64>;
    fn set_len(&mut self, len: u64) -> io::Result<()>;
    fn duplicate(&self) -> io::Result<Box<dyn FileOps>>;
}

/// A file system. Paths are normalized by the implementor: a relative path
/// is under the root, `.` and `..` resolve lexically.
pub trait Fs: Send + Sync {
    fn open(&self, path: &Path, flags: OpenFlags) -> io::Result<Box<dyn FileOps>>;
    fn stat(&self, path: &Path) -> io::Result<Stat>;
    /// A directory's entries, by name.
    fn list(&self, path: &Path) -> io::Result<Vec<(String, Stat)>>;
    /// One directory; its parent exists.
    fn create_dir(&self, path: &Path) -> io::Result<()>;
    fn remove_file(&self, path: &Path) -> io::Result<()>;
    /// An empty directory.
    fn remove_dir(&self, path: &Path) -> io::Result<()>;
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;
}

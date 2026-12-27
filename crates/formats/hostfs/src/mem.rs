//! [`MemFs`]: the data root in memory (the browser's first backing).

use crate::fs::{FileOps, Fs, OpenFlags, Stat};
use std::collections::BTreeMap;
use std::io::{self, ErrorKind, SeekFrom};
use std::path::{Component, Path};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

type Bytes = Arc<Mutex<Vec<u8>>>;

enum Node {
    Dir(BTreeMap<String, Node>),
    File(Bytes),
}

/// A file system held in memory: one root, directories and files, no
/// permissions, times or links.
pub struct MemFs {
    root: Mutex<Node>,
    changes: Arc<AtomicU64>,
}

impl Default for MemFs {
    fn default() -> Self {
        Self::new()
    }
}

fn err(kind: ErrorKind, what: &str) -> io::Error {
    io::Error::new(kind, what.to_owned())
}

/// A path's names under the root: `.` dropped, `..` popped, a prefix or
/// root ignored.
pub fn parts(path: &Path) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for c in path.components() {
        match c {
            Component::Normal(n) => out.push(n.to_string_lossy().into_owned()),
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
        }
    }
    out
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn find<'a>(mut n: &'a Node, parts: &[String]) -> Option<&'a Node> {
    for p in parts {
        n = match n {
            Node::Dir(m) => m.get(p)?,
            Node::File(_) => return None,
        };
    }
    Some(n)
}

fn find_mut<'a>(mut n: &'a mut Node, parts: &[String]) -> Option<&'a mut Node> {
    for p in parts {
        n = match n {
            Node::Dir(m) => m.get_mut(p)?,
            Node::File(_) => return None,
        };
    }
    Some(n)
}

fn stat_of(n: &Node) -> Stat {
    match n {
        Node::Dir(_) => Stat { dir: true, len: 0 },
        Node::File(b) => Stat {
            dir: false,
            len: lock(b).len() as u64,
        },
    }
}

/// The directory a path's last name sits in, and that name.
fn parent_of<'a>(
    root: &'a mut Node,
    parts: &'a [String],
) -> io::Result<(&'a mut BTreeMap<String, Node>, &'a String)> {
    let (name, parent) = parts
        .split_last()
        .ok_or_else(|| err(ErrorKind::InvalidInput, "the root"))?;
    match find_mut(root, parent) {
        Some(Node::Dir(m)) => Ok((m, name)),
        Some(Node::File(_)) => Err(err(ErrorKind::NotADirectory, "not a directory")),
        None => Err(err(ErrorKind::NotFound, "no such file or directory")),
    }
}

impl MemFs {
    pub fn new() -> Self {
        Self {
            root: Mutex::new(Node::Dir(BTreeMap::new())),
            changes: Arc::default(),
        }
    }

    /// Goes up with every write, every file made or taken away and every
    /// name changed: who keeps a copy of the files looks again when it moved.
    pub fn changes(&self) -> u64 {
        self.changes.load(Ordering::Relaxed)
    }

    fn changed(&self) {
        self.changes.fetch_add(1, Ordering::Relaxed);
    }

    /// Bytes held in all files.
    pub fn bytes(&self) -> u64 {
        fn sum(n: &Node) -> u64 {
            match n {
                Node::Dir(m) => m.values().map(sum).sum(),
                Node::File(b) => lock(b).len() as u64,
            }
        }
        sum(&lock(&self.root))
    }
}

impl Fs for MemFs {
    fn open(&self, path: &Path, flags: OpenFlags) -> io::Result<Box<dyn FileOps>> {
        let parts = parts(path);
        let mut root = lock(&self.root);
        let (dir, name) = parent_of(&mut root, &parts)?;
        let existing = dir.get(name).map(|n| match n {
            Node::File(d) => Some(Arc::clone(d)),
            Node::Dir(_) => None,
        });
        let data: Bytes = match existing {
            Some(Some(d)) => {
                if flags.create_new {
                    return Err(err(ErrorKind::AlreadyExists, "file exists"));
                }
                d
            }
            Some(None) => return Err(err(ErrorKind::IsADirectory, "is a directory")),
            None => {
                if !(flags.create || flags.create_new) {
                    return Err(err(ErrorKind::NotFound, "no such file or directory"));
                }
                if !(flags.write || flags.append) {
                    return Err(err(
                        ErrorKind::InvalidInput,
                        "creating needs write or append",
                    ));
                }
                let d: Bytes = Arc::new(Mutex::new(Vec::new()));
                dir.insert(name.clone(), Node::File(Arc::clone(&d)));
                self.changed();
                d
            }
        };
        if flags.truncate {
            if !flags.write {
                return Err(err(ErrorKind::InvalidInput, "truncating needs write"));
            }
            lock(&data).clear();
            self.changed();
        }
        Ok(Box::new(MemFile {
            data,
            changes: Arc::clone(&self.changes),
            pos: 0,
            flags,
        }))
    }

    fn stat(&self, path: &Path) -> io::Result<Stat> {
        let parts = parts(path);
        let root = lock(&self.root);
        find(&root, &parts)
            .map(stat_of)
            .ok_or_else(|| err(ErrorKind::NotFound, "no such file or directory"))
    }

    fn list(&self, path: &Path) -> io::Result<Vec<(String, Stat)>> {
        let parts = parts(path);
        let root = lock(&self.root);
        match find(&root, &parts) {
            Some(Node::Dir(m)) => Ok(m.iter().map(|(k, v)| (k.clone(), stat_of(v))).collect()),
            Some(Node::File(_)) => Err(err(ErrorKind::NotADirectory, "not a directory")),
            None => Err(err(ErrorKind::NotFound, "no such file or directory")),
        }
    }

    fn create_dir(&self, path: &Path) -> io::Result<()> {
        let parts = parts(path);
        let mut root = lock(&self.root);
        let (dir, name) = parent_of(&mut root, &parts)?;
        if dir.contains_key(name) {
            return Err(err(ErrorKind::AlreadyExists, "file exists"));
        }
        dir.insert(name.clone(), Node::Dir(BTreeMap::new()));
        self.changed();
        Ok(())
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        let parts = parts(path);
        let mut root = lock(&self.root);
        let (dir, name) = parent_of(&mut root, &parts)?;
        match dir.get(name).map(|n| matches!(n, Node::Dir(_))) {
            Some(false) => {
                dir.remove(name);
                self.changed();
                Ok(())
            }
            Some(true) => Err(err(ErrorKind::IsADirectory, "is a directory")),
            None => Err(err(ErrorKind::NotFound, "no such file or directory")),
        }
    }

    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        let parts = parts(path);
        let mut root = lock(&self.root);
        let (dir, name) = parent_of(&mut root, &parts)?;
        // Some(Some(empty)) for a directory, Some(None) for a file.
        match dir.get(name).map(|n| match n {
            Node::Dir(m) => Some(m.is_empty()),
            Node::File(_) => None,
        }) {
            Some(Some(true)) => {
                dir.remove(name);
                self.changed();
                Ok(())
            }
            Some(Some(false)) => Err(err(ErrorKind::DirectoryNotEmpty, "directory not empty")),
            Some(None) => Err(err(ErrorKind::NotADirectory, "not a directory")),
            None => Err(err(ErrorKind::NotFound, "no such file or directory")),
        }
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        let (from, to) = (parts(from), parts(to));
        if to.starts_with(&from) && to.len() > from.len() {
            return Err(err(
                ErrorKind::InvalidInput,
                "a directory cannot move into itself",
            ));
        }
        let mut root = lock(&self.root);
        // The destination must be one a node can take before the source leaves.
        {
            let (dir, name) = parent_of(&mut root, &to)?;
            if dir
                .get(name)
                .is_some_and(|n| matches!(n, Node::Dir(m) if !m.is_empty()))
            {
                return Err(err(ErrorKind::DirectoryNotEmpty, "directory not empty"));
            }
        }
        let node = {
            let (dir, name) = parent_of(&mut root, &from)?;
            dir.remove(name)
                .ok_or_else(|| err(ErrorKind::NotFound, "no such file or directory"))?
        };
        let (dir, name) = parent_of(&mut root, &to)?;
        dir.insert(name.clone(), node);
        self.changed();
        Ok(())
    }
}

/// An open [`MemFs`] file.
struct MemFile {
    data: Bytes,
    /// The file system's count ([`MemFs::changes`]).
    changes: Arc<AtomicU64>,
    pos: u64,
    flags: OpenFlags,
}

impl FileOps for MemFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if !self.flags.read {
            return Err(err(ErrorKind::PermissionDenied, "not opened for reading"));
        }
        let data = lock(&self.data);
        let Some(rest) = usize::try_from(self.pos).ok().and_then(|p| data.get(p..)) else {
            return Ok(0);
        };
        let n = rest.len().min(buf.len());
        buf[..n].copy_from_slice(&rest[..n]);
        self.pos += n as u64;
        Ok(n)
    }

    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if !(self.flags.write || self.flags.append) {
            return Err(err(ErrorKind::PermissionDenied, "not opened for writing"));
        }
        let mut data = lock(&self.data);
        if self.flags.append {
            self.pos = data.len() as u64;
        }
        let at = usize::try_from(self.pos)
            .map_err(|_| err(ErrorKind::InvalidInput, "offset too large"))?;
        let end = at
            .checked_add(buf.len())
            .ok_or_else(|| err(ErrorKind::InvalidInput, "offset too large"))?;
        if data.len() < end {
            data.resize(end, 0);
        }
        data[at..end].copy_from_slice(buf);
        self.pos = end as u64;
        self.changes.fetch_add(1, Ordering::Relaxed);
        Ok(buf.len())
    }

    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let next = match pos {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(d) => (lock(&self.data).len() as i64)
                .checked_add(d)
                .and_then(|v| u64::try_from(v).ok()),
            SeekFrom::Current(d) => (self.pos as i64)
                .checked_add(d)
                .and_then(|v| u64::try_from(v).ok()),
        };
        self.pos = next.ok_or_else(|| err(ErrorKind::InvalidInput, "seek before the start"))?;
        Ok(self.pos)
    }

    fn len(&self) -> io::Result<u64> {
        Ok(lock(&self.data).len() as u64)
    }

    fn set_len(&mut self, len: u64) -> io::Result<()> {
        if !(self.flags.write || self.flags.append) {
            return Err(err(ErrorKind::PermissionDenied, "not opened for writing"));
        }
        let len =
            usize::try_from(len).map_err(|_| err(ErrorKind::InvalidInput, "length too large"))?;
        lock(&self.data).resize(len, 0);
        self.changes.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn duplicate(&self) -> io::Result<Box<dyn FileOps>> {
        Ok(Box::new(MemFile {
            data: Arc::clone(&self.data),
            changes: Arc::clone(&self.changes),
            pos: self.pos,
            flags: self.flags,
        }))
    }
}

//! [`PackFs`]: the data root kept in one append-only pack file and one index
//! (docs/formats/hostfs/hostfs.md, "The pack"), for a page whose storage
//! gives synchronous reads and writes of two files and nothing else.
//!
//! The origin private file system makes a file's handle asynchronously and
//! its reads and writes synchronously, so a tree of thousands of files cannot
//! be made file by file from wasm. `PackFs` keeps the tree in memory (names
//! and extents only) and each file's bytes in the pack: a file is read whole
//! when it is opened and written whole at the end of its last handle, as a new
//! extent at the pack's tail. The old extent is garbage until the pack is
//! made again ([`Synced::garbage`] counts it). The index, written by
//! [`PackFs::sync`] (and every [`AUTO_SYNC`] bytes written), names every
//! directory and file, its extent, the tail and the garbage, and ends with
//! a checksum: an index that does not read back leaves an empty tree and
//! says why ([`Opened::Damaged`]), never a half-read one.

use crate::fs::{FileOps, Fs, OpenFlags, Stat};
use crate::mem::parts;
use std::collections::BTreeMap;
use std::io::{self, ErrorKind, SeekFrom};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

/// Bytes written to the pack between automatic index writes.
pub const AUTO_SYNC: u64 = 64 << 20;

const MAGIC: &str = "H2PACK 1";

/// The two files under a [`PackFs`]: the pack and the index. In the browser
/// each is a sync access handle on an origin private file.
pub trait Backing: Send + Sync {
    /// The pack's size in bytes.
    fn size(&self) -> io::Result<u64>;
    /// Fill `buf` from the pack at `offset`; an error when it cannot.
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()>;
    /// Write `buf` to the pack at `offset`, growing it.
    fn write_at(&self, offset: u64, buf: &[u8]) -> io::Result<()>;
    /// The index file's bytes (empty when there is none).
    fn read_index(&self) -> io::Result<Vec<u8>>;
    /// Replace the index file's bytes.
    fn write_index(&self, bytes: &[u8]) -> io::Result<()>;
    /// Make what was written durable.
    fn flush(&self) -> io::Result<()>;
}

/// What opening a pack found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Opened {
    /// No index: an empty tree.
    Fresh,
    /// The tree an earlier visit left.
    Restored {
        /// Files in it.
        files: usize,
        /// Their bytes.
        bytes: u64,
        /// Bytes of the pack no file uses.
        garbage: u64,
    },
    /// The index did not read back: an empty tree, and why.
    Damaged(String),
}

/// What [`PackFs::sync`] wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Synced {
    /// Files in the tree.
    pub files: usize,
    /// Their bytes.
    pub bytes: u64,
    /// The pack's length.
    pub pack: u64,
    /// Bytes of the pack no file uses.
    pub garbage: u64,
}

fn err(kind: ErrorKind, what: &str) -> io::Error {
    io::Error::new(kind, what.to_owned())
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Default)]
struct Tail {
    next: u64,
    garbage: u64,
    since_sync: u64,
}

struct Core {
    backing: Arc<dyn Backing>,
    tail: Mutex<Tail>,
    /// The first error a handle met writing its file at its end, said at the
    /// next sync.
    failed: Mutex<Option<String>>,
}

impl Core {
    fn alloc(&self, len: u64) -> u64 {
        let mut t = lock(&self.tail);
        let at = t.next;
        t.next += len;
        t.since_sync += len;
        at
    }

    fn garbage(&self, len: u64) {
        lock(&self.tail).garbage += len;
    }
}

struct FileState {
    extent: Option<(u64, u64)>,
    bytes: Option<Vec<u8>>,
    dirty: bool,
    handles: usize,
}

impl FileState {
    fn len(&self) -> u64 {
        match &self.bytes {
            Some(b) => b.len() as u64,
            None => self.extent.map_or(0, |e| e.1),
        }
    }

    fn load(&mut self, core: &Core) -> io::Result<&mut Vec<u8>> {
        if self.bytes.is_none() {
            let (off, len) = self.extent.unwrap_or((0, 0));
            let len_us = usize::try_from(len).map_err(|_| err(ErrorKind::InvalidData, "file too large"))?;
            let mut v = vec![0u8; len_us];
            if len > 0 {
                core.backing.read_at(off, &mut v)?;
            }
            self.bytes = Some(v);
        }
        Ok(self.bytes.as_mut().expect("loaded"))
    }

    /// Write the bytes to the pack as a new extent when they changed.
    fn persist(&mut self, core: &Core) -> io::Result<()> {
        if !self.dirty {
            return Ok(());
        }
        let b = self.bytes.as_ref().expect("a dirty file is resident");
        let len = b.len() as u64;
        if let Some((_, old)) = self.extent {
            core.garbage(old);
        }
        if len == 0 {
            self.extent = Some((0, 0));
        } else {
            let off = core.alloc(len);
            core.backing.write_at(off, b)?;
            self.extent = Some((off, len));
        }
        self.dirty = false;
        Ok(())
    }
}

type FileData = Arc<Mutex<FileState>>;

enum Node {
    Dir(BTreeMap<String, Node>),
    File(FileData),
}

/// The data root over a [`Backing`].
pub struct PackFs {
    core: Arc<Core>,
    root: Mutex<Node>,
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
        Node::File(f) => Stat { dir: false, len: lock(f).len() },
    }
}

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

/// The extents a removed node leaves unused.
fn discard(core: &Core, n: &Node) {
    match n {
        Node::Dir(m) => m.values().for_each(|c| discard(core, c)),
        Node::File(f) => {
            if let Some((_, len)) = lock(f).extent {
                core.garbage(len);
            }
        }
    }
}

fn escape(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        match c {
            '%' => out.push_str("%25"),
            ' ' => out.push_str("%20"),
            '\n' => out.push_str("%0A"),
            '\r' => out.push_str("%0D"),
            '/' => out.push_str("%2F"),
            c => out.push(c),
        }
    }
    out
}

fn unescape(s: &str) -> Option<String> {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let hex: String = it.by_ref().take(2).collect();
        out.push(char::from(u8::from_str_radix(&hex, 16).ok()?));
    }
    Some(out)
}

/// FNV-1a over `bytes`: the index's checksum (it guards against a torn
/// write, not an adversary).
fn checksum(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn encode(root: &Node, tail: &Tail) -> (Vec<u8>, usize, u64) {
    fn walk(n: &Node, path: &mut Vec<String>, out: &mut String, files: &mut usize, bytes: &mut u64) {
        let Node::Dir(m) = n else { return };
        for (name, child) in m {
            path.push(escape(name));
            let p = path.join("/");
            match child {
                Node::Dir(_) => {
                    out.push_str(&format!("d {p}\n"));
                    walk(child, path, out, files, bytes);
                }
                Node::File(f) => {
                    let (off, len) = lock(f).extent.unwrap_or((0, 0));
                    out.push_str(&format!("f {p} {off} {len}\n"));
                    *files += 1;
                    *bytes += len;
                }
            }
            path.pop();
        }
    }
    let mut body = format!("{MAGIC}\ntail {}\ngarbage {}\n", tail.next, tail.garbage);
    let (mut files, mut bytes) = (0usize, 0u64);
    walk(root, &mut Vec::new(), &mut body, &mut files, &mut bytes);
    let sum = checksum(body.as_bytes());
    body.push_str(&format!("sum {sum:016x}\n"));
    (body.into_bytes(), files, bytes)
}

fn decode(text: &[u8], pack_len: u64) -> Result<(Node, Tail, usize, u64), String> {
    let text = std::str::from_utf8(text).map_err(|_| "the index is not text".to_owned())?;
    let cut = text.rfind("sum ").ok_or("the index has no checksum")?;
    let (body, sum) = text.split_at(cut);
    let want = u64::from_str_radix(sum.trim_start_matches("sum ").trim(), 16)
        .map_err(|_| "the index's checksum is not a number".to_owned())?;
    if checksum(body.as_bytes()) != want {
        return Err("the index's checksum does not match (a write was cut short)".into());
    }
    let mut lines = body.lines();
    if lines.next() != Some(MAGIC) {
        return Err("the index is not a pack index of this version".into());
    }
    let num = |line: Option<&str>, key: &str| -> Result<u64, String> {
        line.and_then(|l| l.strip_prefix(key))
            .and_then(|v| v.trim().parse().ok())
            .ok_or_else(|| format!("the index has no `{key}`"))
    };
    let mut tail = Tail { next: num(lines.next(), "tail ")?, garbage: num(lines.next(), "garbage ")?, since_sync: 0 };
    let mut root = Node::Dir(BTreeMap::new());
    let (mut files, mut bytes) = (0usize, 0u64);
    for line in lines {
        let mut w = line.split(' ');
        let kind = w.next();
        let path = w.next().ok_or_else(|| format!("bad index line {line:?}"))?;
        let names: Vec<String> = path
            .split('/')
            .map(|p| unescape(p).ok_or_else(|| format!("bad name in {line:?}")))
            .collect::<Result<_, _>>()?;
        let (dir, name) = parent_of(&mut root, &names).map_err(|e| format!("{line:?}: {e}"))?;
        match kind {
            Some("d") => {
                dir.insert(name.clone(), Node::Dir(BTreeMap::new()));
            }
            Some("f") => {
                let off: u64 = w.next().and_then(|v| v.parse().ok()).ok_or_else(|| format!("bad index line {line:?}"))?;
                let len: u64 = w.next().and_then(|v| v.parse().ok()).ok_or_else(|| format!("bad index line {line:?}"))?;
                if off.checked_add(len).is_none_or(|end| end > pack_len) {
                    return Err(format!("{line:?} lies beyond the pack ({pack_len} bytes)"));
                }
                tail.next = tail.next.max(off + len);
                files += 1;
                bytes += len;
                dir.insert(
                    name.clone(),
                    Node::File(Arc::new(Mutex::new(FileState {
                        extent: Some((off, len)),
                        bytes: None,
                        dirty: false,
                        handles: 0,
                    }))),
                );
            }
            _ => return Err(format!("bad index line {line:?}")),
        }
    }
    Ok((root, tail, files, bytes))
}

impl PackFs {
    /// The tree `backing` holds, or an empty one with the reason when its
    /// index does not read back.
    pub fn open(backing: Arc<dyn Backing>) -> (Self, Opened) {
        let core = |tail: Tail| {
            Arc::new(Core { backing: Arc::clone(&backing), tail: Mutex::new(tail), failed: Mutex::new(None) })
        };
        let empty = |c: Arc<Core>| Self { core: c, root: Mutex::new(Node::Dir(BTreeMap::new())) };
        let index = match backing.read_index() {
            Ok(i) => i,
            Err(e) => return (empty(core(Tail::default())), Opened::Damaged(format!("the index could not be read: {e}"))),
        };
        if index.is_empty() {
            return (empty(core(Tail::default())), Opened::Fresh);
        }
        let pack_len = match backing.size() {
            Ok(n) => n,
            Err(e) => return (empty(core(Tail::default())), Opened::Damaged(format!("the pack's size is unknown: {e}"))),
        };
        match decode(&index, pack_len) {
            Ok((root, tail, files, bytes)) => {
                let garbage = tail.garbage;
                (Self { core: core(tail), root: Mutex::new(root) }, Opened::Restored { files, bytes, garbage })
            }
            Err(why) => (empty(core(Tail::default())), Opened::Damaged(why)),
        }
    }

    /// Write every changed file to the pack, then the index. The first
    /// error a file met being written at its handle's end is returned here.
    pub fn sync(&self) -> io::Result<Synced> {
        let root = lock(&self.root);
        fn persist_all(n: &Node, core: &Core) -> io::Result<()> {
            match n {
                Node::Dir(m) => m.values().try_for_each(|c| persist_all(c, core)),
                Node::File(f) => lock(f).persist(core),
            }
        }
        persist_all(&root, &self.core)?;
        if let Some(why) = lock(&self.core.failed).take() {
            return Err(io::Error::other(why));
        }
        let (bytes, files, used) = {
            let mut t = lock(&self.core.tail);
            t.since_sync = 0;
            encode(&root, &t)
        };
        self.core.backing.flush()?;
        self.core.backing.write_index(&bytes)?;
        self.core.backing.flush()?;
        let t = lock(&self.core.tail);
        Ok(Synced { files, bytes: used, pack: t.next, garbage: t.garbage })
    }

    fn maybe_sync(&self) {
        let due = lock(&self.core.tail).since_sync >= AUTO_SYNC;
        if due && let Err(e) = self.sync() {
            *lock(&self.core.failed) = Some(format!("writing the index: {e}"));
        }
    }
}

impl Fs for PackFs {
    fn open(&self, path: &Path, flags: OpenFlags) -> io::Result<Box<dyn FileOps>> {
        self.maybe_sync();
        let parts = parts(path);
        let mut root = lock(&self.root);
        let (dir, name) = parent_of(&mut root, &parts)?;
        let existing = dir.get(name).map(|n| match n {
            Node::File(d) => Some(Arc::clone(d)),
            Node::Dir(_) => None,
        });
        let (data, created) = match existing {
            Some(Some(d)) => {
                if flags.create_new {
                    return Err(err(ErrorKind::AlreadyExists, "file exists"));
                }
                (d, false)
            }
            Some(None) => return Err(err(ErrorKind::IsADirectory, "is a directory")),
            None => {
                if !(flags.create || flags.create_new) {
                    return Err(err(ErrorKind::NotFound, "no such file or directory"));
                }
                if !(flags.write || flags.append) {
                    return Err(err(ErrorKind::InvalidInput, "creating needs write or append"));
                }
                let d: FileData = Arc::new(Mutex::new(FileState {
                    extent: None,
                    bytes: Some(Vec::new()),
                    dirty: true,
                    handles: 0,
                }));
                dir.insert(name.clone(), Node::File(Arc::clone(&d)));
                (d, true)
            }
        };
        {
            let mut st = lock(&data);
            if flags.truncate && !created {
                if !flags.write {
                    return Err(err(ErrorKind::InvalidInput, "truncating needs write"));
                }
                st.bytes = Some(Vec::new());
                st.dirty = true;
            }
            st.handles += 1;
        }
        Ok(Box::new(PackFile { core: Arc::clone(&self.core), data, pos: 0, flags }))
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
        self.maybe_sync();
        let parts = parts(path);
        let mut root = lock(&self.root);
        let (dir, name) = parent_of(&mut root, &parts)?;
        if dir.contains_key(name) {
            return Err(err(ErrorKind::AlreadyExists, "file exists"));
        }
        dir.insert(name.clone(), Node::Dir(BTreeMap::new()));
        Ok(())
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        let parts = parts(path);
        let mut root = lock(&self.root);
        let (dir, name) = parent_of(&mut root, &parts)?;
        match dir.get(name).map(|n| matches!(n, Node::Dir(_))) {
            Some(false) => {
                if let Some(n) = dir.remove(name) {
                    discard(&self.core, &n);
                }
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
        match dir.get(name).map(|n| match n {
            Node::Dir(m) => Some(m.is_empty()),
            Node::File(_) => None,
        }) {
            Some(Some(true)) => {
                dir.remove(name);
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
            return Err(err(ErrorKind::InvalidInput, "a directory cannot move into itself"));
        }
        let mut root = lock(&self.root);
        {
            let (dir, name) = parent_of(&mut root, &to)?;
            if dir.get(name).is_some_and(|n| matches!(n, Node::Dir(m) if !m.is_empty())) {
                return Err(err(ErrorKind::DirectoryNotEmpty, "directory not empty"));
            }
        }
        let node = {
            let (dir, name) = parent_of(&mut root, &from)?;
            dir.remove(name)
                .ok_or_else(|| err(ErrorKind::NotFound, "no such file or directory"))?
        };
        let (dir, name) = parent_of(&mut root, &to)?;
        if let Some(old) = dir.insert(name.clone(), node) {
            discard(&self.core, &old);
        }
        Ok(())
    }
}

/// An open [`PackFs`] file.
struct PackFile {
    core: Arc<Core>,
    data: FileData,
    pos: u64,
    flags: OpenFlags,
}

impl Drop for PackFile {
    fn drop(&mut self) {
        let mut st = lock(&self.data);
        st.handles -= 1;
        if let Err(e) = st.persist(&self.core) {
            *lock(&self.core.failed) = Some(format!("writing a file to the pack: {e}"));
            return;
        }
        if st.handles == 0 {
            st.bytes = None;
        }
    }
}

impl FileOps for PackFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if !self.flags.read {
            return Err(err(ErrorKind::PermissionDenied, "not opened for reading"));
        }
        let mut st = lock(&self.data);
        let data = st.load(&self.core)?;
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
        let mut st = lock(&self.data);
        let data = st.load(&self.core)?;
        if self.flags.append {
            self.pos = data.len() as u64;
        }
        let at = usize::try_from(self.pos).map_err(|_| err(ErrorKind::InvalidInput, "offset too large"))?;
        let end = at
            .checked_add(buf.len())
            .ok_or_else(|| err(ErrorKind::InvalidInput, "offset too large"))?;
        if data.len() < end {
            data.resize(end, 0);
        }
        data[at..end].copy_from_slice(buf);
        st.dirty = true;
        self.pos = end as u64;
        Ok(buf.len())
    }

    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let len = lock(&self.data).len();
        let next = match pos {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(d) => (len as i64).checked_add(d).and_then(|v| u64::try_from(v).ok()),
            SeekFrom::Current(d) => (self.pos as i64).checked_add(d).and_then(|v| u64::try_from(v).ok()),
        };
        self.pos = next.ok_or_else(|| err(ErrorKind::InvalidInput, "seek before the start"))?;
        Ok(self.pos)
    }

    fn len(&self) -> io::Result<u64> {
        Ok(lock(&self.data).len())
    }

    fn set_len(&mut self, len: u64) -> io::Result<()> {
        if !(self.flags.write || self.flags.append) {
            return Err(err(ErrorKind::PermissionDenied, "not opened for writing"));
        }
        let len = usize::try_from(len).map_err(|_| err(ErrorKind::InvalidInput, "length too large"))?;
        let mut st = lock(&self.data);
        st.load(&self.core)?.resize(len, 0);
        st.dirty = true;
        Ok(())
    }

    fn duplicate(&self) -> io::Result<Box<dyn FileOps>> {
        lock(&self.data).handles += 1;
        Ok(Box::new(PackFile {
            core: Arc::clone(&self.core),
            data: Arc::clone(&self.data),
            pos: self.pos,
            flags: self.flags,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pack and index in memory.
    #[derive(Default)]
    struct VecBacking {
        pack: Mutex<Vec<u8>>,
        index: Mutex<Vec<u8>>,
    }

    impl Backing for VecBacking {
        fn size(&self) -> io::Result<u64> {
            Ok(lock(&self.pack).len() as u64)
        }
        fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
            let p = lock(&self.pack);
            let at = offset as usize;
            let src = p.get(at..at + buf.len()).ok_or_else(|| err(ErrorKind::UnexpectedEof, "past the pack"))?;
            buf.copy_from_slice(src);
            Ok(())
        }
        fn write_at(&self, offset: u64, buf: &[u8]) -> io::Result<()> {
            let mut p = lock(&self.pack);
            let end = offset as usize + buf.len();
            if p.len() < end {
                p.resize(end, 0);
            }
            p[offset as usize..end].copy_from_slice(buf);
            Ok(())
        }
        fn read_index(&self) -> io::Result<Vec<u8>> {
            Ok(lock(&self.index).clone())
        }
        fn write_index(&self, bytes: &[u8]) -> io::Result<()> {
            *lock(&self.index) = bytes.to_vec();
            Ok(())
        }
        fn flush(&self) -> io::Result<()> {
            Ok(())
        }
    }

    fn write_file(fs: &PackFs, path: &str, bytes: &[u8]) {
        let flags = OpenFlags { write: true, create: true, truncate: true, ..Default::default() };
        let mut f = fs.open(Path::new(path), flags).unwrap();
        f.write_all_ops(bytes);
    }

    fn read_file(fs: &PackFs, path: &str) -> Vec<u8> {
        let mut f = fs.open(Path::new(path), OpenFlags { read: true, ..Default::default() }).unwrap();
        let mut out = Vec::new();
        let mut buf = [0u8; 7];
        loop {
            let n = f.read(&mut buf).unwrap();
            if n == 0 {
                return out;
            }
            out.extend_from_slice(&buf[..n]);
        }
    }

    trait WriteAll {
        fn write_all_ops(&mut self, b: &[u8]);
    }
    impl WriteAll for Box<dyn FileOps> {
        fn write_all_ops(&mut self, b: &[u8]) {
            let mut at = 0;
            while at < b.len() {
                at += self.write(&b[at..]).unwrap();
            }
        }
    }

    #[test]
    fn a_synced_tree_comes_back_with_its_bytes() {
        let b = Arc::new(VecBacking::default());
        let (fs, opened) = PackFs::open(b.clone());
        assert_eq!(opened, Opened::Fresh);
        fs.create_dir(Path::new("/data")).unwrap();
        fs.create_dir(Path::new("/data/tags")).unwrap();
        write_file(&fs, "/data/tags/a b.txt", b"hello pack");
        write_file(&fs, "/data/empty", b"");
        let s = fs.sync().unwrap();
        assert_eq!((s.files, s.bytes, s.garbage), (2, 10, 0));
        let (again, opened) = PackFs::open(b);
        assert_eq!(opened, Opened::Restored { files: 2, bytes: 10, garbage: 0 });
        assert_eq!(read_file(&again, "/data/tags/a b.txt"), b"hello pack");
        assert_eq!(again.stat(Path::new("/data/empty")).unwrap(), Stat { dir: false, len: 0 });
        assert!(again.stat(Path::new("/data/tags")).unwrap().dir);
    }

    #[test]
    fn a_rewritten_file_leaves_garbage_and_a_removed_one_too() {
        let b = Arc::new(VecBacking::default());
        let (fs, _) = PackFs::open(b);
        write_file(&fs, "/f", b"12345");
        write_file(&fs, "/f", b"123");
        assert_eq!(read_file(&fs, "/f"), b"123");
        write_file(&fs, "/tmp", b"xy");
        fs.rename(Path::new("/tmp"), Path::new("/f")).unwrap();
        fs.remove_file(Path::new("/f")).unwrap();
        let s = fs.sync().unwrap();
        assert_eq!((s.files, s.bytes), (0, 0));
        assert_eq!(s.garbage, 5 + 3 + 2);
    }

    #[test]
    fn a_torn_index_is_a_named_empty_tree() {
        let b = Arc::new(VecBacking::default());
        let (fs, _) = PackFs::open(b.clone());
        write_file(&fs, "/f", b"data");
        fs.sync().unwrap();
        let mut i = lock(&b.index);
        let n = i.len();
        i.truncate(n - 5);
        drop(i);
        let (empty, opened) = PackFs::open(b.clone());
        assert!(matches!(opened, Opened::Damaged(_)), "{opened:?}");
        assert!(empty.list(Path::new("/")).unwrap().is_empty());
    }

    #[test]
    fn an_extent_beyond_the_pack_is_damage() {
        let b = Arc::new(VecBacking::default());
        let (fs, _) = PackFs::open(b.clone());
        write_file(&fs, "/f", b"data");
        fs.sync().unwrap();
        lock(&b.pack).truncate(2);
        let (_, opened) = PackFs::open(b);
        assert!(matches!(&opened, Opened::Damaged(w) if w.contains("beyond the pack")), "{opened:?}");
    }

    #[test]
    fn a_closed_file_is_not_held_in_memory_and_reads_back() {
        let b = Arc::new(VecBacking::default());
        let (fs, _) = PackFs::open(b);
        write_file(&fs, "/f", b"resident?");
        let f = {
            let root = lock(&fs.root);
            match find(&root, &["f".to_owned()]).unwrap() {
                Node::File(f) => Arc::clone(f),
                Node::Dir(_) => unreachable!(),
            }
        };
        assert!(lock(&f).bytes.is_none());
        assert_eq!(read_file(&fs, "/f"), b"resident?");
        assert!(lock(&f).bytes.is_none());
    }

    #[test]
    fn names_with_spaces_and_percent_signs_survive_the_index() {
        assert_eq!(unescape(&escape("a b%c\nd/e")).unwrap(), "a b%c\nd/e");
        let b = Arc::new(VecBacking::default());
        let (fs, _) = PackFs::open(b.clone());
        write_file(&fs, "/100% done", b"x");
        fs.sync().unwrap();
        let (again, _) = PackFs::open(b);
        assert_eq!(read_file(&again, "/100% done"), b"x");
    }

    #[test]
    fn creating_over_a_directory_or_new_over_a_file_is_refused() {
        let (fs, _) = PackFs::open(Arc::new(VecBacking::default()));
        fs.create_dir(Path::new("/d")).unwrap();
        let w = OpenFlags { write: true, create: true, ..Default::default() };
        assert_eq!(fs.open(Path::new("/d"), w).err().unwrap().kind(), ErrorKind::IsADirectory);
        write_file(&fs, "/f", b"1");
        let n = OpenFlags { write: true, create_new: true, ..Default::default() };
        assert_eq!(fs.open(Path::new("/f"), n).err().unwrap().kind(), ErrorKind::AlreadyExists);
    }
}

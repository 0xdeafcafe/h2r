//! [`Overlay`]: read-only files laid over another [`Fs`] (the browser's
//! loose Halo 1 map folders under `/sources`, docs/formats/hostfs/hostfs.md,
//! "The overlay").

use crate::fs::{FileOps, Fs, OpenFlags, Stat};
use crate::mem::parts;
use std::collections::BTreeMap;
use std::io::{self, ErrorKind, SeekFrom};
use std::path::Path;
use std::sync::Arc;

/// Bytes an [`Overlay`] file reads from: the page's `File`, a test's
/// buffer. Never written.
pub trait ReadOnly: Send + Sync {
    /// Size in bytes.
    fn size(&self) -> u64;
    /// Copy up to `buf.len()` bytes at `offset`; 0 at the end.
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize>;
}

impl ReadOnly for Vec<u8> {
    fn size(&self) -> u64 {
        self.len() as u64
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let Some(rest) = usize::try_from(offset).ok().and_then(|o| self.get(o..)) else {
            return Ok(0);
        };
        let n = rest.len().min(buf.len());
        buf[..n].copy_from_slice(&rest[..n]);
        Ok(n)
    }
}

fn refused() -> io::Error {
    io::Error::new(ErrorKind::PermissionDenied, "read-only: a file the page gave")
}

/// Read-only files at paths of their own, over `base`. A directory that
/// holds one of them (and each above it but the root) lists the files and
/// the base's entries there; any other path is the base's. A write,
/// create, remove or rename at or under such a directory is refused
/// ([`ErrorKind::PermissionDenied`]).
pub struct Overlay {
    base: Arc<dyn Fs>,
    files: BTreeMap<Vec<String>, Arc<dyn ReadOnly>>,
}

impl Overlay {
    pub fn new(base: Arc<dyn Fs>) -> Self {
        Self { base, files: BTreeMap::new() }
    }

    /// `source` read at `path`, in place of a file given there before.
    pub fn add(&mut self, path: &Path, source: Arc<dyn ReadOnly>) -> io::Result<()> {
        let p = parts(path);
        if p.is_empty() {
            return Err(io::Error::new(ErrorKind::InvalidInput, "the root"));
        }
        if self.files.keys().any(|k| k.len() != p.len() && (k.starts_with(&p) || p.starts_with(k))) {
            return Err(io::Error::new(ErrorKind::AlreadyExists, "a file and a directory at one path"));
        }
        self.files.insert(p, source);
        Ok(())
    }

    /// Whether `p` is a directory the overlay makes: a proper, non-empty
    /// prefix of a file's path.
    fn is_dir(&self, p: &[String]) -> bool {
        !p.is_empty() && self.files.keys().any(|k| k.len() > p.len() && k.starts_with(p))
    }

    /// Whether `p` is, or is under, a file or directory of the overlay.
    fn owns(&self, p: &[String]) -> bool {
        (1..=p.len()).any(|n| self.files.contains_key(&p[..n]) || self.is_dir(&p[..n]))
    }

    fn guard(&self, path: &Path) -> io::Result<()> {
        if self.owns(&parts(path)) { Err(refused()) } else { Ok(()) }
    }
}

impl Fs for Overlay {
    fn open(&self, path: &Path, flags: OpenFlags) -> io::Result<Box<dyn FileOps>> {
        let p = parts(path);
        let writes = flags.write || flags.append || flags.truncate || flags.create || flags.create_new;
        if let Some(source) = self.files.get(&p) {
            if writes {
                return Err(refused());
            }
            return Ok(Box::new(OverlayFile { source: Arc::clone(source), pos: 0 }));
        }
        if self.is_dir(&p) {
            return Err(io::Error::new(ErrorKind::IsADirectory, "is a directory"));
        }
        if writes && self.owns(&p) {
            return Err(refused());
        }
        self.base.open(path, flags)
    }

    fn stat(&self, path: &Path) -> io::Result<Stat> {
        let p = parts(path);
        if let Some(source) = self.files.get(&p) {
            return Ok(Stat { dir: false, len: source.size() });
        }
        if self.is_dir(&p) {
            return Ok(Stat { dir: true, len: 0 });
        }
        self.base.stat(path)
    }

    fn list(&self, path: &Path) -> io::Result<Vec<(String, Stat)>> {
        let p = parts(path);
        let mine: BTreeMap<String, Stat> = self
            .files
            .iter()
            .filter(|(k, _)| k.len() > p.len() && k.starts_with(&p))
            .map(|(k, source)| {
                let file = k.len() == p.len() + 1;
                let stat = Stat { dir: !file, len: if file { source.size() } else { 0 } };
                (k[p.len()].clone(), stat)
            })
            .collect();
        if mine.is_empty() {
            return self.base.list(path);
        }
        let mut out = match self.base.list(path) {
            Ok(entries) => entries.into_iter().filter(|(n, _)| !mine.contains_key(n)).collect(),
            Err(_) => Vec::new(),
        };
        out.extend(mine);
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(out)
    }

    fn create_dir(&self, path: &Path) -> io::Result<()> {
        self.guard(path)?;
        self.base.create_dir(path)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.guard(path)?;
        self.base.remove_file(path)
    }

    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        self.guard(path)?;
        self.base.remove_dir(path)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.guard(from)?;
        self.guard(to)?;
        self.base.rename(from, to)
    }
}

/// An open [`Overlay`] file: a cursor over its [`ReadOnly`].
struct OverlayFile {
    source: Arc<dyn ReadOnly>,
    pos: u64,
}

impl FileOps for OverlayFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.source.read_at(self.pos, buf)?;
        self.pos += n as u64;
        Ok(n)
    }
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(refused())
    }
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let to = match pos {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(d) => self.source.size().checked_add_signed(d),
            SeekFrom::Current(d) => self.pos.checked_add_signed(d),
        };
        self.pos = to.ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "seek before the start"))?;
        Ok(self.pos)
    }
    fn len(&self) -> io::Result<u64> {
        Ok(self.source.size())
    }
    fn set_len(&mut self, _: u64) -> io::Result<()> {
        Err(refused())
    }
    fn duplicate(&self) -> io::Result<Box<dyn FileOps>> {
        Ok(Box::new(OverlayFile { source: Arc::clone(&self.source), pos: self.pos }))
    }
}

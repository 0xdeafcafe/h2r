//! What the device holds, known by hash ([`crate::parts`]). A file is made in
//! `incoming/` from the version that is there and the blocks that are not,
//! and takes its place only when it is whole and the computer says so. Losing
//! the connection, the power or the app in the middle loses at most the block
//! under way.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

use crate::parts::{self, BLOCK, Id, cut, of_blocks};
use crate::wire::{Has, Queue, Set, Want};

/// The folders of a device's app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Places {
    /// What only this connection fills: it can be sent again, so it may be
    /// where the system makes room.
    pub content: PathBuf,
    /// The game's own folder, with its saves.
    pub data: PathBuf,
    /// Where a module may be loaded from, where the system lets one be.
    pub module: Option<PathBuf>,
}

impl Places {
    pub fn dir(&self, set: Set) -> Option<PathBuf> {
        Some(match set {
            Set::Disc => self.content.join("disc"),
            Set::Seed => self.content.join("seed"),
            Set::Play => self.content.join("play"),
            Set::Shots => self.content.join("shots"),
            Set::Module => self.module.clone()?,
            Set::Maps => self.data.join("maps"),
            Set::Packages => self.data.join("packages"),
            Set::Lightmaps => self.data.join("lightmaps"),
            Set::Saves => self.data.join("disk/Partition1/UDATA"),
        })
    }
}

/// A file on its way in that nobody went on with for this long is of a copy
/// nobody goes on with.
const STALE: Duration = Duration::from_secs(24 * 60 * 60);

/// What a file was when it was last read, so it is not read again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Known {
    size: u64,
    /// In nanoseconds since 1970.
    at: u64,
    id: Id,
}

type Index = BTreeMap<String, Known>;

pub struct Store {
    pub places: Places,
    /// How many bytes may still be written: all there are, but in a test of a
    /// full disk.
    room: Arc<AtomicU64>,
}

/// Whether `e` is that the disk has no room.
pub fn is_full(e: &anyhow::Error) -> bool {
    use io::ErrorKind::{QuotaExceeded, StorageFull};
    e.chain()
        .filter_map(|e| e.downcast_ref::<io::Error>())
        .any(|e| matches!(e.kind(), StorageFull | QuotaExceeded))
}

impl Store {
    pub fn new(places: Places) -> Self {
        Self {
            places,
            room: Arc::new(AtomicU64::new(u64::MAX)),
        }
    }

    /// Nothing is written after `bytes` more, as on a full disk.
    pub fn takes_at_most(&self, bytes: u64) {
        self.room.store(bytes, Ordering::Relaxed);
    }

    /// The size of all that is here whole.
    pub fn held(&self) -> u64 {
        let all = Set::ALL.into_iter().flat_map(|set| self.index(set));
        all.map(|(_, known)| known.size).sum()
    }

    fn dir(&self, set: Set) -> Result<PathBuf> {
        self.places
            .dir(set)
            .context("this device keeps the game's module inside the app")
    }

    fn incoming(&self) -> PathBuf {
        self.places.content.join("incoming")
    }

    /// The files of `set`.
    pub fn files(&self, set: Set) -> Result<Vec<Has>> {
        let dir = self.dir(set)?;
        let index = self.index(set);
        let mut out = Vec::new();
        walk(&dir, &mut String::new(), &mut |path, meta| {
            let at = written(meta);
            let id = index
                .get(path)
                .filter(|k| k.size == meta.len() && k.at == at)
                .map(|k| k.id);
            out.push(Has {
                path: path.to_owned(),
                size: meta.len(),
                id,
                at: at / 1_000_000_000,
            });
        })?;
        Ok(out)
    }

    /// The paths of `files` that `set` lacks. A file that is there and not
    /// known, because something else put it there, is read once.
    pub fn lacks(&self, set: Set, files: &[Want]) -> Result<Vec<String>> {
        let dir = self.dir(set)?;
        let mut index = self.index(set);
        let mut learnt = false;
        let mut lacks = Vec::new();
        for want in files {
            let path = within(&dir, &want.path)?;
            let meta = fs::symlink_metadata(&path)
                .ok()
                .filter(|m| m.is_file() && m.len() == want.size);
            let has = meta.is_some_and(|meta| {
                let at = written(&meta);
                if let Some(known) = index.get(&want.path)
                    && known.size == want.size
                    && known.at == at
                {
                    return known.id == want.id;
                }
                let Ok(id) = read_id(&path) else { return false };
                index.insert(
                    want.path.clone(),
                    Known {
                        size: want.size,
                        at,
                        id,
                    },
                );
                learnt = true;
                id == want.id
            });
            if !has {
                lacks.push(want.path.clone());
            }
        }
        if learnt {
            self.keep(set, &index)?;
        }
        Ok(lacks)
    }

    /// Begins `file`, or goes on with it. What it needs is in [`Part::needs`].
    pub fn begin(&self, file: &Want, blocks: Vec<Id>) -> Result<Part> {
        ensure!(
            blocks.len() as u64 == parts::count(file.size),
            "the blocks don't fit the file's size"
        );
        ensure!(
            of_blocks(file.size, &blocks) == file.id,
            "the blocks are not that file's"
        );
        let dir = self.incoming();
        fs::create_dir_all(&dir)?;
        let whole = dir.join(format!("{}.whole", file.id));
        if fs::symlink_metadata(&whole).is_ok_and(|m| m.is_file() && m.len() == file.size) {
            return Ok(Part {
                file: None,
                path: whole.clone(),
                whole,
                size: file.size,
                blocks,
                needs: Vec::new(),
                room: Arc::clone(&self.room),
            });
        }
        let path = dir.join(format!("{}.part", file.id));
        if !path.is_file()
            && let Some(like) = self.like(file)
        {
            // On Apple's disks this copy shares the file's blocks and takes
            // no room of its own.
            fs::copy(like, &path)?;
        }
        let mut part = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)?;
        part.set_len(file.size)?;
        let (_, there) = cut(&mut part, |_| true)?;
        let needs = (0..blocks.len())
            .filter(|i| there.get(*i) != Some(&blocks[*i]))
            .map(|i| i as u32)
            .collect();
        Ok(Part {
            file: Some(part),
            path,
            whole,
            size: file.size,
            blocks,
            needs,
            room: Arc::clone(&self.room),
        })
    }

    /// A file that is likely most of `file`: the same one elsewhere, or
    /// another version of it.
    fn like(&self, file: &Want) -> Option<PathBuf> {
        let mut same_name = None;
        for set in Set::ALL {
            let Some(dir) = self.places.dir(set) else {
                continue;
            };
            for (path, known) in self.index(set) {
                let at = dir.join(&path);
                if !at.is_file() {
                    continue;
                }
                if known.id == file.id {
                    return Some(at);
                }
                if path == file.path
                    || name(&path).eq_ignore_ascii_case(name(&file.path)) && same_name.is_none()
                {
                    same_name = Some(at);
                }
            }
        }
        same_name
    }

    /// Puts what came in its place. `files` are all of `set` that this
    /// computer knows of; with `only` the rest goes.
    pub fn commit(&self, set: Set, files: &[Want], only: bool) -> Result<()> {
        let dir = self.dir(set)?;
        ensure!(
            !only || !matches!(set, Set::Saves | Set::Maps | Set::Packages),
            "these are the player's: nothing takes them away as a whole"
        );
        let lacks = self.lacks(set, files)?;
        let mut index = self.index(set);
        for (at, want) in files
            .iter()
            .enumerate()
            .filter(|(_, w)| lacks.contains(&w.path))
        {
            let whole = self.incoming().join(format!("{}.whole", want.id));
            ensure!(whole.is_file(), "{} has not come whole", want.path);
            let to = within(&dir, &want.path)?;
            fs::create_dir_all(to.parent().context("a file with no folder")?)?;
            // The same file twice in a set is copied for all but the last.
            if files[at + 1..]
                .iter()
                .any(|w| w.id == want.id && lacks.contains(&w.path))
            {
                copy_to(&whole, &to)?;
            } else {
                // The game's folder can be on another disk than `incoming`.
                move_to(&whole, &to)?;
            }
            let meta = fs::symlink_metadata(&to)?;
            index.insert(
                want.path.clone(),
                Known {
                    size: want.size,
                    at: written(&meta),
                    id: want.id,
                },
            );
        }
        if only {
            let mut gone = Vec::new();
            walk(&dir, &mut String::new(), &mut |path, _| {
                if !files.iter().any(|w| w.path == path) {
                    gone.push(path.to_owned());
                }
            })?;
            for path in gone {
                fs::remove_file(within(&dir, &path)?)?;
                index.remove(&path);
            }
        }
        self.keep(set, &index)?;
        Ok(())
    }

    /// Whether putting `files` in `set` only adds to it: none that is there
    /// would change.
    pub fn only_adds(&self, set: Set, files: &[Want]) -> Result<bool> {
        let dir = self.dir(set)?;
        let lacks = self.lacks(set, files)?;
        for path in &lacks {
            if fs::symlink_metadata(within(&dir, path)?).is_ok() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn queue_file(&self) -> PathBuf {
        self.places.content.join("queue.json")
    }

    /// What of the disc is still to come, as the computer said it last.
    pub fn queue(&self) -> Queue {
        fs::read(self.queue_file())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn keep_queue(&self, queue: &Queue) -> Result<()> {
        let path = self.queue_file();
        fs::create_dir_all(&self.places.content)?;
        let new = path.with_extension("new");
        fs::write(&new, serde_json::to_vec(queue)?)?;
        fs::rename(new, path)?;
        Ok(())
    }

    /// Takes away what is left of copies nobody went on with. One of another
    /// set may be half here, and goes on after this.
    pub fn tidy(&self) {
        self.tidy_older(STALE);
    }

    fn tidy_older(&self, than: Duration) {
        let now = SystemTime::now();
        for entry in fs::read_dir(self.incoming()).into_iter().flatten().flatten() {
            let old = entry
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|at| now.duration_since(at).is_ok_and(|age| age >= than));
            if old {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    pub fn remove(&self, set: Set, paths: &[String]) -> Result<()> {
        let dir = self.dir(set)?;
        let mut index = self.index(set);
        for path in paths {
            let at = within(&dir, path)?;
            match fs::symlink_metadata(&at) {
                Ok(meta) if meta.is_dir() => fs::remove_dir_all(&at)?,
                Ok(_) => fs::remove_file(&at)?,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
            let under = format!("{path}/");
            index.retain(|known, _| known != path && !known.starts_with(&under));
        }
        self.keep(set, &index)
    }

    pub fn open(&self, set: Set, path: &str) -> Result<(u64, File)> {
        let at = within(&self.dir(set)?, path)?;
        let file = File::open(&at).with_context(|| format!("{path} is not there"))?;
        Ok((file.metadata()?.len(), file))
    }

    fn index_file(&self, set: Set) -> PathBuf {
        let name = serde_json::to_value(set)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default();
        self.places
            .content
            .join("index")
            .join(format!("{name}.json"))
    }

    /// What is known of `set`. One that can't be read is as if nothing was:
    /// the files are read again.
    fn index(&self, set: Set) -> Index {
        fs::read(self.index_file(set))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn keep(&self, set: Set, index: &Index) -> Result<()> {
        let path = self.index_file(set);
        fs::create_dir_all(path.parent().context("no folder")?)?;
        let new = path.with_extension("new");
        fs::write(&new, serde_json::to_vec(index)?)?;
        fs::rename(new, path)?;
        Ok(())
    }
}

/// A file on its way in.
pub struct Part {
    file: Option<File>,
    path: PathBuf,
    whole: PathBuf,
    size: u64,
    blocks: Vec<Id>,
    /// The blocks that are to come, in order.
    pub needs: Vec<u32>,
    room: Arc<AtomicU64>,
}

impl Part {
    /// The file it is made in, for whoever gives it up.
    pub fn at(&self) -> &Path {
        &self.path
    }

    fn takes_room(&self, bytes: u64) -> io::Result<()> {
        let left = self.room.load(Ordering::Relaxed);
        if left < bytes {
            return Err(io::ErrorKind::StorageFull.into());
        }
        if left != u64::MAX {
            self.room.store(left - bytes, Ordering::Relaxed);
        }
        Ok(())
    }

    /// The bytes that are to come.
    pub fn to_come(&self) -> u64 {
        let needs = self.needs.iter();
        needs.map(|n| parts::len(self.size, u64::from(*n))).sum()
    }

    /// Takes one block. One that is not what it should be is refused.
    pub fn take(&mut self, n: u32, bytes: &[u8]) -> Result<()> {
        let want = self
            .blocks
            .get(n as usize)
            .context("a block past the end")?;
        ensure!(
            bytes.len() as u64 == parts::len(self.size, u64::from(n)) && Id::of(bytes) == *want,
            "a block came damaged"
        );
        self.takes_room(bytes.len() as u64)?;
        let file = self.file.as_mut().context("the file is whole")?;
        file.seek(SeekFrom::Start(u64::from(n) * BLOCK))?;
        file.write_all(bytes)?;
        self.needs.retain(|i| *i != n);
        Ok(())
    }

    /// The file is whole, and waits for [`Store::commit`].
    pub fn finish(self) -> Result<()> {
        if !self.needs.is_empty() {
            bail!("{} blocks have not come", self.needs.len());
        }
        if let Some(file) = self.file {
            file.sync_all()?;
            drop(file);
            fs::rename(self.path, self.whole)?;
        }
        Ok(())
    }
}

fn name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn read_id(path: &Path) -> io::Result<Id> {
    let (size, blocks) = cut(File::open(path)?, |_| true)?;
    Ok(of_blocks(size, &blocks))
}

fn written(meta: &fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos() as u64)
}

/// `path` in `dir`: plain names only, and never through a link.
fn within(dir: &Path, path: &str) -> Result<PathBuf> {
    let relative = Path::new(path);
    ensure!(
        !path.is_empty()
            && !path.contains('\\')
            && relative
                .components()
                .all(|c| matches!(c, Component::Normal(_))),
        "{path} is not a path inside its folder"
    );
    let mut at = dir.to_owned();
    for part in relative.components() {
        at.push(part);
        ensure!(!at.is_symlink(), "{path} goes through a link");
    }
    Ok(at)
}

fn move_to(from: &Path, to: &Path) -> Result<()> {
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    copy_to(from, to)?;
    fs::remove_file(from)?;
    Ok(())
}

/// `to` is `from` or as it was: a copy with no room leaves nothing.
fn copy_to(from: &Path, to: &Path) -> io::Result<()> {
    let beside = to.with_added_extension("new");
    let done = fs::copy(from, &beside).and_then(|_| fs::rename(&beside, to));
    if done.is_err() {
        let _ = fs::remove_file(&beside);
    }
    done
}

/// Every file below `dir`, with its path there. A folder that is not there
/// has none; links are no files.
fn walk(dir: &Path, at: &mut String, each: &mut impl FnMut(&str, &fs::Metadata)) -> Result<()> {
    let entries = match fs::read_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        entries => entries?,
    };
    let mut entries = entries.collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let long = at.len();
        if !at.is_empty() {
            at.push('/');
        }
        at.push_str(&name);
        let meta = entry.metadata()?;
        if meta.is_dir() {
            walk(&entry.path(), at, each)?;
        } else if meta.is_file() {
            each(at, &meta);
        }
        at.truncate(long);
    }
    Ok(())
}

/// The bytes of block `n` of a file of `size` bytes that `from` holds.
pub fn block(from: &mut (impl Read + Seek), size: u64, n: u32) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0; parts::len(size, u64::from(n)) as usize];
    from.seek(SeekFrom::Start(u64::from(n) * BLOCK))?;
    from.read_exact(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
pub(crate) mod tests;

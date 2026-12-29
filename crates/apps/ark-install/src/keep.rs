//! Keeping what ick converted in a folder of somebody's choice
//! (docs/games/h1/asset-store.md, "Keeping the store elsewhere").
//!
//! The store is `<data>/tags` to everything that reads it. Kept elsewhere,
//! that is a link to the folder it is in, so nothing else has to know.
//!
//! On one disk the folder itself is moved, which takes no time and no room.
//! On another the files are copied:
//!
//! | Stage | Does | Stopped here |
//! |---|---|---|
//! | carry | moves the folder on its own disk, then turns `<data>/tags` to it | is done again |
//! | copy | copies each file under another name, reads it back, then gives it its own | goes on with the files that are not there yet |
//! | switch | copies what changed meanwhile, then turns `<data>/tags` to the new folder | is done again |
//! | clear | removes the files that were copied from where they were | removes the rest |
//!
//! [`RECEIPT`] in the data root says which it is in. No file is removed
//! before all of them are in the new place and the store is read from there.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use content::store::tags_root;
use sha2::{Digest, Sha256};

use crate::disk_room;

/// The folder that is made in the one that was chosen.
pub const FOLDER: &str = "ick converted levels";
/// What says that a move is not done, in the data root.
const RECEIPT: &str = "tags-move.txt";
/// The files that were copied, by their paths in the store, a line each:
/// nothing else in the new folder is ick's to remove.
const COPIED: &str = "tags-move-copied.txt";
/// Where the files are copied to on their way back to the data root.
const COMING: &str = "tags-coming";
/// Where they stay until they are removed from the data root.
const LEAVING: &str = "tags-leaving";
/// What a file ends in until it was read back.
const PART: &str = "ick-part";
/// The file every store has.
const MARK: &str = "repo.txt";
/// Room that is left on the disk they go to.
const SPARE: u64 = 1 << 30;
/// The coarsest a disk keeps a file's time.
const TIME: Duration = Duration::from_secs(2);

/// Where the converted levels are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub path: PathBuf,
    /// Not in the data root.
    pub elsewhere: bool,
    /// The folder can be reached now.
    pub there: bool,
}

pub fn place(data: &Path) -> Place {
    let tags = tags_root(data);
    match fs::read_link(&tags) {
        Ok(path) => Place { path, elsewhere: true, there: tags.is_dir() },
        Err(_) => Place { path: tags, elsewhere: false, there: true },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Carry,
    Copy,
    Switch,
    Clear,
}

impl Stage {
    const ALL: [(Self, &'static str); 4] = [(Self::Carry, "carry"), (Self::Copy, "copy"), (Self::Switch, "switch"), (Self::Clear, "clear")];
}

/// A move that is not done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move {
    pub stage: Stage,
    /// The folder the files go to.
    to: PathBuf,
    /// The folder they are removed from.
    old: PathBuf,
}

impl Move {
    /// Where the converted levels will be.
    pub fn goes_to(&self, data: &Path) -> PathBuf {
        if self.home(data) { tags_root(data) } else { self.to.clone() }
    }

    fn home(&self, data: &Path) -> bool {
        self.to == data.join(COMING)
    }

    fn write(&self, data: &Path) -> Result<(), String> {
        let stage = Stage::ALL.iter().find(|s| s.0 == self.stage).map_or("", |s| s.1);
        let text = format!("{stage}\n{}\n{}\n", self.to.display(), self.old.display());
        let part = data.join(format!("{RECEIPT}.part"));
        fs::write(&part, text).and_then(|()| fs::rename(&part, data.join(RECEIPT))).map_err(|e| format!("what is being moved could not be noted down: {e}"))
    }
}

/// The move that was begun and is not done.
pub fn unfinished(data: &Path) -> Option<Move> {
    let text = fs::read_to_string(data.join(RECEIPT)).ok()?;
    let mut lines = text.lines();
    let stage = lines.next()?;
    let stage = Stage::ALL.iter().find(|s| s.1 == stage)?.0;
    Some(Move { stage, to: lines.next()?.into(), old: lines.next()?.into() })
}

/// Begin to keep the converted levels in `folder`, or with none in the data
/// root again. [`run`] does the work.
pub fn begin(data: &Path, folder: Option<&Path>) -> Result<Move, String> {
    if unfinished(data).is_some() {
        return Err("They are being moved already".to_owned());
    }
    let now = place(data);
    if !now.there {
        return Err(format!("They are in {}, which can't be reached now", now.path.display()));
    }
    if !now.path.join(MARK).is_file() {
        return Err("Nothing was converted yet, so there is nothing to move".to_owned());
    }
    let to = match folder {
        None if !now.elsewhere => return Err("They are kept there already".to_owned()),
        None => data.join(COMING),
        Some(folder) => {
            let real = |p: &Path| fs::canonicalize(p).map_err(|e| format!("{} can't be used: {e}", p.display()));
            let (into, from, data) = (real(folder)?, real(&now.path)?, real(data)?);
            if into == from || (now.elsewhere && from.parent() == Some(into.as_path())) {
                return Err("They are kept there already".to_owned());
            }
            if into.starts_with(&from) || into.starts_with(&data) {
                return Err("That folder is one of ick's own. Choose one outside it".to_owned());
            }
            into.join(FOLDER)
        }
    };
    if fs::read_dir(&to).is_ok_and(|mut d| d.next().is_some()) {
        return Err(format!("There is something in {} already. Choose another folder, or move that away first", to.display()));
    }
    fs::create_dir_all(&to).map_err(|e| format!("nothing can be written in {}: {e}", to.display()))?;
    let old = if now.elsewhere { now.path } else { data.join(LEAVING) };
    let _ = fs::remove_file(data.join(COPIED));
    let m = Move { stage: Stage::Copy, to, old };
    m.write(data)?;
    Ok(m)
}

/// How far a move is, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Far {
    pub done: u64,
    pub total: u64,
    /// The copies are all there, and the files they are of go.
    pub clearing: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Done,
    Stopped,
}

/// Go on with the move that was begun until it is done or `stop` is set.
pub fn run(data: &Path, stop: &AtomicBool, say: &mut dyn FnMut(Far)) -> Result<End, String> {
    let mut m = unfinished(data).ok_or("Nothing is being moved")?;
    // Nothing is in the new folder yet, so the old one may go there whole.
    let fresh = m.stage == Stage::Copy && fs::read_dir(&m.to).is_ok_and(|mut d| d.next().is_none());
    if fresh || m.stage == Stage::Carry {
        m.stage = Stage::Carry;
        m.write(data)?;
        if carry(data, &m)? {
            end(data)?;
            return Ok(End::Done);
        }
        m.stage = Stage::Copy;
        m.write(data)?;
    }
    copies(data, m, stop, say)
}

/// Move the folder itself and turn `<data>/tags` to it, from wherever this
/// got to. Whether it went: a disk can't give a folder to another.
fn carry(data: &Path, m: &Move) -> Result<bool, String> {
    let tags = tags_root(data);
    let wrong = |e: io::Error| format!("ick could not be turned to {}: {e}", m.goes_to(data).display());
    let linked = fs::read_link(&tags).is_ok();
    if m.home(data) {
        if m.old.join(MARK).is_file() {
            if linked {
                unlink(&tags).map_err(wrong)?;
            }
            if fs::rename(&m.old, &tags).is_err() {
                link(&m.old, &tags).map_err(wrong)?;
                return Ok(false);
            }
        }
        if !tags.join(MARK).is_file() {
            return Err(format!("{} can't be reached now. Go on when it is there again", m.old.display()));
        }
        let _ = fs::remove_dir(&m.to);
        return Ok(true);
    }
    let from = if m.old == data.join(LEAVING) { &tags } else { &m.old };
    if !m.to.join(MARK).is_file() {
        // Not every system puts a folder in the place of an empty one.
        let gone = fs::remove_dir(&m.to);
        if gone.is_err() || fs::rename(from, &m.to).is_err() {
            fs::create_dir_all(&m.to).map_err(wrong)?;
            return Ok(false);
        }
    }
    if fs::read_link(&tags).is_ok() {
        unlink(&tags).map_err(wrong)?;
    }
    if let Err(e) = link(&m.to, &tags) {
        // Back to how it was, which is whole.
        let back = fs::rename(&m.to, from).and_then(|()| if linked { link(from, &tags) } else { Ok(()) });
        return Err(wrong(back.err().unwrap_or(e)));
    }
    Ok(true)
}

/// Move them by copying each file.
fn copies(data: &Path, mut m: Move, stop: &AtomicBool, say: &mut dyn FnMut(Far)) -> Result<End, String> {
    if !m.to.is_dir() && !(m.home(data) && m.stage != Stage::Copy) {
        return Err(format!("{} can't be reached now. What was copied is kept: go on when it is there again", m.to.display()));
    }
    if m.stage == Stage::Copy {
        let from = tags_root(data);
        if !copy_all(data, &from, &m.to, stop, say)? {
            return Ok(End::Stopped);
        }
        m.stage = Stage::Switch;
        // An extract or a sweep would change what was looked at last.
        let lock = File::options().create(true).truncate(false).write(true).open(from.join(tag_repo_build::compile::LOCK_FILE)).map_err(|e| e.to_string())?;
        lock.lock().map_err(|e| format!("the converted levels are in use: {e}"))?;
        same_again(data, &from, &m.to)?;
        flush();
        m.write(data)?;
        // A folder with an open file in it can't be moved everywhere.
        drop(lock);
        switch(data, &m)?;
    } else if m.stage == Stage::Switch {
        switch(data, &m)?;
    }
    if m.stage == Stage::Switch {
        // What was written there in the moment before.
        late(&m.old, &tags_root(data))?;
        m.stage = Stage::Clear;
        m.write(data)?;
    }
    if !clear(data, &m, stop, say)? {
        return Ok(End::Stopped);
    }
    end(data)?;
    Ok(End::Done)
}

fn end(data: &Path) -> Result<(), String> {
    let _ = fs::remove_file(data.join(COPIED));
    fs::remove_file(data.join(RECEIPT)).map_err(|e| e.to_string())
}

/// Whether `run` copied the file at a path of the store.
fn copied(data: &Path) -> impl Fn(&Path) -> bool + use<> {
    let text = fs::read_to_string(data.join(COPIED)).unwrap_or_default();
    let names: BTreeSet<PathBuf> = text.lines().map(PathBuf::from).collect();
    move |at| names.contains(at) || at.extension().is_some_and(|e| e == PART)
}

/// Leave the files where they were: what was copied of them goes. None of
/// it can be undone once the store is read from the new place.
pub fn leave(data: &Path) -> Result<(), String> {
    let m = unfinished(data).ok_or("Nothing is being moved")?;
    if m.stage != Stage::Copy {
        return Err("They are in the new place already. Go on, and what is left at the old one goes".to_owned());
    }
    if m.to.is_dir() {
        let ours = copied(data);
        for f in files(&m.to).map_err(|e| e.to_string())?.iter().filter(|f| ours(&f.at)) {
            fs::remove_file(m.to.join(&f.at)).map_err(|e| format!("{}: {e}", m.to.join(&f.at).display()))?;
        }
        empty(&m.to);
    }
    end(data)
}

/// The folder the converted levels were in has another name now, or its
/// disk another letter: `folder`, or the one ick made in it.
pub fn found(data: &Path, folder: &Path) -> Result<(), String> {
    let now = place(data);
    if !now.elsewhere || now.there {
        return Err("They are where they were".to_owned());
    }
    let store = |p: &PathBuf| p.join(MARK).is_file();
    let to = [folder.to_owned(), folder.join(FOLDER)].into_iter().find(store).ok_or_else(|| format!("There are no converted levels in {}", folder.display()))?;
    let tags = tags_root(data);
    unlink(&tags).and_then(|()| link(&to, &tags)).map_err(|e| e.to_string())?;
    match unfinished(data) {
        Some(m) if m.to == now.path => Move { to, ..m }.write(data),
        _ => Ok(()),
    }
}

/// One file of the store, by its path in it.
struct Entry {
    at: PathBuf,
    len: u64,
    time: SystemTime,
}

fn files(root: &Path) -> io::Result<Vec<Entry>> {
    let (mut out, mut todo) = (Vec::new(), vec![PathBuf::new()]);
    while let Some(dir) = todo.pop() {
        for entry in fs::read_dir(root.join(&dir))? {
            let entry = entry?;
            let at = dir.join(entry.file_name());
            // One that went while this runs is not there to be copied.
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                todo.push(at);
            } else if at != Path::new(tag_repo_build::compile::LOCK_FILE) {
                out.push(Entry { at, len: meta.len(), time: meta.modified()? });
            }
        }
    }
    out.sort_by(|a, b| a.at.cmp(&b.at));
    Ok(out)
}

/// `to` has `f` as it is: it only has its own name once it was read back.
fn has(to: &Path, f: &Entry) -> bool {
    let Ok(meta) = fs::metadata(to.join(&f.at)) else { return false };
    let apart = |a: SystemTime, b: SystemTime| a.duration_since(b).unwrap_or_else(|e| e.duration());
    meta.len() == f.len && meta.modified().is_ok_and(|t| apart(t, f.time) <= TIME)
}

/// Copy what `to` has not got yet. Whether it got to the end.
fn copy_all(data: &Path, from: &Path, to: &Path, stop: &AtomicBool, say: &mut dyn FnMut(Far)) -> Result<bool, String> {
    let all = files(from).map_err(|e| format!("{}: {e}", from.display()))?;
    let (there, left): (Vec<&Entry>, Vec<&Entry>) = all.iter().partition(|f| has(to, f));
    let bytes = |some: &[&Entry]| some.iter().map(|f| f.len).sum::<u64>();
    let need = bytes(&left);
    if let Some(free) = disk_room::free(to).filter(|free| *free < need.saturating_add(SPARE)) {
        let gb = |n: u64| n as f64 / f64::from(1 << 30);
        return Err(format!("They need {:.1} GB more, and there is {:.1} GB free where they go", gb(need.saturating_add(SPARE) - free), gb(free)));
    }
    let mut far = Far { done: bytes(&there), total: bytes(&there) + need, clearing: false };
    say(far);
    for f in left {
        if stop.load(Ordering::Relaxed) {
            return Ok(false);
        }
        copy(from, to, f, Some(&data.join(COPIED)))?;
        far.done += f.len;
        say(far);
    }
    Ok(true)
}

/// Copy one file, read it back, and only then give it its name, which is
/// put down in `list` first.
fn copy(from: &Path, to: &Path, f: &Entry, list: Option<&Path>) -> Result<(), String> {
    let (source, target) = (from.join(&f.at), to.join(&f.at));
    let wrong = |e: io::Error| format!("{}: {e}", target.display());
    let mut name = target.file_name().unwrap_or_default().to_owned();
    name.push(format!(".{PART}"));
    let part = target.with_file_name(name);
    if let Some(dir) = target.parent() {
        fs::create_dir_all(dir).map_err(wrong)?;
    }
    let mut read = match File::open(&source) {
        // An import took it away meanwhile.
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        file => file.map_err(|e| format!("{}: {e}", source.display()))?,
    };
    let mut write = File::create(&part).map_err(wrong)?;
    let first = hashed(&mut read, Some(&mut write)).map_err(wrong)?;
    // Without its time it is only copied once more after a stop.
    let _ = write.set_modified(f.time);
    drop(write);
    let second = File::open(&part).and_then(|mut file| hashed(&mut file, None)).map_err(wrong)?;
    if first != second {
        let _ = fs::remove_file(&part);
        return Err(format!("{} was not the same once it was written. The disk may be failing. Nothing was removed", target.display()));
    }
    if let Some(list) = list {
        let mut list = File::options().create(true).append(true).open(list).map_err(wrong)?;
        writeln!(list, "{}", f.at.display()).map_err(wrong)?;
    }
    fs::rename(&part, &target).map_err(wrong)
}

fn hashed(from: &mut File, mut to: Option<&mut File>) -> io::Result<[u8; 32]> {
    let (mut hash, mut buffer) = (Sha256::new(), vec![0; 1 << 20]);
    loop {
        let n = from.read(&mut buffer)?;
        if n == 0 {
            return Ok(hash.finalize().into());
        }
        hash.update(&buffer[..n]);
        if let Some(to) = &mut to {
            to.write_all(&buffer[..n])?;
        }
    }
}

/// Make `to` what `from` is now, with nothing writing there.
fn same_again(data: &Path, from: &Path, to: &Path) -> Result<(), String> {
    let all = files(from).map_err(|e| e.to_string())?;
    for f in all.iter().filter(|f| !has(to, f)) {
        copy(from, to, f, Some(&data.join(COPIED)))?;
    }
    // What was copied and has gone from the store since.
    let names: BTreeSet<&Path> = all.iter().map(|f| f.at.as_path()).collect();
    let ours = copied(data);
    for f in files(to).map_err(|e| e.to_string())?.iter().filter(|f| !names.contains(f.at.as_path()) && ours(&f.at)) {
        fs::remove_file(to.join(&f.at)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Turn `<data>/tags` to the new folder, from wherever this got to.
fn switch(data: &Path, m: &Move) -> Result<(), String> {
    let tags = tags_root(data);
    let now = fs::read_link(&tags).ok();
    let done = |r: io::Result<()>| r.map_err(|e| format!("ick could not be turned to {}: {e}", m.goes_to(data).display()));
    if m.home(data) {
        if m.to.is_dir() {
            if now.is_some() {
                done(unlink(&tags))?;
            }
            done(fs::rename(&m.to, &tags))?;
        }
        return Ok(());
    }
    if now.as_ref() == Some(&m.to) {
        return Ok(());
    }
    if now.is_some() {
        done(unlink(&tags))?;
    } else if tags.is_dir() {
        done(fs::rename(&tags, &m.old))?;
    }
    if let Err(e) = link(&m.to, &tags) {
        // Back to how it was, which is whole.
        let back = if m.old == data.join(LEAVING) { fs::rename(&m.old, &tags) } else { link(&m.old, &tags) };
        return done(back.and(Err(e)));
    }
    Ok(())
}

/// Copy what `old` got after it was last looked at.
fn late(old: &Path, to: &Path) -> Result<(), String> {
    if !old.is_dir() {
        return Ok(());
    }
    for f in files(old).map_err(|e| e.to_string())? {
        let there = fs::metadata(to.join(&f.at)).and_then(|m| m.modified()).ok();
        if there.is_none_or(|t| f.time.duration_since(t).is_ok_and(|by| by > TIME)) {
            copy(old, to, &f, None)?;
        }
    }
    Ok(())
}

/// Remove the files from where they were. Whether it got to the end.
fn clear(data: &Path, m: &Move, stop: &AtomicBool, say: &mut dyn FnMut(Far)) -> Result<bool, String> {
    if !m.old.is_dir() {
        // Its disk is away, or all of it went already.
        let gone = m.old.parent().is_some_and(Path::is_dir);
        return if gone { Ok(true) } else { Err(format!("{} can't be reached now. What is there goes when it is there again", m.old.display())) };
    }
    if !tags_root(data).join(MARK).is_file() {
        return Err(format!("{} can't be reached now, so nothing was removed from {}", m.goes_to(data).display(), m.old.display()));
    }
    let all = files(&m.old).map_err(|e| e.to_string())?;
    let mut far = Far { done: 0, total: all.iter().map(|f| f.len).sum(), clearing: true };
    for f in &all {
        if stop.load(Ordering::Relaxed) {
            return Ok(false);
        }
        let file = m.old.join(&f.at);
        fs::remove_file(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        far.done += f.len;
        say(far);
    }
    let _ = fs::remove_file(m.old.join(tag_repo_build::compile::LOCK_FILE));
    empty(&m.old);
    Ok(true)
}

/// Remove `dir` and the folders in it that have nothing in them.
fn empty(dir: &Path) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())) {
        empty(&entry.path());
    }
    let _ = fs::remove_dir(dir);
}

/// Have the disks write what they hold before anything is removed.
fn flush() {
    #[cfg(unix)]
    // SAFETY: it takes nothing and can't fail.
    unsafe {
        libc::sync();
    }
}

#[cfg(unix)]
fn link(to: &Path, at: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(to, at)
}

#[cfg(unix)]
fn unlink(at: &Path) -> io::Result<()> {
    fs::remove_file(at)
}

/// A junction, which unlike a symbolic link asks for no rights.
#[cfg(windows)]
fn link(to: &Path, at: &Path) -> io::Result<()> {
    // `mklink` does not read the long form that `canonicalize` gives.
    let to = to.to_string_lossy();
    let to = to.strip_prefix(r"\\?\").unwrap_or(&to);
    let out = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(at).arg(to).output()?;
    if out.status.success() { Ok(()) } else { Err(io::Error::other(String::from_utf8_lossy(&out.stderr).trim().to_owned())) }
}

#[cfg(windows)]
fn unlink(at: &Path) -> io::Result<()> {
    fs::remove_dir(at)
}

#[cfg(test)]
#[path = "keep_tests.rs"]
mod tests;

//! What the Building tool needs of a level, read off the disc before anyone
//! asks for it (docs/apps/studio/building-tool.md, "Ready before it is
//! opened").
//!
//! [`prepare`] does one level: its own pieces (`building_kit::Kept`) and its
//! whole structures (`building_chunks::Stock`), each a file of the cache
//! folder. [`prepare_pack`] cuts one level's structures into the player's
//! pack. Both leave alone what is there already for this disc and this
//! build's rules, both stop when they are told to, and what they write is
//! whole or not there. Whoever calls them says which level comes next.
//!
//! The files hold the game's own geometry and belong nowhere else.
use std::collections::BTreeMap;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use building_chunks::Stock;
use building_kit::{Kept, Library, Settings, Structure, Style};
use editor_core::MapSource;

use crate::building::{self, Placements};
use crate::chunks::{self, cut_key};
use crate::looks::Looks;
use crate::pack;

/// Structures cut at once behind someone's back: each holds a copy of what
/// it is cut from, and the window and the game go on.
const AT_ONCE: usize = 2;
/// Between two looks at whether another has let go of a level.
const LOOK: Duration = Duration::from_millis(100);

/// What came of preparing a level.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Prepared {
    /// It was there already.
    AsKept,
    Made,
    /// It was told to stop. What it had not finished is not there.
    Stopped,
}

/// Says whether to stop. It is asked often, from any thread.
pub type Stop<'a> = &'a (dyn Fn() -> bool + Sync);

/// The two files of a level.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Files {
    pieces: PathBuf,
    whole: PathBuf,
    lock: PathBuf,
}

impl Files {
    /// Named by the level's map as the disc has it and by the rules it is cut
    /// by, so that another disc's or another build's are not taken for them.
    fn new(source: &MapSource, level: &str, dir: &Path) -> Result<Files> {
        let key = cut_key(source, level)?;
        Ok(Files {
            pieces: dir.join(format!("{key}-{}.pieces", building_kit::keep::CUT)),
            whole: dir.join(format!("{key}.whole")),
            lock: dir.join(format!("{level}.lock")),
        })
    }

    fn are_there(&self) -> bool {
        self.pieces.is_file() && self.whole.is_file()
    }
}

/// The levels the Building tool reads, in the order of its styles.
pub fn levels(source: &MapSource) -> Result<Vec<String>> {
    let styles = chunks::styles(source)?;
    Ok(styles.into_iter().flat_map(|s| s.levels).collect())
}

/// Reads one level for the Building tool and keeps it in `out_dir`, which is
/// [`chunks::FOLDER`] of the cache folder. One level is held in memory at a
/// time. Another that prepares the same level is waited for.
pub fn prepare(source: &MapSource, level: &str, out_dir: &Path, stop: Stop) -> Result<Prepared> {
    let files = Files::new(source, level, out_dir)?;
    if files.are_there() {
        return Ok(Prepared::AsKept);
    }
    let Some(_held) = hold(&files, stop)? else {
        return Ok(Prepared::Stopped);
    };
    // Whoever had it may have made it.
    if files.are_there() {
        return Ok(Prepared::AsKept);
    }
    if !files.pieces.is_file() {
        let Some(kept) = cut_pieces(source, level, stop)? else {
            return Ok(Prepared::Stopped);
        };
        keep(&files.pieces, level, &kept.to_bytes())?;
    }
    if !files.whole.is_file() {
        let Some(stock) = chunks::cut_while(source, level, AT_ONCE, stop)? else {
            return Ok(Prepared::Stopped);
        };
        let bytes = stock.to_bytes().context("the structures do not write")?;
        keep(&files.whole, level, &bytes)?;
    }
    Ok(Prepared::Made)
}

/// Cuts the structures of one level into the pack of the data directory
/// `data`, with their pictures. A level no structure is named of is done at
/// once.
pub fn prepare_pack(source: &MapSource, level: &str, data: &Path, stop: Stop) -> Result<Prepared> {
    let mut recipes = chunks::recipes()?.structures;
    recipes.retain(|r| r.level == level);
    if stop() {
        return Ok(Prepared::Stopped);
    }
    match pack::add_while(source, data, &recipes, Some(&pack::portrait), stop)? {
        None => Ok(Prepared::Stopped),
        Some(0) => Ok(Prepared::AsKept),
        Some(_) => Ok(Prepared::Made),
    }
}

/// Which of some levels are ready, for a window that asks each second: where
/// each is kept is worked out once, since that reads the disc.
#[derive(Clone, Debug, Default)]
pub struct Shelf {
    files: BTreeMap<String, Files>,
}

impl Shelf {
    /// Of the levels of `source` kept in `out_dir`. One that does not read is
    /// never ready.
    pub fn new(source: &MapSource, levels: &[String], out_dir: &Path) -> Shelf {
        let one = |l: &String| Some((l.clone(), Files::new(source, l, out_dir).ok()?));
        Shelf {
            files: levels.iter().filter_map(one).collect(),
        }
    }

    /// Whether the pieces of `level` are there.
    pub fn has_pieces(&self, level: &str) -> bool {
        self.files.get(level).is_some_and(|f| f.pieces.is_file())
    }

    /// Whether all of `level` is.
    pub fn has(&self, level: &str) -> bool {
        self.files.get(level).is_some_and(Files::are_there)
    }

    /// How many of `levels` have their pieces, and how many there are.
    pub fn ready(&self, levels: &[String]) -> [usize; 2] {
        let ready = levels.iter().filter(|l| self.has_pieces(l)).count();
        [ready, levels.len()]
    }

    /// The pieces kept of `level`.
    pub fn pieces(&self, level: &str) -> Option<Kept> {
        let bytes = std::fs::read(&self.files.get(level)?.pieces).ok()?;
        Kept::from_bytes(&bytes)
    }
}

/// The pieces of `level`, as they were kept or off the disc.
pub fn pieces(source: &MapSource, level: &str, out_dir: &Path) -> Result<Kept> {
    let files = Files::new(source, level, out_dir)?;
    let read = || Kept::from_bytes(&std::fs::read(&files.pieces).ok()?);
    if let Some(kept) = read() {
        return Ok(kept);
    }
    let never = || false;
    let _held = hold(&files, &never)?;
    if let Some(kept) = read() {
        return Ok(kept);
    }
    let kept = cut_pieces(source, level, &never)?.context("the cut was stopped")?;
    // The building is made all the same when it cannot be kept.
    if let Err(why) = keep(&files.pieces, level, &kept.to_bytes()) {
        eprintln!("{level}: not kept for the next time: {why:#}");
    }
    Ok(kept)
}

/// The whole structures of `level`, as they were kept or off the disc;
/// `fresh` for off the disc whatever was kept.
pub(crate) fn whole(source: &MapSource, level: &str, out_dir: &Path, fresh: bool) -> Result<Stock> {
    let files = Files::new(source, level, out_dir)?;
    let read = || {
        let mut stock = Stock::from_bytes(&std::fs::read(&files.whole).ok()?)?;
        let note = format!("as kept in {}", files.whole.display());
        stock.notes.push(note);
        Some(stock)
    };
    if !fresh && let Some(stock) = read() {
        return Ok(stock);
    }
    let _held = hold(&files, &|| false)?;
    if !fresh && let Some(stock) = read() {
        return Ok(stock);
    }
    let mut stock = chunks::cut(source, level, &|_, _, _| {})?;
    let kept = stock.to_bytes().context("the structures do not write");
    if let Err(e) = kept.and_then(|bytes| keep(&files.whole, level, &bytes)) {
        let note = format!("not kept for the next time: {e:#}");
        stock.notes.push(note);
    }
    Ok(stock)
}

/// A level cut into its pieces. `None` when it was stopped.
fn cut_pieces(source: &MapSource, level: &str, stop: Stop) -> Result<Option<Kept>> {
    if stop() {
        return Ok(None);
    }
    let read = building::level(source, level, Placements::First)
        .with_context(|| format!("reading {level}"))?;
    let mut colours: BTreeMap<String, [u8; 3]> = BTreeMap::new();
    let mut looks = Looks::open(source, level)?;
    for (structure, shaders) in read.structures.iter().zip(&read.shaders) {
        if stop() {
            return Ok(None);
        }
        for (material, colour) in structure.materials.iter().zip(looks.colours(shaders)) {
            if let Some(colour) = colour {
                colours.entry(material.name.clone()).or_insert(colour);
            }
        }
    }
    let style = Style::of_level(level);
    let mut out: Vec<Kept> = Vec::new();
    for structure in &read.structures {
        if stop() {
            return Ok(None);
        }
        out.push(kept(&style, structure, &colours)?);
    }
    Ok(Some(together(out)))
}

fn kept(style: &Style, structure: &Structure, colours: &BTreeMap<String, [u8; 3]>) -> Result<Kept> {
    let library = Library::read(style, std::slice::from_ref(structure), &Settings::default())?;
    let colour = |name: &str| colours.get(name).copied();
    let materials = library.materials.into_iter();
    Ok(Kept {
        modules: library.modules,
        materials: materials
            .map(|(m, area)| {
                let own = colour(&m.name);
                (m, area, own)
            })
            .collect(),
    })
}

/// The structures of one level as one.
fn together(all: Vec<Kept>) -> Kept {
    let mut out = Kept::default();
    for kept in all {
        out.modules.extend(kept.modules);
        for (material, area, colour) in kept.materials {
            match out.materials.iter_mut().find(|m| m.0.name == material.name) {
                Some(had) => had.1 += area,
                None => out.materials.push((material, area, colour)),
            }
        }
    }
    out
}

/// Holds a level against another that would write it, this process's threads
/// included, until the file is dropped. `None` when it was stopped first.
fn hold(files: &Files, stop: Stop) -> Result<Option<File>> {
    let what = || files.lock.display().to_string();
    if let Some(dir) = files.lock.parent() {
        std::fs::create_dir_all(dir).with_context(what)?;
    }
    let mut open = File::options();
    open.create(true).truncate(false).read(true).write(true);
    let file = open.open(&files.lock).with_context(what)?;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(TryLockError::WouldBlock) if stop() => return Ok(None),
            Err(TryLockError::WouldBlock) => std::thread::sleep(LOOK),
            Err(TryLockError::Error(e)) => return Err(e).with_context(what),
        }
    }
}

/// Writes a file of `level`, whole or not at all, and lets go of the ones of
/// its kind that were kept for another disc or by other rules.
fn keep(file: &Path, level: &str, bytes: &[u8]) -> Result<()> {
    let dir = file.parent().context("no folder")?;
    std::fs::create_dir_all(dir)?;
    content::store::write_atomic(file, bytes)?;
    let before = format!("{level}.");
    let kind = file.extension();
    for entry in std::fs::read_dir(dir)?.flatten() {
        let path = entry.path();
        let is_old = path.extension() == kind
            && entry.file_name().to_str().is_some_and(|n| n.starts_with(&before));
        if is_old && path != file {
            // One another run has open goes the next time.
            let _ = std::fs::remove_file(path);
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "ready_tests.rs"]
mod tests;

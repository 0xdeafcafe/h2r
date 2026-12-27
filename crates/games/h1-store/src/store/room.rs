//! What deleting levels gives back, and giving it back
//! (docs/games/h1/asset-store.md, "Deleting a level").
//!
//! The store's own index and level entries are the receipt: a file goes
//! when a level that goes reads it and nothing below keeps it.
//!
//! | Keeps a file | Why |
//! |---|---|
//! | a level that stays, of any game | it reads it |
//! | a weapon, vehicle, character or piece of equipment, or the game's globals, and all they read | any level of any game can have them, through a sandbox |
//! | a package or a level of the player's that names the tag, or a tag that reads it | what somebody made stays whole (`used`, from the caller) |
//! | another copy of its key that stays | a level that names no copy reads the main file |
//!
//! Files no level reads are not looked at: this takes levels away, it does
//! not tidy.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

use level_store::{LevelEntry, away};
use map::FourCC;
use tags::repo::format::decode;
use tags::repo::prune;
use tags::repo::{TagKey, companion};

use super::{ErrLine, Store};
use crate::Result;
use crate::key::Game;

/// The groups any level can have through a sandbox, and the globals.
const SHARED: [FourCC; 11] = [
    FourCC(*b"weap"),
    FourCC(*b"vehi"),
    FourCC(*b"bipd"),
    FourCC(*b"eqip"),
    FourCC(*b"proj"),
    FourCC(*b"char"),
    FourCC(*b"matg"),
    FourCC(*b"mulg"),
    FourCC(*b"hudg"),
    FourCC(*b"wgit"),
    FourCC(*b"nhdt"),
];

/// The files that are on their way out, so that a stop part way is gone on
/// from: a path under the data root a line.
const GOING: &str = "away-files.txt";

/// A file of a key: the main one, or a copy.
type TagFile = (TagKey, Option<String>);

/// What one tag file holds.
#[derive(Default)]
struct Tag {
    bytes: u64,
    raws: Vec<([u8; 32], u64)>,
    names: Vec<TagKey>,
}

/// Something that takes room: a tag file, or a file a level has outside the
/// store.
struct Item {
    copy: Option<TagFile>,
    path: PathBuf,
    bytes: u64,
    raws: Vec<usize>,
}

/// What each level of a store reads, and how much room each part takes.
#[derive(Default)]
pub struct Weights {
    items: Vec<Item>,
    /// Each raw file's length, and how many items name it.
    raws: Vec<(u64, usize)>,
    levels: BTreeMap<String, BTreeSet<usize>>,
    kept: BTreeSet<usize>,
    /// The copies each key has, of those in `items`.
    copies: HashMap<TagKey, Vec<usize>>,
    /// The keys with a copy no level reads.
    more: HashSet<TagKey>,
}

/// What goes with some levels.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Going {
    /// The tag files, by key and copy.
    pub copies: Vec<(TagKey, Option<String>)>,
    /// Every file, the ones outside the store too.
    pub files: Vec<PathBuf>,
    /// The room they take, with the raw files only they name.
    pub bytes: u64,
}

impl Weights {
    /// The levels it was made of.
    pub fn levels(&self) -> impl Iterator<Item = &str> {
        self.levels.keys().map(String::as_str)
    }

    /// What goes when `levels` do.
    pub fn going(&self, levels: &BTreeSet<String>) -> Going {
        let (go, stay): (Vec<_>, Vec<_>) = self.levels.iter().partition(|(stem, _)| levels.contains(*stem));
        let stay: HashSet<usize> = stay.into_iter().flat_map(|(_, items)| items).chain(&self.kept).copied().collect();
        let mut items: BTreeSet<usize> = go.into_iter().flat_map(|(_, items)| items).copied().filter(|n| !stay.contains(n)).collect();
        // The main file stays with any copy that does.
        let alone = |n: &usize| match &self.items[*n].copy {
            Some((key, None)) => !self.more.contains(key) && self.copies[key].iter().all(|c| items.contains(c)),
            _ => true,
        };
        let main: Vec<usize> = items.iter().filter(|n| !alone(*n)).copied().collect();
        main.iter().for_each(|n| {
            items.remove(n);
        });
        let mut users: HashMap<usize, usize> = HashMap::new();
        let mut out = Going::default();
        for item in items.iter().map(|n| &self.items[*n]) {
            out.copies.extend(item.copy.clone());
            out.files.push(item.path.clone());
            out.bytes += item.bytes;
            item.raws.iter().for_each(|r| *users.entry(*r).or_default() += 1);
        }
        out.bytes += users.iter().filter(|(r, n)| self.raws[**r].1 == **n).map(|(r, _)| self.raws[*r].0).sum::<u64>();
        out
    }
}

/// The raw files a texture pack's index names, with how long each is.
fn pack_raws(root: &Path, file: &Path) -> Result<Vec<([u8; 32], u64)>> {
    if file.file_name().and_then(|n| n.to_str()) != Some(prune::PACK_FILE) {
        return Ok(Vec::new());
    }
    let raw = root.join("raw");
    let len = |hash: &String| hostfs::metadata(raw.join(&hash[..2]).join(hash)).map_or(0, |m| m.len());
    let named = prune::pack_raws(file)?;
    Ok(named.iter().filter_map(|h| Some((crate::InputsHash::parse(h)?.0, len(h)))).collect())
}

/// Reads tag files once each.
struct Reader<'a> {
    repo: &'a tags::repo::TagRepo,
    read: HashMap<TagFile, Option<Tag>>,
}

impl Reader<'_> {
    fn tag(&mut self, copy: &TagFile) -> Result<Option<&Tag>> {
        if !self.read.contains_key(copy) {
            let tag = match hostfs::read(self.repo.path_of(&copy.0, copy.1.as_deref())) {
                Ok(bytes) => {
                    let tag = decode(&bytes)?;
                    let raws = tag.tree().map(|t| t.raws.iter().map(|r| (r.hash, u64::from(r.len))).collect());
                    Some(Tag { bytes: bytes.len() as u64, raws: raws.unwrap_or_default(), names: tag.references() })
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(e.into()),
            };
            self.read.insert(copy.clone(), tag);
        }
        Ok(self.read[copy].as_ref())
    }

    /// Every file reached from `roots`, with the copies `of` a key that are
    /// read. Only tags of imported games are followed: Halo 2's own name
    /// none of theirs.
    fn reached(&mut self, roots: Vec<TagKey>, of: impl Fn(&TagKey) -> Vec<Option<String>>) -> Result<HashSet<TagFile>> {
        let (mut out, mut seen) = (HashSet::new(), HashSet::new());
        let mut todo: VecDeque<TagKey> = roots.into();
        while let Some(key) = todo.pop_front() {
            if Game::of_key(&key).is_none() || !seen.insert(key.clone()) {
                continue;
            }
            for copy in of(&key).into_iter().map(|c| (key.clone(), c)) {
                if let Some(tag) = self.tag(&copy)? {
                    todo.extend(tag.names.iter().cloned());
                    out.insert(copy);
                }
            }
            todo.extend(companion(&key));
        }
        Ok(out)
    }

    fn level(&mut self, entry: &LevelEntry) -> Result<HashSet<TagFile>> {
        self.reached(vec![entry.scenario.clone()], |key| vec![entry.variants.get(key).cloned()])
    }
}

impl Store {
    /// Works out what each level takes, those put aside too. `used` says
    /// whether something of the player's names a tag, `also` gives the
    /// files a level has outside the store. Reads every tag the levels do.
    pub fn weigh(&self, used: &dyn Fn(&TagKey) -> bool, also: &dyn Fn(&str) -> Vec<PathBuf>) -> Result<Weights> {
        let mut reader = Reader { repo: &self.repo, read: HashMap::new() };
        let mut kept: HashSet<TagFile> = HashSet::new();
        for game in Game::all().into_iter().filter(|g| *g != self.game) {
            for entry in LevelEntry::list_in(game, &self.root).iter().chain(&away::held(game, &self.root)) {
                kept.extend(reader.level(entry)?);
            }
        }
        let roots = self.index.keys().filter(|k| SHARED.contains(&k.group) || used(k)).cloned().collect();
        let all = |key: &TagKey| match self.index.get(key) {
            Some(lines) => lines.iter().map(|l| l.variant.clone()).chain([None]).collect::<BTreeSet<_>>().into_iter().collect(),
            None => vec![None],
        };
        kept.extend(reader.reached(roots, all)?);

        let mut out = Weights::default();
        let mut places: HashMap<TagFile, usize> = HashMap::new();
        let mut raws: HashMap<[u8; 32], usize> = HashMap::new();
        let held = away::held(self.game, &self.root);
        for entry in self.levels.values().chain(&held) {
            let mut items = BTreeSet::new();
            for copy in reader.level(entry)?.into_iter().filter(|c| self.index.contains_key(&c.0)) {
                if let Some(n) = places.get(&copy) {
                    items.insert(*n);
                    continue;
                }
                let Some(tag) = reader.tag(&copy)? else { continue };
                let n = out.add(Some(copy.clone()), self.repo.path_of(&copy.0, copy.1.as_deref()), tag.bytes, &tag.raws, &mut raws);
                if kept.contains(&copy) {
                    out.kept.insert(n);
                }
                out.copies.entry(copy.0.clone()).or_default().push(n);
                places.insert(copy, n);
                items.insert(n);
            }
            for path in also(&entry.stem) {
                let named = pack_raws(&self.root, &path)?;
                let bytes = hostfs::metadata(&path).map_or(0, |m| m.len());
                items.insert(out.add(None, path, bytes, &named, &mut raws));
            }
            out.levels.insert(entry.stem.clone(), items);
        }
        // What no level reads names raw files and has copies too.
        for (key, lines) in &self.index {
            for copy in lines.iter().map(|l| (key.clone(), l.variant.clone())).filter(|c| !places.contains_key(c)).collect::<BTreeSet<_>>() {
                if let Some(tag) = reader.tag(&copy)? {
                    tag.raws.iter().filter_map(|(hash, _)| raws.get(hash)).for_each(|r| out.raws[*r].1 += 1);
                    out.more.insert(key.clone());
                }
            }
        }
        Ok(out)
    }

    /// Takes `levels` out of the store for good: every file `weights` says
    /// goes with them, their index lines, their errors and that their
    /// source was done, so that they can be converted again. The raw files
    /// only they named are for [`Store::prune_raws`], after what else names
    /// them has gone.
    pub fn give_back(&mut self, levels: &BTreeSet<String>, weights: &Weights) -> Result<Going> {
        let going = weights.going(levels);
        let list: Vec<String> = levels.iter().cloned().collect();
        // What goes is written down first: a stop from here on is gone on
        // from by `finish_going`.
        let files: String = going.files.iter().map(|f| format!("{}\n", self.short(f).display())).collect();
        super::write_atomic(&self.dir().join(GOING), files.as_bytes())?;
        away::hide(self.game, &self.root, &self.levels.keys().filter(|s| levels.contains(*s)).cloned().collect::<Vec<_>>())?;
        away::give_up(self.game, &self.root, &list)?;
        self.levels.retain(|stem, _| !levels.contains(stem));
        self.errors.retain(|e| match e {
            ErrLine::Error { level, .. } | ErrLine::Refused { level, .. } => !levels.contains(level),
        });
        for source in &mut self.sources {
            source.levels.retain(|l| !levels.contains(l));
        }
        self.sources.retain(|s| !s.levels.is_empty());
        let gone: HashSet<&TagFile> = going.copies.iter().collect();
        self.index.retain(|key, lines| {
            lines.retain(|l| !gone.contains(&(key.clone(), l.variant.clone())));
            !lines.is_empty()
        });
        self.reached.clear();
        self.commit()?;
        self.finish_going()?;
        Ok(going)
    }

    /// `path` from the data root, which can be somewhere else next time.
    fn short(&self, path: &Path) -> PathBuf {
        let data = self.root.parent().unwrap_or(&self.root);
        path.strip_prefix(data).unwrap_or(path).to_owned()
    }

    /// Removes the files of levels that were given back, those a stop left
    /// too. A file the index names again was converted since, and stays.
    pub fn finish_going(&self) -> Result<()> {
        let list = self.dir().join(GOING);
        let text = match hostfs::read_to_string(&list) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            text => text?,
        };
        let named: HashSet<PathBuf> = self.index.iter().flat_map(|(k, lines)| lines.iter().map(|l| self.repo.path_of(k, l.variant.as_deref()))).collect();
        let listed: Vec<PathBuf> = self.levels.keys().map(|stem| level_store::level_dir(&self.dir(), stem)).collect();
        let data = self.root.parent().unwrap_or(&self.root).to_owned();
        let tags = self.repo.root().join("tags");
        for path in text.lines().map(|l| data.join(l)).filter(|p| !named.contains(p)) {
            // A pack folder's name begins with its level's.
            let folder = path.parent().and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let again = |stem: &str| folder.strip_prefix(stem).is_some_and(|rest| rest.starts_with("-bsp") || rest.starts_with("-source-bsp"));
            if !path.starts_with(&tags) && listed.iter().filter_map(|l| l.file_name()?.to_str()).any(again) {
                continue;
            }
            match hostfs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
            // An emptied folder goes, up to the game's own.
            let mut dir = path.parent();
            while let Some(d) = dir.filter(|d| d.starts_with(&data) && !d.ends_with(self.game.dir())) {
                if hostfs::remove_dir(d).is_err() {
                    break;
                }
                dir = d.parent();
            }
        }
        hostfs::remove_file(&list)?;
        Ok(())
    }
}

impl Weights {
    fn add(&mut self, copy: Option<TagFile>, path: PathBuf, bytes: u64, named: &[([u8; 32], u64)], raws: &mut HashMap<[u8; 32], usize>) -> usize {
        let mut own: Vec<usize> = Vec::new();
        for (hash, len) in named {
            let r = *raws.entry(*hash).or_insert_with(|| {
                self.raws.push((*len, 0));
                self.raws.len() - 1
            });
            if !own.contains(&r) {
                self.raws[r].1 += 1;
                own.push(r);
            }
        }
        self.items.push(Item { copy, path, bytes, raws: own });
        self.items.len() - 1
    }
}

#[cfg(test)]
#[path = "room_tests.rs"]
mod tests;

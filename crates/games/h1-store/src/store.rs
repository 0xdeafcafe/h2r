//! The store: tags under the dedup rules, and `<store>/halo1/`.
//!
//! ```text
//! <store>/tags/halo1/<path>.<g>      a converted tag (main file), variants beside it
//! <store>/halo1/sources.txt          each source file: kind, SHA-256, the levels it gave
//! <store>/halo1/index                per key: inputs hash, source, converter version
//! <store>/halo1/levels/<stem>.toml   a level's entry
//! <store>/halo1/errors.txt           per level: its named conversion errors, each with the converters' version
//! <store>/halo1/revision             SHA-256 over the index and the level entries
//! <store>/halo1/converter            the converters' version the sources were imported under
//! <store>/halo1/memo                 source fingerprint -> what its conversion put (crate::memo)
//! ```
//!
//! Changes are kept in memory until [`Store::commit`] (or a call that
//! commits: [`Store::add_level`], [`Store::record_error`],
//! [`Store::add_source`]).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use map::FourCC;
use sha2::{Digest, Sha256};
use tags::repo::format::decode;
use tags::repo::store::Stored;
use tags::repo::{Body, LooseTag, RawRes, TagFormat, TagKey, TagRepo, TagSource, closure};

use crate::inputs::InputsHash;
use crate::key::Game;
use crate::level::{LevelEntry, group_text, parse_group};
use crate::sources::{LevelKind, Source, SourceKind};
use crate::{Error, Result};

/// One line of the index: a stored file of a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexEntry {
    /// The inputs hash the file was converted from.
    pub inputs: InputsHash,
    /// Where the first map to give it came from.
    pub source: SourceKind,
    /// That map's stem.
    pub map: String,
    /// The converter version.
    pub converter: u32,
    /// The variant's name; `None` for the main file.
    pub variant: Option<String>,
}

/// Groups a level conversion builds for itself: the scenario, its BSPs and
/// their lightmaps (`h1_convert::scratch::BUILT_HERE`). A BSP's and a
/// lightmap's key is the base map's path, so every level built on one base
/// (Blood Gulch, Sidewinder and the Halo PC levels on coagulation) puts the
/// same key. Each is that level's own: it is never the disc's by key, and
/// no source order applies; other inputs make a variant the level names.
pub const LEVEL_OWN: [FourCC; 3] = [FourCC(*b"scnr"), FourCC(*b"sbsp"), FourCC(*b"ltmp")];

/// Whether `key` is of a [`LEVEL_OWN`] group.
pub fn level_own(key: &TagKey) -> bool {
    LEVEL_OWN.contains(&key.group)
}

/// What to do with a key before converting it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Convert and [`Store::put`] it.
    Convert,
    /// Already stored from these inputs: the level names this file
    /// (`variant`, or the main file for `None`).
    Reuse {
        /// The variant a level must record, if not the main file.
        variant: Option<String>,
    },
    /// The disc holds the key; this Custom Edition source adds nothing.
    DiscWins,
}

/// What [`Store::put`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// A new key: stored as its main file.
    New,
    /// Not stored again; the level names this file.
    Reused {
        /// The variant a level must record, if not the main file.
        variant: Option<String>,
    },
    /// The key exists with other inputs from the same kind of source: stored
    /// as this variant, which the level must record.
    Variant(String),
    /// The disc's tag stands; nothing stored.
    DiscWins,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ErrLine {
    /// A conversion error of one key, found in this level, under the
    /// converters' version `converter` (`None`: a line written before
    /// errors carried it, or outside an import).
    Error {
        level: String,
        key: TagKey,
        why: String,
        converter: Option<String>,
    },
    /// This level's closure reaches an errored key.
    Refused { level: String, key: TagKey },
}

/// A recorded source file ([`Store::sources`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceInfo {
    /// Disc or Custom Edition.
    pub kind: SourceKind,
    /// The file's name.
    pub name: String,
    /// Its SHA-256, hex.
    pub sha256: String,
    /// The levels it gave.
    pub levels: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SourceLine {
    kind: SourceKind,
    name: String,
    sha256: String,
    levels: Vec<String>,
}

/// A game's tag store under a store root: Halo 1's by default
/// ([`Store::open`]), Halo 3's by [`Store::open_game`].
pub struct Store {
    pub(crate) game: Game,
    root: PathBuf,
    repo: TagRepo,
    index: BTreeMap<TagKey, Vec<IndexEntry>>,
    levels: BTreeMap<String, LevelEntry>,
    errors: Vec<ErrLine>,
    sources: Vec<SourceLine>,
    disc_wins: BTreeMap<String, usize>,
    revision: String,
    /// The converters' version of the import running ([`Store::start_import`]),
    /// written on each error recorded.
    pub(crate) run_converter: Option<String>,
    /// The keys each level's closure reaches, worked out this session when
    /// a key's main file changes hands ([`Store::put`]).
    reached: BTreeMap<String, BTreeSet<TagKey>>,
    /// The conversion memo ([`crate::memo`]).
    pub(crate) memo: crate::memo::Memo,
}

fn corrupt(file: &str, why: impl Into<String>) -> Error {
    Error::Corrupt {
        file: file.into(),
        why: why.into(),
    }
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn read_opt(path: &Path) -> Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

impl Store {
    /// Opens the store at `root`, creating it (and the tag repository) when
    /// new.
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        Self::open_game(Game::Halo1, root)
    }

    /// [`Store::open`] for `game`: its keys carry the game's prefix and its
    /// files are in `<root>/<game dir>/`.
    pub fn open_game(game: Game, root: impl AsRef<Path>) -> Result<Self> {
        let root = root.as_ref().to_path_buf();
        Self::open_repo(game, TagRepo::create(&root)?)
    }

    /// The same repository view supplies the templates at conversion and
    /// the dependencies checked when the scenario is registered.
    pub fn open_repo(game: Game, repo: TagRepo) -> Result<Self> {
        let root = repo.root().to_owned();
        let mut s = Self::load_game(game, root, repo)?;
        s.revision = s.compute_revision();
        Ok(s)
    }

    /// Read the current per-tag choices without creating a store or
    /// serializing the entire index again to compute its revision.
    pub fn exported_copies(game: Game, root: &Path, kind: LevelKind) -> Result<BTreeMap<TagKey, String>> {
        let s = Self::load_game(game, root.to_owned(), TagRepo::open(root)?)?;
        Ok(s.disc_copies(kind))
    }

    fn load_game(game: Game, root: PathBuf, repo: TagRepo) -> Result<Self> {
        let mut s = Store {
            game,
            root,
            repo,
            index: BTreeMap::new(),
            levels: BTreeMap::new(),
            errors: Vec::new(),
            sources: Vec::new(),
            disc_wins: BTreeMap::new(),
            revision: String::new(),
            run_converter: None,
            reached: BTreeMap::new(),
            memo: Default::default(),
        };
        s.load()?;
        Ok(s)
    }

    pub(crate) fn dir(&self) -> PathBuf {
        self.root.join(self.game.dir())
    }

    /// The game the store holds.
    pub fn game(&self) -> Game {
        self.game
    }

    fn file_name(&self, name: &str) -> String {
        format!("{}/{name}", self.game.dir())
    }

    fn load(&mut self) -> Result<()> {
        let (f_index, f_errors, f_sources) = (
            self.file_name("index"),
            self.file_name("errors.txt"),
            self.file_name("sources.txt"),
        );
        if let Some(text) = read_opt(&self.dir().join("index"))? {
            for (n, line) in text.lines().enumerate() {
                let bad = |w: &str| corrupt(&f_index, format!("line {}: {w}", n + 1));
                let f: Vec<&str> = line.split('\t').collect();
                let [g, path, inputs, source, map, conv, var] = f[..] else {
                    return Err(bad("want 7 fields"));
                };
                let key = TagKey::new(parse_group(g).ok_or_else(|| bad("group"))?, path);
                self.index.entry(key).or_default().push(IndexEntry {
                    inputs: InputsHash::parse(inputs).ok_or_else(|| bad("inputs hash"))?,
                    source: SourceKind::parse(source).ok_or_else(|| bad("source"))?,
                    map: map.into(),
                    converter: conv.parse().map_err(|_| bad("converter"))?,
                    variant: (var != "-").then(|| var.to_string()),
                });
            }
        }
        if let Ok(rd) = std::fs::read_dir(self.dir().join("levels")) {
            let mut names: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
            names.sort();
            for p in names {
                if p.extension().and_then(|e| e.to_str()) != Some("toml") {
                    continue;
                }
                let file = format!("{}/levels/{}", self.game.dir(), p.file_name().unwrap().to_string_lossy());
                let e = LevelEntry::from_toml(&file, &std::fs::read_to_string(&p)?)?;
                self.levels.insert(e.stem.clone(), e);
            }
        }
        if let Some(text) = read_opt(&self.dir().join("errors.txt"))? {
            for (n, line) in text.lines().enumerate() {
                let bad = |w: &str| corrupt(&f_errors, format!("line {}: {w}", n + 1));
                // `error level group path why [converter]`: `why` holds no
                // tab, so a sixth field is the converters' version.
                let f: Vec<&str> = line.splitn(6, '\t').collect();
                let key = |g: &str, p: &str| Some(TagKey::new(parse_group(g)?, p));
                match f[..] {
                    ["error", level, g, p, why] | ["error", level, g, p, why, _] => {
                        self.errors.push(ErrLine::Error {
                            level: level.into(),
                            key: key(g, p).ok_or_else(|| bad("group"))?,
                            why: why.into(),
                            converter: f.get(5).map(|c| c.to_string()),
                        })
                    }
                    ["refused", level, g, p] => self.errors.push(ErrLine::Refused {
                        level: level.into(),
                        key: key(g, p).ok_or_else(|| bad("group"))?,
                    }),
                    _ => return Err(bad("unknown line")),
                }
            }
        }
        if let Some(text) = read_opt(&self.dir().join(crate::memo::FILE))? {
            self.memo = crate::memo::Memo::load(&text, &self.file_name(crate::memo::FILE));
        }
        if let Some(text) = read_opt(&self.dir().join("sources.txt"))? {
            for (n, line) in text.lines().enumerate() {
                let bad = |w: &str| corrupt(&f_sources, format!("line {}: {w}", n + 1));
                let f: Vec<&str> = line.split('\t').collect();
                let [kind, sha, name, levels] = f[..] else {
                    return Err(bad("want 4 fields"));
                };
                self.sources.push(SourceLine {
                    kind: SourceKind::parse(kind).ok_or_else(|| bad("kind"))?,
                    name: name.into(),
                    sha256: sha.into(),
                    levels: levels
                        .split(',')
                        .filter(|l| !l.is_empty())
                        .map(String::from)
                        .collect(),
                });
            }
        }
        Ok(())
    }

    fn index_text(&self) -> String {
        let mut s = String::new();
        for (k, es) in &self.index {
            for e in es {
                s.push_str(&format!(
                    "{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                    group_text(k.group),
                    k.path,
                    e.inputs.hex(),
                    e.source.as_str(),
                    e.map,
                    e.converter,
                    e.variant.as_deref().unwrap_or("-")
                ));
            }
        }
        s
    }

    fn compute_revision(&self) -> String {
        let mut h = Sha256::new();
        h.update(b"h1_store revision\0");
        h.update(self.index_text());
        for (stem, e) in &self.levels {
            h.update(stem.as_bytes());
            h.update(b"\0");
            h.update(e.to_toml());
        }
        tags::repo::hex(&h.finalize())
    }

    /// Writes the index, errors, sources and revision, and appends the
    /// memo's new lines ([`crate::memo`]).
    pub fn commit(&mut self) -> Result<()> {
        let dir = self.dir();
        write_atomic(&dir.join("index"), self.index_text().as_bytes())?;
        let mut errors = String::new();
        for e in &self.errors {
            match e {
                ErrLine::Error {
                    level,
                    key,
                    why,
                    converter,
                } => {
                    errors.push_str(&format!(
                        "error\t{level}\t{}\t{}\t{}",
                        group_text(key.group),
                        key.path,
                        why.replace(['\n', '\t'], " ")
                    ));
                    if let Some(c) = converter {
                        errors.push('\t');
                        errors.push_str(c);
                    }
                    errors.push('\n');
                }
                ErrLine::Refused { level, key } => errors.push_str(&format!(
                    "refused\t{level}\t{}\t{}\n",
                    group_text(key.group),
                    key.path
                )),
            }
        }
        write_atomic(&dir.join("errors.txt"), errors.as_bytes())?;
        let mut sources = String::new();
        for s in &self.sources {
            sources.push_str(&format!(
                "{}\t{}\t{}\t{}\n",
                s.kind.as_str(),
                s.sha256,
                s.name,
                s.levels.join(",")
            ));
        }
        write_atomic(&dir.join("sources.txt"), sources.as_bytes())?;
        self.revision = self.compute_revision();
        write_atomic(&dir.join("revision"), self.revision.as_bytes())?;
        self.memo_commit()?;
        Ok(())
    }

    /// The store root.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The tag repository (read access for converters reading templates).
    pub fn repo(&mut self) -> &mut TagRepo {
        &mut self.repo
    }

    /// The recorded sources: kind, file name, SHA-256 (hex) and levels.
    pub fn sources(&self) -> Vec<SourceInfo> {
        self.sources
            .iter()
            .map(|s| SourceInfo {
                kind: s.kind,
                name: s.name.clone(),
                sha256: s.sha256.clone(),
                levels: s.levels.clone(),
            })
            .collect()
    }

    /// Whether this file of `kind` was imported already: its SHA-256 is
    /// recorded and the store's converter version is `converter`.
    pub fn source_done(&self, kind: SourceKind, sha256: &[u8; 32], converter: &str) -> bool {
        let hex = tags::repo::hex(sha256);
        self.converter().as_deref() == Some(converter)
            && self.sources.iter().any(|s| s.kind == kind && s.sha256 == hex)
    }

    /// The converters' version the sources were imported under.
    pub fn converter(&self) -> Option<String> {
        read_opt(&self.dir().join("converter"))
            .ok()
            .flatten()
            .map(|t| t.trim().to_owned())
    }

    /// Records the converters' version of this import.
    pub fn set_converter(&mut self, version: &str) -> Result<()> {
        write_atomic(&self.dir().join("converter"), version.as_bytes())
    }

    /// Every recorded error line, in order: the level, the key and the
    /// error's text, or `None` for a level refused because its closure
    /// reaches the key.
    pub fn error_lines(&self) -> Vec<(&str, &TagKey, Option<&str>)> {
        self.errors
            .iter()
            .map(|e| match e {
                ErrLine::Error { level, key, why, .. } => {
                    (level.as_str(), key, Some(why.as_str()))
                }
                ErrLine::Refused { level, key } => (level.as_str(), key, None),
            })
            .collect()
    }

    /// The names of the levels the store holds an entry for, in order.
    pub fn level_names(&self) -> Vec<String> {
        self.levels.keys().cloned().collect()
    }

    /// The revision: SHA-256 over the index and the level entries. It moves
    /// when a tag or an entry changes and not otherwise.
    pub fn revision(&self) -> &str {
        &self.revision
    }

    /// The revision of the store at `root` as `commit` last wrote it, read
    /// with nothing opened or created; `None` when the store has none (no
    /// Halo 1 import).
    pub fn read_revision(root: &Path) -> Option<String> {
        Self::read_revision_of(Game::Halo1, root)
    }

    /// [`Store::read_revision`] of `game`'s files.
    pub fn read_revision_of(game: Game, root: &Path) -> Option<String> {
        std::fs::read_to_string(root.join(game.dir()).join("revision"))
            .ok()
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())
    }

    /// The index lines of a key, main file first.
    pub fn entries(&self, key: &TagKey) -> &[IndexEntry] {
        self.index.get(key).map_or(&[], Vec::as_slice)
    }

    /// The variant of `key` a Halo PC level of `kind` reads in place of
    /// the disc's main file: the copy the disc's levels of that kind read.
    /// The main file is the first disc map's (often a campaign level's:
    /// a10's ghost and cyborg graph) under the first converter that put
    /// the key, and a later converter's copy is a variant beside it, so
    /// the main file can be a campaign copy and a stale one. Reading it
    /// mixed a campaign graph or model into a multiplayer set (vehicles
    /// in scattered pieces, broken walking) and an older converter's
    /// damage effects into the grenades (a plasma grenade's explosion
    /// that hurt no one).
    ///
    /// In order: what most disc levels of `kind` read (`disc_read`),
    /// as their entries name it; when none reaches the key, what most disc
    /// levels of any kind read (a key only campaign levels have, such as
    /// the Banshee's bolt); with no disc level entry at all, the copy of
    /// the key's latest disc line.
    pub fn disc_copy(&self, key: &TagKey, kind: LevelKind) -> Option<String> {
        let entries = self.entries(key);
        // A level's own scenario, BSPs and lightmaps are never the disc's.
        if level_own(key) || !entries.iter().any(|e| e.source == SourceKind::Disc && e.variant.is_none()) {
            return None;
        }
        if let Some(read) = self.disc_read(key, Some(kind)).or_else(|| self.disc_read(key, None)) {
            return read;
        }
        // The latest converter's: the index keeps a line per converter
        // version a key was put under, and older lines name stale files.
        entries
            .iter()
            .filter(|e| e.source == SourceKind::Disc)
            .max_by_key(|e| e.converter)
            .and_then(|e| e.variant.clone())
    }

    /// The copy of `key` most disc levels (of `kind`, or of any kind for
    /// `None`) read: per disc level entry, the variant it names, else the
    /// main file (`None`) when the level put or met the key (an index line
    /// of its map). A level that reused a copy another map put has no
    /// line of its own, so its entry, not the index, says what it reads.
    /// A tie goes to the main file, then to the lowest variant name. The
    /// outer `None` when no such level reaches the key.
    fn disc_read(&self, key: &TagKey, kind: Option<LevelKind>) -> Option<Option<String>> {
        let entries = self.entries(key);
        let mut read: BTreeMap<Option<&str>, usize> = BTreeMap::new();
        for level in self
            .levels
            .values()
            .filter(|l| l.source == SourceKind::Disc && kind.is_none_or(|k| l.kind == k))
        {
            let met = entries.iter().any(|e| e.source == SourceKind::Disc && e.map == level.stem);
            let copy = match level.variants.get(key) {
                Some(v) => Some(v.as_str()),
                None if met => None,
                None => continue,
            };
            *read.entry(copy).or_default() += 1;
        }
        let mut best: Option<(Option<&str>, usize)> = None;
        for (copy, n) in read {
            if best.is_none_or(|(_, most)| n > most) {
                best = Some((copy, n));
            }
        }
        best.map(|(copy, _)| copy.map(str::to_owned))
    }

    /// Every key whose disc copy for levels of `kind` is a variant
    /// ([`Store::disc_copy`]), with that variant.
    pub fn disc_copies(&self, kind: LevelKind) -> BTreeMap<TagKey, String> {
        self.keys()
            .filter_map(|k| Some((k.clone(), self.disc_copy(k, kind)?)))
            .collect()
    }

    /// Every key in the index.
    pub fn keys(&self) -> impl Iterator<Item = &TagKey> {
        self.index.keys()
    }

    /// A level's entry.
    pub fn level(&self, stem: &str) -> Option<&LevelEntry> {
        self.levels.get(stem)
    }

    /// Every level entry, by stem.
    pub fn levels(&self) -> impl Iterator<Item = &LevelEntry> {
        self.levels.values()
    }

    /// How many keys the disc held that this Custom Edition map met (this
    /// session): the report's count.
    pub fn disc_wins(&self, ce_stem: &str) -> usize {
        self.disc_wins.get(ce_stem).copied().unwrap_or(0)
    }

    /// Whether a conversion error was recorded for this key, in any level.
    pub fn is_errored(&self, key: &TagKey) -> bool {
        self.errors
            .iter()
            .any(|e| matches!(e, ErrLine::Error { key: k, .. } if k == key))
    }

    /// Whether `level` recorded a conversion error for this key. Another
    /// level's error never stops this one converting the key itself.
    pub fn is_errored_in(&self, level: &str, key: &TagKey) -> bool {
        self.errors.iter().any(
            |e| matches!(e, ErrLine::Error { level: l, key: k, .. } if l == level && k == key),
        )
    }

    /// The converters' version an error line of `level` for `key` was
    /// recorded under; `None` when there is no such line or it names none.
    pub fn error_converter(&self, level: &str, key: &TagKey) -> Option<&str> {
        self.errors.iter().find_map(|e| match e {
            ErrLine::Error {
                level: l,
                key: k,
                converter,
                ..
            } if l == level && k == key => converter.as_deref(),
            _ => None,
        })
    }

    /// Whether `level`'s source is imported again though it is done: the
    /// level is not listed, and it is refused for nothing or for a key it
    /// recorded no error for itself (another level's error, or one since
    /// cleared). A level refused for its own errors under the same
    /// converters would fail the same way, so it is not.
    pub fn retry_level(&self, level: &str) -> bool {
        if self.levels.contains_key(level) {
            return false;
        }
        let refused: Vec<&TagKey> = self
            .errors
            .iter()
            .filter_map(|e| match e {
                ErrLine::Refused { level: l, key } if l == level => Some(key),
                _ => None,
            })
            .collect();
        refused.is_empty() || refused.iter().any(|k| !self.is_errored_in(level, k))
    }

    /// Starts an import under the converters' version `converter`: every
    /// error recorded from here carries it. With `drop_older` (`--force`, or
    /// a version other than the store's) the errors recorded under another
    /// version, or none, are dropped, and with them each refusal whose key
    /// is left with no error: what still fails is found again. Memo entries
    /// recorded under other converters are dropped.
    pub fn start_import(&mut self, converter: &str, drop_older: bool) {
        self.run_converter = Some(converter.to_owned());
        self.memo_keep_only(converter);
        if !drop_older {
            return;
        }
        self.errors.retain(|e| match e {
            ErrLine::Error { converter: c, .. } => c.as_deref() == Some(converter),
            ErrLine::Refused { .. } => true,
        });
        self.drop_unexplained_refusals();
    }

    /// Drops each refusal whose key no level has an error for.
    fn drop_unexplained_refusals(&mut self) {
        let errored: BTreeSet<TagKey> = self
            .errors
            .iter()
            .filter_map(|e| match e {
                ErrLine::Error { key, .. } => Some(key.clone()),
                ErrLine::Refused { .. } => None,
            })
            .collect();
        self.errors.retain(|e| match e {
            ErrLine::Refused { key, .. } => errored.contains(key),
            ErrLine::Error { .. } => true,
        });
    }

    /// Levels listed as not entered because their closure reaches an
    /// errored key, with the keys.
    pub fn refused_levels(&self) -> BTreeMap<String, Vec<TagKey>> {
        let mut out: BTreeMap<String, Vec<TagKey>> = BTreeMap::new();
        for e in &self.errors {
            if let ErrLine::Refused { level, key } = e {
                out.entry(level.clone()).or_default().push(key.clone());
            }
        }
        out
    }

    /// Errors recorded for keys found in `level`: `(key, why)`.
    pub fn errors_in(&self, level: &str) -> Vec<(&TagKey, &str)> {
        self.errors
            .iter()
            .filter_map(|e| match e {
                ErrLine::Error { level: l, key, why, .. } if l == level => Some((key, why.as_str())),
                _ => None,
            })
            .collect()
    }

    /// Records that no converter handles `key`, found in `level`. Returns
    /// the named error to carry on with.
    pub fn record_unhandled(&mut self, level: &str, key: &TagKey) -> Result<Error> {
        self.record_error(level, key, "no converter handles this group")?;
        Ok(Error::Unhandled {
            map: level.into(),
            key: key.clone(),
        })
    }

    /// Records a conversion error of `key`, found in `level`. Every level
    /// whose closure reaches the key is then refused by
    /// [`Store::add_level`].
    pub fn record_error(&mut self, level: &str, key: &TagKey, why: &str) -> Result<()> {
        self.record_errors(level, [(key, why)])
    }

    /// Store a conversion pass's diagnostics with one index write. Keep
    /// the last message per key, as for successive calls to record_error.
    pub fn record_errors<'a>(
        &mut self,
        level: &str,
        errors: impl IntoIterator<Item = (&'a TagKey, &'a str)>,
    ) -> Result<()> {
        let mut batch = Vec::new();
        let mut latest = BTreeMap::new();
        for (key, why) in errors {
            latest.insert(key, batch.len());
            batch.push((key, why));
        }
        if batch.is_empty() {
            return Ok(());
        }
        self.errors.retain(
            |e| !matches!(e, ErrLine::Error { level: l, key, .. } if l == level && latest.contains_key(key)),
        );
        for (index, (key, why)) in batch.into_iter().enumerate() {
            if latest[key] == index {
                self.errors.push(ErrLine::Error {
                    level: level.into(),
                    key: key.clone(),
                    why: why.into(),
                    converter: self.run_converter.clone(),
                });
            }
        }
        self.commit()
    }

    /// Forgets every recorded source: an import under a new converter
    /// starts with none done, so a map the run does not import is
    /// converted again on its next import rather than counted as done.
    pub fn forget_sources(&mut self) -> Result<()> {
        self.sources.clear();
        self.commit()
    }

    /// Records a source file: its kind, SHA-256 and the levels it gave.
    pub fn add_source(
        &mut self,
        source: &Source,
        file_name: &str,
        sha256: &[u8; 32],
        levels: &[String],
    ) -> Result<()> {
        self.sources
            .retain(|s| !(s.kind == source.kind && s.name == file_name));
        self.sources.push(SourceLine {
            kind: source.kind,
            name: file_name.into(),
            sha256: tags::repo::hex(sha256),
            levels: levels.to_vec(),
        });
        self.commit()
    }

    pub(crate) fn classify(&self, key: &TagKey, source: &Source, inputs: InputsHash) -> Result<Action> {
        let entries = self.entries(key);
        let main = entries.iter().find(|e| e.variant.is_none());
        if let Some(m) = main
            && !level_own(key)
            && m.source == SourceKind::Disc
            && source.kind.is_pc_file()
        {
            return Ok(match self.disc_copy(key, source.level) {
                Some(v) => Action::Reuse { variant: Some(v) },
                None => Action::DiscWins,
            });
        }
        match entries.iter().find(|e| e.inputs == inputs) {
            Some(e) => Ok(Action::Reuse {
                variant: e.variant.clone(),
            }),
            None => Ok(Action::Convert),
        }
    }

    /// What to do with `key` from `source` before converting it. A key the
    /// disc holds, met in a Custom Edition map, is counted
    /// ([`Store::disc_wins`]).
    pub fn decide(&mut self, key: &TagKey, source: &Source, inputs: InputsHash) -> Result<Action> {
        if !self.game.owns(key) {
            return Err(Error::NotOwn { game: self.game, key: key.clone() });
        }
        let a = self.classify(key, source, inputs)?;
        if a == Action::DiscWins {
            *self.disc_wins.entry(source.stem.clone()).or_default() += 1;
        }
        if a != Action::Convert {
            self.clear_errors(key);
        }
        Ok(a)
    }

    /// Drops the conversion errors recorded for keys found in `level`, as
    /// its import starts again: what it still fails on is recorded anew,
    /// so a fixed error (or one under a key no longer made, such as a
    /// shader stored now in its own group) refuses no level.
    pub fn clear_level_errors(&mut self, level: &str) {
        self.errors
            .retain(|e| !matches!(e, ErrLine::Error { level: l, .. } if l == level));
    }

    /// A key that is in the store has no recorded error: one from an earlier
    /// import, since fixed, no longer refuses the levels that reach it. Its
    /// error and refusal lines go from every level ([`Store::put`] and
    /// [`Store::decide`] call it; the import calls it for a key the disc
    /// holds that a PC-format map does not convert again).
    pub fn clear_errors(&mut self, key: &TagKey) {
        self.errors.retain(|e| match e {
            ErrLine::Error { key: k, .. } | ErrLine::Refused { key: k, .. } => k != key,
        });
    }

    /// Stores a converted tag by the dedup rules ("Sources and dedup"):
    ///
    /// | Case | Outcome |
    /// |---|---|
    /// | key unseen | [`Outcome::New`] (main file) |
    /// | same inputs hash | [`Outcome::Reused`] |
    /// | same kind of source, other inputs | [`Outcome::Variant`] |
    /// | the disc has the key, source is Custom Edition | [`Outcome::DiscWins`], nothing stored |
    /// | a [`LEVEL_OWN`] key (scenario, BSP, lightmap), any sources | as the same kind of source: [`Outcome::Variant`] for other inputs |
    /// | a community map gave the main file, source is official, other inputs | [`Outcome::New`]: the official tag becomes the main file, the community's a variant its levels name |
    ///
    /// A caller that can tell from the inputs alone asks [`Store::decide`]
    /// first and does not convert for anything but [`Action::Convert`].
    pub fn put(
        &mut self,
        source: &Source,
        converter: u32,
        tag: &LooseTag,
        inputs: InputsHash,
    ) -> Result<Outcome> {
        match self.decide(&tag.key, source, inputs)? {
            Action::DiscWins => return Ok(Outcome::DiscWins),
            Action::Reuse { variant } => return Ok(Outcome::Reused { variant }),
            Action::Convert => {}
        }
        // An official source's tag takes the main file from a community
        // map's, and the disc's from Halo PC's (the disc wins whatever the
        // order the maps were imported in).
        let promote = source.kind.official()
            && self.entries(&tag.key).iter().any(|e| {
                e.variant.is_none()
                    && (e.source == SourceKind::CustomEdition
                        || (e.source == SourceKind::Pc && source.kind == SourceKind::Disc))
            });
        if promote {
            self.demote_main(&tag.key)?;
        }
        let tag = self.marked(tag)?;
        let stored = self.repo.put(&tag)?;
        Ok(self.record_put(source, converter, &tag.key, inputs, stored))
    }

    fn record_put(
        &mut self,
        source: &Source,
        converter: u32,
        key: &TagKey,
        inputs: InputsHash,
        stored: Stored,
    ) -> Outcome {
        let (outcome, variant) = match stored {
            Stored::New => (Outcome::New, None),
            Stored::Same => (Outcome::Reused { variant: None }, None),
            Stored::Variant(v) => (Outcome::Variant(v.clone()), Some(v)),
        };
        let line = IndexEntry {
            inputs,
            source: source.kind,
            map: source.stem.clone(),
            converter,
            variant,
        };
        let lines = self.index.entry(key.clone()).or_default();
        if line.variant.is_none() {
            lines.insert(0, line);
        } else {
            lines.push(line);
        }
        self.clear_errors(key);
        outcome
    }

    /// Stores an asset generated for a level's inputs (such as the cyborg
    /// rig fitting its Elite arms). The first output of a new converter
    /// version becomes the main file. Other fits generated by that version
    /// are ordinary hash variants; a PC level gets its own fit even if a
    /// disc level already used the key.
    pub fn put_generated_built(
        &mut self,
        source: &Source,
        converter: u32,
        built: &crate::Built,
    ) -> Result<Outcome> {
        let key = &built.tag.key;
        if !self.game.owns(key) {
            return Err(Error::NotOwn { game: self.game, key: key.clone() });
        }
        let tag = self.marked(&built.tag)?;
        let bytes = tags::repo::format::encode(&tag);
        let inputs = self.built_inputs(key, converter, &bytes);
        let entries = self.entries(key);
        let main_version = entries.iter().filter(|e| e.variant.is_none()).map(|e| e.converter).max();
        let upgrade = main_version.is_none_or(|v| converter > v);
        if !upgrade && let Some(entry) = entries.iter().find(|e| e.inputs == inputs) {
            let variant = entry.variant.clone();
            self.clear_errors(key);
            return Ok(Outcome::Reused { variant });
        }
        for raw in &built.raws {
            self.repo.put_raw(raw)?;
        }
        let mut stored = self.repo.put(&tag)?;
        if upgrade && matches!(stored, Stored::Variant(_)) {
            // Archive the outgoing bytes before replacing main. A hash variant
            // remains readable across upgrades, including one that a previous
            // level entry still names explicitly.
            let main = self.repo.path_of(key, None);
            let old = std::fs::read(&main)?;
            let variant = tags::repo::hex(&Sha256::digest(&old)[..6]);
            write_atomic(&self.repo.path_of(key, Some(&variant)), &old)?;
            for e in self.index.get_mut(key).into_iter().flatten().filter(|e| e.variant.is_none()) {
                e.variant = Some(variant.clone());
            }
            // Persist old index entries' new location before publishing main.
            // If interrupted, the next put sees no indexed main and completes
            // the upgrade, whether the rename had taken place or not.
            write_atomic(&self.dir().join("index"), self.index_text().as_bytes())?;
            write_atomic(&main, &bytes)?;
            self.reached.clear();
            stored = Stored::New;
        }
        Ok(self.record_put(source, converter, key, inputs, stored))
    }

    /// `tag` with this store's format marker ([`Game::format`]): a tag a
    /// converter wrote as Halo 2's (the marker's default) takes the game's;
    /// one already marked as the game's is stored as it is. A tag marked as
    /// another game's is [`Error::Format`]: a Halo 1 store holds no Halo 3
    /// tag. An alias has no marker of its own.
    pub(crate) fn marked<'t>(&self, tag: &'t LooseTag) -> Result<std::borrow::Cow<'t, LooseTag>> {
        let want = self.game.format();
        // A tag in a format with an engine extension area has the root to
        // the area's end: a reader that goes by the marker reads the area
        // (`defs::encode_as`).
        if let Body::Tree(t) = &tag.body
            && let Some(def) = tags::defs::Defs::builtin().group(tag.key.group)
            && let Some(end) = def.extension_end(want)
            && t.nodes.first().is_some_and(|root| root.size < end)
        {
            return Err(Error::Unsupported {
                key: tag.key.clone(),
                what: format!(
                    "a {:#x}-byte root in {want}'s format (its engine extension needs {end:#x}; write it with defs::encode_as)",
                    t.nodes[0].size
                ),
            });
        }
        match &tag.body {
            Body::Tree(t) if t.format == want => Ok(std::borrow::Cow::Borrowed(tag)),
            Body::Tree(t) if t.format == TagFormat::Halo2 => {
                let mut out = tag.clone();
                if let Body::Tree(t) = &mut out.body {
                    t.format = want;
                }
                Ok(std::borrow::Cow::Owned(out))
            }
            Body::Tree(t) => Err(Error::Format {
                key: tag.key.clone(),
                format: t.format,
                game: self.game,
            }),
            Body::Alias { .. } => Ok(std::borrow::Cow::Borrowed(tag)),
        }
    }

    /// Moves a community map's main file of `key` aside as a variant, so an
    /// official source's tag becomes the main file (sandbox lookups read
    /// main files only). Every listed level that read the main file names
    /// the variant from here on.
    fn demote_main(&mut self, key: &TagKey) -> Result<()> {
        let main = self.repo.path_of(key, None);
        let bytes = std::fs::read(&main)?;
        let v = tags::repo::hex(&Sha256::digest(&bytes)[..6]);
        let to = self.repo.path_of(key, Some(&v));
        if !to.exists() {
            write_atomic(&to, &bytes)?;
        }
        let stems: Vec<String> = self
            .levels
            .iter()
            .filter(|(_, e)| !e.variants.contains_key(key))
            .map(|(s, _)| s.clone())
            .collect();
        let mut readers = Vec::new();
        for stem in stems {
            if self.reaches(&stem)?.contains(key) {
                readers.push(stem);
            }
        }
        std::fs::remove_file(&main)?;
        for e in self.index.get_mut(key).into_iter().flatten() {
            if e.variant.is_none() {
                e.variant = Some(v.clone());
            }
        }
        for stem in readers {
            let entry = self.levels.get_mut(&stem).expect("listed");
            entry.variants.insert(key.clone(), v.clone());
            let text = entry.to_toml();
            write_atomic(
                &self.dir().join("levels").join(format!("{stem}.toml")),
                text.as_bytes(),
            )?;
            self.reached.remove(&stem);
        }
        Ok(())
    }

    /// The keys a listed level's closure reaches, worked out once a session.
    fn reaches(&mut self, stem: &str) -> Result<&BTreeSet<TagKey>> {
        if !self.reached.contains_key(stem) {
            let entry = &self.levels[stem];
            let mut view = View {
                repo: &mut self.repo,
                variants: &entry.variants,
            };
            let c = closure(&mut view, std::slice::from_ref(&entry.scenario))
                .map_err(Error::from)?;
            let keys = c.tags.into_iter().map(|t| t.key).collect();
            self.reached.insert(stem.to_owned(), keys);
        }
        Ok(&self.reached[stem])
    }

    /// Lists `level` in `errors.txt` as not entered because its closure
    /// reaches `keys`, each an errored key (a level whose conversion
    /// failed names its scenario). An entry the level had from an earlier
    /// import is removed.
    pub fn refuse_level(&mut self, level: &str, keys: &[TagKey]) -> Result<()> {
        if self.levels.remove(level).is_some() {
            let file = self.dir().join("levels").join(format!("{level}.toml"));
            match std::fs::remove_file(file) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        self.errors
            .retain(|e| !matches!(e, ErrLine::Refused { level: l, .. } if l == level));
        for k in keys {
            self.errors.push(ErrLine::Refused {
                level: level.into(),
                key: k.clone(),
            });
        }
        self.commit()
    }

    /// Enters a level, last: after every tag its closure reaches is stored.
    ///
    /// Refused, and not entered, when its scenario is not stored
    /// ([`Error::NoScenario`]), when the closure reaches a key with a
    /// recorded error ([`Error::Errored`]; the level is listed in
    /// `errors.txt`), names a key the store lacks ([`Error::Missing`]), or
    /// reaches a Halo 1 tag of a [`crate::PAYLOAD_GROUPS`] group whose copy
    /// it names (its variant, or the main file) has no payload
    /// ([`Error::NoPayload`]): the build on load would refuse it.
    pub fn add_level(&mut self, entry: LevelEntry) -> Result<()> {
        let stem = entry.stem.clone();
        if self.repo.file(&entry.scenario)?.is_none() && !entry.variants.contains_key(&entry.scenario)
        {
            return Err(Error::NoScenario {
                map: stem,
                key: entry.scenario,
            });
        }
        let mut view = View {
            repo: &mut self.repo,
            variants: &entry.variants,
        };
        let c = closure(&mut view, std::slice::from_ref(&entry.scenario))
            .map_err(Error::from)?;
        let errored: BTreeSet<&TagKey> = c
            .missing
            .keys()
            .filter(|k| {
                self.errors
                    .iter()
                    .any(|e| matches!(e, ErrLine::Error { key, .. } if key == *k))
            })
            .collect();
        if !errored.is_empty() {
            let keys: Vec<TagKey> = errored.into_iter().cloned().collect();
            self.errors
                .retain(|e| !matches!(e, ErrLine::Refused { level, .. } if *level == stem));
            for k in &keys {
                self.errors.push(ErrLine::Refused {
                    level: stem.clone(),
                    key: k.clone(),
                });
            }
            self.commit()?;
            return Err(Error::Errored { map: stem, keys });
        }
        if !c.missing.is_empty() {
            let keys = c.missing.into_iter().collect();
            return Err(Error::Missing { map: stem, keys });
        }
        // What `level_sandbox::settle` reads on load: a Halo 1 sound, string
        // list or sky in the copy the level names must carry its payload.
        let no_payload: Vec<TagKey> = c
            .tags
            .iter()
            .filter(|t| {
                self.game == Game::Halo1
                    && self.game.owns(&t.key)
                    && crate::PAYLOAD_GROUPS.contains(&t.key.group)
                    && crate::payload_of(t).is_none()
            })
            .map(|t| t.key.clone())
            .collect();
        if !no_payload.is_empty() {
            return Err(Error::NoPayload { map: stem, keys: no_payload });
        }
        self.errors
            .retain(|e| !matches!(e, ErrLine::Refused { level, .. } if *level == stem));
        write_atomic(
            &self.dir().join("levels").join(format!("{stem}.toml")),
            entry.to_toml().as_bytes(),
        )?;
        self.reached.remove(&stem);
        self.levels.insert(stem, entry);
        self.commit()
    }

    /// Writes the picture the game's own data has for level `stem`: `jpeg`
    /// as the level's `preview.jpg` ([`crate::level::PREVIEW_FILES`]), and
    /// no other picture of it is left to hide it.
    pub fn put_level_preview(&self, stem: &str, jpeg: &[u8]) -> Result<()> {
        let dir = crate::level::level_dir(&self.dir(), stem);
        write_atomic(&dir.join("preview.jpg"), jpeg)?;
        match std::fs::remove_file(dir.join("preview.png")) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    /// Writes the cloud layer the import converted from level `stem`'s sky
    /// ([`crate::level::CLOUDS_FILE`] in the level's folder), or removes a
    /// stale one when `yaml` is `None` (the sky has no cloud layer).
    pub fn put_level_clouds(&self, stem: &str, yaml: Option<&str>) -> Result<()> {
        let path = crate::level::level_dir(&self.dir(), stem).join(crate::level::CLOUDS_FILE);
        match yaml {
            Some(text) => write_atomic(&path, text.as_bytes()),
            None => match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
                _ => Ok(()),
            },
        }
    }
}

/// A level's view of the repository: its variants read in place of the main
/// files ([`Store::view`]). The build on load reads a Halo 1 level through it.
pub struct View<'a> {
    repo: &'a mut TagRepo,
    variants: &'a BTreeMap<TagKey, String>,
}

impl<'a> View<'a> {
    /// `repo` with `variants` read in place of the main files.
    pub fn new(repo: &'a mut TagRepo, variants: &'a BTreeMap<TagKey, String>) -> Self {
        View { repo, variants }
    }
}

impl Store {
    /// The tags `entry`'s level reads: its variants in place of the main
    /// files.
    pub fn view<'a>(&'a mut self, entry: &'a LevelEntry) -> View<'a> {
        View {
            repo: &mut self.repo,
            variants: &entry.variants,
        }
    }
}

impl TagSource for View<'_> {
    fn keys(&self) -> Vec<TagKey> {
        self.repo.keys()
    }

    fn read(&mut self, key: &TagKey) -> tags::repo::Result<Option<LooseTag>> {
        let Some(v) = self.variants.get(key) else {
            return self.repo.read(key);
        };
        match std::fs::read(self.repo.path_of(key, Some(v))) {
            Ok(b) => Ok(Some(decode(&b)?)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn raw(&mut self, raw: &RawRes) -> tags::repo::Result<Vec<u8>> {
        self.repo.raw(raw)
    }

    fn groups(&self) -> Vec<map::TagGroup> {
        self.repo.groups()
    }

    /// The region of the map that lists the copy this view serves.
    fn low_detail_region(
        &mut self,
        key: &TagKey,
    ) -> tags::repo::Result<Option<tags::repo::LowDetail>> {
        let variant = self.variants.get(key).map(String::as_str);
        self.repo.low_detail_of(key, variant)
    }
}

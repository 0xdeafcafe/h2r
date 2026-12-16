//! The local store of game variants and their scripts
//! (docs/formats/rules/rules-engine.md, "Live game variants in the game"):
//!
//! | Path under the store root | What |
//! |---|---|
//! | `*.h2variant` | bundles the player put there (imported files) |
//! | `live/<hash>-<position>/*.h2variant` | the presets of the signed-in player's Live game type `<hash>`, as its author last published it (the list's `position`) |
//! | `ported/<key>.h2variant` | saved variants ported at boot ([`super::port`]) |
//! | `scripts/<hash>.ir` | rules IR blobs fetched from Live, by full hash |
//!
//! The root is `<data>/game-variants` ([`default_root`]). Every
//! `.h2variant` is a whole format 2 file (`variants::portable`), so a Live
//! preset carries its game type's IR. Scripts are kept by full SHA-256 with
//! an index by the 8-byte prefix a record carries. `live/` is the store's
//! own: [`Store::put_live`] replaces a game type's folder whole and
//! [`Store::keep_live`] removes everything else in it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use content_hash::Sha256;

use super::bundle::{self, Bundle, EXTENSION};

/// The suffix of a game type's folder while [`Store::put_live`] writes it.
const PART: &str = ".part";

/// The store's directory name under the data root.
pub const DIR: &str = "game-variants";
pub const LIVE_DIR: &str = "live";
pub const PORTED_DIR: &str = "ported";
pub const SCRIPTS_DIR: &str = "scripts";

/// `<data>/game-variants`.
pub fn default_root() -> PathBuf {
    content::store::default_data_root().join(DIR)
}

/// Where a bundle came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Imported,
    Live,
    Ported,
}

/// One variant in the store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub origin: Origin,
    pub bundle: Bundle,
    pub record: [u8; variants::record::RECORD_SIZE],
    /// The script's full hash, when the record names one.
    pub hash: Option<Sha256>,
    /// The file it was read from or written to, when the store has a
    /// directory: where [`Store::set_maps`] writes it again.
    pub path: Option<PathBuf>,
}

/// The store: its entries (one per bundle id) and scripts.
#[derive(Default)]
pub struct Store {
    root: Option<PathBuf>,
    entries: Vec<Entry>,
    scripts: HashMap<Sha256, Vec<u8>>,
    prefixes: HashMap<[u8; 8], Sha256>,
    /// The ported sources' keys seen in this run.
    ported: HashSet<String>,
    /// The Live game types held, by their IR's hash.
    live: BTreeMap<Sha256, LiveType>,
}

/// A Live game type as the store holds it: its presets' bundles, as the
/// list's `position` named the game type when they were fetched.
#[derive(Clone, Debug)]
struct LiveType {
    position: u64,
    /// Whether every preset file of its folder was read: one that was not
    /// makes the next refresh fetch the game type again.
    whole: bool,
    /// Its bundles' ids.
    ids: Vec<String>,
}

fn prefix(h: &Sha256) -> [u8; 8] {
    let mut p = [0; 8];
    p.copy_from_slice(&h.0[..8]);
    p
}

/// A game type's folder name under `live/`: `<hash>-<position>`.
fn type_dir(h: &Sha256, position: u64) -> String {
    format!("{h}-{position}")
}

/// The hash and position a `live/` folder's name holds.
fn parse_type_dir(name: &str) -> Option<(Sha256, u64)> {
    let (h, position) = name.split_once('-')?;
    if !live_hle::game_variants::valid_hash(h) {
        return None;
    }
    Some((h.parse().ok()?, position.parse().ok()?))
}

/// The folders under `dir`, sorted.
fn dirs_in(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = rd.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.is_dir()).collect();
    paths.sort();
    paths
}

/// A file name of `s`'s safe characters.
fn safe(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(64)
        .collect()
}

fn bundles_in(dir: &Path) -> Vec<(PathBuf, std::io::Result<String>)> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = rd
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e == EXTENSION))
        .collect();
    paths.sort();
    paths
        .into_iter()
        .map(|p| {
            let text = std::fs::read_to_string(&p);
            (p, text)
        })
        .collect()
}

impl Store {
    /// A store with no directory (tests, and a machine with no data root).
    pub fn in_memory() -> Self {
        Self::default()
    }

    /// Reads the store under `root`. Returns it and a line for each file
    /// left out, by name.
    pub fn open(root: &Path) -> (Self, Vec<String>) {
        let mut s = Store {
            root: Some(root.to_path_buf()),
            ..Default::default()
        };
        let mut lines = Vec::new();
        if let Ok(rd) = std::fs::read_dir(root.join(SCRIPTS_DIR)) {
            for e in rd.filter_map(Result::ok) {
                let p = e.path();
                if p.extension().is_none_or(|x| x != "ir") {
                    continue;
                }
                match std::fs::read(&p) {
                    Ok(blob) => {
                        if let Err(why) = s.add_script_named(&p, blob) {
                            lines.push(format!("game variants: {} left out: {why}", p.display()));
                        }
                    }
                    Err(e) => lines.push(format!("game variants: {}: {e}", p.display())),
                }
            }
        }
        for (dir, origin) in [
            (root.to_path_buf(), Origin::Imported),
            (root.join(PORTED_DIR), Origin::Ported),
        ] {
            for (p, text) in bundles_in(&dir) {
                let added = text
                    .map_err(|e| e.to_string())
                    .and_then(|t| variants::portable::read(&t).map_err(|e| e.to_string()))
                    .and_then(|b| s.add_at(origin, b, Some(p.clone())));
                if let Err(why) = added {
                    lines.push(format!("game variants: {} left out: {why}", p.display()));
                }
            }
        }
        // Each Live game type's folder; a folder of a name that is not
        // `<hash>-<position>` (one `put_live` was writing) is not read, and
        // the next refresh removes it.
        for dir in dirs_in(&root.join(LIVE_DIR)) {
            let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            let Some((h, position)) = parse_type_dir(name) else {
                continue;
            };
            if s.live.contains_key(&h) {
                lines.push(format!(
                    "game variants: {} left out: game type {h} was read from another folder",
                    dir.display()
                ));
                continue;
            }
            let mut held = LiveType { position, whole: true, ids: Vec::new() };
            for (p, text) in bundles_in(&dir) {
                let added = text
                    .map_err(|e| e.to_string())
                    .and_then(|t| variants::portable::read(&t).map_err(|e| e.to_string()))
                    .and_then(|b| {
                        of_type(&b, &h)?;
                        let id = b.id();
                        s.add_at(Origin::Live, b, Some(p.clone())).map(|_| id)
                    });
                match added {
                    Ok(id) => held.ids.push(id),
                    Err(why) => {
                        held.whole = false;
                        lines.push(format!("game variants: {} left out: {why}", p.display()));
                    }
                }
            }
            s.live.insert(h, held);
        }
        (s, lines)
    }

    /// Indexes a script's full hash by its prefix without its blob, so the
    /// rules runtime can fetch the blob from Live by it
    /// ([`super::GameScripts::prefetch`]). A hash the prefix already names
    /// stays.
    pub fn know_hash(&mut self, h: Sha256) {
        self.prefixes.entry(prefix(&h)).or_insert(h);
    }

    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Adds a bundle that holds to the format (`Bundle::integrity`): its
    /// script's IR joins the scripts. One of the same bundle id already
    /// kept stays. Returns whether it was new.
    pub fn add(&mut self, origin: Origin, bundle: Bundle) -> Result<bool, String> {
        self.add_at(origin, bundle, None)
    }

    fn add_at(&mut self, origin: Origin, bundle: Bundle, path: Option<PathBuf>) -> Result<bool, String> {
        let checked = bundle.integrity().map_err(|e| e.to_string())?;
        let hash = match checked.script {
            Some((ir, _)) => Some(self.add_script(ir)?),
            None => None,
        };
        let id = bundle.id();
        if self.entries.iter().any(|e| e.bundle.id() == id) {
            return Ok(false);
        }
        self.entries.push(Entry {
            origin,
            bundle,
            record: *checked.variant.bytes(),
            hash,
            path,
        });
        Ok(true)
    }

    fn add_script_named(&mut self, path: &Path, blob: Vec<u8>) -> Result<(), String> {
        let want = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let got = Sha256::of(&blob);
        if got.to_string() != want {
            return Err(format!("the blob hashes to {got}, not its name"));
        }
        self.add_script(blob).map(|_| ())
    }

    /// Keeps a blob under its SHA-256 (in memory). Returns its hash.
    pub fn add_script(&mut self, blob: Vec<u8>) -> Result<Sha256, String> {
        if blob.len() > super::bundle::MAX_IR {
            return Err(format!(
                "the blob is {} bytes, over {}",
                blob.len(),
                super::bundle::MAX_IR
            ));
        }
        let h = Sha256::of(&blob);
        self.prefixes.insert(prefix(&h), h);
        self.scripts.insert(h, blob);
        Ok(h)
    }

    /// Keeps a fetched blob and writes it to `scripts/<hash>.ir`.
    pub fn save_script(&mut self, blob: Vec<u8>) -> Result<Sha256, String> {
        let bytes = blob.clone();
        let h = self.add_script(blob)?;
        if let Some(root) = &self.root {
            let dir = root.join(SCRIPTS_DIR);
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            std::fs::write(dir.join(format!("{h}.ir")), bytes).map_err(|e| e.to_string())?;
        }
        Ok(h)
    }

    /// The full hash the store knows for `p`, with or without its blob.
    pub fn full_hash(&self, p: [u8; 8]) -> Option<Sha256> {
        self.prefixes.get(&p).copied()
    }

    /// The blob whose SHA-256 starts with `p`, when the store has it.
    pub fn script(&self, p: [u8; 8]) -> Option<&[u8]> {
        let h = self.prefixes.get(&p)?;
        self.scripts.get(h).map(Vec::as_slice)
    }

    /// Writes `bundle` to `<dir>/<name>.h2variant` and adds it.
    fn put(
        &mut self,
        origin: Origin,
        dir: &str,
        name: &str,
        bundle: Bundle,
    ) -> Result<bool, String> {
        bundle.integrity().map_err(|e| e.to_string())?;
        let mut at = None;
        if let Some(root) = &self.root {
            let dir = root.join(dir);
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let path = dir.join(format!("{}.{EXTENSION}", safe(name)));
            let text = bundle.canonical();
            if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
                std::fs::write(&path, text).map_err(|e| e.to_string())?;
            }
            at = Some(path);
        }
        self.add_at(origin, bundle, at)
    }

    /// Sets the map variants the kept game variant `id` (its bundle id)
    /// suggests, `maps` in the order given and at most
    /// [`variants::portable::MAX_MAPS`] (`Bundle::with_maps`), none to clear
    /// them. The record is untouched; the bundle, so its id, changes, and
    /// the file it came from is written again with the new bytes. Returns
    /// the new id. A Live preset is refused: Live sends its copy again each
    /// time its author publishes the game type, and the copy carries no
    /// suggestions; so is an id the
    /// store does not hold, and an id of suggestions another kept bundle
    /// already has.
    pub fn set_maps(
        &mut self,
        id: &str,
        maps: Vec<variants::portable::MapSuggestion>,
    ) -> Result<String, String> {
        let at = self
            .entries
            .iter()
            .position(|e| e.bundle.id() == id)
            .ok_or_else(|| format!("no game variant {id} is kept here"))?;
        let entry = &self.entries[at];
        if entry.origin == Origin::Live {
            return Err(format!(
                "{} is a Live preset: Live keeps its copy, which carries no map variants",
                entry.bundle.name
            ));
        }
        let bundle = entry.bundle.clone().with_maps(maps).map_err(|e| e.to_string())?;
        let new = bundle.id();
        if new == id {
            return Ok(new);
        }
        if self.entries.iter().any(|e| e.bundle.id() == new) {
            return Err(format!("{} with those map variants is already kept", bundle.name));
        }
        if let Some(path) = &entry.path {
            std::fs::write(path, bundle.canonical())
                .map_err(|e| format!("{}: {e}", path.display()))?;
        }
        self.entries[at].bundle = bundle;
        Ok(new)
    }

    /// The position Live's list named game type `h` by when the store's
    /// copy of its presets was fetched; None for a game type the store does
    /// not hold whole (a refresh fetches it).
    pub fn live_position(&self, h: &Sha256) -> Option<u64> {
        self.live.get(h).filter(|t| t.whole).map(|t| t.position)
    }

    /// Replaces Live game type `h`'s presets with `bundles`, fetched when
    /// the list named it by `position`: each must hold to the format and
    /// carry `h`'s IR, or none is kept. With a directory they are written
    /// to `live/<hash>-<position>/` (a folder written whole, then put in
    /// the old one's place). Returns how many bundles the game type did not
    /// have before.
    pub fn put_live(&mut self, h: Sha256, position: u64, bundles: Vec<Bundle>) -> Result<usize, String> {
        for b in &bundles {
            b.integrity().map_err(|e| format!("{}: {e}", b.name))?;
            of_type(b, &h).map_err(|e| format!("{}: {e}", b.name))?;
        }
        let name = type_dir(&h, position);
        let mut paths = vec![None; bundles.len()];
        if let Some(root) = &self.root {
            let live = root.join(LIVE_DIR);
            let part = live.join(format!("{name}{PART}"));
            let _ = std::fs::remove_dir_all(&part);
            std::fs::create_dir_all(&part).map_err(|e| format!("{}: {e}", part.display()))?;
            for (i, b) in bundles.iter().enumerate() {
                let file = format!("{i:02}-{}.{EXTENSION}", safe(&b.name));
                std::fs::write(part.join(&file), b.canonical()).map_err(|e| format!("{file}: {e}"))?;
                paths[i] = Some(live.join(&name).join(file));
            }
            for dir in dirs_in(&live) {
                let of_h = dir
                    .file_name()
                    .and_then(|n| n.to_str())
                    .and_then(parse_type_dir)
                    .is_some_and(|(at, _)| at == h);
                if of_h {
                    std::fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
                }
            }
            std::fs::rename(&part, live.join(&name)).map_err(|e| format!("{name}: {e}"))?;
        }
        let old = self.live.remove(&h).map(|t| t.ids).unwrap_or_default();
        self.entries
            .retain(|e| !(e.origin == Origin::Live && old.contains(&e.bundle.id())));
        let mut held = LiveType { position, whole: true, ids: Vec::new() };
        let mut new = 0;
        for (b, path) in bundles.into_iter().zip(paths) {
            let id = b.id();
            self.add_at(Origin::Live, b, path)?;
            new += usize::from(!old.contains(&id));
            held.ids.push(id);
        }
        self.live.insert(h, held);
        Ok(new)
    }

    /// Keeps only the Live game types in `listed` (the list Live last
    /// sent): the others' presets leave the store, and with a directory
    /// everything else under `live/` is removed. Returns how many presets
    /// left.
    pub fn keep_live(&mut self, listed: &HashSet<Sha256>) -> usize {
        let gone: Vec<Sha256> = self.live.keys().filter(|h| !listed.contains(h)).copied().collect();
        let mut ids = HashSet::new();
        for h in gone {
            if let Some(t) = self.live.remove(&h) {
                ids.extend(t.ids);
            }
        }
        let before = self.entries.len();
        self.entries
            .retain(|e| !(e.origin == Origin::Live && ids.contains(&e.bundle.id())));
        let Some(root) = &self.root else {
            return before - self.entries.len();
        };
        let Ok(rd) = std::fs::read_dir(root.join(LIVE_DIR)) else {
            return before - self.entries.len();
        };
        for e in rd.filter_map(Result::ok) {
            let p = e.path();
            let held = p.is_dir()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .and_then(parse_type_dir)
                    .is_some_and(|(h, position)| self.live.get(&h).is_some_and(|t| t.position == position));
            if held {
                continue;
            }
            let removed = if p.is_dir() {
                std::fs::remove_dir_all(&p)
            } else {
                std::fs::remove_file(&p)
            };
            if let Err(e) = removed {
                logging::info!(target: "game_variants", "{} not removed: {e}", p.display());
            }
        }
        before - self.entries.len()
    }

    /// Whether `ported/<key>.h2variant` exists (in memory: whether a
    /// ported entry of that key was added).
    pub fn has_ported(&self, key: &str) -> bool {
        self.ported.contains(key)
            || self.root.as_ref().is_some_and(|root| {
                root.join(PORTED_DIR)
                    .join(format!("{}.{EXTENSION}", safe(key)))
                    .is_file()
            })
    }

    /// A ported save, saved under `ported/<key>.h2variant`.
    pub fn put_ported(&mut self, key: &str, bundle: Bundle) -> Result<bool, String> {
        let added = self.put(Origin::Ported, PORTED_DIR, key, bundle)?;
        self.ported.insert(key.to_owned());
        Ok(added)
    }
}

/// Refuses a bundle that does not carry game type `h`'s IR.
fn of_type(b: &Bundle, h: &Sha256) -> Result<(), String> {
    match bundle::script_hash(b) {
        Some(got) if got == *h => Ok(()),
        Some(got) => Err(format!("its script is {got}, not game type {h}")),
        None => Err(format!("it carries no script, not game type {h}")),
    }
}

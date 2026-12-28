//! What Studio holds of the other games' converted maps, and whether a tag
//! of them can be used in a Halo 2 map
//! (docs/apps/studio/agent-api/agent-api-methods-tags.md, "Finding content by name"
//! and "Taking from a converted map").
//!
//! The converters keep their maps in the tags tree's store folders, apart
//! from the Halo 2 manifests (`<tags>/maps/`) the Index and a take read
//! (docs/games/h1/asset-store.md):
//!
//! | File under `<tags>/<halo1\|halo3>/` | Gives |
//! |---|---|
//! | `index` | every converted tag, the levels that hold it and their variants |
//! | `levels/<stem>.toml` | the level is converted, and its variants |
//! | `errors.txt` | named conversion errors and refused closures, per level |
//!
//! Only tags under `halo1\` and `halo3\` are listed: a Halo 2 path a
//! converter wrote a variant of is Halo 2's tag, and is never offered in its
//! place. [`Converted`] reads the files and writes nothing.
//!
//! A take names a converted level as its donor by its map name
//! (`halo3_guardian`): `workspace::donor` reads the level's own copies for
//! the preview, the write and the build alike. Here are what the store's
//! files add to that: [`Converted::donors`] (the levels and the tags each
//! holds cleanly, the patch world's donors), [`Converted::clean_donor`]
//! (the level a take comes from, or its named fault) and
//! [`Converted::closure_problems`] (a tag the closure adds that has a named
//! conversion error or refusal in that level). [`Donation`] is the donor as
//! the preview read it, with the store revision a write checks.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use ::tags::repo::TagKey;
use ::workspace::edits::key_text;
use ::workspace::reach::Reach;
use h1_store::LevelEntry;
use h1_store::key::Game;
use map::FourCC;
use serde_json::{Value, json};

use crate::App;

/// Characters kept of a converter's reason.
const WHY_SHOWN: usize = 240;

/// Whether a tag can be used in the open scenario.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Availability {
    /// The open map holds it.
    InScenario,
    /// A Halo 2 map of the tree holds it as main content: it can be taken
    /// (the closure is counted by the take's preflight).
    Available,
    /// A converted level holds it cleanly: a take's preflight says what it
    /// would bring into the map.
    CheckRequired,
    /// It cannot be used; the reason says why.
    Blocked,
}

impl Availability {
    /// The agent API's word.
    pub fn id(self) -> &'static str {
        match self {
            Availability::InScenario => "in_scenario",
            Availability::Available => "available",
            Availability::CheckRequired => "check_required",
            Availability::Blocked => "blocked",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Availability::InScenario => "In this scenario",
            Availability::Available => "Available to add",
            Availability::CheckRequired => "Converted map · check required",
            Availability::Blocked => "Blocked",
        }
    }
}

/// One converted level holding a tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Provenance {
    pub game: Game,
    /// The level's stem (`guardian`).
    pub map: String,
    /// The source it was converted from (`disc`, `pc`, `custom_edition`);
    /// empty for a tag that only an error names.
    pub source: String,
    /// The variant file the level reads in place of the main one.
    pub variant: Option<String>,
    /// The converters' version that wrote this copy.
    pub converter: Option<u32>,
}

impl Provenance {
    /// The level as a map name (`halo3_guardian`): no Halo 2 map has it.
    pub fn map_name(&self) -> String {
        format!("{}_{}", self.game.dir(), self.map)
    }

    pub fn json(&self) -> Value {
        json!({
            "game": self.game.dir(),
            "map": self.map,
            "source": self.source,
            "variant": self.variant,
            "converter": self.converter,
        })
    }
}

/// One hit of [`App::cross_search`].
#[derive(Clone, Debug)]
pub struct Candidate {
    pub key: TagKey,
    /// `halo1`, `halo2` or `halo3`, from the path.
    pub game: &'static str,
    /// The maps holding it: Halo 2 maps by stem, converted levels as
    /// [`Provenance::map_name`].
    pub maps: BTreeSet<String>,
    /// The open map holds it.
    pub here: bool,
    /// How the open level places it: the palette entry, or the one to add.
    pub slot: Option<scenario_edit::PaletteSlot>,
    /// The converted levels holding it.
    pub provenance: Vec<Provenance>,
    pub availability: Availability,
    pub reason: String,
    pub score: i32,
}

/// What [`App::cross_search`] found.
#[derive(Clone, Debug, Default)]
pub struct Discovery {
    /// Best first, cut to the limit.
    pub hits: Vec<Candidate>,
    /// Matches before the cut.
    pub total: usize,
    /// What could not be read.
    pub problems: Vec<String>,
}

/// Whether `key` is a converted game's tag, by its path.
pub fn is_converted(key: &TagKey) -> bool {
    game_of(key).is_some()
}

/// The converted game `key` is a tag of, by its path.
pub fn game_of(key: &TagKey) -> Option<Game> {
    Game::ALL.into_iter().find(|g| prefixed(&key.path, *g))
}

fn prefixed(path: &str, game: Game) -> bool {
    path.split_once('\\')
        .is_some_and(|(first, _)| first.eq_ignore_ascii_case(game.dir()))
}

fn group_of(text: &str) -> Option<FourCC> {
    match text.len() {
        4 if text.is_ascii() => Some(FourCC(text.as_bytes().try_into().ok()?)),
        8 => u32::from_str_radix(text, 16).ok().map(FourCC::from_u32),
        _ => None,
    }
}

fn short(why: &str) -> String {
    match why.char_indices().nth(WHY_SHOWN) {
        Some((end, _)) => format!("{}…", &why[..end]),
        None => why.to_owned(),
    }
}

/// A level: its game and stem.
type LevelId = (&'static str, String);

/// The converted games' store folders, read.
#[derive(Debug, Default)]
pub struct Converted {
    /// Every tag under a converted game's prefix, with the levels holding
    /// it. A tag only an error names has a level with an empty source.
    pub tags: BTreeMap<TagKey, Vec<Provenance>>,
    levels: BTreeMap<LevelId, LevelEntry>,
    errors: BTreeMap<(LevelId, TagKey), String>,
    refused: BTreeSet<(LevelId, TagKey)>,
    pub problems: Vec<String>,
}

impl Converted {
    /// Reads the store folders of the tags tree at `root`. A game with no
    /// folder reads as empty.
    pub fn read(root: &Path) -> Self {
        let mut out = Converted::default();
        for game in Game::ALL {
            let dir = root.join(game.dir());
            for e in LevelEntry::list_in(game, root) {
                out.levels.insert((game.dir(), e.stem.clone()), e);
            }
            if let Ok(text) = std::fs::read_to_string(dir.join("index")) {
                out.read_index(game, &text);
            }
            if let Ok(text) = std::fs::read_to_string(dir.join("errors.txt")) {
                out.read_errors(game, &text);
            }
        }
        out
    }

    /// `group path inputs source level converter variant`, tab separated.
    fn read_index(&mut self, game: Game, text: &str) {
        let mut bad = 0;
        for line in text.lines() {
            let f: Vec<&str> = line.split('\t').collect();
            let [group, path, _, source, map, converter, variant] = f[..] else {
                bad += 1;
                continue;
            };
            if !prefixed(path, game) {
                continue;
            }
            let Some(group) = group_of(group) else {
                bad += 1;
                continue;
            };
            let p = Provenance {
                game,
                map: map.to_owned(),
                source: source.to_owned(),
                variant: (variant != "-").then(|| variant.to_owned()),
                converter: converter.parse().ok(),
            };
            let held = self.tags.entry(TagKey::new(group, path)).or_default();
            // One row per level: the last source written is the level's.
            match held.iter_mut().find(|h| h.game == game && h.map == p.map) {
                Some(h) => *h = p,
                None => held.push(p),
            }
        }
        if bad > 0 {
            self.problems
                .push(format!("{}/index: {bad} lines not read", game.dir()));
        }
    }

    /// `error level group path why [converter]` and `refused level group
    /// path`, tab separated.
    fn read_errors(&mut self, game: Game, text: &str) {
        for line in text.lines() {
            let f: Vec<&str> = line.splitn(6, '\t').collect();
            let (level, group, path, why) = match f[..] {
                ["error", level, group, path, why] | ["error", level, group, path, why, _] => {
                    (level, group, path, Some(why))
                }
                ["refused", level, group, path] => (level, group, path, None),
                _ => continue,
            };
            let Some(group) = group_of(group) else {
                continue;
            };
            let key = TagKey::new(group, path);
            let id = (game.dir(), level.to_owned());
            match why {
                Some(why) => {
                    self.errors.insert((id, key.clone()), short(why));
                }
                None => {
                    self.refused.insert((id, key.clone()));
                }
            }
            if prefixed(path, game) {
                let held = self.tags.entry(key).or_default();
                if !held.iter().any(|h| h.game == game && h.map == level) {
                    held.push(Provenance {
                        game,
                        map: level.to_owned(),
                        source: String::new(),
                        variant: None,
                        converter: None,
                    });
                }
            }
        }
    }

    /// Why `key` cannot be read from the level of `p`, `None` when the
    /// store holds it cleanly.
    fn fault(&self, p: &Provenance, key: &TagKey) -> Option<String> {
        let at = ((p.game.dir(), p.map.clone()), key.clone());
        let map = p.map_name();
        if let Some(why) = self.errors.get(&at) {
            Some(format!("conversion error in {map}: {why}"))
        } else if self.refused.contains(&at) {
            Some(format!(
                "refused in {map}: it reaches a tag that did not convert"
            ))
        } else if p.source.is_empty() {
            Some(format!("not converted in {map}"))
        } else if !self.levels.contains_key(&at.0) {
            Some(format!(
                "{map} has no level entry: its conversion did not finish"
            ))
        } else {
            None
        }
    }

    /// Whether a converted `key` is worth a check, and why.
    pub fn judge(&self, key: &TagKey) -> (Availability, String) {
        let Some(held) = self.tags.get(key).filter(|h| !h.is_empty()) else {
            return (
                Availability::Blocked,
                "no converted map holds it".to_owned(),
            );
        };
        let mut first = None;
        for p in held {
            match self.fault(p, key) {
                None => {
                    return (
                        Availability::CheckRequired,
                        format!(
                            "converted in {}; tag.take's preflight checks it against this map",
                            p.map_name()
                        ),
                    );
                }
                Some(why) => {
                    first.get_or_insert(why);
                }
            }
        }
        (Availability::Blocked, first.unwrap_or_default())
    }

    /// The levels holding `key` cleanly.
    pub fn clean<'a>(&'a self, key: &'a TagKey) -> impl Iterator<Item = &'a Provenance> {
        let held = self.tags.get(key).map(Vec::as_slice).unwrap_or_default();
        held.iter().filter(move |p| self.fault(p, key).is_none())
    }

    /// Whether the store holds `game`'s level `stem`, its conversion done.
    pub fn holds_level(&self, game: Game, stem: &str) -> bool {
        self.levels.contains_key(&(game.dir(), stem.to_ascii_lowercase()))
    }

    /// The level `from` names (`guardian` or `halo3_guardian`) among those
    /// holding `key`; with no `from`, the first that holds it cleanly, else
    /// the first.
    pub fn donor(&self, key: &TagKey, from: Option<&str>) -> Result<&Provenance, String> {
        let held = self.tags.get(key).map(Vec::as_slice).unwrap_or_default();
        let found = match from {
            Some(from) => held.iter().find(|p| {
                p.map.eq_ignore_ascii_case(from) || p.map_name().eq_ignore_ascii_case(from)
            }),
            None => held
                .iter()
                .find(|p| self.fault(p, key).is_none())
                .or_else(|| held.first()),
        };
        found.ok_or_else(|| match from {
            Some(from) => format!("converted map {from} does not hold {}", key_text(key)),
            None => format!("no converted map holds {}", key_text(key)),
        })
    }
}

/// A take's converted donor, as the preview read it: what the patch's
/// label and the write's staleness check carry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Donation {
    pub from: Provenance,
    /// The copy of the tag the level reads: its variant, `None` for the main
    /// file.
    pub copy: Option<String>,
    /// The level's sandbox (`halo2`, `halo1`, `halo3`).
    pub sandbox: String,
    /// The game's store revision the preview read; a write refuses when it
    /// moved.
    pub revision: Option<String>,
}

impl Donation {
    pub fn of(from: Provenance, donor: &::workspace::donor::Donor, key: &TagKey) -> Self {
        Donation {
            from,
            copy: donor.copy(key).map(str::to_owned),
            sandbox: donor.entry.sandbox.clone(),
            revision: donor.revision.clone(),
        }
    }

    /// `Halo 3 guardian (disc, converter 61)`: the patch's label.
    pub fn label(&self) -> String {
        let game = self.from.game.label();
        let mut s = format!("from {game} {} ({}", self.from.map, self.from.source);
        if let Some(c) = self.from.converter {
            s.push_str(&format!(", converter {c}"));
        }
        s.push(')');
        s
    }

    /// Why a write of a preview made at this revision is stale, if it is.
    pub fn stale(&self, root: &Path) -> Option<String> {
        let now = h1_store::Store::read_revision_of(self.from.game, root);
        (now != self.revision).then(|| {
            format!(
                "the {} store changed since the count (revision {} is now {}): count again",
                self.from.game.dir(),
                self.revision.as_deref().unwrap_or("none"),
                now.as_deref().unwrap_or("none")
            )
        })
    }

    pub fn json(&self) -> Value {
        let mut v = self.from.json();
        v["map_name"] = json!(self.from.map_name());
        v["copy"] = json!(self.copy);
        v["sandbox"] = json!(self.sandbox);
        v["revision"] = json!(self.revision);
        v["label"] = json!(self.label());
        v
    }
}

impl Converted {
    /// Every converted level by map name (`halo3_guardian`) with the tags it
    /// holds cleanly: the donors a take may name
    /// (`workspace::patches::World::donors`).
    pub fn donors(&self) -> BTreeMap<String, BTreeSet<TagKey>> {
        let mut out: BTreeMap<String, BTreeSet<TagKey>> = BTreeMap::new();
        for (key, held) in &self.tags {
            for p in held.iter().filter(|p| self.fault(p, key).is_none()) {
                out.entry(p.map_name()).or_default().insert(key.clone());
            }
        }
        out
    }

    /// The level holding `key` that `from` names (its stem or map name); with
    /// none, the first that holds it cleanly. A level whose copy has a
    /// conversion error, a refusal or no entry is the error, with the reason.
    pub fn clean_donor(&self, key: &TagKey, from: Option<&str>) -> Result<&Provenance, String> {
        let p = self.donor(key, from)?;
        match self.fault(p, key) {
            Some(why) => Err(format!("{}: {why}", key_text(key))),
            None => Ok(p),
        }
    }

    /// What a closure from the level of `from` adds that did not convert
    /// cleanly there: each tag's named conversion error or refusal.
    pub fn closure_problems(&self, from: &Provenance, closure: &Reach) -> Vec<String> {
        let level: LevelId = (from.game.dir(), from.map.clone());
        let mut out = Vec::new();
        for t in closure.added() {
            let Ok(k) = ::workspace::edits::parse_key(&t.tag) else {
                continue;
            };
            let at = (level.clone(), k);
            if let Some(why) = self.errors.get(&at) {
                out.push(format!(
                    "{}: conversion error in {}: {why}",
                    t.tag,
                    from.map_name()
                ));
            } else if self.refused.contains(&at) {
                out.push(format!("{}: refused in {}", t.tag, from.map_name()));
            }
        }
        out
    }
}

/// The size and time of each file [`Converted::read`] reads or that a
/// commit writes with them.
type Stamp = Vec<Option<(u64, SystemTime)>>;

fn stamp(root: &Path) -> Stamp {
    Game::ALL
        .into_iter()
        .flat_map(|g| {
            ["index", "errors.txt", "revision", "levels"].map(|f| root.join(g.dir()).join(f))
        })
        .map(|p| {
            let m = std::fs::metadata(p).ok()?;
            Some((m.len(), m.modified().ok()?))
        })
        .collect()
}

/// The last read: the index is tens of megabytes, so it is read again only
/// when a file of it changed.
static KEPT: Mutex<Option<(PathBuf, Stamp, Arc<Converted>)>> = Mutex::new(None);

/// [`Converted::read`] of the tree at `root`, kept while its files stand.
pub fn read_kept(root: &Path) -> Arc<Converted> {
    let now = stamp(root);
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((r, s, c)) = kept.as_ref()
        && r == root
        && *s == now
    {
        return c.clone();
    }
    let read = Arc::new(Converted::read(root));
    *kept = Some((root.to_owned(), now, read.clone()));
    read
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The converted games' maps in the tags tree.
    pub fn converted_tags(&self) -> Arc<Converted> {
        read_kept(&self.tags_root())
    }
}

#[cfg(test)]
#[path = "cross_game_tests.rs"]
mod tests;

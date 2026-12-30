//! The package Play takes along (docs/apps/studio/editor-play.md, "With the
//! package"): the one the last save went to, while saves go where they went
//! then, else the one saves go to, when it is on and changes the open level.
//! When that one has nothing for the level, it is the one the level was opened
//! from.
//!
//! A play copy is the level as it is open, so it has what the document has of
//! the packages already: its placements, flocks and fog, and the fields that were
//! read into Saved when it opened or saved since. What it lacks is [`With`]: the
//! package's sounds, pictures, models, new tags, plants and cinematics, and
//! those of its edit lines the document does not say. [`build_over_copy`]
//! puts them in the copy, on a thread of [`crate::play`]'s.
//!
//! What has no saved line in the document is found by looking: a field whose
//! value is another one, a list with fewer rows than the map and the packages
//! give it. An unsaved change of the same field stays the document's.
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;

use ::content::package::{Item, Kind, Lock, Manifest, MapScope, Package, PackageId};
use ::content::store::write_atomic;
use ::workspace::assets::Takes;
use ::workspace::patches::derived_source;
use ::workspace::{
    BlockLine, GameSet, Loaded, Op, Origin, SetLine, TagEdit, Target, added_tag, build_map_settled, changes_map, edits_text,
    hex_bytes, parse_edits, scope_of, scope_of_bytes,
};
use ::map::{FourCC, Map, TagId};
use ::tags::registry::Kind as Field;
use content_hash::{Hasher, Sha256};
use scenario_edit::marker_view::game_markers::record::tail_len;

use super::edit_lines::{self, LineKind};
use super::field_addr::FieldPath;
use super::tag_doc::TagAction;
use super::{App, tag_api};
use crate::play::setup;

/// A tag as a map's index names it, its path in lower case.
type Name = (FourCC, String);

/// An item that goes over the copy.
#[derive(Debug)]
struct Goes {
    /// Its package's place in the set, and its own in the manifest.
    at: (usize, usize),
    /// The lines the document lacks, for `edits`.
    text: Option<Vec<u8>>,
    /// It stays out when the copy has this tag already.
    unless: Option<Name>,
}

/// What a package gives the open level that the level as it is open has not.
#[derive(Debug)]
pub struct With {
    pub id: String,
    pub name: String,
    /// The same when the same goes in.
    pub key: String,
    /// What cannot go in while the document has unsaved changes, in words.
    pub left: Vec<String>,
    map: String,
    set: Arc<GameSet>,
    goes: Vec<Goes>,
}

/// What [`With`] was worked out of.
#[derive(PartialEq)]
struct Of {
    /// The packages that are on, in load order.
    on: Vec<PackageId>,
    id: String,
    /// The package the open level is saved in.
    home: Option<String>,
    map: String,
    world: u64,
    tags: u64,
}

#[derive(Default)]
pub struct PlayPackage {
    /// The package a save went to, and the one saves went to then.
    saved: RefCell<Option<(String, String)>>,
    /// The levels that start without a package: the level, the package.
    without: BTreeSet<(String, String)>,
    read: Option<(Of, Option<Arc<With>>)>,
    scope: Option<(u64, MapScope)>,
    /// The level a sound was last saved from.
    sound: Option<u64>,
}

/// The packages a build of `id` takes: it and what it requires. None when it
/// is off.
fn needed<'a>(set: &'a GameSet, id: &str) -> Option<BTreeSet<&'a str>> {
    let find = |id: &str| set.on.iter().find(|e| e.loaded.package.name() == id);
    let mut todo = vec![find(id)?];
    let mut out = BTreeSet::new();
    while let Some(e) = todo.pop() {
        if out.insert(e.loaded.package.name()) {
            todo.extend(e.loaded.package.manifest.package.requires.iter().filter_map(|r| find(r)));
        }
    }
    Some(out)
}

/// Whether the copy has what `item` gives from the document itself: the
/// placements, the flocks and the fog.
fn of_the_document(item: &Item) -> bool {
    matches!(item.kind, Kind::Level | Kind::Creatures | Kind::Fog)
}

/// The packages that are on, in load order: a set read again with nothing
/// changed has the same.
pub(crate) fn ids_of(set: &GameSet) -> Vec<PackageId> {
    set.on.iter().map(|e| e.loaded.package.id).collect()
}

/// The tag `<group>:<path>` as [`Name`].
fn name_of(tag: &str) -> Option<Name> {
    let (group, path) = tag.split_once(':')?;
    Some((group.parse().ok()?, path.replace('/', "\\").to_ascii_lowercase()))
}

/// `line` with nothing to check: the build of the package checked it against
/// the map, and the copy holds the document's own values.
fn bare(line: &SetLine) -> SetLine {
    SetLine { from: None, ..line.clone() }
}

/// An `edits` item for the level, in load order.
struct Said {
    at: (usize, usize),
    goes: bool,
    /// What it says, or its bytes when they do not read: the build says why.
    edits: Result<Vec<TagEdit>, Vec<u8>>,
}

/// What every package together says of the level's lists and fields.
#[derive(Default)]
struct Sum {
    /// The rows they add to a list, less those they take out.
    rows: BTreeMap<(String, String), i64>,
    /// The last of the items that sets a field.
    last: BTreeMap<(String, String), usize>,
    /// The rows the lines so far put right.
    given: BTreeMap<(String, String), i64>,
}

impl Sum {
    fn of(said: &[Said]) -> Self {
        let mut out = Sum::default();
        for (n, s) in said.iter().enumerate() {
            for e in s.edits.iter().flatten() {
                let key = |path: &str| (e.tag.to_ascii_lowercase(), path.to_owned());
                for b in &e.block {
                    *out.rows.entry(key(&b.path)).or_default() += match b.op {
                        Op::Add => 1,
                        Op::Remove => -1,
                        Op::Move => 0,
                    };
                }
                for l in &e.set {
                    out.last.insert(key(&l.path), n);
                }
            }
        }
        out
    }
}

impl App {
    /// The package Play takes for the open level.
    fn play_package_id(&self) -> String {
        let target = self.write_target_name();
        match &*self.play_package.saved.borrow() {
            Some((then, package)) if *then == target => package.clone(),
            _ => target,
        }
    }

    /// A save went to `package`: Play takes that one.
    pub(super) fn play_package_saved(&self, package: &str) {
        self.play_package.saved.replace(Some((self.write_target_name(), package.to_owned())));
    }

    /// A sound was saved to `package`.
    pub(crate) fn play_sound_saved(&mut self, package: &str) {
        self.play_package_saved(package);
        self.play_package.sound = Some(self.session.world_rev());
    }

    /// A sound was saved from this level, and the game plays no sound.
    pub(crate) fn saved_sound_is_silent(&self) -> bool {
        !self.pairing.game_audio && self.play_package.sound == Some(self.session.world_rev())
    }

    /// The levels that start without a package, to put back when a start is
    /// refused.
    pub(crate) fn play_without(&self) -> BTreeSet<(String, String)> {
        self.play_package.without.clone()
    }

    pub(crate) fn put_play_without(&mut self, without: BTreeSet<(String, String)>) {
        self.play_package.without = without;
    }

    /// Work out again what Play takes, when a package, the document or the
    /// choice of package changed.
    pub(crate) fn read_play_package(&mut self) {
        // A level nothing was saved from has no package in front.
        let wanted = self.edits.uses_target() || self.play_package.saved.borrow().is_some();
        let Some(map) = self.session.map_name().filter(|_| wanted).map(str::to_owned) else {
            self.play_package.read = None;
            return;
        };
        let set = self.package_set();
        let of = Of {
            on: ids_of(&set),
            id: self.play_package_id(),
            home: self.level_file.package.clone(),
            map,
            world: self.session.world_rev(),
            tags: self.tags.rev(),
        };
        if self.play_package.read.as_ref().is_some_and(|(was, _)| *was == of) {
            return;
        }
        let scope = match self.play_package.scope {
            Some((world, scope)) if world == of.world => Some(scope),
            _ => self.session.source().and_then(|s| s.open().ok()).map(|m| scope_of(m.header().cache_type)),
        };
        self.play_package.scope = scope.map(|s| (of.world, s));
        let lacks = |id: &str| self.what_it_lacks(&of.map, id, &set, scope?);
        let home = of.home.as_deref().filter(|home| *home != of.id);
        let with = lacks(&of.id).or_else(|| lacks(home?)).map(Arc::new);
        self.play_package.read = Some((of, with));
    }

    /// What goes into the next play copy of the open level. As
    /// [`Self::read_play_package`] left it.
    pub(crate) fn play_with(&self) -> Option<&Arc<With>> {
        self.play_package_front().filter(|w| !self.plays_without(w))
    }

    /// [`Self::play_with`], whether or not the level starts without it.
    pub(crate) fn play_package_front(&self) -> Option<&Arc<With>> {
        // The other sandboxes are built by the game out of its own set.
        let native = setup::current(self).sandbox == setup::Sandbox::Native;
        self.level_package().filter(|_| native)
    }

    /// The package in front, whatever the level is played as.
    pub(crate) fn level_package(&self) -> Option<&Arc<With>> {
        self.play_package.read.as_ref()?.1.as_ref()
    }

    /// Every item of the package saves of the open level go to and of those it
    /// needs, with its package and its place there. As
    /// [`Self::read_play_package`] left it.
    pub(crate) fn carried_items(&self) -> Vec<(String, usize, Item)> {
        let Some((of, _)) = &self.play_package.read else { return Vec::new() };
        let set = self.package_set();
        let Some(ids) = needed(&set, &of.id) else { return Vec::new() };
        let mut out = Vec::new();
        for package in set.on.iter().map(|e| &e.loaded.package).filter(|p| ids.contains(p.name())) {
            let items = package.manifest.items.iter().enumerate();
            out.extend(items.map(|(n, item)| (package.name().to_owned(), n, item.clone())));
        }
        out
    }

    fn plays_without(&self, with: &With) -> bool {
        self.play_package.without.iter().any(|(map, id)| *map == with.map && *id == with.id)
    }

    /// Start the open level with its package, or without: from its next
    /// start on, until it is said again. Refused with no package to take.
    pub(crate) fn set_play_with(&mut self, on: bool) -> Result<(), String> {
        self.read_play_package();
        let Some(with) = self.play_package_front() else {
            // Without one is how it starts.
            return if on { Err("no package that is on changes the open level".into()) } else { Ok(()) };
        };
        let of = (with.map.clone(), with.id.clone());
        if on {
            self.play_package.without.remove(&of);
        } else {
            self.play_package.without.insert(of);
        }
        Ok(())
    }

    /// What package `id` and those it needs have for the level `map` that the
    /// document has not.
    fn what_it_lacks(&self, map: &str, id: &str, set: &Arc<GameSet>, scope: MapScope) -> Option<With> {
        let target = Target { name: map, scope };
        let ids = needed(set, id)?;
        let read = |package: &str, item: &Item| {
            let read = self.level_file.patches.iter().find(|(p, _)| p == package);
            read.is_some_and(|(_, ids)| ids.keys().any(|id| item.source.as_deref() == Some(derived_source(id).as_str())))
        };
        let mut said = Vec::new();
        let mut goes = Vec::new();
        for (p, entry) in set.on.iter().enumerate() {
            let package = &entry.loaded.package;
            let wanted = ids.contains(package.name());
            // The document has the lines of the person's own packages.
            if !wanted && entry.origin == Origin::Baked {
                continue;
            }
            for (n, item) in package.manifest.items.iter().enumerate() {
                if !changes_map(item) || !target.takes(&item.maps) || of_the_document(item) {
                    continue;
                }
                if item.kind != Kind::Edits {
                    if wanted {
                        let unless = added_tag(item).filter(|_| item.kind == Kind::Tag && item.replaces.is_none());
                        goes.push(Goes { at: (p, n), text: None, unless: unless.map(|k| (k.group, k.path.to_ascii_lowercase())) });
                    }
                    continue;
                }
                // A patch of the placements is in the level as it was read.
                if read(package.name(), item) {
                    continue;
                }
                let bytes = item.source.as_ref().and_then(|s| entry.loaded.files.get(s)).cloned().unwrap_or_default();
                let edits = std::str::from_utf8(&bytes).ok().and_then(|t| parse_edits(t).ok());
                let edits = edits.map(|l| l.into_iter().map(|(e, _)| e).collect()).ok_or(bytes);
                said.push(Said { at: (p, n), goes: wanted, edits });
            }
        }
        let mut left = Vec::new();
        goes.extend(self.lines_it_lacks(&said, &mut left));
        if goes.is_empty() && left.is_empty() {
            return None;
        }
        goes.sort_by_key(|g| g.at);
        let mut h = Hasher::default();
        let mut add = |bytes: &[u8]| {
            h.update(&(bytes.len() as u64).to_le_bytes());
            h.update(bytes);
        };
        add(map.as_bytes());
        for g in &goes {
            let package = &set.on[g.at.0].loaded.package;
            let item = &package.manifest.items[g.at.1];
            add(package.name().as_bytes());
            match &g.text {
                Some(text) => add(text),
                None => {
                    add(serde_json::to_string(item).unwrap_or_default().as_bytes());
                    for file in item.source.iter().chain(&item.inputs) {
                        add(package.lock.files.get(file).map(ToString::to_string).unwrap_or_default().as_bytes());
                    }
                }
            }
        }
        Some(With {
            id: id.to_owned(),
            name: self.package_name(id),
            key: h.finish().to_string(),
            left,
            map: map.to_owned(),
            set: Arc::clone(set),
            goes,
        })
    }

    /// The `edits` items that go in, each with the lines the document does
    /// not say already.
    fn lines_it_lacks(&self, said: &[Said], left: &mut Vec<String>) -> Vec<Goes> {
        if !said.iter().any(|s| s.goes) {
            return Vec::new();
        }
        let doc = &self.tags;
        let ids: BTreeMap<String, TagId> =
            doc.tags().iter().filter_map(|t| Some((edit_lines::tag_ref(doc, t.id)?.to_ascii_lowercase(), t.id))).collect();
        let mut sum = Sum::of(said);
        let mut out = Vec::new();
        // The rows the document has are the ones that were there first.
        for (n, s) in said.iter().enumerate().rev().filter(|(_, s)| s.goes) {
            let edits = match &s.edits {
                Ok(edits) => edits,
                Err(bytes) => {
                    out.push(Goes { at: s.at, text: Some(bytes.clone()), unless: None });
                    continue;
                }
            };
            let mut put = |edits: &[TagEdit], unless: Option<Name>| {
                if !edits.is_empty()
                    && let Ok(text) = edits_text(edits)
                {
                    out.push(Goes { at: s.at, text: Some(text.into_bytes()), unless });
                }
            };
            let mut lacks = Vec::new();
            for e in edits {
                let whole = || TagEdit { was: None, set: e.set.iter().map(bare).collect(), ..e.clone() };
                match ids.get(&e.tag.to_ascii_lowercase()).copied() {
                    // The copy of a tag is in the play copy, with its lines,
                    // only where the level has it placed.
                    Some(id) if doc.copied(id).is_some() => put(&[whole()], name_of(&e.tag)),
                    Some(id) => lacks.extend(self.entry_it_lacks(id, e, n, &mut sum, left)),
                    None => lacks.push(whole()),
                }
            }
            put(&lacks, None);
        }
        out
    }

    /// What of `e`, the item `n`'s, the document's tag `id` has not.
    fn entry_it_lacks(&self, id: TagId, e: &TagEdit, n: usize, sum: &mut Sum, left: &mut Vec<String>) -> Option<TagEdit> {
        let doc = &self.tags;
        let tag = e.tag.to_ascii_lowercase();
        let draft = edit_lines::of_one(doc, id);
        let mut block = Vec::new();
        let mut odd = false;
        let paths: BTreeSet<&str> = e.block.iter().map(|b| b.path.as_str()).collect();
        for path in paths {
            let lines: Vec<_> = e.block.iter().filter(|b| b.path == path).collect();
            let key = (tag.clone(), path.to_owned());
            let given = sum.given.entry(key.clone()).or_default();
            let short = match self.rows_of(id, path) {
                Some((disc, now)) => i64::from(disc) + sum.rows.get(&key).copied().unwrap_or(0) - i64::from(now) - *given,
                // Rows inside a row it has not got.
                None => lines.len() as i64,
            };
            if short == 0 {
                continue;
            }
            if lines.iter().any(|b| b.op != Op::Add) {
                odd = true;
            } else if short > 0 {
                let take = (short as usize).min(lines.len());
                *given += take as i64;
                block.extend(lines[lines.len() - take..].iter().map(|b| (*b).clone()));
            } else if let Some((_, now)) = self.rows_of(id, path) {
                // The document has rows the package no longer gives.
                *given += short;
                let gone = (i64::from(now) + short).max(0) as usize..now as usize;
                block.extend(gone.rev().map(|i| BlockLine {
                    path: path.to_owned(),
                    op: Op::Remove,
                    like: None,
                    index: Some(i),
                    to: None,
                }));
            }
        }
        let drafted = |path: &str| draft.items.iter().any(|i| i.line == path);
        let set: Vec<SetLine> = e
            .set
            .iter()
            .filter(|l| sum.last.get(&(tag.clone(), l.path.clone())).is_none_or(|last| *last <= n))
            .filter(|l| !drafted(&l.path) && !self.document_says(id, l))
            .map(bare)
            .collect();
        if block.is_empty() && set.is_empty() && !odd {
            return None;
        }
        if odd || draft.items.iter().any(|i| i.kind == LineKind::Block) {
            left.push(format!("{} has other rows here than in the package: open the level again to play it as saved", e.tag));
            return None;
        }
        Some(TagEdit { tag: e.tag.clone(), was: None, block, set })
    }

    /// The rows of the list at `path`: as the map has it, and now.
    fn rows_of(&self, id: TagId, path: &str) -> Option<(u32, u32)> {
        let doc = &self.tags;
        let (at, _, f) = tag_api::resolve(doc, id, path).ok()?;
        let Field::Block(child) = &f.kind else { return None };
        let pair = at + f.offset;
        let (now, _) = doc.block(id, pair, child)?;
        // A list in a row that was added is in no map.
        let disc = doc.read_disc(id, pair, 4).and_then(|b| b.try_into().ok()).map_or(0, u32::from_le_bytes);
        Some((disc, now))
    }

    /// Whether the document's tag `id` has the value of `line` already.
    fn document_says(&self, id: TagId, line: &SetLine) -> bool {
        let doc = &self.tags;
        let path = FieldPath::new(line.path.as_str());
        if !path.is_data() && path.offset().is_some() {
            let Ok((at, _, f)) = tag_api::resolve(doc, id, &line.path) else { return false };
            let Ok(bytes) = hex_bytes(&line.value) else { return false };
            return doc.read(id, at + f.offset, bytes.len() as u32) == Some(bytes);
        }
        let Ok(value) = serde_json::to_value(&line.value) else { return false };
        match tag_api::set_field(doc, id, &line.path, &value) {
            Ok(TagAction::Write(w)) => doc.read(id, w.address, w.bytes.len() as u32) == Some(w.bytes),
            Ok(TagAction::ResizeData { element, field, bytes, .. }) => doc.pair(id, element + field).is_some_and(|(len, at)| {
                len as usize == bytes.len() && (len == 0 || doc.read(id, at, len) == Some(bytes))
            }),
            _ => false,
        }
    }
}

impl With {
    /// The packages with only what goes in, for a copy that has the tags
    /// `held`.
    fn packages(&self, held: &BTreeSet<Name>) -> Result<Vec<Loaded>, String> {
        let mut out = Vec::new();
        for (p, entry) in self.set.on.iter().enumerate() {
            let Loaded { package, files } = &entry.loaded;
            let mut files = files.clone();
            let mut lock = package.lock.files.clone();
            let mut items = Vec::new();
            for g in self.goes.iter().filter(|g| g.at.0 == p) {
                if g.unless.as_ref().is_some_and(|tag| held.contains(tag)) {
                    continue;
                }
                let mut item = package.manifest.items[g.at.1].clone();
                if let Some(text) = &g.text {
                    let name = format!("play/{}.yaml", g.at.1);
                    lock.insert(name.clone(), Sha256::of(text));
                    files.insert(name.clone(), text.clone());
                    item.source = Some(name);
                }
                items.push(item);
            }
            if items.is_empty() {
                continue;
            }
            let manifest = Manifest { items, ..package.manifest.clone() };
            let package = Package::new(manifest, Lock::new(lock)).map_err(|e| format!("{}: {e}", package.name()))?;
            out.push(Loaded { package, files });
        }
        Ok(out)
    }
}

/// Put `with` into the play copy `file`, taking other maps' tags from
/// `tree`. The copy is as it was when this fails. The flag areas a copy
/// keeps after its map stay.
pub(crate) fn build_over_copy(file: &Path, with: &With, tree: &Path) -> Result<(), String> {
    let at = |e: std::io::Error| format!("{}: {e}", file.display());
    let held = {
        let map = Map::open(file).map_err(|e| format!("{}: {e}", file.display()))?;
        map.tags().iter().filter_map(|t| Some((t.group, t.name.as_ref()?.to_ascii_lowercase()))).collect()
    };
    let packages = with.packages(&held)?;
    if packages.is_empty() {
        return Ok(());
    }
    let copy = std::fs::read(file).map_err(at)?;
    let tail = tail_len(&mut Cursor::new(&copy), copy.len() as u64) as usize;
    let (base, areas) = copy.split_at(copy.len() - tail);
    let scope = scope_of_bytes(base).ok_or_else(|| format!("{}: the header does not read", file.display()))?;
    let target = Target { name: &with.map, scope };
    let strict = packages.iter().map(|p| p.package.name().to_owned()).collect();
    let mut built = build_map_settled(base, &packages, &target, &strict, Some(&mut Takes(tree.to_owned())))?;
    built.bytes.extend_from_slice(areas);
    write_atomic(file, &built.bytes).map_err(at)
}

#[cfg(test)]
#[path = "play_package_tests.rs"]
pub(crate) mod tests;

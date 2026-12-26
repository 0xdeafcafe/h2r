//! Placing something another map holds (docs/apps/studio/editor-scenario.md,
//! "From another map"). The open level cannot gain a tag while it is open:
//! a tag comes in as a take in the write target, and the level holds it once
//! it is opened again with that package. So a stroke of foreign things does
//! two things: every take it needs, as one change of the package
//! ([`App::takes_write`]), and the points, kept until the level holds the tags
//! ([`Waiting`]). [`App::settle`] places them as one undo step.
//!
//! [`App::unbring`] takes the takes back out of the package and forgets the
//! points. Takes another waiting stroke needs stay until that one goes.

use ::tags::repo::TagKey;
use ::workspace::edits::key_text;
use ::workspace::journal::Note;
use ::workspace::patches::{self, Patch};
use map::FourCC;
use scenario_edit::BlockKind;
use scenario_edit::geometry::Vec3;
use serde::{Deserialize, Serialize};

use super::{Action, App};
use super::interact::asset_tag;
use super::kept::Kept;
use super::package_journal::ChangeRef;
use super::patch_store::bring::Preview;
use super::place_tools::Item;
use crate::viewport::scatter::{Point, Scatter};

/// The file under `<data>/studio`.
const FILE: &str = "waiting-strokes.json";

/// A thing of a stroke: of the open level, or of another map.
#[derive(Clone, Debug, PartialEq)]
pub enum Thing {
    Here(Item),
    Foreign(TagKey),
}

/// A stroke whose things the level does not hold yet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Waiting {
    /// `stroke-1`, one a level at a time.
    pub id: String,
    pub map: String,
    /// The package its takes are in.
    pub package: String,
    /// The changes of that package that wrote them.
    pub changes: Vec<String>,
    /// What it lays, `<group>:<path>`.
    pub tags: Vec<String>,
    /// Which of `tags` came from another map.
    pub brought: Vec<String>,
    pub points: Vec<Stood>,
}

/// A point of a waiting stroke.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stood {
    /// Which of [`Waiting::tags`].
    pub tag: usize,
    pub at: Vec3,
    pub ypr: Vec3,
    pub scale: f32,
    pub normal: Vec3,
}

/// The strokes that wait, of every level.
pub(crate) struct PlaceBring {
    waiting: Kept<Vec<Waiting>>,
    /// The opened level [`App::settle_ready`] last looked at.
    looked: Option<(String, u64)>,
}

impl Default for PlaceBring {
    fn default() -> Self {
        Self { waiting: Kept::named(FILE), looked: None }
    }
}

impl PlaceBring {
    /// A stroke that waits and brought nothing, for tests of the calls.
    #[cfg(test)]
    pub(crate) fn wait_for_test(&mut self, id: &str, map: &str) {
        let stroke = Waiting {
            id: id.to_owned(),
            map: map.to_owned(),
            package: "scratch".to_owned(),
            changes: Vec::new(),
            tags: Vec::new(),
            brought: Vec::new(),
            points: Vec::new(),
        };
        self.waiting.change(|list| list.push(stroke)).expect("the strokes are kept");
    }

    pub(super) fn at(root: &std::path::Path) -> Self {
        Self { waiting: Kept::at(root, FILE), looked: None }
    }
}

/// A waiting stroke that was placed: its entries, or why it still waits.
pub type Settled = (String, Result<Vec<(BlockKind, usize)>, String>);

impl App {
    /// The block a tag of `group` is placed in, by the palettes' own groups.
    pub fn placing_block(&self, group: FourCC) -> Option<BlockKind> {
        let blocks = &self.session.scenario()?.blocks;
        let takes = |b: &&scenario_edit::scenario::Block| {
            b.def.palette.as_ref().is_some_and(|p| p.groups.contains(&group.0))
        };
        blocks.iter().find(takes).map(|b| b.def.kind)
    }

    /// A take of each of `keys` into the open level, counted. Nothing is
    /// written.
    pub fn takes_preview(&mut self, keys: &[TagKey]) -> Result<Vec<Preview>, String> {
        if keys.is_empty() {
            return Ok(Vec::new());
        }
        let pkg = self.patch_package(None);
        let maps = self.bring_default_maps()?;
        keys.iter()
            .map(|key| {
                let from = self.bring_donor(key, None)?;
                self.bring_preview_take(&pkg, key, &from, maps.clone())
            })
            .collect()
    }

    /// Write every one of `previews` as one change of their package, or none.
    /// A take the package has already is not written twice. `None` when it
    /// had them all.
    pub fn takes_write(&mut self, previews: &[Preview], name: &str) -> Result<Option<ChangeRef>, String> {
        let pkg = previews.first().ok_or("nothing to bring")?.package.clone();
        let root = self.tags_root();
        for p in previews {
            let problems = p.problems();
            if !problems.is_empty() {
                return Err(format!("{}: {}", p.patch.tag, problems.join("; ")));
            }
            if let Some(why) = p.donor.as_ref().and_then(|d| d.stale(&root)) {
                return Err(why);
            }
        }
        let mut list = self.patches_read(&pkg)?;
        let had = list.len();
        for p in previews {
            let same = |h: &Patch| h.on && h.take.is_some() && h.tag == p.patch.tag && h.maps == p.patch.maps;
            if !list.iter().any(same) {
                let id = patches::next_id(&list);
                list.push(Patch { id, ..p.patch.clone() });
            }
        }
        if list.len() == had {
            return Ok(None);
        }
        let note = Note { name: Some(name.to_owned()), ..Note::default() };
        self.patches_write_recorded(&pkg, &list, note, Vec::new()).map(|(_, change)| change)
    }

    /// The strokes that wait for the open level.
    pub fn waiting(&self) -> Vec<&Waiting> {
        let map = self.loaded_map();
        self.place_bring.waiting.now().iter().filter(|w| Some(w.map.as_str()) == map).collect()
    }

    /// The tag a thing of the open level places, `<group>:<path>`.
    pub(super) fn thing_tag(&self, thing: &Thing) -> Result<String, String> {
        let item = match thing {
            Thing::Foreign(key) => return Ok(key_text(key)),
            Thing::Here(item) if item.like.is_some() => {
                return Err("a copy of an entry cannot wait for the level to be opened again: place it by itself".into());
            }
            Thing::Here(item) => item,
        };
        self.desk()
            .item_tag(item)
            .ok_or_else(|| format!("{}'s palette item names no tag of the open level", item.block.name()))
    }

    /// Bring what `made` needs from other maps as one change (`previews`),
    /// and keep its points until the level holds the tags.
    pub fn stroke_wait(&mut self, things: &[Thing], made: &Scatter, previews: &[Preview]) -> Result<Waiting, String> {
        if made.points.is_empty() {
            return Err("no points to place: draw or pick an area with ground in it".into());
        }
        let map = self.loaded_map().ok_or("no level is open")?.to_owned();
        let tags = things.iter().map(|t| self.thing_tag(t)).collect::<Result<Vec<_>, _>>()?;
        let brought: Vec<String> = things
            .iter()
            .filter_map(|t| match t {
                Thing::Foreign(key) => Some(key_text(key)),
                Thing::Here(_) => None,
            })
            .collect();
        let points = made
            .points
            .iter()
            .zip(&made.pieces)
            .map(|(p, tag)| Stood { tag: *tag, at: p.at, ypr: p.ypr, scale: p.scale, normal: p.normal })
            .collect();
        let package = previews.first().ok_or("nothing to bring")?.package.clone();
        let change = self.takes_write(previews, &format!("Brought {} for a stroke in {map}", brought.join(", ")))?;
        let changes = change.map(|c| c.id).into_iter().collect();
        let mut stroke = Waiting { id: String::new(), map, package, changes, tags, brought, points };
        let kept = self.place_bring.waiting.change(|list| {
            stroke.id = (1..)
                .map(|n| format!("stroke-{n}"))
                .find(|id| list.iter().all(|w| w.map != stroke.map || w.id != *id))
                .unwrap_or_default();
            list.push(stroke.clone());
        });
        if let Err(e) = kept {
            // Nothing is half done: the takes go back out.
            let back = stroke.changes.iter().try_for_each(|c| self.change_revert(&stroke.package, c).map(drop));
            let left = back.err().map(|why| format!("; its tags stay in {}: {why}", stroke.package)).unwrap_or_default();
            return Err(format!("the stroke was not kept: {e}{left}"));
        }
        self.palette_placed(&stroke.tags);
        Ok(stroke)
    }

    /// Put one of the tag `key`, which another map holds, at `at`: it waits
    /// there until the level holds the tag. What was done, in words.
    pub(crate) fn stand_foreign(&mut self, key: &TagKey, at: Vec3, ypr: Vec3) -> Result<String, String> {
        let previews = self.takes_preview(std::slice::from_ref(key))?;
        let point = Point { at, ypr, scale: 1.0, normal: [0.0, 0.0, 1.0] };
        let made = Scatter { points: vec![point], pieces: vec![0], wanted: 1, ..Scatter::default() };
        let stroke = self.stroke_wait(&[Thing::Foreign(key.clone())], &made, &previews)?;
        Ok(format!(
            "{} is brought into {}, and stands here once the level is opened again",
            super::tag_tree::leaf(&key.path),
            stroke.package
        ))
    }

    /// How many things wait for the open level.
    pub(crate) fn waiting_things(&self) -> usize {
        self.waiting().iter().map(|w| w.points.len()).sum()
    }

    /// What opens the level again, with what was brought into it.
    pub(crate) fn open_again(&self) -> Option<Action> {
        let package = self.opened_package().and_then(|dir| self.packages.iter().find(|e| e.dir == dir));
        package.map(|e| Action::OpenPackageEntry(e.key())).or_else(|| self.loaded_map().map(|m| Action::SelectMap(m.to_owned())))
    }

    /// Place the strokes whose tags the level holds. Looks once for each time
    /// a level opens. How many things were placed.
    pub(crate) fn settle_ready(&mut self) -> usize {
        let Some(map) = self.loaded_map() else { return 0 };
        let now = (map.to_owned(), self.session.world_rev());
        if self.place_bring.looked.as_ref() == Some(&now) || self.waiting().is_empty() {
            return 0;
        }
        self.place_bring.looked = Some(now);
        self.sync_tags();
        let holds = |w: &&Waiting| w.tags.iter().all(|tag| asset_tag(&self.tags, tag).is_ok());
        let ready: Vec<String> = self.waiting().into_iter().filter(holds).map(|w| w.id.clone()).collect();
        let mut placed = 0;
        for id in ready {
            match self.settle(Some(&id)) {
                Ok(done) => {
                    for (_, made) in done {
                        match made {
                            Ok(entries) => placed += entries.len(),
                            Err(why) => self.error(format!("what waited was not placed: {why}")),
                        }
                    }
                }
                Err(why) => self.error(why),
            }
        }
        placed
    }

    /// Place the strokes that wait for the open level (only `id`, when one is
    /// named), each as one undo step. One whose tags the level still lacks
    /// waits on, and says which.
    pub fn settle(&mut self, id: Option<&str>) -> Result<Vec<Settled>, String> {
        self.sync_tags();
        let strokes: Vec<Waiting> =
            self.waiting().into_iter().filter(|w| id.is_none_or(|id| w.id == id)).cloned().collect();
        if let (Some(id), true) = (id, strokes.is_empty()) {
            return Err(format!("no stroke {id} waits for the open level"));
        }
        let mut out = Vec::new();
        for w in strokes {
            let placed = self.settle_one(&w);
            if placed.is_ok() {
                self.place_bring
                    .waiting
                    .change(|list| list.retain(|x| (&x.map, &x.id) != (&w.map, &w.id)))
                    .map_err(|e| format!("{} is placed, but is still listed as waiting: {e}", w.id))?;
            }
            out.push((w.id, placed));
        }
        Ok(out)
    }

    fn settle_one(&mut self, w: &Waiting) -> Result<Vec<(BlockKind, usize)>, String> {
        let mut items = Vec::new();
        let mut lacks = Vec::new();
        for tag in &w.tags {
            match asset_tag(&self.tags, tag).map(|t| t.id) {
                Ok(id) => items.push(self.brush_item(id)?),
                Err(_) => lacks.push(tag.as_str()),
            }
        }
        if !lacks.is_empty() {
            return Err(format!(
                "the level does not hold {} yet: open it again with {} on",
                lacks.join(", "),
                w.package
            ));
        }
        let points: Vec<Point> =
            w.points.iter().map(|p| Point { at: p.at, ypr: p.ypr, scale: p.scale, normal: p.normal }).collect();
        let which: Vec<usize> = w.points.iter().map(|p| p.tag).collect();
        self.brush_commit(&items, &points, &which)
    }

    /// Forget stroke `id` of the open level and take what it brought back
    /// out of the package. What another waiting stroke needs stays, and goes
    /// with that one.
    pub fn unbring(&mut self, id: &str) -> Result<Waiting, String> {
        let strokes = self.waiting();
        let gone = strokes
            .iter()
            .find(|w| w.id == id)
            .map(|w| (*w).clone())
            .ok_or_else(|| format!("no stroke {id} waits for the open level"))?;
        let heir = strokes
            .iter()
            .find(|w| w.id != id && w.package == gone.package && w.brought.iter().any(|t| gone.brought.contains(t)))
            .map(|w| w.id.clone());
        if heir.is_none() {
            // The newest first: a revert is refused over a later change.
            for change in gone.changes.iter().rev() {
                self.change_revert(&gone.package, change)?;
            }
        }
        self.place_bring
            .waiting
            .change(|list| {
                list.retain(|x| (&x.map, x.id.as_str()) != (&gone.map, id));
                let next = list.iter_mut().find(|w| w.map == gone.map && Some(&w.id) == heir.as_ref());
                if let Some(next) = next {
                    next.changes.splice(0..0, gone.changes.iter().cloned());
                }
            })
            .map_err(|e| format!("the strokes that wait were not written: {e}"))?;
        Ok(gone)
    }
}

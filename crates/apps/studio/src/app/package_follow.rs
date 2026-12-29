//! What is open follows a package that History, or the Changes page, wrote
//! (docs/apps/studio/editor-tags.md, "The document"). An open map has what
//! its packages give it in its Saved layer from the moment it opened; when a
//! change is undone, put back or taken out, the values of it go into that
//! layer at once, under what is not saved yet.
//!
//! Three ways, by what changed:
//!
//! | Changed | The open map |
//! | --- | --- |
//! | Values | takes each ([`TagDoc::take_saved`]), one undo step. A value with an unsaved edit keeps that, and it is said |
//! | A list's entries, a payload's length | reads its tags again under the unsaved edits, as after a run that did not end (`App::restore_draft`). Undo starts again |
//! | The level's own documents or its shape, a tag a package adds, a picture | is opened again when nothing in it is unsaved, else it is said |

use std::collections::{BTreeMap, BTreeSet};

use ::content::package::Kind;
use ::workspace::SetLine;
use ::workspace::patches::Patch;
use map::TagId;

use super::edit_target::{TagsOf, apply_edit, tag_by_ref};
use super::field_addr::FieldPath;
use super::patch_store::value_words;
use super::pending_edits::Scope;
use super::tag_doc::{TagBytes, TagDoc, TagWrite, TookSaved};
use super::{App, edit_lines, tag_api};

/// The patches packages give a map, in the order they apply.
type Given = Vec<(String, Patch)>;
/// What packages have of a level that is read as it opens and no tag holds:
/// the package, and the document's words or the shape's print.
type Levels = Vec<(String, Result<String, String>)>;

/// The documents of a level that are read as it opens.
const DOCUMENTS: [Kind; 4] = [Kind::Level, Kind::Plants, Kind::Fog, Kind::Creatures];

/// What the packages gave the maps that are open, before one was written.
pub(super) struct Gave {
    docs: Vec<(TagsOf, String, Given)>,
    level: Option<(String, Levels)>,
}

impl Gave {
    /// Of the tags alone: the level's document is followed by whoever wrote it.
    pub(super) fn of_tags(self) -> Self {
        Self { level: None, ..self }
    }
}

/// The values of one tag that are others.
#[derive(Debug, PartialEq)]
struct Values {
    tag: String,
    /// Their paths, each with the value it has now: `None` is the disc's.
    paths: Vec<(String, Option<serde_yaml_ng::Value>)>,
    /// Every value the packages give the tag, in the order they apply.
    lines: Vec<(String, serde_yaml_ng::Value)>,
}

/// What is another between two states of the packages.
#[derive(Debug, Default, PartialEq)]
struct Moved {
    values: Vec<Values>,
    /// Entries of a list came, went or moved, or a payload has another length.
    lists: bool,
    /// A tag a package adds, a picture, or a thing of the level itself.
    things: bool,
}

/// Whether the values at `path` of a tag of `tag`'s group lie where only a
/// new read of the tag puts them: a payload, or a look's own list.
fn needs_read(tag: &str, path: &str) -> bool {
    FieldPath::new(path).is_data() || tag.starts_with("hlmt:") && path.starts_with("variants[")
}

fn moved(was: &Given, is: &Given) -> Moved {
    let text = |(package, patch): &(String, Patch)| (package.clone(), serde_json::to_string(patch).unwrap_or_default());
    let texts = [was, is].map(|given| given.iter().map(text).collect::<Vec<_>>());
    let mut out = Moved::default();
    if texts[0] == texts[1] {
        return out;
    }
    let [old, new]: [BTreeSet<_>; 2] = [0, 1].map(|n| texts[n].iter().collect());
    let only = |given: &'_ Given, other: &BTreeSet<&(String, String)>| -> Vec<Patch> {
        given.iter().filter(|p| !other.contains(&text(p))).map(|(_, p)| p.clone()).collect()
    };
    let mut changed = only(was, &new);
    changed.extend(only(is, &old));
    if changed.is_empty() {
        // The same patches in another order: any of them may be the last now.
        changed = is.iter().map(|(_, p)| p.clone()).collect();
    }
    let picture = |p: &Patch| p.raw.is_some() && p.tag.starts_with("bitm:");
    out.things = changed.iter().any(|p| p.new.is_some() || p.take.is_some() || picture(p) || p.tag.starts_with("scnr:"));
    let tags: BTreeSet<&str> = changed.iter().map(|p| p.tag.as_str()).filter(|tag| !tag.starts_with("scnr:")).collect();
    for tag in tags {
        let of = |given: &Given| -> Vec<Patch> { given.iter().filter(|(_, p)| p.tag == tag).map(|(_, p)| p.clone()).collect() };
        let (a, b) = (of(was), of(is));
        let last = |list: &[Patch]| -> BTreeMap<String, serde_yaml_ng::Value> {
            list.iter().flat_map(|p| &p.set).map(|l| (l.path.clone(), l.value.clone())).collect()
        };
        let (had, has) = (last(&a), last(&b));
        let paths: BTreeSet<&String> = had.keys().chain(has.keys()).filter(|path| had.get(*path) != has.get(*path)).collect();
        // A path counts a list's entries, so lines after one are of it.
        let entries = a.iter().chain(&b).any(|p| !p.block.is_empty());
        let same_entries = serde_json::to_string(&a).ok() == serde_json::to_string(&b).ok();
        if entries && !same_entries || paths.iter().any(|path| needs_read(tag, path)) {
            out.lists = true;
            continue;
        }
        if paths.is_empty() {
            continue;
        }
        out.values.push(Values {
            tag: tag.to_owned(),
            paths: paths.into_iter().map(|path| (path.clone(), has.get(path).cloned())).collect(),
            lines: b.iter().flat_map(|p| &p.set).map(|l| (l.path.clone(), l.value.clone())).collect(),
        });
    }
    out
}

/// A value that stays as it is shown, for it has an unsaved edit: the tag,
/// the path, and what the packages give there now.
type Kept = (TagId, String, Option<serde_yaml_ng::Value>);

/// Lay `values` under the edits of `doc` ([`TagDoc::take_saved`]), as one
/// step called `label`. What each comes to is read from the document with
/// the lines on it, which are then taken off. Answers what kept its edit,
/// and what did not go in.
fn take_values(doc: &mut TagDoc, values: &[Values], label: &str) -> (Vec<Kept>, Vec<String>) {
    let mut failed = Vec::new();
    let mut places: Vec<(TagId, u32, u32, String, Option<serde_yaml_ng::Value>)> = Vec::new();
    let strings = doc.new_strings().len();
    let tried = doc.try_out();
    for of in values {
        let Some(tag) = tag_by_ref(doc, &of.tag) else {
            failed.push(format!("{}: the map has no such tag", of.tag));
            continue;
        };
        for (path, now) in &of.paths {
            let place = match tag_api::addr(doc, tag, path) {
                Ok(place) => place,
                Err(why) => {
                    failed.push(format!("{} {path}: {why}", of.tag));
                    continue;
                }
            };
            places.push((tag, place.at, place.len, path.clone(), now.clone()));
            // First the disc's own, for the lines to go over.
            let disc = doc.read_disc(tag, place.at, place.len).ok_or_else(|| "unreadable".to_owned());
            let wrote = disc.and_then(|bytes| {
                doc.write_all(TagWrite { tag, address: place.at, bytes, label: path.clone(), merge: None })
            });
            if let Err(why) = wrote {
                failed.push(format!("{} {path}: {why}", of.tag));
            }
        }
        let set = of.lines.iter().map(|(path, value)| SetLine { path: path.clone(), from: None, value: value.clone() }).collect();
        failed.extend(apply_edit(doc, &::workspace::TagEdit { tag: of.tag.clone(), was: None, block: Vec::new(), set }));
    }
    let writes: Vec<TagBytes> = places.iter().filter_map(|(tag, at, len, ..)| Some((*tag, *at, doc.read(*tag, *at, *len)?))).collect();
    let names: Vec<String> = doc.new_strings().iter().skip(strings).cloned().collect();
    doc.take_back_tried(tried);
    if !failed.is_empty() {
        return (Vec::new(), failed);
    }

    let mark = doc.undo_len();
    // A name the map has only since this, under the number the bytes say.
    for name in &names {
        if let Err(why) = doc.add_string(name) {
            doc.rollback(mark);
            return (Vec::new(), vec![format!("the name {name}: {why}")]);
        }
    }
    let took = match doc.take_saved(label, writes) {
        Ok(took) => took,
        Err(why) => {
            doc.rollback(mark);
            return (Vec::new(), vec![why]);
        }
    };
    if !names.is_empty() {
        doc.squash(mark, label.to_owned());
    }
    let TookSaved { kept, .. } = took;
    let kept = places.into_iter().filter(|(tag, at, ..)| kept.contains(&(*tag, *at))).map(|(tag, _, _, path, now)| (tag, path, now));
    (kept.collect(), Vec::new())
}

impl App {
    /// What the packages have of the level `map` itself.
    fn level_opens_with(&self, map: &str) -> Levels {
        let mut out: Levels = DOCUMENTS.into_iter().flat_map(|kind| self.level_items(map, kind)).collect();
        for (package, kept) in super::package_doc::kept_map_patches(&self.data_root(), &self.stack_packages(), map) {
            let print = |(_, patch): (content_hash::Sha256, Vec<u8>)| content_hash::Sha256::of(&patch).to_string();
            out.push((package, kept.map(print).map_err(|why| why.to_string())));
        }
        out
    }

    /// What the packages give what is open, asked before one is written for
    /// [`Self::follow_packages`]. `None` where nothing open has any of it.
    pub(super) fn packages_gave(&mut self) -> Option<Gave> {
        if !self.edits.uses_target() {
            return None;
        }
        // Tags that are still to be read take the package as it is then.
        let read = self.tags.is_open();
        #[cfg(feature = "native")]
        let read = read && self.tags.for_rev == Some(self.session.world_rev());
        let mut of = Vec::new();
        if read {
            of.push(TagsOf::Open);
        }
        if self.shown_of() == TagsOf::Browsed {
            of.push(TagsOf::Browsed);
        }
        let mut docs = Vec::new();
        for of in of {
            if let Some(map) = self.map_of(of) {
                let given = self.patches_on(&map);
                docs.push((of, map, given));
            }
        }
        let map = self.session.map_name().filter(|_| self.session.is_open()).map(str::to_owned);
        let level = map.map(|map| {
            let docs = self.level_opens_with(&map);
            (map, docs)
        });
        (!docs.is_empty() || level.is_some()).then_some(Gave { docs, level })
    }

    /// A package was written by another hand than Save's: what is open takes
    /// what it gives now (module docs). `label` names the change in Undo.
    pub(super) fn follow_packages(&mut self, gave: Option<Gave>, label: &str) {
        let Some(gave) = gave else { return };
        // A map that was looked at reads its packages when it is again.
        #[cfg(feature = "native")]
        self.browse_kept.retain(|b| !edit_lines::of_doc(&b.doc).changed.is_empty());
        let mut again = match &gave.level {
            Some((map, was)) => self.level_opens_with(map) != *was,
            None => false,
        };
        for (of, map, was) in gave.docs {
            let is = self.patches_on(&map);
            let moved = moved(&was, &is);
            if moved.things && of == TagsOf::Open {
                again = true;
            }
            let drafted = |app: &Self| {
                let doc = app.tags_of(of);
                let mut tags = moved.values.iter().filter_map(|v| tag_by_ref(doc, &v.tag));
                // A path counts the entries of a list as Saved has them.
                tags.any(|tag| edit_lines::of_one(doc, tag).edits.iter().any(|e| !e.block.is_empty()))
            };
            if moved.lists || drafted(self) {
                self.read_tags_again(of, &map);
            } else if !moved.values.is_empty() {
                self.follow_values(of, &map, &moved.values, label);
            }
        }
        if again {
            self.open_level_again();
        }
    }

    fn follow_values(&mut self, of: TagsOf, map: &str, values: &[Values], label: &str) {
        let was_dirty = self.session.is_dirty();
        let (kept, failed) = take_values(self.tags_of_mut(of), values, label);
        if of == TagsOf::Open {
            self.push_tag_patches();
            if !was_dirty {
                self.session.mark_saved();
            }
        }
        for (tag, path, now) in kept {
            let thing = super::patch_store::tag_words(&edit_lines::tag_ref(self.tags_of(of), tag).unwrap_or_default()).1;
            let field = FieldPath::new(path).words();
            self.notice(kept_words(&thing, &field, now.as_ref()));
        }
        if !failed.is_empty() {
            self.stays_as_it_was(map, &failed.join("; "));
        }
    }

    /// Read the tags of document `of` again with what the packages give it
    /// now, and put its unsaved edits back over that.
    fn read_tags_again(&mut self, of: TagsOf, map: &str) {
        let doc = self.tags_of(of);
        let lines = edit_lines::of_doc(doc);
        let picked = doc.selected;
        #[cfg(feature = "native")]
        if of == TagsOf::Browsed {
            if !lines.changed.is_empty() {
                return self.stays_as_it_was(map, "it has changes that are not saved");
            }
            self.tag_browse = None;
            match self.open_browse(map) {
                Ok(mut browse) => {
                    browse.doc.selected = picked.filter(|tag| browse.doc.tag(*tag).is_some());
                    self.tag_browse = Some(browse);
                }
                Err(why) => self.error(why),
            }
            return;
        }
        // What only the document has is in no line, so it would be lost.
        let no_line = !lines.skipped.is_empty()
            || lines.items.iter().any(|i| i.needs_export.is_some())
            || self.tags.copies().iter().any(|(_, copy)| !copy.filed)
            || !self.checkpoints().is_empty();
        if no_line || cfg!(not(feature = "native")) {
            return self.stays_as_it_was(map, "it has changes that only the open level holds");
        }
        let had_steps = self.tags.can_undo();
        // The unsaved lines go through the recovery file, as after a run that
        // did not end. One that still waits for an answer waits on.
        self.sync_edit_lines();
        let waiting = self.edits.recovered.take();
        self.tags.for_rev = None;
        self.sync_tags();
        if self.edits.recovered.is_some()
            && let Err(why) = self.restore_draft()
        {
            self.error(format!("The unsaved changes of {} could not be put back: {why}", self.name_of_map(map)));
        }
        self.edits.recovered = waiting;
        self.tags.selected = picked.filter(|tag| self.tags.tag(*tag).is_some());
        if had_steps {
            self.info(format!("{} was read again, so Undo starts from here", self.name_of_map(map)));
        }
    }

    /// Open the level again for what its tags cannot take: at once with
    /// nothing unsaved in it, else that is for a person to choose.
    fn open_level_again(&mut self) {
        let Some(map) = self.loaded_map().or_else(|| self.session.map_name()).map(str::to_owned) else { return };
        #[cfg(feature = "native")]
        if self.opened_package.is_none()
            && self.store_loaded.is_none()
            && self.source().is_some()
            && self.pending_edits(Scope::Map).is_empty()
        {
            return self.select_map(&map);
        }
        let why = if self.pending_edits(Scope::Map).is_empty() {
            "this change is one that is read as a level opens"
        } else {
            "it has changes that are not saved. Saving them now writes them over what went back"
        };
        self.stays_as_it_was(&map, why);
    }

    fn stays_as_it_was(&mut self, map: &str, why: &str) {
        let name = self.name_of_map(map);
        self.notice(format!("The package went back, but {name} still shows what it had: {why}. Close {name} and open it again to see it"));
    }
}

/// What is said of a value that keeps its unsaved edit.
fn kept_words(thing: &str, field: &str, now: Option<&serde_yaml_ng::Value>) -> String {
    let now = now.map_or_else(|| "the game's own value".to_owned(), value_words);
    format!("{field} of {thing} keeps your unsaved change. The package has {now} there now, and saving writes yours over it")
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::content::package::Maps;

    fn speed(id: &str, value: f64) -> (String, Patch) {
        let line = SetLine { path: "speed".into(), from: None, value: serde_yaml_ng::to_value(value).unwrap() };
        ("mine".into(), Patch::set(id, "weap:example", Maps::default(), line))
    }

    #[test]
    fn a_value_that_went_is_the_discs_and_one_that_is_under_another_is_that() {
        let two = vec![speed("p-0001", 4.0), speed("p-0002", 5.0)];
        assert_eq!(moved(&two, &two), Moved::default());
        let one = moved(&two, &vec![speed("p-0001", 4.0)]);
        assert_eq!(one.values[0].paths, [("speed".to_owned(), Some(serde_yaml_ng::to_value(4.0).unwrap()))]);
        assert!(!one.lists && !one.things);
        let none = moved(&two, &Vec::new());
        assert_eq!(none.values[0].paths, [("speed".to_owned(), None)]);
        // The one below was taken out: the value is what it was.
        assert_eq!(moved(&two, &vec![speed("p-0002", 5.0)]).values, []);
    }

    #[test]
    fn what_keeps_its_edit_says_what_the_package_has() {
        let said = kept_words("Ghost", "Maximum forward speed", Some(&serde_yaml_ng::to_value(7.5).unwrap()));
        assert_eq!(said, "Maximum forward speed of Ghost keeps your unsaved change. The package has 7.5 there now, and saving writes yours over it");
        assert!(kept_words("Ghost", "Speed", None).contains("the game's own value"));
    }
}

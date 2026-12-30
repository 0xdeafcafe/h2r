//! **Give this look its own health** (docs/apps/studio/design/model.md, "A
//! look with its own health"). The health and the damage are the model's, so
//! every look of it has the same: a look that is to take more, or break
//! another way, needs a model of its own, and a thing that wears it.
//!
//! [`App::own_health`] makes both as copies the package adds
//! (`TagDoc::copy_tag`): the object's `hlmt`, and the object, which names it
//! and starts with the look. Nothing of what they are copied from changes.
use map::{FourCC, TagId};
use scenario_edit::edit::{Command, Op, SetField};
use scenario_edit::{Role, Value, layout};
use serde_json::json;

use super::{OwnHealth, Setup, named, set};
use crate::app::edit_target::{TagsOf, apply_edit};
use crate::app::tag_doc::TagDoc;
use crate::app::{App, edit_lines, tag_api};
use ::workspace::TagEdit;
use content::package::{split_made, unmade};

/// A look's name as the end of a path.
pub(super) fn end_of(look: &str) -> String {
    look.trim().to_ascii_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect()
}

/// `path` with `end`, and a number when a tag of `group` has that name. It
/// is outside any package's folder: [`App::copy_tag_to`] puts it in one.
fn free_path(doc: &TagDoc, group: FourCC, path: &str, end: &str) -> String {
    let taken = |p: &str| doc.tags().iter().any(|t| t.group == group && unmade(&t.name).eq_ignore_ascii_case(p));
    let first = format!("{}_{end}", unmade(path));
    let more = (2..).map(|n| format!("{first}_{n}"));
    std::iter::once(first.clone()).chain(more).find(|p| !taken(p)).unwrap_or(first)
}

impl App {
    /// Why look `index` can't be given a health of its own, if it can't.
    pub fn own_health_refusal(&self, setup: &Setup, index: usize) -> Option<String> {
        if let Err(why) = self.writable_hlmt(setup) {
            return Some(why);
        }
        let doc = &self.tags;
        if named(doc, setup.target.tag, "model").is_none() || tag_api::resolve(doc, setup.target.tag, "default_variant").is_err() {
            return Some("The vehicle, weapon or character wears the look: open that".into());
        }
        let Some(look) = setup.variants.get(index) else { return Some(format!("there is no look {index}")) };
        if look.name.is_empty() {
            return Some("Name the look first".into());
        }
        if !self.kept_in_package() {
            return Some("The copy goes in a package, and this map is saved as a file of its own".into());
        }
        if setup.target.hlmt.is_some_and(|h| doc.brought_as(h).is_some()) {
            return Some("Its model was brought in from a file, and one file is one model: bring the file in again for a thing of its own".into());
        }
        let own = doc.copied(setup.target.tag).is_some() && setup.target.hlmt.is_some_and(|h| doc.copied(h).is_some());
        let usual = super::looks::usual_name(doc, &setup.target).is_some_and(|n| n == look.name);
        (own && usual).then(|| "This is the one with its own health".into())
    }

    /// The thing that has look `index` with a health of its own, once made.
    pub fn own_health_of(&self, setup: &Setup, index: usize) -> Option<OwnHealth> {
        let (doc, look) = (&self.tags, setup.variants.get(index)?);
        doc.copies().into_iter().find_map(|(tag, copied)| {
            if copied.like != setup.target.tag {
                return None;
            }
            let hlmt = named(doc, tag, "model").filter(|h| doc.copied(*h).is_some())?;
            let (at, _, f) = tag_api::resolve(doc, tag, "default_variant").ok()?;
            let name = u32::from_le_bytes(doc.read(tag, at + f.offset, 4)?.try_into().ok()?);
            (doc.string(name) == Some(look.name.as_str())).then_some(OwnHealth { tag, hlmt, made: false })
        })
    }

    /// Give look `index` of `tag`'s model a health of its own: a copy of the
    /// model, and a copy of `tag` that wears the look on it. One undo step.
    /// The one it has, when it has one.
    pub fn own_health(&mut self, tag: TagId, index: usize) -> Result<OwnHealth, String> {
        let setup = self.inline(|app| app.model_setup(tag))?;
        if let Some(why) = self.own_health_refusal(&setup, index) {
            return Err(why);
        }
        if let Some(has) = self.own_health_of(&setup, index) {
            return Ok(has);
        }
        let hlmt = self.writable_hlmt(&setup)?;
        let look = setup.variants[index].name.clone();
        let mut made = None;
        self.tag_step(format!("{look} has its own health"), |app| {
            let model = app.copy_as_it_stands(hlmt, &end_of(&look))?;
            let object = app.copy_as_it_stands(tag, &end_of(&look))?;
            let name = edit_lines::tag_ref(&app.tags, model).ok_or("the copy has no name")?;
            set(app, object, "model", json!(name))?;
            set(app, object, "default_variant", json!(look))?;
            made = Some(OwnHealth { tag: object, hlmt: model, made: true });
            Ok(())
        })?;
        made.ok_or_else(|| "nothing was made".into())
    }

    /// Put the thing that has look `index` with a health of its own where
    /// the open level has `setup`'s in that look, as one undo step. Answers
    /// how many.
    pub fn wear_own_health(&mut self, setup: &Setup, index: usize) -> Result<usize, String> {
        let has = self.own_health_of(setup, index).ok_or("The look has no health of its own yet")?;
        let placed = self.placed_in_look(setup, index);
        let name = setup.variants[index].name.clone();
        if placed.is_empty() {
            return Err(format!("Nothing on the level wears {name}"));
        }
        let slot = self.palette_slot(has.tag).ok_or("no level places this")?;
        if let Some(why) = self.session.palette_slot_refusal(&slot) {
            return Err(why.to_owned());
        }
        let mut ops: Vec<Op> = slot.op().into_iter().collect();
        for (block, index) in &placed {
            let field = layout::block(*block).role(Role::PaletteIndex).filter(|_| *block == slot.kind).ok_or("no level places this")?;
            ops.push(Op::Set(SetField { block: *block, index: *index, field: field.name, value: Value::Int(slot.index.into()) }));
        }
        let command = Command { label: format!("{name} on the level has its own health"), ops, merge: None };
        self.session.apply(command).map_err(|e| e.to_string())?;
        Ok(placed.len())
    }

    /// A copy of `like` with every edit it has, saved or not, named after it
    /// and `end`. Its package makes it from the tag as the packages before
    /// have it, and what is of this package or not saved yet is its own
    /// edits.
    pub(super) fn copy_as_it_stands(&mut self, like: TagId, end: &str) -> Result<TagId, String> {
        let from = self.tags.tag(like).ok_or("no such tag")?;
        let path = free_path(&self.tags, from.group, &from.name, end);
        self.copy_tag_to(like, &path)
    }

    /// The same at `path`, which no tag of its class has. A path in no
    /// package's folder goes in that of the package a save goes to.
    pub(crate) fn copy_tag_to(&mut self, like: TagId, path: &str) -> Result<TagId, String> {
        if split_made(path).is_none() {
            let own = self.own_path(None, path)?;
            return self.copy_tag_to(like, &own);
        }
        let map = self.map_of(TagsOf::Open).ok_or("open a map first")?;
        let name = edit_lines::tag_ref(&self.tags, like).ok_or("the map gives the tag no path, so it can't be copied")?;
        let group = self.tags.tag(like).ok_or("no such tag")?.group;
        let draft = edit_lines::of_one(&self.tags, like);
        if let Some(why) = draft.skipped.first() {
            return Err(format!("the copy would lack an edit: {why}"));
        }
        let stack = self.stack_packages();
        let target = self.patch_package(None);
        let place = |pkg: &str| stack.iter().position(|p| p == pkg);
        // One that is in no stack yet goes over all of them.
        let before = |pkg: &str| place(&target).is_none_or(|t| place(pkg) < Some(t));
        let (mut under, mut own) = (Vec::new(), Vec::new());
        for (pkg, p) in self.patches_on(&map) {
            if p.tag.eq_ignore_ascii_case(&name) && !(p.block.is_empty() && p.set.is_empty()) {
                let list = if before(&pkg) { &mut under } else { &mut own };
                list.push(TagEdit { tag: p.tag, was: None, block: p.block, set: p.set });
            }
        }
        own.extend(draft.edits);

        let id = self.session.expect_tag(group, path).unwrap_or_else(|_| self.tags.copy_id());
        self.tags.copy_tag(like, id, path, false)?;
        let copy = edit_lines::tag_ref(&self.tags, id).ok_or("the copy has no name")?;
        let lay = |app: &mut Self, edits: Vec<TagEdit>| {
            let mut failed = edits.into_iter().flat_map(|e| apply_edit(&mut app.tags, &TagEdit { tag: copy.clone(), ..e }));
            failed.next().map_or(Ok(()), |why| Err(format!("the copy would lack an edit: {why}")))
        };
        if !under.is_empty() {
            lay(self, under)?;
            self.tags.copy_base(id);
        }
        lay(self, own)?;
        Ok(id)
    }
}

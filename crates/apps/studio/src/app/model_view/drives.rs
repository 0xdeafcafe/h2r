//! What a vehicle drives like (docs/apps/studio/design/model.md, "States"):
//! its speeds, turning, gears and grip are those of one of the level's
//! vehicles, or changed since. [`App::drive_like`] takes them from another,
//! and leaves its model, its seats, its size and its look.
use map::TagId;
use tags::registry::{Field, Kind};
use workspace::sandbox_source::{DRIVE_SPAN, GROUND_SPAN};

use crate::app::tag_doc::{BlockOp, TagDoc, TagWrite};
use crate::app::tag_structure::Entry;
use crate::app::App;

/// The fields of a vehicle that say how it drives, in the layout's order.
fn fields(doc: &TagDoc, tag: TagId) -> Vec<Field> {
    let Some(layout) = doc.layout(tag) else { return Vec::new() };
    let drives = |f: &&Field| DRIVE_SPAN.contains(&f.name.as_str()) || GROUND_SPAN.contains(&f.name.as_str());
    layout.fields.iter().filter(drives).cloned().collect()
}

/// The value of `f`, or the entries of a list.
fn held(doc: &TagDoc, tag: TagId, f: &Field) -> Result<Vec<Entry>, String> {
    let gone = || format!("{} is outside the vehicle", f.name);
    let at = doc.tag(tag).ok_or("no such tag")?.address + f.offset;
    let Kind::Block(child) = &f.kind else {
        return Ok(vec![doc.read(tag, at, f.kind.width()).ok_or_else(gone)?.into()]);
    };
    let (n, first) = doc.block(tag, at, child).ok_or_else(gone)?;
    (0..n).map(|i| Entry::read(doc, tag, first + i * child.size, child)).collect()
}

fn same(doc: &TagDoc, a: TagId, b: TagId, fields: &[Field]) -> bool {
    fields.iter().all(|f| matches!((held(doc, a, f), held(doc, b, f)), (Ok(a), Ok(b)) if a == b))
}

fn is_vehicle(doc: &TagDoc, tag: TagId) -> bool {
    doc.tag(tag).is_some_and(|t| t.group.0 == *b"vehi")
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The vehicle `tag` drives like: what it is a copy of, or else another
    /// of the level's own with the same numbers. None once they differ from
    /// all of them.
    pub(crate) fn drives_like(&self, tag: TagId) -> Option<TagId> {
        let doc = self.shown_tags();
        if !is_vehicle(doc, tag) {
            return None;
        }
        let fields = fields(doc, tag);
        if fields.is_empty() {
            return None;
        }
        let from = doc.copied(tag).map(|c| c.like).filter(|id| *id != tag && is_vehicle(doc, *id));
        let own = doc.tags().iter().filter(|t| t.group.0 == *b"vehi" && t.id != tag && doc.copied(t.id).is_none()).map(|t| t.id);
        from.into_iter().chain(own).find(|id| same(doc, tag, *id, &fields))
    }

    /// Have the vehicle `tag` drive like `from`. One step of Undo.
    pub(crate) fn drive_like(&mut self, tag: TagId, from: TagId) -> Result<(), String> {
        if let Some(why) = self.model_locked() {
            return Err(why);
        }
        let doc = &self.tags;
        if !is_vehicle(doc, tag) || !is_vehicle(doc, from) {
            return Err("Only a vehicle drives like another vehicle".into());
        }
        if tag == from {
            return Err("It is that vehicle".into());
        }
        let fields = fields(doc, tag);
        let taken = fields.iter().map(|f| held(doc, from, f)).collect::<Result<Vec<_>, _>>()?;
        let at = doc.tag(tag).ok_or("no such tag")?.address;
        let theirs = doc.tag(from).map(|t| t.name.rsplit('\\').next().unwrap_or(&t.name).to_owned()).unwrap_or_default();
        self.tag_step(format!("drives like {theirs}"), |app| {
            for (f, entries) in fields.iter().zip(&taken) {
                put(&mut app.tags, tag, at + f.offset, f, entries)?;
            }
            Ok(())
        })
    }
}

/// Lays `entries` in the field at `at`.
fn put(doc: &mut TagDoc, tag: TagId, at: u32, f: &Field, entries: &[Entry]) -> Result<(), String> {
    let Kind::Block(child) = &f.kind else {
        let bytes = entries.first().map(|e| e.bytes.clone()).unwrap_or_default();
        return doc.write(TagWrite { tag, address: at, bytes, label: f.name.clone(), merge: None });
    };
    if doc.pair(tag, at).is_some_and(|(n, _)| n > 0) {
        doc.block_op(tag, at, child, &BlockOp::Clear)?;
    }
    for _ in entries {
        doc.block_op(tag, at, child, &BlockOp::Add)?;
    }
    if entries.is_empty() {
        return Ok(());
    }
    let (_, first) = doc.block(tag, at, child).ok_or_else(|| format!("{} moved", f.name))?;
    for (i, e) in entries.iter().enumerate() {
        e.write(doc, tag, first + i as u32 * child.size, child)?;
    }
    Ok(())
}

/// Whether the list at `path` has the same entries in both tags.
pub(super) fn same_list(doc: &TagDoc, a: TagId, b: TagId, path: &str) -> bool {
    let of = |tag| {
        let (at, _, f) = crate::app::tag_api::resolve(doc, tag, path).ok()?;
        let Kind::Block(child) = &f.kind else { return None };
        let (n, first) = doc.block(tag, at + f.offset, child)?;
        (0..n).map(|i| Entry::read(doc, tag, first + i * child.size, child).ok()).collect::<Option<Vec<_>>>()
    };
    matches!((of(a), of(b)), (Some(a), Some(b)) if a == b)
}

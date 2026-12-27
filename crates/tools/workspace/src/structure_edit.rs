//! An `edits` entry for a level's structure (`sbsp`) that stays where it is
//! in the map's file (docs/tools/workspace/tag-workspace.md, "A structure's
//! references"). The builder cannot lay such a tag out anew, so its lists
//! keep their length and its numbers stay. What can change is which tag an
//! entry of one of its own lists names: a wall's shader, the sound of a
//! place. The eight bytes of that reference are written over.
use map::TagId;
use tags::defs::{FieldDef, Kind as Fk, StructDef, fourcc_text};
use tags::repo::TagKey;

use crate::build::Cx;
use crate::edit::{SetLine, TagEdit, def_of, field_of, parse_group_ref};
use crate::edits::key_text;
use crate::structures::{Structure, structures};

/// What a line of an entry may say.
const ONLY: &str = "a level's structure stays as it is in the map: only which tag an entry of its lists names can change";

/// Lay the lines of `e` in the structure `id`, which the map keeps in its
/// file.
pub(crate) fn apply(cx: &mut Cx<'_>, id: TagId, key: &TagKey, e: &TagEdit) -> Result<(), String> {
    if e.was.is_some() {
        return Err(cx.refuse(format!("tag {key}: `was` cannot be checked for a structure: say each line's `from`")));
    }
    if let Some(b) = e.block.first() {
        return Err(format!("tag {key}: block {:?}: {ONLY}", b.path));
    }
    if e.set.is_empty() {
        return Ok(());
    }
    let def = def_of(key.group)?;
    let scenario = cx.read_owned_block(cx.set.scenario)?;
    let mut level = structures(cx, &scenario)?
        .into_iter()
        .find(|s| s.id == id)
        .ok_or_else(|| format!("the level does not use the structure {key}"))?;
    for line in &e.set {
        put(cx, &mut level, def, key, line)?;
        cx.note_set(key, &line.path);
    }
    cx.note_changed(key);
    Ok(())
}

/// Where a line's reference is: the list's field of the root, the entry and
/// the entry's field.
struct Place<'d> {
    list: &'d FieldDef,
    stride: usize,
    entry: usize,
    field: &'d FieldDef,
}

/// The place `path` names (`materials[12].shader`).
fn place<'d>(def: &'d StructDef, path: &str) -> Result<Place<'d>, String> {
    let field = field_of(def, path)?;
    let (list, rest) = path.split_once('[').ok_or(ONLY)?;
    let (entry, last) = rest.split_once("].").ok_or(ONLY)?;
    let list = def.field(list).ok_or(ONLY)?;
    let (Fk::Block(element), Fk::TagRef { .. }) = (&list.kind, &field.kind) else {
        return Err(ONLY.into());
    };
    if last.contains(['.', '[']) {
        return Err(ONLY.into());
    }
    let entry = entry.parse().map_err(|_| format!("{entry:?} is not an entry's number"))?;
    Ok(Place { list, stride: element.size as usize, entry, field })
}

fn put(cx: &mut Cx<'_>, level: &mut Structure, def: &StructDef, key: &TagKey, line: &SetLine) -> Result<(), String> {
    let at = |why: String| format!("tag {key}: set {:?}: {why}", line.path);
    let p = place(def, &line.path).map_err(at)?;
    let Fk::TagRef { groups } = &p.field.kind else { return Err(at(ONLY.into())) };
    let offset = p.field.offset as usize;
    let now = {
        let view = level.view();
        let root = view.at(0, def.size as usize).map_err(|e| at(e.to_string()))?;
        let rows = view.block(root, p.list.offset as usize, p.stride).map_err(|e| at(e.to_string()))?;
        let row = rows.get(p.entry).ok_or_else(|| at(format!("{} has {} entries", p.list.name, rows.len())))?;
        TagId(u32::from_le_bytes(row[offset + 4..offset + 8].try_into().expect("four bytes")))
    };
    if let Some(from) = &line.from {
        let now = named(cx, now);
        if from.as_str().map(str::to_ascii_lowercase) != now.as_deref().map(str::to_ascii_lowercase) {
            let now = now.as_deref().unwrap_or("nothing");
            return Err(cx.refuse(at(format!("`from` is not what it names, which is {now}"))));
        }
    }
    let to = line.value.as_str().ok_or_else(|| at("a tag, as <group>:<path>".into()))?;
    let (group, path) = parse_group_ref(to).map_err(at)?;
    if !groups.is_empty() && !groups.contains(&group) {
        return Err(at(format!("it does not take a {} tag", fourcc_text(group))));
    }
    let to_key = Cx::key(group, &path);
    let id = cx.find(&to_key).ok_or_else(|| at(format!("the map has no tag {to_key}")))?;
    let mut bytes = [0; 8];
    bytes[..4].copy_from_slice(&group.as_u32().to_le_bytes());
    bytes[4..].copy_from_slice(&id.0.to_le_bytes());
    level.patch(cx, p.list.offset as usize, p.entry * p.stride + offset, &bytes).map_err(at)
}

/// Tag `id` as a line names it.
fn named(cx: &Cx<'_>, id: TagId) -> Option<String> {
    let group = cx.set.tag(id)?.group;
    let path = cx.set.slots.get(id.index())?.name.clone()?;
    Some(key_text(&Cx::key(group, &path)))
}

#[cfg(test)]
#[path = "structure_edit_tests.rs"]
mod tests;

//! The `level` item (docs/tools/scenario-edit/level-document.md): a level
//! document ([`content::level_doc`]) written into its map's scenario.
//!
//! The document says what the author changed of the map's own rows, so the
//! build reads the scenario's block tree as a [`Level`], applies the
//! document and writes back the lists that differ. A field of a row the
//! document does not name (another tag reference, an inner list) stays the
//! map's own. A map takes one level document: two would each count their
//! rows from the map as shipped.
use std::collections::BTreeMap;

use content::level_doc::{Element, Level, LevelDoc, RowId, Rows, SUFFIX, Shape, shapes};
use map::TagId;
use map::build::{Block, Fixup, FixupKind, TagSet};
use map::scenario_layout::{FieldType, OBJECT_NAMES};

use crate::build::{Cx, Failure};
use crate::builders::Job;
use crate::edits::{key_text, parse_key};
use crate::structures::structures;
use tags::decal_rows::{self, Row, StructureDecals};
use tags::repo::TagKey;

/// Bytes of one object name.
const NAME: usize = 0x24;

fn read(job: &Job<'_>) -> Result<LevelDoc, Failure> {
    if job.item.tag.is_some() {
        return Err("a level item adds no tag: drop `tag`".into());
    }
    if let Some(source) = job.item.source.as_deref()
        && !source.ends_with(SUFFIX)
    {
        return Err(Failure::from(format!(
            "a level item's source is a `*{SUFFIX}` document, not {source:?}"
        )));
    }
    let text = std::str::from_utf8(job.source).map_err(|e| format!("not text: {e}"))?;
    let doc = LevelDoc::parse(text)?;
    parse_key(&doc.scenario)?;
    if !job.item.maps.takes(&doc.map) {
        return Err(Failure::from(format!(
            "the level is {}, which the item's maps do not take",
            doc.map
        )));
    }
    Ok(doc)
}

/// Whether the document reads, with no map to build it on.
pub fn check(job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}

/// Write the document's level into the map's scenario.
pub fn apply(cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    let doc = read(job)?;
    let key = parse_key(&doc.scenario)?;
    let Some(id) = cx.find(&key) else {
        return Err(cx
            .refuse(format!(
                "the level is for {key}, which the map does not have"
            ))
            .into());
    };
    if let Some(by) = cx.state.levels.get(&key).cloned() {
        return Err(cx
            .refuse(format!(
                "package {by:?} already has a level document for {key}: a map takes one"
            ))
            .into());
    }
    cx.touch(id)?;
    let mut block = cx.read_owned_block(id)?;
    cx.keep_base(id, &block);
    let base = cx.base_block(id)?;
    if let Err(why) = level_of(cx.set, &base).and_then(|shipped| doc.check_source(&shipped)) {
        return Err(cx.refuse(why).into());
    }
    let was = level_of(cx.set, &block)?;
    let now = match doc.apply(&was) {
        Ok(now) => now,
        Err(why) => return Err(cx.refuse(why).into()),
    };
    let before = decals(&block)?;
    if let Err(why) = write(&mut block, &was, &now, &|tag| {
        parse_key(tag).ok().and_then(|k| cx.find(&k))
    }) {
        return Err(cx.refuse(why).into());
    }
    match lay_decals(cx, &block, &before) {
        Ok(0) => {}
        Ok(outside) => cx.note_skipped(format!(
            "package {:?}: {outside} of the new decals lie in no part of {} and are not seen",
            cx.package, doc.map
        )),
        Err(why) => return Err(cx.refuse(why).into()),
    }
    cx.write_block(id, &key, block)?;
    let package = cx.package.to_owned();
    cx.state.levels.insert(key, package);
    Ok(())
}

// ------------------------------------------------------------- decals

/// The scenario's decal rows.
fn decals(scenario: &Block) -> Result<Vec<Row>, String> {
    let rows = elements(scenario, decal_rows::SCENARIO_FIELD as u32, 0x10)?;
    Ok(rows
        .iter()
        .filter_map(|(bytes, _)| Row::try_from(bytes.as_slice()).ok())
        .collect())
}

/// Change the decals each structure lists as the scenario's have changed
/// since `before`: the game makes a level's decals from the structures'
/// lists. How many of the new ones are in no structure.
fn lay_decals(cx: &mut Cx<'_>, scenario: &Block, before: &[Row]) -> Result<usize, String> {
    let (gone, new) = decal_rows::changed(before, &decals(scenario)?);
    if gone.is_empty() && new.is_empty() {
        return Ok(0);
    }
    let said = |e: tags::Error| format!("a structure of the level does not take its decals: {e}");
    let mut laid = vec![false; new.len()];
    for mut structure in structures(cx, scenario)? {
        let view = structure.view();
        let mut decals = StructureDecals::read(&view).map_err(said)?;
        if !decals.change(&gone, &new, &mut laid) {
            continue;
        }
        let runs = decals.moved_runs(&view).map_err(said)?;
        for (at, run) in runs {
            structure.patch(cx, decal_rows::CLUSTERS_FIELD, at, &run)?;
        }
        let rows = decals.rows();
        let array = Block::new(rows.concat());
        structure.put_array(cx, decal_rows::FIELD, rows.len() as u32, array)?;
    }
    Ok(laid.iter().filter(|l| !**l).count())
}

// ------------------------------------------------------- tree to level

/// The array the root's block at `at` points to, with its element count.
/// An empty block has none.
fn array(root: &Block, at: u32) -> Result<Option<(usize, &Block)>, String> {
    match root.fixups.iter().find(|f| f.offset == at).map(|f| &f.kind) {
        Some(FixupKind::Block { count, child }) => Ok(Some((*count as usize, child))),
        Some(_) => Err(format!(
            "the scenario's block at {at:#x} is no array of its own"
        )),
        None => {
            let count = root
                .bytes
                .get(at as usize..at as usize + 4)
                .ok_or_else(|| format!("the scenario ends before {at:#x}"))?;
            if count.iter().any(|b| *b != 0) {
                return Err(format!(
                    "the scenario's block at {at:#x} has rows nobody read"
                ));
            }
            Ok(None)
        }
    }
}

/// An element's bytes and the fixups in them.
type Raw = (Vec<u8>, Vec<Fixup>);

/// The array at `at` in elements of `stride` bytes, and each element's
/// fixups by their offset in it.
pub(crate) fn elements(root: &Block, at: u32, stride: u32) -> Result<Vec<Raw>, String> {
    let Some((count, child)) = array(root, at)? else {
        return Ok(Vec::new());
    };
    let stride = stride as usize;
    if child.bytes.len() < count * stride {
        return Err(format!("the scenario's block at {at:#x} is cut short"));
    }
    let mut out: Vec<Raw> = child.bytes[..count * stride]
        .chunks_exact(stride)
        .map(|b| (b.to_vec(), Vec::new()))
        .collect();
    for f in &child.fixups {
        if let Some((_, fixups)) = out.get_mut(f.offset as usize / stride) {
            fixups.push(Fixup {
                offset: f.offset % stride as u32,
                kind: f.kind.clone(),
            });
        }
    }
    Ok(out)
}

/// `id` as a document names it.
fn tag_text(set: &TagSet, id: TagId) -> Result<String, String> {
    let tag = set
        .tag(id)
        .ok_or("the scenario names a tag the map does not have")?;
    let name = set.slots[id.index()]
        .name
        .as_deref()
        .ok_or("the scenario names a tag with no name")?;
    Ok(key_text(&TagKey::new(tag.group, name)))
}

fn is_ref(shape: &Shape, at: u32) -> bool {
    shape
        .fields
        .iter()
        .any(|f| f.offset == at && f.ty == FieldType::TagRef)
}

/// Whether a [`Level`] says the field at `at`, so the write makes its
/// fixup anew.
fn said(shape: &Shape, f: &Fixup) -> bool {
    match f.kind {
        FixupKind::TagRef(_) => is_ref(shape, f.offset),
        FixupKind::StringId(_) => shape.texts.iter().any(|(at, _)| *at == f.offset),
        FixupKind::Block { .. } => shape.lists.contains(&f.offset),
        _ => false,
    }
}

fn element(
    set: &TagSet,
    shape: &Shape,
    row: u32,
    mut bytes: Vec<u8>,
    fixups: &[Fixup],
) -> Result<Element, String> {
    let mut out = Element::default();
    for f in fixups.iter().filter(|f| said(shape, f)) {
        let at = f.offset as usize;
        let span = bytes
            .get_mut(at..at + f.kind.width() as usize)
            .ok_or_else(|| format!("{} {row} is cut short", shape.name))?;
        span.fill(0);
        match &f.kind {
            FixupKind::TagRef(TagId::NULL) => span.fill(0xff),
            FixupKind::TagRef(id) => {
                out.refs.insert(f.offset, tag_text(set, *id)?);
            }
            FixupKind::StringId(text) if !text.is_empty() => {
                out.texts.insert(f.offset, text.clone());
            }
            FixupKind::Block { count, .. } if *count > 0 => {
                out.lists.insert(f.offset, row);
            }
            _ => {}
        }
    }
    out.bytes = bytes;
    Ok(out)
}

/// The placements of the scenario tree `root`, every row under its own
/// place.
fn level_of(set: &TagSet, root: &Block) -> Result<Level, String> {
    let mut out = Level {
        names: elements(root, OBJECT_NAMES, NAME as u32)?
            .into_iter()
            .map(|(bytes, _)| bytes)
            .collect(),
        blocks: Vec::with_capacity(shapes().len()),
    };
    for shape in shapes() {
        let rows = elements(root, shape.root, shape.stride)?
            .into_iter()
            .enumerate()
            .map(|(i, (bytes, fixups))| element(set, shape, i as u32, bytes, &fixups))
            .collect::<Result<Vec<_>, _>>()?;
        let mut palette = Vec::new();
        if let Some((at, stride)) = shape.palette {
            if let Some((count, list)) = array(root, at)? {
                for i in 0..count as u32 {
                    let id = list.tag_at(i * stride).filter(|id| set.tag(*id).is_some());
                    palette.push(id.map(|id| tag_text(set, id)).transpose()?);
                }
            }
        }
        out.blocks.push(Rows::shipped(rows, palette));
    }
    Ok(out)
}

// ------------------------------------------------------- level to tree

/// Put `bytes` and `fixups` in place of the array at `at`.
pub(crate) fn put_array(root: &mut Block, at: u32, count: usize, bytes: Vec<u8>, fixups: Vec<Fixup>) {
    let place = root.fixups.iter().position(|f| f.offset == at);
    if count == 0 {
        if let Some(i) = place {
            root.fixups.remove(i);
        }
        root.bytes[at as usize..at as usize + 8].fill(0);
        return;
    }
    // The old array's alignment stays: its share does not, for it is this
    // tag's own from here.
    let mut child = match place.map(|i| &root.fixups[i].kind) {
        Some(FixupKind::Block { child, .. }) => Block {
            bytes: Vec::new(),
            fixups: Vec::new(),
            share: None,
            ..child.clone()
        },
        _ => Block::new(Vec::new()),
    };
    child.bytes = bytes;
    child.fixups = fixups;
    let kind = FixupKind::Block {
        count: count as u32,
        child,
    };
    match place {
        Some(i) => root.fixups[i].kind = kind,
        None => {
            root.fixup(at, kind);
        }
    }
}

/// Make `root`'s placements `now`; `was` is what they are.
fn write(
    root: &mut Block,
    was: &Level,
    now: &Level,
    find: &dyn Fn(&str) -> Option<TagId>,
) -> Result<(), String> {
    let tag = |text: &str| {
        find(text).ok_or_else(|| format!("the level places {text}, which the map does not have"))
    };
    if was.names != now.names {
        put_array(
            root,
            OBJECT_NAMES,
            now.names.len(),
            now.names.concat(),
            Vec::new(),
        );
    }
    for ((shape, was), now) in shapes().iter().zip(&was.blocks).zip(&now.blocks) {
        if let Some((at, stride)) = shape.palette
            && now.palette.len() > was.palette.len()
        {
            let mut bytes = Vec::new();
            let mut fixups = Vec::new();
            let mut push = |b: Vec<u8>, own: Vec<Fixup>| {
                let from = bytes.len() as u32;
                bytes.extend(b);
                fixups.extend(own.into_iter().map(|f| Fixup {
                    offset: from + f.offset,
                    kind: f.kind,
                }));
            };
            for (b, own) in elements(root, at, stride)? {
                push(b, own);
            }
            for text in &now.palette[was.palette.len()..] {
                let text = text.as_deref().ok_or("a new palette entry names no tag")?;
                push(
                    vec![0; stride as usize],
                    vec![Fixup {
                        offset: 0,
                        kind: FixupKind::TagRef(tag(text)?),
                    }],
                );
            }
            put_array(root, at, now.palette.len(), bytes, fixups);
        }
        if was.ids == now.ids && was.elements == now.elements {
            continue;
        }
        let source = elements(root, shape.root, shape.stride)?;
        let mut bytes = Vec::with_capacity(now.elements.len() * shape.stride as usize);
        let mut fixups = Vec::new();
        for (id, e) in now.ids.iter().zip(&now.elements) {
            let mut own: BTreeMap<u32, FixupKind> = BTreeMap::new();
            if let RowId::Source(n) = id {
                let (_, kept) = &source[*n as usize];
                own.extend(
                    kept.iter()
                        .filter(|f| !said(shape, f))
                        .map(|f| (f.offset, f.kind.clone())),
                );
            }
            for (at, text) in &e.refs {
                own.insert(*at, FixupKind::TagRef(tag(text)?));
            }
            for (at, text) in &e.texts {
                own.insert(*at, FixupKind::StringId(text.clone()));
            }
            for (at, like) in &e.lists {
                let list = source[*like as usize]
                    .1
                    .iter()
                    .find(|f| f.offset == *at)
                    .ok_or_else(|| format!("{} {like} has no list at {at:#x}", shape.name))?;
                own.insert(*at, list.kind.clone());
            }
            let from = bytes.len() as u32;
            fixups.extend(own.into_iter().map(|(at, kind)| Fixup {
                offset: from + at,
                kind,
            }));
            bytes.extend_from_slice(&e.bytes);
        }
        put_array(root, shape.root, now.elements.len(), bytes, fixups);
    }
    Ok(())
}

#[cfg(test)]
#[path = "level_item_tests.rs"]
mod tests;

//! The `level` item (docs/tools/scenario-edit/level-document.md): a level
//! document ([`content::level_doc`]) written into its map's scenario.
//!
//! The document says what the author changed of the map's own rows, so the
//! build reads the scenario's block tree as a [`Level`], applies the
//! document and writes back the lists that differ. A field of a row the
//! document does not name (another tag reference, an inner list) stays the
//! map's own. The scripts it changes are compiled into the map's
//! ([`crate::level_scripts`]), its camera points are the map's own, moved,
//! and its recordings the map's own, changed ([`crate::level_recordings`]).
//! A map takes one level document: two would each count their rows from the
//! map as shipped.
use std::collections::BTreeMap;

use content::level_doc::cameras::{CamerasDoc, PLACE, POINTS};
use content::level_doc::encounters::{CHARACTERS, Encounters, List, Palettes, Row as Entry, lists};
use content::level_doc::{Element, Level, LevelDoc, RowId, Rows, SUFFIX, ScriptsDoc, Shape, shapes};
use content::script_names::ScriptNames;
use forge_doc::game_markers::Area;
use map::TagId;
use map::build::{Block, Fixup, FixupKind, TagSet};
use map::scenario_layout::{BlockKind, FieldType, OBJECT_NAMES};

use crate::build::{Cx, Failure};
use crate::builders::Job;
use crate::cinematic::install::{Scripts, group_of};
use crate::edits::{key_text, parse_key};
use crate::level_recordings;
use crate::level_scripts;
use forge_doc::tail::{LISTS, Laid};
use crate::structures::structures;
use tags::decal_rows::{self, Row, StructureDecals};
use tags::repo::TagKey;

/// Bytes of one object name.
const NAME: usize = 0x24;

/// The document's camera points are the cutscenes' own.
const _: () = {
    use hs::cinematic::level::{CAMERA_POINTS, POINT_POSITION};
    assert!(CAMERA_POINTS.0 == POINTS.0 as usize && CAMERA_POINTS.1 == POINTS.1 as usize);
    assert!(POINT_POSITION == PLACE);
};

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
    let areas = match areas_of(&doc, &now) {
        Ok(areas) => areas,
        Err(why) => return Err(cx.refuse(why).into()),
    };
    // A label marks a flag for the AI ground, which is built from its own
    // file ([`crate::GroundFile`]): the map has no place for it.
    for l in &doc.labels {
        if let Err(why) = LevelDoc::flag_at(&now, &l.flag) {
            return Err(cx.refuse(why).into());
        }
    }
    let before = decals(&block)?;
    let find = |tag: &str| parse_key(tag).ok().and_then(|k| cx.find(&k));
    let written = write(&mut block, &was, &now, &find).and_then(|()| match &doc.encounters {
        Some(said) => {
            said.check_source(&encounters_of(cx.set, &base)?)?;
            let was = encounters_of(cx.set, &block)?;
            let palettes = Palettes {
                characters: &[],
                weapons: now.palette(BlockKind::Weapons),
                vehicles: now.palette(BlockKind::Vehicles),
            };
            write_encounters(&mut block, &was, &said.apply(&was, palettes)?, &find)
        }
        None => Ok(()),
    });
    // Before the scripts, which name them.
    let written = written.and_then(|()| match &doc.recordings {
        Some(recordings) => level_recordings::write(&base, &mut block, recordings),
        None => Ok(()),
    });
    let written = written.and_then(|()| match &doc.scripts {
        Some(scripts) => write_scripts(cx, &mut block, &now, scripts),
        None => Ok(()),
    });
    let written = written.and_then(|()| match &doc.cameras {
        Some(cameras) => write_cameras(&base, &mut block, cameras),
        None => Ok(()),
    });
    if let Err(why) = written {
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
    if doc.of_the_disc() {
        crate::take::mark(cx.set);
    }
    cx.write_block(id, &key, block)?;
    cx.lay_tail(Laid { from: moved_rows(&now), areas });
    let package = cx.package.to_owned();
    cx.state.levels.insert(key, package);
    Ok(())
}

// -------------------------------------------------------------- areas

/// The areas `doc` changes, by flag of the level it makes. A flag has no
/// bytes for one: they follow the map in its file ([`forge_doc::tail`]).
fn areas_of(doc: &LevelDoc, now: &Level) -> Result<Vec<(usize, Option<Area>)>, String> {
    let area = |(flag, text): (usize, Option<&str>)| {
        let area = text.map(str::parse::<Area>).transpose();
        Ok((flag, area.map_err(|e| format!("the area of flag {flag}: {e}"))?))
    };
    doc.flag_areas(now)?.into_iter().map(area).collect()
}

/// Where each row of the lists the tail names rows of was in the map.
fn moved_rows(now: &Level) -> BTreeMap<BlockKind, Vec<Option<u32>>> {
    let was = |id: &RowId| match id {
        RowId::Source(at) => Some(*at),
        RowId::Added(_) => None,
    };
    let lists = shapes().iter().zip(&now.blocks);
    lists
        .filter_map(|(shape, rows)| Some((shape.kind.filter(|k| LISTS.contains(k))?, rows)))
        .map(|(kind, rows)| (kind, rows.ids.iter().map(was).collect()))
        .collect()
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
        let palette = match shape.palette {
            Some((at, stride)) => palette_of(set, root, at, stride)?,
            None => Vec::new(),
        };
        out.blocks.push(Rows::shipped(rows, palette));
    }
    Ok(out)
}

/// The tags of the palette at `at`; none for an entry that names no tag of
/// the map.
fn palette_of(set: &TagSet, root: &Block, at: u32, stride: u32) -> Result<Vec<Option<String>>, String> {
    let Some((count, list)) = array(root, at)? else {
        return Ok(Vec::new());
    };
    let tag = |i: u32| list.tag_at(i * stride).filter(|id| set.tag(*id).is_some());
    (0..count as u32).map(|i| tag(i).map(|id| tag_text(set, id)).transpose()).collect()
}

/// The rows of `list` in `at`, the scenario or the row the list is in.
fn entries(list: &List, at: &Block) -> Result<Vec<Entry>, String> {
    let shape = &list.shape;
    let mut out = Vec::new();
    for (i, (mut bytes, fixups)) in elements(at, shape.root, shape.stride)?.into_iter().enumerate() {
        let mut texts = BTreeMap::new();
        for f in &fixups {
            if let FixupKind::StringId(text) = &f.kind {
                bytes[f.offset as usize..][..4].fill(0);
                texts.insert(f.offset, text.clone());
            }
        }
        let text = |at: u32| texts.get(&at).filter(|t| !t.is_empty()).cloned();
        let element = list.element(&bytes, &text);
        let row = Block { fixups, ..Block::new(bytes) };
        let nested = list.nested.iter().map(|l| entries(l, &row)).collect::<Result<_, _>>()?;
        out.push(Entry { id: RowId::Source(i as u32), element, nested });
    }
    Ok(out)
}

/// The encounters of the scenario tree `root`.
fn encounters_of(set: &TagSet, root: &Block) -> Result<Encounters, String> {
    let (at, stride) = CHARACTERS;
    Ok(Encounters {
        characters: palette_of(set, root, at, stride)?,
        lists: lists().iter().map(|l| entries(l, root)).collect::<Result<_, _>>()?,
    })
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

/// The rows of an array to write, end to end.
#[derive(Default)]
struct Run {
    count: usize,
    bytes: Vec<u8>,
    fixups: Vec<Fixup>,
}

impl Run {
    fn push(&mut self, bytes: &[u8], own: impl IntoIterator<Item = Fixup>) {
        let from = self.bytes.len() as u32;
        self.count += 1;
        self.bytes.extend_from_slice(bytes);
        self.fixups.extend(own.into_iter().map(|f| Fixup {
            offset: from + f.offset,
            kind: f.kind,
        }));
    }

    fn put(self, root: &mut Block, at: u32) {
        put_array(root, at, self.count, self.bytes, self.fixups);
    }
}

/// List `more` after the tags of the palette at `at`.
fn more_palette(
    root: &mut Block,
    (at, stride): (u32, u32),
    more: &[Option<String>],
    tag: &dyn Fn(&str) -> Result<TagId, String>,
) -> Result<(), String> {
    if more.is_empty() {
        return Ok(());
    }
    let mut run = Run::default();
    for (bytes, own) in elements(root, at, stride)? {
        run.push(&bytes, own);
    }
    for text in more {
        let text = text.as_deref().ok_or("a new palette entry names no tag")?;
        let kind = FixupKind::TagRef(tag(text)?);
        run.push(&vec![0; stride as usize], [Fixup { offset: 0, kind }]);
    }
    run.put(root, at);
    Ok(())
}

/// Make the rows of `list` in `at` those of `now`; `was` is what they are.
/// What of a row the document does not say stays the map's.
fn put_entries(list: &List, at: &mut Block, was: &[Entry], now: &[Entry]) -> Result<(), String> {
    if was == now {
        return Ok(());
    }
    let shape = &list.shape;
    let source = elements(at, shape.root, shape.stride)?;
    let mut run = Run::default();
    for row in now {
        let own = match row.id {
            RowId::Source(n) => Some((&was[n as usize], &source[n as usize].1)),
            RowId::Added(_) => None,
        };
        let mut block = Block::new(list.bytes(&row.element)?);
        let said = |f: &Fixup| matches!(f.kind, FixupKind::StringId(_)) && list.strings().any(|at| at == f.offset);
        block.fixups.extend(own.iter().flat_map(|(_, f)| f.iter()).filter(|f| !said(f)).cloned());
        for text in list.strings().filter_map(|at| Some((at, row.element.texts.get(&at)?))) {
            block.string_id(text.0, text.1);
        }
        for (i, inner) in list.nested.iter().enumerate() {
            let was = own.map_or(&[][..], |(row, _)| &row.nested[i]);
            put_entries(inner, &mut block, was, &row.nested[i])?;
        }
        block.fixups.sort_by_key(|f| f.offset);
        run.push(&block.bytes, block.fixups);
    }
    run.put(at, shape.root);
    Ok(())
}

/// Make `root`'s encounters `now`; `was` is what they are.
fn write_encounters(
    root: &mut Block,
    was: &Encounters,
    now: &Encounters,
    find: &dyn Fn(&str) -> Option<TagId>,
) -> Result<(), String> {
    let tag = |text: &str| find(text).ok_or_else(|| format!("a squad is of {text}, which the map does not have"));
    more_palette(root, CHARACTERS, &now.characters[was.characters.len()..], &tag)?;
    for (list, (was, now)) in lists().iter().zip(was.lists.iter().zip(&now.lists)) {
        put_entries(list, root, was, now)?;
    }
    Ok(())
}

/// Compile the document's scripts into `root`, whose level is `now`. All of
/// them compile, or `root` stays as it is.
fn write_scripts(cx: &Cx<'_>, root: &mut Block, now: &Level, said: &ScriptsDoc) -> Result<(), String> {
    let encounters = encounters_of(cx.set, root)?;
    let recordings = level_recordings::names(root)?;
    let names = ScriptNames::of(now, &encounters, &recordings);
    let scripts = Scripts::read(root)?;
    let after = level_scripts::compile(&scripts.all, said, &|ty, token| names.value(ty, token))?;
    scripts.write(&after, &|t, path| cx.find(&Cx::key(group_of(t)?, path)), root)
}

/// The cutscene camera points of `root`.
fn cameras_of(root: &Block) -> Result<Vec<Vec<u8>>, String> {
    Ok(elements(root, POINTS.0, POINTS.1)?.into_iter().map(|(bytes, _)| bytes).collect())
}

/// Put the camera points of `root` where the document says; `base` is the
/// map as shipped.
fn write_cameras(base: &Block, root: &mut Block, said: &CamerasDoc) -> Result<(), String> {
    said.check_source(&cameras_of(base)?)?;
    let (rows, fixups): (Vec<_>, Vec<_>) = elements(root, POINTS.0, POINTS.1)?.into_iter().unzip();
    let now = said.apply(&rows)?;
    let placed = fixups.into_iter().enumerate().flat_map(|(i, own)| {
        own.into_iter().map(move |f| Fixup { offset: f.offset + i as u32 * POINTS.1, ..f })
    });
    put_array(root, POINTS.0, now.len(), now.concat(), placed.collect());
    Ok(())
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
        if let Some(palette) = shape.palette {
            let more = now.palette.get(was.palette.len()..).unwrap_or_default();
            more_palette(root, palette, more, &tag)?;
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

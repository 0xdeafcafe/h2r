//! The scenario's placements and encounters as a level document
//! (docs/tools/scenario-edit/level-document.md): what the author changed of
//! the map's own rows, and the level it makes again when the map opens.
//!
//! The document's types, and how it is read and written, are
//! [`content::level_doc`]'s. This module turns the scenario's rows into its
//! [`Level`] and back: tag references by path, string IDs by text, inner
//! lists by the row of the map whose list it is.
use std::collections::HashMap;

use content::level_doc::{self, AreaDoc, Element, LabelDoc, Level, LevelDoc, RowId, Rows, Shape};

use super::ground::{FlagLabel, LabelKind};
use super::*;

fn declined(why: impl Into<String>) -> Error {
    Error::Declined(why.into())
}

/// The ids of a volume list's rows. A volume has no identity of its own in
/// the editor: a row equal to one of the map's is that one, one in the
/// place of a map's row nothing else is stands for it, and any other is
/// added, numbered by its place.
fn volume_ids(now: &[Vec<u8>], original: &[Vec<u8>]) -> Vec<RowId> {
    let mut used = vec![false; original.len()];
    let mut out: Vec<Option<RowId>> = vec![None; now.len()];
    for (i, row) in now.iter().enumerate() {
        if original.get(i) == Some(row) {
            used[i] = true;
            out[i] = Some(RowId::Source(i as u32));
        }
    }
    for (i, row) in now.iter().enumerate() {
        if out[i].is_none()
            && let Some(j) = (0..original.len()).find(|&j| !used[j] && original[j] == *row)
        {
            used[j] = true;
            out[i] = Some(RowId::Source(j as u32));
        }
    }
    out.into_iter()
        .enumerate()
        .map(|(i, id)| match id {
            Some(id) => id,
            None if used.get(i) == Some(&false) => RowId::Source(i as u32),
            None => RowId::Added(i as u32),
        })
        .collect()
}

impl Scenario {
    pub(super) fn tag_text(&self, tag: TagRef) -> Option<String> {
        let name = self.tags.get(&tag.id)?.name.as_deref()?;
        Some(format!("{}:{name}", tags::defs::fourcc_text(tag.group)))
    }

    pub(super) fn string_text(&self, id: u32) -> Option<&str> {
        let own = || {
            self.strings
                .as_ref()?
                .get((id & 0x00ff_ffff) as usize)?
                .as_deref()
        };
        self.volume_names
            .get(&id)
            .map(String::as_str)
            .or_else(own)
            .filter(|t| !t.is_empty())
    }

    /// One row as the document has it. `original` is the map's own rows,
    /// which an added row's inner list is one of.
    fn level_element(
        &self,
        shape: &Shape,
        id: RowId,
        row: &[u8],
        original: &[Vec<u8>],
    ) -> Result<Element> {
        let mut out = Element {
            bytes: row.to_vec(),
            ..Element::default()
        };
        for f in shape.fields.iter().filter(|f| f.ty == FieldType::TagRef) {
            let at = f.offset as usize;
            let tag = TagRef::decode(&row[at..at + 8]);
            if tag.is_none() {
                continue;
            }
            match (self.tag_text(tag), id) {
                (Some(text), _) => {
                    out.bytes[at..at + 8].fill(0);
                    out.refs.insert(f.offset, text);
                }
                // The map's own bytes stay as they are.
                (None, RowId::Source(_)) => {}
                (None, RowId::Added(_)) => {
                    return Err(declined(format!(
                        "{} {id} names a tag that has no path",
                        shape.name
                    )));
                }
            }
        }
        for (offset, _) in shape.texts {
            let at = *offset as usize;
            if let Some(text) = self.string_text(u32_at(row, at)) {
                out.texts.insert(*offset, text.to_owned());
                out.bytes[at..at + 4].fill(0);
            }
        }
        for offset in shape.lists {
            let at = *offset as usize;
            if u32_at(row, at) == 0 {
                continue;
            }
            let has = |i: usize| {
                original
                    .get(i)
                    .is_some_and(|o| o[at..at + 8] == row[at..at + 8])
            };
            let own = match id {
                RowId::Source(n) if has(n as usize) => Some(n as usize),
                _ => (0..original.len()).find(|&i| has(i)),
            };
            let from = own.ok_or_else(|| {
                declined(format!(
                    "{} {id} has pathfinding references no row of the map has",
                    shape.name
                ))
            })?;
            out.lists.insert(*offset, from as u32);
            out.bytes[at..at + 8].fill(0);
        }
        Ok(out)
    }

    fn level_rows(
        &self,
        shape: &Shape,
        ids: Vec<RowId>,
        rows: &[Vec<u8>],
        original: &[Vec<u8>],
        palette: &[TagRef],
    ) -> Result<Rows> {
        let elements = ids
            .iter()
            .zip(rows)
            .map(|(id, row)| self.level_element(shape, *id, row, original))
            .collect::<Result<_>>()?;
        Ok(Rows {
            ids,
            elements,
            palette: palette.iter().map(|t| self.tag_text(*t)).collect(),
        })
    }

    /// The block or volume list a shape is: its rows, the map's own and
    /// the palette.
    fn level_list(&self, at: usize) -> (&[Vec<u8>], &[Vec<u8>], Option<&Block>) {
        match level_doc::shapes()[at].kind {
            Some(kind) => {
                let b = self.block(kind);
                (&b.entries, &b.original, Some(b))
            }
            // The volume lists follow the placement blocks, in the slots'
            // order.
            None => {
                let v = &self.volume_blocks[at - self.blocks.len()];
                (&v.entries, &v.original, None)
            }
        }
    }

    /// The level as the map has it.
    fn level_source(&self) -> Result<Level> {
        let mut out = Level {
            names: self.names.original.clone(),
            blocks: Vec::new(),
        };
        for (at, shape) in level_doc::shapes().iter().enumerate() {
            let (_, original, block) = self.level_list(at);
            let palette = block
                .map(|b| &b.palette[..b.palette_capacity()])
                .unwrap_or_default();
            let ids = (0..original.len() as u32).map(RowId::Source).collect();
            out.blocks
                .push(self.level_rows(shape, ids, original, original, palette)?);
        }
        Ok(out)
    }

    /// The placements, names and volumes as they are, for a comparison with
    /// another map's ([`Level::over`]). An added row has no number before
    /// [`Self::level_doc`] gave it one, so this is for a map just opened.
    pub fn level(&self) -> Result<Level> {
        if self.level_modified() {
            return Err(declined("the level has edits: save it first"));
        }
        self.level_source()
    }

    /// The level as it is.
    fn level_now(&self) -> Result<Level> {
        let mut out = Level {
            names: self.names.entries.clone(),
            blocks: Vec::new(),
        };
        for (at, shape) in level_doc::shapes().iter().enumerate() {
            let (rows, original, block) = self.level_list(at);
            let ids = match block {
                Some(b) => b
                    .ids
                    .iter()
                    .map(|id| match id {
                        PlacementId::Source(n) => RowId::Source(*n as u32),
                        PlacementId::Added(rev) => RowId::Added(self.level_ids[rev]),
                    })
                    .collect(),
                None => volume_ids(rows, original),
            };
            let palette = block.map(|b| self.listed_palette(b.def.kind)).unwrap_or_default();
            out.blocks
                .push(self.level_rows(shape, ids, rows, original, &palette)?);
        }
        Ok(out)
    }

    /// The scenario tag as a document names it, and as [`Self::load_level`]
    /// asks for it: the tag's own path, which a map's header may not say.
    pub fn level_tag(&self) -> Result<String> {
        self.tags
            .get(&self.tag)
            .and_then(|t| t.name.as_ref())
            .map(|name| format!("scnr:{name}"))
            .ok_or_else(|| declined("the map's scenario has no path"))
    }

    /// The level document of the scenario's placements, names, volumes,
    /// areas, labels, encounters, scripts, camera points and recordings for
    /// map `map`: none when they are the map's own. An added row keeps the
    /// number the first document gave it.
    pub fn level_doc(&mut self, map: &str) -> Result<Option<LevelDoc>> {
        for b in &self.blocks {
            for id in &b.ids {
                if let PlacementId::Added(rev) = id
                    && !self.level_ids.contains_key(rev)
                {
                    self.level_ids.insert(*rev, self.level_next);
                    self.level_next += 1;
                }
            }
        }
        let tag = self.level_tag()?;
        let (source, now) = (self.level_source()?, self.level_now()?);
        let placed = LevelDoc::of(map, &tag, &source, &now, self.level_next).map_err(declined)?;
        let mut doc = placed.unwrap_or_else(|| LevelDoc::blank(map, &tag, self.level_next));
        let flags = Self::flags_of(&now);
        doc.areas = self.areas_doc(flags);
        doc.labels = self.labels_doc(flags);
        doc.encounters = self.encounters_doc()?;
        doc.scripts = self.scripts_doc().cloned();
        // What it can't say stays in `edits_beyond_lines`.
        doc.cameras = self.cameras_doc().unwrap_or_default();
        doc.recordings = self.recordings_doc().cloned();
        Ok((!doc.is_empty()).then_some(doc))
    }

    /// The row ids of the flags of `level`.
    fn flags_of(level: &Level) -> &[RowId] {
        let mut lists = level_doc::shapes().iter().zip(&level.blocks);
        lists
            .find(|(s, _)| s.kind == Some(BlockKind::NetgameFlags))
            .map_or(&[][..], |(_, rows)| rows.ids.as_slice())
    }

    /// The flags whose area is not the one the map was opened with; their
    /// row ids are `flags`.
    fn areas_doc(&self, flags: &[RowId]) -> Vec<AreaDoc> {
        let block = self.block(BlockKind::NetgameFlags);
        let changed = flags.iter().enumerate().filter_map(|(i, flag)| {
            let id = block.placement_id(i)?;
            let (was, now) = (self.areas_opened.get(&id), self.areas.get(&id));
            (was != now).then(|| AreaDoc {
                flag: flag.to_string(),
                area: now.map_or_else(|| level_doc::NO_AREA.to_owned(), ToString::to_string),
            })
        });
        changed.collect()
    }

    /// What the flags mark for the AI ground.
    fn labels_doc(&self, flags: &[RowId]) -> Vec<LabelDoc> {
        let label = |(i, l): (usize, FlagLabel)| LabelDoc {
            flag: flags[i].to_string(),
            label: l.kind.text().to_owned(),
            phase: l.kind.has_phase().then_some(l.phase),
        };
        self.flag_labels().into_iter().map(label).collect()
    }

    /// Give each flag of `labels` its label, and no other one.
    fn take_labels(&mut self, labels: Vec<(usize, FlagLabel)>) -> Result<()> {
        self.labels.clear();
        for (index, label) in labels {
            self.set_label(index, Some(label))?;
        }
        Ok(())
    }

    /// Whether a flag's area is not the one the map was opened with.
    pub(super) fn areas_modified(&self) -> bool {
        self.area_record().unwrap_or_default() != self.areas_loaded
    }

    /// Give the flags the areas `areas` says.
    fn take_areas(&mut self, areas: Vec<(usize, Option<&str>)>) -> Result<()> {
        for (index, text) in areas {
            let area = text.map(str::parse::<game_markers::Area>).transpose();
            let area = area.map_err(|e| declined(format!("the area of flag {index}: {e}")))?;
            self.set_area(index, area)?;
        }
        Ok(())
    }

    /// Whether the scenario's placements, names or volumes differ from the
    /// map's own: what a level document holds besides the flags' areas and
    /// the encounters.
    pub fn level_modified(&self) -> bool {
        self.blocks
            .iter()
            .any(|b| b.entries != b.original || b.palette_modified())
            || self.names.entries != self.names.original
            || self.volume_blocks.iter().any(VolumeBlock::is_modified)
    }

    /// Make the placements, the areas and the encounters what `doc` says.
    /// For a scenario as its map has it: one with edits is refused, and a
    /// document that does not fit the map changes nothing.
    pub fn load_level(&mut self, doc: &LevelDoc) -> Result<()> {
        let marked = self.areas_modified() || !self.flag_labels().is_empty();
        let scripted = self.scripts_doc().is_some() || !self.script_patches.is_empty() || !self.script_grown.is_empty();
        let recorded = self.recordings_doc().is_some() || !self.recordings_said();
        let marked = marked || recorded || !self.cinematic_patches.is_empty();
        if self.level_modified() || marked || scripted || self.encounters.is_modified() {
            return Err(declined("the level has edits already"));
        }
        let tag = self.level_tag()?;
        if !doc.scenario.eq_ignore_ascii_case(&tag) {
            return Err(declined(format!(
                "the level document is for {}, and the map's scenario is {tag}",
                doc.scenario
            )));
        }
        let source = self.level_source()?;
        doc.check_source(&source).map_err(declined)?;
        let level = doc.apply(&source).map_err(declined)?;
        let areas = doc.flag_areas(&level).map_err(declined)?;
        let mut labels = Vec::new();
        for l in &doc.labels {
            let at = LevelDoc::flag_at(&level, &l.flag).map_err(declined)?;
            let kind = LabelKind::of(&l.label)
                .ok_or_else(|| declined(format!("{:?} is not a label of a flag", l.label)))?;
            let phase = l.phase.unwrap_or(0);
            labels.push((at, FlagLabel { kind, phase }));
        }
        let mut next = self.clone();
        let by_text = next.tags_by_text();
        let find = |text: &str| {
            by_text.get(text).copied().ok_or_else(|| {
                declined(format!(
                    "the level places {text}, which the map does not have"
                ))
            })
        };
        next.take_level(&source, level, &find)?;
        next.take_areas(areas)?;
        next.take_labels(labels)?;
        if let Some(encounters) = &doc.encounters {
            next.take_encounters(encounters, &find)?;
        }
        // The scripts' tables come with [`Self::set_script_changes`], from
        // whoever compiles them, and the recordings' bytes with
        // [`Self::set_recording_changes`].
        next.keep_scripts(doc.scripts.clone());
        next.keep_recordings(doc.recordings.clone());
        if let Some(cameras) = &doc.cameras {
            let patches = self.camera_patches(cameras).map_err(declined)?;
            next.set_cinematic_changes(patches)?;
        }
        next.level_next = next.level_next.max(doc.next);
        *self = next;
        Ok(())
    }

    /// The map's tags by the text a document names them with.
    fn tags_by_text(&self) -> HashMap<String, TagRef> {
        self.tags
            .iter()
            .map(|(id, info)| TagRef {
                group: info.group,
                id: *id,
            })
            .filter_map(|tag| Some((self.tag_text(tag)?, tag)))
            .collect()
    }

    fn take_level(
        &mut self,
        source: &Level,
        level: Level,
        find: &dyn Fn(&str) -> Result<TagRef>,
    ) -> Result<()> {
        self.names.entries = level.names;
        for (at, (shape, rows)) in level_doc::shapes().iter().zip(&level.blocks).enumerate() {
            let was = &source.blocks[at];
            if rows == was {
                continue;
            }
            let original = self.level_list(at).1.to_vec();
            let mut entries = Vec::with_capacity(rows.ids.len());
            for (id, e) in rows.ids.iter().zip(&rows.elements) {
                let own = match id {
                    RowId::Source(n) => Some((&was.elements[*n as usize], &original[*n as usize])),
                    RowId::Added(_) => None,
                };
                entries.push(self.level_bytes(shape, e, own, &original, find)?);
            }
            let Some(kind) = shape.kind else {
                self.volume_blocks[at - self.blocks.len()].entries = entries;
                continue;
            };
            let mut ids = Vec::with_capacity(rows.ids.len());
            for id in &rows.ids {
                ids.push(match id {
                    RowId::Source(n) => PlacementId::Source(*n as usize),
                    RowId::Added(n) => {
                        let rev = next_layout_rev();
                        self.level_ids.insert(rev, *n);
                        self.level_next = self.level_next.max(n + 1);
                        PlacementId::Added(rev)
                    }
                });
            }
            let listed = was.palette.len();
            let more = rows.palette[listed..]
                .iter()
                .map(|t| find(t.as_deref().unwrap_or_default()))
                .collect::<Result<Vec<_>>>()?;
            let b = self.block_mut(kind);
            if b.ids != ids {
                b.layout_rev = next_layout_rev();
                b.before_appends.clear();
            }
            b.ids = ids;
            b.entries = entries;
            b.palette.extend(more);
        }
        self.refresh_volumes();
        Ok(())
    }

    /// A row's bytes in this map. A field the document left as the map has
    /// it (`own`: the map's row, and its bytes) keeps the map's own bytes.
    fn level_bytes(
        &mut self,
        shape: &Shape,
        e: &Element,
        own: Option<(&Element, &Vec<u8>)>,
        original: &[Vec<u8>],
        find: &dyn Fn(&str) -> Result<TagRef>,
    ) -> Result<Vec<u8>> {
        let mut out = e.bytes.clone();
        for (offset, text) in &e.refs {
            let at = *offset as usize;
            let bytes = match own {
                Some((was, row)) if was.refs.get(offset) == Some(text) => row[at..at + 8].to_vec(),
                _ => find(text)?.encode().to_vec(),
            };
            out[at..at + 8].copy_from_slice(&bytes);
        }
        for (offset, text) in &e.texts {
            let at = *offset as usize;
            let id = match own {
                Some((was, row)) if was.texts.get(offset) == Some(text) => u32_at(row, at),
                // A volume's name can be new to the map; the save adds it.
                _ if shape.kind.is_none() => self.volume_string(text)?,
                _ => self.known_string(text)?,
            };
            out[at..at + 4].copy_from_slice(&id.to_le_bytes());
        }
        for (offset, from) in &e.lists {
            let at = *offset as usize;
            let row = original.get(*from as usize).ok_or_else(|| {
                declined(format!("the map has no {} {from} to be like", shape.name))
            })?;
            out[at..at + 8].copy_from_slice(&row[at..at + 8]);
        }
        Ok(out)
    }

    /// The string ID of `text`, which the map's table must have.
    pub(super) fn known_string(&self, text: &str) -> Result<u32> {
        let index = self
            .strings
            .as_ref()
            .and_then(|t| t.iter().position(|s| s.as_deref() == Some(text)))
            .ok_or_else(|| declined(format!("the map has no string {text:?}")))?;
        Ok(map::build::string_id(index, text)?)
    }
}

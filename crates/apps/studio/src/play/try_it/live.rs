//! A fresh map has its own datums and addresses. Resolve each path again
//! in the packed index, including references in both halves of a conditional
//! write. The baseline and the editor's undo history stay in document space.

use tags::registry::Kind as FieldKind;

use super::{App, Effect, Instant, On, Play, QUIET, Step, TagDoc, TagId, Value, Went, hot, json, range::Built, tag_api};
use crate::play::{raw_sync, tag_sync};

const JOURNAL: &str = "Live editing is unavailable until the game supplies its journal";
const LISTS: &str = "Restart the range to load the changed lists";

fn changed_lists(base: &tag_sync::TagBaseline, doc: &TagDoc) -> bool {
    // The block move planner also returns rows for lists it cannot move.
    // A simple field undo advances shape_rev but has no such rows.
    !tag_sync::block_moves(base, doc).1.is_empty()
}

impl Built {
    fn translated(&self, doc: &TagDoc, field: &FieldKind, bytes: &mut [u8]) -> Result<(), String> {
        let start = match field {
            FieldKind::TagRef { .. } => 4,
            FieldKind::Datum { .. } | FieldKind::StringId => 0,
            _ => return Ok(()),
        };
        let word = bytes.get_mut(start..start + 4).ok_or("Incomplete reference")?;
        let id = u32::from_le_bytes(word[..].try_into().unwrap());
        if id == u32::MAX {
            return Ok(());
        }
        let value = if matches!(field, FieldKind::StringId) {
            let text = doc.string(id).ok_or("Unknown string")?;
            self.tags.string_id(text).ok_or("The range lacks this string")?
        } else {
            self.id(doc, TagId(id))?.0
        };
        word.copy_from_slice(&value.to_le_bytes());
        Ok(())
    }

    fn wire(&self, doc: &TagDoc, write: &tag_sync::Write) -> Result<Value, String> {
        let tag = self.id(doc, write.tag)?;
        let (at, _, field) = tag_api::resolve(&self.tags, tag, &write.nav_path)?;
        let at = at.checked_add(field.offset).ok_or("Invalid field address")?;
        let width = field.kind.width();
        if width as usize != write.value.len() || self.tags.read_source(tag, at, width).is_none() {
            return Err(format!("{} is different in the range", write.path));
        }
        let mut moved = tag_sync::Write {
            tag, at, path: write.path.clone(), nav_path: write.nav_path.clone(),
            value: write.value.clone(), was: write.was.clone(), effect: write.effect,
        };
        self.translated(doc, &field.kind, &mut moved.value)?;
        self.translated(doc, &field.kind, &mut moved.was)?;
        Ok(moved.wire())
    }
}

impl Play {
    /// Coalesce drags behind the one outstanding reply. A changed block
    /// layout invalidates the element indices used for translation.
    pub(super) fn range_changes(&mut self, app: &App) {
        let Some(on) = self.trying.on.as_mut().filter(|on| on.live && !on.leaving) else { return };
        let Some(range) = &mut on.range else { return };
        if range.raw != raw_sync::doc_rev(app) {
            on.restart = Some("Restart the range to load the changed resources".into());
        }
        if range.revision == app.tags.rev() || on.flight.is_some() || !on.queue.is_empty() {
            return;
        }
        if !self.edits.journal_ready {
            on.restart.get_or_insert_with(|| JOURNAL.into());
            return;
        }
        range.revision = app.tags.rev();
        if matches!(on.restart.as_deref(), Some(JOURNAL | LISTS)) {
            on.restart = None;
        }
        if changed_lists(&range.base, &app.tags) {
            // diff already excludes the elements of those lists. Independent
            // fields can still be resolved against the packed map.
            on.restart = Some(LISTS.into());
        }
        let (writes, rows) = tag_sync::diff(&range.base, &app.tags);
        if let Some(row) = rows.iter().find(|r| Effect::is_reload(r)) {
            let reason = row["why"].as_str().unwrap_or("The field is read at load");
            on.restart = Some(format!("Restart the range to use this change. {reason}"));
        }
        range.sent.clear();
        for write in writes {
            if range.built.id(&app.tags, write.tag).is_ok() {
                range.sent.push(write);
            } else if on.of.contains(&write.tag) || write.tag == on.tag {
                on.restart = Some("Restart the range to include the edited tag".into());
            }
        }
        if !range.sent.is_empty() {
            on.queue.push_back(Step::Patch);
        }
    }

    pub(super) fn range_patch(&mut self, app: &App) -> Result<Went, String> {
        let range = self.trying.on.as_ref().and_then(|on| on.range.as_ref()).ok_or("The range ended")?;
        if self.edits.checksum != Some(range.built.checksum) || self.package_preview.as_ref() != Some(&range.built.package) {
            return Err("The range changed".into());
        }
        if let Some(why) = self.session_refusal(app) {
            return Err(why);
        }
        let writes = range.sent.iter().map(|w| range.built.wire(&app.tags, w)).collect::<Result<Vec<_>, _>>()?;
        let params = json!({"epoch": self.edits.epoch, "confirm_peers": self.edits.confirmed, "writes": writes});
        self.try_send(&Step::Patch, hot::EDIT_BATCH, params)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::app::{Action, tag_tests};
    use crate::play::{launch::PackageMap, testing::Temp};

    #[test]
    fn a_range_write_uses_the_packed_field_address_and_keeps_the_condition() {
        let dir = Temp::new("range-write");
        let (mut app, ..) = tag_tests::app(&dir.0);
        let other = Temp::new("range-packed");
        let (packed, ..) = tag_tests::app(&other.0);
        let built = Built {
            package: PackageMap::new("range").unwrap(),
            tags: packed.tags,
            checksum: 0,
        };
        let mut baseline = tag_sync::TagBaseline::of(&app.tags);
        let set = tag_api::set_field(&app.tags, tag_tests::weap_id(), "speed", &json!(4.5)).unwrap();
        app.dispatch(Action::Tag(set));
        let (mut writes, _) = tag_sync::diff(&baseline, &app.tags);
        assert_eq!(writes.len(), 1);
        let write = &mut writes[0];
        let expected = write.wire();
        assert_eq!(expected["at"], tag_tests::WEAP);
        write.at = 0;
        assert_eq!(built.wire(&app.tags, write).unwrap(), expected);
        write.nav_path = "missing".into();
        assert!(built.wire(&app.tags, write).is_err());
        baseline.wrote(tag_tests::WEAP, &write.value);
        app.tags.undo().unwrap();
        assert!(!changed_lists(&baseline, &app.tags));
        let (undo, _) = tag_sync::diff(&baseline, &app.tags);
        assert_eq!(undo.len(), 1);
        assert_eq!(undo[0].value, write.was);
        assert_eq!(undo[0].was, write.value);
    }
}

impl On {
    pub(super) fn acknowledge(&mut self, reply: &Value) {
        let Some(range) = &mut self.range else { return };
        if reply["applied"].as_u64() != Some(range.sent.len() as u64) {
            self.restart = Some("Restart the range. The game did not confirm every change".into());
            return;
        }
        for write in range.sent.drain(..) {
            range.base.wrote(write.at, &write.value);
            if write.effect == Effect::NextSpawn && (self.of.contains(&write.tag) || self.weapon == Some(write.tag)) {
                self.owed = Some(Instant::now() + QUIET);
            }
            if write.effect == Effect::NotKnown {
                self.restart = Some("The game took the change. Restart the range if it has no effect".into());
            }
        }
    }
}

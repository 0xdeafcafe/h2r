//! A tag command run on a tag document: what `Action::Tag` does once the
//! app has picked the document it is for. Both builds of the editor run
//! this one (docs/apps/studio-web/viewport-desk.md, "The shell").
use super::tag_doc::{TagAction, TagDoc};
use super::{App, string_ids, tag_shared};

/// Which tag document an edit, a Save or the Changes account is of: the
/// open map's (`App::tags`) or the map's browsed in the Tags tool
/// (`App::tag_browse`; the open map's while none is). Both are edited,
/// kept as a draft and saved the same way: Save files the draft as
/// patches scoped to the document's map in the edit target, and the disc
/// is never written (`app::edit_target`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagsOf {
    Open,
    Browsed,
}

/// A tag command on the document alone, as `App::run_map_tag` runs it,
/// without handing the bytes to the session.
pub(in crate::app) fn run_on(doc: &mut TagDoc, action: TagAction) -> Result<(), String> {
    match action {
        TagAction::Write(w) => doc.write(w),
        TagAction::WriteMany(many) => doc.write_many(many),
        TagAction::Block { tag, pair, layout, op } => doc.block_op(tag, pair, &layout, &op),
        TagAction::SetString { tag, address, text, label } => doc.set_string(tag, address, &text, &label),
        TagAction::ResizeData { tag, element, layout, field, bytes, label } => {
            doc.resize_data(tag, element, &layout, field, &bytes, &label)
        }
        TagAction::Seal => {
            doc.seal();
            Ok(())
        }
        _ => Err("not a change of the tag's bytes".into()),
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Hand the tag editor's changed runs to the session, which saves them
    /// with the map, and write the draft's recovery file
    /// (`App::sync_edit_lines`).
    pub(super) fn push_tag_patches(&mut self) {
        if !self.tags.is_open() {
            return;
        }
        // The browser reads a map's tags before its level, which takes what
        // was edited of them as it opens.
        #[cfg(not(feature = "native"))]
        if !self.session.is_open() {
            return self.sync_edit_lines();
        }
        let r = self.session.set_tag_patches(self.tags.patches());
        self.ok_or_log(r);
        let r = self.session.set_bsp_patches(self.tags.bsp_patches());
        self.ok_or_log(r);
        let r = self.session.set_tag_blocks(self.tags.grown(), self.tags.grown_trees());
        self.ok_or_log(r);
        let r = self
            .session
            .set_tag_strings(self.tags.new_strings().to_vec());
        self.ok_or_log(r);
        self.sync_added();
        self.sync_edit_lines();
    }

    /// Say what a build adds to the level's own file. A package keeps the
    /// copies and new lights of its own; a map's file has them built in, so it
    /// lacks what was done to one since.
    pub(super) fn sync_added(&mut self) {
        #[cfg(feature = "native")]
        {
            let lights = self.lighting_tool.own_edits.wrapping_mul(0x9e37_79b9_7f4a_7c15);
            let added = if self.kept_in_package() { 0 } else { self.tags.copies_key() ^ lights };
            self.session.set_added(added);
        }
    }

    pub(crate) fn run_map_tag(&mut self, action: TagAction) {
        self.run_tag_on(TagsOf::Open, action);
    }

    /// Run a tag command on document `of`: the open map's tags hand their
    /// changed runs to the session; a browsed map's stay its draft until
    /// Save (`App::save_browsed`).
    pub(crate) fn run_tag_on(&mut self, of: TagsOf, action: TagAction) {
        let Some(action) = self.gate_tag_action(action) else {
            return;
        };
        let open = of == TagsOf::Open || self.browsing().is_none();
        // Held for the tab's Edit both when it meets shared data.
        let held = (!matches!(action, TagAction::Select(_) | TagAction::Seal)).then(|| action.clone());
        let named = tag_shared::action_tag(&action);
        let r: Result<(), String> = match action {
            TagAction::Select(id) => {
                if self.tags.tag(id).is_some() {
                    self.tags.selected = Some(id);
                    self.remember_tag(id, false);
                    Ok(())
                } else {
                    Err(format!("no tag {:#010x} in this scenario", id.0))
                }
            }
            #[cfg(not(feature = "native"))]
            TagAction::SetPhysicsShape { .. } => {
                Err("a physics shape is edited in h2studio: the browser draws no level physics".to_owned())
            }
            // The shape tool reads and draws the open level's physics.
            #[cfg(feature = "native")]
            TagAction::SetPhysicsShape { .. } if !open => Err(
                "a physics shape is edited on the level the World shows: open the map in the Scenario tool".to_owned(),
            ),
            #[cfg(feature = "native")]
            TagAction::SetPhysicsShape { tag, kind, index, edit } => {
                self.edit_physics_shape(tag, kind, index, &edit)
            }
            action => {
                let doc = self.tags_of_mut(of);
                let mark = doc.undo_len();
                // The end of a step moves nothing: where the step before it
                // put a list's entries stays to be asked, and was followed.
                let edits = action != TagAction::Seal;
                if edits {
                    doc.sorted.clear();
                }
                let was = (mark, doc.rev());
                let done = run_on(doc, action).and_then(|()| match string_ids::keep_order(doc, mark) {
                    Ok(0) => Ok(()),
                    // The edit and the order it needs are one step, by its name.
                    Ok(_) => {
                        let label = doc.step_label_at(mark).unwrap_or_default();
                        doc.squash(mark, label);
                        Ok(())
                    }
                    Err(e) => {
                        doc.rollback(mark);
                        Err(e)
                    }
                });
                if done.is_ok() {
                    self.note_reach(of, was);
                    if edits {
                        self.follow_order(of);
                    }
                }
                done
            }
        };
        match r {
            Ok(()) => {
                self.note_tag_edit(named, None);
                if open {
                    self.push_tag_patches()
                }
            }
            Err(e) => {
                if let Some(a) = &held {
                    self.hold_shared(of, a, &e);
                }
                self.note_tag_edit(named, Some(&e));
                self.error(e)
            }
        }
    }
}

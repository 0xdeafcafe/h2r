//! The map's one undo timeline (docs/apps/studio/click-to-edit.md, "Undo,
//! save and live apply"): the placement edits of
//! [`scenario_edit::Session`], the tag edits of the open map's
//! [`super::TagDoc`], the edits of the level's events
//! ([`super::events`]) and the moves of its ready-made structures
//! ([`super::standing`]), newest first wherever each was made. All number
//! their steps on one counter ([`super::TagDoc::next_step`],
//! [`scenario_edit::Session::share_steps`]), so the order is the numbers'
//! and no stack knows of another.
//!
//! Redo takes the oldest undone step, unless a newer one was made after it
//! was undone: that step made it wrong. A tag's tab still steps its own
//! edits alone (`App::undo_redo_doc`). A model's page steps the timeline
//! with the meshes' steps in their place in it, and what was painted on a
//! picture since one of those repainted it ([`App::model_step`]): the
//! geometry session numbers its steps on the same counter.
use super::App;
#[cfg(feature = "native")]
use super::modeling::ModelAction;

/// Which stack a step of the map is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stack {
    /// The scenario session's: placements, volumes, encounters.
    Placements,
    /// The tag document's.
    Tags,
    /// The level's events, in the open script.
    #[cfg(feature = "native")]
    Events,
    /// Where the ready-made structures stand ([`super::standing`]).
    #[cfg(feature = "native")]
    Structures,
    /// What was painted on a picture since it was repainted with a mesh's
    /// step ([`super::textures`]). On a model's page alone.
    #[cfg(feature = "native")]
    Painted(map::TagId),
}

impl App {
    /// The map's step Undo takes next, and its number.
    fn map_top(&self) -> Option<(Stack, u64)> {
        [
            (Stack::Placements, self.session.step_serial()),
            (Stack::Tags, self.tags.newest_step()),
            #[cfg(feature = "native")]
            (Stack::Events, self.events_newest()),
            #[cfg(feature = "native")]
            (Stack::Structures, self.structures_newest()),
        ]
        .into_iter()
        .filter_map(|(stack, serial)| Some((stack, serial?)))
        .max_by_key(|(_, serial)| *serial)
    }

    /// The map's step Redo takes next, and its number.
    fn map_redo(&self) -> Option<(Stack, u64)> {
        self.map_redo_over(self.map_top().map_or(0, |(_, serial)| serial))
    }

    /// The map's oldest undone step newer than `floor`.
    fn map_redo_over(&self, floor: u64) -> Option<(Stack, u64)> {
        let placements = self.session.redo_serial().filter(|serial| *serial > floor);
        [
            (Stack::Placements, placements),
            (Stack::Tags, self.tags.oldest_undone(floor)),
            #[cfg(feature = "native")]
            (Stack::Events, self.events_undone(floor)),
            #[cfg(feature = "native")]
            (Stack::Structures, self.structures_undone(floor)),
        ]
        .into_iter()
        .filter_map(|(stack, serial)| Some((stack, serial?)))
        .min_by_key(|(_, serial)| *serial)
    }

    /// Whether the map can undo, and redo.
    pub(super) fn map_can(&self) -> (bool, bool) {
        (self.map_top().is_some(), self.map_redo().is_some())
    }

    /// The step Undo (`undo`) or Redo takes next on a model's page: a
    /// mesh's (`None`), or one of the map's.
    #[cfg(feature = "native")]
    fn model_next(&self, undo: bool) -> Option<Option<(Stack, u64)>> {
        let mesh = &self.modeling.session;
        let painted = |undo| self.textures.painted_since(undo).map(|(tag, serial)| (Stack::Painted(tag), serial));
        let number = |step: Option<(Stack, u64)>| step.map(|(_, serial)| serial);
        let top = self.map_top().into_iter().chain(painted(true)).max_by_key(|(_, serial)| *serial);
        let mesh_top = mesh.step_serial();
        if undo {
            return if mesh_top > number(top) { Some(None) } else { top.map(Some) };
        }
        let floor = number(top).max(mesh_top).unwrap_or(0);
        let redo = self.map_redo_over(floor).into_iter().chain(painted(false).filter(|(_, serial)| *serial > floor)).min_by_key(|(_, serial)| *serial);
        // One whose picture was painted since is wrong by now.
        let mesh_redo = mesh.redo_serial().filter(|serial| *serial > floor && self.carried_refusal(*serial, false).is_none());
        match (redo, mesh_redo) {
            (Some((_, map)), Some(mesh)) if mesh < map => Some(None),
            (Some(step), _) => Some(Some(step)),
            (None, Some(_)) => Some(None),
            (None, None) => None,
        }
    }

    /// Whether a model's page can undo, and redo.
    #[cfg(feature = "native")]
    pub(super) fn model_can(&self) -> (bool, bool) {
        (self.model_next(true).is_some(), self.model_next(false).is_some())
    }

    /// One step of the model in front back (`undo`) or again: the newest of
    /// the map's and the open meshes'. `false` with none to take.
    #[cfg(feature = "native")]
    pub(super) fn model_step(&mut self, undo: bool) -> bool {
        self.sync_tags();
        match self.model_next(undo) {
            None => false,
            Some(Some(step)) => self.take_map_step(step, undo),
            Some(None) => {
                self.run_model(if undo { ModelAction::Undo } else { ModelAction::Redo });
                true
            }
        }
    }

    /// One step of the map back (`undo`) or again, said in the log.
    /// `false` with none to take. One a compiled script stands on is not
    /// taken, and the log says why.
    pub(super) fn map_step(&mut self, undo: bool) -> bool {
        self.sync_tags();
        let next = if undo { self.map_top() } else { self.map_redo() };
        next.is_some_and(|step| self.take_map_step(step, undo))
    }

    /// Step `serial` of `stack` back (`undo`) or again.
    fn take_map_step(&mut self, (stack, serial): (Stack, u64), undo: bool) -> bool {
        match stack {
            Stack::Placements => {
                if let Some(why) = self.session.step_refusal(undo) {
                    self.error(format!("refused: {why}"));
                    return true;
                }
                let done = if undo { self.session.undo() } else { self.session.redo() };
                if done {
                    self.info(self.session.status().to_owned());
                }
                done
            }
            #[cfg(feature = "native")]
            Stack::Events => {
                let label = self.events_step(undo);
                if let Some(label) = label {
                    self.info(format!("{} {label}", if undo { "undid" } else { "redid" }));
                }
                label.is_some()
            }
            #[cfg(feature = "native")]
            Stack::Painted(tag) => {
                let done = self.textures_undo_in(tag, undo);
                if done {
                    self.info(if undo { "undid what was painted on its picture" } else { "redid what was painted on its picture" });
                }
                done
            }
            #[cfg(feature = "native")]
            Stack::Structures => {
                let label = self.structures_step(undo);
                if let Some(label) = &label {
                    self.info(format!("{} {label}", if undo { "undid" } else { "redid" }));
                }
                label.is_some()
            }
            Stack::Tags => {
                let step = if undo { self.tags.undo_step(serial) } else { self.tags.redo_step(serial) };
                self.push_tag_patches();
                match step {
                    Ok(label) => {
                        self.info(format!("{} {label}", if undo { "undid" } else { "redid" }));
                        true
                    }
                    Err(why) => {
                        self.error(why);
                        true
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "map_undo_tests.rs"]
mod tests;

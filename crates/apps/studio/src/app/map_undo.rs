//! The map's one undo timeline (docs/apps/studio/click-to-edit.md, "Undo,
//! save and live apply"): the placement edits of
//! [`scenario_edit::Session`], the tag edits of the open map's
//! [`super::TagDoc`], the edits of the level's events
//! ([`super::events`]), the moves of its ready-made structures
//! ([`super::standing`]), and the level's colours and its pictures changed
//! together ([`super::colours`]), newest first wherever each was made. All number
//! their steps on one counter ([`super::TagDoc::next_step`],
//! [`scenario_edit::Session::share_steps`]), so the order is the numbers'
//! and no stack knows of another.
//!
//! Redo takes the oldest undone step, unless a newer one was made after it
//! was undone: that step made it wrong. A tag's tab still steps its own
//! edits alone (`App::undo_redo_doc`).
use super::App;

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
    /// Many colours of the level's sky, water and lights, in the
    /// Environment tool's history ([`super::environment_undo`]).
    #[cfg(feature = "native")]
    Colours,
    /// Many of the level's pictures recoloured ([`super::colours::pictures`]).
    #[cfg(feature = "native")]
    Pictures,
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
            #[cfg(feature = "native")]
            (Stack::Colours, self.level_colours_next(true)),
            #[cfg(feature = "native")]
            (Stack::Pictures, self.pictures_newest()),
        ]
        .into_iter()
        .filter_map(|(stack, serial)| Some((stack, serial?)))
        .max_by_key(|(_, serial)| *serial)
    }

    /// The map's step Redo takes next, and its number.
    fn map_redo(&self) -> Option<(Stack, u64)> {
        let floor = self.map_top().map_or(0, |(_, serial)| serial);
        let placements = self.session.redo_serial().filter(|serial| *serial > floor);
        [
            (Stack::Placements, placements),
            (Stack::Tags, self.tags.oldest_undone(floor)),
            #[cfg(feature = "native")]
            (Stack::Events, self.events_undone(floor)),
            #[cfg(feature = "native")]
            (Stack::Structures, self.structures_undone(floor)),
            #[cfg(feature = "native")]
            (Stack::Colours, self.level_colours_next(false).filter(|serial| *serial > floor)),
            #[cfg(feature = "native")]
            (Stack::Pictures, self.pictures_undone(floor)),
        ]
        .into_iter()
        .filter_map(|(stack, serial)| Some((stack, serial?)))
        .min_by_key(|(_, serial)| *serial)
    }

    /// The number of the step Undo takes next.
    #[cfg(feature = "native")]
    pub(super) fn map_newest(&self) -> Option<u64> {
        self.map_top().map(|(_, serial)| serial)
    }

    /// Whether the map can undo, and redo.
    pub(super) fn map_can(&self) -> (bool, bool) {
        (self.map_top().is_some(), self.map_redo().is_some())
    }

    /// One step of the map back (`undo`) or again, said in the log.
    /// `false` with none to take. One a compiled script stands on is not
    /// taken, and the log says why. Colours and pictures of the level that
    /// were changed together are two stacks' and one step.
    pub(super) fn map_step(&mut self, undo: bool) -> bool {
        self.sync_tags();
        let Some((stack, serial)) = self.map_next(undo) else {
            return false;
        };
        #[cfg(feature = "native")]
        let with = self.pictures_go_with(undo, serial);
        #[cfg(not(feature = "native"))]
        let with: Option<u64> = None;
        let done = self.map_step_of(stack, serial, undo);
        match self.map_next(undo) {
            Some((stack, next)) if with == Some(next) => self.map_step_of(stack, next, undo) || done,
            _ => done,
        }
    }

    fn map_next(&self, undo: bool) -> Option<(Stack, u64)> {
        if undo { self.map_top() } else { self.map_redo() }
    }

    fn map_step_of(&mut self, stack: Stack, serial: u64, undo: bool) -> bool {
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
            Stack::Structures => {
                let label = self.structures_step(undo);
                if let Some(label) = &label {
                    self.info(format!("{} {label}", if undo { "undid" } else { "redid" }));
                }
                label.is_some()
            }
            #[cfg(feature = "native")]
            Stack::Colours => self.environment_undo_redo(undo),
            #[cfg(feature = "native")]
            Stack::Pictures => {
                match self.pictures_step(undo) {
                    Ok(label) => self.info(format!("{} {label}", if undo { "undid" } else { "redid" })),
                    Err(why) => self.error(why),
                }
                true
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

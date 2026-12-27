//! The page of the game's menus and ours in the browser
//! (docs/apps/studio-web/web-editor.md, "UI screens"): what the native
//! build's `App` does of it (`app.rs`, `app/shell.rs`). The screens need the
//! game's own code that draws them, the feature `web-screens`. Without it the
//! names here that the tabs and the menus ask for say so.

use super::App;

#[cfg(feature = "web-screens")]
mod on {
    use super::App;
    use crate::app::screen_kit::{self, DiscFiles};
    use crate::app::shell::{Doc, Page};
    use crate::app::ui_screens::edit::EditAction;
    use crate::app::{Action, Pick};
    use crate::web::start::Ask;

    impl App {
        /// Why no screen of a menu shows here, if none does. The first call
        /// sets them up.
        pub(crate) fn screens_off(&self) -> Option<&'static str> {
            screen_kit::off()
        }

        /// Runs one command of the page.
        pub(in crate::app) fn run_screens(&mut self, action: Action) {
            match action {
                Action::UiPick(pick) => {
                    self.sync_ui_disc();
                    if self.ui_screens.pick.as_ref() != Some(&pick) {
                        self.ui_settle_text();
                        self.ui_screens.edit.last_error = None;
                    }
                    if let Err(e) = self.ui_screens.select(pick) {
                        self.error(format!("{e:#}"));
                    }
                    if let Some(Pick::Retail { tag, .. }) = self.ui_screens.pick.clone() {
                        self.ui_retail_picked(&tag);
                    }
                }
                Action::UiBrowse(at) => {
                    self.sync_ui_disc();
                    if at.is_some() {
                        self.open_doc(Doc::Ui);
                    }
                    self.ui_screens.browse_to(at);
                }
                Action::UiPress(input) => {
                    if let Some(line) = self.ui_screens.press(input) {
                        self.info(line);
                    }
                }
                Action::UiEdit(edit) => self.run_ui_edit(edit),
                Action::UiExport => match self.ui_screens.export() {
                    Ok(files) => {
                        for (name, bytes) in files {
                            self.start.ask(Ask::Download { name, bytes });
                        }
                    }
                    Err(e) => self.error(format!("{e:#}")),
                },
                _ => {}
            }
        }

        /// The pictures come from the open map's disc, else from the kit's
        /// own stand-ins.
        pub fn sync_ui_disc(&mut self) {
            let files = DiscFiles::of(self);
            self.ui_screens.set_files(files);
            self.sync_ui_level();
            self.ui_late_edits();
        }

        /// Once a frame. What was read of a disc goes with it, whatever is
        /// in front.
        pub(crate) fn keep_screens(&mut self) {
            if self.screens_in_front() || self.ui_screens.has_files() {
                self.sync_ui_disc();
            }
        }

        /// The files of the last visit are here: our screens as they were
        /// kept.
        pub(crate) fn screens_came(&mut self) {
            if let Err(why) = self.ui_screens.edit.ours.reload() {
                self.error(why);
            }
            self.ui_screens.redraw_edits();
        }

        pub(crate) fn screens_in_front(&self) -> bool {
            self.front_page() == Page::Doc(Doc::Ui)
        }

        /// Some of our screens have changes that are not kept.
        pub(in crate::app) fn screens_dirty(&self) -> bool {
            self.ui_screens.edit.dirty()
        }

        /// Whether Save is our screens': one of them is picked, and changed.
        pub(crate) fn screens_save(&self) -> bool {
            self.screens_in_front() && matches!(self.ui_screens.pick, Some(Pick::Native { .. })) && self.screens_dirty()
        }

        /// Keeps every changed screen of ours.
        pub(in crate::app) fn save_screens(&mut self) -> Result<(), String> {
            self.ui_save_ours().map(|_| ())
        }

        /// The page's tab closes, and what is not saved goes with it.
        pub(in crate::app) fn close_screens(&mut self) {
            let screens = &mut self.ui_screens;
            screens.edit.ours.discard();
            screens.edit.drop_text();
            screens.edit.selected = None;
            screens.pick = None;
            screens.gallery.at = None;
            screens.redraw_edits();
        }

        pub(in crate::app) fn screens_can(&self) -> (bool, bool) {
            (self.ui_can_undo_redo(false), self.ui_can_undo_redo(true))
        }

        pub(in crate::app) fn step_screens(&mut self, undo: bool) {
            if !self.ui_undo_redo(undo) {
                self.edit_nothing(undo);
            }
        }

        /// The one shown is saved as [`EditAction::Save`] does.
        pub(in crate::app) fn save_shown_screen(&mut self) {
            self.run_ui_edit(EditAction::Save);
        }
    }
}

#[cfg(not(feature = "web-screens"))]
impl App {
    pub(crate) fn screens_off(&self) -> Option<&'static str> {
        Some("This page was built without the game's code that draws its menus. h2studio shows them")
    }

    pub(crate) fn keep_screens(&mut self) {}

    pub(crate) fn screens_came(&mut self) {}

    pub(crate) fn screens_in_front(&self) -> bool {
        false
    }

    pub(super) fn screens_dirty(&self) -> bool {
        false
    }

    pub(crate) fn screens_save(&self) -> bool {
        false
    }

    pub(super) fn save_screens(&mut self) -> Result<(), String> {
        Ok(())
    }

    pub(super) fn close_screens(&mut self) {}

    pub(super) fn screens_can(&self) -> (bool, bool) {
        (false, false)
    }

    pub(super) fn step_screens(&mut self, _undo: bool) {}

    pub(super) fn save_shown_screen(&mut self) {}
}

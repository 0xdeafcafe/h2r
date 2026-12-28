//! The pages of the game's menus and ours, and of its HUDs and those packages
//! draw, in the browser (docs/apps/studio-web/web-editor.md, "UI screens"): what the native
//! build's `App` does of it (`app.rs`, `app/shell.rs`). The screens need the
//! game's own code that draws them, the feature `web-screens`. Without it the
//! names here that the tabs and the menus ask for say so.

use super::App;

#[cfg(feature = "web-screens")]
mod on {
    use map::FourCC;
    use tags::repo::TagKey;

    use super::App;
    use crate::app::graph::Address;
    use crate::app::pieces::Front;
    use crate::app::screen_kit::{self, DiscFiles};
    use crate::app::shell::{Doc, Page};
    use crate::app::ui_screens::edit::Sink;
    use crate::app::{Action, Pick};
    use crate::web::start::Ask;

    /// Screen `name` of ours, as it first shows.
    fn first_state(name: &str) -> Option<Pick> {
        let (screen, states) = crate::app::ui_screens::UiScreens::tree().into_iter().find(|(screen, _)| *screen == name)?;
        Some(Pick::Native { screen: screen.to_owned(), state: states.into_iter().next()? })
    }

    impl App {
        pub(crate) fn hud_vitals(&self) -> Option<[f32; 2]> {
            None
        }

        /// Why no screen of a menu shows here, if none does. The first call
        /// sets them up.
        pub(crate) fn screens_off(&self) -> Option<&'static str> {
            screen_kit::off()
        }

        /// Runs one command of the page.
        pub(in crate::app) fn run_screens(&mut self, action: Action) {
            match action {
                Action::UiPick(pick) => {
                    let linked = self.frame.chain.current().is_some();
                    self.leave_screen(Some(&pick));
                    if linked && self.frame.chain.current().is_none() {
                        self.open_on(Doc::Ui, None);
                    }
                    self.sync_ui_disc();
                    if self.ui_screens.pick.as_ref() != Some(&pick) {
                        self.ui_settle_text();
                        self.ui_screens.edit.last_error = None;
                    }
                    if let Err(e) = self.ui_screens.select(pick) {
                        self.error(format!("{e:#}"));
                    }
                    self.menus_shown();
                    if let Some(Pick::Retail { tag, .. }) = self.ui_screens.pick.clone() {
                        self.ui_retail_picked(&tag);
                    }
                }
                Action::UiBrowse(at) => {
                    self.sync_ui_disc();
                    if at.is_some() {
                        self.open_on(Doc::Ui, None);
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
            // What was read of a map that is closed goes with it.
            self.hud_follow();
            let front = self.flat_front();
            if self.screens_in_front() || self.ui_screens.has_files() || matches!(front, Some(Front::Menu(_))) {
                self.sync_ui_disc();
            }
            if front == self.flat_seen {
                return;
            }
            let picked = self.ui_screens.pick.as_ref();
            let pick = match &front {
                Some(Front::Menu(tag)) if !matches!(picked, Some(Pick::Retail { tag: on, .. }) if on == tag) => Some(Pick::retail(tag.clone())),
                Some(Front::Ours(name)) if !matches!(picked, Some(Pick::Native { screen, .. }) if screen == name) => first_state(name),
                _ => None,
            };
            self.flat_seen = front;
            if let Some(pick) = pick {
                self.run_screens(Action::UiPick(pick));
            }
        }

        /// Opens the page `key` names: every screen, a screen of ours, the
        /// HUD of the open level, or one a package draws.
        pub(in crate::app) fn open_flat(&mut self, key: &str) -> Result<(), String> {
            match key {
                "ui" => self.open_on(Doc::Ui, None),
                "hud" => return self.open_hud(),
                _ => {
                    let address = Address::parse(key)?;
                    let Address::Other { kind, rest } = &address else { return Err(format!("there is no {key}")) };
                    let name = rest.rsplit('/').next().unwrap_or(rest);
                    let screen = kind == "screen";
                    if screen && first_state(name).is_none() {
                        return Err(format!("no screen of ours is called {name}"));
                    }
                    self.open_on(if screen { Doc::Ui } else { Doc::Hud }, Some(address));
                }
            }
            Ok(())
        }

        /// The open level's HUD on its picture, in its tag's tab. With none
        /// the page has a tab of its own, which lists what there is.
        fn open_hud(&mut self) -> Result<(), String> {
            let Some(name) = self.hud_level() else {
                self.open_on(Doc::Hud, None);
                return Ok(());
            };
            let address = Address::tag(&TagKey::new(FourCC(*b"nhdt"), &name));
            self.open_page(&address.to_string())?;
            // Its picture, also for one last seen as fields.
            let at = self.frame.chain.cursor;
            if let Some(link) = at.and_then(|at| self.frame.chain.links.get_mut(at)).filter(|link| link.address == address) {
                link.lens = "primary".to_owned();
            }
            Ok(())
        }

        /// The HUD of a package that is in front.
        fn package_in_front(&self) -> Option<String> {
            match self.flat_front()? {
                Front::Package(name) => Some(name),
                _ => None,
            }
        }

        pub(in crate::app) fn hud_steps(&self) -> (bool, bool) {
            self.package_in_front().map_or((false, false), |name| self.package_huds.can(&name))
        }

        pub(in crate::app) fn step_hud(&mut self, undo: bool) {
            let done = self.package_in_front().map(|name| self.package_step(&name, undo));
            match done {
                Some(Ok(true)) => {}
                Some(Err(why)) => self.error(why),
                _ => self.edit_nothing(undo),
            }
        }

        /// Gives the visitor the file of the HUD in front, with its changes.
        pub(crate) fn download_hud(&mut self) {
            let Some(name) = self.package_in_front() else { return };
            match crate::app::hud_kit::found(self, &name) {
                Ok((_, path, text)) => {
                    let name = path.file_name().map_or(name, |n| n.to_string_lossy().into_owned());
                    self.start.ask(Ask::Download { name, bytes: text.into_bytes() });
                }
                Err(why) => self.error(why),
            }
        }

        /// The files of the last visit are here: our screens as they were
        /// kept.
        pub(crate) fn screens_came(&mut self) {
            if let Err(why) = self.ui_screens.edit.ours.reload() {
                self.error(why);
            }
            self.ui_screens.redraw_edits();
            self.package_huds.forget();
        }

        pub(crate) fn screens_in_front(&self) -> bool {
            self.front_page() == Page::Doc(Doc::Ui)
        }

        /// Some of our screens have changes that are not kept.
        pub(in crate::app) fn screens_dirty(&self) -> bool {
            self.ui_screens.edit.dirty()
        }

        /// Whether Ctrl+S is our screens': one of them is picked and changed, or
        /// where a button goes was.
        pub(crate) fn screens_save(&self) -> bool {
            self.screens_in_front() && self.ui_sink() == Some(Sink::Ours) && self.screens_dirty()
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
    }
}

#[cfg(not(feature = "web-screens"))]
impl App {
    pub(crate) fn menus_folded(&self, pages: Vec<super::shell::Page>) -> Vec<super::shell::Page> {
        pages
    }

    pub(crate) fn of_menus(&self, _page: super::shell::Page) -> bool {
        false
    }

    pub(crate) fn menus_tab(&self, _page: super::shell::Page) -> bool {
        false
    }

    pub(crate) fn design_title(&self) -> Option<String> {
        None
    }

    pub(crate) fn hud_tab(&self, _page: super::shell::Page) -> Option<String> {
        None
    }

    pub(crate) fn menus_pages(&self) -> Vec<super::shell::Page> {
        Vec::new()
    }

    pub(crate) fn screens_off(&self) -> Option<&'static str> {
        Some("This page was built without the game's code that draws its menus and HUDs. h2studio shows them")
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

    pub(super) fn open_flat(&mut self, key: &str) -> Result<(), String> {
        Err(format!("there is no {key}"))
    }

    pub(super) fn hud_steps(&self) -> (bool, bool) {
        (false, false)
    }

    pub(super) fn step_hud(&mut self, _undo: bool) {}
}

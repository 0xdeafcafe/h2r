//! Trying what the guide tells (docs/apps/studio/design/guide.md): the real
//! editor, on a level of the disc, with what is changed kept in one package
//! of ick's own, **Practice**. It is made at the first try, begun again or
//! thrown away whenever somebody likes, and no other package is written
//! while saves go to it.

use std::path::{Path, PathBuf};

use super::cinematics::authored::Template;
use super::guide::{self, Topic, Tries};
use super::level_catalog::What;
use super::voices::ANNOUNCER;
use super::{Action, App, package_doc};
use crate::ui::kit::colour::swatches::Source;

/// The package's id, which no name somebody types makes, and its name.
pub const PRACTICE: &str = "ick-practice";
pub const NAME: &str = "Practice";
/// Where the one thrown away is until the next, in the data folder.
const ASIDE: &str = "studio/practice-before";
const UNSAVED: &str = "Save what you changed first, or let it go: the next save goes to Practice";

/// What there is of the Practice package.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Practice {
    /// What is in it: `None` while there is none.
    pub things: Option<usize>,
    /// Saves go to it now.
    pub saves: bool,
    /// The one before was thrown away and can be put back.
    pub before: bool,
}

/// What is done with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PracticeAct {
    /// An empty one in its place.
    Again,
    /// None, and saves go where they went before.
    Throw,
    /// Saves go where they went before, and it stays.
    Leave,
    /// The one thrown away, back.
    Back,
}

impl PracticeAct {
    pub const ALL: [PracticeAct; 4] = [PracticeAct::Again, PracticeAct::Throw, PracticeAct::Leave, PracticeAct::Back];

    pub fn id(self) -> &'static str {
        match self {
            PracticeAct::Again => "again",
            PracticeAct::Throw => "throw",
            PracticeAct::Leave => "leave",
            PracticeAct::Back => "back",
        }
    }
}

fn moved(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::rename(from, to).map_err(|e| format!("{}: {e}", from.display()))
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    fn practice_dir(&self) -> PathBuf {
        self.data_root().join(::workspace::PACKAGES_DIR).join(PRACTICE)
    }

    fn practice_aside(&self) -> PathBuf {
        self.data_root().join(ASIDE)
    }

    pub fn practice(&self) -> Practice {
        let things = self.package_summaries().iter().find(|s| s.id == PRACTICE).map(|s| s.changes);
        Practice { things, saves: self.patch_package(None) == PRACTICE, before: self.practice_aside().is_dir() }
    }

    /// Where saves went before they went to Practice, while that is there.
    pub fn practice_before(&self) -> Option<String> {
        let was = self.work.saved_to()?;
        self.known_packages().into_iter().any(|(id, _, local)| local && id == was).then_some(was)
    }

    /// Saves go to Practice from here on, which is made when there is none.
    fn practise(&mut self) -> Result<(), String> {
        let now = self.practice();
        if now.saves && now.things.is_some() {
            return Ok(());
        }
        // An unsaved change belongs to the package it was made for.
        if self.unsaved_count() > 0 {
            return Err(UNSAVED.to_owned());
        }
        let data = self.data_root();
        if now.things.is_none() {
            package_doc::new(&data, PRACTICE, NAME).map_err(|e| e.to_string())?;
        }
        if !now.saves {
            let was = package_doc::target(&data);
            self.keep_saved_to(was);
        }
        self.saves_go_to(Some(PRACTICE))
    }

    fn saves_go_to(&mut self, id: Option<&str>) -> Result<(), String> {
        package_doc::edit_target(&self.data_root(), id, id.is_none()).map_err(|e| e.to_string())?;
        self.packages_changed();
        self.refresh_package_document();
        self.sync_edit_lines();
        Ok(())
    }

    pub fn practice_do(&mut self, act: PracticeAct) -> Result<(), String> {
        let now = self.practice();
        if act != PracticeAct::Back && now.things.is_none() {
            return Err("There is no Practice package yet: it is made as you try something".to_owned());
        }
        if self.unsaved_count() > 0 {
            return Err("Save what you changed first, or let it go".to_owned());
        }
        let (dir, aside) = (self.practice_dir(), self.practice_aside());
        let before = self.practice_before();
        match act {
            PracticeAct::Leave => return self.saves_go_to(before.as_deref()),
            PracticeAct::Back => {
                if !now.before {
                    return Err("No Practice package was thrown away".to_owned());
                }
                // The one there is now takes its place, so neither is lost.
                let between = aside.with_extension("swap");
                if now.things.is_some() {
                    moved(&dir, &between)?;
                }
                moved(&aside, &dir)?;
                if now.things.is_some() {
                    moved(&between, &aside)?;
                }
            }
            PracticeAct::Again | PracticeAct::Throw => {
                if now.before {
                    std::fs::remove_dir_all(&aside).map_err(|e| format!("{}: {e}", aside.display()))?;
                }
                if let Some(parent) = aside.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                moved(&dir, &aside)?;
                self.packages_changed();
                if act == PracticeAct::Again {
                    package_doc::new(&self.data_root(), PRACTICE, NAME).map_err(|e| e.to_string())?;
                } else if now.saves {
                    self.saves_go_to(before.as_deref())?;
                }
            }
        }
        self.packages_changed();
        self.refresh_package_document();
        // What is drawn of an open level has the changes in it already.
        let opened = if self.session.is_open() { ". Open the level again to see it that way" } else { "" };
        let said = match act {
            PracticeAct::Again => "Practice is empty again",
            PracticeAct::Throw => "Practice was thrown away",
            PracticeAct::Leave => "Your saves go where they went before",
            PracticeAct::Back => "Practice is back as it was",
        };
        self.info(format!("{said}{opened}"));
        Ok(())
    }

    /// Why each of the topics cannot be tried now, in their order.
    pub fn try_offs(&self) -> Vec<Option<String>> {
        let levels = self.levels_to_try();
        guide::TOPICS.iter().map(|topic| self.off_with(topic, &levels)).collect()
    }

    /// Why `topic` cannot be tried now.
    pub fn try_off(&self, topic: &Topic) -> Option<String> {
        self.off_with(topic, &self.levels_to_try())
    }

    fn off_with(&self, topic: &Topic, levels: &[(String, Action)]) -> Option<String> {
        if self.loads.busy() {
            return Some("A level is opening".to_owned());
        }
        if self.unsaved_count() > 0 && !self.practice().saves {
            return Some(UNSAVED.to_owned());
        }
        if topic.level.is_empty() || self.is_on(topic.level) || levels.iter().any(|(stem, _)| stem == topic.level) {
            return None;
        }
        Some(format!("Add your Halo 2 disc first: this is tried in {}", topic.level))
    }

    /// Whether the level `map` of the disc is the one that is open.
    fn is_on(&self, map: &str) -> bool {
        self.opened_package.is_none() && self.loaded_map().is_some_and(|open| open.strip_suffix(".map").unwrap_or(open).eq_ignore_ascii_case(map))
    }

    /// The levels of the disc that something is tried in, and what opens
    /// each.
    fn levels_to_try(&self) -> Vec<(String, Action)> {
        let catalog = self.level_catalog("");
        let entries = catalog.tabs.iter().flat_map(|t| &t.groups).flat_map(|g| &g.entries);
        let opens = entries.filter_map(|e| if let What::Open(with) = &e.what { Some(with) } else { None });
        opens
            .filter_map(|with| {
                let (game, stem) = with.identity();
                let tried = game == cmd_import::Game::Halo2 && guide::TOPICS.iter().any(|t| t.level == stem);
                tried.then(|| (stem, with.clone().action()))
            })
            .collect()
    }

    /// The level that has to open before `id` can be tried.
    pub(super) fn try_opens(&self, id: &str) -> Option<Action> {
        let level = guide::topic(id)?.level;
        if level.is_empty() || self.is_on(level) {
            return None;
        }
        self.levels_to_try().into_iter().find(|(stem, _)| stem == level).map(|(_, open)| open)
    }

    /// Open the editor `id` is made in, on something of the disc, with
    /// saves going to Practice. `landed` is after its level opened: it
    /// loads in the background, and this runs again once it is in.
    pub(super) fn try_it(&mut self, id: &str, landed: bool) {
        if let Err(why) = self.trying(id, landed) {
            self.error(why);
        }
    }

    fn trying(&mut self, id: &str, landed: bool) -> Result<(), String> {
        let topic = guide::topic(id).ok_or_else(|| format!("there is nothing to try called {id}"))?;
        if !landed {
            if let Some(why) = self.try_off(topic) {
                return Err(why);
            }
            self.practise()?;
            if let Some(open) = self.try_opens(id) {
                self.run_action(open);
                if self.loads.busy() {
                    return Ok(());
                }
            }
        }
        if !topic.level.is_empty() && !self.is_on(topic.level) {
            // The open says itself what went wrong.
            return Ok(());
        }
        self.try_there(topic.tries)
    }

    pub(super) fn try_more(&mut self, tries: Tries) -> Result<(), String> {
        match tries {
            Tries::Colours => {
                self.open_page("world")?;
                self.colours_many(Source::Level)?;
            }
            Tries::Voice => {
                let voice = self.voices.doc.clone().unwrap_or_else(|| ANNOUNCER.to_owned());
                self.open_voice(&voice);
            }
            Tries::Cinematic => {
                self.cinematic_new(NAME, Template::TwoShot, None).map_err(|e| e.message().to_owned())?;
                self.open_page("cinematics")?;
            }
            Tries::Hud => self.open_page("hud")?,
            // The guide opens the rest itself.
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "practice_tests.rs"]
mod tests;

//! Work on a level that is no tool's: its block-out, what Firefight and
//! Siege ask of it, its playtests, what moves in the game that runs it, and
//! a round of a clanker's training that is watched, and the picture the
//! game lists it by. Each has a pane of its own while it is in front, beside
//! the tool in hand's. The browser has what Firefight and Siege ask.

use super::mode::Setup;
#[cfg(feature = "native")]
use super::{blockout, level_picture, physics, playtest, round};
use crate::app::App;
use crate::app::game_setup::MapMode;
use crate::app::level_tab::LevelTab;
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tokens::size;
use crate::ui::shell::{Cx, Pane, Place};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Aside {
    #[cfg(feature = "native")]
    Blockout,
    Mode(MapMode),
    #[cfg(feature = "native")]
    Playtest,
    #[cfg(feature = "native")]
    Physics,
    #[cfg(feature = "native")]
    Picture,
    #[cfg(feature = "native")]
    Round,
}

#[cfg(not(feature = "native"))]
const ALL: [Aside; 2] = [Aside::Mode(MapMode::Firefight), Aside::Mode(MapMode::Siege)];
#[cfg(feature = "native")]
const ALL: [Aside; 7] =
    [Aside::Blockout, Aside::Mode(MapMode::Firefight), Aside::Mode(MapMode::Siege), Aside::Playtest, Aside::Physics, Aside::Picture, Aside::Round];

impl Aside {
    pub(super) fn id(self) -> &'static str {
        match self {
            #[cfg(feature = "native")]
            Aside::Blockout => blockout::ID,
            Aside::Mode(mode) => mode.word(),
            #[cfg(feature = "native")]
            Aside::Playtest => "playtest",
            #[cfg(feature = "native")]
            Aside::Physics => physics::ID,
            #[cfg(feature = "native")]
            Aside::Picture => level_picture::ID,
            #[cfg(feature = "native")]
            Aside::Round => round::ID,
        }
    }

    fn face(self) -> (&'static str, Icon) {
        match self {
            #[cfg(feature = "native")]
            Aside::Blockout => ("Block-out", Icon::Ramp),
            Aside::Mode(MapMode::Firefight) => ("Firefight", Icon::Skull),
            Aside::Mode(MapMode::Siege) => ("Siege", Icon::Flag),
            #[cfg(feature = "native")]
            Aside::Playtest => ("Playtest", Icon::Bot),
            #[cfg(feature = "native")]
            Aside::Physics => ("Physics", Icon::Collide),
            #[cfg(feature = "native")]
            Aside::Picture => ("Picture", Icon::Picture),
            #[cfg(feature = "native")]
            Aside::Round => ("Round", Icon::Film),
        }
    }

    /// The level's tab it comes and goes with, if it is one's.
    pub(super) fn tab(self) -> Option<LevelTab> {
        match self {
            #[cfg(feature = "native")]
            Aside::Blockout | Aside::Physics | Aside::Picture | Aside::Round => None,
            Aside::Mode(mode) => Some(mode.tab()),
            #[cfg(feature = "native")]
            Aside::Playtest => Some(LevelTab::Playtest),
        }
    }

    fn here(self, app: &App) -> bool {
        match self {
            #[cfg(feature = "native")]
            Aside::Blockout => blockout::holds(app),
            #[cfg(feature = "native")]
            Aside::Physics => physics::holds(app),
            #[cfg(feature = "native")]
            Aside::Picture => level_picture::holds(app),
            #[cfg(feature = "native")]
            Aside::Round => app.training_round().is_some(),
            _ => self.tab().is_some_and(|tab| app.level_tab() == Some(tab)),
        }
    }

    pub(super) fn pane(self) -> Pane {
        let (words, icon) = self.face();
        // The round goes on under the picture while another pane is worked in.
        #[cfg(feature = "native")]
        let (place, size) = if self == Aside::Round { (Place::Foot, round::TALL) } else { (Place::Right, size::RIGHT.0) };
        #[cfg(not(feature = "native"))]
        let (place, size) = (Place::Right, size::RIGHT.0);
        Pane::new(self.id(), words, icon, place).size(size)
    }
}

/// Those that are in front, in the order of their tabs.
pub(super) fn here(app: &App) -> Vec<Aside> {
    ALL.into_iter().filter(|a| a.here(app)).collect()
}

/// What they keep between frames.
#[derive(Default)]
pub(super) struct Asides {
    #[cfg(feature = "native")]
    blockout: blockout::Blockout,
    setup: Setup,
    #[cfg(feature = "native")]
    physics: physics::Physics,
    #[cfg(feature = "native")]
    picture: level_picture::LevelPicture,
    #[cfg(feature = "native")]
    playtest: playtest::Playtest,
}

impl Asides {
    /// Draws the pane `id`, when it is one of these.
    pub(super) fn draw(&mut self, id: &str, cx: &mut Cx<'_, '_>) -> bool {
        let Some(aside) = ALL.into_iter().find(|a| a.id() == id) else { return false };
        // These two have their own way out: a pane is here for as long as
        // its mode is on, or its round is watched.
        match aside {
            #[cfg(feature = "native")]
            Aside::Blockout => self.blockout.draw(cx),
            #[cfg(feature = "native")]
            Aside::Round => round::draw(cx),
            _ => self.framed(aside, cx),
        }
        true
    }

    /// One under its level's name, with a way out.
    fn framed(&mut self, aside: Aside, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let room = cx.room;
        let mut leave = false;
        bar::pane_tools(ui, room[0], size::TOOL, |end| match end {
            bar::End::Left => bar::said(ui, &cx.app.session.map_name().map(|map| cx.app.name_of_map(map)).unwrap_or_default()),
            bar::End::Right => {
                let does = "Puts this pane and its marks away. What was set stays";
                leave = Tool::new("aside-leave", Icon::Close, "Done", does).show(ui);
            }
        });
        cx.room = [room[0], (room[1] - size::PANE_TOOLS).max(1.0)];
        match aside {
            Aside::Mode(mode) => self.setup.draw(cx, mode),
            #[cfg(feature = "native")]
            Aside::Physics => self.physics.draw(cx),
            #[cfg(feature = "native")]
            Aside::Picture => self.picture.draw(cx),
            #[cfg(feature = "native")]
            _ => {
                playtest::tools(cx);
                cx.room[1] = (cx.room[1] - size::PANE_TOOLS).max(1.0);
                self.playtest.draw(cx);
            }
        }
        cx.room = room;
        if !leave {
            return;
        }
        match aside {
            #[cfg(feature = "native")]
            Aside::Physics => cx.app.physics_lab.open = false,
            // Putting it away never fails.
            #[cfg(feature = "native")]
            Aside::Picture => drop(cx.app.show_picture(false)),
            _ => {
                cx.app.choose_level_tab(LevelTab::Outliner);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_has_a_pane_of_its_own() {
        let mut ids: Vec<&str> = ALL.iter().map(|a| a.id()).collect();
        ids.dedup();
        if !cfg!(feature = "native") {
            return assert_eq!(ids, ["firefight", "siege"]);
        }
        assert_eq!(ids, ["blockout", "firefight", "siege", "playtest", "physics", "picture", "round"]);
    }

    #[test]
    fn with_no_level_there_is_none() {
        assert!(here(&App::new()).is_empty());
    }
}

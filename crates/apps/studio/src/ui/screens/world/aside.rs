//! Work on a level that is no tool's: its block-out, what Firefight and
//! Siege ask of it, its playtests, and what moves in the game that runs it. Each has a pane at the right while it
//! is in front, beside the tool in hand's.

use super::mode::Setup;
use super::{blockout, parts, physics};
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
    Blockout,
    Mode(MapMode),
    Playtest,
    Physics,
}

const ALL: [Aside; 5] = [Aside::Blockout, Aside::Mode(MapMode::Firefight), Aside::Mode(MapMode::Siege), Aside::Playtest, Aside::Physics];

impl Aside {
    pub(super) fn id(self) -> &'static str {
        match self {
            Aside::Blockout => blockout::ID,
            Aside::Mode(mode) => mode.word(),
            Aside::Playtest => "playtest",
            Aside::Physics => physics::ID,
        }
    }

    fn face(self) -> (&'static str, Icon) {
        match self {
            Aside::Blockout => ("Block-out", Icon::Ramp),
            Aside::Mode(MapMode::Firefight) => ("Firefight", Icon::Skull),
            Aside::Mode(MapMode::Siege) => ("Siege", Icon::Flag),
            Aside::Playtest => ("Playtest", Icon::Bot),
            Aside::Physics => ("Physics", Icon::Collide),
        }
    }

    fn tab(self) -> Option<LevelTab> {
        match self {
            Aside::Blockout | Aside::Physics => None,
            Aside::Mode(mode) => Some(mode.tab()),
            Aside::Playtest => Some(LevelTab::Playtest),
        }
    }

    fn here(self, app: &App) -> bool {
        match self {
            Aside::Blockout => blockout::holds(app),
            Aside::Physics => physics::holds(app),
            _ => self.tab().is_some_and(|tab| app.level_tab() == Some(tab)),
        }
    }

    pub(super) fn pane(self) -> Pane {
        let (words, icon) = self.face();
        Pane::new(self.id(), words, icon, Place::Right).size(size::RIGHT.0)
    }
}

/// Those that are in front, in the order of their tabs.
pub(super) fn here(app: &App) -> Vec<Aside> {
    ALL.into_iter().filter(|a| a.here(app)).collect()
}

/// What they keep between frames.
#[derive(Default)]
pub(super) struct Asides {
    blockout: blockout::Blockout,
    setup: Setup,
    physics: physics::Physics,
}

impl Asides {
    /// Draws the pane `id`, when it is one of these.
    pub(super) fn draw(&mut self, id: &str, cx: &mut Cx<'_, '_>) -> bool {
        let Some(aside) = ALL.into_iter().find(|a| a.id() == id) else { return false };
        // The block-out has its own way out: it is a mode, and its pane is
        // here for as long as that is on.
        if aside == Aside::Blockout {
            self.blockout.draw(cx);
            return true;
        }
        let ui = cx.ui;
        let room = cx.room;
        let mut leave = false;
        bar::pane_tools(ui, room[0], size::TOOL, |end| match end {
            bar::End::Left => bar::said(ui, &cx.app.session.map_name().map(str::to_owned).unwrap_or_default()),
            bar::End::Right => {
                let does = "Puts this pane and its marks away. What was set stays";
                leave = Tool::new("aside-leave", Icon::Close, "Done", does).show(ui);
            }
        });
        cx.room = [room[0], (room[1] - size::PANE_TOOLS).max(1.0)];
        match aside {
            Aside::Mode(mode) => self.setup.draw(cx, mode),
            Aside::Physics => self.physics.draw(cx),
            _ => parts::old(ui, "##old-playtest", cx.room, || {
                cx.studio.level_tool_body(ui, cx.app, cx.gpu, LevelTab::Playtest, cx.actions);
            }),
        }
        cx.room = room;
        if leave && aside == Aside::Physics {
            cx.app.physics_lab.open = false;
        } else if leave {
            cx.app.choose_level_tab(LevelTab::Outliner);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_has_a_pane_of_its_own() {
        let mut ids: Vec<&str> = ALL.iter().map(|a| a.id()).collect();
        ids.dedup();
        assert_eq!(ids, ["blockout", "firefight", "siege", "playtest", "physics"]);
    }

    #[test]
    fn with_no_level_there_is_none() {
        assert!(here(&App::new()).is_empty());
    }
}

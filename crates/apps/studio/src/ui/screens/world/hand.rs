//! What a tool of the World brings with it (docs/apps/studio/screens.md,
//! "The World's tools"): its options, its panes, its line of the status bar
//! and what it says of the thing it works on.
//!
//! To add one, implement [`Hand`], add it to [`all`] and give it a key in
//! `app::shortcuts::TABLE` with `Command::Take`. The strip shows the tools
//! of [`all`] alone, so one that is not written is not a dead button. In the
//! browser [`Away`] stands in for each that is native alone: it is off, and
//! `App::world_tool_off` says why.

use crate::app::App;
use crate::app::world_tool::WorldTool;
use crate::ui::kit::icon::Icon;
use crate::ui::shell::{Cx, Pane, Status};

pub(crate) trait Hand {
    fn tool(&self) -> WorldTool;

    fn icon(&self) -> Icon;

    fn name(&self) -> &'static str;

    /// What it does, in one sentence, for its tooltip.
    fn does(&self) -> &'static str;

    /// Its options, at the left of the bar over the picture. Draw them left
    /// to right with `kit::bar::next` and `kit::bar::gap`, and stop at
    /// `cx.room[0]`. The view and the light at the right are the World's.
    fn options(&mut self, cx: &mut Cx<'_, '_>) {
        let _ = cx;
    }

    /// The panes it has while it is in hand. The first one at the right is
    /// in front when it is taken. With none there, Properties is.
    fn panes(&self, app: &App) -> Vec<Pane> {
        let _ = app;
        Vec::new()
    }

    /// Pane `id`'s content, under its title.
    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        let _ = (id, cx);
    }

    /// The chip at the foot of the picture: a name, and what is said of it.
    fn facts(&self, app: &App) -> Option<(String, String)> {
        let _ = app;
        None
    }

    /// What the next press would do, and its cells of the status bar,
    /// before the World's own.
    fn status(&self, app: &App) -> Status;

    /// Cell `id` of its status was pressed.
    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        let _ = (id, cx);
    }

    /// Whether other ways of the same tool are behind its corner mark:
    /// [`Self::others`] draws them.
    fn has_others(&self) -> bool {
        false
    }

    /// The rows of its fly-out, as `kit::menu::MenuRow`s.
    fn others(&mut self, cx: &mut Cx<'_, '_>) {
        let _ = cx;
    }

    /// It came into the hand. The app's side is done
    /// (`App::take_world_tool`): this is for what the picture keeps.
    fn taken(&mut self, cx: &mut Cx<'_, '_>) {
        let _ = cx;
    }

    /// Another one came into the hand.
    fn put_away(&mut self, cx: &mut Cx<'_, '_>) {
        let _ = cx;
    }

    /// Each frame it is in hand, before the picture is drawn.
    fn frame(&mut self, cx: &mut Cx<'_, '_>) {
        let _ = cx;
    }
}

/// Every tool there is. The strip orders them by `WorldTool::ALL`.
pub(super) fn all() -> Vec<Box<dyn Hand>> {
    use super::{arrange, place};
    #[cfg(feature = "native")]
    use super::{building, events};
    let mut all: Vec<Box<dyn Hand>> = Vec::new();
    for tool in arrange::all() {
        all.push(Box::new(tool));
    }
    all.push(Box::new(place::Place::default()));
    #[cfg(feature = "native")]
    all.push(Box::new(place::Path));
    all.push(Box::new(place::Volume));
    all.push(Box::new(super::ground::Ground::default()));
    all.push(Box::new(super::paint::Paint::default()));
    all.push(Box::new(super::water::Water::default()));
    all.push(Box::new(super::sky::Sky::default()));
    all.push(Box::new(super::light::Light::default()));
    all.push(Box::new(super::squads::Squads::default()));
    #[cfg(feature = "native")]
    {
        all.push(Box::new(building::Building::default()));
        all.push(Box::new(super::geometry::Geometry::default()));
        all.push(Box::new(events::Events::default()));
    }
    #[cfg(not(feature = "native"))]
    for away in AWAY {
        all.push(Box::new(away));
    }
    all
}

/// A tool the browser does not have, as its button says it.
#[cfg(any(test, not(feature = "native")))]
#[derive(Clone, Copy)]
pub(super) struct Away {
    tool: WorldTool,
    icon: Icon,
    name: &'static str,
    does: &'static str,
}

/// The words are the native tools' own (`tests::the_browser_names_the_tools_it_lacks`).
#[cfg(any(test, not(feature = "native")))]
pub(super) const AWAY: [Away; 4] = [
    Away { tool: WorldTool::Path, icon: Icon::Path, name: "Path", does: "Lays things out along a line you draw on the ground" },
    Away { tool: WorldTool::Geometry, icon: Icon::Mesh, name: "Geometry", does: "Reshapes the level's own surface, and what players walk into with it" },
    Away { tool: WorldTool::Building, icon: Icon::Building, name: "Building", does: "Makes whole buildings, pulls them into shape and stands them in the level" },
    Away {
        tool: WorldTool::Event,
        icon: Icon::Event,
        name: "Event",
        does: "Makes something happen in a match: when a player enters an area, a squad spawns",
    },
];

#[cfg(any(test, not(feature = "native")))]
impl Hand for Away {
    fn tool(&self) -> WorldTool {
        self.tool
    }

    fn icon(&self) -> Icon {
        self.icon
    }

    fn name(&self) -> &'static str {
        self.name
    }

    fn does(&self) -> &'static str {
        self.does
    }

    /// It is never in hand.
    fn status(&self, _app: &App) -> Status {
        Status { hint: format!("{} is not in the browser.", self.name), cells: Vec::new() }
    }
}

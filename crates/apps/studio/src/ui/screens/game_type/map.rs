//! Map setup: what the level that is open has for this game type. Firefight
//! and Siege have the pane they have in the World (`world::mode`); the rest
//! place nothing of their own.

use crate::app::game_setup::{MapMode, SetupAction};
use crate::app::{Action, App};
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{size, space};
use crate::ui::screens::world::mode::{self, Setup};
use crate::ui::shell::Cx;

/// The mode whose places can be shown in the World as they are.
fn shown(app: &mut App) -> Option<MapMode> {
    let mode = app.game_type_info().map_mode;
    mode.filter(|_| app.map_mode_blocker().is_none())
}

/// What a game type with no map setup plays on.
#[cfg(feature = "native")]
const PLAYS_ON: &str = "It plays on the map's own spawns, which Forge sets";
#[cfg(not(feature = "native"))]
const PLAYS_ON: &str = "It plays on the map's own spawns";

/// What the button of a game type with no map setup says and does, when it
/// has one: Forge is h2studio's.
fn way_out(open: bool) -> Option<(&'static str, &'static str)> {
    if !open {
        return Some(("Open a level", "Lists the levels there are"));
    }
    cfg!(feature = "native").then_some(("Open Forge", "Sets the spawns of the level that is open"))
}

pub(super) fn tools(cx: &mut Cx<'_, '_>) {
    let Some(mode) = shown(cx.app) else { return };
    let does = "Goes to the level, with these places in the picture and this beside it";
    if Tool::new("rules-map-show", Icon::Level, "Show on the map", does).show(cx.ui) {
        cx.actions.push(Action::GameSetup(SetupAction::OpenMode(mode)));
    }
}

pub(super) fn draw(cx: &mut Cx<'_, '_>, setup: &mut Setup) {
    let (ui, room) = (cx.ui, cx.room);
    if let Some(mode) = cx.app.game_type_info().map_mode {
        // With no level the reason has the whole page. A form keeps to a
        // form's width.
        if cx.app.map_mode_blocker().is_none() {
            cx.room[0] = room[0].min(size::FORM_W + space::EDGE);
        }
        setup.draw(cx, mode);
        cx.room = room;
        return;
    }
    let words = format!("{} needs nothing of its own on a map", cx.app.rules.display_name());
    let open = cx.app.session.is_open();
    let key = if open { Bound::None } else { mode::levels_key() };
    let act = way_out(open).map(|(act, does)| (act, does, key));
    if feedback::empty_keyed(ui, "rules-map-none", Icon::Level, &words, PLAYS_ON, act, room) {
        if !open {
            return mode::to_levels(cx);
        }
        open_forge(cx);
    }
}

pub(super) fn open_forge(_cx: &mut Cx<'_, '_>) {
    #[cfg(feature = "native")]
    _cx.actions.push(Action::OpenForge);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_no_level_there_is_nothing_to_show_and_the_way_out_is_a_level() {
        assert_eq!(shown(&mut App::new()), None);
        assert_eq!(way_out(false).map(|(act, _)| act), Some("Open a level"));
        assert_eq!(way_out(true).map(|(act, _)| act), cfg!(feature = "native").then_some("Open Forge"));
    }
}

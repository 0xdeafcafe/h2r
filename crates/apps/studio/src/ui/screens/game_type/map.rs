//! Map setup: what the level that is open has for this game type. Firefight
//! and Siege have the pane they have in the World (`world::mode`); the rest
//! place nothing of their own.

use crate::app::game_setup::{MapMode, SetupAction};
use crate::app::{Action, App};
use crate::ui::content_rows::Row as Go;
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tokens::{size, space};
use crate::ui::screens::world::mode::Setup;
use crate::ui::shell::Cx;

/// The mode whose places can be shown in the World as they are.
fn shown(app: &mut App) -> Option<MapMode> {
    let mode = app.game_type_info().map_mode;
    mode.filter(|_| app.map_mode_blocker().is_none())
}

/// What the button of a game type with no map setup says and does.
fn way_out(open: bool) -> (&'static str, &'static str) {
    if open { ("Open Forge", "Sets the spawns of the level that is open") } else { ("Open a level", "Lists the levels there are") }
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
    let hint = "It plays on the map's own spawns, which Forge sets";
    if feedback::empty(ui, "rules-map-none", Icon::Level, &words, hint, Some(way_out(open)), room) {
        cx.actions.push(if open { Action::OpenForge } else { Action::Row(Go::Maps) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_no_level_there_is_nothing_to_show_and_the_way_out_is_a_level() {
        assert_eq!(shown(&mut App::new()), None);
        assert_eq!(way_out(false).0, "Open a level");
        assert_eq!(way_out(true).0, "Open Forge");
    }
}

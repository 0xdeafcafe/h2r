//! Map setup: what the level that is open has for this game type. Firefight
//! and Siege have the pane they have in the World (`world::mode`); the rest
//! place nothing of their own. The browser places neither.

#[cfg(feature = "native")]
use crate::app::game_setup::{MapMode, SetupAction};
#[cfg(feature = "native")]
use crate::app::shortcuts::Command;
#[cfg(feature = "native")]
use crate::app::{Action, App};
#[cfg(feature = "native")]
use crate::ui::content_rows::Row as Go;
#[cfg(feature = "native")]
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
#[cfg(feature = "native")]
use crate::ui::kit::tips::Bound;
#[cfg(feature = "native")]
use crate::ui::kit::tokens::{size, space};
#[cfg(feature = "native")]
use crate::ui::screens::world::mode::Setup;
use crate::ui::shell::Cx;

/// The mode whose places can be shown in the World as they are.
#[cfg(feature = "native")]
fn shown(app: &mut App) -> Option<MapMode> {
    let mode = app.game_type_info().map_mode;
    mode.filter(|_| app.map_mode_blocker().is_none())
}

/// What the button of a game type with no map setup says and does.
#[cfg(feature = "native")]
fn way_out(open: bool) -> (&'static str, &'static str) {
    if open { ("Open Forge", "Sets the spawns of the level that is open") } else { ("Open a level", "Lists the levels there are") }
}

#[cfg(feature = "native")]
pub(super) fn tools(cx: &mut Cx<'_, '_>) {
    let Some(mode) = shown(cx.app) else { return };
    let does = "Goes to the level, with these places in the picture and this beside it";
    if Tool::new("rules-map-show", Icon::Level, "Show on the map", does).show(cx.ui) {
        cx.actions.push(Action::GameSetup(SetupAction::OpenMode(mode)));
    }
}

#[cfg(feature = "native")]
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
    let (act, does) = way_out(open);
    let key = if open { Bound::None } else { Bound::Shell(Command::Row("maps")) };
    if feedback::empty_keyed(ui, "rules-map-none", Icon::Level, &words, hint, Some((act, does, key)), room) {
        cx.actions.push(if open { Action::OpenForge } else { Action::Row(Go::Maps) });
    }
}

#[cfg(not(feature = "native"))]
pub(super) fn draw(cx: &mut Cx<'_, '_>) {
    let (words, hint) = match cx.app.game_type_info().map_mode {
        Some(mode) => (format!("Not in the browser: the places of {} on a map", mode.label()), "h2studio sets them, and saves them with the map"),
        None => (format!("{} needs nothing of its own on a map", cx.app.rules.display_name()), "It plays on the map's own spawns"),
    };
    feedback::empty(cx.ui, "rules-map-none", Icon::Level, &words, hint, None, cx.room);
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

//! The level's tools that have no place of their own in the World yet, as
//! the panel beside it had them: the pane **More tools**. A tool leaves
//! this list with the commit that gives it its options and its pane, and
//! the file goes with the last one.

use geometry_edit::TargetKind;

use super::parts;
use crate::app::App;
use crate::app::level_tab::LevelTab;
use crate::theme;
use crate::ui::kit::button::Button;
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{bar, feedback};
use crate::ui::shell::{Cx, Pane, Place};
use crate::ui::{Studio, areas, modeling, toolbar};
use crate::viewport::mesh_tool::mesh_target;

pub(super) const ID: &str = "tools";

const TABS: [LevelTab; 3] = [LevelTab::Firefight, LevelTab::Siege, LevelTab::Playtest];

pub(super) fn pane() -> Pane {
    Pane::new(ID, "More tools", Icon::Settings, Place::Right).size(size::RIGHT.0)
}

/// Whether what is in front is only here.
pub(super) fn holds(app: &App) -> bool {
    // An area of the level is the Geometry tool's, a model's mesh is not.
    let mesh = mesh_target(&app.modeling).is_some_and(|t| !matches!(t.kind, TargetKind::Cluster | TargetKind::InstanceDef));
    app.level_tab().is_some_and(|tab| TABS.contains(&tab)) || Studio::world_blockout(app).is_some() || mesh
}

pub(super) fn draw(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let [w, h] = cx.room;
    let [x, y] = ui.cursor_screen_pos();
    let tab = cx.app.level_tab().filter(|tab| TABS.contains(tab));
    bar::ground(ui, w, size::PANE_TOOLS);
    let shown = tab.map_or("Pick a tool", LevelTab::label);
    let tip = Tip::new("Tool", "The tools that have no key of their own yet");
    Combo::new("old-tool", tip, shown, w - 2.0 * space::ICON).bar().list(ui, || {
        for other in TABS {
            if MenuRow::new(&format!("old-{}", other.id()), other.label()).radio(tab == Some(other)).show(ui) {
                cx.app.choose_level_tab(other);
            }
        }
    });
    ui.set_cursor_screen_pos([x, y + size::PANE_TOOLS]);
    let room = [w, (h - size::PANE_TOOLS).max(1.0)];
    if !cx.app.session.is_open() {
        feedback::empty(ui, "old-empty", Icon::Settings, "No level is open", "Open one to work on it", None, room);
        return;
    }
    parts::old(ui, "##old-tools", room, || {
        picture_tools(cx, x + w - theme::STRIP_INSET_X);
        if let Some((kind, rest)) = Studio::world_blockout(cx.app) {
            cx.studio.world_blockout_body(ui, cx.app, &kind, &rest);
        } else if let Some(tab) = tab {
            cx.studio.level_tool_body(ui, cx.app, cx.gpu, tab, cx.actions);
        }
    });
}

/// The bar the picture had, folded into its More list: Forge, block-out and
/// the parts of the level that are drawn.
fn picture_tools(cx: &mut Cx<'_, '_>, right: f32) {
    let ui = cx.ui;
    let studio = &mut *cx.studio;
    studio.more_asked = toolbar::draw(ui, cx.app, &mut studio.viewport, cx.actions, &mut studio.hint, right, true);
    if !cx.app.blockout.on {
        modeling::viewport_tools(ui, cx.app, &mut studio.viewport, cx.actions);
    }
    let list = "##old-areas";
    let pressed = Button::new("old-areas-open", "Areas drawn", "Picks which parts of the level the picture draws").show(ui);
    if std::mem::take(&mut studio.more_asked.bsps) || pressed {
        menu::open_below(ui, list, false);
    }
    if let Some(_list) = menu::popup(ui, list) {
        areas::bsp_list(ui, cx.app, &mut studio.viewport, cx.actions);
    }
}

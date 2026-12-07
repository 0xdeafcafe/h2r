//! The Geometry tool's strip (docs/apps/studio/bsp-editing.md): above the
//! Modeling tools of the open area, one row of icons (done editing; Undo,
//! Redo, Save; Keep collision in step, Select coplanar; the collision
//! view), then badges only for what stands out: collision behind the
//! edit, faces that need a rebake with a link to the Environment tool's
//! Bake, and why a save is refused. Every control is a `BspAction`,
//! `ModelAction` or `UndoDoc` the agent API also sends.

use dear_imgui_rs::Ui;
use geometry_edit::mesh_edit::SelectMode;
use geometry_edit::{CollisionState, Target};

use crate::app::bsp_edit::{BspAction, BspStatus};
use crate::app::geometry_kind::{CollisionView, GeometryKind};
use crate::app::level_tab::LevelTab;
use crate::app::modeling::ModelAction;
use crate::app::{Action, App, Doc};
use crate::theme;
use crate::theme::tool_glyph::ToolGlyph;

use super::controls::{self, Mark, ToolItem};

/// The collision line: where the level collision stands against the
/// render surface.
pub fn collision_line(s: &BspStatus) -> String {
    match s.collision {
        CollisionState::File => "Collision: as the file holds it".to_owned(),
        CollisionState::InStep { removed, added } => {
            format!("Collision: rebuilt with the edit ({removed} surfaces out, {added} in)")
        }
        CollisionState::Pending => "Collision: rebuilt when the drag ends".to_owned(),
        CollisionState::Stale if s.keep_collision => {
            "Collision: behind the edit; the next edit rebuilds it".to_owned()
        }
        CollisionState::Stale => "Collision: stale, players collide with the old surface".to_owned(),
    }
}

/// The rebake note, when faces need one.
pub fn rebake_line(s: &BspStatus) -> Option<String> {
    (s.lightmap_stale > 0).then(|| {
        let faces = if s.lightmap_stale == 1 { "face" } else { "faces" };
        format!("Needs rebake: {} {faces} lit by the old surface", s.lightmap_stale)
    })
}

/// The geometry kind of what is picked, as its badge, and the collision
/// view beside it.
fn kind_row(ui: &Ui, app: &App, kind: GeometryKind, actions: &mut Vec<Action>) {
    controls::mark_badge(ui, kind.mark(), kind.label(), kind.badge());
    ui.set_item_tooltip(kind.about());
    ui.same_line();
    collision_view(ui, app, actions);
}

/// The collision view as an icon switch: the render mesh alone,
/// collision over it, or collision alone.
fn collision_view(ui: &Ui, app: &App, actions: &mut Vec<Action>) {
    let view = app.collision_view();
    let at = CollisionView::ALL.iter().position(|v| *v == view).unwrap_or(0);
    let items: Vec<(Mark, &str)> = CollisionView::ALL.iter().map(|v| (v.mark(), v.tip())).collect();
    if let Some(i) = controls::icon_segmented(ui, "bsp-collision-view", &items, at) {
        actions.push(Action::Bsp(BspAction::CollisionView(CollisionView::ALL[i])));
    }
}

/// An area picked but not in edit mode: the verb that opens it.
pub fn closed(ui: &Ui, app: &App, t: Target, local: bool, actions: &mut Vec<Action>) {
    kind_row(ui, app, app.geometry_kind(t), actions);
    if controls::primary_action_off(ui, "Edit geometry", "bsp-edit-open", None) {
        actions.push(Action::Bsp(BspAction::Open(t)));
    }
    ui.text_disabled("Or click the level in the World.");
    if !local {
        ui.text_disabled("In a shared cache: shown, not saved.");
    }
}

/// Why Select coplanar is off for the open area.
fn coplanar_off(s: &BspStatus) -> Option<&'static str> {
    (s.mode != SelectMode::Face || s.selected == 0).then_some("Select a face first")
}

/// The strip's Save tooltip: where the save goes, in one line.
fn save_tip(to: &str) -> String {
    controls::tooltip(&format!("Save to {to}"))
}

/// The open area's strip, above its Modeling tools: leave edit mode;
/// Undo, Redo and Save; Keep collision in step and Select coplanar; and
/// the collision view. Under it, only what stands out: collision behind
/// the edit, faces that need a rebake, a refused save. The select mode,
/// the geometry's kind and every mesh tool are the Modeling panel's
/// (`ui::modeling::tools::panel`), drawn once, below.
pub fn rows(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    let Some(s) = app.bsp_status() else {
        return;
    };
    let t = s.target;
    let (can_undo, can_redo) = app.doc_can(Doc::Map);
    let refusal = s.save_refusal.clone();
    let keep = app.bsp.keep_collision;
    let leave = [ToolItem::new(Mark::Font(theme::icon::CHECK), "bsp-leave", controls::tip_with_key("Done editing", Some("Tab")))];
    let history = [
        ToolItem::new(Mark::Font(theme::icon::UNDO), "bsp-undo", "Undo").off((!can_undo).then_some("Nothing to undo")),
        ToolItem::new(Mark::Font(theme::icon::REDO), "bsp-redo", "Redo").off((!can_redo).then_some("Nothing to redo")),
        ToolItem::new(Mark::Font(theme::icon::SAVE), "bsp-save", save_tip(&app.write_target_name())).off(refusal.as_deref()),
    ];
    let surface = [
        ToolItem::new(Mark::Drawn(ToolGlyph::InStep), "bsp-keep-collision", "Keep collision in step: rebuild it with every edit").on(keep),
        ToolItem::new(Mark::Drawn(ToolGlyph::Coplanar), "bsp-coplanar", "Select coplanar: grow the faces to their plane").off(coplanar_off(&s)),
    ];
    match controls::icon_toolbar(ui, &[leave.as_slice(), history.as_slice(), surface.as_slice()]) {
        Some((0, _)) => actions.push(Action::Model(ModelAction::Close(t))),
        Some((1, 0)) => actions.push(Action::UndoDoc(Doc::Map)),
        Some((1, 1)) => actions.push(Action::RedoDoc(Doc::Map)),
        Some((1, _)) => actions.push(Action::Bsp(BspAction::Save { package: None })),
        Some((_, 0)) => actions.push(Action::Bsp(BspAction::KeepCollision(!keep))),
        Some(_) => actions.push(Action::Bsp(BspAction::SelectCoplanar)),
        None => {}
    }
    controls::strip_rule(ui);
    collision_view(ui, app, actions);

    // What stands out, as badges; the whole line is the badge's tooltip.
    let behind = s.collision == CollisionState::Stale;
    if behind {
        controls::mark_badge(ui, Mark::Font(theme::icon::ALERT_TRIANGLE), "Collision behind", theme::WARN);
        ui.set_item_tooltip(collision_line(&s));
    }
    if let Some(line) = rebake_line(&s) {
        if behind {
            ui.same_line();
        }
        controls::mark_badge(ui, Mark::Drawn(ToolGlyph::Sun), "Needs rebake", theme::WARN);
        ui.set_item_tooltip(&line);
        ui.same_line();
        if controls::icon_tool(ui, &ToolItem::new(Mark::Font(theme::icon::ZAP), "bsp-open-bake", "Bake in Environment")) {
            open_light_lens(app);
        }
    }
    if let Some(why) = &refusal
        && why != crate::app::bsp_edit::NOTHING_TO_SAVE
    {
        ui.text_wrapped(format!("Save refused: {why}"));
    }
}

/// The Map home's Environment tool, where Bake is.
pub(super) fn open_light_lens(app: &mut App) {
    app.choose_level_tab(LevelTab::Environment);
}

#[cfg(test)]
mod tests {
    use super::*;
    use geometry_edit::TargetKind;

    fn status(collision: CollisionState, keep: bool, stale: usize) -> BspStatus {
        BspStatus {
            target: Target::new(TargetKind::Cluster, map::TagId(4), 0),
            label: "Cluster 0".into(),
            local: true,
            mode: SelectMode::Face,
            selected: 1,
            verts: 4,
            faces: 2,
            ops: 1,
            collision,
            keep_collision: keep,
            lightmap_stale: stale,
            class: "in_place",
            save_refusal: None,
        }
    }

    #[test]
    fn the_lines_say_where_collision_and_light_stand() {
        let s = status(CollisionState::InStep { removed: 2, added: 3 }, true, 1);
        assert_eq!(collision_line(&s), "Collision: rebuilt with the edit (2 surfaces out, 3 in)");
        assert_eq!(rebake_line(&s).unwrap(), "Needs rebake: 1 face lit by the old surface");
        let s = status(CollisionState::Stale, false, 0);
        assert!(collision_line(&s).contains("stale"));
        assert_eq!(rebake_line(&s), None);
    }

    #[test]
    fn coplanar_needs_a_selected_face() {
        let mut s = status(CollisionState::File, true, 0);
        assert_eq!(coplanar_off(&s), None);
        s.selected = 0;
        assert!(coplanar_off(&s).is_some());
        s.selected = 1;
        s.mode = SelectMode::Edge;
        assert!(coplanar_off(&s).is_some());
    }

    #[test]
    fn the_save_tooltip_stays_one_short_line() {
        assert_eq!(save_tip("scratch"), "Save to scratch");
        assert!(save_tip(&"x".repeat(200)).chars().count() <= controls::TOOLTIP_MAX);
    }

    #[test]
    fn the_bake_link_opens_the_light_lens() {
        let temp = crate::app::map_cards_tests::Temp::new("bsp-bake-link");
        let mut app = App::new();
        app.set_data_root(temp.0.join("data"));
        let path = temp.0.join("invented.map");
        std::fs::write(&path, scenario_edit::fixture::fixture()).unwrap();
        app.dispatch(Action::OpenSource(path));
        open_light_lens(&mut app);
        assert_eq!(app.level_tab(), Some(LevelTab::Environment));
    }
}

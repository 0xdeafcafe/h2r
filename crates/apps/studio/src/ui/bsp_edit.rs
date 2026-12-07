//! The BSP tab's editing rows (docs/apps/studio/bsp-editing.md): above the
//! Modeling tools of the open area, the select mode, Select coplanar,
//! Keep collision in step with where the collision stands, the rebake
//! note with a link to the Environment tool Bake, Undo, Redo and Save with why a
//! save is refused. Every control is a `BspAction`, `ModelAction` or
//! `UndoDoc` the agent API also sends.

use dear_imgui_rs::Ui;
use geometry_edit::mesh_edit::{MeshOp, SelectMode};
use geometry_edit::{CollisionState, Target};

use crate::app::bsp_edit::{BspAction, BspStatus};
use crate::app::geometry_kind::{CollisionView, GeometryKind};
use crate::app::level_tab::LevelTab;
use crate::app::modeling;
use crate::app::{Action, App, Doc};
use crate::theme;

use super::controls;

const MODES: [(&str, SelectMode); 3] = [("Vertex", SelectMode::Vert), ("Edge", SelectMode::Edge), ("Face", SelectMode::Face)];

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
/// view beside it: the render mesh alone, collision over it, or
/// collision alone.
fn kind_row(ui: &Ui, app: &App, kind: GeometryKind, actions: &mut Vec<Action>) {
    controls::mark_badge(ui, kind.mark(), kind.label(), kind.badge());
    ui.set_item_tooltip(kind.about());
    ui.same_line();
    let view = app.collision_view();
    let at = CollisionView::ALL.iter().position(|v| *v == view).unwrap_or(0);
    let items: Vec<(controls::Mark, &str)> = CollisionView::ALL.iter().map(|v| (v.mark(), v.tip())).collect();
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

/// The rows for the open area.
pub fn rows(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    let Some(s) = app.bsp_status() else {
        return;
    };
    let t = s.target;
    kind_row(ui, app, s.geometry(), actions);
    let mode = MODES.iter().position(|m| m.1 == s.mode).unwrap_or(2);
    let names: Vec<&str> = MODES.iter().map(|m| m.0).collect();
    if let Some(i) = controls::segmented(ui, &names, "bsp-mode", mode)
        && i != mode
    {
        actions.extend(modeling::step(t, vec![MeshOp::Mode { mode: MODES[i].1 }]));
    }
    ui.same_line();
    let no_face = (s.mode != SelectMode::Face || s.selected == 0).then_some("Select a face first");
    if controls::action_off(ui, "Select coplanar", "bsp-coplanar", no_face) {
        actions.push(Action::Bsp(BspAction::SelectCoplanar));
    }
    ui.text_disabled(format!("{} selected · {} vertices · {} faces", s.selected, s.verts, s.faces));

    let mut keep = app.bsp.keep_collision;
    if theme::checkbox(ui, "Keep collision in step##bsp-keep-collision", &mut keep) {
        actions.push(Action::Bsp(BspAction::KeepCollision(keep)));
    }
    if ui.is_item_hovered() {
        ui.set_item_tooltip("Rebuild the level collision with every edit");
    }
    ui.text_wrapped(collision_line(&s));

    if let Some(line) = rebake_line(&s) {
        ui.text_wrapped(&line);
        if controls::action(ui, "Bake in Environment", "bsp-open-bake") {
            open_light_lens(app);
        }
    }

    let (can_undo, can_redo) = app.doc_can(Doc::Map);
    if controls::action_off(ui, "Undo", "bsp-undo", (!can_undo).then_some("Nothing to undo")) {
        actions.push(Action::UndoDoc(Doc::Map));
    }
    ui.same_line();
    if controls::action_off(ui, "Redo", "bsp-redo", (!can_redo).then_some("Nothing to redo")) {
        actions.push(Action::RedoDoc(Doc::Map));
    }
    ui.same_line();
    let to = app.write_target_name();
    let refusal = s.save_refusal.clone();
    if controls::primary_action_off(ui, &format!("Save to {to}"), "bsp-save", refusal.as_deref()) {
        actions.push(Action::Bsp(BspAction::Save { package: None }));
    }
    if let Some(why) = &refusal
        && why != crate::app::bsp_edit::NOTHING_TO_SAVE
    {
        ui.text_wrapped(format!("Save refused: {why}"));
    }
    ui.separator();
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

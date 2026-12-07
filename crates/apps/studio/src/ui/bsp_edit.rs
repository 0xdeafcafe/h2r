//! The BSP tab's editing rows (docs/apps/studio/bsp-editing.md): above the
//! Modeling tools of the open area, the select mode, Select coplanar,
//! Keep collision in step with where the collision stands, the rebake
//! note with a link to the Environment tool Bake, Undo, Redo and Save with why a
//! save is refused. Every control is a `BspAction`, `ModelAction` or
//! `UndoDoc` the agent API also sends.

use dear_imgui_rs::Ui;
use geometry_edit::mesh_edit::{MeshOp, SelectMode};
use geometry_edit::{CollisionState, SnipKind, Target, move_matrix};

use crate::app::bsp_edit::{BspAction, BspStatus};
use crate::app::bsp_surgery::SurgeryAction;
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

/// An area picked but not in edit mode: the verb that opens it.
pub fn closed(ui: &Ui, t: Target, local: bool, actions: &mut Vec<Action>) {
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

    surgery_rows(ui, app, &s, actions);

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

/// BSP surgery's rows (docs/apps/studio/bsp-surgery.md): the Sealed
/// read-out with Show open edges, Select connected with where it stops,
/// Snip to instance and Snip in structure, the move and turn fields with
/// Move and Copy (on the picked instance, else the selected piece), and the
/// snipped instances to pick from.
fn surgery_rows(ui: &Ui, app: &mut App, s: &BspStatus, actions: &mut Vec<Action>) {
    let act = |a: SurgeryAction| Action::Bsp(BspAction::Surgery(a));
    theme::group_header(ui, "Surgery");
    if let Some(seal) = app.seal_status() {
        let colour = (!seal.seal.is_sealed()).then_some(theme::WARN);
        controls::readout(ui, &seal.line(), colour);
        ui.same_line();
        let mut show = app.surgery.show_open_edges;
        if controls::toggle(ui, "Show open edges", "bsp-show-open-edges", &mut show) {
            actions.push(act(SurgeryAction::ShowOpenEdges(show)));
        }
        if let Some(refused) = &seal.refused {
            controls::readout(
                ui,
                &format!(
                    "Refused: it would open {} and make {} non-manifold edges (drawn in red)",
                    refused.open.len(),
                    refused.non_manifold.len()
                ),
                Some(theme::ERROR),
            );
        }
    }

    let no_face = (s.mode != SelectMode::Face || s.selected == 0).then_some("Select a face of the piece first");
    if controls::action_off(ui, "Select connected", "bsp-connected", no_face) {
        actions.push(act(SurgeryAction::SelectConnected));
    }
    ui.same_line();
    let c = &mut app.surgery.connected;
    let mut stop = c.angle.is_some();
    if theme::checkbox(ui, "Stop at##bsp-connected-stop", &mut stop) {
        c.angle = stop.then_some(60.0);
    }
    if let Some(angle) = c.angle.as_mut() {
        ui.same_line();
        theme::number_f32(ui, "##bsp-connected-angle", angle, 56.0, 1.0, 0);
        *angle = angle.clamp(0.0, 180.0);
        ui.same_line();
        ui.text_disabled("degrees");
    }
    ui.same_line();
    theme::checkbox(ui, "Stop at material##bsp-connected-material", &mut c.material);

    let no_piece = (s.selected == 0 || s.mode != SelectMode::Face).then_some("Select the piece's faces first");
    if controls::action_off(ui, "Snip to instance", "bsp-snip-instance", no_piece) {
        actions.push(act(SurgeryAction::Snip { to: SnipKind::Instance, matrix: identity() }));
    }
    if ui.is_item_hovered() {
        ui.set_item_tooltip("Make the piece instanced geometry where it stands and cap the hole");
    }
    ui.same_line();
    let matrix = move_matrix(app.surgery.translate, app.surgery.rotate);
    if controls::action_off(ui, "Snip in structure", "bsp-snip-structure", no_piece) {
        actions.push(act(SurgeryAction::Snip { to: SnipKind::Structure { copy: false }, matrix }));
    }
    if ui.is_item_hovered() {
        ui.set_item_tooltip("Move the piece by the fields below within the structure, capping its foot and the hole");
    }

    theme::number_row_f32(ui, "##bsp-surgery-move", &mut app.surgery.translate, 180.0, 0.05, 2, true);
    ui.same_line();
    ui.text_disabled("Move");
    theme::number_f32(ui, "##bsp-surgery-turn", &mut app.surgery.rotate, 56.0, 1.0, 0);
    ui.same_line();
    ui.text_disabled("Rotate (degrees)");
    let target = app.surgery.instance;
    let off = match target {
        Some(_) => None,
        None => no_piece,
    };
    for (label, id, copy) in [("Move", "bsp-surgery-move-go", false), ("Copy", "bsp-surgery-copy", true)] {
        if controls::action_off(ui, label, id, off) {
            actions.push(act(match target {
                Some((definition, placement)) => SurgeryAction::Place { definition, placement, matrix, copy },
                None => SurgeryAction::Snip { to: SnipKind::Structure { copy }, matrix },
            }));
        }
        ui.same_line();
    }
    ui.text_disabled(match target {
        Some((d, p)) => format!("instance {d}, placement {p}"),
        None => "the selected piece (Alt-drag the gizmo copies it)".to_owned(),
    });

    let snipped: Vec<(usize, usize)> = app
        .modeling
        .session
        .snipped()
        .iter()
        .enumerate()
        .flat_map(|(d, s)| (0..s.placements.len()).map(move |p| (d, p)))
        .collect();
    for (d, p) in snipped {
        let picked = target == Some((d, p));
        if ui.selectable_config(format!("Instance {d} · placement {p}##bsp-instance-{d}-{p}")).selected(picked).build() {
            actions.push(act(SurgeryAction::PickInstance((!picked).then_some((d, p)))));
        }
    }
}

fn identity() -> [[f32; 4]; 3] {
    move_matrix([0.0; 3], 0.0)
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

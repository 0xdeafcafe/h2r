//! Edit mode's tool panel (docs/tools/mesh-edit/modeling.md, "The tools in the
//! window"): the selection mode, the selection commands, each op with
//! its parameters and its key, the clean-up ops (retopo, simplify,
//! unwrap and a model section's lower LODs), the overlays, and the last
//! op to apply again with other parameters. A button applies what its key does in
//! the viewport, through `app::mesh_tool::key_ops`.

use dear_imgui_rs::Ui;
use geometry_edit::mesh_edit::{DeleteWhat, MergeAt, Mesh, MeshOp, SelectMode};
use geometry_edit::{DEFAULT_LOD_RATIOS, Target, TargetKind};

use crate::app::Action;
use crate::theme;
use crate::app::mesh_tool::{self, Dispatch, MeshTool, ToolKey};
use crate::app::modeling::{self as model, ModelAction};

/// A command's button: its name with its key, applying what the key does
/// with the panel's parameters.
fn command(ui: &Ui, name: &str, key: ToolKey, tool: &MeshTool, mesh: &Mesh, t: Target, actions: &mut Vec<Action>) {
    let label = match mesh_tool::chord_of(key) {
        Some(chord) => format!("{name} ({})##mesh-tool-{key:?}", chord.label()),
        None => format!("{name}##mesh-tool-{key:?}"),
    };
    if ui.button(&label)
        && let Ok(Dispatch::Ops(ops)) = mesh_tool::key_ops(key, &tool.params, mesh, None)
    {
        actions.extend(model::step(t, ops));
    }
}

/// A number field; whether it changed to a finite value.
fn float(ui: &Ui, label: &str, v: &mut f32) -> bool {
    let mut x = *v;
    if ui.input_float(label, &mut x) && x.is_finite() && x != *v {
        *v = x;
        return true;
    }
    false
}

/// A count field, 1 to 64.
fn count(ui: &Ui, label: &str, v: &mut u32) -> bool {
    let mut x = *v as i32;
    if ui.input_int(label, &mut x) {
        let x = x.clamp(1, 64) as u32;
        if x != *v {
            *v = x;
            return true;
        }
    }
    false
}

/// A face budget field, 4 to the remesh's limit.
fn budget(ui: &Ui, label: &str, v: &mut u32) -> bool {
    let mut x = i32::try_from(*v).unwrap_or(i32::MAX);
    if ui.input_int(label, &mut x) {
        let x = x.clamp(4, geometry_edit::mesh_edit::MAX_REMESH_FACES as i32) as u32;
        if x != *v {
            *v = x;
            return true;
        }
    }
    false
}

/// `op` on the selected faces, or on every face when none is selected.
fn on_faces(mesh: &Mesh, op: MeshOp) -> Vec<MeshOp> {
    if mesh.selection().faces().any(|f| mesh.is_face(f)) {
        vec![op]
    } else {
        vec![MeshOp::Mode { mode: SelectMode::Face }, MeshOp::SelectAll, op]
    }
}

/// The clean-up ops: retopo, simplify and unwrap on the selected faces
/// (or all), and for a model section its lower levels of detail filled.
fn clean_up(ui: &Ui, tool: &mut MeshTool, mesh: &Mesh, t: Target, actions: &mut Vec<Action>) {
    ui.separator();
    ui.text("Clean up");
    ui.text_disabled("On the selected faces, or every face when none is selected.");
    let p = &mut tool.params;
    budget(ui, "Face budget##mesh-retopo-faces", &mut p.retopo_faces);
    if float(ui, "Sharp above (degrees)##mesh-retopo-sharp", &mut p.retopo_sharp) {
        p.retopo_sharp = p.retopo_sharp.clamp(1.0, 180.0);
    }
    if ui.button("Retopo##mesh-retopo") {
        let op = MeshOp::Remesh { edge_length: None, faces: Some(p.retopo_faces), sharp: p.retopo_sharp, iterations: 5 };
        actions.extend(model::step(t, on_faces(mesh, op)));
    }
    if float(ui, "Keep (0 to 1)##mesh-simplify-ratio", &mut p.simplify_ratio) {
        p.simplify_ratio = p.simplify_ratio.clamp(0.01, 1.0);
    }
    if ui.button("Simplify##mesh-simplify") {
        let op = MeshOp::Simplify { ratio: Some(p.simplify_ratio), faces: None };
        actions.extend(model::step(t, on_faces(mesh, op)));
    }
    if float(ui, "Chart angle (degrees)##mesh-unwrap-angle", &mut p.unwrap_angle) {
        p.unwrap_angle = p.unwrap_angle.clamp(1.0, 180.0);
    }
    if float(ui, "Chart margin##mesh-unwrap-margin", &mut p.unwrap_margin) {
        p.unwrap_margin = p.unwrap_margin.clamp(0.0, 0.2);
    }
    if ui.button("Unwrap UVs##mesh-unwrap") {
        let op = MeshOp::UvUnwrap { angle: p.unwrap_angle, margin: p.unwrap_margin };
        actions.extend(model::step(t, on_faces(mesh, op)));
    }
    if t.kind == TargetKind::ModeSection {
        if ui.button("Fill lower LODs##mesh-auto-lods") {
            actions.push(Action::Model(ModelAction::Seal));
            actions.push(Action::Model(ModelAction::AutoLowerLods { target: t, ratios: DEFAULT_LOD_RATIOS.to_vec() }));
        }
        ui.same_line();
        ui.text_disabled("each lower level's section: this one simplified, half the level above");
    }
}

const MERGE_AT: [(MergeAt, &str); 3] = [
    (MergeAt::Center, "Centre"),
    (MergeAt::First, "First"),
    (MergeAt::Last, "Last"),
];

/// Where a merge goes: a picker.
fn merge_at(ui: &Ui, label: &str, at: &mut MergeAt) -> bool {
    let shown = MERGE_AT.iter().find(|(a, _)| *a == *at).map_or("Cursor", |(_, n)| *n);
    let mut changed = false;
    let (text, id) = label.split_once("##").unwrap_or((label, label));
    ui.text(text);
    ui.same_line();
    if let Some(_c) = theme::combo(ui, &format!("##{id}"), shown, 160.0) {
        for (option, name) in MERGE_AT {
            if ui.selectable_config(name).selected(option == *at).build() && option != *at {
                *at = option;
                changed = true;
            }
        }
    }
    changed
}

const DELETE: [(DeleteWhat, &str); 4] = [
    (DeleteWhat::Faces, "Faces"),
    (DeleteWhat::Edges, "Edges"),
    (DeleteWhat::Verts, "Vertices"),
    (DeleteWhat::OnlyFaces, "Only faces"),
];

fn delete_name(what: DeleteWhat) -> &'static str {
    DELETE.iter().find(|(w, _)| *w == what).map_or("Faces", |(_, n)| *n)
}

pub(super) fn viewport_row(ui: &Ui, mesh: &Mesh) -> Option<ToolKey> {
    use crate::ui::controls;

    let mut command = None;
    let selection = mesh.selection();
    for (index, (label, mode, key)) in [
        ("Vertices", SelectMode::Vert, ToolKey::Vert),
        ("Edges", SelectMode::Edge, ToolKey::Edge),
        ("Faces", SelectMode::Face, ToolKey::Face),
    ].into_iter().enumerate() {
        if index > 0 {
            controls::same_line_if_fits(ui, label);
        }
        if controls::tab(ui, label, &format!("viewport-mesh-{mode:?}"), selection.mode() == mode)
            && selection.mode() != mode
        {
            command = Some(key);
        }
    }
    let edges = selection.edges().next().is_some();
    let faces = selection.faces().next().is_some();
    for (label, key, reason) in [
        ("Loop cut", ToolKey::LoopCut, (!edges).then_some("Select the edge to cut through")),
        ("Extrude", ToolKey::Extrude, (!(edges || faces)).then_some("Select an edge or face to extrude")),
        ("Inset", ToolKey::Inset, (!faces).then_some("Select a face to inset")),
        ("Bevel", ToolKey::Bevel, (!edges).then_some("Select an edge to bevel")),
    ] {
        controls::same_line_if_fits(ui, label);
        if controls::action_off(ui, label, &format!("viewport-mesh-{key:?}"), reason) {
            command = Some(key);
        }
    }
    command
}

/// The panel for `mesh`, the open mesh of `t`, with the session at `rev`.
pub(super) fn panel(ui: &Ui, tool: &mut MeshTool, mesh: &Mesh, t: Target, rev: u64, actions: &mut Vec<Action>) {
    let mode = mesh.selection().mode();
    let modes = [
        ("Vertex (1)##mesh-mode-vert", ToolKey::Vert, SelectMode::Vert),
        ("Edge (2)##mesh-mode-edge", ToolKey::Edge, SelectMode::Edge),
        ("Face (3)##mesh-mode-face", ToolKey::Face, SelectMode::Face),
    ];
    for (i, (name, key, m)) in modes.into_iter().enumerate() {
        if i > 0 {
            ui.same_line();
        }
        if ui.radio_button(name, mode == m)
            && mode != m
            && let Ok(Dispatch::Ops(ops)) = mesh_tool::key_ops(key, &tool.params, mesh, None)
        {
            actions.extend(model::step(t, ops));
        }
    }
    command(ui, "All", ToolKey::All, tool, mesh, t, actions);
    ui.same_line();
    command(ui, "None", ToolKey::Deselect, tool, mesh, t, actions);
    ui.same_line();
    command(ui, "Invert", ToolKey::Invert, tool, mesh, t, actions);
    command(ui, "Linked", ToolKey::Linked, tool, mesh, t, actions);
    ui.same_line();
    command(ui, "More", ToolKey::More, tool, mesh, t, actions);
    ui.same_line();
    command(ui, "Less", ToolKey::Less, tool, mesh, t, actions);
    ui.text_disabled("Click, drag a box, double-click a loop; Ctrl adds. G, R and S set the gizmo.");

    ui.separator();
    ui.text("Tools");
    float(ui, "Extrude distance##mesh-extrude", &mut tool.params.extrude);
    command(ui, "Extrude", ToolKey::Extrude, tool, mesh, t, actions);
    float(ui, "Inset thickness##mesh-inset-thickness", &mut tool.params.inset_thickness);
    float(ui, "Inset depth##mesh-inset-depth", &mut tool.params.inset_depth);
    theme::checkbox(ui, &"Each face alone##mesh-inset-individual", &mut tool.params.inset_individual);
    command(ui, "Inset", ToolKey::Inset, tool, mesh, t, actions);
    float(ui, "Bevel width##mesh-bevel-width", &mut tool.params.bevel_width);
    command(ui, "Bevel", ToolKey::Bevel, tool, mesh, t, actions);
    count(ui, "Loop cuts##mesh-cuts", &mut tool.params.cuts);
    if float(ui, "Cut at (0 to 1)##mesh-cut-factor", &mut tool.params.cut_factor) {
        tool.params.cut_factor = tool.params.cut_factor.clamp(0.0, 1.0);
    }
    command(ui, "Loop cut", ToolKey::LoopCut, tool, mesh, t, actions);
    ui.same_line();
    ui.text_disabled("through the selected edge; the key cuts under the cursor");
    count(ui, "Subdivide cuts##mesh-subdivide", &mut tool.params.subdivide_cuts);
    command(ui, "Subdivide", ToolKey::Subdivide, tool, mesh, t, actions);
    merge_at(ui, "Merge at##mesh-merge-at", &mut tool.params.merge_at);
    command(ui, "Merge", ToolKey::Merge, tool, mesh, t, actions);
    float(ui, "Weld distance##mesh-weld", &mut tool.params.weld_distance);
    command(ui, "Weld", ToolKey::Weld, tool, mesh, t, actions);
    // A picker: the mode's own kind, or one named.
    const BY_MODE: &str = "The mode's kind";
    let shown = tool.params.delete.map_or(BY_MODE, delete_name);
    ui.text("Delete what");
    ui.same_line();
    if let Some(_c) = theme::combo(ui, "##mesh-delete-what", &shown, 160.0) {
        if ui.selectable_config(BY_MODE).selected(tool.params.delete.is_none()).build() {
            tool.params.delete = None;
        }
        for (what, name) in DELETE {
            if ui.selectable_config(name).selected(tool.params.delete == Some(what)).build() {
                tool.params.delete = Some(what);
            }
        }
    }
    command(ui, "Delete", ToolKey::Delete, tool, mesh, t, actions);
    ui.same_line();
    command(ui, "Dissolve", ToolKey::Dissolve, tool, mesh, t, actions);
    command(ui, "Fill or bridge", ToolKey::Fill, tool, mesh, t, actions);
    ui.same_line();
    command(ui, "Duplicate", ToolKey::Duplicate, tool, mesh, t, actions);
    if float(ui, "Flat within (degrees)##mesh-quad-angle", &mut tool.params.quad_angle) {
        tool.params.quad_angle = tool.params.quad_angle.clamp(0.0, 180.0);
    }
    command(ui, "Triangles to quads", ToolKey::TrisToQuads, tool, mesh, t, actions);
    ui.same_line();
    command(ui, "Triangulate", ToolKey::Triangulate, tool, mesh, t, actions);
    command(ui, "Flip", ToolKey::Flip, tool, mesh, t, actions);
    ui.same_line();
    command(ui, "Recalculate normals", ToolKey::RecalcNormals, tool, mesh, t, actions);
    clean_up(ui, tool, mesh, t, actions);

    ui.separator();
    ui.text("Overlays");
    theme::checkbox(ui, &"Wire and points##mesh-overlay-wire", &mut tool.overlays.wire);
    theme::checkbox(ui, &"Normals##mesh-overlay-normals", &mut tool.overlays.normals);
    if tool.overlays.normals && float(ui, "Normal length##mesh-overlay-normal-length", &mut tool.overlays.normal_length) {
        tool.overlays.normal_length = tool.overlays.normal_length.max(0.0);
    }

    // The last op again with other parameters, while nothing has changed
    // the mesh since.
    let Some(last) = tool.last.as_ref().filter(|l| l.target == t && l.rev == rev) else {
        return;
    };
    let mut ops = last.ops.clone();
    let Some(op) = ops.last_mut() else {
        return;
    };
    ui.separator();
    ui.text(format!("Last operation: {}", op_name(op)));
    if op_params(ui, op) {
        actions.push(Action::Model(ModelAction::RedoLast { ops }));
    }
}

fn op_name(op: &MeshOp) -> &'static str {
    match op {
        MeshOp::ExtrudeFaces { .. } | MeshOp::ExtrudeEdges { .. } => "Extrude",
        MeshOp::Duplicate { .. } => "Duplicate",
        MeshOp::Inset { .. } => "Inset",
        MeshOp::Bevel { .. } => "Bevel",
        MeshOp::LoopCut { .. } => "Loop cut",
        MeshOp::Subdivide { .. } => "Subdivide",
        MeshOp::Merge { .. } => "Merge",
        MeshOp::Weld { .. } => "Weld",
        MeshOp::Delete { .. } => "Delete",
        MeshOp::TrisToQuads { .. } => "Triangles to quads",
        MeshOp::Remesh { .. } => "Retopo",
        MeshOp::Simplify { .. } => "Simplify",
        MeshOp::UvUnwrap { .. } => "Unwrap UVs",
        _ => "Edit",
    }
}

/// The redo panel's fields for `op`; whether one changed.
fn op_params(ui: &Ui, op: &mut MeshOp) -> bool {
    match op {
        MeshOp::ExtrudeFaces { offset } | MeshOp::ExtrudeEdges { offset } | MeshOp::Duplicate { offset } => {
            let mut changed = false;
            for (axis, name) in ["x", "y", "z"].iter().enumerate() {
                changed |= float(ui, &format!("Offset {name}##mesh-last-offset-{name}"), &mut offset[axis]);
            }
            changed
        }
        MeshOp::Inset {
            thickness,
            depth,
            individual,
        } => {
            let a = float(ui, "Thickness##mesh-last-thickness", thickness);
            let b = float(ui, "Depth##mesh-last-depth", depth);
            let c = theme::checkbox(ui, &"Each face alone##mesh-last-individual", individual);
            a || b || c
        }
        MeshOp::Bevel { width } => float(ui, "Width##mesh-last-width", width),
        MeshOp::LoopCut { cuts, factor, .. } => {
            let a = count(ui, "Cuts##mesh-last-cuts", cuts);
            let b = float(ui, "At (0 to 1)##mesh-last-factor", factor);
            *factor = factor.clamp(0.0, 1.0);
            a || b
        }
        MeshOp::Subdivide { cuts } => count(ui, "Cuts##mesh-last-subdivide", cuts),
        MeshOp::Merge { at } => merge_at(ui, "At##mesh-last-merge-at", at),
        MeshOp::Weld { distance } => float(ui, "Distance##mesh-last-weld", distance),
        MeshOp::Delete { what } => {
            let mut changed = false;
            ui.text("What");
            ui.same_line();
            if let Some(_c) = theme::combo(ui, "##mesh-last-delete", &delete_name(*what), 160.0) {
                for (option, name) in DELETE {
                    if ui.selectable_config(name).selected(option == *what).build() && option != *what {
                        *what = option;
                        changed = true;
                    }
                }
            }
            changed
        }
        MeshOp::TrisToQuads { angle } => float(ui, "Flat within (degrees)##mesh-last-angle", angle),
        MeshOp::Remesh { faces: Some(faces), sharp, .. } => {
            let a = budget(ui, "Face budget##mesh-last-retopo-faces", faces);
            let b = float(ui, "Sharp above (degrees)##mesh-last-retopo-sharp", sharp);
            *sharp = sharp.clamp(1.0, 180.0);
            a || b
        }
        MeshOp::Simplify { ratio: Some(ratio), .. } => {
            let changed = float(ui, "Keep (0 to 1)##mesh-last-simplify", ratio);
            *ratio = ratio.clamp(0.01, 1.0);
            changed
        }
        MeshOp::UvUnwrap { angle, margin } => {
            let a = float(ui, "Chart angle (degrees)##mesh-last-unwrap-angle", angle);
            let b = float(ui, "Chart margin##mesh-last-unwrap-margin", margin);
            *angle = angle.clamp(1.0, 180.0);
            *margin = margin.clamp(0.0, 0.2);
            a || b
        }
        _ => false,
    }
}

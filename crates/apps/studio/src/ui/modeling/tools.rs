//! Commands of the Geometry rail and the values of the last operation.
//! The stage and rail use the same dispatch, selection and undo history.
use dear_imgui_rs::Ui;
use geometry_edit::mesh_edit::{DeleteWhat, MergeAt, Mesh, MeshOp, SelectMode};
use geometry_edit::Target;

use crate::app::Action;
use crate::app::bsp_edit::BspAction;
use crate::app::bsp_whole::WholeAction;
use crate::app::mesh_tool::{self, LastOp, ToolKey, ToolParams};
use crate::app::modeling::{self as model, ModelAction};
use crate::ui::kit::button;
use crate::ui::kit::field::{Combo, Number};
use crate::ui::kit::form::Property;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::shell::Cx;

pub(in crate::ui) fn key(cx: &mut Cx<'_, '_>, part: Option<Target>, key: ToolKey) {
    if let Some(t) = part {
        let mut asked = Vec::new();
        cx.studio.viewport.mesh_command(&cx.app.desk(), t, key, &mut asked);
        cx.actions.extend(crate::viewport::action::queued(asked));
    } else {
        cx.actions.push(Action::Bsp(BspAction::Whole(WholeAction::Key { key, ray: None })));
    }
}

pub(in crate::ui) fn apply(actions: &mut Vec<Action>, part: Option<Target>, op: MeshOp) {
    if let Some(t) = part {
        actions.extend(model::step(t, vec![op]).map(Action::Model));
    } else {
        actions.push(Action::Bsp(BspAction::Whole(WholeAction::Op { ops: vec![op], merge: None })));
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) enum Clean {
    Retopo,
    Simplify,
    Unwrap,
}

impl Clean {
    pub(in crate::ui) fn op(self, p: &ToolParams) -> MeshOp {
        match self {
            Self::Retopo => MeshOp::Remesh { edge_length: None, faces: Some(p.retopo_faces), sharp: p.retopo_sharp, iterations: 5 },
            Self::Simplify => MeshOp::Simplify { ratio: Some(p.simplify_ratio), faces: None },
            Self::Unwrap => MeshOp::UvUnwrap { angle: p.unwrap_angle, margin: p.unwrap_margin },
        }
    }
}

/// `op` on the selected faces, or on every face when none is selected.
pub(in crate::ui) fn on_faces(mesh: &Mesh, op: MeshOp) -> Vec<MeshOp> {
    if mesh.selection().faces().any(|f| mesh.is_face(f)) {
        vec![op]
    } else {
        vec![MeshOp::Mode { mode: SelectMode::Face }, MeshOp::SelectAll, op]
    }
}


/// The rail's other operations.
pub(in crate::ui) fn more(cx: &mut Cx<'_, '_>, part: Option<Target>, some: bool) {
    let ui = cx.ui;
    let off = (!some).then_some("Select something first");
    menu::group(ui, "Join and separate");
    for (command, name, does, chord) in [
        (ToolKey::Merge, "Merge", "Joins the picked points into one", "M"),
        (ToolKey::Duplicate, "Duplicate", "Copies the selection in place", "Shift+D"),
        (ToolKey::Dissolve, "Dissolve", "Takes out edges without cutting a hole", "Ctrl+X"),
        (ToolKey::Triangulate, "Triangulate", "Splits each face into triangles", "Ctrl+T"),
        (ToolKey::TrisToQuads, "Triangles to quads", "Joins pairs of flat triangles", "Alt+J"),
        (ToolKey::Flip, "Flip", "Turns the picked faces over", "Alt+N"),
        (ToolKey::RecalcNormals, "Recalculate normals", "Makes neighbouring faces point the same way", "Shift+N"),
    ] {
        let id = format!("mesh-tool-{command:?}");
        if MenuRow::new(&id, name).does(does).key(Bound::Own(chord)).off(off).show(ui) {
            key(cx, part, command);
        }
    }
    menu::rule(ui);
    for (clean, id, name, does) in [
        (Clean::Retopo, "mesh-tool-Retopo", "Retopo", "Builds an even mesh over the same shape"),
        (Clean::Simplify, "mesh-tool-Simplify", "Simplify", "Keeps the shape with fewer triangles"),
    ] {
        let why = if part.is_some() { None } else { off };
        if MenuRow::new(id, name).does(does).off(why).show(ui) {
            let op = clean.op(&cx.app.modeling.tool.params);
            if let Some(t) = part {
                if let Some(mesh) = cx.app.modeling.session.mesh(t) {
                    cx.actions.extend(model::step(t, on_faces(mesh, op)).map(Action::Model));
                }
            } else {
                apply(cx.actions, None, op);
            }
        }
    }
}

pub(in crate::ui) fn overlays(ui: &Ui, tool: &mut mesh_tool::MeshTool) {
    let on = &mut tool.overlays;
    for (id, name, words, does, value) in [
        ("mesh-overlay-wire", "Wire", "Edges and points", "Shows the mesh over the level", &mut on.wire),
        ("mesh-overlay-normals", "Normals", "Face directions", "Shows which way the faces point", &mut on.normals),
    ] {
        let tip = Tip::new(name, does);
        Property { id, tip, ..Property::default() }.show(ui, |_, _| {
            button::check(ui, id, &Tip::new(words, does), value, false, None);
        });
    }
    if on.normals {
        number(ui, "mesh-overlay-normal-length", "Length", "How far the lines reach from the faces", &mut on.normal_length, [0.0, f32::MAX], 3);
    }
}

pub(in crate::ui) fn last_name(last: &LastOp) -> &'static str {
    match last.ops.last() {
        Some(MeshOp::ExtrudeFaces { .. } | MeshOp::ExtrudeEdges { .. }) => "Pull out",
        Some(MeshOp::Duplicate { .. }) => "Duplicate",
        Some(MeshOp::Inset { .. }) => "Inset",
        Some(MeshOp::Bevel { .. }) => "Bevel",
        Some(MeshOp::LoopCut { .. }) => "Cut",
        Some(MeshOp::Subdivide { .. }) => "Divide",
        Some(MeshOp::Merge { .. }) => "Merge",
        Some(MeshOp::Weld { .. }) => "Weld",
        Some(MeshOp::Delete { .. }) => "Delete",
        Some(MeshOp::TrisToQuads { .. }) => "Triangles to quads",
        Some(MeshOp::Remesh { .. }) => "Retopo",
        Some(MeshOp::Simplify { .. }) => "Simplify",
        Some(MeshOp::UvUnwrap { .. }) => "Lay flat",
        _ => "Edit",
    }
}

/// The last operation's controls: a change applies it again in place of
/// itself (`ModelAction::RedoLast`), at once for a quick operation and
/// when the drag ends for a slow one, which `draft` holds meanwhile.
pub(in crate::ui) fn last_op_body(
    ui: &Ui,
    last: &LastOp,
    draft: &mut Option<MeshOp>,
    actions: &mut Vec<Action>,
) {
    let Some(applied) = last.ops.last() else {
        return;
    };
    let slow = mesh_tool::applies_on_release(applied);
    // A draft of another operation is stale.
    if draft.as_ref().is_some_and(|d| !slow || std::mem::discriminant(d) != std::mem::discriminant(applied)) {
        *draft = None;
    }
    let mut op = draft.clone().unwrap_or_else(|| applied.clone());
    let edit = op_controls(ui, &mut op);
    let redo = |op: MeshOp, actions: &mut Vec<Action>| {
        let mut ops = last.ops.clone();
        if let Some(slot) = ops.last_mut() {
            *slot = op;
        }
        actions.push(Action::Model(ModelAction::RedoLast { ops }));
    };
    if !slow {
        if edit.changed {
            redo(op, actions);
        }
        return;
    }
    if edit.changed {
        *draft = Some(op.clone());
    }
    if edit.released
        && let Some(op) = draft.take()
        && op != *applied
    {
        redo(op, actions);
    }
}

#[derive(Default)]
struct Edit {
    changed: bool,
    released: bool,
}

fn number(ui: &Ui, id: &str, name: &str, does: &str, value: &mut f32, ends: [f32; 2], decimals: usize) -> Edit {
    let mut edit = Edit::default();
    let tip = Tip::new(name, does);
    Property { id, tip, ..Property::default() }.show(ui, |w, _| {
        let speed = if decimals == 0 { 0.1 } else { 0.005 };
        edit.changed = Number::new(id, tip, w).ends(ends).step(speed, decimals).show(ui, value);
        edit.released = ui.is_item_deactivated() || (edit.changed && !ui.is_item_active());
    });
    edit
}

impl Edit {
    fn add(&mut self, other: Self) {
        self.changed |= other.changed;
        self.released |= other.released;
    }

    fn count(&mut self, ui: &Ui, id: &str, name: &str, does: &str, value: &mut u32, ends: [u32; 2]) {
        let mut n = *value as f32;
        self.add(number(ui, id, name, does, &mut n, ends.map(|v| v as f32), 0));
        *value = n.round() as u32;
    }

    fn choice<T: Copy + PartialEq>(&mut self, ui: &Ui, id: &str, name: &str, does: &str, value: &mut T, choices: &[(T, &str)]) {
        let names = choices.iter().map(|(_, name)| *name).collect::<Vec<_>>();
        let current = choices.iter().position(|(v, _)| v == value);
        let tip = Tip::new(name, does);
        Property { id, tip, ..Property::default() }.show(ui, |w, _| {
            let shown = current.map_or("Cursor", |i| names[i]);
            if let Some(i) = Combo::new(id, tip, shown, w).choose(ui, &names, current.unwrap_or(names.len())) {
                *value = choices[i].0;
                self.changed = true;
                self.released = true;
            }
        });
    }
}

fn op_controls(ui: &Ui, op: &mut MeshOp) -> Edit {
    let mut edit = Edit::default();
    let length = [0.0, f32::MAX];
    match op {
        MeshOp::ExtrudeFaces { offset } | MeshOp::ExtrudeEdges { offset } | MeshOp::Duplicate { offset } => {
            for ((id, name), v) in [("mesh-last-offset-X", "X"), ("mesh-last-offset-Y", "Y"), ("mesh-last-offset-Z", "Z")].into_iter().zip(offset) {
                edit.add(number(ui, id, name, "How far it moves along this axis", v, [-f32::MAX, f32::MAX], 3));
            }
        }
        MeshOp::Inset { thickness, depth, individual } => {
            edit.add(number(ui, "mesh-last-thickness", "Width", "How wide a rim to leave", thickness, length, 3));
            edit.add(number(ui, "mesh-last-depth", "Depth", "How far the new faces move out", depth, [-f32::MAX, f32::MAX], 3));
            edit.choice(ui, "mesh-last-individual", "Faces", "Whether each face gets its own rim", individual, &[(false, "Together"), (true, "Each alone")]);
        }
        MeshOp::Bevel { width } => edit.add(number(ui, "mesh-last-width", "Width", "How far the slant reaches", width, length, 3)),
        MeshOp::LoopCut { cuts, factor, .. } => {
            edit.count(ui, "mesh-last-cuts", "Rings", "How many loops to cut", cuts, [1, 32]);
            edit.add(number(ui, "mesh-last-factor", "Slide", "Where the cut sits along its edge", factor, [0.0, 1.0], 3));
        }
        MeshOp::Subdivide { cuts } => edit.count(ui, "mesh-last-subdivide", "Cuts", "How many times to split an edge", cuts, [1, 32]),
        MeshOp::Merge { at } => edit.choice(ui, "mesh-last-merge-at", "Join at", "Which picked point to keep", at,
            &[(MergeAt::Center, "Centre"), (MergeAt::First, "First"), (MergeAt::Last, "Last")]),
        MeshOp::Weld { distance } => edit.add(number(ui, "mesh-last-weld", "Within", "Joins points nearer than this", distance, length, 3)),
        MeshOp::Delete { what } => edit.choice(ui, "mesh-last-delete", "Remove", "Which parts of the selection to remove", what,
            &[(DeleteWhat::Faces, "Faces"), (DeleteWhat::Edges, "Edges"), (DeleteWhat::Verts, "Vertices"), (DeleteWhat::OnlyFaces, "Only faces")]),
        MeshOp::TrisToQuads { angle } => edit.add(number(ui, "mesh-last-angle", "Flat within", "Largest bend in degrees to join", angle, [0.0, 180.0], 1)),
        MeshOp::Remesh { faces: Some(faces), sharp, .. } => {
            edit.count(ui, "mesh-last-retopo-faces", "Faces", "How many faces to aim for", faces, [4, geometry_edit::mesh_edit::MAX_REMESH_FACES as u32]);
            edit.add(number(ui, "mesh-last-retopo-sharp", "Sharp", "Smallest bend in degrees to keep", sharp, [1.0, 180.0], 1));
        }
        MeshOp::Simplify { ratio: Some(ratio), .. } => edit.add(number(ui, "mesh-last-simplify", "Keep", "The share of triangles to keep", ratio, [0.01, 1.0], 2)),
        MeshOp::UvUnwrap { angle, margin } => {
            edit.add(number(ui, "mesh-last-unwrap-angle", "Bends over", "Starts a piece at this angle in degrees", angle, [1.0, 180.0], 1));
            edit.add(number(ui, "mesh-last-unwrap-margin", "Margin", "The share of the picture between pieces", margin, [0.0, 0.2], 3));
        }
        _ => {}
    }
    edit
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleaning_an_unpicked_part_takes_its_faces_in_the_same_step() {
        let mesh = Mesh::default();
        for clean in [Clean::Retopo, Clean::Simplify, Clean::Unwrap] {
            let op = clean.op(&ToolParams::default());
            assert_eq!(on_faces(&mesh, op.clone()), [MeshOp::Mode { mode: SelectMode::Face }, MeshOp::SelectAll, op]);
        }
    }
}

//! Edit mode's tools (docs/tools/mesh-edit/modeling.md, "The tools in the
//! window"; docs/apps/studio/design-standards.md, "Visual tools"): the
//! selection mode as a segmented icon switch with the geometry's kind
//! beside it, every command as an icon in a grouped toolbar (its name
//! and key are its tooltip), the overlays as icon toggles, and the last
//! operation's options in a card of visual controls, shown only while
//! there is one to adjust. No tool has a settings form: an operation is
//! applied, then adjusted by dragging. A tool applies what its key does
//! in the viewport, through `app::mesh_tool::key_ops`.

use dear_imgui_rs::Ui;
use geometry_edit::mesh_edit::{DeleteWhat, MergeAt, Mesh, MeshOp, SelectMode};
use geometry_edit::{DEFAULT_LOD_RATIOS, Target, TargetKind};

use crate::app::Action;
use crate::app::geometry_kind::GeometryKind;
use crate::app::mesh_tool::{self, Dispatch, LastOp, ToolKey, ToolParams};
use crate::app::modeling::{self as model, ModelAction};
use crate::theme::tool_glyph::ToolGlyph;
use crate::{theme, ui::kit::number::ValueBar};
use crate::ui::kit::tools::Mark;
use crate::ui::kit::tools::ToolItem;
use crate::ui::kit::{bar::{action_group, action_group_spaced}, tips};

/// One command of the toolbars: a key of the keymap, or a clean-up op.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum Command {
    Key(ToolKey),
    Retopo,
    Simplify,
    Unwrap,
    /// A model section's lower levels of detail, filled from this one.
    Lods,
}

/// A command's icon and name.
fn look(c: Command) -> (Mark, &'static str) {
    use ToolGlyph as G;
    let drawn = |g: ToolGlyph| Mark::Drawn(g);
    match c {
        Command::Key(k) => match k {
            ToolKey::Vert => (drawn(G::Vertex), "Vertices"),
            ToolKey::Edge => (drawn(G::Edge), "Edges"),
            ToolKey::Face => (drawn(G::Face), "Faces"),
            ToolKey::Move => (Mark::Font(theme::icon::MOVE), "Move"),
            ToolKey::Rotate => (Mark::Font(theme::icon::ROTATE), "Rotate"),
            ToolKey::Scale => (Mark::Font(theme::icon::MAXIMIZE), "Scale"),
            ToolKey::Extrude => (drawn(G::Extrude), "Extrude"),
            ToolKey::Inset => (drawn(G::Inset), "Inset"),
            ToolKey::Bevel => (drawn(G::Bevel), "Bevel"),
            ToolKey::LoopCut => (drawn(G::LoopCut), "Loop cut"),
            ToolKey::Subdivide => (drawn(G::Subdivide), "Subdivide"),
            ToolKey::Delete => (Mark::Font(theme::icon::TRASH), "Delete"),
            ToolKey::Dissolve => (drawn(G::Dissolve), "Dissolve"),
            ToolKey::Merge => (drawn(G::Merge), "Merge"),
            ToolKey::Weld => (drawn(G::Weld), "Weld"),
            ToolKey::Fill => (drawn(G::Fill), "Fill or bridge"),
            ToolKey::Duplicate => (Mark::Font(theme::icon::COPY), "Duplicate"),
            ToolKey::Triangulate => (drawn(G::Triangulate), "Triangulate"),
            ToolKey::TrisToQuads => (drawn(G::ToQuads), "Triangles to quads"),
            ToolKey::Flip => (drawn(G::Flip), "Flip"),
            ToolKey::RecalcNormals => (drawn(G::Normals), "Recalculate normals"),
            ToolKey::All => (drawn(G::SelectAll), "Select all"),
            ToolKey::Deselect => (drawn(G::SelectNone), "Select none"),
            ToolKey::Invert => (drawn(G::Invert), "Invert the selection"),
            ToolKey::Linked => (drawn(G::Linked), "Select linked"),
            ToolKey::More => (drawn(G::Grow), "Grow the selection"),
            ToolKey::Less => (drawn(G::Shrink), "Shrink the selection"),
        },
        Command::Retopo => (drawn(G::Retopo), "Retopo: an even mesh over the same shape"),
        Command::Simplify => (drawn(G::Simplify), "Simplify: fewer triangles"),
        Command::Unwrap => (drawn(G::Unwrap), "Unwrap UVs"),
        Command::Lods => (drawn(G::Lods), "Fill the lower LODs from this section"),
    }
}

const fn key(k: ToolKey) -> Command {
    Command::Key(k)
}

/// The select modes, in the switch's order.
pub(in crate::ui) const MODES: [(SelectMode, ToolKey); 3] =
    [(SelectMode::Vert, ToolKey::Vert), (SelectMode::Edge, ToolKey::Edge), (SelectMode::Face, ToolKey::Face)];

const SELECT: [Command; 3] = [key(ToolKey::All), key(ToolKey::Deselect), key(ToolKey::Invert)];
const REACH: [Command; 3] = [key(ToolKey::Linked), key(ToolKey::More), key(ToolKey::Less)];
const BUILD: [Command; 5] = [
    key(ToolKey::Extrude),
    key(ToolKey::Inset),
    key(ToolKey::Bevel),
    key(ToolKey::LoopCut),
    key(ToolKey::Subdivide),
];
const JOIN: [Command; 4] = [key(ToolKey::Merge), key(ToolKey::Weld), key(ToolKey::Fill), key(ToolKey::Duplicate)];
const REMOVE: [Command; 2] = [key(ToolKey::Delete), key(ToolKey::Dissolve)];
const FACES: [Command; 4] = [
    key(ToolKey::TrisToQuads),
    key(ToolKey::Triangulate),
    key(ToolKey::Flip),
    key(ToolKey::RecalcNormals),
];
const CLEAN: [Command; 4] = [Command::Retopo, Command::Simplify, Command::Unwrap, Command::Lods];

/// The edit tools in the order drawn, group by group: build, join,
/// remove, faces, clean up. `lods` adds the model section's LOD fill.
pub(in crate::ui) fn edit_groups(lods: bool) -> Vec<Vec<Command>> {
    let clean = CLEAN.iter().copied().filter(|c| lods || *c != Command::Lods).collect();
    vec![BUILD.to_vec(), JOIN.to_vec(), REMOVE.to_vec(), FACES.to_vec(), clean]
}

/// Why `c` cannot run on `mesh` now, said before the click.
fn off(c: Command, mesh: &Mesh) -> Option<&'static str> {
    let selection = mesh.selection();
    let edges = selection.edges().next().is_some();
    let faces = selection.faces().next().is_some();
    match c {
        Command::Key(ToolKey::LoopCut) if !edges => Some("Select the edge to cut through, or point at one and press the key"),
        Command::Key(ToolKey::Extrude) if !(edges || faces) => Some("Select an edge or face to extrude"),
        Command::Key(ToolKey::Inset) if !faces => Some("Select a face to inset"),
        Command::Key(ToolKey::Bevel) if !edges => Some("Select an edge to bevel"),
        _ => None,
    }
}

/// `c` as a toolbar item under `prefix` (`mesh-tool-Extrude`).
pub(in crate::ui) fn item(c: Command, mesh: &Mesh, prefix: &str) -> ToolItem {
    let (mark, name) = look(c);
    let (id, chord) = match c {
        Command::Key(k) => (format!("{prefix}-{k:?}"), mesh_tool::chord_of(k).map(|c| c.label())),
        other => (format!("{prefix}-{other:?}"), None),
    };
    ToolItem::new(mark, id, crate::ui::kit::tools::tip_with_key(name, chord.as_deref())).off(off(c, mesh))
}

fn items(commands: &[Command], mesh: &Mesh, prefix: &str) -> Vec<ToolItem> {
    commands.iter().map(|c| item(*c, mesh, prefix)).collect()
}

/// The select mode switch's items under `prefix` (`viewport-mesh-Face`).
fn mode_items(mesh: &Mesh, prefix: &str) -> Vec<ToolItem> {
    let now = mesh.selection().mode();
    MODES
        .iter()
        .map(|(mode, k)| {
            let (mark, name) = look(key(*k));
            let chord = mesh_tool::chord_of(*k).map(|c| c.label());
            ToolItem::new(mark, format!("{prefix}-{mode:?}"), crate::ui::kit::tools::tip_with_key(name, chord.as_deref())).on(*mode == now)
        })
        .collect()
}

/// The select mode switch; the mode's key when another mode is clicked.
pub(in crate::ui) fn mode_switch(ui: &Ui, mesh: &Mesh, prefix: &str) -> Option<ToolKey> {
    crate::ui::kit::tools::icon_modes(ui, &mode_items(mesh, prefix)).map(|i| MODES[i].1)
}

/// The geometry's kind as its badge, with what an edit changes as the
/// tooltip.
pub(in crate::ui) fn kind_badge(ui: &Ui, kind: GeometryKind) {
    crate::ui::kit::tools::mark_badge(ui, kind.mark(), kind.label(), kind.badge());
    tips::says(ui, kind.about());
}

fn mode_with_kind(ui: &Ui, mesh: &Mesh, prefix: &str, kind: GeometryKind) -> Option<ToolKey> {
    action_group(ui, |row| {
        let picked = row.item(MODES.len() as f32 * crate::ui::kit::tokens::density::control_h(), |ui| mode_switch(ui, mesh, prefix));
        row.item(crate::ui::kit::tools::mark_badge_width(ui, kind.label()), |ui| kind_badge(ui, kind));
        picked
    })
}

/// `op` on the selected faces, or on every face when none is selected.
fn on_faces(mesh: &Mesh, op: MeshOp) -> Vec<MeshOp> {
    if mesh.selection().faces().any(|f| mesh.is_face(f)) {
        vec![op]
    } else {
        vec![MeshOp::Mode { mode: SelectMode::Face }, MeshOp::SelectAll, op]
    }
}

/// What a clean-up command applies with the tool's values.
fn clean_ops(c: Command, p: &ToolParams, mesh: &Mesh) -> Option<Vec<MeshOp>> {
    let op = match c {
        Command::Retopo => {
            MeshOp::Remesh { edge_length: None, faces: Some(p.retopo_faces), sharp: p.retopo_sharp, iterations: 5 }
        }
        Command::Simplify => MeshOp::Simplify { ratio: Some(p.simplify_ratio), faces: None },
        Command::Unwrap => MeshOp::UvUnwrap { angle: p.unwrap_angle, margin: p.unwrap_margin },
        Command::Key(_) | Command::Lods => return None,
    };
    Some(on_faces(mesh, op))
}

/// Run `c` on `t`: its ops as one undo step. A transform has no ops (the
/// gizmo or a modal drag is the edit), so it is the caller's.
pub(in crate::ui) fn run(c: Command, params: &ToolParams, mesh: &Mesh, t: Target, actions: &mut Vec<Action>) {
    match c {
        Command::Key(k) => {
            if let Ok(Dispatch::Ops(ops)) = mesh_tool::key_ops(k, params, mesh, None) {
                actions.extend(model::step(t, ops).map(Action::Model));
            }
        }
        Command::Lods => {
            actions.push(Action::Model(ModelAction::Seal));
            actions.push(Action::Model(ModelAction::AutoLowerLods { target: t, ratios: DEFAULT_LOD_RATIOS.to_vec() }));
        }
        other => {
            if let Some(ops) = clean_ops(other, params, mesh) {
                actions.extend(model::step(t, ops).map(Action::Model));
            }
        }
    }
}

/// The level viewport's strip while a target is in edit mode: the mode
/// switch, the geometry's kind, and the four tools reached for most.
pub(super) fn viewport_row(ui: &Ui, mesh: &Mesh, kind: GeometryKind) -> Option<ToolKey> {
    let mut command = mode_with_kind(ui, mesh, "viewport-mesh", kind);
    crate::ui::kit::bar::strip_rule(ui);
    let quick = [key(ToolKey::LoopCut), key(ToolKey::Extrude), key(ToolKey::Inset), key(ToolKey::Bevel)];
    let tools = items(&quick, mesh, "viewport-mesh");
    if let Some((_, i)) = crate::ui::kit::tools::icon_toolbar(ui, &[tools.as_slice()])
        && let Command::Key(k) = quick[i]
    {
        command = Some(k);
    }
    command
}

/// The mesh's longest side: what a length's bar runs to.
pub(in crate::ui) fn extent(mesh: &Mesh) -> f32 {
    let mut lo = [f32::MAX; 3];
    let mut hi = [f32::MIN; 3];
    for v in mesh.vert_ids() {
        let p = mesh.position(v);
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    (0..3).map(|k| hi[k] - lo[k]).fold(0.0f32, f32::max).max(0.01)
}

/// The tools for `mesh`, the open mesh of `t`, with the session at
/// `rev`: the mode and the kind, the toolbars, the overlays, and the
/// last operation's card.
pub(super) fn panel(
    ui: &Ui,
    tool: &mut mesh_tool::MeshTool,
    mesh: &Mesh,
    t: Target,
    rev: u64,
    kind: GeometryKind,
    actions: &mut Vec<Action>,
) {
    if let Some(k) = mode_with_kind(ui, mesh, "mesh-mode", kind) {
        run(key(k), &tool.params, mesh, t, actions);
    }

    let (select, reach) = (items(&SELECT, mesh, "mesh-tool"), items(&REACH, mesh, "mesh-tool"));
    if let Some((g, i)) = crate::ui::kit::tools::icon_toolbar(ui, &[select.as_slice(), reach.as_slice()]) {
        run([SELECT, REACH][g][i], &tool.params, mesh, t, actions);
    }
    let groups = edit_groups(t.kind == TargetKind::ModeSection);
    let rows: Vec<Vec<ToolItem>> = groups.iter().map(|g| items(g, mesh, "mesh-tool")).collect();
    let refs: Vec<&[ToolItem]> = rows.iter().map(Vec::as_slice).collect();
    if let Some((g, i)) = crate::ui::kit::tools::icon_toolbar(ui, &refs) {
        run(groups[g][i], &tool.params, mesh, t, actions);
    }

    // The overlays: what is drawn over the mesh.
    action_group_spaced(ui, theme::SEGMENT_GAP, |row| {
        let side = crate::ui::kit::tokens::density::control_h();
        row.item(side, |ui| crate::ui::kit::tools::icon_toggle(ui, Mark::Drawn(ToolGlyph::Wire), "mesh-overlay-wire", "Wire and points over the mesh", &mut tool.overlays.wire));
        row.item(side, |ui| crate::ui::kit::tools::icon_toggle(ui, Mark::Drawn(ToolGlyph::Normals), "mesh-overlay-normals", "Face normals", &mut tool.overlays.normals));
        if tool.overlays.normals {
            let bar = ValueBar { label: "Length", lo: 0.0, hi: extent(mesh) * 0.25, decimals: 2, unit: "wu" };
            row.item(120.0, |ui| tips::told(ui, crate::ui::kit::number::value_bar(ui, "mesh-overlay-normal-length", &mut tool.overlays.normal_length, 120.0, bar), "How long the lines that show which way faces point are drawn"));
        }
    });

    let last = tool.last.as_ref().filter(|l| l.target == t && l.rev == rev).cloned();
    if last.is_none() {
        tool.draft = None;
    }
    if let Some(last) = last {
        crate::ui::kit::words::section_gap(ui);
        let (mark, title) = op_look(last.ops.last());
        crate::ui::kit::tools::last_op_head(ui, mark, title, kind.also_touches());
        last_op_body(ui, &last, &mut tool.draft, extent(mesh), actions);
    }
}

/// The last operation's icon and name.
pub(in crate::ui) fn op_look(op: Option<&MeshOp>) -> (Mark, &'static str) {
    let of = |k: ToolKey| {
        let (mark, name) = look(key(k));
        (mark, name)
    };
    match op {
        Some(MeshOp::ExtrudeFaces { .. } | MeshOp::ExtrudeEdges { .. }) => of(ToolKey::Extrude),
        Some(MeshOp::Duplicate { .. }) => of(ToolKey::Duplicate),
        Some(MeshOp::Inset { .. }) => of(ToolKey::Inset),
        Some(MeshOp::Bevel { .. }) => of(ToolKey::Bevel),
        Some(MeshOp::LoopCut { .. }) => of(ToolKey::LoopCut),
        Some(MeshOp::Subdivide { .. }) => of(ToolKey::Subdivide),
        Some(MeshOp::Merge { .. }) => of(ToolKey::Merge),
        Some(MeshOp::Weld { .. }) => of(ToolKey::Weld),
        Some(MeshOp::Delete { .. }) => of(ToolKey::Delete),
        Some(MeshOp::TrisToQuads { .. }) => of(ToolKey::TrisToQuads),
        Some(MeshOp::Remesh { .. }) => (Mark::Drawn(ToolGlyph::Retopo), "Retopo"),
        Some(MeshOp::Simplify { .. }) => (Mark::Drawn(ToolGlyph::Simplify), "Simplify"),
        Some(MeshOp::UvUnwrap { .. }) => (Mark::Drawn(ToolGlyph::Unwrap), "Unwrap UVs"),
        _ => (Mark::Font(theme::icon::PENCIL_RULER), "Edit"),
    }
}

/// The last operation's controls: a change applies it again in place of
/// itself (`ModelAction::RedoLast`), at once for a quick operation and
/// when the drag ends for a slow one, which `draft` holds meanwhile.
pub(in crate::ui) fn last_op_body(
    ui: &Ui,
    last: &LastOp,
    draft: &mut Option<MeshOp>,
    extent: f32,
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
    let edit = op_controls(ui, &mut op, extent);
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

/// What the card's controls did this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Edit {
    changed: bool,
    /// A drag ended (or a choice was clicked): a slow operation applies.
    released: bool,
}

impl Edit {
    /// Take in the control just drawn.
    fn after(&mut self, ui: &Ui, changed: bool) {
        self.changed |= changed;
        self.released |= ui.is_item_deactivated();
    }

    /// Take in a choice: a click is its own release.
    fn chose(&mut self, changed: bool) {
        self.changed |= changed;
        self.released |= changed;
    }
}

const MERGE_AT: [(MergeAt, &str); 3] = [(MergeAt::Center, "Centre"), (MergeAt::First, "First"), (MergeAt::Last, "Last")];

const DELETE: [(DeleteWhat, &str); 4] = [
    (DeleteWhat::Faces, "Faces"),
    (DeleteWhat::Edges, "Edges"),
    (DeleteWhat::Verts, "Vertices"),
    (DeleteWhat::OnlyFaces, "Only faces"),
];
const DELETE_DOES: [&str; 4] = [
    "Removes the picked faces, and the edges nothing else uses",
    "Removes the picked edges and the faces on them",
    "Removes the picked vertices and all that touches them",
    "Removes the picked faces and leaves their edges",
];

/// A bar's width in the card.
const BAR: f32 = 168.0;

/// A length's bar: 0 to the mesh's extent, or to the value when it is past it.
fn length(label: &'static str, v: f32, extent: f32) -> ValueBar<'static> {
    ValueBar { label, lo: 0.0, hi: bar_reach(v, extent), decimals: 3, unit: "wu" }
}

/// How far a length's bar runs: the mesh's extent, never short of the value.
fn bar_reach(v: f32, extent: f32) -> f32 {
    extent.max(v.abs()).max(0.01)
}

/// The visual controls of `op`: bars, dials, toggles and segments. No
/// number box; a double-click on a bar or dial types one.
fn op_controls(ui: &Ui, op: &mut MeshOp, extent: f32) -> Edit {
    let mut edit = Edit::default();
    match op {
        MeshOp::ExtrudeFaces { offset } | MeshOp::ExtrudeEdges { offset } | MeshOp::Duplicate { offset } => {
            let len = (offset[0] * offset[0] + offset[1] * offset[1] + offset[2] * offset[2]).sqrt();
            if len > f32::EPSILON {
                // Along the direction it went: the bar is how far.
                let dir = [offset[0] / len, offset[1] / len, offset[2] / len];
                let mut v = len;
                let changed = tips::told(ui, crate::ui::kit::number::value_bar(ui, "mesh-last-distance", &mut v, BAR, length("Distance", len, extent)), "How far it moved, along the way it went");
                if changed {
                    *offset = [dir[0] * v, dir[1] * v, dir[2] * v];
                }
                edit.after(ui, changed);
            } else {
                // Not moved yet: one bar an axis, either way.
                for (axis, name) in ["X", "Y", "Z"].into_iter().enumerate() {
                    let bar = ValueBar { label: name, lo: -extent, hi: extent, decimals: 3, unit: "wu" };
                    let changed = tips::told(ui, crate::ui::kit::number::value_bar(ui, &format!("mesh-last-offset-{name}"), &mut offset[axis], BAR, bar), format!("How far it moves along {name}"));
                    edit.after(ui, changed);
                }
            }
        }
        MeshOp::Inset { thickness, depth, individual } => {
            let bar = length("Thickness", *thickness, extent * 0.5);
            let changed = tips::told(ui, crate::ui::kit::number::value_bar(ui, "mesh-last-thickness", thickness, BAR, bar), "How wide the rim round the new faces is");
            edit.after(ui, changed);
            let reach = bar_reach(*depth, extent * 0.5);
            let bar = ValueBar { label: "Depth", lo: -reach, hi: reach, decimals: 3, unit: "wu" };
            action_group(ui, |row| {
                let changed = row.item(BAR, |ui| tips::told(ui, crate::ui::kit::number::value_bar(ui, "mesh-last-depth", depth, BAR, bar), "How far the new faces move out. Below 0 they sink in"));
                edit.after(ui, changed);
                let changed = row.item(crate::ui::kit::tokens::density::control_h(), |ui| crate::ui::kit::tools::icon_toggle(ui, Mark::Drawn(ToolGlyph::Each), "mesh-last-individual", "Each face alone", individual));
                edit.chose(changed);
            });
        }
        MeshOp::Bevel { width } => {
            let bar = length("Width", *width, extent * 0.5);
            let changed = tips::told(ui, crate::ui::kit::number::value_bar(ui, "mesh-last-width", width, BAR, bar), "How far the new edges sit from the old one");
            edit.after(ui, changed);
        }
        MeshOp::LoopCut { cuts, factor, .. } => {
            let changed = tips::told(ui, crate::ui::kit::adjust::count_bar(ui, "mesh-last-cuts", "Cuts", cuts, 1, 16.max(*cuts), BAR), "How many edges the loop adds");
            edit.after(ui, changed);
            let bar = ValueBar { label: "Slide", lo: 0.0, hi: 1.0, decimals: 2, unit: "" };
            let changed = tips::told(ui, crate::ui::kit::number::value_bar(ui, "mesh-last-factor", factor, BAR, bar), "Where the cut sits between one side, 0, and the other, 1");
            edit.after(ui, changed);
        }
        MeshOp::Subdivide { cuts } => {
            let changed = tips::told(ui, crate::ui::kit::adjust::count_bar(ui, "mesh-last-subdivide", "Cuts", cuts, 1, 8.max(*cuts), BAR), "How many times each edge is split");
            edit.after(ui, changed);
        }
        MeshOp::Merge { at } => {
            let names: Vec<&str> = MERGE_AT.iter().map(|(_, n)| *n).collect();
            let mut i = MERGE_AT.iter().position(|(a, _)| *a == *at).unwrap_or(usize::MAX);
            let choices: Vec<_> = names.into_iter().zip(["Joins them in their middle", "Joins them where the first one picked is", "Joins them where the last one picked is"]).collect();
            let mut selected = None;
            ui.group(|| selected = crate::ui::kit::tabs::switch(ui, "mesh-last-merge-at", &choices, i));
            let changed = selected.is_some_and(|next| next != i);
            i = selected.unwrap_or(i);
            if changed && let Some((a, _)) = MERGE_AT.get(i) {
                *at = *a;
            }
            edit.chose(changed);
        }
        MeshOp::Weld { distance } => {
            let bar = length("Distance", *distance, extent * 0.1);
            let changed = tips::told(ui, crate::ui::kit::number::value_bar(ui, "mesh-last-weld", distance, BAR, bar), "Joins vertices that are nearer to each other than this");
            edit.after(ui, changed);
        }
        MeshOp::Delete { what } => {
            let names: Vec<&str> = DELETE.iter().map(|(_, n)| *n).collect();
            let mut i = DELETE.iter().position(|(w, _)| *w == *what).unwrap_or(usize::MAX);
            let choices: Vec<_> = names.into_iter().zip(DELETE_DOES).collect();
            let mut selected = None;
            ui.group(|| selected = crate::ui::kit::tabs::switch(ui, "mesh-last-delete", &choices, i));
            let changed = selected.is_some_and(|next| next != i);
            i = selected.unwrap_or(i);
            if changed && let Some((w, _)) = DELETE.get(i) {
                *what = *w;
            }
            edit.chose(changed);
        }
        MeshOp::TrisToQuads { angle } => {
            let d = crate::ui::kit::adjust::Dial { label: "Flat within", lo: 0.0, hi: 180.0, unit: "deg", decimals: 0, compass: false };
            let changed = tips::told(ui, crate::ui::kit::adjust::dial(ui, "mesh-last-angle", angle, d), "Joins two triangles when the bend between them is under this");
            edit.after(ui, changed);
        }
        MeshOp::Remesh { faces: Some(faces), sharp, .. } => {
            let top = (geometry_edit::mesh_edit::MAX_REMESH_FACES as u32).min(20_000.max(*faces));
            action_group(ui, |row| {
                let changed = row.item(BAR, |ui| tips::told(ui, crate::ui::kit::adjust::count_bar(ui, "mesh-last-retopo-faces", "Faces", faces, 4, top, BAR), "How many faces the new mesh aims for"));
                edit.after(ui, changed);
                let d = crate::ui::kit::adjust::Dial { label: "Sharp", lo: 1.0, hi: 180.0, unit: "deg", decimals: 0, compass: false };
                let changed = row.item(d.width(ui), |ui| tips::told(ui, crate::ui::kit::adjust::dial(ui, "mesh-last-retopo-sharp", sharp, d), "Keeps an edge as it is when it bends more than this"));
                edit.after(ui, changed);
            });
        }
        MeshOp::Simplify { ratio: Some(ratio), .. } => {
            let bar = ValueBar { label: "Keep", lo: 0.01, hi: 1.0, decimals: 2, unit: "" };
            let changed = tips::told(ui, crate::ui::kit::number::value_bar(ui, "mesh-last-simplify", ratio, BAR, bar), "What share of the triangles is left, 1 being all of them");
            edit.after(ui, changed);
        }
        MeshOp::UvUnwrap { angle, margin } => {
            action_group(ui, |row| {
                let d = crate::ui::kit::adjust::Dial { label: "Chart", lo: 1.0, hi: 180.0, unit: "deg", decimals: 0, compass: false };
                let changed = row.item(d.width(ui), |ui| tips::told(ui, crate::ui::kit::adjust::dial(ui, "mesh-last-unwrap-angle", angle, d), "Starts a new piece of the UV layout where the surface bends more than this"));
                edit.after(ui, changed);
                let bar = ValueBar { label: "Margin", lo: 0.0, hi: 0.2, decimals: 3, unit: "" };
                let changed = row.item(120.0, |ui| tips::told(ui, crate::ui::kit::number::value_bar(ui, "mesh-last-unwrap-margin", margin, 120.0, bar), "The gap between pieces of the UV layout, as a share of the picture"));
                edit.after(ui, changed);
            });
        }
        _ => {}
    }
    edit
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every_command() -> Vec<Command> {
        let mut all: Vec<Command> = MODES.iter().map(|(_, k)| key(*k)).collect();
        // These are the gizmo's in the level viewport.
        all.extend([key(ToolKey::Move), key(ToolKey::Rotate), key(ToolKey::Scale)]);
        all.extend(SELECT);
        all.extend(REACH);
        all.extend(edit_groups(true).into_iter().flatten());
        all
    }

    /// Every key of the keymap has a tool, so nothing is reachable only
    /// by knowing its key.
    #[test]
    fn every_key_of_the_keymap_has_an_icon() {
        let all = every_command();
        for (_, k) in mesh_tool::KEYMAP {
            assert!(all.contains(&key(k)), "{k:?} has no tool");
        }
    }

    /// One icon, one meaning: no two tools share a mark or a name.
    #[test]
    fn no_two_tools_share_an_icon_or_a_name() {
        let all = every_command();
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert_ne!(look(*a).0, look(*b).0, "{a:?} and {b:?} share an icon");
                assert_ne!(look(*a).1, look(*b).1, "{a:?} and {b:?} share a name");
            }
        }
    }

    /// A tooltip is one short line: the name and the key.
    #[test]
    fn every_tooltip_is_one_short_line() {
        let mesh = Mesh::default();
        for c in every_command() {
            let it = item(c, &mesh, "t");
            for text in [Some(it.tip.as_str()), it.off.as_deref()].into_iter().flatten() {
                assert!(text.chars().count() <= 90 && !text.contains('\n'), "{c:?}: {text:?}");
            }
        }
    }

    #[test]
    fn the_lod_fill_is_a_model_sections_tool_only() {
        assert!(edit_groups(true).iter().flatten().any(|c| *c == Command::Lods));
        assert!(!edit_groups(false).iter().flatten().any(|c| *c == Command::Lods));
    }

    #[test]
    fn a_tool_that_needs_a_selection_says_so_on_an_empty_one() {
        let mesh = Mesh::default();
        assert!(off(key(ToolKey::Extrude), &mesh).is_some());
        assert!(off(key(ToolKey::Inset), &mesh).is_some());
        assert!(off(key(ToolKey::Bevel), &mesh).is_some());
        assert!(off(key(ToolKey::LoopCut), &mesh).is_some());
        assert!(off(key(ToolKey::All), &mesh).is_none());
        assert!(off(Command::Retopo, &mesh).is_none());
    }

    #[test]
    fn a_lengths_bar_reaches_the_mesh_and_never_stops_short_of_its_value() {
        assert_eq!(bar_reach(0.5, 4.0), 4.0);
        assert_eq!(bar_reach(9.0, 4.0), 9.0);
        assert_eq!(bar_reach(0.0, 0.0), 0.01);
        assert_eq!(extent(&Mesh::default()), 0.01);
    }

    #[test]
    fn the_last_operation_wears_its_tools_icon() {
        assert_eq!(op_look(Some(&MeshOp::Bevel { width: 0.1 })), look(key(ToolKey::Bevel)));
        assert_eq!(op_look(Some(&MeshOp::ExtrudeEdges { offset: [0.0; 3] })), look(key(ToolKey::Extrude)));
        assert_eq!(op_look(None).1, "Edit");
    }
}

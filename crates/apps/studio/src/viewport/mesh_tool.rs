//! Edit mode on a picture of the level (docs/tools/mesh-edit/modeling.md, "The
//! tools in the window"): while a Modeling target is in edit mode, the
//! pointer the viewport and the Game panel's picture share
//! ([`super::tools`]) selects its vertices, edges or faces (a click, a
//! box drag, a double-click for the loop), the keymap applies its ops,
//! and the overlay draws the selection over the picture. The values are
//! `app::mesh_tool`'s; this reads the mouse and the keys and draws.

use dear_imgui_rs::{Key, Ui};
use geometry_edit::{Target, TargetKind};
use geometry_edit::mesh_edit::{EdgeId, FaceId, Mesh, SelectMode, triangulate};
use scenario_edit::geometry::Camera;

use super::desk::Desk;
use super::{GizmoOp, GizmoSurface, Pointer, Press, StageAction, ViewportView};
use crate::app::bsp_whole::SelectTool;
use crate::app::mesh_tool::{self, Dispatch, Grab, KEYMAP, ToolKey};
use crate::app::modeling::{self, ModelAction, Modeling};

/// A drag shorter than this on both axes, in the picture's 0..1, is a
/// click.
const CLICK_SLACK: f32 = 0.008;

/// Lasso points closer than this, in the picture's 0..1, are one.
const LASSO_STEP: f32 = 0.004;

/// Whether a drag on `target` draws a lasso rather than a box.
fn draws_lasso(desk: &Desk<'_>, target: Target) -> bool {
    target.kind == TargetKind::Cluster && desk.bsp.whole_tools.select == SelectTool::Lasso
}

const WIRE: [f32; 4] = [0.05, 0.05, 0.05, 0.55];
const DOT: [f32; 4] = [0.05, 0.05, 0.05, 0.9];
const NORMAL: [f32; 4] = [0.2, 0.85, 0.95, 0.9];
const BOX: [f32; 4] = [1.0, 1.0, 1.0, 0.8];
const LASSO_CLOSE: [f32; 4] = [1.0, 1.0, 1.0, 0.35];
const HINT: [f32; 4] = [1.0, 0.85, 0.2, 1.0];
use super::bsp_area::{CHIP_FILL as LABEL_FILL, CHIP_TEXT as LABEL_TEXT, draw_triangles};
use super::picture_depth::Depth;
use super::selection_outline::{Outline, Style};

/// What the edit-mode label names: the area's chip for a BSP area, else
/// the target's name.
fn target_name(desk: &Desk<'_>, target: Target) -> String {
    desk.areas
        .chip(target)
        .or_else(|| desk.modeling.session.name(target).map(str::to_owned))
        .unwrap_or_else(|| target.id())
}

/// Edit mode's marks in world space, for the game to draw
/// (`super::world_marks`): what [`ViewportView::mesh_overlay`] draws over a
/// picture of its own.
pub(super) fn world(desk: &Desk<'_>, input: &MeshInput, marks: &mut super::world_marks::Marks) {
    let Some(target) = mesh_target(desk.modeling) else {
        return;
    };
    let Some(mesh) = desk.modeling.session.mesh(target) else {
        return;
    };
    let kind = desk.geometry_kind(target);
    let outline = kind.outline();
    let component_handles = mesh.selection().mode() != SelectMode::Face;
    let o = mesh_tool::overlay(mesh, &desk.modeling.tool.overlays);
    for [a, b] in &o.wire {
        marks.line(*a, *b, WIRE, 1.0);
    }
    for p in &o.dots {
        marks.dot(*p, WORLD_DOT, DOT);
    }
    if let Some(second) = kind.second_outline() {
        for [a, b] in o.edges.iter().filter(|_| component_handles) {
            marks.line(*a, *b, second, 5.0);
        }
        for p in &o.verts {
            marks.dot(*p, WORLD_VERT * 1.5, second);
        }
    }
    for [a, b] in o.edges.iter().filter(|_| component_handles) {
        marks.line(*a, *b, outline, 2.0);
    }
    for p in &o.verts {
        marks.dot(*p, WORLD_VERT, outline);
    }
    for [a, b] in &o.normals {
        marks.line(*a, *b, NORMAL, 1.0);
    }
    surgery_lines(desk, |a, b, colour, width| marks.line(a, b, colour, width));
    if let Some((from, to)) = &input.copy_drag
        && let Some(m) = mesh_tool::gizmo_delta(from, to)
    {
        let xf = geometry_edit::mesh_edit::Affine { rows: m };
        for face in &o.faces {
            for k in 0..face.len() {
                marks.line(xf.apply(face[k]), xf.apply(face[(k + 1) % face.len()]), GHOST, 1.5);
            }
        }
    }
}

/// What a cut leaves to see (docs/apps/studio/bsp-surgery.md): the edges
/// the last refused one would have opened, and the placed pieces, which
/// the level's picture does not have.
pub(super) fn surgery_lines(desk: &Desk<'_>, mut line: impl FnMut([f32; 3], [f32; 3], [f32; 4], f32)) {
    let session = &desk.modeling.session;
    if let Some(cut) = desk.surgery.last(session) {
        use geometry_edit::mesh_edit::math::lerp;
        for &[a, b] in cut.rim.iter().take(mesh_tool::OVERLAY_LIMIT / 4) {
            for i in 0..4 {
                let t = i as f32 * 0.25;
                line(lerp(a, b, t), lerp(a, b, t + 0.14), GHOST, 1.5);
            }
        }
        for &[a, b] in cut.foot.iter().take(mesh_tool::OVERLAY_LIMIT) {
            line(a, b, [1.0, 0.65, 0.14, 1.0], 2.5);
        }
    }
    if let Some(r) = session.surgery_refusal() {
        r.open.iter().chain(&r.non_manifold).for_each(|[a, b]| line(*a, *b, REFUSED_EDGE, 3.0));
    }
    for (d, snipped) in session.snipped().iter().enumerate() {
        let wire: Vec<[[f32; 3]; 2]> = snipped
            .mesh
            .edge_ids()
            .map(|e| snipped.mesh.edge_verts(e).map(|v| snipped.mesh.position(v)))
            .take(mesh_tool::OVERLAY_LIMIT)
            .collect();
        for (p, at) in snipped.placements.iter().enumerate() {
            if desk.surgery.instance != Some((d, p)) {
                wire.iter().for_each(|[a, b]| line(at.apply(*a), at.apply(*b), INSTANCE, 1.5));
            }
        }
    }
}

/// Use the same polygon triangulation as the mesh exporter.
pub(super) fn face_triangles(mesh: &Mesh, face: FaceId) -> impl Iterator<Item = [[f32; 3]; 3]> + use<> {
    let points = mesh.face_positions(face);
    triangulate(&points).into_iter().map(move |ids| ids.map(|i| points[i]))
}

/// The selected snipped piece at its current placement.
pub(super) fn surgery_outline(outline: &mut Outline, ui: &Ui, desk: &Desk<'_>, camera: &Camera, rect: [f32; 4], depth: &Depth) {
    let session = &desk.modeling.session;
    let Some((definition, index)) = desk.surgery.instance else { return };
    let Some(piece) = session.snipped().get(definition) else { return };
    let Some(at) = piece.placements.get(index) else { return };
    let key = (desk.session.world_rev(), session.rev(), definition, index,
        at.scale.to_bits(), at.position.map(f32::to_bits), at.basis.map(|v| v.map(f32::to_bits)),
        desk.layers.visible(scenario_edit::layers::LayerId::Structure));
    let faces = piece.mesh.face_ids().flat_map(|f| face_triangles(&piece.mesh, f))
        .map(|tri| tri.map(|p| at.apply(p)));
    draw_triangles(outline, ui, camera, rect, key, Style::Selected, Some(depth), || faces);
}

/// How big a wire dot and a selected vertex are, in world units (a glyph:
/// it grows with distance to keep its size on screen).
const WORLD_DOT: f32 = 0.03;
const WORLD_VERT: f32 = 0.05;

/// What edit mode keeps between frames.
#[derive(Debug, Default)]
pub struct MeshInput {
    /// Where the left button went down, and on which picture: a release
    /// there is a click or the end of a box.
    down: Option<(GizmoSurface, [f32; 2])>,
    /// The lasso being drawn from there (the Geometry tool's Lasso), in
    /// the picture's 0..1.
    lasso: Vec<[f32; 2]>,
    /// How far down the picture the name of what is edited goes, points:
    /// what else stands in that corner goes under it. 0 with none.
    label_foot: f32,
    /// The edge under the cursor, and the picture it is on: a loop cut
    /// goes through it.
    hover: Option<(GizmoSurface, EdgeId)>,
    face_hover: Option<(GizmoSurface, FaceId)>,
    selected_ink: [Outline; 2],
    pointed_ink: [Outline; 2],
    /// Each surface's gizmo matrix while it is dragged.
    pub(super) gizmo: [Option<[f32; 16]>; 2],
    /// A gizmo drag has applied a step that is not sealed yet.
    pub(super) dragging: bool,
    /// An Alt-drag in the Geometry tool (BSP surgery's copy): the gizmo's
    /// matrix where the drag began and where it is. Nothing changes until
    /// the release, which places the copy (`SurgeryAction::Snip`).
    pub(super) copy_drag: Option<([f32; 16], [f32; 16])>,
    /// Why the last command did nothing, drawn on the picture.
    hint: Option<String>,
}

/// The edges a refused surgery would have opened.
const REFUSED_EDGE: [f32; 4] = [1.0, 0.2, 0.2, 1.0];
/// A snipped instance's wire, and the picked one's.
const INSTANCE: [f32; 4] = [0.35, 0.85, 1.0, 0.7];
/// The copy an Alt-drag would place.
const GHOST: [f32; 4] = [1.0, 1.0, 1.0, 0.6];

/// The world map from gizmo matrix `from` to `to` as BSP surgery takes
/// it: a move and turn about the piece's foot centre `pivot`.
pub(crate) fn about_pivot(from: &[f32; 16], to: &[f32; 16], pivot: [f32; 3]) -> Option<[[f32; 4]; 3]> {
    let mut m = mesh_tool::gizmo_delta(from, to)?;
    // p' = L p + t = L (p - c) + c + (t + L c - c).
    for (i, row) in m.iter_mut().enumerate() {
        let lc: f32 = (0..3).map(|j| row[j] * pivot[j]).sum();
        row[3] += lc - pivot[i];
    }
    Some(m)
}

/// The target in edit mode, when its mesh is open.
pub(crate) fn mesh_target(modeling: &Modeling) -> Option<Target> {
    let session = &modeling.session;
    session.active.filter(|t| session.mesh(*t).is_some())
}

/// The ImGui key a chord of the keymap names.
pub(crate) fn imgui_key(name: &str) -> Option<Key> {
    Some(match name {
        "1" => Key::Key1,
        "2" => Key::Key2,
        "3" => Key::Key3,
        "A" => Key::A,
        "B" => Key::B,
        "D" => Key::D,
        "E" => Key::E,
        "F" => Key::F,
        "G" => Key::G,
        "I" => Key::I,
        "J" => Key::J,
        "K" => Key::K,
        "L" => Key::L,
        "M" => Key::M,
        "N" => Key::N,
        "Q" => Key::Q,
        "R" => Key::R,
        "S" => Key::S,
        "T" => Key::T,
        "X" => Key::X,
        "Delete" => Key::Delete,
        "=" => Key::Equal,
        "-" => Key::Minus,
        _ => return None,
    })
}

fn inside(uv: [f32; 2]) -> bool {
    uv.iter().all(|c| (0.0..=1.0).contains(c))
}

impl ViewportView {
    /// How far down the picture the name of what is edited goes, points.
    pub(crate) fn mesh_label_foot(&self) -> f32 {
        self.tools.mesh.label_foot
    }

    /// The edge under the cursor on either picture.
    pub(crate) fn mesh_hover(&self) -> Option<EdgeId> {
        self.tools.mesh.hover.map(|(_, e)| e)
    }

    /// One command of edit mode on `target`, from a key or a panel
    /// button: its ops as one undo step, or the gizmo's operation.
    pub(crate) fn mesh_command(&mut self, desk: &Desk<'_>, target: Target, key: ToolKey, actions: &mut Vec<StageAction>) {
        let Some(mesh) = desk.modeling.session.mesh(target) else {
            return;
        };
        match mesh_tool::key_ops(key, &desk.modeling.tool.params, mesh, self.mesh_hover()) {
            Ok(Dispatch::Ops(ops)) => {
                self.tools.mesh.hint = None;
                actions.extend(modeling::step(target, ops).map(StageAction::Model));
                // What an extrude or a copy made is selected: the gizmo
                // moves it next.
                if matches!(key, ToolKey::Extrude | ToolKey::Duplicate) {
                    self.op = GizmoOp::Translate;
                }
            }
            Ok(Dispatch::Gizmo(grab)) => {
                self.tools.mesh.hint = None;
                self.op = match grab {
                    Grab::Move => GizmoOp::Translate,
                    Grab::Rotate => GizmoOp::Rotate,
                    Grab::Scale => GizmoOp::Scale,
                };
            }
            Err(why) => self.tools.mesh.hint = Some(why),
        }
    }

    /// The keymap, while a target is in edit mode: each chord pressed
    /// this frame runs its command. Returns whether edit mode has the
    /// keys, so the scenario's own (W, E, R, X, F, Delete) stand down.
    pub(crate) fn mesh_keys(&mut self, ui: &Ui, desk: &Desk<'_>, actions: &mut Vec<StageAction>) -> bool {
        let Some(target) = mesh_target(desk.modeling) else {
            return false;
        };
        if self.looking() {
            return true;
        }
        let io = ui.io();
        let held = (io.key_ctrl() || io.key_super(), io.key_shift(), io.key_alt());
        if held == (false, false, false) && ui.is_key_pressed_with_repeat(Key::Tab, false) {
            actions.push(StageAction::Model(ModelAction::Close(target)));
            return true;
        }
        for (chord, key) in KEYMAP {
            if (chord.ctrl, chord.shift, chord.alt) == held
                && imgui_key(chord.key).is_some_and(|k| ui.is_key_pressed_with_repeat(k, false))
            {
                self.mesh_command(desk, target, key, actions);
            }
        }
        true
    }

    /// The pointer on one picture while `target` is in edit mode: a
    /// click selects the element under it, a drag the elements in its box
    /// (or its lasso, [`draws_lasso`]), a double-click the loop through
    /// the edge under it; Ctrl/Cmd adds to the selection (a click
    /// toggles).
    pub(crate) fn mesh_input(
        &mut self,
        desk: &Desk<'_>,
        target: Target,
        surface: GizmoSurface,
        pointer: &Pointer,
        press: Press,
        actions: &mut Vec<StageAction>,
    ) {
        let Some(mesh) = desk.modeling.session.mesh(target) else {
            return;
        };
        if inside(pointer.uv) {
            self.tools.mesh.hover = mesh_tool::pick(mesh, SelectMode::Edge, &pointer.ray).map(|e| (surface, EdgeId(e)));
            self.tools.mesh.face_hover = (mesh.selection().mode() == SelectMode::Face)
                .then(|| mesh_tool::pick(mesh, SelectMode::Face, &pointer.ray))
                .flatten().map(|f| (surface, FaceId(f)));
        } else if self.tools.mesh.hover.is_some_and(|(s, _)| s == surface) {
            self.tools.mesh.hover = None;
        }
        if !inside(pointer.uv) && self.tools.mesh.face_hover.is_some_and(|(s, _)| s == surface) {
            self.tools.mesh.face_hover = None;
        }
        if press.cancel {
            self.tools.mesh.down = None;
            self.tools.mesh.lasso.clear();
            return;
        }
        if press.double {
            self.tools.mesh.down = None;
            self.tools.mesh.lasso.clear();
            if let Some((_, edge)) = self.tools.mesh.hover.filter(|(s, _)| *s == surface) {
                let ops = mesh_tool::loop_ops(mesh, edge, false, press.extend);
                if !ops.is_empty() {
                    actions.extend(modeling::step(target, ops).map(StageAction::Model));
                }
            }
            return;
        }
        if press.pressed {
            self.tools.mesh.down = Some((surface, pointer.uv));
            self.tools.mesh.lasso.clear();
        }
        if self.tools.mesh.down.is_some_and(|(s, _)| s == surface) && draws_lasso(desk, target) {
            let far = |last: &[f32; 2]| (0..2).any(|k| (pointer.uv[k] - last[k]).abs() > LASSO_STEP);
            if self.tools.mesh.lasso.last().is_none_or(far) {
                self.tools.mesh.lasso.push(pointer.uv);
            }
        }
        if press.released
            && let Some((from_surface, from)) = self.tools.mesh.down
            && from_surface == surface
        {
            self.tools.mesh.down = None;
            let to = pointer.uv;
            let off = |p: &[f32; 2]| (p[0] - from[0]).abs() > CLICK_SLACK || (p[1] - from[1]).abs() > CLICK_SLACK;
            // A lasso can end where it began: it was drawn if it left there.
            let lasso = std::mem::take(&mut self.tools.mesh.lasso);
            let dragged = off(&to) || lasso.iter().any(off);
            if dragged && !lasso.is_empty() {
                if lasso.len() >= 3 {
                    let ops = mesh_tool::shape_ops(mesh, &pointer.camera, pointer.aspect, &lasso, press.extend);
                    actions.extend(modeling::step(target, ops).map(StageAction::Model));
                }
                return;
            }
            // In the BSP tab a click may land on another cluster, which
            // it opens (app::bsp_edit, `BspAction::Pick`).
            if !dragged && surface == GizmoSurface::Viewport && super::bsp_area::bsp_tab(desk) {
                actions.push(StageAction::Bsp(crate::app::bsp_edit::BspAction::Pick {
                    origin: pointer.ray.origin,
                    dir: pointer.ray.dir,
                    extend: press.extend,
                    mode: None,
                }));
                return;
            }
            let ops = if dragged {
                mesh_tool::box_ops(mesh, &pointer.camera, pointer.aspect, from, to, press.extend)
            } else {
                mesh_tool::click_ops(mesh, &pointer.ray, press.extend)
            };
            if !ops.is_empty() {
                actions.extend(modeling::step(target, ops).map(StageAction::Model));
            }
        }
    }

    /// The overlay on one picture drawn by `camera`: the edit mesh's
    /// wire, its selection by mode, the normals when on, the box being
    /// dragged, and the last command's refusal.
    pub(crate) fn mesh_overlay(
        &mut self,
        ui: &Ui,
        desk: &Desk<'_>,
        surface: GizmoSurface,
        camera: &Camera,
        origin: [f32; 2],
        size: [f32; 2],
        by_game: bool,
    ) {
        self.tools.mesh.label_foot = 0.0;
        let Some(target) = mesh_target(desk.modeling) else {
            return;
        };
        let Some(mesh) = desk.modeling.session.mesh(target) else {
            return;
        };
        let aspect = size[0] / size[1].max(1.0);
        // The selection wears its geometry kind's look (`app::geometry_kind`).
        let kind = desk.geometry_kind(target);
        let outline = kind.outline();
        let component_handles = mesh.selection().mode() != SelectMode::Face;
        if !component_handles {
            let rect = [origin[0], origin[1], size[0], size[1]];
            let key = (desk.session.world_rev(), desk.modeling.session.rev(), target,
                desk.layers.visible(scenario_edit::layers::LayerId::Structure));
            let ink = &mut self.tools.mesh;
            let depth = self.picture_marks.depth();
            if let Some((from, face)) = ink.face_hover
                && from == surface && mesh.is_face(face) && !mesh.selection().has_face(face)
            {
                draw_triangles(&mut ink.pointed_ink[surface.index()], ui, camera, rect, (key, face), Style::Hovered,
                    Some(depth), || face_triangles(mesh, face));
            }
            let faces = mesh.selection().faces().filter(|&f| mesh.is_face(f)).flat_map(|f| face_triangles(mesh, f));
            draw_triangles(&mut ink.selected_ink[surface.index()], ui, camera, rect, key, Style::Selected, Some(depth), || faces);
        }
        // The game draws the wire and the selection in its own frame
        // (`world`): only the box, the hint and the label stay here.
        let o = if by_game { Default::default() } else { mesh_tool::overlay(mesh, &desk.modeling.tool.overlays) };
        let px = |p: [f32; 3]| {
            camera
                .project(p, aspect)
                .filter(|_| !by_game)
                .map(|s| [origin[0] + s[0] * size[0], origin[1] + s[1] * size[1]])
        };
        let list = ui.get_window_draw_list();
        let _clip = list.push_clip_rect(origin, [origin[0] + size[0], origin[1] + size[1]], true);
        for [a, b] in &o.wire {
            if let (Some(a), Some(b)) = (px(*a), px(*b)) {
                list.add_line(a, b, WIRE).thickness(1.0).build();
            }
        }
        for p in &o.dots {
            if let Some(p) = px(*p) {
                list.add_circle(p, 2.0, DOT).filled(true).build();
            }
        }
        // An edit that touches both kinds: collision's line under the
        // visual one.
        if let Some(second) = kind.second_outline() {
            for [a, b] in o.edges.iter().filter(|_| component_handles) {
                if let (Some(a), Some(b)) = (px(*a), px(*b)) {
                    list.add_line(a, b, second).thickness(5.0).build();
                }
            }
            for p in &o.verts {
                if let Some(p) = px(*p) {
                    list.add_circle(p, 5.5, second).filled(true).build();
                }
            }
        }
        for [a, b] in o.edges.iter().filter(|_| component_handles) {
            if let (Some(a), Some(b)) = (px(*a), px(*b)) {
                list.add_line(a, b, outline).thickness(2.0).build();
            }
        }
        for p in &o.verts {
            if let Some(p) = px(*p) {
                list.add_circle(p, 3.5, outline).filled(true).build();
            }
        }
        for [a, b] in &o.normals {
            if let (Some(a), Some(b)) = (px(*a), px(*b)) {
                list.add_line(a, b, NORMAL).thickness(1.0).build();
            }
        }
        if self.tools.mesh.down.is_some_and(|(s, _)| s == surface) && !self.tools.mesh.lasso.is_empty() {
            let at = |uv: [f32; 2]| [origin[0] + uv[0] * size[0], origin[1] + uv[1] * size[1]];
            for w in self.tools.mesh.lasso.windows(2) {
                list.add_line(at(w[0]), at(w[1]), BOX).thickness(1.0).build();
            }
            // The side the release closes it with.
            if let [first, .., last] = self.tools.mesh.lasso[..] {
                list.add_line(at(last), at(first), LASSO_CLOSE).thickness(1.0).build();
            }
        } else if let Some((down_on, from)) = self.tools.mesh.down
            && down_on == surface
        {
            let a = [origin[0] + from[0] * size[0], origin[1] + from[1] * size[1]];
            let b = ui.io().mouse_pos();
            let lo = [a[0].min(b[0]), a[1].min(b[1])];
            let hi = [a[0].max(b[0]), a[1].max(b[1])];
            if hi[0] - lo[0] > 2.0 || hi[1] - lo[1] > 2.0 {
                list.add_rect(lo, hi, BOX).thickness(1.0).build();
            }
        }
        // The copy an Alt-drag would place, and what a cut leaves to see.
        let line = |a: [f32; 3], b: [f32; 3], colour: [f32; 4], width: f32| {
            if let (Some(a), Some(b)) = (px(a), px(b)) {
                list.add_line(a, b, colour).thickness(width).build();
            }
        };
        if !by_game {
            surgery_lines(desk, line);
        }
        if let Some((from, to)) = &self.tools.mesh.copy_drag
            && let Some(m) = mesh_tool::gizmo_delta(from, to)
        {
            let xf = geometry_edit::mesh_edit::Affine { rows: m };
            for face in &o.faces {
                for k in 0..face.len() {
                    line(xf.apply(face[k]), xf.apply(face[(k + 1) % face.len()]), GHOST, 1.5);
                }
            }
        }
        if let Some(hint) = &self.tools.mesh.hint {
            list.add_text([origin[0] + 8.0, origin[1] + 8.0], HINT, hint);
        }
        // Which geometry is being edited, under the hint: the kind's dot
        // (two for both) and its name with the target's.
        let text = kind.hover_label(&target_name(desk, target));
        let [w, h] = ui.calc_text_size(&text);
        let dots = if kind.second_outline().is_some() { 2.0 } else { 1.0 };
        let lead = 6.0 + dots * 10.0;
        let at = [origin[0] + 8.0, origin[1] + if self.tools.mesh.hint.is_some() { 30.0 } else { 8.0 }];
        list.add_rect([at[0] - 5.0, at[1] - 3.0], [at[0] + lead + w + 5.0, at[1] + h + 3.0], LABEL_FILL)
            .filled(true)
            .rounding(4.0)
            .build();
        self.tools.mesh.label_foot = at[1] + h + 3.0 - origin[1];
        list.add_circle([at[0] + 5.0, at[1] + h * 0.5], 4.0, outline).filled(true).build();
        if let Some(second) = kind.second_outline() {
            list.add_circle([at[0] + 15.0, at[1] + h * 0.5], 4.0, second).filled(true).build();
        }
        list.add_text([at[0] + lead, at[1]], LABEL_TEXT, &text);
        crate::ui::kit::overlay::record_overlay(&text, [at[0] + lead, at[1]], [w, h]);
    }
}

//! The model editor window (docs/apps/studio/model-editor.md): a render
//! model's section in edit mode, drawn on its own orbit camera, solid,
//! wire or textured, with Blender's selection and modal G, R and S.
//!
//! It is a view of the Modeling tool's session: the target is the one in
//! edit mode (`ModelAction::Open`), every edit is the same `MeshOp`s the
//! level viewport and the agent API apply (`app::mesh_tool`,
//! `ModelAction::Apply`, one undo step each), and Save puts them in the
//! edit target (`ModelAction::SaveToTarget`). While the pointer is over it
//! the window has the edit-mode keys, so the level viewport's stand down.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dear_imgui_rs::{Condition, Key, MouseButton, Ui};
use geometry_edit::mesh_edit::math::{self, Vec3};
use geometry_edit::mesh_edit::{FaceId, Mesh, MeshOp, Modal, ModalKind, ModalView, SelectHow, SelectMode};
use geometry_edit::{Target, TargetKind};
use scenario_edit::geometry::{Bounds, Camera};

use super::controls;
use super::map_list::MapListUi;
use crate::app::map_pack::Picture;
use crate::app::mesh_tool::{self, Dispatch, Grab, KEYMAP, ToolKey};
use crate::app::modeling::{self, ModelAction};
use crate::App;
use crate::app::{Action, Doc};
use crate::viewport::Gpu;
use crate::viewport::mesh_tool::imgui_key;

/// A drag shorter than this, in pixels, is a click.
const CLICK_SLACK: f32 = 4.0;
const CANVAS: [f32; 4] = [0.098, 0.098, 0.098, 1.0];
const SURFACE: [f32; 3] = [0.72, 0.72, 0.72];
const EDGE: [f32; 4] = [0.05, 0.05, 0.05, 0.6];
const WIRE: [f32; 4] = [0.72, 0.72, 0.72, 0.9];
const DOT: [f32; 4] = [0.05, 0.05, 0.05, 0.9];
const SELECTED: [f32; 4] = [1.0, 0.6, 0.1, 1.0];
const SELECTED_FACE: [f32; 4] = [1.0, 0.6, 0.1, 0.3];
const BOX: [f32; 4] = [1.0, 1.0, 1.0, 0.8];
const HINT: [f32; 4] = [1.0, 0.85, 0.2, 1.0];
const LABEL: [f32; 4] = [0.93, 0.93, 0.93, 1.0];

/// How the faces are drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shading {
    #[default]
    Solid,
    Wire,
    Textured,
}

const SHADINGS: [(Shading, &str); 3] = [(Shading::Solid, "Solid"), (Shading::Wire, "Wire"), (Shading::Textured, "Textured")];

/// What the window keeps between frames.
#[derive(Default)]
pub struct ModelEditor {
    camera: Camera,
    /// The target the camera was framed on.
    framed: Option<Target>,
    shading: Shading,
    /// The left button went down here (screen pixels): a click or a box.
    down: Option<[f32; 2]>,
    /// A modal G, R or S and where the pointer was when it started.
    modal: Option<(Modal, [f32; 2])>,
    /// The pointer was over the canvas last frame: the window has the keys.
    keys: bool,
    /// The user closed the window on this target.
    closed: Option<Target>,
    /// Why the last command did nothing.
    hint: Option<String>,
    /// Each material's diffuse picture, read once per target and map.
    pictures: Option<((Target, u64), Vec<Option<Arc<Picture>>>)>,
}

impl ModelEditor {
    /// Whether the window has the edit-mode keys this frame: the pointer
    /// is over its canvas, or a modal transform is running.
    pub fn has_keys(&self) -> bool {
        self.keys || self.modal.is_some()
    }
}

/// The open model section, when the target in edit mode is one.
fn model_target(app: &App) -> Option<Target> {
    crate::viewport::mesh_tool::mesh_target(app).filter(|t| t.kind == TargetKind::ModeSection)
}

/// The mesh's bounds, for framing.
fn bounds(mesh: &Mesh) -> Bounds {
    let mut b = Bounds::EMPTY;
    for v in mesh.vert_ids() {
        b.add(mesh.position(v));
    }
    b
}

/// The window, while a model section is in edit mode.
pub fn window(ui: &Ui, app: &App, st: &mut ModelEditor, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, actions: &mut Vec<Action>) {
    let Some(target) = model_target(app) else {
        st.keys = false;
        st.modal = None;
        st.closed = None;
        return;
    };
    if st.closed == Some(target) {
        st.keys = false;
        return;
    }
    let Some(mesh) = app.modeling.session.mesh(target) else {
        return;
    };
    let title = app.modeling.session.name(target).map_or_else(|| target.id(), str::to_owned);
    let mut open = true;
    // Set again by the canvas when the pointer is over it.
    st.keys = false;
    ui.window(format!("Model editor: {title}###model-editor"))
        .size([760.0, 560.0], Condition::FirstUseEver)
        .opened(&mut open)
        .build(|| body(ui, app, st, target, mesh, gpu, pictures, actions));
    if !open {
        st.closed = Some(target);
        st.keys = false;
        st.modal = None;
    }
}

#[allow(clippy::too_many_arguments)]
fn body(
    ui: &Ui,
    app: &App,
    st: &mut ModelEditor,
    target: Target,
    mesh: &Mesh,
    gpu: &mut Gpu<'_>,
    pictures: &mut MapListUi,
    actions: &mut Vec<Action>,
) {
    // The header: select mode, shading, framing, undo and save.
    let mode = mesh.selection().mode();
    let modes = [SelectMode::Vert, SelectMode::Edge, SelectMode::Face];
    let at = modes.iter().position(|m| *m == mode).unwrap_or(0);
    if let Some(i) = controls::segmented(ui, &["Vertex 1", "Edge 2", "Face 3"], "model-edit-mode", at) {
        actions.extend(modeling::step(target, vec![MeshOp::Mode { mode: modes[i] }]));
    }
    ui.same_line();
    let shading = SHADINGS.iter().position(|(s, _)| *s == st.shading).unwrap_or(0);
    let names: Vec<&str> = SHADINGS.iter().map(|(_, n)| *n).collect();
    if let Some(i) = controls::segmented(ui, &names, "model-edit-shading", shading) {
        st.shading = SHADINGS[i].0;
    }
    ui.same_line();
    if ui.button("Frame##model-edit-frame") {
        st.framed = None;
    }
    if ui.is_item_hovered() {
        ui.tooltip_text("Frame the model (Home)");
    }
    ui.same_line();
    let (can_undo, can_redo) = app.doc_can(Doc::Map);
    let off = ui.begin_disabled_with_cond(!can_undo);
    if ui.button("Undo##model-edit-undo") {
        actions.push(Action::UndoDoc(Doc::Map));
    }
    drop(off);
    ui.same_line();
    let off = ui.begin_disabled_with_cond(!can_redo);
    if ui.button("Redo##model-edit-redo") {
        actions.push(Action::RedoDoc(Doc::Map));
    }
    drop(off);
    ui.same_line();
    let refusal = save_refusal(app);
    let off = ui.begin_disabled_with_cond(refusal.is_some());
    if ui.button("Save to package##model-edit-save") {
        actions.push(Action::Model(ModelAction::SaveToTarget));
    }
    drop(off);
    if let Some(why) = &refusal
        && ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::ALLOW_WHEN_DISABLED)
    {
        ui.tooltip_text(why);
    }

    // The live counts and the write class.
    let s = mesh.stats();
    let class = app
        .modeling
        .session
        .check(Some(target))
        .first()
        .map_or("unchanged", |c| c.class.name())
        .replace('_', " ");
    ui.text_colored(
        theme_dim(),
        format!(
            "{} verts  {} edges  {} faces  {} tris   selected {} / {} / {}   {class}",
            s.verts, s.edges, s.faces, s.triangles, s.selected_verts, s.selected_edges, s.selected_faces
        ),
    );

    // The canvas.
    let origin = ui.cursor_screen_pos();
    let avail = ui.content_region_avail();
    let size = [avail[0].max(64.0), avail[1].max(64.0)];
    ui.invisible_button("##model-edit-canvas", size);
    let hovered = ui.is_item_hovered();
    st.keys = hovered;
    let aspect = size[0] / size[1];
    if st.framed != Some(target) {
        st.camera = Camera::frame_fill(&bounds(mesh), aspect, 0.8);
        st.framed = Some(target);
    }
    input(ui, app, st, target, mesh, origin, size, hovered, actions);
    draw(ui, app, st, target, mesh, origin, size, gpu, pictures);
}

fn theme_dim() -> [f32; 4] {
    crate::theme::DIM
}

/// Why Save would be refused now, said before the click.
fn save_refusal(app: &App) -> Option<String> {
    if !app.modeling.session.has_changes() {
        return Some("Nothing is edited yet.".into());
    }
    if app.edit_target().is_none() {
        return Some(crate::app::edit_target::NO_TARGET.into());
    }
    app.geometry_save_refusal()
}

/// The view a modal transform is driven in, at the pivot's depth.
fn modal_view(camera: &Camera, pivot: Vec3, height: f32) -> ModalView {
    let [f, r, up] = camera.basis();
    let depth = math::dot(math::sub(pivot, camera.eye()), f).max(0.01);
    ModalView {
        right: r,
        up,
        toward: math::scale(f, -1.0),
        units_per_px: 2.0 * depth * (camera.fov_y * 0.5).tan() / height.max(1.0),
    }
}

/// The mouse and the keys over the canvas.
#[allow(clippy::too_many_arguments)]
fn input(
    ui: &Ui,
    app: &App,
    st: &mut ModelEditor,
    target: Target,
    mesh: &Mesh,
    origin: [f32; 2],
    size: [f32; 2],
    hovered: bool,
    actions: &mut Vec<Action>,
) {
    let io = ui.io();
    let mouse = io.mouse_pos();
    let aspect = size[0] / size[1];
    let uv = |p: [f32; 2]| [(p[0] - origin[0]) / size[0], (p[1] - origin[1]) / size[1]];
    let typing = io.want_text_input();

    // A modal transform owns the pointer and the keys until it ends.
    if let Some((modal, start)) = &mut st.modal {
        let pivot_px = st
            .camera
            .project(modal.pivot, aspect)
            .map_or(*start, |p| [origin[0] + p[0] * size[0], origin[1] + p[1] * size[1]]);
        modal.pointer(&modal_view(&st.camera, modal.pivot, size[1]), pivot_px, *start, mouse);
        let shift = io.key_shift();
        for (k, key) in [Key::X, Key::Y, Key::Z].into_iter().enumerate() {
            if ui.is_key_pressed_with_repeat(key, false) {
                modal.axis_key(k, shift);
            }
        }
        let digits = [Key::Key0, Key::Key1, Key::Key2, Key::Key3, Key::Key4, Key::Key5, Key::Key6, Key::Key7, Key::Key8, Key::Key9];
        for (d, key) in digits.into_iter().enumerate() {
            if ui.is_key_pressed(key) {
                modal.type_char(char::from(b'0' + d as u8));
            }
        }
        if ui.is_key_pressed(Key::Period) {
            modal.type_char('.');
        }
        if ui.is_key_pressed(Key::Minus) {
            modal.type_char('-');
        }
        if ui.is_key_pressed(Key::Backspace) {
            modal.backspace();
        }
        let confirm = ui.is_key_pressed_with_repeat(Key::Enter, false)
            || ui.is_key_pressed_with_repeat(Key::KeypadEnter, false)
            || ui.is_mouse_clicked(MouseButton::Left);
        let cancel = ui.is_key_pressed_with_repeat(Key::Escape, false) || ui.is_mouse_clicked(MouseButton::Right);
        if confirm {
            let op = modal.op();
            st.modal = None;
            st.hint = None;
            // The left click that confirmed is no selection click.
            st.down = None;
            actions.extend(modeling::step(target, vec![op]));
        } else if cancel {
            st.modal = None;
        }
        return;
    }

    if hovered {
        // The camera: middle drag orbits (Shift pans), Alt + left drag
        // orbits too, the wheel zooms.
        let [dx, dy] = io.mouse_delta();
        let orbit = ui.is_mouse_down(MouseButton::Middle) || (io.key_alt() && ui.is_mouse_down(MouseButton::Left));
        if orbit && (dx != 0.0 || dy != 0.0) {
            if io.key_shift() {
                st.camera.pan(dx, dy, size[1]);
            } else {
                st.camera.orbit(-dx * 0.01, dy * 0.01);
            }
        }
        let wheel = io.mouse_wheel();
        if wheel != 0.0 {
            st.camera.zoom(0.9f32.powf(wheel));
        }
    }

    // Selection: a click picks, a drag boxes. Shift adds (a click
    // toggles), Ctrl takes away from a box.
    if hovered && !io.key_alt() && ui.is_mouse_clicked(MouseButton::Left) {
        st.down = Some(mouse);
    }
    if let Some(from) = st.down
        && ui.is_mouse_released(MouseButton::Left)
    {
        st.down = None;
        let shift = io.key_shift();
        let subtract = io.key_ctrl() || io.key_super();
        let dragged = (mouse[0] - from[0]).abs() > CLICK_SLACK || (mouse[1] - from[1]).abs() > CLICK_SLACK;
        let ops = if dragged {
            let (a, b) = (uv(from), uv(mouse));
            if subtract {
                let ids = mesh_tool::box_ids(mesh, mesh.selection().mode(), |p| st.camera.project(p, aspect), a, b);
                vec![MeshOp::Select { ids, how: SelectHow::Remove }]
            } else {
                mesh_tool::box_ops(mesh, &st.camera, aspect, a, b, shift)
            }
        } else {
            let at = uv(mouse);
            mesh_tool::click_ops(mesh, &st.camera.ray(at[0], at[1], aspect), shift)
        };
        if !ops.is_empty() {
            actions.extend(modeling::step(target, ops));
        }
    }

    if !hovered || typing {
        return;
    }
    let held = (io.key_ctrl() || io.key_super(), io.key_shift(), io.key_alt());
    if held == (false, false, false) && ui.is_key_pressed_with_repeat(Key::Home, false) {
        st.framed = None;
    }
    if held == (false, false, false) && ui.is_key_pressed_with_repeat(Key::Tab, false) {
        actions.push(Action::Model(ModelAction::Close(target)));
        return;
    }
    for (chord, key) in KEYMAP {
        if (chord.ctrl, chord.shift, chord.alt) != held
            || !imgui_key(chord.key).is_some_and(|k| ui.is_key_pressed_with_repeat(k, false))
        {
            continue;
        }
        match mesh_tool::key_ops(key, &app.modeling.tool.params, mesh, None) {
            Ok(Dispatch::Ops(ops)) => {
                st.hint = None;
                actions.extend(modeling::step(target, ops));
                // What an extrude or a copy made is selected: G moves it, as
                // in Blender.
                if matches!(key, ToolKey::Extrude | ToolKey::Duplicate) {
                    start_modal(st, mesh, ModalKind::Move, mouse, true);
                }
            }
            Ok(Dispatch::Gizmo(grab)) => {
                let kind = match grab {
                    Grab::Move => ModalKind::Move,
                    Grab::Rotate => ModalKind::Rotate,
                    Grab::Scale => ModalKind::Scale,
                };
                start_modal(st, mesh, kind, mouse, false);
            }
            Err(why) => st.hint = Some(why),
        }
    }
}

/// G, R or S on the selection: a modal transform about its centre. After
/// an extrude or a duplicate (`after`) it is a move, whose pivot does not
/// matter, started before the op lands; with nothing selected it says
/// nothing then.
fn start_modal(st: &mut ModelEditor, mesh: &Mesh, kind: ModalKind, mouse: [f32; 2], after: bool) {
    let centre = mesh_tool::selection_centre(mesh);
    match centre {
        Some(pivot) => {
            let toward = math::scale(st.camera.forward(), -1.0);
            st.modal = Some((Modal::new(kind, pivot, toward), mouse));
            st.hint = None;
        }
        None if after => {}
        None => st.hint = Some(format!("{}: select something first", kind.name())),
    }
}

/// The picture of each of the target's materials, for Textured.
fn material_pictures<'a>(app: &App, st: &'a mut ModelEditor, target: Target, materials: usize) -> &'a [Option<Arc<Picture>>] {
    let key = (target, app.session.world_rev());
    if st.pictures.as_ref().is_none_or(|(k, list)| *k != key || list.len() < materials) {
        let list = (0..materials).map(|m| super::uv::picture(app, target, m as u16)).collect();
        st.pictures = Some((key, list));
    }
    st.pictures.as_ref().map_or(&[] as &[_], |(_, list)| list.as_slice())
}

/// The faces, the wire, the selection and the modal's header.
#[allow(clippy::too_many_arguments)]
fn draw(
    ui: &Ui,
    app: &App,
    st: &mut ModelEditor,
    target: Target,
    mesh: &Mesh,
    origin: [f32; 2],
    size: [f32; 2],
    gpu: &mut Gpu<'_>,
    pictures: &mut MapListUi,
) {
    let aspect = size[0] / size[1];
    let camera = st.camera;
    let eye = camera.eye();
    let forward = camera.forward();
    // While a modal runs, the selected verts are drawn where it puts them.
    let moving: BTreeSet<u32> = match &st.modal {
        Some(_) => mesh.selection().verts().filter(|&v| mesh.is_vert(v)).map(|v| v.0).collect(),
        None => BTreeSet::new(),
    };
    let modal = st.modal.as_ref().map(|(m, _)| m.clone());
    let pos = |v: geometry_edit::mesh_edit::VertId| {
        let p = mesh.position(v);
        match &modal {
            Some(m) if moving.contains(&v.0) => m.apply(p),
            _ => p,
        }
    };
    let px = |p: Vec3| {
        camera
            .project(p, aspect)
            .map(|s| [origin[0] + s[0] * size[0], origin[1] + s[1] * size[1]])
    };
    let screen: HashMap<u32, Option<[f32; 2]>> = mesh.vert_ids().map(|v| (v.0, px(pos(v)))).collect();
    let at = |v: geometry_edit::mesh_edit::VertId| screen.get(&v.0).copied().flatten();

    let list = ui.get_window_draw_list();
    let _clip = list.push_clip_rect(origin, [origin[0] + size[0], origin[1] + size[1]], true);
    list.add_rect(origin, [origin[0] + size[0], origin[1] + size[1]], CANVAS).filled(true).build();

    // Faces far to near (the painter's order), each with its outline, so
    // nearer faces hide the edges behind them.
    let mut faces: Vec<(f32, FaceId)> = mesh
        .face_ids()
        .map(|f| {
            let c = math::centroid(&mesh.face_verts(f).into_iter().map(pos).collect::<Vec<_>>());
            (math::dot(math::sub(c, eye), forward), f)
        })
        .collect();
    faces.sort_by(|a, b| b.0.total_cmp(&a.0));
    let materials = mesh.face_ids().map(|f| mesh.face_material(f) as usize + 1).max().unwrap_or(0);
    let textures: Vec<Option<dear_imgui_rs::TextureId>> = if st.shading == Shading::Textured {
        let pics = material_pictures(app, st, target, materials).to_vec();
        pics.iter()
            .enumerate()
            .map(|(m, p)| p.as_ref().and_then(|p| pictures.picture(gpu, &format!("model-edit-{}-{m}", target.id()), p)))
            .collect()
    } else {
        Vec::new()
    };
    let mut front: BTreeSet<u32> = BTreeSet::new();
    for &(_, f) in &faces {
        let verts = mesh.face_verts(f);
        let corners: Option<Vec<[f32; 2]>> = verts.iter().map(|&v| at(v)).collect();
        let Some(c) = corners else {
            continue;
        };
        let normal = mesh.face_normal(f);
        let facing = math::dot(normal, forward) < 0.0;
        if facing {
            front.extend(verts.iter().map(|v| v.0));
        }
        match st.shading {
            Shading::Wire => {
                for k in 0..c.len() {
                    list.add_line(c[k], c[(k + 1) % c.len()], WIRE).thickness(1.0).build();
                }
                continue;
            }
            Shading::Solid | Shading::Textured => {}
        }
        // A headlight: faces toward the eye are bright, edge-on ones dark.
        let light = 0.25 + 0.75 * math::dot(normal, forward).abs();
        let fill = [SURFACE[0] * light, SURFACE[1] * light, SURFACE[2] * light, 1.0];
        let texture = textures.get(mesh.face_material(f) as usize).copied().flatten();
        match texture {
            Some(id) => {
                let uvs: Vec<[f32; 2]> = mesh.face_loops(f).into_iter().map(|l| mesh.corner(l).uv).collect();
                let tint = [light, light, light, 1.0];
                for k in 1..c.len().saturating_sub(1) {
                    list.add_image_quad(id, c[0], c[k], c[k + 1], c[k + 1], uvs[0], uvs[k], uvs[k + 1], uvs[k + 1], tint);
                }
            }
            None => {
                for k in 1..c.len().saturating_sub(1) {
                    list.add_triangle(c[0], c[k], c[k + 1], fill).filled(true).build();
                }
            }
        }
        for k in 0..c.len() {
            list.add_line(c[k], c[(k + 1) % c.len()], EDGE).thickness(1.0).build();
        }
    }

    // The selection over everything, by mode.
    let sel = mesh.selection();
    match sel.mode() {
        SelectMode::Face => {
            for f in sel.faces().filter(|&f| mesh.is_face(f)) {
                let corners: Option<Vec<[f32; 2]>> = mesh.face_verts(f).into_iter().map(at).collect();
                if let Some(c) = corners {
                    for k in 1..c.len().saturating_sub(1) {
                        list.add_triangle(c[0], c[k], c[k + 1], SELECTED_FACE).filled(true).build();
                    }
                }
            }
        }
        SelectMode::Vert => {
            for v in mesh.vert_ids().filter(|v| front.contains(&v.0) && !sel.has_vert(*v)) {
                if let Some(p) = at(v) {
                    list.add_circle(p, 2.0, DOT).filled(true).build();
                }
            }
            for v in sel.verts().filter(|&v| mesh.is_vert(v)) {
                if let Some(p) = at(v) {
                    list.add_circle(p, 3.5, SELECTED).filled(true).build();
                }
            }
        }
        SelectMode::Edge => {}
    }
    for e in sel.edges().filter(|&e| mesh.is_edge(e)) {
        let [a, b] = mesh.edge_verts(e);
        if let (Some(a), Some(b)) = (at(a), at(b)) {
            list.add_line(a, b, SELECTED).thickness(2.0).build();
        }
    }

    // The box being dragged.
    if let Some(from) = st.down {
        let to = ui.io().mouse_pos();
        let lo = [from[0].min(to[0]), from[1].min(to[1])];
        let hi = [from[0].max(to[0]), from[1].max(to[1])];
        if hi[0] - lo[0] > CLICK_SLACK || hi[1] - lo[1] > CLICK_SLACK {
            list.add_rect(lo, hi, BOX).thickness(1.0).build();
        }
    }
    let text = [origin[0] + 8.0, origin[1] + 8.0];
    match (&st.modal, &st.hint) {
        (Some((m, _)), _) => {
            let help = "X Y Z axis (Shift: plane), type a number, Enter or click to apply, Esc or right-click to cancel";
            list.add_text(text, LABEL, m.label());
            list.add_text([text[0], text[1] + 16.0], LABEL, help);
        }
        (None, Some(hint)) => list.add_text(text, HINT, hint),
        (None, None) => {}
    }
}

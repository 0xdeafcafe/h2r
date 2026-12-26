//! The model editor page (docs/apps/studio/model-editor.md): a render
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

use dear_imgui_rs::{Key, MouseButton, Ui};
use geometry_edit::mesh_edit::math::{self, Vec3};
use geometry_edit::mesh_edit::{EdgeId, FaceId, Mesh, MeshOp, Modal, ModalKind, ModalView, SelectHow, SelectMode};
use geometry_edit::{Target, TargetKind};
use scenario_edit::geometry::{Bounds, Camera};

use super::controls::{self, Mark, ToolItem};
use super::map_list::MapListUi;
use super::modeling::tools::{self, Command};
use crate::app::map_pack::Picture;
use crate::app::geometry_kind::GeometryKind;
use crate::app::mesh_tool::{self, AdjustUnit, Dispatch, Grab, KEYMAP, ToolKey};
use crate::theme::tool_glyph::ToolGlyph;
use crate::app::modeling::{self, ModelAction};
use crate::App;
use crate::app::{Action, Doc};
use crate::viewport::Gpu;
use crate::viewport::mesh_tool::imgui_key;

/// A drag shorter than this, in pixels, is a click.
const CLICK_SLACK: f32 = 4.0;
use crate::theme::model_canvas::{BOX, CANVAS, DOT, EDGE, HINT, LABEL, SURFACE, WIRE};

/// How the faces are drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shading {
    #[default]
    Solid,
    Wire,
    Textured,
}

const SHADINGS: [(Shading, Mark, &str); 3] = [
    (Shading::Solid, Mark::Drawn(ToolGlyph::Solid), "Solid"),
    (Shading::Wire, Mark::Drawn(ToolGlyph::Wire), "Wire"),
    (Shading::Textured, Mark::Font(crate::theme::icon::IMAGE), "Textured"),
];

/// The tool rail's width: two tools side by side.
const RAIL_GAP: f32 = 2.0;

/// The last operation followed by the pointer: a drag to the right grows
/// its value, a click applies it, Esc or a right click takes it back.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Adjust {
    /// Where the pointer was when the operation ran.
    start: [f32; 2],
    /// The operation's value, unit and direction when the drag began;
    /// read on the first frame the applied operation shows.
    base: Option<(f32, AdjustUnit, Option<Vec3>)>,
    /// Frames waited for the operation to show (it may have been refused).
    waited: u8,
}

/// What the page keeps between frames.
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
    /// The user closed the page on this target.
    closed: Option<Target>,
    /// The target in edit mode and whether the page was open, last frame
    /// ([`sync`]).
    seen: (Option<Target>, bool),
    /// Why the last command did nothing.
    hint: Option<String>,
    /// Each material's diffuse picture, read once per target and map.
    pictures: Option<((Target, u64), Vec<Option<Arc<Picture>>>)>,
    /// The last operation while the pointer adjusts it.
    adjust: Option<Adjust>,
    /// The edge under the pointer: a loop cut goes through it.
    hover: Option<EdgeId>,
    /// A slow last operation as its card has it, until its drag ends.
    draft: Option<MeshOp>,
}

impl ModelEditor {
    /// Whether the window has the edit-mode keys this frame: the pointer
    /// is over its canvas, or a modal transform is running.
    pub fn has_keys(&self) -> bool {
        self.keys || self.modal.is_some() || self.adjust.is_some()
    }
}

/// The open model section, when the target in edit mode is one.
fn model_target(app: &App) -> Option<Target> {
    crate::viewport::mesh_tool::mesh_target(&app.modeling).filter(|t| t.kind == TargetKind::ModeSection)
}

/// The mesh's bounds, for framing.
fn bounds(mesh: &Mesh) -> Bounds {
    let mut b = Bounds::EMPTY;
    for v in mesh.vert_ids() {
        b.add(mesh.position(v));
    }
    b
}

/// Keep the page with edit mode, run before each frame: a section that
/// enters edit mode brings the page forward (unless the page was closed
/// on that section), edit mode ending closes it, and closing the page
/// while a section is in edit mode leaves it closed on that section.
pub fn sync(app: &mut App, st: &mut ModelEditor) {
    use crate::app::shell::{LinkPage, Page};
    let page = LinkPage::ModelEditor;
    let target = model_target(app);
    let (seen, was_open) = st.seen;
    let mut open = app.link_page_open(page);
    if target != seen {
        match target {
            Some(t) if st.closed != Some(t) => {
                app.open_link_page(page);
                open = true;
            }
            None if open => {
                app.close_link_page(page);
                open = false;
            }
            _ => {}
        }
    } else if was_open && !open {
        closed_on(st, target);
    }
    if app.front_page() != Page::Link(page) {
        st.keys = false;
    }
    st.seen = (target, open);
}

/// The model editor page's body (`LinkPage::ModelEditor`,
/// docs/apps/studio/frame.md, "Tool pages"): the section in edit mode,
/// else what puts one there.
pub fn page(ui: &Ui, app: &App, st: &mut ModelEditor, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, actions: &mut Vec<Action>) {
    // Set again by the canvas when the pointer is over it.
    st.keys = false;
    let mesh = model_target(app).and_then(|t| Some((t, app.modeling.session.mesh(t)?)));
    let Some((target, mesh)) = mesh else {
        st.modal = None;
        crate::ui::controls::view_state(
            ui,
            crate::ui::controls::ViewState::Empty,
            "No model section in edit mode",
            "Pick a model section in World and press Edit: its mesh opens here.",
            None,
        );
        return;
    };
    st.closed = None;
    body(ui, app, st, target, mesh, gpu, pictures, actions);
}

/// The page closed while `target` was in edit mode: it stays shut until
/// another section is.
fn closed_on(st: &mut ModelEditor, target: Option<Target>) {
    st.closed = target;
    st.keys = false;
    st.modal = None;
}

/// The title the model editor's page names: the section in edit mode.
pub fn title(app: &App) -> Option<String> {
    let target = model_target(app)?;
    Some(app.modeling.session.name(target).map_or_else(|| target.id(), str::to_owned))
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
    let kind = app.desk().geometry_kind(target);
    header(ui, app, st, target, mesh, kind, actions);

    // The tools down the left, the mesh beside them.
    let avail = ui.content_region_avail();
    let rail_w = 2.0 * crate::theme::control_h() + RAIL_GAP;
    let mut picked = None;
    crate::theme::fixed_pane(ui, "##model-edit-rail", [rail_w, avail[1].max(64.0)], || picked = rail(ui, mesh));
    ui.same_line_with_spacing(0.0, 6.0);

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
    if let Some(command) = picked {
        rail_command(app, st, target, mesh, command, [origin[0] + size[0] * 0.5, origin[1] + size[1] * 0.5], actions);
    }
    input(ui, app, st, target, mesh, origin, size, hovered, actions);
    draw(ui, app, st, target, mesh, kind, origin, size, gpu, pictures);

    // The last operation's card, at the canvas's lower left.
    let session = &app.modeling.session;
    let last = app.modeling.tool.last.as_ref().filter(|l| l.target == target && l.rev == session.rev());
    match last {
        Some(last) if st.modal.is_none() && st.adjust.is_none() => {
            let (mark, title) = tools::op_look(last.ops.last());
            let extent = tools::extent(mesh);
            let draft = &mut st.draft;
            controls::last_op(ui, "model-edit-last", [origin[0] + 10.0, origin[1] + size[1] - 10.0], mark, title, kind.also_touches(), || {
                tools::last_op_body(ui, last, draft, extent, actions);
            });
        }
        Some(_) => {}
        None => st.draft = None,
    }
}

/// The header: the select mode, the shading, framing, undo, redo and
/// save as icons, the geometry's kind, and the counts, faint, at the end.
fn header(ui: &Ui, app: &App, st: &mut ModelEditor, target: Target, mesh: &Mesh, kind: GeometryKind, actions: &mut Vec<Action>) {
    if let Some(key) = tools::mode_switch(ui, mesh, "model-edit-mode") {
        tools::run(Command::Key(key), &app.modeling.tool.params, mesh, target, actions);
    }
    controls::strip_rule(ui);
    let shading = SHADINGS.iter().position(|(s, ..)| *s == st.shading).unwrap_or(0);
    let looks: Vec<(Mark, &str)> = SHADINGS.iter().map(|(_, mark, name)| (*mark, *name)).collect();
    if let Some(i) = controls::icon_segmented(ui, "model-edit-shading", &looks, shading) {
        st.shading = SHADINGS[i].0;
    }
    controls::strip_rule(ui);
    let (can_undo, can_redo) = app.doc_can(Doc::Map);
    let refusal = save_refusal(app);
    let save_tip = if app.edit_target().is_none() { "Save to Unsorted" } else { "Save to package" };
    let icon = crate::theme::icon::FOCUS;
    let verbs = [
        ToolItem::new(Mark::Font(icon), "model-edit-frame", "Frame the model (Home)"),
        ToolItem::new(Mark::Font(crate::theme::icon::UNDO), "model-edit-undo", "Undo").off((!can_undo).then_some("Nothing to undo")),
        ToolItem::new(Mark::Font(crate::theme::icon::REDO), "model-edit-redo", "Redo").off((!can_redo).then_some("Nothing to redo")),
        ToolItem::new(Mark::Font(crate::theme::icon::SAVE), "model-edit-save", save_tip).off(refusal),
    ];
    match controls::icon_toolbar(ui, &[verbs.as_slice()]) {
        Some((_, 0)) => st.framed = None,
        Some((_, 1)) => actions.push(Action::UndoDoc(Doc::Map)),
        Some((_, 2)) => actions.push(Action::RedoDoc(Doc::Map)),
        Some(_) => actions.push(Action::Model(ModelAction::SaveToTarget)),
        None => {}
    }
    controls::strip_rule(ui);
    tools::kind_badge(ui, kind);

    // The live counts and the write class: a status, faint, not a control.
    let s = mesh.stats();
    let class = app
        .modeling
        .session
        .check(Some(target))
        .first()
        .map_or("unchanged", |c| c.class.name())
        .replace('_', " ");
    let selected = match mesh.selection().mode() {
        SelectMode::Vert => s.selected_verts,
        SelectMode::Edge => s.selected_edges,
        SelectMode::Face => s.selected_faces,
    };
    let status = format!(
        "{} verts \u{b7} {} faces \u{b7} {} tris \u{b7} {} selected \u{b7} {class}",
        crate::theme::thousands(s.verts),
        crate::theme::thousands(s.faces),
        crate::theme::thousands(s.triangles),
        crate::theme::thousands(selected)
    );
    controls::same_line_with_room(ui, ui.calc_text_size(&status)[0] + 12.0);
    controls::readout(ui, &status, Some(crate::theme::FAINT));
}

/// The tool rail: every tool as an icon, two across, group under group.
/// The command clicked.
fn rail(ui: &Ui, mesh: &Mesh) -> Option<Command> {
    let mut picked = None;
    let mut groups = vec![tools::TRANSFORM.to_vec()];
    groups.extend(tools::edit_groups(true));
    for (g, group) in groups.iter().enumerate() {
        if g > 0 {
            // A hairline between groups.
            let [x, y] = ui.cursor_screen_pos();
            ui.dummy([2.0 * crate::theme::control_h() + RAIL_GAP, 5.0]);
            crate::theme::paint().add_line([x + 4.0, y + 2.5], [x + 2.0 * crate::theme::control_h() + RAIL_GAP - 4.0, y + 2.5], crate::theme::RULE).build();
        }
        for (i, command) in group.iter().enumerate() {
            if i % 2 == 1 {
                ui.same_line_with_spacing(0.0, RAIL_GAP);
            }
            if controls::icon_tool(ui, &tools::item(*command, mesh, "model-edit-tool")) {
                picked = Some(*command);
            }
        }
    }
    picked
}

/// A tool of the rail: a transform starts its modal drag about the
/// selection from `centre` (the canvas's middle), anything else applies
/// its ops and leaves the card to adjust them.
fn rail_command(app: &App, st: &mut ModelEditor, target: Target, mesh: &Mesh, command: Command, centre: [f32; 2], actions: &mut Vec<Action>) {
    let grab = match command {
        Command::Key(ToolKey::Move) => Some(ModalKind::Move),
        Command::Key(ToolKey::Rotate) => Some(ModalKind::Rotate),
        Command::Key(ToolKey::Scale) => Some(ModalKind::Scale),
        _ => None,
    };
    match grab {
        Some(kind) => start_modal(st, mesh, kind, centre, false),
        None => {
            st.hint = None;
            tools::run(command, &app.modeling.tool.params, mesh, target, actions);
        }
    }
}

/// Why Save would be refused now, said before the click.
fn save_refusal(app: &App) -> Option<String> {
    if !app.modeling.session.has_changes() {
        return Some("Nothing is edited yet.".into());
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

    // The last operation follows the pointer until a click or Esc.
    if let Some(adjust) = st.adjust.take() {
        st.adjust = adjusting(ui, app, st, target, mesh, size, adjust, actions);
        return;
    }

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
            actions.extend(modeling::step(target, vec![op]).map(Action::Model));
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

    // The edge under the pointer: where a loop cut would go.
    st.hover = if hovered && st.down.is_none() {
        let at = uv(mouse);
        mesh_tool::pick(mesh, SelectMode::Edge, &st.camera.ray(at[0], at[1], aspect)).map(EdgeId)
    } else {
        None
    };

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
            actions.extend(modeling::step(target, ops).map(Action::Model));
        }
    }

    if !hovered || typing {
        return;
    }
    // Over the model Tab ends the edit, and does not start the kit's ring.
    crate::ui::kit::keys::hold_tab();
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
        match mesh_tool::key_ops(key, &app.modeling.tool.params, mesh, st.hover) {
            Ok(Dispatch::Ops(ops)) => {
                st.hint = None;
                // What the pointer does next: a copy is moved (G, as in
                // Blender); an op with a value to drag follows the pointer.
                if key == ToolKey::Duplicate {
                    start_modal(st, mesh, ModalKind::Move, mouse, true);
                } else if ops.last().is_some_and(|op| mesh_tool::adjusting(op).is_some()) {
                    st.adjust = Some(Adjust { start: mouse, base: None, waited: 0 });
                }
                actions.extend(modeling::step(target, ops).map(Action::Model));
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

/// One frame of the last operation following the pointer: its value
/// from how far right the pointer has gone since it ran, applied in its
/// place (`ModelAction::RedoLast`). A click or Enter keeps it; Esc or a
/// right click undoes it. The adjustment to carry on with, if any.
#[allow(clippy::too_many_arguments)]
fn adjusting(
    ui: &Ui,
    app: &App,
    st: &mut ModelEditor,
    target: Target,
    mesh: &Mesh,
    size: [f32; 2],
    mut adjust: Adjust,
    actions: &mut Vec<Action>,
) -> Option<Adjust> {
    let session = &app.modeling.session;
    let last = app.modeling.tool.last.as_ref().filter(|l| l.target == target && l.rev == session.rev());
    let Some((last, op)) = last.and_then(|l| Some((l, l.ops.last()?))) else {
        // Not applied yet, or refused: give it a few frames, then let go.
        adjust.waited += 1;
        return (adjust.waited < 4).then_some(adjust);
    };
    let (from, unit, dir) = match adjust.base {
        Some(base) => base,
        None => {
            let a = mesh_tool::adjusting(op)?;
            adjust.base = Some((a.value, a.unit, a.dir));
            (a.value, a.unit, a.dir)
        }
    };
    let cancel = ui.is_key_pressed_with_repeat(Key::Escape, false) || ui.is_mouse_clicked(MouseButton::Right);
    if cancel {
        actions.push(Action::UndoDoc(Doc::Map));
        return None;
    }
    let confirm = ui.is_key_pressed_with_repeat(Key::Enter, false)
        || ui.is_key_pressed_with_repeat(Key::KeypadEnter, false)
        || ui.is_mouse_clicked(MouseButton::Left);
    if confirm {
        // The click that kept it is no selection click.
        st.down = None;
        return None;
    }
    let pivot = mesh_tool::selection_centre(mesh).unwrap_or_else(|| math::add(st.camera.eye(), st.camera.forward()));
    let per_px = modal_view(&st.camera, pivot, size[1]).units_per_px;
    let value = mesh_tool::adjust_drag(from, unit, ui.io().mouse_pos()[0] - adjust.start[0], per_px);
    let next = mesh_tool::adjusted(op, value, dir);
    if next != *op {
        let mut ops = last.ops.clone();
        if let Some(slot) = ops.last_mut() {
            *slot = next;
        }
        actions.push(Action::Model(ModelAction::RedoLast { ops }));
    }
    Some(adjust)
}

/// What the canvas says while the last operation follows the pointer:
/// its name and its value as it stands.
fn adjust_label(op: &MeshOp) -> Option<String> {
    let a = mesh_tool::adjusting(op)?;
    let (_, name) = tools::op_look(Some(op));
    Some(match a.unit {
        AdjustUnit::Length => format!("{name} {:.3}", a.value),
        AdjustUnit::Factor => format!("{name} {:.0}%", a.value * 100.0),
        AdjustUnit::Count => format!("{name} \u{d7} {:.0}", a.value),
    })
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
    kind: GeometryKind,
    origin: [f32; 2],
    size: [f32; 2],
    gpu: &mut Gpu<'_>,
    pictures: &mut MapListUi,
) {
    // The selection wears its geometry's kind.
    let (selected, selected_face) = (kind.outline(), kind.face());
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
    let lit = app.lit();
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
                // Not lit, the texture alone: the headlight is for the shape.
                let shade = if lit { light } else { 1.0 };
                let tint = [shade, shade, shade, 1.0];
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
                        list.add_triangle(c[0], c[k], c[k + 1], selected_face).filled(true).build();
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
                    list.add_circle(p, 3.5, selected).filled(true).build();
                }
            }
        }
        SelectMode::Edge => {}
    }
    for e in sel.edges().filter(|&e| mesh.is_edge(e)) {
        let [a, b] = mesh.edge_verts(e);
        if let (Some(a), Some(b)) = (at(a), at(b)) {
            if let Some(second) = kind.second_outline() {
                list.add_line(a, b, second).thickness(4.0).build();
            }
            list.add_line(a, b, selected).thickness(2.0).build();
        }
    }
    // The edge under the pointer, in edge mode: where a loop cut goes.
    if let Some(e) = st.hover.filter(|&e| sel.mode() == SelectMode::Edge && mesh.is_edge(e) && st.modal.is_none()) {
        let [a, b] = mesh.edge_verts(e);
        if let (Some(a), Some(b)) = (at(a), at(b)) {
            list.add_line(a, b, HINT).thickness(1.5).build();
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
    if let Some(adjust) = &st.adjust {
        // The operation following the pointer: its value, and the drag.
        let last = app.modeling.tool.last.as_ref().filter(|l| l.target == target);
        if let Some(label) = last.and_then(|l| l.ops.last()).and_then(adjust_label) {
            list.add_text(text, LABEL, label);
            list.add_text([text[0], text[1] + 16.0], LABEL, "Drag right for more, click or Enter to apply, Esc or right-click to cancel");
        }
        let to = ui.io().mouse_pos();
        list.add_line(adjust.start, [to[0], adjust.start[1]], HINT).thickness(1.0).build();
        list.add_circle([to[0], adjust.start[1]], 3.0, HINT).filled(true).build();
        return;
    }
    if mesh.face_count() == 0 {
        // Nothing to edit: say what would put something here.
        let line = "This section has no faces. Undo, or leave edit mode and pick another section";
        let w = ui.calc_text_size(line)[0];
        list.add_text([origin[0] + (size[0] - w) * 0.5, origin[1] + size[1] * 0.5], LABEL, line);
        return;
    }
    if st.modal.is_none() && st.hint.is_none() && sel.is_empty() {
        // Nothing selected: what to do, quiet, at the foot.
        let line = "Click to select \u{b7} drag a box \u{b7} double-click a loop \u{b7} then pick a tool";
        let w = ui.calc_text_size(line)[0];
        list.add_text([origin[0] + size[0] - w - 10.0, origin[1] + size[1] - 24.0], crate::theme::FAINT, line);
    }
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

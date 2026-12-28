//! The whole BSP in the viewport (docs/apps/studio/bsp-editing.md, "The
//! whole BSP"), as Blender's edit mode: a click picks across every
//! cluster, a left drag boxes, lassoes or paints the selection (the strip
//! chooses; Shift+B and C too), the keymap runs on the whole selection, G, R and
//! S start a live drag that X, Y and Z constrain (Shift for the plane) and
//! a typed number sets, with proportional editing (O) whose falloff circle
//! is drawn round the pivot and whose radius the wheel changes; Enter or a
//! click keeps it, Esc or a right click takes it back. With Paint on, a
//! left drag paints the base map of the face under the pointer.
//!
//! E, I, B and K try the operation they name, which then follows
//! the pointer or a typed number ([`super::bsp_build`]), as the Geometry
//! tool's tiles do. The edges the edits opened are drawn red.
//!
//! Every edit is a `WholeAction` (`app::bsp_whole`), the one the agent API
//! sends; this reads the mouse and the keys and draws.

use dear_imgui_rs::{Key, MouseButton, Ui};
use geometry_edit::mesh_edit::math::{self, Vec3};
use geometry_edit::mesh_edit::{FaceId, Mesh, MeshOp, Modal, ModalKind, SelectHow, SelectMode};
use scenario_edit::geometry::Camera;

use super::bsp_area::{CHIP_FILL, CHIP_TEXT, draw_triangles};
use super::picture_depth::Depth;
use super::selection_outline::{Outline, Style};
use super::mesh_tool::{face_triangles, imgui_key};
use super::StageAction;
use super::bsp_build::{self, End, Follow, Over};
use super::desk::Desk;
use super::stage::Stage;
use crate::app::bsp_build::{BuildOp, BuildTools};
use crate::app::bsp_edit::BspAction;
use crate::app::bsp_whole::{SelectTool, WholeAction, WholeSelect, WholeShape};
use crate::app::mesh_tool::{self, KEYMAP, ToolKey};
use crate::ui::kit::run;
use crate::ui::kit::marks;

/// A drag shorter than this on both axes, in the picture's 0..1, is a
/// click.
const CLICK_SLACK: f32 = 0.008;
/// Segments of a drawn circle.
const SEGMENTS: usize = 48;
/// Lasso points closer than this (pixels) are one.
const LASSO_STEP: f32 = 4.0;
const BOX: [f32; 4] = [1.0, 1.0, 1.0, 0.8];
const HINT: [f32; 4] = [1.0, 0.85, 0.2, 1.0];
const SOFT: [f32; 4] = [0.95, 0.75, 0.25, 0.9];

/// A modal G, R or S on the whole selection.
#[derive(Debug)]
struct Drag {
    modal: Modal,
    /// Where the pointer was when it started, in pixels.
    start: [f32; 2],
    /// What the last frame sent, so an unmoved pointer sends nothing.
    sent: Option<([[f32; 4]; 3], f32)>,
    /// The move after an extrude or a copy: the new part alone, never
    /// the ground it was made from.
    rigid: bool,
}

/// What a left drag in the World is doing.
#[derive(Debug, PartialEq)]
enum Gesture {
    /// Down at this point of the picture (0..1): a click or a box.
    Down([f32; 2]),
    Lasso(Vec<[f32; 2]>),
    /// Paint selection dabs, merged into one step.
    PaintSelect,
    /// A paint stroke on a base map.
    Paint,
}

/// What the whole BSP keeps between frames in the viewport.
#[derive(Debug, Default)]
pub struct WholeInput {
    drag: Option<Drag>,
    gesture: Option<Gesture>,
    /// The gizmo's matrix when its drag began, and as it is now.
    pub(super) gizmo: Option<([f32; 16], [f32; 16])>,
    /// A right click this frame ended a drag: the camera leaves it alone.
    ate_right: bool,
    /// The wheel changed the soft radius this frame: no zoom.
    ate_wheel: bool,
    hint: Option<String>,
    /// A copy was sent: a move follows it next frame.
    pending_grab: bool,
    /// The operation being tried: what the pointer and the keys do to it.
    follow: Follow,
    face_outline: Outline,
    face_hover: Outline,
    under_face: Option<(geometry_edit::Target, FaceId)>,
    hover_key: Option<(Vec3, Vec3, u64)>,
    /// Where the picture was drawn last (origin, size), for the keys' ray.
    rect: Option<([f32; 2], [f32; 2], Camera)>,
}

/// The operation a key tries, for the keys that name one with a number.
fn tried_by(key: ToolKey) -> Option<BuildOp> {
    Some(match key {
        ToolKey::Extrude => BuildOp::Pull,
        ToolKey::Inset => BuildOp::Inset,
        ToolKey::Bevel => BuildOp::Bevel,
        ToolKey::LoopCut => BuildOp::Cut,
        _ => return None,
    })
}

fn whole(a: WholeAction) -> StageAction {
    StageAction::Bsp(BspAction::Whole(a))
}


impl WholeInput {
    /// The camera leaves the right click and the wheel alone this frame.
    pub fn ate_right(&self) -> bool {
        self.ate_right
    }
    pub fn ate_wheel(&self) -> bool {
        self.ate_wheel
    }

    /// A move, a selection or a stroke is in the hand: Escape is for it.
    /// An operation being tried is the shell's to put back
    /// (`App::step_out`), so it is not one of these.
    pub(super) fn under_way(&self) -> bool {
        self.drag.is_some() || self.gesture.is_some() || self.gizmo.is_some()
    }

    /// G, R or S: a modal drag about the whole selection's centre.
    fn start(&mut self, desk: &Desk<'_>, kind: ModalKind, mouse: [f32; 2], rigid: bool) {
        let Some(pivot) = desk.whole_frame().1 else {
            self.hint = Some(format!("{}: select something first", kind.name()));
            return;
        };
        let camera = self.rect.map_or(*desk.session.camera(), |(_, _, c)| c);
        let toward = math::scale(camera.forward(), -1.0);
        self.drag = Some(Drag { modal: Modal::new(kind, pivot, toward), start: mouse, sent: None, rigid });
        self.hint = None;
    }

    /// The keymap with the whole BSP open. Answers whether the whole BSP
    /// has the keys (so the level's own stand down).
    pub fn keys(&mut self, ui: &Ui, desk: &Desk<'_>, hovered: bool, actions: &mut Vec<StageAction>) -> bool {
        if desk.bsp.whole.is_none() {
            return false;
        }
        // A drag reads its own keys (`run`).
        if self.drag.is_some() || desk.whole_trying().is_some() {
            return true;
        }
        let io = ui.io();
        let held = (io.key_ctrl() || io.key_super(), io.key_shift(), io.key_alt());
        let pressed = |k: Key| ui.is_key_pressed_with_repeat(k, false);
        if held == (false, true, false) && pressed(Key::B) {
            let mut tools = desk.bsp.whole_tools.clone();
            (tools.select, tools.paint) = (SelectTool::Box, false);
            actions.push(StageAction::Bsp(BspAction::WholeTools(tools)));
            return true;
        }
        if held == (false, false, false) {
            if pressed(Key::Tab) {
                actions.push(StageAction::LeaveGeometry);
                return true;
            }
            // 4 whole pieces, as 1, 2 and 3 pick a corner, an edge and a face.
            if pressed(Key::Key4) {
                let build = BuildTools { piece: true, ..desk.bsp.build };
                actions.push(StageAction::Bsp(BspAction::BuildTools(build)));
                actions.push(whole(WholeAction::Op { ops: vec![MeshOp::Mode { mode: SelectMode::Face }], merge: None }));
                return true;
            }
            if let Some((_, op)) = [(Key::B, BuildOp::Bevel), (Key::K, BuildOp::Cut)].into_iter().find(|&(key, _)| pressed(key)) {
                let ray = (op == BuildOp::Cut && hovered).then(|| self.ray_at(io.mouse_pos())).flatten();
                self.hint = None;
                actions.push(whole(WholeAction::Try { op, tools: desk.bsp.build.started(op), ray }));
                return true;
            }
            // O proportional, C paint selection, P paint the texture.
            let mut t = desk.bsp.whole_tools.clone();
            let changed = if pressed(Key::O) {
                t.soft = !t.soft;
                true
            } else if pressed(Key::C) {
                (t.select, t.paint) = (SelectTool::Paint, false);
                true
            } else if pressed(Key::P) {
                t.paint = !t.paint;
                true
            } else {
                false
            };
            if changed {
                actions.push(StageAction::Bsp(BspAction::WholeTools(t)));
                return true;
            }
        }
        let mouse = io.mouse_pos();
        for (chord, key) in KEYMAP {
            if (chord.ctrl, chord.shift, chord.alt) != held || !imgui_key(chord.key).is_some_and(pressed) {
                continue;
            }
            match key {
                ToolKey::Move => self.start(desk, ModalKind::Move, mouse, false),
                ToolKey::Rotate => self.start(desk, ModalKind::Rotate, mouse, false),
                ToolKey::Scale => self.start(desk, ModalKind::Scale, mouse, false),
                other => {
                    self.hint = None;
                    let ray = hovered.then(|| self.ray_at(mouse)).flatten();
                    if let Some(op) = tried_by(other) {
                        actions.push(whole(WholeAction::Try { op, tools: desk.bsp.build.started(op), ray }));
                        continue;
                    }
                    actions.push(whole(WholeAction::Key { key: other, ray }));
                    // The copy follows the pointer (G).
                    if other == ToolKey::Duplicate {
                        self.pending_grab = true;
                    }
                }
            }
        }
        true
    }

    fn ray_at(&self, mouse: [f32; 2]) -> Option<([f32; 3], [f32; 3])> {
        let (origin, size, camera) = self.rect?;
        let uv = [(mouse[0] - origin[0]) / size[0], (mouse[1] - origin[1]) / size[1]];
        let ray = camera.ray(uv[0], uv[1], size[0] / size[1].max(1.0));
        Some((ray.origin, ray.dir))
    }

    /// One frame of the pointer, and the overlay, while the whole BSP is
    /// open. Answers whether the pointer is the whole BSP's (over the
    /// picture) and whether a drag holds it, as the sculpt brush does.
    pub fn run(&mut self, ui: &Ui, stage: &mut dyn Stage, origin: [f32; 2], size: [f32; 2], camera: &Camera, hovered: bool, depth: &Depth) -> (bool, bool) {
        let aspect = size[0] / size[1].max(1.0);
        self.ate_right = false;
        self.ate_wheel = false;
        if stage.desk().bsp.whole.is_none() {
            *self = WholeInput::default();
            return (false, false);
        }
        self.rect = Some((origin, size, *camera));
        let camera = *camera;
        let io = ui.io();
        let mouse = io.mouse_pos();
        let uv = [(mouse[0] - origin[0]) / size[0], (mouse[1] - origin[1]) / size[1]];
        let inside = uv.iter().all(|c| (0.0..=1.0).contains(c));
        let ray = camera.ray(uv[0], uv[1], aspect);
        let tools = stage.desk().bsp.whole_tools.clone();

        if std::mem::take(&mut self.pending_grab) {
            self.start(&stage.desk(), ModalKind::Move, mouse, true);
        }

        // A modal drag owns the pointer and the keys until it ends.
        if let Some(drag) = &mut self.drag {
            self.under_face = None;
            self.hover_key = None;
            let pivot_px = camera
                .project(drag.modal.pivot, aspect)
                .map_or(drag.start, |p| [origin[0] + p[0] * size[0], origin[1] + p[1] * size[1]]);
            drag.modal.pointer(&run::seen(&camera, drag.modal.pivot, size[1]), pivot_px, drag.start, mouse);
            run::axes(ui, &mut drag.modal, 3, true);
            run::typed(ui, &mut drag.modal);
            if ui.is_key_pressed_with_repeat(Key::O, false) {
                let desk = stage.desk_mut();
                desk.bsp.whole_tools.soft = !desk.bsp.whole_tools.soft;
            }
            // The wheel (and Page Up, Page Down) grows and shrinks the
            // falloff, as Blender's proportional edit does.
            let wheel = io.mouse_wheel()
                + if ui.is_key_pressed(Key::PageUp) { 1.0 } else { 0.0 }
                - if ui.is_key_pressed(Key::PageDown) { 1.0 } else { 0.0 };
            if wheel != 0.0 && stage.desk().bsp.whole_tools.soft {
                let desk = stage.desk_mut();
                let r = &mut desk.bsp.whole_tools.radius;
                *r = (*r * 1.15f32.powf(wheel)).clamp(0.05, 500.0);
                self.ate_wheel = true;
            }
            let t = &stage.desk().bsp.whole_tools;
            let now = (drag.modal.affine().rows, if drag.rigid { 0.0 } else { t.drag_radius() });
            let falloff = t.falloff;
            if drag.sent != Some(now) {
                drag.sent = Some(now);
                let sent = stage.perform(
                    whole(WholeAction::Drag(WholeShape::Transform {
                        matrix: now.0,
                        pivot: Some(drag.modal.pivot),
                        radius: now.1,
                        falloff,
                    })),
                );
                self.hint = sent.err().map(|r| r.to_string());
            }
            let confirm = ui.is_key_pressed_with_repeat(Key::Enter, false)
                || ui.is_key_pressed_with_repeat(Key::KeypadEnter, false)
                || ui.is_mouse_clicked(MouseButton::Left);
            let cancel = ui.is_key_pressed_with_repeat(Key::Escape, false) || ui.is_mouse_clicked(MouseButton::Right);
            let pivot = drag.modal.pivot;
            let label = drag.modal.label();
            if confirm || cancel {
                self.drag = None;
                self.ate_right = cancel;
                stage.dispatch(whole(WholeAction::DragEnd { cancel }));
            }
            self.draw(ui, &stage.desk(), &camera, origin, size, aspect, depth, None, Some((pivot, label)));
            return (true, true);
        }

        // An operation being tried has the pointer and the keys too, but
        // for the camera's.
        let trying = stage.desk().whole_trying().cloned();
        if let Some(trying) = trying {
            self.under_face = None;
            self.hover_key = None;
            self.gesture = None;
            let over = Over { mouse, on: hovered && inside, view: run::seen(&camera, trying.about.0, size[1]) };
            let picture = marks::Over::new(origin, size);
            let arms = if trying.op == BuildOp::Pull {
                bsp_build::pull_arrows(trying.about.0, &camera, size)
            } else {
                None
            };
            let arrow = arms.as_ref().filter(|_| over.on && !io.key_alt()).and_then(|arms| picture.arm_at(arms, mouse));
            if let Some(end) = self.follow.run(ui, stage, &trying, &over, arrow) {
                self.ate_right = end == End::PutBack;
                self.follow = Follow::default();
                stage.dispatch(whole(WholeAction::DragEnd { cancel: end == End::PutBack }));
            }
            self.hint = None;
            self.draw(ui, &stage.desk(), &camera, origin, size, aspect, depth, None, None);
            let desk = stage.desk();
            if let Some(now) = desk.whole_trying() {
                let says = bsp_build::label(now.op, &desk.bsp.build, &self.follow);
                let value = bsp_build::PULL_WAYS.iter().position(|&way| way == desk.bsp.build.way)
                    .filter(|_| arms.is_some() && now.error.is_none()).map(|axis| (axis, says.as_str()));
                if let Some(arms) = arms {
                    picture.axis_arrows(ui, &arms, value, arrow);
                }
                if inside && value.is_none() {
                    let list = ui.get_window_draw_list();
                    bsp_build::draw_chip(ui, &list, mouse, &says, now.error.as_deref());
                }
            }
            return (hovered && inside, false);
        }
        self.follow = Follow::default();

        let alt = io.key_alt();
        let cmd = io.key_ctrl() || io.key_super();
        let shift = io.key_shift();
        // The surface under the pointer, for the tools that follow it.
        let follows = tools.paint || tools.select == SelectTool::Paint;
        let hit = (inside && follows).then(|| stage.desk().whole_hit(&ray)).flatten();

        // The pointer goes down: what the drag will be.
        if hovered && inside && !alt && self.gesture.is_none() && ui.is_mouse_clicked(MouseButton::Left) {
            self.gesture = Some(if tools.paint {
                Gesture::Paint
            } else {
                match tools.select {
                    SelectTool::Box => Gesture::Down(uv),
                    SelectTool::Lasso => Gesture::Lasso(vec![uv]),
                    SelectTool::Paint => {
                        // A fresh paint selection replaces the selection
                        // unless Shift adds to it or Ctrl takes from it.
                        if !shift && !cmd {
                            stage.dispatch(whole(WholeAction::Select(WholeSelect::None)));
                        }
                        Gesture::PaintSelect
                    }
                }
            });
        }
        // Escape drops a box or a lasso: nothing is selected by it.
        if ui.is_key_pressed_with_repeat(Key::Escape, false) && matches!(self.gesture, Some(Gesture::Down(_) | Gesture::Lasso(_))) {
            self.gesture = None;
        }
        let down = ui.is_mouse_down(MouseButton::Left);
        match &mut self.gesture {
            Some(Gesture::Lasso(points)) if down => {
                let last = *points.last().expect("a lasso starts with a point");
                if ((uv[0] - last[0]) * size[0]).hypot((uv[1] - last[1]) * size[1]) > LASSO_STEP {
                    points.push(uv);
                }
            }
            Some(Gesture::PaintSelect) if down => {
                if let Some(h) = hit {
                    let how = if cmd { SelectHow::Remove } else { SelectHow::Add };
                    stage.dispatch(whole(WholeAction::SelectDrag(WholeSelect::Sphere { centre: h.point, radius: tools.select_radius, how })));
                }
            }
            Some(Gesture::Paint) if down && hit.is_some() => {
                // A face with nothing to paint ends the stroke and says why.
                if let Err(why) = stage.perform(whole(WholeAction::Paint { origin: ray.origin, dir: ray.dir })) {
                    self.hint = Some(why.to_string());
                    self.gesture = None;
                    stage.dispatch(whole(WholeAction::PaintEnd));
                } else {
                    self.hint = None;
                }
            }
            _ => {}
        }
        if !down && let Some(g) = self.gesture.take() {
            let how = if cmd {
                SelectHow::Remove
            } else if shift {
                SelectHow::Add
            } else {
                SelectHow::Set
            };
            let screen = |shape: Vec<[f32; 2]>| WholeSelect::Screen { camera, aspect, shape, mode: None, how, facing: true };
            // The Geometry tool's Piece takes the whole piece under a click.
            let extend = shift || cmd;
            let pick = if stage.desk().bsp.build.piece {
                WholeAction::PickPiece { origin: ray.origin, dir: ray.dir, extend }
            } else {
                WholeAction::Pick { origin: ray.origin, dir: ray.dir, extend, mode: None }
            };
            match g {
                Gesture::Down(from) => {
                    let dragged = (uv[0] - from[0]).abs() > CLICK_SLACK || (uv[1] - from[1]).abs() > CLICK_SLACK;
                    if dragged {
                        stage.dispatch(whole(WholeAction::Select(screen(vec![from, uv]))));
                    } else {
                        stage.dispatch(whole(pick));
                    }
                }
                Gesture::Lasso(points) if points.len() >= 3 => stage.dispatch(whole(WholeAction::Select(screen(points)))),
                Gesture::Lasso(_) => stage.dispatch(whole(pick)),
                Gesture::PaintSelect => stage.dispatch(whole(WholeAction::DragEnd { cancel: false })),
                Gesture::Paint => stage.dispatch(whole(WholeAction::PaintEnd)),
            }
        }
        let desk = stage.desk();
        let pointer_key = (hovered && inside && !alt && !follows && self.gesture.is_none())
            .then_some((ray.origin, ray.dir, desk.modeling.session.rev()));
        if pointer_key != self.hover_key {
            self.hover_key = pointer_key;
            self.under_face = pointer_key.and_then(|_| desk.whole_hit(&ray)).map(|hit| (hit.target, hit.face));
        }
        let cursor = hit.filter(|_| hovered && !alt).map(|h| (h.point, h.normal));
        self.draw(ui, &desk, &camera, origin, size, aspect, depth, cursor, None);
        (hovered && inside, self.gesture.is_some())
    }

    /// The selection over every cluster, the gesture being drawn, the
    /// brush at the cursor and the drag's falloff circle and header.
    #[allow(clippy::too_many_arguments)]
    fn draw(
        &mut self,
        ui: &Ui,
        desk: &Desk<'_>,
        camera: &Camera,
        origin: [f32; 2],
        size: [f32; 2],
        aspect: f32,
        depth: &Depth,
        cursor: Option<(Vec3, Vec3)>,
        drag: Option<(Vec3, String)>,
    ) {
        let tools = &desk.bsp.whole_tools;
        let px = |p: Vec3| camera.project(p, aspect).map(|s| [origin[0] + s[0] * size[0], origin[1] + s[1] * size[1]]);
        let list = ui.get_window_draw_list();
        let _clip = list.push_clip_rect(origin, [origin[0] + size[0], origin[1] + size[1]], true);
        let kind = crate::app::geometry_kind::SCULPT;
        let outline = kind.outline();
        let targets = desk.whole_targets();
        let selected = targets.iter().filter_map(|&t| desk.modeling.session.mesh(t))
            .filter(|mesh| !mesh.selection().is_empty()).collect::<Vec<_>>();
        let rect = [origin[0], origin[1], size[0], size[1]];
        let key = (desk.session.world_rev(), desk.modeling.session.rev(), targets.as_slice(),
            desk.layers.visible(scenario_edit::layers::LayerId::Structure));
        if let Some((target, face)) = self.under_face
            && let Some(mesh) = desk.modeling.session.mesh(target)
            && mesh.selection().mode() == SelectMode::Face
            && !mesh.selection().faces().any(|f| f == face)
        {
            let triangles = || face_triangles(mesh, face);
            draw_triangles(&mut self.face_hover, ui, camera, rect, (key, target, face), Style::Hovered, Some(depth),
                triangles);
        }
        let faces = selected.iter().filter(|mesh| mesh.selection().mode() == SelectMode::Face)
            .flat_map(|mesh| mesh.selection().faces().flat_map(move |face| face_triangles(mesh, face)));
        draw_triangles(&mut self.face_outline, ui, camera, rect, key, Style::Selected, Some(depth), || faces);
        for mesh in selected {
            if mesh.selection().mode() != SelectMode::Face {
                draw_handles(&list, mesh, &px, outline);
            }
        }
        super::mesh_tool::surgery_lines(desk, |a, b, colour, width| {
            if let (Some(a), Some(b)) = (px(a), px(b)) {
                list.add_line(a, b, colour).thickness(width).build();
            }
        });
        if let Some(health) = desk.whole_health_seen() {
            bsp_build::draw_opened(&list, &health.seal, &px);
            let seen = |p: Vec3| px(p).filter(|at| (0..2).all(|i| at[i] >= origin[i] && at[i] <= origin[i] + size[i]));
            bsp_build::draw_notes(ui, &list, desk, health, &seen);
        }
        if let Some(trying) = desk.whole_trying() {
            bsp_build::draw_plane(&list, &desk.bsp.build, trying, &px);
        }

        if drag.is_none() && self.gesture.is_none()
            && let Some(cut) = desk.surgery.last(&desk.modeling.session)
        {
            let active = desk.surgery.instance.filter(|&(d, _)| cut.placed.is_some_and(|(own, _)| d == own));
            let at = active.and_then(|(d, p)| Some(desk.modeling.session.snipped().get(d)?.placements.get(p)?.position))
                .unwrap_or(cut.at);
            if let (Some(a), Some(b)) = (px(cut.origin), px(at)) {
                crate::ui::kit::overlay::offset_connector(ui, a, b, origin, size, &cut.offset(at));
            }
        }

        // The gesture.
        let at = |uv: [f32; 2]| [origin[0] + uv[0] * size[0], origin[1] + uv[1] * size[1]];
        match &self.gesture {
            Some(Gesture::Down(from)) => {
                let (a, b) = (at(*from), ui.io().mouse_pos());
                if (a[0] - b[0]).abs() > 2.0 || (a[1] - b[1]).abs() > 2.0 {
                    list.add_rect([a[0].min(b[0]), a[1].min(b[1])], [a[0].max(b[0]), a[1].max(b[1])], BOX).thickness(1.0).build();
                }
            }
            Some(Gesture::Lasso(points)) => {
                for w in points.windows(2) {
                    list.add_line(at(w[0]), at(w[1]), BOX).thickness(1.0).build();
                }
                if let (Some(first), Some(last)) = (points.first(), points.last()) {
                    list.add_line(at(*last), at(*first), [1.0, 1.0, 1.0, 0.35]).thickness(1.0).build();
                }
            }
            _ => {}
        }

        // A circle in the plane across `normal` round `c`, of world radius `r`.
        let ring = |c: Vec3, normal: Vec3, r: f32, colour: [f32; 4], thickness: f32| {
            let n = math::normalize(normal);
            let helper = if n[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
            let u = math::normalize(math::cross(n, helper));
            let v = math::cross(n, u);
            let p = |k: usize| {
                let a = k as f32 / SEGMENTS as f32 * std::f32::consts::TAU;
                px(math::add(c, math::add(math::scale(u, r * a.cos()), math::scale(v, r * a.sin()))))
            };
            for k in 0..SEGMENTS {
                if let (Some(a), Some(b)) = (p(k), p(k + 1)) {
                    list.add_line(a, b, colour).thickness(thickness).build();
                }
            }
        };
        let toward = math::scale(camera.forward(), -1.0);
        let mut chip: Option<String> = None;
        match (&drag, cursor) {
            // The drag: the falloff circle round the pivot, facing the eye.
            (Some((pivot, label)), _) => {
                let rigid = self.drag.as_ref().is_some_and(|d| d.rigid);
                chip = Some(if rigid {
                    label.clone()
                } else if tools.soft {
                    ring(*pivot, toward, tools.radius, SOFT, 2.0);
                    format!("{label}  \u{b7}  proportional {:.2} (wheel)  \u{b7}  {}", tools.radius, tools.falloff.name())
                } else {
                    format!("{label}  \u{b7}  proportional off (O)")
                });
                if let Some(p) = px(*pivot) {
                    list.add_circle(p, 3.0, SOFT).filled(true).build();
                }
            }
            #[cfg(feature = "native")]
            (None, Some((c, n))) if tools.paint => {
                let b = &desk.textures.brush;
                if let Some(p) = px(c) {
                    let [r, g, bl, _] = desk.textures.fg.map(|x| f32::from(x) / 255.0);
                    list.add_circle(p, (b.size * 0.5).clamp(3.0, 64.0), [r, g, bl, 0.9]).thickness(2.0).build();
                }
                let _ = n;
                chip = Some("Paint: drag on the level paints its base map".into());
            }
            (None, Some((c, n))) if tools.select == SelectTool::Paint => {
                ring(c, n, tools.select_radius, outline, 1.5);
            }
            _ => {}
        }
        // At rest, the falloff a drag would use, faint round the selection.
        if drag.is_none() && desk.whole_trying().is_none() && tools.soft && let Some(c) = desk.whole_frame().1 {
            ring(c, toward, tools.radius, [SOFT[0], SOFT[1], SOFT[2], 0.3], 1.0);
        }
        let mut y = origin[1] + 8.0;
        for text in self.hint.iter().cloned().chain(chip) {
            let colour = if Some(&text) == self.hint.as_ref() { HINT } else { CHIP_TEXT };
            let [w, h] = ui.calc_text_size(&text);
            let a = [origin[0] + 8.0, y];
            list.add_rect([a[0] - 5.0, a[1] - 3.0], [a[0] + w + 5.0, a[1] + h + 3.0], CHIP_FILL).filled(true).rounding(4.0).build();
            list.add_text(a, colour, &text);
            crate::ui::kit::overlay::record_overlay(&text, a, [w, h]);
            y += h + 10.0;
        }
    }
}

/// Edge and vertex handles of the component editing modes.
fn draw_handles(
    list: &dear_imgui_rs::DrawListMut<'_>,
    mesh: &Mesh,
    px: &impl Fn(Vec3) -> Option<[f32; 2]>,
    outline: [f32; 4],
) {
    let o = mesh_tool::overlay(mesh, &crate::app::mesh_tool::Overlays { wire: false, normals: false, normal_length: 0.0 });
    for [a, b] in &o.edges {
        if let (Some(a), Some(b)) = (px(*a), px(*b)) {
            list.add_line(a, b, outline).thickness(2.0).build();
        }
    }
    for p in &o.verts {
        if let Some(p) = px(*p) {
            list.add_circle(p, 3.5, outline).filled(true).build();
        }
    }
}

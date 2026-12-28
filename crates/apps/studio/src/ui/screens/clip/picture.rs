//! He as the clip has him at the playhead, with his bones over him and the
//! rings or the arrows of the one picked. A drag of a ring keys the bone as
//! it goes, and so do G, R and S with the pointer, by the keys the kit's
//! [`run`] has.

use anim_edit::{AnimDoc, ik};
use dear_imgui_rs::{Key, MouseButton, Ui};
use dear_imguizmo::{GuizmoExt, Mode, MoveType, Operation};
use geometry_edit::mesh_edit::{Constraint, ModalKind};
use map::TagId;
use scenario_edit::geometry::{self, Camera};
use tags::anim_keys::Kind;

use super::{bone_name, keyed_here, menus};
use crate::app::{Action, App, Doc};
use crate::app::anim::bench::{Showing, Tool};
use crate::app::anim::view::Clip;
use crate::app::anim::{BACKGROUND, PoseAnswer, grab, parent_of};
use crate::app::object_picture::{Floor, ObjectPicture, Shot, Stood};
use crate::app::pose::Character;
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::marks::{Joint, Over};
use crate::ui::kit::menu;
use crate::ui::kit::pad::Does;
use crate::ui::kit::run::{self, Carry, Takes, Went};
use crate::ui::kit::stage::{self, Stage, StageHit};
use crate::ui::kit::tips::{self, Tip};
use crate::ui::kit::tokens as t;
use crate::ui::kit::layout::Area;
use crate::ui::screens::parts;
use crate::ui::shell::Cx;
use crate::viewport::gizmo_look;

/// A turn snaps to this many degrees.
const SNAP: f32 = 5.0;
/// How much of the room a bone that is gone to has round it, in model units.
const NEAR: f32 = 0.12;
const WHEEL: f32 = 1.12;
/// Where a bone's name stands from the pointer.
const NAME_OFF: f32 = 14.0;
/// What a controller does to it.
const DOES: Does = Does { slides: true, picked: Some("Goes to the bone picked") };

/// What the pose shown was made from.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Of {
    tag: TagId,
    clip: Clip,
    frame: u32,
    revision: u64,
    kind: &'static str,
    over: Option<(usize, u64)>,
    model: usize,
}

/// A move, a turn or a size that a key began.
struct Going {
    carry: Carry,
    node: usize,
    doc: Option<u64>,
    /// The clip's newest step before it.
    before: Option<u64>,
}

/// The tool that has the handles of `kind`.
fn tool_of(kind: ModalKind) -> Tool {
    match kind {
        ModalKind::Move => Tool::Move,
        ModalKind::Rotate => Tool::Turn,
        ModalKind::Scale => Tool::Size,
    }
}

#[derive(Default)]
pub(super) struct View {
    /// The pose shown, and its number, another for each.
    made: Option<(Of, u64, Result<PoseAnswer, String>)>,
    count: u64,
    /// Him by the game's renderer.
    whole: ObjectPicture,
    /// The hand or foot that is dragged by itself, and where it has got to.
    grip: Option<(usize, [f32; 3])>,
    /// The ring or arrow under the pointer in the last frame.
    handle: Option<MoveType>,
    /// The pointer is on one: the picture leaves the mouse to it.
    on_gizmo: bool,
    /// What a key began. It has the keys and the mouse until it is over.
    going: Option<Going>,
    /// Where the picture was drawn last: its corner and its size.
    room: Option<[[f32; 2]; 2]>,
}

/// Where he is seen from this frame.
#[derive(Clone, Copy)]
struct Seen {
    camera: Camera,
    size: [f32; 2],
}

impl Seen {
    fn aspect(&self) -> f32 {
        self.size[0] / self.size[1].max(1.0)
    }

    /// `p` moved by a drag of `by` points across the picture.
    fn slide(&self, p: [f32; 3], by: [f32; 2]) -> [f32; 3] {
        let point = 2.0 * self.camera.distance * (self.camera.fov_y * 0.5).tan() / self.size[1].max(1.0);
        let [_, right, up] = self.camera.basis();
        std::array::from_fn(|k| p[k] + (right[k] * by[0] - up[k] * by[1]) * point)
    }
}

fn of(app: &App, s: &Showing) -> Of {
    let bench = &app.anim.bench;
    let revision = |doc: u64| app.anim_doc(doc).map_or(0, AnimDoc::revision);
    // It goes smoothly while it plays, and stands on a frame otherwise.
    let frame = if bench.head.playing { bench.head.frame } else { bench.head.frame.round() };
    let over = s.base.map(|i| (i, app.anim_opened(s.tag, i).map_or(0, revision)));
    Of { tag: s.tag, clip: s.clip, frame: frame.to_bits(), revision: s.doc.map_or(0, revision), kind: s.summary.kind, over, model: bench.model }
}

/// The one who wears the clip, as the picture's renderer asks for him.
fn wearer(app: &App, s: &Showing) -> Option<Character> {
    let info = app.clip_info()?;
    let user = info.users.get(app.anim.bench.model)?;
    let map = app.shown_map_name().map(str::to_owned);
    Some(Character { object: user.object, name: user.name.clone(), group: String::new(), map, graph: s.tag, doc: s.doc.unwrap_or(0), rest: Vec::new() })
}

fn place(pose: &PoseAnswer, node: usize) -> Option<[f32; 3]> {
    let w = pose.nodes.get(node)?.world?;
    Some([w[3][0], w[3][1], w[3][2]])
}

/// What a click on `under` picks, the nearest first: with `next`, the one
/// behind what is picked.
fn picked(under: &[usize], now: Option<usize>, next: bool) -> Option<usize> {
    let at = now.filter(|_| next).and_then(|n| under.iter().position(|u| *u == n));
    under.get(at.map_or(0, |n| (n + 1) % under.len())).copied()
}

/// `node` is a hand or a foot its limb follows.
fn ends_limb(app: &App, s: &Showing, node: usize) -> bool {
    let doc = s.doc.and_then(|d| app.anim_doc(d).ok());
    doc.is_some_and(|d| ik::limb(d.nodes(), node).is_some())
}

/// A drag of `node` takes its limb along.
fn reaches(app: &App, s: &Showing, node: usize, kind: Kind) -> bool {
    kind == Kind::Translation && app.anim.bench.hands.hold && ends_limb(app, s, node)
}

/// `node` of `pose` goes to `matrix`, where its `kind` is what changes.
fn put(ui: &Ui, app: &mut App, s: &Showing, pose: &PoseAnswer, node: usize, kind: Kind, matrix: [f32; 16]) {
    let both = app.anim.bench.hands.mirror != ui.io().key_alt();
    let done = if reaches(app, s, node, kind) {
        app.clip_reach(s, "gizmo", node, [matrix[12], matrix[13], matrix[14]], both)
    } else {
        let above = usize::try_from(pose.nodes[node].parent).ok().and_then(|p| pose.nodes.get(p)).and_then(|n| n.world);
        let base = pose.base_nodes.as_ref().and_then(|b| b.get(node));
        let value = grab::parent_local(matrix, above).and_then(|local| grab::key_value(kind, local, base));
        value.and_then(|value| app.clip_put(s, "gizmo", &[(node, kind, value)], both))
    };
    super::tell(app, done);
}

/// The clip's newest step.
fn newest(app: &App, s: &Showing) -> Option<u64> {
    super::doc_of(app, s)?.step_serial()
}

impl Going {
    /// Nothing it did stays.
    fn take_back(&self, app: &mut App, s: &Showing) {
        app.clip_let_go();
        if newest(app, s) != self.before {
            app.dispatch(Action::UndoDoc(Doc::Tag(s.tag)));
        }
    }
}

impl View {
    /// A key began something that is still under way.
    pub(super) fn goes(&self) -> bool {
        self.going.is_some()
    }

    /// G, R and S take Move, Turn and Size, and begin it at the pointer when
    /// that is over him. With Move or Turn in hand and a bone picked X, Y
    /// and Z begin it along that axis. Whether the key was one of these.
    pub(super) fn begins(&mut self, ui: &Ui, app: &mut App, s: &Showing) -> bool {
        let hit = |key| ui.is_key_pressed_with_repeat(key, false);
        let picked = app.anim.bench.lead.is_some();
        if let Some((_, kind)) = run::KEYS.into_iter().find(|(key, _)| hit(*key)) {
            app.anim.bench.hands.tool = tool_of(kind);
            let mouse = ui.io().mouse_pos();
            let on = self.room.is_some_and(|[corner, room]| (0..2).all(|i| (corner[i]..corner[i] + room[i]).contains(&mouse[i])));
            if on && picked {
                self.begin(app, s, kind, None);
            }
            return true;
        }
        let kind = match app.anim.bench.hands.tool {
            Tool::Move => ModalKind::Move,
            Tool::Turn => ModalKind::Rotate,
            // A bone is one size every way.
            Tool::Pick | Tool::Size => return false,
        };
        let axis = run::AXES.into_iter().position(hit).filter(|_| picked);
        if axis.is_some() {
            self.begin(app, s, kind, axis);
        }
        axis.is_some()
    }

    fn begin(&mut self, app: &mut App, s: &Showing, kind: ModalKind, axis: Option<usize>) {
        let Some(node) = app.anim.bench.lead else { return };
        let why = s.why.clone().or_else(|| app.anim.bench.head.playing.then(|| "Stop the clip first: a bone is changed at one frame".to_owned()));
        if let Some(why) = why {
            return super::tell(app, Err(why));
        }
        let world = self.made.as_ref().and_then(|(.., pose)| pose.as_ref().ok()?.nodes.get(node)?.world);
        let (Some(world), Some(channel)) = (world, tool_of(kind).kind()) else { return };
        // A hand goes through the scene, not along its own axes.
        let own = !reaches(app, s, node, channel);
        self.going = Some(Going { carry: Carry::new(kind, world, own, axis), node, doc: s.doc, before: newest(app, s) });
    }

    /// One frame of what a key began: where the bone goes, and whether it is
    /// over.
    #[allow(clippy::too_many_arguments)]
    fn go(&mut self, ui: &Ui, app: &mut App, s: &Showing, pose: &PoseAnswer, seen: &Seen, corner: [f32; 2], mut going: Going) {
        let sizes = going.carry.run.modal.kind == ModalKind::Scale;
        let went = going.carry.run.keys(ui, Takes { axes: if sizes { 0 } else { 3 }, ..Takes::SCENE });
        // Another bone or clip was taken: what it did stays.
        if app.anim.bench.lead != Some(going.node) || s.doc != going.doc || app.anim.bench.head.playing {
            return app.clip_let_go();
        }
        match went {
            Went::Back => return going.take_back(app, s),
            Went::Over(kind) => {
                going.take_back(app, s);
                app.anim.bench.hands.tool = tool_of(kind);
                let own = tool_of(kind).kind().is_some_and(|channel| !reaches(app, s, going.node, channel));
                going.carry.becomes(kind, own);
                if kind == ModalKind::Scale {
                    going.carry.run.modal.constraint = Constraint::Free;
                }
                // He is drawn as he stood before it goes on.
                self.going = Some(going);
                return;
            }
            Went::On | Went::Kept => {}
        }
        let io = ui.io();
        let snaps = app.anim.bench.hands.snap != (io.key_super() || io.key_ctrl());
        going.carry.follow(&seen.camera, [corner, seen.size], io.mouse_pos(), snaps.then_some(SNAP));
        let kind = tool_of(going.carry.run.modal.kind).kind();
        if let Some((matrix, kind)) = going.carry.moved().zip(kind) {
            put(ui, app, s, pose, going.node, kind, matrix);
        }
        if went == Went::Kept {
            return app.clip_let_go();
        }
        self.going = Some(going);
    }

    /// How long what moves by itself in his materials takes to come round.
    pub(super) fn swing(&self) -> Option<f64> {
        self.whole.swing()
    }

    /// Goes to the bone picked, or to all of him.
    pub(super) fn fit(&self, app: &mut App) {
        let Some((.., Ok(pose))) = &self.made else { return };
        match app.anim.bench.lead.and_then(|n| place(pose, n)) {
            Some(at) => app.anim.bench.view.frame_on(at, NEAR),
            None => self.whole(app),
        }
    }

    fn whole(&self, app: &mut App) {
        let bounds = self.made.as_ref().and_then(|m| m.2.as_ref().ok()?.model.as_ref()?.bounds);
        app.anim.bench.view.frame(bounds);
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, s: &Showing) {
        self.draw_mode(cx, s, false);
    }

    pub(super) fn preview(&mut self, cx: &mut Cx<'_, '_>, s: &Showing) {
        self.draw_mode(cx, s, true);
    }

    fn draw_mode(&mut self, cx: &mut Cx<'_, '_>, s: &Showing, preview: bool) {
        let ui = cx.ui;
        Area::here(ui, cx.room).draw(ui, |area| self.draw_stage(cx, s, preview, area));
    }

    fn draw_stage(&mut self, cx: &mut Cx<'_, '_>, s: &Showing, preview: bool, area: Area) {
        let (ui, room) = (cx.ui, area.size());
        let (corner, _) = area.corners();
        let Some(c) = wearer(cx.app, s) else {
            feedback::empty(ui, "clip-nobody", Icon::Players, "Nobody in this level plays these", "The tracks and the numbers are here. Open a level he is in to see him move", None, room);
            return;
        };
        const RESTART: &str = "clip stage";
        use crate::ui::tags::restart::OrbitRecord;
        let page = cx.app.page_key(cx.page);
        let identity = serde_json::to_string(&(page, &s.summary.name, &c.group, &c.name)).unwrap_or_default();
        if let Some(record) = cx.studio.tags.open_preview::<OrbitRecord>(cx.app, RESTART, &identity) {
            if let Some(view) = record.pose() {
                cx.app.anim.bench.view = view;
            } else {
                cx.app.info(format!("Restart: {} dropped an invalid clip camera.", s.summary.name));
            }
        }
        let now = of(cx.app, s);
        if self.made.as_ref().is_none_or(|m| m.0 != now) {
            self.count += 1;
            self.made = Some((now, self.count, cx.app.clip_pose(s, f32::from_bits(now.frame))));
        }
        let (count, pose) = match self.made.as_ref().expect("made above") {
            (_, count, Ok(pose)) => (*count, pose.clone()),
            (.., Err(why)) => {
                feedback::empty(ui, "clip-undrawn", Icon::Warning, "He could not be posed", why, None, room);
                return;
            }
        };
        let Some(model) = &pose.model else {
            feedback::empty(ui, "clip-no-model", Icon::Warning, "He has no model to pose", &pose.notes.join(". "), None, room);
            return;
        };
        let bench = &mut cx.app.anim.bench;
        let put = std::mem::take(&mut bench.put);
        if bench.view.bounds.is_none() || put && bench.view.strays(model.bounds) {
            // Framed once a clip, so the picture does not follow him about.
            bench.view.frame(model.bounds);
        }
        let scale = ui.io().display_framebuffer_scale();
        let texels = [0, 1].map(|i| (room[i] * scale[i]).round().max(1.0) as u32);
        let view = cx.app.anim.bench.view;
        let camera = view.camera(model, texels);
        // His floor is where his feet are at rest, so that he can leave it.
        let shot = Shot { camera, size: texels, seconds: None, flat: !cx.app.lit(), background: BACKGROUND, floor: Floor::Under, backdrop: Some(cx.app.model_view.backdrop) };
        let mut stood = vec![Stood { nodes: Some(model.nodes.clone()), ..Stood::alone(c.object) }];
        let mut holding_issue = None;
        if let Some(weapon) = cx.app.anim.bench.weapon {
            match cx.app.clip_hand_marker() {
                Ok(marker) if marker.node < model.nodes.len() => {
                    let place = scenario_edit::native_view::preview::posed_marker_frame(&marker, &model.nodes);
                    stood.push(Stood { place, ..Stood::alone(weapon) });
                }
                Ok(_) => holding_issue = Some("The hand marker names a bone the model does not have".to_owned()),
                Err(why) => holding_issue = Some(why),
            }
        }
        let objects: Vec<_> = stood.iter().map(|object| object.object).collect();
        self.whole.follow(cx.app, &objects, cx.gpu.ctx);
        let whole = self.whole.draw(cx.app, cx.gpu, shot, &stood);
        let said = self.whole.said(whole.is_some());
        let mut lacks = self.whole.left_out(whole.is_some()).to_vec();
        lacks.extend(holding_issue);
        let plain = || cx.studio.pose.plain(cx.app, cx.gpu, &c, model, count, view, texels);
        let texture = match whole.map_or_else(plain, Ok) {
            Ok(texture) => texture,
            Err([what, why]) => {
                feedback::empty(ui, "clip-undrawn", Icon::Warning, &what, &why, None, room);
                return;
            }
        };
        let seen = Seen { camera, size: room };
        if preview {
            let stage = Stage {
                id: "clip-graph-preview",
                tip: Tip::new("Preview", "Drag to turn the model. Scroll to zoom"),
                picture: Some(texture),
                icon: Icon::Players,
                words: "",
                busy: false,
            };
            let hit = stage.show(ui, room);
            self.grip = None;
            self.moved(ui, cx.app, s, &seen, &hit, corner);
            let app = &mut *cx.app;
            let frame = format!("frame {} of {}", app.anim.bench.frame(), s.frames.saturating_sub(1));
            Over::new(corner, room).facts(ui, &c.name, &frame);
            cx.studio.tags.keep_preview(RESTART, &OrbitRecord::from(app.anim.bench.view));
            parts::left_out(cx, "clip-graph-left-out", corner, room, &lacks);
            return;
        }
        let app = &mut *cx.app;
        let here = keyed_here(app, s);
        let count = pose.nodes.len();
        let joints: Vec<Joint> = (0..count)
            .map(|n| Joint {
                at: place(&pose, n).and_then(|p| seen.camera.project(p, seen.aspect())),
                parent: usize::try_from(pose.nodes[n].parent).ok().filter(|p| *p < count && *p != n),
                moved: here.contains(&n),
            })
            .collect();
        let over = Over::new(corner, room);
        let mouse = ui.io().mouse_pos();
        self.room = Some([corner, room]);
        let hit = self.stage(ui, texture, room);
        let free = hit.touch.hovered && !hit.touch.held;
        let under = if hit.touch.hovered { over.bones_at(&joints, mouse) } else { Vec::new() };
        let near = under.first().copied().filter(|_| free);
        if hit.touch.asks_menu(ui)
            && let Some(near) = near
            && !app.anim.bench.bones.contains(&near)
        {
            // The menu is about the bone it was opened on.
            app.anim.bench.pick_bone(Some(near));
        }
        if let Some(_list) = menu::context(ui, "clip-picture-menu", &hit.touch) {
            menus::bone(ui, app, s);
            menu::rule(ui);
            if menus::fit(ui) {
                self.fit(app);
            }
        }
        if hit.touch.pressed {
            self.grip = self.taken(app, s, &pose, &joints, &over, mouse);
            if let Some((end, _)) = self.grip {
                app.anim.bench.pick_bone(Some(end));
            }
        }
        self.moved(ui, app, s, &seen, &hit, corner);
        if let Some(at) = hit.at {
            let at = [0, 1].map(|i| corner[i] + at[i] * room[i]);
            let found = picked(&over.bones_at(&joints, at), app.anim.bench.lead, ui.io().key_alt());
            match found.filter(|_| ui.io().key_shift() || ui.io().key_super() || ui.io().key_ctrl()) {
                Some(more) => app.anim.bench.also_bone(more),
                None => app.anim.bench.pick_bone(found),
            }
        }
        if hit.touch.hovered && ui.is_mouse_double_clicked(MouseButton::Left) {
            if under.is_empty() { self.whole(app) } else { self.fit(app) }
        }
        if !hit.touch.held {
            self.grip = None;
        }
        if app.anim.bench.hands.bones {
            over.skeleton(&joints, app.anim.bench.lead, near);
            for more in app.anim.bench.bones.iter().filter(|b| Some(**b) != app.anim.bench.lead) {
                if let Some(at) = joints.get(*more).and_then(|j| j.at) {
                    over.held(at);
                }
            }
        }
        let mut doing = None;
        if let Some(going) = self.going.take() {
            (self.on_gizmo, self.handle) = (false, None);
            self.go(ui, app, s, &pose, &seen, corner, going);
            if let Some(going) = &self.going {
                doing = Some(going.carry.run.words());
                if let Some(line) = going.carry.line(&seen.camera, room) {
                    over.trace(&line, t::MARK, true);
                }
            }
        } else {
            self.gizmo(ui, app, s, &pose, &seen, corner, hit.touch.held);
        }

        // The name of what the pointer is on takes the place of the tip.
        if let Some(name) = near.map(|n| bone_name(app, s, n)) {
            tips::withdraw();
            over.chip(ui, [mouse[0] + NAME_OFF, mouse[1] + NAME_OFF], &name, t::TEXT);
        }
        if let Some(words) = doing.or_else(|| s.why.clone()).or(said) {
            over.hint(ui, &words);
        }
        let frame = app.anim.bench.frame();
        let mut facts = format!("{:.2} s", crate::app::anim::bench::secs(frame));
        if let Some(lead) = app.anim.bench.lead {
            facts.push_str(&format!("   {}", bone_name(app, s, lead)));
        } else if app.anim_doc(s.doc.unwrap_or(0)).is_ok_and(|d| d.channels().next().is_none()) {
            facts.push_str("   at rest");
        }
        over.facts(ui, &format!("frame {frame}"), &facts);
        over.count(ui, &super::clips::whose(&s.summary));
        let camera = OrbitRecord::from(app.anim.bench.view);
        cx.studio.tags.keep_preview(RESTART, &camera);
        parts::left_out(cx, "clip-left-out", corner, room, &lacks);
    }

    /// The picture and what the mouse did on it. While the pointer is on a
    /// ring or an arrow the picture is no part of its own: the handle takes
    /// no press while anything else is under the pointer.
    fn stage(&self, ui: &Ui, texture: dear_imgui_rs::TextureId, room: [f32; 2]) -> StageHit {
        if self.goes() {
            ui.image(texture, room);
            return StageHit { nearer: 1.0, ..StageHit::default() };
        }
        if self.on_gizmo {
            ui.image(texture, room);
            let wheel = if ui.is_item_hovered() { ui.io().mouse_wheel() } else { 0.0 };
            let pad = stage::flown(ui, "clip-picture", [ui.item_rect_min(), ui.item_rect_max()], DOES);
            return StageHit { nearer: WHEEL.powf(wheel) * pad.nearer, ..pad };
        }
        let does = "Click a bone to pick it, with Shift to pick it as well, and with Option for the one behind it. Drag to turn him, with Shift to slide him, scroll to go nearer";
        let stage = Stage { id: "clip-picture", tip: Tip::new("The clip", does), picture: Some(texture), icon: Icon::Players, words: "", busy: false };
        stage.show_as(ui, room, &[], Some(DOES))
    }

    /// The hand or foot whose joint is under the pointer, to be dragged by
    /// it.
    fn taken(&self, app: &App, s: &Showing, pose: &PoseAnswer, joints: &[Joint], over: &Over, mouse: [f32; 2]) -> Option<(usize, [f32; 3])> {
        let hands = app.anim.bench.hands;
        if !hands.hold || hands.tool == Tool::Pick || s.doc.is_none() {
            return None;
        }
        let near = |n: &usize| joints[*n].at.is_some_and(|at| over.on_handle(at, mouse));
        let end = (0..joints.len()).filter(near).find(|n| ends_limb(app, s, *n))?;
        Some((end, place(pose, end)?))
    }

    /// A drag, and the wheel.
    fn moved(&mut self, ui: &Ui, app: &mut App, s: &Showing, seen: &Seen, hit: &StageHit, corner: [f32; 2]) {
        let io = ui.io();
        let by = io.mouse_delta();
        let height = seen.size[1];
        let view = &mut app.anim.bench.view;
        if hit.nearer != 1.0 {
            // The keys and a stick go nearer to the middle, the wheel to
            // the pointer.
            let mouse = io.mouse_pos();
            let on = (hit.touch.hovered || self.on_gizmo) && io.mouse_wheel() != 0.0;
            let off = if on { [0, 1].map(|i| mouse[i] - corner[i] - seen.size[i] * 0.5) } else { [0.0; 2] };
            view.zoom_toward(&seen.camera, 1.0 / hit.nearer, off, height);
        }
        if hit.touch.hovered && ui.is_mouse_down(MouseButton::Middle) && by != [0.0; 2] {
            view.pan_by(&seen.camera, by[0], by[1], height);
        }
        view.fly(&seen.camera, hit.slid, hit.flown, height);
        if hit.picked {
            self.fit(app);
            return;
        }
        // A turn that is not held is the arrows': they walk the bones.
        if !hit.touch.held || hit.turn == [0.0; 2] {
            return;
        }
        if let Some((end, at)) = &mut self.grip {
            *at = seen.slide(*at, by);
            let both = app.anim.bench.hands.mirror != io.key_alt();
            let done = app.clip_reach(s, "reach", *end, *at, both);
            super::tell(app, done);
        } else if io.key_shift() {
            view.pan_by(&seen.camera, by[0], by[1], height);
        } else {
            view.orbit(by[0], by[1]);
        }
    }

    /// The rings, the arrows or the cube on the bone picked. A drag of one
    /// is one step of Undo. `held`: the picture is being dragged, and keeps
    /// the mouse.
    #[allow(clippy::too_many_arguments)]
    fn gizmo(&mut self, ui: &Ui, app: &mut App, s: &Showing, pose: &PoseAnswer, seen: &Seen, corner: [f32; 2], held: bool) {
        let was = std::mem::take(&mut self.on_gizmo);
        let handle = self.handle.take().unwrap_or(MoveType::NONE);
        let hands = app.anim.bench.hands;
        let (Some(node), Some(kind), true) = (app.anim.bench.lead, hands.tool.kind(), s.doc.is_some()) else { return };
        let Some(world) = pose.nodes.get(node).and_then(|n| n.world) else { return };
        if app.anim.bench.head.playing {
            return;
        }
        let g = ui.guizmo();
        let _id = g.push_id_str("clip-gizmo");
        g.set_drawlist_window();
        g.set_rect(corner[0], corner[1], seen.size[0], seen.size[1]);
        g.set_orthographic(false);
        gizmo_look::begin(&g, seen.size, handle);
        let view = geometry::flat(&seen.camera.view());
        let projection = geometry::flat(&seen.camera.proj(seen.aspect()));
        let mut matrix = geometry::flat(&world);
        let operation = match kind {
            Kind::Rotation => Operation::ROTATE,
            Kind::Translation => Operation::TRANSLATE,
            Kind::Scale => Operation::SCALE,
        };
        // A hand goes through the scene, not along its own axes.
        let mode = if reaches(app, s, node, kind) { Mode::World } else { Mode::Local };
        let config = g.manipulate_config(&view, &projection, &mut matrix).operation(operation).mode(mode);
        let io = ui.io();
        let snaps = kind == Kind::Rotation && hands.snap != (io.key_super() || io.key_ctrl());
        let changed = if snaps { config.snap([SNAP; 3]).build() } else { config.build() };
        let using = g.is_using();
        self.on_gizmo = using || (g.is_over() && !held && !ui.is_mouse_down(MouseButton::Left));
        self.handle = Some(if using { g.active_move_type() } else { g.hovered_move_type() });
        if self.on_gizmo != was {
            crate::perf::keep_drawing("the handle under the pointer");
        }
        if changed {
            put(ui, app, s, pose, node, kind, matrix);
        }
    }

    /// The arrows walk the bones: up to what one hangs from, down to what
    /// hangs from it, and across to the ones beside it.
    pub(super) fn walk(ui: &Ui, app: &mut App, s: &Showing) {
        let Some(doc) = s.doc.and_then(|d| app.anim_doc(d).ok()) else { return };
        let nodes = doc.nodes();
        let Some(lead) = app.anim.bench.lead else {
            if ui.is_key_pressed(Key::DownArrow) && !nodes.is_empty() {
                app.anim.bench.pick_bone(Some(0));
            }
            return;
        };
        let above = parent_of(nodes, lead);
        let beside: Vec<usize> = (0..nodes.len()).filter(|n| parent_of(nodes, *n) == above).collect();
        let at = beside.iter().position(|n| *n == lead).unwrap_or(0);
        let step = |by: usize| beside.get((at + by) % beside.len()).copied();
        let steps = [
            (Key::UpArrow, above),
            (Key::DownArrow, (0..nodes.len()).find(|n| parent_of(nodes, *n) == Some(lead))),
            (Key::LeftArrow, step(beside.len() - 1)),
            (Key::RightArrow, step(1)),
        ];
        let to = steps.into_iter().find(|(key, _)| ui.is_key_pressed(*key)).and_then(|(_, to)| to);
        if to.is_some() {
            app.anim.bench.pick_bone(to);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_with_option_goes_to_the_bone_behind() {
        let under = [4, 7, 9];
        assert_eq!(picked(&under, Some(7), false), Some(4), "the nearest");
        assert_eq!([None, Some(4), Some(9)].map(|now| picked(&under, now, true)), [Some(4), Some(7), Some(4)]);
        assert_eq!(picked(&[], Some(7), true), None, "a click beside him lets go");
    }
}

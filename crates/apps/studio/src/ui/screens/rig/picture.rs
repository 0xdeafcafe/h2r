//! The character over the whole of the document, with his skeleton over him
//! and the handles of the bone picked. A drag beside them turns him; a hand
//! or a foot is dragged by itself while **Hold** is on. G and R move and
//! turn the bone with the pointer, by the keys the kit's [`run`] has.

use std::collections::BTreeSet;

use dear_imgui_rs::{Key, MouseButton, Ui};
use dear_imguizmo::{GuizmoExt, Mode, MoveType, Operation};
use geometry_edit::mesh_edit::ModalKind;
use scenario_edit::geometry::{self, Camera};
use tags::anim_keys::Kind;

use super::super::model::parts::tidy;
use super::bench::{self, Making};
use super::{Hand, NEAR, is_hand, mirror, posed, rest, stay, stays, tell, unpicked};
use crate::app::App;
use crate::app::anim::FacePose;
use crate::app::art_reads::is_reading;
use crate::app::picture_lacks;
use crate::app::pose::{Character, Pin, RigBench, RigPane, Space, Tool};
use crate::app::pose_ik;
use crate::app::pose_stage::Shown;
use crate::app::anim::grab::{key_gizmo, parent_local};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::marks::{Joint, Over};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::pad::Does;
use crate::ui::kit::run::{self, Carry, Takes, Went};
use crate::ui::kit::stage::{self, Stage, StageHit};
use crate::ui::kit::tips::{self, Bound, Tip};
use crate::ui::kit::tokens as t;
use crate::ui::kit::touch::{Touch, end_at};
use crate::ui::pose::short_name;
use crate::ui::screens::parts;
use crate::ui::shell::Cx;
use crate::viewport::gizmo_look;

/// Why S does nothing to a bone here.
const NO_SIZE: &str = "A bone is moved and turned here. Its size is a clip's to change";
/// A turn snaps to this many degrees.
const SNAP: f32 = 5.0;
/// How far Option and a drag turn the light, in degrees a point.
const LIGHT_TURN: f32 = 0.5;
/// How much nearer a step of the wheel goes, as on every picture.
const WHEEL: f32 = 1.12;
/// Where a bone's name stands from the pointer.
const NAME_OFF: f32 = 14.0;
/// What a controller does to it.
const DOES: Does = Does { slides: true, picked: Some("Goes to the bone picked") };

/// What is dragged by itself, over the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Grip {
    /// Where the elbow or the knee of the limb this ends points.
    Pole(usize),
    /// What he looks at.
    Look,
    /// This hand or foot.
    Reach(usize),
}

impl Grip {
    /// The name of its step.
    fn by(self) -> &'static str {
        match self {
            Self::Pole(_) => "pole",
            Self::Look => "look",
            Self::Reach(_) => "reach",
        }
    }
}

/// A grip that is drawn: where it is on him, and the ends of its line.
struct Handle {
    grip: Grip,
    at: [f32; 3],
    from: [f32; 2],
    to: [f32; 2],
    words: String,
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

    /// `p` on the picture, 0 to 1; `None` behind the camera.
    fn at(&self, p: [f32; 3]) -> Option<[f32; 2]> {
        self.camera.project(p, self.aspect())
    }

    /// `p` moved by a drag of `by` points across the picture.
    fn slide(&self, p: [f32; 3], by: [f32; 2]) -> [f32; 3] {
        let point = 2.0 * self.camera.distance * (self.camera.fov_y * 0.5).tan() / self.size[1].max(1.0);
        let [_, right, up] = self.camera.basis();
        std::array::from_fn(|k| p[k] + (right[k] * by[0] - up[k] * by[1]) * point)
    }
}

/// A move or a turn that a key began.
struct Going {
    carry: Carry,
    bench: RigBench,
    node: usize,
    /// The step before it: the pose's, or how many the map had.
    pose: Option<u64>,
    steps: usize,
    /// Where the hands and feet that stay were.
    pins: Vec<Pin>,
}

#[derive(Default)]
pub(super) struct View {
    /// He as he was last drawn.
    pub(super) face: Option<FacePose>,
    /// What is dragged, and where it has got to.
    grip: Option<(Grip, [f32; 3])>,
    /// The ring or arrow under the pointer in the last frame.
    handle: Option<MoveType>,
    /// The pointer is on one: the picture leaves the mouse to it.
    on_gizmo: bool,
    /// What a key began. It has the keys and the mouse until it is over.
    going: Option<Going>,
    /// Where the picture was drawn last: its corner and its size.
    room: Option<[[f32; 2]; 2]>,
}

impl View {
    /// A key began something that is still under way.
    pub(super) fn goes(&self) -> bool {
        self.going.is_some()
    }

    /// G takes Move and R takes Turn, and begins it at the pointer when that
    /// is over him. With one of the two in hand X, Y and Z begin it along
    /// that axis.
    pub(super) fn begins(&mut self, ui: &Ui, app: &mut App, hand: &Hand) {
        let hit = |key| ui.is_key_pressed_with_repeat(key, false);
        if let Some((_, kind)) = run::KEYS.into_iter().find(|(key, _)| hit(*key)) {
            app.pose.tool = match kind {
                ModalKind::Move => Tool::Move,
                ModalKind::Rotate => Tool::Rotate,
                ModalKind::Scale => return tell(app, Err(NO_SIZE.to_owned())),
            };
            let mouse = ui.io().mouse_pos();
            let on = self.room.is_some_and(|[corner, room]| (0..2).all(|i| (corner[i]..corner[i] + room[i]).contains(&mouse[i])));
            if on {
                self.begin(app, hand, kind, None);
            }
        } else if let Some(axis) = run::AXES.into_iter().position(hit) {
            match app.pose.tool {
                Tool::Move => self.begin(app, hand, ModalKind::Move, Some(axis)),
                Tool::Rotate => self.begin(app, hand, ModalKind::Rotate, Some(axis)),
                Tool::Look => {}
            }
        }
    }

    fn begin(&mut self, app: &mut App, hand: &Hand, kind: ModalKind, axis: Option<usize>) {
        let Some(node) = app.pose.selected else { return tell(app, Err("Pick a bone first".to_owned())) };
        let Some(world) = self.face.as_ref().and_then(|f| f.pose.nodes.get(node)?.world) else { return };
        self.going = Some(Going {
            carry: Carry::new(kind, world, own_ways(app, hand, node, kind), axis),
            bench: app.pose.bench,
            node,
            pose: app.pose_serial(),
            steps: app.shown_tags().undo_len(),
            pins: app.pose.pins.clone(),
        });
    }

    /// One frame of what a key began: where the bone goes, and whether it is
    /// over.
    #[allow(clippy::too_many_arguments)]
    fn go(&mut self, ui: &Ui, app: &mut App, c: &Character, hand: &mut Hand, making: &mut Making, seen: &Seen, corner: [f32; 2], mut going: Going) {
        let went = going.carry.run.keys(ui, Takes::SCENE);
        // Another bone or bench was taken: what it did stays.
        let gone = app.pose.selected != Some(going.node) || app.pose.bench != going.bench;
        if gone {
            hand.drag = None;
            return making.settle();
        }
        match went {
            Went::Back => return going.take_back(app, hand, making),
            Went::Over(ModalKind::Scale) => tell(app, Err(NO_SIZE.to_owned())),
            Went::Over(kind) => {
                going.take_back(app, hand, making);
                app.pose.tool = if kind == ModalKind::Move { Tool::Move } else { Tool::Rotate };
                going.carry.becomes(kind, own_ways(app, hand, going.node, kind));
                // He is drawn as he stood before it goes on.
                self.going = Some(going);
                return;
            }
            Went::On | Went::Kept => {}
        }
        let io = ui.io();
        let snaps = hand.snap != (io.key_super() || io.key_ctrl());
        going.carry.follow(&seen.camera, [corner, seen.size], io.mouse_pos(), snaps.then_some(SNAP));
        if let Some(matrix) = going.carry.moved() {
            let turns = going.carry.run.modal.kind == ModalKind::Rotate;
            self.put(ui, app, c, hand, making, going.node, turns, matrix);
        }
        if went == Went::Kept {
            hand.drag = None;
            return making.settle();
        }
        self.going = Some(going);
    }
    /// Goes to the bone picked, or to all of him.
    pub(super) fn fit(&self, app: &mut App) {
        let drawn = |n: usize| self.face.as_ref()?.pose.nodes.get(n)?.world.map(|w| [w[3][0], w[3][1], w[3][2]]);
        let bone = app.pose.selected.and_then(drawn);
        match bone {
            Some(at) => app.pose.view.frame_on(at, NEAR),
            None => self.whole(app),
        }
    }

    pub(super) fn whole(&self, app: &mut App) {
        let bounds = self.face.as_ref().and_then(|f| f.pose.model.as_ref()?.bounds);
        app.pose.view.frame(bounds);
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, c: &Character, hand: &mut Hand, making: &mut Making) {
        const RESTART: &str = "rig stage";
        use crate::ui::tags::restart::OrbitRecord;
        let identity = serde_json::to_string(&(&c.map, &c.group, &c.name)).unwrap_or_default();
        if let Some(record) = cx.studio.tags.open_preview::<OrbitRecord>(cx.app, RESTART, &identity) {
            if let Some(view) = record.pose() {
                cx.app.pose.view = view;
            } else {
                cx.app.info(format!("Restart: {} dropped an invalid rig camera.", c.name));
            }
        }
        let ui = cx.ui;
        let room = cx.room;
        let corner = ui.cursor_screen_pos();
        let scale = ui.io().display_framebuffer_scale();
        let texels = [0, 1].map(|i| (room[i] * scale[i]).round().max(1.0) as u32);
        let shot = match cx.studio.pose.shot(cx.app, cx.gpu, c, texels, ui.io().delta_time()) {
            Ok(shot) => shot,
            Err([what, why]) => {
                self.face = None;
                let icon = if is_reading(&why) { Icon::Players } else { Icon::Warning };
                feedback::empty(ui, "rig-undrawn", icon, &what, &why, None, room);
                return;
            }
        };
        let seen = Seen { camera: shot.camera, size: room };
        let bench = cx.app.pose.bench;
        let (poses, changes) = (bench == RigBench::Pose, bench == RigBench::Bones);
        let changed = match bench {
            RigBench::Pose => posed(cx.app, c),
            RigBench::Bones => making.new_bones(cx.app, c),
            RigBench::Match => BTreeSet::new(),
        };
        let nodes = &shot.face.pose.nodes;
        let joints: Vec<Joint> = nodes
            .iter()
            .enumerate()
            .map(|(n, node)| Joint {
                at: node.world.and_then(|w| seen.at([w[3][0], w[3][1], w[3][2]])),
                parent: usize::try_from(node.parent).ok().filter(|p| *p < nodes.len() && *p != n),
                moved: changed.contains(&n),
            })
            .collect();
        let over = Over::new(corner, room);
        let mouse = ui.io().mouse_pos();

        self.room = Some([corner, room]);
        let hit = self.stage(ui, &shot, room, cx.studio.pose.waits());
        self.face = Some(shot.face);
        let free = hit.touch.hovered && !hit.touch.held;
        let under = if hit.touch.hovered { over.bones_at(&joints, mouse) } else { Vec::new() };
        let near = under.first().copied().filter(|_| free);
        if bench != RigBench::Match
            && hit.touch.asks_menu(ui)
            && let Some(near) = near
        {
            // The menu is about the bone it was opened on.
            cx.app.pose.selected = Some(near);
        }
        if changes {
            self.making_menu(cx, c, &hit.touch, making);
        }
        let app = &mut *cx.app;
        if poses {
            self.menu(ui, app, hand, &hit.touch);
        }

        let handles = if poses { handles(app, hand, &seen) } else { Vec::new() };
        let on = handles.iter().find(|h| over.on_handle(h.to, mouse)).filter(|_| hit.touch.hovered);
        if hit.touch.pressed {
            self.grip = on.map(|h| (h.grip, h.at)).or_else(|| taken(app, hand, &joints, &over, mouse)).filter(|_| poses);
            if let Some((Grip::Reach(end), _)) = self.grip {
                app.pose.selected = Some(end);
            }
        }
        self.moved(ui, app, hand, &seen, &hit, corner);
        if let Some(at) = hit.at
            && !matches!(self.grip, Some((Grip::Pole(_) | Grip::Look, _)))
        {
            let at = [0, 1].map(|i| corner[i] + at[i] * room[i]);
            app.pose.selected = picked(&over.bones_at(&joints, at), app.pose.selected, ui.io().key_alt());
        }
        if hit.touch.hovered && ui.is_mouse_double_clicked(MouseButton::Left) {
            match under.first() {
                Some(_) => self.fit(app),
                None => self.whole(app),
            }
        }
        if !hit.touch.held {
            self.grip = None;
        }

        if !app.pose.bones_hidden {
            over.skeleton(&joints, app.pose.selected, near);
        }
        for pin in app.pose.pins.iter().filter(|_| poses) {
            if let Some(at) = joints.get(pin.end).and_then(|j| j.at) {
                over.held(at);
            }
        }
        for h in &handles {
            let hot = on.is_some_and(|o| o.grip == h.grip) || self.grip.is_some_and(|(g, _)| g == h.grip);
            over.handle(h.from, h.to, hot);
        }
        let mut doing = None;
        if let Some(going) = self.going.take() {
            (self.on_gizmo, self.handle) = (false, None);
            self.go(ui, app, c, hand, making, &seen, corner, going);
            if let Some(going) = &self.going {
                doing = Some(going.carry.run.words());
                if let Some(line) = going.carry.line(&seen.camera, room) {
                    over.trace(&line, t::MARK, true);
                }
            }
        } else if bench == RigBench::Match {
            (self.on_gizmo, self.handle) = (false, None);
        } else {
            self.gizmo(ui, app, c, hand, making, &seen, corner, hit.touch.held);
        }

        // The name of what the pointer is on takes the place of the tip.
        let name = on.map(|h| h.words.clone()).or_else(|| near.map(|n| app.pose_bone_name(n)));
        if let Some(name) = name.filter(|_| free) {
            tips::withdraw();
            over.chip(ui, [mouse[0] + NAME_OFF, mouse[1] + NAME_OFF], &name, t::TEXT);
        }
        if let Some(words) = doing {
            over.hint(ui, &words);
        } else if let Some(words) = cx.studio.pose.waits().map(str::to_owned).or_else(|| said_of(app)) {
            over.hint(ui, &words);
        }
        if bench == RigBench::Match {
            over.facts(ui, short_name(&c.name), &format!("frame {:.0}", app.pose.matching.play.frame.floor()));
        } else if changes {
            if let Some((node, f)) = app.pose.selected.zip(making.last()) {
                over.facts(ui, &app.pose_bone_name(node), &bench::hangs(f, node));
            }
        } else if let Some(node) = app.pose.selected {
            over.facts(ui, &app.pose_bone_name(node), &stands(app, node));
            if let Some(l) = app.pose_limb(node).filter(|_| hand.hold && app.pose.tool != Tool::Look) {
                let what = if is_hand(app, l.end) { "hand" } else { "foot" };
                over.count(ui, &format!("Held by the {what}: {} follows", app.pose_bone_name(l.lower)));
            }
        }
        let lacks = if matches!(app.pose.shown, Shown::Game(_)) { app.pose.lacks.clone() } else { Vec::new() };
        let camera = OrbitRecord::from(app.pose.view);
        cx.studio.tags.keep_preview(RESTART, &camera);
        parts::left_out(cx, "rig-left-out", corner, room, &lacks);
        end_at(ui, [corner[0], corner[1] + room[1]]);
    }

    /// The picture and what the mouse did on it. While the pointer is on a
    /// ring or an arrow the picture is no part of its own: the handle takes
    /// no press while anything else is under the pointer.
    fn stage(&self, ui: &Ui, shot: &crate::ui::pose::Shot, room: [f32; 2], waits: Option<&str>) -> StageHit {
        if self.goes() {
            ui.image(shot.texture, room);
            return StageHit { nearer: 1.0, ..StageHit::default() };
        }
        if self.on_gizmo {
            ui.image(shot.texture, room);
            let wheel = if ui.is_item_hovered() { ui.io().mouse_wheel() } else { 0.0 };
            let pad = stage::flown(ui, "rig-picture", [ui.item_rect_min(), ui.item_rect_max()], DOES);
            return StageHit { nearer: WHEEL.powf(wheel) * pad.nearer, ..pad };
        }
        let does = "Click a bone to pick it, and again with Option for the one behind it. Drag to turn him, with Shift to slide him, scroll to go nearer";
        let stage = Stage { id: "rig-picture", tip: Tip::new("The character", does), picture: Some(shot.texture), icon: Icon::Players, words: "", busy: waits.is_some() };
        stage.show_as(ui, room, &[], Some(DOES))
    }

    /// A drag, and the wheel.
    fn moved(&mut self, ui: &Ui, app: &mut App, hand: &mut Hand, seen: &Seen, hit: &StageHit, corner: [f32; 2]) {
        let io = ui.io();
        let by = io.mouse_delta();
        let height = seen.size[1];
        if hit.nearer != 1.0 {
            // The keys and a stick go nearer to the middle, the wheel to
            // the pointer.
            let mouse = io.mouse_pos();
            let on = (hit.touch.hovered || self.on_gizmo) && io.mouse_wheel() != 0.0;
            let off = if on { [0, 1].map(|i| mouse[i] - corner[i] - seen.size[i] * 0.5) } else { [0.0; 2] };
            app.pose.view.zoom_toward(&seen.camera, 1.0 / hit.nearer, off, height);
        }
        if hit.touch.hovered && ui.is_mouse_down(MouseButton::Middle) && by != [0.0; 2] {
            app.pose.view.pan_by(&seen.camera, by[0], by[1], height);
        }
        app.pose.view.fly(&seen.camera, hit.slid, hit.flown, height);
        if hit.picked {
            self.fit(app);
            return;
        }
        // A turn that is not held is the arrows': they walk the bones.
        if !hit.touch.held || hit.turn == [0.0; 2] {
            return;
        }
        if let Some((grip, at)) = &mut self.grip {
            *at = seen.slide(*at, by);
            pull(ui, app, hand, *grip, *at);
        } else if io.key_alt() {
            let key = &mut app.pose.light.rig.key;
            key.yaw = (key.yaw + by[0] * LIGHT_TURN).rem_euclid(360.0);
            key.pitch = (key.pitch - by[1] * LIGHT_TURN).clamp(-90.0, 90.0);
        } else if io.key_shift() || ui.is_key_down(Key::Space) {
            app.pose.view.pan_by(&seen.camera, by[0], by[1], height);
        } else {
            app.pose.view.distance.get_or_insert(seen.camera.distance);
            app.pose.view.orbit(by[0], by[1]);
        }
    }

    /// The rings or the arrows on the bone picked. A drag of one is one
    /// step. `held`: the picture is being dragged, and keeps the mouse.
    #[allow(clippy::too_many_arguments)]
    fn gizmo(&mut self, ui: &Ui, app: &mut App, c: &Character, hand: &mut Hand, making: &mut Making, seen: &Seen, corner: [f32; 2], held: bool) {
        let was = std::mem::take(&mut self.on_gizmo);
        let handle = self.handle.take().unwrap_or(MoveType::NONE);
        let Some(face) = &self.face else { return };
        let nodes = &face.pose.nodes;
        let Some(node) = app.pose.selected.filter(|_| app.pose.tool != Tool::Look) else { return };
        let Some(world) = nodes.get(node).and_then(|n| n.world) else { return };
        let turns = app.pose.tool == Tool::Rotate;
        // A hand goes through the scene, not along its own axes.
        let reaches = !turns && reaches(app, hand, node);
        let g = ui.guizmo();
        let _id = g.push_id_str("rig-gizmo");
        g.set_drawlist_window();
        g.set_rect(corner[0], corner[1], seen.size[0], seen.size[1]);
        g.set_orthographic(false);
        gizmo_look::begin(&g, seen.size, handle);
        let view = geometry::flat(&seen.camera.view());
        let projection = geometry::flat(&seen.camera.proj(seen.aspect()));
        let mut matrix = geometry::flat(&world);
        let operation = if turns { Operation::ROTATE } else { Operation::TRANSLATE };
        let mode = if reaches || app.pose.space == Space::World { Mode::World } else { Mode::Local };
        let config = g.manipulate_config(&view, &projection, &mut matrix).operation(operation).mode(mode);
        let io = ui.io();
        let snaps = turns && hand.snap != (io.key_super() || io.key_ctrl());
        let changed = if snaps { config.snap([SNAP; 3]).build() } else { config.build() };
        let using = g.is_using();
        self.on_gizmo = using || (g.is_over() && !held && !ui.is_mouse_down(MouseButton::Left));
        self.handle = Some(if using { g.active_move_type() } else { g.hovered_move_type() });
        if self.on_gizmo != was {
            crate::perf::keep_drawing("the handle under the pointer");
        }
        if changed {
            self.put(ui, app, c, hand, making, node, turns, matrix);
        }
    }

    /// `node` goes to `matrix`, turned there or moved.
    #[allow(clippy::too_many_arguments)]
    fn put(&self, ui: &Ui, app: &mut App, c: &Character, hand: &mut Hand, making: &mut Making, node: usize, turns: bool, matrix: [f32; 16]) {
        let Some(nodes) = self.face.as_ref().map(|f| &f.pose.nodes) else { return };
        if !turns && reaches(app, hand, node) {
            return hand.reach(ui, app, "gizmo", node, [matrix[12], matrix[13], matrix[14]]);
        }
        let above = usize::try_from(nodes[node].parent).ok().and_then(|p| nodes.get(p)).and_then(|n| n.world);
        if app.pose.bench == RigBench::Bones {
            return making.drag(app, node, turns, matrix, above);
        }
        let kind = if turns { Kind::Rotation } else { Kind::Translation };
        let both = hand.mirrors(ui);
        let done = parent_local(matrix, above).and_then(|local| {
            let step = hand.step(app, "gizmo")?;
            let before = app.pose_serial();
            key_gizmo(app.anim_doc_mut(c.doc).map_err(|e| e.to_string())?, node, kind, 0, local, None, Some(step))?;
            app.pose_hold_pins(step, Some(node)).map_err(|e| e.to_string())?;
            app.pose_title(before, format!("{} {}", if turns { "Rotate" } else { "Move" }, app.pose_bone_name(node)));
            if both { app.pose_across(&[node], step).map_err(|e| e.to_string()) } else { Ok(()) }
        });
        tell(app, done);
    }

    /// The right-click menu while his bones are changed.
    fn making_menu(&self, cx: &mut Cx<'_, '_>, c: &Character, on: &Touch, making: &mut Making) {
        let ui = cx.ui;
        let Some(_list) = menu::context(ui, "rig-bones-menu", on) else { return };
        let (full, stays) = (making.full(cx.app, c), making.stays(cx.app, c));
        if MenuRow::new("rig-menu-add", "Add a bone").does("One that hangs from this").icon(Icon::Add).key(Bound::Own("A")).off(full.as_deref()).show(ui)
            && making.add(cx.app, c)
        {
            cx.show_pane(RigPane::Properties.id());
        }
        if MenuRow::new("rig-menu-name", "Rename").does("The name in all of his lists").icon(Icon::Text).key(Bound::Own("F2")).off(unpicked(cx.app)).show(ui) {
            making.ask();
            cx.show_pane(RigPane::Properties.id());
        }
        menu::rule(ui);
        if MenuRow::new("rig-menu-out", "Take it out").does("Once no clip, marker, part or skin has it").icon(Icon::Delete).key(Bound::Own("Delete")).danger().off(stays.as_deref()).show(ui) {
            making.remove(cx.app, c);
        }
        menu::rule(ui);
        if MenuRow::new("rig-menu-fit", "Fit it").does("Moves until the bone fills the picture").icon(Icon::Fit).key(Bound::Own(".")).off(unpicked(cx.app)).show(ui) {
            self.fit(cx.app);
        }
    }

    /// The right-click menu of the picture: about the bone picked.
    fn menu(&self, ui: &Ui, app: &mut App, hand: &mut Hand, on: &Touch) {
        let Some(_list) = menu::context(ui, "rig-picture-menu", on) else { return };
        let none = unpicked(app);
        let node = app.pose.selected;
        let still = node.is_some_and(|n| app.pose_keyed(n) == Ok([false; 2])).then_some("It is at rest");
        if MenuRow::new("rig-menu-rest", "Back to rest").does("The bone as the model has it").key(Bound::Own("Alt+R")).off(none.or(still)).show(ui) {
            rest(app, false);
        }
        if MenuRow::new("rig-menu-rest-all", "All of him back to rest").does("Every bone as the model has it").key(Bound::Own("Shift+Alt+R")).show(ui) {
            rest(app, true);
        }
        menu::rule(ui);
        if MenuRow::new("rig-menu-copy", "Copy").does("How far the bone is turned and moved from rest").icon(Icon::Copy).off(none).show(ui) {
            hand.copied = node.and_then(|n| app.pose_off_rest(n).ok());
        }
        let nothing = hand.copied.is_none().then_some("Copy a bone first");
        if MenuRow::new("rig-menu-paste", "Paste").does("Turns and moves this bone from its rest as the other was").icon(Icon::Paste).off(none.or(nothing)).show(ui)
            && let Some((node, (turn, moved))) = node.zip(hand.copied)
        {
            let done = app.pose_on_rest(node, turn, moved).and_then(|(turn, at)| {
                let step = app.pose_drag()?;
                app.pose_put(node, Kind::Rotation, turn, step)?;
                if moved.iter().any(|v| v.abs() > 1e-5) { app.pose_put(node, Kind::Translation, at, step) } else { Ok(()) }
            });
            tell(app, done.map_err(|e| e.to_string()));
        }
        if MenuRow::new("rig-menu-mirror", "Give the other side the same").does("The bone on the other side stands as this one does").icon(Icon::Mirror).key(Bound::Own("M")).off(none).show(ui) {
            mirror(app, false);
        }
        if MenuRow::new("rig-menu-across", "Go to the other side").does("Picks the bone on the other side").off(none).show(ui) {
            let _ = app.pose_select_step(crate::app::pose::Step::Opposite);
        }
        menu::rule(ui);
        let end = super::may_stay(app);
        let kept = end.is_ok_and(|end| stays(app, end));
        if MenuRow::new("rig-menu-stay", "Stay where it is").does("The hand or foot stays while the rest of him moves").key(Bound::Own("P")).check(kept).off(end.err()).show(ui) {
            stay(app);
        }
        let faceless = app.pose_nodes().is_ok_and(|n| pose_ik::head_and_neck(n).is_none()).then_some("It has no head to turn");
        if MenuRow::new("rig-menu-look", "Look at it").does("Turns the head and the neck to the bone").off(none.or(faceless)).show(ui)
            && let Some(at) = node.and_then(|n| Some(app.pose_world().ok()?.get(n)?.1))
        {
            let done = app.pose_look(at, None).map_err(|e| e.to_string());
            tell(app, done);
        }
        menu::rule(ui);
        if MenuRow::new("rig-menu-fit", "Fit it").does("Moves until the bone fills the picture").icon(Icon::Fit).key(Bound::Own(".")).off(none).show(ui) {
            self.fit(app);
        }
    }
}

impl Going {
    /// Nothing it did stays.
    fn take_back(&self, app: &mut App, hand: &mut Hand, making: &mut Making) {
        hand.drag = None;
        if self.bench == RigBench::Bones {
            return making.take_back(app, self.steps);
        }
        if app.pose_serial() != self.pose {
            let done = app.pose_undo(false).map(|_| ()).map_err(|e| e.to_string());
            tell(app, done);
        }
        app.pose.pins.clone_from(&self.pins);
    }
}

/// `node` is a hand or a foot that its limb follows.
fn reaches(app: &App, hand: &Hand, node: usize) -> bool {
    app.pose.bench == RigBench::Pose && hand.hold && app.pose_limb(node).is_some()
}

/// X, Y and Z of a key's move or turn are the bone's own, and not the
/// scene's. A hand goes through the scene.
fn own_ways(app: &App, hand: &Hand, node: usize, kind: ModalKind) -> bool {
    app.pose.space == Space::Local && !(kind == ModalKind::Move && reaches(app, hand, node))
}

/// The grips over the picture: what an elbow or a knee points at while its
/// hand or foot is moved, and what he looks at.
fn handles(app: &App, hand: &Hand, seen: &Seen) -> Vec<Handle> {
    let Ok(world) = app.pose_world() else { return Vec::new() };
    let line = |from: usize, to: [f32; 3]| Some((seen.at(world.get(from)?.1)?, seen.at(to)?));
    let made = match app.pose.tool {
        Tool::Rotate => None,
        Tool::Move => app.pose.selected.filter(|_| hand.hold).and_then(|end| {
            let l = app.pose_limb(end)?;
            let at = app.pose_pole(l).ok()?;
            let (from, to) = line(l.lower, at)?;
            let bend = if is_hand(app, end) { "elbow" } else { "knee" };
            Some(Handle { grip: Grip::Pole(end), at, from, to, words: format!("Where the {bend} points") })
        }),
        Tool::Look => app.pose_look_point().ok().and_then(|at| {
            let (head, _) = pose_ik::head_and_neck(app.pose_nodes().ok()?)?;
            let (from, to) = line(head, at)?;
            Some(Handle { grip: Grip::Look, at, from, to, words: "What he looks at".to_owned() })
        }),
    };
    made.into_iter().collect()
}

/// The hand or foot whose joint is under the pointer, to be dragged by it.
fn taken(app: &App, hand: &Hand, joints: &[Joint], over: &Over, mouse: [f32; 2]) -> Option<(Grip, [f32; 3])> {
    if !hand.hold || app.pose.tool == Tool::Look {
        return None;
    }
    let ends = pose_ik::limbs(app.pose_nodes().ok()?);
    let near = |end: &usize| joints.get(*end).and_then(|j| j.at).is_some_and(|at| over.on_handle(at, mouse));
    let end = ends.into_iter().map(|l| l.end).find(near)?;
    Some((Grip::Reach(end), app.pose_world().ok()?.get(end)?.1))
}

/// `grip` dragged to `to`.
fn pull(ui: &Ui, app: &mut App, hand: &mut Hand, grip: Grip, to: [f32; 3]) {
    let end = match grip {
        Grip::Reach(end) => return hand.reach(ui, app, grip.by(), end, to),
        Grip::Pole(end) => Some(end),
        Grip::Look => None,
    };
    let done = hand.step(app, grip.by()).and_then(|step| {
        let Some(end) = end else { return app.pose_look(to, Some(step)).map_err(|e| e.to_string()) };
        let at = app.pose_world().map_err(|e| e.to_string())?[end].1;
        app.pose_ik(end, at, Some(to), Some(step)).map_err(|e| e.to_string())
    });
    tell(app, done);
}

/// What a click on `under` picks, the nearest first: with `next`, the one
/// behind what is picked.
fn picked(under: &[usize], now: Option<usize>, next: bool) -> Option<usize> {
    let at = now.filter(|_| next).and_then(|n| under.iter().position(|u| *u == n));
    under.get(at.map_or(0, |n| (n + 1) % under.len())).copied()
}

/// What there is to say of the picture itself.
pub(in crate::ui::screens) fn said_of(app: &App) -> Option<String> {
    match &app.pose.shown {
        Shown::None => None,
        Shown::Loading => Some("Shown plainly while the game's picture is made".to_owned()),
        Shown::Preview(why) => Some(picture_lacks::plainly(why)),
        Shown::Game(_) => None,
    }
}

/// `at rest`, or how far `node` is turned and moved from it.
pub(super) fn stands(app: &App, node: usize) -> String {
    let Ok((turn, moved)) = app.pose_off_rest(node) else { return String::new() };
    let [z, y, x] = anim_edit::rotation_to_angles(turn);
    differs([x, y, z], moved)
}

fn differs(turn: [f32; 3], moved: [f32; 3]) -> String {
    let mut words = Vec::new();
    if turn.iter().any(|v| v.abs() >= 0.05) {
        let [x, y, z] = turn.map(tidy);
        words.push(format!("turned {x}, {y}, {z}"));
    }
    if moved.iter().any(|v| v.abs() >= 0.0005) {
        let [x, y, z] = moved;
        words.push(format!("moved {x:.3}, {y:.3}, {z:.3}"));
    }
    if words.is_empty() { "at rest".to_owned() } else { words.join("   ") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::picture_lacks::tests::{HEADLIGHTS, pass};

    /// The line under him is in words, however the renderer put it.
    #[test]
    fn what_is_said_of_him_holds_no_debug_text() {
        let mut app = App::new();
        let gaps = vec![pass(HEADLIGHTS, 108, 0)];
        app.pose.lacks = app.tell_lacks(map::TagId(1), &gaps);
        app.pose.shown = Shown::Game(gaps);
        assert_eq!(said_of(&app), None, "the count has a place of its own");
        app.pose.shown = Shown::Preview("model 0xe75c05e7 section 108: ObjectAnimation { property: 0 }".to_owned());
        for line in [picture_lacks::counted(&app.pose.lacks).unwrap(), said_of(&app).unwrap()] {
            assert!(!["0x", "{", "section"].iter().any(|raw| line.contains(raw)), "{line}");
        }
    }

    #[test]
    fn a_click_with_option_goes_to_the_bone_behind() {
        let under = [4, 7, 9];
        assert_eq!(picked(&under, Some(7), false), Some(4), "the nearest");
        assert_eq!([None, Some(4), Some(7), Some(9)].map(|now| picked(&under, now, true)), [Some(4), Some(7), Some(9), Some(4)]);
        assert_eq!(picked(&[], Some(7), true), None, "a click beside him lets go");
    }

    #[test]
    fn a_bone_at_rest_says_so() {
        assert_eq!(differs([0.0, 0.01, 0.0], [0.0; 3]), "at rest");
        assert_eq!(differs([12.5, 0.0, -90.0], [0.0; 3]), "turned 12.5, 0, -90");
        assert_eq!(differs([0.0; 3], [0.0, 0.25, 0.0]), "moved 0.000, 0.250, 0.000");
    }
}

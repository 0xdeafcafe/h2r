//! Wrap in the World. The stage owns the selection. The sheet uses the
//! model's picture coordinates, shows a preview, and keeps one undo step.
use std::cell::OnceCell;
use std::sync::Arc;

use dear_imgui_rs::{Key, MouseButton, TextureId, Ui};
use geometry_edit::Target;
use geometry_edit::mesh_edit::{Constraint, Mesh, MeshOp, ModalKind, ModalView, Projection};

use crate::app::art_reads::is_reading;
use crate::app::map_pack::Picture;
use crate::app::model_view::laid::held::{Ends, Map};
use crate::app::{Action, App, modeling};
use super::kit::bar;
use super::kit::button::Tool;
use super::kit::easel::{Easel, EaselHit, Mark, View};
use super::kit::icon::Icon;
use super::kit::layout::{Area, Dock};
use super::kit::run::{self, Run, Takes, Went};
use super::kit::tips::{Bound, Tip};
use super::kit::tokens::{self as t, size};
use super::kit::unwrap::{Unwrapped, Ways};
use super::modeling::tools::{self, Clean};
use super::shell::Cx;

mod picture;
pub(super) use picture::picture;

/// The flat half of Wrap. Both kinds of geometry supply corners in picture
/// pixels. Draw the pins over the selection, including during a drag.
pub(in crate::ui) fn sheet<'m>(
    ui: &Ui,
    room: [f32; 2],
    view: &mut View,
    easel: Easel<'_>,
    pins: &[[f32; 2]],
    marks: impl FnOnce(&EaselHit) -> Vec<Mark<'m>>,
) -> EaselHit {
    easel.show(ui, room, view, |hit| {
        let mut out = marks(hit);
        out.extend(pins.iter().map(|&at| Mark::Corner { at, held: true }));
        out
    })
}

#[derive(Default)]
struct Selection {
    points: Vec<([f32; 2], bool)>,
    edges: Vec<[usize; 2]>,
    faces: Vec<[usize; 3]>,
    material: Option<(Target, u16)>,
    mixed: bool,
    free: usize,
    centre: [f32; 2],
}

impl Selection {
    fn read(app: &App, part: Option<Target>) -> Self {
        let mut s = Self::default();
        if let Some(t) = part {
            if let Some(m) = app.modeling.session.mesh(t) {
                s.add(t, m);
            }
        } else {
            for (t, m) in app.desk().whole_meshes() {
                s.add(t, &m);
            }
        }
        if s.free > 0 {
            s.centre = s.centre.map(|v| v / s.free as f32);
        }
        s
    }

    fn add(&mut self, t: Target, m: &Mesh) {
        if m.selection().is_empty() {
            return;
        }
        for f in m.face_ids() {
            let start = self.points.len();
            let loops = m.face_loops(f);
            for &l in &loops {
                if !m.uv_selected(l) {
                    continue;
                }
                let uv = m.corner(l).uv;
                let pinned = m.uv_pinned(l);
                if !pinned {
                    self.free += 1;
                    self.centre[0] += uv[0];
                    self.centre[1] += uv[1];
                }
                let i = self.points.len();
                self.points.push((uv, pinned));
                let next = m.loop_next(l);
                if m.uv_selected(next) {
                    self.edges.push([i, if next == loops[0] { start } else { i + 1 }]);
                }
            }
            if self.points.len() == start {
                continue;
            }
            let material = m.face_material(f);
            let (first, index) = *self.material.get_or_insert((t, material));
            self.mixed |= first.tag != t.tag || index != material;
            if self.points.len() - start == loops.len() {
                self.faces.extend((start + 2..self.points.len()).map(|i| [start, i - 1, i]));
            }
        }
    }

    fn pixels(&self, size: [f32; 2]) -> Pixels {
        // Level UVs can be many repeats away from the first tile.
        let mid = if self.free > 0 { self.centre } else { self.points[0].0 };
        let tile = mid.map(f32::floor);
        let at = |uv: [f32; 2]| [0, 1].map(|i| (uv[i] - tile[i]) * size[i]);
        let points = self.points.iter().map(|&(uv, _)| at(uv)).collect();
        let pins = self.points.iter().filter(|p| p.1).map(|p| at(p.0)).collect();
        Pixels { points, pins, centre: at(mid), size }
    }
}

struct Pixels {
    points: Vec<[f32; 2]>,
    pins: Vec<[f32; 2]>,
    centre: [f32; 2],
    size: [f32; 2],
}

impl Pixels {
    /// Convert from the sheet's pixels to the mesh's repeating UVs. Keep
    /// the rotation circular on a non-square texture.
    fn matrix(&self, map: Map, centre: [f32; 2]) -> [[f32; 3]; 2] {
        let to = map.at(self.centre);
        [0, 1].map(|i| {
            let a = map.0[i][0] * self.size[0] / self.size[i];
            let b = map.0[i][1] * self.size[1] / self.size[i];
            let delta = (to[i] - self.centre[i]) / self.size[i];
            [a, b, centre[i] + delta - a * centre[0] - b * centre[1]]
        })
    }
}

struct Preview {
    points: Vec<[f32; 2]>,
    edges: Vec<[[f32; 2]; 2]>,
    faces: Vec<[[f32; 2]; 3]>,
}

impl Preview {
    fn new(s: &Selection, pixels: &Pixels, map: Map) -> Self {
        let points: Vec<_> = pixels.points.iter().enumerate().map(|(i, &p)| if s.points[i].1 { p } else { map.at(p) }).collect();
        let edges = s.edges.iter().map(|e| e.map(|i| points[i])).collect();
        let faces = s.faces.iter().map(|f| f.map(|i| points[i])).collect();
        Self { points, edges, faces }
    }
}

const TOOLS: [(ModalKind, Icon, &str, &str, &str); 3] = [
    (ModalKind::Move, Icon::Move, "uv-move", "Move", "G"),
    (ModalKind::Rotate, Icon::Rotate, "uv-turn", "Turn", "R"),
    (ModalKind::Scale, Icon::Scale, "uv-size", "Size", "S"),
];
const STEP: f32 = 15.0;
const LEAST: f32 = 0.02;

/// The picture as the pointer moves on it: across, and up it, looked at from
/// the front.
const FLAT: ModalView = ModalView { right: [1.0, 0.0, 0.0], up: [0.0, -1.0, 0.0], toward: [0.0, 0.0, -1.0], units_per_px: 1.0 };
/// A size with Shift goes in steps of so much of it.
const SIZES: f32 = 0.1;

/// `by`, so that the edges of `ends` come to whole pixels, along the way it
/// goes.
pub(in crate::ui) fn whole(ends: Ends, by: [f32; 2]) -> Map {
    Map::shift([0, 1].map(|i| if by[i] == 0.0 { 0.0 } else { (ends[0][i] + by[i]).round() - ends[0][i] }))
}

/// A move, turn or size that a key began: it follows the pointer with no
/// button held, and takes a number ([`run`]).
#[derive(Clone, Debug)]
pub(in crate::ui) struct Grab {
    pub(in crate::ui) run: Run,
}

impl Grab {
    pub(in crate::ui) fn new(kind: ModalKind, ends: Ends) -> Self {
        let [x, y] = [0, 1].map(|i| (ends[0][i] + ends[1][i]) * 0.5);
        Self { run: Run::new(kind, [x, y, 0.0], FLAT.toward, None) }
    }

    /// The keys of one frame: whether it is done, and whether it is taken
    /// back. X is the way across and Y the way down; a turn has one way to
    /// go.
    pub(in crate::ui) fn keys(&mut self, ui: &Ui) -> (bool, bool) {
        let axes = if self.run.modal.kind == ModalKind::Rotate { 0 } else { 2 };
        let went = self.run.keys(ui, Takes { axes, planes: false, ..Takes::SCENE });
        if let Went::Over(kind) = went {
            self.becomes(kind);
        }
        (went == Went::Kept, went == Went::Back)
    }

    /// Goes over to another of the three. The way it was kept to means
    /// nothing to a turn.
    pub(in crate::ui) fn becomes(&mut self, kind: ModalKind) {
        self.run.becomes(kind);
        if kind == ModalKind::Rotate {
            self.run.modal.constraint = Constraint::Free;
        }
    }

    /// The pointer is at `at`.
    pub(in crate::ui) fn follow(&mut self, at: [f32; 2], shift: bool) {
        let from = self.run.began(at);
        let modal = &mut self.run.modal;
        modal.step = match modal.kind {
            ModalKind::Move => None,
            ModalKind::Rotate => shift.then_some(STEP),
            ModalKind::Scale => shift.then_some(SIZES),
        };
        let [x, y, _] = modal.pivot;
        modal.pointer(&FLAT, [x, y], from, at);
    }

    /// What it does to the box `ends`.
    pub(in crate::ui) fn map(&self, ends: Ends) -> Map {
        let modal = &self.run.modal;
        let ([x, y, _], typed, rows) = (modal.pivot, modal.typed(), modal.affine().rows);
        match modal.kind {
            ModalKind::Move => {
                let by = [rows[0][3], rows[1][3]];
                if typed.is_some() { Map::shift(by) } else { whole(ends, by) }
            }
            // A number turns it clockwise, as the pane's own does.
            ModalKind::Rotate => Map::turn([x, y], typed.unwrap_or_else(|| rows[1][0].atan2(rows[0][0]).to_degrees())),
            ModalKind::Scale => Map::size([x, y], [rows[0][0], rows[1][1]].map(|v| if typed.is_some() { v } else { v.max(LEAST) })),
        }
    }

    /// What it does, and by how much.
    pub(in crate::ui) fn words(&self, ends: Ends) -> (String, String) {
        let modal = &self.run.modal;
        let name = run::name(modal.kind);
        let along = match modal.constraint {
            Constraint::Axis(0) => " across",
            Constraint::Axis(_) => " down",
            _ => "",
        };
        let unit = [" dots", "\u{b0}", "\u{d7}"][modal.kind as usize];
        let typed = modal.typed_text();
        if !typed.is_empty() {
            return (format!("{name}{along}"), format!("{typed}{unit}"));
        }
        let [[a, c, x], [b, d, y]] = self.map(ends).0;
        let by = match (modal.kind, modal.constraint) {
            (ModalKind::Move, Constraint::Axis(0)) => format!("{x:.0}"),
            (ModalKind::Move, Constraint::Axis(_)) => format!("{y:.0}"),
            (ModalKind::Move, _) => format!("{x:.0}, {y:.0}"),
            (ModalKind::Rotate, _) => format!("{:.1}", b.atan2(a).to_degrees()),
            (ModalKind::Scale, Constraint::Axis(1)) => format!("{d:.2}"),
            (ModalKind::Scale, _) => format!("{:.2}", a.hypot(c)),
        };
        (format!("{name}{along}"), format!("{by}{unit}"))
    }
}

#[derive(Default)]
pub struct Panel {
    binding: Option<((u64, u64, Target, u16), Option<Arc<Picture>>)>,
    seen: Option<(u64, u64, Option<Target>, Option<(map::TagId, bool)>)>,
    selection: Selection,
    view: View,
    tool: usize,
    grab: Option<Grab>,
    drag: bool,
    over: Option<usize>,
}

impl Panel {
    pub(in crate::ui) fn has_keys(&self, ui: &Ui) -> bool {
        self.over.is_some_and(|frame| ui.frame_count().saturating_sub(frame) <= 1)
    }

    pub(in crate::ui) fn running(&self, ui: &Ui) -> bool {
        self.has_keys(ui) && self.grab.is_some()
    }

    fn texture(&mut self, cx: &mut Cx<'_, '_>) -> (Option<TextureId>, [u32; 2], &'static str) {
        let blank = [256; 2];
        let Some((target, material)) = self.selection.material else { return (None, blank, "") };
        if self.selection.mixed {
            return (None, blank, "Several materials");
        }
        let key = (cx.app.session.world_rev(), cx.app.shown_tags().rev(), target, material);
        if self.binding.as_ref().is_none_or(|(k, _)| k != &key) {
            let found = picture(cx.app, target, material);
            if found.as_ref().is_err_and(|why| is_reading(why)) {
                return (None, blank, "Reading the picture");
            }
            self.binding = Some((key, found.ok()));
            self.view.fit();
        }
        let Some((_, Some(pic))) = &self.binding else { return (None, blank, "No readable texture") };
        (cx.studio.map_list.picture(cx.gpu, "geometry-wrap", pic), [pic.width.max(1), pic.height.max(1)], "")
    }

    fn bar(&mut self, cx: &mut Cx<'_, '_>, part: Option<Target>, note: &str, width: f32) {
        let ui = cx.ui;
        let none = self.selection.points.is_empty();
        let off = none.then_some("Pick points, edges or faces on the stage first");
        let locked = off.or((self.selection.free == 0).then_some("Unpin a corner first"));
        bar::pane_bar(ui, "wrap-other", width, size::TOOL, |end, _| {
            if end == bar::End::Right {
                if Tool::new("uv-fit", Icon::Fit, "Fit", "Fits the picture in the window").key(Bound::Own("0")).show(ui) {
                    crate::ui::kit::touch::acted("fit");
                    self.view.fit();
                }
                return;
            }
            for (i, (_, icon, id, name, key)) in TOOLS.into_iter().enumerate() {
                if i > 0 { bar::next(ui); }
                if Tool::new(id, icon, name, "Drag on the picture to change the unpinned corners").key(Bound::Own(key)).on(self.tool == i).off(locked).show(ui) {
                    self.tool = i;
                }
            }
            for (i, (id, icon, name, does, op)) in [
                ("uv-island", Icon::Link, "Island", "Selects the whole connected piece of the picture", MeshOp::UvSelectIsland),
                ("uv-pin", Icon::Pin, "Pin", "Keeps these corners in place when laying out the picture", MeshOp::UvPin { pinned: true }),
                ("uv-unpin", Icon::Remove, "Unpin", "Lets the selected corners move again", MeshOp::UvPin { pinned: false }),
                ("uv-project-planar", Icon::Square, "Flat", "Projects along the faces' normal", MeshOp::UvProject { projection: Projection::Planar }),
                ("uv-project-box", Icon::Crate, "Box", "Projects from the six sides of a box", MeshOp::UvProject { projection: Projection::Box }),
                ("uv-project-cylinder", Icon::Repeat, "Cylinder", "Projects round a cylinder", MeshOp::UvProject { projection: Projection::Cylindrical }),
            ].into_iter().enumerate() {
                if i % 3 == 0 { bar::gap(ui); } else { bar::next(ui); }
                if Tool::new(id, icon, name, does).off(if i >= 3 { locked } else { off }).show(ui) {
                    tools::apply(cx.actions, part, op);
                }
            }
            bar::next(ui);
            let why = if part.is_some() && none { None } else { locked };
            if Tool::new("uv-unwrap", Icon::Mesh, "Lay flat", "Lays out the picked faces, or the whole open part when nothing is picked").off(why).show(ui) {
                let op = Clean::Unwrap.op(&cx.app.modeling.tool.params);
                if let Some(t) = part && let Some(m) = cx.app.modeling.session.mesh(t) {
                    cx.actions.extend(modeling::step(t, tools::on_faces(m, op)).map(Action::Model));
                } else {
                    tools::apply(cx.actions, part, op);
                }
            }
            if !note.is_empty() {
                bar::gap(ui);
                bar::said(ui, note);
            }
        });
    }

    pub(in crate::ui) fn draw(&mut self, cx: &mut Cx<'_, '_>, part: Option<Target>) {
        let ui = cx.ui;
        let scope = cx.app.bsp.whole.as_ref().map(|w| (w.tag, w.instances));
        let seen = (cx.app.session.world_rev(), cx.app.modeling.session.rev(), part, scope);
        if !self.has_keys(ui) {
            self.grab = None;
        }
        if self.seen != Some(seen) {
            self.selection = Selection::read(cx.app, part);
            self.seen = Some(seen);
            self.grab = None;
        }
        let (picture, pixels, note) = self.texture(cx);
        let words = self.grab.as_ref().map(|g| {
            let [x, y, _] = g.run.modal.pivot;
            let (kind, by) = g.words([[x, y]; 2]);
            format!("{kind} {by}")
        });
        let mut dock = Dock::new(ui, Area::here(ui, cx.room));
        dock.top(size::PANE_TOOLS, |bar| self.bar(cx, part, words.as_deref().unwrap_or(note), bar.width()));
        if dock.fill(|area| {
            if self.selection.points.is_empty() {
                super::kit::words::note(ui, "Pick points, edges or faces on the level to see their wrap", None);
                self.over = None;
            } else {
                self.draw_sheet(cx, part, area, picture, pixels);
            }
        }).is_none() {
            self.over = None;
        }
    }

    fn draw_sheet(&mut self, cx: &mut Cx<'_, '_>, part: Option<Target>, area: Area, picture: Option<TextureId>, size: [u32; 2]) {
        let ui = cx.ui;
        let tip = Tip::new("Wrap", "Drag the selection, or press G, R or S. X or Y keeps it to a line. Type a number, then Return. Escape cancels");
        let easel = Easel { id: "geometry-wrap-easel", tip, picture, size, around: true, grid: None };
        let pixels = self.selection.pixels(size.map(|v| v as f32));
        let preview = OnceCell::new();
        let mut kept = None;
        let ends = [pixels.centre; 2];
        let accepts_keys = self.has_keys(ui) && !super::interact::text_active(ui);
        if accepts_keys && self.grab.is_none() && !ui.io().key_ctrl() && !ui.io().key_super() && !ui.io().key_alt()
            && [Key::Key0, Key::Keypad0].into_iter().any(|key| ui.is_key_pressed_with_repeat(key, false))
        {
            self.view.fit();
        }
        let grab = &mut self.grab;
        let hit = sheet(ui, area.size(), &mut self.view, easel, &pixels.pins, |hit| {
            let io = ui.io();
            if grab.is_none() && hit.touch.hovered && !hit.moving && self.selection.free > 0 && !super::interact::text_active(ui) {
                let drag = hit.touch.pressed;
                let key = if accepts_keys && !io.key_ctrl() && !io.key_super() && !io.key_alt() {
                    run::KEYS.into_iter().find(|(k, _)| ui.is_key_pressed_with_repeat(*k, false)).map(|(_, kind)| kind)
                } else {
                    None
                };
                if let Some(kind) = key.or_else(|| drag.then_some(TOOLS[self.tool].0)) {
                    self.drag = drag;
                    *grab = Some(Grab::new(kind, ends));
                }
            }
            let mut map = Map::NONE;
            if let Some(g) = grab.as_mut() {
                let (done, back) = g.keys(ui);
                g.follow(hit.at, io.key_shift());
                map = g.map(ends);
                if back || hit.moving {
                    map = Map::NONE;
                    *grab = None;
                } else if done || (self.drag && ui.is_mouse_released(MouseButton::Left)) {
                    if map != Map::NONE {
                        kept = Some(pixels.matrix(map, self.selection.centre));
                    }
                    *grab = None;
                }
            }
            let shown = preview.get_or_init(|| Preview::new(&self.selection, &pixels, map));
            let lies = Unwrapped { size, picked: &shown.edges, picked_faces: &shown.faces, ..Default::default() };
            let mut marks = lies.marks(&Ways::default());
            marks.push(Mark::Dots { at: &shown.points, ink: t::MARK, picked: true });
            marks
        });
        self.over = (hit.touch.hovered || self.grab.is_some()).then(|| ui.frame_count());
        if let Some(matrix) = kept {
            tools::apply(cx.actions, part, MeshOp::UvTransform { matrix });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_in_pixels_keeps_the_pivot_even_outside_the_first_tile() {
        let centre = [4.25, -2.5];
        let selection = Selection { free: 1, centre, points: vec![(centre, false), ([4., -3.], true)], ..Default::default() };
        let pixels = selection.pixels([512., 128.]);
        let turn = Map::turn(pixels.centre, 90.);
        let uv = Map(pixels.matrix(turn, centre));
        for (from, to) in [(centre, centre), ([4.375, -2.5], [4.25, -2.])] {
            let got = uv.at(from);
            assert!((got[0] - to[0]).abs() < 1e-5 && (got[1] - to[1]).abs() < 1e-5);
        }
        let preview = Preview::new(&selection, &pixels, turn);
        assert_eq!(preview.points[1], pixels.pins[0]);
    }
}

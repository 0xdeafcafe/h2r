//! The wrap: where on their picture the faces of a part lie, drawn over it.
//! A drag moves, turns or sizes what is picked there; a click picks the face
//! under the pointer.

use std::collections::HashMap;
use std::sync::Arc;

use bitmap_edit::unwrap::{Face, FaceName, Lay, Line, Lines, Look, Unwrap, in_pixels, stretch_colour};
use dear_imgui_rs::MouseButton;
use geometry_edit::Target;
use geometry_edit::mesh_edit::{FaceId, Mesh, MeshOp, Projection, SelectHow, SelectMode};

use super::super::parts::tools;
use super::{Now, Shape, step};
use crate::app::Action;
use crate::app::art_reads::is_reading;
use crate::app::map_pack::Picture;
use crate::app::modeling::ModelAction;
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::easel::{Corners, Easel, Mark, Tinted, View};
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::size;
use crate::ui::kit::unwrap::{self, Unwrapped, Ways};
use crate::ui::shell::Cx;
use crate::ui::uv;

/// A drag is one step of Undo.
const RUN: u64 = 0x5556_4c34;
/// A material with no picture is a square of this many pixels.
const BLANK: [u32; 2] = [256; 2];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Way {
    #[default]
    Move,
    Turn,
    Size,
}

/// How the faces of one material lie, in the pixels of a picture.
struct Lies {
    mesh: Arc<Mesh>,
    material: u16,
    size: [u32; 2],
    pieces: Vec<Line>,
    stretched: Vec<Tinted>,
}

impl Lies {
    /// They stay where their corners say, off the picture too: that is
    /// where they are taken hold of.
    fn new(mesh: Arc<Mesh>, material: u16, size: [u32; 2]) -> Self {
        let mut faces = Vec::new();
        for f in mesh.face_ids().filter(|&f| mesh.face_material(f) == material) {
            let loops = mesh.face_loops(f);
            let corner = |n: usize| (mesh.position(mesh.loop_vert(loops[n])), mesh.corner(loops[n]).uv);
            for n in 2..loops.len() {
                let [a, b, c] = [corner(0), corner(n - 1), corner(n)];
                faces.push(Face { name: FaceName { section: 0, face: f.0 }, material: 0, at: [a.0, b.0, c.0], uv: [a.1, b.1, c.1] });
            }
        }
        let lies = Unwrap::new(faces);
        let pixels = |uv: [f32; 2]| [uv[0] * size[0] as f32, uv[1] * size[1] as f32];
        let stretched = lies.stretches(0, size).into_iter().map(|(n, by)| (lies.faces()[n].uv.map(pixels), stretch_colour(by))).collect();
        Self { pieces: in_pixels(&lies.outline(0, Lines::Pieces, Lay::AsItIs), size), stretched, mesh, material, size }
    }
}

pub(super) struct Wrap {
    view: View,
    way: Way,
    ways: Ways,
    lies: Option<Lies>,
    /// The picture of the material last shown.
    picture: Option<((u64, u64, Target, u16), Option<Arc<Picture>>)>,
    dragging: bool,
}

impl Default for Wrap {
    fn default() -> Self {
        // What is moved here is corners: every face is in sight.
        let ways = Ways { every: true, ..Ways::default() };
        Self { view: View::default(), way: Way::default(), ways, lies: None, picture: None, dragging: false }
    }
}

/// What of a mesh lies on one material's picture.
struct Laid {
    material: u16,
    /// By their places, 0 to 1: the edges, those round what is picked, and
    /// the faces all of whose corners are.
    edges: Vec<[[f32; 2]; 2]>,
    picked: Vec<[[f32; 2]; 2]>,
    faces: Vec<Corners>,
    pinned: Vec<[f32; 2]>,
    /// The middle of what is picked and free to move.
    middle: Option<[f32; 2]>,
    /// More than one material is picked: this is the first.
    mixed: bool,
}

/// The material of what is picked, or of the first face with nothing picked.
fn laid(mesh: &Mesh) -> Option<Laid> {
    let picked = |f: FaceId| mesh.face_loops(f).into_iter().any(|l| mesh.uv_selected(l));
    let of: Vec<u16> = mesh.face_ids().filter(|&f| picked(f)).map(|f| mesh.face_material(f)).collect();
    let material = of.first().copied().or_else(|| mesh.face_ids().next().map(|f| mesh.face_material(f)))?;
    let mut out = Laid { material, edges: Vec::new(), picked: Vec::new(), faces: Vec::new(), pinned: Vec::new(), middle: None, mixed: of.iter().any(|m| *m != material) };
    let (mut sum, mut free) = ([0.0f32; 2], 0);
    // An edge two of the picked faces have in one place is inside them.
    let mut sides: HashMap<[(u32, [u32; 2]); 2], ([[f32; 2]; 2], u32)> = HashMap::new();
    for f in mesh.face_ids().filter(|&f| mesh.face_material(f) == material) {
        let loops = mesh.face_loops(f);
        let whole = loops.iter().all(|&l| mesh.uv_selected(l));
        if whole {
            let c: Vec<[f32; 2]> = loops.iter().map(|&l| mesh.corner(l).uv).collect();
            out.faces.extend((2..c.len()).map(|n| [c[0], c[n - 1], c[n]]));
        }
        for l in loops {
            let next = mesh.loop_next(l);
            let (a, b) = (mesh.corner(l).uv, mesh.corner(next).uv);
            if mesh.uv_pinned(l) {
                out.pinned.push(a);
            }
            if mesh.uv_selected(l) && !mesh.uv_pinned(l) {
                sum = [sum[0] + a[0], sum[1] + a[1]];
                free += 1;
            }
            if whole {
                let end = |l, uv: [f32; 2]| (mesh.loop_vert(l).0, uv.map(|v| (v + 0.0).to_bits()));
                let (p, q) = (end(l, a), end(next, b));
                sides.entry(if p <= q { [p, q] } else { [q, p] }).or_insert(([a, b], 0)).1 += 1;
                out.edges.push([a, b]);
            } else if mesh.uv_selected(l) && mesh.uv_selected(next) {
                out.picked.push([a, b]);
            } else {
                out.edges.push([a, b]);
            }
        }
    }
    out.picked.extend(sides.into_values().filter_map(|(side, times)| (times == 1).then_some(side)));
    out.middle = (free > 0).then(|| sum.map(|s| s / free as f32));
    Some(out)
}

/// What a drag of `by`, in shares of the picture, does about `middle`.
/// `points` is the same drag on the screen.
fn dragged(way: Way, [u, v]: [f32; 2], by: [f32; 2], points: f32) -> [[f32; 3]; 2] {
    match way {
        Way::Move => [[1.0, 0.0, by[0]], [0.0, 1.0, by[1]]],
        Way::Turn => {
            let (s, c) = (points * 0.015).sin_cos();
            [[c, -s, u - c * u + s * v], [s, c, v - s * u - c * v]]
        }
        Way::Size => {
            let k = (points * 0.01).exp();
            [[k, 0.0, u * (1.0 - k)], [0.0, k, v * (1.0 - k)]]
        }
    }
}

/// The face of `material` that lies over `at`.
fn face_at(mesh: &Mesh, material: u16, at: [f32; 2]) -> Option<FaceId> {
    let over = |f: FaceId| {
        let c: Vec<[f32; 2]> = mesh.face_corners(f).iter().map(|c| c.uv).collect();
        let crosses = |i: usize| {
            let (a, b) = (c[i], c[(i + 1) % c.len()]);
            (a[1] > at[1]) != (b[1] > at[1]) && at[0] < (b[0] - a[0]) * (at[1] - a[1]) / (b[1] - a[1]) + a[0]
        };
        (0..c.len()).filter(|&i| crosses(i)).count() % 2 == 1
    };
    mesh.face_ids().find(|&f| mesh.face_material(f) == material && over(f))
}

impl Shape {
    /// Draws the pane, the picture seen as `look` has it. The material it
    /// is on.
    pub(in crate::ui::screens::model) fn wrapped(&mut self, cx: &mut Cx<'_, '_>, look: &mut Look) -> Option<u16> {
        let (ui, room) = (cx.ui, cx.room);
        let Some(now) = self.now() else {
            let (icon, words, hint) = self.not().map_or((Icon::Mesh, "Nothing is in hand", String::new()), |n| (n.icon, n.words, n.hint.clone()));
            feedback::empty(ui, "shape-wrap-none", icon, words, &hint, None, room);
            return None;
        };
        let Some(laid) = laid(&now.mesh) else {
            feedback::empty(ui, "shape-wrap-bare", Icon::Mesh, "The part has no faces", "Undo, or pick another version of it", None, room);
            return None;
        };
        self.wrap.ways.look = *look;
        tools(ui, || self.wrap_tools(cx, &now, &laid));
        *look = self.wrap.ways.look;
        let picture = self.picture(cx, now.target, laid.material);
        let across = picture.as_ref().map_or(BLANK, |p| [p.width, p.height]);
        let texture = if *look == Look::Checker {
            let squares = cx.app.bitmap_preview.checker(across);
            cx.studio.map_list.picture(cx.gpu, "shape-wrap-squares", &squares)
        } else {
            picture.as_ref().and_then(|p| cx.studio.map_list.picture(cx.gpu, "shape-wrap", p))
        };
        let ways = self.wrap.ways;
        let held = self.wrap.lies.take().filter(|l| Arc::ptr_eq(&l.mesh, &now.mesh) && (l.material, l.size) == (laid.material, across));
        // Laying them out costs more than their edges do.
        self.wrap.lies = held.or_else(|| (!ways.every || ways.look == Look::Stretch).then(|| Lies::new(now.mesh.clone(), laid.material, across)));
        let (pieces, stretched) = self.wrap.lies.as_ref().map_or((&[][..], &[][..]), |l| (&l.pieces[..], &l.stretched[..]));
        let (faces, picked) = (in_pixels(&laid.edges, across), in_pixels(&laid.picked, across));
        // The squares are the picture itself here, as far as it goes round.
        let pixels = |p: [f32; 2]| [p[0] * across[0] as f32, p[1] * across[1] as f32];
        let picked_faces: Vec<Corners> = laid.faces.iter().map(|f| f.map(pixels)).collect();
        let lies = Unwrapped { size: across, faces: &faces, pieces, stretched, checker: None, picked: &picked, picked_faces: &picked_faces, ..Unwrapped::default() };
        let tip = Tip::new("The wrap", "Where the faces lie on their picture. A click picks one, a drag moves what is picked");
        let easel = Easel { id: "shape-wrap", tip, picture: texture, size: across, around: true, grid: None };
        let left = [room[0], (room[1] - size::PANE_TOOLS).max(size::ROW)];
        let hit = easel.show(ui, left, &mut self.wrap.view, |_| {
            let mut marks: Vec<Mark<'_>> = lies.marks(&ways);
            marks.extend(laid.pinned.iter().map(|p| Mark::Corner { at: pixels(*p), held: true }));
            marks
        });

        let points = ui.io().mouse_delta();
        let drags = hit.touch.held && !hit.moving && ui.is_mouse_dragging(MouseButton::Left);
        if let Some(middle) = laid.middle.filter(|_| drags && points != [0.0; 2]) {
            let by = [0, 1].map(|i| points[i] / (hit.lies.zoom * across[i].max(1) as f32));
            let op = MeshOp::UvTransform { matrix: dragged(self.wrap.way, middle, by, points[0]) };
            cx.actions.push(Action::Model(ModelAction::Apply { target: now.target, ops: vec![op], merge: Some(RUN) }));
        }
        self.wrap.dragging |= drags;
        if !hit.touch.held && std::mem::take(&mut self.wrap.dragging) {
            cx.actions.push(Action::Model(ModelAction::Seal));
        } else if hit.touch.clicked && !hit.moving {
            let at = [0, 1].map(|i| hit.at[i] / across[i].max(1) as f32);
            let adds = ui.io().key_shift();
            let ops = match face_at(&now.mesh, laid.material, at) {
                Some(f) => vec![MeshOp::Mode { mode: SelectMode::Face }, MeshOp::Select { ids: vec![f.0], how: if adds { SelectHow::Toggle } else { SelectHow::Set } }],
                None if adds => Vec::new(),
                None => vec![MeshOp::SelectNone],
            };
            step(cx, now.target, ops);
        }
        Some(laid.material)
    }

    fn picture(&mut self, cx: &Cx<'_, '_>, target: Target, material: u16) -> Option<Arc<Picture>> {
        let key = (cx.app.session.world_rev(), cx.app.shown_tags().rev(), target, material);
        if self.wrap.picture.as_ref().is_none_or(|(at, _)| *at != key) {
            let read = uv::picture(cx.app, target, material);
            if read.as_ref().is_err_and(|why| is_reading(why)) {
                return None;
            }
            self.wrap.picture = Some((key, read.ok()));
        }
        self.wrap.picture.as_ref()?.1.clone()
    }

    /// The row of tools over it.
    fn wrap_tools(&mut self, cx: &mut Cx<'_, '_>, now: &Now, laid: &Laid) {
        let ui = cx.ui;
        for (way, id, icon, name, does) in [
            (Way::Move, "wrap-move", Icon::Move, "Move", "A drag moves what is picked over the picture"),
            (Way::Turn, "wrap-turn", Icon::Rotate, "Turn", "A drag to the right turns what is picked"),
            (Way::Size, "wrap-size", Icon::Scale, "Size", "A drag to the right makes what is picked larger"),
        ] {
            if Tool::new(id, icon, name, does).on(self.wrap.way == way).show(ui) {
                self.wrap.way = way;
            }
            bar::next(ui);
        }
        let none = laid.picked.is_empty().then_some("Pick faces first");
        let mut op = None;
        for (id, icon, name, does, what) in [
            ("wrap-island", Icon::Target, "The whole piece", "Picks everything that hangs together on the picture", MeshOp::UvSelectIsland),
            ("wrap-pin", Icon::Pin, "Pin", "Unwrap leaves these corners where they are", MeshOp::UvPin { pinned: true }),
            ("wrap-unpin", Icon::Remove, "Unpin", "Unwrap may move these corners again", MeshOp::UvPin { pinned: false }),
            ("wrap-flat", Icon::Face, "Lay flat", "Lays the faces on the picture as they are seen from straight ahead", MeshOp::UvProject { projection: Projection::Planar }),
            ("wrap-box", Icon::Volume, "From six sides", "Lays each face on the picture from the side it looks to", MeshOp::UvProject { projection: Projection::Box }),
            ("wrap-round", Icon::Refresh, "Round it", "Wraps the picture round, as a label goes round a tin", MeshOp::UvProject { projection: Projection::Cylindrical }),
        ] {
            if Tool::new(id, icon, name, does).off(none).show(ui) {
                op = Some(what);
            }
            bar::next(ui);
        }
        if Tool::new("wrap-fit", Icon::Fit, "Fit it", "Shows all of the picture").show(ui) {
            self.wrap.view.fit();
        }
        bar::gap(ui);
        unwrap::tools(ui, &mut self.wrap.ways, None);
        if laid.mixed {
            bar::gap(ui);
            bar::word(ui, "Several materials are picked: this is the first");
        }
        if let Some(op) = op {
            step(cx, now.target, vec![op]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geometry_edit::mesh_edit::fixtures;

    fn to(m: [[f32; 3]; 2], p: [f32; 2]) -> [f32; 2] {
        m.map(|r| r[0] * p[0] + r[1] * p[1] + r[2])
    }

    #[test]
    fn a_turn_and_a_size_leave_the_middle_where_it_is() {
        let middle = [0.3, 0.7];
        for way in [Way::Turn, Way::Size] {
            let p = to(dragged(way, middle, [0.1; 2], 40.0), middle);
            assert!((p[0] - 0.3).abs() < 1e-5 && (p[1] - 0.7).abs() < 1e-5, "{way:?}");
        }
        assert_eq!(to(dragged(Way::Move, middle, [0.25, -0.5], 9.0), [0.5, 0.5]), [0.75, 0.0]);
    }

    #[test]
    fn a_click_finds_the_face_that_lies_there() {
        let m = fixtures::grid(2, 1, 1.0);
        let material = m.face_material(m.face_ids().next().unwrap());
        let left = face_at(&m, material, [0.25, 0.5]).unwrap();
        let right = face_at(&m, material, [0.75, 0.5]).unwrap();
        assert_ne!(left, right);
        assert_eq!(face_at(&m, material, [1.5, 0.5]), None);
        assert_eq!(face_at(&m, material + 1, [0.25, 0.5]), None);
    }

    #[test]
    fn with_nothing_picked_the_first_material_is_shown_and_nothing_moves() {
        let mut m = fixtures::cube(1.0);
        m.apply(&MeshOp::SelectNone).unwrap();
        let laid = laid(&m).unwrap();
        assert!(laid.picked.is_empty() && laid.middle.is_none() && !laid.mixed);
        // Each side of the cube has a material of its own.
        assert_eq!(laid.material, m.face_material(m.face_ids().next().unwrap()));
        assert_eq!(laid.edges.len(), 4);
        assert!(super::laid(&Mesh::new()).is_none());
    }

    #[test]
    fn the_line_round_what_is_picked_leaves_out_the_sides_inside_it() {
        let mut m = fixtures::grid(2, 1, 1.0);
        let faces: Vec<u32> = m.face_ids().map(|f| f.0).collect();
        m.apply(&MeshOp::Mode { mode: SelectMode::Face }).unwrap();
        m.apply(&MeshOp::Select { ids: vec![faces[0]], how: SelectHow::Set }).unwrap();
        let one = laid(&m).unwrap();
        assert_eq!((one.picked.len(), one.faces.len()), (4, 2));
        m.apply(&MeshOp::Select { ids: faces, how: SelectHow::Set }).unwrap();
        let both = laid(&m).unwrap();
        assert_eq!((both.picked.len(), both.faces.len()), (6, 4), "the side between the two is inside");
    }
}

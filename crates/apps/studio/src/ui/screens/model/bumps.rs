//! What it bumps into things with (docs/apps/studio/design/model.md,
//! "Bumps"): the shapes it moves by and the skin shots hit, over the model
//! in colours of their own, in a table, and with their numbers. Reading and
//! changing them is `app::model_view::bumps`.

use std::sync::Arc;

use dear_imgui_rs::{Key, MouseButton, Ui};
use geometry_edit::Target;
use geometry_edit::mesh_edit::math::{self, Vec3};
use map::TagId;
use scenario_edit::native_view::preview::Matrix;
use tags::collision::ShapeType;
use tags::collision::shape_edit::ShapeEdit;

use super::parts::{Draft, property, thousands, words_in};
use super::shape::{ARM, Eye};
use super::{Desk, Facts};
use crate::app::art_reads::is_reading;
use crate::app::frame;
use crate::app::model_view::bumps::{Body, Bumps, PACKED, SKIN_FACES, Size, Skin};
use crate::app::App;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::feedback;
use crate::ui::kit::field::{Change, Combo, Number, Vector};
use crate::ui::kit::form::band;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::marks::{Arms, Edge, Over};
use crate::ui::kit::row::{self, Column};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size};
use crate::ui::shell::{Cell, Cx};

/// This near to a line, in points, is on it.
const NEAR: f32 = 8.0;
const FACES_ENDS: [f32; 2] = [12.0, 2000.0];

const COLUMNS: [Column<'static>; 5] = [
    Column { title: "Name", width: size::LEVEL_CARD, right: false },
    Column { title: "Kind", width: size::DIALOG_MIN_BUTTON, right: false },
    Column { title: "Follows", width: size::LIST_SIDE_MIN, right: false },
    Column { title: "Made of", width: size::LEVEL_CARD, right: false },
    Column { title: "Size", width: 0.0, right: false },
];

/// One of the shapes it moves by, or of the skins shots hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Picked {
    Body(usize),
    Skin(usize),
}

/// A shape on its way along one of its bone's axes.
struct Drag {
    body: usize,
    axis: usize,
    /// How far a point of the screen across and down moves it.
    pull: [f32; 2],
    from: [f32; 2],
    by: f32,
}

/// What reads a skin before it changes it.
#[derive(Clone, Copy)]
enum Asked {
    /// All of them made from the shape.
    Skins,
    /// What one is made of.
    Material(Target, usize),
}

#[derive(Default)]
pub(super) struct Bench {
    now: Option<Result<Arc<Bumps>, String>>,
    of: Option<TagId>,
    picked: Option<Picked>,
    /// Kept out of the picture.
    no_moves: bool,
    no_skins: bool,
    /// The faces a part's skin has at most.
    faces: Option<f32>,
    drag: Option<Drag>,
    draft: Draft,
    /// The place being typed or dragged, until it is let go of.
    placing: Option<(Picked, usize, Vec3)>,
    /// What was asked for and waits for the disc: it is asked for again.
    asked: Option<Asked>,
    folded: [bool; 2],
}

/// What a kind of shape is called.
fn kind_of(kind: ShapeType) -> &'static str {
    match kind {
        ShapeType::Sphere => "Ball",
        ShapeType::Pill => "Pill",
        ShapeType::Box => "Box",
        _ => "Shape",
    }
}

/// `0.25`, `1.5`, `2`: a length with no more places than it needs.
fn units(v: f32) -> String {
    let words = format!("{:.3}", v + 0.0);
    words.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn size_of(size: &Size) -> String {
    match size {
        Size::Ball { radius, .. } => format!("{} across", units(radius * 2.0)),
        Size::Pill { radius, ends: [a, b] } => format!("{} across, {} long", units(radius * 2.0), units(math::length(math::sub(*b, *a)) + radius * 2.0)),
        Size::Box { half, .. } => half.map(|v| units(v * 2.0)).join(" by "),
        Size::Shape { points, half, .. } => format!("{}, {}", frame::plural(*points, "point", "points"), half.map(|v| units(v * 2.0)).join(" by ")),
    }
}

/// The middle of a shape, in its bone's space.
fn middle(size: &Size) -> Vec3 {
    match size {
        Size::Ball { at, .. } | Size::Box { at, .. } | Size::Shape { at, .. } => *at,
        Size::Pill { ends: [a, b], .. } => math::scale(math::add(*a, *b), 0.5),
    }
}

/// What its name is, or what kind it is for one without.
fn name_of(body: &Body) -> &str {
    if body.name.is_empty() { kind_of(body.kind) } else { &body.name }
}

fn listed(names: &[String], n: usize) -> &str {
    names.get(n).map_or("None", String::as_str)
}

/// A point of a bone's space where the picture has it.
fn placed(nodes: &[Matrix], bone: Option<usize>, p: Vec3) -> Vec3 {
    bone.and_then(|b| nodes.get(b)).map_or(p, |n| n.point(p))
}

/// `lines` in the picture, moved by `by` in their bone's space.
fn edges(eye: &Eye, nodes: &[Matrix], bone: Option<usize>, lines: &[[Vec3; 2]], by: Vec3) -> Vec<Edge> {
    let at = |p: Vec3| eye.at(placed(nodes, bone, math::add(p, by)));
    lines.iter().filter_map(|[a, b]| Some([at(*a)?, at(*b)?])).collect()
}

/// `axis` of a bone, one unit long.
fn along(k: usize, by: f32) -> Vec3 {
    let mut out = [0.0; 3];
    out[k] = by;
    out
}

impl Bench {
    /// Reads what the look bumps into, once a frame while it is shown.
    pub(super) fn look(&mut self, cx: &mut Cx<'_, '_>, f: &Facts) {
        if self.of != Some(f.tag) {
            *self = Self { of: Some(f.tag), faces: self.faces, ..Self::default() };
        }
        let now = cx.app.model_bumps(f.tag);
        let bumps = now.as_deref().ok();
        self.picked = self.picked.filter(|p| match *p {
            Picked::Body(n) => bumps.is_some_and(|b| n < b.moves.len()),
            Picked::Skin(n) => bumps.is_some_and(|b| n < b.skins.len()),
        });
        if self.picked.is_none() {
            (self.drag, self.placing) = (None, None);
        }
        self.now = Some(now);
    }

    pub(super) fn leave(&mut self) {
        (self.now, self.drag, self.placing, self.asked) = (None, None, None, None);
    }

    fn bumps(&self) -> Option<Arc<Bumps>> {
        self.now.as_ref()?.as_ref().ok().cloned()
    }

    /// An arm is held: the drag is not the picture's.
    pub(super) fn holds(&self) -> bool {
        self.drag.is_some()
    }

    fn faces(&self) -> f32 {
        self.faces.unwrap_or(SKIN_FACES as f32)
    }

    /// The bar: what the picture shows of them, and the skin made again.
    pub(super) fn tools(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk) {
        let ui = cx.ui;
        if let Some(asked) = self.asked.take() {
            self.ask(cx.app, f, desk, asked);
        }
        let Some(bumps) = self.bumps() else { return };
        bar::gap(ui);
        let off = bumps.moves.is_empty().then_some("It has no shapes to move by");
        if Tool::new("bumps-moves", Icon::Collide, "How it moves", "The shapes that meet the ground, walls and other things").switch(!self.no_moves).off(off).show(ui) {
            self.no_moves = !self.no_moves;
        }
        bar::next(ui);
        let off = bumps.skins.is_empty().then_some("It has no skin for shots");
        if Tool::new("bumps-shots", Icon::Weapon, "What shots hit", "The skin that shots, and you, meet").switch(!self.no_skins).off(off).show(ui) {
            self.no_skins = !self.no_skins;
        }
        bar::gap(ui);
        let off = App::no_skin_from_shape(&bumps);
        let make = Button::new("bumps-make", "Make from the shape", "Makes what shots hit again from what the look draws, with fewer faces. What it is made of stays")
            .icon(Icon::Mesh)
            .off(off);
        if bar::centred(ui, size::BUTTON, || make.show(ui)) {
            self.wants(Asked::Skins);
        }
        bar::next(ui);
        bar::word(ui, "Faces");
        let mut faces = self.faces();
        let tip = Tip::new("Faces", "The most a part's skin is made of. Fewer are quicker to hit");
        if bar::centred(ui, size::FIELD, || Number::new("bumps-faces", tip, size::VALUE_ROW_INLINE).step(1.0, 0).ends(FACES_ENDS).off(off).show(ui, &mut faces)) {
            self.faces = Some(faces);
        }
    }

    /// Asks for it in the next frame.
    fn wants(&mut self, asked: Asked) {
        self.asked = Some(asked);
        crate::perf::keep_drawing("a skin");
    }

    fn ask(&mut self, app: &mut App, f: &Facts, desk: &mut Desk, asked: Asked) {
        let done = match asked {
            Asked::Skins => self.make(app, f),
            Asked::Material(skin, material) => app.skin_material(skin, material),
        };
        if done.as_ref().is_err_and(|why| is_reading(why)) {
            self.wants(asked);
            return;
        }
        answered(app, desk, done);
    }

    fn make(&mut self, app: &mut App, f: &Facts) -> Result<(), String> {
        let made = app.skin_from_shape(f.tag, self.faces() as u32)?;
        self.no_skins = false;
        let mut words = format!("{} for shots, on {}", frame::plural(made.faces, "face", "faces"), frame::plural(made.skins, "bone", "bones"));
        if made.kept > 0 {
            words.push_str(&format!(". {} with nothing drawn on it stays as it was", frame::plural(made.kept, "bone", "bones")));
        }
        app.info(words);
        Ok(())
    }

    /// Over the picture: all of it, the one picked with its arms.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, desk: &mut Desk, eye: &Eye, nodes: &[Matrix], hit: &crate::ui::kit::stage::StageHit, over: &Over) {
        let ui = cx.ui;
        let bumps = match &self.now {
            Some(Ok(bumps)) => bumps.clone(),
            Some(Err(why)) => return over.hint(ui, why),
            None => return,
        };
        let touch = &hit.touch;
        let mouse = ui.io().mouse_pos();
        self.dragged(cx, desk, &bumps, mouse);
        let by = |n: usize| self.drag.as_ref().filter(|d| d.body == n).map_or([0.0; 3], |d| along(d.axis, d.by));
        let mut drawn: Vec<(Picked, Vec<Edge>)> = Vec::new();
        if !self.no_skins {
            drawn.extend(bumps.skins.iter().enumerate().map(|(n, s)| (Picked::Skin(n), edges(eye, nodes, s.bone, &s.lines, [0.0; 3]))));
        }
        if !self.no_moves {
            drawn.extend(bumps.moves.iter().enumerate().map(|(n, b)| (Picked::Body(n), edges(eye, nodes, b.bone, &b.lines, by(n)))));
        }
        let off = |(p, lines): &(Picked, Vec<Edge>)| (*p, over.off_lines(lines, mouse));
        let free = touch.hovered && (!touch.held || hit.at.is_some()) && self.drag.is_none();
        let near = free.then(|| drawn.iter().map(off).filter(|(_, d)| *d <= NEAR).min_by(|a, b| a.1.total_cmp(&b.1))).flatten().map(|(p, _)| p);
        for (what, lines) in &drawn {
            let ink = if matches!(what, Picked::Body(_)) { t::BUMP_BODY } else { t::BUMP_SKIN };
            over.lines(lines, ink, Some(*what) == self.picked || Some(*what) == near);
        }

        // The arms of the one picked, along its bone's own axes.
        let picked = match self.picked {
            Some(Picked::Body(n)) if !self.no_moves && bumps.off.is_none() => bumps.moves.get(n).filter(|b| !b.packed).map(|b| (n, b)),
            _ => None,
        };
        let mut hot = None;
        if let Some((n, body)) = picked {
            let at = math::add(middle(&body.size), by(n));
            let stands = placed(nodes, body.bone, at);
            let long = eye.view(stands).units_per_px * ARM;
            let line = |k: usize| math::normalize(math::sub(placed(nodes, body.bone, math::add(at, along(k, 1.0))), stands));
            let held = self.drag.as_ref().map(|d| d.axis);
            let ends = [0, 1, 2].map(|k| eye.at(math::add(stands, math::scale(line(k), long))).filter(|_| held.is_none_or(|h| h == k)));
            if let Some(middle) = eye.at(stands) {
                let arms = Arms { at: middle, ends, square: false };
                hot = held.or_else(|| over.arm_at(&arms, mouse).filter(|_| touch.hovered));
                over.arms(&arms, hot);
                if let Some(k) = hot.filter(|_| touch.pressed && held.is_none())
                    && let Some(view) = eye.along_line(stands, line(k))
                {
                    let pull = [math::dot(view.right, line(k)), -math::dot(view.up, line(k))];
                    self.drag = Some(Drag { body: n, axis: k, pull, from: mouse, by: 0.0 });
                }
            }
        }
        if let Some(drag) = &self.drag {
            return over.hint(ui, &format!("{} {}", ["X", "Y", "Z"][drag.axis], units(drag.by)));
        }
        // A click that was not an arm's picks, or lets go of what is picked.
        if hit.at.is_some() && hot.is_none() {
            self.pick(desk, &bumps, near);
        }
        if let Some((name, words)) = near.or(self.picked).and_then(|p| said_of(&bumps, p)) {
            over.facts(ui, &name, &words);
        }
    }

    fn pick(&mut self, desk: &mut Desk, bumps: &Bumps, picked: Option<Picked>) {
        if self.picked != picked {
            (self.picked, self.placing) = (picked, None);
        }
        if let Some(Picked::Skin(n)) = picked {
            desk.pick(bumps.skins.get(n).map(|s| s.part.clone()));
        }
    }

    /// A frame of an arm that is held.
    fn dragged(&mut self, cx: &mut Cx<'_, '_>, desk: &mut Desk, bumps: &Bumps, mouse: [f32; 2]) {
        let ui = cx.ui;
        let Some(drag) = &mut self.drag else { return };
        drag.by = (mouse[0] - drag.from[0]) * drag.pull[0] + (mouse[1] - drag.from[1]) * drag.pull[1];
        if ui.is_key_pressed_with_repeat(Key::Escape, false) || ui.is_mouse_clicked(MouseButton::Right) {
            self.drag = None;
        } else if !ui.is_mouse_down(MouseButton::Left)
            && let Some(drag) = self.drag.take()
            && drag.by != 0.0
        {
            self.reshape(cx.app, desk, bumps, drag.body, ShapeEdit::Shift(along(drag.axis, drag.by)));
        }
    }

    fn reshape(&mut self, app: &mut App, desk: &mut Desk, bumps: &Bumps, body: usize, edit: ShapeEdit) {
        let (Some(phmo), Some(body)) = (bumps.phmo, bumps.moves.get(body)) else { return };
        let done = app.body_shape(phmo, body, edit);
        answered(app, desk, done);
    }

    /// The table: how it moves, then what shots hit.
    pub(super) fn table(&mut self, cx: &mut Cx<'_, '_>, f: &Facts, desk: &mut Desk) {
        let ui = cx.ui;
        let room = cx.room;
        let bumps = match &self.now {
            Some(Ok(bumps)) => bumps.clone(),
            Some(Err(why)) => {
                let (icon, words) = if f.setup.target.hlmt.is_none() { (Icon::Collide, "A render model by itself bumps into nothing") } else { (Icon::Warning, "What it bumps into could not be read") };
                let hint = if f.setup.target.hlmt.is_none() { "Open the thing that is drawn with it" } else { why.as_str() };
                feedback::empty(ui, "bumps-unread", icon, words, hint, None, room);
                return;
            }
            None => return,
        };
        if bumps.moves.is_empty() && bumps.skins.is_empty() {
            let hint = match bumps.wrong.first() {
                Some(why) => why.as_str(),
                None if bumps.coll.is_none() && bumps.phmo.is_none() => "It names no collision and no physics model, so things go through it",
                None => "What it names has nothing for this look's parts",
            };
            feedback::empty(ui, "bumps-none", Icon::Collide, "It bumps into nothing", hint, None, room);
            return;
        }
        let mut table = Dock::new(ui, Area::here(ui, room));
        table.top(size::BAND, |_| row::table_head(ui, "bumps-head", &COLUMNS, None));
        let mut picked = None;
        table.rest().scroll(ui, "##bumps-rows", |column| {
            picked = column.put(|_| self.rows(cx, &bumps));
        });
        if picked.is_some() {
            self.pick(desk, &bumps, picked);
        }
    }

    fn rows(&self, cx: &Cx<'_, '_>, bumps: &Bumps) -> Option<Picked> {
        let ui = cx.ui;
        let mut picked = None;
        for why in &bumps.wrong {
            words_in(ui, why);
        }
        row::group(ui, &format!("How it moves, {}", frame::plural(bumps.moves.len(), "shape", "shapes")));
        for (n, b) in bumps.moves.iter().enumerate() {
            let size = size_of(&b.size);
            let cells = [name_of(b), kind_of(b.kind), b.node.map_or("None", |n| listed(&bumps.bones, n)), listed(&bumps.move_materials, b.material), size.as_str()];
            let on = self.picked == Some(Picked::Body(n));
            if row::table_row_with(ui, &format!("bumps-body-{n}"), Some(Icon::Collide), &COLUMNS, &cells, on, cx.focused, None).clicked {
                picked = Some(Picked::Body(n));
            }
        }
        row::group(ui, &format!("What shots hit, {}", frame::plural(bumps.skins.iter().map(|s| s.faces).sum(), "face", "faces")));
        for (n, s) in bumps.skins.iter().enumerate() {
            let size = frame::plural(s.faces, "face", "faces");
            let made = made_of(bumps, s);
            let cells = [s.part.as_str(), "Skin", s.follows.as_str(), made.as_str(), size.as_str()];
            let on = self.picked == Some(Picked::Skin(n));
            let icon = if s.refused.is_some() { Icon::Warning } else { Icon::Weapon };
            if row::table_row_with(ui, &format!("bumps-skin-{n}"), Some(icon), &COLUMNS, &cells, on, cx.focused, None).clicked {
                picked = Some(Picked::Skin(n));
            }
        }
        picked
    }

    /// The Properties pane.
    pub(super) fn side(&mut self, cx: &mut Cx<'_, '_>, desk: &mut Desk) {
        let ui = cx.ui;
        let Some(bumps) = self.bumps() else { return };
        if let Some(why) = &bumps.off {
            words_in(ui, why);
        }
        match self.picked {
            Some(Picked::Body(n)) => {
                if let Some(body) = bumps.moves.get(n) {
                    self.body(cx, desk, &bumps, n, body);
                }
            }
            Some(Picked::Skin(n)) => {
                if let Some(skin) = bumps.skins.get(n) {
                    self.skin(cx, &bumps, skin);
                }
            }
            None => words_in(ui, "Pick a shape in the picture or in the table for its size, what it is made of and the bone it follows."),
        }
    }

    fn band(&mut self, ui: &Ui, n: usize, id: &str, words: &str, note: &str) -> bool {
        let mut open = !self.folded[n];
        let shown = band(ui, id, words, note, &mut open);
        self.folded[n] = !open;
        shown
    }

    fn body(&mut self, cx: &mut Cx<'_, '_>, desk: &mut Desk, bumps: &Bumps, n: usize, body: &Body) {
        let ui = cx.ui;
        let Some(phmo) = bumps.phmo else { return };
        let off = bumps.off.as_deref();
        if self.band(ui, 0, "bumps-what", name_of(body), kind_of(body.kind)) {
            let names: Vec<&str> = bumps.move_materials.iter().map(String::as_str).collect();
            let tip = Tip::new("Made of", "How it slides, bounces and sounds when it meets something");
            property(ui, "bumps-material", tip, "", off, |w| {
                if let Some(m) = Combo::new("bumps-material-list", tip, listed(&bumps.move_materials, body.material), w).off(off).choose(ui, &names, body.material) {
                    let done = cx.app.body_material(phmo, body, m);
                    answered(cx.app, desk, done);
                }
            });
            let names: Vec<&str> = bumps.bones.iter().map(String::as_str).collect();
            let on = body.node.unwrap_or(names.len());
            let others = body.with.saturating_sub(1);
            let note = if others > 0 { format!("{} go with it", frame::plural(others, "other shape", "other shapes")) } else { String::new() };
            let tip = Tip::new("Follows", "The bone that carries it");
            property(ui, "bumps-follows", tip, &note, off, |w| {
                if let Some(bone) = Combo::new("bumps-follows-list", tip, names.get(on).copied().unwrap_or("None"), w).off(off).choose(ui, &names, on) {
                    let done = cx.app.body_follows(phmo, body, bone);
                    answered(cx.app, desk, done);
                }
            });
        }
        let off = off.or(body.packed.then_some(PACKED));
        if self.band(ui, 1, "bumps-size", "Size and place", "") {
            if let Some(edit) = self.numbers(ui, n, body, off) {
                self.reshape(cx.app, desk, bumps, n, edit);
            }
            if body.packed {
                words_in(ui, PACKED);
            } else {
                words_in(ui, &format!("It weighs {}. That, and how it tips, stay as they were made.", units(body.mass)));
            }
        }
    }

    /// Its size and place, each answered when it is let go of.
    fn numbers(&mut self, ui: &Ui, n: usize, body: &Body, off: Option<&str>) -> Option<ShapeEdit> {
        let mut asked = None;
        let across = match &body.size {
            Size::Ball { radius, .. } | Size::Pill { radius, .. } => Some(*radius * 2.0),
            _ => None,
        };
        if let Some(across) = across {
            let tip = Tip::new("Across", "From one side of it to the other, in units");
            property(ui, "bumps-across", tip, "", off, |w| {
                let now = self.draft.number(ui, "bumps-across-field", tip, across, w, |f| f.step(0.005, 3).ends([0.002, 100.0]).off(off));
                asked = now.map(|v| ShapeEdit::Radius(v / 2.0));
            });
        }
        let mut vector = |id: &str, field: usize, tip: Tip<'_>, now: Vec3| {
            let mut out = None;
            property(ui, id, tip, "", off, |w| out = self.vector(ui, id, (Picked::Body(n), field), tip, now, w, off));
            out
        };
        match &body.size {
            Size::Box { half, .. } => {
                let tip = Tip::new("Size", "How long it is on each side, in units");
                let to = vector("bumps-sides", 0, tip, half.map(|v| v * 2.0));
                asked = asked.or(to.map(|v| ShapeEdit::HalfExtents(v.map(|v| (v / 2.0).max(0.001)))));
            }
            Size::Pill { ends, .. } => {
                let to = vector("bumps-from", 0, Tip::new("From", "The middle of its one end, from its bone"), ends[0]);
                asked = asked.or(to.map(ShapeEdit::Bottom));
                let to = vector("bumps-to", 1, Tip::new("To", "The middle of its other end, from its bone"), ends[1]);
                asked = asked.or(to.map(ShapeEdit::Top));
            }
            Size::Ball { .. } | Size::Shape { .. } => {}
        }
        let at = middle(&body.size);
        let to = vector("bumps-at", 2, Tip::new("Place", "Where its middle is, from its bone, in units"), at);
        asked = asked.or(to.map(|v| ShapeEdit::Shift(math::sub(v, at))));
        // A shape of points is made bigger as a whole.
        if matches!(body.size, Size::Shape { .. }) {
            let tip = Tip::new("Bigger", "All of it this many times its size, about its middle");
            property(ui, "bumps-grow", tip, "", off, |w| {
                let now = self.draft.number(ui, "bumps-grow-field", tip, 1.0, w, |f| f.step(0.005, 3).ends([0.01, 100.0]).off(off));
                asked = asked.take().or(now.map(ShapeEdit::Grow));
            });
        }
        asked
    }

    #[allow(clippy::too_many_arguments)]
    fn vector(&mut self, ui: &Ui, id: &str, of: (Picked, usize), tip: Tip<'_>, now: Vec3, w: f32, off: Option<&str>) -> Option<Vec3> {
        let mine = self.placing.filter(|p| (p.0, p.1) == of).map(|p| p.2);
        let mut value = mine.unwrap_or(now);
        let field = format!("{id}-field");
        let vector = Vector { id: &field, tip, width: w, speed: 0.002, decimals: 3, unit: "", steers: false, change: Change::None, off };
        if vector.show(ui, &mut value).changed || mine.is_some() {
            self.placing = Some((of.0, of.1, value));
        }
        if mine.is_none() || ui.is_any_item_active() {
            return None;
        }
        self.placing.take().map(|p| p.2).filter(|v| *v != now)
    }

    fn skin(&mut self, cx: &mut Cx<'_, '_>, bumps: &Bumps, skin: &Skin) {
        let ui = cx.ui;
        let off = bumps.off.as_deref();
        if !self.band(ui, 0, "bumps-skin", &skin.part, &skin.version) {
            return;
        }
        let names: Vec<&str> = bumps.skin_materials.iter().map(String::as_str).collect();
        let shown = made_of(bumps, skin);
        let on = skin.material.filter(|_| !skin.mixed).unwrap_or(names.len());
        let tip = Tip::new("Made of", "What a shot on it sounds like, and the marks it leaves");
        property(ui, "bumps-skin-material", tip, "", off, |w| {
            if let Some(m) = Combo::new("bumps-skin-material-list", tip, &shown, w).off(off).choose(ui, &names, on) {
                self.wants(Asked::Material(skin.target, m));
            }
        });
        words_in(ui, &format!("{} on the bone {}. Make from the shape makes them again.", frame::plural(skin.faces, "face", "faces"), skin.follows));
        if let Some(why) = &skin.refused {
            words_in(ui, &format!("It can't be saved like this: {why}"));
        }
    }

    pub(super) fn cells(&self, cells: &mut Vec<Cell>) {
        let Some(bumps) = self.bumps() else { return };
        let faces: usize = bumps.skins.iter().map(|s| s.faces).sum();
        cells.push(Cell { id: "bumps-moves", words: frame::plural(bumps.moves.len(), "shape", "shapes"), does: "How many shapes it moves by", acts: false });
        cells.push(Cell { id: "bumps-faces", words: format!("{} faces for shots", thousands(faces)), does: "How many faces shots are tried against", acts: false });
    }

    pub(super) fn hint(&self) -> String {
        match (&self.drag, self.picked) {
            (Some(_), _) => "Let go where it should be. Escape takes it back.",
            (_, Some(Picked::Body(_))) => "Drag an arrow to move it along its bone's axes. Its size is at the right.",
            _ => "Click a line in the picture to pick it. Teal is how it moves, orange is what shots hit.",
        }
        .to_owned()
    }
}

/// Says why an edit was not taken, until another is.
fn answered(app: &mut App, desk: &mut Desk, done: Result<(), String>) {
    match done {
        Ok(()) => desk.refused = None,
        Err(why) => desk.said(app, &why),
    }
}

fn made_of(bumps: &Bumps, skin: &Skin) -> String {
    match skin.material {
        _ if skin.mixed => "Several".to_owned(),
        Some(m) => listed(&bumps.skin_materials, m).to_owned(),
        None => "Nothing".to_owned(),
    }
}

/// What the foot of the picture says of `what`.
fn said_of(bumps: &Bumps, what: Picked) -> Option<(String, String)> {
    match what {
        Picked::Body(n) => bumps.moves.get(n).map(|b| (name_of(b).to_owned(), format!("{}, {}", kind_of(b.kind).to_lowercase(), size_of(&b.size)))),
        Picked::Skin(n) => bumps.skins.get(n).map(|s| (s.part.clone(), format!("skin on {}, {}", s.follows, frame::plural(s.faces, "face", "faces")))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_says_how_big_it_is_across() {
        assert_eq!(size_of(&Size::Ball { radius: 0.25, at: [0.0; 3] }), "0.5 across");
        assert_eq!(size_of(&Size::Pill { radius: 0.1, ends: [[0.0; 3], [0.0, 0.0, 1.0]] }), "0.2 across, 1.2 long");
        assert_eq!(size_of(&Size::Box { half: [0.5, 1.0, 0.125], at: [0.0; 3] }), "1 by 2 by 0.25");
        assert_eq!(size_of(&Size::Shape { points: 8, half: [0.5; 3], at: [0.0; 3] }), "8 points, 1 by 1 by 1");
        assert_eq!([units(10.0), units(-0.0), units(0.0004)], ["10", "0", "0"]);
    }

    #[test]
    fn a_pill_stands_halfway_between_its_ends() {
        let pill = Size::Pill { radius: 0.1, ends: [[0.0, 0.0, 1.0], [2.0, 0.0, 0.0]] };
        assert_eq!(middle(&pill), [1.0, 0.0, 0.5]);
        assert_eq!(along(1, 0.5), [0.0, 0.5, 0.0]);
    }

    #[test]
    fn a_shape_is_drawn_on_its_bone() {
        let mut up = Matrix::IDENTITY;
        up.position = [0.0, 0.0, 2.0];
        let nodes = [Matrix::IDENTITY, up];
        assert_eq!(placed(&nodes, Some(1), [1.0, 0.0, 0.0]), [1.0, 0.0, 2.0]);
        assert_eq!(placed(&nodes, None, [1.0, 0.0, 0.0]), [1.0, 0.0, 0.0]);
    }
}

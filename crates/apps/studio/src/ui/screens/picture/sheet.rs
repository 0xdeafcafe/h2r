//! The picture itself: it is zoomed and moved, and the tool in hand works
//! on it. What is drawn and what is under way is here; every change is one
//! of the document's.

use std::mem;
use std::sync::Arc;

use bitmap_edit::{
    Bucket, Combine, CopyFrom, Document, Error, Gradient, GradientKind, Ink, LayerId, Mask, MaskStart, MeshHit, MeshMap, NodeId, Place, Rect, Sample,
    Select, Stop, Target, Text, Warp,
};
use dear_imgui_rs::{Key, Ui};

use super::hand::{Hand, Hold, On, Seen, Source};
use super::inter::Inter;
use super::laid::Laid;
use super::layers::stays;
use super::see::{Over, See, Shown};
use crate::app::App;
use crate::app::bitmap_preview::Skin;
use crate::app::texture_editor::Clip;
use crate::theme;
use crate::ui::kit::bar;
use crate::ui::kit::easel::{Easel, EaselHit, Lies, Mark, View};
use crate::ui::kit::layout::{Area, Len, Pad, Stick};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{fill_value as fill, line, still, text};
use crate::ui::screens::parts::Run;
use crate::ui::shell::Cx;

/// A press let go within this many points of where it went down is no drag.
pub(super) const STILL: f32 = 3.0;
/// With more edges than this only the box round what is selected is drawn.
const EDGES: usize = 20_000;
/// How near a line of text a press takes hold of it, in pixels.
const NEAR: u32 = 3;
/// A colour beside the pointer while one is picked.
const DROP: [f32; 2] = [44.0, 28.0];
const GRID: f32 = 32.0;

/// What a stroke that begins on the picture stays inside.
pub(super) enum Within {
    Anywhere,
    /// A piece of what wears it, which is still being read.
    Reading,
    /// The pieces of it that lie where the stroke begins. One that begins
    /// beside all of them goes anywhere.
    Piece(Arc<Skin>),
}

/// How the picture is looked at, and what holds a tool back.
pub(super) struct How<'a> {
    pub see: See,
    /// What a glow is seen over.
    pub over: Option<&'a Over>,
    /// Which of its copies: 0 is the picture.
    pub copy: u32,
    pub around: bool,
    pub grid: bool,
    /// The picked layer's mask is painted.
    pub mask: bool,
    /// The lowest layer is the disc's.
    pub disc: bool,
    /// The part of the picture that is picked among its frames, by its near
    /// corner and its far one.
    pub cut: Option<Cut>,
    /// How it lies on what wears it.
    pub lies: &'a [Mark<'a>],
    /// A press picks one of those faces: the tool in hand rests.
    pub picks: bool,
    pub within: Within,
    /// Why nothing can be painted.
    pub off: Option<&'a str>,
}

/// What the button that is down does.
#[derive(Clone, Debug, Default, PartialEq)]
enum Drag {
    #[default]
    None,
    /// A stroke is under way in the document.
    Stroke,
    /// A line or a blend, made when it is let go.
    Line { from: [f32; 2] },
    Blend { from: [f32; 2] },
    Box { from: [f32; 2], how: Combine },
    Loop { points: Vec<[f32; 2]>, how: Combine },
    Pick,
    Move { from: [f32; 2], by: [f32; 2] },
    /// The part that is picked: by a corner, which is one of its two across
    /// and one of its two down, or all of it.
    Cut { corner: Option<[usize; 2]>, from: [f32; 2], was: Cut, at: Cut },
    /// Words that are moved, or that are not there yet.
    Words { id: Option<NodeId>, from: [f32; 2], was: [f32; 2], at: [f32; 2] },
}

/// The near corner of a box and the far one, in pixels.
type Cut = [[f32; 2]; 2];

fn corners([a, b]: Cut) -> [[f32; 2]; 4] {
    [a, [b[0], a[1]], b, [a[0], b[1]]]
}

#[derive(Default)]
pub(super) struct Sheet {
    pub view: View,
    /// Where the picked part was dragged to, for the page to take.
    pub cut: Option<Cut>,
    shown: Shown,
    /// How large what is shown is.
    size: [u32; 2],
    lies: Lies,
    drag: Drag,
    /// What was put on whole and is not put down yet, with the tool that was
    /// in hand.
    laid: Option<(Laid, Hold)>,
    /// Where the last stroke ended.
    last: Option<[f32; 2]>,
    /// The selection its edges were found for.
    selected: Option<Mask>,
    edges: Vec<[[f32; 2]; 2]>,
    /// The pixel the pointer is on, and the part of it.
    over: Option<[u32; 2]>,
    near: Option<[f32; 2]>,
}

/// The picture in front.
pub(super) fn doc(app: &App) -> Option<&Document> {
    app.pixels.doc.as_ref().map(|d| d.picture())
}

/// Picks layer `id`.
pub(super) fn pick_layer(app: &mut App, id: NodeId) {
    if let Some(n) = doc(app).and_then(|d| d.nodes().iter().position(|n| n.id == id)) {
        app.pixels.active = n;
    }
}

/// The layer that is picked.
pub(super) fn picked(app: &App) -> Option<NodeId> {
    Some(doc(app)?.nodes().get(app.pixels.active)?.id)
}

/// `f` on layer `id`, whose alpha it leaves when that is a channel of its
/// own.
fn keeping<T>(d: &mut Document, id: NodeId, f: impl FnOnce(&mut Document) -> Result<T, Error>) -> Result<T, Error> {
    use bitmap_edit::Change::LockAlpha;
    let lowest = d.is_apart() && d.nodes().first().is_some_and(|n| n.id == id && !n.lock_alpha);
    if !lowest {
        return f(d);
    }
    d.as_one(|d| {
        d.set(id, LockAlpha(true))?;
        let done = f(d)?;
        d.set(id, LockAlpha(false))?;
        Ok(done)
    })
}

/// The layer the tool in hand paints, made first when there is none.
fn aim(app: &mut App, hold: Hold, how: &How<'_>) -> Result<(NodeId, Target), String> {
    let d = doc(app).ok_or("No picture is open")?;
    let fourth = how.see == See::Fourth;
    let seen = Seen { layers: d.nodes(), active: app.pixels.active, disc: how.disc, apart: d.is_apart(), fourth, mask: how.mask };
    match On::of(hold, &seen) {
        On::Pixels(id) => {
            if d.node(id).is_some_and(|n| !n.visible) {
                return Err("This layer is hidden. Show it to paint on it".to_owned());
            }
            pick_layer(app, id);
            Ok((id, Target::Pixels))
        }
        On::Mask(id) => {
            if d.node(id).is_some_and(|n| n.mask.is_none()) {
                app.picture_edit(None, |d| d.add_mask(id, MaskStart::RevealAll))?;
            }
            Ok((id, Target::Mask))
        }
        On::New { .. } if hold == Hold::Eraser => Err("There is no paint of yours to rub out here. Pick the layer it is on".to_owned()),
        On::New { fourth } => {
            let name = if fourth { app.pixels.alpha().label() } else { "Paint" };
            let over = picked(app).map_or(Place::Top, Place::Above);
            let id = app.picture_edit(None, |d| {
                let id = d.as_one(|d| {
                    let id = d.add_layer(name, over)?;
                    if fourth {
                        d.set(id, bitmap_edit::Change::Fourth(true))?;
                    }
                    if hold.copies() {
                        d.set(id, bitmap_edit::Change::Relief(false))?;
                    }
                    Ok(id)
                })?;
                d.joins_next();
                Ok(id)
            })?;
            pick_layer(app, id);
            Ok((id, Target::Pixels))
        }
    }
}

/// Starts a stroke of the tool in hand on what wears the picture, whose
/// skin is `map`. A brush there is round, whatever its picture. `from` is
/// the place on it that the copy brush begins to read, and `within` what the
/// stroke stays inside.
pub(super) fn begin_on(app: &mut App, hand: &Hand, how: &How<'_>, map: &MeshMap, from: Option<MeshHit>, within: Option<Mask>) -> Result<(), String> {
    let (id, target) = aim(app, hand.hold, how)?;
    let mut paint = hand.paint(doc(app).ok_or("No picture is open")?, id, target, None);
    let brush = &mut paint.brush;
    brush.size = hand.size / map.pixels_per_unit().max(1e-6);
    (brush.tip, brush.roundness) = (None, 1.0);
    if let Some(at) = from {
        paint.ink = Ink::CloneOn { from: CopyFrom::Picture, at };
    }
    app.picture_begin_in(&paint, within)?;
    if !matches!(hand.hold, Hold::Eraser | Hold::Copy | Hold::Smooth) {
        app.textures.remember(hand.colour());
    }
    Ok(())
}

/// `to`, brought level with `from`, upright over it or half way between.
pub(super) fn level(from: [f32; 2], to: [f32; 2]) -> [f32; 2] {
    let by = [0, 1].map(|i| to[i] - from[i]);
    let long = by[0].hypot(by[1]);
    let step = std::f32::consts::FRAC_PI_4;
    let (sin, cos) = ((by[1].atan2(by[0]) / step).round() * step).sin_cos();
    [from[0] + long * cos, from[1] + long * sin]
}

/// The box between two points, in whole pixels, as far as it is on a
/// picture `w` by `h`.
fn between(a: [f32; 2], b: [f32; 2], [w, h]: [u32; 2]) -> Rect {
    let ends = |i: usize, most: u32| {
        let most = most as f32;
        (a[i].min(b[i]).floor().clamp(0.0, most) as u32, a[i].max(b[i]).ceil().clamp(0.0, most) as u32)
    };
    let ((x, right), (y, bottom)) = (ends(0, w), ends(1, h));
    Rect::new(x, y, right - x, bottom - y)
}

fn sides(r: Rect) -> Vec<[[f32; 2]; 2]> {
    let [a, b, c, d] = [[r.x, r.y], [r.right(), r.y], [r.right(), r.bottom()], [r.x, r.bottom()]].map(|p| p.map(|v| v as f32));
    vec![[a, b], [b, c], [d, c], [a, d]]
}

/// The edges between what `m` selects and what it does not, as long as they
/// go straight on.
fn edges(m: &Mask) -> Vec<[[f32; 2]; 2]> {
    let all = m.covered();
    let (r, cover) = m.read_rect(all);
    let inside = |x: i64, y: i64| x >= 0 && y >= 0 && x < i64::from(r.w) && y < i64::from(r.h) && cover[(y * i64::from(r.w) + x) as usize] >= 128;
    let (w, h) = (i64::from(r.w), i64::from(r.h));
    let mut out = Vec::new();
    // Along x, then along y: `u` goes on, `v` is the edge.
    for down in [false, true] {
        let (long, across) = if down { (h, w) } else { (w, h) };
        for v in 0..=across {
            let mut from = None;
            for u in 0..=long {
                let edge = u < long && if down { inside(v - 1, u) != inside(v, u) } else { inside(u, v - 1) != inside(u, v) };
                match (from, edge) {
                    (None, true) => from = Some(u),
                    (Some(start), false) => {
                        let at = |u: i64| {
                            let (x, y) = if down { (v, u) } else { (u, v) };
                            [(x + i64::from(r.x)) as f32, (y + i64::from(r.y)) as f32]
                        };
                        out.push([at(start), at(u)]);
                        from = None;
                    }
                    _ => {}
                }
            }
            if out.len() > EDGES {
                return sides(all);
            }
        }
    }
    out
}

/// Where layer `id` has anything on it, to the pixel.
pub(super) fn covered(d: &Document, id: NodeId) -> Rect {
    let Some(c) = d.node(id).and_then(|n| n.canvas()) else { return Rect::default() };
    let mut out = Rect::default();
    for (tx, ty) in c.tiles_in(c.bounds()) {
        let (part, rgba) = c.read_rect(c.tile_rect(tx, ty));
        for (y, row) in (part.y..).zip(rgba.chunks_exact(part.w as usize * 4)) {
            let first = row.chunks_exact(4).position(|p| p[3] > 0);
            let last = row.chunks_exact(4).rposition(|p| p[3] > 0);
            if let (Some(a), Some(b)) = (first, last) {
                out = out.union(Rect::new(part.x + a as u32, y, (b - a) as u32 + 1, 1));
            }
        }
    }
    out
}

impl Sheet {
    /// A stroke is under way, or something is dragged.
    pub(super) fn busy(&self) -> bool {
        self.drag != Drag::None || self.laid.as_ref().is_some_and(|(l, _)| l.is_held())
    }

    /// The place on the picture the pointer is on.
    pub(super) fn pointer(&self) -> Option<[f32; 2]> {
        self.near
    }

    /// Something is on the picture that is not put down yet.
    pub(super) fn laying(&self) -> bool {
        self.laid.is_some()
    }

    /// Puts `clip` on, with its corners to drag.
    pub(super) fn lay(&mut self, app: &mut App, hand: &Hand, name: &str, clip: &Clip, corners: Option<[[f32; 2]; 4]>, run: &mut Run) -> Result<(), String> {
        self.put_down(run);
        self.laid = Some((Laid::new(app, name, clip, corners, run)?, hand.hold));
        Ok(())
    }

    /// Leaves what was put on as it is.
    fn put_down(&mut self, run: &mut Run) {
        if self.laid.take().is_some() {
            run.dragged(true);
        }
    }

    /// The keys of what is put on: whether they were its.
    pub(super) fn laid_keys(&mut self, ui: &Ui, app: &mut App, run: &mut Run) -> bool {
        let on = |keys: &[Key]| keys.iter().any(|k| ui.is_key_pressed_with_repeat(*k, false));
        if self.laid.is_none() {
            return false;
        }
        if on(&[Key::Enter, Key::KeypadEnter]) {
            self.put_down(run);
            return true;
        }
        if !on(&[Key::Escape, Key::Delete, Key::Backspace]) {
            return false;
        }
        if let Some((laid, _)) = self.laid.take()
            && let Err(why) = laid.off(app, run)
        {
            app.info(why);
        }
        true
    }

    /// What is put on follows the tool's options, and is down when another
    /// tool is in hand or its layer has gone.
    fn follow_laid(&mut self, app: &mut App, hand: &Hand, run: &mut Run) {
        let Some((laid, with)) = &mut self.laid else { return };
        if *with != hand.hold || !laid.there(app) {
            self.put_down(run);
        } else if let Err(why) = laid.follow(app, hand, run) {
            app.info(why);
        }
    }

    /// It is out of sight: what was under way on it ends.
    pub(super) fn leave(&mut self, app: &mut App) {
        if mem::take(&mut self.drag) == Drag::Stroke {
            let _ = app.picture_end();
        }
        (self.over, self.near) = (None, None);
    }

    /// Another picture is in front.
    pub(super) fn other(&mut self, app: &mut App) {
        self.leave(app);
        (self.last, self.laid) = (None, None);
        self.view = View::default();
    }

    /// Draws it over the page, and works on it with the tool in hand.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2], hand: &mut Hand, how: &How<'_>, run: &mut Run) -> EaselHit {
        let ui = cx.ui;
        self.follow_laid(cx.app, hand, run);
        let picture = self.shown.picture(cx.gpu, cx.app, how.see, how.over, how.copy);
        if let Some((_, size)) = picture {
            self.size = size;
        }
        let size = self.size;
        self.find_edges(cx.app);
        let pointer = self.lies.pixel(ui.io().mouse_pos());
        let rough = match &self.drag {
            Drag::Box { from, .. } => sides(between(*from, pointer, size)),
            Drag::Loop { points, .. } => {
                let next = points.iter().skip(1).copied().chain([pointer]);
                points.iter().copied().zip(next).map(|(a, b)| [a, b]).collect()
            }
            _ => Vec::new(),
        };
        let cut = if let Drag::Cut { at, .. } = &self.drag { Some(*at) } else { how.cut };
        let cut_sides = cut.map(|c| {
            let c = corners(c);
            [0, 1, 2, 3].map(|n| [c[n], c[(n + 1) % 4]])
        });
        let (drag, edges, tag) = (&self.drag, if how.copy == 0 { &self.edges[..] } else { &[] }, (cx.app.pixels.tag.as_deref(), cx.app.pixels.at));
        let straight = ui.io().key_shift();
        let laid = self.laid.as_ref().map(|(l, _)| l);
        // The stripe tool works on both sides at once: the page has it.
        let rests = (how.picks || hand.hold == Hold::Stripe) && *drag == Drag::None && laid.is_none();
        let sides = laid.map(Laid::sides).unwrap_or_default();
        let marks = |hit: &EaselHit| {
            let mut marks = Vec::new();
            if how.copy == 0 {
                marks.extend_from_slice(how.lies);
            }
            if !edges.is_empty() {
                marks.push(Mark::Dashes(edges));
            }
            if !rough.is_empty() {
                marks.push(Mark::Dashes(&rough));
            }
            if let (Some(cut), Some(sides)) = (cut, &cut_sides) {
                marks.push(Mark::Dashes(sides));
                if hand.hold == Hold::Move {
                    marks.extend(corners(cut).map(|at| Mark::Corner { at, held: false }));
                }
            }
            if let Some(laid) = laid {
                marks.push(Mark::Dashes(&sides));
                marks.extend(laid.corners.iter().enumerate().map(|(n, at)| Mark::Corner { at: *at, held: laid.held_corner() == Some(n) }));
            } else if !rests && !hit.moving && how.off.is_none() && (hit.touch.hovered || hit.touch.held) {
                drag_marks(drag, hand, straight, hit, &mut marks);
                tool_marks(hand, tag, hit, &mut marks);
            }
            marks
        };
        let easel = Easel {
            id: "picture-sheet",
            tip: Tip::new("The picture", "The tool in hand works on it"),
            picture: picture.map(|(id, _)| id),
            size,
            around: how.around,
            grid: how.grid.then_some(GRID),
        };
        let hit = easel.show(ui, room, &mut self.view, marks);
        self.lies = hit.lies;
        let on = |i: usize| hit.at[i] >= 0.0 && hit.at[i] < size[i] as f32;
        self.near = (hit.touch.hovered && on(0) && on(1)).then_some(hit.at);
        self.over = self.near.map(|at| at.map(|v| v as u32));
        let went = if rests {
            Ok(())
        } else if hit.touch.pressed && !hit.moving {
            match how.off {
                Some(why) => Err(why.to_owned()),
                None => self.press(ui, cx.app, hand, how, run, hit.at),
            }
        } else if hit.touch.held {
            self.go(ui, cx.app, hand, how, run, hit.at)
        } else {
            self.let_go(ui, cx.app, hand, how, run, hit.at)
        };
        if let Err(why) = went {
            if mem::take(&mut self.drag) == Drag::Stroke {
                cx.app.picture_cancel();
            }
            cx.app.info(why);
        }
        if self.busy() && ui.is_key_pressed(Key::Escape) {
            self.drop_it(cx.app);
        }
        if hand.hold == Hold::Pick || self.drag == Drag::Pick {
            self.picking(ui, cx.app, how.see);
        }
        hit
    }

    fn find_edges(&mut self, app: &App) {
        let now = doc(app).and_then(Document::selection);
        let same = match (now, &self.selected) {
            (None, None) => true,
            (Some(a), Some(b)) => a.bounds() == b.bounds() && a.changed_rect(b).is_empty(),
            _ => false,
        };
        if !same {
            self.selected = now.cloned();
            self.edges = now.map(edges).unwrap_or_default();
        }
    }

    /// The colour under the pointer, large beside it.
    fn picking(&self, ui: &Ui, app: &App, see: See) {
        let Some(c) = self.over.and_then(|at| colour_at(app, see, at)) else { return };
        let [x, y] = ui.io().mouse_pos();
        let a = [x + 16.0, y + 16.0];
        let b = [a[0] + DROP[0], a[1] + DROP[1]];
        let dl = theme::paint();
        fill(&dl, a, b, ink(c));
        line(&dl, a, b, t::FIELD_LINE);
    }

    // ------------------------------------------------------------ the button

    fn press(&mut self, ui: &Ui, app: &mut App, hand: &mut Hand, how: &How<'_>, run: &mut Run, at: [f32; 2]) -> Result<(), String> {
        let (shift, alt) = (ui.io().key_shift(), ui.io().key_alt());
        let mode = match (shift, alt) {
            (true, _) => Combine::Add,
            (_, true) => Combine::Subtract,
            _ => Combine::Replace,
        };
        self.drag = Drag::None;
        if let Some((laid, _)) = &mut self.laid {
            let lies = self.lies;
            if !laid.press(at, |corner, p| lies.on_corner(corner, p)) {
                self.put_down(run);
            }
            return Ok(());
        }
        match hand.hold {
            Hold::Decal => self.laid = Some((Laid::mark(app, hand, at, run)?, hand.hold)),
            Hold::Copy if alt => {
                let tag = app.pixels.tag.clone().unwrap_or_default();
                hand.from = Some(Source { tag, image: app.pixels.at, at, off: None });
            }
            hold if hold == Hold::Pick || (alt && (hold.strokes() || hold == Hold::Fill)) => {
                self.drag = Drag::Pick;
                self.take(app, hand, how, at);
            }
            Hold::Line => self.drag = Drag::Line { from: at },
            hold if hold.strokes() && shift => self.drag = Drag::Line { from: at },
            hold if hold.strokes() => {
                self.begin(app, hand, how, at)?;
                self.drag = Drag::Stroke;
            }
            Hold::Fill if shift => self.drag = Drag::Blend { from: at },
            Hold::Fill => self.fill(app, hand, how, at)?,
            Hold::Box => self.drag = Drag::Box { from: at, how: mode },
            Hold::Loop => self.drag = Drag::Loop { points: vec![at], how: mode },
            Hold::Move => {
                let held = how.cut.and_then(|cut| Some((cut, self.hold_cut(cut, at)?)));
                self.drag = match held {
                    Some((was, corner)) => Drag::Cut { corner, from: at, was, at: was },
                    None => Drag::Move { from: at, by: [0.0; 2] },
                };
            }
            Hold::Text => self.words(app, hand, run, at)?,
            _ => {}
        }
        Ok(())
    }

    fn go(&mut self, ui: &Ui, app: &mut App, hand: &mut Hand, how: &How<'_>, run: &mut Run, at: [f32; 2]) -> Result<(), String> {
        let shift = ui.io().key_shift();
        if let Some((laid, _)) = &mut self.laid {
            laid.go(app, at, shift, run);
            return Ok(());
        }
        match &mut self.drag {
            Drag::Stroke => {
                self.last = Some(at);
                app.picture_go(|d| d.stroke_to(Sample::from(at)))?;
            }
            Drag::Pick => self.take(app, hand, how, at),
            Drag::Loop { points, .. } => {
                if points.last().is_none_or(|p| (p[0] - at[0]).hypot(p[1] - at[1]) >= 0.5) {
                    points.push(at);
                }
            }
            Drag::Move { from, by } => {
                let mut to = [0, 1].map(|i| (at[i] - from[i]).round());
                if shift {
                    to[usize::from(to[0].abs() > to[1].abs())] = 0.0;
                }
                if mem::replace(by, to) != to {
                    shift_layer(app, how, run.dragged(false), to)?;
                }
            }
            Drag::Cut { corner, from, was, at: now } => {
                let by = [0, 1].map(|i| (at[i] - from[i]).round());
                *now = *was;
                for (n, p) in now.iter_mut().enumerate() {
                    for i in 0..2 {
                        if corner.is_none_or(|c| c[i] == n) {
                            p[i] += by[i];
                        }
                    }
                }
            }
            Drag::Words { id, from, was, at: now } => {
                let to = [0, 1].map(|i| (was[i] + at[i] - from[i]).round());
                if mem::replace(now, to) != to {
                    let id = *id;
                    put_words(app, &moved(app, hand, id, to), id, run.dragged(false))?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn let_go(&mut self, ui: &Ui, app: &mut App, hand: &mut Hand, how: &How<'_>, run: &mut Run, at: [f32; 2]) -> Result<(), String> {
        let shift = ui.io().key_shift();
        if let Some((laid, _)) = &mut self.laid {
            laid.let_go();
        }
        let still = |from: [f32; 2]| (at[0] - from[0]).hypot(at[1] - from[1]) * self.lies.zoom < STILL;
        match mem::take(&mut self.drag) {
            Drag::None | Drag::Pick => {}
            Drag::Stroke => {
                app.picture_end()?;
            }
            Drag::Line { from } => {
                // A press alone goes on from where the last stroke ended.
                let from = if still(from) && hand.hold != Hold::Line { self.last.unwrap_or(from) } else { from };
                let to = if shift && hand.hold == Hold::Line { level(from, at) } else { at };
                self.begin(app, hand, how, from)?;
                app.picture_go(|d| d.stroke_to(Sample::from(to)))?;
                app.picture_end()?;
                self.last = Some(to);
            }
            Drag::Blend { from } => {
                let (id, target) = aim(app, hand.hold, how)?;
                if target == Target::Mask {
                    return Err("A mask is painted with the brush".to_owned());
                }
                let [a, b] = hand.colours.map(|[r, g, b]| [r, g, b, 255]);
                let stops = vec![Stop { at: 0.0, colour: a }, Stop { at: 1.0, colour: b }];
                let blend = Gradient { kind: GradientKind::Linear, from, to: at, stops, reverse: false, dither: false, blend: hand.mix, opacity: hand.flow };
                app.picture_edit(None, |d| keeping(d, id, |d| d.gradient(id, &blend)))?;
                app.picture_join();
            }
            Drag::Box { from, how } => {
                let rect = between(from, at, self.size);
                let select = (!still(from) && !rect.is_empty()).then_some(Select::Rectangle { rect });
                choose(app, select, how)?;
            }
            Drag::Loop { mut points, how } => {
                points.push(at);
                let select = (points.len() > 3).then_some(Select::Lasso { points, smooth: true });
                choose(app, select, how)?;
            }
            Drag::Cut { was, at, .. } => self.cut = (was != at).then_some(at),
            Drag::Move { .. } | Drag::Words { .. } => {
                run.dragged(true);
            }
        }
        Ok(())
    }

    /// What a press at `at` takes of the picked part: a corner, all of it, or
    /// nothing.
    fn hold_cut(&self, cut: Cut, at: [f32; 2]) -> Option<Option<[usize; 2]>> {
        const ENDS: [[usize; 2]; 4] = [[0, 0], [1, 0], [1, 1], [0, 1]];
        if let Some(n) = corners(cut).iter().position(|c| self.lies.on_corner(*c, at)) {
            return Some(Some(ENDS[n]));
        }
        let [a, b] = cut;
        (0..2).all(|i| at[i] >= a[i] && at[i] < b[i]).then_some(None)
    }

    /// Leaves what is dragged as it was.
    fn drop_it(&mut self, app: &mut App) {
        match mem::take(&mut self.drag) {
            Drag::Stroke => app.picture_cancel(),
            Drag::Move { by, .. } if by != [0.0; 2] => {
                let _ = app.pixels_undo(false);
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------- the tools

    /// Starts a stroke of the tool in hand at `at`.
    fn begin(&mut self, app: &mut App, hand: &mut Hand, how: &How<'_>, at: [f32; 2]) -> Result<(), String> {
        let within = match &how.within {
            Within::Anywhere => None,
            Within::Reading => return Err("What wears the picture is still being read. Its pieces are there in a moment".to_owned()),
            Within::Piece(skin) => skin.cover_at(at, hand.across.mirror)?,
        };
        let from = if hand.hold == Hold::Copy {
            let here = (app.pixels.tag.as_deref(), app.pixels.at);
            let from = hand.from.as_mut().filter(|s| (Some(s.tag.as_str()), s.image) == here);
            let from = from.ok_or("Option and a press says where to copy from")?;
            from.off.get_or_insert([from.at[0] - at[0], from.at[1] - at[1]]);
            Some(from.from(at))
        } else {
            None
        };
        let (id, target) = aim(app, hand.hold, how)?;
        let paint = hand.paint(doc(app).ok_or("No picture is open")?, id, target, from);
        app.picture_begin_in(&paint, within)?;
        if let Err(why) = app.picture_go(|d| d.stroke_to(Sample::from(at))) {
            app.picture_cancel();
            return Err(why);
        }
        self.last = Some(at);
        if !matches!(hand.hold, Hold::Eraser | Hold::Copy | Hold::Smooth) {
            app.textures.remember(hand.colour());
        }
        Ok(())
    }

    pub(super) fn fill(&self, app: &mut App, hand: &Hand, how: &How<'_>, at: [f32; 2]) -> Result<(), String> {
        let Some(at) = self.inside(at) else { return Ok(()) };
        let (id, target) = aim(app, hand.hold, how)?;
        if target == Target::Mask {
            return Err("A mask is painted with the brush".to_owned());
        }
        let tolerance = (hand.unlike.clamp(0.0, 1.0) * 255.0).round() as u8;
        let fill = Bucket { at, colour: hand.colour(), tolerance, contiguous: hand.joined, all_layers: true, replace: false, blend: hand.mix, opacity: hand.flow };
        app.picture_edit(None, |d| keeping(d, id, |d| d.bucket(id, &fill)))?;
        app.picture_join();
        app.textures.remember(hand.colour());
        Ok(())
    }

    /// The colour at `at` is the one that paints.
    pub(super) fn take(&self, app: &App, hand: &mut Hand, how: &How<'_>, at: [f32; 2]) {
        if let Some([r, g, b, _]) = self.inside(at).and_then(|at| colour_at(app, how.see, at)) {
            hand.colours[0] = [r, g, b];
        }
    }

    /// The pixel at `at`, when it is on the picture.
    fn inside(&self, at: [f32; 2]) -> Option<[u32; 2]> {
        (0..2).all(|i| at[i] >= 0.0 && at[i] < self.size[i] as f32).then(|| at.map(|v| v as u32))
    }

    /// Takes hold of the words at `at`, or writes there.
    fn words(&mut self, app: &mut App, hand: &mut Hand, run: &mut Run, at: [f32; 2]) -> Result<(), String> {
        let d = doc(app).ok_or("No picture is open")?;
        let there = |id| covered(d, id).expand(NEAR).contains(at[0].max(0.0) as u32, at[1].max(0.0) as u32);
        let held = d.nodes().iter().rev().filter(|n| n.visible).find_map(|n| n.text.as_ref().filter(|_| there(n.id)).map(|t| (n.id, t.at)));
        if let Some((id, was)) = held {
            pick_layer(app, id);
            self.drag = Drag::Words { id: Some(id), from: at, was, at: was };
            return Ok(());
        }
        let to = at.map(f32::round);
        self.drag = Drag::Words { id: None, from: at, was: to, at: to };
        put_words(app, &hand.text(to), None, run.dragged(false))
    }

    // --------------------------------------------------------------- the glass

    /// Where the pointer is, the colour there and how near it is, at the
    /// bottom left of the picture.
    pub(super) fn glass(&self, ui: &Ui, app: &App, stage: Area) {
        let mut words = Vec::new();
        let colour = self.over.and_then(|[px, py]| {
            words.push(format!("{px}, {py}"));
            colour_at(app, See::Colour, [px, py])
        });
        if let Some([r, g, b, a]) = colour {
            let clear = if a == 255 { String::new() } else { format!("  {a}") };
            words.push(format!("{r} {g} {b}{clear}"));
        }
        let near = self.view.zoom() * 100.0;
        words.push(if near < 10.0 { format!("{near:.1}%") } else { format!("{near:.0}%") });
        let gap = 2.0 * space::WORD;
        let mut widths: Vec<_> = words.iter().map(|w| ui.calc_text_size(w)[0].ceil()).collect();
        if colour.is_some() {
            widths[1] += size::ICON + space::ICON;
        }
        let wide = widths.iter().sum::<f32>() + gap * words.len() as f32;
        let widths: Vec<_> = widths.into_iter().map(Len::Is).collect();
        stage.pad(Pad::all(space::EDGE)).stick(Stick::BottomLeft, [wide, size::TOOL]).draw(ui, |chip| {
            still(ui, "##picture-glass", chip.size(), || {
                bar::plate(ui, chip.size());
                let content = Area::here(ui, chip.size()).pad(Pad::sides(space::WORD, 0.0));
                let dl = theme::paint();
                for (n, (words, cell)) in words.iter().zip(content.columns(&widths, gap)).enumerate() {
                    let label = if let (1, Some(c)) = (n, colour) {
                        let marks = cell.columns(&[Len::Is(size::ICON), Len::REST], space::ICON);
                        let (a, b) = marks[0].stick(Stick::Centre, [size::ICON; 2]).corners();
                        fill(&dl, a, b, ink([c[0], c[1], c[2], 255]));
                        line(&dl, a, b, t::FIELD_LINE);
                        marks[1]
                    } else {
                        cell
                    };
                    let ([x, y], _) = label.corners();
                    text(ui, &dl, x, y, label.height(), label.width(), if n == 0 { t::TEXT } else { t::LABEL }, words);
                }
            });
        });
    }
}

/// A colour of a picture as the window draws it.
pub(super) fn ink([r, g, b, a]: [u8; 4]) -> [f32; 4] {
    [r, g, b, a].map(|v| f32::from(v) / 255.0)
}

/// The colour of a pixel, or of what is seen of it.
fn colour_at(app: &App, see: See, [x, y]: [u32; 2]) -> Option<[u8; 4]> {
    let c = app.pixels.canvas()?;
    let [r, g, b, a] = (x < c.width() && y < c.height()).then(|| c.pixel(x, y))?;
    let grey = |v: u8| [v, v, v, 255];
    Some(match see {
        See::Colour | See::Over | See::Squares => [r, g, b, a],
        See::Red => grey(r),
        See::Green => grey(g),
        See::Blue => grey(b),
        See::Fourth => grey(a),
    })
}

/// Selects `what`, or nothing.
fn choose(app: &mut App, what: Option<Select>, how: Combine) -> Result<(), String> {
    match what {
        Some(what) => app.picture_edit(None, |d| d.select(&what, how, 0.0)),
        // A press beside a selection that is added to leaves it.
        None if how != Combine::Replace => Ok(()),
        None => app.picture_edit(None, Document::deselect),
    }
}

/// The picked layer, or what is selected of it, `by` from where it was. What
/// is selected of the disc's picture is lifted onto a layer of its own.
pub(super) fn shift_layer(app: &mut App, how: &How<'_>, run: Option<u64>, by: [f32; 2]) -> Result<(), String> {
    let disc = how.disc && app.pixels.active == 0;
    // A drag that goes on does the first move again, from the disc's layer.
    let first = doc(app).and_then(|d| d.nodes().first()).map(|n| n.id);
    let id = picked(app).ok_or("No picture is open")?;
    if disc && doc(app).is_some_and(|d| d.selection().is_none()) {
        return Err(format!("{}. Select a part of it to move that", stays(app)));
    }
    let warp = Warp::Free { pivot: [0.0; 2], scale: [1.0; 2], rotate: 0.0, skew: [0.0; 2], by };
    let to = app.picture_edit(run, |d| {
        d.as_one(|d| {
            // The layer that was lifted is gone again when its move was
            // taken back to be made anew.
            let from = if d.node(id).is_some() { id } else { first.ok_or(Error::NoNode(id))? };
            let lifted = if how.disc && Some(from) == first { d.layer_via_copy(from, "Moved")? } else { from };
            match d.node(lifted).and_then(|n| n.text.clone()) {
                Some(mut text) if d.selection().is_none() => {
                    text.at = [0, 1].map(|i| text.at[i] + by[i]);
                    let inter = Inter::new().map_err(Error::Params)?;
                    d.set_text(lifted, &text, &inter)?;
                }
                _ => {
                    d.transform(lifted, &warp)?;
                }
            }
            Ok(lifted)
        })
    })?;
    pick_layer(app, to);
    Ok(())
}

/// What layer `id` says, or what the tool would, at `at`.
fn moved(app: &App, hand: &Hand, id: Option<NodeId>, at: [f32; 2]) -> Text {
    let said = id.and_then(|id| doc(app)?.node(id)?.text.clone());
    Text { at, ..said.unwrap_or_else(|| hand.text(at)) }
}

/// Has layer `id` say `words`, or a new one.
pub(super) fn put_words(app: &mut App, words: &Text, id: Option<NodeId>, run: Option<u64>) -> Result<(), String> {
    let inter = Inter::new()?;
    let id = app.picture_edit(run, |d| match id {
        Some(id) => d.set_text(id, words, &inter).map(|()| id),
        None => Document::add_text(d, words, &inter, Place::Top),
    })?;
    pick_layer(app, id);
    Ok(())
}

fn drag_marks(drag: &Drag, hand: &Hand, straight: bool, hit: &EaselHit, marks: &mut Vec<Mark<'_>>) {
    match drag {
        Drag::Line { from } => {
            let to = if straight && hand.hold == Hold::Line { level(*from, hit.at) } else { hit.at };
            marks.push(Mark::Stroke { from: *from, to, ink: ink(hand.colour()) });
        }
        Drag::Blend { from } => marks.push(Mark::Stroke { from: *from, to: hit.at, ink: ink(hand.colour()) }),
        _ => {}
    }
}

fn tool_marks(hand: &Hand, front: (Option<&str>, LayerId), hit: &EaselHit, marks: &mut Vec<Mark<'_>>) {
    if hand.hold.strokes() {
        let whole = if hand.has_edge() { 1.0 - hand.soft } else { 1.0 };
        marks.push(Mark::Ring { at: hit.at, across: hand.size, whole });
    }
    if hand.hold == Hold::Copy
        && let Some(from) = hand.from.as_ref().filter(|s| (Some(s.tag.as_str()), s.image) == front)
    {
        marks.push(Mark::Cross(from.from(hit.at)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_edges_of_a_selection_go_round_it_once() {
        let mut m = Mask::new(16, 16, 0).unwrap();
        m.write_changed(Rect::new(2, 3, 4, 5), &[255; 20]).unwrap();
        let found = edges(&m);
        assert_eq!(found.len(), 4, "{found:?}");
        let long: f32 = found.iter().map(|[a, b]| (b[0] - a[0]).abs() + (b[1] - a[1]).abs()).sum();
        assert_eq!(long, 18.0);
        m.write_changed(Rect::new(3, 4, 1, 1), &[0]).unwrap();
        assert_eq!(edges(&m).len(), 8, "and round the hole in it");
        assert_eq!(edges(&Mask::new(4, 4, 255).unwrap()).len(), 4, "to the picture's own edge");
    }

    #[test]
    fn what_a_layer_covers_is_to_the_pixel() {
        let mut d = Document::new(300, 40).unwrap();
        let id = d.add_layer("Paint", bitmap_edit::Place::Top).unwrap();
        assert!(covered(&d, id).is_empty());
        for (x, y) in [(3, 5), (290, 20)] {
            d.write_pixels(id, Rect::new(x, y, 1, 1), &[9, 9, 9, 1]).unwrap();
        }
        assert_eq!(covered(&d, id), Rect::new(3, 5, 288, 16));
    }

    #[test]
    fn a_box_is_of_whole_pixels_on_the_picture() {
        assert_eq!(between([5.5, 9.2], [2.1, -4.0], [16, 8]), Rect::new(2, 0, 4, 8));
        assert!(between([-5.0, 1.0], [-1.0, 4.0], [16, 8]).is_empty());
    }

    #[test]
    fn a_line_held_straight_goes_one_of_eight_ways() {
        let to = level([10.0, 10.0], [20.0, 11.0]);
        assert!((to[1] - 10.0).abs() < 1e-3 && to[0] > 20.0);
        let to = level([0.0, 0.0], [9.0, 11.0]);
        assert!((to[0] - to[1]).abs() < 1e-3);
    }
}

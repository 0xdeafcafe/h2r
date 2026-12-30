//! A node graph: nodes with dots down their sides, and the lines that join
//! them, on a sheet that pans and zooms. Materials and animation graphs are
//! drawn with it. A screen describes its nodes and wires ([`Canvas`]), keeps
//! what is looked at and picked ([`View`]) and does what the canvas answers
//! ([`Hit`]); the canvas changes nothing itself. Where a node's dots lie is
//! `shader_edit::canvas`'s, which lays graphs out.

use std::collections::BTreeSet;

use dear_imgui_rs::{FocusedFlags, Key, MouseButton, MouseCursor, TextureId, Ui, sys};
use shader_edit::canvas::{self, Rect};

use super::card::THUMB;
use super::field::TextField;
use super::icon::{self, Icon};
use super::layout::{Area, Pad, Stick};
use super::tips::Tip;
use super::tokens as t;
use super::touch::{Touch, aside, fill, label, line, still, text, tight, touch};
#[cfg(feature = "native")]
use crate::probe::{self, GraphHit};
use crate::theme::{self, Paint, motion};

/// Between two dots of the sheet, and what a node's place snaps to.
const GRID: f32 = 16.0;
const SNAP: f32 = 8.0;
/// A dot, half across, and the square that takes its press.
const DOT: f32 = 5.0;
const DOT_HIT: f32 = 20.0;
const NODE_EDGE: [f32; 4] = t::NODE_EDGE;
#[inline(always)]
fn port_inset() -> f32 {
    1.0 + t::space::edge()
}
const VALUE_GAP: f32 = 2.0 * t::space::FIELD;
const PREVIEW_INSET: f32 = 1.0 + canvas::PICTURE_EDGE;
/// How near a wire the pointer is on it, on the screen.
const NEAR: f32 = 6.0;
/// How far a press goes before it is a drag, on the screen.
const SLOP: f32 = 3.0;
/// The zooms there are: text is set in a size for each.
const ZOOMS: [f32; 12] = [0.25, 0.33, 0.5, 0.67, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0];
/// How much of a pinch is a step of the zoom.
const PINCH: f32 = 0.08;
/// Under this zoom a node shows its shape and no words.
const WORDS: f32 = 0.4;
/// The least zoom a graph opens at when it is to be read.
const READABLE: f32 = 0.8;
/// The room a fitted graph keeps round it, and a group round its nodes.
const EDGE: f32 = 32.0;
const FRAME: f32 = 12.0;
/// A menu has room for a controller glyph beside a full row, and a 4:3 preview.
pub(crate) const SCREEN_WIDTH: f32 = 180.0;
const AREA_WIDTH: f32 = 196.0;
pub(crate) const MIDDLE_WIDTH: f32 = 186.0;
const LEGEND_INSET: f32 = 12.0;
const LEGEND_GAP: f32 = 12.0;

/// The three columns in a focused menu map. Additional cards flow below
/// their column, leaving the space between the columns clear for wires.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum MenuSlot {
    #[default]
    Free,
    Start,
    Opener,
    Source,
    Destination,
    AboveSource,
    AboveDestination,
    Beside,
    BesideSource,
    BelowOpener,
    BelowSource,
    BelowDestination,
}

impl MenuSlot {
    const LEFT: f32 = 36.0;
    const CENTRE: f32 = 368.0;
    const RIGHT: f32 = 660.0;
    const LOWER: f32 = 532.0;
    const MAP: [f32; 2] = [880.0, 688.0];
    pub(crate) const CARD: f32 = canvas::TITLE + canvas::ROW + 2.0;
    pub(crate) const GAP: f32 = SNAP;
    pub(crate) const REST: f32 = 112.0;

    pub(crate) fn at(self, bottom: f32) -> [f32; 2] {
        let lower = Self::LOWER.max(bottom + 2.0 * GRID);
        match self {
            Self::Free => [0.0; 2],
            Self::Start => [Self::LEFT - SNAP, GRID],
            Self::Opener => [Self::LEFT, 128.0],
            Self::Source => [Self::CENTRE, 232.0],
            Self::Destination => [Self::RIGHT, 232.0],
            Self::AboveSource => [Self::CENTRE, 40.0],
            Self::AboveDestination => [Self::RIGHT, 40.0],
            Self::Beside => [Self::RIGHT, 120.0],
            Self::BesideSource => [Self::CENTRE, 120.0],
            Self::BelowOpener => [Self::LEFT, lower],
            Self::BelowSource => [Self::CENTRE, lower],
            Self::BelowDestination => [Self::RIGHT, lower],
        }
    }

    fn width(self, area: bool) -> f32 {
        match self {
            Self::Start => AREA_WIDTH + GRID,
            Self::Opener | Self::BelowOpener => AREA_WIDTH,
            Self::Source | Self::AboveSource | Self::BesideSource | Self::BelowSource => MIDDLE_WIDTH,
            Self::Free if area => AREA_WIDTH,
            _ => SCREEN_WIDTH,
        }
    }
}
/// A broken line: so much of it drawn, and so much left out, on the screen.
const DASH: [f32; 2] = [7.0, 5.0];

/// A dot: a row of a node, on the side that takes or the side that gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct End {
    pub node: u32,
    pub row: usize,
    pub gives: bool,
}

/// What a dot's row shows after its name.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Now<'a> {
    #[default]
    Nothing,
    /// A number a drag changes, by `step` for each point.
    Number { value: f32, step: f32 },
    Colour([f32; 3]),
    Words(&'a str),
    /// A menu button, with the controller button that presses it.
    Press { button: &'a str, unknown: bool },
    /// Where the menu's incoming wire lands and the count shown when compact.
    Menu { slot: MenuSlot, buttons: Option<&'a str> },
    Back,
    More,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Dot<'a> {
    pub name: &'a str,
    /// What it is for, and its value now.
    pub does: &'a str,
    /// The colour of what it carries.
    pub colour: [f32; 4],
    pub joined: bool,
    pub now: Now<'a>,
}

#[derive(Clone, Debug)]
pub(crate) struct Node<'a> {
    pub id: u32,
    pub at: [f32; 2],
    pub icon: Icon,
    pub name: &'a str,
    pub does: &'a str,
    /// It has a picture, and the picture once there is one.
    pub picture: Option<Option<TextureId>>,
    /// Its picture is a whole screen, 4:3.
    pub screen: bool,
    /// Menu Flow’s middle column has the same width for screens and folded areas.
    pub middle: bool,
    pub takes: Vec<Dot<'a>>,
    pub gives: Vec<Dot<'a>>,
    /// What is wrong with it and what to do, beside it in red.
    pub wrong: Option<&'a str>,
    /// Turned off: drawn faint.
    pub off: bool,
}

/// A line. It is known by the end that takes it, or, where a dot takes
/// several, by the end that gives.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Wire<'a> {
    pub from: End,
    pub to: End,
    pub bends: &'a [[i32; 2]],
    /// Drawn broken: it may not be so.
    pub broken: bool,
    /// Said in the middle of it, over the sheet.
    pub words: &'a str,
}

/// Nodes framed together under a name.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Group<'a> {
    pub name: &'a str,
    /// Said at the right of its title, faint.
    pub note: &'a str,
    pub nodes: &'a [u32],
}

/// What a right press was on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum On {
    Node(u32),
    /// A wire, by the end it is known by ([`Wire`]).
    Wire(End),
    Sheet,
}

/// What was asked of the graph. A drag answers whole new places or values
/// as it goes, and `done` with the last, so a screen makes one undo step.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Hit {
    /// Other nodes are picked, or another wire.
    Picked,
    Moved { places: Vec<(u32, [f32; 2])>, done: bool },
    /// Join two dots; the wire was at `was` before, if it was taken off one.
    Join { from: End, to: End, was: Option<End> },
    /// Take a wire away, by the end it is known by.
    Cut(End),
    /// A new wire was let go over nothing.
    Loose { end: End, at: [f32; 2] },
    /// A node with no wires was let go over the wire into `to`.
    Into { node: u32, to: End },
    /// The places a wire goes through.
    Bend { to: End, bends: Vec<[i32; 2]>, done: bool },
    Number { end: End, value: f32, done: bool },
    /// A dot's value was pressed: its field should show. In a view that
    /// walks, the dot itself.
    Value(End),
    Name { node: u32, name: String },
    /// Group `.0` was named.
    GroupName(usize, String),
    Picture(u32),
    Menu { on: On, at: [f32; 2], anchor: Option<crate::ui::kit::popup_anchor::Rect> },
    /// Open the list of nodes to add one here.
    Add([f32; 2]),
    Delete,
    Duplicate,
    Copy,
    Paste([f32; 2]),
    /// In a view that walks: an arrow key, right and down being more.
    Step([i8; 2]),
    /// In a view that walks: the title of a group was pressed twice.
    Fold(usize),
}

/// The drag in hand.
#[derive(Clone, Debug, Default, PartialEq)]
enum Hand {
    #[default]
    None,
    Pan,
    Move { from: [f32; 2], was: Vec<(u32, [f32; 2])>, by: Option<[f32; 2]>, alone: Option<u32> },
    Box(super::selection::Drag<(BTreeSet<u32>, Option<End>)>),
    Join { from: End, was: Option<End>, fits: BTreeSet<End> },
    Number { end: End, x: f32, from: f32, step: f32, moved: bool },
    Bend { to: End, n: usize, was: Vec<[i32; 2]>, moved: bool },
}

/// What a name is typed for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Naming {
    Node(u32),
    Group(usize),
}

/// What a canvas shows and has picked, kept by the screen that shows it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct View {
    /// The place on the sheet at the canvas's top left corner.
    at: [f32; 2],
    zoom: usize,
    pub picked: BTreeSet<u32>,
    /// The wire that is picked, by the end it is known by.
    pub wire: Option<End>,
    /// The graph is read more than it is made: nothing in it is named, the
    /// arrows walk along the wires ([`Hit::Step`]), a double press anywhere
    /// on a node opens it ([`Hit::Picture`]) and one on a group folds it.
    walks: bool,
    /// Why the line in hand cannot go where the pointer is: for the status
    /// bar.
    pub why: Option<String>,
    /// Bring the picked nodes, or every node, into sight.
    fit: Option<bool>,
    /// And no farther out than its words can be read.
    words: bool,
    hand: Hand,
    naming: Option<super::rename::Draft<Naming>>,
    /// The node with the keyboard's ring, to follow it.
    ring: Option<u32>,
    /// The map can move after the first click of a double click.
    first_click: Option<u32>,
    /// A pinch that is not yet a step of the zoom.
    pinch: f32,
}

impl Default for View {
    fn default() -> Self {
        Self {
            at: [0.0; 2],
            zoom: at_zoom(1.0),
            picked: BTreeSet::new(),
            wire: None,
            walks: false,
            why: None,
            fit: Some(false),
            words: false,
            hand: Hand::None,
            naming: None,
            ring: None,
            first_click: None,
            pinch: 0.0,
        }
    }
}

/// The largest zoom that is at most `zoom`.
fn at_zoom(zoom: f32) -> usize {
    ZOOMS.iter().rposition(|z| *z <= zoom + 0.001).unwrap_or(0)
}

impl View {
    /// Light both sides of one screen, or the links within a selected route.
    fn wire_style(&self, wire: &Wire<'_>, colour: [f32; 4], picked: bool, hovered: bool) -> ([f32; 4], f32) {
        let from = self.picked.contains(&wire.from.node);
        let to = self.picked.contains(&wire.to.node);
        let joining = matches!(self.hand, Hand::Join { .. });
        if self.walks {
            return if picked || hovered {
                (t::LINK, 2.25)
            } else if joining {
                (theme::faded(colour, 0.15), 1.0)
            } else if from && to || self.picked.len() == 1 && (from || to) {
                (neighbour(), 2.0)
            } else {
                let emphasis = match self.picked.len() {
                    0 => 0.4,
                    1 => 0.52,
                    _ => 0.12,
                };
                (theme::faded(colour, emphasis), 1.2)
            };
        }
        let ink = if picked { t::LINK } else { theme::faded(colour, if joining { 0.3 } else { 1.0 }) };
        (ink, if picked || hovered || from || to { 2.5 } else { 1.5 })
    }

    /// The view of a graph that is read more than it is made.
    pub(crate) fn walking() -> Self {
        Self { walks: true, ..Self::default() }
    }

    pub(crate) fn zoom(&self) -> f32 {
        ZOOMS[self.zoom]
    }

    /// Bring what is picked into sight, or every node.
    pub(crate) fn fit(&mut self, picked: bool) {
        self.fit = Some(picked);
        self.words = false;
    }

    /// Every node, as far out as its words can still be read.
    pub(crate) fn fit_words(&mut self) {
        self.fit = Some(false);
        self.words = true;
    }

    /// Pick these nodes alone.
    pub(crate) fn pick(&mut self, nodes: impl IntoIterator<Item = u32>) {
        self.picked = nodes.into_iter().collect();
        self.wire = None;
    }

    /// Type a new name for a node.
    pub(crate) fn name(&mut self, node: u32, now: &str) {
        self.naming = Some(super::rename::Draft::new(Naming::Node(node), now));
    }

    /// The same, for a group.
    pub(crate) fn name_group(&mut self, group: usize, now: &str) {
        self.naming = Some(super::rename::Draft::new(Naming::Group(group), now));
    }

    /// The place on the sheet of a point `p` from the canvas's corner.
    pub(crate) fn sheet(&self, p: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|i| self.at[i] + p[i] / self.zoom())
    }

    /// How far from the canvas's corner the place `p` of the sheet is.
    pub(crate) fn point(&self, p: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|i| (p[i] - self.at[i]) * self.zoom())
    }

    /// Zoom by `steps`, what is `p` from the corner staying where it is.
    fn zoom_at(&mut self, steps: i32, p: [f32; 2]) {
        let keep = self.sheet(p);
        self.zoom = self.zoom.saturating_add_signed(steps as isize).min(ZOOMS.len() - 1);
        self.at = [0, 1].map(|i| keep[i] - p[i] / self.zoom());
    }

    /// Look at `rects` in a canvas of `size`, no nearer than full size.
    fn look_at(&mut self, rects: &[Rect], size: [f32; 2]) {
        let Some(all) = bounds(rects) else {
            self.at = [-size[0] * 0.5, -size[1] * 0.5];
            self.zoom = at_zoom(1.0);
            return;
        };
        let room = [0, 1].map(|i| (size[i] / (all.size[i] + 2.0 * EDGE)).max(0.0));
        self.zoom = at_zoom(room[0].min(room[1]).min(1.0));
        let z = self.zoom();
        self.at = [0, 1].map(|i| all.at[i] + (all.size[i] - size[i] / z) * 0.5);
    }

    /// A graph too large to be read whole keeps its words, from its left
    /// edge and half way down.
    fn keep_words(&mut self, rects: &[Rect], size: [f32; 2]) {
        let least = at_zoom(READABLE);
        let Some(all) = bounds(rects).filter(|_| self.zoom < least) else { return };
        self.zoom = least;
        let room = size.map(|s| s / self.zoom());
        self.at = [0, 1].map(|i| all.at[i] + (all.size[i] - room[i]) * 0.5);
        self.at[0] = self.at[0].min(all.at[0] - EDGE);
    }

    /// Move the sheet by as little as shows `r`.
    fn show_rect(&mut self, r: Rect, size: [f32; 2]) {
        for i in 0..2 {
            let room = size[i] / self.zoom();
            let end = r.at[i] + r.size[i] + EDGE;
            self.at[i] = self.at[i].max(end - room).min(r.at[i] - EDGE);
        }
    }
}

/// The least box round these.
fn bounds(rects: &[Rect]) -> Option<Rect> {
    let end = |r: &Rect| [r.at[0] + r.size[0], r.at[1] + r.size[1]];
    let first = rects.first()?;
    let (mut a, mut b) = (first.at, end(first));
    for r in rects {
        let e = end(r);
        for i in 0..2 {
            a[i] = a[i].min(r.at[i]);
            b[i] = b[i].max(e[i]);
        }
    }
    Some(Rect::between(a, b))
}

fn snap(v: [f32; 2]) -> [f32; 2] {
    v.map(|v| (v / SNAP).round() * SNAP)
}

/// A number as a node writes it.
fn number(v: f32) -> String {
    if v.abs() >= 1.0 && ((v * 10.0).round() - v * 10.0).abs() < 0.001 { format!("{v:.1}") } else { format!("{v:.2}") }
}

/// What the parts of one node were asked this frame.
struct NodeTouch {
    body: Touch,
    /// Its dots and its values, by their end.
    dots: Vec<(End, Touch)>,
    values: Vec<(End, Touch)>,
    picture: Option<Touch>,
}

/// Where the sheet lies on the screen this frame.
#[derive(Clone, Copy)]
struct Place {
    corner: [f32; 2],
    at: [f32; 2],
    zoom: f32,
    /// Walking uses arrows to reach other nodes. Editing keeps the whole
    /// graph in the tab order, even when a node is out of sight.
    clip: Option<[f32; 2]>,
}

/// A key over the canvas, inset from its bottom and left edges.
pub(crate) fn legend(ui: &Ui, area: Area, parts: &[(&str, [f32; 4])]) -> Option<Area> {
    let room = area.size();
    let pad = t::space::EDGE;
    let width = room[0] - 2.0 * (LEGEND_INSET + pad);
    if parts.is_empty() || width <= t::size::ICON + t::space::FIELD {
        return None;
    }
    let (mut x, mut y, mut used) = (0.0, 0.0, 0.0_f32);
    let mut entries = Vec::with_capacity(parts.len());
    for &(words, colour) in parts {
        let marker = if colour == t::DIM { t::size::ICON } else { t::size::ICON * 0.5 } + t::space::FIELD;
        let w = (ui.calc_text_size(words)[0].ceil() + marker).min(width);
        if x > 0.0 && x + w > width {
            x = 0.0;
            y += t::size::BAND;
        }
        entries.push((x, y, w, marker, words, colour));
        used = used.max(x + w);
        x += w + LEGEND_GAP;
    }
    let height = y + t::size::BAND;
    if height + 2.0 * LEGEND_INSET > room[1] {
        return None;
    }
    let key = area.inset(Stick::BottomLeft, [used + 2.0 * pad, height], Pad::all(LEGEND_INSET));
    let (a, b) = key.corners();
    let [left, top] = a;
    let dl = theme::paint();
    super::touch::plate(&dl, a, b);
    for (x, y, w, marker, words, colour) in entries {
        let x = left + pad + x;
        let y = top + y;
        let mid = y + t::size::BAND * 0.5;
        if colour == t::DIM {
            for dx in [0.0, 6.0, 12.0] {
                dl.add_line([x + dx, mid], [x + dx + 4.0, mid], theme::ink(colour)).thickness(1.5).build();
            }
        } else {
            dl.add_circle([x + 4.0, mid], 4.0, theme::ink(colour)).filled(colour != t::ERROR).thickness(2.0).build();
        }
        text(ui, &dl, x + marker, y, t::size::BAND, w - marker, t::TEXT, words);
    }
    Some(key)
}

impl Place {
    /// Clip the hit target without changing the bounds used to paint it.
    fn target(&self, at: [f32; 2], size: [f32; 2]) -> Option<([f32; 2], [f32; 2])> {
        let Some(room) = self.clip else { return Some((at, size)) };
        let start = [0, 1].map(|i| at[i].max(self.corner[i]));
        let span = [0, 1].map(|i| (at[i] + size[i]).min(self.corner[i] + room[i]) - start[i]);
        // A sliver along the edge is too small to take a press.
        span.iter().all(|length| *length >= SLOP).then_some((start, span))
    }

    fn to(&self, p: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|i| self.corner[i] + (p[i] - self.at[i]) * self.zoom)
    }
}

pub(crate) struct Canvas<'a> {
    pub id: &'a str,
    pub nodes: &'a [Node<'a>],
    pub wires: &'a [Wire<'a>],
    pub groups: &'a [Group<'a>],
    /// Whether a dot that gives can be joined to one that takes, or why not.
    pub joins: &'a dyn Fn(End, End) -> Result<(), String>,
    pub off: Option<&'a str>,
}

impl Canvas<'_> {
    /// The canvas, `size` in points.
    pub(crate) fn show(&self, ui: &Ui, size: [f32; 2], view: &mut View) -> Vec<Hit> {
        self.show_with_key(ui, size, view, &[])
    }

    pub(crate) fn show_with_key(&self, ui: &Ui, size: [f32; 2], view: &mut View, key: &[(&str, [f32; 4])]) -> Vec<Hit> {
        let mut hits = Vec::new();
        let _off = crate::ui::kit::touch::disabled::off(ui, self.off);
        view.why = None;
        let known: BTreeSet<u32> = self.nodes.iter().map(|n| n.id).collect();
        view.picked.retain(|n| known.contains(n));
        view.wire = view.wire.filter(|end| {
            self.wires.iter().any(|w| self.known(w) == *end)
                || view.walks && self.dot(*end).is_some_and(|d| !d.joined && matches!(d.now, Now::Press { .. }))
        });
        if let Some(picked) = view.fit.take() {
            self.fit(view, size, picked);
            if std::mem::take(&mut view.words) {
                let rects: Vec<_> = self.nodes.iter().map(rect).collect();
                view.keep_words(&rects, size);
            }
        }
        tight(ui, || {
            still(ui, &format!("##{}-sheet", self.id), size, || {
                self.sheet(ui, size, view, &mut hits);
                // Paint on the same child draw list, after its opaque sheet.
                let _ = legend(ui, Area::new(ui.window_pos(), size), key);
            });
        });
        hits
    }

    fn fit(&self, view: &mut View, size: [f32; 2], picked: bool) {
        let some = picked && !view.picked.is_empty();
        let mut ids = view.picked.clone();
        let focus = some && view.walks && ids.len() == 1;
        if focus {
            for w in self.wires {
                if view.picked.contains(&w.from.node) || view.picked.contains(&w.to.node) {
                    ids.extend([w.from.node, w.to.node]);
                }
            }
        }
        let rects: Vec<_> = self.nodes.iter().filter(|n| !some || ids.contains(&n.id)).map(rect).collect();
        if focus && self.nodes.iter().any(|n| view.picked.contains(&n.id) && slot(n) == MenuSlot::Source) {
            let map = MenuSlot::MAP;
            let zoom = at_zoom((size[0] / map[0]).min(size[1] / map[1]).min(1.0));
            let at = [0, 1].map(|i| (map[i] - size[i] / ZOOMS[zoom]) * 0.5);
            if ZOOMS[zoom] >= 0.8 && rects.iter().all(|r| (0..2).all(|i| {
                r.at[i] >= at[i] && r.at[i] + r.size[i] <= map[i] - at[i]
            })) {
                view.zoom = zoom;
                view.at = at;
                return;
            }
        }
        view.look_at(&rects, size);
        // A screen with dozens of exits can fill several pages. Keep the
        // words readable, with its picked exit and the source in sight.
        if focus && view.zoom() < 0.8 {
            let source = self.nodes.iter().find(|n| view.picked.contains(&n.id)).unwrap();
            view.look_at(&[rect(source)], size);
            view.zoom = view.zoom.max(at_zoom(0.8));
            if let Some(w) = self.wires.iter().find(|w| view.wire == Some(self.known(w)))
                && let Some(to) = self.node(w.to.node)
            {
                view.show_rect(rect(to), size);
            }
            view.show_rect(rect(source), size);
        }
    }

    fn node(&self, id: u32) -> Option<&Node<'_>> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// The end wire `w` is known by.
    fn known(&self, w: &Wire<'_>) -> End {
        if self.wires.iter().filter(|o| o.to == w.to).nth(1).is_some() { w.from } else { w.to }
    }

    fn dot(&self, end: End) -> Option<&Dot<'_>> {
        let n = self.node(end.node)?;
        if end.gives { n.gives.get(end.row) } else { n.takes.get(end.row) }
    }

    /// Where a dot is on the sheet.
    fn end(&self, end: End) -> Option<[f32; 2]> {
        let n = self.node(end.node)?;
        Some(dot_at(n, end))
    }

    /// The nodes with those that feed others first: the order Tab takes,
    /// along the wires. Where two overlap, the first is on top.
    fn order(&self) -> Vec<usize> {
        let place = |id: u32| self.nodes.iter().position(|n| n.id == id);
        let wires: Vec<(usize, usize)> = self.wires.iter().filter_map(|w| Some((place(w.from.node)?, place(w.to.node)?))).collect();
        let mut depth = vec![0usize; self.nodes.len()];
        // A graph with a loop stops here all the same.
        for _ in 0..self.nodes.len() {
            let mut moved = false;
            for (from, to) in &wires {
                if depth[*to] <= depth[*from] && from != to {
                    depth[*to] = depth[*from] + 1;
                    moved = true;
                }
            }
            if !moved {
                break;
            }
        }
        let mut out: Vec<usize> = (0..self.nodes.len()).collect();
        out.sort_by(|a, b| depth[*a].cmp(&depth[*b]).then(self.nodes[*a].at[1].total_cmp(&self.nodes[*b].at[1])));
        out
    }

    /// The dot nearest `p` that is near enough to press.
    fn dot_under(&self, p: [f32; 2]) -> Option<End> {
        let mut best: Option<(f32, End)> = None;
        for n in self.nodes {
            for end in ends(n) {
                if end.gives && matches!(n.gives[end.row].now, Now::Back | Now::More) {
                    continue;
                }
                let at = dot_at(n, end);
                let far = (at[0] - p[0]).hypot(at[1] - p[1]);
                if far <= DOT_HIT * 0.5 && best.is_none_or(|b| far < b.0) {
                    best = Some((far, end));
                }
            }
        }
        best.map(|b| b.1)
    }

    /// Dropping on a screen anywhere takes the wire to its single input.
    fn drop_at(&self, from: End, p: [f32; 2]) -> Option<End> {
        if from.gives && let Some(n) = self.nodes.iter().find(|n| n.screen && n.id != from.node && rect(n).holds(p)) {
            return Some(End { node: n.id, row: 0, gives: false });
        }
        self.dot_under(p)
    }

    fn curves(&self, w: &Wire<'_>) -> Option<Vec<[[f32; 2]; 4]>> {
        let (from, to) = (self.end(w.from)?, self.end(w.to)?);
        if w.bends.is_empty() && let Some(n) = self.node(w.from.node).filter(|n| n.screen) {
            let target = self.node(w.to.node)?;
            // A closed area's dot is at its foot: a line comes up to it.
            if folded(target) && slot(target) == MenuSlot::Opener {
                let reach = ((from[0] - to[0]).hypot(from[1] - to[1]) * 0.5).min(4.0 * GRID);
                return Some(vec![[from, [from[0] + reach, from[1]], [to[0], to[1] + reach], to]]);
            }
            // Route the opener's other exits in the gutter, so a long wire
            // doesn't cut through a preview. Picking uses the very same path.
            if slot(n) == MenuSlot::Start && slot(target) == MenuSlot::Opener {
                // To its top, where its lines from below do not go.
                let top = [target.at[0] + rect(target).size[0] * 0.5, target.at[1]];
                return Some(vec![[from, from, top, top]]);
            }
            if slot(n) == MenuSlot::Opener {
                let [x, y] = from;
                let [u, v] = to;
                let lane = x + 44.0 + GRID * (w.from.row % 5) as f32;
                match slot(target) {
                    MenuSlot::AboveSource | MenuSlot::BesideSource if u > lane => {
                        return Some(elbows(&[from, [lane, y], [lane, v], to]));
                    }
                    MenuSlot::AboveDestination | MenuSlot::Beside if u > lane + GRID => {
                        let across = target.at[1] + if slot(target) == MenuSlot::Beside { -GRID } else { MenuSlot::CARD + GRID };
                        return Some(elbows(&[from, [lane, y], [lane, across], [u - GRID, across], [u - GRID, v], to]));
                    }
                    MenuSlot::BelowOpener if v > y + GRID => {
                        return Some(elbows(&[from, [x + 2.0 * GRID, y], [x + 2.0 * GRID, v - GRID], [u, v - GRID], to]));
                    }
                    _ => {}
                }
            }
        }
        let bends: Vec<[f32; 2]> = w.bends.iter().map(|b| b.map(|v| v as f32)).collect();
        Some(canvas::path(from, &bends, to))
    }

    /// The wire within `near` of `p`, and which piece of it.
    fn wire_under(&self, p: [f32; 2], near: f32) -> Option<(&Wire<'_>, usize)> {
        let mut best: Option<(f32, &Wire<'_>, usize)> = None;
        for w in self.wires {
            for (n, piece) in self.curves(w).into_iter().flatten().enumerate() {
                let far = canvas::distance(&piece, p);
                if far <= near && best.as_ref().is_none_or(|b| far < b.0) {
                    best = Some((far, w, n));
                }
            }
        }
        best.map(|b| (b.1, b.2))
    }

    /// The bend of a wire within `near` of `p`.
    fn bend_under(&self, p: [f32; 2], near: f32) -> Option<(&Wire<'_>, usize)> {
        self.wires.iter().find_map(|w| {
            let n = w.bends.iter().position(|b| (b[0] as f32 - p[0]).hypot(b[1] as f32 - p[1]) <= near)?;
            Some((w, n))
        })
    }

    /// The box round a group's nodes.
    fn frame(&self, g: &Group<'_>) -> Option<Rect> {
        let rects: Vec<Rect> = g.nodes.iter().filter_map(|id| self.node(*id)).map(rect).collect();
        let r = bounds(&rects)?;
        if let Some(first) = g.nodes.first().and_then(|id| self.node(*id)).filter(|n| n.screen) {
            let (min, top) = match slot(first) {
                MenuSlot::Opener => (404.0, GRID),
                // Allow for the highlighted node's two-point border.
                MenuSlot::Source => (298.0, GRID - 2.0),
                _ => (0.0, GRID),
            };
            let height = (r.size[1] + top + GRID + canvas::TITLE).max(min);
            return Some(Rect { at: [r.at[0] - GRID, r.at[1] - top - canvas::TITLE], size: [r.size[0] + 2.0 * GRID, height] });
        }
        Some(Rect { at: [r.at[0] - FRAME, r.at[1] - FRAME - canvas::ROW], size: [r.size[0] + 2.0 * FRAME, r.size[1] + 2.0 * FRAME + canvas::ROW] })
    }

    fn sheet(&self, ui: &Ui, size: [f32; 2], view: &mut View, hits: &mut Vec<Hit>) {
        let corner = ui.window_pos();
        let live = crate::ui::kit::touch::posed().is_none() && crate::ui::kit::touch::disabled::off_now().is_none();
        let mouse = ui.io().mouse_pos();
        let from_corner = [mouse[0] - corner[0], mouse[1] - corner[1]];
        if live && matches!(&view.hand, Hand::Box(sweep) if sweep.active()) && ui.is_mouse_down(MouseButton::Left) {
            let zoom = view.zoom();
            for axis in 0..2 {
                view.at[axis] += super::selection::edge_speed(from_corner[axis], 0.0, size[axis]) / zoom;
            }
        }
        if live && ui.is_window_hovered() {
            let wheel = ui.io().mouse_wheel();
            view.pinch += crate::ui::interact::pinch_take() / PINCH;
            let steps = if wheel == 0.0 { view.pinch.trunc() as i32 } else { wheel.signum() as i32 };
            if steps != 0 {
                view.pinch = 0.0;
                view.zoom_at(steps, from_corner);
            }
        }
        let place = Place { corner, at: view.at, zoom: view.zoom(), clip: view.walks.then_some(size) };
        let at = view.sheet(from_corner);
        let order = self.order();

        // What takes a press is laid from the top down: the first one under
        // the pointer has it.
        let _font = ui.push_font_with_size(None, theme::FONT_SIZE * view.zoom());
        let mut touches: Vec<(usize, NodeTouch)> = Vec::with_capacity(self.nodes.len());
        for i in &order {
            touches.push((*i, self.touch_node(ui, &self.nodes[*i], &place, size)));
        }
        let frames = self.touch_groups(ui, &place, view, hits);
        ui.set_cursor_screen_pos(corner);
        let sheet = aside(ui, || touch(ui, &format!("##{}", self.id), size, &Tip::new("Graph", "Drag empty space to select nodes, or drag from a dot to join nodes")));
        if sheet.hovered {
            super::tips::withdraw();
            ui.set_mouse_cursor(Some(MouseCursor::Arrow));
        }

        if live {
            self.press(ui, view, at, &touches, &sheet, hits);
            self.drag(ui, view, at, size, hits);
            self.keys(ui, view, at, size, &sheet, &touches, hits);
        }
        let named = view.naming.as_ref().map(|draft| draft.of);

        let dl = theme::paint();
        fill(&dl, corner, [corner[0] + size[0], corner[1] + size[1]], t::DOCUMENT);
        self.paint_grid(&dl, &place, size);
        for (g, on) in &frames {
            self.paint_group(ui, &dl, &place, *g, on, named);
        }
        self.paint_wires(ui, &dl, &place, view, sheet.hovered.then_some(at));
        for (i, on) in touches.iter().rev() {
            self.paint_node(ui, &dl, &place, &self.nodes[*i], on, view, named);
        }
        self.paint_hand(ui, &dl, &place, view, at);
        self.type_name(ui, &place, view, hits);
        if sheet.held || !matches!(view.hand, Hand::None) {
            crate::perf::keep_drawing("graph");
        }
        super::touch::end_at(ui, corner);
    }

    /// The parts of a node that take a press: its dots, its values, its
    /// picture, then the rest of it.
    fn touch_node(&self, ui: &Ui, n: &Node<'_>, place: &Place, size: [f32; 2]) -> NodeTouch {
        let r = rect(n);
        let (a, z) = (place.to(r.at), place.zoom);
        let b = [a[0] + r.size[0] * z, a[1] + r.size[1] * z];
        let seen = (0..2).all(|i| b[i] + DOT_HIT >= place.corner[i] && a[i] - DOT_HIT <= place.corner[i] + size[i]);
        let (mut dots, mut values, mut picture) = (Vec::new(), Vec::new(), None);
        if seen {
            aside(ui, || {
                for end in ends(n) {
                    let Some(dot) = self.dot(end) else { continue };
                    // Dropping a wire on a menu card still reaches its input.
                    // Before a wire joins it, the input takes no press of its own.
                    if n.screen && !end.gives && !dot.joined {
                        continue;
                    }
                    let c = place.to(dot_at(n, end));
                    let half = DOT_HIT * z * 0.5;
                    if n.screen && end.gives {
                        if folded(n) || matches!(dot.now, Now::Back) {
                            continue;
                        }
                        let more = matches!(dot.now, Now::More);
                        let left = a[0] + half;
                        let right = if more { b[0] } else { b[0] - half };
                        if z >= WORDS && let Some((at, span)) = place.target([left, c[1] - half], [right - left, half * 2.0]) {
                            ui.set_cursor_screen_pos(at);
                            let name = label(dot.name, &format!("{}-button-{}-{}", self.id, n.id, end.row));
                            let on = touch(ui, &name, span, &Tip::new(dot.name, dot.does));
                            values.push((end, on));
                        }
                        if more {
                            continue;
                        }
                    }
                    let Some((at, span)) = place.target(c.map(|p| p - half), [half * 2.0; 2]) else { continue };
                    ui.set_cursor_screen_pos(at);
                    let side = if end.gives { "out" } else { "in" };
                    let on = touch(ui, &format!("##{}-{side}-{}-{}", self.id, n.id, end.row), span, &Tip::new(dot.name, dot.does));
                    #[cfg(feature = "native")]
                    if n.screen && on.id != 0 {
                        probe::graph_last_item(GraphHit::Port(n.id));
                    }
                    dots.push((end, on));
                    if !matches!(dot.now, Now::Number { .. } | Now::Colour(_)) || dot.joined || z < WORDS {
                        continue;
                    }
                    let (left, right, _) = row_text(ui, n, end.row, a[0], b[0], z);
                    let name = crate::ui::kit::words::fit(ui, dot.name, right - left);
                    let x = left + ui.calc_text_size(&name)[0] + VALUE_GAP * z;
                    let width = (right - x).min(44.0 * z);
                    if width <= 0.0 {
                        continue;
                    }
                    ui.set_cursor_screen_pos([x, c[1] - canvas::ROW * z * 0.5]);
                    let does = if matches!(dot.now, Now::Colour(_)) { "Click to change it" } else { "Drag to change it, click to type it" };
                    let on = touch(ui, &format!("##{}-value-{}-{}", self.id, n.id, end.row), [width, canvas::ROW * z], &Tip::new(dot.name, does));
                    if on.hovered && matches!(dot.now, Now::Number { .. }) {
                        ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
                    }
                    values.push((end, on));
                }
                if n.picture.is_some() {
                    let (p, q) = picture_at(n, a, z);
                    let Some((at, span)) = place.target(p, [q[0] - p[0], q[1] - p[1]]) else { return };
                    ui.set_cursor_screen_pos(at);
                    // A whole screen is small here: the pointer shows it large.
                    let tip = if n.screen { Tip::new(n.name, n.does).note(n.wrong.unwrap_or("")).screen(n.picture.flatten()) } else { Tip::new(n.name, "Double click to open the picture") };
                    let on = touch(ui, &format!("##{}-picture-{}", self.id, n.id), span, &tip);
                    #[cfg(feature = "native")]
                    if n.screen && on.id != 0 {
                        probe::graph_last_item(GraphHit::Card(n.id));
                    }
                    picture = Some(on);
                }
            });
        }
        let Some((at, span)) = place.target(a, [b[0] - a[0], b[1] - a[1]]) else {
            return NodeTouch { body: Touch { min: a, max: b, ..Touch::default() }, dots, values, picture };
        };
        ui.set_cursor_screen_pos(at);
        let tip = Tip::new(n.name, n.does).note(n.wrong.unwrap_or(""));
        let body = touch(ui, &label(n.name, &format!("{}-node-{}", self.id, n.id)), span, &tip);
        #[cfg(feature = "native")]
        if n.screen && body.id != 0 {
            probe::graph_last_item(GraphHit::Card(n.id));
        }
        let body = if place.clip.is_some() { Touch { min: a, max: b, ..body } } else { body };
        super::focus::row(ui);
        if body.hovered {
            ui.set_mouse_cursor(Some(MouseCursor::Arrow));
        }
        NodeTouch { body, dots, values, picture }
    }

    /// The groups' titles, which move and name them.
    fn touch_groups(&self, ui: &Ui, place: &Place, view: &mut View, hits: &mut Vec<Hit>) -> Vec<(usize, Touch)> {
        let mut out = Vec::with_capacity(self.groups.len());
        let does = if view.walks { "Drag to move its nodes together. Double click to fold it away" } else { "Drag to move its nodes together. Double click to name it" };
        for (i, g) in self.groups.iter().enumerate() {
            let Some(r) = self.frame(g) else { continue };
            let title = if view.walks { canvas::TITLE } else { canvas::ROW };
            let Some((at, span)) = place.target(place.to(r.at), [r.size[0] * place.zoom, title * place.zoom]) else {
                out.push((i, Touch::default()));
                continue;
            };
            ui.set_cursor_screen_pos(at);
            let tip = Tip::new(g.name, does);
            let on = aside(ui, || touch(ui, &label(g.name, &format!("{}-group-{i}", self.id)), span, &tip));
            if on.pressed && view.walks {
                let was = g.nodes.iter().filter_map(|&id| Some((id, self.node(id)?.at))).collect();
                let from = view.sheet([ui.io().mouse_pos()[0] - place.corner[0], ui.io().mouse_pos()[1] - place.corner[1]]);
                view.hand = Hand::Move { from, was, by: None, alone: None };
            } else if on.pressed {
                view.pick(g.nodes.iter().copied());
                view.hand = self.move_picked(view, view.sheet([ui.io().mouse_pos()[0] - place.corner[0], ui.io().mouse_pos()[1] - place.corner[1]]), None);
                hits.push(Hit::Picked);
            }
            if on.hovered && ui.is_mouse_double_clicked(MouseButton::Left) {
                if view.walks {
                    view.hand = Hand::None;
                    hits.push(Hit::Fold(i));
                } else {
                    view.name_group(i, g.name);
                }
            }
            if !view.walks && super::rename::requested(ui, &on) {
                view.name_group(i, g.name);
            }
            out.push((i, on));
        }
        out
    }

    fn move_picked(&self, view: &View, from: [f32; 2], alone: Option<u32>) -> Hand {
        let was = self.nodes.iter().filter(|n| view.picked.contains(&n.id)).map(|n| (n.id, n.at)).collect();
        Hand::Move { from, was, by: None, alone }
    }

    /// The presses that begin something.
    fn press(&self, ui: &Ui, view: &mut View, at: [f32; 2], touches: &[(usize, NodeTouch)], sheet: &Touch, hits: &mut Vec<Hit>) {
        let more = ui.io().key_shift() || ui.io().key_super() || ui.io().key_ctrl();
        let double = ui.is_mouse_double_clicked(MouseButton::Left);
        let right = ui.is_mouse_clicked(MouseButton::Right);
        if view.walks && ui.is_mouse_clicked(MouseButton::Left) {
            let first = view.first_click.take();
            if double && ui.is_window_hovered() && let Some(id) = first.filter(|id| self.node(*id).is_some()) {
                view.hand = Hand::None;
                hits.push(Hit::Picture(id));
                return;
            }
        }
        if ui.is_window_hovered() && ui.is_mouse_clicked(MouseButton::Middle) {
            view.hand = Hand::Pan;
        }
        for (i, on) in touches {
            let n = &self.nodes[*i];
            for (end, dot) in &on.dots {
                if dot.pressed {
                    view.hand = self.grab(*end);
                }
            }
            // A part of a node lies over the node: the menu asked for is its.
            let mut part = false;
            if view.walks {
                for (end, row) in on.values.iter().chain(&on.dots) {
                    if row.asks_menu(ui) && self.dot(*end).is_some_and(|d| matches!(d.now, Now::Press { .. })) {
                        hits.push(Hit::Value(*end));
                        hits.push(Hit::Menu { on: On::Wire(*end), at, anchor: Some(row.rect()) });
                        part = true;
                    }
                }
            }
            for (end, value) in &on.values {
                if view.walks && value.clicked {
                    hits.push(Hit::Value(*end));
                } else if !view.walks && value.pressed {
                    match self.dot(*end).map(|d| d.now) {
                        Some(Now::Number { value, step }) => view.hand = Hand::Number { end: *end, x: at[0], from: value, step, moved: false },
                        _ => hits.push(Hit::Value(*end)),
                    }
                }
            }
            let picture = on.picture.as_ref();
            if (picture.is_some_and(|p| p.hovered) || view.walks && on.body.hovered) && double {
                view.hand = Hand::None;
                hits.push(Hit::Picture(n.id));
                continue;
            }
            if on.body.pressed || picture.is_some_and(|p| p.pressed) {
                if view.walks && !more {
                    // Pick on release. Picking can rearrange the entire map,
                    // including the screen still under the pointer in a drag.
                    view.first_click = Some(n.id);
                    let was = vec![(n.id, n.at)];
                    view.hand = Hand::Move { from: at, was, by: None, alone: Some(n.id) };
                    continue;
                }
                let was = view.picked.clone();
                let mut alone = None;
                if more {
                    if !view.picked.remove(&n.id) {
                        view.picked.insert(n.id);
                    }
                } else if view.picked.contains(&n.id) {
                    alone = Some(n.id);
                } else {
                    view.picked = BTreeSet::from([n.id]);
                }
                let wire = view.wire.take();
                if view.picked != was || wire.is_some() {
                    hits.push(Hit::Picked);
                }
                view.hand = self.move_picked(view, at, alone);
            }
            if on.body.hovered && double && at[1] < n.at[1] + canvas::TITLE {
                view.hand = Hand::None;
                view.name(n.id, n.name);
            }
            if !part && (on.body.asks_menu(ui) || picture.is_some_and(|p| p.asks_menu(ui))) {
                if !view.picked.contains(&n.id) {
                    view.pick([n.id]);
                    hits.push(Hit::Picked);
                }
                hits.push(Hit::Menu { on: On::Node(n.id), at: n.at, anchor: Some(on.body.rect()) });
            }
        }
        // The sheet lies under every node, and says it is hovered through them.
        if !sheet.hovered || touches.iter().any(|(_, on)| on.body.hovered) {
            return;
        }
        let near = NEAR / view.zoom();
        let wire = self.wire_under(at, near);
        if double {
            if let Some((w, n)) = self.bend_under(at, near) {
                let mut bends = w.bends.to_vec();
                bends.remove(n);
                view.hand = Hand::None;
                hits.push(Hit::Bend { to: w.to, bends, done: true });
            } else if let Some((w, piece)) = wire {
                let mut bends = w.bends.to_vec();
                bends.insert(piece.min(bends.len()), snap(at).map(|v| v as i32));
                view.hand = Hand::None;
                hits.push(Hit::Bend { to: w.to, bends, done: true });
            }
        } else if sheet.pressed {
            if let Some((w, n)) = self.bend_under(at, near) {
                view.pick([]);
                view.wire = Some(w.to);
                view.hand = Hand::Bend { to: w.to, n, was: w.bends.to_vec(), moved: false };
                hits.push(Hit::Picked);
            } else if let Some((w, _)) = wire {
                view.pick([]);
                view.wire = Some(self.known(w));
                hits.push(Hit::Picked);
            } else {
                let sweep = super::selection::Drag::new(ui, at, (view.picked.clone(), view.wire));
                let next = sweep.mode.apply(&sweep.before.0, []);
                if view.picked != next || view.wire.is_some() {
                    view.pick(next);
                    hits.push(Hit::Picked);
                }
                view.hand = Hand::Box(sweep);
            }
        }
        if right {
            let on = wire.map_or(On::Sheet, |(w, _)| On::Wire(self.known(w)));
            if let On::Wire(to) = on {
                view.pick([]);
                view.wire = Some(to);
                hits.push(Hit::Picked);
            }
            hits.push(Hit::Menu { on, at, anchor: None });
        }
    }

    /// The line a press on a dot takes hold of: a new one, or the one into a
    /// dot that is joined.
    fn grab(&self, end: End) -> Hand {
        let held = self.wires.iter().find(|w| !end.gives && self.known(w) == end);
        let (from, was) = held.map_or((end, None), |w| (w.from, Some(end)));
        let fits = self.nodes.iter().flat_map(ends).filter(|to| self.fits(from, *to).is_some_and(|f| f.is_ok())).collect();
        Hand::Join { from, was, fits }
    }

    /// Whether two dots can be joined: nothing for two of one side.
    fn fits(&self, a: End, b: End) -> Option<Result<(), String>> {
        match (a.gives, b.gives) {
            (true, false) => Some((self.joins)(a, b)),
            (false, true) => Some((self.joins)(b, a)),
            _ => None,
        }
    }

    /// What is in hand follows the pointer, and ends with the button.
    fn drag(&self, ui: &Ui, view: &mut View, at: [f32; 2], size: [f32; 2], hits: &mut Vec<Hit>) {
        let down = ui.is_mouse_down(MouseButton::Left);
        let zoom = view.zoom();
        let mut hand = std::mem::take(&mut view.hand);
        let ended = match &mut hand {
            Hand::None => return,
            Hand::Pan => {
                let by = ui.io().mouse_delta();
                view.at = [0, 1].map(|i| view.at[i] - by[i] / zoom);
                ui.set_mouse_cursor(Some(MouseCursor::ResizeAll));
                !ui.is_mouse_down(MouseButton::Middle)
            }
            Hand::Move { from, was, by, alone } => {
                let far = [at[0] - from[0], at[1] - from[1]];
                if by.is_some() || far[0].hypot(far[1]) * zoom > SLOP {
                    let first = was.first().map_or([0.0; 2], |w| w.1);
                    let to = snap([first[0] + far[0], first[1] + far[1]]);
                    let now = [to[0] - first[0], to[1] - first[1]];
                    if *by != Some(now) || !down {
                        *by = Some(now);
                        let places = was.iter().map(|(id, p)| (*id, [p[0] + now[0], p[1] + now[1]])).collect();
                        hits.push(Hit::Moved { places, done: !down });
                    }
                    if !down
                        && let [(id, _)] = was[..]
                        && !self.wires.iter().any(|w| w.from.node == id || w.to.node == id)
                        && let Some((w, _)) = self.wire_under(at, NEAR / zoom)
                    {
                        hits.push(Hit::Into { node: id, to: w.to });
                    }
                } else if !down && let Some(id) = *alone {
                    let changed = view.picked.len() != 1 || !view.picked.contains(&id) || view.wire.is_some();
                    view.pick([id]);
                    if changed {
                        hits.push(Hit::Picked);
                    }
                }
                !down
            }
            Hand::Box(sweep) => {
                use super::selection::Follow;
                match sweep.follow(ui) {
                    Follow::Waiting => false,
                    Follow::Click => true,
                    Follow::Cancelled => {
                        (view.picked, view.wire) = sweep.before.clone();
                        hits.push(Hit::Picked);
                        true
                    }
                    Follow::Box { point, done } => {
                        let corner = ui.window_pos();
                        let end = [0, 1].map(|i| (point[i] - corner[i]).clamp(0.0, size[i]));
                        let swept = Rect::between(sweep.from, view.sheet(end));
                        let picked = sweep.mode.apply(&sweep.before.0, self.nodes.iter().filter(|n| rect(n).meets(&swept)).map(|n| n.id));
                        if picked != view.picked {
                            view.picked = picked;
                            hits.push(Hit::Picked);
                        }
                        done
                    }
                }
            }
            Hand::Join { from, .. } if !down && view.walks && self.dot_under(at) == Some(*from) => {
                hits.push(Hit::Value(*from));
                true
            }
            Hand::Join { from, was, .. } => {
                let over = self.drop_at(*from, at).filter(|e| *e != *from);
                match over.and_then(|to| Some((to, self.fits(*from, to)?))) {
                    Some((_, Err(why))) => view.why = Some(why),
                    Some((to, Ok(()))) if !down => {
                        let (a, b) = if from.gives { (*from, to) } else { (to, *from) };
                        if *was != Some(b) {
                            hits.push(Hit::Join { from: a, to: b, was: *was });
                        }
                    }
                    None if !down && over.is_none() => match was {
                        Some(to) => hits.push(Hit::Cut(*to)),
                        None if !self.nodes.iter().any(|n| rect(n).holds(at)) => hits.push(Hit::Loose { end: *from, at }),
                        None => {}
                    },
                    _ => {}
                }
                !down
            }
            Hand::Number { end, x, from, step, moved } => {
                let far = (at[0] - *x) * zoom;
                *moved |= far.abs() > SLOP;
                if *moved {
                    let by = if ui.io().key_shift() { 10.0 } else if ui.io().key_alt() { 0.1 } else { 1.0 };
                    let value = ((*from + far * *step * by) / (*step * by)).round() * (*step * by);
                    if !down || self.dot(*end).is_some_and(|d| !matches!(d.now, Now::Number { value: now, .. } if now == value)) {
                        hits.push(Hit::Number { end: *end, value, done: !down });
                    }
                } else if !down {
                    hits.push(Hit::Value(*end));
                }
                ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
                !down
            }
            Hand::Bend { to, n, was, moved } => {
                let to_place = snap(at).map(|v| v as i32);
                if was[*n] != to_place || *moved {
                    *moved = true;
                    let mut bends = was.clone();
                    bends[*n] = to_place;
                    hits.push(Hit::Bend { to: *to, bends, done: !down });
                }
                !down
            }
        };
        if !ended {
            view.hand = hand;
        }
    }

    /// Escape puts back what is in hand.
    fn put_back(&self, view: &mut View, hits: &mut Vec<Hit>) -> bool {
        match std::mem::take(&mut view.hand) {
            Hand::None => return false,
            Hand::Move { was, by: Some(_), .. } => hits.push(Hit::Moved { places: was, done: true }),
            Hand::Number { end, from, moved: true, .. } => hits.push(Hit::Number { end, value: from, done: true }),
            Hand::Bend { to, was, moved: true, .. } => hits.push(Hit::Bend { to, bends: was, done: true }),
            Hand::Box(sweep) => {
                (view.picked, view.wire) = sweep.before;
                hits.push(Hit::Picked);
            }
            _ => {}
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn keys(&self, ui: &Ui, view: &mut View, at: [f32; 2], size: [f32; 2], sheet: &Touch, touches: &[(usize, NodeTouch)], hits: &mut Vec<Hit>) {
        // The ring picks as it goes, and brings its node into sight.
        let ring = touches.iter().find(|(_, on)| on.body.focused).map(|(i, _)| self.nodes[*i].id);
        if ring != view.ring {
            view.ring = ring;
            if let Some(n) = ring.and_then(|id| self.node(id)) {
                view.show_rect(rect(n), size);
                if !view.picked.contains(&n.id) {
                    view.pick([n.id]);
                    hits.push(Hit::Picked);
                }
            }
        }
        if !ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS) || ui.io().want_text_input() || view.naming.is_some() {
            return;
        }
        if !view.walks
            && let Some((i, _)) = touches.iter().find(|(_, on)| super::rename::requested(ui, &on.body))
        {
            let node = &self.nodes[*i];
            view.name(node.id, node.name);
            return;
        }
        let pressed = |key: Key| {
            // SAFETY: names the key's owner on the UI thread's context, so
            // the arrows do not also move the keyboard's ring.
            unsafe { sys::igSetKeyOwner(key as sys::ImGuiKey, sheet.id, 0) };
            ui.is_key_pressed(key)
        };
        let (shift, command) = (ui.io().key_shift(), ui.io().key_super() || ui.io().key_ctrl());
        if pressed(Key::Escape) && !self.put_back(view, hits) && !(view.picked.is_empty() && view.wire.is_none()) {
            view.pick([]);
            hits.push(Hit::Picked);
        }
        if command {
            if ui.is_key_pressed(Key::A) {
                view.pick(self.nodes.iter().map(|n| n.id));
                hits.push(Hit::Picked);
            }
            for (key, hit) in [(Key::D, Hit::Duplicate), (Key::C, Hit::Copy), (Key::V, Hit::Paste(at))] {
                if ui.is_key_pressed(key) {
                    hits.push(hit);
                }
            }
            return;
        }
        if ui.is_key_pressed(Key::F) && !shift {
            view.fit(true);
        }
        if shift && ui.is_key_pressed(Key::A) {
            hits.push(Hit::Add(at));
        }
        if ui.is_key_pressed(Key::Delete) || ui.is_key_pressed(Key::Backspace) {
            match view.wire {
                Some(to) if view.picked.is_empty() => hits.push(Hit::Cut(to)),
                _ if !view.picked.is_empty() => hits.push(Hit::Delete),
                _ => {}
            }
        }
        if view.walks {
            if pressed(Key::Enter) && view.picked.len() == 1
                && let Some(n) = view.picked.first().and_then(|id| self.node(*id))
            {
                if let Some(row) = n.gives.iter().position(|d| matches!(d.now, Now::More)) {
                    hits.push(Hit::Value(End { node: n.id, row, gives: true }));
                } else if folded(n) {
                    hits.push(Hit::Picture(n.id));
                }
            }
            for (key, by) in [(Key::LeftArrow, [-1, 0]), (Key::RightArrow, [1, 0]), (Key::UpArrow, [0, -1]), (Key::DownArrow, [0, 1])] {
                if pressed(key) {
                    hits.push(Hit::Step(by));
                }
            }
            return;
        }
        if view.picked.is_empty() {
            return;
        }
        let far = if shift { SNAP * 8.0 } else { SNAP };
        let by = [(Key::LeftArrow, [-far, 0.0]), (Key::RightArrow, [far, 0.0]), (Key::UpArrow, [0.0, -far]), (Key::DownArrow, [0.0, far])];
        for (key, by) in by {
            if pressed(key) {
                let picked = self.nodes.iter().filter(|n| view.picked.contains(&n.id));
                let places = picked.map(|n| (n.id, [n.at[0] + by[0], n.at[1] + by[1]])).collect();
                hits.push(Hit::Moved { places, done: true });
            }
        }
    }

    /// The field a node or a group is named in, over its title: a window of
    /// its own, so it is over the node and takes the press first.
    fn type_name(&self, ui: &Ui, place: &Place, view: &mut View, hits: &mut Vec<Hit>) {
        let Some(mut draft) = view.naming.take() else { return };
        let what = draft.of;
        let Some((at, width)) = self.title_at(place, what) else { return };
        let _plain = ui.push_font_with_size(None, theme::FONT_SIZE);
        let mut finished = None;
        ui.set_cursor_screen_pos(at);
        still(ui, &format!("##{}-naming", self.id), [width, t::size::field()], || {
            let tip = Tip::new("Name", "Return keeps it. Escape puts it back");
            finished = draft.show(ui, TextField::new(&format!("{}-name", self.id), tip, "Its own name", width));
        });
        if finished.is_none() {
            view.naming = Some(draft);
        } else if let Some(Some(name)) = finished {
            hits.push(match what {
                Naming::Node(node) => Hit::Name { node, name },
                Naming::Group(g) => Hit::GroupName(g, name),
            });
        }
    }

    /// Where the name of a node or a group is, and how wide its field is.
    fn title_at(&self, place: &Place, what: Naming) -> Option<([f32; 2], f32)> {
        let r = match what {
            Naming::Node(id) => rect(self.node(id)?),
            Naming::Group(g) => self.frame(self.groups.get(g)?)?,
        };
        let a = place.to(r.at);
        Some(([a[0] + 3.0, a[1] + 3.0], (r.size[0] * place.zoom - 6.0).max(80.0)))
    }

    fn paint_grid(&self, dl: &Paint, place: &Place, size: [f32; 2]) {
        let mut step = GRID;
        while step * place.zoom < 10.0 {
            step *= 2.0;
        }
        let first = place.at.map(|v| (v / step).ceil() * step);
        let count = [0, 1].map(|i| (size[i] / (step * place.zoom)) as usize + 1);
        let ink = theme::faded(t::LINE, 0.7);
        for y in 0..count[1] {
            for x in 0..count[0] {
                let p = place.to([first[0] + x as f32 * step, first[1] + y as f32 * step]).map(f32::round);
                fill(dl, p, [p[0] + 1.0, p[1] + 1.0], ink);
            }
        }
    }

    fn paint_group(&self, ui: &Ui, dl: &Paint, place: &Place, g: usize, on: &Touch, named: Option<Naming>) {
        let Some(r) = self.groups.get(g).and_then(|g| self.frame(g)) else { return };
        let a = place.to(r.at);
        let b = place.to([r.at[0] + r.size[0], r.at[1] + r.size[1]]);
        fill(dl, a, b, theme::faded(t::PANE, 0.55));
        let title = if place.clip.is_some() { canvas::TITLE } else { canvas::ROW };
        fill(dl, a, [b[0], a[1] + title * place.zoom], theme::faded(eased(ui, on, t::FIELD, t::BUTTON_HOVER), 0.8));
        line(dl, a, b, t::LINE);
        if named != Some(Naming::Group(g)) && place.zoom >= WORDS {
            let z = place.zoom;
            let mut x = a[0] + 6.0 * z;
            if place.clip.is_some() {
                icon::chevron_on(dl, [x + 6.0 * z, a[1] + title * z * 0.5], theme::Chevron::Down, 6.0 * z, t::LABEL);
                icon::draw_at(ui, Icon::FolderOpen, [x + 18.0 * z, a[1] + 4.0 * z], t::size::ICON * z, 1.0);
                x += 38.0 * z;
            }
            let (room, note) = (b[0] - x - 6.0 * z, self.groups[g].note);
            let wide = if note.is_empty() { 0.0 } else { ui.calc_text_size(note)[0] };
            // The name has the room first.
            let named = ui.calc_text_size(self.groups[g].name)[0] + 12.0 * z;
            if wide > 0.0 && named + wide <= room {
                text(ui, dl, x + room - wide, a[1], title * z, wide, t::DIM, note);
            }
            text(ui, dl, x, a[1], title * z, room, t::LABEL, self.groups[g].name);
        }
    }

    fn paint_wires(&self, ui: &Ui, dl: &Paint, place: &Place, view: &View, pointer: Option<[f32; 2]>) {
        let moving = matches!(view.hand, Hand::Move { by: Some(_), .. });
        let near = NEAR / place.zoom;
        let under = pointer.filter(|_| moving || view.hand == Hand::None).and_then(|p| self.wire_under(p, near)).map(|(w, _)| self.known(w));
        let off = match &view.hand {
            Hand::Join { was, .. } => *was,
            _ => None,
        };
        for w in self.wires {
            let known = self.known(w);
            if off == Some(known) {
                continue;
            }
            let Some(curves) = self.curves(w) else { continue };
            let picked = view.wire == Some(known);
            let colour = self.dot(w.from).map_or(t::DIM, |d| d.colour);
            let (ink, wide) = view.wire_style(w, colour, picked, under == Some(known));
            self.paint_line(dl, place, &curves, ink, wide, w.broken);
            if !w.words.is_empty() && place.zoom >= WORDS {
                self.paint_wire_words(ui, dl, place, &curves, ink, w.words);
            }
            if picked || under == Some(known) {
                for b in w.bends {
                    let c = place.to(b.map(|v| v as f32));
                    fill(dl, [c[0] - 4.0, c[1] - 4.0], [c[0] + 4.0, c[1] + 4.0], t::DOCUMENT);
                    line(dl, [c[0] - 4.0, c[1] - 4.0], [c[0] + 4.0, c[1] + 4.0], ink);
                }
            }
        }
    }

    /// `words` half way along `curves`, with the sheet behind them.
    fn paint_wire_words(&self, ui: &Ui, dl: &Paint, place: &Place, curves: &[[[f32; 2]; 4]], ink: [f32; 4], words: &str) {
        let Some(c) = curves.get(curves.len() / 2) else { return };
        // An even run is half way where one curve joins the next, an odd one
        // in the middle of its middle curve.
        let halfway = |k: usize| if curves.len() % 2 == 0 { c[0][k] } else { (c[0][k] + 3.0 * (c[1][k] + c[2][k]) + c[3][k]) / 8.0 };
        let at = place.to([0, 1].map(halfway));
        let size = ui.calc_text_size(words);
        let pad = 4.0 * place.zoom;
        let start = [0, 1].map(|k| at[k] - size[k] * 0.5);
        fill(dl, [start[0] - pad, start[1]], [start[0] + size[0] + pad, start[1] + size[1]], t::DOCUMENT);
        text(ui, dl, start[0], start[1], size[1], size[0] + pad, ink, words);
    }

    fn paint_line(&self, dl: &Paint, place: &Place, curves: &[[[f32; 2]; 4]], ink: [f32; 4], wide: f32, broken: bool) {
        const PIECES: usize = 24;
        let mut points = Vec::with_capacity(curves.len() * PIECES + 1);
        for (n, c) in curves.iter().enumerate() {
            for i in usize::from(n > 0)..=PIECES {
                let u = i as f32 / PIECES as f32;
                let v = 1.0 - u;
                let by = [v * v * v, 3.0 * v * v * u, 3.0 * v * u * u, u * u * u];
                points.push(place.to([0, 1].map(|k| (0..4).map(|j| by[j] * c[j][k]).sum())));
            }
        }
        let wide = (wide * place.zoom).max(1.0);
        if !broken {
            return dl.add_polyline(points, theme::ink(ink)).thickness(wide).build();
        }
        for dash in dashes(&points) {
            dl.add_polyline(dash, theme::ink(ink)).thickness(wide).build();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_node(&self, ui: &Ui, dl: &Paint, place: &Place, n: &Node<'_>, on: &NodeTouch, view: &View, named: Option<Naming>) {
        let (a, b, z) = (on.body.min, on.body.max, place.zoom);
        let faint = if n.off { 0.45 } else { 1.0 };
        let ink = |c: [f32; 4]| theme::faded(c, faint);
        let head = [a[0] + z, a[1] + z];
        let title = [b[0] - z, head[1] + canvas::TITLE * z];
        let picked = view.picked.contains(&n.id);
        fill(dl, a, b, ink(t::WINDOW));
        let blue = picked && view.walks;
        fill(dl, head, title, ink(if blue { t::ACCENT } else { t::FIELD }));
        fill(dl, [head[0], title[1] - z], title, ink(NODE_EDGE));

        let edge = if n.wrong.is_some() { t::ERROR } else if picked { t::LINK } else { NODE_EDGE };
        line(dl, a, b, ink(edge));
        if picked {
            line(dl, a.map(|p| p - 1.0), b.map(|p| p + 1.0), ink(t::LINK));
        }
        let words = z >= WORDS;
        if words && named != Some(Naming::Node(n.id)) {
            let side = t::size::ICON * z;
            let mut x = head[0] + t::space::icon() * z;
            let y = head[1] + (canvas::TITLE * z - side) * 0.5;
            if folded(n) {
                icon::chevron_on(dl, [x + 6.0 * z, y + side * 0.5], theme::Chevron::Right, 6.0 * z, ink(theme::on_select(blue, t::LABEL)));
                x += 20.0 * z;
                let count = n.takes.first().map_or("", |d| d.name);
                text(ui, dl, x, title[1], canvas::ROW * z, title[0] - x - 6.0 * z, ink(t::LABEL), count);
            }
            icon::on_face(ui, n.icon, [x, y], side, faint, blue);
            let name = x + side + t::space::icon() * z;
            let _title = crate::ui::kit::words::push_title_at(ui, theme::FONT_SIZE * z);
            text(ui, dl, name, head[1], canvas::TITLE * z, title[0] - name - t::space::icon() * z, ink(theme::on_select(blue, t::TEXT)), n.name);
        }
        if let Some(picture) = n.picture {
            let (p, q) = picture_at(n, a, z);
            fill(dl, p, q, ink(if picture.is_some() { THUMB } else { t::WELL }));
            match picture {
                Some(tex) => ui.get_window_draw_list().add_image(tex, p, q, [0.0; 2], [1.0; 2], theme::value_ink(theme::white(faint))),
                None => {
                    let side = 24.0 * z;
                    icon::draw_at(ui, Icon::Picture, [(p[0] + q[0] - side) * 0.5, (p[1] + q[1] - side) * 0.5], side, 0.5);
                }
            }
            let edge = if on.picture.is_some_and(|p| p.hovered) { t::LINK } else { t::LINE };
            line(dl, p, q, ink(edge));
        }
        for end in ends(n) {
            let Some(dot) = self.dot(end) else { continue };
            let c = place.to(dot_at(n, end));
            let fits = match &view.hand {
                Hand::Join { from, fits, .. } => *from == end || fits.contains(&end),
                _ => true,
            };
            let shade = if fits { faint } else { 0.25 };
            let hot = on.dots.iter().any(|(e, d)| *e == end && d.hovered);
            let r = (DOT + if hot { 1.5 } else { 0.0 }) * z;
            if view.walks && n.screen {
                let wire = |w: &&Wire<'_>| if end.gives { w.from == end } else { w.to == end };
                let lit = self.wires.iter().filter(wire).any(|w| {
                    let from = view.picked.contains(&w.from.node);
                    let to = view.picked.contains(&w.to.node);
                    (from && to) || (view.picked.len() == 1 && (from || to))
                });
                if end.gives && !folded(n) && words {
                    let selected = view.wire == Some(end)
                        || view.wire.is_some_and(|known| !known.gives && self.wires.iter().any(|w| w.from == end && w.to == known));
                    let button = on.values.iter().find(|(e, _)| *e == end).map(|(_, v)| *v).unwrap_or_default();
                    let top = c[1] - canvas::ROW * z * 0.5;
                    let bg = if selected || (lit && !picked) {
                        Some(t::VALUE)
                    } else if button.held {
                        Some(t::BUTTON_PRESS)
                    } else if button.hovered || hot {
                        Some(t::BUTTON_HOVER)
                    } else {
                        None
                    };
                    if let Some(bg) = bg {
                        fill(dl, [a[0] + z, top], [b[0] - z, top + canvas::ROW * z], ink(bg));
                    }
                    let mut x = a[0] + (1.0 + t::space::EDGE) * z;
                    let press = match dot.now {
                        Now::Press { button, .. } => button,
                        Now::Back => "B",
                        _ => "",
                    };
                    if !press.is_empty() && press != "event" {
                        x += pad_button(ui, dl, [x, c[1]], z, shade, press);
                    }
                    let colour = match dot.now {
                        Now::More => t::LINK,
                        Now::Back => t::LABEL,
                        _ if selected || lit || button.hovered => t::TEXT,
                        _ => t::LABEL,
                    };
                    let mut right = b[0] - (1.0 + t::space::EDGE) * z;
                    if matches!(dot.now, Now::More)
                        && let Some(Now::Menu { buttons: Some(count), .. }) = n.takes.first().map(|d| d.now)
                    {
                        x += t::size::ICON * z;
                        let width = ui.calc_text_size(count)[0].ceil();
                        right -= width;
                        text(ui, dl, right, top, canvas::ROW * z, width, theme::faded(t::DIM, shade), count);
                        right -= t::space::WORD * z;
                    }
                    text(ui, dl, x, top, canvas::ROW * z, right - x, theme::faded(colour, shade), dot.name);
                }
                if dot.joined || !end.gives && matches!(view.hand, Hand::Join { .. }) {
                    let selected = view.wire.is_some_and(|known| {
                        self.wires.iter().filter(wire).any(|w| known == w.from || known == w.to)
                    });
                    let colour = if hot || selected { t::LINK } else if lit { neighbour() } else { dot.colour };
                    dl.add_circle(c, r, theme::ink(ink(t::DOCUMENT))).build();
                    dl.add_circle(c, r - z, theme::ink(theme::faded(colour, shade))).build();
                } else if let Now::Press { unknown, .. } = dot.now {
                    dl.add_circle(c, r - z, theme::ink(ink(t::ERROR))).filled(!unknown).thickness(2.0 * z).build();
                }
                continue;
            }
            let colour = theme::ink(theme::faded(dot.colour, shade));
            if dot.joined {
                dl.add_circle(c, r, colour).build();
            } else {
                dl.add_circle(c, r, colour).build();
                dl.add_circle(c, r - 2.0 * z, theme::ink(t::DOCUMENT)).build();
            }
            if !words {
                continue;
            }
            let (row, top) = (canvas::ROW * z, c[1] - canvas::ROW * z * 0.5);
            let name = theme::faded(t::LABEL, shade);
            let (left, right, output) = row_text(ui, n, end.row, a[0], b[0], z);
            if end.gives {
                let edge = b[0] - port_inset() * z;
                let mark = crate::ui::kit::words::fit(ui, dot.name, output);
                let wide = ui.calc_text_size(&mark)[0];
                text(ui, dl, edge - wide, top, row, wide + 1.0, name, &mark);
                continue;
            }
            let w = text(ui, dl, left, top, row, right - left, name, dot.name);
            if dot.joined {
                continue;
            }
            let x = left + w + VALUE_GAP * z;
            let room = right - x;
            let value = on.values.iter().find(|(e, _)| *e == end).map(|(_, v)| *v).unwrap_or_default();
            let shown = eased(ui, &value, t::DIM, t::LINK);
            match dot.now {
                Now::Nothing | Now::Menu { .. } | Now::Press { .. } | Now::Back | Now::More => {}
                Now::Number { value, .. } => {
                    text(ui, dl, x, top, row, room, ink(shown), &number(value));
                }
                Now::Words(words) => {
                    text(ui, dl, x, top, row, room, ink(t::DIM), words);
                }
                Now::Colour([r, g, blue]) => {
                    let (p, q) = ([x, c[1] - 4.0 * z], [x + (20.0 * z).min(room), c[1] + 4.0 * z]);
                    super::touch::fill_value(dl, p, q, [r, g, blue, faint]);
                    if room > 2.0 && value.hovered {
                        line(dl, p, q, t::LINK);
                    }
                }
            }
        }
        if on.body.focused {
            let out = [[a[0] - 3.0, a[1] - 3.0], [b[0] + 3.0, b[1] + 3.0]];
            dl.add_rect(out[0], out[1], theme::ink(t::TEXT)).thickness(1.0).build();
        }
        if let Some(wrong) = n.wrong.filter(|_| words) {
            icon::draw_at(ui, Icon::Error, [a[0], b[1] + 4.0 * z], 16.0 * z, 1.0);
            text(ui, dl, a[0] + 20.0 * z, b[1] + 2.0 * z, canvas::ROW * z, 280.0 * z, t::ERROR, wrong);
        }
    }

    /// The line or the box that is being dragged.
    fn paint_hand(&self, ui: &Ui, dl: &Paint, place: &Place, view: &View, at: [f32; 2]) {
        match &view.hand {
            Hand::Join { from, .. } => {
                let (Some(start), Some(dot)) = (self.end(*from), self.dot(*from)) else { return };
                let over = self.drop_at(*from, at).filter(|e| self.fits(*from, *e).is_some());
                let to = over.and_then(|e| self.end(e)).unwrap_or(at);
                let ink = if view.why.is_some() { t::ERROR } else { dot.colour };
                let curve = if from.gives { canvas::wire(start, to) } else { canvas::wire(to, start) };
                self.paint_line(dl, place, &[curve], ink, 3.0, false);
            }
            Hand::Box(sweep) if sweep.active() => {
                let view = super::selection::window(ui);
                let [a, b] = [sweep.from, at].map(|p| place.to(p));
                super::selection::paint(view, super::selection::bounds(a, b));
            }
            _ => {}
        }
    }
}

/// The same controller mark in a list and on its graph node. An event or
/// a longer button name is already written out in the row.
pub(crate) fn press_row(ui: &Ui, row: super::row::Row<'_>, press: &str) -> super::row::RowHit {
    if !matches!(press, "A" | "B" | "X" | "Y") {
        return row.show(ui);
    }
    let [x, y] = ui.cursor_screen_pos();
    let hit = row.picture_in(None, [t::size::ICON + t::space::FIELD, t::size::ICON]).show(ui);
    let mid = [x + super::row::row_inset(), y + t::size::row() * 0.5];
    pad_button(ui, &theme::paint(), mid, 1.0, 1.0, press);
    hit
}

pub(crate) fn press_value(ui: &Ui, width: f32, press: &str, words: &str) {
    let [x, y] = ui.cursor_screen_pos();
    let height = t::size::field();
    let dl = theme::paint();
    let _clip = dl.clip([x, y], [x + width, y + height]);
    let inset = pad_button(ui, &dl, [x, y + height * 0.5], 1.0, 1.0, press);
    text(ui, &dl, x + inset, y, height, width - inset, t::TEXT, words);
    ui.dummy([width, height]);
}

pub(crate) fn destination_link(ui: &Ui, width: f32, name: &str) -> bool {
    let tip = Tip::new(name, "Picks the screen this button opens");
    let on = touch(ui, &label(name, "flow-link-destination"), [width, t::size::field()], &tip);
    let dl = theme::paint();
    text(ui, &dl, on.min[0], on.min[1], t::size::field(), width, t::LINK, name);
    on.ring(ui, &dl, false);
    on.clicked
}

/// Draw the four face buttons as caps and spell out the other controls.
fn pad_button(ui: &Ui, dl: &Paint, [x, y]: [f32; 2], z: f32, shade: f32, press: &str) -> f32 {
    let colour = match press {
        "A" => t::OK,
        "B" => t::ERROR,
        "X" => t::LINK,
        "Y" => t::GOLD,
        _ => {
            let width = text(ui, dl, x, y - 10.0 * z, 20.0 * z, 70.0 * z, theme::faded(t::DIM, shade), press);
            return width + t::space::FIELD * z;
        }
    };
    let r = t::size::ICON * z * 0.5;
    let centre = [x + r, y];
    let base = motion::blend(t::DOCUMENT, colour, 0.55);
    dl.add_circle(centre, r, theme::ink(theme::faded(base, shade))).build();
    dl.add_circle(centre, r - 0.5 * z, theme::ink(theme::faded(colour, shade))).filled(false).build();
    let _bold = super::words::push_title_at(ui, theme::FONT_SIZE * z);
    let width = ui.calc_text_size(press)[0];
    text(ui, dl, x + r - width * 0.5, y - r, 2.0 * r, width + 1.0, theme::faded(t::TEXT, shade), press);
    2.0 * r + t::space::WORD * z
}

/// A colour of a part drawn after others were laid, eased as it is pointed
/// at.
fn eased(ui: &Ui, on: &Touch, rest: [f32; 4], over: [f32; 4]) -> [f32; 4] {
    motion::blend(rest, over, motion::hover_key(ui, on.id, on.hovered || on.held))
}

/// Every dot of a node, what it takes first.
fn ends(n: &Node<'_>) -> impl Iterator<Item = End> {
    let id = n.id;
    let side = move |count: usize, gives: bool| (0..count).map(move |row| End { node: id, row, gives });
    side(n.takes.len(), false).chain(side(n.gives.len(), true))
}

/// Where the input text starts and ends, and the space for the output name.
fn row_text(ui: &Ui, n: &Node<'_>, row: usize, left: f32, right: f32, zoom: f32) -> (f32, f32, f32) {
    let a = left + port_inset() * zoom;
    let b = right - port_inset() * zoom;
    let output = n.gives.get(row).map_or(0.0, |dot| ui.calc_text_size(dot.name)[0]);
    let room = match n.takes.get(row) {
        Some(input) if n.screen => (b - a - ui.calc_text_size(input.name)[0] - t::space::FIELD * zoom).max(0.0),
        Some(_) => (b - a) * 0.5,
        None => b - a,
    };
    let output = output.min(room);
    let gap = if output > 0.0 { t::space::FIELD * zoom } else { 0.0 };
    (a, b - output - gap, output)
}

fn neighbour() -> [f32; 4] {
    motion::blend(t::LINK, t::TEXT, 0.36)
}

fn slot(n: &Node<'_>) -> MenuSlot {
    match n.takes.first().map(|d| d.now) {
        Some(Now::Menu { slot, .. }) => slot,
        _ => MenuSlot::Free,
    }
}

fn node_width(n: &Node<'_>) -> f32 {
    if !n.screen { canvas::WIDTH } else if n.middle { MIDDLE_WIDTH } else { slot(n).width(folded(n)) }
}

/// A usual preview or the 4:3 view of a whole screen.
fn picture_height(n: &Node<'_>) -> f32 {
    if n.screen { (node_width(n) - 2.0) * 0.75 } else { canvas::PICTURE }
}

/// The CSS preview has a top inset and its rows start immediately below it.
fn picture_delta(n: &Node<'_>) -> f32 {
    if n.picture.is_none() {
        0.0
    } else if n.screen {
        picture_height(n) - canvas::PICTURE - 2.0 * canvas::PICTURE_EDGE
    } else {
        -canvas::PICTURE_EDGE
    }
}

fn folded(n: &Node<'_>) -> bool {
    n.screen && n.icon == Icon::Folder
}

/// Shared with the picture export, which uses the same nodes without previews.
pub(crate) fn dot_at(n: &Node<'_>, end: End) -> [f32; 2] {
    if n.screen && (!end.gives || folded(n)) {
        let r = rect(n);
        match (slot(n), end.gives) {
            (MenuSlot::Start, true) => return [n.at[0] + r.size[0] * 0.5, n.at[1] + r.size[1]],
            // What comes back to a closed area comes from below it.
            (MenuSlot::Opener, false) if folded(n) => return [n.at[0] + r.size[0] * 0.5, n.at[1] + r.size[1]],
            (MenuSlot::Opener | MenuSlot::BelowOpener, false) => return [n.at[0] + r.size[0] * 0.5, n.at[1]],
            (MenuSlot::Source | MenuSlot::Destination, false) if n.picture.is_some() => {
                return [n.at[0], n.at[1] + canvas::TITLE + picture_height(n) * 0.5];
            }
            _ => {}
        }
        return if end.gives { r.right() } else { r.left() };
    }
    let place = if end.gives { canvas::output } else { canvas::input };
    let [x, y] = place(n.at, end.row, n.picture.is_some());
    let edge = if n.screen { node_width(n) - canvas::WIDTH } else if end.gives { -1.0 } else { 1.0 };
    [x + edge, y + 1.0 + picture_delta(n)]
}

/// The room a node takes on the sheet.
pub(crate) fn rect(n: &Node<'_>) -> Rect {
    let rows = if folded(n) { 1 } else { n.takes.len().max(n.gives.len()) };
    let mut r = canvas::node(n.at, rows, n.picture.is_some());
    r.size[0] = node_width(n);
    if n.screen {
        r.size[1] = canvas::rows(n.picture.is_some()) + picture_delta(n) + rows as f32 * canvas::ROW + 2.0;
    } else {
        r.size[1] += picture_delta(n);
    }
    r
}

/// The corners of the picture of `n`, whose corner is `a`, on the screen.
fn picture_at(n: &Node<'_>, a: [f32; 2], zoom: f32) -> ([f32; 2], [f32; 2]) {
    let inset = if n.screen { 1.0 } else { PREVIEW_INSET };
    let p = [a[0] + inset * zoom, a[1] + (canvas::TITLE + inset) * zoom];
    let width = node_width(n);
    (p, [p[0] + (width - 2.0 * inset) * zoom, p[1] + picture_height(n) * zoom])
}

/// Straight runs joined by short rounded corners. Short runs never
/// overshoot a neighbour when a node is dragged closer to its source.
fn elbows(points: &[[f32; 2]]) -> Vec<[[f32; 2]; 4]> {
    let mut out = Vec::new();
    let mut last = points[0];
    for path in points.windows(3) {
        let corner = path[1];
        let towards = |p: [f32; 2]| [0, 1].map(|i| {
            corner[i] + ((p[i] - corner[i]) * 0.5).clamp(-SNAP, SNAP)
        });
        let (a, b) = (towards(path[0]), towards(path[2]));
        out.push([last, last, a, a]);
        out.push([a, corner, corner, b]);
        last = b;
    }
    let end = points[points.len() - 1];
    out.push([last, last, end, end]);
    out
}

/// The drawn pieces of a broken line through `points`.
fn dashes(points: &[[f32; 2]]) -> Vec<Vec<[f32; 2]>> {
    let (mut out, mut drawn, mut left) = (Vec::new(), true, DASH[0]);
    let mut dash: Vec<[f32; 2]> = points.first().copied().into_iter().collect();
    for pair in points.windows(2) {
        let [a, b] = [pair[0], pair[1]];
        let long = (b[0] - a[0]).hypot(b[1] - a[1]);
        let mut along = 0.0;
        while long - along > left {
            along += left;
            let at = [0, 1].map(|i| a[i] + (b[i] - a[i]) * along / long);
            if drawn {
                dash.push(at);
                out.push(std::mem::take(&mut dash));
            } else {
                dash = vec![at];
            }
            drawn = !drawn;
            left = DASH[usize::from(!drawn)];
        }
        left -= long - along;
        if drawn {
            dash.push(b);
        }
    }
    if dash.len() > 1 {
        out.push(dash);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: u32, at: [f32; 2], takes: usize, gives: usize) -> Node<'static> {
        let dot = Dot { name: "Colour", colour: t::TEXT, ..Dot::default() };
        Node { id, at, icon: Icon::Colour, name: "Node", does: "", picture: None, screen: false, middle: false, takes: vec![dot; takes], gives: vec![dot; gives], wrong: None, off: false }
    }

    fn end(node: u32, row: usize, gives: bool) -> End {
        End { node, row, gives }
    }

    fn wire(from: End, to: End) -> Wire<'static> {
        Wire { from, to, bends: &[], broken: false, words: "" }
    }

    fn canvas<'a>(nodes: &'a [Node<'a>], wires: &'a [Wire<'a>]) -> Canvas<'a> {
        Canvas { id: "test", nodes, wires, groups: &[], joins: &|_, _| Ok(()), off: None }
    }

    #[test]
    fn walking_only_registers_the_visible_portion_of_each_control() {
        let place = Place { corner: [30.0, 40.0], at: [0.0; 2], zoom: 1.0, clip: Some([200.0, 100.0]) };
        assert_eq!(place.target([-200.0, 60.0], [148.0, 110.0]), None);
        assert_eq!(place.target([228.0, 60.0], [20.0; 2]), None);
        assert_eq!(place.target([20.0, 30.0], [20.0; 2]), Some(([30.0, 40.0], [10.0; 2])));
        assert_eq!(place.target([180.0, 110.0], [120.0, 80.0]), Some(([180.0, 110.0], [50.0, 30.0])));
        let edit = Place { clip: None, ..place };
        assert!(edit.target([-200.0, 60.0], [148.0, 110.0]).is_some(), "Tab reaches nodes in an editable graph");
    }

    #[test]
    fn walking_lights_the_selection_and_both_sides_of_its_screen() {
        let line = wire(end(1, 0, true), end(2, 0, false));
        let opener = wire(end(3, 0, true), end(1, 0, false));
        let mut view = View::walking();
        view.pick([1]);
        view.wire = Some(end(1, 1, true));
        let (near, width) = view.wire_style(&line, t::LABEL, false, false);
        assert_eq!(near, neighbour());
        assert_eq!(view.wire_style(&opener, t::LABEL, false, false), (near, width));
        assert!(view.wire_style(&line, t::LABEL, true, false).1 > width);
        let (over, hover_width) = view.wire_style(&line, t::LABEL, false, true);
        assert!(over == t::LINK && hover_width > width);
        view.pick([3]);
        let (far, _) = view.wire_style(&line, t::LABEL, false, false);
        assert!(far[3] < near[3]);
        view.pick([1, 2]);
        assert_eq!(view.wire_style(&line, t::LABEL, false, false).0, neighbour());
    }

    #[test]
    fn focus_frames_the_neighbourhood_and_ignores_distant_areas() {
        let nodes = [
            node(1, [-280.0, -180.0], 1, 5),
            node(2, [0.0, 0.0], 1, 2),
            node(3, [280.0, -160.0], 1, 4),
            node(4, [280.0, 200.0], 1, 1),
            node(5, [4000.0, 2000.0], 1, 1),
        ].map(|n| Node { screen: true, ..n });
        let wires = [
            wire(end(1, 1, true), end(2, 0, false)),
            wire(end(2, 0, true), end(3, 0, false)),
            wire(end(2, 1, true), end(4, 0, false)),
            wire(end(3, 0, true), end(5, 0, false)),
        ];
        let sheet = canvas(&nodes, &wires);
        let mut view = View::walking();
        view.pick([2]);
        view.wire = Some(wires[2].to);
        let size = [880.0, 640.0];
        sheet.fit(&mut view, size, true);
        assert_eq!(view.zoom(), 1.0);
        for n in &nodes[..4] {
            let r = rect(n);
            assert!(view.point(r.at).iter().all(|v| *v >= 0.0));
            let bottom = view.point([r.at[0] + r.size[0], r.at[1] + r.size[1]]);
            assert!(bottom[0] <= size[0] && bottom[1] <= size[1]);
        }
        assert_eq!(sheet.drop_at(wires[1].from, [320.0, -150.0]), Some(wires[1].to));
        sheet.fit(&mut view, [440.0, 350.0], true);
        assert!(view.zoom() >= 0.8);
        assert!(view.point(nodes[1].at).iter().all(|v| *v >= 0.0));
    }

    #[test]
    fn a_screen_row_and_its_disclosure_can_be_pressed_away_from_the_dot() {
        use crate::headless::{Headless, ONE_CONTEXT};
        use dear_imgui_rs::Condition;
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([640.0, 480.0], 1.0).unwrap();
        let mut screen = Node { screen: true, ..node(1, [0.0; 2], 1, 3) };
        screen.gives[0].now = Now::Press { button: "A", unknown: true };
        screen.gives[1].now = Now::More;
        screen.gives[2].now = Now::Back;
        let nodes = [screen];
        let sheet = canvas(&nodes, &[]);
        let mut view = View::walking();
        view.pick([1]);
        let mut draw = |h: &mut Headless| {
            let mut hits = Vec::new();
            h.draw(|ui| {
                ui.window("Flow").position([0.0; 2], Condition::Always).size([620.0, 460.0], Condition::Always).build(|| {
                    hits = sheet.show(ui, [580.0, 400.0], &mut view);
                });
            }).unwrap();
            hits
        };
        draw(&mut h);
        for row in [0, 1] {
            let at = h.scene.find(&format!("###test-button-1-{row}")).unwrap().1;
            h.mouse(at, false);
            draw(&mut h);
            h.mouse(at, true);
            draw(&mut h);
            h.mouse(at, false);
            assert!(draw(&mut h).contains(&Hit::Value(end(1, row, true))));
        }
        assert!(h.scene.find("###test-button-1-2").is_err(), "Back has no fixed destination");
    }

    #[test]
    fn an_unconnected_menu_card_unfolds_when_double_clicked_at_its_edge() {
        use crate::headless::{Headless, ONE_CONTEXT};
        use dear_imgui_rs::Condition;
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([640.0, 480.0], 1.0).unwrap();
        let nodes = [Node {
            icon: Icon::Folder,
            name: "Nothing opens these",
            screen: true,
            ..node(1, [32.0, 48.0], 1, 0)
        }];
        let sheet = canvas(&nodes, &[]);
        let mut view = View::walking();
        let mut draw = |h: &mut Headless| {
            let mut hits = Vec::new();
            h.draw(|ui| {
                ui.window("Flow").position([0.0; 2], Condition::Always).size([620.0, 460.0], Condition::Always).build(|| {
                    hits = sheet.show(ui, [580.0, 400.0], &mut view);
                });
            }).unwrap();
            hits
        };
        draw(&mut h);
        assert!(h.scene.find("##test-in-1-0").is_err());
        let ([left, _, _, _], [_, mid]) = h.scene.find("###test-node-1").unwrap();
        let edge = [left + 4.0, mid];
        h.mouse(edge, false);
        draw(&mut h);
        h.mouse(edge, true);
        draw(&mut h);
        h.mouse(edge, false);
        draw(&mut h);
        h.mouse(edge, true);
        assert!(draw(&mut h).contains(&Hit::Picture(1)));
    }

    #[test]
    fn the_key_overlays_the_corner_and_wraps_in_narrow_canvases() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = crate::headless::Headless::new([640.0, 480.0], 1.0).unwrap();
        let mut drawn = false;
        h.draw(|ui| {
            ui.window("Flow").size([600.0, 440.0], dear_imgui_rs::Condition::Always).build(|| {
                let at = ui.cursor_screen_pos();
                let parts = [("Game code", t::LABEL), ("Screen file", t::LINK), ("Dashed if assumed", t::DIM)];
                let wide = legend(ui, Area::here(ui, [500.0, 380.0]), &parts).unwrap();
                let narrow = legend(ui, Area::here(ui, [160.0, 380.0]), &parts).unwrap();
                assert_eq!(ui.cursor_screen_pos(), at);
                assert_eq!(wide.height(), t::size::CHIP);
                assert_eq!(wide.corners().0[0], at[0] + LEGEND_INSET);
                assert_eq!(wide.corners().1[1], at[1] + 380.0 - LEGEND_INSET);
                assert!(narrow.height() > wide.height());
                let mut screen = node(1, [0.0; 2], 1, 2);
                screen.screen = true;
                screen.takes[0].name = "In";
                for (i, label) in ["Another player joins", "Xbox Live, sign in"].into_iter().enumerate() {
                    screen.gives[i].name = label;
                    let (_, _, room) = row_text(ui, &screen, i, 0.0, canvas::WIDTH, 1.0);
                    assert_eq!(crate::ui::kit::words::fit(ui, label, room), label);
                }
                drawn = true;
            });
        }).unwrap();
        assert!(drawn);
    }

    #[test]
    fn zoom_keeps_what_the_pointer_is_on() {
        let mut v = View { at: [40.0, -20.0], ..View::default() };
        let p = [300.0, 200.0];
        let was = v.sheet(p);
        for steps in [1, 1, -4, 40] {
            v.zoom_at(steps, p);
            let now = v.sheet(p);
            assert!((now[0] - was[0]).abs() < 0.01 && (now[1] - was[1]).abs() < 0.01, "{now:?}");
        }
        assert_eq!(v.zoom(), 2.0);
    }

    #[test]
    fn a_fitted_graph_is_all_in_sight() {
        let nodes = [node(1, [-900.0, -40.0], 2, 1), node(2, [600.0, 700.0], 1, 0)];
        let rects: Vec<Rect> = nodes.iter().map(rect).collect();
        let (mut v, size) = (View::default(), [800.0, 600.0]);
        v.look_at(&rects, size);
        let place = Place { corner: [0.0; 2], at: v.at, zoom: v.zoom(), clip: None };
        for r in &rects {
            let (a, b) = (place.to(r.at), place.to([r.at[0] + r.size[0], r.at[1] + r.size[1]]));
            assert!(a.iter().all(|v| *v >= 0.0) && b[0] <= size[0] && b[1] <= size[1], "{a:?} {b:?}");
        }
        assert!(v.zoom() < READABLE, "{}", v.zoom());
        v.keep_words(&rects, size);
        assert_eq!(v.zoom(), READABLE, "its words are kept");
        assert_eq!(v.at[0], rects[0].at[0] - EDGE, "from its left edge");
        v.look_at(&rects[..1], size);
        let whole = v.clone();
        v.keep_words(&rects[..1], size);
        assert_eq!(v, whole, "what fits is not moved");
        assert_eq!(v.zoom(), 1.0, "no nearer than full size");
        v.look_at(&[], size);
        assert_eq!(v.sheet([400.0, 300.0]), [0.0, 0.0]);
    }

    #[test]
    fn tab_goes_along_the_wires() {
        let nodes = [node(1, [400.0, 0.0], 1, 0), node(2, [0.0, 0.0], 0, 1), node(3, [200.0, 0.0], 1, 1)];
        let wires = [wire(end(3, 0, true), end(1, 0, false)), wire(end(2, 0, true), end(3, 0, false))];
        assert_eq!(canvas(&nodes, &wires).order(), [1, 2, 0]);
    }

    #[test]
    fn a_dot_that_takes_several_knows_them_by_where_they_come_from() {
        let nodes = [node(1, [0.0, 0.0], 0, 2), node(2, [300.0, 0.0], 2, 0)];
        let to = end(2, 0, false);
        let wires = [wire(end(1, 0, true), to), wire(end(1, 1, true), to), wire(end(1, 0, true), end(2, 1, false))];
        let c = canvas(&nodes, &wires);
        assert_eq!(wires.each_ref().map(|w| c.known(w)), [end(1, 0, true), end(1, 1, true), end(2, 1, false)]);
        let Hand::Join { from, was, .. } = c.grab(to) else { panic!("a line in hand") };
        assert_eq!((from, was), (to, None), "none of the two comes off: a new one");
    }

    #[test]
    fn material_screen_and_folded_area_nodes_use_their_drawn_widths() {
        let material = node(1, [0.0; 2], 1, 1);
        let screen = Node { screen: true, ..material.clone() };
        let area = Node { icon: Icon::Folder, ..screen.clone() };
        let middle = Node { middle: true, ..screen.clone() };
        assert_eq!(rect(&middle).size[0], MIDDLE_WIDTH);
        assert_eq!(rect(&Node { middle: true, ..area.clone() }).size[0], MIDDLE_WIDTH);
        assert_eq!([&material, &screen, &area].map(|n| rect(n).size[0]), [148.0, 180.0, 196.0]);
        assert_eq!(dot_at(&area, end(1, 0, true)), rect(&area).right());
        let mut opener = area.clone();
        opener.takes[0].now = Now::Menu { slot: MenuSlot::Opener, buttons: None };
        let r = rect(&opener);
        assert_eq!(dot_at(&opener, end(1, 0, false)), [r.size[0] * 0.5, r.size[1]], "its lines do not go behind it");
        assert_eq!(dot_at(&screen, end(1, 0, true))[0], rect(&screen).right()[0]);
    }

    #[test]
    fn a_line_back_to_a_closed_area_comes_up_to_its_foot() {
        let mut area = Node { screen: true, icon: Icon::Folder, ..node(1, [0.0; 2], 1, 1) };
        area.takes[0].now = Now::Menu { slot: MenuSlot::Opener, buttons: None };
        let from = Node { screen: true, ..node(2, [400.0, 200.0], 1, 1) };
        let nodes = [area, from];
        let wires = [wire(end(2, 0, true), end(1, 0, false))];
        let c = canvas(&nodes, &wires);
        let pieces = c.curves(&wires[0]).unwrap();
        let [_, _, near, foot] = pieces[0];
        assert_eq!(foot, dot_at(&nodes[0], end(1, 0, false)));
        assert_eq!(near[0], foot[0], "straight up");
        assert!(near[1] > foot[1], "from below");
    }

    #[test]
    fn a_whole_screens_picture_moves_the_rows_down() {
        let small = Node { picture: Some(None), ..node(1, [0.0, 0.0], 1, 1) };
        let whole = Node { screen: true, ..small.clone() };
        assert_eq!(rect(&whole).size, [180.0, 179.5]);
        assert_eq!(dot_at(&whole, end(1, 0, true)), [180.0, 168.5]);
        let (p, q) = picture_at(&whole, [0.0; 2], 2.0);
        assert_eq!(p, [2.0, 50.0]);
        assert!(((q[0] - p[0]) / (q[1] - p[1]) - 4.0 / 3.0).abs() < 0.001);
        let no_picture = Node { picture: None, ..whole };
        assert_eq!(rect(&no_picture).size, [SCREEN_WIDTH, MenuSlot::CARD]);
        assert_eq!(dot_at(&no_picture, end(1, 0, true))[0], SCREEN_WIDTH);
        assert_eq!(dot_at(&no_picture, end(1, 0, false)), rect(&no_picture).left());
    }

    #[test]
    fn a_broken_line_is_drawn_in_pieces() {
        let pieces = dashes(&[[0.0, 0.0], [10.0, 0.0], [20.0, 0.0]]);
        assert_eq!(pieces, [vec![[0.0, 0.0], [7.0, 0.0]], vec![[12.0, 0.0], [19.0, 0.0]]]);
        assert!(dashes(&[]).is_empty());
    }

    #[test]
    fn a_joined_dot_gives_up_its_wire() {
        let nodes = [node(1, [0.0, 0.0], 0, 1), node(2, [300.0, 0.0], 2, 1), node(3, [600.0, 0.0], 2, 0)];
        let wires = [wire(end(1, 0, true), end(2, 0, false))];
        let joins = |_: End, to: End| if to.row == 1 { Err("no".to_owned()) } else { Ok(()) };
        let c = Canvas { joins: &joins, ..canvas(&nodes, &wires) };
        let Hand::Join { from, was, fits } = c.grab(end(2, 0, false)) else { panic!("a line in hand") };
        assert_eq!((from, was), (end(1, 0, true), Some(end(2, 0, false))));
        assert_eq!(fits, BTreeSet::from([end(2, 0, false), end(3, 0, false)]));
        let Hand::Join { from, was, .. } = c.grab(end(3, 0, false)) else { panic!("a line in hand") };
        assert_eq!((from, was), (end(3, 0, false), None), "a new one");
    }

    #[test]
    fn a_wire_is_found_by_its_piece() {
        let nodes = [node(1, [0.0, 0.0], 0, 1), node(2, [600.0, 0.0], 1, 0)];
        let bends = [[374, 300]];
        let wires = [Wire { bends: &bends, ..wire(end(1, 0, true), end(2, 0, false)) }];
        let c = canvas(&nodes, &wires);
        assert_eq!(c.bend_under([372.0, 301.0], 6.0).map(|b| b.1), Some(0));
        let pieces = c.curves(&wires[0]).unwrap();
        let near_end = pieces[1][3];
        assert_eq!(c.wire_under([near_end[0] - 4.0, near_end[1]], 6.0).map(|w| w.1), Some(1));
        assert!(c.wire_under([374.0, 30.0], 6.0).is_none(), "the bend took it away");
        assert_eq!(c.dot_under([near_end[0] + 3.0, near_end[1]]), Some(end(2, 0, false)));
    }

    #[test]
    fn numbers_are_written_as_the_drawing_has_them() {
        assert_eq!([0.7, 1.0, 3.0, 0.93, 12.25, -0.5].map(number), ["0.70", "1.0", "3.0", "0.93", "12.25", "-0.50"]);
    }
}

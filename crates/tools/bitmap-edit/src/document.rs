//! The picture document: a tree of layers over one size, with undo.
//!
//! A [`Node`] is a layer of pixels, a group of layers or an adjustment, with
//! a name, an opacity, a [`BlendMode`] and whether it shows. The list runs
//! from the bottom of the stack to the top. [`Document::composite`] is the
//! picture they make.
//!
//! # Undo
//!
//! A state is a tree of `Arc`s down to the 256 pixel tiles, so an undo step
//! is the state before the edit and holds only what the edit replaced: the
//! tiles a stroke wrote and the short path to them. An undo puts the same
//! allocations back, which is how the pixels it changed are found
//! ([`Document::take_dirty`]).

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::adjustment::Adjustment;
use crate::blend::{BlendMode, bytes, composite, fractions, luma};
use crate::canvas::{Canvas, check_size};
use crate::carry::{Holds, Moved, Plan};
use crate::error::Error;
use crate::mask::Mask;
use crate::mesh::Stripe;
use crate::painting::Painting;
use crate::rect::Rect;
use crate::relief;
use crate::resample::{resample, resample_part};
use crate::text::Text;

/// Undo steps kept (the oldest drop first).
pub const HISTORY_LIMIT: usize = 256;

/// A layer of a document, for as long as the document lives: never given to
/// another layer, whatever is undone.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct NodeId(pub u32);

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// What a layer holds.
#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Pixels(Canvas),
    Group(Group),
    /// Changes the colour of what is under it in its group, or in the whole
    /// stack when its group passes through.
    Adjustment(Adjustment),
}

/// Layers held together, bottom first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    pub children: Vec<Arc<Node>>,
    /// Its layers blend with what is under the group, as if they were not
    /// grouped (CS4's Pass Through); otherwise they blend with each other
    /// and the result is blended as one layer.
    pub pass_through: bool,
}

/// One layer.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: NodeId,
    pub name: String,
    pub visible: bool,
    /// 0 to 1.
    pub opacity: f32,
    pub blend: BlendMode,
    /// Painting keeps each pixel's alpha (CS4's Lock transparent pixels).
    pub lock_alpha: bool,
    /// It paints the alpha of a picture whose alpha is a channel of its own
    /// ([`Document::set_apart`]): white 255 and black 0, by its luma.
    pub fourth: bool,
    /// Its paint is how far a place stands out, on a picture of bumps: it
    /// leans the directions under it. White stands out and black sinks in.
    pub relief: bool,
    /// What of it shows, on top of its opacity.
    pub mask: Option<LayerMask>,
    /// What a text layer says. Painting on the layer drops it and keeps the
    /// pixels.
    pub text: Option<Text>,
    /// What a stripe laid on a model is, for as long as nobody paints on the
    /// layer.
    pub stripe: Option<Stripe>,
    pub content: Content,
}

/// A layer's mask: the layer shows where it is white.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerMask {
    pub cover: Mask,
    /// Off, the layer shows whole and the mask is kept.
    pub enabled: bool,
}

impl Node {
    fn new(id: NodeId, name: &str, content: Content) -> Node {
        Node {
            id,
            name: name.to_owned(),
            visible: true,
            opacity: 1.0,
            blend: BlendMode::Normal,
            lock_alpha: false,
            fourth: false,
            relief: false,
            mask: None,
            text: None,
            stripe: None,
            content,
        }
    }

    /// Its pixels are pixels only from here on.
    pub(crate) fn is_painted(&mut self) {
        self.text = None;
        self.stripe = None;
    }

    /// Its pixels, when it is a layer of them.
    pub fn canvas(&self) -> Option<&Canvas> {
        match &self.content {
            Content::Pixels(c) => Some(c),
            _ => None,
        }
    }

    /// Its layers; none for a layer that is no group.
    pub fn children(&self) -> &[Arc<Node>] {
        match &self.content {
            Content::Group(g) => &g.children,
            _ => &[],
        }
    }

    /// Its pixels row-major; empty for a layer that has none.
    pub fn rgba(&self) -> Vec<u8> {
        self.canvas().map(Canvas::to_rgba).unwrap_or_default()
    }

    /// Whether `id` is somewhere inside it.
    fn holds(&self, id: NodeId) -> bool {
        self.children().iter().any(|n| n.id == id || n.holds(id))
    }

    /// Where the picture may differ between this layer and `other`, the same
    /// layer in another state.
    fn changed_rect(&self, other: &Node, all: Rect) -> Rect {
        let same = self.id == other.id
            && self.visible == other.visible
            && self.opacity == other.opacity
            && self.fourth == other.fourth
            && self.relief == other.relief
            && self.blend == other.blend;
        if !same {
            return all;
        }
        let mask = match (&self.mask, &other.mask) {
            (None, None) => Rect::default(),
            (Some(a), Some(b)) if a.enabled == b.enabled => a.cover.changed_rect(&b.cover),
            _ => return all,
        };
        let content = match (&self.content, &other.content) {
            (Content::Pixels(a), Content::Pixels(b)) => a.changed_rect(b),
            (Content::Group(a), Content::Group(b)) if a.pass_through == b.pass_through => {
                changed(&a.children, &b.children, all)
            }
            (Content::Adjustment(a), Content::Adjustment(b)) if a == b => Rect::default(),
            _ => all,
        };
        mask.union(content)
    }

    fn count_into(&self, into: &mut BTreeMap<usize, usize>) {
        if let Content::Pixels(c) = &self.content {
            c.count_into(into);
        }
        if let Some(m) = &self.mask {
            m.cover.count_into(into);
        }
        for n in self.children() {
            n.count_into(into);
        }
    }
}

fn changed(a: &[Arc<Node>], b: &[Arc<Node>], all: Rect) -> Rect {
    if a.len() != b.len() {
        return all;
    }
    a.iter()
        .zip(b)
        .filter(|(a, b)| !Arc::ptr_eq(a, b))
        .fold(Rect::default(), |r, (a, b)| r.union(a.changed_rect(b, all)))
}

/// Where a layer goes in the stack.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// Over everything.
    #[default]
    Top,
    /// Under everything.
    Bottom,
    /// Just over a layer, in its group.
    Above(NodeId),
    /// Just under a layer, in its group.
    Below(NodeId),
    /// On top inside a group.
    Into(NodeId),
}

impl Place {
    fn id(self) -> Option<NodeId> {
        match self {
            Place::Top | Place::Bottom => None,
            Place::Above(id) | Place::Below(id) | Place::Into(id) => Some(id),
        }
    }
}

/// One change to how a layer sits in the picture.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Name(String),
    Visible(bool),
    Opacity(f32),
    Blend(BlendMode),
    LockAlpha(bool),
    /// Whether it paints the picture's own alpha.
    Fourth(bool),
    /// Whether it is pressed into a picture of bumps. A layer of pixels'.
    Relief(bool),
    /// A group's.
    PassThrough(bool),
    /// An adjustment layer's.
    Adjustment(Adjustment),
}

/// Everything an undo step puts back.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct State {
    pub width: u32,
    pub height: u32,
    pub nodes: Vec<Arc<Node>>,
    pub format: String,
    /// The alpha is a channel of its own, not how clear a pixel is.
    pub apart: bool,
    pub selection: Option<Arc<Mask>>,
}

impl State {
    /// `r` (inside the picture) as the layers show it.
    fn draw(&self, r: Rect) -> Vec<u8> {
        if self.apart {
            draw_apart(&self.nodes, r)
        } else {
            draw(&self.nodes, r)
        }
    }

    fn canvas(&self) -> Result<Canvas, Error> {
        canvas_of(self.width, self.height, |r| self.draw(r))
    }

    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.width, self.height)
    }

    /// Where the picture may differ from `other`'s.
    fn changed_rect(&self, other: &State) -> Rect {
        let same = (self.width, self.height) == (other.width, other.height);
        if !same || self.apart != other.apart {
            return self.bounds();
        }
        changed(&self.nodes, &other.nodes, self.bounds())
    }

    fn count_into(&self, into: &mut BTreeMap<usize, usize>) {
        if let Some(m) = &self.selection {
            m.count_into(into);
        }
        for n in &self.nodes {
            n.count_into(into);
        }
    }
}

pub(crate) fn find(nodes: &[Arc<Node>], id: NodeId) -> Option<&Arc<Node>> {
    nodes.iter().find_map(|n| {
        if n.id == id {
            Some(n)
        } else {
            find(n.children(), id)
        }
    })
}

/// The layer to write to, unshared from every other state on the way.
pub(crate) fn find_mut(nodes: &mut [Arc<Node>], id: NodeId) -> Option<&mut Node> {
    let i = nodes.iter().position(|n| n.id == id || n.holds(id))?;
    let n = Arc::make_mut(&mut nodes[i]);
    if n.id == id {
        return Some(n);
    }
    match &mut n.content {
        Content::Group(g) => find_mut(&mut g.children, id),
        _ => None,
    }
}

/// The list `id` is in and its index there.
fn siblings(nodes: &mut Vec<Arc<Node>>, id: NodeId) -> Option<(&mut Vec<Arc<Node>>, usize)> {
    let i = nodes.iter().position(|n| n.id == id || n.holds(id))?;
    if nodes[i].id == id {
        return Some((nodes, i));
    }
    match &mut Arc::make_mut(&mut nodes[i]).content {
        Content::Group(g) => siblings(&mut g.children, id),
        _ => None,
    }
}

fn insert(nodes: &mut Vec<Arc<Node>>, place: Place, node: Arc<Node>) -> Result<(), Error> {
    match place {
        Place::Top => nodes.push(node),
        Place::Bottom => nodes.insert(0, node),
        Place::Above(id) => {
            let (list, i) = siblings(nodes, id).ok_or(Error::NoNode(id))?;
            list.insert(i + 1, node);
        }
        Place::Below(id) => {
            let (list, i) = siblings(nodes, id).ok_or(Error::NoNode(id))?;
            list.insert(i, node);
        }
        Place::Into(id) => match &mut find_mut(nodes, id).ok_or(Error::NoNode(id))?.content {
            Content::Group(g) => g.children.push(node),
            _ => return Err(Error::Params(format!("layer {id} is no group"))),
        },
    }
    Ok(())
}

fn take(nodes: &mut Vec<Arc<Node>>, id: NodeId) -> Result<Arc<Node>, Error> {
    let (list, i) = siblings(nodes, id).ok_or(Error::NoNode(id))?;
    Ok(list.remove(i))
}

/// Draws `nodes` over `out`, the pixels of `r` (inside the picture).
pub(crate) fn render(nodes: &[Arc<Node>], r: Rect, out: &mut [[f32; 4]]) {
    let at = |i: usize| (r.x + i as u32 % r.w, r.y + i as u32 / r.w);
    for n in nodes {
        if !n.visible || n.opacity <= 0.0 {
            continue;
        }
        let mask = n
            .mask
            .as_ref()
            .filter(|m| m.enabled)
            .map(|m| m.cover.read_rect(r).1);
        let cover = |i: usize| match &mask {
            Some(m) => n.opacity * f32::from(m[i]) / 255.0,
            None => n.opacity,
        };
        match &n.content {
            Content::Pixels(c) if n.relief => relief::press(n, c, r, out),
            Content::Pixels(c) => {
                let (_, px) = c.read_rect(r);
                for (i, p) in px.chunks_exact(4).enumerate() {
                    if p[3] > 0 {
                        let src = fractions([p[0], p[1], p[2], p[3]]);
                        out[i] = composite(n.blend, out[i], src, cover(i), at(i));
                    }
                }
            }
            Content::Adjustment(a) => {
                let a = a.prepare();
                for (i, o) in out.iter_mut().enumerate() {
                    if o[3] <= 0.0 {
                        continue;
                    }
                    let c = a.apply([o[0], o[1], o[2]]);
                    // Over an opaque pixel, then the pixel's own alpha back.
                    let done = composite(
                        n.blend,
                        [o[0], o[1], o[2], 1.0],
                        [c[0], c[1], c[2], 1.0],
                        cover(i),
                        at(i),
                    );
                    *o = [done[0], done[1], done[2], o[3]];
                }
            }
            Content::Group(g) if g.pass_through => {
                let before = out.to_vec();
                render(&g.children, r, out);
                for (i, o) in out.iter_mut().enumerate() {
                    *o = part_way(before[i], *o, cover(i));
                }
            }
            Content::Group(g) => {
                let mut inner = vec![[0.0f32; 4]; out.len()];
                render(&g.children, r, &mut inner);
                for (i, p) in inner.into_iter().enumerate() {
                    out[i] = composite(n.blend, out[i], p, cover(i), at(i));
                }
            }
        }
    }
}

/// From `a` to `b` by `t`, colour weighted by alpha.
pub(crate) fn part_way(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    if t >= 1.0 || a == b {
        return b;
    }
    if t <= 0.0 {
        return a;
    }
    let (wa, wb) = (a[3] * (1.0 - t), b[3] * t);
    let alpha = wa + wb;
    if alpha <= 0.0 {
        return b;
    }
    let mut out = [0.0, 0.0, 0.0, alpha];
    for c in 0..3 {
        out[c] = (a[c] * wa + b[c] * wb) / alpha;
    }
    out
}

/// `nodes` drawn over nothing, as RGBA8 of `r` (inside the picture).
pub(crate) fn draw(nodes: &[Arc<Node>], r: Rect) -> Vec<u8> {
    let mut out = vec![[0.0f32; 4]; r.w as usize * r.h as usize];
    render(nodes, r, &mut out);
    out.into_iter().flat_map(bytes).collect()
}

/// As [`draw`], for a picture whose alpha is a channel of its own: every
/// pixel of the lowest layer is whole, what lies over it hides none of its
/// alpha, and the alpha is what the layers that are the fourth make of it.
fn draw_apart(nodes: &[Arc<Node>], r: Rect) -> Vec<u8> {
    let Some((base, over)) = nodes.split_first() else {
        return draw(nodes, r);
    };
    let Some(under) = base.canvas() else {
        return draw(nodes, r);
    };
    let (_, px) = under.read_rect(r);
    let shown = f32::from(u8::from(base.visible));
    let start = |p: &[u8]| fractions([p[0], p[1], p[2], p[3]]);
    let mut out: Vec<[f32; 4]> = px
        .chunks_exact(4)
        .map(|p| {
            let [r, g, b, _] = start(p);
            [r, g, b, shown]
        })
        .collect();
    let (fourth, colour): (Vec<_>, Vec<_>) = over.iter().cloned().partition(|n| n.fourth);
    render(&colour, r, &mut out);
    let mut alpha: Vec<[f32; 4]> = px
        .chunks_exact(4)
        .map(|p| {
            let a = start(p)[3];
            [a, a, a, 1.0]
        })
        .collect();
    render(&fourth, r, &mut alpha);
    for (o, a) in out.iter_mut().zip(&alpha) {
        o[3] = luma([a[0], a[1], a[2]]);
    }
    out.into_iter().flat_map(bytes).collect()
}

/// `nodes` drawn over nothing on a canvas of their size.
fn draw_canvas(nodes: &[Arc<Node>], width: u32, height: u32) -> Result<Canvas, Error> {
    canvas_of(width, height, |r| draw(nodes, r))
}

fn canvas_of(width: u32, height: u32, draw: impl Fn(Rect) -> Vec<u8>) -> Result<Canvas, Error> {
    let mut c = Canvas::new(width, height, [0; 4])?;
    for (tx, ty) in c.tiles_in(c.bounds()) {
        let r = c.tile_rect(tx, ty);
        c.write_changed(r, &draw(r))?;
    }
    Ok(c)
}

/// What an undo step was.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    /// Pixels of a layer.
    Pixels,
    /// The layers, their settings and masks, the size or the format.
    Structure,
    /// What is selected.
    Selection,
}

#[derive(Clone, Debug)]
struct Step {
    kind: StepKind,
    state: State,
}

/// A picture made of layers.
#[derive(Clone, Debug)]
pub struct Document {
    pub(crate) state: State,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// How many steps were undoable at the last save or open; `None` when
    /// no undo or redo leads back to that state.
    saved: Option<usize>,
    next: u32,
    rev: u64,
    made: u64,
    /// The step the next one is to be one with, by [`Document::steps_made`].
    joins: Option<u64>,
    dirty: Rect,
    /// It is a picture of bumps ([`Document::set_reliefs`]).
    reliefs: bool,
    /// Whether what the next stroke covers is kept, and what the last one
    /// did.
    pub(crate) keeps: bool,
    pub(crate) covered: Option<Mask>,
    /// What the next stroke stays inside.
    pub(crate) within: Option<Mask>,
    pub(crate) active: Option<Box<Painting>>,
}

impl Document {
    /// A picture with no layers.
    pub fn new(width: u32, height: u32) -> Result<Document, Error> {
        check_size(width, height)?;
        Ok(Document {
            state: State {
                width,
                height,
                nodes: Vec::new(),
                format: String::new(),
                apart: false,
                selection: None,
            },
            undo: Vec::new(),
            redo: Vec::new(),
            saved: Some(0),
            next: 1,
            rev: 0,
            made: 0,
            joins: None,
            dirty: Rect::default(),
            reliefs: false,
            keeps: false,
            covered: None,
            within: None,
            active: None,
        })
    }

    /// A picture with the one layer `name`, holding `canvas`, as opened.
    pub fn open(name: &str, canvas: Canvas) -> Document {
        let id = NodeId(1);
        Document {
            state: State {
                width: canvas.width(),
                height: canvas.height(),
                nodes: vec![Arc::new(Node::new(id, name, Content::Pixels(canvas)))],
                format: String::new(),
                apart: false,
                selection: None,
            },
            undo: Vec::new(),
            redo: Vec::new(),
            saved: Some(0),
            next: 2,
            rev: 0,
            made: 0,
            joins: None,
            dirty: Rect::default(),
            reliefs: false,
            keeps: false,
            covered: None,
            within: None,
            active: None,
        }
    }

    pub fn width(&self) -> u32 {
        self.state.width
    }

    pub fn height(&self) -> u32 {
        self.state.height
    }

    pub fn bounds(&self) -> Rect {
        self.state.bounds()
    }

    /// The layers, bottom first; a group holds its own.
    pub fn nodes(&self) -> &[Arc<Node>] {
        &self.state.nodes
    }

    pub fn node(&self, id: NodeId) -> Option<&Node> {
        find(&self.state.nodes, id).map(|n| &**n)
    }

    /// The format the picture is written in, by the name its owner gives
    /// it; the document only keeps it with the rest of the state.
    pub fn format(&self) -> &str {
        &self.state.format
    }

    /// Changes with every edit, undo and redo.
    pub fn rev(&self) -> u64 {
        self.rev
    }

    // ---- the picture -------------------------------------------------------

    /// `r` (clipped to the picture) of the layers drawn over each other.
    pub fn composite_rect(&self, r: Rect) -> (Rect, Vec<u8>) {
        let r = r.intersect(self.bounds());
        if r.is_empty() {
            return (r, Vec::new());
        }
        (r, self.state.draw(r))
    }

    /// As [`Document::composite_rect`], with [`Document::composite_kept`]'s
    /// colours.
    pub fn kept_rect(&self, r: Rect) -> (Rect, Vec<u8>) {
        let (r, mut px) = self.composite_rect(r);
        if let Some(c) = self.under() {
            keep_colour(&mut px, &c.read_rect(r).1);
        }
        (r, px)
    }

    /// The picture on a canvas.
    pub fn composite_canvas(&self) -> Result<Canvas, Error> {
        self.state.canvas()
    }

    /// The picture, row-major RGBA8.
    pub fn composite(&self) -> Vec<u8> {
        // The size was checked when the document was made.
        self.composite_canvas()
            .map(|c| c.to_rgba())
            .unwrap_or_default()
    }

    /// As [`Document::composite`], but a clear pixel has the colour the lowest
    /// layer shown has there, where the composite has none. For a texture
    /// whose alpha is a mask of its own: the game shows what is under a 0.
    pub fn composite_kept(&self) -> Vec<u8> {
        let mut out = self.composite();
        if let Some(c) = self.under() {
            keep_colour(&mut out, &c.to_rgba());
        }
        out
    }

    /// Where a clear pixel has its colour from. An alpha of its own makes no
    /// pixel clear.
    fn under(&self) -> Option<&Canvas> {
        lowest(&self.state.nodes).filter(|_| !self.state.apart)
    }

    /// The colour the picture shows at a pixel.
    pub fn pick(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        let (_, px) = self.composite_rect(Rect::new(x, y, 1, 1));
        px.first_chunk::<4>().copied()
    }

    // ---- history -------------------------------------------------------------

    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    /// How many undo steps were ever made: one more means the last call
    /// made one, also when the oldest was dropped for it.
    pub fn steps_made(&self) -> u64 {
        self.made
    }

    pub fn redo_len(&self) -> usize {
        self.redo.len()
    }

    /// What each step Undo (`undo`), or Redo, takes was, the next one first.
    pub fn steps(&self, undo: bool) -> impl Iterator<Item = StepKind> {
        let stack = if undo { &self.undo } else { &self.redo };
        stack.iter().rev().map(|step| step.kind)
    }

    /// Whether the state differs from the last save or open.
    pub fn is_edited(&self) -> bool {
        self.saved != Some(self.undo.len())
    }

    /// Records the save point; undo and redo stay.
    pub fn mark_saved(&mut self) {
        self.saved = Some(self.undo.len());
    }

    /// Nothing holds this state yet: a picture that was never saved.
    pub fn mark_unsaved(&mut self) {
        self.saved = None;
    }

    /// Forgets every undo and redo step: the state now is the one opened.
    pub fn forget_history(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.saved = Some(0);
        self.rev = 0;
    }

    /// Where the picture changed since the last call: what a view draws
    /// again.
    pub fn take_dirty(&mut self) -> Rect {
        std::mem::take(&mut self.dirty)
    }

    /// The bytes of pixels the undo and redo steps hold that the state now
    /// does not: what the history costs.
    pub fn history_bytes(&self) -> usize {
        let (mut now, mut all) = (BTreeMap::new(), BTreeMap::new());
        self.state.count_into(&mut now);
        for s in self.undo.iter().chain(&self.redo) {
            s.state.count_into(&mut all);
        }
        all.iter()
            .filter(|(at, _)| !now.contains_key(at))
            .map(|(_, n)| n)
            .sum()
    }

    pub(crate) fn note(&mut self, r: Rect) {
        self.rev += 1;
        // Relief leans the pixels beside it too.
        let mut pressed = false;
        walk(&self.state.nodes, &mut |n| pressed |= n.relief);
        let r = r.expand(u32::from(pressed)).intersect(self.bounds());
        self.dirty = self.dirty.union(r);
    }

    /// Records `before` as an undo step under the state now.
    pub(crate) fn push(&mut self, kind: StepKind, before: State) {
        if self.saved.is_some_and(|at| at > self.undo.len()) {
            self.saved = None;
        }
        self.redo.clear();
        self.made += 1;
        self.undo.push(Step {
            kind,
            state: before,
        });
        if self.undo.len() > HISTORY_LIMIT {
            self.undo.remove(0);
            self.saved = self.saved.and_then(|at| at.checked_sub(1));
        }
    }

    /// Performs `f` on a copy of the state and makes it the state: one undo
    /// step, all or nothing. An `f` that says nothing changed (`None`) is no
    /// step.
    pub(crate) fn edit<T>(
        &mut self,
        kind: StepKind,
        f: impl FnOnce(&mut State) -> Result<Option<T>, Error>,
    ) -> Result<Option<T>, Error> {
        if self.active.is_some() {
            return Err(Error::Busy);
        }
        let mut next = self.state.clone();
        let Some(out) = f(&mut next)? else {
            return Ok(None);
        };
        let r = next.changed_rect(&self.state);
        let before = std::mem::replace(&mut self.state, next);
        self.push(kind, before);
        self.note(r);
        Ok(Some(out))
    }

    /// The steps `f` makes are one step, undone and made again together. When
    /// `f` fails the picture is as it was.
    pub fn as_one<T>(
        &mut self,
        f: impl FnOnce(&mut Document) -> Result<T, Error>,
    ) -> Result<T, Error> {
        if self.active.is_some() {
            return Err(Error::Busy);
        }
        let before = self.state.clone();
        let (undo, redo) = (
            std::mem::take(&mut self.undo),
            std::mem::take(&mut self.redo),
        );
        let (saved, made) = (self.saved, self.made);
        let done = f(self);
        // A stroke `f` left open is none of its steps.
        self.cancel_stroke();
        let kind = self.undo.first().map(|s| s.kind);
        (self.undo, self.redo, self.saved, self.made) = (undo, redo, saved, made);
        match (&done, kind) {
            (Err(_), Some(_)) => {
                let r = before.changed_rect(&self.state);
                self.state = before;
                self.note(r);
            }
            (Ok(_), Some(kind)) => self.push(kind, before),
            (_, None) => {}
        }
        done
    }

    /// The step made last is only the start of what is being done (a layer
    /// for the stroke that comes): the next one can be joined to it
    /// ([`Document::join`]).
    pub fn joins_next(&mut self) {
        self.joins = Some(self.made);
    }

    /// Whether the last step came right after the one that
    /// [`Document::joins_next`] was said of.
    pub fn can_join(&self) -> bool {
        self.undo.len() > 1 && self.joins.is_some_and(|at| self.made == at + 1)
    }

    /// Makes the last two steps one, where [`Document::can_join`] says so.
    /// Whether it did.
    pub fn join(&mut self) -> bool {
        if !self.can_join() {
            return false;
        }
        self.joins = None;
        let last = self.undo.pop();
        if self.saved == Some(self.undo.len()) {
            // The state between the two is gone.
            self.saved = None;
        } else if self.saved == Some(self.undo.len() + 1) {
            self.saved = Some(self.undo.len());
        }
        if let (Some(last), Some(first)) = (last, self.undo.last_mut()) {
            first.kind = last.kind;
        }
        true
    }

    /// Undoes the last step; what it was, or `None` with nothing to undo or
    /// a stroke in progress.
    pub fn undo(&mut self) -> Option<StepKind> {
        if self.active.is_some() {
            return None;
        }
        self.joins = None;
        let step = self.undo.pop()?;
        let (kind, state) = (step.kind, self.put_back(step.state));
        self.redo.push(Step { kind, state });
        Some(kind)
    }

    pub fn redo(&mut self) -> Option<StepKind> {
        if self.active.is_some() {
            return None;
        }
        self.joins = None;
        let step = self.redo.pop()?;
        let (kind, state) = (step.kind, self.put_back(step.state));
        self.undo.push(Step { kind, state });
        Some(kind)
    }

    fn put_back(&mut self, state: State) -> State {
        let now = std::mem::replace(&mut self.state, state);
        self.note(self.state.changed_rect(&now));
        now
    }

    // ---- layers --------------------------------------------------------------

    fn fresh(&mut self) -> NodeId {
        let id = NodeId(self.next);
        self.next += 1;
        id
    }

    pub(crate) fn add(
        &mut self,
        name: &str,
        content: Content,
        place: Place,
    ) -> Result<NodeId, Error> {
        self.add_with(name, content, place, |_| {})
    }

    pub(crate) fn add_with(
        &mut self,
        name: &str,
        content: Content,
        place: Place,
        made: impl FnOnce(&mut Node),
    ) -> Result<NodeId, Error> {
        let id = self.fresh();
        let mut node = Node::new(id, name, content);
        node.relief = self.reliefs && node.canvas().is_some();
        made(&mut node);
        let node = Arc::new(node);
        self.edit(StepKind::Structure, |s| {
            insert(&mut s.nodes, place, node)?;
            Ok(Some(()))
        })?;
        Ok(id)
    }

    /// A clear layer.
    pub fn add_layer(&mut self, name: &str, place: Place) -> Result<NodeId, Error> {
        let c = Canvas::new(self.width(), self.height(), [0; 4])?;
        self.add(name, Content::Pixels(c), place)
    }

    /// A layer of the picture's size holding `rgba` (`width * height`),
    /// resampled when that is another size. On a picture of bumps it is
    /// relief when it is all grey, and directions otherwise.
    pub fn add_pixels(
        &mut self,
        name: &str,
        width: u32,
        height: u32,
        rgba: &[u8],
        place: Place,
    ) -> Result<NodeId, Error> {
        let data = resample(rgba, width, height, self.width(), self.height())?;
        let c = Canvas::from_rgba(self.width(), self.height(), &data)?;
        self.add_with(name, Content::Pixels(c), place, |n| {
            n.relief = n.relief && relief::is_grey(&data);
        })
    }

    pub fn add_adjustment(
        &mut self,
        name: &str,
        adjustment: Adjustment,
        place: Place,
    ) -> Result<NodeId, Error> {
        adjustment.validate()?;
        self.add(name, Content::Adjustment(adjustment), place)
    }

    /// An empty group that passes through, as CS4 makes one.
    pub fn add_group(&mut self, name: &str, place: Place) -> Result<NodeId, Error> {
        let g = Group {
            children: Vec::new(),
            pass_through: true,
        };
        self.add(name, Content::Group(g), place)
    }

    /// Puts `ids` in a new group where the topmost of them is, in the order
    /// they have in the stack.
    pub fn group(&mut self, name: &str, ids: &[NodeId]) -> Result<NodeId, Error> {
        let mut order = Vec::new();
        walk(&self.state.nodes, &mut |n| order.push(n.id));
        for id in ids {
            if !order.contains(id) {
                return Err(Error::NoNode(*id));
            }
        }
        // A layer inside a group that is taken comes with its group.
        let ids: Vec<NodeId> = order
            .into_iter()
            .filter(|id| ids.contains(id))
            .filter(|id| {
                !ids.iter()
                    .any(|g| self.node(*g).is_some_and(|g| g.holds(*id)))
            })
            .collect();
        let Some(&top) = ids.last() else {
            return Err(Error::Params("a group of no layers".to_owned()));
        };
        let group = self.fresh();
        self.edit(StepKind::Structure, |s| {
            let empty = Node::new(
                group,
                name,
                Content::Group(Group {
                    children: Vec::new(),
                    pass_through: true,
                }),
            );
            insert(&mut s.nodes, Place::Above(top), Arc::new(empty))?;
            for id in &ids {
                let n = take(&mut s.nodes, *id)?;
                insert(&mut s.nodes, Place::Into(group), n)?;
            }
            Ok(Some(()))
        })?;
        Ok(group)
    }

    /// Takes a group away and leaves its layers where it was.
    pub fn ungroup(&mut self, id: NodeId) -> Result<(), Error> {
        self.edit(StepKind::Structure, |s| {
            let (list, i) = siblings(&mut s.nodes, id).ok_or(Error::NoNode(id))?;
            let Content::Group(g) = &list[i].content else {
                return Err(Error::Params(format!("layer {id} is no group")));
            };
            let children = g.children.clone();
            drop(list.splice(i..=i, children));
            Ok(Some(()))
        })?;
        Ok(())
    }

    /// Takes a layer away, with what it holds.
    pub fn remove(&mut self, id: NodeId) -> Result<(), Error> {
        self.edit(StepKind::Structure, |s| {
            take(&mut s.nodes, id)?;
            Ok(Some(()))
        })?;
        Ok(())
    }

    /// Moves a layer in the stack.
    pub fn move_layer(&mut self, id: NodeId, place: Place) -> Result<(), Error> {
        let node = self.node(id).ok_or(Error::NoNode(id))?;
        if let Some(to) = place.id()
            && (to == id || node.holds(to))
        {
            return Err(Error::Params("a layer cannot go inside itself".to_owned()));
        }
        self.edit(StepKind::Structure, |s| {
            let n = take(&mut s.nodes, id)?;
            insert(&mut s.nodes, place, n)?;
            Ok(Some(()))
        })?;
        Ok(())
    }

    /// A copy of a layer just over it, sharing its pixels until one of the
    /// two is painted.
    pub fn duplicate(&mut self, id: NodeId) -> Result<NodeId, Error> {
        let node = self.node(id).ok_or(Error::NoNode(id))?.clone();
        let mut copy = self.renumber(node);
        copy.name = format!("{} copy", copy.name);
        let new = copy.id;
        self.edit(StepKind::Structure, |s| {
            insert(&mut s.nodes, Place::Above(id), Arc::new(copy))?;
            Ok(Some(()))
        })?;
        Ok(new)
    }

    fn renumber(&mut self, mut node: Node) -> Node {
        node.id = self.fresh();
        if let Content::Group(g) = &mut node.content {
            for n in &mut g.children {
                let copy = self.renumber(Node::clone(n));
                *n = Arc::new(copy);
            }
        }
        node
    }

    /// Changes one thing about a layer. Setting what is set is no step.
    pub fn set(&mut self, id: NodeId, change: Change) -> Result<(), Error> {
        match &change {
            Change::Opacity(o) if !(o.is_finite() && (0.0..=1.0).contains(o)) => {
                return Err(Error::Params(format!("opacity {o} is not in 0 to 1")));
            }
            Change::Adjustment(a) => a.validate()?,
            _ => {}
        }
        let node = self.node(id).ok_or(Error::NoNode(id))?;
        let same = match (&change, &node.content) {
            (Change::Name(v), _) => *v == node.name,
            (Change::Visible(v), _) => *v == node.visible,
            (Change::Opacity(v), _) => *v == node.opacity,
            (Change::Blend(v), _) => *v == node.blend,
            (Change::LockAlpha(v), _) => *v == node.lock_alpha,
            (Change::Fourth(v), _) => *v == node.fourth,
            (Change::Relief(v), Content::Pixels(_)) => *v == node.relief,
            (Change::Relief(_), _) => {
                return Err(Error::Params(format!("layer {id} holds no pixels")));
            }
            (Change::PassThrough(v), Content::Group(g)) => *v == g.pass_through,
            (Change::Adjustment(v), Content::Adjustment(a)) => v == a,
            (Change::PassThrough(_), _) => {
                return Err(Error::Params(format!("layer {id} is no group")));
            }
            (Change::Adjustment(_), _) => {
                return Err(Error::Params(format!("layer {id} is no adjustment")));
            }
        };
        if same {
            return Ok(());
        }
        self.edit(StepKind::Structure, |s| {
            let n = find_mut(&mut s.nodes, id).ok_or(Error::NoNode(id))?;
            match (change, &mut n.content) {
                (Change::Name(v), _) => n.name = v,
                (Change::Visible(v), _) => n.visible = v,
                (Change::Opacity(v), _) => n.opacity = v,
                (Change::Blend(v), _) => n.blend = v,
                (Change::LockAlpha(v), _) => n.lock_alpha = v,
                // It is one or the other.
                (Change::Fourth(v), _) => (n.fourth, n.relief) = (v, n.relief && !v),
                (Change::Relief(v), _) => (n.relief, n.fourth) = (v, n.fourth && !v),
                (Change::PassThrough(v), Content::Group(g)) => g.pass_through = v,
                (Change::Adjustment(v), Content::Adjustment(a)) => *a = v,
                // Refused above.
                (Change::PassThrough(_) | Change::Adjustment(_), _) => {}
            }
            Ok(Some(()))
        })?;
        Ok(())
    }

    /// Draws a layer into the layer of pixels just under it, which keeps its
    /// name and blend mode and becomes opaque in the stack.
    pub fn merge_down(&mut self, id: NodeId) -> Result<(), Error> {
        let (w, h) = (self.width(), self.height());
        self.edit(StepKind::Structure, |s| {
            let apart = s.apart;
            let lowest = s.nodes.get(1).is_some_and(|n| n.id == id);
            let (list, i) = siblings(&mut s.nodes, id).ok_or(Error::NoNode(id))?;
            if i == 0 || list[i - 1].canvas().is_none() {
                return Err(Error::Params(format!(
                    "there is no layer of pixels under {id} to merge into"
                )));
            }
            let mut under = Node::clone(&list[i - 1]);
            let blend = std::mem::take(&mut under.blend);
            let pair = [Arc::new(under.clone()), Arc::clone(&list[i])];
            if !lowest {
                relief::apart(&pair[0], &pair[1])?;
            }
            under.content = Content::Pixels(if pair[0].relief {
                canvas_of(w, h, |r| relief::join(&pair[0], &pair[1], r))?
            } else if apart && i == 1 {
                canvas_of(w, h, |r| draw_apart(&pair, r))?
            } else if apart && pair[0].fourth != pair[1].fourth {
                return Err(Error::Params(format!(
                    "one of {id} and the layer under it paints the alpha and the other does not"
                )));
            } else {
                draw_canvas(&pair, w, h)?
            });
            under.blend = blend;
            under.opacity = 1.0;
            under.mask = None;
            under.is_painted();
            under.visible = true;
            drop(list.splice(i - 1..=i, [Arc::new(under)]));
            Ok(Some(()))
        })?;
        Ok(())
    }

    /// Draws every layer into one, `name`.
    pub fn flatten(&mut self, name: &str) -> Result<NodeId, Error> {
        let c = self.composite_canvas()?;
        let id = self.fresh();
        self.edit(StepKind::Structure, |s| {
            s.nodes = vec![Arc::new(Node::new(id, name, Content::Pixels(c)))];
            Ok(Some(()))
        })?;
        Ok(id)
    }

    // ---- the whole picture -----------------------------------------------------

    /// Resamples every layer to `width` by `height`.
    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), Error> {
        self.resize_with(width, height, None)
    }

    /// Makes the picture the size of `rgba` (`width * height`): layer `id`
    /// becomes those pixels and every other layer is resampled to them.
    pub fn replace_and_resize(
        &mut self,
        id: NodeId,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), Error> {
        if self.node(id).ok_or(Error::NoNode(id))?.canvas().is_none() {
            return Err(Error::Params(format!("layer {id} holds no pixels")));
        }
        let c = Canvas::from_rgba(width, height, rgba)?;
        self.resize_with(width, height, Some((id, c)))
    }

    /// Has layer `id` be `rgba` (`width * height`), and the picture that
    /// size, now and in every step there is to undo and to make again: what
    /// the others are painted over is another picture. The other layers are
    /// resampled when the size is another. It is no step.
    pub fn put_under(
        &mut self,
        id: NodeId,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), Error> {
        if self.active.is_some() {
            return Err(Error::Busy);
        }
        if self.node(id).ok_or(Error::NoNode(id))?.canvas().is_none() {
            return Err(Error::Params(format!("layer {id} holds no pixels")));
        }
        check_size(width, height)?;
        let put = (id, Canvas::from_rgba(width, height, rgba)?);
        // What the steps share they share after it too.
        let mut nodes: BTreeMap<*const Node, Arc<Node>> = BTreeMap::new();
        let mut masks: BTreeMap<*const Mask, Arc<Mask>> = BTreeMap::new();
        let mut remade = |s: &State| -> Result<State, Error> {
            let same = (s.width, s.height) == (width, height);
            let mut next = s.clone();
            let mut apart = s.apart;
            for n in &mut next.nodes {
                let at = Arc::as_ptr(n);
                if let Some(made) = nodes.get(&at) {
                    *n = made.clone();
                } else if n.id == id || !same {
                    let mut made = Node::clone(n);
                    if !same {
                        scale(&mut made, width, height, Some(&put), apart)?;
                    } else if let Content::Pixels(c) = &mut made.content {
                        *c = put.1.clone();
                    }
                    let made = Arc::new(made);
                    nodes.insert(at, made.clone());
                    *n = made;
                }
                apart = false;
            }
            if let Some(m) = next.selection.as_mut().filter(|_| !same) {
                let at = Arc::as_ptr(m);
                let made = match masks.get(&at) {
                    Some(made) => made.clone(),
                    None => Arc::new(m.resized(width, height)?),
                };
                masks.insert(at, made.clone());
                *m = made;
            }
            (next.width, next.height) = (width, height);
            Ok(next)
        };
        let state = remade(&self.state)?;
        let mut again = |steps: &[Step]| -> Result<Vec<Step>, Error> {
            let each = steps.iter().map(|s| {
                let state = remade(&s.state)?;
                Ok(Step {
                    kind: s.kind,
                    state,
                })
            });
            each.collect()
        };
        let (undo, redo) = (again(&self.undo)?, again(&self.redo)?);
        let was = std::mem::replace(&mut self.state, state);
        (self.undo, self.redo) = (undo, redo);
        self.note(self.state.changed_rect(&was));
        Ok(())
    }

    fn resize_with(
        &mut self,
        width: u32,
        height: u32,
        put: Option<(NodeId, Canvas)>,
    ) -> Result<(), Error> {
        check_size(width, height)?;
        if put.is_none() && (width, height) == (self.width(), self.height()) {
            return Ok(());
        }
        self.edit(StepKind::Structure, |s| {
            let mut apart = s.apart;
            for n in &mut s.nodes {
                scale(Arc::make_mut(n), width, height, put.as_ref(), apart)?;
                // The layers over the lowest have an alpha that says how
                // clear they are.
                apart = false;
            }
            if let Some(m) = &mut s.selection {
                *m = Arc::new(m.resized(width, height)?);
            }
            (s.width, s.height) = (width, height);
            Ok(Some(()))
        })?;
        Ok(())
    }

    /// Takes the paint of `moved` faces along to where they lie now, in every
    /// layer and mask, as one step: each keeps what is its own, and the
    /// picture they make goes with the faces. `stay` are the other faces that
    /// show the picture and `room` the rings of pixels round what moved, as
    /// for [`crate::carry::carry`]; `holds` is what the picture is. Answers
    /// how many pixels of what moved lie on other faces, which keep theirs.
    pub fn carry(
        &mut self,
        moved: &[Moved],
        stay: &[[[f32; 2]; 3]],
        room: u32,
        holds: Holds,
    ) -> Result<usize, Error> {
        let plan = Plan::new(self.width(), self.height(), moved, stay, room)?;
        self.edit(StepKind::Pixels, |s| {
            let (mut apart, mut any) = (s.apart, false);
            for n in &mut s.nodes {
                any |= take_along(n, &plan, holds, apart)?;
                apart = false;
            }
            Ok(any.then_some(()))
        })?;
        Ok(plan.kept)
    }

    /// Has the picture be as `other`, a copy of it that was changed since,
    /// as one step. No step when they are the same.
    pub fn become_as(&mut self, other: Document) -> Result<(), Error> {
        let next = self.next.max(other.next);
        self.edit(StepKind::Pixels, |s| {
            if *s == other.state {
                return Ok(None);
            }
            *s = other.state;
            Ok(Some(()))
        })?;
        self.next = next;
        Ok(())
    }

    /// The format the picture is written in. Setting what is set is no step.
    pub fn set_format(&mut self, format: &str) {
        if format == self.state.format {
            return;
        }
        // The edit refuses nothing.
        let _ = self.edit(StepKind::Structure, |s| {
            s.format = format.to_owned();
            Ok(Some(()))
        });
    }

    /// Whether the alpha is a channel of its own (a texture's shine, its
    /// team colour) and not how clear a pixel is. Then paint over the lowest
    /// layer leaves its alpha as it is, and a layer that is the `fourth`
    /// changes the alpha and no colour. Setting what is set is no step.
    pub fn set_apart(&mut self, apart: bool) {
        if apart != self.state.apart {
            // The edit refuses nothing.
            let _ = self.edit(StepKind::Structure, |s| {
                s.apart = apart;
                Ok(Some(()))
            });
        }
    }

    pub fn is_apart(&self) -> bool {
        self.state.apart
    }

    /// As [`Document::set_apart`], part of opening the picture: no step. The
    /// steps there are were made so too.
    pub fn open_apart(&mut self, apart: bool) {
        self.state.apart = apart;
        for step in self.undo.iter_mut().chain(&mut self.redo) {
            step.state.apart = apart;
        }
    }

    /// Whether the picture is one of bumps, whose pixels are directions. Then
    /// a layer added to it is relief from the start: the brush says what
    /// stands out. Its owner says so when it opens it; no step.
    pub fn set_reliefs(&mut self, reliefs: bool) {
        self.reliefs = reliefs;
    }

    pub fn has_reliefs(&self) -> bool {
        self.reliefs
    }

    /// As [`Document::set_format`], part of opening the picture: no step.
    pub fn open_format(&mut self, format: &str) {
        self.state.format = format.to_owned();
    }

    /// Writes `rgba` into `r` (inside the picture) of a layer of pixels.
    /// Answers how many pixels changed; none is no step.
    pub fn write_pixels(&mut self, id: NodeId, r: Rect, rgba: &[u8]) -> Result<usize, Error> {
        self.edit_pixels(id, |c| {
            c.write_changed(r, rgba)?;
            Ok(())
        })
    }

    /// Has the picture show `rgba` in `r`: pixels that another tool wrote.
    /// They go into the picture's one layer, or into a layer `name` over the
    /// others. It is no undo step, and the steps there are stay as they were.
    pub fn take_in(&mut self, name: &str, r: Rect, rgba: &[u8]) -> Result<(), Error> {
        if self.active.is_some() {
            return Err(Error::Busy);
        }
        let plain = |n: &Node| {
            let whole = n.visible && n.opacity == 1.0 && n.blend == BlendMode::Normal;
            whole && n.mask.is_none() && n.canvas().is_some()
        };
        let top = self.nodes().last().filter(|n| plain(n));
        let own = top.filter(|n| self.nodes().len() == 1 || (n.name == name && !n.relief));
        let own = own.map(|n| n.id);
        let (undo, redo, made) = (self.undo.clone(), std::mem::take(&mut self.redo), self.made);
        let done = match own {
            Some(id) => Ok(id),
            None => self.add_layer(name, Place::Top).and_then(|id| {
                self.set(id, Change::Relief(false))?;
                Ok(id)
            }),
        }
        .and_then(|id| self.write_pixels(id, r, rgba));
        (self.undo, self.redo, self.made, self.saved) = (undo, redo, made, None);
        done.map(drop)
    }

    /// Performs `f` on a layer's pixels: one step when any changed. Answers
    /// how many did.
    pub(crate) fn edit_pixels(
        &mut self,
        id: NodeId,
        f: impl FnOnce(&mut Canvas) -> Result<(), Error>,
    ) -> Result<usize, Error> {
        let done = self.edit(StepKind::Pixels, |s| {
            let n = find_mut(&mut s.nodes, id).ok_or(Error::NoNode(id))?;
            let Content::Pixels(c) = &mut n.content else {
                return Err(Error::Params(format!("layer {id} holds no pixels")));
            };
            let before = c.clone();
            f(c)?;
            let changed = c.changed_pixels(&before);
            n.is_painted();
            Ok((changed > 0).then_some(changed))
        })?;
        Ok(done.unwrap_or(0))
    }
}

/// Gives each clear pixel of `px` the colour `under` has there.
fn keep_colour(px: &mut [u8], under: &[u8]) {
    for (o, p) in px.chunks_exact_mut(4).zip(under.chunks_exact(4)) {
        if o[3] == 0 {
            o[..3].copy_from_slice(&p[..3]);
        }
    }
}

/// The pixels of the lowest layer shown.
fn lowest(nodes: &[Arc<Node>]) -> Option<&Canvas> {
    nodes
        .iter()
        .filter(|n| n.visible && n.opacity > 0.0)
        .find_map(|n| n.canvas().or_else(|| lowest(n.children())))
}

/// Calls `f` for every layer, bottom first, a group before what it holds.
fn walk(nodes: &[Arc<Node>], f: &mut dyn FnMut(&Node)) {
    for n in nodes {
        f(n);
        walk(n.children(), f);
    }
}

/// Paints what moved at its new place in layer `n`, its mask and what it
/// holds. Whether that changed anything: what it does not change stays
/// shared.
fn take_along(n: &mut Arc<Node>, plan: &Plan, holds: Holds, apart: bool) -> Result<bool, Error> {
    let mut made = Node::clone(n);
    let mut any = false;
    if let Some(m) = &mut made.mask {
        let cover = m.cover.to_bytes();
        let px: Vec<u8> = cover.iter().flat_map(|v| [*v, *v, *v, 255]).collect();
        let px = plan.paint(&px, Holds::Colours, false)?;
        let cover: Vec<u8> = px.chunks_exact(4).map(|p| p[0]).collect();
        let all = m.cover.bounds();
        any |= !m.cover.write_changed(all, &cover)?.is_empty();
    }
    let mut painted = false;
    match &mut made.content {
        Content::Pixels(c) => {
            // Heights and an alpha mean the same whichever way a face lies.
            let plain = n.relief || n.fourth;
            let holds = if plain { Holds::Colours } else { holds };
            let px = plan.paint(&c.to_rgba(), holds, !apart)?;
            let all = c.bounds();
            painted = !c.write_changed(all, &px)?.is_empty();
        }
        Content::Group(g) => {
            for n in &mut g.children {
                any |= take_along(n, plan, holds, false)?;
            }
        }
        Content::Adjustment(_) => {}
    }
    if painted {
        made.is_painted();
    }
    if painted || any {
        *n = Arc::new(made);
    }
    Ok(painted || any)
}

fn scale(
    n: &mut Node,
    width: u32,
    height: u32,
    put: Option<&(NodeId, Canvas)>,
    apart: bool,
) -> Result<(), Error> {
    if let Some(m) = &mut n.mask {
        m.cover = m.cover.resized(width, height)?;
    }
    // A stripe is as long and wide on the model as it was.
    n.text = None;
    match &mut n.content {
        Content::Pixels(c) => {
            *c = match put {
                Some((id, new)) if *id == n.id => new.clone(),
                _ => {
                    let (_, data) = resample_part(c, c.bounds(), (width, height), apart)?;
                    Canvas::from_rgba(width, height, &data)?
                }
            };
        }
        Content::Group(g) => {
            for n in &mut g.children {
                scale(Arc::make_mut(n), width, height, put, false)?;
            }
        }
        Content::Adjustment(_) => {}
    }
    Ok(())
}

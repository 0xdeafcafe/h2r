//! Painting on the document: strokes of the brush, the eraser, the clone
//! stamp and the healing brush, on a layer's pixels or its mask; and the
//! gradient, the bucket, text and the transforms.
//!
//! A drag is [`Document::begin_stroke`], [`Document::stroke_to`] as the
//! pointer moves and [`Document::end_stroke`]: one undo step, holding the
//! tiles it wrote. The pixels under the stroke are worked out from what they
//! were when it began, so a stroke at half opacity is half opaque where it
//! crosses itself. Everything goes through the selection.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::adjust::{MAX_RADIUS, box_blur};
use crate::blend::{BlendMode, bytes, composite, fractions, luma, scatter};
use crate::canvas::Canvas;
use crate::document::{Content, Document, NodeId, Place, State, StepKind, find_mut};
use crate::engine::{BrushStroke, PaintBrush, Sample};
use crate::error::Error;
use crate::gradient::Gradient;
use crate::heal::{Cell, membrane};
use crate::mask::{Combine, Mask};
use crate::masking::{kept, locked};
use crate::mesh::{Carry, MeshHit, MeshMap, Taken};
use crate::rect::Rect;
use crate::selection::wand;
use crate::text::{GlyphSource, Text};
use crate::warp::{Warp, warped, warped_mask};

/// What a clone, a healing or a softening stroke reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CopyFrom {
    /// The layer it paints.
    #[default]
    Own,
    Layer(NodeId),
    /// What the picture shows.
    Picture,
}

/// What a stroke puts down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ink {
    /// The brush's colour.
    #[default]
    Colour,
    /// Takes alpha away; on a mask, hides.
    Erase,
    /// The pixels at `at` when the stroke begins, and those beside them as
    /// it goes on, as they were when it began.
    Clone {
        #[serde(default)]
        from: CopyFrom,
        at: [f32; 2],
    },
    /// As `Clone`, then, when the stroke ends, toned to meet the pixels
    /// round it.
    Heal {
        #[serde(default)]
        from: CopyFrom,
        at: [f32; 2],
    },
    /// As `Clone`, along a model: the surface at `at` when the stroke
    /// begins, and what is beside it there as it goes on, over seams too.
    /// The stroke is painted with [`Document::stroke_on`].
    CloneOn {
        #[serde(default)]
        from: CopyFrom,
        at: MeshHit,
    },
    /// The pixels as they were, each the mean of those up to `radius` from
    /// it: what the stroke goes over is softer.
    Soften {
        #[serde(default)]
        from: CopyFrom,
        radius: u32,
    },
}

/// What of a layer a stroke paints.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    #[default]
    Pixels,
    /// Its mask: white shows and black hides, by the colour's luma.
    Mask,
}

/// A stroke's settings, as a value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Paint {
    pub layer: NodeId,
    #[serde(default)]
    pub target: Target,
    #[serde(default)]
    pub ink: Ink,
    #[serde(default)]
    pub brush: PaintBrush,
}

/// The paint bucket.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bucket {
    pub at: [u32; 2],
    pub colour: [u8; 4],
    /// How far a channel may be from the pixel at `at`.
    #[serde(default)]
    pub tolerance: u8,
    /// Only the pixels joined to the one at `at`.
    #[serde(default = "yes")]
    pub contiguous: bool,
    /// Looks at what the picture shows, not at the layer alone.
    #[serde(default)]
    pub all_layers: bool,
    /// Puts the colour in place of what is there, its alpha too, not over
    /// it.
    #[serde(default)]
    pub replace: bool,
    #[serde(default)]
    pub blend: BlendMode,
    #[serde(default = "full")]
    pub opacity: f32,
}

fn yes() -> bool {
    true
}

fn full() -> f32 {
    1.0
}

/// What was there when the stroke began.
#[derive(Clone, Debug)]
enum Base {
    Pixels(Canvas),
    Mask(Mask),
}

#[derive(Clone, Debug)]
enum Put {
    Colour([f32; 4]),
    Erase,
    /// The pixels of another picture, each in its own place.
    Same(Canvas),
    Copy {
        source: Canvas,
        at: [f32; 2],
        /// From the source to the stroke, in whole pixels; set by its first
        /// point.
        offset: Option<(i64, i64)>,
        heal: bool,
    },
    Along {
        source: Canvas,
        at: MeshHit,
        /// From the stroke to the source; set by its first place.
        carry: Option<Carry>,
        taken: Taken,
    },
}

/// A stroke in progress.
#[derive(Clone, Debug)]
pub(crate) struct Painting {
    layer: NodeId,
    before: State,
    base: Base,
    put: Put,
    stroke: BrushStroke,
    brush: PaintBrush,
    lock: bool,
    selection: Option<Arc<Mask>>,
    dirty: Rect,
}

impl Painting {
    /// How much of each pixel of `r` (inside one tile) the stroke covers,
    /// through the selection.
    fn cover(&self, r: Rect) -> Vec<f32> {
        let mut cover = self.stroke.cover(r);
        if let Some(m) = &self.selection {
            for (c, m) in cover.iter_mut().zip(m.read_rect(r).1) {
                *c *= f32::from(m) / 255.0;
            }
        }
        cover
    }

    /// The pixel the stroke copies to (`x`, `y`).
    fn copied(source: &Canvas, offset: Option<(i64, i64)>, x: u32, y: u32) -> [u8; 4] {
        let (ox, oy) = offset.unwrap_or_default();
        source.pixel_at(i64::from(x) - ox, i64::from(y) - oy)
    }

    /// `src` put over `old` by the brush, `k` of it.
    fn over(&self, old: [f32; 4], src: [f32; 4], k: f32, at: (u32, u32)) -> [f32; 4] {
        let (blend, to) = (self.brush.blend, self.brush.channels);
        if to.is_all() {
            return locked(self.lock, old, |o| composite(blend, o, src, k, at));
        }
        // Channels painted apart: each goes towards its own value, and alpha
        // is one more of them.
        let m = blend.mix([old[0], old[1], old[2]], [src[0], src[1], src[2]]);
        let want = [m[0], m[1], m[2], src[3]];
        let mut out = old;
        for c in 0..4 {
            if to.get(c) && !(c == 3 && self.lock) {
                out[c] = old[c] + (want[c] - old[c]) * k;
            }
        }
        out
    }

    /// The pixels of `r` (inside one tile) with the stroke on them.
    fn pixels(&self, base: &Canvas, r: Rect) -> Vec<u8> {
        let (_, mut px) = base.read_rect(r);
        for (i, (p, k)) in px.chunks_exact_mut(4).zip(self.cover(r)).enumerate() {
            if k <= 0.0 {
                continue;
            }
            let at = (r.x + i as u32 % r.w, r.y + i as u32 / r.w);
            let old = fractions([p[0], p[1], p[2], p[3]]);
            let new = match &self.put {
                Put::Colour(c) => self.over(old, *c, k, at),
                Put::Erase if self.lock || !self.brush.channels.a => old,
                Put::Erase => [old[0], old[1], old[2], old[3] * (1.0 - k)],
                Put::Same(source) => self.over(old, fractions(source.pixel(at.0, at.1)), k, at),
                Put::Copy { source, offset, .. } => {
                    let src = fractions(Painting::copied(source, *offset, at.0, at.1));
                    self.over(old, src, k, at)
                }
                Put::Along { taken, .. } => match taken.get(&at) {
                    Some(Some(src)) => self.over(old, *src, k, at),
                    _ => old,
                },
            };
            p.copy_from_slice(&bytes(new));
        }
        px
    }

    /// The values of `r` (inside one tile) of a mask with the stroke on it.
    fn values(&self, base: &Mask, r: Rect) -> Vec<u8> {
        let to = match &self.put {
            Put::Colour(c) => luma([c[0], c[1], c[2]]) * 255.0,
            _ => 0.0,
        };
        let (_, mut v) = base.read_rect(r);
        for (v, k) in v.iter_mut().zip(self.cover(r)) {
            let old = f32::from(*v);
            *v = (old + (to - old) * k + 0.5).clamp(0.0, 255.0) as u8;
        }
        v
    }

    /// Goes on to `s`, writing what it covers into `state`. Returns where.
    fn go(&mut self, state: &mut State, s: Sample) -> Result<Rect, Error> {
        if matches!(self.put, Put::Along { .. }) {
            return Err(Error::Params(
                "a copy along a model is painted on the model".to_owned(),
            ));
        }
        let parts = self.stroke.to(s)?;
        if let Put::Copy { at, offset, .. } = &mut self.put
            && offset.is_none()
        {
            *offset = Some(((s.x - at[0]).round() as i64, (s.y - at[1]).round() as i64));
        }
        self.write(state, parts)
    }

    /// Goes on to a place on a model, as `go` does.
    pub fn go_on(
        &mut self,
        state: &mut State,
        map: &MeshMap,
        hit: &MeshHit,
    ) -> Result<Rect, Error> {
        if matches!(self.put, Put::Copy { .. }) {
            // The source is a way off in the picture, which is another way
            // on each island: `Ink::CloneOn` goes along the model.
            return Err(Error::Params(
                "the clone stamp and the healing brush work on the flat picture".to_owned(),
            ));
        }
        let parts = match &mut self.put {
            Put::Along {
                source,
                at,
                carry,
                taken,
            } => {
                let by = match *carry {
                    Some(by) => by,
                    None => map.carry(hit, at)?,
                };
                let see = &mut |s: &_| map.copy(&by, source, s, taken);
                let parts = self.stroke.over_model(map, hit, see)?;
                *carry = Some(by);
                parts
            }
            _ => self.stroke.to_model(map, hit)?,
        };
        self.write(state, parts)
    }

    pub fn lift(&mut self) {
        self.stroke.lift();
    }

    /// Writes the pixels of `parts` (each inside one tile) as the stroke has
    /// them. Returns where that changed the layer.
    fn write(&mut self, state: &mut State, parts: Vec<Rect>) -> Result<Rect, Error> {
        let mut dirty = Rect::default();
        let n = find_mut(&mut state.nodes, self.layer).ok_or(Error::NoNode(self.layer))?;
        for r in parts {
            dirty = dirty.union(match (&self.base, &mut n.content, &mut n.mask) {
                (Base::Pixels(base), Content::Pixels(c), _) => {
                    c.write_changed(r, &self.pixels(base, r))?
                }
                (Base::Mask(base), _, Some(m)) => {
                    m.cover.write_changed(r, &self.values(base, r))?
                }
                _ => Rect::default(),
            });
        }
        self.dirty = self.dirty.union(dirty);
        Ok(dirty)
    }

    /// Tones a healing stroke's copy to the pixels round the stroke and
    /// writes it again. Returns where that changed the layer.
    fn heal(&self, state: &mut State) -> Result<Rect, Error> {
        let (Base::Pixels(base), Put::Copy { source, offset, .. }) = (&self.base, &self.put) else {
            return Ok(Rect::default());
        };
        let reached: Vec<(Rect, Vec<f32>)> = self
            .stroke
            .reached()
            .into_iter()
            .map(|r| (r, self.cover(r)))
            .collect();
        let mut area = Rect::default();
        for (r, cover) in &reached {
            for (i, _) in cover.iter().enumerate().filter(|(_, k)| **k > 0.0) {
                area = area.union(Rect::new(r.x + i as u32 % r.w, r.y + i as u32 / r.w, 1, 1));
            }
        }
        let area = area.expand(1).intersect(base.bounds());
        if area.is_empty() {
            return Ok(area);
        }
        let (w, h) = (area.w as usize, area.h as usize);
        let at = |i: usize| (area.x + (i % w) as u32, area.y + (i / w) as u32);
        // Known everywhere first, as the difference between the picture and
        // the copy; then wanted where the stroke is.
        let mut cells = vec![Cell::Known; w * h];
        let mut tone = vec![[0.0f32; 3]; w * h];
        for i in 0..w * h {
            let (x, y) = at(i);
            let (b, s) = (base.pixel(x, y), Painting::copied(source, *offset, x, y));
            if b[3] == 0 || s[3] == 0 {
                cells[i] = Cell::Out;
                continue;
            }
            let (b, s) = (fractions(b), fractions(s));
            tone[i] = [b[0] - s[0], b[1] - s[1], b[2] - s[2]];
        }
        let mut share = vec![0.0f32; w * h];
        for (r, cover) in &reached {
            for (i, k) in cover.iter().enumerate().filter(|(_, k)| **k > 0.0) {
                let (x, y) = (r.x + i as u32 % r.w, r.y + i as u32 / r.w);
                let j = (y - area.y) as usize * w + (x - area.x) as usize;
                share[j] = *k;
                if cells[j] == Cell::Known {
                    cells[j] = Cell::Open;
                    tone[j] = [0.0; 3];
                }
            }
        }
        membrane(w, h, &cells, &mut tone);
        let (_, mut px) = base.read_rect(area);
        for (i, p) in px.chunks_exact_mut(4).enumerate() {
            if share[i] <= 0.0 {
                continue;
            }
            let (x, y) = at(i);
            let s = fractions(Painting::copied(source, *offset, x, y));
            // A pixel outside the solve has no tone and is copied plain.
            let t = tone[i];
            let src = [
                (s[0] + t[0]).clamp(0.0, 1.0),
                (s[1] + t[1]).clamp(0.0, 1.0),
                (s[2] + t[2]).clamp(0.0, 1.0),
                s[3],
            ];
            let old = fractions([p[0], p[1], p[2], p[3]]);
            p.copy_from_slice(&bytes(self.over(old, src, share[i], (x, y))));
        }
        let n = find_mut(&mut state.nodes, self.layer).ok_or(Error::NoNode(self.layer))?;
        match &mut n.content {
            Content::Pixels(c) => c.write_changed(area, &px),
            _ => Ok(Rect::default()),
        }
    }

    /// What the stroke covers, through the selection.
    fn covered(&self, all: Rect) -> Result<Mask, Error> {
        let mut out = Mask::new(all.w, all.h, 0)?;
        for r in self.stroke.reached() {
            let cover = self.cover(r).into_iter();
            let cover: Vec<u8> = cover.map(|k| (k * 255.0).round() as u8).collect();
            out.write_changed(r, &cover)?;
        }
        Ok(out)
    }

    /// How many pixels the stroke changed.
    fn changed(&self, state: &State) -> usize {
        let Some(n) = crate::document::find(&state.nodes, self.layer) else {
            return 0;
        };
        match (&self.base, &n.content, &n.mask) {
            (Base::Pixels(base), Content::Pixels(c), _) => c.changed_pixels(base),
            (Base::Mask(base), _, Some(m)) => {
                let r = m.cover.changed_rect(base);
                let (now, then) = (m.cover.read_rect(r).1, base.read_rect(r).1);
                now.iter().zip(&then).filter(|(a, b)| a != b).count()
            }
            _ => 0,
        }
    }
}

impl Document {
    // ---- strokes ---------------------------------------------------------------

    /// Has the next stroke stay inside `within`, a mask of the picture's
    /// size, as well as inside what is selected. It holds for that one
    /// stroke, whether or not it can begin; `None` takes it back.
    pub fn hold_stroke(&mut self, within: Option<Mask>) {
        self.within = within;
    }

    /// Starts a stroke, for a drag.
    pub fn begin_stroke(&mut self, paint: &Paint) -> Result<(), Error> {
        let within = self.within.take();
        if self.active.is_some() {
            return Err(Error::Busy);
        }
        let id = paint.layer;
        let node = self.node(id).ok_or(Error::NoNode(id))?;
        let stroke = BrushStroke::new(&paint.brush, self.width(), self.height())?;
        let base = match paint.target {
            Target::Pixels => Base::Pixels(self.canvas(id)?.clone()),
            Target::Mask => match &node.mask {
                Some(m) => Base::Mask(m.cover.clone()),
                None => return Err(Error::Params(format!("layer {id} has no mask"))),
            },
        };
        let put = match paint.ink {
            Ink::Colour => Put::Colour(fractions(paint.brush.colour)),
            Ink::Erase => Put::Erase,
            Ink::Clone { from, at } => self.copy_from(paint, from, at, false)?,
            Ink::Heal { from, at } => self.copy_from(paint, from, at, true)?,
            Ink::CloneOn { from, at } => self.copy_along(paint, from, at)?,
            Ink::Soften { from, radius } => self.softer(paint, from, radius)?,
        };
        let selected = self.state.selection.clone();
        let selection = match (within, selected) {
            (None, selected) => selected,
            (Some(w), Some(s)) => Some(Arc::new(s.combined(&w, Combine::Intersect)?)),
            (Some(w), None) if (w.width(), w.height()) == (self.width(), self.height()) => {
                Some(Arc::new(w))
            }
            (Some(_), None) => {
                return Err(Error::Size(
                    "the mask is not of the picture's size".to_owned(),
                ));
            }
        };
        self.active = Some(Box::new(Painting {
            layer: id,
            before: self.state.clone(),
            base,
            put,
            stroke,
            brush: paint.brush.clone(),
            lock: node.lock_alpha,
            selection,
            dirty: Rect::default(),
        }));
        Ok(())
    }

    fn softer(&self, paint: &Paint, from: CopyFrom, radius: u32) -> Result<Put, Error> {
        if paint.target == Target::Mask {
            return Err(Error::Params(
                "a mask takes a colour, not a copy".to_owned(),
            ));
        }
        if !(1..=MAX_RADIUS).contains(&radius) {
            return Err(Error::Params(format!(
                "a radius of {radius} is not in 1 to {MAX_RADIUS}"
            )));
        }
        let c = self.source(paint, from)?;
        let soft = box_blur(&c, c.bounds(), radius, paint.brush.across.repeat);
        let rgba: Vec<u8> = soft
            .iter()
            .flatten()
            .map(|v| (v + 0.5).clamp(0.0, 255.0) as u8)
            .collect();
        Ok(Put::Same(Canvas::from_rgba(c.width(), c.height(), &rgba)?))
    }

    fn copy_from(
        &self,
        paint: &Paint,
        from: CopyFrom,
        at: [f32; 2],
        heal: bool,
    ) -> Result<Put, Error> {
        if paint.target == Target::Mask {
            return Err(Error::Params(
                "a mask takes a colour, not a copy".to_owned(),
            ));
        }
        if at.iter().any(|v| !v.is_finite()) {
            return Err(Error::Params("the source is not a point".to_owned()));
        }
        Ok(Put::Copy {
            source: self.source(paint, from)?,
            at,
            offset: None,
            heal,
        })
    }

    fn copy_along(&self, paint: &Paint, from: CopyFrom, at: MeshHit) -> Result<Put, Error> {
        if paint.target == Target::Mask {
            return Err(Error::Params(
                "a mask takes a colour, not a copy".to_owned(),
            ));
        }
        Ok(Put::Along {
            source: self.source(paint, from)?,
            at,
            carry: None,
            taken: Taken::new(),
        })
    }

    /// What a stroke that puts pixels down reads.
    fn source(&self, paint: &Paint, from: CopyFrom) -> Result<Canvas, Error> {
        match from {
            CopyFrom::Own => self.canvas(paint.layer).cloned(),
            CopyFrom::Layer(id) => self.canvas(id).cloned(),
            CopyFrom::Picture => self.composite_canvas(),
        }
    }

    /// Goes on with the stroke to `s`. Returns where the layer changed; a
    /// point that is refused leaves the stroke as it was.
    pub fn stroke_to(&mut self, s: Sample) -> Result<Rect, Error> {
        self.stroke_by(|a, state| a.go(state, s))
    }

    /// Goes on with the stroke by `go`, and notes where that changed.
    pub(crate) fn stroke_by(
        &mut self,
        go: impl FnOnce(&mut Painting, &mut State) -> Result<Rect, Error>,
    ) -> Result<Rect, Error> {
        let mut a = self.active.take().ok_or(Error::NoStroke)?;
        let done = go(a.as_mut(), &mut self.state);
        self.active = Some(a);
        let r = done?;
        if !r.is_empty() {
            self.note(r);
        }
        Ok(r)
    }

    /// Ends the stroke: one undo step, or none when no pixel changed.
    /// Answers how many did.
    pub fn end_stroke(&mut self) -> Result<usize, Error> {
        let a = *self.active.take().ok_or(Error::NoStroke)?;
        let keeps = std::mem::take(&mut self.keeps);
        self.covered = None;
        if let Put::Copy { heal: true, .. } = &a.put {
            match a.heal(&mut self.state) {
                Ok(r) => self.note(r),
                Err(e) => {
                    self.state = a.before;
                    self.note(a.dirty);
                    return Err(e);
                }
            }
        }
        let n = a.changed(&self.state);
        if n == 0 {
            // The tiles as they were, not copies of them.
            self.state = a.before;
            return Ok(0);
        }
        if keeps {
            self.covered = Some(a.covered(self.bounds())?);
        }
        if let (Base::Pixels(_), Some(n)) = (&a.base, find_mut(&mut self.state.nodes, a.layer)) {
            n.is_painted();
        }
        self.push(StepKind::Pixels, a.before);
        Ok(n)
    }

    /// Has [`Document::take_cover`] answer for the stroke that is being
    /// painted, or the next one.
    pub fn keep_cover(&mut self) {
        self.keeps = true;
    }

    /// How much of each pixel the last stroke covered, once, when that was
    /// asked for and the stroke changed something: what is needed to have it
    /// on another picture too ([`Document::put_through`]).
    pub fn take_cover(&mut self) -> Option<Mask> {
        self.covered.take()
    }

    /// Drops the stroke and what it painted.
    pub fn cancel_stroke(&mut self) {
        if let Some(a) = self.active.take() {
            self.keeps = false;
            self.state = a.before;
            self.note(a.dirty);
        }
    }

    pub fn stroke_active(&self) -> bool {
        self.active.is_some()
    }

    /// A whole stroke through `points`: one undo step, all or nothing.
    /// Answers how many pixels changed.
    pub fn stroke(&mut self, paint: &Paint, points: &[Sample]) -> Result<usize, Error> {
        if points.is_empty() {
            return Err(Error::Params(
                "a stroke needs at least one point".to_owned(),
            ));
        }
        self.begin_stroke(paint)?;
        for p in points {
            if let Err(e) = self.stroke_to(*p) {
                self.cancel_stroke();
                return Err(e);
            }
        }
        self.end_stroke()
    }

    // ---- fills -----------------------------------------------------------------

    /// Draws a gradient over what is selected of a layer. Answers how many
    /// pixels changed.
    pub fn gradient(&mut self, id: NodeId, g: &Gradient) -> Result<usize, Error> {
        g.validate()?;
        self.repaint(id, |at, old| {
            let t = g.along(at.0 as f32 + 0.5, at.1 as f32 + 0.5);
            let mut out = composite(g.blend, old, g.colour(t), g.opacity, at);
            if g.dither {
                let by = (scatter(at.0, at.1) - 0.5) / 255.0;
                for v in &mut out[..3] {
                    *v = (*v + by).clamp(0.0, 1.0);
                }
            }
            out
        })
    }

    /// Fills the pixels like the one at a point, inside the selection.
    /// Answers how many changed.
    pub fn bucket(&mut self, id: NodeId, b: &Bucket) -> Result<usize, Error> {
        if !(0.0..=1.0).contains(&b.opacity) {
            return Err(Error::Params(format!(
                "opacity {} is not in 0 to 1",
                b.opacity
            )));
        }
        let rgba = if b.all_layers {
            self.canvas(id)?;
            self.composite()
        } else {
            self.canvas(id)?.to_rgba()
        };
        let (w, h) = (self.width(), self.height());
        let m = wand(w, h, &rgba, b.at, b.tolerance, b.contiguous)?;
        let src = fractions(b.colour);
        self.repaint(id, |at, old| {
            if m.value(at.0, at.1) == 0 {
                old
            } else if b.replace {
                src
            } else {
                composite(b.blend, old, src, b.opacity, at)
            }
        })
    }

    // ---- text ------------------------------------------------------------------

    /// A layer of text, drawn with `glyphs`. It keeps what it says until it
    /// is painted on.
    pub fn add_text(
        &mut self,
        text: &Text,
        glyphs: &dyn GlyphSource,
        place: Place,
    ) -> Result<NodeId, Error> {
        let c = text.draw(self.width(), self.height(), glyphs)?;
        let name: String = text
            .text
            .lines()
            .next()
            .unwrap_or("text")
            .chars()
            .take(40)
            .collect();
        self.add_with(&name, Content::Pixels(c), place, |n| {
            n.text = Some(text.clone());
        })
    }

    /// Sets a text layer again.
    pub fn set_text(
        &mut self,
        id: NodeId,
        text: &Text,
        glyphs: &dyn GlyphSource,
    ) -> Result<(), Error> {
        let node = self.node(id).ok_or(Error::NoNode(id))?;
        match &node.text {
            None => return Err(Error::Params(format!("layer {id} is no text"))),
            Some(now) if now == text => return Ok(()),
            Some(_) => {}
        }
        let drawn = text.draw(self.width(), self.height(), glyphs)?;
        self.edit(StepKind::Structure, |s| {
            let n = find_mut(&mut s.nodes, id).ok_or(Error::NoNode(id))?;
            n.content = Content::Pixels(drawn);
            n.text = Some(text.clone());
            Ok(Some(()))
        })?;
        Ok(())
    }

    /// Says that a layer's pixels are `text`, as a file that was read has
    /// it: it can be set again, and is not drawn here.
    pub fn say(&mut self, id: NodeId, text: Text) -> Result<(), Error> {
        self.canvas(id)?;
        self.edit(StepKind::Structure, |s| {
            let n = find_mut(&mut s.nodes, id).ok_or(Error::NoNode(id))?;
            n.text = Some(text);
            Ok(Some(()))
        })?;
        Ok(())
    }

    // ---- transforms ------------------------------------------------------------

    /// Moves, scales, turns or distorts a layer's selected pixels, and the
    /// selection with them; with no selection, the whole layer and its mask.
    /// What leaves the picture is dropped. Answers how many pixels changed.
    pub fn transform(&mut self, id: NodeId, warp: &Warp) -> Result<usize, Error> {
        let (_, back) = warp.maps()?;
        let c = self.canvas(id)?;
        let (lifted, rest) = match self.selection() {
            Some(m) => (kept(c, m)?, Some(kept(c, &m.inverted())?)),
            None => (c.clone(), None),
        };
        let mut out = c.clone();
        for (tx, ty) in out.tiles_in(out.bounds()) {
            let r = out.tile_rect(tx, ty);
            let mut px: Vec<u8> = Vec::with_capacity(r.w as usize * r.h as usize * 4);
            let under = rest.as_ref().map(|c| c.read_rect(r).1);
            for (i, moved) in warped(&lifted, &back, r).into_iter().enumerate() {
                let new = match &under {
                    None => moved,
                    Some(u) => {
                        let o = i * 4;
                        let u = fractions([u[o], u[o + 1], u[o + 2], u[o + 3]]);
                        composite(BlendMode::Normal, u, moved, 1.0, (0, 0))
                    }
                };
                px.extend_from_slice(&bytes(new));
            }
            out.write_changed(r, &px)?;
        }
        let n = out.changed_pixels(c);
        let selection = match self.selection() {
            Some(m) => Some(warped_mask(m, &back, false)?),
            None => None,
        };
        let mask = match self.node(id).and_then(|n| n.mask.as_ref()) {
            Some(m) if selection.is_none() => Some(warped_mask(&m.cover, &back, true)?),
            _ => None,
        };
        let same_mask = match self.node(id).and_then(|n| n.mask.as_ref()) {
            Some(m) => mask.as_ref().is_none_or(|new| *new == m.cover),
            None => true,
        };
        if n == 0 && same_mask {
            return Ok(0);
        }
        self.edit(StepKind::Pixels, |s| {
            let node = find_mut(&mut s.nodes, id).ok_or(Error::NoNode(id))?;
            node.content = Content::Pixels(out);
            node.is_painted();
            if let (Some(m), Some(new)) = (&mut node.mask, mask) {
                m.cover = new;
            }
            if let Some(m) = selection {
                // Moved off the picture whole, there is nothing left of it.
                s.selection = (!m.is_empty()).then(|| Arc::new(m));
            }
            Ok(Some(()))
        })?;
        Ok(n)
    }
}

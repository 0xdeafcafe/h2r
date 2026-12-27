//! The document's selection and its layers' masks: making them, changing
//! them, and editing a layer's pixels through them.
//!
//! No selection means every pixel can be edited. A selection is part of the
//! state, so an undo brings it back, as CS4's does.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::adjustment::Adjustment;
use crate::blend::{BlendMode, bytes, composite, fractions};
use crate::canvas::Canvas;
use crate::document::{Content, Document, LayerMask, NodeId, Place, StepKind, find_mut, part_way};
use crate::error::Error;
use crate::mask::{Combine, Mask};
use crate::rect::Rect;
use crate::selection::{Select, ellipse, lasso, rectangle, wand};

/// What a new layer mask starts as.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaskStart {
    #[default]
    RevealAll,
    HideAll,
    /// Shows what is selected.
    RevealSelection,
    /// Hides what is selected.
    HideSelection,
}

impl Document {
    // ---- the selection ---------------------------------------------------------

    /// What is selected, or `None` when nothing limits an edit.
    pub fn selection(&self) -> Option<&Mask> {
        self.state.selection.as_deref()
    }

    /// Makes `mask` (of the picture's size) the selection, or drops the
    /// selection. The same selection is no step; one that selects no pixel
    /// is refused, since dropping it would open every pixel to an edit.
    pub fn set_selection(&mut self, mask: Option<Mask>) -> Result<(), Error> {
        if let Some(m) = &mask {
            if m.bounds() != self.bounds() {
                return Err(Error::Size(format!(
                    "a selection of {}x{} is not the picture's {}x{}",
                    m.width(),
                    m.height(),
                    self.width(),
                    self.height()
                )));
            }
            if m.is_empty() {
                return Err(Error::Params("no pixel would be selected".to_owned()));
            }
        }
        if self.selection() == mask.as_ref() {
            return Ok(());
        }
        self.edit(StepKind::Selection, |s| {
            s.selection = mask.map(Arc::new);
            Ok(Some(()))
        })?;
        Ok(())
    }

    /// Selects with a tool, the edge softened by `feather` pixels first.
    /// With no selection there is nothing to add to or take from, so every
    /// `how` starts a new one.
    pub fn select(&mut self, what: &Select, how: Combine, feather: f32) -> Result<(), Error> {
        let mut m = self.selected_by(what)?;
        if feather != 0.0 {
            m = m.feathered(feather)?;
        }
        if let Some(now) = self.selection() {
            m = now.combined(&m, how)?;
        }
        self.set_selection(Some(m))
    }

    /// The mask `what` selects, the selection aside.
    pub fn selected_by(&self, what: &Select) -> Result<Mask, Error> {
        let (w, h) = (self.width(), self.height());
        match what {
            Select::All => Mask::new(w, h, 255),
            Select::Rectangle { rect } => rectangle(w, h, *rect),
            Select::Ellipse {
                x,
                y,
                w: ew,
                h: eh,
                smooth,
            } => ellipse(w, h, [*x, *y, *ew, *eh], *smooth),
            Select::Lasso { points, smooth } => lasso(w, h, points, *smooth),
            Select::Wand {
                at,
                tolerance,
                contiguous,
                layer,
            } => {
                let rgba = match layer {
                    Some(id) => self.canvas(*id)?.to_rgba(),
                    None => self.composite(),
                };
                wand(w, h, &rgba, *at, *tolerance, *contiguous)
            }
        }
    }

    /// Drops the selection.
    pub fn deselect(&mut self) -> Result<(), Error> {
        self.set_selection(None)
    }

    /// Selects what was not selected.
    pub fn invert_selection(&mut self) -> Result<(), Error> {
        let m = self.need_selection()?.inverted();
        self.set_selection(Some(m))
    }

    /// Moves the selection's edge out by `by` pixels, or in.
    pub fn grow_selection(&mut self, by: i32) -> Result<(), Error> {
        let m = self.need_selection()?.grown(by)?;
        self.set_selection(Some(m))
    }

    /// Softens the selection's edge.
    pub fn feather_selection(&mut self, radius: f32) -> Result<(), Error> {
        let m = self.need_selection()?.feathered(radius)?;
        self.set_selection(Some(m))
    }

    /// Selects a layer's pixels by their alpha.
    pub fn select_layer(&mut self, id: NodeId, how: Combine) -> Result<(), Error> {
        let alpha: Vec<u8> = self
            .canvas(id)?
            .to_rgba()
            .chunks_exact(4)
            .map(|p| p[3])
            .collect();
        let mut m = Mask::from_bytes(self.width(), self.height(), &alpha)?;
        if let Some(now) = self.selection() {
            m = now.combined(&m, how)?;
        }
        self.set_selection(Some(m))
    }

    fn need_selection(&self) -> Result<&Mask, Error> {
        self.selection()
            .ok_or_else(|| Error::Params("nothing is selected".to_owned()))
    }

    // ---- layer masks -------------------------------------------------------------

    /// Gives a layer a mask, in place of the one it has.
    pub fn add_mask(&mut self, id: NodeId, start: MaskStart) -> Result<(), Error> {
        let (w, h) = (self.width(), self.height());
        let cover = match start {
            MaskStart::RevealAll => Mask::new(w, h, 255)?,
            MaskStart::HideAll => Mask::new(w, h, 0)?,
            MaskStart::RevealSelection => self.need_selection()?.clone(),
            MaskStart::HideSelection => self.need_selection()?.inverted(),
        };
        self.set_mask(id, Some(cover))
    }

    /// Puts `cover` (of the picture's size) on a layer as its mask, or takes
    /// its mask away.
    pub fn set_mask(&mut self, id: NodeId, cover: Option<Mask>) -> Result<(), Error> {
        if cover.as_ref().is_some_and(|m| m.bounds() != self.bounds()) {
            return Err(Error::Size(
                "the mask is not of the picture's size".to_owned(),
            ));
        }
        self.edit(StepKind::Structure, |s| {
            let n = find_mut(&mut s.nodes, id).ok_or(Error::NoNode(id))?;
            if cover.is_none() && n.mask.is_none() {
                return Ok(None);
            }
            n.mask = cover.map(|cover| LayerMask {
                cover,
                enabled: true,
            });
            Ok(Some(()))
        })?;
        Ok(())
    }

    /// Whether a layer's mask acts; off, the layer shows whole.
    pub fn enable_mask(&mut self, id: NodeId, enabled: bool) -> Result<(), Error> {
        self.edit(StepKind::Structure, |s| {
            let n = find_mut(&mut s.nodes, id).ok_or(Error::NoNode(id))?;
            let m = n.mask.as_mut().ok_or_else(|| no_mask(id))?;
            if m.enabled == enabled {
                return Ok(None);
            }
            m.enabled = enabled;
            Ok(Some(()))
        })?;
        Ok(())
    }

    /// Takes a mask away and what it hid of the layer's pixels with it.
    pub fn apply_mask(&mut self, id: NodeId) -> Result<(), Error> {
        self.edit(StepKind::Structure, |s| {
            let n = find_mut(&mut s.nodes, id).ok_or(Error::NoNode(id))?;
            let Content::Pixels(c) = &mut n.content else {
                return Err(Error::Params(format!("layer {id} holds no pixels")));
            };
            let m = n.mask.take().ok_or_else(|| no_mask(id))?;
            *c = kept(c, &m.cover)?;
            Ok(Some(()))
        })?;
        Ok(())
    }

    // ---- edits through the selection ----------------------------------------------

    /// A layer's pixels, or why it has none.
    pub(crate) fn canvas(&self, id: NodeId) -> Result<&Canvas, Error> {
        self.node(id)
            .ok_or(Error::NoNode(id))?
            .canvas()
            .ok_or_else(|| Error::Params(format!("layer {id} holds no pixels")))
    }

    /// Where an edit can reach: the selection's rectangle, or the picture.
    pub(crate) fn reach(&self) -> Rect {
        self.selection().map_or(self.bounds(), Mask::covered)
    }

    /// Puts `colour` over a layer as far as `cover` says, which is made the
    /// picture's size. What is selected and what the layer locks say nothing
    /// of it. One step; answers how many pixels changed.
    pub fn put_through(
        &mut self,
        id: NodeId,
        colour: [u8; 4],
        cover: &Mask,
    ) -> Result<usize, Error> {
        let size = (self.width(), self.height());
        let fitted = if (cover.width(), cover.height()) == size {
            None
        } else {
            Some(cover.resized(size.0, size.1)?)
        };
        let cover = fitted.as_ref().unwrap_or(cover);
        let src = fractions(colour);
        self.edit_pixels(id, |c| {
            for r in cover.parts(cover.covered()) {
                let (_, mut px) = c.read_rect(r);
                let (_, share) = cover.read_rect(r);
                for (i, (p, k)) in px.chunks_exact_mut(4).zip(share).enumerate() {
                    if k > 0 {
                        let at = (r.x + i as u32 % r.w, r.y + i as u32 / r.w);
                        let old = fractions([p[0], p[1], p[2], p[3]]);
                        let k = f32::from(k) / 255.0;
                        p.copy_from_slice(&bytes(composite(BlendMode::Normal, old, src, k, at)));
                    }
                }
                c.write_changed(r, &px)?;
            }
            Ok(())
        })
    }

    /// Makes every selected pixel of a layer `f` of it, part way where it is
    /// part selected. A layer that locks its alpha keeps it. One step;
    /// answers how many pixels changed.
    pub(crate) fn repaint(
        &mut self,
        id: NodeId,
        f: impl Fn((u32, u32), [f32; 4]) -> [f32; 4],
    ) -> Result<usize, Error> {
        let area = self.reach();
        let selection = self.state.selection.clone();
        let lock = self.node(id).is_some_and(|n| n.lock_alpha);
        self.edit_pixels(id, |c| {
            for (tx, ty) in c.tiles_in(area) {
                let r = c.tile_rect(tx, ty).intersect(area);
                let cover = selection.as_ref().map(|m| m.read_rect(r).1);
                let (_, mut px) = c.read_rect(r);
                for (i, p) in px.chunks_exact_mut(4).enumerate() {
                    let share = cover.as_ref().map_or(255, |c| c[i]);
                    if share == 0 {
                        continue;
                    }
                    let at = (r.x + i as u32 % r.w, r.y + i as u32 / r.w);
                    let old = fractions([p[0], p[1], p[2], p[3]]);
                    let new = locked(lock, old, |o| f(at, o));
                    let new = part_way(old, new, f32::from(share) / 255.0);
                    p.copy_from_slice(&bytes(new));
                }
                c.write_changed(r, &px)?;
            }
            Ok(())
        })
    }

    /// Fills what is selected of a layer with a colour.
    pub fn fill(
        &mut self,
        id: NodeId,
        colour: [u8; 4],
        blend: BlendMode,
        opacity: f32,
    ) -> Result<usize, Error> {
        if !(opacity.is_finite() && (0.0..=1.0).contains(&opacity)) {
            return Err(Error::Params(format!("opacity {opacity} is not in 0 to 1")));
        }
        let src = fractions(colour);
        self.repaint(id, |at, old| composite(blend, old, src, opacity, at))
    }

    /// Clears what is selected of a layer.
    pub fn clear(&mut self, id: NodeId) -> Result<usize, Error> {
        self.repaint(id, |_, old| [old[0], old[1], old[2], 0.0])
    }

    /// Changes the colour of what is selected of a layer, once: what an
    /// adjustment layer does, written into the pixels.
    pub fn adjust(&mut self, id: NodeId, adjustment: &Adjustment) -> Result<usize, Error> {
        adjustment.validate()?;
        let a = adjustment.prepare();
        self.repaint(id, |_, old| {
            let c = a.apply([old[0], old[1], old[2]]);
            [c[0], c[1], c[2], old[3]]
        })
    }

    /// A new layer over `id` with a copy of what is selected of it.
    pub fn layer_via_copy(&mut self, id: NodeId, name: &str) -> Result<NodeId, Error> {
        let c = self.canvas(id)?;
        let copy = match self.selection() {
            Some(m) => kept(c, m)?,
            None => c.clone(),
        };
        let relief = self.node(id).is_some_and(|n| n.relief);
        self.add_with(name, Content::Pixels(copy), Place::Above(id), |n| {
            n.relief = relief;
        })
    }
}

fn no_mask(id: NodeId) -> Error {
    Error::Params(format!("layer {id} has no mask"))
}

/// `f` of a pixel, or of its colour alone when its alpha is locked: painted
/// as if it were opaque, then its own alpha back.
pub(crate) fn locked(lock: bool, old: [f32; 4], f: impl Fn([f32; 4]) -> [f32; 4]) -> [f32; 4] {
    if !lock {
        return f(old);
    }
    if old[3] <= 0.0 {
        return old;
    }
    let new = f([old[0], old[1], old[2], 1.0]);
    if new[3] <= 0.0 {
        return old;
    }
    [new[0], new[1], new[2], old[3]]
}

/// `c` with its alpha scaled by `m`.
pub(crate) fn kept(c: &Canvas, m: &Mask) -> Result<Canvas, Error> {
    let mut out = c.clone();
    for (tx, ty) in c.tiles_in(c.bounds()) {
        let r = c.tile_rect(tx, ty);
        let (_, mut px) = c.read_rect(r);
        let (_, cover) = m.read_rect(r);
        for (p, m) in px.chunks_exact_mut(4).zip(cover) {
            p[3] = ((u32::from(p[3]) * u32::from(m) + 127) / 255) as u8;
        }
        out.write_changed(r, &px)?;
    }
    Ok(out)
}

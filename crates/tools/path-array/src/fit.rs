//! Fitting pieces along a curve.

use crate::curve::{Curve, WORLD_UP};
use crate::recipe::{Align, Layout, PathError, PathRecipe, Placement, Spacing};
use crate::vec::{add, any_perp, cross, is_finite, mul, perp, rotate_about, sub, unit};

/// The most placements one recipe may make.
pub const MAX_PLACEMENTS: usize = 100_000;
/// `scale_to_fit` stretches by at most this fraction.
pub const MAX_STRETCH: f64 = 0.05;
/// The smallest piece length, and the smallest advance from one piece to
/// the next (piece plus gap).
pub const MIN_STEP: f64 = 1e-6;

/// One piece's span along the path.
struct Slot {
    piece: usize,
    start: f64,
    len: f64,
}

impl PathRecipe {
    /// The curve of the recipe's points.
    pub fn curve(&self) -> Result<Curve, PathError> {
        Curve::new(&self.points, self.closed)
    }

    /// Fits the pieces along the path and returns their placements.
    pub fn place(&self) -> Result<Layout, PathError> {
        self.check()?;
        let curve = self.curve()?;
        let slots = self.slots(curve.length())?;
        let bank = self.bank.to_radians();
        let mut placements = Vec::with_capacity(slots.len());
        let stretch_of = |slot: &Slot| slot.len / self.pieces[slot.piece].length;

        for slot in &slots {
            let a = curve.frame_at(slot.start);
            let mid = curve.frame_at(slot.start + slot.len * 0.5);
            let b = curve.frame_at(slot.start + slot.len);

            let centre = mul(add(a.position, b.position), 0.5);
            let forward = unit(sub(b.position, a.position)).unwrap_or(mid.forward);
            let up = match self.align {
                Align::Follow => perp(mid.up, forward),
                Align::Upright => perp(WORLD_UP, forward)
                    .map(|u| rotate_about(u, forward, mid.tilt))
                    .or_else(|| perp(mid.up, forward)),
            }
            .unwrap_or_else(|| any_perp(forward));
            let up = rotate_about(up, forward, bank);
            let right = cross(forward, up);
            let o = self.offset;
            let position = add(
                add(centre, mul(right, o[0])),
                add(mul(up, o[1]), mul(forward, o[2])),
            );
            placements.push(Placement {
                position,
                forward,
                up,
                piece: slot.piece,
                scale: mid.scale,
                stretch: stretch_of(slot),
                distance: slot.start + slot.len * 0.5,
            });
        }
        Ok(Layout {
            length: curve.length(),
            placements,
        })
    }

    fn check(&self) -> Result<(), PathError> {
        if self.pieces.is_empty() {
            return Err(PathError::NoPieces);
        }
        for (index, p) in self.pieces.iter().enumerate() {
            if !(p.length >= MIN_STEP) || !p.length.is_finite() {
                return Err(PathError::BadPieceLength {
                    index,
                    length: p.length,
                });
            }
        }
        let offsets_ok = self.start_offset.is_finite()
            && self.end_offset.is_finite()
            && self.start_offset >= 0.0
            && self.end_offset >= 0.0;
        if !offsets_ok {
            return Err(PathError::BadOffset);
        }
        if !self.bank.is_finite() || !is_finite(self.offset) {
            return Err(PathError::NonFinite);
        }
        match self.spacing {
            Spacing::Gap { gap } => {
                if !gap.is_finite() {
                    return Err(PathError::BadSpacing {
                        reason: "the gap is not a finite number",
                    });
                }
                if self.pieces.iter().any(|p| !(p.length + gap >= MIN_STEP)) {
                    return Err(PathError::BadSpacing {
                        reason: "a negative gap swallows a whole piece",
                    });
                }
            }
            Spacing::Count { count } => {
                if count as usize > MAX_PLACEMENTS {
                    return Err(PathError::TooMany {
                        limit: MAX_PLACEMENTS,
                    });
                }
            }
            Spacing::PieceLength => {}
        }
        Ok(())
    }

    /// The spans, by the spacing mode.
    fn slots(&self, total: f64) -> Result<Vec<Slot>, PathError> {
        let n = self.pieces.len();
        let begin = self.start_offset;
        let end = total - self.end_offset;
        let avail = end - begin;
        let eps = 1e-9 * (1.0 + total);
        let mut slots: Vec<Slot> = Vec::new();
        if !(avail > eps) {
            return Ok(slots);
        }

        match self.spacing {
            Spacing::Count { count } => {
                let count = count as usize;
                if count == 0 {
                    return Ok(slots);
                }
                let lens: Vec<f64> = (0..count).map(|i| self.pieces[i % n].length).collect();
                let sum: f64 = lens.iter().sum();
                let (first, gap) = if !self.closed && count == 1 {
                    (begin + (avail - sum) * 0.5, 0.0)
                } else {
                    let gaps = if self.closed { count } else { count - 1 };
                    (begin, (avail - sum) / gaps as f64)
                };
                let mut cursor = first;
                for (i, len) in lens.iter().enumerate() {
                    slots.push(Slot {
                        piece: i % n,
                        start: cursor,
                        len: *len,
                    });
                    cursor += len + gap;
                }
            }
            Spacing::PieceLength | Spacing::Gap { .. } => {
                let gap = match self.spacing {
                    Spacing::Gap { gap } => gap,
                    _ => 0.0,
                };
                // A closed path needs room for the gap after the last piece.
                let tail = if self.closed { gap } else { 0.0 };
                let mut cursor = begin;
                let mut i = 0;
                loop {
                    let len = self.pieces[i % n].length;
                    if cursor + len + tail > end + eps {
                        break;
                    }
                    if slots.len() >= MAX_PLACEMENTS {
                        return Err(PathError::TooMany {
                            limit: MAX_PLACEMENTS,
                        });
                    }
                    slots.push(Slot {
                        piece: i % n,
                        start: cursor,
                        len,
                    });
                    cursor += len + gap;
                    i += 1;
                }
                if self.scale_to_fit {
                    if let Some(last) = slots.last() {
                        let used = last.start + last.len + tail - begin;
                        let factor = avail / used;
                        if factor > 1.0 + 1e-12 && factor <= 1.0 + MAX_STRETCH {
                            for slot in slots.iter_mut() {
                                slot.start = begin + (slot.start - begin) * factor;
                                slot.len *= factor;
                            }
                        }
                    }
                }
            }
        }
        Ok(slots)
    }
}

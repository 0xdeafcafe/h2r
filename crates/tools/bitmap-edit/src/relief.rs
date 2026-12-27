//! Layers of relief: paint on a picture of bumps that says how far a place
//! stands out, not what colour it is
//! (docs/tools/bitmap-edit/picture-document.md, "Relief").
//!
//! White stands out, black sinks in, and mid grey and clear are level with
//! the surface. The pixels under the layer are directions (red along the
//! picture, green down it, blue out of it), and each is leant by how steep
//! the paint is there. Where the paint is flat they stay as they are.

use crate::blend::luma;
use crate::canvas::Canvas;
use crate::document::{Document, Node, Place};
use crate::error::Error;
use crate::rect::Rect;

/// How far white stands over what is level, in pixels: a hard edge leans half
/// way over.
const DEPTH: f32 = 2.0;
/// A direction that lies flatter than this is read as this steep.
const FLATTEST: f32 = 0.05;

/// How far each pixel of `r` (inside `c`) stands out, -1 to 1.
fn heights(n: &Node, c: &Canvas, r: Rect) -> Vec<f32> {
    let mask = n.mask.as_ref().filter(|m| m.enabled);
    let mask = mask.map(|m| m.cover.read_rect(r).1);
    let (_, px) = c.read_rect(r);
    let each = px.chunks_exact(4).enumerate().map(|(i, p)| {
        let [red, green, blue, alpha] = [p[0], p[1], p[2], p[3]].map(|v| f32::from(v) / 255.0);
        let cover = mask.as_ref().map_or(1.0, |m| f32::from(m[i]) / 255.0);
        (luma([red, green, blue]) * 2.0 - 1.0) * alpha * cover * n.opacity
    });
    each.collect()
}

/// Leans the directions `out`, the pixels of `r`, by the paint `c` of `n`.
pub(crate) fn press(n: &Node, c: &Canvas, r: Rect, out: &mut [[f32; 4]]) {
    let wide = r.expand(1).intersect(c.bounds());
    let high = heights(n, c, wide);
    // The picture ends level with its last pixels.
    let at = |x: u32, y: u32| {
        let x = x.clamp(wide.x, wide.right() - 1) - wide.x;
        let y = y.clamp(wide.y, wide.bottom() - 1) - wide.y;
        high[(y * wide.w + x) as usize]
    };
    for (i, o) in out.iter_mut().enumerate() {
        let (x, y) = (r.x + i as u32 % r.w, r.y + i as u32 / r.w);
        let along = at(x + 1, y) - at(x.saturating_sub(1), y);
        let down = at(x, y + 1) - at(x, y.saturating_sub(1));
        if o[3] <= 0.0 || (along == 0.0 && down == 0.0) {
            continue;
        }
        let [nx, ny, nz] = [o[0], o[1], o[2]].map(|v| v * 2.0 - 1.0);
        let up = nz.max(FLATTEST);
        let lean = [
            nx / up - along * 0.5 * DEPTH,
            ny / up - down * 0.5 * DEPTH,
            1.0,
        ];
        let long = lean.iter().map(|v| v * v).sum::<f32>().sqrt();
        for (o, v) in o.iter_mut().zip(lean) {
            *o = v / long * 0.5 + 0.5;
        }
    }
}

/// Two layers of relief as the pixels of one: they add up.
pub(crate) fn join(under: &Node, over: &Node, r: Rect) -> Vec<u8> {
    let of = |n: &Node| match n.canvas() {
        Some(c) if n.visible => heights(n, c, r),
        _ => vec![0.0; r.w as usize * r.h as usize],
    };
    let each = of(under).into_iter().zip(of(over));
    each.flat_map(|(a, b)| {
        let high = (a + b).clamp(-1.0, 1.0);
        let ink = if high > 0.0 { 255 } else { 0 };
        [ink, ink, ink, (high.abs() * 255.0).round() as u8]
    })
    .collect()
}

/// The bumps of a level surface where the paint `rgba` (`width` by `height`)
/// says how far each place stands out, as a layer of relief has them.
pub fn bumps_of(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, Error> {
    const LEVEL: [u8; 4] = [128, 128, 255, 255];
    let mut d = Document::open("Bumps", Canvas::new(width, height, LEVEL)?);
    d.set_reliefs(true);
    let (id, whole) = (d.add_layer("Heights", Place::Top)?, d.bounds());
    d.write_pixels(id, whole, rgba)?;
    Ok(d.composite())
}

/// Whether every pixel of `rgba` is a grey: a picture of heights.
pub fn is_grey(rgba: &[u8]) -> bool {
    let mut each = rgba.chunks_exact(4);
    each.all(|p| p[3] == 0 || (p[0] == p[1] && p[1] == p[2]))
}

/// Why `over` can't be drawn into `under`, when one of them is relief.
pub(crate) fn apart(under: &Node, over: &Node) -> Result<(), Error> {
    let whole = || under.rgba().chunks_exact(4).all(|p| p[3] == 255);
    let (a, b) = (under.id, over.id);
    match (under.relief, over.relief) {
        (false, true) if !whole() => Err(Error::Params(format!(
            "layer {b} is pressed into more than {a}, the layer under it"
        ))),
        (true, false) => Err(Error::Params(format!(
            "layer {a} is pressed in and {b} lies over it: there is no one layer of the two"
        ))),
        _ => Ok(()),
    }
}

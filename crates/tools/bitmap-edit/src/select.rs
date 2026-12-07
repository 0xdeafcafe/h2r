//! The rectangle selection's pixels: moving or copying them within a layer
//! ([`crate::BitmapOp::Move`]) and placing a copied block at a point that
//! may hang off the layer ([`place`], [`paste`]).

use crate::canvas::Canvas;
use crate::color::Channels;
use crate::error::Error;
use crate::fill::fill_rect;
use crate::rect::Rect;

/// A `w` by `h` block put with its top left at (`x`, `y`) on a layer of
/// `bounds`: the part that lands on the layer, and the same part as a
/// rectangle of the block. `None` when none of it lands.
pub fn place(bounds: Rect, x: i64, y: i64, w: u32, h: u32) -> Option<(Rect, Rect)> {
    let x0 = x.max(i64::from(bounds.x));
    let y0 = y.max(i64::from(bounds.y));
    let x1 = (x + i64::from(w)).min(i64::from(bounds.right()));
    let y1 = (y + i64::from(h)).min(i64::from(bounds.bottom()));
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let dest = Rect::new(x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32);
    let src = Rect::new((x0 - x) as u32, (y0 - y) as u32, dest.w, dest.h);
    Some((dest, src))
}

/// `r` of a row-major RGBA block `width` wide.
pub fn crop(rgba: &[u8], width: u32, r: Rect) -> Vec<u8> {
    let mut out = Vec::with_capacity(r.w as usize * r.h as usize * 4);
    for y in r.y..r.bottom() {
        let at = (y as usize * width as usize + r.x as usize) * 4;
        out.extend_from_slice(&rgba[at..at + r.w as usize * 4]);
    }
    out
}

/// What a paste of a `w` by `h` block at (`x`, `y`) writes on a layer of
/// `bounds`: the rectangle it lands on and its pixels, cropped where it
/// hangs off the layer, so an [`crate::BitmapOp::Import`] of them writes
/// the bytes as they are (no resampling). `None` when none of it lands.
pub fn paste(bounds: Rect, x: i64, y: i64, w: u32, h: u32, rgba: &[u8]) -> Option<(Rect, Vec<u8>)> {
    if rgba.len() != w as usize * h as usize * 4 {
        return None;
    }
    let (dest, src) = place(bounds, x, y, w, h)?;
    Some((dest, crop(rgba, w, src)))
}

/// Moves the pixels of `r` (inside the canvas) by `by`, leaving `fill`
/// where they were, or copies them there (`copy`). What lands off the
/// canvas is dropped. Returns every pixel it may have changed.
pub fn move_pixels(
    canvas: &mut Canvas,
    r: Rect,
    by: [i32; 2],
    copy: bool,
    fill: [u8; 4],
) -> Result<Rect, Error> {
    if !canvas.bounds().encloses(r) || r.is_empty() {
        return Err(Error::Rect(format!(
            "{}x{} at {},{} is not inside the {}x{} layer",
            r.w,
            r.h,
            r.x,
            r.y,
            canvas.width(),
            canvas.height()
        )));
    }
    if by == [0, 0] {
        return Ok(Rect::default());
    }
    let (_, data) = canvas.read_rect(r);
    let mut dirty = Rect::default();
    if !copy {
        dirty = fill_rect(canvas, r, fill, Channels::ALL);
    }
    let (x, y) = (i64::from(r.x) + i64::from(by[0]), i64::from(r.y) + i64::from(by[1]));
    if let Some((dest, src)) = place(canvas.bounds(), x, y, r.w, r.h) {
        canvas.write_rect(dest, &crop(&data, r.w, src))?;
        dirty = dirty.union(dest);
    }
    Ok(dirty)
}

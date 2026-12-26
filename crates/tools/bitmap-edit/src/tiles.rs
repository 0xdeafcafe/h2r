//! An image in tiles of [`TILE`] pixels, each an `Arc`: what a
//! [`crate::Canvas`] (four bytes a pixel) and a [`crate::Mask`] (one) are
//! made of.
//!
//! Cloning clones the tile table, not the pixels, so an undo snapshot costs
//! a pointer per tile; a tile is copied the first time an edit after the
//! snapshot writes to it (`Arc::make_mut`). Which tiles an edit changed is
//! then a pointer comparison. An image of one colour holds one tile of each
//! size, however large it is.

use std::sync::Arc;

use crate::error::Error;
use crate::rect::Rect;

/// A tile's side, in pixels (edge tiles are smaller).
pub const TILE: u32 = 256;

/// Largest width or height.
pub const MAX_SIZE: u32 = 8192;

/// Checks a canvas size.
pub fn check_size(width: u32, height: u32) -> Result<(), Error> {
    if width == 0 || height == 0 {
        return Err(Error::Size(format!("{width}x{height} has no pixels")));
    }
    if width > MAX_SIZE || height > MAX_SIZE {
        return Err(Error::Size(format!(
            "{width}x{height} is over the {MAX_SIZE} pixel limit"
        )));
    }
    Ok(())
}

/// The tiles, `N` bytes a pixel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Tiles<const N: usize> {
    width: u32,
    height: u32,
    cols: u32,
    tiles: Vec<Arc<Vec<u8>>>,
}

impl<const N: usize> Tiles<N> {
    /// One value everywhere.
    pub fn new(width: u32, height: u32, fill: [u8; N]) -> Result<Self, Error> {
        check_size(width, height)?;
        let cols = width.div_ceil(TILE);
        let rows = height.div_ceil(TILE);
        let mut tiles = Vec::with_capacity((cols * rows) as usize);
        // One allocation per tile size: the inside, the right column, the
        // bottom row and the corner.
        let mut made: Vec<((u32, u32), Arc<Vec<u8>>)> = Vec::new();
        for ty in 0..rows {
            for tx in 0..cols {
                let size = (
                    (width - tx * TILE).min(TILE),
                    (height - ty * TILE).min(TILE),
                );
                let tile = match made.iter().find(|(s, _)| *s == size) {
                    Some((_, t)) => Arc::clone(t),
                    None => {
                        let t = Arc::new(fill.repeat((size.0 * size.1) as usize));
                        made.push((size, Arc::clone(&t)));
                        t
                    }
                };
                tiles.push(tile);
            }
        }
        Ok(Tiles {
            width,
            height,
            cols,
            tiles,
        })
    }

    /// `width * height * N` bytes, row-major.
    pub fn from_bytes(width: u32, height: u32, bytes: &[u8]) -> Result<Self, Error> {
        check_size(width, height)?;
        let need = width as usize * height as usize * N;
        if bytes.len() != need {
            return Err(Error::Rect(format!(
                "{width}x{height} needs {need} bytes, got {}",
                bytes.len()
            )));
        }
        let cols = width.div_ceil(TILE);
        let rows = height.div_ceil(TILE);
        let mut tiles = Vec::with_capacity((cols * rows) as usize);
        for ty in 0..rows {
            for tx in 0..cols {
                let (x, y) = (tx * TILE, ty * TILE);
                let tw = (width - x).min(TILE) as usize;
                let th = (height - y).min(TILE);
                let mut t = Vec::with_capacity(tw * th as usize * N);
                for row in y..y + th {
                    let o = (row as usize * width as usize + x as usize) * N;
                    t.extend_from_slice(&bytes[o..o + tw * N]);
                }
                tiles.push(Arc::new(t));
            }
        }
        Ok(Tiles {
            width,
            height,
            cols,
            tiles,
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.width, self.height)
    }

    pub fn cols(&self) -> u32 {
        self.cols
    }

    pub fn rows(&self) -> u32 {
        self.height.div_ceil(TILE)
    }

    fn index(&self, tx: u32, ty: u32) -> usize {
        (ty * self.cols + tx) as usize
    }

    pub fn tile_rect(&self, tx: u32, ty: u32) -> Rect {
        let x = tx * TILE;
        let y = ty * TILE;
        Rect::new(
            x,
            y,
            self.width.saturating_sub(x).min(TILE),
            self.height.saturating_sub(y).min(TILE),
        )
    }

    /// The tiles `r` (clipped) overlaps, as `(tx, ty)`, row by row.
    pub fn tiles_in(&self, r: Rect) -> Vec<(u32, u32)> {
        let r = r.intersect(self.bounds());
        if r.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for ty in r.y / TILE..=(r.bottom() - 1) / TILE {
            for tx in r.x / TILE..=(r.right() - 1) / TILE {
                out.push((tx, ty));
            }
        }
        out
    }

    /// The pixel at (`x`, `y`); zeros outside.
    pub fn get(&self, x: u32, y: u32) -> [u8; N] {
        let mut out = [0; N];
        if x >= self.width || y >= self.height {
            return out;
        }
        let (tx, ty) = (x / TILE, y / TILE);
        let tw = self.tile_rect(tx, ty).w;
        let o = ((y % TILE) * tw + (x % TILE)) as usize * N;
        out.copy_from_slice(&self.tiles[self.index(tx, ty)][o..o + N]);
        out
    }

    /// Writes one pixel (ignored outside).
    pub fn set(&mut self, x: u32, y: u32, px: [u8; N]) {
        if x >= self.width || y >= self.height {
            return;
        }
        let (tx, ty) = (x / TILE, y / TILE);
        let tw = self.tile_rect(tx, ty).w;
        let o = ((y % TILE) * tw + (x % TILE)) as usize * N;
        let i = self.index(tx, ty);
        Arc::make_mut(&mut self.tiles[i])[o..o + N].copy_from_slice(&px);
    }

    /// `r` clipped and its pixels, row-major.
    pub fn read_rect(&self, r: Rect) -> (Rect, Vec<u8>) {
        let r = r.intersect(self.bounds());
        let mut out = Vec::with_capacity(r.w as usize * r.h as usize * N);
        for y in r.y..r.bottom() {
            let mut x = r.x;
            while x < r.right() {
                let (tx, ty) = (x / TILE, y / TILE);
                let tile = self.tile_rect(tx, ty);
                let end = ((tx + 1) * TILE).min(r.right());
                let n = (end - x) as usize * N;
                let o = ((y % TILE) * tile.w + (x % TILE)) as usize * N;
                out.extend_from_slice(&self.tiles[self.index(tx, ty)][o..o + n]);
                x = end;
            }
        }
        (r, out)
    }

    /// Writes `bytes` (`r.w * r.h * N`) into `r`, which must lie inside.
    pub fn write_rect(&mut self, r: Rect, bytes: &[u8]) -> Result<(), Error> {
        if !self.bounds().encloses(r) {
            return Err(Error::Rect(format!(
                "{}x{} at {},{} is outside the {}x{} canvas",
                r.w, r.h, r.x, r.y, self.width, self.height
            )));
        }
        let need = r.w as usize * r.h as usize * N;
        if bytes.len() != need {
            return Err(Error::Rect(format!(
                "{}x{} needs {need} bytes, got {}",
                r.w,
                r.h,
                bytes.len()
            )));
        }
        let mut src = 0usize;
        for y in r.y..r.bottom() {
            let mut x = r.x;
            while x < r.right() {
                let (tx, ty) = (x / TILE, y / TILE);
                let tile = self.tile_rect(tx, ty);
                let end = ((tx + 1) * TILE).min(r.right());
                let n = (end - x) as usize * N;
                let o = ((y % TILE) * tile.w + (x % TILE)) as usize * N;
                let i = self.index(tx, ty);
                let t = Arc::make_mut(&mut self.tiles[i]);
                t[o..o + n].copy_from_slice(&bytes[src..src + n]);
                src += n;
                x = end;
            }
        }
        Ok(())
    }

    /// Writes `bytes` into `r` tile by tile, leaving alone each tile whose
    /// pixels are already those: an edit that puts back what is there copies
    /// no tile. `r` and `bytes` as [`Tiles::write_rect`]'s. Returns the
    /// rectangle over the tiles' parts that changed.
    pub fn write_changed(&mut self, r: Rect, bytes: &[u8]) -> Result<Rect, Error> {
        if !self.bounds().encloses(r) || bytes.len() != r.w as usize * r.h as usize * N {
            // The same refusals, by the same words.
            self.write_rect(r, bytes)?;
            return Ok(r);
        }
        let mut dirty = Rect::default();
        for (tx, ty) in self.tiles_in(r) {
            let part = self.tile_rect(tx, ty).intersect(r);
            let mut new = Vec::with_capacity(part.w as usize * part.h as usize * N);
            for y in part.y..part.bottom() {
                let o = ((y - r.y) as usize * r.w as usize + (part.x - r.x) as usize) * N;
                new.extend_from_slice(&bytes[o..o + part.w as usize * N]);
            }
            if self.read_rect(part).1 != new {
                self.write_rect(part, &new)?;
                dirty = dirty.union(part);
            }
        }
        Ok(dirty)
    }

    /// Whether tile (`tx`, `ty`) is the same allocation in both.
    pub fn shares_tile(&self, other: &Self, tx: u32, ty: u32) -> bool {
        self.width == other.width
            && self.height == other.height
            && tx < self.cols
            && ty < self.rows()
            && Arc::ptr_eq(
                &self.tiles[self.index(tx, ty)],
                &other.tiles[other.index(tx, ty)],
            )
    }

    /// The tiles whose allocation differs from `other`'s: all of them for
    /// an image of another size.
    pub fn changed_tiles(&self, other: &Self) -> Vec<(u32, u32)> {
        let mut all = self.tiles_in(self.bounds());
        if self.width == other.width && self.height == other.height {
            all.retain(|&(tx, ty)| !self.shares_tile(other, tx, ty));
        }
        all
    }

    /// The union of the changed tiles' rectangles.
    pub fn changed_rect(&self, other: &Self) -> Rect {
        self.changed_tiles(other)
            .into_iter()
            .fold(Rect::default(), |acc, (tx, ty)| {
                acc.union(self.tile_rect(tx, ty))
            })
    }

    /// Adds each tile's allocation and its bytes to `into`, so what several
    /// images hold together is counted once.
    pub fn count_into(&self, into: &mut std::collections::BTreeMap<usize, usize>) {
        for t in &self.tiles {
            into.insert(Arc::as_ptr(t) as usize, t.len());
        }
    }
}

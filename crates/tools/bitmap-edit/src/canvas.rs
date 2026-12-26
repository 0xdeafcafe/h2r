//! The canvas: one RGBA8 image in shared tiles of [`TILE`] pixels
//! ([`crate::tiles`]).
//!
//! Which tiles an edit changed is a pointer comparison
//! ([`Canvas::changed_tiles`]), which is what the encoder (a tile no stroke
//! touched keeps its stored blocks) and the live preview (the touched
//! rectangle only) read.

use crate::error::Error;
use crate::rect::Rect;
use crate::tiles::Tiles;
pub use crate::tiles::{MAX_SIZE, TILE, check_size};

/// A tiled RGBA8 image (straight alpha, sRGB-encoded colour).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Canvas(Tiles<4>);

impl Canvas {
    /// A canvas of one colour.
    pub fn new(width: u32, height: u32, fill: [u8; 4]) -> Result<Canvas, Error> {
        Ok(Canvas(Tiles::new(width, height, fill)?))
    }

    /// A canvas of `width * height * 4` bytes, row-major `R,G,B,A`.
    pub fn from_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<Canvas, Error> {
        Ok(Canvas(Tiles::from_bytes(width, height, rgba)?))
    }

    pub fn width(&self) -> u32 {
        self.0.width()
    }

    pub fn height(&self) -> u32 {
        self.0.height()
    }

    /// The whole canvas.
    pub fn bounds(&self) -> Rect {
        self.0.bounds()
    }

    /// Tiles per row.
    pub fn tile_cols(&self) -> u32 {
        self.0.cols()
    }

    /// Tile rows.
    pub fn tile_rows(&self) -> u32 {
        self.0.rows()
    }

    /// The pixels a tile covers.
    pub fn tile_rect(&self, tx: u32, ty: u32) -> Rect {
        self.0.tile_rect(tx, ty)
    }

    /// The tiles `r` (clipped to the canvas) overlaps, as `(tx, ty)`.
    pub fn tiles_in(&self, r: Rect) -> Vec<(u32, u32)> {
        self.0.tiles_in(r)
    }

    /// The pixel at (`x`, `y`); transparent black outside.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        self.0.get(x, y)
    }

    /// The pixel at (`x`, `y`), a place that may be off the canvas on any
    /// side; transparent black there.
    pub fn pixel_at(&self, x: i64, y: i64) -> [u8; 4] {
        if x < 0 || y < 0 || x >= i64::from(self.width()) || y >= i64::from(self.height()) {
            return [0; 4];
        }
        self.pixel(x as u32, y as u32)
    }

    /// Writes one pixel (ignored outside the canvas).
    pub fn set_pixel(&mut self, x: u32, y: u32, px: [u8; 4]) {
        self.0.set(x, y, px);
    }

    /// `r` clipped to the canvas and its pixels, row-major.
    pub fn read_rect(&self, r: Rect) -> (Rect, Vec<u8>) {
        self.0.read_rect(r)
    }

    /// Every pixel, row-major.
    pub fn to_rgba(&self) -> Vec<u8> {
        self.read_rect(self.bounds()).1
    }

    /// Writes `rgba` (`r.w * r.h * 4` bytes) into `r`, which must lie
    /// inside the canvas.
    pub fn write_rect(&mut self, r: Rect, rgba: &[u8]) -> Result<(), Error> {
        self.0.write_rect(r, rgba)
    }

    /// As [`Canvas::write_rect`], copying only the tiles whose pixels
    /// change. Returns the rectangle over what changed.
    pub fn write_changed(&mut self, r: Rect, rgba: &[u8]) -> Result<Rect, Error> {
        self.0.write_changed(r, rgba)
    }

    /// Whether tile (`tx`, `ty`) is the same allocation in both canvases.
    pub fn shares_tile(&self, other: &Canvas, tx: u32, ty: u32) -> bool {
        self.0.shares_tile(&other.0, tx, ty)
    }

    /// The tiles whose allocation differs from `other`'s: all of them for
    /// a canvas of another size. A tile written to and then written back
    /// to its old bytes still counts; an undo that restores a snapshot
    /// does not.
    pub fn changed_tiles(&self, other: &Canvas) -> Vec<(u32, u32)> {
        self.0.changed_tiles(&other.0)
    }

    /// How many tiles this canvas shares with `other`.
    pub fn shared_tile_count(&self, other: &Canvas) -> usize {
        let total = self.tiles_in(self.bounds()).len();
        total - self.changed_tiles(other).len()
    }

    /// The union of the changed tiles' rectangles.
    pub fn changed_rect(&self, other: &Canvas) -> Rect {
        self.0.changed_rect(&other.0)
    }

    /// How many pixels differ from `other`'s; every pixel for a canvas of
    /// another size.
    pub fn changed_pixels(&self, other: &Canvas) -> usize {
        if self.bounds() != other.bounds() {
            return self.width() as usize * self.height() as usize;
        }
        self.changed_tiles(other)
            .into_iter()
            .map(|(tx, ty)| {
                let r = self.tile_rect(tx, ty);
                let (a, b) = (self.read_rect(r).1, other.read_rect(r).1);
                a.chunks_exact(4)
                    .zip(b.chunks_exact(4))
                    .filter(|(a, b)| a != b)
                    .count()
            })
            .sum()
    }

    pub(crate) fn count_into(&self, into: &mut std::collections::BTreeMap<usize, usize>) {
        self.0.count_into(into);
    }
}

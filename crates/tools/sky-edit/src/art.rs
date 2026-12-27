//! The pictures a sky names: its backdrop's panorama, and the art on its
//! bodies, its ring and its pieces.

use std::collections::BTreeMap;

use crate::doc::{Backdrop, Kind, Sky};
use crate::panorama::linear;
use crate::{Panorama, Result, Vec3, bad, mix};

/// The longest side a picture on a body or a ring has.
pub const MAX_SIDE: usize = 8192;

/// A decoded picture for a body or a ring: linear colour, and how much of
/// what is behind it hides.
#[derive(Clone, Debug, PartialEq)]
pub struct Art {
    width: usize,
    height: usize,
    /// Rows from the top.
    pixels: Vec<[f32; 4]>,
}

/// What a sky's pictures are, by the names the document gives them.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pictures<'a> {
    pub backdrop: Option<&'a Panorama>,
    /// A body or a ring whose picture is not among them is drawn plain:
    /// [`Sky::wants`] says which are named, so a caller can say which are
    /// missing.
    pub art: Option<&'a BTreeMap<String, Art>>,
}

impl<'a> Pictures<'a> {
    pub(crate) fn art(&self, name: Option<&String>) -> Option<&'a Art> {
        self.art?.get(name?)
    }
}

impl Art {
    /// From a decoded picture: 4 bytes a pixel, sRGB with straight alpha.
    pub fn from_rgba8(width: usize, height: usize, bytes: &[u8]) -> Result<Art> {
        if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
            return Err(bad("picture", format!("{width} x {height}: a side is 1 to {MAX_SIDE} pixels")));
        }
        if bytes.len() != width * height * 4 {
            return Err(bad("picture", format!("{} bytes for {width} x {height}", bytes.len())));
        }
        let known: Vec<f32> = (0..=255).map(linear).collect();
        let pixels = bytes
            .chunks_exact(4)
            .map(|p| {
                let [r, g, b] = [p[0], p[1], p[2]].map(|v| known[usize::from(v)]);
                [r, g, b, f32::from(p[3]) / 255.0]
            })
            .collect();
        Ok(Art { width, height, pixels })
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    /// Rows from the top, a pixel its linear colour and its cover.
    pub fn pixels(&self) -> &[[f32; 4]] {
        &self.pixels
    }

    /// The colour and the cover at a place on it, both 0 to 1 from its top
    /// left, smoothed between four pixels and held at its edges.
    pub fn sample(&self, u: f32, v: f32) -> (Vec3, f32) {
        let place = |t: f32, side: usize| {
            let t = (t * side as f32 - 0.5).clamp(0.0, (side - 1) as f32);
            (t as usize, (t as usize + 1).min(side - 1), t.fract())
        };
        let (left, right, tx) = place(u, self.width);
        let (top, bottom, ty) = place(v, self.height);
        let at = |x: usize, y: usize| self.pixels[y * self.width + x];
        let of = |i: usize| {
            mix(mix(at(left, top)[i], at(right, top)[i], tx), mix(at(left, bottom)[i], at(right, bottom)[i], tx), ty)
        };
        ([of(0), of(1), of(2)], of(3))
    }
}

/// The pictures a sky names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wants<'a> {
    pub backdrop: Option<&'a str>,
    /// Each once, in the layers' order.
    pub art: Vec<&'a str>,
}

impl Sky {
    /// The pictures it names, hidden layers left out.
    pub fn wants(&self) -> Wants<'_> {
        let mut out = Wants::default();
        if let Backdrop::Picture(picture) = &self.backdrop {
            out.backdrop = Some(&picture.name);
        }
        for layer in self.layers.iter().filter(|l| !l.hidden) {
            let art = match &layer.kind {
                Kind::Moon(orb) | Kind::Planet(orb) => orb.art.as_deref(),
                Kind::Ring(ring) => ring.art.as_deref(),
                Kind::Piece(piece) => piece.art.as_deref(),
                _ => None,
            };
            if let Some(name) = art.filter(|n| !out.art.contains(n)) {
                out.art.push(name);
            }
        }
        out
    }

    /// The meshes of the map's own it is made of, each once, hidden layers
    /// left out.
    pub fn meshes(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        for (_, piece) in self.pieces() {
            if let crate::Cut::Own { mesh } = &piece.from
                && !out.contains(&&**mesh)
            {
                out.push(mesh);
            }
        }
        out
    }
}

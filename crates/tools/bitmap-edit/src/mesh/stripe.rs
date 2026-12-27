//! A stripe laid on a model: bands of one colour, each as wide on the model
//! wherever it goes, worked back through the UVs into every piece of the
//! picture it meets.
//!
//! A band is the part of the model between two flat cuts across
//! [`Stripe::along`]. [`Around`] says which of the faces there wear it. The
//! layer it is on keeps the [`Stripe`], so it can be moved, widened and
//! coloured for as long as nobody paints on that layer; its pixels are the
//! layer's as any others are.

use serde::{Deserialize, Serialize};

use super::{MeshMap, NONE, V3, apart, dot, pixel, unit};
use crate::canvas::Canvas;
use crate::document::{Content, Document, NodeId, Place, StepKind, find_mut};
use crate::error::Error;

/// How far a face may be turned from the way [`Stripe::facing`] looks and
/// still be on that side: the cosine of 60 degrees.
const SIDE: f64 = 0.5;
/// Most bands a stripe has.
const MOST_BANDS: usize = 64;
/// Most pixels looked at for one stripe, over all the faces. Ground that a
/// picture repeats over has every pixel on thousands of them.
const MOST_WORK: u64 = 1 << 27;
/// How far round a pixel the old wear is told from, as a share of the
/// picture's longer side.
const ROUND: u32 = 32;
/// What is added to a brightness before two are compared, so that dark
/// pixels are not all wear.
const DARK: f32 = 8.0;
/// How much darker and lighter the old wear makes the colour at most.
const WEAR: [f32; 2] = [0.25, 1.75];

/// Which faces a band is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Around {
    /// Those that look the way the place it was put on does.
    Flat,
    /// All of them: a ring.
    #[default]
    Round,
    /// Those on that side and those on the far side.
    Through,
}

/// Bands of one colour across a model, in its own units.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stripe {
    #[serde(default)]
    pub around: Around,
    /// The way the bands follow one another; each lies across it.
    pub along: [f32; 3],
    /// The way the surface looks where it was put.
    pub facing: [f32; 3],
    /// Where the middle of each band is along [`Stripe::along`].
    pub bands: Vec<f32>,
    pub wide: f32,
    /// How much of a band fades out at its edges, 0 to 1.
    #[serde(default)]
    pub edge: f32,
    pub colour: [u8; 4],
    /// How much of the light and dark of the picture's lowest layer shows in
    /// the colour, 0 to 1.
    #[serde(default)]
    pub wear: f32,
    /// The parts of the model it leaves alone, by the names its owner has
    /// for them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skips: Vec<String>,
}

/// A stripe on the picture.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Banded {
    /// The pixels it covers and how much of each, in order.
    pub pixels: Vec<(u32, u32, f32)>,
    /// The faces it is on, in order.
    pub faces: Vec<u32>,
}

/// A line round a band, on the picture in pixels and on the model.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BandLine {
    pub on_picture: [[f32; 2]; 2],
    pub on_model: [[f32; 3]; 2],
}

/// A stripe whose numbers are sound.
struct Sound<'a> {
    of: &'a Stripe,
    along: V3,
    facing: V3,
    half: f64,
}

impl Stripe {
    /// Where the place `at` of the model is along the bands' way.
    pub fn place_of(&self, at: [f32; 3]) -> f32 {
        unit(self.along.map(f64::from)).map_or(0.0, |way| dot(way, at.map(f64::from)) as f32)
    }

    /// The band `place` is on or is nearest to, and how far it is from its
    /// middle.
    pub fn nearest(&self, place: f32) -> Option<(usize, f32)> {
        let apart = self.bands.iter().map(|b| place - b).enumerate();
        apart.min_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
    }

    fn sound(&self) -> Result<Sound<'_>, Error> {
        let bad = |why: &str| Err(Error::Params(format!("a stripe {why}")));
        let whole = |v: &[f32; 3]| v.iter().all(|v| v.is_finite());
        if !whole(&self.along) || !whole(&self.facing) {
            return bad("has to go some way");
        }
        let (Some(along), Some(facing)) = (
            unit(self.along.map(f64::from)),
            unit(self.facing.map(f64::from)),
        ) else {
            return bad("has to go some way");
        };
        if self.bands.is_empty() || self.bands.len() > MOST_BANDS {
            return bad(&format!("has 1 to {MOST_BANDS} bands"));
        }
        if !self.bands.iter().all(|b| b.abs() <= 1e6) {
            return bad("has a band that is nowhere");
        }
        if !(self.wide > 0.0 && self.wide <= 1e6) {
            return bad(&format!("is wider than nothing, and {} is not", self.wide));
        }
        if !(0.0..=1.0).contains(&self.edge) || !(0.0..=1.0).contains(&self.wear) {
            return bad("fades out and shows the wear by 0 to 1");
        }
        Ok(Sound {
            of: self,
            along,
            facing,
            half: f64::from(self.wide) * 0.5,
        })
    }
}

impl Sound<'_> {
    fn takes(&self, normal: V3) -> bool {
        let turned = dot(normal, self.facing);
        match self.of.around {
            Around::Flat => turned >= SIDE,
            Around::Round => true,
            Around::Through => turned.abs() >= SIDE,
        }
    }

    /// The parts of the way that have a band, in order; two bands that meet
    /// are one.
    fn spans(&self) -> Vec<[f64; 2]> {
        let mut all: Vec<[f64; 2]> = self
            .of
            .bands
            .iter()
            .map(|b| [f64::from(*b) - self.half, f64::from(*b) + self.half])
            .collect();
        all.sort_unstable_by(|a, b| a[0].total_cmp(&b[0]));
        let mut out: Vec<[f64; 2]> = Vec::new();
        for [from, to] in all {
            match out.last_mut() {
                Some(last) if from <= last[1] => last[1] = last[1].max(to),
                _ => out.push([from, to]),
            }
        }
        out
    }

    /// How much of a pixel at `at` that is `wide` along the way is covered.
    fn cover(&self, at: f64, wide: f64) -> f32 {
        let wide = wide.max(1e-9);
        let solid = self.half * (1.0 - f64::from(self.of.edge)) - wide * 0.5;
        let end = self.half + wide * 0.5;
        // A band thinner than the pixel has no more of it than its width, of
        // which a soft edge is half there. Between two pixels it is part on
        // each.
        let most = (self.half * (2.0 - f64::from(self.of.edge)) / wide).min(1.0);
        let covers = |b: &f32| ((end - (at - f64::from(*b)).abs()) / (end - solid)).clamp(0.0, most);
        self.of.bands.iter().map(covers).fold(0.0, f64::max) as f32
    }
}

fn mix<const N: usize>(a: [f64; N], b: [f64; N], k: f64) -> [f32; N] {
    std::array::from_fn(|i| (a[i] + (b[i] - a[i]) * k) as f32)
}

impl MeshMap {
    /// Where `stripe` lies on the picture. `leave` says which faces, by
    /// number, it is not on; past its end none are.
    pub fn stripe(&self, stripe: &Stripe, leave: &[bool]) -> Result<Banded, Error> {
        let s = stripe.sound()?;
        let spans = s.spans();
        let mut work = 0u64;
        let mut covered: Vec<(u32, f32)> = Vec::new();
        let mut on = Vec::new();
        for (n, f) in self.faces.iter().enumerate() {
            let Some(f) = f else { continue };
            if leave.get(n) == Some(&true) || !s.takes(f.normal) {
                continue;
            }
            let ends = f.p.map(|p| dot(p, s.along));
            let (lo, hi) = (
                ends[0].min(ends[1]).min(ends[2]),
                ends[0].max(ends[1]).max(ends[2]),
            );
            // How far along the way a pixel goes.
            let wide = dot(f.across, s.along).hypot(dot(f.down, s.along));
            let more = wide * (f64::from(self.pad) + 1.0) * std::f64::consts::SQRT_2;
            let meets = |by: f64| spans.iter().any(|[a, b]| *a <= hi + by && *b >= lo - by);
            if !meets(more) {
                continue;
            }
            if meets(0.0) {
                on.push(n as u32);
            }
            let ([x0, y0], [x1, y1]) = f.pixels();
            let pad = i64::from(self.pad);
            work += ((x1 - x0 + 2 * pad) * (y1 - y0 + 2 * pad)) as u64;
            if work > MOST_WORK {
                return Err(Error::Params(
                    "the picture repeats too often on it for a stripe".to_owned(),
                ));
            }
            for y in y0 - pad..y1 + pad {
                for x in x0 - pad..x1 + pad {
                    let i = pixel(self.width, self.height, x, y);
                    let home = self.home[i as usize];
                    if home == NONE {
                        continue;
                    }
                    let (dx, dy) = apart(self.width, self.height, i, home, true);
                    if !f.holds(x + dx, y + dy) {
                        continue;
                    }
                    let c = s.cover(dot(f.place(x, y), s.along), wide);
                    if c > 0.0 {
                        covered.push((i, c));
                    }
                }
            }
        }
        // The most of any face a pixel is on.
        covered.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)));
        covered.dedup_by_key(|p| p.0);
        let pixels = covered.into_iter();
        Ok(Banded {
            pixels: pixels
                .map(|(i, c)| (i % self.width, i / self.width, c))
                .collect(),
            faces: on,
        })
    }

    /// The faces the bands of `stripe` are on, in order, as
    /// [`MeshMap::stripe`] has them.
    pub fn stripe_faces(&self, stripe: &Stripe, leave: &[bool]) -> Result<Vec<u32>, Error> {
        let s = stripe.sound()?;
        let spans = s.spans();
        let on = self.laid().filter(|(n, f)| {
            let ends = f.p.map(|p| dot(p, s.along));
            let (lo, hi) = (
                ends[0].min(ends[1]).min(ends[2]),
                ends[0].max(ends[1]).max(ends[2]),
            );
            leave.get(*n as usize) != Some(&true)
                && s.takes(f.normal)
                && spans.iter().any(|[a, b]| *a <= hi && *b >= lo)
        });
        Ok(on.map(|(n, _)| n).collect())
    }

    /// How far along the way `along` a pixel across the picture goes on face
    /// `n`, and a pixel down it.
    pub fn way_on(&self, n: u32, along: [f32; 3]) -> Option<[f32; 2]> {
        let f = self.faces.get(n as usize)?.as_ref()?;
        let along = unit(along.map(f64::from))?;
        Some([dot(f.across, along) as f32, dot(f.down, along) as f32])
    }

    /// The lines round the bands of `stripe` on `faces`: its cuts, and what
    /// is between them of each side a face has alone. `alone` says whether
    /// side `k` of a face, from its corner `k` to the next, is such a one.
    pub fn stripe_lines(
        &self,
        stripe: &Stripe,
        faces: &[u32],
        alone: impl Fn(u32, usize) -> bool,
    ) -> Result<Vec<BandLine>, Error> {
        let s = stripe.sound()?;
        let spans = s.spans();
        let size = [f64::from(self.width), f64::from(self.height)];
        let mut out = Vec::new();
        for n in faces {
            let Some(Some(f)) = self.faces.get(*n as usize) else {
                continue;
            };
            let ends = f.p.map(|p| dot(p, s.along));
            // All of them on the one copy of a picture that repeats.
            let off = [0, 1].map(|i| {
                let mid = (f.t[0][i] + f.t[1][i] + f.t[2][i]) / 3.0;
                (mid / size[i]).floor() * size[i]
            });
            let t = f.t.map(|t| [t[0] - off[0], t[1] - off[1]]);
            let on = |k: usize, share: f64| {
                let to = (k + 1) % 3;
                (mix(t[k], t[to], share), mix(f.p[k], f.p[to], share))
            };
            let mut line = |a: ([f32; 2], [f32; 3]), b: ([f32; 2], [f32; 3])| {
                out.push(BandLine {
                    on_picture: [a.0, b.0],
                    on_model: [a.1, b.1],
                });
            };
            for [from, to] in &spans {
                for cut in [*from, *to] {
                    // A cut through a corner goes through one of its sides.
                    let mut met = (0..3)
                        .filter(|k| (ends[*k] < cut) != (ends[(*k + 1) % 3] < cut))
                        .map(|k| on(k, (cut - ends[k]) / (ends[(k + 1) % 3] - ends[k])));
                    if let (Some(a), Some(b)) = (met.next(), met.next()) {
                        line(a, b);
                    }
                }
                for k in (0..3).filter(|k| alone(*n, *k)) {
                    let (a, b) = (ends[k], ends[(k + 1) % 3]);
                    let (lo, hi) = (a.min(b), a.max(b));
                    if hi < *from || lo > *to {
                        continue;
                    }
                    if hi - lo < 1e-9 {
                        line(on(k, 0.0), on(k, 1.0));
                        continue;
                    }
                    let share = |at: f64| ((at - a) / (b - a)).clamp(0.0, 1.0);
                    line(on(k, share(*from)), on(k, share(*to)));
                }
            }
        }
        Ok(out)
    }
}

/// How much lighter or darker than what is round it each pixel of `under`
/// is, 1 being as light: the old wear, without the picture's own colours.
fn old_wear(under: &Canvas) -> Vec<f32> {
    let (w, h) = (under.width() as usize, under.height() as usize);
    let light: Vec<f32> = under
        .to_rgba()
        .chunks_exact(4)
        .map(|p| f32::from(p[0]) * 0.299 + f32::from(p[1]) * 0.587 + f32::from(p[2]) * 0.114)
        .collect();
    // The sum of all that is over and left of a place.
    let mut sums = vec![0.0f64; (w + 1) * (h + 1)];
    for y in 0..h {
        let mut row = 0.0;
        for x in 0..w {
            row += f64::from(light[y * w + x]);
            sums[(y + 1) * (w + 1) + x + 1] = sums[y * (w + 1) + x + 1] + row;
        }
    }
    let by = (w.max(h) / ROUND as usize).max(2);
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        let (y0, y1) = (y.saturating_sub(by), (y + by + 1).min(h));
        for x in 0..w {
            let (x0, x1) = (x.saturating_sub(by), (x + by + 1).min(w));
            let at = |x: usize, y: usize| sums[y * (w + 1) + x];
            let sum = at(x1, y1) - at(x0, y1) - at(x1, y0) + at(x0, y0);
            let mean = sum as f32 / ((x1 - x0) * (y1 - y0)) as f32;
            out.push((light[y * w + x] + DARK) / (mean + DARK));
        }
    }
    out
}

impl Document {
    /// The pixels of `stripe` on a clear canvas, and the faces it is on.
    fn draw_stripe(
        &self,
        stripe: &Stripe,
        map: &MeshMap,
        leave: &[bool],
        layer: Option<NodeId>,
    ) -> Result<(Canvas, Vec<u32>), Error> {
        if (map.width, map.height) != (self.width(), self.height()) {
            return Err(Error::Params(
                "the model is laid on a picture of another size".to_owned(),
            ));
        }
        let banded = map.stripe(stripe, leave)?;
        let lowest = self.nodes().first().filter(|n| Some(n.id) != layer);
        let under = lowest.and_then(|n| n.canvas());
        let worn = under.filter(|_| stripe.wear > 0.0).map(old_wear);
        let mut px = vec![0u8; self.width() as usize * self.height() as usize * 4];
        let [r, g, b, a] = stripe.colour;
        for (x, y, cover) in banded.pixels {
            let i = (y * self.width() + x) as usize;
            let alpha = (f32::from(a) * cover).round() as u8;
            if alpha == 0 {
                continue;
            }
            let light = worn.as_ref().map_or(1.0, |w| {
                1.0 + (w[i].clamp(WEAR[0], WEAR[1]) - 1.0) * stripe.wear
            });
            let [r, g, b] =
                [r, g, b].map(|v| (f32::from(v) * light).round().clamp(0.0, 255.0) as u8);
            px[i * 4..i * 4 + 4].copy_from_slice(&[r, g, b, alpha]);
        }
        let canvas = Canvas::from_rgba(self.width(), self.height(), &px)?;
        Ok((canvas, banded.faces))
    }

    /// A layer with `stripe` on it, laid on the model `map` is of, and the
    /// faces it is on. `leave` is as in [`MeshMap::stripe`].
    pub fn add_stripe(
        &mut self,
        name: &str,
        stripe: &Stripe,
        map: &MeshMap,
        leave: &[bool],
        place: Place,
    ) -> Result<(NodeId, Vec<u32>), Error> {
        let (canvas, faces) = self.draw_stripe(stripe, map, leave, None)?;
        let id = self.add_with(name, Content::Pixels(canvas), place, |n| {
            n.stripe = Some(stripe.clone());
        })?;
        Ok((id, faces))
    }

    /// Lays a stripe layer again as `stripe` says: one step when anything of
    /// it changed. Answers the faces it is on.
    pub fn set_stripe(
        &mut self,
        id: NodeId,
        stripe: &Stripe,
        map: &MeshMap,
        leave: &[bool],
    ) -> Result<Vec<u32>, Error> {
        let node = self.node(id).ok_or(Error::NoNode(id))?;
        let Some(now) = &node.stripe else {
            return Err(Error::Params(format!("layer {id} is no stripe")));
        };
        let same = now == stripe;
        let (canvas, faces) = self.draw_stripe(stripe, map, leave, Some(id))?;
        // Drawn anew it shares no tile with the layer, so its pixels are
        // what says whether anything changed.
        if same && node.canvas().is_some_and(|c| c.changed_pixels(&canvas) == 0) {
            return Ok(faces);
        }
        self.edit(StepKind::Structure, |s| {
            let n = find_mut(&mut s.nodes, id).ok_or(Error::NoNode(id))?;
            n.content = Content::Pixels(canvas);
            n.stripe = Some(stripe.clone());
            Ok(Some(()))
        })?;
        Ok(faces)
    }

    /// Says that a layer's pixels are `stripe`, as a file that was read has
    /// it: it can be laid again, and is not drawn here.
    pub fn say_stripe(&mut self, id: NodeId, stripe: Stripe) -> Result<(), Error> {
        stripe.sound()?;
        self.canvas(id)?;
        self.edit(StepKind::Structure, |s| {
            let n = find_mut(&mut s.nodes, id).ok_or(Error::NoNode(id))?;
            n.stripe = Some(stripe);
            Ok(Some(()))
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "stripe_tests.rs"]
mod tests;

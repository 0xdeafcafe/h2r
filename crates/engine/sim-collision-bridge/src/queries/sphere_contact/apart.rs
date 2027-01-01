//! What a contact sweep can leave out: a corner, an edge or a face that the
//! whole sweep stays clear of. The sweep's own arithmetic finds no hit on
//! those, one guest operation at a time, and a level with fine ground gives
//! it hundreds in a query. Here each is judged in `f64` with room to spare
//! for the rounding of the guest's `binary32`; what is not surely clear goes
//! the long way, so the answer is the same.
//!
//! Only the registers and the stack below the query are left different, and
//! retail reads neither. The comparisons with the lifted query do, so nothing
//! is left out until the game asks ([`leave_out`]).

use super::*;
use sim_collision::queries::contact::Ray;
use std::sync::atomic::{AtomicBool, Ordering};

static LEAVE_OUT: AtomicBool = AtomicBool::new(false);

/// Leaves out what a sweep is surely clear of, from here on.
pub fn leave_out(on: bool) {
    LEAVE_OUT.store(on, Ordering::Relaxed);
}

pub(super) type V = [f64; 3];

/// Room for rounding: some of everything, more with size.
const ROOM: f64 = 0.01;
/// An edge nearer the sweep's own direction than this (the square of a sine)
/// is judged by the guest's arithmetic alone: there its rounding decides.
const ALONG: f64 = 1e-2;

fn real(bits: u32) -> f64 {
    f64::from(f32::from_bits(bits))
}

fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] - b[i])
}

fn size(a: V) -> f64 {
    a[0].abs() + a[1].abs() + a[2].abs()
}

/// One sweep, from `start` by `delta`.
#[derive(Clone, Copy)]
pub(super) struct Path {
    start: V,
    delta: V,
    long: f64,
}

impl Path {
    /// `None` while everything goes the long way.
    pub(super) fn of(ray: Ray) -> Option<Path> {
        LEAVE_OUT.load(Ordering::Relaxed).then(|| Path::new(ray))
    }

    fn new(ray: Ray) -> Path {
        let (start, delta) = (ray.start.map(real), ray.delta.map(real));
        Path { start, delta, long: dot(delta, delta) }
    }

    /// Clear of the ball at `centre`.
    pub(super) fn clears_ball(&self, centre: V, radius: f64) -> bool {
        let away = sub(centre, self.start);
        let t = if self.long > 0.0 { (dot(away, self.delta) / self.long).clamp(0.0, 1.0) } else { 0.0 };
        let gap: V = std::array::from_fn(|i| away[i] - t * self.delta[i]);
        let reach = radius.abs() + ROOM + 0.01 * (size(away) + size(self.delta));
        dot(gap, gap) > reach * reach
    }

    /// Clear of the rod of `radius` from `base` along `axis`.
    pub(super) fn clears_rod(&self, base: V, axis: V, radius: f64) -> bool {
        let (d, a) = (self.delta, axis);
        let (dd, aa, da) = (self.long, dot(a, a), dot(d, a));
        let across = dd * aa - da * da;
        // Written so that a number that is none goes the long way.
        if !(across > ALONG * dd * aa) {
            return false;
        }
        let r = sub(self.start, base);
        let (dr, ar) = (dot(d, r), dot(a, r));
        // The nearest two points of the lines, then of the stretches.
        let s = ((da * ar - dr * aa) / across).clamp(0.0, 1.0);
        let t = ((da * s + ar) / aa).clamp(0.0, 1.0);
        let s = ((da * t - dr) / dd).clamp(0.0, 1.0);
        let gap: V = std::array::from_fn(|i| r[i] + s * d[i] - t * a[i]);
        let reach = radius.abs() + ROOM + 0.02 * (size(r) + size(d) + size(a));
        dot(gap, gap) > reach * reach
    }

    /// Clear of the slab `thick` deep on a face's plane.
    pub(super) fn clears_slab(&self, normal: V, distance: f64, thick: f64) -> bool {
        let from = dot(normal, self.start) - distance;
        let to = from + dot(normal, self.delta);
        let room = ROOM + 1e-5 * (size(self.start) + distance.abs());
        from.min(to) > thick + room || from.max(to) < -room
    }

    /// The sweep laid on a face's plane, on the two axes `i` and `j`.
    fn laid(&self, normal: V, distance: f64, [i, j]: [usize; 2]) -> [[f64; 2]; 2] {
        let from = dot(normal, self.start) - distance;
        let speed = dot(normal, self.delta);
        let at = |k: usize| self.start[k] - normal[k] * from;
        let by = |k: usize| self.delta[k] - normal[k] * speed;
        [[at(i), at(j)], [at(i) + by(i), at(j) + by(j)]]
    }
}

/// Whether a stretch on a plane is clear of the box round `corners`.
fn clears_box(line: [[f64; 2]; 2], corners: impl Iterator<Item = [f64; 2]>) -> bool {
    let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    let mut all = true;
    for p in corners {
        for k in 0..2 {
            all &= p[k].is_finite();
            low[k] = low[k].min(p[k]);
            high[k] = high[k].max(p[k]);
        }
    }
    all && (0..2).any(|k| {
        let room = 5.0 * ROOM + 1e-5 * (line[0][k].abs() + line[1][k].abs());
        line[0][k].min(line[1][k]) > high[k] + room || line[0][k].max(line[1][k]) < low[k] - room
    })
}

impl<M: Memory> X<'_, M> {
    fn real(&self, a: u32) -> Fault<f64> {
        Ok(real(self.rd(a)?))
    }

    fn place(&self, a: u32) -> Fault<V> {
        Ok([self.real(a)?, self.real(w(a, 4))?, self.real(w(a, 8))?])
    }

    /// Whether `path` is surely clear of the corner (0), edge (1) or face (2)
    /// at `record`, as the volume query wrote it.
    pub(super) fn is_apart(&self, path: &Path, kind: usize, record: u32) -> Fault<bool> {
        match kind {
            0 => Ok(path.clears_ball(self.place(w(record, 16))?, self.real(w(record, 28))?)),
            1 => Ok(path.clears_rod(self.place(w(record, 16))?, self.place(w(record, 28))?, self.real(w(record, 40))?)),
            _ => self.is_apart_from_face(path, record),
        }
    }

    fn is_apart_from_face(&self, path: &Path, record: u32) -> Fault<bool> {
        let (normal, distance) = (self.place(w(record, 16))?, self.real(w(record, 28))?);
        if path.clears_slab(normal, distance, self.real(w(record, 32))?) {
            return Ok(true);
        }
        let axis = movsx16(self.g.u16(w(record, 36))?);
        let side = u32::from(self.g.u8(w(record, 38))?);
        let row = w(TABLE, w(axis.wrapping_mul(2), side).wrapping_mul(6));
        let on = [usize::from(self.g.u16(row)?), usize::from(self.g.u16(w(row, 2))?)];
        let count = self.rd(w(record, 40))?;
        if on.iter().any(|k| *k > 2) || !(1..=64).contains(&count) {
            return Ok(false);
        }
        let mut corners = [[0.0; 2]; 64];
        for (i, p) in corners.iter_mut().enumerate().take(count as usize) {
            let at = w(record, 44 + 8 * i as u32);
            *p = [self.real(at)?, self.real(w(at, 4))?];
        }
        Ok(clears_box(path.laid(normal, distance, on), corners.into_iter().take(count as usize)))
    }
}

#[cfg(test)]
mod tests;

//! The sky turned by hand: what a drag across it makes of the whole sky, or
//! of one layer. A drag is degrees round, counter-clockwise from above, and
//! degrees up. And one layer stood at a place by its numbers, and sized.

use crate::dial::turned;
use crate::doc::{Kind, Layer, Op, Orb, Place, Sky};
use crate::piece::Piece;
use crate::{Number, Result, Vec3, angles, apart, bad, day, dot, unit, way, within};

/// The same way round, -180 to 180.
fn half(degrees: f32) -> f32 {
    (degrees + 180.0).rem_euclid(360.0) - 180.0
}

/// `value` as far round again as is let, which is a turn and no more.
fn held(value: f32) -> f32 {
    if value.abs() > 360.0 { half(value) } else { value }
}

/// How far round and up it is from one way to another.
pub fn between(from: Vec3, to: Vec3) -> [f32; 2] {
    let (from, to) = (angles(from), angles(to));
    [half(to[0] - from[0]), to[1] - from[1]]
}

/// `number` so much more at `hour`: a key there when it has keys, all day
/// when it has none.
fn more(number: &mut Number, hour: f32, to: impl FnOnce(f32) -> f32) -> Result<()> {
    *number = turned("a way", number, hour, to(day::at(number, hour)))?;
    Ok(())
}

/// The furthest a piece is stood by hand, in units.
const FURTHEST: f32 = 1e6;

impl Sky {
    /// Where the layer `id` is seen at `hour`: degrees across from north by
    /// way of west, 0 to 360, degrees up, and how far away its middle is. It
    /// is 0 away when it is painted, and a ring's are where its near end
    /// rises and its lean. `None` for one that is all round.
    pub fn seen_at(&self, id: &str, hour: f32) -> Option<[f32; 3]> {
        let of = |to: Vec3, away: f32| {
            let [across, up] = angles(to);
            [across.rem_euclid(360.0), up, away]
        };
        match &self.layer(id)?.kind {
            Kind::Moon(orb) | Kind::Planet(orb) => Some(of(self.disc(orb, hour).way, 0.0)),
            Kind::Piece(piece) => {
                let at = self.stands(piece, hour).at;
                let away = dot(at, at).sqrt();
                Some(if away > 0.0 { of(at, away) } else { [0.0; 3] })
            }
            Kind::Ring(ring) => Some([(ring.azimuth + self.turn).rem_euclid(360.0), ring.tilt, 0.0]),
            Kind::Stars(_) | Kind::Clouds(_) | Kind::Far(_) => None,
        }
    }

    /// The change that has [`Sky::seen_at`] say `to` of the layer `id` at
    /// `hour`. A piece keeps the same side to the eye; a moon across from the
    /// sun goes as near as its path comes; how far away is nothing to what is
    /// painted.
    pub fn put_at(&self, id: &str, to: [f32; 3], hour: f32) -> Result<Op> {
        let [across, up, away] = to;
        within(&format!("{id}'s place across"), across, -3_600.0, 3_600.0)?;
        within(&format!("{id}'s height"), up, -90.0, 90.0)?;
        within(&format!("how far {id} is"), away, 0.0, FURTHEST)?;
        let layer = self.layer(id).ok_or_else(|| bad("sky", format!("it has no layer called {id:?}")))?;
        if let Kind::Piece(piece) = &layer.kind {
            let mut piece = piece.clone();
            stand(&mut piece, [across - self.turn, up], away, hour)?;
            return Ok(Op::PutLayer { layer: Layer { kind: Kind::Piece(piece), ..layer.clone() }, at: None });
        }
        let is = self.seen_at(id, hour).unwrap_or_default();
        self.turned_layer(id, [half(across - is[0]), up - is[1]], hour)
    }

    /// The change that makes the layer `id` so many times as wide and as tall
    /// as it is at `hour`. The same twice is its size, which may have keys; a
    /// piece that gets another shape has it all day. Refused for what is
    /// round or even and is asked for another shape.
    pub fn sized(&self, id: &str, [wide, tall]: [f32; 2], hour: f32) -> Result<Op> {
        within(&format!("how much wider {id} is to be"), wide, 1e-4, 1e4)?;
        within(&format!("how much taller {id} is to be"), tall, 1e-4, 1e4)?;
        let mut layer = self.layer(id).ok_or_else(|| bad("sky", format!("it has no layer called {id:?}")))?.clone();
        let even = wide == tall;
        let one = || if even { Ok(wide) } else { Err(bad(id, "it has one size: make it as much wider as taller")) };
        match &mut layer.kind {
            Kind::Moon(orb) | Kind::Planet(orb) => {
                let by = one()?;
                more(&mut orb.size, hour, |v| (v * by).clamp(0.01, 170.0))?;
            }
            Kind::Stars(stars) => {
                let by = one()?;
                more(&mut stars.size, hour, |v| (v * by).clamp(0.01, 5.0))?;
            }
            Kind::Clouds(clouds) => clouds.size = (clouds.size * one()?).clamp(1.0, 100_000.0),
            Kind::Ring(ring) => ring.width = (ring.width * wide).clamp(0.05, 60.0),
            Kind::Far(far) => {
                far.wide = (far.wide * wide).clamp(1.0, 180.0);
                more(&mut far.high, hour, |v| (v * tall).clamp(0.0, 60.0))?;
            }
            Kind::Piece(piece) if even => more(&mut piece.size, hour, |v| (v * wide).clamp(0.001, 1000.0))?,
            Kind::Piece(piece) => {
                // The one of its own sides that stands the most is its
                // height; it is as much wider along both of the others, or it
                // would lean.
                let axes = self.stands(piece, hour).axes;
                let up = (0..3).max_by(|a, b| axes[*a][2].abs().total_cmp(&axes[*b][2].abs())).unwrap_or(2);
                for (side, v) in piece.stretch.iter_mut().enumerate() {
                    *v = (*v * if side == up { tall } else { wide }).clamp(0.001, 1000.0);
                }
            }
        }
        Ok(Op::PutLayer { layer, at: None })
    }

    /// The way the layer `id` is seen at `hour`: a moon, a planet or a piece.
    /// `None` for one that is all round, and for one there is not.
    pub fn way_to(&self, id: &str, hour: f32) -> Option<Vec3> {
        match &self.layer(id)?.kind {
            Kind::Moon(orb) | Kind::Planet(orb) => Some(self.disc(orb, hour).way),
            Kind::Piece(piece) => Some(unit(self.stands(piece, hour).at)),
            _ => None,
        }
    }

    /// The change that turns everything but the sun so far round.
    pub fn turned_round(&self, round: f32) -> Op {
        Op::Turn { degrees: held(self.turn + round) }
    }

    /// The change that takes the layer `id` so far round and up from where it
    /// is at `hour`: a moon, a planet or a piece goes there, at its own
    /// distance and with the same side to the eye; the ring goes round and
    /// leans; streaks of cloud lie another way. Refused for what has no way
    /// of its own.
    pub fn turned_layer(&self, id: &str, by: [f32; 2], hour: f32) -> Result<Op> {
        let mut layer = self.layer(id).ok_or_else(|| bad("sky", format!("it has no layer called {id:?}")))?.clone();
        let [round, up] = by;
        match &mut layer.kind {
            Kind::Moon(orb) | Kind::Planet(orb) => self.orb_to(orb, by, hour)?,
            Kind::Piece(piece) => piece_to(piece, by, hour)?,
            Kind::Ring(ring) => {
                ring.azimuth = held(ring.azimuth + round);
                ring.tilt = (ring.tilt + up).clamp(-80.0, 80.0);
            }
            Kind::Clouds(clouds) if clouds.stretch > 1.0 => clouds.along = held(clouds.along + round),
            Kind::Clouds(_) => return Err(bad(id, "it is heaps, which lie no way. Stretch them and they are streaks")),
            Kind::Stars(_) | Kind::Far(_) => return Err(bad(id, "it is all round, and turns with the whole sky")),
        }
        Ok(Op::PutLayer { layer, at: None })
    }

    fn orb_to(&self, orb: &mut Orb, [round, up]: [f32; 2], hour: f32) -> Result<()> {
        let is = self.disc(orb, hour).way;
        match &mut orb.place {
            Place::At { azimuth, up: high } => {
                more(azimuth, hour, |v| held(v + round))?;
                more(high, hour, |v| (v + up).clamp(-90.0, 90.0))
            }
            Place::AcrossSun { on } => {
                // It keeps to the sun's path: as near as that comes.
                let [azimuth, high] = angles(is);
                let to = way(azimuth + round, (high + up).clamp(-90.0, 90.0));
                let far = |on: f32| apart(self.day.across(hour, on), to);
                let nearer = |a: &f32, b: &f32| far(*a).total_cmp(&far(*b));
                let mut best = (-90..90).map(|k| k as f32 * 2.0).min_by(nearer).unwrap_or(*on);
                let mut step = 1.0;
                while step > 1e-3 {
                    best = [best - step, best, best + step].into_iter().min_by(nearer).unwrap_or(best);
                    step /= 2.0;
                }
                *on = half(best);
                Ok(())
            }
        }
    }
}

fn piece_to(piece: &mut Piece, [round, up]: [f32; 2], hour: f32) -> Result<()> {
    let at = piece.at.each_ref().map(|n| day::at(n, hour));
    let far = at.iter().map(|v| v * v).sum::<f32>().sqrt();
    if has_a_way(at) {
        let [azimuth, high] = angles(at);
        return stand(piece, [azimuth + round, (high + up).clamp(-89.0, 89.0)], far, hour);
    }
    // One that is round the eye has no way it is seen: it only turns.
    if piece.faces { Ok(()) } else { more(&mut piece.turn[0], hour, |v| held(v + round)) }
}

fn has_a_way(at: Vec3) -> bool {
    at[0].hypot(at[1]) > 1.0
}

/// Stands `piece` so far round and up, before the sky is turned, and so far
/// away, with the side to the eye it had.
fn stand(piece: &mut Piece, [azimuth, up]: [f32; 2], away: f32, hour: f32) -> Result<()> {
    let was = piece.at.each_ref().map(|n| day::at(n, hour));
    let to = way(azimuth, up);
    for (number, v) in piece.at.iter_mut().zip(to) {
        more(number, hour, |_| v * away)?;
    }
    // One that faces the eye turns by being somewhere else.
    if piece.faces || !has_a_way(was) || away <= 0.0 {
        return Ok(());
    }
    let round = half(azimuth - angles(was)[0]);
    more(&mut piece.turn[0], hour, |v| held(v + round))
}

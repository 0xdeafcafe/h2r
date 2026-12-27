//! The sky turned by hand: what a drag across it makes of the whole sky, or
//! of one layer. A drag is degrees round, counter-clockwise from above, and
//! degrees up.

use crate::dial::turned;
use crate::doc::{Kind, Op, Orb, Place, Sky};
use crate::piece::Piece;
use crate::{Number, Result, Vec3, angles, apart, bad, day, unit, way};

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

impl Sky {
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
    // One that is round the eye has no way it is seen: it only turns.
    if at[0].hypot(at[1]) > 1.0 {
        let [azimuth, high] = angles(at);
        let to = way(azimuth + round, (high + up).clamp(-89.0, 89.0));
        for (number, v) in piece.at.iter_mut().zip(to) {
            more(number, hour, |_| v * far)?;
        }
    }
    more(&mut piece.turn[0], hour, |v| held(v + round))
}

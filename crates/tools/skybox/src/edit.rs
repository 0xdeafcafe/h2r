//! Putting pieces in a sky: where one stands in the sky it is from, the same
//! one another way from the eye, and one taken apart into its bits.

use sky_edit::piece::MAX_PIECES;
use sky_edit::{Cut, GameCut, Kind, Layer, Number, Op, Piece, Sky, angles, way};

use crate::cut::Cutter;
use crate::library::skies;
use crate::shape::long;
use crate::{Result, Sources, bad};

/// How far off a mesh of the map's own is put when nobody says.
const FAR_OFF: f32 = 1_000.0;
/// The most pieces one falls into.
pub const MOST_BITS: usize = 64;

/// The piece `cut` as it stands in the sky it is from.
pub fn at_home(cutter: &mut Cutter, sources: &mut dyn Sources, cut: &GameCut) -> Result<Piece> {
    let middle = cutter.cut(sources, cut)?.middle;
    let of_it = skies(sources.map(&cut.map)?)?.into_iter().find(|(_, model, _)| *model == cut.model);
    let (_, _, scale) = of_it.ok_or_else(|| bad(format!("no sky of {} has {}", cut.map, cut.model)))?;
    let mut piece = Piece::new(Cut::Game(cut.clone()), middle.map(|v| v * scale));
    piece.size = scale.into();
    Ok(piece)
}

/// A mesh of the map's own, straight north.
pub fn own(mesh: &str) -> Piece {
    Piece::new(Cut::Own { mesh: mesh.to_owned() }, [FAR_OFF, 0.0, 0.0])
}

/// `piece` stood `to` degrees round and up from the eye, so far off or as far
/// as it was, with the same side to the eye.
pub fn seen_at(mut piece: Piece, to: [f32; 2], far: Option<f32>) -> Piece {
    let at = piece.at.each_ref().map(|n| n.at(0.0));
    let was = long(at);
    // What goes round the eye has no way it is seen.
    let faced = at[0].hypot(at[1]) > 1.0;
    let round = if faced { to[0] - angles(at.map(|v| v / was))[0] } else { 0.0 };
    let far = far.unwrap_or(if was > 1.0 { was } else { FAR_OFF });
    piece.at = way(to[0], to[1]).map(|v| Number::from(v * far));
    let heading = piece.turn[0].at(0.0) + round;
    piece.turn[0] = ((heading + 180.0).rem_euclid(360.0) - 180.0).into();
    piece
}

/// `number` so much more, at each of its keys.
fn more(number: &Number, by: f32) -> Result<Number> {
    let mut out = number.clone();
    let keys: Vec<(f64, f32)> = match number.curve() {
        Some(curve) => curve.keys().iter().map(|k| (k.at, k.value)).collect(),
        None => vec![(0.0, number.at(0.0))],
    };
    for (at, value) in keys {
        out.set(at, value + by).map_err(|_| bad("it stands nowhere that is a number"))?;
    }
    Ok(out)
}

/// The changes that make the piece `id` one piece for each of its bits that
/// touch nowhere, each where it is, the furthest first.
pub fn split(cutter: &mut Cutter, sources: &mut dyn Sources, sky: &Sky, id: &str) -> Result<Vec<Op>> {
    let at = sky.layers.iter().position(|l| l.id == id).ok_or_else(|| bad(format!("the sky has no {id}")))?;
    let layer = &sky.layers[at];
    let Kind::Piece(piece) = &layer.kind else { return Err(bad(format!("{id} is painted, and is no piece"))) };
    let Cut::Game(cut) = &piece.from else {
        return Err(bad(format!("{id} is a mesh of the map's own: take it apart where it was made")));
    };
    if cut.bit.is_some() {
        return Err(bad(format!("{id} is one bit already")));
    }
    if piece.turn.iter().chain([&piece.size]).any(Number::is_keyed) {
        return Err(bad(format!("{id} has keys on its turn or its size, which its bits would each go round by")));
    }
    let whole = cutter.cut(sources, cut)?;
    let bits = whole.shape.bits().len();
    if bits < 2 {
        return Err(bad(format!("{id} is all in one bit")));
    }
    // They are all there for a moment, with what they were.
    let there = sky.layers.iter().filter(|l| matches!(l.kind, Kind::Piece(_))).count();
    let most = MOST_BITS.min(MAX_PIECES.saturating_sub(there));
    if bits > most {
        return Err(bad(format!("{id} falls into {bits} bits, and {most} is the most")));
    }
    // The whole sky's turn is over all of them alike.
    let level = Sky { turn: 0.0, ..sky.clone() };
    let stands = level.stands(piece, 0.0);
    let mut made: Vec<(f32, Piece)> = Vec::new();
    for bit in 0..bits {
        let cut = GameCut { bit: Some(bit as u16), ..cut.clone() };
        let middle = cutter.cut(sources, &cut)?.middle;
        let to = stands.point(std::array::from_fn(|i| middle[i] - whole.middle[i]));
        let mut one = Piece { from: Cut::Game(cut), ..piece.clone() };
        for i in 0..3 {
            one.at[i] = more(&piece.at[i], to[i] - stands.at[i])?;
        }
        made.push((long(to), one));
    }
    made.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut next = sky.clone();
    let mut out = Vec::new();
    for (i, (_, one)) in made.into_iter().enumerate() {
        let bit = Layer { id: next.new_id(id), kind: Kind::Piece(one), ..layer.clone() };
        next.layers.push(bit.clone());
        out.push(Op::PutLayer { layer: bit, at: Some(at + i) });
    }
    out.push(Op::Remove { id: id.to_owned() });
    Ok(out)
}

//! Putting pieces in a sky: where one stands in the sky it is from, the same
//! one another way from the eye, how large it is seen, one turned to the eye,
//! and one taken apart into its bits.

use sky_edit::piece::{MAX_PIECES, looks, seen_from};
use sky_edit::{Cut, GameCut, Kind, Layer, Number, Op, Piece, Sky, angles, way};

use crate::cut::Cutter;
use crate::library::skies;
use crate::shape::{Shape, cross, dot, long};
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
    if piece.faces {
        return piece;
    }
    let heading = piece.turn[0].at(0.0) + round;
    piece.turn[0] = ((heading + 180.0).rem_euclid(360.0) - 180.0).into();
    piece
}

fn piece_of<'a>(sky: &'a Sky, id: &str) -> Result<(&'a Layer, &'a Piece)> {
    let layer = sky.layer(id).ok_or_else(|| bad(format!("the sky has no {id}")))?;
    match &layer.kind {
        Kind::Piece(piece) => Ok((layer, piece)),
        _ => Err(bad(format!("{id} is painted, and is no piece"))),
    }
}

fn shape_of(cutter: &mut Cutter, sources: &mut dyn Sources, piece: &Piece) -> Result<Shape> {
    Ok(match &piece.from {
        Cut::Game(cut) => cutter.cut(sources, cut)?.shape.clone(),
        Cut::Own { mesh } => cutter.mesh(sources, mesh)?.shape.clone(),
    })
}

/// How wide and how tall the piece `id` is at `hour`, in units, as it is seen
/// from the eye. All of it, where it goes round the eye.
pub fn seen_size(cutter: &mut Cutter, sources: &mut dyn Sources, sky: &Sky, id: &str, hour: f32) -> Result<[f32; 2]> {
    let (_, piece) = piece_of(sky, id)?;
    let stands = sky.stands(piece, hour);
    let [_, right, up] = looks(stands.at);
    let shape = shape_of(cutter, sources, piece)?;
    let across = |axis: [f32; 3]| {
        let along = shape.points.iter().map(|p| dot(stands.point(p.at), axis));
        let [lo, hi] = along.fold([f32::MAX, f32::MIN], |[lo, hi], v| [lo.min(v), hi.max(v)]);
        (hi - lo).max(0.0)
    };
    Ok([across(right), across(up)])
}

/// The change that has the piece `id` turn to the eye wherever it is put, or
/// no longer. A flat one is turned to look straight at the eye with the side
/// that is nearer to doing so; one that is not flat stays as it stands.
pub fn faced(cutter: &mut Cutter, sources: &mut dyn Sources, sky: &Sky, id: &str, on: bool, hour: f32) -> Result<Op> {
    /// This much of a flat piece's faces look one way, and more.
    const FLAT: f32 = 0.8;
    let (layer, piece) = piece_of(sky, id)?;
    let mut next = piece.facing(on, hour);
    if on && !piece.faces {
        // The whole sky's turn is over the piece and the eye alike.
        let stands = Sky { turn: 0.0, ..sky.clone() }.stands(piece, hour);
        let shape = shape_of(cutter, sources, piece)?;
        let (mut looks_to, mut area) = ([0.0f32; 3], 0.0f32);
        for &t in &shape.triangles {
            let [a, b, c] = shape.corners(t).map(|p| stands.point(p.at));
            let less = |p: [f32; 3]| std::array::from_fn(|i| p[i] - a[i]);
            let face = cross(less(b), less(c));
            looks_to = std::array::from_fn(|i| looks_to[i] + face[i]);
            area += long(face);
        }
        let (far, even) = (long(stands.at), long(looks_to));
        if far > 0.0 && area > 0.0 && even / area > FLAT {
            let to_eye = stands.at.map(|v| -v / far);
            let mut from = looks_to.map(|v| v / even);
            if dot(from, to_eye) < 0.0 {
                from = from.map(|v| -v);
            }
            // Round first and then up, so that it stands as upright as it
            // did.
            let flat = from[0].hypot(from[1]);
            let round = if flat > 0.05 { to_eye[1].atan2(to_eye[0]) - from[1].atan2(from[0]) } else { 0.0 };
            let (s, c) = round.sin_cos();
            let about = |v: [f32; 3]| [v[0] * c - v[1] * s, v[0] * s + v[1] * c, v[2]];
            let axes = stands.axes.map(|axis| turned_from(about(from), to_eye, about(axis)));
            next.turn = seen_from(looks(stands.at), axes).map(Number::from);
        }
    }
    let layer = Layer { kind: Kind::Piece(next), ..layer.clone() };
    Ok(Op::PutLayer { layer, at: None })
}

/// `v` turned as the way `from` is to be `to`, the short way round, which
/// there is for all but two opposite ways.
fn turned_from(from: [f32; 3], to: [f32; 3], v: [f32; 3]) -> [f32; 3] {
    let axis = cross(from, to);
    let c = dot(from, to);
    let by = dot(axis, v) / (1.0 + c).max(1e-4);
    let side = cross(axis, v);
    std::array::from_fn(|i| v[i] * c + side[i] + axis[i] * by)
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
        if piece.faces {
            // Each is seen another way than the whole, which it was turned by.
            one.faces = false;
            one.turn = sky_edit::piece::turn_of(stands.axes).map(Number::from);
            one = one.facing(true, 0.0);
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

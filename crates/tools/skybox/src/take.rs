//! Taking a sky of the game's, or some of it, for a level: in place of the
//! level's own sky, or over it.

use sky_edit::{Day, Fog, Kind, Layer, Number, Op, Piece, Sky, Sun};

use crate::{Opened, Result, bad};

/// What of an opened sky is taken.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bring {
    /// The places of its layers among all it has, the furthest 0; all with
    /// none.
    pub keep: Option<Vec<usize>>,
    /// The light it gives a level.
    pub light: bool,
    /// The fog it has.
    pub fog: bool,
}

impl Bring {
    pub const ALL: Bring = Bring { keep: None, light: true, fog: true };
}

fn kept(opened: &Opened, bring: &Bring) -> Result<Vec<Layer>> {
    let layers = &opened.sky.layers;
    let Some(keep) = &bring.keep else { return Ok(layers.clone()) };
    if let Some(gone) = keep.iter().find(|at| **at >= layers.len()) {
        return Err(bad(format!("that sky has {} pieces, and no number {gone}", layers.len())));
    }
    Ok(layers.iter().enumerate().filter(|(at, _)| keep.contains(at)).map(|(_, layer)| layer.clone()).collect())
}

/// `fog` under a name `sky` has free.
fn free(sky: &Sky, fog: &Fog) -> Fog {
    Fog { id: sky.free_id(&fog.id), ..fog.clone() }
}

/// The sky a level gets in place of `now`, the one it has. What is not
/// brought stays the level's: with no sky of its own, that is the light and
/// the fog it was made with.
pub fn in_place(opened: &Opened, bring: &Bring, now: Option<&Sky>) -> Result<Sky> {
    let mut sky = Sky { layers: kept(opened, bring)?, ..opened.sky.clone() };
    if let Some(now) = now {
        (sky.weather, sky.wind, sky.fog) = (now.weather.clone(), now.wind.clone(), Vec::new());
        for fog in now.fog.iter().filter(|_| !bring.fog) {
            let fog = free(&sky, fog);
            sky.fog.push(fog);
        }
    }
    if !bring.light {
        match now {
            Some(now) => (sky.day, sky.sun, sky.light) = (now.day, now.sun.clone(), now.light.clone()),
            None => sky.light.keeps_level = true,
        }
    }
    for fog in opened.fog.iter().filter(|_| bring.fog) {
        let fog = free(&sky, fog);
        sky.fog.push(fog);
    }
    sky.check().map_err(|e| bad(e.to_string()))?;
    Ok(sky)
}

/// The changes that put it over all `now` has, and what of it is otherwise
/// there, a line each.
pub fn on_top(opened: &Opened, bring: &Bring, now: &Sky) -> Result<(Vec<Op>, Vec<String>)> {
    let said = |e: sky_edit::Error| bad(e.to_string());
    let from = &opened.sky;
    // The whole of `now` is turned, and it was turned otherwise.
    let round = from.turn - now.turn;
    let layers: Vec<Layer> = kept(opened, bring)?
        .into_iter()
        .map(|layer| match layer.kind {
            Kind::Piece(piece) => Layer { kind: Kind::Piece(turned(piece, round)), ..layer },
            kind => Layer { kind, ..layer },
        })
        .collect();
    let mut notes = Vec::new();
    if !layers.is_empty() && from.follows != now.follows {
        notes.push("its pieces go with the eye as this level's sky does, not as in their own".to_owned());
    }
    let (mut ops, _) = now.pasted(&layers, now.layers.len()).map_err(said)?;
    if bring.light {
        // Its way, and not its hour, which this sky may have keys at.
        ops.push(Op::Day { day: Day { path: from.day.path, ..now.day } });
        let Sun { strength, colour, redden, .. } = from.sun.clone();
        ops.push(Op::Sun { sun: Sun { strength, colour, redden, ..now.sun.clone() } });
        ops.push(Op::Light { light: from.light.clone() });
    }
    let mut next = now.clone();
    for op in &ops {
        next.apply(op).map_err(said)?;
    }
    for fog in opened.fog.iter().filter(|_| bring.fog) {
        let op = Op::PutFog { fog: free(&next, fog), at: None };
        next.apply(&op).map_err(said)?;
        ops.push(op);
    }
    Ok((ops, notes))
}

/// `piece`, which has no keys, so many degrees round the eye.
fn turned(mut piece: Piece, degrees: f32) -> Piece {
    if degrees == 0.0 {
        return piece;
    }
    let [x, y, _] = piece.at.each_ref().map(|n| n.at(0.0));
    let (s, c) = degrees.to_radians().sin_cos();
    (piece.at[0], piece.at[1]) = (Number::from(x * c - y * s), Number::from(x * s + y * c));
    let heading = piece.turn[0].at(0.0) + degrees;
    piece.turn[0] = ((heading + 180.0).rem_euclid(360.0) - 180.0).into();
    piece
}

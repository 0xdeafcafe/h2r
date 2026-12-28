//! A piece put into a building, taken out of it, and its mirror image.

use building_kit::Library;
use building_kit::geom::{Transform, add, scale};

use crate::clash::is_blocked;
use crate::doc::{Building, Placed};
use crate::offer::{Way, module};
use crate::stood::{Stood, faces};
use crate::{Error, FACES, Result};

/// A piece nearer than this to the line the sides mirror at stands on it,
/// and has no mirror image.
const ON: f32 = 0.05;

/// Seen in a mirror that stands across x at `at`.
fn mirrored(at: f32, own: &Transform) -> Transform {
    let glass = Transform {
        mirror: true,
        turn: [1.0, 0.0],
        offset: [2.0 * at, 0.0, 0.0],
    };
    glass.of(own)
}

/// Puts a piece there, and its mirror image when the sides are to match and
/// it fits. `from` is the room it was put there from. Gives the numbers of
/// what it put.
pub fn put(
    building: &mut Building,
    stood: &mut Stood,
    library: &Library,
    way: &Way,
    from: Option<u32>,
    filled: bool,
) -> Result<Vec<u32>> {
    let own = module(library, way)?;
    let count = stood.faces() + own.faces.len();
    if count > FACES {
        return Err(Error::Faces(count));
    }
    if is_blocked(stood, own, &way.at) {
        return Err(Error::Clash);
    }
    let first = stand(building, stood, library, way, from, filled)?;
    let mut out = vec![first];
    let Some(glass) = building.mirror() else {
        return Ok(out);
    };
    let reach = faces(own, &way.at).into_iter().flatten();
    let (low, high) = reach.fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), p| {
        (low.min(p[0]), high.max(p[0]))
    });
    let is_across = low < glass - ON && high > glass + ON;
    let twin = Way {
        at: mirrored(glass, &way.at),
        ..way.clone()
    };
    let has_room = stood.faces() + own.faces.len() <= FACES;
    if is_across || !own.mirrors || !has_room || is_blocked(stood, own, &twin.at) {
        return Ok(out);
    }
    let second = stand(building, stood, library, &twin, None, filled)?;
    for (id, other) in [(first, second), (second, first)] {
        if let Some(p) = building.pieces.iter_mut().find(|p| p.id == id) {
            p.twin = Some(other);
        }
    }
    out.push(second);
    Ok(out)
}

fn stand(
    building: &mut Building,
    stood: &mut Stood,
    library: &Library,
    way: &Way,
    from: Option<u32>,
    filled: bool,
) -> Result<u32> {
    let own = module(library, way)?;
    let middle = way.at.point(scale(add(own.bounds[0], own.bounds[1]), 0.5));
    let placed = Placed {
        id: building.number(),
        module: way.module.clone(),
        at: way.at,
        room: building.room_at(middle, from),
        grade: way.grade,
        filled,
        twin: None,
    };
    stood.add(library, &placed)?;
    let id = placed.id;
    building.pieces.push(placed);
    Ok(id)
}

/// Takes a piece away, and its mirror image while the sides match. The
/// building stands anew after it.
pub fn take(building: &mut Building, id: u32) -> Result<()> {
    let twin = building.piece(id)?.twin.filter(|_| building.mirror().is_some());
    building.pieces.retain(|p| p.id != id && Some(p.id) != twin);
    building.forget_twins();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::Sides;
    use crate::fixtures::{begun, library};
    use crate::offer::{Search, begin};

    fn first_way(building: &Building, stood: &Stood, library: &Library) -> Way {
        let key = stood.open(building)[0].key;
        let mut search = Search::new(stood, library, key).unwrap();
        search.step(stood, library, 1000);
        search.offers()[0].ways[0].clone()
    }

    #[test]
    fn a_piece_goes_in_once_and_comes_out_again() {
        let library = library();
        let mut building = begun(&library);
        let before = building.clone();
        let mut stood = Stood::new(&building, &library).unwrap();
        let open = stood.open(&building).len();
        let way = first_way(&building, &stood, &library);
        let room = building.pieces[0].room;
        let ids = put(&mut building, &mut stood, &library, &way, room, false).unwrap();
        assert_eq!(ids.len(), 1);
        assert_eq!(building.piece(ids[0]).unwrap().room, room);
        assert_ne!(stood.open(&building).len(), open);
        let again = put(&mut building, &mut stood, &library, &way, room, false);
        assert_eq!(again, Err(Error::Clash));
        take(&mut building, ids[0]).unwrap();
        assert_eq!(building.pieces, before.pieces);
        assert_eq!(take(&mut building, ids[0]), Err(Error::NoPiece(ids[0])));
    }

    #[test]
    fn a_matching_side_gets_the_piece_too() {
        let library = library();
        let mut building = Building::new("invented");
        building.sides = Sides::Mirrored;
        let mut stood = Stood::default();
        let smallest = begin(&library, &building.rooms[0], 3.0).pop().unwrap();
        let mut way = smallest.ways[0].clone();
        way.at.offset[0] += 20.0;
        let ids = put(&mut building, &mut stood, &library, &way, None, false).unwrap();
        assert_eq!(ids.len(), 2);
        let [a, b] = [0, 1].map(|i| stood.stands[i].middle());
        assert!((a[0] + b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3, "{a:?} {b:?}");
        take(&mut building, ids[1]).unwrap();
        assert!(building.pieces.is_empty());
    }
}

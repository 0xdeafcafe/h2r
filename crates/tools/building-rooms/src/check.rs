//! Whether a building holds up. Each check looks at the building's own faces
//! and pieces; there is none that is not worked out.

use building_chunks::walk;
use building_kit::geom::add;
use building_kit::{Library, Role};

use crate::body::Body;
use crate::doc::{Building, Room, outside};
use crate::stood::Stood;
use crate::FACES;

/// A Warthog is a unit wide and four fifths high, and wants air round it
/// (docs/apps/studio/director.md).
const WARTHOG: [f32; 2] = [1.1, 0.9];

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum State {
    Good,
    /// It may stand in a level as it is.
    Warning,
    /// It may not.
    Bad,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    /// Its name in the agent API.
    pub key: &'static str,
    pub state: State,
    pub says: String,
}

fn check(key: &'static str, state: State, says: impl Into<String>) -> Check {
    Check {
        key,
        state,
        says: says.into(),
    }
}

/// Every check of a building with pieces, in the order the pane has them.
pub fn checks(building: &Building, stood: &Stood, library: &Library, body: &Body) -> Vec<Check> {
    if building.pieces.is_empty() {
        return Vec::new();
    }
    let mut out = vec![
        edges(stood.open(building).len()),
        rooms(building, body),
        warthog(building, stood, library),
        style(building, library),
    ];
    if stood.faces() > FACES {
        let says = format!("{} triangles, and a level holds {FACES}", stood.faces());
        out.push(check("faces", State::Bad, says));
    }
    out
}

fn edges(count: usize) -> Check {
    match count {
        0 => check("edges", State::Good, "No edge is open"),
        1 => check("edges", State::Warning, "1 edge is open"),
        n => check("edges", State::Warning, format!("{n} edges are open")),
    }
}

/// Whether a player walks into each room from the ground outside.
fn rooms(building: &Building, body: &Body) -> Check {
    let boxes: Vec<_> = building.rooms.iter().map(|r| r.bounds(building.floor_height)).collect();
    let reached = walk::reached(&body.mass, &body.materials, &boxes);
    let Some(reached) = reached else {
        return check("rooms", State::Warning, "The building is too wide to walk through");
    };
    let shut = building.rooms.iter().zip(&reached).filter(|(_, is_in)| !**is_in);
    let shut: Vec<&str> = shut.map(|(r, _)| r.name.as_str()).collect();
    match shut.as_slice() {
        [] => check("rooms", State::Good, "Every room can be reached"),
        [one] => check("rooms", State::Warning, format!("{one} cannot be reached")),
        all => check("rooms", State::Warning, format!("{} cannot be reached", all.join(", "))),
    }
}

/// Whether one of the ground floor's doorways that lead outside is wide and
/// high enough.
fn warthog(building: &Building, stood: &Stood, library: &Library) -> Check {
    let ground: Vec<&Room> = building.rooms.iter().filter(|r| r.floor == 0).collect();
    let is_in = |p| ground.iter().any(|r| outside(&r.bounds(building.floor_height), p) <= 0.0);
    let mut widest: Option<[f32; 2]> = None;
    for own in &stood.stands {
        let module = &library.modules[own.module];
        let Some(door) = module.door.filter(|_| module.role == Role::Doorway) else {
            continue;
        };
        let (sill, way) = (own.at.point(door.sill), own.at.vector(door.through));
        let up = [sill[0], sill[1], sill[2] + 0.3];
        let sides = [add(up, way), add(up, way.map(|x| -x))];
        if sill[2] > 0.5 || is_in(sides[0]) == is_in(sides[1]) {
            continue;
        }
        let size = [door.size.width, door.size.height];
        if widest.is_none_or(|had| size[0] > had[0]) {
            widest = Some(size);
        }
    }
    match widest {
        None => check("warthog", State::Warning, "No doorway leads in from the ground"),
        Some([w, h]) if w >= WARTHOG[0] && h >= WARTHOG[1] => {
            check("warthog", State::Good, "A Warthog fits the entrance")
        }
        Some([w, h]) => {
            let says = format!("A Warthog does not fit the entrance: it is {w:.1} by {h:.1} units");
            check("warthog", State::Warning, says)
        }
    }
}

/// Whether every piece is of the building's style.
fn style(building: &Building, library: &Library) -> Check {
    let is_own = |id| {
        library.module(id).is_some_and(|m| {
            library.style.has_level(&m.level) && m.materials.iter().all(|m| library.style.has_material(&m.name))
        })
    };
    let other = building.pieces.iter().filter(|p| !is_own(&p.module)).count();
    if library.style.key == building.style && other == 0 {
        return check("style", State::Good, "One style all through");
    }
    check("style", State::Bad, format!("{other} pieces are of another style"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{begun, library};

    #[test]
    fn a_floor_by_itself_has_open_edges_and_no_doorway() {
        let library = library();
        let building = begun(&library);
        let stood = Stood::new(&building, &library).unwrap();
        let body = Body::new(&building, &stood, &library).unwrap();
        let found = checks(&building, &stood, &library, &body);
        let state = |key: &str| found.iter().find(|c| c.key == key).map(|c| c.state);
        assert_eq!(state("edges"), Some(State::Warning));
        assert_eq!(state("warthog"), Some(State::Warning));
        assert_eq!(state("style"), Some(State::Good));
        // Nothing stands round the floor, so a player walks on to it.
        assert_eq!(state("rooms"), Some(State::Good), "{found:?}");
    }

    #[test]
    fn a_closed_room_cannot_be_reached() {
        let library = library();
        let mut building = begun(&library);
        building.pieces.clear();
        for module in &library.modules {
            let id = building.number();
            building.pieces.push(crate::Placed {
                id,
                module: module.id.clone(),
                at: module.placed,
                room: Some(building.rooms[0].id),
                grade: None,
                filled: false,
                twin: None,
            });
        }
        let stood = Stood::new(&building, &library).unwrap();
        let body = Body::new(&building, &stood, &library).unwrap();
        let found = checks(&building, &stood, &library, &body);
        assert_eq!(found[0].says, "No edge is open");
        assert_eq!(found[1].says, "room_1 cannot be reached");
    }

    #[test]
    fn an_empty_building_has_no_checks() {
        let library = library();
        let building = Building::new("invented");
        let stood = Stood::default();
        let body = Body::new(&building, &stood, &library).unwrap();
        assert!(checks(&building, &stood, &library, &body).is_empty());
    }
}

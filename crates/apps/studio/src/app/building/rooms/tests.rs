//! Building from single pieces: what is kept is one step back, what fits is
//! offered at once, and a file gives the same building again.

use building_kit::{Library, Style};
use building_rooms::fixtures;

use super::*;

/// A hall's pieces, as if they were read off a disc.
fn pieces() -> Arc<Pieces> {
    let library: Library = fixtures::library();
    Arc::new(Pieces { names: building_rooms::Names::new(&library), library, colours: BTreeMap::new(), levels: vec!["invented".into()] })
}

/// An app with a building of one empty room in hand, no disc read.
fn begun() -> App {
    let mut app = App::new();
    with_a_room(&mut app);
    app
}

pub(crate) fn with_a_room(app: &mut App) {
    let pieces = pieces();
    let style: Style = pieces.library.style.clone();
    app.building.rooms.pieces = Some((app.halo2_sources(), pieces));
    app.building.rooms.style = Some(style.clone());
    let names = Names { name: "invented-1".into(), ..Names::default() };
    app.rooms_open(style.clone(), Building::new(&style.key), names, false).unwrap();
}

fn count(app: &App) -> usize {
    app.building.rooms().unwrap().building.pieces.len()
}

#[test]
fn an_empty_room_is_offered_pieces_and_one_kept_opens_edges() {
    let mut app = begun();
    assert!(app.wait_rooms(Duration::from_secs(5)));
    assert_eq!(app.building.rooms.picked(), Some(Picked::Room(app.building.rooms().unwrap().building.rooms[0].id)));
    assert!(!app.building.rooms.offers().is_empty(), "something begins the room");
    assert!(app.building.rooms().unwrap().wrong().is_some(), "an empty one cannot stand");

    app.rooms_keep().unwrap();
    assert_eq!(count(&app), 1);
    let hand = app.building.rooms().unwrap().clone();
    assert!(!hand.open.is_empty());
    assert!(matches!(app.building.rooms.picked(), Some(Picked::Edge(_))), "the next edge is picked");
    assert!(app.wait_rooms(Duration::from_secs(5)));
}

#[test]
fn a_kept_piece_goes_and_comes_back_in_one_step() {
    let mut app = begun();
    app.rooms_keep().unwrap();
    app.building_undo_redo(true).unwrap();
    assert_eq!(count(&app), 0);
    if let Some(Picked::Edge(key)) = app.building.rooms.picked() {
        panic!("{key} is gone and is still picked");
    }
    app.building_undo_redo(false).unwrap();
    assert_eq!(count(&app), 1);
}

#[test]
fn what_is_gone_cannot_be_picked_and_a_room_is_added_beside_the_last() {
    let mut app = begun();
    assert!(app.rooms_pick(Some(Picked::Piece(77))).is_err());
    app.rooms_change(Change::AddRoom(0)).unwrap();
    let rooms = &app.building.rooms().unwrap().building.rooms;
    assert_eq!(rooms.len(), 2);
    assert_eq!(rooms[1].middle[0], rooms[0].middle[0] + rooms[0].size[0]);
    assert!(app.rooms_change(Change::AddRoom(9)).is_err(), "there is no such floor");
}

#[test]
fn a_file_gives_the_same_building_again() {
    let mut app = begun();
    app.rooms_keep().unwrap();
    let was = app.building.rooms().unwrap().building.clone();
    let read = Building::parse(&was.to_yaml().unwrap()).unwrap();
    assert_eq!(read, was);
    let style = app.building.rooms().unwrap().pieces.library.style.clone();
    let names = Names { name: "invented-1".into(), ..Names::default() };
    app.rooms_open(style, read, names, true).unwrap();
    assert_eq!(app.building.rooms().unwrap().building, was);
}

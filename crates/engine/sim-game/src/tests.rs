use super::*;
use sim_world::World;

#[test]
fn the_default_state_round_trips_through_its_section() {
    let s = GameState::default();
    assert_eq!(GameState::decode(VERSION, &s.encode()), Ok(GameState { dirty: rows::Dirty::ALL, ..s }));
}

#[test]
fn a_decoded_section_is_dirty_so_the_guests_copy_is_written_from_it() {
    let s = GameState::decode(VERSION, &GameState::default().encode()).unwrap();
    assert_eq!(s.dirty, rows::Dirty::ALL);
    assert!(s.dirty.any());
}

#[test]
fn another_version_and_trailing_bytes_are_refused_by_name() {
    let bytes = GameState::default().encode();
    assert_eq!(GameState::decode(VERSION + 1, &bytes), Err(RestoreError::SectionVersion { kind: kind::GAME, version: VERSION + 1 }));
    let mut long = bytes;
    long.push(0);
    assert_eq!(GameState::decode(VERSION, &long), Err(RestoreError::Trailing { kind: kind::GAME }));
}

#[test]
fn the_world_saves_the_game_state_and_restores_it_into_the_shared_copy() {
    let shared = Shared::default();
    let mut world = World::new(1);
    world.attach(Box::new(GameStore(Arc::clone(&shared)))).expect("a world without one takes the game store");
    let saved = world.save();
    let hash = world.sim_hash();
    let mut other = World::new(1);
    let b = Shared::default();
    other.attach(Box::new(GameStore(Arc::clone(&b)))).unwrap();
    other.restore_into(&saved).unwrap();
    assert_eq!(*lock(&b), GameState { dirty: rows::Dirty::ALL, ..lock(&shared).clone() });
    assert_eq!(other.sim_hash(), hash);
}

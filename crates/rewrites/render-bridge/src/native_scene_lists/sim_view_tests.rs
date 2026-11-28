//! The builders read the object pool through the sim's view, not the
//! guest's stale copy (`crate::sim_view`).

use super::*;
use crate::sim_view::{SimOwned, testing::{one_object, one_player}};
use guest_layout::testing::FakeGuest;
use sim_objects::PoolMem;
use sim_players::PlayersMem;

/// The guest's copy of a pool of one object, named `handle`, whose body is
/// `body`: a stale body address.
fn stale_pool(handle: u32, body: u32) -> FakeGuest {
    let (header, data) = (0x1000, 0x2000);
    let mut g = FakeGuest::new();
    g.put_u32(OBJECTS, header)
        .put_u32(header + 0x24, 12)
        .put_u32(header + 0x38, 1)
        .put_u32(header + 0x44, data)
        .put(data, &((handle >> 16) as u16).to_le_bytes())
        .put_u32(data + 8, body);
    g
}

#[test]
fn an_objects_body_is_the_sims_not_the_stale_guests() {
    let (table, handle) = one_object(0x1234);
    let state = one_player(|_| {});
    let (pool, seats) = (PoolMem::new(&table), PlayersMem::new(&state));
    let guest = stale_pool(handle, 0x9999);
    let body = |m: &dyn GuestMemory| Pool::read(m, ptr(m, OBJECTS)?, 12)?.body(m, handle);
    assert_eq!(body(&guest), Ok(0x9999), "the guest's copy is stale");
    let sim = SimOwned::over(&guest, &pool, &seats);
    assert_eq!(body(&sim), Ok(0x1234), "the sim's pool names the body");
}

#[test]
fn an_object_the_guest_never_heard_of_is_found_through_the_sim() {
    let (table, handle) = one_object(0x1234);
    let state = one_player(|_| {});
    let (pool, seats) = (PoolMem::new(&table), PlayersMem::new(&state));
    // No pool in the guest at all.
    let guest = FakeGuest::new();
    let sim = SimOwned::over(&guest, &pool, &seats);
    let body = Pool::read(&sim, ptr(&sim, OBJECTS).unwrap(), 12).unwrap().body(&sim, handle);
    assert_eq!(body, Ok(0x1234));
}

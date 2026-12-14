//! The Halo 3 roster provider: seats resolve to their bipeds, a level
//! without the cast is ignored, and the start's profile binding is read.

use game_core::coop_roster::RosterProvider;
use guest_layout::points;
use guest_layout::testing::FakeGuest;
use h3_convert::scenario::coop_start;

use crate::coop_roster::{H3Roster, start_profile};

const SCNR: u32 = 0x0060_0000;
const STARTS: u32 = 0x0061_0000;
const PROFILES: u32 = 0x0062_0000;

/// A converted map: the Chief, the Arbiter and the Elite, by their paths.
fn converted(path: &str, group: [u8; 4]) -> Option<u32> {
    assert_eq!(group, *b"bipd");
    match path {
        r"halo3\objects\characters\masterchief\masterchief" => Some(0x10),
        r"halo3\objects\characters\dervish\dervish" => Some(0x20),
        r"halo3\objects\characters\elite\mp_elite\mp_elite" => Some(0x30),
        _ => None,
    }
}

/// A Halo 2 retail map: none of the Halo 3 cast.
fn retail(_: &str, _: [u8; 4]) -> Option<u32> {
    None
}

/// A scenario of four starts where seat 0 binds profile 1 of 2.
fn scenario() -> FakeGuest {
    let mut g = FakeGuest::new();
    g.put_u32(points::SCENARIO.base, SCNR)
        .map(SCNR, 0x400)
        .put_u32(SCNR + coop_start::STARTS, 4)
        .put_u32(SCNR + coop_start::STARTS + 4, STARTS)
        .put_u32(SCNR + coop_start::PROFILES, 2)
        .put_u32(SCNR + coop_start::PROFILES + 4, PROFILES)
        .map(STARTS, 4 * coop_start::STRIDE);
    for seat in 0..4u32 {
        let at = STARTS + seat * coop_start::STRIDE + coop_start::PROFILE as u32;
        let word: i16 = if seat == 0 { 1 } else { coop_start::NO_PROFILE };
        g.put(at, &word.to_le_bytes());
    }
    g
}

#[test]
fn seats_resolve_to_the_chief_the_arbiter_and_the_elites() {
    let g = scenario();
    let p = H3Roster::new(converted);
    let body = |seat| p.seat(&g, seat, 0x10).and_then(|l| l.body);
    assert_eq!([0, 1, 2, 3, 4].map(body), [Some(0x10), Some(0x20), Some(0x30), Some(0x30), Some(0x30)]);
}

#[test]
fn a_level_without_the_cast_is_ignored() {
    let g = scenario();
    let p = H3Roster::new(retail);
    assert_eq!(p.seat(&g, 1, 0x10), None);
    assert_eq!(p.profile(&g, 0, 0x10), None);
}

#[test]
fn the_start_binding_is_the_seats_profile() {
    let g = scenario();
    let p = H3Roster::new(converted);
    assert_eq!([0, 1, 2, 3].map(|s| p.profile(&g, s, 0x10)), [Some(1), None, None, None]);
    assert_eq!(start_profile(&g, 4), None);
}

#[test]
fn a_profile_the_scenario_does_not_hold_is_not_applied() {
    let mut g = scenario();
    g.put(STARTS + coop_start::PROFILE as u32, &2i16.to_le_bytes());
    assert_eq!(start_profile(&g, 0), None);
}

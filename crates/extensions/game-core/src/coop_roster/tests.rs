//! The roster on invented levels: the census's own datums, a players
//! table and a representation block.

use super::*;
use crate::coop_players::layout::{
    ARRAY_DATA, ARRAY_IN_USE, ARRAY_LIMIT, CAMPAIGN, OPTIONS_MODE, PLAYER_SIZE,
};
use guest_layout::testing::FakeGuest;

const PLAYERS_HDR: u32 = 0x0010_0000;
const PLAYERS_DATA: u32 = 0x0011_0000;
const PLAYERS_BITS: u32 = 0x0012_0000;
const GLOBALS: u32 = 0x0040_0000;
const ELEMENTS: u32 = 0x0041_0000;

/// 05a_deltaapproach, a Chief level whose armours are the Elite and the
/// Ranger (the census's datums).
const HERO_05A: u32 = 0xf187_1011;
const ELITE_05A: u32 = 0xfb2f_180c;
const RANGER_05A: u32 = 0xff83_1d3a;

/// 04a_gasgiant, an Arbiter level with the Heretic.
const HERO_04A: u32 = 0xedd6_0b89;
const CHIEF_04A: u32 = 0xf675_142b;
const ELITE_04A: u32 = 0xea8e_0918;
const HERETIC_04A: u32 = 0xe754_05df;

/// 01a_tutorial: the Chief alone.
const HERO_01A: u32 = 0xeae1_096c;

fn element(i: u32) -> u32 {
    ELEMENTS + i * REPRESENTATION_SIZE
}

/// A campaign whose representation block holds `hero` in element 0.
fn world(hero: u32) -> FakeGuest {
    let mut g = FakeGuest::new();
    g.put_u32(points::GAME_GLOBALS.base, GLOBALS)
        .put_u32(GLOBALS + OPTIONS_MODE, CAMPAIGN)
        .put_u32(GLOBALS + REPRESENTATION, 4)
        .put_u32(GLOBALS + REPRESENTATION + 4, ELEMENTS)
        .put_u32(points::PLAYERS.base, PLAYERS_HDR)
        .put_u32(PLAYERS_HDR + ARRAY_DATA, PLAYERS_DATA)
        .put_u32(PLAYERS_HDR + ARRAY_LIMIT, 16)
        .put_u32(PLAYERS_HDR + ARRAY_IN_USE, PLAYERS_BITS)
        .put_u32(PLAYERS_BITS, 0)
        .map(PLAYERS_DATA, 16 * PLAYER_SIZE)
        .map(ELEMENTS, 4 * REPRESENTATION_SIZE);
    // The hero element: its unit, and hands and body of its species.
    g.put_u32(element(0) + UNIT, u32::from_le_bytes(*b"dipb"))
        .put_u32(element(0) + UNIT + 4, hero)
        .put_u32(element(0) + HANDS, 0x1000_0001)
        .put_u32(element(0) + HANDS + 4, 0x2000_0002)
        .put_u32(element(0) + FP_BODY, 0x3000_0003)
        .put_u32(element(0) + FP_BODY + 4, 0x4000_0004);
    g
}

/// Player `i` in the table, in use, and its handle.
fn put_player(g: &mut FakeGuest, i: u16) -> u32 {
    let word = g.u32(PLAYERS_BITS).unwrap_or(0);
    g.put_u32(PLAYERS_BITS, word | 1 << i);
    let at = PLAYERS_DATA + u32::from(i) * PLAYER_SIZE;
    let handle = 0x00e1_0000 | u32::from(i);
    g.put_u16(at, 0x00e1);
    g.put_u32(at + crate::coop_players::layout::PLAYER_UNIT, 0);
    handle
}

#[test]
fn a_chief_levels_seats_are_the_arbiter_then_the_armours() {
    // 01b: the Arbiter beside the Chief, then the Elite and the Ranger
    // around again.
    let r = RETAIL.iter().find(|(k, _)| *k == 0xfb66_192e).unwrap().1;
    assert_eq!(r.body(0, 0xfb66_192e), None);
    assert_eq!(r.body(1, 0xfb66_192e), r.dervish);
    assert_eq!(r.body(2, 0xfb66_192e), Some(r.elite));
    assert_eq!(r.body(3, 0xfb66_192e), r.ranger);
    assert_eq!(r.body(4, 0xfb66_192e), Some(r.elite));
    // 05a: no Arbiter biped, so the armour cycle starts at seat 1.
    let r = roster_of(HERO_05A).unwrap();
    assert_eq!(r.body(1, HERO_05A), Some(ELITE_05A));
    assert_eq!(r.body(2, HERO_05A), Some(RANGER_05A));
    assert_eq!(r.body(3, HERO_05A), Some(ELITE_05A));
    assert_eq!(r.body(15, HERO_05A), Some(ELITE_05A));
}

#[test]
fn an_arbiter_levels_first_seat_is_the_chief() {
    let r = roster_of(HERO_04A).unwrap();
    assert_eq!(r.body(0, HERO_04A), None);
    assert_eq!(r.body(1, HERO_04A), Some(CHIEF_04A));
    assert_eq!(r.body(2, HERO_04A), Some(ELITE_04A));
    assert_eq!(r.body(3, HERO_04A), Some(HERETIC_04A));
    assert_eq!(r.body(4, HERO_04A), Some(ELITE_04A));
}

#[test]
fn the_tutorial_falls_back_to_the_chief() {
    let r = roster_of(HERO_01A).unwrap();
    for seat in 0..16u16 {
        assert_eq!(r.body(seat, HERO_01A), None, "seat {seat}");
    }
}

#[test]
fn an_unknown_level_keeps_the_stock_bodies() {
    assert!(roster_of(0xdead_beef).is_none());
    let mut g = world(0xdead_beef);
    let handle = put_player(&mut g, 1);
    assert_eq!(spawn_body(&g, handle).unwrap(), None);
}

#[test]
fn the_spawn_body_reads_the_players_and_the_block() {
    let mut g = world(HERO_05A);
    let p2 = put_player(&mut g, 2);
    let p0 = put_player(&mut g, 0);
    // Seat 2 on 05a is the Ranger; seat 0 keeps the hero.
    assert_eq!(
        spawn_body(&g, p2).unwrap(),
        Some((PLAYERS_DATA + 2 * PLAYER_SIZE, RANGER_05A, 0))
    );
    assert_eq!(spawn_body(&g, p0).unwrap(), None);
    // A player not in the table is nobody's spawn.
    assert_eq!(spawn_body(&g, 0x00e1_0009).unwrap(), None);
}

#[test]
fn put_writes_the_scratch_element_and_restore_puts_it_back() {
    let mut g = world(HERO_05A);
    let player_at = PLAYERS_DATA + 2 * PLAYER_SIZE;
    g.put_u8(player_at + MODEL, 0);
    let swap = put(&mut g, player_at, RANGER_05A, 0)
        .unwrap()
        .expect("the window opens");
    assert_eq!(g.u8(player_at + MODEL).unwrap(), SCRATCH as u8);
    assert_eq!(g.u32(element(2) + UNIT + 4).unwrap(), RANGER_05A);
    // The hero's species' hands and body came with the body's unit.
    assert_eq!(g.u32(element(2) + HANDS).unwrap(), 0x1000_0001);
    assert_eq!(g.u32(element(2) + HANDS + 4).unwrap(), 0x2000_0002);
    assert_eq!(g.u32(element(2) + FP_BODY).unwrap(), 0x3000_0003);
    assert_eq!(g.u32(element(2) + FP_BODY + 4).unwrap(), 0x4000_0004);
    // The re-entered spawn sees the open window and writes nothing.
    assert!(put(&mut g, player_at, RANGER_05A, 0).unwrap().is_none());
    restore(&mut g, swap).unwrap();
    assert_eq!(g.u8(player_at + MODEL).unwrap(), 0);
    assert_eq!(g.u32(element(2) + UNIT + 4).unwrap(), 0);
    assert_eq!(g.u32(element(2) + HANDS).unwrap(), 0);
}

/// A fake game: every seat the level's own hero, seat `n` colour `n`.
struct Fake {
    name: &'static str,
    hero: u32,
    body: Option<u32>,
}

impl RosterProvider for Fake {
    fn name(&self) -> &'static str {
        self.name
    }
    fn seat(&self, _m: &dyn GuestMemory, seat: u16, hero: u32) -> Option<SeatLook> {
        (hero == self.hero).then_some(SeatLook {
            body: self.body,
            primary: Some(seat as u8),
        })
    }
}

#[test]
fn a_provider_answers_a_level_the_table_does_not_know() {
    let providers = Providers::new();
    assert!(providers.register(Arc::new(Fake {
        name: "fake",
        hero: 0xdead_beef,
        body: Some(0x1234_5678),
    })));
    // One provider per name.
    assert!(!providers.register(Arc::new(Fake {
        name: "fake",
        hero: 1,
        body: None,
    })));
    let mut g = world(0xdead_beef);
    let p2 = put_player(&mut g, 2);
    assert_eq!(
        spawn_body_in(&g, p2, &providers).unwrap(),
        Some((PLAYERS_DATA + 2 * PLAYER_SIZE, 0x1234_5678, 0))
    );
    assert_eq!(
        spawn_colour_in(&g, p2, &providers).unwrap(),
        Some((
            PLAYERS_DATA + 2 * PLAYER_SIZE + crate::appearance::PLAYER_LOOK,
            2
        ))
    );
}

#[test]
fn a_provider_whose_body_is_the_hero_keeps_the_stock_body_but_not_the_colour() {
    let providers = Providers::new();
    providers.register(Arc::new(Fake {
        name: "fake",
        hero: 0xdead_beef,
        body: Some(0xdead_beef),
    }));
    let mut g = world(0xdead_beef);
    let p1 = put_player(&mut g, 1);
    assert_eq!(spawn_body_in(&g, p1, &providers).unwrap(), None);
    assert!(spawn_colour_in(&g, p1, &providers).unwrap().is_some());
}

#[test]
fn a_missing_key_falls_back_to_the_stock_bodies() {
    let providers = Providers::new();
    providers.register(Arc::new(Fake {
        name: "fake",
        hero: 0x0bad_f00d,
        body: Some(7),
    }));
    let mut g = world(0xdead_beef);
    let p1 = put_player(&mut g, 1);
    assert_eq!(spawn_body_in(&g, p1, &providers).unwrap(), None);
    assert_eq!(spawn_colour_in(&g, p1, &providers).unwrap(), None);
    // No provider at all.
    assert_eq!(spawn_body_in(&g, p1, &Providers::new()).unwrap(), None);
}

#[test]
fn a_retail_level_ignores_the_providers() {
    let providers = Providers::new();
    providers.register(Arc::new(Fake {
        name: "fake",
        hero: HERO_05A,
        body: Some(7),
    }));
    let mut g = world(HERO_05A);
    let p2 = put_player(&mut g, 2);
    assert_eq!(
        spawn_body_in(&g, p2, &providers).unwrap(),
        Some((PLAYERS_DATA + 2 * PLAYER_SIZE, RANGER_05A, 0))
    );
    assert_eq!(spawn_colour_in(&g, p2, &providers).unwrap(), None);
}

/// A fake game that names a starting profile for seat 0 only.
struct Profiled;

impl RosterProvider for Profiled {
    fn name(&self) -> &'static str {
        "profiled"
    }
    fn seat(&self, _m: &dyn GuestMemory, _seat: u16, _hero: u32) -> Option<SeatLook> {
        None
    }
    fn profile(&self, _m: &dyn GuestMemory, seat: u16, hero: u32) -> Option<i16> {
        (hero == 0xdead_beef && seat == 0).then_some(3)
    }
}

#[test]
fn a_provider_names_the_seats_starting_profile() {
    let providers = Providers::new();
    providers.register(Arc::new(Profiled));
    let mut g = world(0xdead_beef);
    let p0 = put_player(&mut g, 0);
    let p1 = put_player(&mut g, 1);
    assert_eq!(spawn_profile_in(&g, p0, &providers).unwrap(), Some(3));
    assert_eq!(spawn_profile_in(&g, p1, &providers).unwrap(), None);
    // A retail level keeps its own profile.
    let mut g = world(HERO_05A);
    let p0 = put_player(&mut g, 0);
    assert_eq!(spawn_profile_in(&g, p0, &providers).unwrap(), None);
}

//! The drop ship in the director's script (docs/formats/firefight/firefight.md, "The
//! drop ship"): a squad arrives by ship when the zone has a path and the
//! ship is free, and every other squad arrives on foot. A `phantom` or
//! `pelican` squad rides that ship whatever its faction, and the two kinds
//! fly at once over different zones.

use crate::rules::firefight::{FirefightHost, ShipSeen};
use super::common::*;
use ::firefight::{Arrival, Command, Def, Drop, Outcome, ShipKind, SquadSpec};

/// A ship, and a path for the first of `two_zones`.
fn ship() -> ShipSeen {
    ShipSeen::phantom(true, vec![true, false])
}

/// [`small_def`] with the Marine, a human class, in place of the Elite.
fn marines() -> Def {
    let mut def = small_def(1, true);
    for wave in &mut def.rounds[0].waves {
        for squad in &mut wave.squads {
            squad.class = "marine".into();
        }
    }
    def.scoring.by_class = [("marine".into(), 100)].into();
    def
}

fn is_ship(command: &Command) -> bool {
    matches!(
        command,
        Command::DropSquad { .. }
            | Command::ShipHover { .. }
            | Command::ShipUnload { .. }
            | Command::ShipLeave { .. }
    )
}

#[test]
fn a_squad_arrives_by_ship_when_the_zone_has_a_path() {
    // One squad of one, never killed: the match stays on its first wave.
    let mut director = FirefightHost::start(small_def(1, true), settings(7)).unwrap();
    let mut world = World::new(1, two_zones());
    world.ship = ship();
    let run = run(&mut director, &mut world, 600, |_, _| {}, |_, _, _, _, _| {});
    let flown: Vec<_> = run
        .commands
        .iter()
        .filter(|(_, command)| is_ship(command))
        .cloned()
        .collect();
    // The wave starts on tick 2: the hover hold, then the squad by ship.
    // It unloads when the flight in is over (8 s, 240 ticks), leaves 2 s
    // (60 ticks) later, and the hold is off when the flight out is over.
    assert_eq!(
        flown,
        [
            (2, Command::ShipHover { ship: ShipKind::Phantom, on: true }),
            (
                2,
                Command::DropSquad {
                    slot: 0,
                    class: "elite".into(),
                    count: 1,
                    zone: 0,
                    weapon_tier: 0,
                    arrival: Arrival::Ship,
                    ship: ShipKind::Phantom,
                }
            ),
            (242, Command::ShipUnload { ship: ShipKind::Phantom }),
            (302, Command::ShipLeave { ship: ShipKind::Phantom, zone: 0 }),
            (542, Command::ShipHover { ship: ShipKind::Phantom, on: false }),
        ]
    );
    // The squad's placement is the ship's: no second one on foot.
    assert!(!run
        .commands
        .iter()
        .any(|(_, command)| matches!(command, Command::PlaceSquad { .. })));
}

#[test]
fn a_busy_ship_never_stalls_a_wave() {
    // The ship takes the first squad and is away for the rest of the match
    // (it is out for 600 ticks, the match is 30 long): the four other
    // waves place on foot on the golden's ticks and the match is won.
    let mut director = FirefightHost::start(small_def(1, true), settings(7)).unwrap();
    let mut world = World::new(1, two_zones());
    world.ship = ship();
    let run = run(
        &mut director,
        &mut world,
        100,
        kill_at_age_three,
        |_, _, _, _, _| {},
    );
    assert_eq!(run.outcome, Some(Outcome::Won));
    let by_ship: Vec<u32> = run
        .commands
        .iter()
        .filter_map(|(tick, c)| matches!(c, Command::DropSquad { .. }).then_some(*tick))
        .collect();
    let on_foot: Vec<u32> = run
        .commands
        .iter()
        .filter_map(|(tick, c)| matches!(c, Command::PlaceSquad { .. }).then_some(*tick))
        .collect();
    assert_eq!(by_ship, [2]);
    assert_eq!(on_foot, [8, 14, 20, 26]);
    // Never an unload or a second flight while the ship is out.
    assert!(!run.commands.iter().any(|(_, c)| matches!(c, Command::ShipUnload { .. })));
}

#[test]
fn a_ship_that_is_back_takes_the_next_squad() {
    // Each squad dies at once, the waves are 400 ticks apart: the ship
    // (back after 542 - 2 ticks) is away for the second wave and back for
    // the third.
    let mut def = small_def(1, true);
    for wave in &mut def.rounds[0].waves {
        wave.gap_ticks = 300;
    }
    let mut director = FirefightHost::start(def, settings(7)).unwrap();
    let mut world = World::new(1, two_zones());
    world.ship = ship();
    let run = run(
        &mut director,
        &mut world,
        3_000,
        kill_at_age_three,
        |_, _, _, _, _| {},
    );
    let by_ship: Vec<u32> = run
        .commands
        .iter()
        .filter_map(|(tick, c)| matches!(c, Command::DropSquad { .. }).then_some(*tick))
        .collect();
    // The warmup cuts the 300-tick first gap to one second, so wave 0
    // walks in at tick 30; wave 1 takes the ship, which is back 540 ticks
    // later for a later wave.
    let first_foot = run
        .commands
        .iter()
        .find_map(|(tick, c)| matches!(c, Command::PlaceSquad { .. }).then_some(*tick));
    assert_eq!(first_foot, Some(30));
    let first = *by_ship.first().expect("a squad by ship");
    assert!(first > 300, "{by_ship:?}");
    assert!(by_ship.len() >= 2, "{by_ship:?}");
    assert!(by_ship.iter().all(|t| *t == first || *t >= first + 540), "{by_ship:?}");
}

/// The run of a one-squad-of-one match of `def` on `ship`.
fn flown(def: Def, ship: ShipSeen) -> Vec<(u32, Command)> {
    let mut director = FirefightHost::start(def, settings(7)).unwrap();
    let mut world = World::new(1, two_zones());
    world.ship = ship;
    run(&mut director, &mut world, 600, |_, _| {}, |_, _, _, _, _| {})
        .commands
        .into_iter()
        .filter(|(_, command)| is_ship(command) || matches!(command, Command::PlaceSquad { .. }))
        .collect()
}

/// A Phantom and a Pelican, each with a path to the first zone, and the
/// Marine a human class.
fn both() -> ShipSeen {
    ShipSeen::phantom(true, vec![true, false])
        .with(ShipKind::Pelican, true, vec![true, false])
        .class("marine", Some(ShipKind::Pelican))
}

#[test]
fn a_human_squad_arrives_by_pelican() {
    let commands = flown(marines(), both());
    let pelican = ShipKind::Pelican;
    assert_eq!(
        commands,
        [
            (2, Command::ShipHover { ship: pelican, on: true }),
            (
                2,
                Command::DropSquad {
                    slot: 0,
                    class: "marine".into(),
                    count: 1,
                    zone: 0,
                    weapon_tier: 0,
                    arrival: Arrival::Ship,
                    ship: pelican,
                }
            ),
            (242, Command::ShipUnload { ship: pelican }),
            (302, Command::ShipLeave { ship: pelican, zone: 0 }),
            (542, Command::ShipHover { ship: pelican, on: false }),
        ]
    );
    // The Elite of the same kit still rides the Phantom.
    let covenant = flown(small_def(1, true), both());
    assert!(covenant.iter().all(|(_, c)| !matches!(
        c,
        Command::DropSquad { ship: ShipKind::Pelican, .. }
            | Command::ShipHover { ship: ShipKind::Pelican, .. }
    )));
    assert!(covenant.iter().any(|(_, c)| matches!(c, Command::DropSquad { ship: ShipKind::Phantom, .. })));
}

#[test]
fn a_cut_pelican_sends_humans_on_foot() {
    // The kit's Phantom is there and the Pelican was cut (not ready), or it
    // has no path to the zone: a human squad is placed on foot, and the
    // Phantom is never sent for it.
    for ship in [
        ShipSeen::phantom(true, vec![true, false]).class("marine", Some(ShipKind::Pelican)),
        ShipSeen::phantom(true, vec![true, false])
            .with(ShipKind::Pelican, false, vec![true, false])
            .class("marine", Some(ShipKind::Pelican)),
        ShipSeen::phantom(true, vec![true, false])
            .with(ShipKind::Pelican, true, vec![false, false])
            .class("marine", Some(ShipKind::Pelican)),
    ] {
        let commands = flown(marines(), ship.clone());
        assert_eq!(commands.len(), 1, "{ship:?}: {commands:?}");
        assert!(
            matches!(&commands[0], (2, Command::PlaceSquad { class, .. }) if class == "marine"),
            "{ship:?}: {commands:?}"
        );
    }
}

/// `def` with every wave squad's arrival `arrival`.
fn arriving(mut def: Def, arrival: Arrival) -> Def {
    for wave in &mut def.rounds[0].waves {
        for squad in &mut wave.squads {
            squad.arrival = arrival;
        }
    }
    def
}

/// The ship commands of `kind` in `commands`, and the squads it carried.
fn of_kind(commands: &[(u32, Command)], kind: ShipKind) -> Vec<(u32, Command)> {
    commands
        .iter()
        .filter(|(_, c)| match c {
            Command::DropSquad { ship, arrival, .. } => *arrival != Arrival::Pod && *ship == kind,
            Command::ShipHover { ship, .. }
            | Command::ShipUnload { ship }
            | Command::ShipLeave { ship, .. } => *ship == kind,
            _ => false,
        })
        .cloned()
        .collect()
}

/// A flight of `kind` to `zone` from tick 2 with the first slot's Elite
/// (`slot`), as [`a_squad_arrives_by_ship_when_the_zone_has_a_path`] has it.
fn flight(kind: ShipKind, slot: u8, class: &str, zone: u8) -> Vec<(u32, Command)> {
    vec![
        (2, Command::ShipHover { ship: kind, on: true }),
        (
            2,
            Command::DropSquad {
                slot,
                class: class.into(),
                count: 1,
                zone,
                weapon_tier: 0,
                arrival: Arrival::Ship,
                ship: kind,
            },
        ),
        (242, Command::ShipUnload { ship: kind }),
        (302, Command::ShipLeave { ship: kind, zone }),
        (542, Command::ShipHover { ship: kind, on: false }),
    ]
}

#[test]
fn a_named_ship_carries_any_faction() {
    // An Elite set to `pelican` rides the Pelican, never the Phantom its
    // faction would take.
    let commands = flown(arriving(small_def(1, true), Arrival::Pelican), both());
    assert_eq!(commands, flight(ShipKind::Pelican, 0, "elite", 0));
    // A Marine set to `phantom` rides the Phantom.
    let commands = flown(arriving(marines(), Arrival::Phantom), both());
    assert_eq!(commands, flight(ShipKind::Phantom, 0, "marine", 0));
    // `ship` is still the faction's.
    let commands = flown(arriving(marines(), Arrival::Ship), both());
    assert_eq!(commands, flight(ShipKind::Pelican, 0, "marine", 0));
}

#[test]
fn a_named_ship_the_kit_cannot_fly_sends_the_squad_on_foot() {
    // No Pelican, a Pelican out of the world, a Pelican with no path: the
    // `pelican` squad walks in on the wave's tick and the Phantom, ready
    // with a path, is never sent in its place.
    for ship in [
        ShipSeen::phantom(true, vec![true, false]),
        ShipSeen::phantom(true, vec![true, false]).with(ShipKind::Pelican, false, vec![true, false]),
        ShipSeen::phantom(true, vec![true, false]).with(ShipKind::Pelican, true, vec![false, true]),
    ] {
        let commands = flown(arriving(small_def(1, true), Arrival::Pelican), ship.clone());
        assert_eq!(commands.len(), 1, "{ship:?}: {commands:?}");
        assert!(
            matches!(&commands[0], (2, Command::PlaceSquad { zone: 0, .. })),
            "{ship:?}: {commands:?}"
        );
    }
}

/// [`small_def`] whose first wave is two Elites: one by `first` to zone
/// 0, one by `second` to `second_zone`.
fn staged(first: Arrival, second: Arrival, second_zone: u8) -> Def {
    let mut def = small_def(1, true);
    let squad = def.rounds[0].waves[0].squads[0].clone();
    def.rounds[0].waves[0].squads = vec![
        SquadSpec { arrival: first, drop: Drop::PreferZone(0), ..squad.clone() },
        SquadSpec { arrival: second, drop: Drop::PreferZone(second_zone), ..squad },
    ];
    def
}

/// The one-wave run of `def` over two hidden zones, each kind with a path
/// to the zones `paths` says.
fn staged_run(def: Def, paths: Vec<bool>) -> Vec<(u32, Command)> {
    let mut director = FirefightHost::start(def, settings(7)).unwrap();
    let mut world = World::new(1, vec![zone(false, 10), zone(false, 10)]);
    world.ship = ShipSeen::phantom(true, paths.clone()).with(ShipKind::Pelican, true, paths);
    run(&mut director, &mut world, 600, |_, _| {}, |_, _, _, _, _| {})
        .commands
        .into_iter()
        .filter(|(_, command)| is_ship(command) || matches!(command, Command::PlaceSquad { .. }))
        .collect()
}

#[test]
fn a_phantom_and_a_pelican_fly_one_wave_at_once() {
    // A staged wave: the Phantom to zone 0 and the Pelican to zone 1 on
    // the same tick, each on its own clock.
    let commands = staged_run(staged(Arrival::Phantom, Arrival::Pelican, 1), vec![true, true]);
    assert_eq!(of_kind(&commands, ShipKind::Phantom), flight(ShipKind::Phantom, 0, "elite", 0));
    assert_eq!(of_kind(&commands, ShipKind::Pelican), flight(ShipKind::Pelican, 1, "elite", 1));
    assert!(!commands.iter().any(|(_, c)| matches!(c, Command::PlaceSquad { .. })));
}

#[test]
fn two_ships_never_hold_over_one_zone() {
    // Both squads want zone 0: the Phantom takes it and the Pelican squad
    // walks in there on the same tick rather than wait.
    let commands = staged_run(staged(Arrival::Phantom, Arrival::Pelican, 0), vec![true, true]);
    assert_eq!(of_kind(&commands, ShipKind::Phantom), flight(ShipKind::Phantom, 0, "elite", 0));
    assert!(of_kind(&commands, ShipKind::Pelican).is_empty(), "{commands:?}");
    assert!(
        commands.iter().any(|(t, c)| *t == 2 && matches!(c, Command::PlaceSquad { slot: 1, zone: 0, .. })),
        "{commands:?}"
    );
}

#[test]
fn a_busy_named_ship_sends_the_next_squad_on_foot() {
    // Two `phantom` squads in one wave: the second does not wait for the
    // Phantom, and the parked Pelican is not sent for it.
    let commands = staged_run(staged(Arrival::Phantom, Arrival::Phantom, 1), vec![true, true]);
    assert_eq!(of_kind(&commands, ShipKind::Phantom), flight(ShipKind::Phantom, 0, "elite", 0));
    assert!(of_kind(&commands, ShipKind::Pelican).is_empty(), "{commands:?}");
    assert!(
        commands.iter().any(|(t, c)| *t == 2 && matches!(c, Command::PlaceSquad { slot: 1, zone: 1, .. })),
        "{commands:?}"
    );
}

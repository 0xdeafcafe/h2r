//! The encounter checks on invented encounters over three invented
//! floors: two linked 4 by 4 squares at z 0 and an unlinked one at x 20.
use super::super::{AreaRef, Limits, Order, Val, put_i16};
use super::*;
use crate::nav_view::{PathLink, Sector, ring_normal};
use crate::scenario::TagRef;
use map::{FourCC, TagId};

fn square(sector: usize, x: f32) -> Sector {
    let ring = vec![[x, 0.0, 0.0], [x + 4.0, 0.0, 0.0], [x + 4.0, 4.0, 0.0], [x, 4.0, 0.0]];
    Sector { bsp: 0, sector, flags: 0, hint: 0xffff, links: vec![], normal: ring_normal(&ring), ring }
}

fn nav() -> LevelPathfinding {
    let mut l = LevelPathfinding::default();
    l.sectors = vec![square(0, 0.0), square(1, 4.0), square(2, 20.0)];
    l.links = vec![PathLink { bsp: 0, link: 0, a: [4.0, 0.0, 0.0], b: [4.0, 4.0, 0.0], flags: 0, left: Some(0), right: Some(1) }];
    l
}

/// A squad with one spawn at (1, 1) in zone 0 with order 0, a zone whose
/// area 0 has a position at (5, 1) and area 1 one at (21, 1), and an
/// order sending the squad to both areas.
fn state() -> EncounterState {
    use super::super::layout as l;
    let mut e = Encounters::default();
    e.add_squad("grunts").unwrap();
    put_i16(&mut e.squads[0].raw, l::SQUAD_CHARACTER, 0);
    put_i16(&mut e.squads[0].raw, l::SQUAD_ZONE, 0);
    put_i16(&mut e.squads[0].raw, l::SQUAD_ORDER, 0);
    e.add_start(0, [1.0, 1.0, 0.1], 0.0).unwrap();
    e.add_zone("zone_a").unwrap();
    e.add_area(0, "far").unwrap();
    e.add_position(0, 0, [5.0, 1.0, 0.0]).unwrap();
    e.add_position(0, 1, [21.0, 1.0, 0.0]).unwrap();
    let mut order = Order { raw: vec![0; l::ORDERS.1], ..Order::default() };
    order.raw[..5].copy_from_slice(b"go_a\0");
    order.primary = vec![AreaRef { kind: 0, zone: 0, area: 0 }, AreaRef { kind: 0, zone: 0, area: 1 }];
    e.orders.push(order);
    EncounterState {
        source: e.clone(),
        now: e,
        characters: vec![TagRef { group: FourCC(*b"char"), id: TagId(0xe000_0001) }],
        ..EncounterState::default()
    }
}

fn codes(f: &[Finding]) -> Vec<&'static str> {
    f.iter().map(|f| f.code).collect()
}

#[test]
fn a_sound_encounter_on_the_mesh_only_wants_its_positions_bound() {
    let mut s = state();
    let mut f = audit(&s, Some(&nav()));
    f.retain(|f| f.code != "area_few_positions");
    // Area 1's position is on the unlinked floor: no walk reaches it.
    assert_eq!(codes(&f), ["position_unreachable", "position_unbound", "position_unbound"], "{f:#?}");
    assert!(!f[0].bindable && f[1].bindable);
    assert_eq!(f[0].target, Some(Target::Area(0, 1)));
    let n = nav();
    for p in 0..2 {
        let at = position_at(&s.now.zones[0].positions[p]);
        let on = locate_position(&n, &s.now.zones[0].raw, at);
        s.now.put_sector(0, p, on.as_ref()).unwrap();
    }
    assert_eq!(stored_sector(&s.now.zones[0].positions[0]), Some(1));
    let f = audit(&s, Some(&n));
    assert!(!codes(&f).contains(&"position_unbound"), "{f:#?}");
    // Moved off its sector, a bound position is stale.
    s.now.set(Target::Position(0, 0), "position", Val::Vec3([1.0, 1.0, 0.0]), &Limits::default()).unwrap();
    s.now.put_sector(0, 0, Some(&n.locate([5.0, 1.0, 0.0], None).unwrap())).unwrap();
    assert!(codes(&audit(&s, Some(&n))).contains(&"position_stale_sector"));
}

#[test]
fn missing_setup_is_named() {
    use super::super::layout as l;
    let mut s = state();
    put_i16(&mut s.now.squads[0].raw, l::SQUAD_CHARACTER, -1);
    put_i16(&mut s.now.squads[0].raw, l::SQUAD_ZONE, -1);
    put_i16(&mut s.now.squads[0].raw, l::SQUAD_ORDER, -1);
    s.now.add_squad("empty").unwrap();
    s.now.add_zone("bare").unwrap();
    s.now.orders[0].primary.clear();
    s.now.orders[0].secondary.push(AreaRef { kind: 0, zone: 7, area: 0 });
    s.now.add_position(0, 0, [50.0, 50.0, 0.0]).unwrap();
    let all = audit(&s, Some(&nav()));
    let f = codes(&all);
    for code in [
        "spawn_no_character",
        "squad_no_zone",
        "squad_no_order",
        "squad_no_spawns",
        "area_no_positions",
        "order_no_areas",
        "order_bad_area",
        "position_off_mesh",
    ] {
        assert!(f.contains(&code), "{code} in {f:?}");
    }
    assert_eq!(all[0].severity, Severity::Error, "errors first");
}

#[test]
fn without_pathfinding_one_finding_says_so() {
    let f = audit(&state(), None);
    assert_eq!(f[0].code, "no_pathfinding");
    assert!(!codes(&f).iter().any(|c| c.starts_with("position_") || *c == "spawn_off_mesh"));
}

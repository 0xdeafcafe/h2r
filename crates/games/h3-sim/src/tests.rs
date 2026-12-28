//! The marker lookup, the store's save and the empty step.

use sim_tags::formats::TagFormat;

use crate::state::{H3Object, LandingKind, Mode, Shields};
use crate::{H3Store, Step};

fn damaged(handle: u32) -> H3Object {
    H3Object {
        handle,
        mode: Mode::Airborne,
        grounded: false,
        crouching: true,
        airborne_ticks: 7,
        landing_ticks: 1,
        crouch_ticks: 3,
        lunge_ticks: 0,
        stun_ticks: 12,
        recharge_ticks: 90,
        shields: Shields::Recharging,
        landing_kind: LandingKind::Hard,
        since_jump: 4,
        no_ground_ticks: 2,
        stun_term_bits: 0.25f32.to_bits(),
        hit_stun_ticks: 9,
        stun_penalty_bits: 0.8f32.to_bits(),
        carry_anchor_bits: [0.5f32.to_bits(), 0, 0.25f32.to_bits()],
        carry_tick: 77,
        carry_kept: true,
        jump_cooldown: 5,
    }
}

fn world_of(objects: impl IntoIterator<Item = H3Object>) -> sim_world::World {
    let mut s = H3Store::new();
    for o in objects {
        s.objects.insert(o.handle, o);
    }
    let mut world = sim_world::World::new(7);
    world.attach(Box::new(s)).unwrap();
    world
}

#[test]
fn only_a_halo_3_definition_is_marked() {
    let mut s = H3Store::new();
    assert!(!s.create(0x0001_0001, TagFormat::Halo2));
    assert!(!s.create(0x0001_0002, TagFormat::Halo1));
    assert!(s.create(0x0001_0003, TagFormat::Halo3));
    assert_eq!(s.objects().count(), 1);
    assert_eq!(s.get(0x0001_0003), Some(&H3Object::standing(0x0001_0003)));
    assert!(s.get(0x0001_0003).unwrap().grounded);
    assert_eq!(s.get(0x0001_0003).unwrap().shields, Shields::Full);
}

#[test]
fn the_empty_step_is_unported_and_only_for_halo_3_bipeds() {
    let mut s = H3Store::new();
    s.create(5, TagFormat::Halo3);
    assert!(matches!(s.step(5), Some(Step::Unported(_))));
    assert_eq!(s.step(6), None);
    s.remove(5);
    assert_eq!(s.step(5), None);
}

#[test]
fn a_save_restores_byte_equal() {
    let world = world_of([H3Object::standing(0x0003_0001), damaged(0x0004_0002)]);
    let saved = world.save();

    let mut back = sim_world::World::new(7);
    back.attach(Box::new(H3Store::new())).unwrap();
    back.restore_into(&saved).unwrap();
    assert_eq!(back.save(), saved);
    assert_eq!(back.get::<H3Store>().get(0x0004_0002), Some(&damaged(0x0004_0002)));
}

#[test]
fn the_save_and_so_the_hash_covers_the_section() {
    let a = world_of([H3Object::standing(1)]).save();
    let b = world_of([H3Object { stun_ticks: 1, ..H3Object::standing(1) }]).save();
    assert_ne!(a, b);
}

#[test]
fn a_section_with_a_bad_body_or_order_is_refused() {
    use sim_world::Store;
    let s = H3Store::new();
    let two = |a: u32, b: u32| {
        let mut w = sim_world::Writer::new();
        w.u32(2);
        H3Object::standing(a).write(&mut w);
        H3Object::standing(b).write(&mut w);
        w.u32(0);
        w.u32(0);
        w.u32(0);
        w.u32(0);
        w.finish()
    };
    assert!(s.decode(crate::store::VERSION, &two(5, 4)).is_err());
    assert!(s.decode(crate::store::VERSION, &two(4, 5)).is_ok());
    assert!(s.decode(crate::store::VERSION + 1, &two(4, 5)).is_err());
    let mut bad = two(4, 5);
    bad[4 + 4] = 9; // the first object's mode
    assert!(s.decode(crate::store::VERSION, &bad).is_err());
    let mut long = two(4, 5);
    long.push(0);
    assert!(s.decode(crate::store::VERSION, &long).is_err());
}

#[test]
fn the_registered_step_claims_halo_3_bipeds_only_and_is_unported() {
    use sim_objects::movement::{Claim, Kind, MovementModel};
    let mut steps = sim_objects::steps::MovementSteps::default();
    crate::seam::register_in(&mut steps);
    let m = MovementModel::Halo3;
    assert_eq!(steps.claim(m, Kind::Biped, TagFormat::Halo3), Claim::Has);
    assert_eq!(steps.claim(m, Kind::Biped, TagFormat::Halo2), Claim::Lacks);
    assert_eq!(steps.claim(m, Kind::Vehicle, TagFormat::Halo3), Claim::NotServed);
    assert!(matches!(steps.step(m, Kind::Biped, 1, &mut sim_objects::steps::NoHost), Step::Unported(_)));
}

/// A Halo 3 level, or Halo 3's physics picked by hand: Halo 3's step moves
/// its players and AI, Halo 2's step drives its vehicles, and the Hornet
/// and the Chopper have their own behaviours on top. Halo 2's physics runs
/// none of it.
#[test]
fn a_halo_3_match_runs_its_bipeds_and_its_hornet_and_chopper() {
    use crate::vehicle::{BUOYANT, CHOPPER, VTOL};
    use sim_objects::movement::{Data, Kind, MovementModel, Route, route};
    use sim_objects::vehicle_behaviour::VehicleBehaviours;
    use std::sync::Arc;

    let (h2, h3) = (MovementModel::Halo2, MovementModel::Halo3);
    let mut steps = sim_objects::steps::MovementSteps::default();
    steps.register(Arc::new(sim_objects::vehicle::Halo2Step));
    crate::seam::register_in(&mut steps);
    let mut behaviours = VehicleBehaviours::default();
    behaviours.register(Arc::new(crate::seam::Halo3Vehicle));

    // The Spartan by its own definition, another game's by the match's table.
    let biped = |asked, format, globals| {
        let physics = steps.whole(asked);
        route(physics, Kind::Biped, Data { claim: steps.claim(physics, Kind::Biped, format), globals, native: false })
    };
    assert_eq!(biped(h3, TagFormat::Halo3, false), Route::Registered(h3));
    assert_eq!(biped(h3, TagFormat::Halo2, true), Route::Registered(h3));
    assert_eq!(biped(h2, TagFormat::Halo3, false), Route::Halo2);

    let vehicle = |asked| {
        let (driver, data) = steps.vehicle_claim(steps.whole(asked), 1, &mut sim_objects::steps::NoHost);
        route(driver, Kind::Vehicle, data)
    };
    assert_eq!([vehicle(h2), vehicle(h3)], [Route::Native(h2); 2]);

    // The definition's behaviour word, as the converter writes it.
    let runs = |asked, bits: u32| {
        behaviours
            .for_vehicle(steps.whole(asked), TagFormat::Halo3)
            .is_some_and(|b| b.applies(&|at| if at == 0x304 { bits } else { 0 }))
    };
    for (name, bits) in [("Hornet", VTOL), ("Chopper", CHOPPER)] {
        assert!(runs(h3, bits), "{name}");
        assert!(!runs(h2, bits), "{name} under Halo 2's physics");
    }
    assert!(!runs(h3, 0) && !runs(h3, BUOYANT), "a Warthog has none");
}

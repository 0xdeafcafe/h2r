//! The vehicles' plain data: who sits where, a turret's vehicle, the
//! memory's speeds, flips and exits. The helpers build vehicles for the
//! other tests (`vehicle::*`, `mind::ride`).

use super::*;

/// A vehicle of `class` at `at`, facing +X, upright and whole, with empty
/// seats of these roles.
pub(crate) fn vehicle(id: u32, class: Class, at: Vec3, seats: &[SeatRole]) -> Vehicle {
    Vehicle {
        id,
        class,
        position: at,
        forward: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        health: 1.0,
        alternate_fire: false,
        hull: None,
        gun: None,
        on: None,
        seats: seats
            .iter()
            .map(|&role| Seat {
                role,
                rider: None,
                entries: vec![Entry {
                    at: [at[0], at[1] + 0.65, at[2] + crate::mind::EYE],
                    forward: [0.0, 1.0, 0.0],
                    radius: 1.6,
                    facing: 1.4,
                    look: 1.0,
                    max_distance: 4.0,
                }],
                boards: None,
            })
            .collect(),
    }
}

pub(crate) fn ghost(id: u32, at: Vec3) -> Vehicle {
    let mut g = vehicle(
        id,
        Class::Scout,
        at,
        &[SeatRole::Driver, SeatRole::Passenger],
    );
    g.seats[1].boards = Some(0);
    g.seats[1].entries = vec![Entry {
        at: [at[0] - 0.25, at[1], at[2] + crate::mind::EYE],
        forward: [-1.0, 0.0, 0.0],
        radius: 1.0,
        facing: 2.0,
        look: 1.3,
        max_distance: 3.0,
    }];
    g
}

/// A Warthog `id` (driver, passenger) and its gun `id + 1` (a gunner's
/// seat) mounted on it.
pub(crate) fn warthog(id: u32, at: Vec3) -> [Vehicle; 2] {
    let hog = vehicle(
        id,
        Class::Jeep,
        at,
        &[SeatRole::Driver, SeatRole::Passenger],
    );
    let mut gun = vehicle(id + 1, Class::Turret, at, &[SeatRole::Gunner]);
    gun.on = Some(id);
    gun.position = [at[0] - 1.0, at[1], at[2] + 0.5];
    gun.seats[0].entries[0].at = [at[0] - 1.15, at[1], at[2] + crate::mind::EYE];
    gun.seats[0].entries[0].forward = [-1.0, 0.0, 0.0];
    [hog, gun]
}

/// Player `player` of `team` in seat `seat`.
pub(crate) fn sit(v: &mut Vehicle, seat: usize, player: u32, team: i16) {
    v.seats[seat].rider = Some(Rider { player, team });
}

#[test]
fn the_type_names_the_class_in_the_tags_order() {
    let all: Vec<Class> = (0..8).map(Class::from_type).collect();
    assert_eq!(
        all,
        vec![
            Class::Tank,
            Class::Jeep,
            Class::Boat,
            Class::Plane,
            Class::Scout,
            Class::Fighter,
            Class::Turret,
            Class::Unknown
        ]
    );
    for c in [Class::Scout, Class::Jeep, Class::Tank, Class::Fighter] {
        assert!(c.spec().drive, "{c:?}");
    }
    for c in [Class::Turret, Class::Boat, Class::Unknown] {
        assert!(!c.spec().drive, "{c:?}");
    }
    assert!(
        !Class::Jeep.spec().driver_guns,
        "a Warthog's driver only drives"
    );
    assert!(Class::Scout.spec().driver_guns);
}

#[test]
fn converted_halo_1_and_3_vehicles_land_in_the_class_their_converter_types_them() {
    // Halo 1 keeps Halo 2's order; the Halo 3 converter types the Mongoose
    // and Chopper as jeeps (1), the Prowler as a scout (4), the Hornet as a
    // plane (3), the plasma cannon as a turret (6).
    for (name, ty, class, drive) in [
        ("h1 warthog", 1, Class::Jeep, true),
        ("h1 scorpion", 0, Class::Tank, true),
        ("h1 ghost", 4, Class::Scout, true),
        ("h1 banshee", 5, Class::Fighter, true),
        ("h3 mongoose", 1, Class::Jeep, true),
        ("h3 chopper", 1, Class::Jeep, true),
        ("h3 prowler", 4, Class::Scout, true),
        ("h3 hornet", 3, Class::Plane, false),
        ("h3 plasma cannon", 6, Class::Turret, false),
    ] {
        assert_eq!(Class::from_type(ty), class, "{name}");
        assert_eq!(class.spec().drive, drive, "{name}");
    }
}

#[test]
fn a_vehicles_own_size_replaces_its_class_constants() {
    let mut mongoose = vehicle(1, Class::Jeep, [0.0; 3], &[SeatRole::Driver]);
    assert_eq!(mongoose.spec().half_width, Class::Jeep.spec().half_width);
    mongoose.hull = read::radius_hull(1.0);
    let spec = mongoose.spec();
    assert!((spec.half_width - (0.6 + 0.12)).abs() < 1e-6);
    assert!((spec.height - (0.7 + 0.12)).abs() < 1e-6);
    assert_eq!(read::radius_hull(0.0), None);
    assert_eq!(read::radius_hull(f32::NAN), None);
    assert_eq!(read::radius_hull(500.0), None);
}

#[test]
fn a_turret_belongs_to_its_vehicle_and_its_gunner_is_crew() {
    let [mut hog, mut gun] = warthog(10, [0.0; 3]);
    sit(&mut hog, 0, 3, 1);
    sit(&mut gun, 0, 4, 1);
    let s = Sight {
        riding: Some(Riding {
            vehicle: 11,
            seat: 0,
            role: SeatRole::Gunner,
        }),
        vehicles: vec![hog, gun],
    };
    let gun = s.get(11).unwrap();
    assert_eq!(s.root(gun).id, 10);
    assert_eq!(s.parts(10).count(), 2);
    let crew: Vec<_> = s.crew(10).collect();
    assert_eq!(crew.len(), 2);
    assert!(crew.contains(&(Rider { player: 4, team: 1 }, SeatRole::Gunner)));
    // The gunner rides the Warthog, not "the turret".
    assert_eq!(
        s.ridden_by(4).map(|(v, r)| (v.id, r)),
        Some((10, SeatRole::Gunner))
    );
    assert_eq!(s.ridden_by(3).map(|(v, _)| v.id), Some(10));
    assert_eq!(s.ridden_by(5), None);
    assert_eq!(s.mine().map(|v| v.id), Some(10));
}

#[test]
fn seats_free_and_points_in_the_vehicles_frame() {
    let mut g = ghost(1, [10.0, 0.0, 2.0]);
    assert_eq!(g.free(SeatRole::Driver), Some(0));
    sit(&mut g, 0, 0, 0);
    assert_eq!(g.free(SeatRole::Driver), None);
    assert!(g.has(SeatRole::Driver) && !g.has(SeatRole::Gunner));
    // Facing +Y: forward is +Y and left is -X.
    g.forward = [0.0, 1.0, 0.0];
    let p = g.local([1.0, 2.0]);
    assert!(
        (p[0] - 8.0).abs() < 1e-5 && (p[1] - 1.0).abs() < 1e-5,
        "{p:?}"
    );
    assert_eq!(p[2], 2.0);
    g.up = [0.0, 0.8, 0.2];
    assert!(!g.upright());
}

#[test]
fn the_skills_use_vehicles_more_in_order() {
    let w: Vec<Wheels> = Skill::ALL.iter().map(|&s| Wheels::of(s)).collect();
    for p in w.windows(2) {
        assert!(p[1].take_range > p[0].take_range);
        assert!(p[1].board_range >= p[0].board_range);
        assert!(p[1].board_speed >= p[0].board_speed);
    }
    assert_eq!(w[0].board_range, 0.0, "Easy never boards");
    assert!(!w[0].lock.waits, "Easy fires rockets unlocked");
    assert!(w[3].lock.hold() < w[1].lock.hold());
}

fn memory(vehicles: Vec<Vehicle>, riding: Option<Riding>) -> Memory {
    Memory {
        sight: Sight { riding, vehicles },
        ..Memory::default()
    }
}

#[test]
fn the_memory_works_out_speeds_from_positions() {
    let mut m = memory(vec![ghost(1, [0.0; 3])], None);
    m.update(100);
    assert_eq!(m.speed(1), 0.0, "first seen");
    m.sight.vehicles[0].position = [1.0, 0.0, 0.0];
    m.update(115);
    assert!((m.speed(1) - 2.0).abs() < 1e-4, "1 unit in half a second");
    assert_eq!(m.speed(2), 0.0, "not tracked");
}

#[test]
fn getting_out_shuns_the_vehicle_for_a_while() {
    let me = Riding {
        vehicle: 1,
        seat: 0,
        role: SeatRole::Driver,
    };
    let mut g = ghost(1, [0.0; 3]);
    sit(&mut g, 0, 0, 0);
    let mut m = memory(vec![g.clone()], Some(me));
    m.going = Some(Going {
        pick: plan::Pick {
            why: plan::Why::Take,
            vehicle: 1,
            root: 1,
            role: SeatRole::Driver,
        },
        since: 0,
        side: 0,
        holding: Some(5),
    });
    m.update(10);
    assert_eq!(m.going, None, "in: the going is done");
    assert!(!m.shunned(1, 10));
    // Out.
    g.seats[0].rider = None;
    m.sight = Sight {
        riding: None,
        vehicles: vec![g],
    };
    m.update(20);
    assert!(m.shunned(1, 21));
    assert!(!m.shunned(1, 20 + plan::SHUN_TICKS));
    m.update(20 + plan::SHUN_TICKS);
    assert!(!m.shunned(1, 20 + plan::SHUN_TICKS + 1), "forgotten");
}

#[test]
fn the_memory_counts_flipped_and_driverless_ticks() {
    let [hog, mut gun] = warthog(10, [0.0; 3]);
    sit(&mut gun, 0, 0, 0);
    let me = Riding {
        vehicle: 11,
        seat: 0,
        role: SeatRole::Gunner,
    };
    let mut m = memory(vec![hog, gun], Some(me));
    m.update(0);
    m.update(30);
    assert_eq!(m.driverless, 31, "nobody drives");
    assert_eq!(m.flipped, 0);
    sit(&mut m.sight.vehicles[0], 0, 5, 0);
    m.sight.vehicles[0].up = [0.0, 0.0, -1.0];
    m.update(40);
    assert_eq!(m.driverless, 0);
    assert_eq!(m.flipped, 10);
    m.reset();
    assert_eq!((m.flipped, m.driverless, m.going), (0, 0, None));
}

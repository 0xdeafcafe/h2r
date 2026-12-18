//! A steering marker for the drivable shoal and the way home from the island.
use super::*;
use agent_proto::hot::{COAST_BOUNDS, ISLAND_HALF, ISLAND_U, ISLAND_V, SHOAL_Z};
use guest_layout::{Object, Unit, object::DEPLETED};

// End of the level turning strip under the lookout in Studio's island terrain.
const SADDLE_END: f32 = ISLAND_V + 11.;

impl Native {
    pub fn guide_crossing(
        &self,
        m: &dyn GuestMemory,
        local: Body,
        cue: &mut hud_kit::IncursionObjective,
    ) {
        if local.at[1].abs() > COAST_BOUNDS[3] && local.at[1].abs() <= SADDLE_END {
            add_marker(cue, || self.crossing_target(m, local));
        }
    }

    fn crossing_target(
        &self,
        m: &dyn GuestMemory,
        local: Body,
    ) -> Option<hud_kit::IncursionTarget> {
        let velocity = driver_velocity(m, local.body)?;
        let walk = self.job.binding().ok()?;
        let side = walk.lookout_cache?[1].signum();
        let origin = 224. + 256. * f32::from(walk.index - 1);
        crossing(origin, side, local.at, velocity)
    }
}

// A driver can reverse all the way home while still facing the island.
// The seated biped's own velocity stays close to zero in either direction.
fn driver_velocity(m: &dyn GuestMemory, rider: objects::Body) -> Option<Point> {
    let parent = rider.parent(m).ok()??;
    if Unit::at(rider.addr).seat(m).ok()? != 0 {
        return None;
    }
    let (objects::VEHICLE, vehicle) = objects::get(m, parent).ok()?? else {
        return None;
    };
    if vehicle.damage_flags(m).ok()? & DEPLETED != 0 || vehicle.parent(m).ok()?.is_some() {
        return None;
    }
    Object::at(vehicle.addr).velocity(m).ok()
}

fn add_marker(
    cue: &mut hud_kit::IncursionObjective,
    marker: impl FnOnce() -> Option<hud_kit::IncursionTarget>,
) {
    if cue.targets[1].is_none() && !cue.capture.is_some_and(|p| p > 0.) {
        cue.targets[1] = marker();
    }
}

fn crossing(
    origin: f32,
    side: f32,
    [x, y, z]: Point,
    velocity: Point,
) -> Option<hud_kit::IncursionTarget> {
    // The two offshore joins of Studio's sea_drive, check/sea.rs::crossing.
    const LAUNCH_U: f32 = 96.;
    let near = COAST_BOUNDS[3];
    let far = ISLAND_V - ISLAND_HALF;
    let v = y * side;
    let offset = x - (origin + ISLAND_U);
    let along = velocity[1] * side;
    if !velocity[0].is_finite() || !along.is_finite() || along.abs() <= velocity[0].abs().max(0.5) {
        return None;
    }
    if v >= far {
        // A driver can remount well inland of the water. Stay within the
        // flat saddle and graded landing in ground/coast.rs::island.
        // Arriving drivers already have the lookout cue here.
        let half_width = if v > ISLAND_V + 3. { 2. } else { 6. };
        if !(along < 0.
            && v <= SADDLE_END
            && offset.abs() <= half_width
            && (SHOAL_Z - 1.5..=2.5 + 1.5).contains(&z))
        {
            return None;
        }
    } else {
        let lane = origin + LAUNCH_U + (ISLAND_U - LAUNCH_U) * (v - near) / (far - near);
        if !(v > near && (x - lane).abs() <= ISLAND_HALF && (z - SHOAL_Z).abs() <= 1.5) {
            return None;
        }
    }
    let (label, u, end) = if along > 0. {
        ("Island landing", ISLAND_U, far)
    } else if v >= far && offset.hypot(v - far) > 3. {
        // The mainland lies west of the turn. Pointing directly at it
        // cuts across the reef. Aim between the rocks until the driver
        // reaches the shoal, including when reversing off the saddle.
        ("Shoal crossing", ISLAND_U, far)
    } else {
        ("Mainland beach", LAUNCH_U, near)
    };
    Some(hud_kit::IncursionTarget {
        label,
        at: [origin + u, side * end, SHOAL_Z],
        metres: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::{global, testing::FakeGuest, view::fake};

    #[test]
    fn crossing_tracks_the_vehicle_in_forward_and_reverse_on_both_banks() {
        for side in [-1., 1.] {
            for x in [224., 480., 736., 992.] {
                let at = [x + 112., side * 224., -0.092];
                let out = crossing(x, side, at, [1.5, side * 13., 0.]).unwrap();
                let back = crossing(x, side, at, [-0.5, -side * 4., 0.]).unwrap();
                assert_eq!(out.at, [x + 128., side * 352., SHOAL_Z]);
                assert_eq!(back.at, [x + 96., side * 96., SHOAL_Z]);
                for v in [[0.; 3], [4., 1., 0.], [0., -0.0055, 0.]] {
                    assert!(crossing(x, side, at, v).is_none());
                }
                for p in [out.at, back.at, [x + 160., at[1], 0.], [at[0], at[1], 4.]] {
                    assert!(crossing(x, side, p, [0., side * 4., 0.]).is_none());
                }
                assert!(crossing(x, -side, at, [0., 4., 0.]).is_none());
            }
        }
    }

    #[test]
    fn crossing_guides_the_remounted_driver_home_from_either_saddle() {
        for side in [-1., 1.] {
            // Parked position from the recovery trial. The drive samples
            // come from the separate reverse run across the shoal.
            let parked = [351.987, side * 386.219, 2.533];
            let home = [0.12, -side * 4., 0.];
            let mut cue =
                crate::objective_hud::incursion("Optional", None, ("Relic", [0.; 3]), None, None);
            let mut expected = cue;
            expected.targets[1] = crossing(224., side, parked, home);
            assert_eq!(
                expected.targets[1].unwrap().at,
                [352., side * 352., SHOAL_Z]
            );
            for at in [
                parked,
                [352.147, side * 373.683, 2.462],
                [352.184, side * 365.676, 1.494],
                [352.186, side * 357.351, 0.243],
            ] {
                cue.targets[1] = None;
                add_marker(&mut cue, || crossing(224., side, at, home));
                assert_eq!(cue, expected);
                for v in [[0.; 3], [0., side * 6., 0.], [3., -side, 0.]] {
                    assert!(crossing(224., side, at, v).is_none());
                }
            }
            for at in [
                [359., parked[1], 2.5],
                [355., side * 390., 2.5],
                [352., side * (SADDLE_END + 1.), 2.5],
                [352., parked[1], 11.4],
            ] {
                assert!(crossing(224., side, at, home).is_none());
            }
        }
    }

    #[test]
    fn crossing_return_clears_the_reef_before_aiming_for_the_mainland() {
        for side in [-1., 1.] {
            let target =
                |x, v, z| crossing(480., side, [x, side * v, z], [0.5, -side * 5., 0.]).unwrap();
            for (x, v, z) in [
                (605.5, 373., 2.44),    // west end of the turnaround
                (603.02, 373.05, 2.42), // wider driven turn
                (605.5, 354., 0.),      // near the join, still off line
                (612., 353., 0.),
            ] {
                let cue = target(x, v, z);
                assert_eq!(cue.label, "Shoal crossing");
                assert_eq!(cue.at, [608., side * 352., SHOAL_Z]);
            }
            for (x, v) in [(608., 355.), (608., 352.), (604., 351.), (600., 333.)] {
                let cue = target(x, v, SHOAL_Z);
                assert_eq!(cue.label, "Mainland beach");
                assert_eq!(cue.at, [576., side * 96., SHOAL_Z]);
            }
        }
    }

    #[test]
    fn crossing_only_reads_a_live_drivers_vehicle() {
        let mut m = FakeGuest::new();
        let pool = fake::datums::<objects::Header>(&mut m, 0x10000, 8);
        m.put_u32(global::OBJECTS.base, pool.array.addr);
        let (id, header) = fake::push(&mut m, &pool);
        let car = objects::Body::at(0x30000);
        let rider = objects::Body::at(0x40000);
        m.map(car.addr, 0x1000);
        m.map(rider.addr, 0x1000);
        header.set_body(&mut m, car.addr).unwrap();
        header.set_kind(&mut m, objects::VEHICLE).unwrap();
        car.set_parent(&mut m, None).unwrap();
        let v = [0., -5., 0.];
        Object::at(car.addr)
            .set(&mut m, Object::VELOCITY, v)
            .unwrap();
        rider.set_parent(&mut m, Some(id)).unwrap();
        let unit = Unit::at(rider.addr);
        unit.set(&mut m, Unit::SEAT, 1).unwrap();
        assert_eq!(driver_velocity(&m, rider), None);
        unit.set(&mut m, Unit::SEAT, 0).unwrap();
        assert_eq!(driver_velocity(&m, rider), Some(v));
        rider.set_parent(&mut m, None).unwrap();
        assert_eq!(driver_velocity(&m, rider), None);
        rider.set_parent(&mut m, Some(id)).unwrap();
        let home = driver_velocity(&m, rider)
            .and_then(|v| crossing(224., 1., [351.987, 386.219, 2.533], v));
        assert_eq!(home.unwrap().label, "Shoal crossing");
        car.set_damage_flags(&mut m, DEPLETED).unwrap();
        assert_eq!(driver_velocity(&m, rider), None);
    }

    #[test]
    fn crossing_leaves_challenges_and_existing_markers_alone() {
        let target = crossing(480., 1., [592., 224., 0.], [0., 5., 0.]);
        let mut cue =
            crate::objective_hud::incursion("Optional", None, ("Deck", [0.; 3]), None, None);
        cue.merit = Some(3);
        let mut expected = cue;
        expected.targets[1] = target;
        add_marker(&mut cue, || target);
        assert_eq!(cue, expected);
        add_marker(&mut cue, || panic!("existing second target"));
        cue.targets[1] = None;
        cue.capture = Some(0.4);
        add_marker(&mut cue, || panic!("capture in progress"));
    }
}

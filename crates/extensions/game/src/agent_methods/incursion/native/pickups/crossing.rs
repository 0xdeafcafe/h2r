//! A steering marker for the drivable shoal between the two beaches.
use super::*;
use agent_proto::hot::{COAST_BOUNDS, ISLAND_HALF, ISLAND_U, ISLAND_V, SHOAL_Z};
use guest_layout::{Object, Unit, object::DEPLETED};

impl Native {
    pub fn guide_crossing(
        &self,
        m: &dyn GuestMemory,
        local: Body,
        cue: &mut hud_kit::IncursionObjective,
    ) {
        if local.at[1].abs() > COAST_BOUNDS[3] && local.at[1].abs() < ISLAND_V - ISLAND_HALF {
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
    let lane = origin + LAUNCH_U + (ISLAND_U - LAUNCH_U) * (v - near) / (far - near);
    if !(v > near && v < far && (x - lane).abs() <= ISLAND_HALF && (z - SHOAL_Z).abs() <= 1.5) {
        return None;
    }
    let along = velocity[1] * side;
    if !along.is_finite() || along.abs() <= velocity[0].abs().max(0.5) {
        return None;
    }
    let (label, u, end) = if along > 0. {
        ("Island landing", ISLAND_U, far)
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
                    assert!(crossing(x, side, p, [0., 4., 0.]).is_none());
                }
                assert!(crossing(x, -side, at, [0., 4., 0.]).is_none());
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
        car.set_damage_flags(&mut m, DEPLETED).unwrap();
        assert_eq!(driver_velocity(&m, rider), None);
        rider.set_parent(&mut m, None).unwrap();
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

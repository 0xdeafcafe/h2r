//! Recheck the occupied footprint on the game thread. A staged upload can
//! finish several ticks after the player moved onto the section it retires.
use guest_layout::{
    GuestMemory,
    view::{self, objects, players},
};
use sim_collision::{hulls, live_floor, patches as terrain};

use super::{instances, patches};

struct Footprint {
    position: [f32; 3],
    chassis: Option<[f32; 3]>,
}

fn local(m: &dyn GuestMemory) -> view::R<Option<Footprint>> {
    let Some(list) = players::array(m)? else {
        return Ok(None);
    };
    for (_, player) in list.live(m, 16)? {
        if !player.listed(m)? || player.local_user(m)? != 0 {
            continue;
        }
        let Some(unit) = player.unit(m)? else {
            continue;
        };
        let Some((objects::BIPED, body)) = objects::get(m, unit)? else {
            continue;
        };
        if body.damage_flags(m)? & guest_layout::object::DEPLETED != 0 {
            continue;
        }
        if let Some(parent) = body.parent(m)? {
            // The seated biped's position is relative to its vehicle.
            let Some((objects::VEHICLE, vehicle)) = objects::get(m, parent)? else {
                continue;
            };
            return Ok(Some(Footprint {
                position: vehicle.position(m)?,
                chassis: Some(vehicle.forward(m)?),
            }));
        }
        return Ok(Some(Footprint {
            position: body.position(m)?,
            chassis: None,
        }));
    }
    Ok(None)
}

pub(super) fn read(m: &dyn GuestMemory) -> Result<Support, String> {
    let ground = terrain::current();
    let built = hulls::current();
    if ground.is_none() && built.is_none() {
        return Ok(Support::default());
    }
    let Some(body) = local(m).map_err(|e| format!("cannot read local player support: {e:?}"))?
    else {
        return Ok(Support::default());
    };
    if !body.position.iter().all(|v| v.is_finite()) {
        return Err("invalid local player position".into());
    }
    Ok(body.measure(ground.as_deref(), built.as_deref().map(Vec::as_slice)))
}

#[derive(Default)]
pub(super) struct Support {
    // Measured distance from each downward probe to the existing floor.
    contacts: Vec<([f32; 3], f32)>,
    depth: f32,
}

fn floor(
    start: [f32; 3],
    depth: f32,
    ground: Option<&terrain::Set>,
    built: Option<&[hulls::Hull]>,
) -> Option<f32> {
    let (_, hit) = live_floor::nearest(built, ground, start, [0., 0., -depth], 1.)?;
    (hit.plane[2] >= 0.55).then_some(hit.fraction * depth)
}

impl Footprint {
    fn measure(&self, ground: Option<&terrain::Set>, built: Option<&[hulls::Hull]>) -> Support {
        // World units. Approximate a Warthog's wheelbase about its origin.
        let (up, depth, offsets) = if let Some([fx, fy, _]) = self.chassis {
            let length = fx.hypot(fy);
            let (c, s) = if length.is_finite() && length > 0.001 {
                (fx / length, fy / length)
            } else {
                (1., 0.)
            };
            let points = [
                [0., 0.],
                [0.8, 0.38],
                [0.8, -0.38],
                [-0.8, 0.38],
                [-0.8, -0.38],
            ];
            (
                0.30,
                1.6,
                points.map(|[x, y]| [c * x - s * y, s * x + c * y]),
            )
        } else {
            (
                0.12,
                1.,
                [[0., 0.], [0.12, 0.], [-0.12, 0.], [0., 0.12], [0., -0.12]],
            )
        };
        let [x, y, z] = self.position;
        let contacts = offsets
            .into_iter()
            .filter_map(|[dx, dy]| {
                let start = [x + dx, y + dy, z + up];
                floor(start, depth, ground, built).map(|d| (start, d))
            })
            .collect();
        Support { contacts, depth }
    }
}

impl Support {
    pub(super) fn check(
        &self,
        ground: &patches::Set,
        built: &instances::Set,
    ) -> Result<(), String> {
        if self.contacts.is_empty() {
            return Ok(());
        }
        let terrain = terrain::Set::new().with(&patches::collision_grids(ground));
        let hulls = instances::collision_hulls(built);
        // IDs and hull order can change. A replacement floor may even
        // change from a patch to a bridge in this same transaction.
        for &(start, before) in &self.contacts {
            if floor(start, self.depth, Some(&terrain), Some(&hulls))
                .is_none_or(|after| after > before + 0.10)
            {
                return Err(format!(
                    "region would remove local player support at [{:.3}, {:.3}, {:.3}]",
                    start[0],
                    start[1],
                    start[2] - before
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Changes, inline};
    use super::*;
    use guest_layout::{testing::FakeGuest, view::fake};
    use serde_json::json;
    use std::sync::Arc;

    fn patch(id: &str, x: i32) -> patches::Patch {
        patches::Patch {
            id: id.into(),
            grid: Arc::new(terrain::Grid::new([x, 0], 0, vec![0; 65 * 65], [0; 64]).unwrap()),
            materials: vec!["dev".into()],
            weights: None,
            solid: true,
            reveal: 1.,
        }
    }

    fn slab(id: &str, min_x: f32, top: f32) -> instances::Instance {
        instances::Instance {
            id: id.into(),
            light: "quick".into(),
            hulls: vec![instances::Hull {
                faces: vec![],
                planes: vec![
                    [-1., 0., 0., -min_x],
                    [1., 0., 0., 32.],
                    [0., -1., 0., 0.],
                    [0., 1., 0., 32.],
                    [0., 0., 1., top],
                    [0., 0., -1., 0.3 - top],
                ],
            }],
        }
    }

    fn apply(
        body: Footprint,
        ground: &mut patches::Set,
        built: &mut instances::Set,
        changes: Changes,
    ) -> Result<(), String> {
        let terrain = terrain::Set::new().with(&patches::collision_grids(ground));
        let hulls = instances::collision_hulls(built);
        let occupied = body.measure(Some(&terrain), Some(&hulls));
        changes
            .apply_checked(0, ground, built, |p, i| occupied.check(p, i))
            .map(|_| ())
    }

    #[test]
    fn veto_keeps_both_sets_and_allows_equal_height_bridge() {
        let mut ground = patches::Set::default();
        ground.put_all(vec![patch("floor", 0)]).unwrap();
        let mut built = instances::Set::default();
        built.put(slab("shutter", 20., 2.)).unwrap();
        let before = (ground.state_rev(), built.rev());
        let foot = || Footprint {
            position: [8., 8., 0.],
            chassis: None,
        };
        let edit =
            || inline(json!({"remove_patches":["floor"], "remove_instances":["shutter"]})).unwrap();
        assert!(
            apply(foot(), &mut ground, &mut built, edit())
                .unwrap_err()
                .contains("local player support")
        );
        assert_eq!((ground.state_rev(), built.rev()), before);
        assert!(ground.get("floor").is_some() && built.get("shutter").is_some());
        let mut replacement = edit();
        replacement.instances.push(slab("bridge", 0., 0.));
        apply(foot(), &mut ground, &mut built, replacement).unwrap();
        assert!(ground.get("floor").is_none() && built.get("bridge").is_some());
    }

    #[test]
    fn protect_hull_over_lower_ground_but_allow_shutter_and_airborne_removal() {
        let mut ground = patches::Set::default();
        ground.put_all(vec![patch("floor", 0)]).unwrap();
        let mut built = instances::Set::default();
        built.put(slab("a.shutter", 20., 2.)).unwrap();
        built.put(slab("bridge", 0., 0.5)).unwrap();
        let body = |z| Footprint {
            position: [8., 8., z],
            chassis: None,
        };
        let remove = |id| inline(json!({"remove_instances":[id]})).unwrap();
        apply(body(0.5), &mut ground, &mut built, remove("a.shutter")).unwrap();
        assert!(apply(body(0.5), &mut ground, &mut built, remove("bridge")).is_err());
        apply(body(3.), &mut ground, &mut built, remove("bridge")).unwrap();
    }

    #[test]
    fn seated_player_uses_current_chassis_across_section_boundary() {
        let mut m = FakeGuest::default();
        let players_addr = 0x8000_0000;
        let objects_addr = 0x8010_0000;
        for (global, hdr) in [
            (guest_layout::points::PLAYERS.base, players_addr),
            (guest_layout::points::OBJECTS.base, objects_addr),
        ] {
            m.map(global, 4);
            m.put_u32(global, hdr);
        }
        let players = fake::datums::<players::Player>(&mut m, players_addr, 16);
        let objects = fake::datums::<objects::Header>(&mut m, objects_addr, 64);
        let (unit_h, unit) = fake::push(&mut m, &objects);
        let (vehicle_h, vehicle) = fake::push(&mut m, &objects);
        let (_, player) = fake::push(&mut m, &players);
        player.set_local_user(&mut m, 0).unwrap();
        player.set_unit(&mut m, Some(unit_h)).unwrap();
        let biped = objects::Body::at(0x8020_0000);
        let car = objects::Body::at(0x8021_0000);
        for (header, body, kind) in [
            (unit, biped, objects::BIPED),
            (vehicle, car, objects::VEHICLE),
        ] {
            m.map(body.addr, 0x400);
            header.set_body(&mut m, body.addr).unwrap();
            header.set_kind(&mut m, kind).unwrap();
        }
        biped.set_parent(&mut m, Some(vehicle_h)).unwrap();
        biped.set_position(&mut m, [0., 0., 0.]).unwrap();
        car.set_forward(&mut m, [1., 0., 0.]).unwrap();
        car.set_position(&mut m, [16., 8., 0.4]).unwrap();

        let mut ground = patches::Set::default();
        ground
            .put_all(vec![patch("west", 0), patch("east", 1)])
            .unwrap();
        let mut built = instances::Set::default();
        let edit = || inline(json!({"remove_patches":["east"]})).unwrap();
        let staged = edit();
        // Arrive with only the front wheels across the seam after parsing.
        car.set_position(&mut m, [31.5, 8., 0.4]).unwrap();
        let current = local(&m).unwrap().unwrap();
        assert!(apply(current, &mut ground, &mut built, staged).is_err());
        car.set_forward(&mut m, [0., 1., 0.]).unwrap();
        apply(local(&m).unwrap().unwrap(), &mut ground, &mut built, edit()).unwrap();
    }
}

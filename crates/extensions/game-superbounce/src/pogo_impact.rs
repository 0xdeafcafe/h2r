//! The chain reads contact and confirms a bounce on different ticks.
//! Keep the floor under the touchdown, even if the piston is metres away
//! by the time the launch is known. Only the exhaust rides the posed foot.

use std::sync::Mutex;

use game_core::mode_hooks::PogoImpact;
use superbounce::Vec3;

use super::{Room, lock};
use crate::bounce_model::{MONSTER_VZ, Physics, Seen, TELEPORT, landing::distance};
use crate::pogo::{SPRING_TICKS, TICK_RATE, impact_of};
use crate::pogo_ride::Ridden;
use crate::superbounce_charge::{LAUNCH_TICKS, SINK};

struct Contact {
    rider: (u8, u32, u32),
    tick: u32,
    last: u32,
    position: Vec3,
    launched: bool,
    in_frame: bool,
    image: PogoImpact,
}

static CONTACT: Mutex<Option<Contact>> = Mutex::new(None);

pub(super) fn reset() {
    *lock(&CONTACT) = None;
}

pub(super) fn on_tick(tick: u32, players: &[Seen], physics: &[(u8, Physics)], room: &Room) {
    let Some(rider) = crate::pogo_ride::local() else {
        return reset();
    };
    let Some(body) = players
        .iter()
        .find(|p| p.slot == rider.slot)
        .and_then(|p| p.tick)
        .filter(|p| p.unit == rider.unit && p.position.iter().all(|x| x.is_finite()))
    else {
        return reset();
    };
    let mut contact = lock(&CONTACT);
    *contact = step(contact.take(), tick, &rider, body.position, physics, room);
}

fn step(
    old: Option<Contact>,
    tick: u32,
    rider: &Ridden,
    position: Vec3,
    physics: &[(u8, Physics)],
    room: &Room,
) -> Option<Contact> {
    let key = (rider.slot, rider.unit, rider.weapon);
    let mut contact = old.filter(|c| {
        c.rider == key
            && c.image.style == rider.sample.style
            && tick.wrapping_sub(c.last) <= 1
            && distance(position, c.position) <= TELEPORT
    });
    for &(_, event) in physics.iter().filter(|(slot, _)| *slot == rider.slot) {
        match event {
            Physics::Touchdown { down, .. } => {
                // The body can sink into the seam or already be rising.
                // Never pull a hit over a gap down to a different storey.
                let [x, y, z] = position;
                let floor = room
                    .floor_at([x, y], z + SINK)
                    .filter(|h| z - h <= SINK)
                    .unwrap_or(z);
                contact = Some(Contact {
                    rider: key,
                    tick,
                    last: tick,
                    position,
                    launched: false,
                    in_frame: false,
                    image: PogoImpact {
                        style: rider.sample.style,
                        floor: [x, y, floor],
                        piston: None,
                        strength: impact_of(-down),
                        seed: tick ^ u32::from(rider.slot).rotate_left(16),
                        age: 0.0,
                    },
                });
            }
            Physics::Launch { speed, .. } => {
                let c = contact.as_mut()?;
                if tick.wrapping_sub(c.tick) != LAUNCH_TICKS || !speed.is_finite() {
                    return None;
                }
                c.launched = true;
                c.image.strength = c.image.strength.max((speed / MONSTER_VZ).clamp(0.0, 1.0));
            }
            // A confirmed bounce can end its chain immediately if the
            // airborne bit is still clear on the verdict tick.
            Physics::Grounded => {
                let c = contact.as_ref()?;
                if !c.launched || tick.wrapping_sub(c.tick) != LAUNCH_TICKS {
                    return None;
                }
            }
        }
    }
    let mut c = contact?;
    let elapsed = tick.wrapping_sub(c.tick);
    if elapsed >= LAUNCH_TICKS && !c.launched {
        return None;
    }
    c.image.age = elapsed.saturating_sub(LAUNCH_TICKS) as f32 / TICK_RATE;
    c.image.piston = None;
    c.in_frame = false;
    c.last = tick;
    c.position = position;
    (c.image.age < 0.5).then_some(c)
}

// Only pogo-view runs the pose pass. Never reuse a previous frame's foot
// if the object or its skeleton is unavailable in this frame.
pub(crate) fn begin_frame() {
    if let Some(c) = lock(&CONTACT).as_mut() {
        c.image.piston = None;
        c.in_frame = true;
    }
}

pub(crate) fn posed(r: &Ridden, foot: Vec3) {
    if let Some(c) = lock(&CONTACT).as_mut()
        && c.rider == (r.slot, r.unit, r.weapon)
        && c.launched
        && c.image.age < SPRING_TICKS as f32 / TICK_RATE
        && foot.iter().all(|x| x.is_finite())
    {
        c.image.piston = Some(foot);
    }
}

/// The same snapshot for every view of a sealed frame.
pub fn current() -> Option<PogoImpact> {
    if !super::active() {
        return None;
    }
    lock(&CONTACT)
        .as_ref()
        .filter(|c| c.launched && c.in_frame)
        .map(|c| c.image)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bounce_model::{Medals, PlayerTick};
    use crate::pogo::{Rider, RiderTick};
    use pogo::Style;

    fn rider() -> Ridden {
        let sample = Rider::new()
            .step(Some(&RiderTick {
                style: Style::Unsc,
                airborne: true,
                vz: -9.0,
                bounce: None,
            }))
            .sample
            .unwrap();
        Ridden {
            slot: 2,
            unit: 4,
            weapon: 8,
            local: true,
            charge: 0,
            sample,
        }
    }

    #[test]
    fn delayed_verdict_uses_the_floor_under_contact_and_expires() {
        let room = Room::new(&[superbounce::Poly {
            verts: vec![[0., 0., 1.], [5., 0., 1.], [5., 5., 1.], [0., 5., 1.]],
            normal: [0., 0., 1.],
        }]);
        let r = rider();
        let mut medals = Medals::new();
        let mut contact = None;
        for tick in 0..20 {
            // Fall, sink, then launch one tick after contact.
            let (z, vz) = match tick {
                0 => (1.25, -10.0),
                1 => (0.8, 0.0),
                _ => (1.0 + (tick - 2) as f32 * 0.3, 9.0),
            };
            let position = [1.0 + tick as f32, 2.0, z];
            let body = PlayerTick {
                unit: r.unit,
                position,
                velocity: [0., 0., vz],
                airborne: tick != 1,
                crouching: false,
                word: Some((-3i32) as u32),
            };
            medals.step(
                tick,
                &[Seen {
                    slot: r.slot,
                    user: Some(0),
                    tick: Some(body),
                }],
                &[],
            );
            contact = step(contact, tick, &r, position, medals.physics(), &room);
            let hit = contact.as_ref().filter(|c| c.launched);
            if (4..19).contains(&tick) {
                let c = hit.unwrap();
                assert_eq!(c.image.floor, [2., 2., 1.]);
                assert_eq!(c.image.age, (tick - 4) as f32 / TICK_RATE);
            } else {
                assert!(hit.is_none());
            }
        }
    }

    #[test]
    fn misses_swaps_seeks_and_other_players_cannot_light_a_contact() {
        let room = Room::default();
        let r = rider();
        let touch = Physics::Touchdown { down: 8., up: 0. };
        let launch = Physics::Launch {
            speed: 9.,
            spot: None,
        };
        let at = [0.; 3];
        let start = || step(None, 10, &r, at, &[(2, touch)], &room);
        let mut other = r;
        other.weapon += 1;
        assert!(step(start(), 11, &other, at, &[], &room).is_none());
        assert!(step(start(), 9, &r, at, &[], &room).is_none());
        assert!(step(start(), 11, &r, [10.; 3], &[], &room).is_none());
        assert!(step(None, 13, &r, at, &[(2, launch)], &room).is_none());
        let c = step(start(), 11, &r, at, &[], &room);
        let c = step(c, 12, &r, at, &[], &room);
        assert!(step(c, 13, &r, at, &[(1, launch)], &room).is_none());
    }
}

//! Incursion water. Read the local root when terrain is published. At seal
//! the same game frame supplies the effects and clock. Each drawn BSP owns
//! its trails, so a queued world swap cannot put spray on the next map.
use super::super::inlets::{Mask, bounds};
use super::{Motion, Mover, local_root};
use frame_scene::{
    FrameScene,
    effect::{PartEvent, PartKind},
};
use game_core::bounce_model::landing::GRAVITY;
use guest_layout::{DatumHandle, GuestMemory, Unit, Weapon, view::objects};
use native_render::{
    particle_system::Spawn,
    water::{
        ripple::{self, Stamp},
        sim::game_seconds,
    },
};
use sim_collision::{
    hulls,
    patches::{self, Set},
};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

#[derive(Default)]
pub(crate) struct Effects(Arc<Mutex<Trails>>);

struct Pending {
    epoch: u64,
    effects: Arc<Mutex<Trails>>,
    actor: Option<Mover>,
    weapon: Option<Magazine>,
    water: Water,
}

// A round can pass through an inlet and make no effect part at all.
// Only fire a visual ray on a real decrement of the same held magazine.
// Use the unit's aiming ray so a spectator camera cannot move the hit.
#[derive(Clone, Copy)]
struct Magazine {
    owner: u32,
    handle: u32,
    rounds: i16,
    eye: [f32; 3],
    aim: [f32; 3],
}

impl Magazine {
    fn read(mem: &dyn GuestMemory, actor: Mover) -> Option<Self> {
        if actor.vehicle {
            return None;
        }
        let owner = DatumHandle(actor.handle);
        let (_, body) = objects::get(mem, owner).ok()??;
        let unit = Unit::at(body.addr);
        let handle = unit.held_weapon(mem).ok()??.raw();
        let (objects::WEAPON, weapon) = objects::get(mem, DatumHandle(handle)).ok()?? else {
            return None;
        };
        Some(Self {
            owner: actor.handle,
            handle,
            rounds: Weapon::at(weapon.addr).magazine_loaded(mem).ok()?,
            eye: game_core::weapon_origin::eye(mem, owner).ok()??,
            aim: unit.aim(mem).ok()?,
        })
    }

    fn discharged(self, before: Self) -> bool {
        self.owner == before.owner
            && self.handle == before.handle
            && self.rounds >= 0
            && (1..=6).contains(&before.rounds.saturating_sub(self.rounds))
    }
}

// The host publishes the ground on the game thread before the frame gets
// its final list of part events. Consume it once, never on a display redraw.
static NEXT: Mutex<Option<Pending>> = Mutex::new(None);

impl Effects {
    pub(crate) fn prepare(&self, mask: Mask, mem: &dyn GuestMemory) {
        let water = (mask != 0)
            .then(patches::current)
            .flatten()
            .map(|bed| Water {
                mask,
                bed,
                obstacles: hulls::current(),
            });
        if water.is_none() {
            *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Trails::default();
        }
        let next = water.map(|water| {
            let actor = local_root(mem);
            Pending {
                epoch: render_bridge::native_map_work::generation(),
                effects: Arc::clone(&self.0),
                actor,
                weapon: actor.and_then(|m| Magazine::read(mem, m)),
                water,
            }
        });
        *NEXT.lock().unwrap_or_else(|e| e.into_inner()) = next;
    }

    pub(crate) fn draw(&self, mask: Mask, tick: u32, ripples: &ripple::Ripples) {
        let mut trails = self.0.lock().unwrap_or_else(|e| e.into_inner());
        trails.drain(mask, tick, |s| ripples.spawn(s));
    }
}

pub(crate) fn seal(scene: &FrameScene) -> Vec<Spawn> {
    let next = NEXT.lock().unwrap_or_else(|e| e.into_inner()).take();
    let Some(frame) = next.filter(|f| f.epoch == scene.id.map_epoch) else {
        return Vec::new();
    };
    let mut trails = frame.effects.lock().unwrap_or_else(|e| e.into_inner());
    trails.advance(
        scene.id.tick,
        &frame.water,
        frame.actor,
        frame.weapon,
        &scene.part_events,
    )
}

struct Water {
    mask: Mask,
    bed: Arc<Set>,
    obstacles: Option<Arc<Vec<hulls::Hull>>>,
}

#[derive(Clone, Copy)]
struct Hit {
    sheet: Mask,
    at: [f32; 3],
    bed: f32,
}

impl Water {
    fn crossing(&self, shot: Magazine) -> Option<Hit> {
        let Magazine { eye, aim, .. } = shot;
        if !eye.iter().chain(&aim).all(|n| n.is_finite()) || aim[2] >= -0.001 {
            return None;
        }
        let mut sheets = self.mask;
        while sheets != 0 {
            let i = sheets.trailing_zeros() as u8;
            sheets &= sheets - 1;
            let plane = bounds(i).min[2];
            let t = (plane - eye[2]) / aim[2];
            if !(0.001..=96.0).contains(&t) {
                continue;
            }
            let delta = aim.map(|n| n * t);
            let Some(hit) = self.surface(eye[0] + delta[0], eye[1] + delta[1]) else {
                continue;
            };
            if hit.sheet != 1 << i {
                continue;
            }
            if patches::segment(&self.bed, eye, delta, 1.).is_some()
                || self
                    .obstacles
                    .as_ref()
                    .is_some_and(|obstacles| hulls::segment(obstacles, eye, delta, 1.).is_some())
            {
                return None;
            }
            return Some(hit);
        }
        None
    }

    // All four sides of a candidate sheet extend under dry ground. Test
    // the same collision triangle the player stands on, including holes.
    fn surface(&self, x: f32, y: f32) -> Option<Hit> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let mut sheets = self.mask;
        while sheets != 0 {
            let i = sheets.trailing_zeros() as u8;
            sheets &= sheets - 1;
            let b = bounds(i);
            if x < b.min[0] || x > b.max[0] || y < b.min[1] || y > b.max[1] {
                continue;
            }
            let bed = patches::height(&self.bed, x, y)?;
            if !bed.hole && bed.z < b.min[2] {
                return Some(Hit {
                    sheet: 1 << i,
                    at: [x, y, b.min[2]],
                    bed: bed.z,
                });
            }
        }
        None
    }
}

#[derive(Default)]
struct Trails {
    motion: Motion,
    magazine: Option<Magazine>,
    last_tick: u32,
    rings: VecDeque<(u32, Mask, Stamp)>,
    bursts: VecDeque<Burst>,
}

impl Trails {
    fn emit(&mut self, tick: u32, hit: Hit, radius: f32, strength: f32, outward: [f32; 2]) {
        let [x, y, _] = hit.at;
        if self.rings.len() == ripple::MAX_CONTACTS {
            self.rings.pop_front();
        }
        self.rings.push_back((
            tick,
            hit.sheet,
            Stamp {
                position: [x, y],
                radius,
                strength,
                rings: ripple::RING_CYCLES,
                pattern: 0,
                life: 0.96,
                spread: 2.4,
            },
        ));
        if self.bursts.len() == 32 {
            self.bursts.pop_front();
        }
        self.bursts.push_back(Burst {
            tick,
            hit,
            outward,
            strength,
        });
    }

    fn advance(
        &mut self,
        tick: u32,
        water: &Water,
        actor: Option<Mover>,
        weapon: Option<Magazine>,
        events: &[PartEvent],
    ) -> Vec<Spawn> {
        if tick < self.last_tick {
            *self = Self::default();
        }
        self.bursts
            .retain(|b| b.hit.sheet & water.mask != 0 && tick.wrapping_sub(b.tick) < 24);
        self.rings.retain(|(_, sheet, _)| sheet & water.mask != 0);
        self.motion.current = actor;
        let last = self.motion.last;
        if let (Some(old), Some(now)) = (last, self.motion.step()) {
            let dt = game_seconds(tick.wrapping_sub(self.last_tick).max(1));
            self.walk(tick, water, old, now, dt);
            self.last_tick = tick;
        } else if last.map(|m| m.at) != self.motion.last.map(|m| m.at) {
            self.last_tick = tick;
        }
        let shot = weapon.filter(|now| self.magazine.is_some_and(|old| now.discharged(old)));
        self.magazine = weapon;
        let mut crossed = None;
        if let Some(shot) = shot
            && let Some(hit) = water.crossing(shot)
        {
            crossed = Some((shot, hit));
            self.emit(tick, hit, 0.56, 0.52, [0.; 2]);
        }
        for e in events.iter().rev().take(ripple::MAX_CONTACTS) {
            let [x, y, z] = e.position;
            if !matches!(e.kind, PartKind::Decal | PartKind::Light)
                || !z.is_finite()
                || !e.scale.is_finite()
            {
                continue;
            }
            let Some(hit) = water.surface(x, y) else {
                continue;
            };
            // Generated water is not a collider. A bullet usually makes
            // its decal on the submerged bed. Project that mark vertically
            // to the water. A submerged light alone is not a bed strike.
            let bed_mark = e.kind == PartKind::Decal && (z - hit.bed).abs() <= 0.10;
            if !bed_mark && (z - hit.at[2]).abs() > 0.14 {
                continue;
            }
            // Don't also project the same round's submerged mark to a
            // second point further downrange. Other simultaneous shots stay.
            if let Some((shot, entry)) = crossed {
                let t = (z - shot.eye[2]) / shot.aim[2];
                let dx = x - (shot.eye[0] + t * shot.aim[0]);
                let dy = y - (shot.eye[1] + t * shot.aim[1]);
                if entry.sheet == hit.sheet && dx.hypot(dy) < 0.16 + 0.02 * t {
                    continue;
                }
            }
            if self
                .bursts
                .iter()
                .rev()
                .take_while(|b| b.tick == tick)
                .any(|b| (b.hit.at[0] - x).abs() < 0.04 && (b.hit.at[1] - y).abs() < 0.04)
            {
                continue;
            }
            let size = e.scale.clamp(0.6, 1.6);
            self.emit(tick, hit, 0.42 * size, 0.38 * size, [0.; 2]);
        }
        let mut drops = Vec::new();
        for b in &self.bursts {
            b.spray(tick, &mut drops);
        }
        drops
    }

    fn walk(&mut self, tick: u32, water: &Water, old: Mover, now: Mover, dt: f32) {
        let [x, y, z] = now.at;
        let (dx, dy) = (x - old.at[0], y - old.at[1]);
        let travel = dx.hypot(dy);
        let speed = (travel / dt / 6.).clamp(0., 1.);
        if now.vehicle && travel > 0.01 {
            // Launch two fans perpendicular to the actual wheel track.
            // At a river's edge only the wet side displaces water.
            for side in [-1., 1.] {
                let outward = [-dy * side / travel, dx * side / travel];
                let Some(hit) = water.surface(x + 0.32 * outward[0], y + 0.32 * outward[1]) else {
                    continue;
                };
                if (-0.34..=0.56).contains(&(hit.at[2] - z)) {
                    self.emit(tick, hit, 0.48 + 0.35 * speed, 0.24 + 0.34 * speed, outward);
                }
            }
        } else if let Some(hit) = water.surface(x, y) {
            // A fall can skip the entire wading band between two samples.
            // Launch one larger burst on entry, never while fully submerged.
            if old.at[2] > hit.at[2] && z <= hit.at[2] {
                let fall = ((old.at[2] - z) / dt / 3.).clamp(0., 1.);
                self.emit(tick, hit, 0.48 + 0.18 * fall, 0.27 + 0.18 * fall, [0.; 2]);
            } else if (-0.045..=0.65).contains(&(hit.at[2] - z)) {
                self.emit(tick, hit, 0.43, 0.23, [0.; 2]);
            }
        }
    }

    // One submission per stamp, including stereo and repeated renders.
    // Preserve a newer seal if the renderer is still drawing an older tick.
    fn drain(&mut self, mask: Mask, tick: u32, mut spawn: impl FnMut(Stamp)) {
        while self.rings.front().is_some_and(|(at, _, _)| *at <= tick) {
            let (at, sheet, stamp) = self.rings.pop_front().unwrap();
            if tick - at < 6 && sheet & mask != 0 {
                spawn(stamp);
            }
        }
    }
}

struct Burst {
    tick: u32,
    hit: Hit,
    outward: [f32; 2],
    strength: f32,
}

impl Burst {
    // Analytic ballistic arcs, sampled at the simulation tick. The native
    // particle mirror receives the current position and stretches each
    // translucent droplet along its instantaneous velocity.
    fn spray(&self, tick: u32, drops: &mut Vec<Spawn>) {
        let t = game_seconds(tick.wrapping_sub(self.tick));
        let [x, y, z] = self.hit.at;
        let [nx, ny] = self.outward;
        let fan = nx != 0. || ny != 0.;
        let phase = self.tick as f32 * 0.73 + x + y;
        // A fast wake carries a longer, fuller edge than a footstep.
        // Keep a tight central plume inside a shot's spreading crown.
        let plume = !fan && self.strength >= 0.36;
        let count = if plume {
            20
        } else if fan {
            12
        } else {
            8
        };
        for i in 0..count {
            let f = i as f32;
            let jitter = (phase + f * 2.4).sin();
            let angle = if fan {
                ny.atan2(nx) + 0.62 * jitter
            } else {
                phase + f * 2.4
            };
            let (sin, cos) = angle.sin_cos();
            let core = plume && i % 3 == 0;
            let speed = (if core { 0.45 } else { 1.8 } + 0.35 * jitter) * self.strength;
            let up = (0.25 + self.strength * if core { 3.35 } else { 2.55 })
                * (0.8 + 0.2 * (phase + f * 1.6).cos());
            let life = (2. * up / GRAVITY).min(0.78);
            if t >= life {
                continue;
            }
            let fade = 1. - t / life;
            let travel = 0.035 + t * speed;
            let velocity = [speed * cos, speed * sin, up - GRAVITY * t];
            drops.push(Spawn {
                id: drops.len() as u32,
                position: [
                    x + cos * travel,
                    y + sin * travel,
                    z + 0.018 + t * (up - 0.5 * GRAVITY * t),
                ],
                velocity,
                axis: velocity,
                age: t,
                lifetime: life,
                tint: u32::from_le_bytes([202, 234, 240, 255]),
                random: [
                    (0.033 + 0.17 * self.strength) * fade.sqrt(),
                    0.90 * fade,
                    0.,
                    0.,
                ],
                ..Spawn::default()
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_collision::patches::{Grid, SAMPLES};

    // Slot one's north inlet: the tile at [320..352, 0..32] rises
    // through the water plane at y=24. The whole tile is inside the x rim.
    fn inlet() -> Water {
        let heights = (0..SAMPLES * SAMPLES)
            .map(|i| match i / SAMPLES {
                0..=47 => 0,
                48 => 128,
                _ => 256,
            })
            .collect();
        let tile = Grid::new([10, 0], -128, heights, [0; 64]).unwrap();
        Water {
            mask: 1 << 1,
            bed: Arc::new(Set::new().with(&[Arc::new(tile)])),
            obstacles: None,
        }
    }

    fn actor(x: f32, y: f32, vehicle: bool) -> Option<Mover> {
        Some(Mover {
            handle: if vehicle { 2 } else { 1 },
            at: [x, y, if vehicle { 0.15 } else { -0.20 }],
            vehicle,
        })
    }

    #[test]
    fn coast_wakes_and_shots_reach_the_outer_bay_only_while_its_sheet_is_live() {
        use super::super::super::inlets::{COAST, without_slot};
        // Slot four, north bank. The bay is beyond the old pier rectangle.
        let tile = Grid::new([33, 2], -128, vec![0; SAMPLES * SAMPLES], [0; 64]).unwrap();
        let mut water = Water {
            mask: 1 << (COAST + 7),
            bed: Arc::new(Set::new().with(&[Arc::new(tile)])),
            obstacles: None,
        };
        let x = 224. + 256. * 3. + 92.;
        let shot = Magazine {
            owner: 1,
            handle: 2,
            rounds: 33,
            eye: [x, 71., 1.5],
            aim: [0., 0.8, -0.6],
        };
        let hit = water.crossing(shot).unwrap();
        assert_eq!(hit.at, [x, 73., agent_proto::hot::SEA_LEVEL]);
        assert_eq!(hit.sheet, water.mask);
        assert!(water.surface(x, 90.1).is_none());
        let mut trails = Trails::default();
        trails.advance(1, &water, actor(x, 73., true), None, &[]);
        let spray = trails.advance(3, &water, actor(x + 0.5, 73., true), None, &[]);
        assert_eq!(spray.len(), 24);
        assert_eq!(trails.rings.len(), 2);
        water.mask = without_slot(water.mask, 4) | (1 << 7);
        assert!(water.crossing(shot).is_none());
        assert!(trails.advance(4, &water, None, None, &[]).is_empty());
        assert!(trails.rings.is_empty());
    }

    #[test]
    fn wading_uses_the_wet_triangle_and_only_stamps_once_per_step() {
        let mut water = inlet();
        assert_eq!(water.surface(330., 20.).unwrap().bed, -0.25);
        assert!(water.surface(330., 24.).is_none());
        assert!(water.surface(330., 13.).is_none());
        assert!(water.surface(310., 20.).is_none());
        let mut trails = Trails::default();
        assert!(
            trails
                .advance(10, &water, actor(330., 20., false), None, &[])
                .is_empty()
        );
        assert!(
            trails
                .advance(11, &water, actor(330.1, 20., false), None, &[])
                .is_empty()
        );
        let drops = trails.advance(12, &water, actor(330.2, 20., false), None, &[]);
        assert_eq!(drops.len(), 8);
        let mut rings = vec![];
        trails.drain(water.mask, 11, |s| rings.push(s));
        assert!(
            rings.is_empty(),
            "a previous rendered frame cannot consume the next stamp"
        );
        for _ in 0..2 {
            trails.advance(12, &water, actor(330.2, 20., false), None, &[]);
            trails.drain(water.mask, 12, |s| rings.push(s));
        }
        assert_eq!(rings.len(), 1);
        assert_eq!(rings[0].position, [330.2, 20.]);
        water.mask = 1;
        assert!(
            trails
                .advance(13, &water, actor(330.6, 20., false), None, &[])
                .is_empty()
        );
        assert!(trails.rings.is_empty());
    }

    #[test]
    fn vehicle_spray_follows_two_tracks_and_stops_at_the_bank() {
        let water = inlet();
        let mut trails = Trails::default();
        trails.advance(20, &water, actor(330., 20., true), None, &[]);
        let born = trails.advance(22, &water, actor(330.5, 20., true), None, &[]);
        assert_eq!(born.len(), 24);
        assert_eq!(trails.rings.len(), 2);
        for b in &born {
            assert!((b.position[1] - 20.) * b.velocity[1] > 0.);
            assert_eq!(b.velocity, b.axis);
        }
        let later = trails.advance(25, &water, actor(330.5, 20., true), None, &[]);
        let t = game_seconds(3);
        assert_eq!(later.len(), born.len());
        for (a, b) in born.iter().zip(&later) {
            let z = a.position[2] + a.velocity[2] * t - 0.5 * GRAVITY * t * t;
            assert!((b.position[2] - z).abs() < 1e-5);
            assert!(b.random[1] < a.random[1]);
        }
        assert!(
            trails
                .advance(50, &water, actor(330., 24., true), None, &[])
                .is_empty()
        );
        let shore = trails.advance(52, &water, actor(330.5, 24., true), None, &[]);
        assert_eq!(shore.len(), 12);
        assert!(shore.iter().all(|d| d.position[1] < 24.));
    }

    #[test]
    fn a_submerged_bed_decal_and_surface_light_share_one_splash() {
        let water = inlet();
        let mut trails = Trails::default();
        let hit = |kind, x, y, z| PartEvent {
            seq: 1,
            tick: 9,
            kind,
            tag: 0,
            effect: 0,
            position: [x, y, z],
            direction: [0., 0., 1.],
            scale: 1.,
            guest_made: true,
        };
        let events = [
            hit(PartKind::Light, 330., 20., 0.02),
            hit(PartKind::Decal, 330., 20., -0.25),
            hit(PartKind::Light, 331., 20., -0.25),
            hit(PartKind::Light, 332., 20., 1.),
            hit(PartKind::Decal, 333., 25., 0.),
            hit(PartKind::Flare, 334., 20., 0.),
            hit(PartKind::Decal, f32::NAN, 20., 0.),
        ];
        let drops = trails.advance(9, &water, None, None, &events);
        assert_eq!(trails.rings.len(), 1);
        assert_eq!(trails.rings[0].2.position, [330., 20.]);
        assert_eq!(drops.len(), 20);
        assert!(drops.iter().all(|d| d.position[2] > 0.));
        trails.drain(1, 9, |_| panic!("sheet inactive for the rendered view"));
        assert!(trails.rings.is_empty());
    }

    #[test]
    fn a_discharge_crosses_the_surface_even_without_an_effect_event() {
        let water = inlet();
        let shot = Magazine {
            owner: 1,
            handle: 2,
            rounds: 33,
            eye: [330., 18., 1.5],
            aim: [0., 0.8, -0.6],
        };
        let before = Magazine { rounds: 36, ..shot };
        assert!(shot.discharged(before));
        assert!(!before.discharged(shot));
        assert!(!shot.discharged(Magazine {
            handle: 3,
            ..before
        }));
        assert!(!shot.discharged(Magazine { owner: 3, ..before }));
        let hit = water.crossing(shot).unwrap();
        assert_eq!(hit.at, [330., 20., 0.]);
        let mut trails = Trails::default();
        assert!(
            trails
                .advance(7, &water, None, Some(before), &[])
                .is_empty()
        );
        let drops = trails.advance(8, &water, None, Some(shot), &[]);
        assert_eq!(drops.len(), 20);
        assert_eq!(trails.rings.len(), 1);
        let later = trails.advance(15, &water, None, Some(shot), &[]);
        assert!(later.iter().any(|d| d.position[2] > 0.25));
        assert_eq!(
            trails.rings.len(),
            1,
            "same ammo cannot generate another shot"
        );
    }

    #[test]
    fn a_covered_or_dry_or_upward_shot_cannot_splash() {
        let water = inlet();
        let shot = Magazine {
            owner: 1,
            handle: 2,
            rounds: 33,
            eye: [330., 18., 1.5],
            aim: [0., 0.8, -0.6],
        };
        let slab = hulls::Hull {
            planes: vec![
                [1., 0., 0., 331.],
                [-1., 0., 0., -329.],
                [0., 1., 0., 21.],
                [0., -1., 0., -17.],
                [0., 0., 1., 0.9],
                [0., 0., -1., -0.8],
            ],
        };
        let covered = Water {
            obstacles: Some(Arc::new(vec![slab])),
            ..inlet()
        };
        assert!(covered.crossing(shot).is_none());
        assert!(
            water
                .crossing(Magazine {
                    aim: [0., 0., 1.],
                    ..shot
                },)
                .is_none()
        );
        assert!(
            water
                .crossing(Magazine {
                    eye: [330., 23., 1.5],
                    ..shot
                },)
                .is_none()
        );
        assert!(
            water
                .crossing(Magazine {
                    aim: [0., 0., f32::NAN],
                    ..shot
                },)
                .is_none()
        );
    }

    #[test]
    fn entering_fast_makes_one_splash_then_submerged_motion_goes_quiet() {
        let water = inlet();
        let mut trails = Trails::default();
        let player = |z| {
            Some(Mover {
                handle: 1,
                vehicle: false,
                at: [330., 20., z],
            })
        };
        trails.advance(1, &water, player(0.15), None, &[]);
        let entry = trails.advance(4, &water, player(-0.74), None, &[]);
        assert!(entry.len() > 8);
        assert_eq!(trails.rings.len(), 1);
        let next = trails.advance(32, &water, player(-1.3), None, &[]);
        assert!(next.is_empty());
        assert_eq!(trails.rings.len(), 1);
    }
}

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
use guest_layout::GuestMemory;
use native_render::{
    particle_system::Spawn,
    water::{
        ripple::{self, Stamp},
        sim::game_seconds,
    },
};
use sim_collision::patches::{self, Set};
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
    water: Water,
}

// The host publishes the ground on the game thread before the frame gets
// its final list of part events. Consume it once, never on a display redraw.
static NEXT: Mutex<Option<Pending>> = Mutex::new(None);

impl Effects {
    pub(crate) fn prepare(&self, mask: Mask, mem: &dyn GuestMemory) {
        let water = (mask != 0)
            .then(patches::current)
            .flatten()
            .map(|bed| Water { mask, bed });
        if water.is_none() {
            *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Trails::default();
        }
        let next = water.map(|water| Pending {
            epoch: render_bridge::native_map_work::generation(),
            effects: Arc::clone(&self.0),
            actor: local_root(mem),
            water,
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
    trails.advance(scene.id.tick, &frame.water, frame.actor, &scene.part_events)
}

struct Water {
    mask: Mask,
    bed: Arc<Set>,
}

#[derive(Clone, Copy)]
struct Hit {
    sheet: Mask,
    at: [f32; 3],
    bed: f32,
}

impl Water {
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
                    self.emit(tick, hit, 0.44 + 0.25 * speed, 0.18 + 0.28 * speed, outward);
                }
            }
        } else if let Some(hit) = water.surface(x, y) {
            if (-0.045..=0.53).contains(&(hit.at[2] - z)) {
                self.emit(tick, hit, 0.34, 0.17, [0.; 2]);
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
        for i in 0..8 {
            let f = i as f32;
            let jitter = (phase + f * 2.4).sin();
            let angle = if fan {
                ny.atan2(nx) + 0.62 * jitter
            } else {
                phase + f * 2.4
            };
            let (sin, cos) = angle.sin_cos();
            let speed = (1.8 + 0.6 * jitter) * self.strength;
            let up = (0.25 + self.strength * 2.55) * (0.8 + 0.2 * (phase + f * 1.6).cos());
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
                    (0.023 + 0.14 * self.strength) * fade.sqrt(),
                    0.74 * fade,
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
    fn wading_uses_the_wet_triangle_and_only_stamps_once_per_step() {
        let mut water = inlet();
        assert_eq!(water.surface(330., 20.).unwrap().bed, -0.25);
        assert!(water.surface(330., 24.).is_none());
        assert!(water.surface(330., 13.).is_none());
        assert!(water.surface(310., 20.).is_none());
        let mut trails = Trails::default();
        assert!(
            trails
                .advance(10, &water, actor(330., 20., false), &[])
                .is_empty()
        );
        assert!(
            trails
                .advance(11, &water, actor(330.1, 20., false), &[])
                .is_empty()
        );
        let drops = trails.advance(12, &water, actor(330.2, 20., false), &[]);
        assert_eq!(drops.len(), 8);
        let mut rings = vec![];
        trails.drain(water.mask, 11, |s| rings.push(s));
        assert!(
            rings.is_empty(),
            "a previous rendered frame cannot consume the next stamp"
        );
        for _ in 0..2 {
            trails.advance(12, &water, actor(330.2, 20., false), &[]);
            trails.drain(water.mask, 12, |s| rings.push(s));
        }
        assert_eq!(rings.len(), 1);
        assert_eq!(rings[0].position, [330.2, 20.]);
        water.mask = 1;
        assert!(
            trails
                .advance(13, &water, actor(330.6, 20., false), &[])
                .is_empty()
        );
        assert!(trails.rings.is_empty());
    }

    #[test]
    fn vehicle_spray_follows_two_tracks_and_stops_at_the_bank() {
        let water = inlet();
        let mut trails = Trails::default();
        trails.advance(20, &water, actor(330., 20., true), &[]);
        let born = trails.advance(22, &water, actor(330.5, 20., true), &[]);
        assert_eq!(born.len(), 16);
        assert_eq!(trails.rings.len(), 2);
        for b in &born {
            assert!((b.position[1] - 20.) * b.velocity[1] > 0.);
            assert_eq!(b.velocity, b.axis);
        }
        let later = trails.advance(25, &water, actor(330.5, 20., true), &[]);
        let t = game_seconds(3);
        assert_eq!(later.len(), born.len());
        for (a, b) in born.iter().zip(&later) {
            let z = a.position[2] + a.velocity[2] * t - 0.5 * GRAVITY * t * t;
            assert!((b.position[2] - z).abs() < 1e-5);
            assert!(b.random[1] < a.random[1]);
        }
        assert!(
            trails
                .advance(50, &water, actor(330., 24., true), &[])
                .is_empty()
        );
        let shore = trails.advance(52, &water, actor(330.5, 24., true), &[]);
        assert_eq!(shore.len(), 8);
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
        let drops = trails.advance(9, &water, None, &events);
        assert_eq!(trails.rings.len(), 1);
        assert_eq!(trails.rings[0].2.position, [330., 20.]);
        assert_eq!(drops.len(), 8);
        assert!(drops.iter().all(|d| d.position[2] > 0.));
        trails.drain(1, 9, |_| panic!("sheet inactive for the rendered view"));
        assert!(trails.rings.is_empty());
    }
}

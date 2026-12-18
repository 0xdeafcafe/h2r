//! Incursion water. Read the local root when terrain is published. At seal
//! the same game frame supplies the effects and clock. Each drawn BSP owns
//! its trails, so a queued world swap cannot put spray on the next map.
use super::super::inlets::{BEACH, COAST, Mask, bounds};
use super::{Motion, Mover, local_root};
use agent_proto::hot::{COAST_BOUNDS, ISLAND_HALF, ISLAND_U, ISLAND_V, SEA_LEVEL, SHOAL_Z};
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

pub(crate) struct Effects {
    trails: Arc<Mutex<Trails>>,
    wake_layers: bool,
}

// The GPU sums the alpha envelopes independently of stamp strength.
// Repeated full-strength impact discs would paint two solid white bands.
// Keep the first slice for impacts. The two wake slices retain a smooth
// red height impulse, with a much sparser broken rim of foam in alpha.
pub(crate) fn add_wakes(texture: &mut super::Texture) {
    let side = texture.width;
    let bytes = &mut texture.levels[0];
    for phase in [0., 2.4] {
        for y in 0..side {
            for x in 0..side {
                let i = (4 * (y * side + x)) as usize;
                let axis = |k| (2. * k as f32 + 1.) / side as f32 - 1.;
                let (u, v) = (axis(x), axis(y));
                let rim = (1. - ((u.hypot(v) - 0.48) / 0.36).abs()).max(0.);
                let fleck = (0.50
                    + 0.34 * (19. * u - 11. * v + phase).sin()
                    + 0.32 * (8. * u + 25. * v + phase).cos())
                .clamp(0., 1.);
                let alpha = (38. * rim * fleck) as u8;
                bytes.extend([bytes[i], 0, 0, alpha]);
            }
        }
    }
    texture.height = 3 * side;
}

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
    pub(crate) fn new(wake_layers: bool) -> Self {
        Self {
            trails: Arc::default(),
            wake_layers,
        }
    }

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
            *self.trails.lock().unwrap_or_else(|e| e.into_inner()) = Trails::default();
        }
        let next = water.map(|water| {
            let actor = local_root(mem);
            Pending {
                epoch: render_bridge::native_map_work::generation(),
                effects: Arc::clone(&self.trails),
                actor,
                weapon: actor.and_then(|m| Magazine::read(mem, m)),
                water,
            }
        });
        *NEXT.lock().unwrap_or_else(|e| e.into_inner()) = next;
    }

    pub(crate) fn draw(&self, mask: Mask, tick: u32, ripples: &ripple::Ripples) {
        let mut trails = self.trails.lock().unwrap_or_else(|e| e.into_inner());
        trails.drain(mask, tick, |mut s| {
            if !self.wake_layers {
                s.pattern = 0;
            }
            ripples.spawn(s);
        });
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

    // At the island the 128-unit crossing slopes under the narrower
    // landing. The water still covers the shoulders alongside the beach.
    // Past the near edge any island patch answers: a larger island grows
    // wider and farther out, and its patches are the only record of that.
    fn offshore_bed(&self, x: f32, y: f32, centre: f32) -> Option<f32> {
        let u = (x - centre).abs();
        let v = y.abs();
        let landing = ISLAND_V - ISLAND_HALF;
        if v >= landing
            && let Some(point) = patches::height(&self.bed, x, y)
        {
            return (!point.hole).then_some(point.z);
        }
        // The bevel falls one unit per six out from the sandbank. A
        // one-unit ray below the tide can't reach beyond this margin.
        let margin = 6. * (1. + SHOAL_Z - SEA_LEVEL);
        if u > 2. * ISLAND_HALF + margin
            || !(COAST_BOUNDS[3]..=ISLAND_V + ISLAND_HALF + margin).contains(&v)
        {
            return None;
        }
        // The winning face can be a bevel. Check the horizontal top on
        // that same live hull, so an unrelated rock can't stand in for it.
        let hulls = self.obstacles.as_ref()?;
        let (index, hit) = hulls::segment_indexed(hulls, [x, y, SEA_LEVEL], [0., 0., -1.], 1.)?;
        let top = SEA_LEVEL - hit.fraction;
        let shelf = hulls[index]
            .planes
            .iter()
            .any(|&[a, b, c, d]| a == 0. && b == 0. && c == 1. && (d - SHOAL_Z).abs() <= 1. / 512.);
        (shelf && hit.plane[2] >= 0.98 && top <= SHOAL_Z + 1. / 512.).then_some(top)
    }

    // The shared ocean inherits the near sheet's identity so the last
    // frame of a retired crossing cannot stamp the next destination.
    fn surface(&self, x: f32, y: f32) -> Option<Hit> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let mut sheets = self.mask;
        while sheets != 0 {
            let i = sheets.trailing_zeros() as u8;
            sheets &= sheets - 1;
            let b = bounds(i);
            // Only a destination coast can extend a wake to an island.
            // The opening beach ends at its own southern edge.
            let bed = if i >= COAST
                && i != BEACH
                && y.abs() > COAST_BOUNDS[3]
                && y.signum() == b.min[1].signum()
            {
                self.offshore_bed(x, y, b.min[0] - COAST_BOUNDS[0] + ISLAND_U)
            } else if x >= b.min[0] && x <= b.max[0] && y >= b.min[1] && y <= b.max[1] {
                patches::height(&self.bed, x, y)
                    .filter(|p| !p.hole)
                    .map(|p| p.z)
            } else {
                None
            };
            if let Some(bed) = bed.filter(|&z| z < b.min[2]) {
                return Some(Hit {
                    sheet: 1 << i,
                    at: [x, y, b.min[2]],
                    bed,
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
        let wheel = outward != [0., 0.];
        if self.rings.len() == ripple::MAX_CONTACTS {
            self.rings.pop_front();
        }
        // Alternate the flecks even when simulation steps arrive in pairs.
        let side = u32::from(outward[0] < 0. || (outward[0] == 0. && outward[1] < 0.));
        self.rings.push_back((
            tick,
            hit.sheet,
            Stamp {
                position: [x, y],
                radius,
                strength: if wheel { strength * 0.36 } else { strength },
                rings: if wheel { 1.25 } else { ripple::RING_CYCLES },
                pattern: if wheel {
                    1 + ((tick ^ (tick >> 1) ^ side) & 1)
                } else {
                    0
                },
                life: if wheel { 0.58 } else { 0.96 },
                spread: if wheel { 2.1 } else { 2.4 },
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
        if now.vehicle {
            if travel <= 0.01 {
                return;
            }
            // Launch two fans perpendicular to the actual wheel track.
            // At a river's edge only the wet side displaces water.
            for side in [-1., 1.] {
                let outward = [-dy * side / travel, dx * side / travel];
                let Some(hit) = water.surface(x + 0.32 * outward[0], y + 0.32 * outward[1]) else {
                    continue;
                };
                if (-0.34..=0.56).contains(&(hit.at[2] - z)) {
                    self.emit(tick, hit, 0.28 + 0.17 * speed, 0.24 + 0.34 * speed, outward);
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
            // Stagger the release along the wet tread. Give spray a mix
            // of small glints and fine mist rather than one opaque streak.
            let grain = 0.5 + 0.5 * (phase * 2.17 + f * 4.12).sin();
            let (radius, alpha, start) = if fan {
                (
                    0.018 + 0.082 * self.strength * grain,
                    0.24 + 0.34 * grain,
                    0.025 + 0.12 * grain,
                )
            } else {
                (0.033 + 0.17 * self.strength, 0.90, 0.035)
            };
            let travel = start + t * speed;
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
                random: [radius * fade.sqrt(), alpha * fade, 0., 0.],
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
    fn opening_beach_wading_fire_and_wheel_tracks_retire_with_the_sheet() {
        // A wet tile straddling the north edge of the opening sheet.
        let tile = Grid::new([-1, -1], -128, vec![0; SAMPLES * SAMPLES], [0; 64]).unwrap();
        let mut water = Water {
            mask: (1 << BEACH) | (1 << COAST),
            bed: Arc::new(Set::new().with(&[Arc::new(tile)])),
            obstacles: None,
        };
        assert!(water.surface(-12., -19.9).is_none());
        let shot = Magazine {
            owner: 1,
            handle: 2,
            rounds: 33,
            eye: [-12., -18., 3.],
            aim: [0., -0.8, -0.6],
        };
        let hit = water.crossing(shot).unwrap();
        assert_eq!(hit.at, [-12., -22., SEA_LEVEL]);
        assert_eq!(hit.sheet, 1 << BEACH);
        let mut gun = Trails::default();
        gun.advance(1, &water, None, Some(Magazine { rounds: 34, ..shot }), &[]);
        assert_eq!(gun.advance(2, &water, None, Some(shot), &[]).len(), 20);
        assert_eq!(gun.rings.len(), 1);
        let mut feet = Trails::default();
        feet.advance(1, &water, actor(-12., -22., false), None, &[]);
        assert_eq!(feet.advance(2, &water, actor(-11.8, -22., false), None, &[]).len(), 8);
        assert_eq!(feet.rings.len(), 1);
        let mut wheels = Trails::default();
        wheels.advance(1, &water, actor(-12., -22., true), None, &[]);
        assert_eq!(wheels.advance(2, &water, actor(-11.5, -22., true), None, &[]).len(), 24);
        assert_eq!(wheels.rings.len(), 2);

        water.mask = 1 << COAST;
        assert!(water.crossing(shot).is_none());
        for mut trails in [gun, feet, wheels] {
            assert!(trails.rings.iter().all(|(_, sheet, _)| *sheet == 1 << BEACH));
            trails.drain(water.mask, 2, |_| panic!("retired beach left a ripple"));
            assert!(trails.advance(3, &water, None, None, &[]).is_empty());
        }
    }

    #[test]
    fn opening_beach_does_not_inherit_the_destination_island_extension() {
        // Even a wet tile at a matching offshore offset cannot extend
        // this sheet beyond the launch shore.
        let x = bounds(BEACH).min[0] - COAST_BOUNDS[0] + ISLAND_U;
        let y = -ISLAND_V + 1.;
        let at = [x, y].map(|v| (v / patches::SIZE).floor() as i32);
        let tile = Grid::new(at, -128, vec![0; SAMPLES * SAMPLES], [0; 64]).unwrap();
        let water = Water {
            mask: 1 << BEACH,
            bed: Arc::new(Set::new().with(&[Arc::new(tile)])),
            obstacles: None,
        };
        assert!(water.offshore_bed(x, y, x).is_some());
        assert!(water.surface(x, y).is_none());
    }

    #[test]
    fn coast_wakes_and_shots_reach_the_outer_bay_only_while_its_sheet_is_live() {
        use super::super::super::inlets::without_slot;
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
        assert!(water.surface(x, 96.1).is_none());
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
    fn both_sides_of_the_landing_keep_spray_on_the_sloping_shelf_only() {
        use agent_proto::hot::{ISLAND_BED_RUN, island_bed};
        let centre = 224. + ISLAND_U;
        let start = ISLAND_V - ISLAND_HALF;
        for sign in [-1_f32, 1.] {
            let norm = ISLAND_BED_RUN.hypot(1.);
            let slope = [
                0.,
                sign / norm,
                ISLAND_BED_RUN / norm,
                (start + ISLAND_BED_RUN * SHOAL_Z) / norm,
            ];
            let bevel = |side: f32| {
                let n = 6_f32.hypot(1.);
                [
                    side / n,
                    0.,
                    6. / n,
                    (side * centre + 64. + 6. * SHOAL_Z) / n,
                ]
            };
            let mut slab = hulls::Hull {
                planes: vec![slope, bevel(-1.), bevel(1.), [0., 0., -1., 8.]],
            };
            let mut water = Water {
                mask: 1 << (COAST + u8::from(sign > 0.)),
                bed: Arc::new(Set::new()),
                obstacles: Some(Arc::new(vec![slab.clone()])),
            };
            let v = start + 9.;
            assert!(water.surface(centre + 40., v * sign).is_none());
            slab.planes.push([0., 0., 1., SHOAL_Z]);
            water.obstacles = Some(Arc::new(vec![slab]));
            for side in [-1., 1.] {
                let x = centre + side * 40.;
                let y = sign * v;
                let hit = water.surface(x, y).unwrap();
                assert!((hit.bed - island_bed(v)).abs() < 0.0001);
                let edge = water.surface(centre + side * 65.5, y).unwrap();
                assert!((edge.bed - (SHOAL_Z - 0.25)).abs() < 0.0001);
                assert!(water.surface(centre + side * 70., y).is_none());
                let mut trails = Trails::default();
                trails.advance(1, &water, actor(x, y, true), None, &[]);
                let spray = trails.advance(3, &water, actor(x + 0.5, y, true), None, &[]);
                assert_eq!(spray.len(), 24);
            }
        }
    }

    #[test]
    fn both_shoals_throw_spray_until_the_narrow_landing_or_a_missing_hull() {
        let centre = 224. + ISLAND_U;
        let end = ISLAND_V - ISLAND_HALF;
        let middle = (end + COAST_BOUNDS[3]) * 0.5;
        let landing_tile = (end / 32.) as i32;
        for sign in [-1., 1.] {
            let north = sign > 0.;
            let mut heights = vec![0; SAMPLES * SAMPLES];
            for (i, h) in heights.iter_mut().enumerate() {
                if i % SAMPLES < 6 {
                    *h = 512;
                }
            }
            let row = if north {
                landing_tile
            } else {
                -landing_tile - 1
            };
            let patch = Grid::new([10, row], -64, heights, [0; 64]).unwrap();
            let slab = hulls::Hull {
                planes: vec![
                    [-1., 0., 0., -(centre - 64.)],
                    [1., 0., 0., centre + 64.],
                    [0., -sign, 0., -COAST_BOUNDS[3]],
                    [0., sign, 0., end],
                    [0., 0., 1., SHOAL_Z],
                    [0., 0., -1., 1.],
                ],
            };
            let mut water = Water {
                mask: 1 << (COAST + u8::from(north)),
                bed: Arc::new(Set::new().with(&[Arc::new(patch)])),
                obstacles: Some(Arc::new(vec![slab])),
            };
            let at = |u, v| water.surface(centre + u, v * sign);
            assert_eq!(at(0., middle).unwrap().bed, SHOAL_Z);
            assert_eq!(at(-64., end).unwrap().bed, SHOAL_Z);
            assert!(at(-64.1, middle).is_none());
            assert!(at(-40., end + 0.1).is_none());
            assert!(at(-31., end + 1.).is_none(), "dry island");
            assert!(at(-15., end + 1.).is_some(), "wet landing");
            assert!(at(0., -middle).is_none(), "opposite bank");
            let mut trails = Trails::default();
            let next = (middle + 1.) * sign;
            trails.advance(1, &water, actor(centre, middle * sign, true), None, &[]);
            let drops = trails.advance(3, &water, actor(centre, next, true), None, &[]);
            assert_eq!(drops.len(), 24);
            assert_eq!(trails.rings.len(), 2);
            water.obstacles = None;
            assert!(water.surface(centre, next).is_none());
        }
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
    fn overlapping_wheel_stamps_keep_the_water_visible_between_crests() {
        let mut texture = super::super::pattern(3);
        let impact = texture.levels[0].clone();
        add_wakes(&mut texture);
        assert_eq!(texture.height, texture.width * ripple::PATTERN_SLICES);
        assert!(texture.levels[0].starts_with(&impact));
        let side = texture.width as usize;
        let water = inlet();
        let mut trails = Trails::default();
        let mut waves = ripple::Particles::default();
        // A stamp on each wet wheel at every tick, in a straight line.
        for tick in 0..18 {
            let x = 330. + 0.32 * tick as f32;
            waves.advance(game_seconds(1));
            let spray = trails.advance(tick, &water, actor(x, 20., true), None, &[]);
            assert!(
                spray
                    .iter()
                    .all(|p| p.random[0] < 0.07 && p.random[1] < 0.6)
            );
            trails.drain(water.mask, tick, |s| waves.spawn(s));
        }
        let stamps = waves.gpu();
        assert!(stamps.len() >= 20);
        assert!(stamps.iter().all(|s| matches!(s.c[0] as u32, 1 | 2)));
        // Use the native stamp pass's alpha accumulation before clamping.
        let mut peak = 0f32;
        for i in 0..128 {
            for j in -28..=28 {
                let at = [332. + i as f32 / 32., 20. + j as f32 / 32.];
                let mut foam = 0.;
                for s in &stamps {
                    let uv = [0, 1].map(|k| 0.5 + (at[k] - s.a[k]) / (2. * s.a[2]));
                    if !uv.iter().all(|u| (0.0..1.0).contains(u)) {
                        continue;
                    }
                    let [x, y] = uv.map(|v| (v * side as f32) as usize);
                    let index = 4 * ((s.c[0] as usize * side + y) * side + x);
                    let rgba = &texture.levels[0][index..];
                    foam += ripple::stamp_texel(
                        [f32::from(rgba[0]) / 255., f32::from(rgba[3]) / 255.],
                        uv,
                        s,
                    )[1];
                }
                peak = peak.max(foam);
            }
        }
        assert!((0.05..0.5).contains(&peak), "foam peak {peak}");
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

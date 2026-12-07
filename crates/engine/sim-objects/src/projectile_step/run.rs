//! The step's body: the entry, the sub-step loop (flight, then impact) and
//! the end by state. See the parent module for the order and the rules.

use super::*;

/// `f8eb0 (object, velocity_argument)`; `ret 8`. `velocity_argument` is
/// the caller's pointer to the velocity copy, passed on to the hit as it
/// is.
pub async fn step<H: StepHost>(host: &mut H, object: u32, velocity_argument: u32) {
    let k = host.constants();
    let (mut b, def) = host.load(object);
    let tl = host.tick_length();
    let mut run =
        Run { host, def: &def, k, object, velocity_argument, tl, count: 0, heard: false, record: Collision::new(), drag: None };

    // The attachment, unless the body says it was handled.
    if b.projectile_field(P::FLAGS) & flags::NO_ATTACHMENT == 0 {
        let handle = run.host.attachment(&mut b).await;
        if handle != NONE {
            run.host.attachment_stop(&mut b, handle).await;
            run.host.attachment_free(&mut b, handle).await;
        }
        run.host.attachment_set(&mut b, NONE).await;
        b.set_projectile_field(P::ATTACHMENT, NONE);
    }
    let age = b.projectile_field(P::AGE);
    advance_timers(&mut b, &def, &k);
    // A game's fuse (the projectile seam): the age timer held, or run out.
    let tick = Tick { handle: object, speed: speed(b.field(ObjectCore::VELOCITY)), time: tl };
    match run.host.fuse(&b, &tick) {
        Fuse::Run => {}
        Fuse::Hold => b.set_projectile_field(P::AGE, age),
        Fuse::Now => {
            b.set_projectile_field(P::AGE, k.one);
            if b.projectile_field(P::STATE) < 1 {
                b.set_projectile_field(P::STATE, 1);
            }
        }
    }
    // A game's settling of a held projectile (the projectile seam).
    if b.projectile_field(P::FLAGS) & flags::ARMING_ON != 0 {
        // Carried with the object it stuck to, before it settles.
        if let Some(position) = run.host.follow(&b) {
            let (f, u) = (b.field(ObjectCore::FORWARD), b.field(ObjectCore::UP));
            run.host.set_transform(&mut b, Some(position), f, u, None).await;
        }
        if let Some(s) = run.host.settle(&b, tl) {
            let (f, u) = settled(b.field(ObjectCore::FORWARD), b.field(ObjectCore::UP), &s);
            run.host.set_transform(&mut b, None, f, u, None).await;
        }
    }

    while run.tl > 0.0 && run.gate(&b) {
        run.sub_step(&mut b).await;
    }
    if !run.end(&mut b).await {
        run.host.store(&b);
    }
}

struct Run<'a, H: StepHost> {
    host: &'a mut H,
    def: &'a StepDef,
    k: Constants,
    object: u32,
    velocity_argument: u32,
    /// `[S+20]`: the time left in the tick.
    tl: f32,
    /// `[S+44]`: the hits so far; at most ten a tick.
    count: u32,
    /// `[S+1f]`: a local player heard the flyby.
    heard: bool,
    /// `[S+cc]`: the collision record, kept across sub-steps.
    record: Collision,
    /// The game's drag of the sub-step in flight: its turn and spin apply
    /// to the orientation when the definition does not set it itself.
    drag: Option<Drag>,
}

impl<H: StepHost> Run<'_, H> {
    /// `f9024..f9090`: flying, or ending with the age timer short of one,
    /// and nothing holding the projectile (flags bit 3, the latch, flags
    /// bit 14, a parent).
    fn gate(&self, b: &ObjectRecord) -> bool {
        match b.projectile_field(P::STATE) {
            0 => {}
            1 => {
                if b.projectile_field(P::AGE_STEP) == 0.0 || !(self.k.one > b.projectile_field(P::AGE)) {
                    return false;
                }
            }
            _ => return false,
        }
        b.projectile_field(P::FLAGS) & flags::ARMING_ON == 0
            && b.body[LATCH_AT] & 1 == 0
            && b.projectile_field(P::FLAGS) & flags::MOVER_SKIP == 0
            && b.field(ObjectCore::PARENT).0 == NONE
    }

    /// One sub-step, `f909a..f9fc3`: flight, then impact.
    async fn sub_step(&mut self, b: &mut ObjectRecord) {
        let (k, tl) = (self.k, self.tl);
        let sub_start = tl;
        let v0 = b.field(ObjectCore::VELOCITY);
        // The working velocity, the half step and the speed.
        let mut v = v0;
        let mut hs = v0;
        let speed = speed(v0);
        let mut avg = speed;
        self.record.reset_marker();

        self.home(b, &mut v).await;

        // The acceleration along the forward vector, unless flags bit 8.
        if b.projectile_field(P::FLAGS) & 0x100 == 0 {
            let (from, to) = (self.def.f32(def::ACCEL_FROM), self.def.f32(def::ACCEL_TO));
            if from == 0.0 || to == 0.0 {
                v = b.field(ObjectCore::VELOCITY);
                hs = v;
            } else {
                let fwd = b.field(ObjectCore::FORWARD);
                let x = self.def.f32(def::ACCEL_GAIN)
                    * (b.projectile_field(P::ACCEL_TOTAL) - self.def.f32(def::ACCEL_SCALE) * b.projectile_field(P::ACCEL_SCALE));
                let t = clamp01(x, k.one);
                let a = (((to - from) * t) + from) * b.projectile_field(P::ACCEL_SCALE);
                let dd = a - b.projectile_field(P::ACCEL_LAST);
                b.set_projectile_field(P::ACCEL_LAST, a);
                b.set_projectile_field(P::ACCEL_TOTAL, a * tl + b.projectile_field(P::ACCEL_TOTAL));
                let nv = [fwd[0] * dd + v[0], fwd[1] * dd + v[1], fwd[2] * dd + v[2]];
                let bv = b.field(ObjectCore::VELOCITY);
                hs = [(bv[0] + nv[0]) * k.half, (bv[1] + nv[1]) * k.half, (bv[2] + nv[2]) * k.half];
                v = nv;
                let len = self.host.vector_length(v).await;
                avg = ((len + f64::from(speed)) * f64::from(k.half)) as f32;
                if self.def.f32(def::MAX_RANGE) == 0.0
                    && self.def.f32(def::MAX_RANGE_ZERO) == 0.0
                    && b.projectile_field(P::TRAVELLED) >= b.projectile_field(P::ARM_DISTANCE)
                {
                    self.host.raise_state(b, 2, b.projectile_field(P::TRAVELLED)).await;
                }
            }
        }

        // Gravity: the world's, times a game's factor for its definition
        // (the gravity seam; 1 for Halo 2's tags).
        let g = crate::gravity::scaled(self.host.gravity(), b.field(ObjectCore::DEFINITION).raw());
        let g_scale = if b.field(ObjectCore::BODY_FLAGS) & 8 != 0 {
            self.def.f32(def::GRAVITY_ALT)
        } else {
            self.def.f32(def::GRAVITY)
        };
        let gt = (g_scale * g) * tl;
        v[2] -= gt;
        let mut hz = hs[2] - gt * k.half;

        // A game's drag (the projectile seam), on the velocity and the half step.
        let flight = Flight {
            handle: self.object,
            velocity: v,
            forward: b.field(ObjectCore::FORWARD),
            time: tl,
            ticks: u32::from(b.projectile_field(P::STEPS)),
        };
        self.drag = self.host.drag(b, &flight);
        if let Some(d) = self.drag {
            hs[0] += d.velocity[0] - v[0];
            hs[1] += d.velocity[1] - v[1];
            hz += d.velocity[2] - v[2];
            v = d.velocity;
        }

        // The range check: past the definition's longest distance the
        // step ends in the state `1`, at the fraction that reaches it.
        let mut scale = k.one;
        let max = self.def.f32(def::MAX_RANGE);
        if max != 0.0 {
            let length = avg * tl;
            if b.projectile_field(P::TRAVELLED) + length > max {
                scale = if avg == 0.0 {
                    self.host.raise_state(b, 1, 0.0).await
                } else {
                    let fraction = (max - b.projectile_field(P::TRAVELLED)) / length;
                    self.host.raise_state(b, 1, fraction).await
                };
            }
        }

        // The new position.
        let dt = scale * tl;
        let pos = b.field(ObjectCore::POSITION);
        let mut np = [dt * hs[0] + pos[0], dt * hs[1] + pos[1], dt * hz + pos[2]];

        // The tenth hit ends the step; a stopped projectile does not move.
        if self.count & 0xffff == 10 {
            self.host.raise_state(b, 1, np[2]).await;
            self.tl = 0.0;
            return;
        }
        if b.projectile_field(P::STATE) == 2 {
            self.tl = 0.0;
            return;
        }
        self.impact(b, sub_start, &mut v, &mut np).await;
    }

    /// Homing on the target (`f912a..f94d7`): the velocity turned toward
    /// it, and with definition flags bit 6 the object turned to face it.
    async fn home(&mut self, b: &mut ObjectRecord, v: &mut Vec3) {
        let (k, tl) = (self.k, self.tl);
        let target = b.projectile_field(P::TARGET);
        if target.0 == NONE {
            return;
        }
        let Some(t) = self.host.lookup(b, target.0).await else { return };
        let h = b.projectile_field(P::TURN_RATE);
        if !(h > 0.0) {
            return;
        }
        let mut rate = h;
        if matches!(t.kind & 31, 0 | 1) && t.seat != NONE {
            rate = self.host.engine_scale(0x13).await * h;
        }
        let tp = self.host.target_point(b, self.object).await;
        let pos = b.field(ObjectCore::POSITION);
        let d = [tp[0] - pos[0], tp[1] - pos[1], tp[2] - pos[2]];
        let u = b.field(ObjectCore::VELOCITY);
        let c = [u[1] * d[2] - u[2] * d[1], u[2] * d[0] - d[2] * u[0], d[1] * u[0] - u[1] * d[0]];
        // Without definition flags bit 8 only a target ahead is homed on.
        let def_flags = self.def.u32(def::FLAGS);
        if def_flags & 0x100 == 0 && !(((u[2] * d[2] + u[1] * d[1]) + u[0] * d[0]) > 0.0) {
            return;
        }
        let (cn, len) = self.host.normalize(c).await;
        if !(len > k.zero) {
            return;
        }
        let (sin, cos) = sin_cos(rate, tl);
        *v = rodrigues(*v, cn, sin, cos, k.one, [0, 2, 1]);
        if def_flags & 0x40 != 0 {
            let (dn, _) = self.host.normalize(d).await;
            let (up, _) = self.host.normalize(up_from(dn, b.field(ObjectCore::UP))).await;
            self.host.set_transform(b, None, dn, up, None).await;
        }
    }

    /// The collision and what follows it in the sub-step (`f982e..f9fc3`).
    async fn impact(&mut self, b: &mut ObjectRecord, sub_start: f32, v: &mut Vec3, np: &mut Vec3) {
        let k = self.k;
        // The collision: no hit ends the step's time here.
        if !self.host.collide(b, *np, &mut self.record).await {
            self.tl = 0.0;
        } else {
            let f = self.record.fraction();
            let bv = b.field(ObjectCore::VELOCITY);
            self.tl *= k.one - f;
            *v = [(v[0] - bv[0]) * f + bv[0], (v[1] - bv[1]) * f + bv[1], (v[2] - bv[2]) * f + bv[2]];
            // A surface was hit; a strong one sets bit 2 as well.
            let mut body_flags = b.projectile_field(P::FLAGS) | 0x800;
            b.set_projectile_field(P::FLAGS, body_flags);
            if self.record.value() > k.surface_limit {
                body_flags |= 4;
                b.set_projectile_field(P::FLAGS, body_flags);
            }
            self.host.hit_surface(b, self.record.surface()).await;
            self.count += 1;
            b.set_projectile_field(P::HIT_MARKER, NONE);
            let count = self.count as u16 as i16;
            self.host.hit(b, v, &mut self.record, np, self.velocity_argument, count).await;
            self.host.hit_effect(b, &mut self.record, self.def.u16(def::EFFECT)).await;
            // A game's sticking hit (the projectile seam): held where the
            // hit left it, by the bit Halo 2's sticky grenade is held by.
            if b.projectile_field(P::FLAGS) & flags::ARMING_ON == 0 && self.host.stick(b, *v, &self.record).is_some() {
                let mut still = [0.0; 3];
                self.host.set_velocity(b, &mut still).await;
                b.set_projectile_field(P::FLAGS, b.projectile_field(P::FLAGS) | flags::ARMING_ON);
            }
        }

        // Flags bit 3 holds the projectile where it is.
        if b.projectile_field(P::FLAGS) & flags::ARMING_ON != 0 {
            return;
        }
        let pos = b.field(ObjectCore::POSITION);
        let delta = [np[0] - pos[0], np[1] - pos[1], np[2] - pos[2]];
        let mut forward = b.field(ObjectCore::FORWARD);
        let mut up = b.field(ObjectCore::UP);
        let length = self.host.vector_length(delta).await;
        b.set_projectile_field(P::TRAVELLED, (length + f64::from(b.projectile_field(P::TRAVELLED))) as f32);

        // The flyby test, once, per local player.
        let flyby = self.def.u32(def::FLYBY);
        if !self.heard && flyby != NONE {
            for player in 0..4 {
                let word = u32::decode(&b.body[FLYBY_WORD_AT..FLYBY_WORD_AT + 4]);
                if self.host.flyby(b, player, delta, word, flyby, &mut self.record).await {
                    self.heard = true;
                }
            }
        }

        // The orientation: from the velocity when the definition says so
        // and it is not zero, else the spin when flags bit 0 is set.
        let (spin_sin, spin_cos) = (b.projectile_field(P::SPIN_SIN), b.projectile_field(P::SPIN_COS));
        if self.def.u32(def::FLAGS) & 1 != 0 && v.iter().any(|c| *c != 0.0) {
            let (dir, len) = self.host.normalize(*v).await;
            if len > k.zero {
                forward = dir;
                let [fx, fy, fz] = forward;
                let [ux, uy, uz] = up;
                let p = fz * uy - uz * fy;
                let q = uz * fx - fz * ux;
                let r = fy * ux - uy * fx;
                let side = [r * fy - q * fz, fz * p - r * fx, q * fx - fy * p];
                let (side, len) = self.host.normalize(side).await;
                up = side;
                if len == k.zero {
                    let perpendicular = self.host.perpendicular(forward).await;
                    up = self.host.normalize(perpendicular).await.0;
                }
            }
            // The roll about the forward vector.
            up = rodrigues(up, forward, spin_sin, spin_cos, k.one, [0, 2, 1]);
        } else if b.projectile_field(P::FLAGS) & 1 != 0 {
            let axis = b.projectile_field(P::SPIN_AXIS);
            forward = rodrigues(forward, axis, spin_sin, spin_cos, k.one, [2, 1, 0]);
            up = rodrigues(up, axis, spin_sin, spin_cos, k.one, [2, 1, 0]);
        }

        // A game's drag turns the nose toward the velocity and spins it, when
        // the definition does not orient it from the velocity itself.
        if let Some(d) = self.drag {
            if !(self.def.u32(def::FLAGS) & 1 != 0 && v.iter().any(|c| *c != 0.0)) {
                let dt = sub_start - self.tl;
                (forward, up) = turned(forward, up, *v, d.turn);
                up = rotate(up, forward, d.spin * dt);
            }
        }

        // The new transform and velocity.
        let position = *np;
        self.host.set_transform(b, Some(position), forward, up, Some(&mut self.record)).await;
        self.host.set_velocity(b, v).await;
        self.host.component_sync(b, v).await;
        let speed2 = (v[2] * v[2] + v[1] * v[1]) + v[0] * v[0];
        if speed2 > k.epsilon {
            self.host.moved(b).await;
        }
        if self.tl > k.zero && self.count & 0xffff != 0 {
            let handle = self.host.attachment(b).await;
            if handle != NONE {
                self.host.attachment_update(b, handle, sub_start - self.tl).await;
            }
        }
    }

    /// After the loop (`f9fd2..`), by the state: an ended projectile
    /// detonates; a stopped one is deleted, or in network mode 4 refreshed
    /// on its owner's entity. Answers whether the object is gone.
    async fn end(&mut self, b: &mut ObjectRecord) -> bool {
        let k = self.k;
        let object = self.object;
        let mut state = b.projectile_field(P::STATE);
        if state == 1 {
            if b.projectile_field(P::AGE_STEP) != 0.0 && k.one > b.projectile_field(P::AGE) {
                return false;
            }
            if self.host.network_mode() != 4 || b.field(ObjectCore::ENTITY) == NONE {
                let flag = self.count & 0xffff == 0;
                // A game's detonation point (the projectile seam): Halo 2's
                // detonation then spawns its effects and projectiles there.
                if let Some(d) = self.host.detonation(b, &self.record) {
                    let (forward, up) = (b.field(ObjectCore::FORWARD), b.field(ObjectCore::UP));
                    self.host.set_transform(b, Some(d.origin), forward, up, None).await;
                }
                self.host.detonate(b, flag, self.tl).await;
            } else if b.projectile_field(P::STATE) < 2 {
                b.set_projectile_field(P::STATE, 2);
            }
            state = 2;
        }
        if state != 2 {
            return false;
        }
        if self.host.network_mode() == 4 && b.field(ObjectCore::ENTITY) != NONE {
            if b.field(ObjectCore::BODY_FLAGS) & 1 != 0 {
                return false;
            }
            if self.host.needs_refresh(b).await {
                self.host.attachment_refresh(b).await;
            }
            b.set_field(ObjectCore::BODY_FLAGS, b.field(ObjectCore::BODY_FLAGS) | 1);
            self.host.refresh_done(b).await;
            return false;
        }
        self.host.store(b);
        self.host.delete(object).await;
        true
    }
}

/// `v` rotated about the unit `axis` by `angle` radians.
fn rotate(v: Vec3, axis: Vec3, angle: f32) -> Vec3 {
    let (sin, cos) = angle.sin_cos();
    let dot = axis[0] * v[0] + axis[1] * v[1] + axis[2] * v[2];
    let c = [axis[1] * v[2] - axis[2] * v[1], axis[2] * v[0] - axis[0] * v[2], axis[0] * v[1] - axis[1] * v[0]];
    [0, 1, 2].map(|i| v[i] * cos + c[i] * sin + axis[i] * dot * (1.0 - cos))
}

fn unit(v: Vec3) -> Option<Vec3> {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (l > 1e-6).then(|| [v[0] / l, v[1] / l, v[2] / l])
}

/// `forward` and `up` turned `angle` radians toward `to` (about the axis
/// both span); unchanged when they are parallel or `to` is zero.
fn turned(forward: Vec3, up: Vec3, to: Vec3, angle: f32) -> (Vec3, Vec3) {
    let (Some(f), Some(t)) = (unit(forward), unit(to)) else { return (forward, up) };
    let c = [f[1] * t[2] - f[2] * t[1], f[2] * t[0] - f[0] * t[2], f[0] * t[1] - f[1] * t[0]];
    match unit(c) {
        Some(axis) => (rotate(forward, axis, angle), rotate(up, axis, angle)),
        None => (forward, up),
    }
}

/// A held projectile's nose and up after one [`Settle`].
fn settled(forward: Vec3, up: Vec3, s: &Settle) -> (Vec3, Vec3) {
    let (forward, up) = turned(forward, up, s.target, s.turn);
    match unit(forward) {
        Some(axis) => (forward, rotate(up, axis, s.roll)),
        None => (forward, up),
    }
}

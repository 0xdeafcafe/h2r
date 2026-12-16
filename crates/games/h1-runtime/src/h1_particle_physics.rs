//! Halo 1 point physics and emitter clocks on native Halo 2 attachments.
//!
//! Only the marked tags built by h1_objects take these paths. The guest owns
//! the particle, emitter and effect records, including their lifetime and
//! collision queries. No timing or particle state is kept on the host.

use guest_layout::datum::{DatumArray, layout};
use guest_layout::handle::DatumHandle;
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::tags::tag_entry_checked;
use hooks::{BuildError, Builder, Feature, Flow, Manifest};
use runtime::GuestFault;
use runtime::guest::{Access, FaultReason};
use h1_tags::attachment::{
    DIRECTIONAL_BIRTH, KILL_IN_AIR, KILL_IN_LIQUID, KILL_ON_CONTACT, NO_GRAVITY, POINT_PHYSICS,
    POPULATION_CLOCK, PointPhysics, RADIAL_BIRTH, end_radius_from_words, minimum_population,
    radius_at,
};

const EFFECTS: u32 = 0x004e_a93c;
const SYSTEMS: u32 = 0x0051_0c74;
const EMITTERS: u32 = 0x0051_ec88;
const PARTICLES: u32 = 0x0051_ec84;
const STRUCTURE_COLLISION: u32 = 0x004e_033c;
const STRUCTURE: u32 = 0x004e_0348;
const TAG_DATA: u32 = 0x004e_3b44;
/// Halo 2's wind states (`0x002118c0` steps them each tick): the count,
/// the 32-byte records and the tick the noise follows.
const WIND_COUNT: u32 = 0x004f_9cbc;
const WIND_STATES: u32 = 0x004f_9cc0;
const WIND_TICK: u32 = 0x004f_a0c0;
/// Three rows of 64 random vectors the wind noise sums (`0x00211fd0`).
const WIND_NOISE: u32 = 0x004f_93bc;

const EXPIRED: u16 = 1;
const COLLIDED: u16 = 2;
const INACTIVE: u16 = 8;

pub struct H1ParticlePhysics;

impl Feature for H1ParticlePhysics {
    fn manifest(&self) -> Manifest {
        Manifest::new(
            "h1-particle-physics",
            "Halo 1 physics for attached particle systems",
        )
        .doc("docs/games/h1/objects/objects.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        use hooks::points::{EFFECT_STEP_EMITTERS, PARTICLE_INITIALISE, PARTICLE_MOVEMENT_STAGE};
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        b.raw().after(
            &PARTICLE_INITIALISE,
            "apply Halo 1 particle birth velocity",
            |call| {
                // 0x00249170 preserves EDI (the new particle) and EBX (the
                // emitter instance), pops two arguments and returns to the
                // native marker transform, which turns the particle's
                // position and velocity by the emitter's matrix at EBX +
                // 0x10 (0x00143070 from 0x00247c8a and 0x00247cb3).
                let particle = call.cpu.edi;
                let at = call.cpu.esp.wrapping_sub(8);
                let mut mem = call.ctx.memory();
                let emitter = GuestMemory::u32(&*mem, at).map_err(fault)?;
                let basis = emitter_basis(&*mem, call.cpu.ebx.wrapping_add(0x10)).map_err(fault)?;
                apply_birth(&mut *mem, particle, emitter, basis).map_err(fault)
            },
        );
        b.raw().before(
            &PARTICLE_MOVEMENT_STAGE,
            "apply Halo 1 point forces",
            |call| {
                let (stage, head, stack) = (call.cpu.eax, call.cpu.esi, call.cpu.esp);
                let mut mem = call.ctx.memory();
                if let Some((p, end)) = read_physics(&*mem, stage).map_err(fault)? {
                    let dt = GuestMemory::f32(&*mem, stack + 8).map_err(fault)?;
                    apply_forces(&mut *mem, DatumHandle(head), p, end, dt).map_err(fault)?;
                }
                Ok(Flow::Continue)
            },
        );
        b.raw().after(
            &PARTICLE_MOVEMENT_STAGE,
            "apply Halo 1 contact deaths",
            |call| {
                // stage dispatch preserves the pmov in EDI, stage index in EBX,
                // and the head datum in ESI (caller 0x002ba3a0).
                let (root, index, head) = (call.cpu.edi, call.cpu.ebx, call.cpu.esi);
                let mut mem = call.ctx.memory();
                let stage = GuestMemory::u32(&*mem, root + 0x10).map_err(fault)? + index * 0x14;
                if let Some((p, _)) = read_physics(&*mem, stage).map_err(fault)?
                    && p.particle_type_flags & KILL_ON_CONTACT != 0
                {
                    for_particles(&mut *mem, DatumHandle(head), |mem, particle, flags| {
                        if flags & COLLIDED != 0 {
                            mem.set_u16(particle + 2, flags | EXPIRED)?;
                        }
                        Ok(())
                    })
                    .map_err(fault)?;
                }
                Ok(())
            },
        );
        b.raw().after(
            &EFFECT_STEP_EMITTERS,
            "advance the Halo 1 population clock",
            |call| {
                // ret 12 leaves the three arguments just below ESP. The caller
                // has yet to select the next event (0x001793c6).
                let at = call.cpu.esp.wrapping_sub(12);
                let mut mem = call.ctx.memory();
                let handle = DatumHandle(GuestMemory::u32(&*mem, at).map_err(fault)?);
                update_population_clock(&mut *mem, handle).map_err(fault)
            },
        );
        Ok(())
    }
}

pub fn fault(f: MemFault) -> GuestFault {
    GuestFault {
        addr: f.addr,
        len: f.len as usize,
        access: if f.write { Access::Write } else { Access::Read },
        reason: FaultReason::Unmapped,
    }
}

/// The two source initialisers use a unit random direction. Halo 2 has
/// already sampled per-particle random values before this hook, so births
/// do not disturb either engine's random stream or add mutable host state.
fn birth_motion(kind: u32, constants: [f32; 3], u: f32, v: f32) -> ([f32; 3], [f32; 3]) {
    let z = 2.0 * u - 1.0;
    let r = (1.0 - z * z).max(0.0).sqrt();
    let (sin, cos) = (std::f32::consts::TAU * v).sin_cos();
    let direction = [r * cos, r * sin, z];
    if kind == RADIAL_BIRTH {
        // Halo 1 0x0010f2d0 (explosion): the offset is the direction
        // with x and y times the first constant and z times the second
        // (`0x0010f356..0x0010f36a`), the velocity that offset times the
        // third (`0x0010f3b9..0x0010f3e1`), plus the system's velocity,
        // which the native emitter adds. Its byte at system `+0x54` folds
        // z up (`fabs`, `0x0010f377`); nothing here sets it (D).
        let [horizontal, vertical, speed] = constants;
        let offset = [direction[0] * horizontal, direction[1] * horizontal, direction[2] * vertical];
        let velocity = offset.map(|x| x * speed);
        (offset, velocity)
    } else {
        // Halo 1 0x0010f150 mixes a uniform random direction and the
        // marker's forward vector, then applies 0.05 * the source speed.
        let speed = 0.05 * constants[0];
        let weight = constants[1];
        let mut velocity = direction.map(|x| x * weight * speed);
        velocity[0] += (1.0 - weight) * speed;
        ([0.0; 3], velocity)
    }
}

/// The emitter's three axes (`emitter + 0x10`, nine floats): 0x00143070
/// turns a local vector `v` into `v.x a0 + v.y a1 + v.z a2`.
fn emitter_basis(m: &dyn GuestMemory, matrix: u32) -> Result<[[f32; 3]; 3], MemFault> {
    Ok([m.vec3(matrix)?, m.vec3(matrix + 0xc)?, m.vec3(matrix + 0x18)?])
}

/// The local vector the emitter's turn (0x00143070) takes to world vector
/// `w`: its dot with each axis. The axes are orthonormal; one that is not
/// (a zero matrix) leaves `w` as it is.
fn world_to_local(basis: [[f32; 3]; 3], w: [f32; 3]) -> [f32; 3] {
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let unit = basis.iter().all(|a| (dot(*a, *a) - 1.0).abs() < 1e-3);
    if !unit {
        return w;
    }
    basis.map(|a| dot(a, w))
}

fn apply_birth(m: &mut dyn GuestMemory, particle: u32, emitter: u32, basis: [[f32; 3]; 3]) -> Result<(), MemFault> {
    let property = emitter + 0x28;
    if m.u32(property + 8)? != 0x1c {
        return Ok(());
    }
    let data = m.u32(property + 12)?;
    if data == 0 {
        return Ok(());
    }
    let kind = m.u32(data + 0xc)?;
    if kind != RADIAL_BIRTH && kind != DIRECTIONAL_BIRTH {
        return Ok(());
    }
    let constants = m.vec3(data + 0x10)?;
    if !constants.into_iter().all(f32::is_finite) {
        return Ok(());
    }
    let u = f32::from(m.u16(particle + 0x14)?) / 65536.0;
    let v = f32::from(m.u16(particle + 0x16)?) / 65536.0;
    let (mut pos, mut vel) = birth_motion(kind, constants, u, v);
    if kind == RADIAL_BIRTH {
        // Halo 1's explosion scatter is in world axes, z up: it adds the
        // offset to the location's point and sets the velocity unturned
        // (0x0010f388..0x0010f3e1). Halo 2 turns both by the emitter's
        // matrix after this, so they go in as the local vectors that turn
        // to them. The jet stays local: its kick is along the location's
        // forward (0x0010f1e9).
        pos = world_to_local(basis, pos);
        vel = world_to_local(basis, vel);
    }
    for i in 0..3 {
        m.set_f32(particle + 0x1c + i as u32 * 4, pos[i])?;
        m.set_f32(particle + 0x28 + i as u32 * 4, vel[i])?;
    }
    Ok(())
}

/// The point physics of a marked collision stage and the drag radius at
/// the end of the life: a third curve's ([`end_radius_from_words`]), else
/// the birth radius. The native stage reads only the first two curves.
fn read_physics(m: &dyn GuestMemory, stage: u32) -> Result<Option<(PointPhysics, f32)>, MemFault> {
    let count = m.u32(stage + 4)?;
    if m.u32(stage)? != 1 || !(2..=3).contains(&count) {
        return Ok(None);
    }
    let p = m.u32(stage + 8)?;
    if m.u32(p + 0xc)? != 0x1c {
        return Ok(None);
    }
    let a = m.u32(p + 0x10)?;
    if a == 0 || m.u32(a + 0xc)? != POINT_PHYSICS || m.u32(p + 0x14 + 0xc)? != 0x1c {
        return Ok(None);
    }
    let b = m.u32(p + 0x14 + 0x10)?;
    if b == 0 {
        return Ok(None);
    }
    let read = |at| -> Result<[u32; 4], MemFault> {
        Ok([
            m.u32(at + 0xc)?,
            m.u32(at + 0x10)?,
            m.u32(at + 0x14)?,
            m.u32(at + 0x18)?,
        ])
    };
    let Some(physics) = PointPhysics::from_words([read(a)?, read(b)?]) else {
        return Ok(None);
    };
    let mut end = physics.radius;
    if count == 3 && m.u32(p + 0x28 + 0xc)? == 0x1c {
        let c = m.u32(p + 0x28 + 0x10)?;
        if c != 0
            && let Some(r) = end_radius_from_words(read(c)?)
        {
            end = r;
        }
    }
    Ok(Some((physics, end)))
}

fn pool(m: &dyn GuestMemory, global: u32) -> Result<DatumArray, MemFault> {
    Ok(DatumArray::at(m.u32(global)?))
}

/// The linked list is native and salted. Bound the walk by the allocated
/// particle slots, including when a malformed list points back to itself.
fn for_particles(
    m: &mut dyn GuestMemory,
    mut handle: DatumHandle,
    mut visit: impl FnMut(&mut dyn GuestMemory, u32, u16) -> Result<(), MemFault>,
) -> Result<(), MemFault> {
    let data = pool(m, PARTICLES)?;
    let limit = data.header_field(m, layout::HIGH_WATER)?.clamp(0, 0x10000);
    for _ in 0..limit {
        let Some(p) = data.try_get(m, handle)? else {
            break;
        };
        handle = DatumHandle(m.u32(p + 4)?);
        let flags = m.u16(p + 2)?;
        if flags & (EXPIRED | INACTIVE) == 0 && m.f32(p + 8)? <= 1.0 {
            visit(m, p, flags)?;
        }
    }
    Ok(())
}

/// Halo 1's medium masses, set at 0x000806f0: air 0.0011 and liquid 1.0
/// times 118613.34 (`0x001fb650`, `0x001fb64c`, `0x001f0ae0`).
const MEDIUM_MASS: [f32; 2] = [0.0011 * 118613.34, 118613.34];

/// One step of Halo 1's point physics (0x00080720) on velocity `v` in a
/// medium at rest: [`point_velocity_toward`] with no wind.
pub fn point_velocity(p: PointPhysics, v: [f32; 3], liquid: bool, dt: f32) -> [f32; 3] {
    point_velocity_toward(p, v, liquid, dt, [0.0; 3])
}

/// One step of Halo 1's point physics (0x00080720) on velocity `v`, the
/// medium moving at `medium_velocity` (the wind), with no applied force.
/// The particle and medium mass are always scaled by radius cubed
/// (0x00080821..0x00080829); `pphy` flag 0x20 ([`NO_GRAVITY`]) zeroes the
/// medium's acceleration (0x0008083c). The acceleration is added, then the
/// drag moves the velocity toward the medium's by `dt / mass * r^2 *
/// drag` of the difference, clamped to 0..1; a zero mass with any drag
/// takes the medium's velocity (0x000808a7..0x000808ff).
pub fn point_velocity_toward(
    p: PointPhysics,
    v: [f32; 3],
    liquid: bool,
    dt: f32,
    medium_velocity: [f32; 3],
) -> [f32; 3] {
    let medium = usize::from(liquid);
    let r2 = p.radius * p.radius;
    let mass = (p.mass + MEDIUM_MASS[medium]) * r2 * p.radius;
    let drag = r2 * p.drag[medium];
    let fraction = if mass != 0.0 {
        (dt / mass * drag).clamp(0.0, 1.0)
    } else if drag != 0.0 {
        1.0
    } else {
        0.0
    };
    let acceleration = if p.flags & NO_GRAVITY != 0 {
        0.0
    } else {
        p.acceleration[medium]
    };
    let v = [v[0], v[1], v[2] + acceleration * dt];
    std::array::from_fn(|i| v[i] * (1.0 - fraction) + medium_velocity[i] * fraction)
}

/// The flags Halo 1 passes its wind (`0x00080766..0x00080784`): `pphy`
/// flag 0x8 to bit 1, flag 0x10 to bit 2 ([`wind_velocity`]).
pub fn wind_flags(pphy_flags: u32) -> u32 {
    ((pphy_flags >> 3) & 1) | if pphy_flags & 0x10 != 0 { 2 } else { 0 }
}

/// The wind's velocity from its state `base` (`+0x14`) and noise: Halo 2
/// `0x00211b70`, the same as Halo 1 `0x000571f0`. The base is scaled by
/// `1 - amount` (the wind tag's `+0x10`), or kept whole with flag bit 1;
/// flag bit 2 scales the sum by `1 - damping` (the tag's `+0x18`).
pub fn wind_velocity(base: [f32; 3], noise: [f32; 3], amount: f32, damping: f32, flags: u32) -> [f32; 3] {
    let keep = 1.0 - if flags & 1 != 0 { 0.0 } else { amount };
    let v: [f32; 3] = std::array::from_fn(|i| base[i] * keep + noise[i]);
    if flags & 2 != 0 { v.map(|x| x * (1.0 - damping)) } else { v }
}

/// The noise slot for axis `axis` (`0x00211fd0`): the point's axis
/// drifted by the tick times `0.1`, `0.2` or `0.07` times the wind tag's
/// rate (`+0x14`), times 8; its absolute value plus 2^23 puts its whole
/// part in the low mantissa bits, of which the low six pick one of the
/// axis's row of 64.
pub fn wind_noise_slot(tick: i32, rate: f32, x: f32, axis: usize) -> u32 {
    const DRIFT: [f32; 3] = [0.1, 0.2, 0.07];
    let at = ((tick as f32 * DRIFT[axis] * rate + x) * 8.0).abs() + 8_388_608.0;
    (at.to_bits() & 0x3f) + 64 * axis as u32
}

/// The wind velocity at `point` from wind state `index` (a cluster's
/// `+0x76`), zero for none or an empty state.
fn wind_at(m: &dyn GuestMemory, index: i16, point: [f32; 3], flags: u32) -> Result<[f32; 3], MemFault> {
    if index < 0 || index >= m.u16(WIND_COUNT)? as i16 {
        return Ok([0.0; 3]);
    }
    let state = WIND_STATES + index as u32 * 32;
    if m.u8(state)? == 0 {
        return Ok([0.0; 3]);
    }
    let palette = m.u32(m.u32(STRUCTURE)? + 0x88)?;
    let handle = m.u32(palette + index as u32 * 0x88 + 0x50)?;
    let tag = m.u32(m.u32(TAG_DATA)? + (handle & 0xffff) * 16 + 8)?;
    let amount = m.f32(tag + 0x10)?;
    let scale = amount * m.f32(state + 0x10)? * (1.0 / 3.0);
    let (tick, rate) = (m.u32(WIND_TICK)? as i32, m.f32(tag + 0x14)?);
    let mut noise = [0.0f32; 3];
    for (axis, x) in point.into_iter().enumerate() {
        let row = WIND_NOISE + wind_noise_slot(tick, rate, x, axis) * 12;
        let v = m.vec3(row)?;
        for i in 0..3 {
            noise[i] += v[i];
        }
    }
    let base = m.vec3(state + 0x14)?;
    Ok(wind_velocity(base, noise.map(|x| x * scale), amount, m.f32(tag + 0x18)?, flags))
}

/// The Halo 1 step on every live particle of the list at `head`: the drag
/// radius lerped from `p.radius` to `end` by the particle's age (`+8`),
/// the medium found from the step's start point, and in air the wind of
/// its cluster.
fn apply_forces(
    m: &mut dyn GuestMemory,
    head: DatumHandle,
    p: PointPhysics,
    end: f32,
    dt: f32,
) -> Result<(), MemFault> {
    if head.is_none() || !dt.is_finite() || dt <= 0.0 {
        return Ok(());
    }
    let wind_bits = wind_flags(p.flags);
    for_particles(m, head, |mem, particle, flags| {
        let pos = mem.vec3(particle + 0x1c)?;
        let old = mem.vec3(particle + 0x28)?;
        let start = std::array::from_fn(|i| pos[i] - old[i] * dt);
        let (liquid, wind) = match cluster_at(mem, start)? {
            Some(c) => {
                let liquid = cluster_liquid(mem, c, start)?;
                let wind = if liquid {
                    [0.0; 3]
                } else {
                    let index = mem.u16(c + 0x76)? as i16;
                    wind_at(mem, index, start, wind_bits)?
                };
                (liquid, wind)
            }
            None => (false, [0.0; 3]),
        };
        let kill = if liquid { KILL_IN_LIQUID } else { KILL_IN_AIR };
        if p.particle_type_flags & kill != 0 {
            return mem.set_u16(particle + 2, flags | EXPIRED);
        }
        let mut step = p;
        if end != p.radius {
            step.radius = radius_at(p.radius, end, mem.f32(particle + 8)?);
        }
        let velocity = point_velocity_toward(step, old, liquid, dt, wind);
        // The native ageing pass has already stepped position with the
        // old velocity. Move it to the endpoint of the Halo 1 step so
        // the native collision sweep starts at the original position.
        for i in 0..3 {
            let off = 4 * i as u32;
            mem.set_f32(particle + 0x1c + off, start[i] + velocity[i] * dt)?;
            mem.set_f32(particle + 0x28 + off, velocity[i])?;
        }
        // The native bounce path throttles traces with the top three
        // particle flag bits (0x002b91a0). Halo 1 tests every live step.
        mem.set_u16(particle + 2, flags & 0x1fff)
    })
}

/// Halo 2 finds the cluster with its packed BSP walk (0x0014a280),
/// then classifies the cluster's liquid plane (0x00178d3b).
pub fn in_liquid(m: &dyn GuestMemory, point: [f32; 3]) -> Result<bool, MemFault> {
    match cluster_at(m, point)? {
        Some(c) => cluster_liquid(m, c, point),
        None => Ok(false),
    }
}

/// The structure cluster record holding `point`, by Halo 2's packed BSP
/// walk (0x0014a280). `None` outside, with no structure, or when the level
/// has neither liquid nor wind to look up.
fn cluster_at(m: &dyn GuestMemory, point: [f32; 3]) -> Result<Option<u32>, MemFault> {
    let bsp = m.u32(STRUCTURE_COLLISION)?;
    let structure = m.u32(STRUCTURE)?;
    if bsp == 0 || structure == 0 {
        return Ok(None);
    }
    if m.u32(structure + 0x64)? == 0 && m.u16(WIND_COUNT)? as i16 <= 0 {
        return Ok(None);
    }
    let node_count = m.u32(bsp)?;
    let plane_count = m.u32(bsp + 8)?;
    let nodes = m.u32(bsp + 4)?;
    let planes = m.u32(bsp + 0xc)?;
    let mut child = 0;
    for _ in 0..64 {
        if child >= node_count {
            return Ok(None);
        }
        let node = nodes + child * 8;
        let plane_index = u32::from(m.u16(node)?);
        if plane_index >= plane_count {
            return Ok(None);
        }
        let plane = planes + plane_index * 16;
        let front = signed_distance(m, plane, point)? >= 0.0;
        child = m.u32(node + if front { 4 } else { 1 })? >> 8;
        if child & 0x80_0000 != 0 {
            break;
        }
    }
    if child == 0xff_ffff || child & 0x80_0000 == 0 {
        return Ok(None);
    }
    let leaf = child & 0x7f_ffff;
    if leaf >= m.u32(structure + 0x2c)? {
        return Ok(None);
    }
    let cluster = u32::from(m.u16(m.u32(structure + 0x30)? + leaf * 8)?);
    if cluster >= m.u32(structure + 0x9c)? {
        return Ok(None);
    }
    Ok(Some(m.u32(structure + 0xa0)? + cluster * 0xb0))
}

/// Whether `point` in cluster record `c` is in its liquid (0x00178d3b).
fn cluster_liquid(m: &dyn GuestMemory, c: u32, point: [f32; 3]) -> Result<bool, MemFault> {
    let structure = m.u32(STRUCTURE)?;
    let liquid_count = m.u32(structure + 0x64)?;
    let liquid = m.u8(c + 0x70)?;
    let index = u32::from(liquid & 0x7f);
    if liquid == 0xff || index >= liquid_count {
        return Ok(false);
    }
    let volume = m.u32(structure + 0x68)? + index * 0x18;
    if m.u16(volume + 2)? == u16::MAX {
        return Ok(false);
    }
    Ok(liquid & 0x80 == 0 || signed_distance(m, volume + 4, point)? < 0.0)
}

fn signed_distance(m: &dyn GuestMemory, plane: u32, point: [f32; 3]) -> Result<f32, MemFault> {
    let [x, y, z] = m.vec3(plane)?;
    Ok(point[2] * z + point[1] * y + point[0] * x - m.f32(plane + 12)?)
}

fn adjusted_elapsed(elapsed: f32, duration: f32, live: u32, minimum: f32) -> f32 {
    if (live as f32) < minimum && elapsed < duration {
        duration - (duration - elapsed) * 0.3
    } else {
        elapsed
    }
}

fn update_population_clock(m: &mut dyn GuestMemory, handle: DatumHandle) -> Result<(), MemFault> {
    let Some(effect) = pool(m, EFFECTS)?.try_get(m, handle)? else {
        return Ok(());
    };
    let tag_id = DatumHandle(m.u32(effect + 4)?);
    let Some(entry) = tag_entry_checked(m, tag_id)? else {
        return Ok(());
    };
    if m.u32(entry)? != u32::from_be_bytes(*b"effe") {
        return Ok(());
    }
    let root = m.u32(entry + 8)?;
    if root == 0 || m.u32(root + 0x28)? != POPULATION_CLOCK {
        return Ok(());
    }
    let count = m.u32(root + 0x14)?.min(128);
    let index = u32::from(m.u16(effect + 0x5c)?);
    if index >= count {
        return Ok(());
    }
    let events = m.u32(root + 0x18)?;
    let word = m.u32(events + index * 0x38)?;
    if word & 0x7fff_7fff == 0 {
        return Ok(());
    }
    let elapsed = m.f32(effect + 0x60)?;
    let duration = m.f32(effect + 0x64)?;
    if !(elapsed < duration && duration > 0.0) {
        return Ok(());
    }
    let minimum = minimum_population(word, elapsed / duration, m.f32(effect + 0x6c)?);
    let population = effect_population(m, effect, events, count)?;
    let next = adjusted_elapsed(elapsed, duration, population, minimum);
    if next != elapsed {
        m.set_f32(effect + 0x60, next)?;
    }
    Ok(())
}

/// Visual states are parallel streams in the converted tag. Count the
/// largest stream per phase and retain still-living streams of earlier
/// phases, rather than counting every representation of the same birth.
fn effect_population(
    m: &mut dyn GuestMemory,
    effect: u32,
    events: u32,
    event_count: u32,
) -> Result<u32, MemFault> {
    let systems = pool(m, SYSTEMS)?;
    let emitters = pool(m, EMITTERS)?;
    let mut counts = [0; 128];
    for i in 0..16 {
        let slot = effect + 0x110 + i * 8;
        let system_def = m.u32(slot)?;
        if system_def == 0 {
            continue;
        }
        let Some(system) = systems.try_get(m, DatumHandle(m.u32(slot + 4)?))? else {
            continue;
        };
        let Some(emitter) = emitters.try_get(m, DatumHandle(m.u32(system + 4)?))? else {
            continue;
        };
        let mut live = 0;
        let first = DatumHandle(m.u32(emitter + 4)?);
        for_particles(m, first, |_, _, _| {
            live += 1;
            Ok(())
        })?;
        for (i, count) in counts.iter_mut().enumerate().take(event_count as usize) {
            let event = events + i as u32 * 0x38;
            let start = m.u32(event + 0x34)?;
            let n = m.u32(event + 0x30)?;
            if let Some(delta) = system_def.checked_sub(start)
                && delta % 0x38 == 0
                && delta / 0x38 < n
            {
                *count = (*count).max(live);
                break;
            }
        }
    }
    Ok(counts.into_iter().sum())
}

#[cfg(test)]
mod tests {
    use super::*;
    use h1_tags::attachment::population_word;

    use runtime::{Guest, guest::Permissions};

    fn fixture_memory() -> Guest {
        let mut m = Guest::new();
        m.map_zeroed(0x004e_0000, 0x8_0000, Permissions::RW)
            .unwrap();
        m.map_zeroed(0x0060_0000, 0x1_0000, Permissions::RW)
            .unwrap();
        m
    }

    fn datum_pool(m: &mut Guest, global: u32, array: u32, data: u32, stride: u32, count: u32) {
        for (at, word) in [
            (global, array),
            (array + layout::DATA, data),
            (array + layout::ELEMENT_SIZE, stride),
            (array + layout::HIGH_WATER, count),
        ] {
            m.set_u32(at, word).unwrap();
        }
        for i in 0..count {
            m.set_u16(data + i * stride, 0xe100).unwrap();
        }
    }

    #[test]
    fn boot_places_the_three_particle_hooks_on_its_feature_plan() {
        let mut registry = hooks::Registry::new(hooks::Switches::defaults());
        assert!(registry.add(&H1ParticlePhysics).unwrap());
        let plan = registry.build(&hooks::Base).unwrap();
        for point in [
            &hooks::points::PARTICLE_INITIALISE,
            &hooks::points::PARTICLE_MOVEMENT_STAGE,
            &hooks::points::EFFECT_STEP_EMITTERS,
        ] {
            let chain = plan.chains.get(&point.base).unwrap();
            assert!(chain.shadow.is_some());
        }
    }

    #[test]
    fn reads_the_current_liquid_plane_and_corrects_the_native_sweep() {
        let mut m = fixture_memory();
        let (bsp, structure, particle) = (0x0060_0000, 0x0060_1000, 0x0060_2000);
        datum_pool(&mut m, PARTICLES, particle + 0x400, particle, 0x40, 1);
        for (at, word) in [
            (STRUCTURE_COLLISION, bsp),
            (STRUCTURE, structure),
            (bsp, 1),
            (bsp + 4, bsp + 0x40),
            (bsp + 8, 1),
            (bsp + 0xc, bsp + 0x50),
            (structure + 0x2c, 1),
            (structure + 0x30, structure + 0x200),
            (structure + 0x64, 1),
            (structure + 0x68, structure + 0x220),
            (structure + 0x9c, 1),
            (structure + 0xa0, structure + 0x240),
            (particle + 4, u32::MAX),
        ] {
            m.set_u32(at, word).unwrap();
        }
        // Both sides of the fixture's one plane find leaf 0 of cluster 0.
        m.set_u32(bsp + 0x41, 0x8000_0000).unwrap();
        m.set_u32(bsp + 0x44, 0x8000_0080).unwrap();
        m.set_f32(bsp + 0x58, 1.0).unwrap();
        m.set_u8(structure + 0x240 + 0x70, 0x80).unwrap();
        m.set_f32(structure + 0x220 + 0xc, 1.0).unwrap();
        assert!(in_liquid(&m, [0.0, 0.0, -1.0]).unwrap());
        assert!(!in_liquid(&m, [0.0, 0.0, 1.0]).unwrap());

        let p = PointPhysics {
            flags: 0,
            particle_type_flags: 0,
            mass: 59.0,
            acceleration: [3.0, 5.0],
            drag: [0.0; 2],
            radius: 1.0,
        };
        let handle = DatumHandle(0xe100_0000);
        m.set_f32(particle + 0x24, 1.0).unwrap();
        m.set_f32(particle + 0x1c, 1.0).unwrap();
        m.set_f32(particle + 0x28, 1.0).unwrap();
        apply_forces(&mut m, handle, p, 1.0, 0.5).unwrap();
        assert_eq!(m.vec3(particle + 0x28).unwrap(), [1.0, 0.0, 1.5]);
        assert_eq!(m.vec3(particle + 0x1c).unwrap(), [1.0, 0.0, 1.75]);
        m.set_f32(particle + 0x24, -1.0).unwrap();
        apply_forces(
            &mut m,
            handle,
            PointPhysics {
                particle_type_flags: KILL_IN_LIQUID,
                ..p
            },
            1.0,
            0.5,
        )
        .unwrap();
        assert_ne!(m.u16(particle + 2).unwrap() & EXPIRED, 0);
    }

    #[test]
    fn population_hook_uses_live_salted_particles_and_skips_retail_effects() {
        use guest_layout::tags::{TAG_ENTRIES_GLOBAL, TAG_INDEX_GLOBAL, index_layout};
        let mut m = fixture_memory();
        let (effect, system, emitter, particle) =
            (0x0060_0000, 0x0060_1000, 0x0060_2000, 0x0060_3000);
        datum_pool(&mut m, EFFECTS, effect + 0x400, effect, 0x190, 1);
        datum_pool(&mut m, SYSTEMS, system + 0x400, system, 0x54, 1);
        datum_pool(&mut m, EMITTERS, emitter + 0x400, emitter, 0x4c, 1);
        datum_pool(&mut m, PARTICLES, particle + 0x400, particle, 0x40, 1);
        let (index, entries, tag, event, system_def) = (
            0x0060_4000,
            0x0060_4200,
            0x0060_4400,
            0x0060_4600,
            0x0060_4800,
        );
        let handle = DatumHandle(0xe100_0000);
        for (at, word) in [
            (TAG_INDEX_GLOBAL, index),
            (TAG_ENTRIES_GLOBAL, entries),
            (index + index_layout::TAG_COUNT, 1),
            (entries, u32::from_be_bytes(*b"effe")),
            (entries + 4, handle.0),
            (entries + 8, tag),
            (effect + 4, handle.0),
            (effect + 0x110, system_def),
            (effect + 0x114, handle.0),
            (tag + 0x14, 1),
            (tag + 0x18, event),
            (event, population_word([1.0; 2], false)),
            (event + 0x30, 1),
            (event + 0x34, system_def),
            (system + 4, handle.0),
            (emitter + 4, handle.0),
            (particle + 4, u32::MAX),
        ] {
            m.set_u32(at, word).unwrap();
        }
        m.set_f32(effect + 0x60, 1.0).unwrap();
        m.set_f32(effect + 0x64, 2.0).unwrap();
        update_population_clock(&mut m, handle).unwrap();
        assert_eq!(m.f32(effect + 0x60).unwrap(), 1.0);
        m.set_u32(tag + 0x28, POPULATION_CLOCK).unwrap();
        update_population_clock(&mut m, handle).unwrap();
        assert_eq!(m.f32(effect + 0x60).unwrap(), 1.0);
        m.set_u16(particle + 2, EXPIRED).unwrap();
        update_population_clock(&mut m, handle).unwrap();
        assert_eq!(m.f32(effect + 0x60).unwrap(), 1.7);
    }

    #[test]
    fn retimes_the_remaining_phase_only_below_the_scaled_threshold() {
        let word = population_word([10.0, 2.0], true);
        assert_eq!(minimum_population(word, 0.5, 0.5), 3.0);
        assert_eq!(adjusted_elapsed(1.0, 2.0, 2, 3.0), 1.7);
        assert_eq!(adjusted_elapsed(1.0, 2.0, 3, 3.0), 1.0);
        assert_eq!(adjusted_elapsed(2.0, 2.0, 0, 3.0), 2.0);
    }

    #[test]
    fn birth_velocity_uses_the_marker_axis_and_source_scatter() {
        assert_eq!(
            birth_motion(DIRECTIONAL_BIRTH, [80.0, 0.0, 0.0], 0.5, 0.0),
            ([0.0; 3], [4.0, 0.0, 0.0]),
        );
        // `burning big debris` (0.25, 0, 1.25): a flat ring.
        assert_eq!(
            birth_motion(RADIAL_BIRTH, [0.25, 0.0, 1.25], 0.5, 0.0),
            ([0.25, 0.0, 0.0], [0.3125, 0.0, 0.0]),
        );
        assert_eq!(
            birth_motion(RADIAL_BIRTH, [0.25, 0.0, 1.25], 1.0, 0.0),
            ([0.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
        );
    }

    /// A detonation's emitter faces along world z (its first axis up): the
    /// frag's 16 a second straight up must reach the turn (0x00143070,
    /// `x a0 + y a1 + z a2`) as local x, or it lies along the floor.
    #[test]
    fn explosion_scatter_is_turned_back_into_the_emitters_frame() {
        let basis = [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]];
        let up = [0.0, 0.0, 16.0];
        let local = world_to_local(basis, up);
        assert_eq!(local, [16.0, 0.0, 0.0]);
        let turned: [f32; 3] =
            std::array::from_fn(|i| local[0] * basis[0][i] + local[1] * basis[1][i] + local[2] * basis[2][i]);
        assert_eq!(turned, up);
        assert_eq!(world_to_local([[0.0; 3]; 3], up), up, "no frame: unturned");
    }

    /// Halo 1's explosion creation (`0x0010f2d0`) on the frag grenade's
    /// `explosion med` (0.012, 0.08, 200): x and y scale by the first
    /// constant, z by the second, the velocity is the offset times the
    /// third. Straight up a particle starts 0.08 above the detonation at
    /// 16 a second; sideways 0.012 out at 2.4 a second.
    #[test]
    fn explosion_birth_scales_x_y_by_the_first_z_by_the_second_speed_by_the_third() {
        let frag = [0.012, 0.08, 200.0];
        let (up, up_speed) = birth_motion(RADIAL_BIRTH, frag, 1.0, 0.0);
        assert_eq!(up, [0.0, 0.0, 0.08]);
        assert!((up_speed[2] - 16.0).abs() < 1e-4 && up_speed[0] == 0.0);
        let (side, side_speed) = birth_motion(RADIAL_BIRTH, frag, 0.5, 0.0);
        assert!((side[0] - 0.012).abs() < 1e-7 && side[2] == 0.0);
        assert!((side_speed[0] - 2.4).abs() < 1e-5);
    }

    #[test]
    fn applies_buoyancy_and_medium_drag_to_inherited_velocity() {
        let p = PointPhysics {
            flags: 0,
            particle_type_flags: 0,
            mass: 60.0,
            acceleration: [1.2, 3.2],
            drag: [200.0, 15000.0],
            radius: 2.0,
        };
        let dt = 1.0 / 30.0;
        let dry = point_velocity(p, [2.0, 1.0, 0.0], false, dt);
        let wet = point_velocity(p, [2.0, 1.0, 0.0], true, dt);
        assert!(dry[0] < 2.0 && dry[0] > 1.9);
        assert!(wet[0] < 2.0 && wet[0] > dry[0]);
        assert!(wet[2] > dry[2] && dry[2] > 0.0);
    }

    /// Gephyrophobia's `effects\point physics\cold smoke puff` (flags
    /// 0x10, mass 118.61335, air buoyancy 0.047619, air drag 350) on the
    /// plasma grenade's `smoke c generic` (radius 0.3..0.35, animation 1..1,
    /// 2..3 a second, life 0.4333). Halo 1 scales the mass by r^3 though
    /// flag 0x20 is clear: one tick takes 14.4% of the speed, and the smoke
    /// rises 0.44 units in its life (1.08 with the mass unscaled).
    #[test]
    fn scales_mass_by_radius_cubed_whatever_the_flags() {
        const GRAVITY: f32 = 0.0035651792 * 30.0 * 30.0;
        let p = PointPhysics {
            flags: 0x10,
            particle_type_flags: 0,
            mass: 118.61335,
            acceleration: [0.04761902 * GRAVITY, 0.998002 * GRAVITY],
            drag: [350.0, 17500.0],
            radius: 0.325,
        };
        let dt = 1.0 / 30.0;
        let v = point_velocity(p, [0.0, 0.0, 2.5], false, dt);
        assert!((v[2] - 2.14407).abs() < 1e-4, "{v:?}");
        let (mut v, mut rise) = ([0.0, 0.0, 2.5], 0.0);
        for _ in 0..13 {
            v = point_velocity(p, v, false, dt);
            rise += v[2] * dt;
        }
        assert!((rise - 0.4374).abs() < 1e-3, "{rise}");
        assert!(v[2] < 0.36, "{v:?}");
    }

    /// Gephyrophobia's `effects\point physics\vacuum particle` (flags
    /// 0x20, mass 0, buoyancy 1 in both media, no drag) on `plasma electric
    /// bolts`: flag 0x20 is no gravity, so the bolt keeps its speed.
    #[test]
    fn no_gravity_flag_drops_the_acceleration() {
        const GRAVITY: f32 = 0.0035651792 * 30.0 * 30.0;
        let p = PointPhysics {
            flags: NO_GRAVITY,
            particle_type_flags: 0,
            mass: 0.0,
            acceleration: [GRAVITY; 2],
            drag: [0.0; 2],
            radius: 0.4,
        };
        let v = [3.0, 0.0, 5.0];
        assert_eq!(point_velocity(p, v, false, 1.0 / 30.0), v);
        assert_eq!(point_velocity(p, v, true, 1.0 / 30.0), v);
        let buoyant = point_velocity(PointPhysics { flags: 0, ..p }, v, false, 1.0 / 30.0);
        assert!(buoyant[2] > v[2]);
    }

    /// A zero scaled mass with drag stops the point (0x000808ff); with no
    /// drag it keeps its speed.
    #[test]
    fn zero_mass_with_drag_stops() {
        let p = PointPhysics {
            flags: NO_GRAVITY,
            particle_type_flags: 0,
            mass: 0.0,
            acceleration: [0.0; 2],
            drag: [10.0; 2],
            radius: 0.0,
        };
        assert_eq!(point_velocity(p, [1.0, 2.0, 3.0], false, 0.1), [1.0, 2.0, 3.0]);
        let p = PointPhysics { radius: 1.0, mass: -MEDIUM_MASS[0], ..p };
        assert_eq!(point_velocity(p, [1.0, 2.0, 3.0], false, 0.1), [0.0; 3]);
    }

    /// Gephyrophobia's `plasma electric bolts` (radius 0.4, radius
    /// animation 1..1.5, lifespan 1, shown 1/30 s) on `vacuum particle`:
    /// the converter's third curve carries the end radius 0.4 * 1.016667,
    /// and the hook reads it beside the two native curves.
    #[test]
    fn reads_the_end_radius_curve_beside_the_native_two() {
        use h1_tags::attachment::end_radius_words;
        let mut m = fixture_memory();
        let (stage, params, data) = (0x0060_0000, 0x0060_0100, 0x0060_0200);
        let p = PointPhysics {
            flags: NO_GRAVITY,
            particle_type_flags: 0,
            mass: 0.0,
            acceleration: [0.0; 2],
            drag: [0.0; 2],
            radius: 0.4,
        };
        let end = 0.4 * (1.0 + 0.5 / 30.0);
        let [w0, w1] = p.to_words();
        for (i, words) in [w0, w1, end_radius_words(end)].into_iter().enumerate() {
            let (param, at) = (params + i as u32 * 0x14, data + i as u32 * 0x20);
            m.set_u32(param + 0xc, 0x1c).unwrap();
            m.set_u32(param + 0x10, at).unwrap();
            for (k, w) in words.into_iter().enumerate() {
                m.set_u32(at + 0xc + k as u32 * 4, w).unwrap();
            }
        }
        m.set_u32(stage, 1).unwrap();
        m.set_u32(stage + 8, params).unwrap();
        m.set_u32(stage + 4, 2).unwrap();
        assert_eq!(read_physics(&m, stage).unwrap(), Some((p, 0.4)));
        m.set_u32(stage + 4, 3).unwrap();
        assert_eq!(read_physics(&m, stage).unwrap(), Some((p, end)));
        assert!((radius_at(0.4, end, 0.5) - 0.403_333).abs() < 1e-6);
        m.set_u32(stage + 4, 4).unwrap();
        assert_eq!(read_physics(&m, stage).unwrap(), None);
    }

    /// `pphy` flag 0x8 keeps the wind's base whole and 0x10 damps it, as
    /// Halo 1 builds the flags (`0x00080766..0x00080784`); `cold smoke
    /// puff` has 0x10.
    #[test]
    fn wind_flags_and_velocity_follow_the_wind_function() {
        assert_eq!(wind_flags(0x10), 2);
        assert_eq!(wind_flags(0x8), 1);
        assert_eq!(wind_flags(0x18 | NO_GRAVITY), 3);
        let (base, noise) = ([2.0, 0.0, -1.0], [0.1, 0.0, 0.0]);
        let close = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6);
        assert!(close(wind_velocity(base, noise, 0.25, 0.5, 0), [1.6, 0.0, -0.75]));
        assert!(close(wind_velocity(base, noise, 0.25, 0.5, 1), [2.1, 0.0, -1.0]));
        assert!(close(wind_velocity(base, noise, 0.25, 0.5, 2), [0.8, 0.0, -0.375]));
        assert!(close(wind_velocity(base, noise, 0.25, 0.5, 3), [1.05, 0.0, -0.5]));
        // The slot is the whole part of 8 times the drifted axis, mod 64,
        // in the axis's row.
        assert_eq!(wind_noise_slot(0, 0.0, 1.0, 0), 8);
        assert_eq!(wind_noise_slot(0, 0.0, -2.5, 1), 64 + 20);
        assert_eq!(wind_noise_slot(30, 1.0, 0.0, 0), 24);
        assert_eq!(wind_noise_slot(0, 0.0, 8.75, 2), 128 + 6);
    }

    /// The wind of a cluster's state through guest memory: the noise row
    /// entries the point picks, scaled by a third of the tag's amount.
    #[test]
    fn reads_the_wind_state_tag_and_noise_rows() {
        let mut m = fixture_memory();
        let (structure, palette, tags, tag) = (0x0060_1000, 0x0060_2000, 0x0060_3000, 0x0060_4000);
        for (at, word) in [
            (STRUCTURE, structure),
            (structure + 0x88, palette),
            (palette + 0x50, 0xe100_0002),
            (TAG_DATA, tags),
            (tags + 2 * 16 + 8, tag),
        ] {
            m.set_u32(at, word).unwrap();
        }
        m.set_u16(WIND_COUNT, 1).unwrap();
        m.set_u8(WIND_STATES, 1).unwrap();
        m.set_f32(WIND_STATES + 0x10, 1.0).unwrap();
        m.set_f32(WIND_STATES + 0x14, 2.0).unwrap();
        m.set_f32(tag + 0x10, 0.25).unwrap();
        m.set_f32(tag + 0x18, 0.5).unwrap();
        m.set_f32(WIND_NOISE + 8 * 12, 3.0).unwrap();
        let v = wind_at(&m, 0, [1.0, 0.0, 0.0], 0).unwrap();
        assert!((v[0] - 1.75).abs() < 1e-6 && v[1] == 0.0 && v[2] == 0.0, "{v:?}");
        assert_eq!(wind_at(&m, 1, [1.0, 0.0, 0.0], 0).unwrap(), [0.0; 3]);
        assert_eq!(wind_at(&m, -1, [1.0, 0.0, 0.0], 0).unwrap(), [0.0; 3]);
    }

    /// `cold smoke puff` (mass 118.61335, air drag 350) at radius 0.325
    /// takes 14.4% of the way to the wind's velocity a tick, as it loses
    /// 14.4% of its own in still air.
    #[test]
    fn drag_pulls_toward_the_wind() {
        let p = PointPhysics {
            flags: NO_GRAVITY | 0x10,
            particle_type_flags: 0,
            mass: 118.61335,
            acceleration: [0.0; 2],
            drag: [350.0, 17500.0],
            radius: 0.325,
        };
        let dt = 1.0 / 30.0;
        let v = point_velocity_toward(p, [0.0; 3], false, dt, [5.0, 0.0, 0.0]);
        assert!((v[0] - 0.72058).abs() < 1e-4, "{v:?}");
        let still = point_velocity(p, [5.0, 0.0, 0.0], false, dt);
        assert!((still[0] - (5.0 - 0.72058)).abs() < 1e-4, "{still:?}");
        assert_eq!(point_velocity_toward(p, [5.0, 0.0, 0.0], false, dt, [0.0; 3]), still);
    }
}

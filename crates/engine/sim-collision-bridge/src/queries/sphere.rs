//! The sphere pretest `0x0011e5e0`, for every caller: the whole query's
//! object references, the instanced-geometry trace and the volume query.
//! The exit state (registers, spills, flags) does not depend on the caller;
//! the return goes to the word at ESP.
use crate::bsp::{Read, finish};
use crate::glue::add_flags;
use crate::preflight::{CollisionMemory, Outputs};
use sim_collision::queries::sphere::{Sphere, SphereOffset, Sweep};
use sim_collision::{Bail, CollisionWorld, Entry, GuestRead};
use runtime::{CpuAbi, GuestFault, TransferAbi};
use sim_core::det::{self, Fp};

const FRAME_BYTES: u32 = 12;

struct Plan {
    radius: u32,
    offset: SphereOffset,
    sweep: Option<([u32; 3], Sweep, u32)>,
    /// The MXCSR after the pretest's arithmetic.
    mxcsr: u32,
}

fn plan(c: &CpuAbi, g: &impl CollisionMemory) -> Result<Plan, Bail> {
    if !det::guest_env(c.mxcsr) || !det::host_fast_env() {
        return Err(Bail::Env);
    }
    let mem = Read(g, (0, 0));
    let sphere = Sphere {
        center: mem.vec3(c.eax)?,
        radius: mem.u32(c.esp.wrapping_add(4))?,
    };
    let mut fp = Fp::guest(c.mxcsr);
    let offset = sphere.offset_with(&mut fp, mem.vec3(c.ecx)?)?;
    let sweep = if offset.contains_start() {
        None
    } else {
        let delta = mem.vec3(c.edx)?;
        let sweep = offset.sweep_with(&mut fp, delta)?;
        // All three direction words are read before the original spills
        // them. The return address remains live after the spills.
        let frame = c.esp.checked_sub(FRAME_BYTES).ok_or(Bail::Fault)?;
        let target = if !g.trapped() && g.physical_range(frame, FRAME_BYTES + 4).is_some() {
            // One contiguous range proves the spills and return word
            // cannot alias. Only the spills need write permission.
            if !g.writable(frame, FRAME_BYTES) {
                return Err(Bail::Fault);
            }
            mem.u32(c.esp)?
        } else {
            Outputs::new(g, c.esp, FRAME_BYTES, [])?.target
        };
        Some((delta, sweep, target))
    };
    Ok(Plan {
        radius: sphere.radius,
        offset,
        sweep,
        mxcsr: fp.mxcsr().unwrap_or(c.mxcsr),
    })
}

fn xmm(c: &mut CpuAbi, index: usize, word: u32) {
    c.xmm[index] = u128::from(word).to_le_bytes();
}

/// Run the pretest, returning to the caller's return word.
pub fn object_sphere_pretest(
    c: &mut CpuAbi,
    g: &mut impl CollisionMemory,
    world: &CollisionWorld,
) -> Result<Option<TransferAbi>, GuestFault> {
    let planned = plan(c, g);
    world.record(Entry::ObjectSphere, &planned);
    let Ok(plan) = planned else { return Ok(None) };
    let target = match &plan.sweep {
        Some((_, _, target)) if !g.trapped() => *target,
        _ => g.u32(c.esp)?,
    };
    c.mxcsr = plan.mxcsr;

    let frame = c.esp.wrapping_sub(FRAME_BYTES);
    let [x, y, z] = plan.offset.relative;
    for (i, word) in [
        plan.radius,
        plan.offset.radius_squared,
        plan.offset.gap,
        x,
        y,
        z,
        0,
    ]
    .into_iter()
    .enumerate()
    {
        xmm(c, i, word);
    }
    if let Some(([dx, dy, dz], sweep, _)) = plan.sweep {
        g.set_u32(frame + 8, dz)?;
        g.set_u32(frame + 4, dy)?;
        g.set_u32(frame, dx)?;
        (c.eax, c.ecx, c.edx) = (dx, dy, dz);
        for (i, word) in [
            (0, sweep.projection),
            (1, dz),
            (4, dx),
            (5, dy),
            (7, sweep.x_product),
        ] {
            xmm(c, i, word);
        }
        c.eax = (c.eax & !0xff) | u32::from(sweep.hit());
        if let Some(q) = sweep.quadratic {
            xmm(c, 1, q.length_squared);
            xmm(c, 3, q.discriminant);
            xmm(c, 4, q.scaled_gap);
            if let Some(end) = q.end {
                xmm(c, 2, end.gap);
                if let Some(squared) = end.gap_squared {
                    xmm(c, 0, squared);
                    c.eax &= 0xff;
                }
            }
        }
    } else {
        c.eax = (c.eax & !0xff) | 1;
    }
    add_flags(c, frame, FRAME_BYTES);
    Ok(Some(finish(c, target, 4)))
}

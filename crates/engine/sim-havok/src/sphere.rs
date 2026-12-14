//! Sphere pair agent 0x2efe60. Its single cached contact is a half-word.
//! A new contact needs the manager's add before its ID can be stored.

use crate::convex::Full;
use crate::fp::Exact;
use crate::halo::{Fallback, Fpu, half, put_half, put_vec, put_word, vec, word};
use crate::jacobian::{Fx, Sse, above, below, splat};
use crate::mem::Journal;
use crate::solver::load;
use x87::Mode;

pub const COLLIDE: u32 = 0x002e_fe60;
const NO_ID: u16 = 0xffff;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Done,
    Add { point: u32 },
    Remove { id: u16 },
}

/// Compare the squared distance in the x87 register against the square
/// of (tolerance + radius B) + radius A. Equality separates the spheres.
pub fn collide(j: &mut Journal, fpu: Fpu, args: Full) -> Result<Action, Fallback> {
    if !fpu.masked() {
        return Err(Fallback::Float);
    }
    let x = Fx { mode: Mode::from_cw(fpu.control) };
    let mut sse = Sse { e: Exact::new(fpu.mxcsr) };
    let shape_b = word(j, args.b)?;
    let motion_b = word(j, args.b.wrapping_add(8))?;
    let motion_a = word(j, args.a.wrapping_add(8))?;
    let centre_a = vec(j, motion_a.wrapping_add(0x50))?;
    let tolerance = load(word(j, args.input.wrapping_add(8))?);
    let shape_a = word(j, args.a)?;
    let radius_b = load(word(j, shape_b.wrapping_add(0xc))?);
    let centre_b = vec(j, motion_b.wrapping_add(0x50))?;
    let delta = sse.sub(centre_a, centre_b);
    let radius_a = load(word(j, shape_a.wrapping_add(0xc))?);
    let bound = x.add(x.add(tolerance, radius_b), radius_a);
    let squares = sse.mul(delta, delta);
    let squared = load(sse.hsum(squares));
    if sse.e.trapped {
        return Err(Fallback::Float);
    }
    if !below(squared, x.mul(bound, bound)) {
        let id = half(j, args.agent.wrapping_add(0xc))?;
        return Ok(if id == NO_ID { Action::Done } else { Action::Remove { id } });
    }

    let array = word(j, args.collector)?;
    if word(j, array.wrapping_add(4))? == word(j, array.wrapping_add(8))? & 0x7fff_ffff {
        crate::array::expand(j, array, 48).ok_or(Fallback::Memory)?;
    }
    let count = word(j, array.wrapping_add(4))?;
    let point = word(j, array)?.wrapping_add(count.wrapping_mul(48));
    put_word(j, array.wrapping_add(4), count.wrapping_add(1))?;

    let radii = x.add(radius_b, radius_a);
    let (normal, distance) = if above(squared, load(word(j, 0x0045_dbd8)?)) {
        // Only the packed normal uses the spilled binary32 inverse.
        let inverse = x.div(load(word(j, 0x0045_dbc0)?), x87::sqrt(squared, x.mode).0);
        let normal = sse.mul(splat(x.st(inverse)), delta);
        (normal, x.sub(x.mul(inverse, squared), radii))
    } else {
        (vec(j, 0x0046_1ea0)?, radii.neg())
    };
    put_vec(j, point.wrapping_add(0x10), normal)?;
    let offset = x.add(x.mul(load(word(j, 0x0045_dbbc)?), distance), radius_b);
    let along = sse.mul(splat(x.st(offset)), normal);
    let position = sse.add(vec(j, motion_b.wrapping_add(0x50))?, along);
    if sse.e.trapped {
        return Err(Fallback::Float);
    }
    put_vec(j, point, position)?;
    put_word(j, point.wrapping_add(0xc), x.st(distance))?;
    let id = half(j, args.agent.wrapping_add(0xc))?;
    if id == NO_ID {
        Ok(Action::Add { point })
    } else {
        put_half(j, point.wrapping_add(0x20), id)?;
        Ok(Action::Done)
    }
}

/// 0x2effff. A rejected point still occupies its old bytes in the array.
pub fn added(j: &mut Journal, agent: u32, collector: u32, point: u32, id: u16) -> Result<(), Fallback> {
    put_half(j, agent.wrapping_add(0xc), id)?;
    if id != NO_ID {
        return put_half(j, point.wrapping_add(0x20), id);
    }
    let size = word(j, collector)?.wrapping_add(4);
    let count = word(j, size)?;
    put_word(j, size, count.wrapping_sub(1))
}

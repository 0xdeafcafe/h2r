//! The firing ray's hit distance for the headset's reticle
//! (docs/extensions/game/vr-head-look.md, "HUD in the headset"): each tick
//! the player unit's aim ray is cast through the collision entry the game
//! casts its shots through, and its distance goes to
//! `native_render::immersive::set_aim_distance`; a miss is infinity.
//!
//! **What retail casts.** The shot aim `0x001a4c00` (called by the barrel
//! fire `0x00104150`) casts its obstruction ray at `0x001a4ed7` through
//! entry J `0x001697c0` (`engine::sim_seats::aim::shot`, `obstruction`):
//! the start is the unit's sight point along the aim, the delta is the aim
//! direction times the float at [`RAY_SCALE`] (`0x0045dd60`), the flags
//! are the immediate the instruction at [`RAY_MASK`] (`0x001a4ece`) holds
//! (the loaded image owns it), and the ignored object is the unit's root
//! (the low word of its root handle) and none. The aim is the unit's
//! aiming vector (`unit +0x168`, [`guest_layout::Unit::AIM`]; the held
//! weapon's targeting ray `0x000cf3d0` follows it, docs/retail/live-gamestate-objects.md,
//! "Unit aim, held weapon"), the sight point is the unit eye
//! (`h1_hud_text::weapon::origin::eye`, `0x000cafc0`). We cast the same
//! ray with the same flags, scale and ignore, read-only
//! (`sim_collision::queries::abi::query::trace`, the planner the agent's
//! `collision.trace` runs): nothing is scattered or marked, so the
//! simulation does not see it.
//!
//! The decision for a cast the planner declines (a trap, a structure it
//! does not read) is a logged gap and the reticle's stub distance; it is
//! never a quiet infinity.

use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::view::objects;
use guest_layout::{DatumHandle, Unit};

/// The ray's reach: the float the shot aim multiplies the aim by.
pub const RAY_SCALE: u32 = 0x0045_dd60;
/// The immediate operand of the shot aim's collision call (flags).
pub const RAY_MASK: u32 = 0x001a_4ece;

/// One cast: the collision entry's start, delta, flags and ignore handles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray {
    pub start: [f32; 3],
    pub delta: [f32; 3],
    pub flags: u32,
    pub ignore: [u32; 2],
}

impl Ray {
    /// The cast of a unit at `start` aiming along `aim` (any length, not
    /// zero) with `scale` reach. `None` for an aim or reach that is not a
    /// finite, positive length.
    pub fn new(start: [f32; 3], aim: [f32; 3], scale: f32, flags: u32, root: u32) -> Option<Ray> {
        let len = aim.iter().map(|v| v * v).sum::<f32>().sqrt();
        if !(len.is_finite() && len > 1e-6 && scale.is_finite() && scale > 0.0 && start.iter().all(|v| v.is_finite())) {
            return None;
        }
        // The aiming vector is a unit vector in the game; normalised
        // here so the delta's length is the reach.
        Some(Ray { start, delta: aim.map(|v| v / len * scale), flags, ignore: [root & 0xffff, u32::MAX] })
    }

    pub fn length(&self) -> f32 {
        self.delta.iter().map(|v| v * v).sum::<f32>().sqrt()
    }
}

/// The reticle's distance for a cast's answer: the hit's fraction of the
/// ray's length, or infinity for a miss (`hit_type` 0).
pub fn reach(hit_type: u32, fraction: f32, length: f32) -> f32 {
    if hit_type == 0 || !fraction.is_finite() {
        return f32::INFINITY;
    }
    (fraction.clamp(0.0, 1.0) * length).max(f32::MIN_POSITIVE)
}

/// The root of the object `handle` names: its parent chain's end.
fn root(mem: &dyn GuestMemory, handle: DatumHandle) -> Result<DatumHandle, MemFault> {
    let mut at = handle;
    for _ in 0..8 {
        let Some((_, body)) = objects::get(mem, at)? else { break };
        match body.parent(mem)? {
            Some(parent) => at = parent,
            None => break,
        }
    }
    Ok(at)
}

/// The local `user`'s unit's firing ray, or `None` with no unit (dead,
/// between levels) or an aim that does not read.
pub fn ray(mem: &dyn GuestMemory, user: u32) -> Result<Option<Ray>, MemFault> {
    // The user's player-control record (`touch_glue::record`'s address).
    let base = mem.u32(crate::touch_glue::PLAYER_CONTROL)?;
    if base == 0 {
        return Ok(None);
    }
    let pc = base.wrapping_add(crate::touch_glue::PC_HEADER + crate::touch_glue::PC_STRIDE * user);
    let unit = DatumHandle(mem.u32(pc + crate::touch_glue::PC_UNIT)?);
    let Some((_, body)) = objects::get(mem, unit)? else { return Ok(None) };
    let Some(start) = crate::h1_hud_text::weapon::origin::eye(mem, unit)? else { return Ok(None) };
    let at = |axis: u32| mem.f32(body.addr + Unit::AIM.offset + 4 * axis);
    let aim = [at(0)?, at(1)?, at(2)?];
    let root = root(mem, unit)?;
    Ok(Ray::new(start, aim, mem.f32(RAY_SCALE)?, mem.u32(RAY_MASK)?, root.0))
}

/// A cast from `start` along `dir` (any length) with the firing ray's
/// reach, flags and ignore for local `user`'s unit: the hand ray hand aim
/// casts. `None` with no unit or a direction that is not a length.
pub fn ray_from(mem: &dyn GuestMemory, user: u32, start: [f32; 3], dir: [f32; 3]) -> Result<Option<Ray>, MemFault> {
    let base = mem.u32(crate::touch_glue::PLAYER_CONTROL)?;
    if base == 0 {
        return Ok(None);
    }
    let pc = base.wrapping_add(crate::touch_glue::PC_HEADER + crate::touch_glue::PC_STRIDE * user);
    let unit = DatumHandle(mem.u32(pc + crate::touch_glue::PC_UNIT)?);
    if objects::get(mem, unit)?.is_none() {
        return Ok(None);
    }
    let root = root(mem, unit)?;
    Ok(Ray::new(start, dir, mem.f32(RAY_SCALE)?, mem.u32(RAY_MASK)?, root.0))
}

/// The unit body's zoom level byte: `0xff` when the weapon is not zoomed,
/// 0 for the first zoom (`0xc6e51` writes the level the control asks for;
/// docs/game/notes/2026-11-26-bots-detail.md).
pub const UNIT_ZOOM_LEVEL: u32 = 0x241;

/// Whether the zoom level byte `level` is a zoom (0 or more as a signed byte).
pub fn is_zoomed(level: u8) -> bool {
    (level as i8) >= 0
}

/// Whether local `user`'s unit is zoomed: retail's zoom level, not the
/// camera's field of view (a narrower field-of-view row narrows it too).
pub fn zoomed(mem: &dyn GuestMemory, user: u32) -> Result<bool, MemFault> {
    let base = mem.u32(crate::touch_glue::PLAYER_CONTROL)?;
    if base == 0 {
        return Ok(false);
    }
    let pc = base.wrapping_add(crate::touch_glue::PC_HEADER + crate::touch_glue::PC_STRIDE * user);
    let unit = DatumHandle(mem.u32(pc + crate::touch_glue::PC_UNIT)?);
    let Some((_, body)) = objects::get(mem, unit)? else { return Ok(false) };
    Ok(is_zoomed(mem.u8(body.addr + UNIT_ZOOM_LEVEL)?))
}

/// Whether a cinematic is playing: the cinematic globals' byte `+5`, the
/// byte the game itself asks (`0x0013cb40`).
pub fn cinematic(mem: &dyn GuestMemory) -> Result<bool, MemFault> {
    use live_telemetry::layout;
    let globals = mem.u32(layout::CINEMATIC_GLOBALS_PTR)?;
    Ok(globals != 0 && mem.u8(globals + layout::CINEMATIC_IN_PROGRESS)? != 0)
}

/// The reticle's distance for local `user` now: `Some(infinity)` for a
/// miss, `None` when there is no ray or the planner declines it.
#[cfg(feature = "gpu")]
pub fn distance(mem: &mut runtime::ffi::MemoryGuard<'_>, user: u32) -> Option<f32> {
    if mem.has_trap() {
        return None;
    }
    let ray = ray(&**mem, user).ok().flatten()?;
    cast(mem, &ray)
}

/// The hit distance of `ray` (infinity for a miss), cast read-only through
/// the firing ray's collision entry; `None` when the planner declines it.
#[cfg(feature = "gpu")]
pub fn cast(mem: &mut runtime::ffi::MemoryGuard<'_>, ray: &Ray) -> Option<f32> {
    use std::sync::OnceLock;

    use sim_collision::queries::abi::query;
    use sim_collision::{CollisionWorld, EPOCH};

    // Its own world: probe decodes stay out of the simulation's map
    // budget and counters.
    static WORLD: OnceLock<CollisionWorld> = OnceLock::new();
    if mem.has_trap() {
        return None;
    }
    let world = WORLD.get_or_init(|| CollisionWorld::new(&EPOCH));
    match query::trace(&mut **mem, world, ray.start.map(f32::to_bits), ray.delta.map(f32::to_bits), ray.flags, ray.ignore) {
        Ok(hit) => Some(reach(hit.hit_type, f32::from_bits(hit.fraction), ray.length())),
        Err(why) => {
            logging::error_once!(target: "aim_hit", "a cast was declined ({}); the reticle stands at its stub distance", why.name());
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ray_is_the_aim_times_the_reach_from_the_eye() {
        let ray = Ray::new([1.0, 2.0, 3.0], [0.0, 2.0, 0.0], 50.0, 0x1234, 0x0003_0042).unwrap();
        assert_eq!(ray.start, [1.0, 2.0, 3.0]);
        assert_eq!(ray.delta, [0.0, 50.0, 0.0]);
        assert_eq!((ray.flags, ray.ignore), (0x1234, [0x42, u32::MAX]));
        assert!((ray.length() - 50.0).abs() < 1e-4);
    }

    #[test]
    fn an_aim_or_reach_that_is_not_a_length_casts_nothing() {
        assert_eq!(Ray::new([0.0; 3], [0.0; 3], 50.0, 0, 0), None);
        assert_eq!(Ray::new([0.0; 3], [f32::NAN, 0.0, 1.0], 50.0, 0, 0), None);
        assert_eq!(Ray::new([0.0; 3], [0.0, 0.0, 1.0], 0.0, 0, 0), None);
        assert_eq!(Ray::new([f32::INFINITY, 0.0, 0.0], [0.0, 0.0, 1.0], 5.0, 0, 0), None);
    }

    #[test]
    fn a_zoom_level_byte_is_a_zoom_from_zero_up() {
        assert!(!is_zoomed(0xff), "-1 is not zoomed");
        assert!(is_zoomed(0) && is_zoomed(1));
    }

    #[test]
    fn a_hit_is_its_fraction_of_the_ray_and_a_miss_is_infinity() {
        assert_eq!(reach(0, 1.0, 50.0), f32::INFINITY);
        assert_eq!(reach(0, 0.3, 50.0), f32::INFINITY);
        assert!((reach(1, 0.25, 50.0) - 12.5).abs() < 1e-5);
        assert!((reach(3, 1.0, 50.0) - 50.0).abs() < 1e-5);
        // A fraction that is not a number is a miss, and a hit at the eye
        // keeps the reticle in front of it.
        assert_eq!(reach(1, f32::NAN, 50.0), f32::INFINITY);
        assert!(reach(1, 0.0, 50.0) > 0.0);
    }
}

//! Where the headset's reticle stands (docs/extensions/game/vr-head-look.md,
//! "HUD in the headset"): each tick the shot the player's unit fires next
//! ([`shot`]: the unit's eye, the player control's facing, the shot-assist
//! bend) is cast through the collision entry the game casts its shots
//! through, and the landing point goes to
//! `native_render::immersive::set_aim_point`; a miss is the direction alone.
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
//! (`weapon_origin::eye`, `0x000cafc0`). We cast the same
//! ray with the same flags, scale and ignore, read-only
//! (`sim_collision::queries::abi::query::trace`, the planner the agent's
//! `collision.trace` runs): nothing is scattered or marked, so the
//! simulation does not see it.
//!
//! The decision for a cast the planner declines (a trap, a structure it
//! does not read) is a logged gap and the reticle's stub distance
//! ([`landing`]) along the same shot ray; it is never a quiet infinity.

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

    /// The same ray starting `by` world units along it, its reach that much
    /// shorter; `None` when that leaves no reach.
    pub fn past(&self, by: f32) -> Option<Ray> {
        let len = self.length();
        if !(len > by) {
            return None;
        }
        let k = by / len;
        Some(Ray {
            start: [0, 1, 2].map(|i| self.start[i] + self.delta[i] * k),
            delta: self.delta.map(|v| v * (1.0 - k)),
            ..*self
        })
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
    let Some(start) = crate::weapon_origin::eye(mem, unit)? else { return Ok(None) };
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

/// A unit vector for a facing: radians, +yaw turns left from +x, +pitch up.
/// The player control's `E+0x10/+0x14` are this pair, and the retail
/// camera and the unit's aim follow them.
pub fn facing_dir(yaw: f32, pitch: f32) -> [f32; 3] {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    [cp * cy, cp * sy, sp]
}

fn unit(v: [f32; 3]) -> Option<[f32; 3]> {
    let len = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    (len.is_finite() && len > 1e-6).then(|| v.map(|x| x / len))
}

/// The shot aim's blend (`0x1a4c00`, `sim_players::seats::aim::blend_shot`):
/// `dir * (1 - weight) + toward * weight`, normalised. The weight is the
/// shot assist's primary score; a weight of 0 (or a blend that cancels out)
/// leaves `dir`.
pub fn blend_toward(dir: [f32; 3], toward: [f32; 3], weight: f32) -> [f32; 3] {
    let w = if weight.is_finite() { weight.clamp(0.0, 1.0) } else { 0.0 };
    unit([0, 1, 2].map(|i| dir[i] * (1.0 - w) + toward[i] * w)).unwrap_or(dir)
}

/// The shot the local `user`'s unit fires at its next simulation step: from
/// the unit's eye (the shot's origin) along the player control's facing,
/// the direction the action carries into the unit's aim, bent toward the
/// shot-assist target by its score. The facing is read from the player
/// control, not from the unit's aiming vector (`+0x168`), which still holds
/// the previous step's until the action is applied. `assisted` is true when
/// a target bent the direction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub origin: [f32; 3],
    pub dir: [f32; 3],
    pub assisted: bool,
}

/// Where the shot assist's target stands (its eye, or its position), world
/// units: the candidate hand aim's soft snap leans toward. `None` when the
/// unit has no target or its score is 0.
pub fn assist_target(mem: &dyn GuestMemory, unit_handle: DatumHandle) -> Result<Option<[f32; 3]>, MemFault> {
    let Some((_, body)) = objects::get(mem, unit_handle)? else { return Ok(None) };
    let target = DatumHandle(mem.u32(body.addr + Unit::SHOT_ASSIST_TARGET.offset)?);
    let score = mem.f32(body.addr + Unit::SHOT_ASSIST_SCORE.offset)?;
    if target.0 == u32::MAX || target.0 == 0 || !score.is_finite() || score <= 0.0 {
        return Ok(None);
    }
    let Some((_, tbody)) = objects::get(mem, target)? else { return Ok(None) };
    Ok(Some(match crate::weapon_origin::eye(mem, target)? {
        Some(p) => p,
        None => tbody.position(mem)?,
    }))
}

pub fn shot(mem: &dyn GuestMemory, user: u32) -> Result<Option<Shot>, MemFault> {
    let base = mem.u32(crate::touch_glue::PLAYER_CONTROL)?;
    if base == 0 {
        return Ok(None);
    }
    let pc = base.wrapping_add(crate::touch_glue::PC_HEADER + crate::touch_glue::PC_STRIDE * user);
    let unit_handle = DatumHandle(mem.u32(pc + crate::touch_glue::PC_UNIT)?);
    let Some((_, body)) = objects::get(mem, unit_handle)? else { return Ok(None) };
    let Some(origin) = crate::weapon_origin::eye(mem, unit_handle)? else { return Ok(None) };
    let (yaw, pitch) = (mem.f32(pc + crate::touch_glue::PC_YAW)?, mem.f32(pc + crate::touch_glue::PC_PITCH)?);
    if !(yaw.is_finite() && pitch.is_finite()) {
        return Ok(None);
    }
    let dir = facing_dir(yaw, pitch);
    let target = DatumHandle(mem.u32(body.addr + Unit::SHOT_ASSIST_TARGET.offset)?);
    let score = mem.f32(body.addr + Unit::SHOT_ASSIST_SCORE.offset)?;
    if target.0 != u32::MAX && target.0 != 0 && score.is_finite() && score > 0.0 {
        if let Some((_, tbody)) = objects::get(mem, target)? {
            let at = match crate::weapon_origin::eye(mem, target)? {
                Some(p) => p,
                None => tbody.position(mem)?,
            };
            if let Some(to) = unit([0, 1, 2].map(|i| at[i] - origin[i])) {
                return Ok(Some(Shot { origin, dir: blend_toward(dir, to, score), assisted: true }));
            }
        }
    }
    Ok(Some(Shot { origin, dir, assisted: false }))
}

/// The left weapon's shot when dual wielding: the admitted controller aim
/// when the local offhand override is live, otherwise the retail shot aim,
/// from the left weapon object's own position. `None` with one weapon, no
/// unit, or a left weapon that does not read.
pub fn left_shot(mem: &dyn GuestMemory, user: u32) -> Result<Option<Shot>, MemFault> {
    let Some(right) = shot(mem, user)? else { return Ok(None) };
    let base = mem.u32(crate::touch_glue::PLAYER_CONTROL)?;
    let pc = base.wrapping_add(crate::touch_glue::PC_HEADER + crate::touch_glue::PC_STRIDE * user);
    let unit_handle = DatumHandle(mem.u32(pc + crate::touch_glue::PC_UNIT)?);
    let Some((_, body)) = objects::get(mem, unit_handle)? else { return Ok(None) };
    let slot = mem.u8(body.addr + Unit::LEFT_WEAPON_INDEX.offset)? as i8;
    let Some(weapon) = Unit::at(body.addr).weapon(mem, slot).ok().flatten() else { return Ok(None) };
    let Some((_, held)) = objects::get(mem, DatumHandle(weapon.0))? else { return Ok(None) };
    let Some(origin) = crate::weapon_origin::position(mem, held)? else { return Ok(None) };
    let dir = sim_bridge::sim_weapon_fire::offhand_aim_for(unit_handle.0, weapon.0);
    Ok(Some(match dir {
        Some(dir) => Shot { origin, dir, assisted: false },
        None => left_of(right, origin),
    }))
}

/// The left weapon's shot from the right's aim and the left weapon's `origin`.
pub fn left_of(right: Shot, origin: [f32; 3]) -> Shot {
    Shot { origin, ..right }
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

/// Where local `user`'s next shot lands, for the reticle: the [`shot`]
/// cast read-only through the firing ray's collision entry. `None` when
/// there is no unit or the planner declines the cast.
#[cfg(feature = "gpu")]
pub fn point(mem: &mut runtime::ffi::MemoryGuard<'_>, user: u32) -> Option<native_render::immersive::AimPoint> {
    if mem.has_trap() {
        return None;
    }
    let shot = shot(&**mem, user).ok().flatten()?;
    let ray = ray_from(&**mem, user, shot.origin, shot.dir).ok().flatten()?;
    Some(native_render::immersive::AimPoint { origin: shot.origin, dir: unit(shot.dir)?, distance: landing(cast(mem, &ray)) })
}

/// Where the left weapon's shot lands ([`left_shot`] cast as [`point`]
/// casts); `None` with one weapon.
#[cfg(feature = "gpu")]
pub fn left_point(mem: &mut runtime::ffi::MemoryGuard<'_>, user: u32) -> Option<native_render::immersive::AimPoint> {
    if mem.has_trap() {
        return None;
    }
    let shot = left_shot(&**mem, user).ok().flatten()?;
    let ray = ray_from(&**mem, user, shot.origin, shot.dir).ok().flatten()?;
    Some(native_render::immersive::AimPoint { origin: shot.origin, dir: unit(shot.dir)?, distance: landing(cast(mem, &ray)) })
}

/// The reticle's distance along the shot's own ray: the cast's hit (infinity
/// for a miss), or `hud.aim_stub` when the planner declined the cast. Either
/// way the point is on the ray the sim fires along, from the shot's origin, so
/// each eye sees it with the parallax of that ray's point at that range, and
/// never on the retail camera's ray.
pub fn landing(cast: Option<f32>) -> f32 {
    cast.unwrap_or_else(|| frame_types::vr_tuning::get().hud.aim_stub)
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
    let mut trace = |r: &Ray| match query::trace(&mut **mem, world, r.start.map(f32::to_bits), r.delta.map(f32::to_bits), r.flags, r.ignore) {
        Ok(hit) => Some(reach(hit.hit_type, f32::from_bits(hit.fraction), r.length())),
        Err(why) => {
            logging::error_once!(target: "aim_hit", "a cast was declined ({}); the reticle stands at its stub distance", why.name());
            None
        }
    };
    let d = trace(ray)?;
    // A hit this close is the unit's own held weapon, which the cast does
    // not ignore and which sways in and out of the ray: cast again from
    // past it (seen with vr.rig: one held ray alternating 0.03 and 9.35).
    match ray.past(NEAR) {
        Some(on) if d < NEAR => trace(&on).map(|e| NEAR + e),
        _ => Some(d),
    }
}

/// Hits nearer than this, world units (0.25, about 0.76 m), are taken as
/// the unit's own weapon and cast past ([`cast`]).
pub const NEAR: f32 = 0.25;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_declined_cast_stands_the_reticle_at_the_stub_and_a_cast_at_its_own_distance() {
        let stub = frame_types::vr_tuning::get().hud.aim_stub;
        assert_eq!(landing(None), stub);
        assert_eq!(landing(Some(12.5)), 12.5);
        assert_eq!(landing(Some(f32::INFINITY)), f32::INFINITY, "a miss is the direction alone");
    }

    #[test]
    fn a_ray_past_a_near_hit_starts_further_on_and_reaches_the_same_end() {
        let r = Ray::new([0.0; 3], [1.0, 0.0, 0.0], 10.0, 0, 7).unwrap();
        let p = r.past(NEAR).unwrap();
        assert_eq!(p.start, [NEAR, 0.0, 0.0]);
        assert!((p.length() - (10.0 - NEAR)).abs() < 1e-5);
        assert_eq!(p.ignore, r.ignore);
        assert!(Ray::new([0.0; 3], [1.0, 0.0, 0.0], 0.1, 0, 7).unwrap().past(NEAR).is_none());
    }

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

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-5)
    }

    #[test]
    fn the_facing_hand_aim_writes_is_the_direction_the_reticle_casts() {
        // Hand aim writes `angles(eye, point)` into the player control; the
        // reticle reads the facing back as the shot's direction, so the eye
        // ray passes through the point hand aim chose.
        let eye = [10.0, -4.0, 1.5];
        for point in [[30.0, -4.0, 1.5], [2.0, 20.0, 9.0], [-5.0, -30.0, -2.0], [10.0, -4.0, 40.0]] {
            let (yaw, pitch) = input::hand_aim::angles(eye, point);
            let want = unit([0, 1, 2].map(|i| point[i] - eye[i])).unwrap();
            assert!(near(facing_dir(yaw, pitch), want), "{point:?}");
        }
    }

    #[test]
    fn the_assisted_direction_is_the_shot_aims_linear_blend() {
        let (dir, to) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        assert!(near(blend_toward(dir, to, 0.0), dir), "no score, no bend");
        assert!(near(blend_toward(dir, to, 1.0), to), "a full score aims at the target");
        let half = std::f32::consts::FRAC_1_SQRT_2;
        assert!(near(blend_toward(dir, to, 0.5), [half, half, 0.0]));
        // Out-of-range and non-numeric scores clamp or are ignored; a blend
        // that cancels out keeps the aim.
        assert!(near(blend_toward(dir, to, 7.0), to));
        assert!(near(blend_toward(dir, to, f32::NAN), dir));
        assert!(near(blend_toward(dir, [-1.0, 0.0, 0.0], 0.5), dir));
        // The bend moves the aim toward the target and never past it.
        let bent = blend_toward(dir, to, 0.3);
        assert!(bent[1] > 0.0 && bent[1] < blend_toward(dir, to, 0.6)[1]);
    }

    #[test]
    fn the_left_shot_aims_as_the_right_from_the_left_weapon() {
        let right = Shot { origin: [1.0, 2.0, 3.0], dir: [0.0, 1.0, 0.0], assisted: true };
        let left = left_of(right, [1.0, 2.2, 2.8]);
        assert_eq!((left.dir, left.assisted), (right.dir, true));
        assert_eq!(left.origin, [1.0, 2.2, 2.8]);
        assert_ne!(left, right, "its own origin, so its own landing point");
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

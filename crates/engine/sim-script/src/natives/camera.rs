//! The camera and what it sees: the PVS override, the texture camera, the
//! camera clock, the far clip and the bloom override (builtins at
//! `0x2a2f50`, `0x2a8b80`, `0x2a8bd0`, `0x2a8dc0`, `0x2a8e70`, `0x2ab400`,
//! `0x2ac620`, and the near clip `0x2ab3b0`). Each body is checked against its evaluator's disassembly
//! (`h2 disasm`).
use super::{Body, Host, HostResult, NONE, Spec, VOID, handle};
use hs::vm::{Cell, fistp};

/// The 30.0 `camera_time` scales the clock by (`[0x0045dcfc]`).
const CAMERA_TIME_SCALE: f32 = 30.0;

/// Camera state the builtins reach.
pub trait CameraHost {
    /// Enable first person (mode 4) on the given unit.
    fn camera_first_person(&mut self, unit: u32) -> HostResult<()>;
    /// The camera clock's tick count (`[[0x00510c6c] + 0x14]`).
    fn camera_clock(&mut self) -> HostResult<i32>;
    /// The seconds in a game tick (`[[0x00510c54] + 4]`), bits.
    fn tick_seconds(&mut self) -> HostResult<u32>;
    /// Hold the PVS on `object` (game globals `+0x11fc`, the enable short
    /// `+0x11fa` set to 1).
    fn set_pvs_object(&mut self, object: u32) -> HostResult<()>;
    /// Release the PVS hold (the enable short 0).
    fn clear_pvs(&mut self) -> HostResult<()>;
    /// Reset the texture camera: its 48-byte block (`0x004b9970`) zeroed
    /// with the first word -1, and its enable byte (`0x005093fc`) cleared.
    fn texture_camera_off(&mut self) -> HostResult<()>;
    /// Whether the camera settings exist (`[0x005093e0]` is not null).
    fn has_camera_settings(&mut self) -> HostResult<bool>;
    /// The far clip distance (settings `+0x194`), bits.
    fn set_far_clip(&mut self, bits: u32) -> HostResult<()>;
    /// The near clip distance (settings `+0x190`), bits.
    fn set_near_clip(&mut self, bits: u32) -> HostResult<()>;
    /// Reset the camera settings (`[0x005093e0]`, nothing without it): its
    /// `0x3fc` bytes zeroed, then 1.0 at `+0x180`, `+0x184`, `+0x188`,
    /// `+0x18c` and `+0x3f8`, and 0.0 at `+0x190`.
    fn reset_camera_settings(&mut self) -> HostResult<()>;
    /// The camera clock block's words `+4`..`+0x14` (`[0x00510c6c]`) zeroed.
    fn clear_camera_clock_words(&mut self) -> HostResult<()>;
    /// The bloom override's enable byte (`[[0x005093e4]]`).
    fn set_bloom_override(&mut self, enabled: u8) -> HostResult<()>;
}

pub const SPECS: &[Spec] = &[
    Spec::new(0x002a_8b80, "camera_set_first_person", camera_set_first_person),
    Spec::new(0x002a_8bd0, "camera_time", camera_time as Body),
    Spec::new(0x002a_8dc0, "pvs_set_object", pvs_set_object),
    Spec::new(0x002a_8e70, "pvs_clear", pvs_clear),
    Spec::new(0x002a_2f50, "texture_camera_off", texture_camera_off),
    Spec::new(0x002a_b400, "cinematic_set_far_clip_distance", set_far_clip_distance),
    Spec::new(0x002a_b3b0, "cinematic_set_near_clip_distance", set_near_clip_distance),
    Spec::new(0x002a_c620, "rasterizer_bloom_override", bloom_override),
];

/// `0x2a8bab` leaves the current view alone when the script has no unit.
fn camera_set_first_person(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let unit = handle(args, 0);
    if unit != NONE {
        h.camera_first_person(unit)?;
    }
    Ok(VOID)
}

/// `0x002a8bd0` (`camera_time`): the clock times the tick length times 30,
/// each product rounded to a single, then `fistp` (nearest, ties to even)
/// and the low short.
fn camera_time(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    let ticks = h.camera_clock()? as f32;
    let seconds = f32::from_bits(h.tick_seconds()?);
    let scaled = (ticks * seconds) * CAMERA_TIME_SCALE;
    Ok(Cell(u32::from(fistp(scaled) as u16)))
}

/// `0x002a8dc0` (`pvs_set_object`): none releases the hold.
fn pvs_set_object(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    match handle(args, 0) {
        NONE => h.clear_pvs()?,
        object => h.set_pvs_object(object)?,
    }
    Ok(VOID)
}

/// `0x002a8e70` (`pvs_clear`).
fn pvs_clear(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    h.clear_pvs()?;
    Ok(VOID)
}

/// `0x002a2f50` (`texture_camera_off`).
fn texture_camera_off(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    h.texture_camera_off()?;
    Ok(VOID)
}

/// `0x002ab400` (`cinematic_set_far_clip_distance`): nothing without
/// camera settings.
fn set_far_clip_distance(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    if h.has_camera_settings()? {
        h.set_far_clip(args[0].0)?;
    }
    Ok(VOID)
}

/// `0x002ab3b0` (`cinematic_set_near_clip_distance`): the argument stored
/// at settings `+0x190`; nothing without camera settings.
fn set_near_clip_distance(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    if h.has_camera_settings()? {
        h.set_near_clip(args[0].0)?;
    }
    Ok(VOID)
}

/// `0x002ac620` (`rasterizer_bloom_override`).
fn bloom_override(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    h.set_bloom_override(args[0].0 as u8)?;
    Ok(VOID)
}

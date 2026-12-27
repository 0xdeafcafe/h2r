//! Cinematic state: the skip flag, the letterbox, the outro (builtins at
//! `0x2a9780`, `0x2a97a0`, `0x2a9810`, `0x2ac3e0`). Each body is checked
//! against its evaluator's disassembly (`h2 disasm`).
//!
//! `cinematic_start` (`0x2a9740`) and `cinematic_stop` (`0x2a9760`) are
//! one call each of `0x0013bff0` and `0x0013ca80`, the cinematic system's
//! entry and exit; both run here, over the area host traits.
use super::{Body, Host, HostResult, NONE, Spec, VOID};
use hs::vm::{Cell, fistp};

/// The object type bit of a projectile (type 5).
const PROJECTILES: u32 = 1 << 5;
/// The game globals state byte (`+0xc`) value for which the projectile
/// sweep is skipped.
const SKIP_PROJECTILE_SWEEP: u8 = 4;

/// One side of a depth-of-field transition. A negative duration keeps the
/// current blend for that side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlurTransition {
    pub from: f32,
    pub to: f32,
    pub seconds: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlurSide {
    Near,
    Far,
}

/// Cinematic state and screen effects.
pub trait CinematicHost {
    fn title_index(&mut self, slot: u8) -> HostResult<i16>;
    fn set_title_index(&mut self, slot: u8, title: i16) -> HostResult<()>;
    fn set_title_elapsed(&mut self, slot: u8, ticks: i16) -> HostResult<()>;
    fn frame_time(&mut self) -> HostResult<f64>;
    fn set_focus(&mut self, focus: f32) -> HostResult<()>;
    fn set_blur(&mut self, side: BlurSide, from: f32, to: f32, start: f32, end: f32) -> HostResult<()>;
    fn bitmap_type(&mut self, bitmap: u32) -> HostResult<u16>;
    fn bitmap_count(&mut self, bitmap: u32) -> HostResult<i32>;
    fn set_environment_map_bitmap(&mut self, bitmap: u32) -> HostResult<()>;
    /// Mark the unit's first live playback for the recording phase to finish.
    fn kill_recording(&mut self, unit: u32) -> HostResult<()>;
    /// The skip byte (`+6`).
    fn set_skip(&mut self, skipping: bool) -> HostResult<()>;
    /// The letterbox in one step: the shown byte (`+4`) as given, and the
    /// amount (`+0`, bits).
    fn set_letterbox_immediate(&mut self, shown: u8, amount: u32) -> HostResult<()>;
    /// The outro byte (`+0x22`) set.
    fn start_outro(&mut self) -> HostResult<()>;
    /// The in-cinematic byte (`+5`).
    fn set_in_cinematic(&mut self, on: bool) -> HostResult<()>;
    /// The game globals' cinematic byte (`[0x004e6948] + 0x11f8`).
    fn set_game_cinematic(&mut self, on: bool) -> HostResult<()>;
    /// `0x0013b306(target, seconds)` (`hud_cinematic_fade`): the HUD fade
    /// block (`[0x00510c4c]`): with `seconds` equal to 0.0 the words `+0x1d8`
    /// and `+0x1dc` are `target` and the step `+0x1e0` is 0.0. Otherwise
    /// `+0x1dc` is `target` and the step is `(target - [+0x1d8]) / n`, with
    /// `n` the seconds in ticks (`0x001469f0`) but at least 1. Reals as bits.
    fn hud_fade(&mut self, target: u32, seconds: u32) -> HostResult<()>;
    /// The render state record's first byte (`[[0x0050934c]]`).
    fn set_render_cinematic(&mut self, on: bool) -> HostResult<()>;
}

/// Start elapsed time below zero for a delayed title. A full queue
/// leaves the clock untouched, even for an immediate title.
pub(super) fn queue_title(h: &mut dyn Host, title: i16, delay: f32) -> HostResult<()> {
    for slot in 0..4 {
        if h.title_index(slot)? == -1 {
            h.set_title_index(slot, title)?;
            let ticks = fistp(f32::from(h.ticks_per_second()?) * delay);
            return h.set_title_elapsed(slot, ticks.wrapping_neg() as i16);
        }
    }
    Ok(())
}

pub(super) fn set_depth_of_field(
    h: &mut dyn Host,
    focus: f32,
    near: BlurTransition,
    far: BlurTransition,
) -> HostResult<()> {
    if !h.has_camera_settings()? {
        return Ok(());
    }
    // Preserve negative zero and unordered focus values.
    h.set_focus(if focus < 0.0 { 0.0 } else { focus })?;
    for (side, blend) in [(BlurSide::Near, near), (BlurSide::Far, far)] {
        if blend.seconds >= 0.0 {
            // Each side samples the clock separately. Add before rounding.
            let start = h.frame_time()?;
            let end = start + f64::from(blend.seconds);
            h.set_blur(side, blend.from, blend.to, start as f32, end as f32)?;
        }
    }
    Ok(())
}

/// Only a nonempty cube map replaces the current bitmap.
pub(super) fn select_environment_map(h: &mut dyn Host, bitmap: u32) -> HostResult<()> {
    const CUBE_MAP: u16 = 2;
    if h.has_camera_settings()? && bitmap != NONE && h.bitmap_type(bitmap)? == CUBE_MAP && h.bitmap_count(bitmap)? > 0 {
        h.set_environment_map_bitmap(bitmap)?;
    }
    Ok(())
}

/// 1.0 (`[0x0045dbc0]`), the full letterbox.
const LETTERBOX_FULL: u32 = 0x3f80_0000;

pub const SPECS: &[Spec] = &[
    Spec::new(0x002a_2e00, "recording_kill", recording_kill),
    Spec::new(0x002a_9740, "cinematic_start", start as Body),
    Spec::new(0x002a_9760, "cinematic_stop", stop),
    Spec::new(0x002a_9780, "cinematic_skip_start_internal", skip_start as Body),
    Spec::new(0x002a_97a0, "cinematic_skip_stop_internal", skip_stop),
    Spec::new(0x002a_9810, "cinematic_show_letterbox_immediate", show_letterbox_immediate),
    Spec::new(0x002a_c3e0, "cinematic_outro_start", outro_start),
    Spec::new(0x002a_a590, "hud_cinematic_fade", hud_fade),
];

/// `0x2a2e00`: pass the whole unit datum to the playback lookup, return void
/// whether or not a recording matched.
fn recording_kill(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    h.kill_recording(args[0].0)?;
    Ok(VOID)
}

/// `0x002a9780` (`cinematic_skip_start_internal`).
fn skip_start(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    h.set_skip(true)?;
    Ok(VOID)
}

/// `0x002a97a0` (`cinematic_skip_stop_internal`).
fn skip_stop(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    h.set_skip(false)?;
    Ok(VOID)
}

/// `0x002a9810` (`cinematic_show_letterbox_immediate`): the argument byte
/// is stored as it is; the amount is 1.0 for a nonzero byte, else 0.
fn show_letterbox_immediate(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let shown = args[0].0 as u8;
    h.set_letterbox_immediate(shown, if shown != 0 { LETTERBOX_FULL } else { 0 })?;
    Ok(VOID)
}

/// `0x002aa590` (`hud_cinematic_fade`): the two reals to `0x0013b306`.
fn hud_fade(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    h.hud_fade(args[0].0, args[1].0)?;
    Ok(VOID)
}

/// `0x002ac3e0` (`cinematic_outro_start`).
fn outro_start(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    h.start_outro()?;
    Ok(VOID)
}

/// `0x002a9740` (`cinematic_start`, `0x0013bff0`): the scene's two cinematic
/// bytes, the player input off, the AI dialogue off, the cinematic block's
/// shown and in-cinematic bytes, every live projectile deleted (`0x000f8190`),
/// then the render record's byte, the game globals' byte, the ambience
/// details on and the lightmap shadows off.
fn start(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    h.set_scene_byte(0x81, 1)?;
    h.set_scene_byte(0x80, 1)?;
    h.set_input_disabled(1)?;
    h.set_dialogue_enabled(0)?;
    h.set_letterbox_shown(1)?;
    h.set_in_cinematic(true)?;
    delete_projectiles(h)?;
    h.set_render_cinematic(true)?;
    h.set_game_cinematic(true)?;
    h.set_ambience_details(1)?;
    h.set_lightmap_shadows(0)?;
    Ok(VOID)
}

/// `0x000f8190`: unless the game globals' byte `+0xc` is 4, walk the
/// objects of type projectile (the iterator `0x000baeb0`, mask `1 << 5`, no
/// required flags, from index 0) and delete each (`0x000b8540`).
fn delete_projectiles(h: &mut dyn Host) -> HostResult<()> {
    if h.game_state_byte()? == SKIP_PROJECTILE_SWEEP {
        return Ok(());
    }
    let mut cursor = 0;
    while let Some((object, next)) = h.object_next(PROJECTILES, cursor)? {
        h.delete_object(object)?;
        cursor = next;
    }
    Ok(())
}

/// `0x002a9760` (`cinematic_stop`, `0x0013ca80`): the scene bytes, the game
/// globals' byte, the shown byte, the player input and the in-cinematic
/// byte cleared and the AI dialogue back on; the camera settings reset, the
/// render record's byte cleared, the camera clock's four words zeroed and
/// the lightmap shadows off.
fn stop(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    h.set_scene_byte(0x81, 0)?;
    h.set_scene_byte(0x80, 0)?;
    h.set_game_cinematic(false)?;
    h.set_letterbox_shown(0)?;
    h.set_input_disabled(0)?;
    h.set_dialogue_enabled(1)?;
    h.set_in_cinematic(false)?;
    h.reset_camera_settings()?;
    h.set_render_cinematic(false)?;
    h.clear_camera_clock_words()?;
    h.set_lightmap_shadows(0)?;
    Ok(VOID)
}

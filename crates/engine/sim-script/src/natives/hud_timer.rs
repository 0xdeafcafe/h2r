//! The scenario HUD countdown. It stores simulation ticks in a signed
//! short, but scripts read ticks at 30 Hz. See the retail evaluators below.
use super::{Host, HostResult, Spec, VOID};
use hs::vm::{Cell, fistp};

/// Clock fields in the shared HUD record. The display and scripts use
/// the same start tick even after pausing and resuming.
#[derive(Clone, Copy, Debug, Default)]
pub struct Clock {
    pub started: i32,
    pub duration: i16,
    pub corner: i16,
    pub paused: u8,
    pub shown: u8,
}

pub trait HudTimerHost {
    fn hud_clock(&mut self) -> HostResult<Clock>;
    /// Show and unpause the countdown. Keep its offsets and warning time.
    fn start_hud_timer(&mut self, started: i32, duration: i16, corner: i16) -> HostResult<()>;
    fn set_hud_timer_warning(&mut self, ticks: i16) -> HostResult<()>;
    fn set_hud_timer_position(&mut self, x: i16, y: i16, corner: i16) -> HostResult<()>;
    fn show_hud_timer(&mut self, shown: u8) -> HostResult<()>;
    fn pause_hud_timer(&mut self, paused: u8, duration: Option<i16>) -> HostResult<()>;
}

pub const SPECS: &[Spec] = &[
    Spec::new(0x002a_aee0, "hud_set_timer_time", start),
    Spec::new(0x002a_af30, "hud_set_timer_warning_time", warning),
    Spec::new(0x002a_af90, "hud_set_timer_position", position),
    Spec::new(0x002a_b010, "show_hud_timer", show),
    Spec::new(0x002a_b060, "pause_hud_timer", pause),
    Spec::new(0x002a_b0a0, "hud_get_timer_ticks", ticks),
];

fn duration(args: &[Cell], rate: i16) -> i16 {
    (args[0].0 as i16)
        .wrapping_mul(60)
        .wrapping_add(args[1].0 as i16)
        .wrapping_mul(rate)
}

/// `0x2aaee0` calls `0x24c8e2`, which also clamps the existing corner.
fn start(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let duration = duration(args, h.ticks_per_second()?);
    let started = h.game_time()?;
    let corner = h.hud_clock()?.corner.clamp(0, 4);
    h.start_hud_timer(started, duration, corner)?;
    Ok(VOID)
}

fn warning(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let duration = duration(args, h.ticks_per_second()?);
    h.set_hud_timer_warning(duration)?;
    Ok(VOID)
}

fn position(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    h.set_hud_timer_position(args[0].0 as i16, args[1].0 as i16, (args[2].0 as i16).clamp(0, 4))?;
    Ok(VOID)
}

fn show(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    h.show_hud_timer(args[0].0 as u8)?;
    Ok(VOID)
}

/// `0x2ab060` calls `0x24c93f`. Each request adjusts a positive duration
/// relative to the original start tick, even for repeated pause requests.
fn pause(h: &mut dyn Host, args: &[Cell]) -> HostResult<Cell> {
    let paused = args[0].0 as u8;
    let clock = h.hud_clock()?;
    let duration = if clock.duration > 0 {
        let elapsed = h.game_time()?.wrapping_sub(clock.started) as i16;
        Some(if paused != 0 {
            clock.duration.wrapping_sub(elapsed)
        } else {
            clock.duration.wrapping_add(elapsed)
        })
    } else {
        None
    };
    h.pause_hud_timer(paused, duration)?;
    Ok(VOID)
}

/// `0x2ab0a0` preserves -1 both as the unset duration and as an elapsed
/// result. Otherwise two single-precision products precede the x87 round.
fn ticks(h: &mut dyn Host, _: &[Cell]) -> HostResult<Cell> {
    let clock = h.hud_clock()?;
    let remaining = if clock.shown == 0 {
        0
    } else if clock.duration == -1 || clock.paused != 0 {
        clock.duration
    } else {
        clock
            .duration
            .wrapping_sub(h.game_time()?.wrapping_sub(clock.started) as i16)
    };
    let value = if remaining == -1 {
        u16::MAX
    } else {
        let seconds = f32::from_bits(h.tick_seconds()?);
        fistp((f32::from(remaining) * seconds) * 30.0) as u16
    };
    Ok(Cell(u32::from(value)))
}

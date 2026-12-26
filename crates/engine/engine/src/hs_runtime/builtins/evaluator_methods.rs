//! Retail evaluators with their leaves folded in, for the builtins
//! `sim_script::natives` has no body for: the scenario interpolators and the
//! commands over engine state. Each follows its guest
//! instructions over guest memory and makes no guest call.
//!
//! An interpolator is one of the scenario's functions (`+0x3c0`, `0x18` bytes
//! each, the name's string id first). Its runtime state is at
//! `[0x004e6740] + 4 + 32 index`: the current input, the two ends `+4` and
//! `+8`, the current, begin and end times `+0xc`, `+0x10` and `+0x14`, the
//! rate `+0x18` and the flags `+0x1c` (1 running, 2 smooth). The dword at
//! `[0x004e6740]` is the name last looked up.

mod controls;

use super::Outcome;
use crate::light_constants::{Error, Sse, X87};
use crate::screen_effects::{
    FUNCTION_SIZE, FUNCTION_STATE, SCENARIO, SCENARIO_FUNCTIONS, STATE_SIZE, value_at,
};
use guest_layout::memory::{GuestMemory, MemFault};
use hs::vm::{Cell, EngineCall};

/// The guest's floating point state: every exception masked, and x87 at
/// 53-bit precision.
const MXCSR: u32 = 0x1f80;
const CONTROL: u16 = 0x027f;

const RUNNING: u8 = 1;
const SMOOTH: u8 = 2;

/// 1.0 as the blend subtracts from it.
const UNIT: u32 = 0x3f80_0000;

/// The float arithmetic below goes through the guest's SSE, so a NaN keeps
/// the sign and payload retail gives it on any host.
fn sse() -> Sse {
    Sse { mxcsr: MXCSR }
}

/// The time globals: the initialised byte, the tick length `+4`, the tick `+8`.
const TIME: u32 = 0x0051_0c54;
const SCREEN_EFFECTS: u32 = 0x0050_93e0;
const BLOOM_OVERRIDE: u32 = 0x0050_93e4;
const INPUT_FEEDBACK_SUPPRESSED: u32 = 0x004e_61ba;
const GHOST_EFFECTS: u32 = 0x0051_07ee;
/// Two bytes: the dynamic reflection state.
const DYNAMIC_REFLECT: u32 = 0x004b_72b0;
/// The float 1.0 in the image, read by the tick-rate and screen-effect commands.
const ONE: u32 = 0x0045_dbc0;

type Body = fn(&mut dyn GuestMemory, &[Cell]) -> Result<Cell, MemFault>;

/// Every evaluator here, in address order.
#[rustfmt::skip]
const METHODS: &[(u32, &str, Body)] = &[
    (0x002a_2ad0, "physics_constants_reset", physics_constants_reset),
    (0x002a_68d0, "cs_number_queued", controls::number_queued),
    (0x002a_95f0, "game_time_set_rate_scale", controls::set_rate_scale),
    (0x002a_a430, "scripted_game_sound_player_effects_set_global_effect_scale", controls::set_effect_scale),
    (0x002a_a6a0, "scripted_show_hud_messages", controls::show_hud_messages),
    (0x002a_a8b0, "player_training_activate_crouch", controls::activate_crouch),
    (0x002a_b140, "rasterizer_script_screen_effect_set_value", controls::screen_value),
    (0x002a_b2f0, "rasterizer_screen_effect_set_crossfade2", controls::crossfade),
    (0x002a_b450, "rasterizer_set_cinematic_environment_map_attenuation", controls::attenuation),
    (0x002a_b520, "rasterizer_reset_cinematic_environment_map_bitmap", reset_environment_map_bitmap),
    (0x002a_b540, "rasterizer_set_cinematic_environment_map_tint", controls::tint),
    (0x002a_b600, "rasterizer_reset_cinematic_environment_map_tint", reset_environment_map_tint),
    (0x002a_b670, "rasterizer_dynamic_reflect_set_state", dynamic_reflect_set_state),
    (0x002a_b880, "input_feedback_suppress", input_feedback_suppress),
    (0x002a_ba10, "hs_interpolator_start_smooth", start_smooth),
    (0x002a_ba60, "hs_interpolator_stop", stop),
    (0x002a_bac0, "hs_interpolator_restart", restart),
    (0x002a_bb00, "hs_interpolator_is_active", activity),
    (0x002a_bb50, "hs_interpolator_set_current_value", set_current_value),
    (0x002a_bbc0, "hs_interpolator_get_current_value", current_value),
    (0x002a_bc10, "hs_interpolator_get_start_value", start_value),
    (0x002a_bca0, "hs_interpolator_get_final_value", final_value),
    (0x002a_bd30, "hs_interpolator_get_current_phase", current_phase),
    (0x002a_bd80, "hs_interpolator_get_current_time_fraction", time_fraction),
    (0x002a_bdd0, "hs_interpolator_get_start_time", start_time),
    (0x002a_be20, "hs_interpolator_get_final_time", final_time),
    (0x002a_be70, "hs_interpolator_evaluate_at", evaluate_at),
    (0x002a_bf00, "hs_interpolator_evaluate_at_time_fraction", evaluate_at_time_fraction),
    (0x002a_bf60, "hs_interpolator_evaluate_at_time", evaluate_at_time),
    (0x002a_bfc0, "hs_interpolator_evaluate_at_time_delta", evaluate_at_time_delta),
    (0x002a_c020, "hs_interpolator_stop_all", stop_all),
    (0x002a_c040, "hs_interpolator_restart_all", restart_all),
    (0x002a_c060, "hs_interpolator_flip_last_interpolator", flip_last),
    (0x002a_c1f0, "vehicle_enable_ghost_effects", enable_ghost_effects),
    (0x002a_c450, "rasterizer_cinematics_set_gamma_power", controls::gamma_power),
    (0x002a_c660, "rasterizer_bloom_override_reset", bloom_reset),
    (0x002a_c6b0, "rasterizer_bloom_override_blur_amount", bloom_blur_amount),
    (0x002a_c7a0, "rasterizer_bloom_override_box_factor", bloom_box_factor),
    (0x002a_c7f0, "rasterizer_bloom_override_max_factor", bloom_max_factor),
    (0x002a_c840, "rasterizer_bloom_override_silver_bullet", bloom_silver_bullet),
    (0x002a_c890, "rasterizer_bloom_override_only", bloom_only),
    (0x002a_c8e0, "rasterizer_bloom_override_high_res", bloom_high_res),
    (0x002a_c930, "rasterizer_bloom_override_brightness_alpha", bloom_brightness_alpha),
    (0x002a_c980, "rasterizer_bloom_override_max_factor_alpha", bloom_max_factor_alpha),
];

pub(super) fn evaluators() -> impl Iterator<Item = (u32, &'static str)> {
    METHODS.iter().map(|&(evaluate, name, _)| (evaluate, name))
}

/// Run the call's evaluator, `None` when it is not one of these.
pub(super) fn run(m: &mut dyn GuestMemory, call: &EngineCall<'_>) -> Option<Outcome> {
    let index = METHODS.binary_search_by_key(&call.evaluate, |m| m.0).ok()?;
    Some(Outcome::Done((METHODS[index].2)(m, call.arguments)))
}

// ---- interpolators ----

/// An interpolator found by name.
#[derive(Clone, Copy)]
struct Found {
    index: u32,
    state: u32,
}

/// `0x00134d20`: the first function named `name`, remembered as the last.
fn find(m: &mut dyn GuestMemory, name: u32) -> Result<Option<Found>, MemFault> {
    let base = m.u32(FUNCTION_STATE)?;
    if base == 0 {
        return Ok(None);
    }
    let scenario = m.u32(SCENARIO)?;
    if scenario == 0 || name == 0 {
        return Ok(None);
    }
    let count = m.u32(scenario.wrapping_add(SCENARIO_FUNCTIONS))? as i32;
    if count <= 0 {
        return Ok(None);
    }
    let functions = m.u32(scenario.wrapping_add(SCENARIO_FUNCTIONS + 4))?;
    for index in 0..count as u32 {
        let found = m.u32(functions.wrapping_add(index.wrapping_mul(FUNCTION_SIZE)))?;
        if found != 0 && found == name {
            m.set_u32(base, name)?;
            return Ok(Some(Found {
                index,
                state: state_at(base, index),
            }));
        }
    }
    Ok(None)
}

fn state_at(base: u32, index: u32) -> u32 {
    base.wrapping_add(index.wrapping_mul(STATE_SIZE))
        .wrapping_add(4)
}

/// An index or -1, as the leaves answer.
fn index_cell(found: Option<Found>) -> Cell {
    Cell(found.map_or(u32::MAX, |f| f.index))
}

fn float(m: &dyn GuestMemory, at: u32) -> Result<f32, MemFault> {
    m.u32(at).map(f32::from_bits)
}

fn set_float(m: &mut dyn GuestMemory, at: u32, value: f32) -> Result<(), MemFault> {
    m.set_u32(at, value.to_bits())
}

fn answer(value: f32) -> Cell {
    Cell(value.to_bits())
}

/// The game time in seconds, 0 before the time globals are up.
fn now(m: &dyn GuestMemory) -> Result<u32, MemFault> {
    let time = m.u32(TIME)?;
    if time == 0 || m.u8(time)? == 0 {
        return Ok(0);
    }
    let mut sse = sse();
    let tick = sse
        .int(m.u32(time.wrapping_add(8))? as i32)
        .map_err(fault)?;
    sse.mul(tick, m.u32(time.wrapping_add(4))?).map_err(fault)
}

/// `0x00135110`: run `name` from its current input to `to` over `duration`.
fn start(
    m: &mut dyn GuestMemory,
    name: u32,
    to: f32,
    duration: f32,
) -> Result<Option<Found>, MemFault> {
    let Some(found) = find(m, name)? else {
        return Ok(None);
    };
    let s = found.state;
    let now = now(m)?;
    let flags = m.u8(s + 0x1c)? & !SMOOTH | RUNNING;
    let from = m.u32(s)?;
    let end = sse().add(now, duration.to_bits()).map_err(fault)?;
    m.set_u32(s + 0xc, now)?;
    m.set_u32(s + 0x10, now)?;
    m.set_u8(s + 0x1c, flags)?;
    m.set_u32(s + 4, from)?;
    set_float(m, s + 8, to)?;
    m.set_u32(s + 0x14, end)?;
    set_float(m, s + 0x18, 0.0)?;
    Ok(Some(found))
}

/// `(name, to, duration) -> index`.
fn start_smooth(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    let found = start(m, a[0].0, f32::from_bits(a[1].0), f32::from_bits(a[2].0))?;
    if let Some(f) = found {
        let flags = m.u8(f.state + 0x1c)?;
        m.set_u8(f.state + 0x1c, flags | SMOOTH)?;
    }
    Ok(index_cell(found))
}

/// Stop only the named interpolator, retaining its blend mode and times.
fn stop(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    let found = find(m, a[0].0)?;
    if let Some(f) = found {
        let at = f.state.wrapping_add(0x1c);
        let flags = m.u8(at)?;
        m.set_u8(at, flags & !RUNNING)?;
    }
    Ok(index_cell(found))
}

/// Both descriptors 851 and 852 call `0x00135290`. A match still updates
/// the last name, then every path (even a match at `0x1352d7`) clears AL.
fn activity(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    let _ = find(m, a[0].0)?;
    Ok(Cell::ZERO)
}

/// A direct assignment resumes the state without moving the time span.
fn set_current_value(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    let found = find(m, a[0].0)?;
    if let Some(f) = found {
        let at = f.state.wrapping_add(0x1c);
        let flags = m.u8(at)?;
        m.set_u32(f.state, a[1].0)?;
        m.set_u8(at, flags | RUNNING)?;
    }
    Ok(index_cell(found))
}

/// Run a stopped interpolator again, its span moved up to `now`.
fn resume(m: &mut dyn GuestMemory, s: u32, shared_time: Option<u32>) -> Result<(), MemFault> {
    let flags = m.u8(s + 0x1c)?;
    if flags & RUNNING != 0 {
        return Ok(());
    }
    // A named restart reads the clock only for a stopped state. A bulk
    // restart samples it once before walking the scenario.
    let now = match shared_time {
        Some(t) => t,
        None => now(m)?,
    };
    let mut sse = sse();
    let stopped = sse.sub(now, m.u32(s + 0xc)?).map_err(fault)?;
    let begin = sse.add(m.u32(s + 0x10)?, stopped).map_err(fault)?;
    m.set_u32(s + 0x10, begin)?;
    let end = sse.add(m.u32(s + 0x14)?, stopped).map_err(fault)?;
    m.set_u32(s + 0x14, end)?;
    m.set_u32(s + 0xc, now)?;
    m.set_u8(s + 0x1c, flags | RUNNING)
}

/// `0x00135210`: `(name) -> index`.
fn restart(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    let found = find(m, a[0].0)?;
    if let Some(f) = found {
        resume(m, f.state, None)?;
    }
    Ok(index_cell(found))
}

/// Both loops check the runtime and scenario pointers before reading
/// anything else, then consult the scenario count after each state.
fn set_all_running(m: &mut dyn GuestMemory, running: bool) -> Result<Cell, MemFault> {
    let base = m.u32(FUNCTION_STATE)?;
    if base == 0 {
        return Ok(Cell::ZERO);
    }
    let scenario = m.u32(SCENARIO)?;
    if scenario == 0 {
        return Ok(Cell::ZERO);
    }
    let time = if running { Some(now(m)?) } else { None };
    let count = scenario.wrapping_add(SCENARIO_FUNCTIONS);
    let mut index = 0i32;
    while index < m.u32(count)? as i32 {
        let s = state_at(base, index as u32);
        if running {
            resume(m, s, time)?;
        } else {
            let at = s.wrapping_add(0x1c);
            let flags = m.u8(at)?;
            m.set_u8(at, flags & !RUNNING)?;
        }
        index += 1;
    }
    Ok(Cell::ZERO)
}

/// `0x00135750`.
fn stop_all(m: &mut dyn GuestMemory, _: &[Cell]) -> Result<Cell, MemFault> {
    set_all_running(m, false)
}

/// `0x00135790`.
fn restart_all(m: &mut dyn GuestMemory, _: &[Cell]) -> Result<Cell, MemFault> {
    set_all_running(m, true)
}

/// `0x00135820`: send the last one looked up to the far end from where it is,
/// over two seconds.
fn flip_last(m: &mut dyn GuestMemory, _: &[Cell]) -> Result<Cell, MemFault> {
    let base = m.u32(FUNCTION_STATE)?;
    if base == 0 || m.u32(SCENARIO)? == 0 {
        return Ok(Cell::ZERO);
    }
    let name = m.u32(base)?;
    if name == 0 {
        return Ok(Cell::ZERO);
    }
    let value = match find(m, name)? {
        Some(f) => float(m, f.state)?,
        None => 0.0,
    };
    let to = if 0.5 > value { 1.0 } else { 0.0 };
    start(m, name, to, 2.0)?;
    Ok(Cell::ZERO)
}

/// The function's output at input `t` (`0x00134fe0`).
fn output(m: &dyn GuestMemory, index: u32, t: f32) -> Result<f32, MemFault> {
    let mut sse = Sse { mxcsr: MXCSR };
    value_at(m, &mut sse, CONTROL, index as i32, t.to_bits())
        .map(f32::from_bits)
        .map_err(fault)
}

/// Tag data the function evaluator cannot read stops the script as a fault.
fn fault(error: Error) -> MemFault {
    match error {
        Error::Memory(fault) => fault,
        _ => MemFault {
            addr: 0,
            len: 4,
            write: false,
        },
    }
}

/// Return the exact input bits unless the low byte of `apply` requests
/// the scenario function. The explicit input is neither clamped nor blended.
fn apply_input(m: &dyn GuestMemory, f: Found, bits: u32, apply: u32) -> Result<Cell, MemFault> {
    if apply as u8 == 0 {
        return Ok(Cell(bits));
    }
    output(m, f.index, f32::from_bits(bits)).map(answer)
}

fn stored_value(m: &mut dyn GuestMemory, a: &[Cell], offset: u32) -> Result<Cell, MemFault> {
    let Some(f) = find(m, a[0].0)? else {
        return Ok(Cell::ZERO);
    };
    apply_input(m, f, m.u32(f.state.wrapping_add(offset))?, a[1].0)
}

fn current_value(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    stored_value(m, a, 0)
}

fn start_value(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    stored_value(m, a, 4)
}

fn final_value(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    stored_value(m, a, 8)
}

fn evaluate_at(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    match find(m, a[0].0)? {
        Some(f) => apply_input(m, f, a[1].0, a[2].0),
        None => Ok(Cell::ZERO),
    }
}

/// The state dword at `offset` of `name`, or 0.
fn field(m: &mut dyn GuestMemory, name: u32, offset: u32) -> Result<Cell, MemFault> {
    match find(m, name)? {
        Some(f) => m.u32(f.state + offset).map(Cell),
        None => Ok(answer(0.0)),
    }
}

fn current_phase(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    field(m, a[0].0, 0x18)
}

fn start_time(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    field(m, a[0].0, 0x10)
}

fn final_time(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    field(m, a[0].0, 0x14)
}

fn unit_clamp(x: f32) -> f32 {
    if 0.0 > x {
        0.0
    } else if x > 1.0 {
        1.0
    } else {
        x
    }
}

/// `0x00134c50`: `0.5 - 0.5 cos(pi x)` over the unit clamp of `x`, on x87.
fn smooth(x: f32) -> Result<f32, MemFault> {
    let half = 0.5f32.to_bits();
    let mut x87 = X87::new(CONTROL);
    x87.fld(unit_clamp(x).to_bits()).map_err(fault)?;
    x87.fmul_m(std::f32::consts::PI.to_bits()).map_err(fault)?;
    x87.fcos().map_err(fault)?;
    x87.fmul_m(half).map_err(fault)?;
    x87.arith_m(x87::abi::arith_op::SUBR, half).map_err(fault)?;
    x87.fst_m32().map(f32::from_bits).map_err(fault)
}

/// `(name) -> real`: how far through its span the last start or stop left it.
fn time_fraction(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    let Some(f) = find(m, a[0].0)? else {
        return Ok(answer(0.0));
    };
    let s = f.state;
    let (begin, end) = (float(m, s + 0x10)?, float(m, s + 0x14)?);
    // Also when either end is a NaN.
    if !(end > begin) {
        return Ok(answer(0.0));
    }
    let mut fraction = fraction_at(m, s, m.u32(s + 0xc)?)?;
    if m.u8(s + 0x1c)? & SMOOTH != 0 {
        fraction = smooth(f32::from_bits(fraction))?.to_bits();
    }
    Ok(Cell(fraction))
}

/// How far `time` is through the state's span, never below 0.
fn fraction_at(m: &dyn GuestMemory, s: u32, time: u32) -> Result<u32, MemFault> {
    let (begin, end) = (m.u32(s + 0x10)?, m.u32(s + 0x14)?);
    let mut sse = sse();
    let elapsed = sse.sub(time, begin).map_err(fault)?;
    let span = sse.sub(end, begin).map_err(fault)?;
    let fraction = sse.div(elapsed, span).map_err(fault)?;
    Ok(if 0.0 > f32::from_bits(fraction) {
        0
    } else {
        fraction
    })
}

/// The blend of the two ends at `fraction`, shaped as the interpolator is,
/// and run through the function when `apply`.
fn blend(m: &dyn GuestMemory, f: Found, fraction: f32, apply: u32) -> Result<Cell, MemFault> {
    let s = f.state;
    let fraction = if m.u8(s + 0x1c)? & SMOOTH != 0 {
        smooth(fraction)?
    } else {
        unit_clamp(fraction)
    };
    let fraction = fraction.to_bits();
    let mut sse = sse();
    let rest = sse.sub(UNIT, fraction).map_err(fault)?;
    let from = sse.mul(rest, m.u32(s + 4)?).map_err(fault)?;
    let to = sse.mul(m.u32(s + 8)?, fraction).map_err(fault)?;
    apply_input(m, f, sse.add(from, to).map_err(fault)?, apply)
}

/// `0x00135530`: `(name, fraction, apply) -> real`.
fn evaluate_at_time_fraction(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    match find(m, a[0].0)? {
        Some(f) => blend(m, f, f32::from_bits(a[1].0), a[2].0),
        None => Ok(answer(0.0)),
    }
}

/// [`blend`] at the time `at` picks from the state's current time.
fn blend_at(
    m: &mut dyn GuestMemory,
    a: &[Cell],
    at: fn(u32, u32) -> Result<u32, MemFault>,
) -> Result<Cell, MemFault> {
    let Some(f) = find(m, a[0].0)? else {
        return Ok(answer(0.0));
    };
    let s = f.state;
    let (begin, end) = (float(m, s + 0x10)?, float(m, s + 0x14)?);
    if !(end > begin) {
        return Ok(answer(0.0));
    }
    let time = at(m.u32(s + 0xc)?, a[1].0)?;
    let fraction = fraction_at(m, s, time)?;
    blend(m, f, f32::from_bits(fraction), a[2].0)
}

/// `0x001355b0`: `(name, time, apply) -> real`.
fn evaluate_at_time(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    blend_at(m, a, |_, time| Ok(time))
}

/// `0x00135680`: `(name, delta, apply) -> real`.
fn evaluate_at_time_delta(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    blend_at(m, a, |current, delta| {
        sse().add(current, delta).map_err(fault)
    })
}

// ---- globals ----

fn physics_constants_reset(m: &mut dyn GuestMemory, _: &[Cell]) -> Result<Cell, MemFault> {
    crate::lifecycle::reset_physics_constants(m)?;
    Ok(Cell::ZERO)
}

fn screen_effect_byte(m: &mut dyn GuestMemory, offset: u32, value: u8) -> Result<Cell, MemFault> {
    let effects = m.u32(SCREEN_EFFECTS)?;
    if effects != 0 {
        m.set_u8(effects.wrapping_add(offset), value)?;
    }
    Ok(Cell::ZERO)
}

fn reset_environment_map_bitmap(m: &mut dyn GuestMemory, _: &[Cell]) -> Result<Cell, MemFault> {
    screen_effect_byte(m, 0x1ac, 1)
}

fn reset_environment_map_tint(m: &mut dyn GuestMemory, _: &[Cell]) -> Result<Cell, MemFault> {
    screen_effect_byte(m, 0x1b4, 0)
}

fn dynamic_reflect_set_state(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    m.set_u8(DYNAMIC_REFLECT + 1, a[1].0 as u8)?;
    m.set_u8(DYNAMIC_REFLECT, a[0].0 as u8)?;
    Ok(Cell::ZERO)
}

fn input_feedback_suppress(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    m.set_u8(INPUT_FEEDBACK_SUPPRESSED, a[0].0 as u8)?;
    Ok(Cell::ZERO)
}

fn enable_ghost_effects(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    m.set_u8(GHOST_EFFECTS, a[0].0 as u8)?;
    Ok(Cell::ZERO)
}

fn bloom_byte(m: &mut dyn GuestMemory, offset: u32, a: &[Cell]) -> Result<Cell, MemFault> {
    let bloom = m.u32(BLOOM_OVERRIDE)?;
    m.set_u8(bloom.wrapping_add(offset), a[0].0 as u8)?;
    Ok(Cell::ZERO)
}

fn bloom_dword(m: &mut dyn GuestMemory, offset: u32, a: &[Cell]) -> Result<Cell, MemFault> {
    let bloom = m.u32(BLOOM_OVERRIDE)?;
    m.set_u32(bloom.wrapping_add(offset), a[0].0)?;
    Ok(Cell::ZERO)
}

fn bloom_reset(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    bloom_byte(m, 1, a)
}

fn bloom_blur_amount(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    bloom_dword(m, 4, a)
}

fn bloom_box_factor(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    bloom_dword(m, 0x10, a)
}

fn bloom_max_factor(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    bloom_dword(m, 0x14, a)
}

fn bloom_silver_bullet(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    bloom_byte(m, 0x18, a)
}

fn bloom_only(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    bloom_byte(m, 0x19, a)
}

fn bloom_high_res(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    bloom_byte(m, 0x1a, a)
}

fn bloom_brightness_alpha(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    bloom_dword(m, 0x1c, a)
}

fn bloom_max_factor_alpha(m: &mut dyn GuestMemory, a: &[Cell]) -> Result<Cell, MemFault> {
    bloom_dword(m, 0x20, a)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::memory::FlatMemory;

    const SCEN: u32 = 0x0060_0000;
    const FUNCS: u32 = 0x0061_0000;
    const STATES: u32 = 0x0062_0000;
    pub(super) const CLOCK: u32 = 0x0063_0000;
    pub(super) const BLOCK: u32 = 0x0064_0000;
    pub(super) const VECTOR: u32 = 0x0065_0000;
    const NAME: u32 = 0x1234;
    const OTHER: u32 = 0x5678;

    pub(super) fn world() -> FlatMemory {
        let mut m = FlatMemory::new(0x0040_0000, 0x0030_0000);
        m.set_u32(SCENARIO, SCEN).unwrap();
        m.set_u32(FUNCTION_STATE, STATES).unwrap();
        m.set_u32(SCEN + SCENARIO_FUNCTIONS, 2).unwrap();
        m.set_u32(SCEN + SCENARIO_FUNCTIONS + 4, FUNCS).unwrap();
        m.set_u32(FUNCS, NAME).unwrap();
        m.set_u32(FUNCS + FUNCTION_SIZE, OTHER).unwrap();
        m.set_u32(TIME, CLOCK).unwrap();
        m.set_u8(CLOCK, 1).unwrap();
        set_float(&mut m, CLOCK + 4, 0.5).unwrap();
        m.set_u32(CLOCK + 8, 20).unwrap();
        m
    }

    pub(super) fn call(m: &mut FlatMemory, evaluate: u32, arguments: &[u32]) -> u32 {
        let arguments: Vec<Cell> = arguments.iter().map(|&a| Cell(a)).collect();
        let index = METHODS.binary_search_by_key(&evaluate, |m| m.0).unwrap();
        (METHODS[index].2)(m, &arguments).unwrap().0
    }

    fn state(m: &FlatMemory, index: u32, offset: u32) -> f32 {
        float(m, state_at(STATES, index) + offset).unwrap()
    }

    fn tick(m: &mut FlatMemory, tick: u32) {
        m.set_u32(CLOCK + 8, tick).unwrap();
    }

    #[test]
    fn the_table_is_in_address_order() {
        assert!(METHODS.windows(2).all(|p| p[0].0 < p[1].0));
        assert_eq!(evaluators().count(), 44);
    }

    #[test]
    fn a_smooth_start_spans_now_to_now_plus_the_duration() {
        let mut m = world();
        set_float(&mut m, state_at(STATES, 1), 0.25).unwrap();
        let args = [OTHER, 1.0f32.to_bits(), 4.0f32.to_bits()];
        assert_eq!(call(&mut m, 0x002a_ba10, &args), 1);
        assert_eq!(m.u32(STATES).unwrap(), OTHER);
        assert_eq!(
            [4, 8, 0xc, 0x10, 0x14].map(|o| state(&m, 1, o)),
            [0.25, 1.0, 10.0, 10.0, 14.0]
        );
        assert_eq!(m.u8(state_at(STATES, 1) + 0x1c).unwrap(), RUNNING | SMOOTH);
        assert_eq!(call(&mut m, 0x002a_ba10, &[9, 0, 0]), u32::MAX);
    }

    #[test]
    fn individual_updates_preserve_the_span_and_record_successful_lookups() {
        let mut m = world();
        let state = state_at(STATES, 1);
        m.set_u8(state + 0x1c, 0xf3).unwrap();
        m.set_u32(state + 4, 0x8000_0000).unwrap();
        m.set_u32(state + 8, 0x7fc0_0001).unwrap();
        m.set_u32(state + 0x14, 0x4040_0000).unwrap();
        assert_eq!(call(&mut m, 0x002a_bb00, &[OTHER]), 0);
        assert_eq!(m.u32(STATES).unwrap(), OTHER);
        assert_eq!(call(&mut m, 0x002a_ba60, &[OTHER]), 1);
        assert_eq!(m.u8(state + 0x1c).unwrap(), 0xf2);
        assert_eq!(call(&mut m, 0x002a_bb50, &[OTHER, 0x7f80_1234]), 1);
        assert_eq!(m.u8(state + 0x1c).unwrap(), 0xf3);
        assert_eq!(m.u32(state + 0x14).unwrap(), 0x4040_0000);
        assert_eq!(call(&mut m, 0x002a_bbc0, &[OTHER, 0]), 0x7f80_1234);
        assert_eq!(call(&mut m, 0x002a_bc10, &[OTHER, 0]), 0x8000_0000);
        assert_eq!(call(&mut m, 0x002a_bca0, &[OTHER, 0x100]), 0x7fc0_0001);
        assert_eq!(
            call(&mut m, 0x002a_be70, &[OTHER, 0xc000_0000, 0]),
            0xc000_0000
        );
        assert_eq!(call(&mut m, 0x002a_be70, &[9, 0xc000_0000, 1]), 0);
        assert_eq!(call(&mut m, 0x002a_bb50, &[9, 0]), u32::MAX);
        assert_eq!(call(&mut m, 0x002a_ba60, &[9]), u32::MAX);
        assert_eq!(m.u32(STATES).unwrap(), OTHER);
    }

    #[test]
    fn a_restart_moves_the_span_by_the_time_stopped() {
        let mut m = world();
        call(
            &mut m,
            0x002a_ba10,
            &[NAME, 1.0f32.to_bits(), 4.0f32.to_bits()],
        );
        call(&mut m, 0x002a_c020, &[]);
        tick(&mut m, 26);
        assert_eq!(call(&mut m, 0x002a_bac0, &[NAME]), 0);
        assert_eq!(
            [0xc, 0x10, 0x14].map(|o| state(&m, 0, o)),
            [13.0, 13.0, 17.0]
        );
        // A running one is left alone.
        tick(&mut m, 30);
        call(&mut m, 0x002a_c040, &[]);
        assert_eq!(state(&m, 0, 0xc), 13.0);
    }

    #[test]
    fn restart_skips_the_clock_when_the_guest_does() {
        let mut m = world();
        m.set_u32(TIME, 0x0080_0000).unwrap(); // unmapped
        m.set_u8(state_at(STATES, 0) + 0x1c, RUNNING).unwrap();
        assert_eq!(call(&mut m, 0x002a_bac0, &[NAME]), 0);
        // A stopped state really does need the clock.
        assert_eq!(
            restart(&mut m, &[Cell(OTHER)]).unwrap_err().addr,
            0x0080_0000
        );
        m.set_u32(SCENARIO, 0).unwrap();
        assert_eq!(call(&mut m, 0x002a_c040, &[]), 0);
        m.set_u32(SCENARIO, SCEN).unwrap();
        m.set_u32(FUNCTION_STATE, 0).unwrap();
        assert_eq!(call(&mut m, 0x002a_c040, &[]), 0);
    }

    #[test]
    fn a_time_inside_the_span_blends_the_ends() {
        let mut m = world();
        call(
            &mut m,
            0x002a_ba10,
            &[NAME, 1.0f32.to_bits(), 4.0f32.to_bits()],
        );
        let at = |m: &mut FlatMemory, evaluate, t: f32| {
            f32::from_bits(call(m, evaluate, &[NAME, t.to_bits(), 0]))
        };
        // Smooth: the midpoint is the midpoint, the ends are the ends.
        assert_eq!(at(&mut m, 0x002a_bf00, 0.5), 0.5);
        assert_eq!(at(&mut m, 0x002a_bf60, 14.0), 1.0);
        assert_eq!(at(&mut m, 0x002a_bfc0, -1.0), 0.0);
        // Linear.
        m.set_u8(state_at(STATES, 0) + 0x1c, RUNNING).unwrap();
        assert_eq!(at(&mut m, 0x002a_bf00, 0.25), 0.25);
        assert_eq!(at(&mut m, 0x002a_bfc0, 1.0), 0.25);
    }

    #[test]
    fn flipping_heads_for_the_far_end() {
        let mut m = world();
        set_float(&mut m, state_at(STATES, 0), 0.75).unwrap();
        m.set_u32(STATES, NAME).unwrap();
        call(&mut m, 0x002a_c060, &[]);
        assert_eq!([4, 8, 0x14].map(|o| state(&m, 0, o)), [0.75, 0.0, 12.0]);
    }

    #[test]
    fn a_reset_writes_the_physics_constants() {
        use crate::lifecycle::{GRAVITY, PHYSICS, SECOND_SCALAR, THIRD_SCALAR, VELOCITY};
        let mut m = world();
        m.set_u32(PHYSICS, BLOCK).unwrap();
        m.set_u32(VELOCITY, VECTOR).unwrap();
        for (i, at) in [GRAVITY, SECOND_SCALAR, THIRD_SCALAR, VECTOR, VECTOR + 4, VECTOR + 8]
            .into_iter()
            .enumerate()
        {
            set_float(&mut m, at, 1.0 + i as f32).unwrap();
        }
        m.set_u32(BLOCK + 0x18, 7).unwrap();
        call(&mut m, 0x002a_2ad0, &[]);
        let block = [0, 4, 8, 0xc, 0x10, 0x14].map(|o| float(&m, BLOCK + o).unwrap());
        assert_eq!(block, [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        assert_eq!(m.u32(BLOCK + 0x18).unwrap(), 0);
    }

    #[test]
    fn a_reset_reads_gravity_before_the_velocity_pointer() {
        use crate::lifecycle::{GRAVITY, PHYSICS};
        let mut m = guest_layout::testing::FakeGuest::new();
        m.put_u32(PHYSICS, BLOCK);
        // Neither gravity nor the pointer is mapped.
        let fault = physics_constants_reset(&mut m, &[]).map(drop).unwrap_err();
        assert_eq!(format!("{fault:?}"), format!("{:?}", m.u32(GRAVITY).unwrap_err()));
    }

    #[test]
    fn overrides_write_their_fields() {
        let mut m = world();
        m.set_u32(BLOOM_OVERRIDE, BLOCK).unwrap();
        call(&mut m, 0x002a_c660, &[1]);
        call(&mut m, 0x002a_c980, &[0x3f00_0000]);
        assert_eq!(m.u8(BLOCK + 1).unwrap(), 1);
        assert_eq!(m.u32(BLOCK + 0x20).unwrap(), 0x3f00_0000);
        call(&mut m, 0x002a_b670, &[1, 0]);
        assert_eq!(
            [
                m.u8(DYNAMIC_REFLECT).unwrap(),
                m.u8(DYNAMIC_REFLECT + 1).unwrap()
            ],
            [1, 0]
        );
        // Without the screen effect block there is nothing to reset.
        call(&mut m, 0x002a_b520, &[]);
    }
}

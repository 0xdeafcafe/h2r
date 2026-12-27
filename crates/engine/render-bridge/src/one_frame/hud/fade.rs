//! The game engine's HUD visibility gate and fade multiplier.

use std::cmp::Ordering;

use engine::game_shared::{ONE, engine_loaded, fade_ticks};
use guest_layout::{
    Datum, Player,
    datum::layout::DATA,
    entry::EntryError,
    game::GameTime,
    global::{GAME_TIME, PLAYERS},
    memory::GuestMemory,
};
use sim_core::det::Fp;

/// The fade takes a quarter of a second to go from fully opaque to clear.
pub(super) const FADE_RATE: u32 = 0x0045_dc10;

fn opacity(mem: &dyn GuestMemory, local_user: i32, fp: &mut Fp) -> Result<u32, EntryError> {
    let ticks = fade_ticks(mem, local_user)?;
    let time = GameTime::at(mem.u32(GAME_TIME.base)?);
    let elapsed = fp.mul(
        f32::from(ticks).to_bits(),
        time.seconds_per_tick(mem)?.to_bits(),
    );
    let elapsed = checked(fp, elapsed)?;
    let opacity = fp.mul(elapsed, mem.u32(FADE_RATE)?);
    checked(fp, opacity)
}

fn compare(fp: &mut Fp, left: u32, right: u32) -> Result<Option<Ordering>, EntryError> {
    let order = fp.comiss(left, right);
    checked(fp, order)
}

fn checked<T>(fp: &Fp, value: T) -> Result<T, EntryError> {
    if fp.exact() {
        Ok(value)
    } else {
        Err(EntryError::IsolatedCall(
            "HUD fade raised an unmasked floating-point exception".into(),
        ))
    }
}

/// Navpoints are visible without an engine or before the player's fade
/// reaches full opacity. An unordered comparison keeps them visible.
pub(super) fn should_render(
    mem: &dyn GuestMemory,
    player: Datum,
    fp: &mut Fp,
) -> Result<bool, EntryError> {
    if !engine_loaded(mem)? {
        return Ok(true);
    }
    let array = mem.u32(PLAYERS.base)?;
    let records = mem.u32(array.wrapping_add(DATA))?;
    let record = Player::at(records.wrapping_add(u32::from(player.index()) * Player::SIZE));
    let opacity = opacity(mem, i32::from(record.local_user(mem)?), fp)?;
    if compare(fp, 0, opacity)? == Some(Ordering::Greater) {
        return Ok(true);
    }
    let full = mem.u32(ONE)?;
    Ok(!matches!(
        compare(fp, opacity, full)?,
        Some(Ordering::Equal | Ordering::Greater)
    ))
}

/// The fraction of the HUD left visible by the local user's fade.
pub(super) fn fade_scale(
    mem: &dyn GuestMemory,
    local_user: i32,
    fp: &mut Fp,
) -> Result<f32, EntryError> {
    let loaded = engine_loaded(mem)?;
    let full = mem.u32(ONE)?;
    if !loaded {
        return Ok(f32::from_bits(full));
    }
    let opacity = opacity(mem, local_user, fp)?;
    let clamped = if compare(fp, 0, opacity)? == Some(Ordering::Greater) {
        0
    } else if compare(fp, opacity, full)? == Some(Ordering::Greater) {
        full
    } else {
        opacity
    };
    let scale = fp.sub(full, clamped);
    checked(fp, f32::from_bits(scale))
}

#[cfg(test)]
mod tests;

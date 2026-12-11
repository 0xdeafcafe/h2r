//! Encode the player death fade in its shared screen-effect records.

use guest_layout::memory::{GuestMemory, MemFault};
use sim_players::system::{NONE, fade::Existing};

use crate::tick_phases::screen_shake::{BLOCK, ONE, ROWS, TIME};

const SCALE: u32 = 0x0045_ddb0;
const COLOUR: u32 = 0x0046_86cc;
const TINT_KIND: u32 = 0x0046_8cec + 2;

/// Publish a screen flash of `amount` lasting `seconds` on local screen
/// `slot`, as the death fade's flash does: the whiteout of a flare. A flash
/// the slot already shows, as long and as strong, is left as it is.
pub fn flash(m: &mut dyn GuestMemory, slot: u32, amount: f32, seconds: f32) -> Result<(), MemFault> {
    if slot == NONE {
        return Ok(());
    }
    let screen = m.u32(BLOCK)?.wrapping_add(slot.wrapping_mul(0xa0)).wrapping_add(0x30);
    let clock = m.u32(TIME)?;
    let rate = m.u16(clock.wrapping_add(2))? as i16;
    let dt = m.f32(clock.wrapping_add(4))?;
    let one = m.u32(ONE)?;
    let current = Existing {
        tint_priority: m.u16(screen.wrapping_add(0x1a))? as i16,
        tint_ticks: m.u16(screen.wrapping_add(0x7e))? as i16,
        flash_ticks: m.u16(screen.wrapping_add(0x82))? as i16,
        flash_strength: m.f32(screen.wrapping_add(0x98))?,
    };
    let scale = f64::from_bits(u64::from(m.u32(SCALE)?) | u64::from(m.u32(SCALE + 4)?) << 32);
    if let Some(flash) = current.flash(rate, dt, seconds, amount, scale) {
        for (i, word) in [one, 0, flash.scaled_strength.to_bits(), 0, 0, one, 0].into_iter().enumerate() {
            m.set_u32(screen.wrapping_add(0x50 + i as u32 * 4), word)?;
        }
        m.set_f32(screen.wrapping_add(0x98), flash.strength)?;
        m.set_u16(screen.wrapping_add(0x82), flash.ticks as u16)?;
        let bits = m.u8(screen.wrapping_add(0x88))?;
        m.set_u8(screen.wrapping_add(0x88), bits | 4)?;
    }
    Ok(())
}

/// Publish the typed fade to the screen readers and update its slot row.
pub fn apply(m: &mut dyn GuestMemory, slot: u32, amount: f32) -> Result<(), MemFault> {
    if slot == NONE {
        return Ok(());
    }
    let screen = m.u32(BLOCK)?.wrapping_add(slot.wrapping_mul(0xa0)).wrapping_add(0x30);
    let row = m.u32(ROWS)?.wrapping_add(slot.wrapping_mul(0x88));
    let clock = m.u32(TIME)?;
    let rate = m.u16(clock.wrapping_add(2))? as i16;
    let dt = m.f32(clock.wrapping_add(4))?;
    let one = m.u32(ONE)?;
    let duration = f32::from_bits(one);
    let colour = m.u32(COLOUR)?;
    let mut colour_words = [0u32; 4];
    for (i, word) in colour_words.iter_mut().enumerate() {
        *word = m.u32(colour.wrapping_add(i as u32 * 4))?;
    }
    let current = Existing {
        tint_priority: m.u16(screen.wrapping_add(0x1a))? as i16,
        tint_ticks: m.u16(screen.wrapping_add(0x7e))? as i16,
        flash_ticks: m.u16(screen.wrapping_add(0x82))? as i16,
        flash_strength: m.f32(screen.wrapping_add(0x98))?,
    };

    m.set_f32(row.wrapping_add(0x80), amount)?;
    m.set_f32(row.wrapping_add(0x84), amount)?;
    let mut bits = m.u8(screen.wrapping_add(0x88))?;
    if let Some(tint) = current.tint(m.u16(TINT_KIND)? != 0, rate, dt, duration, amount) {
        let mut words = [0u32; 8];
        words[..4].copy_from_slice(&[0x0002_0001, tint.duration.to_bits(), 0, tint.opacity.to_bits()]);
        words[4..].copy_from_slice(&colour_words);
        for (i, word) in words.into_iter().enumerate() {
            m.set_u32(screen.wrapping_add(0x18 + i as u32 * 4), word)?;
        }
        m.set_u16(screen.wrapping_add(0x7e), tint.ticks as u16)?;
        bits |= 1;
        m.set_u8(screen.wrapping_add(0x88), bits)?;
    }

    let scale = f64::from_bits(u64::from(m.u32(SCALE)?) | u64::from(m.u32(SCALE + 4)?) << 32);
    if let Some(flash) = current.flash(rate, dt, duration, amount, scale) {
        for (i, word) in [one, 0, flash.scaled_strength.to_bits(), 0, 0, one, 0].into_iter().enumerate() {
            m.set_u32(screen.wrapping_add(0x50 + i as u32 * 4), word)?;
        }
        m.set_f32(screen.wrapping_add(0x98), flash.strength)?;
        m.set_u16(screen.wrapping_add(0x82), flash.ticks as u16)?;
        m.set_u8(screen.wrapping_add(0x88), bits | 4)?;
    }
    Ok(())
}

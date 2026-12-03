//! The Jackal shield's draw state at the left grip: what the sim lane feeds
//! (`ShieldState`), and what the first person's extract draws from it
//! (`docs/extensions/game/vr-head-look.md`, "Jackal shield").
//!
//! The shield is the left weapon slot's item, so its model row is the
//! dual-wield left gun's row: it is placed by `current_shield_grip` (the
//! left controller, both eyes from the one pose the extract makes), hidden
//! while down, and its energy-shield shader reads `charge` (with a hit
//! flash) through the object's function values.

use std::sync::Mutex;

/// Ticks a hit flash lasts, counted from `hit_tick`.
pub const FLASH_TICKS: u32 = 6;

/// What the sim lane publishes each tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ShieldState {
    /// The left slot holds the shield.
    pub held: bool,
    /// The field's charge, 0 (empty) to 1 (full).
    pub charge: f32,
    /// The field is down (depleted, or suspended with the hand lost).
    pub down: bool,
    /// The tick of the last hit that the shield took.
    pub hit_tick: Option<u32>,
    /// The tick this state is of.
    pub tick: u32,
}

/// What a frame draws of a held, standing shield.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShieldDraw {
    /// The charge the shader parameter takes, clamped to 0..1.
    pub charge: f32,
    /// The hit flash, 1 at the hit down to 0 after `FLASH_TICKS`.
    pub flash: f32,
}

/// The shield's function-value parameter: the charge, raised towards 1 by
/// the flash.
impl ShieldDraw {
    pub fn parameter(&self) -> f32 {
        self.charge + (1. - self.charge) * self.flash
    }
}

impl ShieldState {
    /// `None` when nothing is drawn: no shield held, or the field is down.
    /// A non-finite charge draws as empty.
    pub fn draw(&self) -> Option<ShieldDraw> {
        if !self.held || self.down {
            return None;
        }
        let charge = if self.charge.is_finite() { self.charge.clamp(0., 1.) } else { 0. };
        let flash = self.hit_tick.map_or(0., |hit| {
            let age = self.tick.saturating_sub(hit);
            if self.tick < hit || age >= FLASH_TICKS { 0. } else { 1. - age as f32 / FLASH_TICKS as f32 }
        });
        Some(ShieldDraw { charge, flash })
    }
}

/// Where the sim lane's state comes from, one call per extract.
pub type Feed = fn() -> ShieldState;

static FEED: Mutex<Option<Feed>> = Mutex::new(None);

/// Registers (or clears) the sim lane's feed. With none, no shield is held.
pub fn set_feed(feed: Option<Feed>) {
    *FEED.lock().unwrap_or_else(|e| e.into_inner()) = feed;
}

/// The state of the registered feed.
pub fn state() -> ShieldState {
    let feed = *FEED.lock().unwrap_or_else(|e| e.into_inner());
    feed.map_or_else(ShieldState::default, |f| f())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn up(charge: f32) -> ShieldState {
        ShieldState { held: true, charge, down: false, hit_tick: None, tick: 100 }
    }

    #[test]
    fn hidden_when_down_or_not_held() {
        assert!(up(1.).draw().is_some());
        assert!(ShieldState { down: true, ..up(1.) }.draw().is_none());
        assert!(ShieldState { held: false, ..up(1.) }.draw().is_none());
        assert!(ShieldState::default().draw().is_none());
    }

    #[test]
    fn the_charge_drives_the_parameter() {
        for c in [0., 0.25, 1.] {
            assert_eq!(up(c).draw().unwrap().parameter(), c);
        }
        assert_eq!(up(7.).draw().unwrap().charge, 1., "clamped");
        assert_eq!(up(f32::NAN).draw().unwrap().charge, 0.);
    }

    #[test]
    fn the_flash_lasts_its_ticks() {
        let flash = |tick| ShieldState { hit_tick: Some(100), tick, ..up(0.5) }.draw().unwrap().flash;
        assert_eq!(flash(100), 1.);
        assert!(flash(103) > 0. && flash(103) < 1.);
        assert_eq!(flash(100 + FLASH_TICKS - 1) > 0., true);
        assert_eq!(flash(100 + FLASH_TICKS), 0.);
        assert_eq!(flash(99), 0., "a hit in the future is no flash");
        let d = ShieldState { hit_tick: Some(100), ..up(0.5) }.draw().unwrap();
        assert!(d.parameter() > 0.5, "the flash raises the parameter");
    }
}

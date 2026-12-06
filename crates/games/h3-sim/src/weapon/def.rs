//! The numbers the trigger loop reads from a weapon's tag: Halo 2's trigger
//! and barrel fields where they have the same meaning, and the
//! `h3_triggers` sidecar and the `h3_weapon_type` of the `·h3` extension
//! (docs/rewrites/h3-weapons.md, "The extension bytes").
//!
//! Halo 3's definition trigger is `0x90` bytes at `+0x454` and its barrel
//! `0x134` at `+0x460`; the offsets in the field docs are the XEX's.

use sim_tags::generated::Weap;

/// The trigger behaviours (`+6`).
pub mod behavior {
    pub const SPEW: u16 = 0;
    pub const LATCH: u16 = 1;
    pub const LATCH_AUTOFIRE: u16 = 2;
    pub const CHARGE: u16 = 3;
    pub const LATCH_ZOOM: u16 = 4;
    pub const LATCH_ROCKETLAUNCHER: u16 = 5;
    pub const SPEW_CHARGE: u16 = 6;
    pub const SWORD_CHARGE: u16 = 7;
}

/// The weapon types the loop reads (`+0x406`).
pub mod kind {
    pub const PLASMA_PISTOL: u16 = 3;
    /// The Spartan laser.
    pub const SPLASER: u16 = 7;
}

/// What an action of a latch-autofire trigger (`+0x18`, `+0x1a`) does.
pub mod action {
    pub const FIRE: i16 = 0;
    pub const CHARGE: i16 = 1;
    pub const TRACK: i16 = 2;
    pub const FIRE_OTHER: i16 = 3;
}

/// What an overcharged trigger does when its charged time runs out (`+0x24`).
pub mod overcharge {
    pub const EXPLODE: i16 = 1;
    pub const DISCHARGE: i16 = 2;
}

/// One trigger of the definition.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TriggerDef {
    /// `+0`: bit 0 `autofire_single_action_only`.
    pub flags: u32,
    /// `+4`: which input the trigger reads (0 and 1 the triggers, 2 melee).
    pub input: u16,
    /// `+6`: the behaviour ([`behavior`]), from the sidecar.
    pub behavior: u16,
    /// `+8`, `+0xa`: the barrels it drives, -1 for none.
    pub first: i16,
    pub second: i16,
    /// `+0x10`, `+0x14`: the autofire's time and throw.
    pub autofire_time: f32,
    pub autofire_throw: f32,
    /// `+0x18`, `+0x1a`: the second and the first shot's action.
    pub secondary_action: i16,
    pub primary_action: i16,
    /// `+0x1c`, `+0x20`: seconds to charge and to stay charged.
    pub charging_time: f32,
    pub charged_time: f32,
    /// `+0x24`: [`overcharge`].
    pub overcharged_action: i16,
    /// `+0x26`: the held count a released charge needs to fire rather than
    /// cancel. The converter does not carry it (no sidecar field): 0.
    pub cancelled_throw: u16,
    /// `+0x2c`: seconds of spew after a discharge.
    pub spew_time: f32,
    /// `+0x60`: the charge amount's rise per second while charged, from the
    /// sidecar.
    pub drain_rate: f32,
    /// `+0x84`, `+0x88`, `+0x8c`: the lock-on hold, acquire and grace
    /// seconds, from the sidecar.
    pub lock_hold: f32,
    pub lock_acquire: f32,
    pub lock_grace: f32,
}

/// The weapon's tag as the loop reads it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WeaponDef {
    /// `+0x406`: the weapon type, from `h3_weapon_type`.
    pub kind: u16,
    /// `+0x408`: the tracking type (0 none, 1 human, 2 plasma).
    pub tracking: u16,
    pub triggers: Vec<TriggerDef>,
    /// Each barrel's `heat_generated_per_round` (`+0xe4`).
    pub heat_per_round: Vec<f32>,
}

impl WeaponDef {
    /// The definition from the `weap` tag. A weapon with triggers and no
    /// `h3_triggers` element for each has no Halo 3 extension.
    pub fn read(weap: &Weap) -> Result<Self, &'static str> {
        if weap.h3_triggers.len() != weap.triggers.len() {
            return Err("the weapon has no Halo 3 trigger block");
        }
        let triggers = weap
            .triggers
            .iter()
            .zip(&weap.h3_triggers)
            .map(|(t, h)| TriggerDef {
                flags: t.flags,
                input: t.input,
                behavior: h.behavior_h3,
                first: t.primary_barrel_index,
                second: t.secondary_barrel_index,
                autofire_time: t.autofire_time,
                autofire_throw: t.autofire_throw,
                secondary_action: t.secondary_action as i16,
                primary_action: t.primary_action as i16,
                charging_time: t.charging_time,
                charged_time: t.charged_time,
                overcharged_action: t.overcharged_action as i16,
                cancelled_throw: 0,
                spew_time: t.spew_time,
                drain_rate: h.charged_drain_rate,
                lock_hold: h.lock_on_hold_time,
                lock_acquire: h.lock_on_acquire_time,
                lock_grace: h.lock_on_grace_time,
            })
            .collect();
        Ok(WeaponDef {
            kind: weap.h3_weapon_type,
            tracking: weap.tracking_type,
            triggers,
            heat_per_round: weap.barrels.iter().map(|b| b.heat_generated_per_round).collect(),
        })
    }
}

//! Halo 3's shield and body maths (docs/rewrites/h3-bipeds.md, "Shields and
//! damage"), the step `sim-objects` branches to for a Halo 3 biped's hits
//! and recharge.
//!
//! | Module | Holds |
//! |---|---|
//! | [`numbers`] | the numbers read from the tags: [`Info`], [`Effect`], the materials and damage [`Table`] |
//! | [`apply`] | the amount, the shield, the body: `0x8233a1f0`, `0x823396b8`, `0x82339060` under `0x820f43c8` |
//! | [`update`] | the stun countdowns, the recharge and the overshield: `0x820dd9f0` under `0x820dd9e0` |
//! | [`aftermath`] | what a hit leaves once it is settled: a player's movement stun and an EMP's `biped_stun` |
//!
//! [`Halo3Damage`] is the [`DamageStep`] the crate registers
//! ([`crate::register`]).
#![allow(clippy::disallowed_methods, reason = "the XEX fuses; decision 4a")]

use sim_objects::damage_steps::{Aftermath, AftermathHost, AmountIn, AmountOut, Applied, DamageStep, Recharged, Strike, Tick, Unported, Vitals};
use sim_objects::movement::{Kind, MovementModel};
use sim_tags::TagBytes;
use sim_tags::formats::TagFormat;

pub mod aftermath;
pub mod apply;
pub mod numbers;
pub mod update;

#[cfg(test)]
mod tests;

pub use apply::apply;
pub use numbers::{Effect, Group, Info, Material, Table, install_table, reset_table, table, table_in};
pub use update::update;

/// Halo 3's shield and body maths: bipeds only; Halo 3's vehicles run Halo
/// 2's (docs/tools/h3/vehicles.md).
pub struct Halo3Damage;

impl DamageStep for Halo3Damage {
    fn model(&self) -> MovementModel {
        MovementModel::Halo3
    }

    fn serves(&self, kind: Kind) -> bool {
        kind == Kind::Biped
    }

    fn claims(&self, format: TagFormat) -> bool {
        crate::lookup::has_data(format)
    }

    fn amount(&self, tags: &dyn TagBytes, input: &AmountIn) -> Result<AmountOut, Unported> {
        let effect = Effect::read(tags, input.damage).map_err(|_| "the damage effect does not read")?;
        Ok(apply::amount(&effect, input))
    }

    fn apply(&self, tags: &dyn TagBytes, strike: &Strike, vitals: Vitals) -> Result<Applied, Unported> {
        let info = Info::read(tags, strike.info).map_err(|_| "the damage information does not read")?.with_h3_flags(strike.h3_flags);
        let effect = Effect::read(tags, strike.damage).map_err(|_| "the damage effect does not read")?;
        Ok(apply::apply(&info, &effect, &table_in(tags), strike, vitals))
    }

    fn recharge(&self, tags: &dyn TagBytes, tick: &Tick, vitals: Vitals) -> Result<Recharged, Unported> {
        let info = Info::read(tags, tick.info).map_err(|_| "the damage information does not read")?.with_h3_flags(tick.h3_flags);
        Ok(update::update(&info, tick, vitals))
    }

    fn aftermath(&self, tags: &dyn TagBytes, hit: &Aftermath, host: &mut dyn AftermathHost) -> Result<(), Unported> {
        aftermath::aftermath(tags, hit, host)
    }
}

//! What a hit leaves on a Halo 3 biped once Halo 2's damage has taken it
//! (docs/games/h3/bipeds.md, "Shields and damage" and "Stun, impulse and
//! the lunge"): a player's movement stun ([`crate::stun::hit`],
//! `0x82326710..0x82326840`) and the `biped_stun` task an EMP starts
//! ([`crate::stun::start`], **S**: the task's trigger is not traced; the EMP
//! on a `stunned_by_emp_damage` biped is the design's reading).
//!
//! The amount, the shield and body split, the stun timers and the recharge
//! are Halo 2's own (`sim_objects::damage`, `sim_objects::damage_update`) on
//! the numbers the converter writes into Halo 2's fields; this is the one
//! piece of a hit Halo 2 has no code for, and it feeds Halo 3's movement.
//! The impulse is Halo 2's too: the engine's damage code pushes the victim
//! by the damage definition's acceleration on the engine's physics.
//!
//! The numbers the globals hold (`matg` extension `h3_stun_movement_penalty`,
//! `h3_minimum_stun_time`, `h3_maximum_stun_time`) are read from the loaded
//! map's Halo 3 `matg`; with none the penalty is 0 (the speed scale does not
//! slow) and the stun's ticks are not bounded.

use sim_objects::damage_steps::{Aftermath, AftermathHost, DamageStep, Unported};
use sim_objects::movement::{Kind, MovementModel};
use sim_tags::formats::TagFormat;
use sim_tags::generated::{Bipd, Jpt};
use sim_tags::read::{bytes, f32_at};
use sim_tags::{Decode, TagBytes};

use crate::stun::{self, HitNumbers};
use crate::{H3Store, store};

/// `matg` extension offsets of `player_information`'s stun numbers
/// (`crates/formats/tag-defs-data/defs/matg.txt`).
pub const MATG_STUN_PENALTY: u32 = 0x2b0;
pub const MATG_MINIMUM_STUN_TIME: u32 = 0x2bc;
pub const MATG_MAXIMUM_STUN_TIME: u32 = 0x2c0;

/// The sim's ticks a second.
pub const TICKS_PER_SECOND: i16 = 30;
/// The stun's longest time when the globals give none, seconds: far above
/// any retail number, and small enough that its ticks fit a halfword.
pub const UNBOUNDED_SECONDS: f32 = 1000.0;
/// The game mode word of a multiplayer match (the hit stun's gate, **S**:
/// the same word the impulse reads as the campaign when it is 1).
pub const MULTIPLAYER: u8 = 2;
/// `side_effect` of the EMP.
pub const EMP: u16 = 3;

/// The globals' stun numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerStun {
    pub penalty: f32,
    pub minimum_time: f32,
    pub maximum_time: f32,
}

impl PlayerStun {
    /// What the globals give when the source has no Halo 3 `matg`.
    pub const NONE: PlayerStun = PlayerStun { penalty: 0.0, minimum_time: 0.0, maximum_time: UNBOUNDED_SECONDS };

    /// The numbers of the loaded map's Halo 3 `matg`, or [`PlayerStun::NONE`].
    pub fn read(tags: &dyn TagBytes) -> PlayerStun {
        let n = tags.tag_count().min(u32::from(u16::MAX) + 1);
        for i in 0..n {
            let Ok(Some(loc)) = tags.locate(i as u16) else { continue };
            if loc.group == *b"matg" && tags.format_at(loc.address) == TagFormat::Halo3 {
                let float = |offset: u32| bytes(tags, loc.address.wrapping_add(offset), 4).ok().map(|b| f32_at(&b, 0));
                if let (Some(penalty), Some(minimum_time), Some(maximum_time)) =
                    (float(MATG_STUN_PENALTY), float(MATG_MINIMUM_STUN_TIME), float(MATG_MAXIMUM_STUN_TIME))
                {
                    return PlayerStun { penalty, minimum_time, maximum_time };
                }
            }
        }
        PlayerStun::NONE
    }
}

/// The aftermath of one hit on a Halo 3 biped: the hit stun of a player, and
/// the stun task of an EMP.
pub fn aftermath(tags: &dyn TagBytes, hit: &Aftermath, host: &mut dyn AftermathHost) -> Result<(), Unported> {
    let effect = Jpt::decode(tags, hit.damage).map_err(|_| "the damage effect does not read")?;
    let bipd = Bipd::decode(tags, hit.definition).map_err(|_| "the victim's bipd does not read")?;
    let globals = PlayerStun::read(tags);
    let numbers = HitNumbers::of(&effect, globals.minimum_time, globals.maximum_time, TICKS_PER_SECOND);
    let emp = effect.side_effect == EMP && bipd.flags & stun::STUNNED_BY_EMP != 0;
    let seed = host.seed();
    let mut next = seed;
    {
        let Some(held) = host.store(store::KIND) else {
            return Err("the host gives the Halo 3 aftermath no store");
        };
        let Some(h3) = held.as_any_mut().and_then(|a| a.downcast_mut::<H3Store>()) else {
            return Err("the host's store of the Halo 3 kind is not Halo 3's");
        };
        h3.hit_stun(hit.victim, &numbers, globals.penalty, hit.scale, hit.player, hit.game_mode == MULTIPLAYER);
        if emp {
            if let Some(start) = h3.start_stun(hit.victim, &bipd, false, seed) {
                next = start.seed;
            }
        }
    }
    if next != seed {
        host.set_seed(next);
    }
    Ok(())
}

/// Halo 3's hit aftermath on its bipeds, the [`DamageStep`] the crate
/// registers ([`crate::register`]). Vehicles take Halo 2's damage with
/// nothing after it (docs/games/h3/vehicles.md).
pub struct Halo3Hit;

impl DamageStep for Halo3Hit {
    fn model(&self) -> MovementModel {
        MovementModel::Halo3
    }

    fn serves(&self, kind: Kind) -> bool {
        kind == Kind::Biped
    }

    fn aftermath(&self, tags: &dyn TagBytes, hit: &Aftermath, host: &mut dyn AftermathHost) -> Result<(), Unported> {
        aftermath(tags, hit, host)
    }
}

#[cfg(test)]
mod tests {
    use sim_objects::bridge::Entry;
    use sim_objects::damage_steps::DamageSteps;

    use super::*;
    use crate::seam::register_hit_in;

    #[test]
    fn the_registered_step_follows_hits_on_halo_3_bipeds_under_halo_3_only() {
        let mut steps = DamageSteps::default();
        let (h2, h3) = (MovementModel::Halo2, MovementModel::Halo3);
        let route = |s: &DamageSteps, want, data| format!("{:?}", s.route(want, data));
        assert!(route(&steps, h3, h3).starts_with("Gap"), "nothing registered");
        register_hit_in(&mut steps);
        steps.insert(h2, Entry::Off);
        assert_eq!(route(&steps, h3, h3), "Step(halo3)");
        assert_eq!(route(&steps, h3, h2), "Off", "Halo 2's bipeds have nothing after the hit");
        assert!(route(&steps, h2, h3).starts_with("Gap"), "Halo 3's data under Halo 2's match");
        assert!(Halo3Hit.serves(Kind::Biped) && !Halo3Hit.serves(Kind::Vehicle));
    }
}

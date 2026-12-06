//! The numbers Halo 3's shield and body maths read, as plain values
//! (docs/rewrites/h3-bipeds.md, "Data read from Halo 3"): the victim's
//! damage information (`hlmt` `new_damage_info`), the weapon's damage effect
//! (`jpt!`) and the `matg` damage table.

use std::sync::{Arc, RwLock};

use sim_tags::generated::{HlmtNewDamageInfo, Jpt};
use sim_tags::{Decode, Fault, TagBytes};

/// The victim's damage information: Halo 2's `new_damage_info` fields of
/// the same names, Halo 3's numbers (`hlmt +0x60`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Info {
    pub maximum_vitality: f32,
    pub minimum_stun_damage: f32,
    pub stun_time: f32,
    pub recharge_fraction: f32,
    pub maximum_shield_vitality: f32,
    pub shield_minimum_stun_damage: f32,
    pub shield_stun_time: f32,
    pub shield_recharge_velocity: f32,
    pub health_recharge_velocity: f32,
    /// The shield's material name, a string id, for the damage table.
    pub shield_material: u32,
    /// The body's indirect material name, a string id.
    pub indirect_material: u32,
    /// `flags` bits 0 to 8: the bits both games have.
    pub flags: u32,
    /// The `hlmt` root's `h3_damage_flags` ([`h3_flag`]): the information's
    /// own address does not reach the root, so a host that holds the tag
    /// sets them with [`Info::with_h3_flags`].
    pub h3_flags: u32,
}

/// Halo 3's `new_damage_info` flag bits 9 to 14, kept from bit 0 in
/// `h3_damage_flags` (`hlmt` extension).
pub mod h3_flag {
    pub const SHIELD_DEPLETION_IS_PERMANENT: u32 = 1 << 0;
    pub const SHIELD_DEPLETION_FORCE_HARD_PING: u32 = 1 << 1;
    pub const AI_DO_NOT_DAMAGE_WITHOUT_PLAYER: u32 = 1 << 2;
    pub const HEALTH_REGROWS_WHILE_DEAD: u32 = 1 << 3;
    pub const SHIELD_RECHARGE_PLAYS_ONLY_WHEN_EMPTY: u32 = 1 << 4;
    pub const IGNORE_FORCE_MINIMUM_TRANSFER: u32 = 1 << 5;
}

impl Info {
    /// The information at `at`, the data address Halo 2's `d5b60` answers.
    pub fn read(tags: &dyn TagBytes, at: u32) -> Result<Info, Fault> {
        Ok(Info::from_record(&HlmtNewDamageInfo::decode(tags, at)?))
    }

    /// The numbers of a decoded `new_damage_info`.
    pub fn from_record(r: &HlmtNewDamageInfo) -> Info {
        Info {
            maximum_vitality: r.maximum_vitality,
            minimum_stun_damage: r.minimum_stun_damage,
            stun_time: r.stun_time,
            recharge_fraction: r.recharge_fraction,
            maximum_shield_vitality: r.maximum_shield_vitality,
            shield_minimum_stun_damage: r.shield_minimum_stun_damage,
            shield_stun_time: r.shield_stun_time,
            shield_recharge_velocity: r.shield_recharge_velocity,
            health_recharge_velocity: r.health_recharge_velocity,
            shield_material: r.shield_global_material_name.0,
            indirect_material: r.indirect_global_material_name.0,
            flags: r.flags,
            h3_flags: 0,
        }
    }

    /// The same, with the `hlmt` root's `h3_damage_flags`.
    pub fn with_h3_flags(self, h3_flags: u32) -> Info {
        Info { h3_flags, ..self }
    }
}

/// The weapon's damage effect, Halo 2's `jpt!` fields with Halo 3's numbers
/// and the extension's `h3_flags` (docs/rewrites/h3-bipeds.md, "The
/// extension bytes").
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Effect {
    /// `side_effect`: 3 is the EMP.
    pub side_effect: u16,
    /// `damage_flags` (`+0x14`).
    pub flags: u32,
    /// The extension's `h3_flags`: Halo 3's bit 11 and bits 16 to 22, from
    /// bit 0.
    pub h3_flags: u32,
    pub lower_bound: f32,
    pub upper_bound: [f32; 2],
    /// `stun` and `maximum_stun`: the victim's movement stun, which slice 10
    /// reads (`biped_stun`); carried here with the rest of the effect.
    pub stun: f32,
    pub maximum_stun: f32,
    /// `general_damage` and `specific_damage`, string ids.
    pub general: u32,
    pub specific: u32,
}

/// `side_effect` of the EMP.
pub const EMP: u16 = 3;

/// `damage_flags` bits.
pub mod flag {
    pub const ONLY_HURTS_SHIELDS: u32 = 1 << 6;
    pub const SKIPS_SHIELDS: u32 = 1 << 9;
}

/// `h3_flags` bits (Halo 3's `jpt!` flag bit 20, from bit 0 at Halo 3's 11
/// and 16 to 22).
pub mod h3_effect_flag {
    pub const IGNORES_DAMAGE_RESISTANCE: u32 = 1 << 5;
}

impl Effect {
    /// The effect at `at`, the data address of the `jpt!`.
    pub fn read(tags: &dyn TagBytes, at: u32) -> Result<Effect, Fault> {
        Ok(Effect::from_record(&Jpt::decode(tags, at)?))
    }

    /// The numbers of a decoded `jpt!`.
    pub fn from_record(r: &Jpt) -> Effect {
        Effect {
            side_effect: r.side_effect,
            flags: r.damage_flags,
            h3_flags: r.h3_flags,
            lower_bound: r.damage_lower_bound,
            upper_bound: r.damage_upper_bound,
            stun: r.stun,
            maximum_stun: r.maximum_stun,
            general: r.general_damage.0,
            specific: r.specific_damage.0,
        }
    }

    pub fn only_hurts_shields(&self) -> bool {
        self.flags & flag::ONLY_HURTS_SHIELDS != 0
    }

    pub fn skips_shields(&self) -> bool {
        self.flags & flag::SKIPS_SHIELDS != 0
    }

    pub fn ignores_damage_resistance(&self) -> bool {
        self.h3_flags & h3_effect_flag::IGNORES_DAMAGE_RESISTANCE != 0
    }

    pub fn emp(&self) -> bool {
        self.side_effect == EMP
    }
}

/// One damage group of the table: its name and its modifier per armour.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    /// The group's name, a string id.
    pub name: u32,
    /// The modifiers, by the armour's position in [`Table::armours`].
    pub modifiers: Vec<f32>,
}

/// The `matg` damage table (element 0, or element 1 under the game
/// variant's flag, `0x820f5770`): the armour names, and per damage group
/// the modifier of each armour.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub armours: Vec<u32>,
    pub groups: Vec<Group>,
}

impl Table {
    /// The product of the modifiers of `general` and `specific` against
    /// `armour`; a name the table does not hold counts as `1`.
    pub fn modifier(&self, general: u32, specific: u32, armour: u32) -> f32 {
        let one = |name: u32| {
            let at = self.armours.iter().position(|&a| a == armour)?;
            let group = self.groups.iter().find(|g| g.name == name)?;
            group.modifiers.get(at).copied()
        };
        one(general).unwrap_or(1.0) * one(specific).unwrap_or(1.0)
    }
}

static TABLE: RwLock<Option<Arc<Table>>> = RwLock::new(None);

/// Installs the table of the loaded game's globals; until then no armour
/// modifies a hit.
pub fn install_table(table: Table) {
    *TABLE.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(table));
}

/// The installed table, empty when none is.
pub fn table() -> Arc<Table> {
    TABLE.read().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

//! The numbers Halo 3's shield and body maths read, as plain values
//! (docs/rewrites/h3-bipeds.md, "Data read from Halo 3"): the victim's
//! damage information (`hlmt` `new_damage_info`), the weapon's damage effect
//! (`jpt!`) and the `matg` materials and damage table.

use std::sync::{Arc, RwLock};

use sim_tags::generated::{HlmtNewDamageInfo, Jpt};
use sim_tags::read::{bytes, f32_at, i32_at, u32_at};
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
    /// The shield's material name, a string id: Halo 3 resolves it to a
    /// material index (`+0xdc`) at load.
    pub shield_material: u32,
    /// The body's indirect material name, a string id (`+0xde`).
    pub indirect_material: u32,
    /// `flags` bits 0 to 8: the bits both games have ([`info_flag`]).
    pub flags: u32,
    /// The `hlmt` root's `h3_damage_flags` ([`h3_flag`]): the information's
    /// own address does not reach the root, so a host that holds the tag
    /// sets them with [`Info::with_h3_flags`].
    pub h3_flags: u32,
}

/// `new_damage_info` flag bits the damage maths reads (`+0x0` of Halo 3's
/// information).
pub mod info_flag {
    /// `0x820f43c8`: a parent's shield takes a child's hit (`& 1`).
    pub const TAKES_SHIELD_DAMAGE_FOR_CHILDREN: u32 = 1 << 0;
    /// `0x820f43c8`: a parent's body takes a child's hit (`& 2`).
    pub const TAKES_BODY_DAMAGE_FOR_CHILDREN: u32 = 1 << 1;
    /// `0x823394d0`: only a damage effect with `detonates_explosives` hurts
    /// the body (`& 0x20`).
    pub const ONLY_DAMAGED_BY_EXPLOSIVES: u32 = 1 << 5;
    /// `0x82339060`: the body stops at the floor ([`super::super::apply::BODY_FLOOR`])
    /// (`& 0x80`).
    pub const CANNOT_DIE_FROM_DAMAGE: u32 = 1 << 7;
}

/// Halo 3's `new_damage_info` flag bits 9 to 14, kept from bit 0 in
/// `h3_damage_flags` (`hlmt` extension). Where retail reads each bit:
///
/// | Bit | Retail bit | Read at |
/// |---|---|---|
/// | `SHIELD_DEPLETION_IS_PERMANENT` | `0x200` | `0x823367c0`: a depleted shield sets the object's flag bit 4, which locks the recharge (`0x820dd9f0` skips the shield while it is set) |
/// | `SHIELD_DEPLETION_FORCE_HARD_PING` | `0x400` | not read by the apply, the update or the callees traced |
/// | `AI_DO_NOT_DAMAGE_WITHOUT_PLAYER` | `0x800` | `0x820f4f78`, the owner's damage modifier of the amount (the host's) |
/// | `HEALTH_REGROWS_WHILE_DEAD` | `0x1000` | `0x820dd9f0`: a dead object's body still regrows |
/// | `SHIELD_RECHARGE_PLAYS_ONLY_WHEN_EMPTY` | `0x2000` | `0x820dd9f0`: the recharge effect starts only from an empty shield |
/// | `IGNORE_FORCE_MINIMUM_TRANSFER` | `0x4000` | `0x8233c260`, the transfer to riders' damage |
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

    pub fn only_damaged_by_explosives(&self) -> bool {
        self.flags & info_flag::ONLY_DAMAGED_BY_EXPLOSIVES != 0
    }

    pub fn cannot_die_from_damage(&self) -> bool {
        self.flags & info_flag::CANNOT_DIE_FROM_DAMAGE != 0
    }

    pub fn health_regrows_while_dead(&self) -> bool {
        self.h3_flags & h3_flag::HEALTH_REGROWS_WHILE_DEAD != 0
    }

    pub fn shield_recharge_plays_only_when_empty(&self) -> bool {
        self.h3_flags & h3_flag::SHIELD_RECHARGE_PLAYS_ONLY_WHEN_EMPTY != 0
    }

    pub fn shield_depletion_is_permanent(&self) -> bool {
        self.h3_flags & h3_flag::SHIELD_DEPLETION_IS_PERMANENT != 0
    }
}

/// The weapon's damage effect, Halo 2's `jpt!` fields with Halo 3's numbers
/// and the extension's `h3_flags` (docs/rewrites/h3-bipeds.md, "The
/// extension bytes").
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Effect {
    /// `side_effect`: 3 is the EMP.
    pub side_effect: u16,
    /// `category`: 1 is falling, which the difficulty does not scale.
    pub category: u16,
    /// `damage_flags` (`+0x14`).
    pub flags: u32,
    /// The extension's `h3_flags`: Halo 3's bit 11 and bits 16 to 22, from
    /// bit 0.
    pub h3_flags: u32,
    pub lower_bound: f32,
    pub upper_bound: [f32; 2],
    /// The area-of-effect spike bump (`+0x74`), added to the amount of a
    /// record whose spike byte is set.
    pub spike_bump: f32,
    /// `stun`, `maximum_stun` and `stun_time` (`+0x34`, `+0x38`, `+0x3c`):
    /// the player victim's movement stun, which [`crate::stun::hit`] reads;
    /// carried here with the rest of the effect.
    pub stun: f32,
    pub maximum_stun: f32,
    pub stun_time: f32,
    /// `general_damage` and `specific_damage`, string ids.
    pub general: u32,
    pub specific: u32,
}

/// `side_effect` of the EMP.
pub const EMP: u16 = 3;
/// `category` of falling damage.
pub const FALLING: u16 = 1;

/// `damage_flags` bits.
pub mod flag {
    /// `detonates_explosives`: what an `only_damaged_by_explosives` body
    /// takes (`0x823394d0`, `& 0x20`).
    pub const DETONATES_EXPLOSIVES: u32 = 1 << 5;
    /// `0x82339050`: the body takes none of the hit (`& 0x40`).
    pub const ONLY_HURTS_SHIELDS: u32 = 1 << 6;
    /// `0x820f43c8`: the shield takes none of the hit (`& 0x200`).
    pub const SKIPS_SHIELDS: u32 = 1 << 9;
}

/// `h3_flags` bits (Halo 3's `jpt!` flag bit 11 and bits 16 to 22, from
/// bit 0).
pub mod h3_effect_flag {
    /// Halo 3's bit 20 (`0x100000`): `0x823396b8` and `0x823394d0` take no
    /// resistance trait.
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
            category: r.category,
            flags: r.damage_flags,
            h3_flags: r.h3_flags,
            lower_bound: r.damage_lower_bound,
            upper_bound: r.damage_upper_bound,
            spike_bump: r.h3_area_of_effect_spike_damage_bump,
            stun: r.stun,
            maximum_stun: r.maximum_stun,
            stun_time: r.stun_time,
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

    pub fn detonates_explosives(&self) -> bool {
        self.flags & flag::DETONATES_EXPLOSIVES != 0
    }

    pub fn ignores_damage_resistance(&self) -> bool {
        self.h3_flags & h3_effect_flag::IGNORES_DAMAGE_RESISTANCE != 0
    }

    pub fn emp(&self) -> bool {
        self.side_effect == EMP
    }

    pub fn falling(&self) -> bool {
        self.category == FALLING
    }
}

/// One global material (`matg` `materials`): its name and the two armour
/// names the damage table is read with (`+0xc` and `+0x10` of Halo 3's
/// material, `general_armor` and `specific_armor` of the converted one).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Material {
    pub name: u32,
    pub general: u32,
    pub specific: u32,
}

/// One damage name's modifiers: the multiplier of each armour name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    /// The damage name, a string id (`damage_groups` `name`).
    pub name: u32,
    /// `armor_modifiers`: the armour name and its `damage_multiplier`.
    pub modifiers: Vec<(u32, f32)>,
}

/// The `matg` materials and damage table (`0x820f5770`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    /// The global materials, by index.
    pub materials: Vec<Material>,
    /// `damage_table`: the element the game variant picks (element 0, or
    /// element 1 under the variant's bit 7), each a list of damage groups.
    pub elements: Vec<Vec<Group>>,
}

/// The index of the entry whose name is `key` in `items` by retail's search
/// (`0x820f58b0`): halve the span, compare the signed difference of the ids
/// (`0x82337698`) and step past the middle when the key is above it. The
/// names must be sorted as the tool writes them.
fn search<T>(items: &[T], key: u32, name: impl Fn(&T) -> u32) -> Option<usize> {
    let mut base = 0usize;
    let mut n = items.len() as i32;
    while n != 0 {
        let mid = base + (n >> 1) as usize;
        let c = (key as i32).wrapping_sub(name(&items[mid]) as i32);
        if c == 0 {
            return Some(mid);
        }
        if c > 0 {
            base = mid + 1;
            n -= 1;
        }
        n >>= 1;
    }
    None
}

impl Table {
    /// The material at `index`, none for an index outside the block.
    pub fn material(&self, index: i16) -> Option<&Material> {
        usize::try_from(index).ok().and_then(|i| self.materials.get(i))
    }

    /// The material named `name`: the first by position.
    pub fn material_named(&self, name: u32) -> Option<&Material> {
        self.materials.iter().find(|m| m.name == name)
    }

    /// `0x820f5770`: the product, in `f32` from one, of the multiplier of
    /// each armour name found under each damage name found; a name the
    /// table does not hold counts as no factor.
    pub fn modifier(&self, alt: bool, damage: [u32; 2], armour: [u32; 2]) -> f32 {
        let groups = self.elements.get(usize::from(alt)).map_or(&[][..], |g| &g[..]);
        let mut k = 1.0f32;
        for d in damage {
            let Some(g) = search(groups, d, |g| g.name).map(|i| &groups[i]) else { continue };
            for a in armour {
                if let Some(i) = search(&g.modifiers, a, |m| m.0) {
                    k = g.modifiers[i].1 * k;
                }
            }
        }
        k
    }

    /// The table of the `matg` at `at` (Halo 2's layout, which the
    /// converter writes): `damage_table` at `+0xd0` and `materials` at
    /// `+0x150`.
    ///
    /// | Block | Element | Fields |
    /// |---|---|---|
    /// | `damage_table` | `0x8` | `damage_groups` block |
    /// | `damage_groups` | `0xc` | `+0` name, `+4` `armor_modifiers` block |
    /// | `armor_modifiers` | `0x8` | `+0` name, `+4` `damage_multiplier` |
    /// | `materials` | `0xb4` | `+0` name, `+0x10` general, `+0x14` specific armour |
    pub fn read(tags: &dyn TagBytes, at: u32) -> Result<Table, Fault> {
        let root = bytes(tags, at.wrapping_add(0xd0), 8)?;
        let mut elements = Vec::new();
        for e in block_elements(&root, 0, 8)? {
            let groups_ref = bytes(tags, e, 8)?;
            let mut groups = Vec::new();
            for g in block_elements(&groups_ref, 0, 0xc)? {
                let b = bytes(tags, g, 0xc)?;
                let mut modifiers = Vec::new();
                for m in block_elements(&b, 4, 8)? {
                    let mb = bytes(tags, m, 8)?;
                    modifiers.push((u32_at(&mb, 0), f32_at(&mb, 4)));
                }
                groups.push(Group { name: u32_at(&b, 0), modifiers });
            }
            elements.push(groups);
        }
        let mats = bytes(tags, at.wrapping_add(0x150), 8)?;
        let mut materials = Vec::new();
        for m in block_elements(&mats, 0, 0xb4)? {
            let b = bytes(tags, m, 0x18)?;
            materials.push(Material { name: u32_at(&b, 0), general: u32_at(&b, 0x10), specific: u32_at(&b, 0x14) });
        }
        Ok(Table { materials, elements })
    }

    /// The table of the loaded Halo 3 map's `matg`, if the source has one.
    pub fn load(tags: &dyn TagBytes) -> Result<Option<(u32, Table)>, Fault> {
        let n = tags.tag_count().min(u32::from(u16::MAX) + 1);
        for i in 0..n {
            let Some(loc) = tags.locate(i as u16)? else { continue };
            if loc.group == *b"matg" && tags.format_at(loc.address) == sim_tags::formats::TagFormat::Halo3 {
                return Ok(Some((loc.address, Table::read(tags, loc.address)?)));
            }
        }
        Ok(None)
    }
}

/// The element addresses of the block whose count and address are at `o` in
/// `b`: an empty block when the count is zero or less or the address null.
fn block_elements(b: &[u8], o: usize, size: u32) -> Result<Vec<u32>, Fault> {
    let count = i32_at(b, o);
    let at = u32_at(b, o + 4);
    if count <= 0 || at == 0 {
        return Ok(Vec::new());
    }
    if count > sim_tags::read::MAX_ELEMENTS {
        return Err(Fault::Count { at, count });
    }
    Ok((0..count as u32).map(|n| at.wrapping_add(n * size)).collect())
}

/// The installed table and the address of the `matg` it came from (zero
/// for one a host installed by hand).
static TABLE: RwLock<Option<(u32, Arc<Table>)>> = RwLock::new(None);

/// Installs the table of the loaded game's globals.
pub fn install_table(table: Table) {
    *TABLE.write().unwrap_or_else(|e| e.into_inner()) = Some((0, Arc::new(table)));
}

/// The installed table, empty when none is.
pub fn table() -> Arc<Table> {
    TABLE.read().unwrap_or_else(|e| e.into_inner()).as_ref().map(|t| t.1.clone()).unwrap_or_default()
}

/// Forgets the installed table: a map load calls it, and the next hit reads
/// the new map's `matg`.
pub fn reset_table() {
    *TABLE.write().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The installed table, or, when none is, the one read from the Halo 3
/// `matg` the source holds and installed. A source with no such `matg`, or
/// one that does not read, leaves the table empty: a hit then reads no
/// armour.
pub fn table_in(tags: &dyn TagBytes) -> Arc<Table> {
    let held = TABLE.read().unwrap_or_else(|e| e.into_inner()).is_some();
    if !held {
        if let Some((address, loaded)) = Table::load(tags).ok().flatten() {
            *TABLE.write().unwrap_or_else(|e| e.into_inner()) = Some((address, Arc::new(loaded)));
        }
    }
    table()
}

//! Halo 3's melee blows on Halo 2's melee path (docs/games/h3/weapon-sim.md,
//! "Melee"; decision 8): which `jpt!` a strike lands, and the clang of two
//! meleeing weapons.
//!
//! Close enough, not Halo 3 exact (owner, 2026-12-07). The numbers are
//! Halo 3's, read from the converted `weap`: the player blow and the lunge
//! blow in Halo 2's own fields, the empty and clang blows and the clang
//! effect in the weapon extension. The selection is this port's (**D**: the
//! XEX's melee hit selection is not located, slice 1), in this order:
//!
//! | Order | When | Lands |
//! |---|---|---|
//! | 1 | `prevents_melee_attack` (flag bit 9) | nothing |
//! | 2 | the struck unit is meleeing with a weapon of the same kind and the weapon has a clang blow | the clang: neither blow lands, the clang effect plays |
//! | 3 | the strike is a lunge and the weapon has a lunge blow | the lunge blow |
//! | 4 | no rounds, `use_empty_melee_on_empty` (flag bit 20) and an empty blow | the empty blow |
//! | 5 | the strike is hit 1, 2 or 3 of the combo and the weapon names that hit | the combo blow |
//! | 6 | otherwise | the player blow (`player_melee_damage`) |
//!
//! Not here: the combo's timing window (slice 1), and the facts that start a
//! strike, which Halo 2's melee start keeps in the guest. The caller
//! (`sim_bridge::sim_melee`) reads `lunging`, `combo` and `struck_in_melee`
//! at the hit test's target point.

use sim_objects::weapon_steps::{Blow, MeleeIn, MeleeOut};
use sim_tags::generated::Weap;

/// `h3_weapon_flags` bit 9, `prevents_melee_attack`.
pub const PREVENTS_MELEE: u32 = 1 << 9;
/// `h3_weapon_flags` bit 20, `use_empty_melee_on_empty`.
pub const USE_EMPTY_MELEE: u32 = 1 << 20;

/// The step's gap when the weapon is not an extended Halo 3 `weap`.
pub const NO_EXTENSION: &str = "the weapon has no Halo 3 extension (melee blows)";

/// The blows of a weapon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MeleeDef {
    /// `h3_weapon_flags`.
    pub flags: u32,
    /// `player_melee_damage` and `_response`.
    pub player: Blow,
    pub lunge: Blow,
    /// The first, second and third hits of the combo
    /// (`n1st_hit_melee_damage` .. `n3rd_hit_melee_response`).
    pub combo: [Blow; 3],
    pub empty: Blow,
    pub clang: Blow,
    /// The clang effect's datum, `0xffffffff` for none.
    pub clang_effect: u32,
}

impl MeleeDef {
    /// The blows from the `weap` tag; an error when the extension is not
    /// there (its signature is the word the converter writes).
    pub fn read(weap: &Weap) -> Result<Self, &'static str> {
        if weap.extension_signature != sim_tags::EXTENSION_SIGNATURE {
            return Err(NO_EXTENSION);
        }
        Ok(MeleeDef {
            flags: weap.h3_weapon_flags,
            player: Blow { damage: weap.player_melee_damage.datum, response: weap.player_melee_response.datum },
            lunge: Blow { damage: weap.lunge_melee_damage.datum, response: weap.lunge_melee_response.datum },
            combo: [
                Blow { damage: weap.n1st_hit_melee_damage.datum, response: weap.n1st_hit_melee_response.datum },
                Blow { damage: weap.n2nd_hit_melee_damage.datum, response: weap.n2nd_hit_melee_response.datum },
                Blow { damage: weap.n3rd_hit_melee_damage.datum, response: weap.n3rd_hit_melee_response.datum },
            ],
            empty: Blow { damage: weap.empty_melee_damage.datum, response: weap.empty_melee_response.datum },
            clang: Blow { damage: weap.clang_melee_damage.datum, response: weap.clang_melee_response.datum },
            clang_effect: weap.clang_effect.datum,
        })
    }

    /// What a strike does ([the order above](self)).
    pub fn strike(&self, s: &MeleeIn) -> MeleeOut {
        let none = MeleeOut { blow: Blow::NONE, clang: None };
        if self.flags & PREVENTS_MELEE != 0 {
            return none;
        }
        if s.struck_in_melee && self.clang.is_set() {
            return MeleeOut { clang: Some(self.clang_effect), ..none };
        }
        let blow = if s.lunging && self.lunge.is_set() {
            self.lunge
        } else if s.empty && self.flags & USE_EMPTY_MELEE != 0 && self.empty.is_set() {
            self.empty
        } else if let Some(hit) = (s.combo as usize).checked_sub(1).and_then(|i| self.combo.get(i)).filter(|b| b.is_set()) {
            *hit
        } else {
            self.player
        };
        MeleeOut { blow, clang: None }
    }
}

/// Two strikes meet: they clang when each weapon has a clang blow. Both are
/// cancelled then ([`MeleeDef::strike`] answers each side's own view; this
/// is the pair's).
pub fn clangs(a: &MeleeDef, b: &MeleeDef) -> bool {
    a.flags & PREVENTS_MELEE == 0 && b.flags & PREVENTS_MELEE == 0 && a.clang.is_set() && b.clang.is_set()
}

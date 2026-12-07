//! The melee blow rule and the clang over invented tag data
//! (docs/games/h3/notes/2026-12-07-h3-weapons-melee.md). The tags are
//! `weap`s of zeros with the blows set by hand.

use std::sync::Arc;

use sim_objects::movement::MovementModel;
use sim_objects::weapon_steps::{Blow, MeleeIn, MeleeOut, NoHost, WeaponStep, WeaponStepHost};
use sim_tags::generated::Weap;
use sim_tags::{Decode, Fault, TagBytes, TagLoc, TagRef};
use sim_world::Store;

use super::melee::{MeleeDef, NO_EXTENSION, PREVENTS_MELEE, USE_EMPTY_MELEE, clangs};
use super::{Halo3Weapon, NO_WEAPON};

const NONE: u32 = TagRef::<sim_tags::AnyGroup>::NONE;
const PLAYER: Blow = Blow { damage: 1, response: 2 };
const LUNGE: Blow = Blow { damage: 3, response: 4 };
const EMPTY: Blow = Blow { damage: 5, response: 6 };
const CLANG: Blow = Blow { damage: 7, response: 8 };
const EFFECT: u32 = 9;
const COMBO: [Blow; 3] = [Blow { damage: 11, response: 12 }, Blow { damage: 13, response: 14 }, Blow { damage: 15, response: 16 }];

struct Zeros;

impl TagBytes for Zeros {
    fn tag_count(&self) -> u32 {
        0
    }
    fn locate(&self, _: u16) -> Result<Option<TagLoc>, Fault> {
        Ok(None)
    }
    fn read(&self, _: u32, buf: &mut [u8]) -> Result<(), Fault> {
        buf.fill(0);
        Ok(())
    }
}

/// A sword's tag: every blow set, the extension present.
fn sword() -> Weap {
    let mut w = Weap::decode(&Zeros, 0).expect("a weapon of zeros decodes");
    w.extension_signature = sim_tags::EXTENSION_SIGNATURE;
    w.player_melee_damage = TagRef::new(PLAYER.damage);
    w.player_melee_response = TagRef::new(PLAYER.response);
    w.lunge_melee_damage = TagRef::new(LUNGE.damage);
    w.lunge_melee_response = TagRef::new(LUNGE.response);
    w.empty_melee_damage = TagRef::new(EMPTY.damage);
    w.empty_melee_response = TagRef::new(EMPTY.response);
    w.clang_melee_damage = TagRef::new(CLANG.damage);
    w.clang_melee_response = TagRef::new(CLANG.response);
    w.clang_effect = TagRef::new(EFFECT);
    w.n1st_hit_melee_damage = TagRef::new(COMBO[0].damage);
    w.n1st_hit_melee_response = TagRef::new(COMBO[0].response);
    w.n2nd_hit_melee_damage = TagRef::new(COMBO[1].damage);
    w.n2nd_hit_melee_response = TagRef::new(COMBO[1].response);
    w.n3rd_hit_melee_damage = TagRef::new(COMBO[2].damage);
    w.n3rd_hit_melee_response = TagRef::new(COMBO[2].response);
    w
}

fn def(f: impl FnOnce(&mut Weap)) -> MeleeDef {
    let mut w = sword();
    f(&mut w);
    MeleeDef::read(&w).unwrap()
}

fn lands(blow: Blow) -> MeleeOut {
    MeleeOut { blow, clang: None }
}

#[test]
fn the_blows_are_read_from_halo_2_s_fields_and_the_extension() {
    let d = def(|_| {});
    assert_eq!((d.player, d.lunge, d.empty, d.clang, d.clang_effect), (PLAYER, LUNGE, EMPTY, CLANG, EFFECT));
}

#[test]
fn a_plain_strike_lands_the_player_blow() {
    assert_eq!(def(|_| {}).strike(&MeleeIn::default()), lands(PLAYER));
}

#[test]
fn a_lunge_lands_the_lunge_blow_and_falls_back_without_one() {
    let lunge = MeleeIn { lunging: true, ..MeleeIn::default() };
    assert_eq!(def(|_| {}).strike(&lunge), lands(LUNGE));
    let no_lunge = def(|w| w.lunge_melee_damage = TagRef::new(NONE));
    assert_eq!(no_lunge.strike(&lunge), lands(PLAYER));
}

#[test]
fn the_empty_blow_needs_the_flag_no_rounds_and_a_blow() {
    let empty = MeleeIn { empty: true, ..MeleeIn::default() };
    assert_eq!(def(|_| {}).strike(&empty), lands(PLAYER), "no flag");
    let flagged = |w: &mut Weap| w.h3_weapon_flags = USE_EMPTY_MELEE;
    assert_eq!(def(flagged).strike(&empty), lands(EMPTY));
    assert_eq!(def(flagged).strike(&MeleeIn::default()), lands(PLAYER), "rounds loaded");
    let bare = def(|w| {
        flagged(w);
        w.empty_melee_damage = TagRef::new(NONE);
    });
    assert_eq!(bare.strike(&empty), lands(PLAYER), "no empty blow");
}

#[test]
fn the_combo_hits_are_read_and_land_by_their_number() {
    let d = def(|_| {});
    assert_eq!(d.combo, COMBO);
    for (i, blow) in COMBO.iter().enumerate() {
        let hit = MeleeIn { combo: i as u8 + 1, ..MeleeIn::default() };
        assert_eq!(d.strike(&hit), lands(*blow), "hit {}", i + 1);
    }
    assert_eq!(d.strike(&MeleeIn { combo: 0, ..MeleeIn::default() }), lands(PLAYER), "no combo");
    assert_eq!(d.strike(&MeleeIn { combo: 4, ..MeleeIn::default() }), lands(PLAYER), "past the chain");
}

#[test]
fn a_combo_hit_the_weapon_does_not_name_lands_the_player_blow() {
    let d = def(|w| w.n2nd_hit_melee_damage = TagRef::new(NONE));
    assert_eq!(d.strike(&MeleeIn { combo: 2, ..MeleeIn::default() }), lands(PLAYER));
    assert_eq!(d.strike(&MeleeIn { combo: 3, ..MeleeIn::default() }), lands(COMBO[2]));
}

#[test]
fn a_lunge_and_the_empty_blow_come_before_a_combo_hit() {
    let d = def(|w| w.h3_weapon_flags = USE_EMPTY_MELEE);
    assert_eq!(d.strike(&MeleeIn { lunging: true, combo: 1, ..MeleeIn::default() }), lands(LUNGE));
    assert_eq!(d.strike(&MeleeIn { empty: true, combo: 1, ..MeleeIn::default() }), lands(EMPTY));
}

#[test]
fn a_lunge_comes_before_the_empty_blow() {
    let d = def(|w| w.h3_weapon_flags = USE_EMPTY_MELEE);
    assert_eq!(d.strike(&MeleeIn { lunging: true, empty: true, ..MeleeIn::default() }), lands(LUNGE));
}

#[test]
fn two_meleeing_weapons_clang_and_neither_blow_lands() {
    let s = MeleeIn { lunging: true, struck_in_melee: true, ..MeleeIn::default() };
    assert_eq!(def(|_| {}).strike(&s), MeleeOut { blow: Blow::NONE, clang: Some(EFFECT) });
}

#[test]
fn a_weapon_without_a_clang_blow_trades_normally() {
    let d = def(|w| w.clang_melee_damage = TagRef::new(NONE));
    assert_eq!(d.strike(&MeleeIn { struck_in_melee: true, ..MeleeIn::default() }), lands(PLAYER));
}

#[test]
fn a_weapon_that_prevents_melee_lands_nothing_and_does_not_clang() {
    let d = def(|w| w.h3_weapon_flags = PREVENTS_MELEE);
    assert_eq!(d.strike(&MeleeIn { struck_in_melee: true, ..MeleeIn::default() }), lands(Blow::NONE));
    assert_eq!(d.strike(&MeleeIn::default()), lands(Blow::NONE));
}

#[test]
fn a_pair_clangs_only_when_both_have_a_clang_blow_and_may_melee() {
    let sword = def(|_| {});
    let rifle = def(|w| w.clang_melee_damage = TagRef::new(NONE));
    let shut = def(|w| w.h3_weapon_flags = PREVENTS_MELEE);
    assert!(clangs(&sword, &sword));
    assert!(!clangs(&sword, &rifle) && !clangs(&rifle, &sword));
    assert!(!clangs(&sword, &shut));
}

#[test]
fn a_weapon_without_the_extension_is_a_named_gap() {
    let mut w = sword();
    w.extension_signature = 0;
    assert_eq!(MeleeDef::read(&w), Err(NO_EXTENSION));
}

struct Host(Option<Arc<Weap>>);

impl WeaponStepHost for Host {
    fn store(&mut self, _: u16) -> Option<&mut dyn Store> {
        None
    }
    fn weapon(&mut self, _: u32) -> Option<Arc<Weap>> {
        self.0.clone()
    }
}

#[test]
fn the_step_answers_the_strike_from_the_tag() {
    let step = Halo3Weapon;
    assert_eq!(step.model(), MovementModel::Halo3);
    let mut host = Host(Some(Arc::new(sword())));
    let clang = MeleeIn { struck_in_melee: true, ..MeleeIn::default() };
    assert_eq!(step.melee(1, &clang, &mut host), Ok(MeleeOut { blow: Blow::NONE, clang: Some(EFFECT) }));
    assert_eq!(step.melee(1, &MeleeIn::default(), &mut host), Ok(lands(PLAYER)));
}

#[test]
fn the_step_is_a_gap_without_a_weapon_record() {
    assert_eq!(Halo3Weapon.melee(1, &MeleeIn::default(), &mut NoHost), Err(NO_WEAPON));
}

#[test]
fn the_step_dashes_a_lunge_and_honours_the_plain_dash_flag() {
    use sim_objects::weapon_steps::LungeIn;
    let near = LungeIn { lunging: false, offset: [1.0, 0.0, 0.0], velocity: [0.0; 3] };
    let mut host = Host(Some(Arc::new(sword())));
    let v = Halo3Weapon.lunge(1, &near, &mut host).unwrap().expect("a plain strike dashes");
    assert!(v[0] > 0.0 && v[1] == 0.0);
    let mut w = sword();
    w.h3_secondary_flags = crate::dash::NON_LUNGE_DASH_DISABLED;
    let mut host = Host(Some(Arc::new(w)));
    assert_eq!(Halo3Weapon.lunge(1, &near, &mut host), Ok(None));
    assert!(Halo3Weapon.lunge(1, &LungeIn { lunging: true, ..near }, &mut host).unwrap().is_some());
    let far = LungeIn { lunging: true, offset: [9.0, 0.0, 0.0], velocity: [0.0; 3] };
    assert_eq!(Halo3Weapon.lunge(1, &far, &mut host), Ok(None));
}

#[test]
fn the_lunge_is_a_gap_without_a_weapon_record_or_the_extension() {
    use sim_objects::weapon_steps::LungeIn;
    assert_eq!(Halo3Weapon.lunge(1, &LungeIn::default(), &mut NoHost), Err(NO_WEAPON));
    let mut w = sword();
    w.extension_signature = 0;
    let mut host = Host(Some(Arc::new(w)));
    assert_eq!(Halo3Weapon.lunge(1, &LungeIn::default(), &mut host), Err(NO_EXTENSION));
}

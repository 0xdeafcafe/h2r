//! The world's `H3` store (docs/games/h3/bipeds.md, "Saves, networking
//! and determinism"): one [`H3Object`] per biped whose definition is in
//! Halo 3's format, by handle, saved as one section of fixed layout and
//! covered by the world hash.

use std::any::Any;
use std::collections::BTreeMap;

use sim_objects::steps::{Contacts, Motion};
use sim_tags::formats::TagFormat;
use sim_tags::generated::Bipd;
use sim_world::{Reader, RestoreError, Store, Writer};

use crate::grenade::GrenadeState;
use crate::projectile::state::ProjectileState;
use crate::state::H3Object;
use crate::weapon::WeaponState;
use crate::{Step, biped, lookup};

/// The section's kind: the first of `sim-world`'s game kinds
/// (`sim_world::kind::GAME_FIRST`).
pub const KIND: u16 = sim_world::kind::GAME_FIRST;

/// The section's layout version.
pub const VERSION: u16 = 6;

/// The Halo 3 bipeds', weapons' and units' grenade state.
#[derive(Debug, Default)]
pub struct H3Store {
    pub(crate) objects: BTreeMap<u32, H3Object>,
    pub(crate) weapons: BTreeMap<u32, WeaponState>,
    pub(crate) grenades: BTreeMap<u32, GrenadeState>,
    pub(crate) projectiles: BTreeMap<u32, ProjectileState>,
}

/// What a saved section holds.
struct Saved {
    objects: BTreeMap<u32, H3Object>,
    weapons: BTreeMap<u32, WeaponState>,
    grenades: BTreeMap<u32, GrenadeState>,
    projectiles: BTreeMap<u32, ProjectileState>,
}

impl H3Store {
    pub fn new() -> Self {
        Self::default()
    }

    /// The state of `handle`, if it is a Halo 3 biped.
    pub fn get(&self, handle: u32) -> Option<&H3Object> {
        self.objects.get(&handle)
    }

    /// Every Halo 3 biped, by handle.
    pub fn objects(&self) -> impl Iterator<Item = &H3Object> {
        self.objects.values()
    }

    /// The lookup at object creation: a biped whose definition is in
    /// `format` starts standing with full shields when that format is
    /// Halo 3's (`true`); any other is not kept (`false`).
    pub fn create(&mut self, handle: u32, format: TagFormat) -> bool {
        if !lookup::has_data(format) {
            return false;
        }
        self.objects.insert(handle, H3Object::standing(handle));
        true
    }

    /// The object `handle` is deleted: a biped, a weapon or a unit that
    /// held grenades.
    pub fn remove(&mut self, handle: u32) {
        self.objects.remove(&handle);
        self.weapons.remove(&handle);
        sim_objects::hud_aux::forget_charge(handle);
        self.grenades.remove(&handle);
        self.projectiles.remove(&handle);
    }

    /// The state of the projectile `handle`, if the step has run on it.
    pub fn projectile(&self, handle: u32) -> Option<&ProjectileState> {
        self.projectiles.get(&handle)
    }

    /// Every Halo 3 projectile's state, by handle.
    pub fn projectiles(&self) -> impl Iterator<Item = &ProjectileState> {
        self.projectiles.values()
    }

    /// The state of the projectile `handle`; on its first step it starts
    /// flying with `spin`.
    pub fn projectile_mut(&mut self, handle: u32, spin: impl FnOnce() -> f32) -> &mut ProjectileState {
        self.projectiles.entry(handle).or_insert_with(|| ProjectileState::new(handle, spin()))
    }

    /// The grenade state of the unit `handle`, if it has taken any.
    pub fn grenade(&self, handle: u32) -> Option<&GrenadeState> {
        self.grenades.get(&handle)
    }

    /// Every unit's grenade state, by handle.
    pub fn grenades(&self) -> impl Iterator<Item = &GrenadeState> {
        self.grenades.values()
    }

    /// The grenade state of the unit `handle`, started with none when it
    /// has none.
    pub fn grenade_mut(&mut self, handle: u32) -> &mut GrenadeState {
        self.grenades.entry(handle).or_insert_with(|| GrenadeState::new(handle))
    }

    /// The unit `handle` is deleted: its grenade state goes.
    pub fn remove_grenades(&mut self, handle: u32) {
        self.grenades.remove(&handle);
    }

    /// The state of `handle`, if it is a Halo 3 weapon the step has run.
    pub fn weapon(&self, handle: u32) -> Option<&WeaponState> {
        self.weapons.get(&handle)
    }

    /// Every Halo 3 weapon, by handle.
    pub fn weapons(&self) -> impl Iterator<Item = &WeaponState> {
        self.weapons.values()
    }

    /// The state of the weapon `handle`, started at rest with `triggers`
    /// triggers when it has none (or when its definition's trigger count
    /// changed under it).
    pub fn weapon_mut(&mut self, handle: u32, triggers: usize) -> &mut WeaponState {
        let state = self.weapons.entry(handle).or_insert_with(|| WeaponState::new(handle, triggers));
        if state.triggers.len() != triggers.min(crate::weapon::state::MAX_TRIGGERS) {
            *state = WeaponState::new(handle, triggers);
        }
        state
    }

    /// The `biped_stun` task starts on `handle` (`0x82395740`,
    /// [`crate::stun::start`]): its count is stored and the step damps the
    /// ground change by it until it runs out. `physics_dead` is whether the
    /// object's physics mode is the dead one (`+0x4c2 == 3`); `seed` is the
    /// shared random stream's word. `None` when `handle` is not a Halo 3
    /// biped. The result's `dead_physics` is the motor's switch to its dead
    /// mode, which the host does not take yet (docs/games/h3/bipeds.md,
    /// "Stun, impulse and the lunge").
    pub fn start_stun(&mut self, handle: u32, bipd: &Bipd, physics_dead: bool, seed: u32) -> Option<crate::stun::Start> {
        let object = self.objects.get_mut(&handle)?;
        let start = crate::stun::start(bipd.stun_duration, bipd.flags & crate::stun::DEAD_PHYSICS_WHEN_STUNNED != 0, physics_dead, seed);
        object.stun_ticks = u16::from(start.ticks);
        Some(start)
    }

    /// A player's hit stun on `handle` ([`crate::stun::hit`]): the term and
    /// its ticks gain, and the globals' `penalty` is kept for the speed
    /// scale. `None` when `handle` is not a Halo 3 biped or the hit does not
    /// stun (not a player, not a match of mode 2, a damage with no stun).
    pub fn hit_stun(
        &mut self,
        handle: u32,
        numbers: &crate::stun::HitNumbers,
        penalty: f32,
        scale: f32,
        player: bool,
        multiplayer: bool,
    ) -> Option<crate::stun::Hit> {
        let object = self.objects.get_mut(&handle)?;
        let held = crate::stun::Hit { term: object.stun_term(), ticks: object.hit_stun_ticks };
        let next = crate::stun::hit(held, numbers, scale, player, multiplayer)?;
        object.set_stun_term(next.term);
        object.hit_stun_ticks = next.ticks;
        object.stun_penalty_bits = penalty.to_bits();
        Some(next)
    }

    /// One tick of `handle`'s step; `None` when `handle` is not a Halo 3
    /// biped.
    pub fn step(&mut self, handle: u32) -> Option<Step> {
        Some(biped::step(self.objects.get_mut(&handle)?))
    }

    /// One tick of `handle` with its motion and `bipd` (the ground mode);
    /// `None` when `handle` is not a Halo 3 biped.
    pub fn step_with(&mut self, handle: u32, motion: &mut Motion, bipd: &Bipd) -> Option<Step> {
        Some(biped::step_with(self.objects.get_mut(&handle)?, motion, bipd))
    }

    /// [`H3Store::step_with`] with the contacts of the host's move: the
    /// ground comes from them and the ground mode's transitions run.
    pub fn step_contacts(&mut self, handle: u32, motion: &mut Motion, bipd: &Bipd, contacts: &Contacts) -> Option<Step> {
        Some(biped::step_contacts(self.objects.get_mut(&handle)?, motion, bipd, contacts))
    }
}

impl Store for H3Store {
    fn kind(&self) -> u16 {
        KIND
    }
    fn version(&self) -> u16 {
        VERSION
    }
    fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.u32(self.objects.len() as u32);
        for o in self.objects.values() {
            o.write(&mut w);
        }
        w.u32(self.weapons.len() as u32);
        for weapon in self.weapons.values() {
            weapon.write(&mut w);
        }
        w.u32(self.grenades.len() as u32);
        for g in self.grenades.values() {
            g.write(&mut w);
        }
        w.u32(self.projectiles.len() as u32);
        for p in self.projectiles.values() {
            p.write(&mut w);
        }
        w.finish()
    }
    fn decode(&self, version: u16, body: &[u8]) -> Result<Box<dyn Any + Send>, RestoreError> {
        if version != VERSION {
            return Err(RestoreError::SectionVersion { kind: KIND, version });
        }
        let mut r = Reader::new(body);
        let n = r.u32()?;
        let mut objects = BTreeMap::new();
        for _ in 0..n {
            let o = H3Object::read(&mut r)?;
            if objects.last_key_value().is_some_and(|(k, _)| *k >= o.handle) {
                return Err(RestoreError::Corrupt { kind: KIND, what: "objects out of handle order" });
            }
            objects.insert(o.handle, o);
        }
        let n = r.u32()?;
        let mut weapons = BTreeMap::new();
        for _ in 0..n {
            let weapon = WeaponState::read(&mut r)?;
            if weapons.last_key_value().is_some_and(|(k, _)| *k >= weapon.handle) {
                return Err(RestoreError::Corrupt { kind: KIND, what: "weapons out of handle order" });
            }
            weapons.insert(weapon.handle, weapon);
        }
        let n = r.u32()?;
        let mut grenades = BTreeMap::new();
        for _ in 0..n {
            let g = GrenadeState::read(&mut r)?;
            if grenades.last_key_value().is_some_and(|(k, _)| *k >= g.handle) {
                return Err(RestoreError::Corrupt { kind: KIND, what: "grenade states out of handle order" });
            }
            grenades.insert(g.handle, g);
        }
        let n = r.u32()?;
        let mut projectiles = BTreeMap::new();
        for _ in 0..n {
            let p = ProjectileState::read(&mut r)?;
            if projectiles.last_key_value().is_some_and(|(k, _)| *k >= p.handle) {
                return Err(RestoreError::Corrupt { kind: KIND, what: "projectile states out of handle order" });
            }
            projectiles.insert(p.handle, p);
        }
        r.end(KIND)?;
        Ok(Box::new(Saved { objects, weapons, grenades, projectiles }))
    }
    fn install(&mut self, state: Box<dyn Any + Send>) {
        if let Ok(saved) = state.downcast::<Saved>() {
            self.objects = saved.objects;
            self.weapons = saved.weapons;
            self.grenades = saved.grenades;
            self.projectiles = saved.projectiles;
        }
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }
}

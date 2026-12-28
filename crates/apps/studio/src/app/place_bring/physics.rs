//! The physics a vehicle of another game runs on the open level
//! (docs/apps/studio/other-games.md, "Physics"): its own game's, or those of
//! a Halo 2 vehicle of its type. A map holds one of each vehicle, so the
//! choice is the vehicle's, for every one the level places.
//!
//! The take that brings the vehicle names the choice (`TakeOp::drive`). One
//! made before Save wrote the take is kept here until it does.

use std::collections::BTreeMap;
use std::sync::Arc;

use ::tags::repo::TagKey;
use ::workspace::GameSet;
use ::workspace::edits::{key_text, parse_key};
use ::workspace::journal::Note;
use ::workspace::patches::Patch;
use h1_store::key::Game;

use super::super::App;
use super::super::cross_game::game_of;
use super::super::tag_tree::leaf;
use super::{key_of, same};

/// The choice a vehicle has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Physics {
    /// Whose vehicle it is.
    pub game: Game,
    pub name: String,
    /// The Halo 2 vehicle it runs as, when it runs Halo 2's.
    pub halo2: TagKey,
    /// Whether it does.
    pub on: bool,
}

/// What the takes of the packages say, as they were last read.
#[derive(Debug)]
struct Saved {
    set: Arc<GameSet>,
    map: String,
    drives: BTreeMap<TagKey, TagKey>,
}

/// The choices of the open level's vehicles.
#[derive(Debug, Default)]
pub(super) struct Choices {
    /// Those no take has yet. `None` is the vehicle's own physics.
    made: BTreeMap<TagKey, Option<TagKey>>,
    saved: Option<Saved>,
}

/// Whether `p` brings `key` into `map`.
pub(super) fn brings(p: &Patch, key: &TagKey, map: &str) -> bool {
    p.on && p.take.is_some() && p.maps.takes(map) && p.key().is_ok_and(|k| same(&k, key))
}

impl App {
    /// The choice the vehicle `id` names has. `None` for a thing with none:
    /// Halo 2's own, a turret, one the open map itself holds, one whose game
    /// runs Halo 2's physics as it is, one of a level that takes nothing. So
    /// it is while the other game's things are still being read, which this
    /// starts.
    pub fn physics_of(&mut self, id: &str) -> Option<Physics> {
        let key = key_of(id)?;
        let game = game_of(&key).filter(|_| key.group.0 == *b"vehi")?;
        if self.bring_refusal().is_some() || self.placing_tag(id).is_ok_and(|_| self.coming_tag(id).is_none()) {
            return None;
        }
        if self.other_games.held(game).is_none() {
            self.other_game(game);
        }
        let thing = self.other_games.held(game)?.get(&format!("tag:{}", key_text(&key)))?;
        let (name, usual) = (thing.name.clone(), thing.physics.clone()?.ok()?);
        let on = self.drive_of(&key);
        Some(Physics { game, name, on: on.is_some(), halo2: on.unwrap_or(usual) })
    }

    /// The Halo 2 vehicle whose physics `key` runs, when it runs Halo 2's.
    pub(super) fn drive_of(&mut self, key: &TagKey) -> Option<TagKey> {
        if let Some(made) = self.place_bring.physics.made.get(key) {
            return made.clone();
        }
        let map = self.session.map_name()?.to_owned();
        let set = self.package_set();
        let fresh = self.place_bring.physics.saved.as_ref().is_some_and(|s| Arc::ptr_eq(&s.set, &set) && s.map == map);
        if !fresh {
            let drives = self.drives_saved(&map);
            self.place_bring.physics.saved = Some(Saved { set, map, drives });
        }
        self.place_bring.physics.saved.as_ref()?.drives.get(key).cloned()
    }

    /// The Halo 2 vehicles the packages in use say `map`'s own run.
    fn drives_saved(&self, map: &str) -> BTreeMap<TagKey, TagKey> {
        let mut drives = BTreeMap::new();
        for package in self.stack_packages() {
            for p in self.patches_read(&package).unwrap_or_default() {
                let drive = p.take.as_ref().and_then(|t| parse_key(t.drive.as_deref()?).ok());
                if let (Some(drive), Ok(key)) = (drive, p.key())
                    && brings(&p, &key, map)
                {
                    drives.entry(key).or_insert(drive);
                }
            }
        }
        drives
    }

    /// What [`App::drive_of`] says of each vehicle, read once for a build.
    pub(super) fn drives_now(&self) -> impl Fn(&TagKey) -> Option<TagKey> + '_ {
        let saved = self.session.map_name().map(|map| self.drives_saved(map)).unwrap_or_default();
        move |key| match self.place_bring.physics.made.get(key) {
            Some(made) => made.clone(),
            None => saved.get(key).cloned(),
        }
    }

    /// Run the vehicle `id` on Halo 2's physics, or on its own game's. Takes
    /// that bring it already are written at once, each as a change of its
    /// package; Save writes the choice with one that is still to come. What
    /// it did, or nothing when it was so.
    pub fn set_physics(&mut self, id: &str, halo2: bool) -> Result<Option<String>, String> {
        let p = self.physics_of(id).ok_or_else(|| format!("{id} has one physics here, and no other to choose"))?;
        if p.on == halo2 {
            return Ok(None);
        }
        let key = key_of(id).ok_or_else(|| format!("{id} names no tag"))?;
        let map = self.session.map_name().ok_or("no map is open")?.to_owned();
        let drive = halo2.then(|| p.halo2.clone());
        let said = match &drive {
            Some(as_) => format!("{} runs Halo 2's physics on {map}, as the {}", p.name, leaf(&as_.path)),
            None => format!("{} runs {}'s own physics on {map}", p.name, p.game.label()),
        };
        let mut written = false;
        for package in self.stack_packages() {
            let mut list = self.patches_read(&package)?;
            let mut changed = false;
            for patch in list.iter_mut().filter(|patch| brings(patch, &key, &map)) {
                if let Some(take) = &mut patch.take {
                    take.drive = drive.as_ref().map(key_text);
                    changed = true;
                }
            }
            if changed {
                let note = Note { name: Some(said.clone()), ..Note::default() };
                self.patches_write_recorded(&package, &list, note, Vec::new())?;
                written = true;
            }
        }
        if written {
            self.place_bring.physics.made.remove(&key);
            return Ok(Some(said));
        }
        self.place_bring.physics.made.insert(key, drive);
        Ok(Some(format!("{said}. Save puts it in the level's package")))
    }

    /// The takes have the choices that waited for them.
    pub(super) fn physics_saved(&mut self) {
        self.place_bring.physics.made.clear();
    }
}

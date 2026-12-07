//! The world's `H1` store (docs/games/h1/physics.md, "Saves and
//! networking"): one [`H1Object`] per object whose definition names an
//! `h1mv` entry, by handle, saved as one section of fixed layout.
//!
//! The entries the objects name are derived: read from the tags at
//! creation ([`H1Store::create`]), neither saved nor hashed, and dropped
//! when the map epoch moves ([`sim_world::map_epoch`]).

use std::any::Any;
use std::collections::BTreeMap;

use h1_contract::physics::entry::Read;
use sim_tags::{TagBytes, TagLoc};
use sim_world::{Reader, RestoreError, Store, Writer};

use crate::lookup::{self, LookupError};
use crate::state::{Body, H1Object};
use crate::world::World;
use crate::{Step, biped, vehicle};

/// The section's kind: the second of `sim-world`'s game kinds
/// (`sim_world::kind::GAME_FIRST`; `h3-sim` takes the first).
pub const KIND: u16 = sim_world::kind::GAME_FIRST + 1;

/// The section's layout version.
pub const VERSION: u16 = 2;

/// The Halo 1 objects' state, and the entries they name.
#[derive(Debug, Default)]
pub struct H1Store {
    pub(crate) objects: BTreeMap<u32, H1Object>,
    /// Derived: the entries read at creation, by datum, for the map epoch
    /// in `epoch`.
    entries: BTreeMap<u32, Read>,
    epoch: u64,
}

impl H1Store {
    pub fn new() -> Self {
        Self::default()
    }

    /// The state of `handle`, if it is a Halo 1 object.
    pub fn get(&self, handle: u32) -> Option<&H1Object> {
        self.objects.get(&handle)
    }

    /// Every Halo 1 object, by handle.
    pub fn objects(&self) -> impl Iterator<Item = &H1Object> {
        self.objects.values()
    }

    /// The lookup at object creation: when the definition `definition`
    /// carries the mark, its entry is read and the object starts at rest;
    /// `Ok(false)` for a definition with no mark (a Halo 2 object). A mark
    /// whose entry does not read is the error.
    pub fn create(&mut self, tags: &impl TagBytes, handle: u32, definition: TagLoc) -> Result<bool, LookupError> {
        let Some(datum) = lookup::marked(tags, definition.address)? else {
            return Ok(false);
        };
        let epoch = sim_world::map_epoch();
        if self.epoch != epoch {
            self.entries.clear();
            self.epoch = epoch;
        }
        if !self.entries.contains_key(&datum) {
            let (_, read) = lookup::entry(tags, datum)?;
            self.entries.insert(datum, read);
        }
        let object = H1Object::at_rest(handle, datum, &self.entries[&datum]);
        self.objects.insert(handle, object);
        Ok(true)
    }

    /// The object `handle` is deleted.
    pub fn remove(&mut self, handle: u32) {
        self.objects.remove(&handle);
    }

    /// One tick of `handle`'s step over `world`; `None` when `handle` is
    /// not a Halo 1 object, or its entry is not read in this map epoch
    /// (a restored world reads it again through [`H1Store::create`]).
    pub fn step(&mut self, handle: u32, world: &mut dyn World) -> Option<Step> {
        let object = self.objects.get_mut(&handle)?;
        let read = self.entries.get(&object.entry)?;
        Some(match object.body {
            Body::Vehicle(_) => vehicle::step(object, read, world),
            // The biped step reads the unit's words the host holds: it
            // runs through [`H1Store::step_biped`].
            Body::Biped(_) => Step::Unported(biped::NO_FRAME),
        })
    }

    /// One tick of the biped `handle`'s step ([`biped::step`]) with the
    /// object words the host holds (`frame`), the game globals it reads and
    /// the stages of later slices; `None` as for [`H1Store::step`], and for
    /// a vehicle.
    pub fn step_biped(
        &mut self,
        handle: u32,
        frame: &mut biped::Frame,
        globals: &biped::Globals,
        stages: &mut dyn biped::Stages,
        world: &mut dyn World,
    ) -> Option<Step> {
        let object = self.objects.get_mut(&handle)?;
        let read = self.entries.get(&object.entry)?;
        matches!(object.body, Body::Biped(_)).then(|| biped::step(object, read, frame, globals, stages, world))
    }

    /// One tick of the biped `handle`'s step with the ported physics
    /// ([`biped::Walk`]: `0x4b9d0`'s block and `0x49600`'s target) in
    /// front of the host's `stages`; `None` as for [`H1Store::step_biped`].
    pub fn step_walk(
        &mut self,
        handle: u32,
        frame: &mut biped::Frame,
        globals: &biped::Globals,
        stages: &mut dyn biped::Stages,
        world: &mut dyn World,
    ) -> Option<Step> {
        let object = self.objects.get_mut(&handle)?;
        let read = self.entries.get(&object.entry)?;
        if !matches!(object.body, Body::Biped(_)) {
            return None;
        }
        let Some(tag) = biped::drive::Tag::of(read) else {
            return Some(Step::Unported(biped::drive::NO_TAG));
        };
        let mut walk = biped::Walk { tag, globals: *globals, handle, host: stages };
        Some(biped::step(object, read, frame, globals, &mut walk, world))
    }

    fn encode_objects(objects: &BTreeMap<u32, H1Object>) -> Vec<u8> {
        let mut w = Writer::new();
        w.u32(objects.len() as u32);
        for o in objects.values() {
            o.write(&mut w);
        }
        w.finish()
    }
}

impl Store for H1Store {
    fn kind(&self) -> u16 {
        KIND
    }
    fn version(&self) -> u16 {
        VERSION
    }
    fn encode(&self) -> Vec<u8> {
        Self::encode_objects(&self.objects)
    }
    fn decode(&self, version: u16, body: &[u8]) -> Result<Box<dyn Any + Send>, RestoreError> {
        if version != VERSION {
            return Err(RestoreError::SectionVersion { kind: KIND, version });
        }
        let mut r = Reader::new(body);
        let n = r.u32()?;
        let mut objects = BTreeMap::new();
        for _ in 0..n {
            let o = H1Object::read(&mut r)?;
            if objects.last_key_value().is_some_and(|(k, _)| *k >= o.handle) {
                return Err(RestoreError::Corrupt { kind: KIND, what: "objects out of handle order" });
            }
            objects.insert(o.handle, o);
        }
        r.end(KIND)?;
        Ok(Box::new(objects))
    }
    fn install(&mut self, state: Box<dyn Any + Send>) {
        if let Ok(objects) = state.downcast::<BTreeMap<u32, H1Object>>() {
            self.objects = *objects;
        }
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }
}

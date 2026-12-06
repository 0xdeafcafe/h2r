//! The world's `H3` store (docs/rewrites/h3-bipeds.md, "Saves, networking
//! and determinism"): one [`H3Object`] per biped whose definition is in
//! Halo 3's format, by handle, saved as one section of fixed layout and
//! covered by the world hash.

use std::any::Any;
use std::collections::BTreeMap;

use sim_objects::steps::{Contacts, Motion};
use sim_tags::formats::TagFormat;
use sim_tags::generated::Bipd;
use sim_world::{Reader, RestoreError, Store, Writer};

use crate::state::H3Object;
use crate::{Step, biped, lookup};

/// The section's kind: the first of `sim-world`'s game kinds
/// (`sim_world::kind::GAME_FIRST`).
pub const KIND: u16 = sim_world::kind::GAME_FIRST;

/// The section's layout version.
pub const VERSION: u16 = 2;

/// The Halo 3 bipeds' state.
#[derive(Debug, Default)]
pub struct H3Store {
    pub(crate) objects: BTreeMap<u32, H3Object>,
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

    /// The object `handle` is deleted.
    pub fn remove(&mut self, handle: u32) {
        self.objects.remove(&handle);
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
        r.end(KIND)?;
        Ok(Box::new(objects))
    }
    fn install(&mut self, state: Box<dyn Any + Send>) {
        if let Ok(objects) = state.downcast::<BTreeMap<u32, H3Object>>() {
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

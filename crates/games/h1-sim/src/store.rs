//! The world's `H1` store (docs/games/h1/physics.md, "Saves and
//! networking"): one [`H1Object`] per object whose definition names an
//! `h1mv` entry, by handle, saved as one section of fixed layout.
//!
//! The entries the objects name are derived: read from the tags at
//! creation ([`H1Store::create`]), neither saved nor hashed, and dropped
//! when the map epoch moves ([`sim_world::map_epoch`]).

use std::any::Any;
use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::sync::Arc;

use h1_contract::physics::entry::Read;
use sim_tags::{TagBytes, TagLoc};
use sim_world::{Reader, RestoreError, Store, Writer};

use crate::lookup::{self, LookupError};
use crate::state::{Body, H1Object};
use crate::vehicle::{self, Input, Outcome};
use crate::world::World;
use crate::{Step, biped};

/// The section's kind: the second of `sim-world`'s game kinds
/// (`sim_world::kind::GAME_FIRST`; `h3-sim` takes the first).
pub const KIND: u16 = sim_world::kind::GAME_FIRST + 1;

/// The section's layout version.
pub const VERSION: u16 = 9;

/// What an object lacks to step ([`H1Store::missing`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missing {
    Nothing,
    /// The entry of this datum is not read in this map epoch.
    Entry(u32),
    /// The store holds no state for the object.
    Object,
}

/// Finalise only the salted handles the object walk deleted. A kill can
/// leave a live body, and a new object can already occupy the old slot.
pub fn retire_deleted() {
    use sim_objects::events::{self, SimEvent};
    events::with(|events| {
        let mut deleted = events.iter().filter_map(|event| match event {
            SimEvent::ObjectDeleted { id, kind: 0 | 1, .. } => Some(id.raw()),
            _ => None,
        }).peekable();
        if deleted.peek().is_some() {
            sim_objects::steps::with_store(KIND, |store| {
                if let Some(s) = store.as_any_mut().and_then(|s| s.downcast_mut::<H1Store>()) {
                    for handle in deleted {
                        s.remove(handle);
                    }
                }
            });
        }
    });
}

/// The Halo 1 objects' state, and the entries they name.
#[derive(Debug, Default)]
pub struct H1Store {
    pub(crate) objects: BTreeMap<u32, H1Object>,
    /// Derived: the entries read at creation, by datum, for the map epoch
    /// in `epoch`.
    entries: BTreeMap<u32, Arc<Read>>,
    /// The same map epoch's definition datums and the entries they mark.
    definitions: BTreeMap<u32, u32>,
    epoch: u64,
    /// The game's local random seed (the cell `0x2e3648`, which `0x11000`
    /// steps): one word for every Halo 1 biped, saved after the objects.
    pub seed: u32,
    /// Last move's damage request, for probes only. Never saved or hashed.
    pub(crate) landing: BTreeMap<u32, f32>,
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

    /// Drops the entries of an earlier map epoch.
    fn this_epoch(&mut self) {
        let epoch = sim_world::map_epoch();
        if self.epoch != epoch {
            self.entries.clear();
            self.definitions.clear();
            self.epoch = epoch;
        }
    }

    /// The lookup at object creation: when the definition `definition`
    /// carries the mark, its entry is read and the object starts at rest;
    /// `Ok(false)` for a definition with no mark (a Halo 2 object). A mark
    /// whose entry does not read is the error.
    pub fn create(
        &mut self,
        tags: &(impl TagBytes + ?Sized),
        handle: u32,
        definition: TagLoc,
    ) -> Result<bool, LookupError> {
        let Some(datum) = lookup::marked(tags, definition.address)? else {
            return Ok(false);
        };
        self.this_epoch();
        if let Entry::Vacant(slot) = self.entries.entry(datum) {
            let (_, read) = lookup::entry(tags, datum)?;
            slot.insert(Arc::new(read));
        }
        self.definitions.insert(definition.datum, datum);
        let object = H1Object::at_rest(handle, datum, &self.entries[&datum]);
        self.objects.insert(handle, object);
        Ok(true)
    }

    /// Whether `handle` steps now: the store holds it and its entry is
    /// read in this map epoch. A restored world's objects, and an object
    /// the step meets first, are read through [`H1Store::create`] or
    /// [`H1Store::adopt`].
    pub fn ready(&mut self, handle: u32) -> bool {
        self.this_epoch();
        self.objects.get(&handle).is_some_and(|o| self.entries.contains_key(&o.entry))
    }

    /// Reads `handle`'s entry again for an object the store holds (a
    /// restored world's): its state stays.
    pub fn adopt(&mut self, tags: &(impl TagBytes + ?Sized), handle: u32) -> Result<bool, LookupError> {
        let Some(datum) = self.objects.get(&handle).map(|o| o.entry) else {
            return Ok(false);
        };
        self.this_epoch();
        if let Entry::Vacant(slot) = self.entries.entry(datum) {
            let (_, read) = lookup::entry(tags, datum)?;
            slot.insert(Arc::new(read));
        }
        Ok(true)
    }

    /// What `handle` lacks to step: nothing, its entry (a restored
    /// object's, or one of an earlier map epoch: the datum), or the object
    /// itself (one the step meets first).
    pub fn missing(&mut self, handle: u32) -> Missing {
        self.this_epoch();
        match self.objects.get(&handle) {
            None => Missing::Object,
            Some(o) if self.entries.contains_key(&o.entry) => Missing::Nothing,
            Some(o) => Missing::Entry(o.entry),
        }
    }

    /// A rewind can reuse a salted handle for a different definition.
    /// Only a matching entry may carry its motion across the rewind.
    fn bind(&mut self, handle: u32, datum: u32) {
        if self.objects.get(&handle).is_none_or(|o| o.entry != datum) {
            self.remove(handle);
            self.objects.insert(handle, H1Object::at_rest(handle, datum, &self.entries[&datum]));
        }
    }

    /// Bind a live definition whose mark the host has already read.
    pub(crate) fn bind_cached(&mut self, handle: u32, definition: u32) -> bool {
        self.this_epoch();
        let Some(&datum) = self.definitions.get(&definition) else {
            return false;
        };
        self.bind(handle, datum);
        true
    }

    /// Whether the definition's mark was read in this map epoch.
    pub(crate) fn knows(&mut self, definition: u32) -> bool {
        self.this_epoch();
        self.definitions.contains_key(&definition)
    }

    /// Remember the definition's mark and the entry it names, read by the
    /// caller, with no object bound (a vehicle claim).
    pub(crate) fn remember(&mut self, definition: u32, datum: u32, read: Read) {
        self.this_epoch();
        self.entries.entry(datum).or_insert_with(|| Arc::new(read));
        self.definitions.insert(definition, datum);
    }

    /// Remember the definition's mark and entry together in this map epoch.
    pub(crate) fn bind_definition(&mut self, handle: u32, definition: u32, datum: u32, read: Read) {
        self.fill(handle, datum, read);
        self.definitions.insert(definition, datum);
    }

    /// Fill an entry read by the caller. Keep the state of a matching
    /// restored object and start a new object at rest.
    pub fn fill(&mut self, handle: u32, datum: u32, read: Read) {
        self.this_epoch();
        self.entries.entry(datum).or_insert_with(|| Arc::new(read));
        self.bind(handle, datum);
    }

    /// The object `handle` is deleted.
    pub fn remove(&mut self, handle: u32) {
        self.objects.remove(&handle);
        self.landing.remove(&handle);
        crate::outputs::remove(handle);
        crate::reconcile::remove(handle);
    }

    /// `handle`'s state and entry, out of the store for a step that also
    /// borrows its host; [`H1Store::put`] gives the state back. `None`
    /// when [`H1Store::ready`] is not.
    pub fn take(&mut self, handle: u32) -> Option<(H1Object, Arc<Read>)> {
        if !self.ready(handle) {
            return None;
        }
        let object = self.objects.remove(&handle)?;
        let read = self.entries[&object.entry].clone();
        Some((object, read))
    }

    /// Gives back what [`H1Store::take`] took.
    pub fn put(&mut self, object: H1Object) {
        self.objects.insert(object.handle, object);
    }

    /// The entry `handle` names, when it is read in this map epoch.
    pub fn read_of(&self, handle: u32) -> Option<Arc<Read>> {
        let o = self.objects.get(&handle)?;
        self.entries.get(&o.entry).cloned()
    }

    /// One tick of `handle`'s step over `world`; `None` when `handle` is
    /// not a Halo 1 object, or its entry is not read in this map epoch
    /// (a restored world reads it again through [`H1Store::adopt`]). A
    /// vehicle's pose must be set ([`H1Object::pose`]).
    pub fn step(&mut self, handle: u32, input: &Input, world: &mut dyn World) -> Option<Outcome> {
        let (mut object, read) = self.take(handle)?;
        let outcome = run(&mut object, &read, input, world);
        self.put(object);
        Some(outcome)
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
        if !self.ready(handle) {
            return None;
        }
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

    fn encode_objects(objects: &BTreeMap<u32, H1Object>, seed: u32) -> Vec<u8> {
        let mut w = Writer::new();
        w.u32(objects.len() as u32);
        for o in objects.values() {
            o.write(&mut w);
        }
        w.u32(seed);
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
        Self::encode_objects(&self.objects, self.seed)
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
        let seed = r.u32()?;
        r.end(KIND)?;
        Ok(Box::new((objects, seed)))
    }
    fn install(&mut self, state: Box<dyn Any + Send>) {
        if let Ok(state) = state.downcast::<(BTreeMap<u32, H1Object>, u32)>() {
            // Exports and reconciliation notes belong to the abandoned timeline.
            for &handle in self.objects.keys().chain(state.0.keys()) {
                crate::outputs::remove(handle);
                crate::reconcile::remove(handle);
            }
            self.landing.clear();
            (self.objects, self.seed) = *state;
        }
    }
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }
}

/// One tick of `object`, whose entry is `read`, over `world`.
pub fn run(object: &mut H1Object, read: &Read, input: &Input, world: &mut dyn World) -> Outcome {
    let is_vehicle = matches!(object.body, Body::Vehicle(_));
    match (is_vehicle, &read.vehicle) {
        (true, Some(words)) => {
            vehicle::step(object, words, &read.tail, read.phys.as_ref(), &read.materials, input, world)
        },
        // The biped step reads the unit's words the host holds: it runs
        // through [`H1Store::step_biped`].
        (false, _) => Outcome::Unported(biped::NO_FRAME),
        (true, None) => Outcome::Unported(vehicle::NOT_A_VEHICLE),
    }
}

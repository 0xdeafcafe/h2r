//! The particle stepper: effect starts in, particles stepped at the fixed
//! 30 Hz tick, particles out, with no guest running (docs/engine/sim-effects.md,
//! "Particle store, update and stepper"). Theater plays its film's particles with it.
//!
//! ```text
//! start(env, r, effect, place, seed) ──> systems and emitters in the table
//! tick(env, r)  per system, per emitter, in order:
//!           props.refresh                    the system's inputs (0x175270)
//!           emitter::step                    rate, placement, births (0x247470, 0x247950)
//!           update::update                   age, rest, motion, death, bounds
//! read()  ──> View per particle (previous and current place, for drawing)
//! ```
//!
//! The birth stream is the start's own: [`Stepper::start`] seeds it from the
//! film's recorded seed, so a seek that replays the starts gets the
//! particles a straight run made. What the tags decide (which systems an
//! effect has and where their definitions are) is the [`Env`]'s, and what
//! the definitions say is read from the [`Retail`] space the caller passes
//! with them; a tag the `Env` does not answer is a named gap in
//! [`Stepper::gaps`] and starts nothing. A birth's child systems are
//! stepped like any other, following the particle that made them and ending
//! with it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use sim_world::Handle;

use super::emitter::{self, Ctx, Frame, Location, PlaceRecord, Props, Spawned, StepCall, Tail};
use super::place;
use super::records::{Emitter, NONE, System, system_flag};
use super::shape::Retail;
use super::table::ParticleTable;
use super::update::{self, Call};

pub use super::emitter::{BirthEvent, EventRef, Ground, Interface};

/// Seconds a tick: the game's tick length, `[0x510c54] + 4` as a binary32.
pub const TICK: f32 = 1.0 / 30.0;

/// The most children one particle's lineage may nest: a particle tag whose
/// child makes particles of its own tag would grow without end.
pub const MAX_DEPTH: u16 = 4;

/// Where a start happens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub position: [f32; 3],
    pub direction: [f32; 3],
    /// The object the start is on (what the movement stage is given).
    pub owner: u32,
}

impl Place {
    /// The location's transform: the direction is the first axis, the
    /// second is its left against up (z), the third completes them. A start
    /// records only a position and a direction, so this is playback's own
    /// basis, not retail's.
    pub fn record(&self) -> PlaceRecord {
        let forward = place::normalise(self.direction, [0.0, 0.0, 1.0]);
        let reference = if forward[2].abs() > 0.999 { [1.0, 0.0, 0.0] } else { [0.0, 0.0, 1.0] };
        let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        let left = place::normalise(cross(reference, forward), [0.0, 1.0, 0.0]);
        let up = cross(forward, left);
        PlaceRecord {
            scale: 1.0,
            matrix: [forward[0], forward[1], forward[2], left[0], left[1], left[2], up[0], up[1], up[2]],
            position: self.position,
        }
    }
}

/// One emitter of a system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EmitterSpec {
    /// The emitter's block in the definition (`0xb8` bytes): its rate and
    /// shape properties.
    pub params: u32,
    /// Ticks the emitter births for.
    pub emit_ticks: u32,
}

/// One particle system of an effect.
#[derive(Clone, Debug, PartialEq)]
pub struct SystemSpec {
    /// [`system_flag`] bits; [`system_flag::ACTIVE`] is set at start.
    pub flags: u16,
    /// The system's definition (`0x38` bytes, `0x1751d0`'s answer) in the
    /// [`Retail`] space.
    pub entry: u32,
    pub emitters: Vec<EmitterSpec>,
    /// The particle tag's data, non-zero to run the movement stage.
    pub tag_data: u32,
    /// The location's `+0x1c`: a wrapping particle needs it above 0.
    pub emission: f32,
}

impl SystemSpec {
    /// The system an entry defines: its `+0x30` emitters at `+0x34`, each
    /// birthing for `emit_ticks`, and the flags `0x173fd0` gives a system of
    /// it.
    pub fn from_entry(r: &dyn Retail, entry: u32, tag_data: u32, emit_ticks: u32) -> Self {
        let count = r.word(entry.wrapping_add(0x30)) as i32;
        let blocks = r.word(entry.wrapping_add(0x34));
        Self {
            flags: emitter::system_flags(r.byte(entry.wrapping_add(0x16))),
            entry,
            emitters: (0..count.max(0) as u32).map(|i| EmitterSpec { params: blocks.wrapping_add(0xb8 * i), emit_ticks }).collect(),
            tag_data,
            emission: 0.0,
        }
    }

    fn expire_emitter(&self, r: &dyn Retail) -> bool {
        r.byte(self.entry.wrapping_add(0x16)) & 1 != 0
    }

    fn wrap_on_emission(&self, r: &dyn Retail) -> bool {
        r.byte(self.entry.wrapping_add(0x17)) & 1 != 0
    }
}

/// What the world around the particles is this tick: the game clock and
/// the renderer's view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scene {
    /// `[0x510c54] + 8`.
    pub ticks: i32,
    /// The view's position, forward and up (inputs 12 and 13): the frame
    /// scene's camera.
    pub view: [f32; 9],
}

impl Default for Scene {
    fn default() -> Self {
        Self { ticks: 0, view: [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0] }
    }
}

/// What the tag side answers, beside the update's own callouts
/// ([`update::Env`]) and the birth tail's ([`Tail`]).
pub trait Env: update::Env + Tail {
    /// The particle systems of effect tag `effect`; `None` for a tag it
    /// does not answer.
    fn systems(&mut self, effect: u32) -> Option<Vec<SystemSpec>>;
    /// The system a child entry defines; `None` makes none.
    fn child(&mut self, entry: u32) -> Option<SystemSpec>;
    /// The clock and the view this tick.
    fn scene(&self) -> Scene;
}

struct Live {
    effect: u32,
    index: usize,
    place: Place,
    system: Handle,
    spec: SystemSpec,
    emitters: Vec<Handle>,
    /// The start's birth stream, shared by its systems.
    stream: Arc<AtomicU32>,
    props: Props,
    ticks: u32,
    bounds: [f32; 6],
    /// The particle a child system follows.
    parent: Option<Handle>,
    depth: u16,
}

/// One particle as the renderer reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub handle: u32,
    pub effect: u32,
    pub system: u16,
    pub emitter: u16,
    /// Whether the particle belongs to a child system.
    pub child: bool,
    /// The system's colour word.
    pub colour: u32,
    /// The place a tick ago and now: drawing blends them.
    pub previous: [f32; 3],
    pub position: [f32; 3],
    /// A fraction of its life.
    pub age: f32,
    /// The age gained a second (`1 / lifespan`): drawing carries the age on
    /// between ticks by it.
    pub rate: f32,
    pub angle: f32,
    pub random: [u16; 4],
    pub flags: u16,
}

pub struct Stepper {
    table: ParticleTable,
    lives: Vec<Live>,
    previous: BTreeMap<u32, [f32; 3]>,
    /// Effect tags the env did not answer.
    pub gaps: BTreeSet<u32>,
    /// Starts that found no free system or emitter slot.
    pub dropped: u64,
    /// Births the pool had no slot for, or the owner stopped.
    pub unborn: u64,
}

/// [`update::Env`] over a stepper [`Env`].
struct Up<'a>(&'a mut dyn Env);

impl update::Env for Up<'_> {
    fn rest_query(&mut self, particle: &super::records::Particle) -> bool {
        self.0.rest_query(particle)
    }
    fn death(&mut self, particle: &super::records::Particle, system: Handle, emitter: Handle) {
        self.0.death(particle, system, emitter)
    }
    fn movement(&mut self, first: u32, system: Handle, location: u32, dt: f32) {
        self.0.movement(first, system, location, dt)
    }
}

/// [`Tail`] over a stepper [`Env`].
struct TailOf<'a>(&'a mut dyn Env);

impl Tail for TailOf<'_> {
    fn interface(&mut self, tag: u32) -> Option<Interface> {
        self.0.interface(tag)
    }
    fn ground(&mut self, start: [f32; 3], delta: [f32; 3]) -> Option<Ground> {
        self.0.ground(start, delta)
    }
    fn event(&mut self, event: BirthEvent) {
        self.0.event(event)
    }
}

impl Default for Stepper {
    fn default() -> Self {
        Self::new()
    }
}

fn frame(scene: &Scene, spec: &SystemSpec) -> Frame {
    Frame {
        clock: (scene.ticks, TICK.to_bits()),
        view: scene.view.map(f32::to_bits),
        location: Location { emission: spec.emission, byte3: 0 },
        effect: None,
    }
}

impl Stepper {
    pub fn new() -> Self {
        Self::with_table(ParticleTable::new())
    }

    pub fn with_table(table: ParticleTable) -> Self {
        Self { table, lives: Vec::new(), previous: BTreeMap::new(), gaps: BTreeSet::new(), dropped: 0, unborn: 0 }
    }

    pub fn table(&self) -> &ParticleTable {
        &self.table
    }

    /// Particles alive.
    pub fn len(&self) -> usize {
        self.table.particles.len() as usize
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Systems alive.
    pub fn systems(&self) -> usize {
        self.lives.len()
    }

    /// Drop everything: a seek's rebuild starts from nothing.
    pub fn clear(&mut self) {
        let t = &self.table;
        self.table = ParticleTable::with_capacity(t.particles.capacity(), t.emitters.capacity(), t.systems.capacity());
        self.lives.clear();
        self.previous.clear();
    }

    /// Start effect `effect` at `place`, its births drawing from `seed`.
    /// The systems it makes step from the next [`Self::tick`].
    pub fn start(&mut self, env: &mut dyn Env, effect: u32, place: Place, seed: u64) {
        let Some(specs) = env.systems(effect) else {
            self.gaps.insert(effect);
            return;
        };
        let stream = Arc::new(AtomicU32::new((seed ^ (seed >> 32)) as u32));
        for (index, spec) in specs.into_iter().enumerate() {
            if let Some(live) = self.make(effect, index, place, spec, stream.clone(), None, 0) {
                self.lives.push(live);
            }
        }
    }

    /// A system and its emitters in the table, or none when a pool is full.
    #[allow(clippy::too_many_arguments)]
    fn make(&mut self, effect: u32, index: usize, place: Place, spec: SystemSpec, stream: Arc<AtomicU32>, parent: Option<Handle>, depth: u16) -> Option<Live> {
        let mut system = System::default();
        system.set_flags(spec.flags | system_flag::ACTIVE);
        system.set_tag(effect);
        system.set_owner(NONE);
        system.set_colour(emitter::DEFAULT_COLOUR);
        system.set_word(0x14, NONE);
        for link in [0x30usize, 0x34, 0x38, 0x3c, 0x40, 0x44, 0x4c] {
            system.set_word(link, NONE);
        }
        let Some(handle) = self.table.systems.alloc(system) else {
            self.dropped += 1;
            return None;
        };
        let mut emitters: Vec<Handle> = Vec::with_capacity(spec.emitters.len());
        for _ in &spec.emitters {
            let Some(e) = self.table.emitters.alloc(Emitter::default()) else {
                self.dropped += 1;
                break;
            };
            let mut raw = Emitter::default();
            raw.set_first(NONE);
            raw.set_next(NONE);
            raw.set_matrix(&PlaceRecord::IDENTITY);
            *self.table.emitters.get_mut(e).expect("a live handle") = raw;
            if let Some(&before) = emitters.last() {
                self.table.emitters.get_mut(before).expect("a live handle").set_next(e.raw());
            }
            emitters.push(e);
        }
        if emitters.len() != spec.emitters.len() {
            for e in emitters {
                let _ = self.table.emitters.free(e);
            }
            let _ = self.table.systems.free(handle);
            return None;
        }
        Some(Live {
            effect,
            index,
            place,
            system: handle,
            spec,
            emitters,
            stream,
            props: Props::default(),
            ticks: 0,
            bounds: [f32::MAX, -f32::MAX, f32::MAX, -f32::MAX, f32::MAX, -f32::MAX],
            parent,
            depth,
        })
    }

    /// One fixed tick: births, then the update of every emitter, system by
    /// system in the order they started.
    pub fn tick(&mut self, env: &mut dyn Env, r: &dyn Retail) {
        self.previous.clear();
        for (h, p) in self.table.particles.iter() {
            self.previous.insert(h.raw(), p.position);
        }
        let scene = env.scene();
        let mut lives = std::mem::take(&mut self.lives);
        let mut children: Vec<Live> = Vec::new();
        for live in &mut lives {
            self.births(env, r, live, &scene, &mut children);
            for index in 0..live.emitters.len() {
                let call = Call {
                    emitter: live.emitters[index],
                    system: live.system,
                    tag_data: live.spec.tag_data,
                    expire_emitter: live.spec.expire_emitter(r),
                    wrap_on_emission: live.spec.wrap_on_emission(r),
                    emission: live.spec.emission,
                    location: live.place.owner,
                    dt: TICK,
                };
                update::update(&mut self.table, &mut Up(&mut *env), &call, &mut live.bounds);
            }
            live.ticks += 1;
        }
        lives.append(&mut children);
        lives.retain(|live| {
            let drained = live.emitters.iter().all(|&e| self.table.emitters.get(e).is_none_or(|e| e.first() == NONE));
            let emitting = live.spec.emitters.iter().any(|e| live.ticks < e.emit_ticks);
            let active = self.table.systems.get(live.system).is_some_and(|s| s.flags() & system_flag::ACTIVE != 0);
            // A child lives while the particle it follows does.
            let orphaned = live.parent.is_some_and(|p| self.table.particles.get(p).is_none());
            let done = (!emitting && drained) || !active || orphaned;
            if done {
                self.release(live);
            }
            !done
        });
        self.lives = lives;
    }

    /// Every emitter of `live` stepped: the system's inputs, then each
    /// emitter's rate, placement and births. A child it makes is a new
    /// system (`children`) that steps from the next tick.
    fn births(&mut self, env: &mut dyn Env, r: &dyn Retail, live: &mut Live, scene: &Scene, children: &mut Vec<Live>) {
        let frame = frame(scene, &live.spec);
        let system = self.table.systems.get(live.system).expect("a live system").clone();
        live.props.refresh(&system, &frame);
        // A child follows its particle; a start stays where it was made.
        let prev = match live.parent.and_then(|p| self.table.particles.get(p)) {
            Some(p) => PlaceRecord::at(p.position),
            None => live.place.record(),
        };
        let mut stream = live.stream.load(Ordering::Relaxed);
        let mut spawned: Vec<Spawned> = Vec::new();
        for index in 0..live.emitters.len() {
            let emitter = &live.spec.emitters[index];
            if live.ticks >= emitter.emit_ticks {
                continue;
            }
            let call = StepCall {
                emitter: live.emitters[index],
                system: live.system,
                entry: live.spec.entry,
                params: emitter.params,
                prev: Some(prev),
                colour: system.colour(),
                dt: TICK,
            };
            let mut tail = TailOf(&mut *env);
            let mut c = Ctx {
                r,
                tail: &mut tail,
                table: &mut self.table,
                stream: &mut stream,
                props: &mut live.props,
                frame: &frame,
                spawned: &mut spawned,
                unborn: &mut self.unborn,
            };
            emitter::step(&mut c, &call);
        }
        live.stream.store(stream, Ordering::Relaxed);
        for s in spawned {
            if live.depth >= MAX_DEPTH {
                self.release_system(s.system);
                continue;
            }
            let Some(spec) = env.child(s.entry) else {
                self.release_system(s.system);
                continue;
            };
            // The child's system record is the one the birth made: its
            // emitters are made here, as the location update makes them.
            self.table.systems.get_mut(s.system).expect("a live system").set_tag(live.effect);
            let made = self.adopt(live, s, spec);
            match made {
                Some(child) => children.push(child),
                None => self.release_system(s.system),
            }
        }
    }

    /// The emitters of a child system the birth created.
    fn adopt(&mut self, parent: &Live, s: Spawned, spec: SystemSpec) -> Option<Live> {
        let mut emitters: Vec<Handle> = Vec::with_capacity(spec.emitters.len());
        for _ in &spec.emitters {
            let Some(e) = self.table.emitters.alloc(Emitter::default()) else {
                self.dropped += 1;
                break;
            };
            let mut raw = Emitter::default();
            raw.set_first(NONE);
            raw.set_next(NONE);
            raw.set_matrix(&PlaceRecord::IDENTITY);
            *self.table.emitters.get_mut(e).expect("a live handle") = raw;
            if let Some(&before) = emitters.last() {
                self.table.emitters.get_mut(before).expect("a live handle").set_next(e.raw());
            }
            emitters.push(e);
        }
        if emitters.len() != spec.emitters.len() {
            for e in emitters {
                let _ = self.table.emitters.free(e);
            }
            return None;
        }
        Some(Live {
            effect: parent.effect,
            index: parent.index,
            place: parent.place,
            system: s.system,
            spec,
            emitters,
            stream: parent.stream.clone(),
            props: Props::default(),
            ticks: 0,
            bounds: [f32::MAX, -f32::MAX, f32::MAX, -f32::MAX, f32::MAX, -f32::MAX],
            parent: Some(s.parent),
            depth: parent.depth + 1,
        })
    }

    fn release_system(&mut self, system: Handle) {
        let _ = self.table.systems.free(system);
    }

    /// Free a finished system's slots.
    fn release(&mut self, live: &Live) {
        for &e in &live.emitters {
            let mut word = self.table.emitters.get(e).map_or(NONE, |e| e.first());
            while word != NONE {
                let Some(h) = self.table.particles.at_chain(word) else { break };
                word = self.table.particles.get(h).map_or(NONE, |p| p.next);
                let _ = self.table.particles.free(h);
            }
            let _ = self.table.emitters.free(e);
        }
        let _ = self.table.systems.free(live.system);
    }

    /// Every particle, system by system: the read the native particle stage
    /// takes.
    pub fn read(&self) -> impl Iterator<Item = View> + '_ {
        self.lives.iter().flat_map(move |live| {
            live.emitters.iter().enumerate().flat_map(move |(index, &e)| {
                let mut word = self.table.emitters.get(e).map_or(NONE, |e| e.first());
                std::iter::from_fn(move || {
                    let h = self.table.particles.at_chain(word)?;
                    let p = self.table.particles.get(h)?;
                    word = p.next;
                    Some(View {
                        handle: h.raw(),
                        effect: live.effect,
                        system: live.index as u16,
                        emitter: index as u16,
                        child: live.parent.is_some(),
                        colour: p.colour,
                        previous: self.previous.get(&h.raw()).copied().unwrap_or(p.position),
                        position: p.position,
                        age: p.age,
                        rate: p.rate,
                        angle: p.angle,
                        random: p.random,
                        flags: p.flags,
                    })
                })
            })
        })
    }
}

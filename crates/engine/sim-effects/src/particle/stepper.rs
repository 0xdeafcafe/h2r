//! The particle stepper: effect starts in, particles stepped at the fixed
//! 30 Hz tick, particles out, with no guest running (docs/engine/sim-effects/sim-effects.md,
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
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use sim_world::Handle;

use super::clock::{self, Lod};
use super::colour::Tint;
use super::emitter::{self, Ctx, Frame, Location, PlaceRecord, Props, Spawned, Tail};
use super::owner::Owners;
use super::place;
use super::records::{NONE, System, system_flag};
use super::shape::Retail;
use super::table::{ParticleLimits, ParticleTable};
use super::update::{self, Call};
use super::walk::{self, EffectLoc, Mounted, Walk};

pub use super::emitter::{BirthEvent, EventRef, Ground, Interface};

/// Seconds a tick at the engine's 30 Hz: the value of `[0x510c54] + 4` as a binary32. The stepper reads the length
/// from [`Scene::dt`]; this is what a scene without a game time record holds.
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

/// One effect location of a start (a `0x3c`-byte record of `[0x4ea938]`):
/// its node word (`+2`; `0xffff` for none, bit 15 for flagged) and the place
/// at `+8` that `0x178bc0` moves by the object's node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StartLocation {
    pub node: u16,
    pub local: PlaceRecord,
}

/// What a start rides on: the object's node matrices and the effect's
/// locations. With no locations the start has the one at its [`Place`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mount {
    pub nodes: Vec<PlaceRecord>,
    pub locations: Vec<StartLocation>,
}

/// One emitter of a system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EmitterSpec {
    /// The emitter's block in the definition (`0xb8` bytes): its rate and
    /// shape properties.
    pub params: u32,
}

/// The effect event a system belongs to, as its definition gives it: the
/// duration is `lo` when it equals `hi`, else a draw between them
/// (`0x1782a0`, event `+8` and `+0xc`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EventSpan {
    pub lo: f32,
    pub hi: f32,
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
    /// The event the system's effect plays it in: it is ticked while the
    /// event runs (`0x1792b0` steps the event's time, `0x178c80` ticks).
    /// `None` for a child, which lives with its particle, and for a system
    /// with no event, which is not ticked.
    pub span: Option<EventSpan>,
}

impl SystemSpec {
    /// The system an entry defines: its `+0x30` emitters at `+0x34`, in the
    /// event `span`, and the flags `0x173fd0` gives a system of it.
    pub fn from_entry(r: &dyn Retail, entry: u32, tag_data: u32, span: Option<EventSpan>) -> Self {
        let count = r.word(entry.wrapping_add(0x30)) as i32;
        let blocks = r.word(entry.wrapping_add(0x34));
        Self {
            flags: emitter::system_flags(r.byte(entry.wrapping_add(0x16))),
            entry,
            emitters: (0..count.max(0) as u32).map(|i| EmitterSpec { params: blocks.wrapping_add(0xb8 * i) }).collect(),
            tag_data,
            span,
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
    /// Seconds a tick: the game time record's length, `[0x510c54] + 4`.
    pub dt: f32,
}

impl Default for Scene {
    /// The default tick length is [`TICK`], the engine's at 30 Hz.
    fn default() -> Self {
        Self { ticks: 0, view: [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0], dt: TICK }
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
    /// What the particle tag's interface (vtable slots `+0x44`, `+0x48`)
    /// and the effect's colours decide for the system colour `0x175a80`.
    /// The default has no answer: the system keeps its colour.
    fn tint(&mut self, tag: u32) -> Option<Tint> {
        logging::gap!(None, "particles: the interface's colour slots (+0x44, +0x48) of particle tag {tag:#x} are not answered by this Env: the system keeps its colour (0x175a80)")
    }
    /// What the emission fade (`0x248970`) measures from: the local
    /// players' views and the frame counter. The default has no observer,
    /// so a location's emission stays 0.
    fn lod(&self) -> Lod {
        Lod::default()
    }
}

struct Live {
    effect: u32,
    index: usize,
    place: Place,
    system: Handle,
    spec: SystemSpec,
    /// The system's location (`0x248620`), made by its first tick;
    /// [`NONE`] before.
    location: u32,
    /// The location's emitters, made by the ticks.
    emitters: Vec<Handle>,
    /// The start's birth stream, shared by its systems.
    stream: Arc<AtomicU32>,
    props: Props,
    ticks: u32,
    bounds: [f32; 6],
    /// The particle a child system follows.
    parent: Option<Handle>,
    depth: u16,
    /// The effect's owner, whose 16 pairs bound its systems.
    owner: u32,
    /// The event clock a start's systems share; `None` for a child.
    clock: Option<Clock>,
    /// The object nodes and effect locations the start's places come from.
    mount: Arc<Mount>,
}

/// The event a start plays, shared by its systems: the duration is drawn
/// once, at the event's start (`0x1782a0`).
struct Window {
    duration: f32,
}

/// One system's copy of the effect's event time (`+0x60`, `+0x64`), stepped
/// as `0x1792b0` steps it.
struct Clock {
    window: Arc<Window>,
    time: f32,
    ended: bool,
}

/// `0x1782a0`'s duration of the event it starts (`+0x64`): `lo` when it
/// equals `hi`, else a draw between them from the effect's stream
/// (`0x177c20`, here the start's own stream word).
pub fn event_duration(r: &dyn Retail, span: EventSpan, stream: &mut u32) -> f32 {
    let EventSpan { lo, hi } = span;
    // `ucomiss lo, hi`: only an ordered, equal pair is taken as it is.
    if lo == hi {
        return lo;
    }
    let mut x87 = crate::event::state();
    *stream = crate::event::drawn("duration", crate::random::range(&mut x87, *stream, r.word(crate::random::SCALE), lo.to_bits(), hi.to_bits()));
    f32::from_bits(crate::event::drawn("duration", crate::random::store_f32(&mut x87)))
}

/// `0x17add0`'s start of an event on one system: active, its age 0 and
/// its rate `1 / duration`, or 1 when the duration is not positive.
pub fn begin_system(s: &mut System, duration: f32) {
    s.set_flags(s.flags() | system_flag::ACTIVE);
    s.set_age(0.0);
    s.set_rate(if duration > 0.0 { 1.0 / duration } else { 1.0 });
}

impl Clock {
    /// `0x1792b0`'s step of the event: the time before and the step taken,
    /// `None` once the event has ended. The step is the tick, or what is
    /// left of the duration; the tick that reaches it ends the event.
    fn advance(&mut self, duration: f32, dt: f32) -> Option<(f32, f32)> {
        if self.ended {
            return None;
        }
        let remaining = duration - self.time;
        let step = if remaining > dt { dt } else { remaining };
        let before = self.time;
        if dt < remaining {
            self.time += dt;
        } else {
            self.time = duration;
            self.ended = true;
        }
        Some((before, step))
    }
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
    /// Starts that found no free system slot.
    pub dropped: u64,
    /// Births the pool had no slot for, or the owner stopped.
    pub unborn: u64,
    /// The effect owners' system pairs.
    owners: Owners,
    next_owner: u32,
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

fn frame(scene: &Scene) -> Frame {
    Frame {
        clock: (scene.ticks, scene.dt.to_bits()),
        view: scene.view.map(f32::to_bits),
        location: Location::default(),
        effect: None,
    }
}

impl Stepper {
    /// A stepper on a table of [`ParticleLimits::RAISED`]: playback has no
    /// guest array to match, so it holds more than retail's.
    pub fn new() -> Self {
        Self::with_table(ParticleTable::with_limits(ParticleLimits::RAISED))
    }

    pub fn with_table(table: ParticleTable) -> Self {
        Self { table, lives: Vec::new(), previous: BTreeMap::new(), gaps: BTreeSet::new(), dropped: 0, unborn: 0, owners: Owners::default(), next_owner: 0 }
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
        self.table = ParticleTable::with_limits(self.table.limits());
        self.lives.clear();
        self.previous.clear();
        self.owners = Owners::default();
    }

    /// Start effect `effect` at `place`, its births drawing from `seed`.
    /// The systems it makes step from the next [`Self::tick`].
    pub fn start(&mut self, env: &mut dyn Env, r: &dyn Retail, effect: u32, place: Place, seed: u64) {
        self.start_at(env, r, effect, place, seed, Mount::default());
    }

    /// [`Self::start`] on an object: its node matrices and the effect's
    /// locations place the systems as `0x178bc0` does.
    pub fn start_at(&mut self, env: &mut dyn Env, r: &dyn Retail, effect: u32, place: Place, seed: u64, mount: Mount) {
        let Some(specs) = env.systems(effect) else {
            self.gaps.insert(effect);
            return;
        };
        let stream = Arc::new(AtomicU32::new((seed ^ (seed >> 32)) as u32));
        // The effect's handle: its 16 pairs bound the systems it owns.
        let owner = self.next_owner;
        self.next_owner = self.next_owner.wrapping_add(1) % NONE;
        self.owners.open(owner);
        // The event starts with the effect (`0x1782a0`): its duration is
        // drawn here, and every system of it begins (`0x17add0`). Making a
        // system draws nothing, so the stream is as retail's at the draw.
        let window = specs.iter().find_map(|s| s.span).map(|span| {
            let mut word = stream.load(Ordering::Relaxed);
            let duration = event_duration(r, span, &mut word);
            stream.store(word, Ordering::Relaxed);
            Arc::new(Window { duration })
        });
        let mount = Arc::new(mount);
        for (index, spec) in specs.into_iter().enumerate() {
            let clock = spec.span.and(window.clone()).map(|window| Clock { window, time: 0.0, ended: false });
            if let Some(live) = self.make(effect, index, place, spec, stream.clone(), None, 0, owner, clock, mount.clone()) {
                if let Some(c) = &live.clock {
                    begin_system(self.table.systems.get_mut(live.system).expect("a live system"), c.window.duration);
                }
                self.lives.push(live);
            }
        }
        self.owners.close_if_empty(owner);
    }

    /// A system in the table, or none when the pool is full. Its location and
    /// emitters are the first tick's.
    #[allow(clippy::too_many_arguments)]
    fn make(&mut self, effect: u32, index: usize, place: Place, spec: SystemSpec, stream: Arc<AtomicU32>, parent: Option<Handle>, depth: u16, owner: u32, clock: Option<Clock>, mount: Arc<Mount>) -> Option<Live> {
        // `0x173fd0`: an owner with every pair in use makes no system.
        if !self.owners.has_free(owner) {
            self.dropped += 1;
            return None;
        }
        let mut system = System::default();
        system.set_flags(spec.flags | system_flag::ACTIVE);
        system.set_tag(effect);
        system.set_owner(owner);
        system.set_colour(emitter::DEFAULT_COLOUR);
        system.set_word(0x14, NONE);
        for link in [0x30usize, 0x34, 0x38, 0x3c, 0x40, 0x44, 0x4c] {
            system.set_word(link, NONE);
        }
        let Some(handle) = self.table.systems.alloc(system) else {
            self.dropped += 1;
            return None;
        };
        // `0x178b30`: the owner pairs the entry with the system.
        self.owners.add(owner, spec.entry, handle.raw());
        Some(Live {
            effect,
            index,
            place,
            system: handle,
            spec,
            location: NONE,
            emitters: Vec::new(),
            stream,
            props: Props::default(),
            ticks: 0,
            bounds: [f32::MAX, -f32::MAX, f32::MAX, -f32::MAX, f32::MAX, -f32::MAX],
            parent,
            depth,
            owner,
            clock,
            mount,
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
            let emission = self.table.locations.at_chain(live.location).and_then(|h| self.table.locations.get(h)).map_or(0.0, |l| l.emission());
            for index in 0..live.emitters.len() {
                let call = Call {
                    emitter: live.emitters[index],
                    system: live.system,
                    tag_data: live.spec.tag_data,
                    expire_emitter: live.spec.expire_emitter(r),
                    wrap_on_emission: live.spec.wrap_on_emission(r),
                    emission,
                    location: live.place.owner,
                    dt: scene.dt,
                };
                update::update(&mut self.table, &mut Up(&mut *env), &call, &mut live.bounds);
            }
            live.ticks += 1;
        }
        lives.append(&mut children);
        lives.retain(|live| {
            let drained = live.emitters.iter().all(|&e| self.table.emitters.get(e).is_none_or(|e| e.first() == NONE));
            // A start emits while its event runs; a child while its particle lives.
            let emitting = match &live.clock {
                Some(c) => !c.ended,
                None => live.parent.is_some(),
            };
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

    /// The system's tick (`0x175270`): its inputs, its location's emission
    /// and each emitter's rate, placement and births. A child it makes is a
    /// new system (`children`) that steps from the next tick. The ticks a
    /// system is called for are its event's: [`Clock::advance`] steps the
    /// event time as `0x1792b0` does, and the location walk (`0x178c80`,
    /// [`walk::run`]) makes the system's tick.
    fn births(&mut self, env: &mut dyn Env, r: &dyn Retail, live: &mut Live, scene: &Scene, children: &mut Vec<Live>) {
        let (a, b) = match &mut live.clock {
            Some(clock) => {
                let duration = clock.window.duration;
                match clock.advance(duration, scene.dt) {
                    Some(step) => step,
                    None => return,
                }
            }
            // A child: its age, as it follows its particle.
            None if live.parent.is_some() => (self.table.systems.get(live.system).expect("a live system").age(), scene.dt),
            None => return,
        };
        if live.spec.emitters.is_empty() {
            return;
        }
        let frame = frame(scene);
        let lod = env.lod();
        // A child follows its particle; a start stays where it was made.
        let prev = match live.parent.and_then(|p| self.table.particles.get(p)) {
            Some(p) => PlaceRecord::at(p.position),
            None => live.place.record(),
        };
        let mut stream = live.stream.load(Ordering::Relaxed);
        let mut spawned: Vec<Spawned> = Vec::new();
        {
            let locations: Vec<EffectLoc> = if live.mount.locations.is_empty() || live.parent.is_some() {
                vec![EffectLoc { node: 0xffff, position: prev.position, place: prev }]
            } else {
                // `0x178bc0` for each of the effect's locations.
                let on = Mounted { object: if live.mount.nodes.is_empty() { NONE } else { live.place.owner }, nodes: &live.mount.nodes };
                live.mount
                    .locations
                    .iter()
                    .map(|l| {
                        let place = walk::place_record(l.node, &l.local, &on);
                        EffectLoc { node: l.node, position: place.position, place }
                    })
                    .collect()
            };
            let tint = env.tint(r.word(live.spec.entry.wrapping_add(4)));
            let walk = Walk { system: live.system, entry: live.spec.entry, a, b, dt: scene.dt, node: None, locations: &locations, tint };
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
                owners: &mut self.owners,
            };
            // The walk starts at the system's first location; with none the
            // call makes one.
            walk::run(&mut c, &walk, &lod);
            live.location = c.table.systems.get(live.system).map_or(NONE, |s| s.word(0x30));
        }
        live.emitters = clock::emitters_of(&self.table, live.location);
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
            // location and emitters are made by its first tick.
            self.table.systems.get_mut(s.system).expect("a live system").set_tag(live.effect);
            let child = self.adopt(live, s, spec);
            children.push(child);
        }
    }

    /// The child system a birth made: its location and emitters are made
    /// by its first tick, as retail's system tick makes them.
    fn adopt(&mut self, parent: &Live, s: Spawned, spec: SystemSpec) -> Live {
        Live {
            effect: parent.effect,
            index: parent.index,
            place: parent.place,
            system: s.system,
            spec,
            location: NONE,
            emitters: Vec::new(),
            stream: parent.stream.clone(),
            props: Props::default(),
            ticks: 0,
            bounds: [f32::MAX, -f32::MAX, f32::MAX, -f32::MAX, f32::MAX, -f32::MAX],
            parent: Some(s.parent),
            depth: parent.depth + 1,
            owner: parent.owner,
            clock: None,
            mount: Arc::new(Mount::default()),
        }
    }

    fn release_system(&mut self, system: Handle) {
        self.forget(system);
        let _ = self.table.systems.free(system);
    }

    /// `0x178b80`: the owner's pair for the system is free again.
    fn forget(&mut self, system: Handle) {
        let Some(owner) = self.table.systems.get(system).map(|s| s.owner()) else { return };
        self.owners.forget(owner, system.raw());
        self.owners.close_if_empty(owner);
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
        if let Some(loc) = self.table.locations.at_chain(live.location) {
            let _ = self.table.locations.free(loc);
        }
        self.forget(live.system);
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

#[cfg(test)]
mod dt_tests {
    use super::*;

    /// The frame's clock carries the scene's tick length (`[0x510c54] + 4`), not a fixed 1/30.
    #[test]
    fn the_frame_clock_is_the_scenes_tick_length() {
        let scene = Scene { dt: 0.05, ticks: 9, ..Scene::default() };
        assert_eq!(frame(&scene).clock, (9, 0.05f32.to_bits()));
        assert_eq!(frame(&Scene::default()).clock.1, TICK.to_bits());
    }
}

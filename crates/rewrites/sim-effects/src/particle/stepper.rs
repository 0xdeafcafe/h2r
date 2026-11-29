//! The particle stepper: effect starts in, particles stepped at the fixed
//! 30 Hz tick, particles out, with no guest running (docs/engine/sim-effects.md,
//! "Particle store, update and stepper"). Theater plays its film's particles with it.
//!
//! ```text
//! start(env, effect, place, seed) ──> systems and emitters in the table
//! tick(env)  per system, per emitter, in order:
//!           accumulate births ── birth::new_particle ── Env::finish_birth
//!           update::update    ── age, rest, motion, death, bounds
//! read()  ──> View per particle (previous and current place, for drawing)
//! ```
//!
//! The birth stream is the start's own: [`Stepper::start`] seeds it from the
//! film's recorded seed, so a seek that replays the starts gets the
//! particles a straight run made. What the tags decide (which systems an
//! effect has, each emitter's rate, lifespan and spin, and the shape stage)
//! is the [`Env`]'s, passed to each call; a tag it does not answer is a
//! named gap in [`Stepper::gaps`] and starts nothing.

use std::collections::{BTreeMap, BTreeSet};

use sim_world::Handle;

use super::birth;
use super::records::{Emitter, NONE, Particle, System, system_flag};
use super::table::ParticleTable;
use super::update::{self, Call};

/// Seconds a tick: the game's tick length, `[0x510c54] + 4` as a binary32.
pub const TICK: f32 = 1.0 / 30.0;

/// Where a start happens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub position: [f32; 3],
    pub direction: [f32; 3],
    /// What the particles belong to (their `+0x3c`): the effect's object.
    pub owner: u32,
}

/// What the tags say about one emitter of a system.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EmitterSpec {
    /// The particle tag's handle (each particle's `+0x10`).
    pub tag: u32,
    /// Births a tick.
    pub rate: f32,
    /// Seconds.
    pub lifespan: f32,
    /// Degrees a second.
    pub spin: f32,
    /// Ticks the emitter births for.
    pub emit_ticks: u32,
}

/// One particle system of an effect.
#[derive(Clone, Debug, PartialEq)]
pub struct SystemSpec {
    /// [`system_flag`] bits; [`system_flag::ACTIVE`] is set at start.
    pub flags: u16,
    pub emitters: Vec<EmitterSpec>,
    /// The definition's `+0x16` bit 0 and `+0x17` bit 0 (see [`Call`]).
    pub expire_emitter: bool,
    pub wrap_on_emission: bool,
    /// The particle tag's data, non-zero to run the movement stage.
    pub tag_data: u32,
    /// The location's `+0x1c`: a wrapping particle needs it above 0.
    pub emission: f32,
}

/// What a newborn is made in.
pub struct Birth<'a> {
    pub effect: u32,
    /// Which of the effect's systems, and which of its emitters.
    pub system: usize,
    pub place: &'a Place,
    pub spec: &'a EmitterSpec,
    pub emitter: usize,
    /// The start's birth stream, for the shape's draws.
    pub stream: &'a mut u32,
}

/// What the tag side answers, beside the update's own callouts
/// ([`update::Env`]).
pub trait Env: update::Env {
    /// The particle systems of effect tag `effect`; `None` for a tag it
    /// does not answer.
    fn systems(&mut self, effect: u32) -> Option<Vec<SystemSpec>>;
    /// The shape stage `0x249170` and what follows it in `0x247950`: the
    /// newborn's position, velocity and flags. `false` abandons the birth
    /// and frees the slot (a shape this environment does not answer).
    fn finish_birth(&mut self, newborn: &mut super::records::Particle, birth: Birth<'_>) -> bool;
}

struct Live {
    effect: u32,
    index: usize,
    place: Place,
    system: Handle,
    spec: SystemSpec,
    emitters: Vec<Handle>,
    stream: u32,
    ticks: u32,
    bounds: [f32; 6],
}

/// One particle as the renderer reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub handle: u32,
    pub effect: u32,
    pub system: u16,
    pub emitter: u16,
    pub tag: u32,
    pub owner: u32,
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
    /// Births the pool had no slot for, or the env abandoned.
    pub unborn: u64,
}

/// [`update::Env`] over a stepper [`Env`].
struct Up<'a>(&'a mut dyn Env);

impl update::Env for Up<'_> {
    fn rest_query(&mut self, particle: &Particle) -> bool {
        self.0.rest_query(particle)
    }
    fn death(&mut self, particle: &Particle, system: Handle, emitter: Handle) {
        self.0.death(particle, system, emitter)
    }
    fn movement(&mut self, first: u32, system: Handle, location: u32, dt: f32) {
        self.0.movement(first, system, location, dt)
    }
}

impl Default for Stepper {
    fn default() -> Self {
        Self::new()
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
        let stream = (seed ^ (seed >> 32)) as u32;
        for (index, spec) in specs.into_iter().enumerate() {
            let mut system = System::default();
            system.set_flags(spec.flags | system_flag::ACTIVE);
            system.set_tag(effect);
            let Some(handle) = self.table.systems.alloc(system) else {
                self.dropped += 1;
                continue;
            };
            let mut emitters: Vec<Handle> = Vec::with_capacity(spec.emitters.len());
            for _ in &spec.emitters {
                match self.table.emitters.alloc(Emitter::default()) {
                    Some(e) => {
                        let mut raw = Emitter::default();
                        raw.set_first(NONE);
                        raw.set_next(NONE);
                        *self.table.emitters.get_mut(e).expect("a live handle") = raw;
                        if let Some(&before) = emitters.last() {
                            self.table.emitters.get_mut(before).expect("a live handle").set_next(e.raw());
                        }
                        emitters.push(e);
                    }
                    None => {
                        self.dropped += 1;
                        break;
                    }
                }
            }
            if emitters.len() != spec.emitters.len() {
                for e in emitters {
                    let _ = self.table.emitters.free(e);
                }
                let _ = self.table.systems.free(handle);
                continue;
            }
            self.lives.push(Live {
                effect,
                index,
                place,
                system: handle,
                spec,
                emitters,
                stream,
                ticks: 0,
                bounds: [f32::MAX, -f32::MAX, f32::MAX, -f32::MAX, f32::MAX, -f32::MAX],
            });
        }
    }

    /// One fixed tick: births, then the update of every emitter, system by
    /// system in the order they started.
    pub fn tick(&mut self, env: &mut dyn Env) {
        self.previous.clear();
        for (h, p) in self.table.particles.iter() {
            self.previous.insert(h.raw(), p.position);
        }
        let mut lives = std::mem::take(&mut self.lives);
        for live in &mut lives {
            for index in 0..live.emitters.len() {
                self.birth(env, live, index);
            }
            for index in 0..live.emitters.len() {
                let call = Call {
                    emitter: live.emitters[index],
                    system: live.system,
                    tag_data: live.spec.tag_data,
                    expire_emitter: live.spec.expire_emitter,
                    wrap_on_emission: live.spec.wrap_on_emission,
                    emission: live.spec.emission,
                    location: live.place.owner,
                    dt: TICK,
                };
                update::update(&mut self.table, &mut Up(&mut *env), &call, &mut live.bounds);
            }
            live.ticks += 1;
        }
        lives.retain(|live| {
            let drained = live.emitters.iter().all(|&e| self.table.emitters.get(e).is_none_or(|e| e.first() == NONE));
            let emitting = live.spec.emitters.iter().any(|e| live.ticks < e.emit_ticks);
            let active = self.table.systems.get(live.system).is_some_and(|s| s.flags() & system_flag::ACTIVE != 0);
            let done = (!emitting && drained) || !active;
            if done {
                self.release(live);
            }
            !done
        });
        self.lives = lives;
    }

    fn birth(&mut self, env: &mut dyn Env, live: &mut Live, index: usize) {
        let spec = live.spec.emitters[index];
        if live.ticks >= spec.emit_ticks {
            return;
        }
        let emitter = live.emitters[index];
        let births = {
            let e = self.table.emitters.get_mut(emitter).expect("a live emitter");
            let mut acc = e.accumulator();
            let n = birth::owed(&mut acc, spec.rate);
            e.set_accumulator(acc);
            n
        };
        for _ in 0..births {
            let Some(handle) = birth::new_particle(&mut self.table, emitter, &mut live.stream, spec.tag) else {
                self.unborn += 1;
                continue;
            };
            let mut newborn = *self.table.particles.get(handle).expect("a live handle");
            birth::finish(&mut newborn, spec.lifespan, spec.spin);
            newborn.owner = live.place.owner;
            let kept = env.finish_birth(
                &mut newborn,
                Birth { effect: live.effect, system: live.index, place: &live.place, spec: &spec, emitter: index, stream: &mut live.stream },
            );
            if kept {
                *self.table.particles.get_mut(handle).expect("a live handle") = newborn;
            } else {
                // Unlink from the list head it was linked at.
                let next = newborn.next;
                self.table.emitters.get_mut(emitter).expect("a live emitter").set_first(next);
                let _ = self.table.particles.free(handle);
                self.unborn += 1;
            }
        }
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
                        tag: p.tag,
                        owner: p.owner,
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

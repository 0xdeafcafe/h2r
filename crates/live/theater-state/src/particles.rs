//! Playback's particles: each effect start's particle systems, stepped at
//! the fixed 30 Hz tick by `sim_effects::particle::Stepper` from the
//! start's recorded seed alone, and interpolated only for drawing. The
//! same film gives the same particles at 60 fps, 120 fps or stepped a tick
//! at a time, and a seek gives the particles a straight run would have
//! shown at that tick ([`Particles::rebuild`]). No guest runs: the
//! particle and system pools are the stepper's own Rust data.
//!
//! What an effect tag makes is [`EffectDefs`]': the tag loader's answer for
//! the effect's particle systems, and the shape stage that places each
//! newborn (retail's `0x249170` and the rest of birth). A tag it does not
//! answer is a named gap, logged once by the caller ([`Particles::missing`]),
//! with nothing drawn.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use film::state::{EffectStart, Frame};
use sim_effects::particle::clock::{Lod, Observer};
use sim_effects::particle::records::Particle;
use sim_effects::particle::shape::Retail;
use sim_effects::particle::emitter::PlaceRecord;
use sim_effects::particle::stepper::{BirthEvent, Env, Ground, Interface, Mount, Place, Scene, StartLocation, Stepper, SystemSpec};
use sim_world::Handle;

/// Seconds a tick: playback steps at the game's rate, whatever the display.
pub const TICK: f32 = sim_effects::particle::stepper::TICK;
/// The most particles alive at once: the stepper's pool. Past it a birth is
/// dropped (counted in [`Particles::dropped`]).
pub const MAX_PARTICLES: usize = sim_effects::particle::table::PARTICLE_CAPACITY as usize;
/// Ticks of starts a seek replays before its target, so the particles alive
/// at the target are there: the longest particle life an emitter may have.
pub const MAX_LIFE_TICKS: u32 = 30 * 20;

/// A node's 13 words (scale, three axes, the point) as a place.
fn node_place(w: &[f32; 13]) -> PlaceRecord {
    PlaceRecord { scale: w[0], matrix: [w[1], w[2], w[3], w[4], w[5], w[6], w[7], w[8], w[9]], position: [w[10], w[11], w[12]] }
}

/// What an emitter's particles are drawn with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Looks {
    /// World units across.
    pub size: f32,
    /// What the renderer draws a particle with (`frame_scene::effect::EffectMaterial`).
    pub material: frame_scene::effect::EffectMaterial,
    /// A `D3DCOLOR`.
    pub colour: u32,
}

/// One particle system of an effect: what steps it, and how its emitters'
/// particles look.
#[derive(Clone, Debug, PartialEq)]
pub struct SystemDef {
    pub spec: SystemSpec,
    /// One per emitter of `spec`.
    pub looks: Vec<Looks>,
}

/// The effect tags' particle systems.
pub trait EffectDefs {
    /// The systems of effect tag `tag`; `None` for a tag the loader has not
    /// answered.
    fn systems(&self, tag: u32) -> Option<Arc<[SystemDef]>>;
    /// The retail image and tag data the systems' definitions are read from
    /// (`SystemSpec::entry`, `EmitterSpec::params`).
    fn retail(&self) -> &dyn Retail;
    /// The system a child entry defines; `None` makes none.
    fn child(&self, entry: u32) -> Option<SystemSpec>;
    /// The particle tag's interface (`0x137bd0`): its group, birth event
    /// and child entries; `None` for a tag with none.
    fn interface(&self, tag: u32) -> Option<Interface>;
    /// The first level surface along `delta` from `start` (a shape that
    /// lands on the ground). A film's playback has no collision world, so
    /// the default is none and such a particle expires.
    fn ground(&self, _start: [f32; 3], _delta: [f32; 3]) -> Option<Ground> {
        None
    }
    /// The particle tag's rest query: whether a particle at rest expires.
    fn rest_query(&self, particle: &Particle) -> bool;
    /// The effect's locations on the object whose definition tag is
    /// `object_tag`: each location's node word (the effect's marker name
    /// found in the object's model, reached through the definition,
    /// `0x178360`) and its own place. `None` when the loader cannot answer,
    /// which leaves a start with the one location at its place.
    fn locations(&self, _effect: u32, _object_tag: u32) -> Option<Vec<StartLocation>> {
        None
    }
}

/// The stepper's environment over a set of [`EffectDefs`] and a tick's scene.
struct Bridge<'a>(&'a dyn EffectDefs, Scene);

impl sim_effects::particle::emitter::Tail for Bridge<'_> {
    fn interface(&mut self, tag: u32) -> Option<Interface> {
        self.0.interface(tag)
    }
    fn ground(&mut self, start: [f32; 3], delta: [f32; 3]) -> Option<Ground> {
        self.0.ground(start, delta)
    }
    /// A birth's effect, footstep or sound is a start the film records as
    /// its own: playback does not start it twice.
    fn event(&mut self, _: BirthEvent) {}
}

impl sim_effects::particle::update::Env for Bridge<'_> {
    fn rest_query(&mut self, particle: &Particle) -> bool {
        self.0.rest_query(particle)
    }
    /// A death effect is a new effect start, which the film records as its
    /// own start: playback does not start it twice.
    fn death(&mut self, _: &Particle, _: Handle, _: Handle) {}
    /// The movement stage is the render side's.
    fn movement(&mut self, _: u32, _: Handle, _: u32, _: f32) {}
}

impl Env for Bridge<'_> {
    fn systems(&mut self, effect: u32) -> Option<Vec<SystemSpec>> {
        Some(self.0.systems(effect)?.iter().map(|s| s.spec.clone()).collect())
    }
    fn child(&mut self, entry: u32) -> Option<SystemSpec> {
        self.0.child(entry)
    }
    fn scene(&self) -> Scene {
        self.1
    }
    /// The watcher's camera is the one observer, at scale 1.
    fn lod(&self) -> Lod {
        let v = self.1.view;
        Lod { observers: Some(vec![Observer { position: [v[0], v[1], v[2]], scale: 1.0 }]), ..Lod::default() }
    }
}

/// One particle as a frame draws it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spark {
    pub position: [f32; 3],
    pub size: f32,
    /// 1 when made, 0 at the end of its life.
    pub fade: f32,
    pub material: frame_scene::effect::EffectMaterial,
    pub colour: u32,
}

#[derive(Default)]
pub struct Particles {
    stepper: Stepper,
    /// How each (effect tag, system, emitter)'s particles look, kept from
    /// the start that made them.
    looks: BTreeMap<(u32, u16, u16), Looks>,
    /// Effect tags [`EffectDefs`] did not answer, for the caller's log.
    pub missing: BTreeSet<u32>,
    /// Starts with no place: no position and no object in the frame.
    pub unplaced: u64,
    /// Starts and births the pools had no room for, or the defs abandoned.
    pub dropped: u64,
}

impl Particles {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.stepper.len()
    }

    pub fn is_empty(&self) -> bool {
        self.stepper.is_empty()
    }

    pub fn clear(&mut self) {
        self.stepper.clear();
    }

    /// The particles of `start`, made from its tick, placed by the start or
    /// else by its object in `frame`.
    pub fn start(&mut self, start: &EffectStart, frame: &Frame, defs: &dyn EffectDefs) {
        let Some(systems) = defs.systems(start.tag) else {
            self.missing.insert(start.tag);
            return;
        };
        let object = frame.object(start.object);
        let Some(position) = start
            .position
            .or_else(|| object.map(|o| o.nodes.first().map_or(o.transform.position, |n| [n.0[10], n.0[11], n.0[12]])))
        else {
            self.unplaced += 1;
            return;
        };
        let direction = start.direction.or_else(|| object.map(|o| o.transform.forward)).unwrap_or([0.0, 0.0, 1.0]);
        for (s, system) in systems.iter().enumerate() {
            for (e, looks) in system.looks.iter().enumerate() {
                self.looks.insert((start.tag, s as u16, e as u16), *looks);
            }
        }
        let place = Place { position, direction, owner: start.object };
        // The object's node matrices and the effect's marker locations: a
        // mode-1 system finds its flagged locations among them.
        let mount = object.and_then(|o| {
            let locations = defs.locations(start.tag, o.tag)?;
            let nodes = o.nodes.iter().map(|n| node_place(&n.0)).collect();
            Some(Mount { nodes, locations })
        });
        let mut env = Bridge(defs, Scene::default());
        match mount {
            Some(mount) => self.stepper.start_at(&mut env, defs.retail(), start.tag, place, start.seed, mount),
            None => self.stepper.start(&mut env, defs.retail(), start.tag, place, start.seed),
        }
        self.dropped = self.stepper.dropped + self.stepper.unborn;
    }

    /// One fixed tick: every system births and every particle ages and
    /// moves; the spent ones go. `scene` is the film's tick and the view
    /// (the camera's position, forward and up) the inputs 12 and 13 read.
    pub fn tick(&mut self, defs: &dyn EffectDefs, scene: Scene) {
        self.stepper.tick(&mut Bridge(defs, scene), defs.retail());
        self.dropped = self.stepper.dropped + self.stepper.unborn;
    }

    /// The particles as drawn `alpha` (0 to 1) of the way to the next tick.
    pub fn draw(&self, alpha: f32) -> impl Iterator<Item = Spark> + '_ {
        let alpha = alpha.clamp(0.0, 1.0);
        // A child system's particles have no looks of their own yet.
        self.stepper.read().filter(|v| !v.child).filter_map(move |v| {
            let looks = self.looks.get(&(v.effect, v.system, v.emitter))?;
            Some(Spark {
                position: [0, 1, 2].map(|i| v.previous[i] + (v.position[i] - v.previous[i]) * alpha),
                size: looks.size,
                fade: (1.0 - (v.age + alpha * v.rate * TICK)).clamp(0.0, 1.0),
                material: looks.material,
                colour: looks.colour,
            })
        })
    }

    /// The particles a straight run from the film's start would hold at
    /// `tick`: the starts of the ticks before it, up to [`MAX_LIFE_TICKS`]
    /// back, each made and stepped as playing made and stepped it.
    /// `frames` holds the frames of `tick - MAX_LIFE_TICKS ..= tick` it has,
    /// in tick order. The view of every replayed tick is `view`: a seek
    /// cannot know where the camera was.
    pub fn rebuild<'a>(&mut self, frames: impl IntoIterator<Item = &'a Frame>, tick: u32, view: [f32; 9], defs: &dyn EffectDefs) {
        self.clear();
        let scene = |t: u32| Scene { ticks: t as i32, view };
        let from = tick.saturating_sub(MAX_LIFE_TICKS);
        let mut last = None;
        for frame in frames {
            if frame.tick < from || frame.tick > tick {
                continue;
            }
            if let Some(last) = last {
                for t in last + 1..=frame.tick {
                    self.tick(defs, scene(t));
                }
            }
            for start in &frame.effects {
                self.start(start, frame, defs);
            }
            last = Some(frame.tick);
        }
        if let Some(last) = last {
            for t in last + 1..=tick {
                self.tick(defs, scene(t));
            }
        }
    }
}

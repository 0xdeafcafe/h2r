//! The emitter step `0x247470` and the particle birth `0x247950` over the
//! particle store (docs/engine/sim-effects/sim-effects.md, "Emitter step and birth
//! tail"); the shape stage and the property evaluator they call are
//! [`super::shape`] and [`super::inputs`], the leaves [`super::place`].
//!
//! ```text
//! step(emitter, system, entry, params, prev, colour, dt)        0x247470
//!   emitter.previous = emitter.position
//!   prev?  matrix, position = prev's; position *= scale; position += matrix * params[+0x9c]
//!          matrix = matrix * euler(params[+0xa8], params[+0xac], 0)   when either angle is not small
//!   rate   acc += sample(params + 8) * [45dcfc] * dt           (not while a one-shot's list is non-empty)
//!   while acc + 1e-4 >= 1:  acc -= 1;  birth(frac, dt, scale);  frac += 1 / acc
//! birth(frac, dt, scale)                                          0x247950
//!   slot, draws (birth::new_particle); properties (inputs::evaluate); shape::shape
//!   position *= scale;  age = frac * dt * rate
//!   placed by the emitter's matrix and its position between last tick's and this one's
//!   (or by its own velocity, for an entry whose word +0xc is set); shape 8 sits on the ground
//!   the effect's velocity is added when the entry says so;  colour;  emitter count
//!   the particle tag's child systems, and its birth event
//! ```
//!
//! `entry` is the system's `0x38`-byte definition (`0x1751d0`'s answer: `+4`
//! the particle tag, `+0xc` a word, `+0x16` and `+0x17` flag bytes, `+0x30`
//! the emitter count, `+0x34` the emitters' blocks) and `params` the
//! emitter's `0xb8`-byte block, both addresses in the [`Retail`] space the
//! tags and the image share. Every float is retail's SSE op in retail's
//! operand order; the x87 steps are the shape stage's and
//! [`super::place`]'s.
//!
//! What the tail asks of the world is [`Tail`]: the particle tag's
//! interface (`0x137bd0`: its child entries and its birth event), the ground
//! under a shape-8 particle (`0x1697c0`) and the event's start (`0x246e60`).
//! The children it makes are [`Spawned`], which the stepper gives their own
//! emitters.

use sim_world::Handle;

use super::birth::{self, BIRTH_EPSILON, UNIT_SCALE};
use super::inputs::{self, Source};
use super::owner::Owners;
use super::place::{self, Placement};
use super::records::{Image, NONE, System};
use super::shape::{self, Inputs, Retail};
use super::table::ParticleTable;
use super::update::{addss, mulss, subss};

const ONE: f32 = 1.0;
/// `[0x45dcfc]`: the rate's scale.
const RATE_SCALE: u32 = 0x0045_dcfc;
/// `[0x44ac18]`: the angle under which a rotation is skipped.
const ANGLE_EPSILON: u32 = 0x0044_ac18;
/// `[0x45e21c]`: how far above the ground a shape-8 particle sits.
const GROUND_OFFSET: u32 = 0x0045_e21c;
/// The pointers `[0x4687a4]` (a zero vector), `[0x4687b0]` (up) and
/// `[0x4687bc]` (the direction's fallback) hold, and `[0x468760]`'s pair.
const ZERO_VECTOR: u32 = 0x0046_87a4;
const UP_VECTOR: u32 = 0x0046_87b0;
const FALLBACK_VECTOR: u32 = 0x0046_87bc;
const BASIS_DEFAULT: u32 = 0x0046_8760;
/// A system's colour word before an owner sets it.
pub const DEFAULT_COLOUR: u32 = 0xff80_8080;
/// The groups `0x246e60` dispatches a birth event by, as the guest's words:
/// an effect start, a footstep and a sound.
pub const GROUP_EFFECT: u32 = 0x6566_6665;
pub const GROUP_FOOT: u32 = 0x666f_6f74;
pub const GROUP_SOUND: u32 = 0x736e_6421;

fn f(bits: u32) -> f32 {
    f32::from_bits(bits)
}

fn vec3(r: &dyn Retail, at: u32) -> [f32; 3] {
    [f(r.word(at)), f(r.word(at.wrapping_add(4))), f(r.word(at.wrapping_add(8)))]
}

/// A location's transform, the `prev` record `0x247470` is given: a scale
/// (`+0`), the matrix (`+4`) and the position (`+0x28`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaceRecord {
    pub scale: f32,
    pub matrix: [f32; 9],
    pub position: [f32; 3],
}

impl PlaceRecord {
    pub const IDENTITY: [f32; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

    pub fn at(position: [f32; 3]) -> Self {
        Self { scale: 1.0, matrix: Self::IDENTITY, position }
    }
}

/// The location record the inputs read as their colour record: its
/// emission (`+0x1c`) and its byte `+3`.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Location {
    pub emission: f32,
    pub byte3: u8,
}

/// The words of the effect datum a system's owner names that birth reads.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct EffectWords {
    /// `+2` bit 3: the effect makes no particles.
    pub disabled: bool,
    /// `+0x30`: added to a particle's velocity when its entry says so.
    pub velocity: [f32; 3],
    /// `+0x6c` and `+0x70`: inputs 9 and 10.
    pub inputs: [u32; 2],
    /// `+0x74` and `+0x78`: the pair shapes 6 and 7 read.
    pub basis: [u32; 2],
}

/// What a system's tick reads that is not in the store.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// `[0x510c54]`: the clock's ticks (`+8`) and seconds a tick (`+4`).
    pub clock: (i32, u32),
    /// The renderer's view (`0x485618`): position, forward, up.
    pub view: [u32; 9],
    pub location: Location,
    /// The owner's words; `None` for an owner the stepper holds none of
    /// (read as an effect with nothing set).
    pub effect: Option<EffectWords>,
}

fn le32(b: &[u8], at: u32) -> u32 {
    u32::from_le_bytes(b[at as usize..at as usize + 4].try_into().expect("four bytes"))
}

/// [`Source`] over typed records: the particle's retail bytes, the system
/// and the frame.
pub struct Subject<'a> {
    pub particle: Option<Vec<u8>>,
    pub system: &'a System,
    pub frame: &'a Frame,
}

impl Source for Subject<'_> {
    fn particle_word(&self, off: u32) -> Option<u32> {
        self.particle.as_ref().map(|b| le32(b, off))
    }
    fn particle_half(&self, off: u32) -> Option<u16> {
        self.particle.as_ref().map(|b| u16::from_le_bytes(b[off as usize..off as usize + 2].try_into().expect("two bytes")))
    }
    fn place_word(&self, off: u32) -> Option<u32> {
        Some(self.system.word(off as usize))
    }
    fn colour_word(&self, off: u32) -> Option<u32> {
        Some(if off == 0x1c { self.frame.location.emission.to_bits() } else { 0 })
    }
    fn colour_byte(&self, off: u32) -> Option<u8> {
        Some(if off == 3 { self.frame.location.byte3 } else { 0 })
    }
    fn clock(&self) -> (i32, u32) {
        self.frame.clock
    }
    fn effect_word(&self, off: u32) -> Option<u32> {
        if self.system.owner() == NONE {
            return None;
        }
        let e = self.frame.effect.unwrap_or_default();
        Some(match off {
            0x6c => e.inputs[0],
            0x70 => e.inputs[1],
            _ => logging::gap!(0, "particles: an input reads effect word {off:#x}, which the typed evaluator does not hold (0x248df0)"),
        })
    }
    fn view_word(&self, i: usize) -> u32 {
        self.frame.view[i]
    }
    fn byte_scale(&self) -> u32 {
        inputs::BYTE_SCALE_BITS
    }
}

/// The evaluator's cache (`0x173ba0`'s output block, `0x54` bytes in the
/// guest): the seventeen inputs, which of them are computed, and which
/// particle the particle inputs are of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Props {
    pub values: [u32; 17],
    pub mask: u32,
    pub particle: Option<Handle>,
}

impl Props {
    /// The system's tick (`0x175270`): every input from the system, the
    /// location and the clock, with no particle.
    pub fn refresh(&mut self, system: &System, frame: &Frame) {
        let subject = Subject { particle: None, system, frame };
        inputs::evaluate_from(&subject, 0x1_ffff, &mut self.values);
        self.mask = 0x1_ffff;
        self.particle = None;
    }
}

/// What a particle tag answers (`0x137bd0`'s object): the child systems its
/// definition makes and the event it starts at birth.
#[derive(Clone, Debug, PartialEq)]
pub struct Interface {
    /// Addresses of the child entries (`[+0x1c](i)` for `i < [+0x18]()`).
    pub children: Vec<u32>,
    /// The event's group (`[+0x10]()`) and tag (`[+0x14]()`), when the tag
    /// is not -1.
    pub event: Option<EventRef>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventRef {
    pub group: u32,
    pub tag: u32,
}

/// The ground a shape-8 particle's ray found (the query's record `+8` and
/// `+0x28`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ground {
    pub point: [f32; 3],
    pub normal: [f32; 3],
}

/// A birth event as `0x246e60` is given it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BirthEvent {
    /// [`GROUP_EFFECT`], [`GROUP_FOOT`] or [`GROUP_SOUND`] start something;
    /// any other group does nothing.
    pub group: u32,
    pub tag: u32,
    pub placement: Placement,
    /// The newborn's handle.
    pub particle: u32,
    /// The particle tag.
    pub definition: u32,
}

/// What the birth tail asks of the world.
pub trait Tail {
    /// `0x137bd0` and the object's accessors; `None` for a tag with no
    /// interface.
    fn interface(&mut self, tag: u32) -> Option<Interface>;
    /// `0x1697c0(0x800005, start, delta, -1, -1, out)`: the first level
    /// surface along `delta` from `start`.
    fn ground(&mut self, start: [f32; 3], delta: [f32; 3]) -> Option<Ground>;
    /// `0x246e60`.
    fn event(&mut self, event: BirthEvent);
}

/// A child system a birth made (`0x173fd0`): its handle, its entry and the
/// particle it follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spawned {
    pub system: Handle,
    pub entry: u32,
    pub parent: Handle,
}

/// The world a step runs in.
pub struct Ctx<'a> {
    pub r: &'a dyn Retail,
    pub tail: &'a mut dyn Tail,
    pub table: &'a mut ParticleTable,
    /// The birth stream: the shared draws of the start.
    pub stream: &'a mut u32,
    pub props: &'a mut Props,
    pub frame: &'a Frame,
    pub spawned: &'a mut Vec<Spawned>,
    /// Births the pool or the owner stopped.
    pub unborn: &'a mut u64,
    /// The effect owners' system pairs (`0x178af0`, `0x178b30`).
    pub owners: &'a mut Owners,
}

/// One call of `0x247470`.
#[derive(Clone, Copy, Debug)]
pub struct StepCall {
    pub emitter: Handle,
    pub system: Handle,
    pub entry: u32,
    pub params: u32,
    pub prev: Option<PlaceRecord>,
    /// `[system + 0x50]`: the colour the particles take.
    pub colour: u32,
    pub dt: f32,
}

/// `0x247470`.
pub fn step(c: &mut Ctx<'_>, k: &StepCall) {
    let r = c.r;
    let Some(system) = c.table.systems.live(k.system, "emitter::step: system") else { return };
    let flags = system.flags();
    let mut scale = ONE;
    {
        let Some(e) = c.table.emitters.live_mut(k.emitter, "emitter::step: emitter") else { return };
        let here = e.position();
        e.set_previous(here);
        if let Some(prev) = &k.prev {
            // `0x173b90`: the system's bit 10 takes the place's scale.
            if flags & 0x400 != 0 {
                scale = prev.scale;
            }
            e.set_matrix(&prev.matrix);
            let offset = place::mat3_vec(&prev.matrix, vec3(r, k.params.wrapping_add(0x9c)));
            let place_scaled = [mulss(prev.position[0], scale), mulss(prev.position[1], scale), mulss(prev.position[2], scale)];
            let (a0, a1) = (f(r.word(k.params.wrapping_add(0xa8))), f(r.word(k.params.wrapping_add(0xac))));
            let epsilon = f(r.word(ANGLE_EPSILON));
            // `fcomip eps, |a|; jbe`: unordered or `eps <= |a|` rotates; a
            // small second angle then tests the first.
            let small = |a: f32| epsilon > subss(a, 0.0).abs();
            if !small(a1) || !small(a0) {
                let turned = place::mat3_mul(&prev.matrix, &place::euler(a0, a1, 0.0));
                e.set_matrix(&turned);
            }
            e.set_position([addss(place_scaled[0], offset[0]), addss(place_scaled[1], offset[1]), addss(place_scaled[2], offset[2])]);
        }
    }

    // `0x173b80`: a one-shot entry accumulates only while its list is empty.
    let one_shot = r.byte(k.entry.wrapping_add(0x16)) >> 2 & 1 != 0;
    let first = c.table.emitters.get(k.emitter).expect("a live emitter").first();
    if !one_shot || first == NONE {
        let rate = mulss(shape::sample(r, &c.props.values, k.params.wrapping_add(8)), f(r.word(RATE_SCALE)));
        let e = c.table.emitters.get_mut(k.emitter).expect("a live emitter");
        let acc = addss(mulss(rate, k.dt), e.accumulator());
        e.set_accumulator(acc);
    }
    let acc = c.table.emitters.get(k.emitter).expect("a live emitter").accumulator();
    // `comiss acc + 1e-4, 1.0; jb`: below or unordered stops.
    if !(addss(acc, BIRTH_EPSILON) >= ONE) {
        return;
    }
    // `0x247130` the system's bit 9 and `0x247120` the entry's bit 7 spread
    // the births across the tick; otherwise all are born at its end.
    let spread = flags >> 9 & 1 != 0 && r.byte(k.entry.wrapping_add(0x16)) >> 7 & 1 != 0;
    let (mut frac, advance, dt) = if spread { (0.0, ONE / acc, k.dt) } else { (ONE, 0.0, 0.0) };
    let mut births = 0u32;
    loop {
        let e = c.table.emitters.get_mut(k.emitter).expect("a live emitter");
        let acc = e.accumulator();
        if !(addss(acc, BIRTH_EPSILON) >= ONE) {
            break;
        }
        e.set_accumulator(subss(acc, ONE));
        births += 1;
        if births > birth::MAX_BIRTHS {
            // Retail runs on until the pool is full (an infinite owed count never ends); the debt is dropped.
            logging::gap!((), "particles emitter::step: an emitter owes more than {} births in one tick; the rest is dropped", birth::MAX_BIRTHS);
            c.table.emitters.get_mut(k.emitter).expect("a live emitter").set_accumulator(0.0);
            break;
        }
        born(c, k, frac, dt, scale);
        frac = addss(frac, advance);
    }
}

/// `0x247950`.
fn born(c: &mut Ctx<'_>, k: &StepCall, frac: f32, dt: f32, scale: f32) {
    let r = c.r;
    let system = c.table.systems.get(k.system).expect("a live system").clone();
    let owner = system.owner();
    let effect = (owner != NONE).then(|| c.frame.effect.unwrap_or_default());
    if effect.is_some_and(|e| e.disabled) {
        return;
    }
    let Some(handle) = birth::new_particle(c.table, k.emitter, c.stream, system.age().to_bits()) else {
        *c.unborn += 1;
        return;
    };
    let mut p = *c.table.particles.get(handle).expect("a live handle");

    // The particle's inputs: new, so the cache of the last one is dropped.
    if c.props.particle != Some(handle) {
        c.props.particle = Some(handle);
        c.props.mask &= 0xffff_07f0;
    }
    let subject = Subject { particle: Some(p.to_retail()), system: &system, frame: c.frame };
    inputs::evaluate_from(&subject, !c.props.mask & 0xf80f, &mut c.props.values);
    c.props.mask |= 0xf80f;

    let basis = match effect {
        Some(e) => e.basis,
        None => {
            let pair = r.word(BASIS_DEFAULT);
            [r.word(pair), r.word(pair.wrapping_add(4))]
        }
    };
    shape::shape(r, &mut p, k.params, &Inputs { values: &c.props.values, basis: Some(basis) }, c.stream);

    let scaled = [mulss(scale, p.position[0]), mulss(scale, p.position[1]), mulss(scale, p.position[2])];
    p.position = scaled;
    p.age = addss(mulss(mulss(frac, dt), p.rate), p.age);

    if r.half(k.entry.wrapping_add(0xc)) != 0 {
        // Its own velocity carries it: the part of the tick it has lived.
        let w = mulss(subss(ONE, frac), dt);
        p.position = [0, 1, 2].map(|i| addss(mulss(p.velocity[i], w), scaled[i]));
    } else {
        let carried = match effect {
            Some(e) => e.velocity,
            None => vec3(r, r.word(ZERO_VECTOR)),
        };
        let (here, before, matrix) = {
            let e = c.table.emitters.get(k.emitter).expect("a live emitter");
            (e.position(), e.previous(), e.matrix())
        };
        let w = subss(ONE, frac);
        let lerp = [
            addss(mulss(here[0], frac), mulss(before[0], w)),
            addss(mulss(before[1], w), mulss(here[1], frac)),
            addss(mulss(before[2], w), mulss(here[2], frac)),
        ];
        let moved = place::mat3_vec(&matrix, p.position);
        p.position = [addss(lerp[0], moved[0]), addss(lerp[1], moved[1]), addss(lerp[2], moved[2])];
        p.velocity = place::mat3_vec(&matrix, p.velocity);
        if r.word(k.params.wrapping_add(shape::at::KIND)) == 8 {
            let start = [p.position[0], p.position[1], addss(p.position[2], ONE)];
            match c.tail.ground(start, [0.0, 0.0, -1.0]) {
                Some(hit) => {
                    let lift = f(r.word(GROUND_OFFSET));
                    p.position = [0, 1, 2].map(|i| addss(mulss(hit.normal[i], lift), hit.point[i]));
                    // At rest, born this tick.
                    p.flags |= 0x0a;
                    p.velocity = hit.normal;
                }
                None => p.flags |= super::records::flag::EXPIRED,
            }
        }
        if r.byte(k.entry.wrapping_add(0x16)) >> 4 & 1 != 0 {
            p.velocity = [addss(p.velocity[0], carried[0]), addss(carried[1], p.velocity[1]), addss(carried[2], p.velocity[2])];
        }
    }
    p.colour = k.colour;
    *c.table.particles.get_mut(handle).expect("a live handle") = p;
    {
        let e = c.table.emitters.get_mut(k.emitter).expect("a live emitter");
        e.set_count(e.count().wrapping_add(1));
    }

    // The tail: the particle tag's child systems and its birth event.
    let tag = r.word(k.entry.wrapping_add(4));
    let Some(interface) = c.tail.interface(tag) else {
        logging::gap!((), "particles: birth: particle tag {tag:#x} has no interface (retail calls through its null object): no children and no event");
        return;
    };
    for (index, &child) in interface.children.iter().enumerate() {
        if let Some(made) = create(c, &system, child, tag, index as u32) {
            attach(c, k.system, made, handle, p.rate);
            c.spawned.push(Spawned { system: made, entry: child, parent: handle });
        }
    }
    if let Some(event) = interface.event {
        let placement = place::placement(p.velocity, p.position, vec3(r, r.word(UP_VECTOR)), vec3(r, r.word(FALLBACK_VECTOR)), 0);
        c.tail.event(BirthEvent { group: event.group, tag: event.tag, placement, particle: handle.raw(), definition: tag });
    }
}

/// The flags `0x173fd0` gives a system of an entry whose `+0x16` byte is
/// `byte`: loops and active, bit 0 to 0x10, bit 1 to 0x20, bit 2 to 0x40.
pub fn system_flags(byte: u8) -> u16 {
    9u16 | u16::from(byte & 1) << 4 | u16::from(byte >> 1 & 1) << 5 | u16::from(byte >> 2 & 1) << 6
}

/// `0x173fd0(edi = entry; stack: owner, tag, index, -1)`: a child system for
/// `entry`, or none. The owner's free pair (`0x178af0`) is the stepper's
/// [`Owners`]; a made system takes a pair (`0x178b30`) when `tag` is an effect.
fn create(c: &mut Ctx<'_>, parent: &System, entry: u32, tag: u32, index: u32) -> Option<Handle> {
    let r = c.r;
    let byte = r.byte(entry.wrapping_add(0x16));
    if byte >> 3 & 1 != 0 {
        return None;
    }
    let definition = r.word(entry.wrapping_add(4));
    if definition == NONE || c.tail.interface(definition).is_none() {
        return None;
    }
    if (r.word(entry.wrapping_add(0x30)) as i32) <= 0 {
        return None;
    }
    // `0x178af0`: an owner with every pair in use makes no system.
    let owner = parent.owner();
    if !c.owners.has_free(owner) {
        return None;
    }
    let mut s = System::default();
    s.set_flags(system_flags(byte));
    for off in [0x28usize, 0x2c] {
        // `fild draw; fmul [45dc50]; fstp`: exact in the register, rounded
        // once by the store.
        let draw = birth::draw(c.stream);
        s.set_word(off, ((f64::from(draw) * f64::from(UNIT_SCALE)) as f32).to_bits());
    }
    s.set_tag(tag);
    s.set_owner(parent.owner());
    for link in [0x38usize, 0x3c, 0x30, 0x34, 0x40, 0x44, 0x4c] {
        s.set_word(link, NONE);
    }
    s.raw[0x0e..0x10].copy_from_slice(&(index as u16).to_le_bytes());
    s.set_word(0x14, NONE);
    s.set_word(0x48, 0);
    s.set_colour(DEFAULT_COLOUR);
    let made = c.table.systems.alloc(s)?;
    // `0x178b30`: an owner whose tag is an effect pairs the entry with the system.
    if owner != NONE && effect_tag(r, tag) {
        c.owners.add(owner, entry, made.raw());
    }
    Some(made)
}

/// Whether tag `tag` is of the effect group: `[[0x4e3b44] + (tag as i16) * 16]`.
fn effect_tag(r: &dyn Retail, tag: u32) -> bool {
    let index = i32::from(tag as u16 as i16) as u32;
    r.word(r.word(0x004e_3b44).wrapping_add(index << 4)) == crate::systems::EFFECT_GROUP
}

/// `0x175070` and the lines after it in `0x247950`: the child at the end
/// of the parent's list, following the particle.
fn attach(c: &mut Ctx<'_>, parent: Handle, child: Handle, particle: Handle, rate: f32) {
    // The list: the child's next is none; an empty list's head takes it;
    // else the tail's next takes it and its previous is the tail.
    {
        let head = c.table.systems.get(parent).expect("a live system").word(0x40);
        let tail = c.table.systems.get(parent).expect("a live system").word(0x44);
        c.table.systems.get_mut(child).expect("a live system").set_word(0x38, NONE);
        if head == NONE {
            c.table.systems.get_mut(parent).expect("a live system").set_word(0x40, child.raw());
        }
        if tail == NONE {
            c.table.systems.get_mut(child).expect("a live system").set_word(0x3c, NONE);
        } else {
            if let Some(last) = c.table.systems.chain(tail, "emitter::attach: the parent's last child") {
                c.table.systems.get_mut(last).expect("a live system").set_word(0x38, child.raw());
                c.table.systems.get_mut(child).expect("a live system").set_word(0x3c, last.raw());
            }
        }
        c.table.systems.get_mut(parent).expect("a live system").set_word(0x44, child.raw());
    }
    let s = c.table.systems.get_mut(child).expect("a live system");
    s.set_word(0x48, parent.raw());
    s.set_word(0x4c, particle.raw());
    // A particle with a life: the child lives its length.
    let life = if rate > 0.0 { ONE / rate } else { 0.0 };
    s.set_flags(s.flags() | 1);
    s.set_age(0.0);
    s.set_rate(if life > 0.0 { ONE / life } else { ONE });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_at_a_position_is_the_identity_there() {
        let p = PlaceRecord::at([1.0, 2.0, 3.0]);
        assert_eq!((p.scale, p.matrix, p.position), (1.0, PlaceRecord::IDENTITY, [1.0, 2.0, 3.0]));
    }

    #[test]
    fn a_fresh_cache_has_nothing_computed() {
        assert_eq!(Props::default().mask, 0);
    }
}

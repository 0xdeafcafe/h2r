//! The system clock `0x175270`, the location it makes (`0x248620`, linked by
//! `0x248d90`) and the emission fade `0x248970` over the particle store
//! (docs/rewrites/sim-effects/sim-effects.md, "System clock and emission fade").
//!
//! ```text
//! system_tick(system, a, b, cursor, place, always)                 0x175270
//!   system.flags |= 0x101
//!   cursor == none:  location = new_location()   0x248620   (no slot: cursor stays none, done)
//!                    link_location(system, loc)  0x248d90
//!   system.age = (b + a) * system.rate
//!   inputs refreshed from the system and the location's old emission
//!   fade                                                        0x248970
//!     location.position = place.position;  location.byte2 = always
//!     emission = always ? 1 : the nearest observer's ramp (never below the system's floor)
//!     props[7] = emission
//!     for each emitter block of the entry: the location's emitter (made and linked
//!     when the list runs out), then emitter::step                  0x247470
//!   cursor = location.next
//! ```
//!
//! `0x175270` takes the system in `ebx` and three stack words: the record
//! `{a, b, cursor}`, the place record and the `always` byte. It handles one
//! location, and hands the cursor on to the next. How long a system
//! lives, and so how many ticks it is called for, is not here: the effect's
//! event time (`0x1792b0`, [`super::stepper`]) and its location walk
//! `0x178c80` ([`super::walk`]) decide it.
//!
//! The observers the fade measures from are the local players' views
//! (`[0x4e8c20]`, `0x358` bytes each from `0x4e9c8c`); the distance is the
//! x87's, at the game's binary64 precision, scaled by the observer's
//! `+0x50`.

use sim_world::Handle;

use super::emitter::{self, Ctx, Frame, Location, PlaceRecord, StepCall};
use super::records::{Emitter, LocationRecord, NONE};
use super::shape::Retail;
use super::table::ParticleTable;
use super::update::{addss, mulss, subss};

/// What `0x175270` adds to a system's flags word (`+0xc`) each tick.
pub const TICKED: u16 = 0x101;
/// A system's flag that floors the fade at one (`0x248970`'s bit 10).
pub const FLOOR: u16 = 1 << 10;
/// `[0x468788]` points at the vector a location starts at.
pub(super) const ORIGIN_PTR: u32 = 0x0046_8788;
/// `[0x45dbbc]` and `[0x45dbc0]`: the floats a location starts with at `+0x2c` and `+0x1c`.
pub(super) const START_AT_2C: u32 = 0x0045_dbbc;
pub(super) const START_AT_1C: u32 = 0x0045_dbc0;

/// One local player's view: where, and the scale its distances take.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Observer {
    /// The observer record's `+0` position.
    pub position: [f32; 3],
    /// The record's `+0x50`.
    pub scale: f32,
}

/// What the fade reads of the world.
#[derive(Clone, Debug, PartialEq)]
pub struct Lod {
    /// The local players, `[0x4e8c20] + 8` of them. `None` when `[0x4686c4]`
    /// is -1: retail then reads page zero for the observer, a logged gap
    /// that takes one observer at zero with scale zero.
    pub observers: Option<Vec<Observer>>,
    /// `[0x510c50]` set with its byte `+5` non-zero: every system is seen at full emission.
    pub no_lod: bool,
    /// `[0x4ba034]`: the render frame counter a new location takes at `+0x30`.
    pub frame: u32,
    /// `0x175270`'s third argument: the owner asks for full emission.
    pub always: bool,
}

impl Default for Lod {
    fn default() -> Self {
        Self { observers: Some(Vec::new()), no_lod: false, frame: 0, always: false }
    }
}

fn f(bits: u32) -> f32 {
    f32::from_bits(bits)
}

/// `0x248620`: a location with no emitters, at the origin vector, its
/// emission and word `+0x2c` the image's start values, the frame counter at
/// `+0x30`, and a colour byte drawn from the effects stream. `None` when
/// the pool is full (no draw is made).
pub fn new_location(table: &mut ParticleTable, r: &dyn Retail, stream: &mut u32, frame: u32) -> Option<Handle> {
    let h = table.locations.alloc(LocationRecord::default())?;
    let origin = r.word(ORIGIN_PTR);
    let vector = [r.word(origin), r.word(origin.wrapping_add(4)), r.word(origin.wrapping_add(8))];
    // `imul 19660Dh; add 3C6EF35Fh; shr 10h; imul 0FFh; shr 10h`.
    *stream = stream.wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
    let byte = ((*stream >> 16).wrapping_mul(0xff) >> 16) as u8;
    let rec = table.locations.get_mut(h).expect("a live handle");
    rec.set_first(NONE);
    rec.set_last(NONE);
    rec.set_next(NONE);
    for (i, w) in vector.iter().enumerate() {
        rec.set_word(0x10 + 4 * i, *w);
        rec.set_word(0x20 + 4 * i, *w);
    }
    rec.set_word(0x2c, r.word(START_AT_2C));
    rec.set_word(0x1c, r.word(START_AT_1C));
    rec.set_word(0x30, frame);
    rec.raw[3] = byte;
    Some(h)
}

/// `0x248d90`: `loc` at the end of `system`'s list of locations (`+0x30`
/// first, `+0x34` last).
pub fn link_location(table: &mut ParticleTable, system: Handle, loc: Handle) {
    let word = loc.raw();
    table.locations.get_mut(loc).expect("a live location").set_next(NONE);
    let (first, last) = {
        let s = table.systems.get(system).unwrap_or_else(|| panic!("particles: a location linked to system {:#x}, which is not live", system.raw()));
        (s.word(0x30), s.word(0x34))
    };
    if first == NONE {
        table.systems.get_mut(system).expect("a live system").set_word(0x30, word);
    }
    if last != NONE {
        let before = table.locations.at_chain(last).unwrap_or_else(|| panic!("particles: system {:#x}'s last location {last:#x} is not live", system.raw()));
        table.locations.get_mut(before).expect("a live location").set_next(word);
    }
    table.systems.get_mut(system).expect("a live system").set_word(0x34, word);
}

/// The entry's distance words the fade ramps by (`+0x18` .. `+0x2c`).
struct Range {
    near: f32,
    ramp_in: f32,
    in_scale: f32,
    far: f32,
    ramp_out: f32,
    out_scale: f32,
}

impl Range {
    fn read(r: &dyn Retail, entry: u32) -> Self {
        let w = |off: u32| f(r.word(entry.wrapping_add(off)));
        Self { near: w(0x18), ramp_in: w(0x1c), in_scale: w(0x20), far: w(0x24), ramp_out: w(0x28), out_scale: w(0x2c) }
    }

    /// The ramp at distance `d`: zero outside (`near`, `far`), up across
    /// `ramp_in`, down across `ramp_out`, one between. Every compare is a
    /// `comiss` and `ja`, so an unordered one is the other way.
    #[allow(clippy::neg_cmp_op_on_partial_ord)]
    fn at(&self, d: f32) -> f32 {
        if !(d > self.near) || !(self.far > d) {
            return 0.0;
        }
        if addss(self.ramp_in, self.near) > d {
            return mulss(subss(d, self.near), self.in_scale);
        }
        if d > subss(self.far, self.ramp_out) {
            return mulss(subss(self.far, d), self.out_scale);
        }
        1.0
    }
}

/// An observer's distance to `from`: the x87's sum of squares (z, then y,
/// then x) and root at binary64, times the observer's scale, stored as `f32`.
fn distance(from: [f32; 3], to: &Observer) -> f32 {
    let d = |a: f32, b: f32| f64::from(a) - f64::from(b);
    let (dx, dy, dz) = (d(from[0], to.position[0]), d(from[1], to.position[1]), d(from[2], to.position[2]));
    ((dz * dz + dy * dy + dx * dx).sqrt() * f64::from(to.scale)) as f32
}

/// One observer folded into the emission so far: the larger of the two,
/// never below `floor`, as `0x248970`'s `comiss` ladder leaves it.
fn fold(current: f32, seen: f32, floor: f32) -> f32 {
    let higher = if seen > floor { seen } else { floor };
    if current > higher {
        current
    } else if seen > floor {
        seen
    } else {
        floor
    }
}

/// The location's emission, `0x248970` up to its emitter loop: with `always`
/// one; else the largest ramp over the observers (zero with none), each at
/// least `floor` (`flags` bit 10 makes that one).
pub fn fade(r: &dyn Retail, entry: u32, flags: u16, lod: &Lod, position: [f32; 3]) -> f32 {
    if lod.always {
        return 1.0;
    }
    let count = lod.observers.as_ref().map_or(1, Vec::len);
    if count == 0 {
        return 0.0;
    }
    // Retail reads page zero for the observer: position and scale zero.
    let page_zero;
    let observers = match &lod.observers {
        Some(o) => o,
        None => {
            page_zero = logging::gap!(vec![Observer { position: [0.0; 3], scale: 0.0 }], "particles: the emission fade measures from a director that is not set ([0x4686c4] is -1): retail reads page zero for the observer, taken as an observer at zero with scale zero (0x248970)");
            &page_zero
        }
    };
    let range = Range::read(r, entry);
    let floor = if flags & FLOOR != 0 { 1.0 } else { 0.0 };
    let mut emission = 0.0;
    for observer in observers {
        let d = distance(position, observer);
        let seen = if lod.no_lod { 1.0 } else { range.at(d) };
        emission = fold(emission, seen, floor);
    }
    emission
}

/// One call of `0x175270`.
#[derive(Clone, Copy, Debug)]
pub struct Tick {
    pub system: Handle,
    /// The system's entry (`0x1751d0`'s answer).
    pub entry: u32,
    /// The record's `+0` and `+4`: the time the system's age is made of.
    pub a: f32,
    pub b: f32,
    /// The record's `+8`: the location to handle, [`NONE`] to make one.
    pub cursor: u32,
    /// The place the system emits from.
    pub place: PlaceRecord,
    /// Seconds a tick, for the emitter step.
    pub dt: f32,
}

/// `0x175270`: one system's tick over one location. Returns the cursor for
/// the next call: the location's next, or [`NONE`] when no location could be made.
pub fn system_tick(c: &mut Ctx<'_>, k: &Tick, lod: &Lod) -> u32 {
    let r = c.r;
    {
        let s = c.table.systems.get_mut(k.system).unwrap_or_else(|| panic!("particles: a system tick on system {:#x}, which is not live", k.system.raw()));
        s.set_flags(s.flags() | TICKED);
    }
    let mut cursor = k.cursor;
    if cursor == NONE {
        let Some(made) = new_location(c.table, r, c.stream, lod.frame) else {
            return NONE;
        };
        link_location(c.table, k.system, made);
        c.table.locations.get_mut(made).expect("a live location").set_position(k.place.position);
        cursor = made.raw();
    }
    let loc = c.table.locations.at_chain(cursor).unwrap_or_else(|| panic!("particles: a system tick on location {cursor:#x}, which is not live"));
    let system = {
        let s = c.table.systems.get_mut(k.system).expect("a live system");
        s.set_age(mulss(addss(k.b, k.a), s.rate()));
        s.clone()
    };

    // The inputs, from the location as the last tick left it.
    let old = c.table.locations.get(loc).expect("a live location");
    let before = Frame { location: Location { emission: old.emission(), byte3: old.byte3() }, ..*c.frame };
    c.props.refresh(&system, &before);

    // The fade.
    let emission = {
        let rec = c.table.locations.get_mut(loc).expect("a live location");
        rec.set_position(k.place.position);
        rec.raw[2] = u8::from(lod.always);
        let e = fade(r, k.entry, system.flags(), lod, k.place.position);
        rec.set_emission(e);
        e
    };
    c.props.values[7] = emission.to_bits();
    let byte3 = c.table.locations.get(loc).expect("a live location").byte3();
    let frame = Frame { location: Location { emission, byte3 }, ..*c.frame };

    let count = r.word(k.entry.wrapping_add(0x30)) as i32;
    let blocks = r.word(k.entry.wrapping_add(0x34));
    let mut next = c.table.locations.get(loc).expect("a live location").first();
    for i in 0..count.max(0) as u32 {
        if next == NONE {
            let Some(made) = new_emitter(c.table, loc) else { break };
            next = made.raw();
        }
        let Some(em) = c.table.emitters.at_chain(next) else {
            panic!("particles: location {cursor:#x}'s emitter {next:#x} is not live");
        };
        let call = StepCall {
            emitter: em,
            system: k.system,
            entry: k.entry,
            params: blocks.wrapping_add(0xb8u32.wrapping_mul(i)),
            prev: Some(k.place),
            colour: system.colour(),
            dt: k.dt,
        };
        let mut inner = Ctx {
            r,
            tail: &mut *c.tail,
            table: &mut *c.table,
            stream: &mut *c.stream,
            props: &mut *c.props,
            frame: &frame,
            spawned: &mut *c.spawned,
            unborn: &mut *c.unborn,
            owners: &mut *c.owners,
        };
        emitter::step(&mut inner, &call);
        next = c.table.emitters.get(em).expect("a live emitter").next();
    }
    c.table.locations.get(loc).expect("a live location").next()
}

/// A new emitter at the end of `loc`'s list, as `0x248970` makes one: no
/// particles, no next, nothing owed.
fn new_emitter(table: &mut ParticleTable, loc: Handle) -> Option<Handle> {
    let mut raw = Emitter::default();
    raw.set_first(NONE);
    raw.set_next(NONE);
    raw.set_accumulator(0.0);
    let h = table.emitters.alloc(raw)?;
    let word = h.raw();
    let (first, last) = {
        let l = table.locations.get(loc).expect("a live location");
        (l.first(), l.last())
    };
    if first == NONE {
        table.locations.get_mut(loc).expect("a live location").set_first(word);
    }
    if last != NONE {
        let before = table.emitters.at_chain(last).unwrap_or_else(|| panic!("particles: location's last emitter {last:#x} is not live"));
        table.emitters.get_mut(before).expect("a live emitter").set_next(word);
    }
    table.locations.get_mut(loc).expect("a live location").set_last(word);
    Some(h)
}

/// The emitters of the location `cursor` names, in list order.
pub fn emitters_of(table: &ParticleTable, cursor: u32) -> Vec<Handle> {
    let mut out = Vec::new();
    let Some(loc) = table.locations.at_chain(cursor) else { return out };
    let mut word = table.locations.get(loc).map_or(NONE, |l| l.first());
    while let Some(h) = table.emitters.at_chain(word) {
        out.push(h);
        word = table.emitters.get(h).map_or(NONE, |e| e.next());
    }
    out
}

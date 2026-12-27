//! The particle walk `0x00175610` in Rust: one system's emitters and
//! their particles, in the guest's order, each as the five arguments it
//! hands the per-particle callback (docs/engine/native-render/objects/native-particles.md,
//! "Walking a system's particles"). [`walk`] makes them, and the input
//! block's writes on the way, without calling the callback: a GPU
//! particle system takes its births from them.
//!
//! **Code** (`h2 disasm`): `0x00175610(system, location, callback, draw)`
//! (`ret 0x10`), EDI the input block (`particle_emission`'s `state`).
//!
//! 1. A new `system` takes the block's `+0x48` and clears inputs `0x670`;
//!    a new `location` takes `+0x4c` and clears `0x13080`. `0x001751d0`
//!    finds the system's definition (stride 0x38) through the tag of
//!    `system + 0x10`: an `effe`'s event `+0x14` and system `+0xe`, a
//!    breakable surface's (`bsdt`) system `+0xe` of its `+0x18` block, or,
//!    for a particle's (`prt3`) or particle model's (`PRTM`) child system,
//!    its parent's (`system + 0x48`) definition's particle tag (`+4`),
//!    whose singleton (`0x00137bd0`) the guest points at that tag and
//!    asks (`[vtable+0x1c]`) for its system `+0xe`: `prt3` `+0x88`,
//!    `PRTM` `+0x7c`.
//! 2. The emitters: from `location + 4` through `[0x51ec88]` (stride
//!    0x4c, `+4` the first particle, `+8` the next emitter), beside the
//!    definition's emitters (`+0x34`, stride 0xb8). An emitter with no
//!    particle is passed by.
//! 3. Per emitter: its inputs (`+0xb4 & 0x107f0`, `0x00173ba0`), then the
//!    properties `+0xb0` keeps per emitter: bit 0 alpha (`+0x68`), bit 1
//!    colour (`+0x58`, `0x00246d80`), bit 2 size (`+0x48`, times the
//!    scale, 1).
//! 4. Per particle (`[0x51ec84]`, 0x40 bytes, `+4` the next): a new
//!    particle takes `+0x50` and clears inputs `0xf80f`; its inputs
//!    (`+0xb4 & 0xf80f`), the properties the emitter's bits leave per
//!    particle, then the callback with the particle, the block, its
//!    `+0x1c` position, its `+0x28` axis, the size, the tint (alpha,
//!    red, green, blue) and `draw`.
//!
//! A local-space system (definition `+0xc`) passes each particle's
//! position and axis through the emitter's frame ([`Frame`], `0x00248450`).
//!
//! A system whose `+0xc` bit 10 is set multiplies each size by the viewer's
//! local-space scale ([`local_size_scale`], `0x0003eb70`), else by 1.
//!
//! Refused by name, before any emitter is evaluated: a child system
//! whose parent's particle tag has no singleton or a singleton with
//! another vtable, and a callback other than `0x00224550` and the particle
//! model's `0x00224fd0` ([`MODEL_ENTRY`], whose input mask is the model's
//! `+0xd8`, its part lane the particle's `+0x1a`), whose input
//! caching ([`walk`]
//! models it, `particle_emission`'s step 1) the next particle reads.

use std::collections::BTreeMap;

use crate::function_eval::constant::ONE;
use crate::light_constants::Error;
use crate::particle_emission::{self as pe, CALLBACK_INPUTS, Model};
use guest_layout::TagEntry;
use guest_layout::datum::layout as datum;
use guest_layout::memory::GuestMemory;
use guest_layout::points::SCENARIO;
use guest_layout::tags::tag_data_raw;
use sim_tags::generated::layout::{
    Bsdt, Effe, EffeEvents, EffeEventsParticleSystems as System, EffeEventsParticleSystemsEmitters as Emitter,
    PRTM as ParticleModel, Prt3, Scnr, ScnrSkies, Sky,
};

/// The particle model's (`PRTM`) per-particle callback: `0x00224fd0`
/// draws the particle as a model part. It caches the model's `+0xd8`
/// inputs (`0xf80f`) where `0x00224550` caches the particle's `+0x98`,
/// and picks its part by the particle's `+0x1a` lane modulo the model's
/// `+0x80` count.
pub const MODEL_ENTRY: u32 = 0x0022_4fd0;
/// The walk.
pub const ENTRY: u32 = 0x0017_5610;
/// The emitter instances (a pointer to the array header; `+0x44` its data).
pub const EMITTERS: u32 = 0x0051_ec88;
/// The particle instances (likewise).
pub const PARTICLES: u32 = 0x0051_ec84;
/// The tag instances (16 bytes each: group, ..., `+8` the data).
pub const TAGS: u32 = guest_layout::tags::TAG_ENTRIES_GLOBAL;
/// The emitter's inputs (`+0xb4` masked).
pub const EMITTER_INPUTS: u32 = 0x107f0;
/// Emitters and particles a walk visits before it stops: the guest would
/// run on round a cycle in a list.
pub const LIMIT: usize = 1 << 16;

/// The walk's arguments and EDI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Call {
    pub system: u32,
    pub location: u32,
    pub callback: u32,
    pub draw: u32,
    /// EDI: the input block.
    pub state: u32,
}

impl Call {
    /// The walk entered with ESP `esp` (its return address) and EDI `edi`.
    pub fn at(m: &dyn GuestMemory, esp: u32, edi: u32) -> Result<Call, Error> {
        let a = |i: u32| m.u32(esp.wrapping_add(4 + 4 * i));
        Ok(Call { system: a(0)?, location: a(1)?, callback: a(2)?, draw: a(3)?, state: edi })
    }
}

/// One callback's arguments, by value, and what a birth reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Emitted {
    /// The particle record's address.
    pub particle: u32,
    /// Its `+0x1c` and `+0x28` (f32 bits).
    pub position: [u32; 3],
    pub axis: [u32; 3],
    /// The emitter's size and tint (alpha, red, green, blue), f32 bits.
    pub size: u32,
    pub tint: [u32; 4],
    /// The block's sixteen inputs once the callback has cached the
    /// definition's (`particle_mirror::spawn`'s `inputs`).
    pub inputs: [u32; 16],
    /// The block's cached mask (`+0x44`) after the callback's caching: the
    /// inputs whose slots in `inputs` hold a value. The rest are whatever
    /// the block's memory held (retail never reads them: a definition's
    /// `+0x98` mask names the inputs its properties read).
    pub cached: u32,
    /// The particle's `+0x14` and `+0x3c`.
    pub words: u32,
    pub packed: u32,
    /// The particle's `+0x1a` lane: a model particle's part
    /// (`0x00224fe4`, modulo the model's `+0x80` count).
    pub lane: u16,
}

/// The walk's answer: the callbacks in order and every byte the walk
/// writes: the input block's, the callbacks' input caching and a child
/// system's singleton tag and data ([`SINGLETONS`]). The callback's
/// sequence store (`draw + 8`) is not among them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Walk {
    pub emitted: Vec<Emitted>,
    pub writes: BTreeMap<u32, u8>,
}

/// Why a walk is not modelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// A child system's parent definition names a tag that is not a
    /// particle (`prt3`) or particle model (`PRTM`): `0x00137bd0` answers
    /// 0 and the guest calls through it.
    NoModel(u32),
    /// A particle-model singleton whose vtable is not the retail one.
    SingletonVtable(u32),
    /// More than [`DEPTH`] parents: a cycle.
    Depth,
    /// The callback is neither `0x00224550` nor `0x00224fd0`.
    Callback(u32),
    /// More than [`LIMIT`] emitters and particles.
    Unbounded,
    /// A fault, an unmasked exception or tag data the evaluators refuse.
    Eval(Error),
}

impl From<Error> for Refused {
    fn from(e: Error) -> Self {
        Refused::Eval(e)
    }
}

impl From<guest_layout::memory::MemFault> for Refused {
    fn from(f: guest_layout::memory::MemFault) -> Self {
        Refused::Eval(f.into())
    }
}

impl Refused {
    /// The counter name (`particle_walk_refused_<name>`).
    pub fn name(self) -> &'static str {
        match self {
            Refused::NoModel(_) => "no_model",
            Refused::SingletonVtable(_) => "singleton_vtable",
            Refused::Depth => "depth",
            Refused::Callback(_) => "callback",
            Refused::Unbounded => "unbounded",
            Refused::Eval(e) => pe::refusal(e),
        }
    }
}

const EFFE: u32 = u32::from_be_bytes(*b"effe");
const PRTM: u32 = u32::from_be_bytes(*b"PRTM");
const PRT3: u32 = u32::from_be_bytes(*b"prt3");
/// Breakable surfaces: their `+0x18` block holds the systems directly.
const BSDT: u32 = u32::from_be_bytes(*b"bsdt");

/// The particle-model singletons (`0x00137bd0`): group, object, retail
/// vtable. The object's `+4` and `+8` take the tag and its data
/// (`[vtable+0x50]`); `[vtable+0x1c]` is its systems block element.
pub const SINGLETONS: [(u32, u32, u32, u32); 2] = [
    // `0x002243a0`, `0x00224260`: the particle's `+0x88`.
    (PRT3, 0x0047_9868, 0x0045_35f0, Prt3::PARTICLE_SYSTEMS.offset),
    // `0x00224d40`: the particle model's `+0x7c`.
    (PRTM, 0x0047_9874, 0x0045_3598, ParticleModel::CHILD_SYSTEMS.offset),
];

/// Tag groups whose shader is resolved through the particle interface (0x00137bd0).
pub(crate) fn is_particle_group(group: u32) -> bool {
    SINGLETONS.iter().any(|entry| entry.0 == group)
}

/// Parents a child system's definition is followed through at most.
pub const DEPTH: u32 = 64;

/// The group lookup sign-extends the slot. The separate data lookup uses
/// an unsigned slot and reloads the table after any parent traversal.
fn tag_group(x: &Model<'_>, tag: u32) -> Result<u32, Refused> {
    let tags = x.u32(TAGS)?;
    let slot = (tag as i16 as u32).wrapping_mul(TagEntry::SIZE);
    Ok(x.u32(TagEntry::GROUP.at(tags.wrapping_add(slot)))?)
}

/// `0x001751d0` (ECX `system`): the system's definition, as the guest
/// finds it, its singleton writes made in `x`; 0 for a group it does not
/// read.
fn definition(x: &mut Model<'_>, system: u32, depth: u32) -> Result<u32, Refused> {
    if depth > DEPTH {
        return Err(Refused::Depth);
    }
    let tag = x.u32(system.wrapping_add(0x10))?;
    let index = u32::from(x.u16(system.wrapping_add(0xe))?);
    // The effect, breakable surface, particle and particle model share
    // the record strides and the fields this walk reads.
    let systems = match tag_group(x, tag)? {
        EFFE => {
            let event = x.u32(system.wrapping_add(0x14))?;
            let events = x.u32(Effe::EVENTS.at(tag_data_raw(&x.m, tag)?))?;
            let row = events.wrapping_add(event.wrapping_mul(EffeEvents::SIZE));
            x.u32(EffeEvents::PARTICLE_SYSTEMS.at(row))?
        }
        BSDT => x.u32(Bsdt::PARTICLE_EFFECTS.at(tag_data_raw(&x.m, tag)?))?,
        group if is_particle_group(group) => {
            let parent = x.u32(system.wrapping_add(0x48))?;
            let parent = definition(x, parent, depth + 1)?;
            let particle = x.u32(System::PARTICLE.at(parent))?;
            let group = tag_group(x, particle)?;
            let &(_, object, vtable, block) =
                SINGLETONS.iter().find(|s| s.0 == group).ok_or(Refused::NoModel(group))?;
            if x.u32(object)? != vtable {
                return Err(Refused::SingletonVtable(object));
            }
            let data = tag_data_raw(&x.m, particle)?;
            x.m.set_u32(object + 4, particle)?;
            x.m.set_u32(object + 8, data)?;
            x.u32(data.wrapping_add(block))?
        }
        _ => return Ok(0),
    };
    Ok(systems.wrapping_add(index.wrapping_mul(System::SIZE)))
}

/// Whether the viewer is present and the sky index of the current cluster.
const VIEWER_VALID: u32 = 0x004b_9ee9;
const VIEWER_INDEX: u32 = 0x004b_9eec;

/// `0x0003eb70`: the model scale of the viewer's scenario sky, or 1
/// without a viewer. An invalid signed sky index selects no tag and
/// retail still reads the scale relative to address zero.
fn local_size_scale(x: &Model<'_>) -> Result<u32, Refused> {
    let one = x.u32(ONE)?;
    if x.u8(VIEWER_VALID)? == 0 {
        return Ok(one);
    }
    let index = x.u32(VIEWER_INDEX)?;
    if index == u32::MAX {
        return Ok(one);
    }
    let scenario = Scnr::at(x.u32(SCENARIO.base)?);
    let slot = i32::from(index as i16);
    let handle = if slot >= 0 && slot < x.u32(scenario.addr_of(Scnr::SKIES_COUNT))? as i32 {
        let skies = x.u32(scenario.addr_of(Scnr::SKIES))?;
        let row = skies.wrapping_add((slot as u32).wrapping_mul(ScnrSkies::SIZE));
        x.u32(ScnrSkies::SKY.at(row))?
    } else {
        u32::MAX
    };
    let data = if handle == u32::MAX { 0 } else { tag_data_raw(&x.m, handle)? };
    Ok(x.u32(Sky::MODEL_SCALE.at(data))?)
}

/// The emitter properties of one callback: alpha, colour, size.
#[derive(Clone, Copy)]
struct Properties {
    alpha: u32,
    rgb: [u32; 3],
    size: u32,
}

impl Properties {
    /// Those whose `+0xb0` bit is `once` (set: per emitter), of the
    /// emitter definition `e`, multiplying size by `scale`. `bits` is
    /// `e + 0xb0`: the evaluators write nothing, so it is the word the
    /// guest reads before each property.
    fn evaluate(&mut self, x: &mut Model<'_>, e: Emitter, bits: u32, state: u32, once: bool, scale: u32) -> Result<(), Refused> {
        let per = |bit: u32| (bits & bit != 0) == once;
        if per(1) {
            self.alpha = x.property(state, e.addr_of(Emitter::PARTICLE_ALPHA_INPUT))?;
        }
        if per(2) {
            self.rgb = x.colour(state, e.addr_of(Emitter::PARTICLE_TINT_INPUT))?;
        }
        if per(4) {
            let v = x.property(state, e.addr_of(Emitter::PARTICLE_SIZE_INPUT))?;
            self.size = x.mul(v, scale)?;
        }
        Ok(())
    }
}

/// A local-space emitter's frame (`0x00248450`): the 3x3 matrix and origin
/// every particle's position and axis go through (`0x001758a7` to
/// `0x00175a18`). Every product and sum is in retail's operand order, so
/// a NaN's payload and the rounding are the guest's.
struct Frame {
    m: [u32; 9],
    o: [u32; 3],
}

/// `((t0 + t1) + t2)` of three products, each `(first, second)`.
fn sum3(x: &mut Model<'_>, t: [(u32, u32); 3]) -> Result<u32, Refused> {
    let a = x.mul(t[0].0, t[0].1)?;
    let b = x.mul(t[1].0, t[1].1)?;
    let c = x.mul(t[2].0, t[2].1)?;
    let ab = x.s.add(a, b)?;
    Ok(x.s.add(ab, c)?)
}

impl Frame {
    /// `0x00248450(instance, flag)`: the emitter record's matrix (`+0x10`)
    /// and origin (`+0x34`) as they are, or, when the location's byte 2 is
    /// set, the matrix turned by the view's basis (`0x00485624`, its cross
    /// product and `0x00485630`, by `0x00142eb0`) and the origin moved by
    /// it to the view position (`0x00485618`).
    fn of(x: &mut Model<'_>, instance: u32, location: u32) -> Result<Frame, Refused> {
        let words = |x: &Model<'_>, base: u32| -> Result<Vec<u32>, Refused> {
            (0..9).map(|i| Ok(x.u32(base.wrapping_add(4 * i))?)).collect()
        };
        let mut m = [0u32; 9];
        m.copy_from_slice(&words(x, instance.wrapping_add(0x10))?);
        let mut o = [0u32; 3];
        for (i, v) in o.iter_mut().enumerate() {
            *v = x.u32(instance.wrapping_add(0x34 + 4 * i as u32))?;
        }
        if x.u8(location.wrapping_add(2))? == 0 {
            return Ok(Frame { m, o });
        }
        let v = words(x, pe::constant::CAMERA)?;
        let (a, b, c, d, e, f) = (v[3], v[4], v[5], v[6], v[7], v[8]);
        let (ce, fb) = (x.mul(c, e)?, x.mul(f, b)?);
        let (fa, cd) = (x.mul(f, a)?, x.mul(c, d)?);
        let (bd, ea) = (x.mul(b, d)?, x.mul(e, a)?);
        let r1 = [x.s.sub(ce, fb)?, x.s.sub(fa, cd)?, x.s.sub(bd, ea)?];
        // The basis, row by row: forward, the cross product, up.
        let s = [a, b, c, r1[0], r1[1], r1[2], d, e, f];
        // `0x00142eb0`: the basis times the matrix. Each term is (basis
        // index, matrix index, whether the basis is the first operand).
        const T: [[(usize, usize, bool); 3]; 9] = [
            [(0, 0, true), (3, 1, true), (6, 2, false)],
            [(4, 1, true), (1, 0, true), (7, 2, false)],
            [(5, 1, true), (2, 0, true), (8, 2, false)],
            [(3, 4, true), (0, 3, false), (6, 5, false)],
            [(7, 5, true), (4, 4, true), (1, 3, true)],
            [(8, 5, true), (5, 4, true), (2, 3, true)],
            [(0, 6, true), (3, 7, true), (6, 8, true)],
            [(7, 8, true), (4, 7, true), (1, 6, true)],
            [(8, 8, true), (5, 7, true), (2, 6, true)],
        ];
        let mut turned = [0u32; 9];
        for (out, terms) in turned.iter_mut().zip(T) {
            let t = terms.map(|(i, j, basis_first)| if basis_first { (s[i], m[j]) } else { (m[j], s[i]) });
            *out = sum3(x, t)?;
        }
        // The origin: row vector times the basis, then the view position.
        let [o0, o1, o2] = o;
        let nx = sum3(x, [(o1, s[3]), (o2, s[6]), (o0, s[0])])?;
        let ny = sum3(x, [(o0, s[1]), (o1, s[4]), (o2, s[7])])?;
        let nz = sum3(x, [(o0, s[2]), (o1, s[5]), (o2, s[8])])?;
        let mut o = [0u32; 3];
        for (i, (out, n)) in o.iter_mut().zip([nx, ny, nz]).enumerate() {
            let view = x.u32(pe::constant::CAMERA + 4 * i as u32)?;
            *out = x.s.add(n, view)?;
        }
        Ok(Frame { m: turned, o })
    }

    /// A particle's position (`0x00175910` on): the matrix's columns, then
    /// the origin.
    fn point(&self, x: &mut Model<'_>, p: [u32; 3]) -> Result<[u32; 3], Refused> {
        let [tx, ty, tz] = self.vector(x, p)?;
        Ok([x.s.add(self.o[0], tx)?, x.s.add(self.o[1], ty)?, x.s.add(self.o[2], tz)?])
    }

    /// A particle's axis (`0x0017598a` on): the matrix alone.
    fn vector(&self, x: &mut Model<'_>, p: [u32; 3]) -> Result<[u32; 3], Refused> {
        let m = &self.m;
        let [ax, ay, az] = p;
        let tx = sum3(x, [(m[3], ay), (m[0], ax), (m[6], az)])?;
        let ty = sum3(x, [(m[1], ax), (m[7], az), (m[4], ay)])?;
        let tz = sum3(x, [(ax, m[2]), (az, m[8]), (m[5], ay)])?;
        Ok([tx, ty, tz])
    }
}

/// The input block's bytes the walk writes once it reaches the emitters:
/// the sixteen inputs, the mask `+0x44` and the records `+0x48` to `+0x50`.
const BLOCK: u32 = 0x54;

/// Whether `len` bytes at `at` lie outside the input block at `state`, so
/// no write of the walk's loops lands on them. A range that wraps the
/// address space counts as inside.
fn outside_block(state: u32, at: u32, len: u32) -> bool {
    let (a0, a1) = (u64::from(at), u64::from(at) + u64::from(len));
    let (s0, s1) = (u64::from(state), u64::from(state) + u64::from(BLOCK));
    let end = 1u64 << 32;
    a1 <= end && s1 <= end && (a1 <= s0 || s1 <= a0)
}

/// A word the loops read through other words, kept from its first read
/// when every word it is read through lies outside the block: the walk
/// writes nothing else, so a later read would give the same.
#[derive(Default)]
struct Once(Option<u32>);

impl Once {
    /// Read a word through a pointer. Either address can alias the block.
    fn get(&mut self, x: &Model<'_>, state: u32, pointer: u32, offset: u32) -> Result<u32, Refused> {
        if let Some(v) = self.0 {
            return Ok(v);
        }
        let at = x.u32(pointer)?.wrapping_add(offset);
        let v = x.u32(at)?;
        if outside_block(state, pointer, 4) && outside_block(state, at, 4) {
            self.0 = Some(v);
        }
        Ok(v)
    }
}

/// A particle record's 0x40 bytes, read at once when the record lies
/// outside the block and reads whole; `None` reads each field as it is
/// used, as the guest does.
struct Record(Option<[u8; 0x40]>);

impl Record {
    fn read(x: &Model<'_>, state: u32, p: u32) -> Record {
        let mut b = [0u8; 0x40];
        Record((outside_block(state, p, 0x40) && x.m.read(p, &mut b).is_ok()).then_some(b))
    }

    fn u32(&self, x: &Model<'_>, p: u32, off: usize) -> Result<u32, Refused> {
        match &self.0 {
            Some(b) => Ok(u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])),
            None => Ok(x.u32(p.wrapping_add(off as u32))?),
        }
    }

    fn u16(&self, x: &Model<'_>, p: u32, off: usize) -> Result<u16, Refused> {
        match &self.0 {
            Some(b) => Ok(u16::from_le_bytes([b[off], b[off + 1]])),
            None => Ok(x.u16(p.wrapping_add(off as u32))?),
        }
    }

    fn v3(&self, x: &Model<'_>, p: u32, off: usize) -> Result<[u32; 3], Refused> {
        Ok([self.u32(x, p, off)?, self.u32(x, p, off + 4)?, self.u32(x, p, off + 8)?])
    }
}

/// The block's sixteen inputs as the callback is handed them: one read,
/// or word by word where that faults (the fault is then the first word's).
fn block_inputs(x: &Model<'_>, state: u32) -> Result<[u32; 16], Refused> {
    let mut inputs = [0u32; 16];
    let mut b = [0u8; 0x40];
    if x.m.read(state, &mut b).is_ok() {
        for (v, w) in inputs.iter_mut().zip(b.chunks_exact(4)) {
            *v = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
        }
    } else {
        for (i, v) in inputs.iter_mut().enumerate() {
            *v = x.u32(state + 4 * i as u32)?;
        }
    }
    Ok(inputs)
}

/// The walk entered as `call`, under `mxcsr` and the x87 control word
/// `fcw`, to its return. Nothing is written to `m`.
///
/// **Read once.** The loops read a particle record's 0x40 bytes, the
/// block's inputs and its mask and records each in one read, and keep the
/// emitter and particle arrays, the callback's input mask and an emitter
/// definition's `+0xb0` from their first read: inside the loops the walk
/// writes only the input block ([`BLOCK`] bytes at EDI), so a word outside
/// it reads the same every time. A word inside it, or a span that faults,
/// is read as the guest reads it, so a fault is the same fault.
pub fn walk(m: &dyn GuestMemory, call: Call, mxcsr: u32, fcw: u16) -> Result<Walk, Refused> {
    let mut x = Model::new(m, mxcsr, fcw)?;
    let Call { system, location, callback, draw, state } = call;
    let def = System::at(definition(&mut x, system, 0)?);
    if system != x.u32(state + 0x48)? {
        let c = x.u32(state + 0x44)?;
        x.m.set_u32(state + 0x48, system)?;
        x.m.set_u32(state + 0x44, c & 0xffff_f98f)?;
    }
    if location != x.u32(state + 0x4c)? {
        let c = x.u32(state + 0x44)?;
        x.m.set_u32(state + 0x4c, location)?;
        x.m.set_u32(state + 0x44, c & 0xfffe_cf7f)?;
    }
    let mut emitted = Vec::new();
    let mut emitter = x.u32(location.wrapping_add(4))?;
    let mut emitter_offset = 0u32;
    let mut steps = 0usize;
    // Words the loops read again and again, kept from their first read:
    // inside the loops the walk writes only the input block, so a word
    // outside it reads the same every time (see `Read once`).
    let mut emitter_base = Once::default();
    let mut particle_records = Once::default();
    let mut wanted_mask = Once::default();
    while emitter != u32::MAX {
        steps += 1;
        let base = emitter_base.get(&x, state, EMITTERS, datum::DATA)?;
        let instance = base.wrapping_add((emitter & 0xffff).wrapping_mul(0x4c));
        let mut particle = x.u32(instance.wrapping_add(4))?;
        let e = Emitter::at(x.u32(def.addr_of(System::EMITTERS))?.wrapping_add(emitter_offset));
        if particle != u32::MAX {
            let one = x.u32(ONE)?;
            let mut props = Properties { alpha: 0, rgb: [0; 3], size: one };
            // `0x001756c2`: bit 10 of `system + 0xc` asks `0x0003eb70` for
            // the size scale, else it is 1.
            let scale = if (x.u16(system.wrapping_add(0xc))? >> 10) & 1 != 0 { local_size_scale(&x)? } else { one };
            let mask = x.u32(e.addr_of(Emitter::INPUT_MASK))?;
            let local = x.u16(def.addr_of(System::COORDINATE_SYSTEM))? != 0;
            let frame = if local { Some(Frame::of(&mut x, instance, location)?) } else { None };
            let wanted_at = match callback {
                pe::ENTRY => Prt3::INPUT_MASK.offset,
                // The model callback reads only the second mesh cache word.
                MODEL_ENTRY => ParticleModel::MESH_CACHE_STATE.offset + 4,
                _ => return Err(Refused::Callback(callback)),
            };
            x.cache(state, mask & EMITTER_INPUTS)?;
            let bits_at = e.addr_of(Emitter::PROPERTY_EVALUATION_MASK);
            let bits = x.u32(bits_at)?;
            // A word inside the block is read before each evaluation.
            let bits_stable = outside_block(state, bits_at, 4);
            props.evaluate(&mut x, e, bits, state, true, scale)?;
            while particle != u32::MAX {
                steps += 1;
                if steps > LIMIT {
                    return Err(Refused::Unbounded);
                }
                let records = particle_records.get(&x, state, PARTICLES, datum::DATA)?;
                let p = records.wrapping_add((particle & 0xffff) << 6);
                // The record's 0x40 bytes in one read; one inside the
                // block, or one that faults, is read field by field, in
                // the guest's order, as it is used.
                let record = Record::read(&x, state, p);
                let mut position = record.v3(&x, p, 0x1c)?;
                let mut axis = record.v3(&x, p, 0x28)?;
                if let Some(f) = &frame {
                    position = f.point(&mut x, position)?;
                    axis = f.vector(&mut x, axis)?;
                }
                if p != x.u32(state + 0x50)? {
                    let c = x.u32(state + 0x44)?;
                    x.m.set_u32(state + 0x50, p)?;
                    x.m.set_u32(state + 0x44, c & 0xffff_07f0)?;
                }
                x.cache(state, mask & CALLBACK_INPUTS)?;
                particle = record.u32(&x, p, 4)?;
                let bits = if bits_stable { bits } else { x.u32(bits_at)? };
                props.evaluate(&mut x, e, bits, state, false, scale)?;
                // The callback's own caching (its step 1).
                let wanted = wanted_mask.get(&x, state, draw, wanted_at)? & CALLBACK_INPUTS;
                x.cache(state, wanted)?;
                let inputs = block_inputs(&x, state)?;
                emitted.push(Emitted {
                    particle: p,
                    position,
                    axis,
                    size: props.size,
                    tint: [props.alpha, props.rgb[0], props.rgb[1], props.rgb[2]],
                    inputs,
                    cached: x.u32(state + 0x44)?,
                    words: record.u32(&x, p, 0x14)?,
                    packed: record.u32(&x, p, 0x3c)?,
                    lane: record.u16(&x, p, 0x1a)?,
                });
            }
        }
        if steps > LIMIT {
            return Err(Refused::Unbounded);
        }
        emitter = x.u32(instance.wrapping_add(8))?;
        emitter_offset = emitter_offset.wrapping_add(Emitter::SIZE);
    }
    Ok(Walk { emitted, writes: x.m.writes.into_map() })
}

#[test]
fn the_group_uses_a_signed_slot_but_the_system_data_uses_an_unsigned_slot() {
    let mut m = guest_layout::testing::FakeGuest::new();
    let (table, system, surface, systems) = (0x10000, 0x20000, 0x30000, 0x40000);
    m.put_u32(ONE, 1.0f32.to_bits()).put_u32(TAGS, table);
    m.put_u32(system + 0x10, 0xabcd_fffe).put_u16(system + 0xe, 2);
    m.put_u32(table - 2 * 16, BSDT).put_u32(table + 0xfffe * 16 + 8, surface);
    m.put_u32(surface + 0x18, systems);
    let mut x = Model::new(&m, 0x1f80, 0x027f).unwrap();
    assert_eq!(definition(&mut x, system, 0), Ok(systems + 2 * 0x38));
}

#[cfg(test)]
mod reference;
#[cfg(test)]
mod tests;
